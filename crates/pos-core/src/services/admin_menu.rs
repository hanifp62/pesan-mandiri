//! Admin menu CRUD (05 3.9, 7.4; 06 SEC-56, SEC-64). Role ManagerOps; outlet from the session.

use std::collections::{HashMap, HashSet};

use axum::body::Bytes;
use sqlx::SqliteConnection;

use super::flow::audit_entry;
use super::views::photo_urls;
use crate::api::{
    CategoryInput, CategoryView, MenuItemAdminView, MenuItemInput, MenuItemPatch, OptionGroupInput,
    OptionGroupView, OptionPublic, SortInput,
};
use crate::auth::{StaffSession, permission};
use crate::domain::limits::MAX_ITEM_PRICE;
use crate::domain::{
    ActorKind, CategoryId, MenuChangeKind, MenuItemId, OptionGroupId, OptionId, Role,
};
use crate::error::{AppError, ErrorCode, FieldError};
use crate::ratelimit::Bucket;
use crate::realtime::DomainEvent;
use crate::repo::{
    self, AuditEntry, MenuItemRow, NewCategory, NewMenuItem, NewOption, NewOptionGroup,
};
use crate::state::AppState;

/// Rejects roles below the given set (routes check first; this is defense in depth). The 403
/// FORBIDDEN names the route's permission in `details.permission` (5.8 C-20; the `{aksi}`
/// phrase comes from `pos_ui::copy::action_label`).
pub(crate) fn require_role(
    who: &StaffSession,
    roles: &[Role],
    permission: &'static str,
) -> Result<(), AppError> {
    if who.has_role(roles) {
        Ok(())
    } else {
        Err(AppError::coded(ErrorCode::Forbidden)
            .with_details(serde_json::json!({ "permission": permission })))
    }
}

const MANAGERS: &[Role] = &[Role::Owner, Role::Manager];

fn staff_audit(
    who: &StaffSession,
    now: i64,
    action: &'static str,
    target: (&'static str, String),
) -> AuditEntry {
    audit_entry(
        &who.organization_id,
        Some(&who.outlet_id),
        now,
        (ActorKind::Staff, Some(&who.staff_id)),
        action,
        (target.0, Some(target.1)),
    )
}

fn publish_menu(s: &AppState, who: &StaffSession, kind: MenuChangeKind, id: &str) {
    s.hub.publish(
        &who.outlet_id,
        s.now_ms(),
        DomainEvent::MenuChanged {
            kind,
            id: id.to_owned(),
        },
    );
}

fn name_taken(e: sqlx::Error) -> AppError {
    if crate::db::is_unique_violation(&e) {
        AppError::coded(ErrorCode::NameTaken)
    } else {
        e.into()
    }
}

/// A menu item in the admin screens (with its linked groups in order).
pub(crate) async fn item_view(
    conn: &mut SqliteConnection,
    row: &MenuItemRow,
) -> Result<MenuItemAdminView, AppError> {
    let links = repo::menu::links_for_item(&mut *conn, &row.outlet_id, &row.id).await?;
    let (photo_url, thumb_url) = photo_urls(row);
    Ok(MenuItemAdminView {
        id: row.id.clone(),
        category_id: row.category_id.clone(),
        name: row.name.clone(),
        description: row.description.clone(),
        price: row.price,
        photo_url,
        thumb_url,
        prep_minutes: row.prep_minutes,
        available: row.is_available,
        sort_order: row.sort_order,
        option_group_ids: links.into_iter().map(|l| l.option_group_id).collect(),
        archived: row.archived_at.is_some(),
        updated_at: row.updated_at,
    })
}

/// Category name: the 3.8 rule (1 to 30 characters, the DDL CHECK), so an oversize name answers
/// 422 with the field message and never reaches the CHECK.
fn category_name(raw: &str) -> Result<String, AppError> {
    crate::text::CATEGORY_NAME.required("name", raw)
}

/// `GET /api/admin/categories`.
pub async fn list_categories(
    s: &AppState,
    who: &StaffSession,
) -> Result<Vec<CategoryView>, AppError> {
    require_role(who, MANAGERS, permission::MENU_EDIT)?;
    let rows = repo::menu::list_categories(s.db.read(), &who.outlet_id).await?;
    Ok(rows
        .into_iter()
        .map(|(c, n)| CategoryView {
            id: c.id,
            name: c.name,
            sort_order: c.sort_order,
            item_count: n,
        })
        .collect())
}

async fn category_view(
    conn: &mut SqliteConnection,
    who: &StaffSession,
    id: &CategoryId,
) -> Result<CategoryView, AppError> {
    let rows = repo::menu::list_categories(&mut *conn, &who.outlet_id).await?;
    rows.into_iter()
        .find(|(c, _)| &c.id == id)
        .map(|(c, n)| CategoryView {
            id: c.id,
            name: c.name,
            sort_order: c.sort_order,
            item_count: n,
        })
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))
}

