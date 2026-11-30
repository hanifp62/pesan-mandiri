//! Demo and first-run seed (05 11; 06 SEC-72).
//!
//! `ensure_seed` runs at every startup. On an empty database with `POS_DEMO=true` it seeds the
//! demo outlet of 3.9.1 (generic Indonesian menu, labeled `[Contoh Simulasi]` in the UI, nothing
//! from any real brand) and, with `POS_ENV=test` and `POS_TEST_FIXTURES=true`, the two-outlet
//! security fixture of 3.9.3. Without demo mode it creates nothing: 06 SEC-72 requires the owner
//! and outlet to be created by the CLI (`pesan-mandiri init`, `cli::cli_init`). With
//! `POS_DEMO=false` a database that contains a demo outlet is refused (2.7 fail-closed: the
//! known demo PINs must never serve production).
//!
//! Demo photos are optional (BUILD_SPEC 3.9, OA-05): pos-core embeds no files. `pos-server`
//! embeds `assets/demo/photos/<slug>.jpg` and calls [`attach_demo_photos`], which runs each
//! file through the admin upload pipeline; items without a photo show the DESIGN 7.3 monogram.

use std::path::{Path, PathBuf};

use crate::auth::hash_pin_blocking;
use crate::codes::table_token;
use crate::config::{AppEnv, DEMO_CASHIER_PIN, DEMO_KITCHEN_PIN, DEMO_OWNER_PIN};
use crate::domain::{
    CategoryId, MenuItemId, OptionGroupId, OptionId, OrganizationId, OutletId, Role, StaffId,
    TableId,
};
use crate::error::{AppError, ErrorCode};
use crate::repo::{
    self, NewCategory, NewMenuItem, NewOption, NewOptionGroup, NewOutlet, NewStaff, NewTable,
    OrganizationRow, OutletRow,
};
use crate::state::AppState;

/// Slug of the demo outlet (3.9.1).
pub const DEMO_OUTLET_SLUG: &str = "demo";

/// What [`ensure_seed`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use]
pub enum SeedOutcome {
    /// An organization already exists; nothing changed.
    AlreadySeeded,
    /// The demo outlet was created; `pos-server` logs each table URL at info level.
    Demo {
        /// `(table number, "{POS_PUBLIC_BASE_URL}/q/{token}")`.
        table_urls: Vec<(i64, String)>,
    },
    /// Empty database outside demo mode: run `pesan-mandiri init` (06 SEC-72).
    NeedsInit,
    /// `POS_DEMO=false` on a database that contains an outlet with `is_demo = 1`: startup must
    /// stop with exit code 2 and [`DEMO_DATA_REFUSED`] (2.7 fail-closed list).
    DemoDataWithoutDemo,
}

/// The startup message for [`SeedOutcome::DemoDataWithoutDemo`] (names the variable, 2.7).
pub const DEMO_DATA_REFUSED: &str = "POS_DEMO=false but the database contains demo data (an outlet with is_demo = 1) whose demo PINs are public: start with POS_DEMO=true or use a database created with `pesan-mandiri init`";

/// Where demo photos come from while seeding.
enum PhotoSource<'a> {
    /// No photos (startup and most tests).
    None,
    /// A folder on disk with `<slug>.jpg` files (development and tests).
    Dir(&'a Path),
}

async fn photo_bytes(source: &PhotoSource<'_>, slug: &str) -> Option<Vec<u8>> {
    match source {
        PhotoSource::None => None,
        PhotoSource::Dir(dir) => tokio::fs::read(dir.join(format!("{slug}.jpg"))).await.ok(),
    }
}

/// Runs at startup (see module docs): refuses demo data without `POS_DEMO`, seeds the demo outlet
/// (plus the 3.9.3 fixture with `POS_TEST_FIXTURES=true`) on an empty database in demo mode,
/// otherwise changes nothing.
pub async fn ensure_seed(s: &AppState) -> Result<SeedOutcome, AppError> {
    if repo::outlets::count_organizations(s.db.read()).await? > 0 {
        let has_demo = repo::outlets::list_all(s.db.read())
            .await?
            .iter()
            .any(|o| o.is_demo);
        if has_demo && !s.config.demo {
            return Ok(SeedOutcome::DemoDataWithoutDemo);
        }
        return Ok(SeedOutcome::AlreadySeeded);
    }
    if !s.config.demo {
        return Ok(SeedOutcome::NeedsInit);
    }
    let outcome = seed_demo_from(s, &PhotoSource::None).await?;
    if s.config.test_fixtures {
        seed_test_fixture(s).await?;
    }
    Ok(outcome)
}

