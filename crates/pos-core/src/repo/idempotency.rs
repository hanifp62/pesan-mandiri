//! `idempotency_keys` (05 3.13). The algorithm lives in `services::idempotency_begin`; these
//! are its statements. Rows run inside the caller's write transaction.

use sqlx::SqliteExecutor;

use crate::domain::IdempotencyState;

/// `idempotency_keys` row.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct IdempotencyRow {
    /// `orders.create:{outlet_id}`, `bills.confirm:{outlet_id}`, ...
    pub scope: String,
    /// The `Idempotency-Key` header (UUID v4).
    pub key: String,
    /// SHA-256 hex of method, matched route and body.
    pub request_hash: String,
    /// In progress or completed.
    pub state: IdempotencyState,
    /// Stored HTTP status (completed only).
    pub response_status: Option<i64>,
    /// Re-rendered on replay for resource-creating calls.
    pub resource_id: Option<String>,
    /// Stored body (at most 64 KiB).
    pub response_body: Option<String>,
    /// Created (ms).
    pub created_at: i64,
    /// Expiry (24 h).
    pub expires_at: i64,
}

/// The row for `(scope, key)`.
pub async fn get<'e, E: SqliteExecutor<'e>>(
    exec: E,
    scope: &str,
    key: &str,
) -> sqlx::Result<Option<IdempotencyRow>> {
    sqlx::query_as(
        "SELECT scope, key, request_hash, state, response_status, resource_id, response_body,
                created_at, expires_at
         FROM idempotency_keys WHERE scope = ?1 AND key = ?2",
    )
    .bind(scope)
    .bind(key)
    .fetch_optional(exec)
    .await
}

/// Inserts an `in_progress` row (operations with a gateway call, 05 5.3 transaction 1).
pub async fn insert_in_progress<'e, E: SqliteExecutor<'e>>(
    exec: E,
    scope: &str,
    key: &str,
    request_hash: &str,
    now: i64,
    expires_at: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO idempotency_keys (scope, key, request_hash, state, created_at, expires_at)
         VALUES (?1, ?2, ?3, 'in_progress', ?4, ?5)",
    )
    .bind(scope)
    .bind(key)
    .bind(request_hash)
    .bind(now)
    .bind(expires_at)
    .execute(exec)
    .await?;
    Ok(())
}

/// Inserts a `completed` row (purely local operations, same transaction as the side effect).
#[expect(clippy::too_many_arguments, reason = "one argument per stored column")]
pub async fn insert_completed<'e, E: SqliteExecutor<'e>>(
    exec: E,
    scope: &str,
    key: &str,
    request_hash: &str,
    status: u16,
    resource_id: Option<&str>,
    body: Option<&str>,
    now: i64,
    expires_at: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO idempotency_keys (scope, key, request_hash, state, response_status, resource_id,
                                       response_body, created_at, expires_at)
         VALUES (?1, ?2, ?3, 'completed', ?4, ?5, ?6, ?7, ?8)",
    )
    .bind(scope)
    .bind(key)
    .bind(request_hash)
    .bind(i64::from(status))
    .bind(resource_id)
    .bind(body)
    .bind(now)
    .bind(expires_at)
    .execute(exec)
    .await?;
    Ok(())
}

/// Completes an `in_progress` row (05 5.3 transaction 2); returns rows affected.
pub async fn complete<'e, E: SqliteExecutor<'e>>(
    exec: E,
    scope: &str,
    key: &str,
    status: u16,
    resource_id: Option<&str>,
    body: Option<&str>,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE idempotency_keys SET state = 'completed', response_status = ?3, resource_id = ?4,
                response_body = ?5
         WHERE scope = ?1 AND key = ?2 AND state = 'in_progress'",
    )
    .bind(scope)
    .bind(key)
    .bind(i64::from(status))
    .bind(resource_id)
    .bind(body)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Deletes one row (a failed operation that must be retryable).
pub async fn delete<'e, E: SqliteExecutor<'e>>(
    exec: E,
    scope: &str,
    key: &str,
) -> sqlx::Result<u64> {
    let res = sqlx::query("DELETE FROM idempotency_keys WHERE scope = ?1 AND key = ?2")
        .bind(scope)
        .bind(key)
        .execute(exec)
        .await?;
    Ok(res.rows_affected())
}

/// Deletes `in_progress` rows created before `before` (crash mid-call; 2 min).
pub async fn delete_stale_in_progress<'e, E: SqliteExecutor<'e>>(
    exec: E,
    before: i64,
) -> sqlx::Result<u64> {
    let res =
        sqlx::query("DELETE FROM idempotency_keys WHERE state = 'in_progress' AND created_at < ?1")
            .bind(before)
            .execute(exec)
            .await?;
    Ok(res.rows_affected())
}

/// Deletes rows past their expiry (24 h; they can contain tokens).
pub async fn purge_expired<'e, E: SqliteExecutor<'e>>(exec: E, now: i64) -> sqlx::Result<u64> {
    let res = sqlx::query("DELETE FROM idempotency_keys WHERE expires_at <= ?1")
        .bind(now)
        .execute(exec)
        .await?;
    Ok(res.rows_affected())
}
