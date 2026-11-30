//! `categories`, `menu_items`, `option_groups`, `options`, `menu_item_option_groups`.

use sqlx::{SqliteConnection, SqliteExecutor};

use crate::domain::{CategoryId, MenuItemId, OptionGroupId, OptionId, OrganizationId, OutletId};

/// `categories` row.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct CategoryRow {
    /// Id.
    pub id: CategoryId,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Name.
    pub name: String,
    /// Display order.
    pub sort_order: i64,
    /// Archived (soft delete).
    pub archived_at: Option<i64>,
    /// Created (ms).
    pub created_at: i64,
    /// Updated (ms).
    pub updated_at: i64,
}

/// `menu_items` row.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct MenuItemRow {
    /// Id.
    pub id: MenuItemId,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Category.
    pub category_id: CategoryId,
    /// Name.
    pub name: String,
    /// Description.
    pub description: Option<String>,
    /// Price in rupiah.
    pub price: i64,
    /// `<uuid>.jpg` detail rendition.
    pub photo_path: Option<String>,
    /// `<uuid>.jpg` thumbnail rendition.
    pub photo_thumb_path: Option<String>,
    /// Estimated minutes.
    pub prep_minutes: Option<i64>,
    /// "Ada" (true) or "Habis".
    pub is_available: bool,
    /// When `is_available` last changed (new-day "masih Habis sejak kemarin" reminder, 03 S4).
    pub availability_changed_at: i64,
    /// Display order within the category.
    pub sort_order: i64,
    /// Archived (soft delete).
    pub archived_at: Option<i64>,
    /// Created (ms).
    pub created_at: i64,
    /// Updated (ms).
    pub updated_at: i64,
}

/// `option_groups` row.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct OptionGroupRow {
    /// Id.
    pub id: OptionGroupId,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Name ("Level pedas").
    pub name: String,
    /// Minimum selections.
    pub min_select: i64,
    /// Maximum selections.
    pub max_select: i64,
    /// Display order.
    pub sort_order: i64,
    /// Archived (soft delete).
    pub archived_at: Option<i64>,
    /// Created (ms).
    pub created_at: i64,
    /// Updated (ms).
    pub updated_at: i64,
}

/// `options` row.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct OptionRow {
    /// Id.
    pub id: OptionId,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Group.
    pub group_id: OptionGroupId,
    /// Name ("Level 2").
    pub name: String,
    /// Extra price in rupiah.
    pub price_delta: i64,
    /// Pre-selected.
    pub is_default: bool,
    /// Available.
    pub is_available: bool,
    /// Display order.
    pub sort_order: i64,
    /// Archived (soft delete).
    pub archived_at: Option<i64>,
    /// Created (ms).
    pub created_at: i64,
    /// Updated (ms).
    pub updated_at: i64,
}

/// `menu_item_option_groups` row.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct MenuItemOptionGroupRow {
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Item.
    pub menu_item_id: MenuItemId,
    /// Group.
    pub option_group_id: OptionGroupId,
    /// Display order of the group on the item.
    pub sort_order: i64,
}

/// Every live menu row of an outlet, read in one read transaction.
#[derive(Debug, Clone, Default)]
pub struct MenuRows {
    /// Live categories by `sort_order`.
    pub categories: Vec<CategoryRow>,
    /// Live items by category and `sort_order` (sold-out items included).
    pub items: Vec<MenuItemRow>,
    /// Live option groups.
    pub groups: Vec<OptionGroupRow>,
    /// Live options by group and `sort_order`.
    pub options: Vec<OptionRow>,
    /// Item-group links by item and `sort_order`.
    pub links: Vec<MenuItemOptionGroupRow>,
}

/// Values for a new category.
#[derive(Debug, Clone)]
pub struct NewCategory {
    /// Id.
    pub id: CategoryId,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Name.
    pub name: String,
    /// Display order.
    pub sort_order: i64,
    /// Created (ms).
    pub now: i64,
}

