//! `dining_tables`, `dining_table_token_history`.

use sqlx::{SqliteConnection, SqliteExecutor};

use crate::domain::{OrganizationId, OutletId, TableId};

/// `dining_tables` row.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct DiningTableRow {
    /// Id.
    pub id: TableId,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Table number (1 to 999).
    pub number: i64,
    /// Label ("Meja 5").
    pub label: String,
    /// 16-char QR token.
    pub qr_token: String,
    /// When the token was issued.
    pub qr_token_rotated_at: i64,
    /// Active table.
    pub is_active: bool,
    /// Created (ms).
    pub created_at: i64,
    /// Updated (ms).
    pub updated_at: i64,
}

/// `dining_table_token_history` row (revoked tokens answer 410 with the table picker).
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct TableTokenHistoryRow {
    /// The revoked token.
    pub qr_token: String,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Table it belonged to.
    pub table_id: TableId,
    /// When it was revoked.
    pub revoked_at: i64,
}

/// Values for a new table.
#[derive(Debug, Clone)]
pub struct NewTable {
    /// Id.
    pub id: TableId,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Number.
    pub number: i64,
    /// Label.
    pub label: String,
    /// QR token (`codes::table_token`).
    pub qr_token: String,
    /// Created (ms).
    pub now: i64,
}

macro_rules! table_select {
    ($tail:literal) => {
        concat!(
            "SELECT id, organization_id, outlet_id, number, label, qr_token, qr_token_rotated_at,
                    is_active, created_at, updated_at
             FROM dining_tables ",
            $tail
        )
    };
}

/// Inserts a table (TABLE_NUMBER_TAKEN on a unique violation of the active number).
pub async fn insert<'e, E: SqliteExecutor<'e>>(exec: E, t: &NewTable) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO dining_tables (id, organization_id, outlet_id, number, label, qr_token,
                                    qr_token_rotated_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?7)",
    )
    .bind(&t.id)
    .bind(&t.organization_id)
    .bind(&t.outlet_id)
    .bind(t.number)
    .bind(&t.label)
    .bind(&t.qr_token)
    .bind(t.now)
    .execute(exec)
    .await?;
    Ok(())
}

/// Active table by QR token.
pub async fn get_active_by_token<'e, E: SqliteExecutor<'e>>(
    exec: E,
    token: &str,
) -> sqlx::Result<Option<DiningTableRow>> {
    sqlx::query_as(table_select!("WHERE qr_token = ?1 AND is_active = 1"))
        .bind(token)
        .fetch_optional(exec)
        .await
}

/// Table by its current QR token, active or not (an inactive table's token answers 410
/// TABLE_INACTIVE, BUILD_SPEC 4.2 `menu_for_table`).
pub async fn get_by_token<'e, E: SqliteExecutor<'e>>(
    exec: E,
    token: &str,
) -> sqlx::Result<Option<DiningTableRow>> {
    sqlx::query_as(table_select!("WHERE qr_token = ?1"))
        .bind(token)
        .fetch_optional(exec)
        .await
}

/// Active table by number within an outlet.
pub async fn get_active_by_number<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    number: i64,
) -> sqlx::Result<Option<DiningTableRow>> {
    sqlx::query_as(table_select!(
        "WHERE outlet_id = ?1 AND number = ?2 AND is_active = 1"
    ))
    .bind(outlet)
    .bind(number)
    .fetch_optional(exec)
    .await
}

/// Table by id within an outlet (staff scoping, 06 SEC-37).
pub async fn get<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &TableId,
) -> sqlx::Result<Option<DiningTableRow>> {
    sqlx::query_as(table_select!("WHERE outlet_id = ?1 AND id = ?2"))
        .bind(outlet)
        .bind(id)
        .fetch_optional(exec)
        .await
}

/// `(outlet, table)` of a revoked token, for the 410 page.
pub async fn revoked_token<'e, E: SqliteExecutor<'e>>(
    exec: E,
    token: &str,
) -> sqlx::Result<Option<(OutletId, TableId)>> {
    sqlx::query_as("SELECT outlet_id, table_id FROM dining_table_token_history WHERE qr_token = ?1")
        .bind(token)
        .fetch_optional(exec)
        .await
}

/// `true` when a QR token of the table was revoked (regenerated) at or after `since` (ms): a
/// table order created at `since` was placed with a token that no longer reaches the table
/// (06 SEC-04). A table never regenerated has no history row, so it answers `false`.
pub async fn revoked_since<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    table: &TableId,
    since: i64,
) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM dining_table_token_history
                        WHERE outlet_id = ?1 AND table_id = ?2 AND revoked_at >= ?3)",
    )
    .bind(outlet)
    .bind(table)
    .bind(since)
    .fetch_one(exec)
    .await
}

/// Every table of an outlet by number (inactive included; services filter).
pub async fn list<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
) -> sqlx::Result<Vec<DiningTableRow>> {
    sqlx::query_as(table_select!(
        "WHERE outlet_id = ?1 ORDER BY number, created_at"
    ))
    .bind(outlet)
    .fetch_all(exec)
    .await
}

/// Updates number and label; returns rows affected.
pub async fn update<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &TableId,
    number: i64,
    label: &str,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE dining_tables SET number = ?3, label = ?4, updated_at = ?5
         WHERE outlet_id = ?1 AND id = ?2",
    )
    .bind(outlet)
    .bind(id)
    .bind(number)
    .bind(label)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Activates or deactivates a table; returns rows affected.
pub async fn set_active<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &TableId,
    active: bool,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE dining_tables SET is_active = ?3, updated_at = ?4 WHERE outlet_id = ?1 AND id = ?2",
    )
    .bind(outlet)
    .bind(id)
    .bind(active)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Moves the current token to the history and stores `new_token` (old printed cards stop
/// working at once, 06 SEC-04). Returns rows affected by the update.
pub async fn rotate_token(
    conn: &mut SqliteConnection,
    outlet: &OutletId,
    table: &TableId,
    new_token: &str,
    now: i64,
) -> sqlx::Result<u64> {
    sqlx::query(
        "INSERT INTO dining_table_token_history (qr_token, organization_id, outlet_id, table_id, revoked_at)
         SELECT qr_token, organization_id, outlet_id, id, ?3 FROM dining_tables
         WHERE outlet_id = ?1 AND id = ?2",
    )
    .bind(outlet)
    .bind(table)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    let res = sqlx::query(
        "UPDATE dining_tables SET qr_token = ?3, qr_token_rotated_at = ?4, updated_at = ?4
         WHERE outlet_id = ?1 AND id = ?2",
    )
    .bind(outlet)
    .bind(table)
    .bind(new_token)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    Ok(res.rows_affected())
}
