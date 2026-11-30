//! Race-proof per-client PIN lockout (06 SEC-39, SEC-44). The attempt is reserved by one
//! statement before argon2 runs, so parallel guesses can never exceed three evaluations.
//! Also the unknown-device ceiling: 20 failures per staff member per rolling 24 h from devices
//! without a valid known-device cookie, reserved the same way (8.1).

use sqlx::SqliteConnection;

use crate::domain::limits::{UNKNOWN_DEVICE_CEILING, UNKNOWN_DEVICE_WINDOW_MS};

/// Lock length after the third reserved attempt: five minutes, in milliseconds.
pub const LOCK_MS: i64 = 5 * 60 * 1000;

/// Reserves one PIN evaluation for `(staff_id, client_key)`; run it in autocommit on the
/// writer, never inside a transaction that stays open while argon2 runs. `None` means locked:
/// answer 423 without hashing. The third reservation sets the lock itself, so a crash between
/// reserving and verifying cannot leave the pair unlocked, and the lock always expires.
pub async fn reserve(
    conn: &mut SqliteConnection,
    staff_id: &str,
    client_key: &str,
    organization_id: &str,
    outlet_id: &str,
    now_ms: i64,
) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar::<_, i64>(
        "INSERT INTO login_guard
             (staff_id, client_key, organization_id, outlet_id, failures, locked_until, updated_at)
         VALUES (?1, ?2, ?3, ?4, 1, NULL, ?5)
         ON CONFLICT (staff_id, client_key) DO UPDATE SET
             failures = CASE WHEN locked_until IS NULL THEN failures + 1 ELSE 1 END,
             locked_until = CASE WHEN locked_until IS NULL AND failures = 2 THEN ?5 + ?6 END,
             updated_at = ?5
         WHERE locked_until IS NULL OR locked_until <= ?5
         RETURNING failures",
    )
    .bind(staff_id)
    .bind(client_key)
    .bind(organization_id)
    .bind(outlet_id)
    .bind(now_ms)
    .bind(LOCK_MS)
    .fetch_optional(conn)
    .await
}

/// A correct PIN clears the pair's counter (in the same transaction that creates the session).
pub async fn clear(
    conn: &mut SqliteConnection,
    staff_id: &str,
    client_key: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM login_guard WHERE staff_id = ?1 AND client_key = ?2")
        .bind(staff_id)
        .bind(client_key)
        .execute(conn)
        .await?;
    Ok(())
}

/// Reserves one unknown-device evaluation for a staff member before argon2 runs (autocommit
/// on the writer). `None` means the ceiling of 20 per 24 h is reached: answer 423
/// UNKNOWN_DEVICE_BLOCKED without hashing. The window restarts 24 h after it began.
pub async fn reserve_unknown_device(
    conn: &mut SqliteConnection,
    staff_id: &str,
    now_ms: i64,
) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar::<_, i64>(
        "UPDATE staff SET
             unknown_failures = CASE
                 WHEN unknown_failures_window_start IS NULL OR unknown_failures_window_start <= ?2 - ?3
                 THEN 1 ELSE unknown_failures + 1 END,
             unknown_failures_window_start = CASE
                 WHEN unknown_failures_window_start IS NULL OR unknown_failures_window_start <= ?2 - ?3
                 THEN ?2 ELSE unknown_failures_window_start END
         WHERE id = ?1
           AND (unknown_failures < ?4 OR unknown_failures_window_start IS NULL
                OR unknown_failures_window_start <= ?2 - ?3)
         RETURNING unknown_failures",
    )
    .bind(staff_id)
    .bind(now_ms)
    .bind(UNKNOWN_DEVICE_WINDOW_MS)
    .bind(UNKNOWN_DEVICE_CEILING)
    .fetch_optional(conn)
    .await
}

/// A correct PIN gives the unknown-device slot back (in the session transaction).
pub async fn release_unknown_device(
    conn: &mut SqliteConnection,
    staff_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE staff SET unknown_failures = max(unknown_failures - 1, 0) WHERE id = ?1")
        .bind(staff_id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Owner unlock: deletes every lockout row of a staff member.
pub async fn clear_staff(conn: &mut SqliteConnection, staff_id: &str) -> Result<u64, sqlx::Error> {
    let res = sqlx::query("DELETE FROM login_guard WHERE staff_id = ?1")
        .bind(staff_id)
        .execute(conn)
        .await?;
    Ok(res.rows_affected())
}

/// Housekeeping: deletes rows last updated before `before` (24 h retention, 06 SEC-82).
pub async fn delete_stale(conn: &mut SqliteConnection, before: i64) -> Result<u64, sqlx::Error> {
    let res = sqlx::query("DELETE FROM login_guard WHERE updated_at < ?1")
        .bind(before)
        .execute(conn)
        .await?;
    Ok(res.rows_affected())
}
