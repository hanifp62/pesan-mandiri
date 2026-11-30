//! `payment_events`: the verified notification inbox (05 5.4). Only processing bookkeeping
//! may change (trigger); duplicates of the same status are dropped at insert.

use sqlx::{SqliteConnection, SqliteExecutor};

use crate::domain::{EventOutcome, OrganizationId, OutletId, Provider};

/// `payment_events` row.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct PaymentEventRow {
    /// Id (processing order).
    pub id: i64,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// `midtrans` or `simulator`.
    pub provider: Provider,
    /// Our `provider_ref`.
    pub provider_ref: String,
    /// Gateway transaction id.
    pub provider_transaction_id: String,
    /// `transaction_status` as received.
    pub transaction_status: String,
    /// `status_code` as received.
    pub status_code: String,
    /// `gross_amount` as received.
    pub gross_amount: String,
    /// `fraud_status`.
    pub fraud_status: Option<String>,
    /// Raw body (evidence; never logged).
    pub raw_body: String,
    /// Stored (ms).
    pub received_at: i64,
    /// Processed (ms).
    pub processed_at: Option<i64>,
    /// Processing outcome.
    pub outcome: Option<EventOutcome>,
    /// Status-check attempts.
    pub attempts: i64,
}

/// Values for a new inbox row.
#[derive(Debug, Clone)]
pub struct NewPaymentEvent {
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Provider.
    pub provider: Provider,
    /// Our `provider_ref`.
    pub provider_ref: String,
    /// Gateway transaction id.
    pub provider_transaction_id: String,
    /// `transaction_status`.
    pub transaction_status: String,
    /// `status_code`.
    pub status_code: String,
    /// `gross_amount` verbatim.
    pub gross_amount: String,
    /// `fraud_status`.
    pub fraud_status: Option<String>,
    /// Raw body (at most 16384 chars).
    pub raw_body: String,
    /// Received (ms).
    pub received_at: i64,
}

/// Stores a notification; `None` when the same (provider, transaction, status) is already
/// stored (`ON CONFLICT DO NOTHING`).
pub async fn insert_dedup(
    conn: &mut SqliteConnection,
    e: &NewPaymentEvent,
) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar(
        "INSERT INTO payment_events (organization_id, outlet_id, provider, provider_ref,
                                     provider_transaction_id, transaction_status, status_code,
                                     gross_amount, fraud_status, raw_body, received_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT (provider, provider_transaction_id, transaction_status) DO NOTHING
         RETURNING id",
    )
    .bind(&e.organization_id)
    .bind(&e.outlet_id)
    .bind(e.provider)
    .bind(&e.provider_ref)
    .bind(&e.provider_transaction_id)
    .bind(&e.transaction_status)
    .bind(&e.status_code)
    .bind(&e.gross_amount)
    .bind(&e.fraud_status)
    .bind(&e.raw_body)
    .bind(e.received_at)
    .fetch_optional(conn)
    .await
}

/// Unprocessed events in id order.
pub async fn unprocessed<'e, E: SqliteExecutor<'e>>(
    exec: E,
    limit: i64,
) -> sqlx::Result<Vec<PaymentEventRow>> {
    sqlx::query_as(
        "SELECT id, organization_id, outlet_id, provider, provider_ref, provider_transaction_id,
                transaction_status, status_code, gross_amount, fraud_status, raw_body, received_at,
                processed_at, outcome, attempts
         FROM payment_events WHERE processed_at IS NULL ORDER BY id LIMIT ?1",
    )
    .bind(limit)
    .fetch_all(exec)
    .await
}

/// Records the outcome; 0 rows means another worker already processed it.
pub async fn mark_processed<'e, E: SqliteExecutor<'e>>(
    exec: E,
    id: i64,
    outcome: EventOutcome,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE payment_events SET processed_at = ?3, outcome = ?2
         WHERE id = ?1 AND processed_at IS NULL",
    )
    .bind(id)
    .bind(outcome)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// A failed status check: retried on the next round.
pub async fn bump_attempts<'e, E: SqliteExecutor<'e>>(exec: E, id: i64) -> sqlx::Result<()> {
    sqlx::query("UPDATE payment_events SET attempts = attempts + 1 WHERE id = ?1")
        .bind(id)
        .execute(exec)
        .await?;
    Ok(())
}

/// `true` when another worker already processed the event (checked inside the write
/// transaction, so two workers never apply the same notification twice).
pub async fn is_processed<'e, E: SqliteExecutor<'e>>(exec: E, id: i64) -> sqlx::Result<bool> {
    let processed: Option<Option<i64>> =
        sqlx::query_scalar("SELECT processed_at FROM payment_events WHERE id = ?1")
            .bind(id)
            .fetch_optional(exec)
            .await?;
    Ok(!matches!(processed, Some(None)))
}
