#![cfg(test)]
//! Admin screens and jobs: menu, option groups, photos, tables, staff, settings, reports,
//! housekeeping and backups (05 3.9, 10.1; 06 SEC-41 to SEC-45, SEC-55, SEC-56).

use std::io::Cursor;

use axum::body::Bytes;

use super::*;
use crate::api::LoginContext;
use crate::api::{
    CategoryInput, ConfirmCashRequest, LoginRequest, MenuItemInput, MenuItemPatch,
    OptionGroupInput, OptionInput, OutletSettingsPatch, PinResetRequest, SortInput, StaffInput,
    StaffPatch, TableInput, TablePatch,
};
use crate::domain::limits::{IDEMPOTENCY_TTL_MS, PHOTO_MAX_BYTES};
use crate::domain::{
    CategoryId, MenuItemId, OptionGroupId, OptionId, OrderStatus, StaffId, TableId,
};
use crate::services::{
    admin_menu, admin_staff, admin_tables, auth, cashier, menu_query, reports, settings,
};
use crate::testing::{CASHIER_PIN, KITCHEN_PIN, OWNER_PIN};

const WRONG_PIN: &str = "582047";

fn cat(name: &str) -> CategoryInput {
    CategoryInput {
        name: name.to_owned(),
        sort_order: None,
    }
}

fn item(category: &CategoryId, name: &str, price: i64) -> MenuItemInput {
    MenuItemInput {
        category_id: category.clone(),
        name: name.to_owned(),
        description: None,
        price,
        prep_minutes: Some(5),
        sort_order: None,
        option_group_ids: Vec::new(),
    }
}

fn opt(id: Option<OptionId>, name: &str, delta: i64) -> OptionInput {
    OptionInput {
        id,
        name: name.to_owned(),
        price_delta: delta,
        is_default: false,
        sort_order: None,
    }
}

fn group(name: &str, options: Vec<OptionInput>) -> OptionGroupInput {
    OptionGroupInput {
        name: name.to_owned(),
        min_select: 0,
        max_select: 1,
        sort_order: None,
        options,
    }
}

fn png(w: u32, h: u32) -> Bytes {
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([
            u8::try_from(x % 256).unwrap_or(0),
            u8::try_from(y % 256).unwrap_or(0),
            90,
        ])
    });
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    Bytes::from(out.into_inner())
}

fn ip(n: u8) -> LoginContext {
    LoginContext {
        client_ip: std::net::IpAddr::V4(std::net::Ipv4Addr::new(198, 51, 100, n)),
        known_device: None,
        user_agent_class: "desktop",
    }
}

fn login_req(code: &str, pin: &str) -> LoginRequest {
    LoginRequest {
        staff_code: code.to_owned(),
        outlet_slug: None,
        pin: pin.to_owned(),
    }
}

async fn ids_in_order(app: &TestApp, who: &StaffSession, category: &CategoryId) -> Vec<String> {
    let mut v: Vec<(i64, String)> = admin_menu::list_menu_items(&app.state, who)
        .await
        .unwrap()
        .into_iter()
        .filter(|m| &m.category_id == category && !m.archived)
        .map(|m| (m.sort_order, m.id.to_string()))
        .collect();
    v.sort();
    v.into_iter().map(|(_, id)| id).collect()
}

#[tokio::test]
async fn categories_crud_sort_and_errors() {
    let app = TestApp::new().await;
    let s = &app.state;
    let manager = who(&app, Role::Manager).await;
    let cashier_s = who(&app, Role::Cashier).await;
    assert_eq!(
        code(admin_menu::list_categories(s, &cashier_s).await),
        ErrorCode::Forbidden
    );
    let before = admin_menu::list_categories(s, &manager).await.unwrap();
    let names: Vec<&str> = before.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Makanan", "Camilan", "Minuman"]);
    let paket = admin_menu::create_category(s, &manager, cat("  Paket   Hemat "))
        .await
        .unwrap();
    assert_eq!(paket.name, "Paket Hemat");
    assert_eq!(paket.item_count, 0);
    assert_eq!(
        code(admin_menu::create_category(s, &manager, cat("Minuman")).await),
        ErrorCode::NameTaken
    );
    assert_eq!(
        code(admin_menu::create_category(s, &manager, cat("   ")).await),
        ErrorCode::ValidationFailed
    );
    let renamed = admin_menu::update_category(s, &manager, &paket.id, cat("Paket Murah"))
        .await
        .unwrap();
    assert_eq!(renamed.name, "Paket Murah");
    assert_eq!(
        code(admin_menu::update_category(s, &manager, &paket.id, cat("Makanan")).await),
        ErrorCode::NameTaken
    );
    assert_eq!(
        code(admin_menu::update_category(s, &manager, &CategoryId::generate(), cat("Baru")).await),
        ErrorCode::NotFound
    );
    let mut ids: Vec<String> = admin_menu::list_categories(s, &manager)
        .await
        .unwrap()
        .iter()
        .map(|c| c.id.to_string())
        .collect();
    ids.reverse();
    admin_menu::sort_categories(s, &manager, SortInput { ids: ids.clone() })
        .await
        .unwrap();
    let sorted: Vec<String> = admin_menu::list_categories(s, &manager)
        .await
        .unwrap()
        .iter()
        .map(|c| c.id.to_string())
        .collect();
    assert_eq!(sorted, ids);
    for bad in [
        ids[1..].to_vec(),
        vec!["bukan-id".to_owned()],
        vec![ids[0].clone(), ids[0].clone()],
    ] {
        assert_eq!(
            code(admin_menu::sort_categories(s, &manager, SortInput { ids: bad }).await),
            ErrorCode::ValidationFailed
        );
    }
    let makanan = before.iter().find(|c| c.name == "Makanan").unwrap();
    let err = admin_menu::archive_category(s, &manager, &makanan.id)
        .await
        .unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::CategoryNotEmpty);
    assert!(err.details().unwrap()["item_count"].as_i64().unwrap() > 0);
    admin_menu::archive_category(s, &manager, &paket.id)
        .await
        .unwrap();
    assert_eq!(
        admin_menu::list_categories(s, &manager)
            .await
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        code(admin_menu::archive_category(s, &manager, &paket.id).await),
        ErrorCode::NotFound
    );
    assert!(
        audit_actions(&app)
            .await
            .contains(&"menu.category_changed".to_owned())
    );
}

