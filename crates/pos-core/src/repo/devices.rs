//! `known_devices`: staff known-device cookies (06 SEC-39), stored as SHA-256.

use sqlx::SqliteExecutor;

use crate::domain::{OrganizationId, OutletId, StaffId};

/// `known_devices` row.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct KnownDeviceRow {
    /// SHA-256 hex of the cookie token.
    pub token_hash: String,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// The staff member it is bound to.
    pub staff_id: StaffId,
    /// Created (ms).
    pub created_at: i64,
    /// Last use (ms).
    pub last_seen_at: i64,
    /// Expiry (180 days).
    pub expires_at: i64,
    /// Revoked.
    pub revoked_at: Option<i64>,
}

/// Values for a new known device.
#[derive(Debug, Clone)]
pub struct NewKnownDevice {
    /// SHA-256 of the token.
    pub token_hash: String,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Staff.
    pub staff_id: StaffId,
    /// Created (ms).
    pub now: i64,
    /// Expiry (ms).
    pub expires_at: i64,
}

/// Inserts a known device.
pub async fn insert<'e, E: SqliteExecutor<'e>>(exec: E, d: &NewKnownDevice) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO known_devices (token_hash, organization_id, outlet_id, staff_id, created_at,
                                    last_seen_at, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)",
    )
    .bind(&d.token_hash)
    .bind(&d.organization_id)
    .bind(&d.outlet_id)
    .bind(&d.staff_id)
    .bind(d.now)
    .bind(d.expires_at)
    .execute(exec)
    .await?;
    Ok(())
}

/// A known device that is neither revoked nor expired.
pub async fn get_valid<'e, E: SqliteExecutor<'e>>(
    exec: E,
    token_hash: &str,
    now: i64,
) -> sqlx::Result<Option<KnownDeviceRow>> {
    sqlx::query_as(
        "SELECT token_hash, organization_id, outlet_id, staff_id, created_at, last_seen_at, expires_at,
                revoked_at
         FROM known_devices WHERE token_hash = ?1 AND revoked_at IS NULL AND expires_at > ?2",
    )
    .bind(token_hash)
    .bind(now)
    .fetch_optional(exec)
    .await
}

/// Known devices of an outlet.
pub async fn list<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
) -> sqlx::Result<Vec<KnownDeviceRow>> {
    sqlx::query_as(
        "SELECT token_hash, organization_id, outlet_id, staff_id, created_at, last_seen_at, expires_at,
                revoked_at
         FROM known_devices WHERE outlet_id = ?1 ORDER BY last_seen_at DESC",
    )
    .bind(outlet)
    .fetch_all(exec)
    .await
}

/// Records use.
pub async fn touch<'e, E: SqliteExecutor<'e>>(
    exec: E,
    token_hash: &str,
    now: i64,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE known_devices SET last_seen_at = ?2 WHERE token_hash = ?1")
        .bind(token_hash)
        .bind(now)
        .execute(exec)
        .await?;
    Ok(())
}

/// Revokes one device.
pub async fn revoke<'e, E: SqliteExecutor<'e>>(
    exec: E,
    token_hash: &str,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE known_devices SET revoked_at = ?2 WHERE token_hash = ?1 AND revoked_at IS NULL",
    )
    .bind(token_hash)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Revokes every device of a staff member (PIN reset, role change, deactivation).
pub async fn revoke_for_staff<'e, E: SqliteExecutor<'e>>(
    exec: E,
    staff: &StaffId,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE known_devices SET revoked_at = ?2 WHERE staff_id = ?1 AND revoked_at IS NULL",
    )
    .bind(staff)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Revokes every known device of the outlet ("Keluarkan Semua Perangkat", 06 SEC-41: the
/// caller's devices too, so a lost tablet loses its unknown-device exemption).
pub async fn revoke_outlet<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE known_devices SET revoked_at = ?2 WHERE outlet_id = ?1 AND revoked_at IS NULL",
    )
    .bind(outlet)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Deletes devices expired or revoked before `before`.
pub async fn delete_expired<'e, E: SqliteExecutor<'e>>(exec: E, before: i64) -> sqlx::Result<u64> {
    let res = sqlx::query("DELETE FROM known_devices WHERE expires_at < ?1 OR revoked_at < ?1")
        .bind(before)
        .execute(exec)
        .await?;
    Ok(res.rows_affected())
}