/// `{POS_PUBLIC_BASE_URL}/q/{token}`: the address a table's QR code opens (3.9.1, 5.5).
fn table_url(s: &AppState, token: &str) -> String {
    format!("{}/q/{token}", s.config.public_base_url.as_str())
}

/// `(table number, "{POS_PUBLIC_BASE_URL}/q/{token}")` of every active table of the demo outlet
/// ([`DEMO_OUTLET_SLUG`]), by number, with each table's current QR token: the list that
/// [`SeedOutcome::Demo`] carries on the first start, for every later demo start too, so
/// pos-server can log the links at info each time (3.9.1: "demo mode only: startup logs each
/// table's URL"). Empty unless `POS_DEMO=true` and the demo outlet exists and is active; the
/// 3.9.3 fixture outlet B (also `is_demo`) is not listed, as in the first seed.
pub async fn demo_table_urls(s: &AppState) -> Result<Vec<(i64, String)>, AppError> {
    if !s.config.demo {
        return Ok(Vec::new());
    }
    let outlet = repo::outlets::get_by_slug(s.db.read(), DEMO_OUTLET_SLUG).await?;
    let Some(outlet) = outlet.filter(|o| o.is_demo && o.is_active) else {
        return Ok(Vec::new());
    };
    Ok(repo::tables::list(s.db.read(), &outlet.id)
        .await?
        .into_iter()
        .filter(|t| t.is_active)
        .map(|t| (t.number, table_url(s, &t.qr_token)))
        .collect())
}

/// Where optional demo photos live in the source tree (`assets/demo/photos`, owned by
/// WP-ASSETS; BUILD_SPEC 12.1). Only for development and tests: releases get the photos from
/// `pos-server` through [`attach_demo_photos`].
pub fn demo_photo_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("assets")
        .join("demo")
        .join("photos")
}

/// Attaches demo photos to the demo outlets' items by exact item name (BUILD_SPEC 3.9):
/// `photos` are `(item name, file bytes)` pairs, for example `("Mie Goreng Pedas", bytes)`.
/// Each file goes through the admin upload pipeline (re-encoded, uuid names; 06 SEC-56) before
/// any write transaction; items that already have a photo, unknown names and rejected files
/// are skipped (a warning is logged). Returns the number of photos attached.
pub async fn attach_demo_photos(s: &AppState, photos: &[(&str, &[u8])]) -> Result<usize, AppError> {
    let outlets: Vec<OutletRow> = repo::outlets::list_active(s.db.read())
        .await?
        .into_iter()
        .filter(|o| o.is_demo)
        .collect();
    let mut attached = 0;
    for (name, bytes) in photos {
        for outlet in &outlets {
            let Some(item) = repo::menu::item_by_name(s.db.read(), &outlet.id, name).await? else {
                continue;
            };
            if item.photo_path.is_some() {
                continue;
            }
            let upload_dir = s.config.upload_dir.clone();
            let body = axum::body::Bytes::copy_from_slice(bytes);
            let stored =
                match crate::upload::process_menu_photo(&s.upload_slots, upload_dir.clone(), body)
                    .await
                {
                    Ok(p) => p,
                    Err(e) => {
                        tracing::warn!(
                            event = "demo_photo_skipped",
                            error = %e,
                            item = %name,
                            "demo photo skipped"
                        );
                        continue;
                    }
                };
            let mut tx = s.db.begin_write().await?;
            let rows = repo::menu::set_item_photo(
                &mut *tx,
                &outlet.id,
                &item.id,
                Some((&stored.detail, &stored.thumb)),
                s.now_ms(),
            )
            .await?;
            tx.commit().await?;
            if rows == 1 {
                attached += 1;
            } else {
                crate::upload::delete_photo_files(&upload_dir, &[&stored.detail, &stored.thumb]);
            }
        }
    }
    Ok(attached)
}

/// `"Mie Goreng Pedas"` -> `"mie-goreng-pedas"` (demo photo file names).
pub fn slugify(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

struct DemoItem {
    category: usize,
    name: &'static str,
    price: i64,
    groups: &'static [usize],
    prep: i64,
    available: bool,
    description: &'static str,
}

/// `(name, min, max, options)`; an option is `(name, price_delta, is_default)`.
type DemoGroup = (&'static str, i64, i64, Vec<(&'static str, i64, bool)>);