#[tokio::test]
async fn menu_items_create_patch_archive_restore_and_sort() {
    let app = TestApp::new().await;
    let s = &app.state;
    let manager = who(&app, Role::Manager).await;
    let kitchen_s = who(&app, Role::Kitchen).await;
    assert_eq!(
        code(admin_menu::list_menu_items(s, &kitchen_s).await),
        ErrorCode::Forbidden
    );
    assert_eq!(
        admin_menu::list_menu_items(s, &manager)
            .await
            .unwrap()
            .len(),
        12
    );
    let cats = admin_menu::list_categories(s, &manager).await.unwrap();
    let minuman = cats
        .iter()
        .find(|c| c.name == "Minuman")
        .unwrap()
        .id
        .clone();
    let groups = admin_menu::list_option_groups(s, &manager).await.unwrap();
    let penyajian = groups
        .iter()
        .find(|g| g.name == "Penyajian")
        .unwrap()
        .id
        .clone();
    let input = MenuItemInput {
        option_group_ids: vec![penyajian.clone()],
        description: Some("Teh susu ditarik.".into()),
        ..item(&minuman, "Teh Tarik", 9_000)
    };
    let created = admin_menu::create_menu_item(s, &manager, input.clone())
        .await
        .unwrap();
    assert_eq!(created.price, 9_000);
    assert_eq!(created.option_group_ids, vec![penyajian.clone()]);
    assert!(created.available && !created.archived);
    assert_eq!(
        admin_menu::get_menu_item(s, &manager, &created.id)
            .await
            .unwrap(),
        created
    );
    assert_eq!(
        code(admin_menu::create_menu_item(s, &manager, input).await),
        ErrorCode::NameTaken
    );
    for bad in [
        MenuItemInput {
            price: -1,
            ..item(&minuman, "A1", 0)
        },
        MenuItemInput {
            price: 10_000_001,
            ..item(&minuman, "A2", 0)
        },
        MenuItemInput {
            prep_minutes: Some(0),
            ..item(&minuman, "A3", 1)
        },
        item(&CategoryId::generate(), "A4", 1),
        MenuItemInput {
            option_group_ids: vec![penyajian.clone(), penyajian.clone()],
            ..item(&minuman, "A5", 1)
        },
        MenuItemInput {
            option_group_ids: vec![OptionGroupId::generate()],
            ..item(&minuman, "A6", 1)
        },
        item(&minuman, " ", 1),
    ] {
        assert_eq!(
            code(admin_menu::create_menu_item(s, &manager, bad).await),
            ErrorCode::ValidationFailed
        );
    }
    assert_eq!(
        code(admin_menu::get_menu_item(s, &manager, &MenuItemId::generate()).await),
        ErrorCode::NotFound
    );
    // a stale edit (another device saved first) is 409 EDIT_CONFLICT and changes nothing
    let stale = MenuItemPatch {
        price: Some(1_000),
        expected_updated_at: created.updated_at - 1,
        ..Default::default()
    };
    assert_eq!(
        code(admin_menu::patch_menu_item(s, &manager, &created.id, stale).await),
        ErrorCode::EditConflict
    );
    app.advance(1_000);
    let patched = admin_menu::patch_menu_item(
        s,
        &manager,
        &created.id,
        MenuItemPatch {
            price: Some(9_500),
            description: Some(None),
            option_group_ids: Some(Vec::new()),
            expected_updated_at: created.updated_at,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!((patched.price, patched.description.clone()), (9_500, None));
    assert!(patched.option_group_ids.is_empty());
    assert!(patched.updated_at > created.updated_at);
    let audited: Vec<String> = sqlx::query_scalar(
        "SELECT before_json || '|' || after_json FROM audit_log WHERE action = 'menu.updated'",
    )
    .fetch_all(s.db.read())
    .await
    .unwrap();
    assert_eq!(audited.len(), 1);
    assert!(
        audited[0].contains("\"price\":") && audited[0].contains("9500"),
        "price before and after: {}",
        audited[0]
    );
    let rename = MenuItemPatch {
        name: Some("Air Mineral".into()),
        expected_updated_at: patched.updated_at,
        ..Default::default()
    };
    assert_eq!(
        code(admin_menu::patch_menu_item(s, &manager, &created.id, rename).await),
        ErrorCode::NameTaken
    );
    assert_eq!(
        code(
            admin_menu::patch_menu_item(
                s,
                &manager,
                &MenuItemId::generate(),
                MenuItemPatch::default()
            )
            .await
        ),
        ErrorCode::NotFound
    );
    // archive and restore
    assert!(
        admin_menu::archive_menu_item(s, &manager, &created.id)
            .await
            .unwrap()
            .archived
    );
    let menu = menu_query::menu_for_outlet(s, "demo").await.unwrap();
    assert!(
        menu.categories
            .iter()
            .flat_map(|c| &c.items)
            .all(|i| i.id != created.id),
        "archived items leave the menu"
    );
    let twin = admin_menu::create_menu_item(s, &manager, item(&minuman, "Teh Tarik", 9_000))
        .await
        .unwrap();
    assert_eq!(
        code(admin_menu::restore_menu_item(s, &manager, &created.id).await),
        ErrorCode::NameTaken,
        "the live name is taken by the new item"
    );
    admin_menu::archive_menu_item(s, &manager, &twin.id)
        .await
        .unwrap();
    assert!(
        !admin_menu::restore_menu_item(s, &manager, &created.id)
            .await
            .unwrap()
            .archived
    );
    let ghost = MenuItemId::generate();
    assert_eq!(
        code(admin_menu::archive_menu_item(s, &manager, &ghost).await),
        ErrorCode::NotFound
    );
    assert_eq!(
        code(admin_menu::restore_menu_item(s, &manager, &ghost).await),
        ErrorCode::NotFound
    );
    let seasonal_cat = admin_menu::create_category(s, &manager, cat("Musiman"))
        .await
        .unwrap();
    let seasonal =
        admin_menu::create_menu_item(s, &manager, item(&seasonal_cat.id, "Es Buah", 10_000))
            .await
            .unwrap();
    admin_menu::archive_menu_item(s, &manager, &seasonal.id)
        .await
        .unwrap();
    admin_menu::archive_category(s, &manager, &seasonal_cat.id)
        .await
        .unwrap();
    assert_eq!(
        code(admin_menu::restore_menu_item(s, &manager, &seasonal.id).await),
        ErrorCode::ValidationFailed,
        "its category is archived"
    );
    // sort (5.5 POST /api/admin/categories/{id}/items/sort): all live items of that category
    let mut drinks = ids_in_order(&app, &manager, &minuman).await;
    drinks.reverse();
    admin_menu::sort_menu_items(
        s,
        &manager,
        &minuman,
        SortInput {
            ids: drinks.clone(),
        },
    )
    .await
    .unwrap();
    assert_eq!(ids_in_order(&app, &manager, &minuman).await, drinks);
    let makanan_id = admin_menu::list_categories(s, &manager)
        .await
        .unwrap()
        .into_iter()
        .find(|c| c.name == "Makanan")
        .unwrap()
        .id;
    let food = ids_in_order(&app, &manager, &makanan_id).await;
    for bad in [
        drinks[1..].to_vec(),
        Vec::new(),
        // the complete order of another category never sorts that other category
        food.clone(),
        [drinks.clone(), vec![seasonal.id.to_string()]].concat(),
    ] {
        assert_eq!(
            code(admin_menu::sort_menu_items(s, &manager, &minuman, SortInput { ids: bad }).await),
            ErrorCode::ValidationFailed
        );
    }
    assert_eq!(
        ids_in_order(&app, &manager, &makanan_id).await,
        food,
        "a refused sort changes nothing"
    );
    for missing in [CategoryId::generate(), seasonal_cat.id.clone()] {
        assert_eq!(
            code(
                admin_menu::sort_menu_items(
                    s,
                    &manager,
                    &missing,
                    SortInput {
                        ids: drinks.clone()
                    }
                )
                .await
            ),
            ErrorCode::NotFound,
            "an unknown or archived category is 404"
        );
    }
    let actions = audit_actions(&app).await;
    for a in ["menu.updated", "menu.deleted", "menu.restored"] {
        assert!(actions.contains(&a.to_owned()), "{a}");
    }
}

#[tokio::test]
async fn photos_upload_replace_delete_and_rejections() {
    let app = TestApp::new().await;
    let s = &app.state;
    let manager = who(&app, Role::Manager).await;
    let air = app.item_id("Air Mineral").await;
    let file = |url: &str| {
        s.config
            .upload_dir
            .join(url.rsplit('/').next().unwrap_or_default())
    };
    let first = admin_menu::upload_menu_photo(s, &manager, &air, png(800, 600))
        .await
        .unwrap();
    let first_url = first.photo_url.clone().unwrap();
    assert!(first.thumb_url.is_some());
    assert!(file(&first_url).exists());
    let second = admin_menu::upload_menu_photo(s, &manager, &air, png(640, 480))
        .await
        .unwrap();
    let second_url = second.photo_url.clone().unwrap();
    assert_ne!(second_url, first_url);
    assert!(!file(&first_url).exists(), "the replaced file is deleted");
    let svg = Bytes::from_static(b"<svg xmlns='http://www.w3.org/2000/svg'/>");
    assert_eq!(
        code(admin_menu::upload_menu_photo(s, &manager, &air, svg).await),
        ErrorCode::UploadRejected
    );
    let huge = Bytes::from(vec![0xFF_u8; PHOTO_MAX_BYTES + 1]);
    assert_eq!(
        code(admin_menu::upload_menu_photo(s, &manager, &air, huge).await),
        ErrorCode::UploadTooLarge
    );
    assert_eq!(
        code(
            admin_menu::upload_menu_photo(s, &manager, &MenuItemId::generate(), png(10, 10)).await
        ),
        ErrorCode::NotFound
    );
    let cleared = admin_menu::delete_menu_photo(s, &manager, &air)
        .await
        .unwrap();
    assert_eq!(cleared.photo_url, None);
    assert!(!file(&second_url).exists());
    assert_eq!(
        code(admin_menu::delete_menu_photo(s, &manager, &MenuItemId::generate()).await),
        ErrorCode::NotFound
    );
    assert!(
        audit_actions(&app)
            .await
            .contains(&"menu.photo_changed".to_owned())
    );
}

#[tokio::test]
async fn option_groups_create_replace_archive_and_errors() {
    let app = TestApp::new().await;
    let s = &app.state;
    let manager = who(&app, Role::Manager).await;
    let cashier_s = who(&app, Role::Cashier).await;
    assert_eq!(
        code(admin_menu::list_option_groups(s, &cashier_s).await),
        ErrorCode::Forbidden
    );
    let listed = admin_menu::list_option_groups(s, &manager).await.unwrap();
    assert_eq!(listed.len(), 3);
    let level = listed.iter().find(|g| g.name == "Level pedas").unwrap();
    assert!(level.used_by_item_count > 0);
    let g = admin_menu::create_option_group(
        s,
        &manager,
        group(
            "Ukuran",
            vec![opt(None, "Kecil", 0), opt(None, "Besar", 3_000)],
        ),
    )
    .await
    .unwrap();
    assert_eq!((g.options.len(), g.used_by_item_count), (2, 0));
    assert_eq!(
        code(
            admin_menu::create_option_group(
                s,
                &manager,
                group("Level pedas", vec![opt(None, "x", 0)])
            )
            .await
        ),
        ErrorCode::NameTaken
    );
    let two_defaults = vec![
        OptionInput {
            is_default: true,
            ..opt(None, "a", 0)
        },
        OptionInput {
            is_default: true,
            ..opt(None, "b", 0)
        },
    ];
    for bad in [
        group("Kosong", Vec::new()),
        OptionGroupInput {
            min_select: 2,
            ..group("Terbalik", vec![opt(None, "a", 0)])
        },
        group("Kembar", vec![opt(None, "Sama", 0), opt(None, "sama", 0)]),
        group("Mahal", vec![opt(None, "Emas", 1_000_001)]),
        group("Ber-id", vec![opt(Some(OptionId::generate()), "Baru", 0)]),
        group("Dua bawaan", two_defaults),
    ] {
        assert_eq!(
            code(admin_menu::create_option_group(s, &manager, bad).await),
            ErrorCode::ValidationFailed
        );
    }
    let besar = g
        .options
        .iter()
        .find(|o| o.name == "Besar")
        .unwrap()
        .id
        .clone();
    let replaced = admin_menu::replace_option_group(
        s,
        &manager,
        &g.id,
        group(
            "Ukuran",
            vec![
                opt(None, "Sedang", 1_000),
                opt(Some(besar.clone()), "Jumbo", 4_000),
            ],
        ),
    )
    .await
    .unwrap();
    let names: Vec<&str> = replaced.options.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, ["Sedang", "Jumbo"]);
    assert_eq!(
        replaced
            .options
            .iter()
            .find(|o| o.id == besar)
            .unwrap()
            .price_delta,
        4_000,
        "a kept option keeps its id"
    );
    let foreign = group(
        "Ukuran",
        vec![opt(Some(level.options[0].id.clone()), "Curian", 0)],
    );
    assert_eq!(
        code(admin_menu::replace_option_group(s, &manager, &g.id, foreign).await),
        ErrorCode::ValidationFailed
    );
    assert_eq!(
        code(
            admin_menu::replace_option_group(
                s,
                &manager,
                &OptionGroupId::generate(),
                group("X", vec![opt(None, "a", 0)])
            )
            .await
        ),
        ErrorCode::NotFound
    );
    let mie = app.item_id("Mie Goreng Pedas").await;
    let tambahan = listed
        .iter()
        .find(|g| g.name == "Tambahan")
        .unwrap()
        .id
        .clone();
    assert!(
        admin_menu::get_menu_item(s, &manager, &mie)
            .await
            .unwrap()
            .option_group_ids
            .contains(&tambahan)
    );
    admin_menu::archive_option_group(s, &manager, &tambahan)
        .await
        .unwrap();
    assert!(
        !admin_menu::get_menu_item(s, &manager, &mie)
            .await
            .unwrap()
            .option_group_ids
            .contains(&tambahan),
        "archiving detaches the group from items"
    );
    assert_eq!(
        admin_menu::list_option_groups(s, &manager)
            .await
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        code(admin_menu::archive_option_group(s, &manager, &tambahan).await),
        ErrorCode::NotFound
    );
    assert!(
        audit_actions(&app)
            .await
            .contains(&"menu.option_group_changed".to_owned())
    );
}

#[tokio::test]
async fn tables_create_update_rotate_and_errors() {
    let app = TestApp::new().await;
    let s = &app.state;
    let manager = who(&app, Role::Manager).await;
    let kitchen_s = who(&app, Role::Kitchen).await;
    assert_eq!(
        code(admin_tables::list_tables(s, &kitchen_s).await),
        ErrorCode::Forbidden
    );
    assert_eq!(
        admin_tables::list_tables(s, &manager).await.unwrap().len(),
        10
    );
    let t = admin_tables::create_table(
        s,
        &manager,
        TableInput {
            number: 11,
            label: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(t.label, "Meja 11");
    assert!(
        t.qr_url
            .starts_with(&format!("{}/q/", s.config.public_base_url.as_str()))
    );
    assert_eq!(
        admin_tables::get_table(s, &manager, &t.id).await.unwrap(),
        t
    );
    assert_eq!(
        code(
            admin_tables::create_table(
                s,
                &manager,
                TableInput {
                    number: 1,
                    label: None
                }
            )
            .await
        ),
        ErrorCode::TableNumberTaken
    );
    assert_eq!(
        code(
            admin_tables::create_table(
                s,
                &manager,
                TableInput {
                    number: 1000,
                    label: None
                }
            )
            .await
        ),
        ErrorCode::ValidationFailed
    );
    // 5.2: the number is fixed after creation; only the label and the active flag change
    let moved = admin_tables::update_table(
        s,
        &manager,
        &t.id,
        TablePatch {
            label: Some("Teras".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!((moved.number, moved.label.as_str()), (t.number, "Teras"));
    let off = TablePatch {
        is_active: Some(false),
        ..Default::default()
    };
    assert!(
        !admin_tables::update_table(s, &manager, &t.id, off)
            .await
            .unwrap()
            .is_active
    );
    admin_tables::create_table(
        s,
        &manager,
        TableInput {
            number: t.number,
            label: None,
        },
    )
    .await
    .unwrap();
    let on = TablePatch {
        is_active: Some(true),
        ..Default::default()
    };
    assert_eq!(
        code(admin_tables::update_table(s, &manager, &t.id, on).await),
        ErrorCode::TableNumberTaken,
        "the number went to the new table while this one was off"
    );
    // bulk creation (4.2 create_table_range): taken numbers are listed, nothing is created
    let err = admin_tables::create_table_range(
        s,
        &manager,
        crate::api::TableRangeInput { from: 9, to: 14 },
    )
    .await
    .unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::TableNumberTaken);
    assert!(
        err.details().unwrap()["numbers"]
            .as_array()
            .is_some_and(|n| !n.is_empty())
    );
    let made = admin_tables::create_table_range(
        s,
        &manager,
        crate::api::TableRangeInput { from: 20, to: 22 },
    )
    .await
    .unwrap();
    assert_eq!(
        made.iter().map(|t| t.number).collect::<Vec<_>>(),
        vec![20, 21, 22]
    );
    assert_eq!(made[0].label, "Meja 20");
    assert_eq!(
        code(
            admin_tables::create_table_range(
                s,
                &manager,
                crate::api::TableRangeInput { from: 100, to: 160 },
            )
            .await
        ),
        ErrorCode::ValidationFailed,
        "at most 50 per request"
    );
    assert_eq!(
        admin_tables::table_qr_url(s, &manager, &made[0].id)
            .await
            .unwrap(),
        made[0].qr_url
    );
    let three = admin_tables::list_tables(s, &manager)
        .await
        .unwrap()
        .into_iter()
        .find(|x| x.number == 3)
        .unwrap();
    let rotated = admin_tables::regenerate_table_token(s, &manager, &three.id)
        .await
        .unwrap();
    assert_ne!(rotated.qr_url, three.qr_url);
    assert!(rotated.rotated_at >= three.rotated_at);
    let ghost = TableId::generate();
    assert_eq!(
        code(admin_tables::get_table(s, &manager, &ghost).await),
        ErrorCode::NotFound
    );
    assert_eq!(
        code(admin_tables::update_table(s, &manager, &ghost, TablePatch::default()).await),
        ErrorCode::NotFound
    );
    assert_eq!(
        code(admin_tables::regenerate_table_token(s, &manager, &ghost).await),
        ErrorCode::NotFound
    );
    let actions = audit_actions(&app).await;
    for a in ["table.created", "table.updated", "table.token_regenerated"] {
        assert!(actions.contains(&a.to_owned()), "{a}");
    }
}

#[tokio::test]
async fn staff_accounts_codes_roles_and_owner_rules() {
    let app = TestApp::new().await;
    let s = &app.state;
    let owner = who(&app, Role::Owner).await;
    let manager = who(&app, Role::Manager).await;
    let limited = admin_staff::list_staff(s, &manager).await.unwrap();
    assert_eq!(
        limited.len(),
        2,
        "S8: a manager sees cashier and kitchen accounts only"
    );
    assert!(
        limited
            .iter()
            .all(|v| matches!(v.role, Role::Cashier | Role::Kitchen))
    );
    let kasir = who(&app, Role::Cashier).await;
    assert_eq!(
        code(admin_staff::list_staff(s, &kasir).await),
        ErrorCode::Forbidden
    );
    assert_eq!(admin_staff::list_staff(s, &owner).await.unwrap().len(), 4);
    let input = |name: &str, staff_code: &str, role: Role, pin: &str| StaffInput {
        display_name: name.to_owned(),
        staff_code: staff_code.to_owned(),
        role,
        pin: pin.to_owned(),
        step_up_pin: None,
    };
    let kasir2 = admin_staff::create_staff(
        s,
        &owner,
        input("Kasir Dua", "kasir2", Role::Cashier, "583920"),
        staff_ctx(),
    )
    .await
    .unwrap();
    assert_eq!(kasir2.staff_code, "KASIR2");
    assert!(kasir2.is_active && kasir2.locked_until.is_none());
    auth::login(s, login_req("KASIR2", "583920"), ip(1))
        .await
        .unwrap();
    for (bad, expected) in [
        (
            input("Kasir Tiga", "KASIR", Role::Cashier, "583920"),
            ErrorCode::StaffCodeTaken,
        ),
        (
            input("Kasir Demo", "KASIR3", Role::Cashier, "583920"),
            ErrorCode::NameTaken,
        ),
        (
            input("Kasir Tiga", "KASIR3", Role::Cashier, "123456"),
            ErrorCode::PinTooWeak,
        ),
        (
            input("Kasir Tiga", "KASIR3", Role::Cashier, "12345"),
            ErrorCode::ValidationFailed,
        ),
        (
            input("Kasir Tiga", "K!", Role::Cashier, "583920"),
            ErrorCode::ValidationFailed,
        ),
        (
            input("Manajer Dua", "MANAJER2", Role::Manager, "583920"),
            ErrorCode::StepUpRequired,
        ),
    ] {
        assert_eq!(
            code(admin_staff::create_staff(s, &owner, bad, staff_ctx()).await),
            expected
        );
    }
    // 06 SEC-64: a manager creates cashier and kitchen accounts, never owners or managers
    let by_manager = admin_staff::create_staff(
        s,
        &manager,
        input("Kasir Tiga", "KASIR3", Role::Cashier, "583920"),
        staff_ctx(),
    )
    .await
    .unwrap();
    assert_eq!(by_manager.role, Role::Cashier);
    for role in [Role::Manager, Role::Owner] {
        assert_eq!(
            code(
                admin_staff::create_staff(
                    s,
                    &manager,
                    StaffInput {
                        step_up_pin: Some(OWNER_PIN.into()),
                        ..input("Atasan Baru", "ATASAN", role, "583920")
                    },
                    staff_ctx()
                )
                .await
            ),
            ErrorCode::Forbidden,
            "{role:?}"
        );
    }
    // NEW-U2-02: the SEC-64 limit names its 06 2.6 row in the 403, never an `{aksi}` phrase of
    // pos-core
    let err = admin_staff::create_staff(
        s,
        &manager,
        StaffInput {
            step_up_pin: Some(OWNER_PIN.into()),
            ..input("Atasan Baru", "ATASAN", Role::Owner, "583920")
        },
        staff_ctx(),
    )
    .await
    .unwrap_err();
    assert_eq!(
        err.details().unwrap(),
        serde_json::json!({ "permission": crate::auth::permission::STAFF_MANAGE })
    );
    assert_eq!(
        err.message(),
        AppError::coded(ErrorCode::Forbidden).message(),
        "the default action until pos_ui::copy::action_label fills it"
    );
    let privileged = StaffInput {
        step_up_pin: Some(OWNER_PIN.into()),
        ..input("Manajer Dua", "MANAJER2", Role::Manager, "583920")
    };
    assert_eq!(
        admin_staff::create_staff(s, &owner, privileged, staff_ctx())
            .await
            .unwrap()
            .role,
        Role::Manager
    );

    // patch: rename, deactivate (signs the person out), code clash, self changes
    let renamed = admin_staff::patch_staff(
        s,
        &owner,
        &kasir2.id,
        StaffPatch {
            display_name: Some("Kasir Kedua".into()),
            staff_code: Some("kasir02".into()),
            ..Default::default()
        },
        staff_ctx(),
    )
    .await
    .unwrap();
    assert_eq!(
        (renamed.display_name.as_str(), renamed.staff_code.as_str()),
        ("Kasir Kedua", "KASIR02")
    );
    let kasir_session = who(&app, Role::Cashier).await;
    let off = StaffPatch {
        is_active: Some(false),
        ..Default::default()
    };
    admin_staff::patch_staff(s, &owner, &kasir_session.staff_id, off, staff_ctx())
        .await
        .unwrap();
    assert!(
        repo::sessions::get_valid(s.db.read(), &kasir_session.token_hash, s.now_ms())
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        code(auth::login(s, login_req("KASIR", CASHIER_PIN), ip(2)).await),
        ErrorCode::LoginFailed
    );
    let clash = StaffPatch {
        staff_code: Some("DAPUR".into()),
        ..Default::default()
    };
    assert_eq!(
        code(admin_staff::patch_staff(s, &owner, &kasir2.id, clash, staff_ctx()).await),
        ErrorCode::StaffCodeTaken
    );
    let promote = StaffPatch {
        role: Some(Role::Manager),
        ..Default::default()
    };
    assert_eq!(
        code(admin_staff::patch_staff(s, &owner, &kasir2.id, promote, staff_ctx()).await),
        ErrorCode::StepUpRequired,
        "a privileged role needs the owner's PIN (4.7: absent PIN asks for it)"
    );
    let demote_self = StaffPatch {
        role: Some(Role::Manager),
        ..Default::default()
    };
    assert_eq!(
        code(admin_staff::patch_staff(s, &owner, &owner.staff_id, demote_self, staff_ctx()).await),
        ErrorCode::SelfChangeNotAllowed,
        "4.2: nobody changes their own role (409)"
    );
    assert_eq!(
        code(
            admin_staff::patch_staff(
                s,
                &owner,
                &StaffId::generate(),
                StaffPatch::default(),
                staff_ctx()
            )
            .await
        ),
        ErrorCode::NotFound
    );
    // two owners demoting each other at once: the later request finds the last owner
    let owner2_id = app
        .add_staff("Pemilik Dua", "PEMILIK2", Role::Owner, "583920")
        .await;
    let owner2 = StaffSession {
        staff_id: owner2_id.clone(),
        display_name: "Pemilik Dua".into(),
        staff_code: "PEMILIK2".into(),
        ..owner.clone()
    };
    let demote = StaffPatch {
        role: Some(Role::Cashier),
        ..Default::default()
    };
    admin_staff::patch_staff(s, &owner, &owner2_id, demote, staff_ctx())
        .await
        .unwrap();
    let remove_last = StaffPatch {
        is_active: Some(false),
        ..Default::default()
    };
    assert_eq!(
        code(admin_staff::patch_staff(s, &owner2, &owner.staff_id, remove_last, staff_ctx()).await),
        ErrorCode::LastOwner
    );

    // PIN reset signs the person out; owner PINs only through the server command
    let k2 = auth::login(s, login_req("KASIR02", "583920"), ip(3))
        .await
        .unwrap();
    let reset = |pin: &str| PinResetRequest {
        new_pin: pin.to_owned(),
    };
    admin_staff::reset_staff_pin(s, &owner, &kasir2.id, reset("692047"))
        .await
        .unwrap();
    assert!(
        repo::sessions::get_valid(s.db.read(), &token_hash(&k2.session_token), s.now_ms())
            .await
            .unwrap()
            .is_none()
    );
    auth::login(s, login_req("KASIR02", "692047"), ip(3))
        .await
        .unwrap();
    assert_eq!(
        code(admin_staff::reset_staff_pin(s, &owner, &kasir2.id, reset("000000")).await),
        ErrorCode::PinTooWeak
    );
    let err = admin_staff::reset_staff_pin(s, &owner, &owner.staff_id, reset("692047"))
        .await
        .unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::Forbidden);
    assert_eq!(
        err.details().unwrap()["permission"],
        crate::auth::permission::STAFF_MANAGE,
        "SEC-42: an owner PIN only through the CLI, named by its 06 2.6 row"
    );

    // unlock clears a lockout
    for _ in 0..3 {
        let _ = auth::login(s, login_req("DAPUR", WRONG_PIN), ip(4)).await;
    }
    let dapur = app.staff_id(Role::Kitchen).await;
    let listed = admin_staff::list_staff(s, &owner).await.unwrap();
    assert!(
        listed
            .iter()
            .find(|v| v.id == dapur)
            .unwrap()
            .locked_until
            .is_some()
    );
    assert_eq!(
        code(auth::login(s, login_req("DAPUR", KITCHEN_PIN), ip(4)).await),
        ErrorCode::StaffLocked
    );
    assert_eq!(
        admin_staff::unlock_staff(s, &owner, &dapur)
            .await
            .unwrap()
            .locked_until,
        None
    );
    auth::login(s, login_req("DAPUR", KITCHEN_PIN), ip(4))
        .await
        .unwrap();
    assert_eq!(
        code(admin_staff::unlock_staff(s, &owner, &StaffId::generate()).await),
        ErrorCode::NotFound
    );

    // the server command for a forgotten owner PIN (2.11 `reset-owner-pin`)
    async fn cli_reset(
        s: &crate::state::AppState,
        code: &str,
        slug: Option<&str>,
    ) -> Result<(), crate::cli::CliError> {
        let pepper = s.config.pin_pepper.expose().as_bytes().to_vec();
        crate::cli::cli_reset_owner_pin(&s.db, &pepper, code, slug, "692047", s.now_ms()).await
    }
    cli_reset(s, "pemilik", Some("demo")).await.unwrap();
    auth::login(s, login_req("PEMILIK", "692047"), ip(5))
        .await
        .unwrap();
    assert_eq!(
        cli_reset(s, "PEMILIK", Some("tidak-ada")).await,
        Err(crate::cli::CliError::OwnerNotFound)
    );
    assert_eq!(
        cli_reset(s, "KASIR02", None).await,
        Err(crate::cli::CliError::OwnerNotFound),
        "only owners"
    );
    assert_eq!(
        cli_reset(s, "NOBODY", None).await,
        Err(crate::cli::CliError::OwnerNotFound)
    );
    assert!(matches!(cli_reset(s, "PEMILIK", None).await, Ok(())));
    let actions = audit_actions(&app).await;
    for a in [
        "staff.created",
        "staff.updated",
        "staff.pin_reset",
        "staff.unlocked",
    ] {
        assert!(actions.contains(&a.to_owned()), "{a}");
    }
}

#[tokio::test]
async fn settings_conflicts_and_the_qris_step_up() {
    let app = TestApp::new().await;
    let s = &app.state;
    let owner_s = who(&app, Role::Owner).await;
    let manager_s = who(&app, Role::Manager).await;
    let manager = owner_s.clone();
    let cashier_s = who(&app, Role::Cashier).await;
    assert_eq!(
        code(settings::outlet_settings(s, &cashier_s).await),
        ErrorCode::Forbidden
    );
    let current = settings::outlet_settings(s, &manager_s).await.unwrap();
    // 4.2: managers may read the settings; only the owner changes them
    assert_eq!(
        code(
            settings::patch_outlet_settings(
                s,
                &manager_s,
                OutletSettingsPatch {
                    pickup_instruction: Some("Ambil di meja saji.".into()),
                    expected_updated_at: current.updated_at,
                    ..Default::default()
                },
                staff_ctx(),
            )
            .await
        ),
        ErrorCode::Forbidden
    );
    app.advance(1_000);
    let updated = settings::patch_outlet_settings(
        s,
        &manager,
        OutletSettingsPatch {
            pickup_instruction: Some("Ambil di meja saji.".into()),
            expected_updated_at: current.updated_at,
            ..Default::default()
        },
        staff_ctx(),
    )
    .await
    .unwrap();
    assert_eq!(updated.pickup_instruction, "Ambil di meja saji.");
    let stale = OutletSettingsPatch {
        pickup_instruction: Some("Ambil di kasir.".into()),
        expected_updated_at: current.updated_at,
        ..Default::default()
    };
    assert_eq!(
        code(settings::patch_outlet_settings(s, &manager, stale, staff_ctx()).await),
        ErrorCode::EditConflict,
        "a second editor with an old copy"
    );
    let qris_off = |pin: Option<&str>| OutletSettingsPatch {
        qris_enabled: Some(false),
        expected_updated_at: updated.updated_at,
        step_up_pin: pin.map(str::to_owned),
        ..Default::default()
    };
    assert_eq!(
        code(settings::patch_outlet_settings(s, &manager, qris_off(None), staff_ctx()).await),
        ErrorCode::StepUpRequired
    );
    assert_eq!(
        code(
            settings::patch_outlet_settings(s, &manager, qris_off(Some(WRONG_PIN)), staff_ctx())
                .await
        ),
        ErrorCode::ApproverInvalid
    );
    app.advance(1_000);
    let off = settings::patch_outlet_settings(s, &manager, qris_off(Some(OWNER_PIN)), staff_ctx())
        .await
        .unwrap();
    assert!(!off.qris_enabled);
    // 4.2: the audit holds the changed keys only, by column name, before and after
    let (before, after): (String, String) = sqlx::query_as(
        "SELECT before_json, after_json FROM audit_log WHERE action = 'settings.updated'
         ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(s.db.read())
    .await
    .unwrap();
    assert_eq!(before, r#"{"qris_enabled":true}"#);
    assert_eq!(after, r#"{"qris_enabled":false}"#);
    let negative = |pin: Option<&str>| OutletSettingsPatch {
        tax_rate_bp: Some(-1),
        expected_updated_at: off.updated_at,
        step_up_pin: pin.map(str::to_owned),
        ..Default::default()
    };
    assert_eq!(
        code(settings::patch_outlet_settings(s, &manager, negative(None), staff_ctx()).await),
        ErrorCode::StepUpRequired,
        "4.7: the PIN presence is checked before any validation"
    );
    assert_eq!(
        code(
            settings::patch_outlet_settings(s, &manager, negative(Some(OWNER_PIN)), staff_ctx())
                .await
        ),
        ErrorCode::ValidationFailed
    );
    // an unchanged payment key needs no PIN
    let same = OutletSettingsPatch {
        tax_rate_bp: Some(off.tax_rate_bp),
        pickup_instruction: Some("Ambil di meja kasir.".into()),
        expected_updated_at: off.updated_at,
        ..Default::default()
    };
    settings::patch_outlet_settings(s, &manager, same, staff_ctx())
        .await
        .unwrap();
    // an outlet name longer than 60 characters is refused (3.8 OUTLET_NAME)
    let fresh = settings::outlet_settings(s, &manager).await.unwrap();
    let long = OutletSettingsPatch {
        display_name: Some("N".repeat(61)),
        expected_updated_at: fresh.updated_at,
        ..Default::default()
    };
    assert_eq!(
        code(settings::patch_outlet_settings(s, &manager, long, staff_ctx()).await),
        ErrorCode::ValidationFailed
    );
    assert!(
        audit_actions(&app)
            .await
            .contains(&"settings.updated".to_owned())
    );
}

#[tokio::test]
async fn reports_and_csv_export() {
    let app = TestApp::new().await;
    let s = &app.state;
    let owner = who(&app, Role::Owner).await;
    let cashier_s = who(&app, Role::Cashier).await;
    paid_dine_in(&app).await;
    let cash = air_order(&app, PaymentMethod::Cash).await;
    let id = row(&app, &cash.public_token).await.id;
    let confirm = ConfirmCashRequest {
        amount_received: 5_000,
        ack_unavailable_items: false,
        expected_total: 4_000,
    };
    cashier::confirm_cash(s, &cashier_s, &id, confirm, &idem())
        .await
        .unwrap();
    air_order(&app, PaymentMethod::Cash).await;
    let report = reports::daily_report(s, &owner, "2026-11-27")
        .await
        .unwrap();
    assert_eq!(report.totals.paid_orders, 2, "unpaid bills are not sales");
    assert_eq!(
        (report.totals.gross_sales, report.totals.omzet),
        (8_000, 8_000)
    );
    assert_eq!(
        (report.totals.avg_ticket, report.totals.items_sold),
        (4_000, 2)
    );
    let mut methods: Vec<(String, i64)> = report
        .by_method
        .iter()
        .map(|b| (b.key.clone(), b.amount))
        .collect();
    methods.sort();
    assert_eq!(
        methods,
        [("cash".to_owned(), 4_000), ("qris".to_owned(), 4_000)]
    );
    let busiest = report.by_hour.iter().max_by_key(|h| h.orders).unwrap();
    assert_eq!((busiest.hour, busiest.orders), (10, 2), "10:00 WIB");
    assert_eq!(report.top_items[0].name, "Air Mineral");
    assert_eq!(
        code(reports::daily_report(s, &owner, "2026-13-01").await),
        ErrorCode::ReportDateInvalid
    );
    assert_eq!(
        code(reports::daily_report(s, &cashier_s, "2026-11-27").await),
        ErrorCode::Forbidden
    );
    // a third paid order, voided with the cash returned: it stays in the CSV as `Void`
    let voided = air_order(&app, PaymentMethod::Cash).await;
    let voided_id = row(&app, &voided.public_token).await.id;
    cashier::confirm_cash(
        s,
        &cashier_s,
        &voided_id,
        ConfirmCashRequest {
            amount_received: 4_000,
            ack_unavailable_items: false,
            expected_total: 4_000,
        },
        &idem(),
    )
    .await
    .unwrap();
    crate::services::refunds::void_order(
        s,
        &owner,
        &voided_id,
        crate::api::VoidRequest {
            reason: Some("Salah input".into()),
            approver_staff_id: None,
            step_up_pin: Some(OWNER_PIN.into()),
            refund: Some(crate::domain::RefundMethod::CashReturned),
        },
        staff_ctx(),
        &idem(),
    )
    .await
    .unwrap();
    // `GET /api/admin/reports/daily/orders`: every paid or voided order, by payment time
    let rows = reports::daily_orders(s, &owner, "2026-11-27")
        .await
        .unwrap();
    let shape: Vec<(&str, PaymentMethod, OrderStatus, bool, Option<&str>)> = rows
        .iter()
        .map(|r| {
            (
                r.queue_code.as_str(),
                r.payment_method,
                r.status,
                r.voidable,
                r.confirmed_by_name.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        shape,
        vec![
            (
                "A-001",
                PaymentMethod::Qris,
                OrderStatus::Queued,
                true,
                None
            ),
            (
                "Q-002",
                PaymentMethod::Cash,
                OrderStatus::Queued,
                true,
                Some("Kasir Demo")
            ),
            (
                "Q-003",
                PaymentMethod::Cash,
                OrderStatus::Voided,
                false,
                Some("Kasir Demo")
            ),
        ]
    );
    assert_eq!(rows[0].table_label.as_deref(), Some("Meja 1"));
    assert_eq!(
        code(reports::daily_orders(s, &cashier_s, "2026-11-27").await),
        ErrorCode::Forbidden
    );
    assert_eq!(
        code(reports::daily_orders(s, &owner, "27-11-2026").await),
        ErrorCode::ReportDateInvalid
    );
    let (filename, csv) = reports::daily_csv(s, &owner, "2026-11-27").await.unwrap();
    assert_eq!(filename, "laporan-2026-11-27.csv");
    assert!(csv.starts_with('\u{feff}'), "BOM for spreadsheet apps");
    let lines: Vec<&str> = csv
        .trim_start_matches('\u{feff}')
        .trim_end()
        .split("\r\n")
        .collect();
    assert_eq!(
        lines.len(),
        4,
        "header plus every paid or voided order: {csv}"
    );
    let cells = |line: &str| -> Vec<String> {
        line.strip_prefix('"')
            .and_then(|l| l.strip_suffix('"'))
            .unwrap_or(line)
            .split("\",\"")
            .map(str::to_owned)
            .collect()
    };
    // 5.10: the header row exactly, every field quoted
    assert_eq!(
        cells(lines[0]),
        reports::CSV_HEADER.map(str::to_owned).to_vec()
    );
    assert_eq!(
        cells(lines[1]),
        [
            "2026-11-27",
            "10.00",
            "A-001",
            "QR Meja",
            "Makan di tempat",
            "Meja 1",
            "QRIS",
            "1",
            "4000",
            "0",
            "0",
            "4000",
            "",
            "",
            "Antre",
            ""
        ]
        .map(str::to_owned)
        .to_vec()
    );
    assert_eq!(
        cells(lines[2]),
        [
            "2026-11-27",
            "10.00",
            "Q-002",
            "QR Konter",
            "Bungkus",
            "",
            "Tunai",
            "1",
            "4000",
            "0",
            "0",
            "4000",
            "5000",
            "1000",
            "Antre",
            "Kasir Demo"
        ]
        .map(str::to_owned)
        .to_vec()
    );
    assert_eq!(cells(lines[3])[14], "Void");
    // S7 AC: the tiles equal the CSV rows whose status is not `Void`
    let report = reports::daily_report(s, &owner, "2026-11-27")
        .await
        .unwrap();
    let kept: Vec<Vec<String>> = lines[1..]
        .iter()
        .map(|l| cells(l))
        .filter(|c| c[14] != "Void")
        .collect();
    let sum = |col: usize| -> i64 { kept.iter().map(|c| c[col].parse::<i64>().unwrap()).sum() };
    assert_eq!(report.totals.omzet, sum(11));
    assert_eq!(
        report.totals.kept_orders,
        i64::try_from(kept.len()).unwrap(),
        "S7 \"Pesanan lunas\" equals the non-Void CSV rows"
    );
    assert_eq!(
        report.totals.kept_orders,
        report.totals.paid_orders - report.totals.voided_orders
    );
    assert!(
        report.totals.kept_orders < report.totals.paid_orders,
        "a void is not kept"
    );
    assert_eq!(report.totals.items_sold, sum(7));
    assert_eq!(
        (report.totals.voided_orders, report.totals.voided_amount),
        (1, 4_000)
    );
    for b in &report.by_method {
        let label = if b.key == "cash" { "Tunai" } else { "QRIS" };
        let of_method: Vec<&Vec<String>> = kept.iter().filter(|c| c[6] == label).collect();
        assert_eq!(b.orders, i64::try_from(of_method.len()).unwrap(), "{label}");
        assert_eq!(
            b.amount,
            of_method
                .iter()
                .map(|c| c[11].parse::<i64>().unwrap())
                .sum::<i64>(),
            "{label}"
        );
    }
    assert_eq!(
        code(reports::daily_csv(s, &owner, "kemarin").await),
        ErrorCode::ReportDateInvalid
    );
    assert_eq!(
        code(reports::daily_csv(s, &cashier_s, "2026-11-27").await),
        ErrorCode::Forbidden
    );
    assert!(
        audit_actions(&app)
            .await
            .contains(&"report.exported".to_owned())
    );
}

#[tokio::test]
async fn housekeeping_drops_day_old_sessions_and_keys() {
    let app = TestApp::new().await;
    let s = &app.state;
    let cashier_s = who(&app, Role::Cashier).await;
    let kitchen_s = who(&app, Role::Kitchen).await;
    let sessions_of = move |hash: String| async move {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM staff_sessions WHERE token_hash = ?1")
            .bind(hash)
            .fetch_one(s.db.read())
            .await
            .unwrap()
    };
    // logout deletes its row at once (4.7); a revocation keeps the row for a day
    auth::logout(s, &unlockable(&kitchen_s)).await.unwrap();
    assert_eq!(sessions_of(kitchen_s.token_hash.clone()).await, 0);
    let mut tx = s.db.begin_write().await.unwrap();
    repo::sessions::revoke_for_staff(&mut *tx, &cashier_s.staff_id, s.now_ms())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    air_order(&app, PaymentMethod::Cash).await;
    let hash = cashier_s.token_hash.as_str();
    let counts = move || async move {
        let session: i64 =
            sqlx::query_scalar("SELECT count(*) FROM staff_sessions WHERE token_hash = ?1")
                .bind(hash)
                .fetch_one(s.db.read())
                .await
                .unwrap();
        let keys: i64 = sqlx::query_scalar("SELECT count(*) FROM idempotency_keys")
            .fetch_one(s.db.read())
            .await
            .unwrap();
        (session, keys)
    };
    crate::jobs::housekeeping(s).await.unwrap();
    let (session, keys) = counts().await;
    assert_eq!(session, 1, "a fresh revocation is kept for a day");
    assert!(keys >= 1);
    app.advance(IDEMPOTENCY_TTL_MS + 1);
    crate::jobs::housekeeping(s).await.unwrap();
    assert_eq!(counts().await, (0, 0));
}

#[tokio::test]
async fn maintenance_backs_up_and_keeps_seven_copies() {
    let backups = tempfile::tempdir().unwrap();
    let dir = backups.path().join("cadangan");
    std::fs::create_dir_all(&dir).unwrap();
    for day in 1..=8 {
        std::fs::write(dir.join(format!("pos-202610{day:02}.db")), b"lama").unwrap();
    }
    std::fs::write(dir.join("catatan.txt"), b"bukan cadangan").unwrap();
    let app =
        TestApp::with_env(&[("POS_DEMO", "1"), ("POS_BACKUP_DIR", dir.to_str().unwrap())]).await;
    assert!(matches!(
        crate::seed::seed_demo(&app.state, None).await.unwrap(),
        crate::seed::SeedOutcome::Demo { .. }
    ));
    crate::jobs::maintenance(&app.state).await.unwrap();
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".db"))
        .collect();
    names.sort();
    assert_eq!(names.len(), crate::jobs::BACKUPS_KEPT);
    assert_eq!(
        names.first().map(String::as_str),
        Some("pos-20261003.db"),
        "the oldest go first"
    );
    assert_eq!(names.last().map(String::as_str), Some("pos-20261127.db"));
    assert!(
        std::fs::metadata(dir.join("pos-20261127.db"))
            .unwrap()
            .len()
            > 4_096,
        "a real copy"
    );
    assert!(
        dir.join("catatan.txt").exists(),
        "other files are left alone"
    );
    // 06 SEC-74: the copy is 0600 and the directory 0700 (it holds PIN hashes)
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir.join("pos-20261127.db")), 0o600);
        assert_eq!(mode(&dir), 0o700);
    }
    // a backup path that is a file is reported, not ignored
    let file = backups.path().join("bukan-folder");
    std::fs::write(&file, b"x").unwrap();
    let broken = TestApp::with_env(&[("POS_BACKUP_DIR", file.to_str().unwrap())]).await;
    assert_eq!(
        code(crate::jobs::maintenance(&broken.state).await),
        ErrorCode::Internal
    );
}

/// The field message of a VALIDATION_FAILED error (panics on anything else).
fn field_message<T: std::fmt::Debug>(r: Result<T, AppError>, field: &str) -> String {
    match r {
        Err(AppError::Validation(fields)) => fields
            .iter()
            .find(|f| f.field == field)
            .map(|f| f.message.clone())
            .unwrap_or_else(|| panic!("no {field} in {fields:?}")),
        other => panic!("expected VALIDATION_FAILED on {field}, got {other:?}"),
    }
}

/// The session object of a fixture login (3.9.3 accounts), with `role` as given.
async fn fixture_session(app: &TestApp, code: &str, pin: &str, role: Role) -> StaffSession {
    let t = app.login_code(code, pin).await;
    let row = repo::staff::get(app.state.db.read(), &t.staff_id)
        .await
        .unwrap()
        .unwrap();
    StaffSession {
        token_hash: crate::auth::token_hash(&t.token),
        staff_id: row.id,
        organization_id: row.organization_id,
        outlet_id: row.outlet_id,
        display_name: row.display_name,
        role,
        csrf_token: t.csrf_token.clone(),
        staff_code: row.staff_code,
    }
}

#[tokio::test]
async fn item_sort_needs_a_live_category_of_the_session_outlet() {
    let app = TestApp::fixture().await;
    let s = &app.state;
    let manager_a = fixture_session(&app, "MANAGERA", "572046", Role::Manager).await;
    // a manager session of outlet B (its only fixture account is a cashier): the service
    // filters by the session outlet (06 SEC-37), whatever the role
    let manager_b = fixture_session(&app, "KASIRB", "926475", Role::Manager).await;
    assert_ne!(manager_a.outlet_id, manager_b.outlet_id);
    let minuman = admin_menu::list_categories(s, &manager_a)
        .await
        .unwrap()
        .into_iter()
        .find(|c| c.name == "Minuman")
        .unwrap()
        .id;
    let drinks = ids_in_order(&app, &manager_a, &minuman).await;
    let mut reversed = drinks.clone();
    reversed.reverse();
    assert_eq!(
        code(
            admin_menu::sort_menu_items(
                s,
                &manager_b,
                &minuman,
                SortInput {
                    ids: reversed.clone()
                }
            )
            .await
        ),
        ErrorCode::NotFound,
        "a category of another outlet is 404"
    );
    let own = admin_menu::list_categories(s, &manager_b)
        .await
        .unwrap()
        .remove(0)
        .id;
    assert_eq!(
        code(
            admin_menu::sort_menu_items(
                s,
                &manager_b,
                &own,
                SortInput {
                    ids: reversed.clone()
                }
            )
            .await
        ),
        ErrorCode::ValidationFailed,
        "items of another outlet are not that category's items"
    );
    assert_eq!(
        ids_in_order(&app, &manager_a, &minuman).await,
        drinks,
        "outlet A's order is unchanged"
    );
    let kasir = fixture_session(&app, "KASIRA", "640281", Role::Cashier).await;
    assert_eq!(
        code(admin_menu::sort_menu_items(s, &kasir, &minuman, SortInput { ids: reversed }).await),
        ErrorCode::Forbidden
    );
}

#[tokio::test]
async fn menu_names_and_descriptions_follow_3_8_and_never_reach_a_check() {
    let app = TestApp::new().await;
    let s = &app.state;
    let manager = who(&app, Role::Manager).await;
    let n = |len: usize| "a".repeat(len);
    // category name 1..30 ("Nama kategori maksimal 30 karakter.")
    let thirty = admin_menu::create_category(s, &manager, cat(&n(30)))
        .await
        .unwrap();
    assert_eq!(thirty.name.chars().count(), 30);
    for r in [
        admin_menu::create_category(s, &manager, cat(&n(31))).await,
        admin_menu::update_category(s, &manager, &thirty.id, cat(&n(31))).await,
    ] {
        assert_eq!(
            field_message(r, "name"),
            "Nama kategori maksimal 30 karakter."
        );
    }
    assert_eq!(
        field_message(
            admin_menu::create_category(s, &manager, cat(" ")).await,
            "name"
        ),
        "Isi nama kategori."
    );
    // item description 0..140 ("Deskripsi maksimal 140 karakter."), on create and on patch
    let mut with_140 = item(&thirty.id, "Es Kelapa", 8_000);
    with_140.description = Some(n(140));
    let created = admin_menu::create_menu_item(s, &manager, with_140)
        .await
        .unwrap();
    assert_eq!(created.description.as_deref().map(str::len), Some(140));
    let mut with_141 = item(&thirty.id, "Es Kelapa Muda", 8_000);
    with_141.description = Some(n(141));
    assert_eq!(
        field_message(
            admin_menu::create_menu_item(s, &manager, with_141).await,
            "description"
        ),
        "Deskripsi maksimal 140 karakter."
    );
    let patch = |description: String| MenuItemPatch {
        expected_updated_at: created.updated_at,
        description: Some(Some(description)),
        ..MenuItemPatch::default()
    };
    assert_eq!(
        field_message(
            admin_menu::patch_menu_item(s, &manager, &created.id, patch(n(141))).await,
            "description"
        ),
        "Deskripsi maksimal 140 karakter."
    );
    let patched = admin_menu::patch_menu_item(s, &manager, &created.id, patch("b".repeat(140)))
        .await
        .unwrap();
    assert_eq!(patched.description, Some("b".repeat(140)));
    // option group name and option names 1..30 (one 3.8 row, its exact copy)
    let ok = admin_menu::create_option_group(
        s,
        &manager,
        group(&n(30), vec![opt(None, &"b".repeat(30), 0)]),
    )
    .await
    .unwrap();
    assert_eq!(
        (ok.name.chars().count(), ok.options[0].name.chars().count()),
        (30, 30)
    );
    assert_eq!(
        field_message(
            admin_menu::create_option_group(s, &manager, group(&n(31), vec![opt(None, "c", 0)]))
                .await,
            "name"
        ),
        "Nama pilihan maksimal 30 karakter."
    );
    assert_eq!(
        field_message(
            admin_menu::create_option_group(
                s,
                &manager,
                group("Ukuran", vec![opt(None, &"c".repeat(31), 0)])
            )
            .await,
            "options[0].name"
        ),
        "Nama pilihan maksimal 30 karakter."
    );
    assert_eq!(
        field_message(
            admin_menu::create_option_group(s, &manager, group(" ", vec![opt(None, "c", 0)])).await,
            "name"
        ),
        "Isi nama grup."
    );
    assert_eq!(
        field_message(
            admin_menu::replace_option_group(
                s,
                &manager,
                &ok.id,
                group(&n(30), vec![opt(None, &"d".repeat(31), 0)])
            )
            .await,
            "options[0].name"
        ),
        "Nama pilihan maksimal 30 karakter."
    );
    // the 31st character is counted after NFC: a decomposed accent does not slip past
    let decomposed = format!("{}e\u{301}", n(29));
    assert_eq!(
        admin_menu::update_category(s, &manager, &thirty.id, cat(&decomposed))
            .await
            .unwrap()
            .name
            .chars()
            .count(),
        30
    );
}

#[tokio::test]
async fn table_ranges_audit_each_created_table() {
    let app = TestApp::new().await;
    let s = &app.state;
    let manager = who(&app, Role::Manager).await;
    let made = admin_tables::create_table_range(
        s,
        &manager,
        crate::api::TableRangeInput { from: 30, to: 32 },
    )
    .await
    .unwrap();
    let rows: Vec<(Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT target_id, after_json FROM audit_log WHERE action = 'table.created' ORDER BY id",
    )
    .fetch_all(s.db.read())
    .await
    .unwrap();
    assert_eq!(rows.len(), 3, "5.5: table.created for each created table");
    for (t, (target, after)) in made.iter().zip(&rows) {
        assert_eq!(target.as_deref(), Some(t.id.as_str()));
        let after: serde_json::Value = serde_json::from_str(after.as_deref().unwrap()).unwrap();
        assert_eq!(
            after,
            serde_json::json!({ "number": t.number, "label": t.label })
        );
    }
    let audit_has_token: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE after_json LIKE '%' || ?1 || '%'")
            .bind(made[0].qr_url.rsplit('/').next().unwrap())
            .fetch_one(s.db.read())
            .await
            .unwrap();
    assert_eq!(audit_has_token, 0, "4.4: never the token");
}

#[tokio::test]
async fn a_void_without_a_valid_approver_never_calls_the_pin_wrong() {
    // R2-01 (4.7, 3.4.1, 10.2 S7): with several active owners a manager's void must name one;
    // a missing choice is 422 on approver_staff_id before the PIN is checked (no lockout attempt,
    // no `order.void_denied`), and a named owner who is no longer active stays 403
    // APPROVER_INVALID with the audit (3.4.1) but marks the approver field, not the PIN
    use crate::api::VoidRequest;
    use crate::domain::RefundMethod;
    use crate::services::refunds;
    let app = TestApp::new().await;
    let s = &app.state;
    let order = paid_dine_in(&app).await;
    let id = row(&app, &order.public_token).await.id;
    let manager = who(&app, Role::Manager).await;
    let owner_id = app.staff_id(Role::Owner).await;
    let second = app
        .add_staff("Pemilik Kedua", "PEMILIK2", Role::Owner, "583920")
        .await;
    let req = |approver: Option<&StaffId>, pin: &str| VoidRequest {
        reason: Some("Salah input pesanan".into()),
        approver_staff_id: approver.cloned(),
        step_up_pin: Some(pin.into()),
        refund: Some(RefundMethod::CashReturned),
    };
    let denied = || async {
        audit_actions(&app)
            .await
            .iter()
            .filter(|a| *a == "order.void_denied")
            .count()
    };
    let void =
        async |r: VoidRequest| refunds::void_order(s, &manager, &id, r, staff_ctx(), &idem()).await;
    // no approver named among two owners, even with the right PIN
    let missing = void(req(None, OWNER_PIN)).await;
    assert_eq!(
        field_message(missing, "approver_staff_id"),
        "Pilih pemilik yang menyetujui pembatalan ini."
    );
    match void(req(None, WRONG_PIN)).await {
        Err(AppError::Validation(fields)) => {
            assert_eq!(fields.len(), 1, "{fields:?}");
            assert_eq!(
                (fields[0].field.as_str(), fields[0].code),
                ("approver_staff_id", "required")
            );
        }
        other => panic!("expected VALIDATION_FAILED, got {other:?}"),
    }
    assert_eq!(
        denied().await,
        0,
        "no PIN was checked, so nothing was denied"
    );
    // no lockout attempt was spent: the first wrong PIN still leaves two
    let wrong = void(req(Some(&owner_id), WRONG_PIN)).await.unwrap_err();
    assert_eq!(wrong.error_code(), ErrorCode::ApproverInvalid);
    assert_eq!(wrong.details().unwrap()["attempts_left"], 2);
    assert!(wrong.details().unwrap().get("field").is_none());
    assert_eq!(denied().await, 1);
    // the chosen owner was deactivated meanwhile: 3.4.1 keeps APPROVER_INVALID and the audit
    sqlx::query("UPDATE staff SET is_active = 0 WHERE id = ?1")
        .bind(&second)
        .execute(s.db.write())
        .await
        .unwrap();
    let gone = void(req(Some(&second), "583920")).await.unwrap_err();
    assert_eq!(gone.error_code(), ErrorCode::ApproverInvalid);
    let details = gone.details().unwrap();
    assert_eq!(details["field"], "approver_staff_id");
    assert!(
        details.get("attempts_left").is_none(),
        "the PIN of an inactive owner is never checked"
    );
    assert_eq!(denied().await, 2);
    // a staff member of another role is not an approver either (same answer)
    let cashier = app.staff_id(Role::Cashier).await;
    let not_owner = void(req(Some(&cashier), CASHIER_PIN)).await.unwrap_err();
    assert_eq!(not_owner.details().unwrap()["field"], "approver_staff_id");
    assert_eq!(
        row(&app, &order.public_token).await.status,
        OrderStatus::Queued,
        "nothing was voided"
    );
    // with one active owner left, the manager's void needs no choice again (D8)
    let done = fresh(void(req(None, OWNER_PIN)).await.unwrap());
    assert_eq!(done.order.status, OrderStatus::Voided);
}

#[tokio::test]
async fn option_group_limits_get_the_s5_sentence_for_a_minimum_above_the_maximum() {
    // R2-07 (10.2 S5): with both limits inside their ranges, a minimum above the maximum is
    // the sentence the form shows while typing; a maximum outside 1 to 10 keeps the range
    // sentence, and a minimum outside 0 to 10 is reported on the minimum alone
    let app = TestApp::new().await;
    let s = &app.state;
    let manager = who(&app, Role::Manager).await;
    let limits = |name: &str, min_select: i64, max_select: i64| OptionGroupInput {
        min_select,
        max_select,
        ..group(name, vec![opt(None, "a", 0)])
    };
    let fields_of = async |min: i64, max: i64| -> Vec<(String, &'static str, String)> {
        match admin_menu::create_option_group(s, &manager, limits("Batas", min, max)).await {
            Err(AppError::Validation(f)) => f
                .into_iter()
                .map(|f| (f.field, f.code, f.message))
                .collect(),
            other => panic!("expected VALIDATION_FAILED for {min} and {max}, got {other:?}"),
        }
    };
    let field =
        |name: &str, code: &'static str, message: &str| (name.to_owned(), code, message.to_owned());
    let over = field(
        "max_select",
        "min_over_max",
        "Minimal pilihan tidak boleh lebih dari maksimal.",
    );
    let max_range = field(
        "max_select",
        "out_of_range",
        "Maksimal pilihan 1 sampai 10 dan tidak kurang dari minimal.",
    );
    let min_range = field("min_select", "out_of_range", "Minimal pilihan 0 sampai 10.");
    assert_eq!(fields_of(3, 1).await, vec![over.clone()]);
    assert_eq!(fields_of(10, 9).await, vec![over]);
    assert_eq!(fields_of(2, 0).await, vec![max_range.clone()]);
    assert_eq!(fields_of(12, 11).await, vec![min_range.clone(), max_range]);
    assert_eq!(fields_of(11, 10).await, vec![min_range.clone()]);
    assert_eq!(fields_of(-1, 2).await, vec![min_range]);
    for (name, min, max) in [("Satu", 1, 1), ("Bebas", 0, 3), ("Wajib", 1, 10)] {
        let made = admin_menu::create_option_group(s, &manager, limits(name, min, max))
            .await
            .unwrap();
        assert_eq!((made.min_select, made.max_select), (min, max));
    }
}