/// `POST /api/admin/categories` (409 NAME_TAKEN).
pub async fn create_category(
    s: &AppState,
    who: &StaffSession,
    req: CategoryInput,
) -> Result<CategoryView, AppError> {
    require_role(who, MANAGERS, permission::MENU_EDIT)?;
    let name = category_name(&req.name)?;
    let now = s.now_ms();
    let id = CategoryId::generate();
    let mut tx = s.db.begin_write().await?;
    let sort_order = match req.sort_order {
        Some(v) => v,
        None => repo::menu::next_category_sort(&mut *tx, &who.outlet_id).await?,
    };
    repo::menu::insert_category(
        &mut *tx,
        &NewCategory {
            id: id.clone(),
            organization_id: who.organization_id.clone(),
            outlet_id: who.outlet_id.clone(),
            name: name.clone(),
            sort_order,
            now,
        },
    )
    .await
    .map_err(name_taken)?;
    let mut e = staff_audit(
        who,
        now,
        "menu.category_changed",
        ("category", id.to_string()),
    );
    e.after = Some(serde_json::json!({ "name": name, "sort_order": sort_order }));
    repo::audit::append(&mut tx, &e).await?;
    let view = category_view(&mut tx, who, &id).await?;
    tx.commit().await?;
    publish_menu(s, who, MenuChangeKind::Category, id.as_str());
    Ok(view)
}

/// `PATCH /api/admin/categories/{id}`.
pub async fn update_category(
    s: &AppState,
    who: &StaffSession,
    id: &CategoryId,
    req: CategoryInput,
) -> Result<CategoryView, AppError> {
    require_role(who, MANAGERS, permission::MENU_EDIT)?;
    let name = category_name(&req.name)?;
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let row = repo::menu::get_category(&mut *tx, &who.outlet_id, id)
        .await?
        .filter(|c| c.archived_at.is_none())
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    let sort_order = req.sort_order.unwrap_or(row.sort_order);
    repo::menu::update_category(&mut *tx, &who.outlet_id, id, &name, sort_order, now)
        .await
        .map_err(name_taken)?;
    let mut e = staff_audit(
        who,
        now,
        "menu.category_changed",
        ("category", id.to_string()),
    );
    e.before = Some(serde_json::json!({ "name": row.name, "sort_order": row.sort_order }));
    e.after = Some(serde_json::json!({ "name": name, "sort_order": sort_order }));
    repo::audit::append(&mut tx, &e).await?;
    let view = category_view(&mut tx, who, id).await?;
    tx.commit().await?;
    publish_menu(s, who, MenuChangeKind::Category, id.as_str());
    Ok(view)
}

/// `DELETE /api/admin/categories/{id}`: archive (409 CATEGORY_NOT_EMPTY).
pub async fn archive_category(
    s: &AppState,
    who: &StaffSession,
    id: &CategoryId,
) -> Result<(), AppError> {
    require_role(who, MANAGERS, permission::MENU_EDIT)?;
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let view = category_view(&mut tx, who, id).await?;
    if view.item_count > 0 {
        return Err(AppError::coded(ErrorCode::CategoryNotEmpty)
            .with_details(serde_json::json!({ "item_count": view.item_count })));
    }
    repo::menu::archive_category(&mut *tx, &who.outlet_id, id, now).await?;
    let mut e = staff_audit(
        who,
        now,
        "menu.category_changed",
        ("category", id.to_string()),
    );
    e.before = Some(serde_json::json!({ "name": view.name }));
    e.after = Some(serde_json::json!({ "archived": true }));
    repo::audit::append(&mut tx, &e).await?;
    tx.commit().await?;
    publish_menu(s, who, MenuChangeKind::Category, id.as_str());
    Ok(())
}

fn sort_ids<T>(ids: &[String], parse: impl Fn(&str) -> Option<T>) -> Result<Vec<T>, AppError> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(ids.len());
    for raw in ids {
        let id = parse(raw)
            .filter(|_| seen.insert(raw.clone()))
            .ok_or_else(|| {
                AppError::field(
                    "ids",
                    "invalid",
                    "Urutan tidak valid. Muat ulang halaman lalu coba lagi.",
                )
            })?;
        out.push(id);
    }
    Ok(out)
}

/// `POST /api/admin/categories/sort`.
pub async fn sort_categories(
    s: &AppState,
    who: &StaffSession,
    req: SortInput,
) -> Result<(), AppError> {
    require_role(who, MANAGERS, permission::MENU_EDIT)?;
    let ids = sort_ids(&req.ids, CategoryId::parse)?;
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let live: HashSet<CategoryId> = repo::menu::list_categories(&mut *tx, &who.outlet_id)
        .await?
        .into_iter()
        .map(|(c, _)| c.id)
        .collect();
    if live.len() != ids.len() || !ids.iter().all(|id| live.contains(id)) {
        return Err(AppError::field(
            "ids",
            "invalid",
            "Urutan tidak lengkap. Muat ulang halaman lalu coba lagi.",
        ));
    }
    for (i, id) in ids.iter().enumerate() {
        repo::menu::set_category_sort(
            &mut *tx,
            &who.outlet_id,
            id,
            i64::try_from(i).unwrap_or(0),
            now,
        )
        .await?;
    }
    tx.commit().await?;
    if let Some(first) = ids.first() {
        publish_menu(s, who, MenuChangeKind::Category, first.as_str());
    }
    Ok(())
}