const LEVEL: usize = 0;
const PENYAJIAN: usize = 1;
const TAMBAHAN: usize = 2;

const DEMO_ITEMS: [DemoItem; 12] = [
    DemoItem {
        category: 0,
        name: "Mie Goreng Pedas",
        price: 15_000,
        groups: &[LEVEL, TAMBAHAN],
        prep: 8,
        available: true,
        description: "Mi goreng dengan sayuran dan pilihan level pedas.",
    },
    DemoItem {
        category: 0,
        name: "Mie Kuah Ayam",
        price: 16_000,
        groups: &[LEVEL, TAMBAHAN],
        prep: 8,
        available: true,
        description: "Mi kuah kaldu ayam dengan sawi.",
    },
    DemoItem {
        category: 0,
        name: "Nasi Goreng Telur",
        price: 17_000,
        groups: &[LEVEL, TAMBAHAN],
        prep: 10,
        available: true,
        description: "Nasi goreng dengan telur orak-arik.",
    },
    DemoItem {
        category: 0,
        name: "Nasi Ayam Geprek",
        price: 18_000,
        groups: &[LEVEL],
        prep: 10,
        available: true,
        description: "Nasi dengan ayam goreng tepung yang digeprek.",
    },
    DemoItem {
        category: 1,
        name: "Pangsit Goreng",
        price: 10_000,
        groups: &[],
        prep: 5,
        available: true,
        description: "Pangsit isi ayam, lima buah.",
    },
    DemoItem {
        category: 1,
        name: "Tahu Crispy",
        price: 8_000,
        groups: &[],
        prep: 5,
        available: true,
        description: "Tahu goreng tepung yang renyah.",
    },
    DemoItem {
        category: 1,
        name: "Kentang Goreng",
        price: 12_000,
        groups: &[],
        prep: 6,
        available: true,
        description: "Kentang goreng dengan saus sambal.",
    },
    DemoItem {
        category: 1,
        name: "Lumpia Sayur",
        price: 9_000,
        groups: &[],
        prep: 5,
        available: false,
        description: "Lumpia isi sayuran.",
    },
    DemoItem {
        category: 2,
        name: "Es Teh Manis",
        price: 5_000,
        groups: &[PENYAJIAN],
        prep: 2,
        available: true,
        description: "Teh manis segar.",
    },
    DemoItem {
        category: 2,
        name: "Jeruk Peras",
        price: 7_000,
        groups: &[PENYAJIAN],
        prep: 3,
        available: true,
        description: "Jeruk peras segar.",
    },
    DemoItem {
        category: 2,
        name: "Kopi Susu",
        price: 12_000,
        groups: &[PENYAJIAN],
        prep: 3,
        available: true,
        description: "Kopi dengan susu.",
    },
    DemoItem {
        category: 2,
        name: "Air Mineral",
        price: 4_000,
        groups: &[],
        prep: 1,
        available: true,
        description: "Air mineral botol.",
    },
];

/// Seeds the demo organization, outlet, tables, menu and staff in one write transaction (PIN
/// hashes are computed before it). `photo_dir`: optional `<slug>.jpg` demo photos read from a
/// folder (tests pass `None`; startup seeds without photos and `pos-server` calls
/// [`attach_demo_photos`]).
pub async fn seed_demo(s: &AppState, photo_dir: Option<&Path>) -> Result<SeedOutcome, AppError> {
    match photo_dir {
        Some(dir) => seed_demo_from(s, &PhotoSource::Dir(dir)).await,
        None => seed_demo_from(s, &PhotoSource::None).await,
    }
}