/// Values for a new menu item.
#[derive(Debug, Clone)]
pub struct NewMenuItem {
    /// Id.
    pub id: MenuItemId,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Category.
    pub category_id: CategoryId,
    /// Name.
    pub name: String,
    /// Description.
    pub description: Option<String>,
    /// Price.
    pub price: i64,
    /// Estimated minutes.
    pub prep_minutes: Option<i64>,
    /// Available.
    pub is_available: bool,
    /// Display order.
    pub sort_order: i64,
    /// Created (ms).
    pub now: i64,
}

/// Values for a new option group.
#[derive(Debug, Clone)]
pub struct NewOptionGroup {
    /// Id.
    pub id: OptionGroupId,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Name.
    pub name: String,
    /// Minimum selections.
    pub min_select: i64,
    /// Maximum selections.
    pub max_select: i64,
    /// Display order.
    pub sort_order: i64,
    /// Created (ms).
    pub now: i64,
}

/// Values for a new option.
#[derive(Debug, Clone)]
pub struct NewOption {
    /// Id.
    pub id: OptionId,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Group.
    pub group_id: OptionGroupId,
    /// Name.
    pub name: String,
    /// Extra price.
    pub price_delta: i64,
    /// Pre-selected.
    pub is_default: bool,
    /// Display order.
    pub sort_order: i64,
    /// Created (ms).
    pub now: i64,
}

macro_rules! item_select {
    ($tail:literal) => {
        concat!(
            "SELECT id, organization_id, outlet_id, category_id, name, description, price, photo_path,
                    photo_thumb_path, prep_minutes, is_available, availability_changed_at, sort_order, archived_at,
                    created_at, updated_at
             FROM menu_items ",
            $tail
        )
    };
}

macro_rules! option_select {
    ($tail:literal) => {
        concat!(
            "SELECT id, organization_id, outlet_id, group_id, name, price_delta, is_default, is_available,
                    sort_order, archived_at, created_at, updated_at
             FROM options ",
            $tail
        )
    };
}

macro_rules! group_select {
    ($tail:literal) => {
        concat!(
            "SELECT id, organization_id, outlet_id, name, min_select, max_select, sort_order, archived_at,
                    created_at, updated_at
             FROM option_groups ",
            $tail
        )
    };
}

macro_rules! category_select {
    ($tail:literal) => {
        concat!(
            "SELECT id, organization_id, outlet_id, name, sort_order, archived_at, created_at, updated_at
             FROM categories ",
            $tail
        )
    };
}

/// Every live (not archived) menu row of an outlet. Pass a read transaction for one
/// consistent snapshot.
pub async fn snapshot_rows(
    conn: &mut SqliteConnection,
    outlet: &OutletId,
) -> sqlx::Result<MenuRows> {
    let categories = sqlx::query_as(category_select!(
        "WHERE outlet_id = ?1 AND archived_at IS NULL ORDER BY sort_order, name"
    ))
    .bind(outlet)
    .fetch_all(&mut *conn)
    .await?;
    let items = sqlx::query_as(item_select!(
        "WHERE outlet_id = ?1 AND archived_at IS NULL ORDER BY category_id, sort_order, name"
    ))
    .bind(outlet)
    .fetch_all(&mut *conn)
    .await?;
    let groups = sqlx::query_as(group_select!(
        "WHERE outlet_id = ?1 AND archived_at IS NULL ORDER BY sort_order, name"
    ))
    .bind(outlet)
    .fetch_all(&mut *conn)
    .await?;
    let options = sqlx::query_as(option_select!(
        "WHERE outlet_id = ?1 AND archived_at IS NULL ORDER BY group_id, sort_order, name"
    ))
    .bind(outlet)
    .fetch_all(&mut *conn)
    .await?;
    let links = sqlx::query_as(
        "SELECT organization_id, outlet_id, menu_item_id, option_group_id, sort_order
         FROM menu_item_option_groups WHERE outlet_id = ?1 ORDER BY menu_item_id, sort_order",
    )
    .bind(outlet)
    .fetch_all(&mut *conn)
    .await?;
    Ok(MenuRows {
        categories,
        items,
        groups,
        options,
        links,
    })
}

