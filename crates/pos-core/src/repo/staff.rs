//! `staff`, `login_guard` (rows written by `login_guard.rs`).

use sqlx::SqliteExecutor;

use crate::domain::{OrganizationId, OutletId, Role, StaffId};

/// `staff` row (DDL order). `pin_hash` never leaves the server.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct StaffRow {
    /// Id.
    pub id: StaffId,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Display name (shown to staff only, never on the login page).
    pub display_name: String,
    /// "Kode staf": 3 to 12 of `A-Z0-9`, unique per outlet.
    pub staff_code: String,
    /// Role.
    pub role: Role,
    /// argon2id PHC string (peppered).
    pub pin_hash: String,
    /// Unknown-device failures in the current 24 h window (06 SEC-39).
    pub unknown_failures: i64,
    /// Start of that window.
    pub unknown_failures_window_start: Option<i64>,
    /// Last PIN change.
    pub pin_changed_at: i64,
    /// Active account.
    pub is_active: bool,
    /// Last successful login.
    pub last_login_at: Option<i64>,
    /// Created (ms).
    pub created_at: i64,
    /// Updated (ms).
    pub updated_at: i64,
}

/// `login_guard` row: per (staff, client) reservation counter.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct LoginGuardRow {
    /// Staff.
    pub staff_id: StaffId,
    /// SHA-256 of the known-device token or of the client IP.
    pub client_key: String,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Reserved evaluations (at most 3).
    pub failures: i64,
    /// Lock end.
    pub locked_until: Option<i64>,
    /// Last change.
    pub updated_at: i64,
}

/// Values for a new staff member.
#[derive(Debug, Clone)]
pub struct NewStaff {
    /// Id.
    pub id: StaffId,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Display name.
    pub display_name: String,
    /// Staff code.
    pub staff_code: String,
    /// Role.
    pub role: Role,
    /// argon2id PHC string.
    pub pin_hash: String,
    /// Created (ms).
    pub now: i64,
}

macro_rules! staff_select {
    ($tail:literal) => {
        concat!(
            "SELECT id, organization_id, outlet_id, display_name, staff_code, role, pin_hash,
                    unknown_failures, unknown_failures_window_start, pin_changed_at, is_active,
                    last_login_at, created_at, updated_at
             FROM staff ",
            $tail
        )
    };
}

/// Inserts a staff member (NAME_TAKEN or STAFF_CODE_TAKEN on unique violations).
pub async fn insert<'e, E: SqliteExecutor<'e>>(exec: E, s: &NewStaff) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO staff (id, organization_id, outlet_id, display_name, staff_code, role, pin_hash,
                            pin_changed_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?8)",
    )
    .bind(&s.id)
    .bind(&s.organization_id)
    .bind(&s.outlet_id)
    .bind(&s.display_name)
    .bind(&s.staff_code)
    .bind(s.role)
    .bind(&s.pin_hash)
    .bind(s.now)
    .execute(exec)
    .await?;
    Ok(())
}

/// Staff by id (any outlet; session validation).
pub async fn get<'e, E: SqliteExecutor<'e>>(
    exec: E,
    id: &StaffId,
) -> sqlx::Result<Option<StaffRow>> {
    sqlx::query_as(staff_select!("WHERE id = ?1"))
        .bind(id)
        .fetch_optional(exec)
        .await
}

/// Staff by id within an outlet (06 SEC-37).
pub async fn get_in_outlet<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &StaffId,
) -> sqlx::Result<Option<StaffRow>> {
    sqlx::query_as(staff_select!("WHERE outlet_id = ?1 AND id = ?2"))
        .bind(outlet)
        .bind(id)
        .fetch_optional(exec)
        .await
}

/// Staff by "Kode staf" within an outlet (login).
pub async fn get_by_code<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    code: &str,
) -> sqlx::Result<Option<StaffRow>> {
    sqlx::query_as(staff_select!("WHERE outlet_id = ?1 AND staff_code = ?2"))
        .bind(outlet)
        .bind(code)
        .fetch_optional(exec)
        .await
}