async fn seed_demo_from(
    s: &AppState,
    photos_from: &PhotoSource<'_>,
) -> Result<SeedOutcome, AppError> {
    let now = s.now_ms();
    let pepper = s.config.pin_pepper.clone();
    // 3.9.1: fixed demo PINs, seeded directly (the weak-PIN rule applies only to PINs set
    // through the web or the CLI)
    let owner_hash =
        hash_pin_blocking(&s.hash_slots, DEMO_OWNER_PIN.to_owned(), pepper.clone()).await?;
    let cashier_hash =
        hash_pin_blocking(&s.hash_slots, DEMO_CASHIER_PIN.to_owned(), pepper.clone()).await?;
    let kitchen_hash =
        hash_pin_blocking(&s.hash_slots, DEMO_KITCHEN_PIN.to_owned(), pepper).await?;

    let org = OrganizationId::generate();
    let outlet = OutletId::generate();
    let slug = DEMO_OUTLET_SLUG.to_owned();

    // Optional photos, re-encoded before the transaction (CPU work never holds the writer)
    // through the same pipeline as admin uploads (06 SEC-56).
    let mut photos: Vec<Option<crate::upload::StoredPhoto>> = Vec::with_capacity(DEMO_ITEMS.len());
    for item in &DEMO_ITEMS {
        let slug = slugify(item.name);
        let stored = match photo_bytes(photos_from, &slug).await {
            Some(bytes) => {
                let upload_dir = s.config.upload_dir.clone();
                match crate::upload::process_menu_photo(&s.upload_slots, upload_dir, bytes.into())
                    .await
                {
                    Ok(p) => Some(p),
                    Err(e) => {
                        tracing::warn!(
                            event = "demo_photo_skipped",
                            error = %e,
                            file = %slug,
                            "demo photo skipped"
                        );
                        None
                    }
                }
            }
            None => None,
        };
        photos.push(stored);
    }

    let mut tx = s.db.begin_write().await?;
    repo::outlets::insert_organization(
        &mut *tx,
        &OrganizationRow {
            id: org.clone(),
            name: "Organisasi Demo".to_owned(),
            created_at: now,
            updated_at: now,
        },
    )
    .await?;
    repo::outlets::insert_outlet(
        &mut *tx,
        &NewOutlet {
            id: outlet.clone(),
            organization_id: org.clone(),
            slug: slug.clone(),
            name: "Kantin Demo".to_owned(),
            is_demo: true,
            utc_offset_minutes: 420,
            qris_merchant_name: Some("KANTIN DEMO".to_owned()),
            privacy_contact: Some("Kasir Kantin Demo [Contoh Simulasi]".to_owned()),
            sdg_card_enabled: true,
            now,
        },
    )
    .await?;

    let mut table_urls = Vec::with_capacity(10);
    for number in 1..=10_i64 {
        let token = table_token().map_err(|e| AppError::Internal(e.to_string()))?;
        repo::tables::insert(
            &mut *tx,
            &NewTable {
                id: TableId::generate(),
                organization_id: org.clone(),
                outlet_id: outlet.clone(),
                number,
                label: format!("Meja {number}"),
                qr_token: token.clone(),
                now,
            },
        )
        .await?;
        table_urls.push((number, table_url(s, &token)));
    }

    let mut categories = Vec::new();
    for (i, name) in ["Makanan", "Camilan", "Minuman"].into_iter().enumerate() {
        let id = CategoryId::generate();
        repo::menu::insert_category(
            &mut *tx,
            &NewCategory {
                id: id.clone(),
                organization_id: org.clone(),
                outlet_id: outlet.clone(),
                name: name.to_owned(),
                sort_order: i64::try_from(i).unwrap_or(0),
                now,
            },
        )
        .await?;
        categories.push(id);
    }

    let groups: [DemoGroup; 3] = [
        (
            "Level pedas",
            1,
            1,
            (0..=5)
                .map(|n| {
                    (
                        [
                            "Level 0", "Level 1", "Level 2", "Level 3", "Level 4", "Level 5",
                        ][n],
                        0,
                        false,
                    )
                })
                .collect(),
        ),
        (
            "Penyajian",
            1,
            1,
            vec![("Dingin", 0, true), ("Hangat", 0, false)],
        ),
        (
            "Tambahan",
            0,
            2,
            vec![("Telur ceplok", 3_000, false), ("Kerupuk", 2_000, false)],
        ),
    ];
    let mut group_ids = Vec::new();
    for (gi, (name, min, max, options)) in groups.iter().enumerate() {
        let gid = OptionGroupId::generate();
        repo::menu::insert_option_group(
            &mut *tx,
            &NewOptionGroup {
                id: gid.clone(),
                organization_id: org.clone(),
                outlet_id: outlet.clone(),
                name: (*name).to_owned(),
                min_select: *min,
                max_select: *max,
                sort_order: i64::try_from(gi).unwrap_or(0),
                now,
            },
        )
        .await?;
        for (oi, (oname, delta, is_default)) in options.iter().enumerate() {
            repo::menu::insert_option(
                &mut *tx,
                &NewOption {
                    id: OptionId::generate(),
                    organization_id: org.clone(),
                    outlet_id: outlet.clone(),
                    group_id: gid.clone(),
                    name: (*oname).to_owned(),
                    price_delta: *delta,
                    is_default: *is_default,
                    sort_order: i64::try_from(oi).unwrap_or(0),
                    now,
                },
            )
            .await?;
        }
        group_ids.push(gid);
    }

    for (i, (item, photo)) in DEMO_ITEMS.iter().zip(&photos).enumerate() {
        let id = MenuItemId::generate();
        let category = categories
            .get(item.category)
            .ok_or_else(|| AppError::Internal("demo category".into()))?;
        repo::menu::insert_item(
            &mut *tx,
            &NewMenuItem {
                id: id.clone(),
                organization_id: org.clone(),
                outlet_id: outlet.clone(),
                category_id: category.clone(),
                name: item.name.to_owned(),
                description: Some(item.description.to_owned()),
                price: item.price,
                prep_minutes: Some(item.prep),
                is_available: item.available,
                sort_order: i64::try_from(i).unwrap_or(0),
                now,
            },
        )
        .await?;
        if let Some(p) = photo {
            repo::menu::set_item_photo(&mut *tx, &outlet, &id, Some((&p.detail, &p.thumb)), now)
                .await?;
        }
        for (pos, g) in item.groups.iter().enumerate() {
            let gid = group_ids
                .get(*g)
                .ok_or_else(|| AppError::Internal("demo group".into()))?;
            repo::menu::link_item_group(
                &mut *tx,
                &org,
                &outlet,
                &id,
                gid,
                i64::try_from(pos).unwrap_or(0),
            )
            .await?;
        }
    }

    for (name, code, role, hash) in [
        ("Pemilik Demo", "PEMILIK", Role::Owner, owner_hash),
        ("Kasir Demo", "KASIR", Role::Cashier, cashier_hash),
        ("Dapur Demo", "DAPUR", Role::Kitchen, kitchen_hash),
    ] {
        repo::staff::insert(
            &mut *tx,
            &NewStaff {
                id: StaffId::generate(),
                organization_id: org.clone(),
                outlet_id: outlet.clone(),
                display_name: name.to_owned(),
                staff_code: code.to_owned(),
                role,
                pin_hash: hash,
                now,
            },
        )
        .await?;
    }
    tx.commit().await?;
    Ok(SeedOutcome::Demo { table_urls })
}