/// Items of an outlet by id list (`json_ids` from `repo::json_list`), archived included.
pub async fn items_by_ids<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    json_ids: &str,
) -> sqlx::Result<Vec<MenuItemRow>> {
    sqlx::query_as(item_select!(
        "WHERE outlet_id = ?1 AND id IN (SELECT value FROM json_each(?2))"
    ))
    .bind(outlet)
    .bind(json_ids)
    .fetch_all(exec)
    .await
}

/// Options of an outlet by id list, archived included.
pub async fn options_by_ids<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    json_ids: &str,
) -> sqlx::Result<Vec<OptionRow>> {
    sqlx::query_as(option_select!(
        "WHERE outlet_id = ?1 AND id IN (SELECT value FROM json_each(?2))"
    ))
    .bind(outlet)
    .bind(json_ids)
    .fetch_all(exec)
    .await
}

/// Live option groups linked to the given items, with their links.
pub async fn groups_for_items(
    conn: &mut SqliteConnection,
    outlet: &OutletId,
    json_item_ids: &str,
) -> sqlx::Result<(Vec<MenuItemOptionGroupRow>, Vec<OptionGroupRow>)> {
    let links = sqlx::query_as(
        "SELECT organization_id, outlet_id, menu_item_id, option_group_id, sort_order
         FROM menu_item_option_groups
         WHERE outlet_id = ?1 AND menu_item_id IN (SELECT value FROM json_each(?2))
         ORDER BY menu_item_id, sort_order",
    )
    .bind(outlet)
    .bind(json_item_ids)
    .fetch_all(&mut *conn)
    .await?;
    let groups = sqlx::query_as(group_select!(
        "WHERE outlet_id = ?1 AND archived_at IS NULL AND id IN (
             SELECT option_group_id FROM menu_item_option_groups
             WHERE outlet_id = ?1 AND menu_item_id IN (SELECT value FROM json_each(?2)))"
    ))
    .bind(outlet)
    .bind(json_item_ids)
    .fetch_all(&mut *conn)
    .await?;
    Ok((links, groups))
}

/// `max(updated_at)` over the outlet's menu rows, as a string (`"0"` for an empty menu).
pub async fn menu_version<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
) -> sqlx::Result<String> {
    let v: Option<i64> = sqlx::query_scalar(
        "SELECT max(v) FROM (
             SELECT max(updated_at) AS v FROM categories WHERE outlet_id = ?1
             UNION ALL SELECT max(updated_at) FROM menu_items WHERE outlet_id = ?1
             UNION ALL SELECT max(updated_at) FROM option_groups WHERE outlet_id = ?1
             UNION ALL SELECT max(updated_at) FROM options WHERE outlet_id = ?1)",
    )
    .bind(outlet)
    .fetch_one(exec)
    .await?;
    Ok(v.unwrap_or(0).to_string())
}

/// Inserts a category (NAME_TAKEN on a unique violation).
pub async fn insert_category<'e, E: SqliteExecutor<'e>>(
    exec: E,
    c: &NewCategory,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO categories (id, organization_id, outlet_id, name, sort_order, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
    )
    .bind(&c.id)
    .bind(&c.organization_id)
    .bind(&c.outlet_id)
    .bind(&c.name)
    .bind(c.sort_order)
    .bind(c.now)
    .execute(exec)
    .await?;
    Ok(())
}

/// Live categories with their live item counts, by `sort_order`.
pub async fn list_categories<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
) -> sqlx::Result<Vec<(CategoryRow, i64)>> {
    #[derive(sqlx::FromRow)]
    struct WithCount {
        #[sqlx(flatten)]
        row: CategoryRow,
        item_count: i64,
    }
    let rows: Vec<WithCount> = sqlx::query_as(
        "SELECT c.id, c.organization_id, c.outlet_id, c.name, c.sort_order, c.archived_at, c.created_at,
                c.updated_at,
                (SELECT count(*) FROM menu_items m WHERE m.category_id = c.id AND m.archived_at IS NULL)
                    AS item_count
         FROM categories c WHERE c.outlet_id = ?1 AND c.archived_at IS NULL
         ORDER BY c.sort_order, c.name",
    )
    .bind(outlet)
    .fetch_all(exec)
    .await?;
    Ok(rows.into_iter().map(|r| (r.row, r.item_count)).collect())
}