/// Owner accounts with `code` in any outlet, with their outlet's slug (`pesan-mandiri staff
/// reset-pin --owner`, 2.11): the CLI needs `--outlet` when several outlets match.
pub async fn owners_by_code<'e, E: SqliteExecutor<'e>>(
    exec: E,
    code: &str,
) -> sqlx::Result<Vec<(StaffId, String)>> {
    sqlx::query_as(
        "SELECT s.id, o.slug FROM staff s JOIN outlets o ON o.id = s.outlet_id
         WHERE s.staff_code = ?1 AND s.role = 'owner' ORDER BY o.slug",
    )
    .bind(code)
    .fetch_all(exec)
    .await
}

/// Every staff member of an outlet (owner's settings page), active first.
pub async fn list<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
) -> sqlx::Result<Vec<StaffRow>> {
    sqlx::query_as(staff_select!(
        "WHERE outlet_id = ?1 ORDER BY is_active DESC, display_name"
    ))
    .bind(outlet)
    .fetch_all(exec)
    .await
}

/// Writes name, code, role and active flag from an already validated row.
pub async fn update<'e, E: SqliteExecutor<'e>>(
    exec: E,
    row: &StaffRow,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE staff SET display_name = ?3, staff_code = ?4, role = ?5, is_active = ?6, updated_at = ?7
         WHERE outlet_id = ?1 AND id = ?2",
    )
    .bind(&row.outlet_id)
    .bind(&row.id)
    .bind(&row.display_name)
    .bind(&row.staff_code)
    .bind(row.role)
    .bind(row.is_active)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Stores a new PIN hash.
pub async fn set_pin<'e, E: SqliteExecutor<'e>>(
    exec: E,
    id: &StaffId,
    pin_hash: &str,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE staff SET pin_hash = ?2, pin_changed_at = ?3, updated_at = ?3 WHERE id = ?1",
    )
    .bind(id)
    .bind(pin_hash)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Records a successful login.
pub async fn set_last_login<'e, E: SqliteExecutor<'e>>(
    exec: E,
    id: &StaffId,
    now: i64,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE staff SET last_login_at = ?2 WHERE id = ?1")
        .bind(id)
        .bind(now)
        .execute(exec)
        .await?;
    Ok(())
}

/// Active owners of an outlet (LAST_OWNER guard).
pub async fn count_active_owners<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT count(*) FROM staff WHERE outlet_id = ?1 AND role = 'owner' AND is_active = 1",
    )
    .bind(outlet)
    .fetch_one(exec)
    .await
}

/// Owner unlock: clears the unknown-device ceiling (login_guard rows are cleared with
/// `login_guard::clear_staff`).
pub async fn reset_unknown_failures<'e, E: SqliteExecutor<'e>>(
    exec: E,
    id: &StaffId,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE staff SET unknown_failures = 0, unknown_failures_window_start = NULL, updated_at = ?2
         WHERE id = ?1",
    )
    .bind(id)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// The lock end of a (staff, client) pair, if locked at `now`.
pub async fn locked_until<'e, E: SqliteExecutor<'e>>(
    exec: E,
    staff: &StaffId,
    client_key: &str,
    now: i64,
) -> sqlx::Result<Option<i64>> {
    let v: Option<Option<i64>> = sqlx::query_scalar(
        "SELECT locked_until FROM login_guard
         WHERE staff_id = ?1 AND client_key = ?2 AND locked_until > ?3",
    )
    .bind(staff)
    .bind(client_key)
    .bind(now)
    .fetch_optional(exec)
    .await?;
    Ok(v.flatten())
}

/// The latest lock end per staff member of an outlet among locks still running at `now`.
pub async fn lock_ends<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    now: i64,
) -> sqlx::Result<Vec<(StaffId, i64)>> {
    sqlx::query_as(
        "SELECT staff_id, max(locked_until) FROM login_guard
         WHERE outlet_id = ?1 AND locked_until > ?2 GROUP BY staff_id",
    )
    .bind(outlet)
    .bind(now)
    .fetch_all(exec)
    .await
}

/// `true` when a unique violation came from the staff code index (otherwise it was the
/// active display name index).
pub fn is_staff_code_violation(e: &sqlx::Error) -> bool {
    matches!(e, sqlx::Error::Database(d) if d.message().contains("staff_code"))
}