/// Slug of the second outlet of the security fixture (3.9.3).
pub const FIXTURE_OUTLET_B_SLUG: &str = "uji-b";

/// The fixture staff of 3.9.3: `(staff code, role, outlet slug, PIN, display name)`.
pub const FIXTURE_STAFF: [(&str, Role, &str, &str, &str); 6] = [
    (
        "OWNERA",
        Role::Owner,
        DEMO_OUTLET_SLUG,
        "482913",
        "Pemilik Uji A",
    ),
    (
        "MANAGERA",
        Role::Manager,
        DEMO_OUTLET_SLUG,
        "572046",
        "Manajer Uji A",
    ),
    (
        "KASIRA",
        Role::Cashier,
        DEMO_OUTLET_SLUG,
        "640281",
        "Kasir Uji A",
    ),
    (
        "KASIR2A",
        Role::Cashier,
        DEMO_OUTLET_SLUG,
        "731592",
        "Kasir Dua Uji A",
    ),
    (
        "DAPURA",
        Role::Kitchen,
        DEMO_OUTLET_SLUG,
        "815364",
        "Dapur Uji A",
    ),
    (
        "KASIRB",
        Role::Cashier,
        FIXTURE_OUTLET_B_SLUG,
        "926475",
        "Kasir Uji B",
    ),
];