/// Category by id within an outlet.
pub async fn get_category<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &CategoryId,
) -> sqlx::Result<Option<CategoryRow>> {
    sqlx::query_as(category_select!("WHERE outlet_id = ?1 AND id = ?2"))
        .bind(outlet)
        .bind(id)
        .fetch_optional(exec)
        .await
}

/// Renames or reorders a category; returns rows affected.
pub async fn update_category<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &CategoryId,
    name: &str,
    sort_order: i64,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE categories SET name = ?3, sort_order = ?4, updated_at = ?5
         WHERE outlet_id = ?1 AND id = ?2 AND archived_at IS NULL",
    )
    .bind(outlet)
    .bind(id)
    .bind(name)
    .bind(sort_order)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Archives a category; returns rows affected.
pub async fn archive_category<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &CategoryId,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE categories SET archived_at = ?3, updated_at = ?3
         WHERE outlet_id = ?1 AND id = ?2 AND archived_at IS NULL",
    )
    .bind(outlet)
    .bind(id)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Sets `sort_order` of one category (call once per id inside a transaction).
pub async fn set_category_sort<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &CategoryId,
    sort_order: i64,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE categories SET sort_order = ?3, updated_at = ?4 WHERE outlet_id = ?1 AND id = ?2",
    )
    .bind(outlet)
    .bind(id)
    .bind(sort_order)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Inserts a menu item (NAME_TAKEN on a unique violation).
pub async fn insert_item<'e, E: SqliteExecutor<'e>>(exec: E, m: &NewMenuItem) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO menu_items (id, organization_id, outlet_id, category_id, name, description, price,
                                 prep_minutes, is_available, availability_changed_at, sort_order,
                                 created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?11, ?10, ?11, ?11)",
    )
    .bind(&m.id)
    .bind(&m.organization_id)
    .bind(&m.outlet_id)
    .bind(&m.category_id)
    .bind(&m.name)
    .bind(&m.description)
    .bind(m.price)
    .bind(m.prep_minutes)
    .bind(m.is_available)
    .bind(m.sort_order)
    .bind(m.now)
    .execute(exec)
    .await?;
    Ok(())
}

/// Item by id within an outlet (archived included).
pub async fn get_item<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &MenuItemId,
) -> sqlx::Result<Option<MenuItemRow>> {
    sqlx::query_as(item_select!("WHERE outlet_id = ?1 AND id = ?2"))
        .bind(outlet)
        .bind(id)
        .fetch_optional(exec)
        .await
}

/// Live item by exact name (seed checks and test fixtures).
pub async fn item_by_name<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    name: &str,
) -> sqlx::Result<Option<MenuItemRow>> {
    sqlx::query_as(item_select!(
        "WHERE outlet_id = ?1 AND name = ?2 AND archived_at IS NULL"
    ))
    .bind(outlet)
    .bind(name)
    .fetch_optional(exec)
    .await
}

/// Every item of an outlet (admin list), archived ones last.
pub async fn list_items<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
) -> sqlx::Result<Vec<MenuItemRow>> {
    sqlx::query_as(item_select!(
        "WHERE outlet_id = ?1 ORDER BY archived_at IS NOT NULL, category_id, sort_order, name"
    ))
    .bind(outlet)
    .fetch_all(exec)
    .await
}