/// `GET /api/admin/menu-items`.
pub async fn list_menu_items(
    s: &AppState,
    who: &StaffSession,
) -> Result<Vec<MenuItemAdminView>, AppError> {
    require_role(who, MANAGERS, permission::MENU_EDIT)?;
    let mut conn = s.db.read().acquire().await?;
    let rows = repo::menu::list_items(&mut *conn, &who.outlet_id).await?;
    let links = repo::menu::links_for_outlet(&mut *conn, &who.outlet_id).await?;
    let mut by_item: HashMap<&MenuItemId, Vec<(i64, OptionGroupId)>> = HashMap::new();
    for l in &links {
        by_item
            .entry(&l.menu_item_id)
            .or_default()
            .push((l.sort_order, l.option_group_id.clone()));
    }
    Ok(rows
        .iter()
        .map(|row| {
            let (photo_url, thumb_url) = photo_urls(row);
            let mut groups = by_item.get(&row.id).cloned().unwrap_or_default();
            groups.sort_by_key(|(pos, _)| *pos);
            MenuItemAdminView {
                id: row.id.clone(),
                category_id: row.category_id.clone(),
                name: row.name.clone(),
                description: row.description.clone(),
                price: row.price,
                photo_url,
                thumb_url,
                prep_minutes: row.prep_minutes,
                available: row.is_available,
                sort_order: row.sort_order,
                option_group_ids: groups.into_iter().map(|(_, g)| g).collect(),
                archived: row.archived_at.is_some(),
                updated_at: row.updated_at,
            }
        })
        .collect())
}