/// The two-outlet security fixture of 3.9.3 on top of the demo seed (`POS_ENV=test` with
/// `POS_TEST_FIXTURES=true` only; anything else answers NOT_FOUND): outlet B `Outlet Uji B`
/// (`uji-b`, one table `Meja 1`, item `Teh Hangat B` with group `Ukuran B` and option `Besar B`)
/// and the fixture staff of both outlets ([`FIXTURE_STAFF`], seeded directly like the demo
/// accounts). Idempotent: a second call changes nothing.
pub async fn seed_test_fixture(s: &AppState) -> Result<(), AppError> {
    if s.config.env != AppEnv::Test || !s.config.test_fixtures {
        return Err(AppError::coded(ErrorCode::NotFound));
    }
    let demo = repo::outlets::get_by_slug(s.db.read(), DEMO_OUTLET_SLUG)
        .await?
        .ok_or_else(|| AppError::internal("security fixture needs the demo seed"))?;
    if repo::outlets::get_by_slug(s.db.read(), FIXTURE_OUTLET_B_SLUG)
        .await?
        .is_some()
    {
        return Ok(());
    }
    let mut hashes = Vec::with_capacity(FIXTURE_STAFF.len());
    for (_, _, _, pin, _) in FIXTURE_STAFF {
        hashes.push(
            hash_pin_blocking(&s.hash_slots, pin.to_owned(), s.config.pin_pepper.clone()).await?,
        );
    }
    let now = s.now_ms();
    let org = demo.organization_id.clone();
    let outlet_b = OutletId::generate();
    let mut tx = s.db.begin_write().await?;
    repo::outlets::insert_outlet(
        &mut *tx,
        &NewOutlet {
            id: outlet_b.clone(),
            organization_id: org.clone(),
            slug: FIXTURE_OUTLET_B_SLUG.to_owned(),
            name: "Outlet Uji B".to_owned(),
            is_demo: true,
            utc_offset_minutes: 420,
            qris_merchant_name: Some("OUTLET UJI B".to_owned()),
            privacy_contact: Some("Kasir Outlet Uji B [Contoh Simulasi]".to_owned()),
            sdg_card_enabled: false,
            now,
        },
    )
    .await?;
    repo::tables::insert(
        &mut *tx,
        &NewTable {
            id: TableId::generate(),
            organization_id: org.clone(),
            outlet_id: outlet_b.clone(),
            number: 1,
            label: "Meja 1".to_owned(),
            qr_token: table_token().map_err(|e| AppError::Internal(e.to_string()))?,
            now,
        },
    )
    .await?;
    let category = CategoryId::generate();
    repo::menu::insert_category(
        &mut *tx,
        &NewCategory {
            id: category.clone(),
            organization_id: org.clone(),
            outlet_id: outlet_b.clone(),
            name: "Minuman".to_owned(),
            sort_order: 0,
            now,
        },
    )
    .await?;
    let group = OptionGroupId::generate();
    repo::menu::insert_option_group(
        &mut *tx,
        &NewOptionGroup {
            id: group.clone(),
            organization_id: org.clone(),
            outlet_id: outlet_b.clone(),
            name: "Ukuran B".to_owned(),
            min_select: 1,
            max_select: 1,
            sort_order: 0,
            now,
        },
    )
    .await?;
    repo::menu::insert_option(
        &mut *tx,
        &NewOption {
            id: OptionId::generate(),
            organization_id: org.clone(),
            outlet_id: outlet_b.clone(),
            group_id: group.clone(),
            name: "Besar B".to_owned(),
            price_delta: 0,
            is_default: true,
            sort_order: 0,
            now,
        },
    )
    .await?;
    let item = MenuItemId::generate();
    repo::menu::insert_item(
        &mut *tx,
        &NewMenuItem {
            id: item.clone(),
            organization_id: org.clone(),
            outlet_id: outlet_b.clone(),
            category_id: category,
            name: "Teh Hangat B".to_owned(),
            description: Some("Teh hangat untuk uji keamanan.".to_owned()),
            price: 5_000,
            prep_minutes: Some(2),
            is_available: true,
            sort_order: 0,
            now,
        },
    )
    .await?;
    repo::menu::link_item_group(&mut *tx, &org, &outlet_b, &item, &group, 0).await?;
    for ((code, role, slug, _, name), hash) in FIXTURE_STAFF.into_iter().zip(hashes) {
        let outlet = if slug == FIXTURE_OUTLET_B_SLUG {
            outlet_b.clone()
        } else {
            demo.id.clone()
        };
        repo::staff::insert(
            &mut *tx,
            &NewStaff {
                id: StaffId::generate(),
                organization_id: org.clone(),
                outlet_id: outlet,
                display_name: name.to_owned(),
                staff_code: code.to_owned(),
                role,
                pin_hash: hash,
                now,
            },
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// One table of the fixture data (`GET /_test/fixtures`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FixtureTable {
    /// Table number.
    pub number: i64,
    /// Table id.
    pub id: TableId,
    /// Current QR token (`/q/{token}`).
    pub token: String,
}

/// One fixture account.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FixtureStaff {
    /// "Kode staf".
    pub staff_code: String,
    /// Role.
    pub role: Role,
    /// Outlet slug (login bodies add it, 5.8 mapping).
    pub outlet_slug: String,
    /// PIN.
    pub pin: String,
}

/// What `GET /_test/fixtures` returns (3.9.3) so the 06 harness can export its variables.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FixtureData {
    /// Outlet A (the demo outlet) slug.
    pub outlet_a: String,
    /// Outlet B slug.
    pub outlet_b: String,
    /// Tables of outlet A.
    pub tables_a: Vec<FixtureTable>,
    /// Tables of outlet B.
    pub tables_b: Vec<FixtureTable>,
    /// `ITEM_A`: Mie Goreng Pedas.
    pub item_a: MenuItemId,
    /// `OPT_A1`: Level 0.
    pub opt_a1: OptionId,
    /// `OPT_A2`: Level 1.
    pub opt_a2: OptionId,
    /// `ITEM_SOLD`: Lumpia Sayur (seeded Habis).
    pub item_sold: MenuItemId,
    /// `ITEM_A3`: Air Mineral.
    pub item_a3: MenuItemId,
    /// `ITEM_B`: Teh Hangat B.
    pub item_b: MenuItemId,
    /// `OPT_B1`: Besar B.
    pub opt_b1: OptionId,
    /// Every fixture account.
    pub staff: Vec<FixtureStaff>,
}