/// Writes every editable column of an item from an already validated row.
pub async fn update_item<'e, E: SqliteExecutor<'e>>(
    exec: E,
    row: &MenuItemRow,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE menu_items SET category_id = ?3, name = ?4, description = ?5, price = ?6,
                prep_minutes = ?7, sort_order = ?8, updated_at = ?9
         WHERE outlet_id = ?1 AND id = ?2",
    )
    .bind(&row.outlet_id)
    .bind(&row.id)
    .bind(&row.category_id)
    .bind(&row.name)
    .bind(&row.description)
    .bind(row.price)
    .bind(row.prep_minutes)
    .bind(row.sort_order)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// "Ada" / "Habis"; returns rows affected. `availability_changed_at` moves only when the value
/// actually changes (BUILD_SPEC 4.2 `set_item_availability`).
pub async fn set_item_available<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &MenuItemId,
    available: bool,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE menu_items
         SET availability_changed_at = CASE WHEN is_available <> ?3 THEN ?4 ELSE availability_changed_at END,
             is_available = ?3, updated_at = ?4
         WHERE outlet_id = ?1 AND id = ?2",
    )
    .bind(outlet)
    .bind(id)
    .bind(available)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Sets or clears both photo renditions; returns rows affected.
pub async fn set_item_photo<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &MenuItemId,
    photo: Option<(&str, &str)>,
    now: i64,
) -> sqlx::Result<u64> {
    let (detail, thumb) = match photo {
        Some((d, t)) => (Some(d), Some(t)),
        None => (None, None),
    };
    let res = sqlx::query(
        "UPDATE menu_items SET photo_path = ?3, photo_thumb_path = ?4, updated_at = ?5
         WHERE outlet_id = ?1 AND id = ?2",
    )
    .bind(outlet)
    .bind(id)
    .bind(detail)
    .bind(thumb)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Sets `sort_order` of one item.
pub async fn set_item_sort<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &MenuItemId,
    sort_order: i64,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE menu_items SET sort_order = ?3, updated_at = ?4 WHERE outlet_id = ?1 AND id = ?2",
    )
    .bind(outlet)
    .bind(id)
    .bind(sort_order)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Soft-deletes an item (`03` S5: archive with undo); returns rows affected.
pub async fn archive_item<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &MenuItemId,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE menu_items SET archived_at = ?3, updated_at = ?3
         WHERE outlet_id = ?1 AND id = ?2 AND archived_at IS NULL",
    )
    .bind(outlet)
    .bind(id)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Restores an archived item (NAME_TAKEN on a unique violation); returns rows affected.
pub async fn restore_item<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &MenuItemId,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE menu_items SET archived_at = NULL, updated_at = ?3
         WHERE outlet_id = ?1 AND id = ?2 AND archived_at IS NOT NULL",
    )
    .bind(outlet)
    .bind(id)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Inserts an option group (NAME_TAKEN on a unique violation).
pub async fn insert_option_group<'e, E: SqliteExecutor<'e>>(
    exec: E,
    g: &NewOptionGroup,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO option_groups (id, organization_id, outlet_id, name, min_select, max_select,
                                    sort_order, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
    )
    .bind(&g.id)
    .bind(&g.organization_id)
    .bind(&g.outlet_id)
    .bind(&g.name)
    .bind(g.min_select)
    .bind(g.max_select)
    .bind(g.sort_order)
    .bind(g.now)
    .execute(exec)
    .await?;
    Ok(())
}

/// Option group by id within an outlet.
pub async fn get_option_group<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &OptionGroupId,
) -> sqlx::Result<Option<OptionGroupRow>> {
    sqlx::query_as(group_select!("WHERE outlet_id = ?1 AND id = ?2"))
        .bind(outlet)
        .bind(id)
        .fetch_optional(exec)
        .await
}

/// Inserts an option.
pub async fn insert_option<'e, E: SqliteExecutor<'e>>(exec: E, o: &NewOption) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO options (id, organization_id, outlet_id, group_id, name, price_delta, is_default,
                              sort_order, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)",
    )
    .bind(&o.id)
    .bind(&o.organization_id)
    .bind(&o.outlet_id)
    .bind(&o.group_id)
    .bind(&o.name)
    .bind(o.price_delta)
    .bind(o.is_default)
    .bind(o.sort_order)
    .bind(o.now)
    .execute(exec)
    .await?;
    Ok(())
}

