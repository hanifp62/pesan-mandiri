//! `staff_sessions`: server-side sessions stored as SHA-256 of the cookie token.

use sqlx::SqliteExecutor;

use super::staff::StaffRow;
use crate::domain::{OrganizationId, OutletId, StaffId};

/// `staff_sessions` row.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct SessionRow {
    /// SHA-256 hex of the cookie token.
    pub token_hash: String,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Staff.
    pub staff_id: StaffId,
    /// Synchronizer token (43 chars), compared in constant time.
    pub csrf_token: String,
    /// Created (ms).
    pub created_at: i64,
    /// Last request (written at most every 60 s); drives the idle lock.
    pub last_seen_at: i64,
    /// `created_at + 12 h`.
    pub absolute_expires_at: i64,
    /// Revoked (logout, PIN reset, revoke-all).
    pub revoked_at: Option<i64>,
    /// User agent (at most 200 chars).
    pub user_agent: Option<String>,
}

/// Values for a new session.
#[derive(Debug, Clone)]
pub struct NewSession {
    /// SHA-256 of the token.
    pub token_hash: String,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Staff.
    pub staff_id: StaffId,
    /// CSRF token.
    pub csrf_token: String,
    /// Created (ms).
    pub now: i64,
    /// Absolute expiry (ms).
    pub absolute_expires_at: i64,
    /// User agent, truncated to 200 chars by the caller.
    pub user_agent: Option<String>,
}

/// Inserts a session.
pub async fn insert<'e, E: SqliteExecutor<'e>>(exec: E, s: &NewSession) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO staff_sessions (token_hash, organization_id, outlet_id, staff_id, csrf_token,
                                     created_at, last_seen_at, absolute_expires_at, user_agent)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7, ?8)",
    )
    .bind(&s.token_hash)
    .bind(&s.organization_id)
    .bind(&s.outlet_id)
    .bind(&s.staff_id)
    .bind(&s.csrf_token)
    .bind(s.now)
    .bind(s.absolute_expires_at)
    .bind(&s.user_agent)
    .execute(exec)
    .await?;
    Ok(())
}

/// A session that is not revoked, not past its absolute expiry, and whose staff member is
/// active (idle checks are the caller's).
pub async fn get_valid(
    pool: &sqlx::SqlitePool,
    token_hash: &str,
    now: i64,
) -> sqlx::Result<Option<(SessionRow, StaffRow)>> {
    let session: Option<SessionRow> = sqlx::query_as(
        "SELECT token_hash, organization_id, outlet_id, staff_id, csrf_token, created_at, last_seen_at,
                absolute_expires_at, revoked_at, user_agent
         FROM staff_sessions
         WHERE token_hash = ?1 AND revoked_at IS NULL AND absolute_expires_at > ?2",
    )
    .bind(token_hash)
    .bind(now)
    .fetch_optional(pool)
    .await?;
    let Some(session) = session else {
        return Ok(None);
    };
    let staff = super::staff::get(pool, &session.staff_id).await?;
    Ok(staff
        .filter(|s| s.is_active && s.outlet_id == session.outlet_id)
        .map(|s| (session, s)))
}

/// A session that is not revoked and whose staff member is active, whether or not it is past
/// its absolute expiry: the extractor answers SESSION_EXPIRED (C-19) for an expired one and
/// UNAUTHENTICATED only when no live row exists.
pub async fn get_live(
    pool: &sqlx::SqlitePool,
    token_hash: &str,
) -> sqlx::Result<Option<(SessionRow, StaffRow)>> {
    let session: Option<SessionRow> = sqlx::query_as(
        "SELECT token_hash, organization_id, outlet_id, staff_id, csrf_token, created_at, last_seen_at,
                absolute_expires_at, revoked_at, user_agent
         FROM staff_sessions
         WHERE token_hash = ?1 AND revoked_at IS NULL",
    )
    .bind(token_hash)
    .fetch_optional(pool)
    .await?;
    let Some(session) = session else {
        return Ok(None);
    };
    let staff = super::staff::get(pool, &session.staff_id).await?;
    Ok(staff
        .filter(|s| s.is_active && s.outlet_id == session.outlet_id)
        .map(|s| (session, s)))
}

/// Records activity (callers write at most every 60 s).
pub async fn touch<'e, E: SqliteExecutor<'e>>(
    exec: E,
    token_hash: &str,
    now: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE staff_sessions SET last_seen_at = ?2 WHERE token_hash = ?1 AND revoked_at IS NULL",
    )
    .bind(token_hash)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(())
}

/// Revokes one session (logout).
pub async fn revoke<'e, E: SqliteExecutor<'e>>(
    exec: E,
    token_hash: &str,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE staff_sessions SET revoked_at = ?2 WHERE token_hash = ?1 AND revoked_at IS NULL",
    )
    .bind(token_hash)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Deletes one session row (logout, 4.7: "delete the session row").
pub async fn delete<'e, E: SqliteExecutor<'e>>(exec: E, token_hash: &str) -> sqlx::Result<u64> {
    let res = sqlx::query("DELETE FROM staff_sessions WHERE token_hash = ?1")
        .bind(token_hash)
        .execute(exec)
        .await?;
    Ok(res.rows_affected())
}

/// Revokes every session of a staff member except `keep_token_hash` (own PIN change: the
/// caller stays signed in, 5.4 `POST /api/staff/me/pin`).
pub async fn revoke_for_staff_except<'e, E: SqliteExecutor<'e>>(
    exec: E,
    staff: &StaffId,
    keep_token_hash: &str,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE staff_sessions SET revoked_at = ?3
         WHERE staff_id = ?1 AND token_hash <> ?2 AND revoked_at IS NULL",
    )
    .bind(staff)
    .bind(keep_token_hash)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Revokes every session of a staff member (PIN reset, role change, deactivation).
pub async fn revoke_for_staff<'e, E: SqliteExecutor<'e>>(
    exec: E,
    staff: &StaffId,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE staff_sessions SET revoked_at = ?2 WHERE staff_id = ?1 AND revoked_at IS NULL",
    )
    .bind(staff)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Revokes every session of the outlet except `keep_token_hash` ("Keluarkan Semua Perangkat").
pub async fn revoke_outlet_except<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    keep_token_hash: &str,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE staff_sessions SET revoked_at = ?3
         WHERE outlet_id = ?1 AND token_hash <> ?2 AND revoked_at IS NULL",
    )
    .bind(outlet)
    .bind(keep_token_hash)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Deletes sessions expired or revoked before `before` (housekeeping, 24 h after expiry).
pub async fn delete_expired<'e, E: SqliteExecutor<'e>>(exec: E, before: i64) -> sqlx::Result<u64> {
    let res =
        sqlx::query("DELETE FROM staff_sessions WHERE absolute_expires_at < ?1 OR revoked_at < ?1")
            .bind(before)
            .execute(exec)
            .await?;
    Ok(res.rows_affected())
}