/// The data of `GET /_test/fixtures` (test only: NOT_FOUND unless `POS_ENV=test` with
/// `POS_TEST_FIXTURES=true` and the fixture seeded).
pub async fn test_fixture_data(s: &AppState) -> Result<FixtureData, AppError> {
    if s.config.env != AppEnv::Test || !s.config.test_fixtures {
        return Err(AppError::coded(ErrorCode::NotFound));
    }
    let missing = || AppError::coded(ErrorCode::NotFound);
    let a = repo::outlets::get_by_slug(s.db.read(), DEMO_OUTLET_SLUG)
        .await?
        .ok_or_else(missing)?;
    let b = repo::outlets::get_by_slug(s.db.read(), FIXTURE_OUTLET_B_SLUG)
        .await?
        .ok_or_else(missing)?;
    let tables = |rows: Vec<repo::DiningTableRow>| {
        rows.into_iter()
            .map(|t| FixtureTable {
                number: t.number,
                id: t.id,
                token: t.qr_token,
            })
            .collect::<Vec<_>>()
    };
    let item = |outlet: &OutletRow, name: &'static str| {
        let outlet = outlet.id.clone();
        async move {
            repo::menu::item_by_name(s.db.read(), &outlet, name)
                .await?
                .map(|m| m.id)
                .ok_or_else(|| AppError::coded(ErrorCode::NotFound))
        }
    };
    let mut conn = s.db.read().acquire().await?;
    let rows_a = repo::menu::snapshot_rows(&mut conn, &a.id).await?;
    let rows_b = repo::menu::snapshot_rows(&mut conn, &b.id).await?;
    drop(conn);
    let option = |rows: &repo::MenuRows, group: &str, name: &str| {
        let gid = rows.groups.iter().find(|g| g.name == group).map(|g| &g.id);
        rows.options
            .iter()
            .find(|o| Some(&o.group_id) == gid && o.name == name)
            .map(|o| o.id.clone())
            .ok_or_else(|| AppError::coded(ErrorCode::NotFound))
    };
    Ok(FixtureData {
        outlet_a: a.slug.clone(),
        outlet_b: b.slug.clone(),
        tables_a: tables(repo::tables::list(s.db.read(), &a.id).await?),
        tables_b: tables(repo::tables::list(s.db.read(), &b.id).await?),
        item_a: item(&a, "Mie Goreng Pedas").await?,
        opt_a1: option(&rows_a, "Level pedas", "Level 0")?,
        opt_a2: option(&rows_a, "Level pedas", "Level 1")?,
        item_sold: item(&a, "Lumpia Sayur").await?,
        item_a3: item(&a, "Air Mineral").await?,
        item_b: item(&b, "Teh Hangat B").await?,
        opt_b1: option(&rows_b, "Ukuran B", "Besar B")?,
        staff: FIXTURE_STAFF
            .iter()
            .map(|(code, role, slug, pin, _)| FixtureStaff {
                staff_code: (*code).to_owned(),
                role: *role,
                outlet_slug: (*slug).to_owned(),
                pin: (*pin).to_owned(),
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_for_photo_files() {
        assert_eq!(slugify("Mie Goreng Pedas"), "mie-goreng-pedas");
        assert_eq!(slugify("Es Teh Manis"), "es-teh-manis");
        assert_eq!(slugify("  Kopi  Susu! "), "kopi-susu");
        let names: std::collections::BTreeSet<String> =
            DEMO_ITEMS.iter().map(|i| slugify(i.name)).collect();
        assert_eq!(names.len(), DEMO_ITEMS.len(), "photo file names are unique");
    }

    fn jpeg() -> Vec<u8> {
        let img = image::RgbImage::from_pixel(64, 48, image::Rgb([200, 120, 40]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
        out.into_inner()
    }

    #[tokio::test]
    async fn demo_table_urls_list_the_demo_tables_on_every_start() {
        // 3.9.1: the links of the first seed, again on a later start (`AlreadySeeded`), with
        // each table's current token; a deactivated table and the 3.9.3 fixture outlet B are
        // left out, and nothing is listed outside demo mode
        use crate::testing::{TEST_ORIGIN, TestApp};
        let app = TestApp::with_env(&[("POS_DEMO", "1"), ("POS_TEST_FIXTURES", "true")]).await;
        let s = &app.state;
        let SeedOutcome::Demo { table_urls } = seed_demo(s, None).await.unwrap() else {
            panic!("a fresh database gets the demo seed");
        };
        seed_test_fixture(s).await.unwrap();
        assert_eq!(ensure_seed(s).await.unwrap(), SeedOutcome::AlreadySeeded);
        assert_eq!(demo_table_urls(s).await.unwrap(), table_urls, "every start");
        assert_eq!(
            table_urls.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
            (1..=10).collect::<Vec<i64>>()
        );
        let outlet = repo::outlets::get_by_slug(s.db.read(), DEMO_OUTLET_SLUG)
            .await
            .unwrap()
            .unwrap();
        let tables = repo::tables::list(s.db.read(), &outlet.id).await.unwrap();
        let meja5 = tables.iter().find(|t| t.number == 5).unwrap();
        assert_eq!(
            table_urls[4].1,
            format!("{TEST_ORIGIN}/q/{}", meja5.qr_token),
            "the address the table's QR code opens"
        );
        let fresh = table_token().unwrap();
        let mut conn = s.db.write().acquire().await.unwrap();
        repo::tables::rotate_token(&mut conn, &outlet.id, &meja5.id, &fresh, 1)
            .await
            .unwrap();
        let meja1 = tables.iter().find(|t| t.number == 1).unwrap();
        repo::tables::set_active(&mut *conn, &outlet.id, &meja1.id, false, 1)
            .await
            .unwrap();
        drop(conn);
        let now = demo_table_urls(s).await.unwrap();
        assert_eq!(now.len(), 9, "the deactivated Meja 1 is left out");
        assert_eq!(now[0].0, 2);
        assert_eq!(
            now[3],
            (5, format!("{TEST_ORIGIN}/q/{fresh}")),
            "the current token"
        );
        let plain = TestApp::with_env(&[]).await;
        assert!(
            demo_table_urls(&plain.state).await.unwrap().is_empty(),
            "outside demo mode"
        );
    }

    #[tokio::test]
    async fn demo_photos_attach_once_by_item_name() {
        let app = crate::testing::TestApp::new().await;
        let s = &app.state;
        let photo = jpeg();
        let photos: [(&str, &[u8]); 3] = [
            ("Mie Goreng Pedas", &photo),
            ("Menu Yang Tidak Ada", &photo),
            ("Kopi Susu", b"bukan gambar"),
        ];
        assert_eq!(attach_demo_photos(s, &photos).await.unwrap(), 1);
        let outlet = app.outlet().await;
        let mie = repo::menu::item_by_name(s.db.read(), &outlet.id, "Mie Goreng Pedas")
            .await
            .unwrap()
            .unwrap();
        let detail = mie.photo_path.unwrap();
        assert!(s.config.upload_dir.join(&detail).exists());
        assert_eq!(
            attach_demo_photos(s, &photos).await.unwrap(),
            0,
            "an existing photo is kept"
        );
        assert!(demo_photo_dir().ends_with("assets/demo/photos"));
    }
}