/// Option by id within an outlet.
pub async fn get_option<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &OptionId,
) -> sqlx::Result<Option<OptionRow>> {
    sqlx::query_as(option_select!("WHERE outlet_id = ?1 AND id = ?2"))
        .bind(outlet)
        .bind(id)
        .fetch_optional(exec)
        .await
}

/// "Ada" / "Habis" for an option; returns rows affected.
pub async fn set_option_available<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &OptionId,
    available: bool,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE options SET is_available = ?3, updated_at = ?4 WHERE outlet_id = ?1 AND id = ?2",
    )
    .bind(outlet)
    .bind(id)
    .bind(available)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Links an option group to an item at a position.
pub async fn link_item_group<'e, E: SqliteExecutor<'e>>(
    exec: E,
    organization_id: &OrganizationId,
    outlet: &OutletId,
    item: &MenuItemId,
    group: &OptionGroupId,
    sort_order: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO menu_item_option_groups (organization_id, outlet_id, menu_item_id, option_group_id, sort_order)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (menu_item_id, option_group_id) DO UPDATE SET sort_order = excluded.sort_order",
    )
    .bind(organization_id)
    .bind(outlet)
    .bind(item)
    .bind(group)
    .bind(sort_order)
    .execute(exec)
    .await?;
    Ok(())
}

/// Removes every group link of an item (before re-linking in the same transaction).
pub async fn unlink_item_groups<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    item: &MenuItemId,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "DELETE FROM menu_item_option_groups WHERE outlet_id = ?1 AND menu_item_id = ?2",
    )
    .bind(outlet)
    .bind(item)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Option groups of an outlet by id list, archived included (quote: tells a removed group
/// from a foreign one).
pub async fn option_groups_by_ids<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    json_ids: &str,
) -> sqlx::Result<Vec<OptionGroupRow>> {
    sqlx::query_as(group_select!(
        "WHERE outlet_id = ?1 AND id IN (SELECT value FROM json_each(?2))"
    ))
    .bind(outlet)
    .bind(json_ids)
    .fetch_all(exec)
    .await
}

/// Live option groups of an outlet by `sort_order`.
pub async fn list_option_groups<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
) -> sqlx::Result<Vec<OptionGroupRow>> {
    sqlx::query_as(group_select!(
        "WHERE outlet_id = ?1 AND archived_at IS NULL ORDER BY sort_order, name"
    ))
    .bind(outlet)
    .fetch_all(exec)
    .await
}

/// Live options of one group by `sort_order`.
pub async fn options_of_group<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    group: &OptionGroupId,
) -> sqlx::Result<Vec<OptionRow>> {
    sqlx::query_as(option_select!(
        "WHERE outlet_id = ?1 AND group_id = ?2 AND archived_at IS NULL ORDER BY sort_order, name"
    ))
    .bind(outlet)
    .bind(group)
    .fetch_all(exec)
    .await
}

/// Every item-group link of an outlet, by item then position.
pub async fn links_for_outlet<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
) -> sqlx::Result<Vec<MenuItemOptionGroupRow>> {
    sqlx::query_as(
        "SELECT organization_id, outlet_id, menu_item_id, option_group_id, sort_order
         FROM menu_item_option_groups WHERE outlet_id = ?1 ORDER BY menu_item_id, sort_order",
    )
    .bind(outlet)
    .fetch_all(exec)
    .await
}

/// Links of one item, by position.
pub async fn links_for_item<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    item: &MenuItemId,
) -> sqlx::Result<Vec<MenuItemOptionGroupRow>> {
    sqlx::query_as(
        "SELECT organization_id, outlet_id, menu_item_id, option_group_id, sort_order
         FROM menu_item_option_groups WHERE outlet_id = ?1 AND menu_item_id = ?2 ORDER BY sort_order",
    )
    .bind(outlet)
    .bind(item)
    .fetch_all(exec)
    .await
}