/// `GET /api/admin/menu-items/{id}`.
pub async fn get_menu_item(
    s: &AppState,
    who: &StaffSession,
    id: &MenuItemId,
) -> Result<MenuItemAdminView, AppError> {
    require_role(who, MANAGERS, permission::MENU_EDIT)?;
    let mut conn = s.db.read().acquire().await?;
    let row = repo::menu::get_item(&mut *conn, &who.outlet_id, id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    item_view(&mut conn, &row).await
}

/// Menu item name: the 3.8 rule (1 to 60 characters).
fn item_name(raw: &str) -> Result<String, AppError> {
    crate::text::MENU_ITEM_NAME.required("name", raw)
}

/// Item description: the 3.8 rule (0 to 140 characters, the DDL CHECK); empty is NULL.
fn item_description(raw: Option<&str>) -> Result<Option<String>, AppError> {
    crate::text::ITEM_DESCRIPTION.optional("description", raw)
}

fn check_price(price: i64) -> Result<(), AppError> {
    if (0..=MAX_ITEM_PRICE).contains(&price) {
        Ok(())
    } else {
        Err(AppError::field(
            "price",
            "out_of_range",
            "Harga harus Rp0 sampai Rp10.000.000.",
        ))
    }
}

fn check_prep(prep: Option<i64>) -> Result<(), AppError> {
    if prep.is_none_or(|p| (1..=120).contains(&p)) {
        Ok(())
    } else {
        Err(AppError::field(
            "prep_minutes",
            "out_of_range",
            "Perkiraan waktu masak 1 sampai 120 menit.",
        ))
    }
}

async fn check_category(
    conn: &mut SqliteConnection,
    who: &StaffSession,
    id: &CategoryId,
) -> Result<(), AppError> {
    let live = repo::menu::get_category(&mut *conn, &who.outlet_id, id)
        .await?
        .is_some_and(|c| c.archived_at.is_none());
    if live {
        Ok(())
    } else {
        Err(AppError::field(
            "category_id",
            "invalid",
            "Pilih kategori yang ada di daftar.",
        ))
    }
}

async fn check_groups(
    conn: &mut SqliteConnection,
    who: &StaffSession,
    ids: &[OptionGroupId],
) -> Result<(), AppError> {
    let unique: HashSet<&OptionGroupId> = ids.iter().collect();
    let found =
        repo::menu::option_groups_by_ids(&mut *conn, &who.outlet_id, &repo::json_list(ids)).await?;
    let live = found.iter().filter(|g| g.archived_at.is_none()).count();
    if unique.len() == ids.len() && live == ids.len() && ids.len() <= 10 {
        Ok(())
    } else {
        Err(AppError::field(
            "option_group_ids",
            "invalid",
            "Pilih grup pilihan yang ada di daftar, masing-masing sekali.",
        ))
    }
}

async fn relink(
    conn: &mut SqliteConnection,
    who: &StaffSession,
    item: &MenuItemId,
    groups: &[OptionGroupId],
) -> Result<(), AppError> {
    repo::menu::unlink_item_groups(&mut *conn, &who.outlet_id, item).await?;
    for (pos, g) in groups.iter().enumerate() {
        repo::menu::link_item_group(
            &mut *conn,
            &who.organization_id,
            &who.outlet_id,
            item,
            g,
            i64::try_from(pos).unwrap_or(0),
        )
        .await?;
    }
    Ok(())
}

/// `POST /api/admin/menu-items` (audit `menu.created`, 4.4).
pub async fn create_menu_item(
    s: &AppState,
    who: &StaffSession,
    req: MenuItemInput,
) -> Result<MenuItemAdminView, AppError> {
    require_role(who, MANAGERS, permission::MENU_EDIT)?;
    let name = item_name(&req.name)?;
    let description = item_description(req.description.as_deref())?;
    check_price(req.price)?;
    check_prep(req.prep_minutes)?;
    let now = s.now_ms();
    let id = MenuItemId::generate();
    let mut tx = s.db.begin_write().await?;
    check_category(&mut tx, who, &req.category_id).await?;
    check_groups(&mut tx, who, &req.option_group_ids).await?;
    let sort_order = match req.sort_order {
        Some(v) => v,
        None => repo::menu::next_item_sort(&mut *tx, &who.outlet_id, &req.category_id).await?,
    };
    repo::menu::insert_item(
        &mut *tx,
        &NewMenuItem {
            id: id.clone(),
            organization_id: who.organization_id.clone(),
            outlet_id: who.outlet_id.clone(),
            category_id: req.category_id.clone(),
            name: name.clone(),
            description,
            price: req.price,
            prep_minutes: req.prep_minutes,
            is_available: true,
            sort_order,
            now,
        },
    )
    .await
    .map_err(name_taken)?;
    relink(&mut tx, who, &id, &req.option_group_ids).await?;
    let mut e = staff_audit(who, now, "menu.created", ("menu_item", id.to_string()));
    e.after = Some(serde_json::json!({ "name": name, "price": req.price }));
    repo::audit::append(&mut tx, &e).await?;
    let row = repo::menu::get_item(&mut *tx, &who.outlet_id, &id)
        .await?
        .ok_or_else(|| AppError::Internal("created item missing".into()))?;
    let view = item_view(&mut tx, &row).await?;
    tx.commit().await?;
    publish_menu(s, who, MenuChangeKind::Item, id.as_str());
    Ok(view)
}

/// `PATCH /api/admin/menu-items/{id}`: 409 EDIT_CONFLICT when `expected_updated_at` is not the
/// row's `updated_at`; audits `menu.updated` with the changed fields (price before and after).
pub async fn patch_menu_item(
    s: &AppState,
    who: &StaffSession,
    id: &MenuItemId,
    req: MenuItemPatch,
) -> Result<MenuItemAdminView, AppError> {
    require_role(who, MANAGERS, permission::MENU_EDIT)?;
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let before = repo::menu::get_item(&mut *tx, &who.outlet_id, id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    if before.updated_at != req.expected_updated_at {
        return Err(AppError::coded(ErrorCode::EditConflict).for_staff());
    }
    let mut row = before.clone();
    if let Some(name) = &req.name {
        row.name = item_name(name)?;
    }
    if let Some(description) = &req.description {
        row.description = item_description(description.as_deref())?;
    }
    if let Some(price) = req.price {
        check_price(price)?;
        row.price = price;
    }
    if let Some(prep) = req.prep_minutes {
        check_prep(prep)?;
        row.prep_minutes = prep;
    }
    if let Some(category) = &req.category_id {
        check_category(&mut tx, who, category).await?;
        row.category_id = category.clone();
    }
    if let Some(sort) = req.sort_order {
        row.sort_order = sort;
    }
    if let Some(groups) = &req.option_group_ids {
        check_groups(&mut tx, who, groups).await?;
    }
    repo::menu::update_item(&mut *tx, &row, now)
        .await
        .map_err(name_taken)?;
    if let Some(groups) = &req.option_group_ids {
        relink(&mut tx, who, id, groups).await?;
    }
    let mut changed_before = serde_json::Map::new();
    let mut changed_after = serde_json::Map::new();
    let mut note = |key: &str, b: serde_json::Value, a: serde_json::Value| {
        if b != a {
            changed_before.insert(key.to_owned(), b);
            changed_after.insert(key.to_owned(), a);
        }
    };
    note("name", before.name.clone().into(), row.name.clone().into());
    note("price", before.price.into(), row.price.into());
    note(
        "category_id",
        before.category_id.to_string().into(),
        row.category_id.to_string().into(),
    );
    note(
        "prep_minutes",
        serde_json::json!(before.prep_minutes),
        serde_json::json!(row.prep_minutes),
    );
    note(
        "description_changed",
        false.into(),
        (before.description != row.description).into(),
    );
    if req.option_group_ids.is_some() {
        changed_after.insert("option_groups_replaced".to_owned(), true.into());
    }
    let mut e = staff_audit(who, now, "menu.updated", ("menu_item", id.to_string()));
    e.before = Some(serde_json::Value::Object(changed_before));
    e.after = Some(serde_json::Value::Object(changed_after));
    repo::audit::append(&mut tx, &e).await?;
    let fresh = repo::menu::get_item(&mut *tx, &who.outlet_id, id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    let view = item_view(&mut tx, &fresh).await?;
    tx.commit().await?;
    publish_menu(s, who, MenuChangeKind::Item, id.as_str());
    Ok(view)
}

/// `POST /api/admin/menu-items/{id}/archive` (soft delete, audit `menu.deleted`, 4.4).
pub async fn archive_menu_item(
    s: &AppState,
    who: &StaffSession,
    id: &MenuItemId,
) -> Result<MenuItemAdminView, AppError> {
    require_role(who, MANAGERS, permission::MENU_EDIT)?;
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let row = repo::menu::get_item(&mut *tx, &who.outlet_id, id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    let changed = repo::menu::archive_item(&mut *tx, &who.outlet_id, id, now).await? == 1;
    if changed {
        let mut e = staff_audit(who, now, "menu.deleted", ("menu_item", id.to_string()));
        e.before = Some(serde_json::json!({ "name": row.name, "price": row.price }));
        repo::audit::append(&mut tx, &e).await?;
    }
    let fresh = repo::menu::get_item(&mut *tx, &who.outlet_id, id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    let view = item_view(&mut tx, &fresh).await?;
    tx.commit().await?;
    if changed {
        publish_menu(s, who, MenuChangeKind::Item, id.as_str());
    }
    Ok(view)
}

/// `POST /api/admin/menu-items/{id}/restore`.
pub async fn restore_menu_item(
    s: &AppState,
    who: &StaffSession,
    id: &MenuItemId,
) -> Result<MenuItemAdminView, AppError> {
    require_role(who, MANAGERS, permission::MENU_EDIT)?;
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let row = repo::menu::get_item(&mut *tx, &who.outlet_id, id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    if row.archived_at.is_some() {
        check_category(&mut tx, who, &row.category_id).await?;
    }
    let changed = repo::menu::restore_item(&mut *tx, &who.outlet_id, id, now)
        .await
        .map_err(name_taken)?
        == 1;
    if changed {
        let mut e = staff_audit(who, now, "menu.restored", ("menu_item", id.to_string()));
        e.after = Some(serde_json::json!({ "name": row.name }));
        repo::audit::append(&mut tx, &e).await?;
    }
    let fresh = repo::menu::get_item(&mut *tx, &who.outlet_id, id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    let view = item_view(&mut tx, &fresh).await?;
    tx.commit().await?;
    if changed {
        publish_menu(s, who, MenuChangeKind::Item, id.as_str());
    }
    Ok(view)
}

/// `POST /api/admin/menu-items/{id}/photo`: `upload::process_menu_photo` (semaphore of 1),
/// two uuid-named JPEGs, the replaced files deleted after commit; 30 uploads per hour.
pub async fn upload_menu_photo(
    s: &AppState,
    who: &StaffSession,
    id: &MenuItemId,
    bytes: Bytes,
) -> Result<MenuItemAdminView, AppError> {
    require_role(who, MANAGERS, permission::MENU_EDIT)?;
    let row = repo::menu::get_item(s.db.read(), &who.outlet_id, id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    s.limiter
        .check(Bucket::Upload, who.staff_id.as_str(), s.now_ms())
        .map_err(|retry_after_s| AppError::RateLimited { retry_after_s })?;
    let stored = match crate::upload::process_menu_photo(
        &s.upload_slots,
        s.config.upload_dir.clone(),
        bytes,
    )
    .await
    {
        Ok(p) => p,
        Err(e) => {
            if matches!(
                e.error_code(),
                ErrorCode::UploadRejected | ErrorCode::UploadTooLarge
            ) {
                tracing::info!(security = true, event = "upload_rejected", "photo rejected");
            }
            return Err(e);
        }
    };
    let now = s.now_ms();
    let saved: Result<MenuItemAdminView, AppError> = async {
        let mut tx = s.db.begin_write().await?;
        repo::menu::set_item_photo(
            &mut *tx,
            &who.outlet_id,
            id,
            Some((&stored.detail, &stored.thumb)),
            now,
        )
        .await?;
        let mut e = staff_audit(
            who,
            now,
            "menu.photo_changed",
            ("menu_item", id.to_string()),
        );
        e.after = Some(serde_json::json!({ "photo": true }));
        repo::audit::append(&mut tx, &e).await?;
        let fresh = repo::menu::get_item(&mut *tx, &who.outlet_id, id)
            .await?
            .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
        let view = item_view(&mut tx, &fresh).await?;
        tx.commit().await?;
        Ok(view)
    }
    .await;
    let dir = s.config.upload_dir.clone();
    match saved {
        Ok(view) => {
            let old: Vec<String> = [row.photo_path, row.photo_thumb_path]
                .into_iter()
                .flatten()
                .collect();
            let _ = tokio::task::spawn_blocking(move || {
                let names: Vec<&str> = old.iter().map(String::as_str).collect();
                crate::upload::delete_photo_files(&dir, &names);
            })
            .await;
            publish_menu(s, who, MenuChangeKind::Item, id.as_str());
            Ok(view)
        }
        Err(e) => {
            let _ = tokio::task::spawn_blocking(move || {
                crate::upload::delete_photo_files(&dir, &[&stored.detail, &stored.thumb]);
            })
            .await;
            Err(e)
        }
    }
}

/// `DELETE /api/admin/menu-items/{id}/photo`.
pub async fn delete_menu_photo(
    s: &AppState,
    who: &StaffSession,
    id: &MenuItemId,
) -> Result<MenuItemAdminView, AppError> {
    require_role(who, MANAGERS, permission::MENU_EDIT)?;
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let row = repo::menu::get_item(&mut *tx, &who.outlet_id, id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    repo::menu::set_item_photo(&mut *tx, &who.outlet_id, id, None, now).await?;
    if row.photo_path.is_some() {
        let mut e = staff_audit(
            who,
            now,
            "menu.photo_changed",
            ("menu_item", id.to_string()),
        );
        e.after = Some(serde_json::json!({ "photo": false }));
        repo::audit::append(&mut tx, &e).await?;
    }
    let fresh = repo::menu::get_item(&mut *tx, &who.outlet_id, id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    let view = item_view(&mut tx, &fresh).await?;
    tx.commit().await?;
    let dir = s.config.upload_dir.clone();
    let old: Vec<String> = [row.photo_path, row.photo_thumb_path]
        .into_iter()
        .flatten()
        .collect();
    let _ = tokio::task::spawn_blocking(move || {
        let names: Vec<&str> = old.iter().map(String::as_str).collect();
        crate::upload::delete_photo_files(&dir, &names);
    })
    .await;
    publish_menu(s, who, MenuChangeKind::Item, id.as_str());
    Ok(view)
}

/// `POST /api/admin/categories/{id}/items/sort` (5.5): `req.ids` is the full new order of the
/// live items of `category`. 404 NOT_FOUND when `category` is not a live category of the
/// session outlet (06 SEC-37); 422 VALIDATION_FAILED unless the ids are exactly that category's
/// live items, each once (an id of another category, a missing or an archived item).
pub async fn sort_menu_items(
    s: &AppState,
    who: &StaffSession,
    category: &CategoryId,
    req: SortInput,
) -> Result<(), AppError> {
    require_role(who, MANAGERS, permission::MENU_EDIT)?;
    let ids = sort_ids(&req.ids, MenuItemId::parse)?;
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    repo::menu::get_category(&mut *tx, &who.outlet_id, category)
        .await?
        .filter(|c| c.archived_at.is_none())
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    let live: HashSet<MenuItemId> =
        repo::menu::items_in_category(&mut *tx, &who.outlet_id, category)
            .await?
            .into_iter()
            .map(|m| m.id)
            .collect();
    if live.len() != ids.len() || !ids.iter().all(|id| live.contains(id)) {
        return Err(AppError::field(
            "ids",
            "invalid",
            "Urutan harus berisi semua menu kategori ini. Muat ulang halaman lalu coba lagi.",
        ));
    }
    for (i, id) in ids.iter().enumerate() {
        repo::menu::set_item_sort(
            &mut *tx,
            &who.outlet_id,
            id,
            i64::try_from(i).unwrap_or(0),
            now,
        )
        .await?;
    }
    tx.commit().await?;
    if let Some(first) = ids.first() {
        publish_menu(s, who, MenuChangeKind::Item, first.as_str());
    }
    Ok(())
}

/// `GET /api/admin/option-groups`.
pub async fn list_option_groups(
    s: &AppState,
    who: &StaffSession,
) -> Result<Vec<OptionGroupView>, AppError> {
    require_role(who, MANAGERS, permission::MENU_EDIT)?;
    let mut conn = s.db.read().acquire().await?;
    let rows = repo::menu::snapshot_rows(&mut conn, &who.outlet_id).await?;
    let live_items: HashSet<&MenuItemId> = rows.items.iter().map(|m| &m.id).collect();
    Ok(rows
        .groups
        .iter()
        .map(|g| OptionGroupView {
            id: g.id.clone(),
            name: g.name.clone(),
            min_select: g.min_select,
            max_select: g.max_select,
            sort_order: g.sort_order,
            options: rows
                .options
                .iter()
                .filter(|o| o.group_id == g.id)
                .map(|o| OptionPublic {
                    id: o.id.clone(),
                    name: o.name.clone(),
                    price_delta: o.price_delta,
                    is_default: o.is_default,
                    available: o.is_available,
                })
                .collect(),
            used_by_item_count: i64::try_from(
                rows.links
                    .iter()
                    .filter(|l| l.option_group_id == g.id && live_items.contains(&l.menu_item_id))
                    .count(),
            )
            .unwrap_or(0),
        })
        .collect())
}

async fn group_view(
    s: &AppState,
    who: &StaffSession,
    id: &OptionGroupId,
) -> Result<OptionGroupView, AppError> {
    list_option_groups(s, who)
        .await?
        .into_iter()
        .find(|g| &g.id == id)
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))
}

/// Validated option group input: `(name, min, max, options)`.
struct GroupSpec {
    name: String,
    min_select: i64,
    max_select: i64,
    options: Vec<(Option<OptionId>, String, i64, bool, i64)>,
}

/// The 3.8 and 10.2 S5 checks of an option group, every failing field at once (422): name 1
/// to 30; `min_select` 0 to 10 (`out_of_range`); `max_select` 1 to 10 (`out_of_range`, the
/// range sentence); with both inside their ranges, a minimum above the maximum is
/// `max_select` `min_over_max` with the 10.2 S5 sentence "Minimal pilihan tidak boleh lebih
/// dari maksimal." (R2-07); 1 to 20 options with names unique in the group, price deltas Rp0 to
/// Rp1.000.000 and no more defaults than `max_select`.
fn validate_group(req: &OptionGroupInput) -> Result<GroupSpec, AppError> {
    let mut fields = Vec::new();
    // 3.8: option group and option names are 1 to 30 characters (the DDL CHECKs)
    let name = match crate::text::OPTION_GROUP_NAME.required("name", &req.name) {
        Ok(n) => n,
        Err(AppError::Validation(mut f)) => {
            fields.append(&mut f);
            String::new()
        }
        Err(e) => return Err(e),
    };
    let min_in_range = (0..=10).contains(&req.min_select);
    if !min_in_range {
        fields.push(FieldError::new(
            "min_select",
            "out_of_range",
            "Minimal pilihan 0 sampai 10.",
        ));
    }
    if !(1..=10).contains(&req.max_select) {
        fields.push(FieldError::new(
            "max_select",
            "out_of_range",
            "Maksimal pilihan 1 sampai 10 dan tidak kurang dari minimal.",
        ));
    } else if min_in_range && req.min_select > req.max_select {
        // both inside their ranges: the 10.2 S5 sentence the form shows while typing (R2-07)
        fields.push(FieldError::new(
            "max_select",
            "min_over_max",
            "Minimal pilihan tidak boleh lebih dari maksimal.",
        ));
    }
    if req.options.is_empty() || req.options.len() > 20 {
        fields.push(FieldError::new(
            "options",
            "count",
            "Isi 1 sampai 20 pilihan.",
        ));
    }
    let mut names = HashSet::new();
    let mut options = Vec::with_capacity(req.options.len());
    for (i, o) in req.options.iter().enumerate() {
        let n = match crate::text::OPTION_NAME.required(&format!("options[{i}].name"), &o.name) {
            Ok(n) => n,
            Err(AppError::Validation(mut f)) => {
                fields.append(&mut f);
                continue;
            }
            Err(e) => return Err(e),
        };
        if !names.insert(n.to_lowercase()) {
            fields.push(FieldError::new(
                format!("options[{i}].name"),
                "duplicate",
                "Nama pilihan dalam satu grup harus berbeda.",
            ));
        }
        if !(0..=1_000_000).contains(&o.price_delta) {
            fields.push(FieldError::new(
                format!("options[{i}].price_delta"),
                "out_of_range",
                "Tambahan harga Rp0 sampai Rp1.000.000.",
            ));
        }
        let sort = o.sort_order.unwrap_or(i64::try_from(i).unwrap_or(0));
        options.push((o.id.clone(), n, o.price_delta, o.is_default, sort));
    }
    let defaults = i64::try_from(options.iter().filter(|o| o.3).count()).unwrap_or(0);
    if defaults > req.max_select {
        fields.push(FieldError::new(
            "options",
            "too_many_defaults",
            "Pilihan bawaan tidak boleh lebih dari maksimal pilihan.",
        ));
    }
    if !fields.is_empty() {
        return Err(AppError::Validation(fields));
    }
    Ok(GroupSpec {
        name,
        min_select: req.min_select,
        max_select: req.max_select,
        options,
    })
}

/// `POST /api/admin/option-groups`.
pub async fn create_option_group(
    s: &AppState,
    who: &StaffSession,
    req: OptionGroupInput,
) -> Result<OptionGroupView, AppError> {
    require_role(who, MANAGERS, permission::MENU_EDIT)?;
    let spec = validate_group(&req)?;
    if spec.options.iter().any(|o| o.0.is_some()) {
        return Err(AppError::field(
            "options",
            "invalid",
            "Pilihan baru tidak boleh membawa id.",
        ));
    }
    let now = s.now_ms();
    let id = OptionGroupId::generate();
    let mut tx = s.db.begin_write().await?;
    let sort_order = match req.sort_order {
        Some(v) => v,
        None => repo::menu::next_group_sort(&mut *tx, &who.outlet_id).await?,
    };
    repo::menu::insert_option_group(
        &mut *tx,
        &NewOptionGroup {
            id: id.clone(),
            organization_id: who.organization_id.clone(),
            outlet_id: who.outlet_id.clone(),
            name: spec.name.clone(),
            min_select: spec.min_select,
            max_select: spec.max_select,
            sort_order,
            now,
        },
    )
    .await
    .map_err(name_taken)?;
    for (_, name, delta, is_default, sort) in &spec.options {
        repo::menu::insert_option(
            &mut *tx,
            &NewOption {
                id: OptionId::generate(),
                organization_id: who.organization_id.clone(),
                outlet_id: who.outlet_id.clone(),
                group_id: id.clone(),
                name: name.clone(),
                price_delta: *delta,
                is_default: *is_default,
                sort_order: *sort,
                now,
            },
        )
        .await
        .map_err(name_taken)?;
    }
    let mut e = staff_audit(
        who,
        now,
        "menu.option_group_changed",
        ("option_group", id.to_string()),
    );
    e.after = Some(serde_json::json!({ "name": spec.name, "options": spec.options.len() }));
    repo::audit::append(&mut tx, &e).await?;
    tx.commit().await?;
    publish_menu(s, who, MenuChangeKind::OptionGroup, id.as_str());
    group_view(s, who, &id).await
}

/// `PUT /api/admin/option-groups/{id}`: full replacement of the option list.
pub async fn replace_option_group(
    s: &AppState,
    who: &StaffSession,
    id: &OptionGroupId,
    req: OptionGroupInput,
) -> Result<OptionGroupView, AppError> {
    require_role(who, MANAGERS, permission::MENU_EDIT)?;
    let spec = validate_group(&req)?;
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let group = repo::menu::get_option_group(&mut *tx, &who.outlet_id, id)
        .await?
        .filter(|g| g.archived_at.is_none())
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    let existing = repo::menu::options_of_group(&mut *tx, &who.outlet_id, id).await?;
    let existing_ids: HashSet<&OptionId> = existing.iter().map(|o| &o.id).collect();
    if spec
        .options
        .iter()
        .any(|o| o.0.as_ref().is_some_and(|oid| !existing_ids.contains(oid)))
    {
        return Err(AppError::field(
            "options",
            "invalid",
            "Ada pilihan yang bukan milik grup ini. Muat ulang halaman lalu coba lagi.",
        ));
    }
    let kept: HashSet<&OptionId> = spec.options.iter().filter_map(|o| o.0.as_ref()).collect();
    for o in existing.iter().filter(|o| !kept.contains(&o.id)) {
        repo::menu::archive_option(&mut *tx, &who.outlet_id, &o.id, now).await?;
    }
    // Two passes so options can swap names without tripping the live-name index. The
    // temporary name must fit the 30-char DDL limit: "~" plus 29 chars of the option uuid.
    for (oid, _, delta, is_default, sort) in &spec.options {
        if let Some(oid) = oid {
            let temp = format!("~{}", oid.as_str().get(..29).unwrap_or(oid.as_str()));
            repo::menu::update_option(
                &mut *tx,
                &who.outlet_id,
                oid,
                &temp,
                *delta,
                *is_default,
                *sort,
                now,
            )
            .await?;
        }
    }
    for (oid, name, delta, is_default, sort) in &spec.options {
        match oid {
            Some(oid) => {
                repo::menu::update_option(
                    &mut *tx,
                    &who.outlet_id,
                    oid,
                    name,
                    *delta,
                    *is_default,
                    *sort,
                    now,
                )
                .await
                .map_err(name_taken)?;
            }
            None => {
                repo::menu::insert_option(
                    &mut *tx,
                    &NewOption {
                        id: OptionId::generate(),
                        organization_id: who.organization_id.clone(),
                        outlet_id: who.outlet_id.clone(),
                        group_id: id.clone(),
                        name: name.clone(),
                        price_delta: *delta,
                        is_default: *is_default,
                        sort_order: *sort,
                        now,
                    },
                )
                .await
                .map_err(name_taken)?;
            }
        }
    }
    let sort_order = req.sort_order.unwrap_or(group.sort_order);
    repo::menu::update_option_group(
        &mut *tx,
        &who.outlet_id,
        id,
        &spec.name,
        spec.min_select,
        spec.max_select,
        sort_order,
        now,
    )
    .await
    .map_err(name_taken)?;
    let mut e = staff_audit(
        who,
        now,
        "menu.option_group_changed",
        ("option_group", id.to_string()),
    );
    e.before = Some(serde_json::json!({
        "name": group.name, "min": group.min_select, "max": group.max_select, "options": existing.len(),
    }));
    e.after = Some(serde_json::json!({
        "name": spec.name, "min": spec.min_select, "max": spec.max_select, "options": spec.options.len(),
    }));
    repo::audit::append(&mut tx, &e).await?;
    tx.commit().await?;
    publish_menu(s, who, MenuChangeKind::OptionGroup, id.as_str());
    group_view(s, who, id).await
}

/// `DELETE /api/admin/option-groups/{id}`: archive and detach from items.
pub async fn archive_option_group(
    s: &AppState,
    who: &StaffSession,
    id: &OptionGroupId,
) -> Result<(), AppError> {
    require_role(who, MANAGERS, permission::MENU_EDIT)?;
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let group = repo::menu::get_option_group(&mut *tx, &who.outlet_id, id)
        .await?
        .filter(|g| g.archived_at.is_none())
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    repo::menu::archive_option_group(&mut *tx, &who.outlet_id, id, now).await?;
    let detached = repo::menu::unlink_group(&mut *tx, &who.outlet_id, id).await?;
    let mut e = staff_audit(
        who,
        now,
        "menu.option_group_changed",
        ("option_group", id.to_string()),
    );
    e.before = Some(serde_json::json!({ "name": group.name }));
    e.after = Some(serde_json::json!({ "archived": true, "detached_items": detached }));
    repo::audit::append(&mut tx, &e).await?;
    tx.commit().await?;
    publish_menu(s, who, MenuChangeKind::OptionGroup, id.as_str());
    Ok(())
}