/// Next free `sort_order` among live categories (0 for the first).
pub async fn next_category_sort<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT COALESCE(max(sort_order) + 1, 0) FROM categories
         WHERE outlet_id = ?1 AND archived_at IS NULL",
    )
    .bind(outlet)
    .fetch_one(exec)
    .await
}

/// Next free `sort_order` among the live items of a category.
pub async fn next_item_sort<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    category: &CategoryId,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT COALESCE(max(sort_order) + 1, 0) FROM menu_items
         WHERE outlet_id = ?1 AND category_id = ?2 AND archived_at IS NULL",
    )
    .bind(outlet)
    .bind(category)
    .fetch_one(exec)
    .await
}

/// Next free `sort_order` among live option groups.
pub async fn next_group_sort<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT COALESCE(max(sort_order) + 1, 0) FROM option_groups
         WHERE outlet_id = ?1 AND archived_at IS NULL",
    )
    .bind(outlet)
    .fetch_one(exec)
    .await
}

/// Live items of one category by `sort_order`.
pub async fn items_in_category<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    category: &CategoryId,
) -> sqlx::Result<Vec<MenuItemRow>> {
    sqlx::query_as(item_select!(
        "WHERE outlet_id = ?1 AND category_id = ?2 AND archived_at IS NULL ORDER BY sort_order, name"
    ))
    .bind(outlet)
    .bind(category)
    .fetch_all(exec)
    .await
}

/// Ids of live items marked "Habis".
pub async fn sold_out_item_ids<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
) -> sqlx::Result<Vec<MenuItemId>> {
    sqlx::query_scalar(
        "SELECT id FROM menu_items
         WHERE outlet_id = ?1 AND archived_at IS NULL AND is_available = 0
         ORDER BY sort_order, name",
    )
    .bind(outlet)
    .fetch_all(exec)
    .await
}

/// Renames an option group and changes its bounds; returns rows affected.
#[expect(clippy::too_many_arguments, reason = "one argument per stored column")]
pub async fn update_option_group<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &OptionGroupId,
    name: &str,
    min_select: i64,
    max_select: i64,
    sort_order: i64,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE option_groups SET name = ?3, min_select = ?4, max_select = ?5, sort_order = ?6,
                updated_at = ?7
         WHERE outlet_id = ?1 AND id = ?2 AND archived_at IS NULL",
    )
    .bind(outlet)
    .bind(id)
    .bind(name)
    .bind(min_select)
    .bind(max_select)
    .bind(sort_order)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Archives an option group; returns rows affected.
pub async fn archive_option_group<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &OptionGroupId,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE option_groups SET archived_at = ?3, updated_at = ?3
         WHERE outlet_id = ?1 AND id = ?2 AND archived_at IS NULL",
    )
    .bind(outlet)
    .bind(id)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Detaches an option group from every item.
pub async fn unlink_group<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    group: &OptionGroupId,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "DELETE FROM menu_item_option_groups WHERE outlet_id = ?1 AND option_group_id = ?2",
    )
    .bind(outlet)
    .bind(group)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Writes name, price delta, default flag and position of a live option.
#[expect(clippy::too_many_arguments, reason = "one argument per stored column")]
pub async fn update_option<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &OptionId,
    name: &str,
    price_delta: i64,
    is_default: bool,
    sort_order: i64,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE options SET name = ?3, price_delta = ?4, is_default = ?5, sort_order = ?6,
                updated_at = ?7
         WHERE outlet_id = ?1 AND id = ?2 AND archived_at IS NULL",
    )
    .bind(outlet)
    .bind(id)
    .bind(name)
    .bind(price_delta)
    .bind(is_default)
    .bind(sort_order)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Archives an option; returns rows affected.
pub async fn archive_option<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &OptionId,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE options SET archived_at = ?3, updated_at = ?3
         WHERE outlet_id = ?1 AND id = ?2 AND archived_at IS NULL",
    )
    .bind(outlet)
    .bind(id)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}
