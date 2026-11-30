//! `payments`: one row per payment attempt (QRIS charge or cash confirmation).

use sqlx::{SqliteConnection, SqliteExecutor};

use crate::domain::{
    AttemptStatus, OrderId, OrganizationId, OutletId, PaymentId, PaymentMethod, Provider,
    RefundMethod, StaffId,
};

/// `payments` row (DDL order).
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct PaymentRow {
    /// Id.
    pub id: PaymentId,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Order.
    pub order_id: OrderId,
    /// Method.
    pub method: PaymentMethod,
    /// Provider.
    pub provider: Provider,
    /// Gateway `order_id` (`codes::gateway_ref`: `PM-` + 12 base32, 06 SEC-20); NULL for cash.
    pub provider_ref: Option<String>,
    /// Gateway transaction id.
    pub provider_transaction_id: Option<String>,
    /// Attempt status.
    pub status: AttemptStatus,
    /// Amount (equals the order total).
    pub amount: i64,
    /// QR payload rendered by us.
    pub qr_string: Option<String>,
    /// Fallback QR image URL.
    pub qr_image_url: Option<String>,
    /// Last gateway `transaction_status`.
    pub gateway_status: Option<String>,
    /// Charge deadline.
    pub expires_at: Option<i64>,
    /// Paid (ms).
    pub paid_at: Option<i64>,
    /// Refunded (ms).
    pub refunded_at: Option<i64>,
    /// How the money was returned (required once `refunded`, DDL CHECK).
    pub refund_method: Option<RefundMethod>,
    /// Owner who approved or recorded the refund (required once `refunded`).
    pub refunded_by_staff_id: Option<StaffId>,
    /// Cash received.
    pub cash_received: Option<i64>,
    /// Change.
    pub change_due: Option<i64>,
    /// Confirming cashier.
    pub confirmed_by_staff_id: Option<StaffId>,
    /// Created (ms).
    pub created_at: i64,
    /// Updated (ms).
    pub updated_at: i64,
}

/// Values for a new attempt (`creating` QRIS charge or `paid` cash).
#[derive(Debug, Clone)]
pub struct NewPayment {
    /// Id.
    pub id: PaymentId,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Order.
    pub order_id: OrderId,
    /// Method.
    pub method: PaymentMethod,
    /// Provider.
    pub provider: Provider,
    /// Gateway `order_id` (NULL for cash).
    pub provider_ref: Option<String>,
    /// Initial status (`creating` or, for cash, `paid`).
    pub status: AttemptStatus,
    /// Amount.
    pub amount: i64,
    /// Paid (cash only).
    pub paid_at: Option<i64>,
    /// Cash received (cash only).
    pub cash_received: Option<i64>,
    /// Change (cash only).
    pub change_due: Option<i64>,
    /// Confirming cashier (cash only).
    pub confirmed_by_staff_id: Option<StaffId>,
    /// Created (ms).
    pub now: i64,
}

macro_rules! payment_select {
    ($tail:literal) => {
        concat!(
            "SELECT id, organization_id, outlet_id, order_id, method, provider, provider_ref,
                    provider_transaction_id, status, amount, qr_string, qr_image_url, gateway_status,
                    expires_at, paid_at, refunded_at, refund_method, refunded_by_staff_id, cash_received,
                    change_due, confirmed_by_staff_id, created_at, updated_at
             FROM payments ",
            $tail
        )
    };
}

/// Inserts an attempt (a second open or paid attempt violates a partial unique index).
pub async fn insert(conn: &mut SqliteConnection, p: &NewPayment) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO payments (id, organization_id, outlet_id, order_id, method, provider, provider_ref,
                               status, amount, paid_at, cash_received, change_due, confirmed_by_staff_id,
                               created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?14)",
    )
    .bind(&p.id)
    .bind(&p.organization_id)
    .bind(&p.outlet_id)
    .bind(&p.order_id)
    .bind(p.method)
    .bind(p.provider)
    .bind(&p.provider_ref)
    .bind(p.status)
    .bind(p.amount)
    .bind(p.paid_at)
    .bind(p.cash_received)
    .bind(p.change_due)
    .bind(&p.confirmed_by_staff_id)
    .bind(p.now)
    .execute(conn)
    .await?;
    Ok(())
}

/// Attempt by id.
pub async fn get<'e, E: SqliteExecutor<'e>>(
    exec: E,
    id: &PaymentId,
) -> sqlx::Result<Option<PaymentRow>> {
    sqlx::query_as(payment_select!("WHERE id = ?1"))
        .bind(id)
        .fetch_optional(exec)
        .await
}

/// Attempt by gateway `order_id`.
pub async fn get_by_provider_ref<'e, E: SqliteExecutor<'e>>(
    exec: E,
    provider_ref: &str,
) -> sqlx::Result<Option<PaymentRow>> {
    sqlx::query_as(payment_select!("WHERE provider_ref = ?1"))
        .bind(provider_ref)
        .fetch_optional(exec)
        .await
}

/// The open (`creating` or `pending`) attempt of an order, if any.
pub async fn open_for_order<'e, E: SqliteExecutor<'e>>(
    exec: E,
    order: &OrderId,
) -> sqlx::Result<Option<PaymentRow>> {
    sqlx::query_as(payment_select!(
        "WHERE order_id = ?1 AND status IN ('creating', 'pending') LIMIT 1"
    ))
    .bind(order)
    .fetch_optional(exec)
    .await
}

/// The latest attempt of an order.
pub async fn latest_for_order<'e, E: SqliteExecutor<'e>>(
    exec: E,
    order: &OrderId,
) -> sqlx::Result<Option<PaymentRow>> {
    sqlx::query_as(payment_select!(
        "WHERE order_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT 1"
    ))
    .bind(order)
    .fetch_optional(exec)
    .await
}

/// `true` once any QRIS attempt of an order reached `pending` with a QR to show (a `qr_string`
/// or a `qr_image_url`; both are written only by that move and never cleared), so a QR may have
/// been shown for the order (10.0 honesty rule, C-06; `QrisView.qr_shown`).
pub async fn qr_shown_for_order<'e, E: SqliteExecutor<'e>>(
    exec: E,
    order: &OrderId,
) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM payments WHERE order_id = ?1
                          AND (qr_string IS NOT NULL OR qr_image_url IS NOT NULL))",
    )
    .bind(order)
    .fetch_one(exec)
    .await
}

/// Moves an attempt from `expected` to `to`; returns rows affected. A move to `refunded` goes
/// through [`mark_refunded`] (the DDL requires the refund method and the approver).
pub async fn set_status<'e, E: SqliteExecutor<'e>>(
    exec: E,
    id: &PaymentId,
    expected: AttemptStatus,
    to: AttemptStatus,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE payments SET status = ?3, updated_at = ?4 WHERE id = ?1 AND status = ?2",
    )
    .bind(id)
    .bind(expected)
    .bind(to)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// `paid` or `paid_unapplied` (`expected`) to `refunded` with the refund method, the approving
/// owner and `refunded_at` (3.4.3, 7.6; the DDL CHECK requires all three). Returns rows affected.
pub async fn mark_refunded<'e, E: SqliteExecutor<'e>>(
    exec: E,
    id: &PaymentId,
    expected: AttemptStatus,
    method: RefundMethod,
    by: &StaffId,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE payments SET status = 'refunded', refunded_at = ?5, refund_method = ?3,
                refunded_by_staff_id = ?4, updated_at = ?5
         WHERE id = ?1 AND status = ?2",
    )
    .bind(id)
    .bind(expected)
    .bind(method)
    .bind(by)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Transaction 2 of a successful charge: `creating` to `pending` with the QR data.
#[expect(
    clippy::too_many_arguments,
    reason = "one argument per stored gateway field"
)]
pub async fn set_pending<'e, E: SqliteExecutor<'e>>(
    exec: E,
    id: &PaymentId,
    transaction_id: &str,
    qr_string: Option<&str>,
    qr_image_url: Option<&str>,
    gateway_status: &str,
    expires_at: i64,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE payments SET status = 'pending', provider_transaction_id = ?2, qr_string = ?3,
                qr_image_url = ?4, gateway_status = ?5, expires_at = ?6, updated_at = ?7
         WHERE id = ?1 AND status = 'creating'",
    )
    .bind(id)
    .bind(transaction_id)
    .bind(qr_string)
    .bind(qr_image_url)
    .bind(gateway_status)
    .bind(expires_at)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// A verified settlement: `expected` (pending, or a final non-paid state for
/// `paid_unapplied`) to `to` with `paid_at` and the gateway status.
pub async fn mark_paid<'e, E: SqliteExecutor<'e>>(
    exec: E,
    id: &PaymentId,
    expected: AttemptStatus,
    to: AttemptStatus,
    paid_at: i64,
    gateway_status: &str,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE payments SET status = ?3, paid_at = ?4, gateway_status = ?5, updated_at = ?6
         WHERE id = ?1 AND status = ?2",
    )
    .bind(id)
    .bind(expected)
    .bind(to)
    .bind(paid_at)
    .bind(gateway_status)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// `paid_unapplied` attempts of an outlet paid within `[from_ms, to_ms)` (daily report).
pub async fn refunds_needed<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    from_ms: i64,
    to_ms: i64,
) -> sqlx::Result<Vec<PaymentRow>> {
    sqlx::query_as(payment_select!(
        "WHERE outlet_id = ?1 AND status = 'paid_unapplied' AND paid_at >= ?2 AND paid_at < ?3
         ORDER BY paid_at"
    ))
    .bind(outlet)
    .bind(from_ms)
    .bind(to_ms)
    .fetch_all(exec)
    .await
}

/// `creating` attempts created before `before` (crash between the two transactions).
pub async fn stale_creating<'e, E: SqliteExecutor<'e>>(
    exec: E,
    before: i64,
    limit: i64,
) -> sqlx::Result<Vec<PaymentRow>> {
    sqlx::query_as(payment_select!(
        "WHERE status = 'creating' AND created_at < ?1 ORDER BY created_at LIMIT ?2"
    ))
    .bind(before)
    .bind(limit)
    .fetch_all(exec)
    .await
}

/// A charge that could not be created: `expected` (normally `creating`) to `failed`, with the
/// failure kind in `gateway_status` (`charge_failed:unavailable` or `charge_failed:rejected`,
/// shown as the snapshot's `payment_error`).
pub async fn mark_failed<'e, E: SqliteExecutor<'e>>(
    exec: E,
    id: &PaymentId,
    expected: AttemptStatus,
    gateway_status: &str,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE payments SET status = 'failed', gateway_status = ?3, updated_at = ?4
         WHERE id = ?1 AND status = ?2",
    )
    .bind(id)
    .bind(expected)
    .bind(gateway_status)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// The applied (`paid`) attempt of an order, if any (at most one, partial unique index).
pub async fn paid_for_order<'e, E: SqliteExecutor<'e>>(
    exec: E,
    order: &OrderId,
) -> sqlx::Result<Option<PaymentRow>> {
    sqlx::query_as(payment_select!(
        "WHERE order_id = ?1 AND status = 'paid' LIMIT 1"
    ))
    .bind(order)
    .fetch_optional(exec)
    .await
}

/// Every settled attempt of an order (`paid`, `paid_unapplied`, `refunded`), oldest
/// settlement first: the order's applied payment and any late or double payment (5.2
/// `OrderSnapshot.late_payment`, `refund`).
pub async fn settled_for_order<'e, E: SqliteExecutor<'e>>(
    exec: E,
    order: &OrderId,
) -> sqlx::Result<Vec<PaymentRow>> {
    sqlx::query_as(payment_select!(
        "WHERE order_id = ?1 AND status IN ('paid', 'paid_unapplied', 'refunded')
         ORDER BY paid_at, created_at, id"
    ))
    .bind(order)
    .fetch_all(exec)
    .await
}

/// `paid` attempts of orders voided since `since_ms` whose refund is still open (7.6
/// `gateway_dashboard`): "Perlu Pengembalian Uang".
pub async fn void_refunds_pending<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    since_ms: i64,
) -> sqlx::Result<Vec<PaymentRow>> {
    sqlx::query_as(payment_select!(
        "WHERE outlet_id = ?1 AND status = 'paid'
           AND order_id IN (SELECT id FROM orders
                            WHERE outlet_id = ?1 AND status = 'voided' AND voided_at >= ?2)
         ORDER BY paid_at"
    ))
    .bind(outlet)
    .bind(since_ms)
    .fetch_all(exec)
    .await
}

/// `true` when a unique violation is on `payments.provider_ref` (a gateway reference
/// collision: retry with a fresh `codes::gateway_ref`, 3.5), not on the one-open-attempt index.
pub fn is_provider_ref_violation(e: &sqlx::Error) -> bool {
    crate::db::is_unique_violation(e)
        && matches!(e, sqlx::Error::Database(d) if d.message().contains("payments.provider_ref"))
}

/// Moves an attempt from `expected` to `to` and records the gateway answer (or the 7.4
/// `expire_pending` marker) in `gateway_status`; returns rows affected.
pub async fn set_status_with_gateway<'e, E: SqliteExecutor<'e>>(
    exec: E,
    id: &PaymentId,
    expected: AttemptStatus,
    to: AttemptStatus,
    gateway_status: &str,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE payments SET status = ?3, gateway_status = ?4, updated_at = ?5
         WHERE id = ?1 AND status = ?2",
    )
    .bind(id)
    .bind(expected)
    .bind(to)
    .bind(gateway_status)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Attempts closed locally while the gateway was unreachable (`cancelled` with
/// `gateway_status = 'expire_pending'`), oldest first: the sweeper retries their expire call
/// (7.5 "Pending expiries").
pub async fn expire_pending<'e, E: SqliteExecutor<'e>>(
    exec: E,
    limit: i64,
) -> sqlx::Result<Vec<PaymentRow>> {
    sqlx::query_as(payment_select!(
        "WHERE status = 'cancelled' AND gateway_status = 'expire_pending'
         ORDER BY updated_at, id LIMIT ?1"
    ))
    .bind(limit)
    .fetch_all(exec)
    .await
}

/// Replaces `gateway_status` while it still equals `expected` (the sweeper's answer to a retried
/// expire); returns rows affected.
pub async fn set_gateway_status<'e, E: SqliteExecutor<'e>>(
    exec: E,
    id: &PaymentId,
    expected: &str,
    gateway_status: &str,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE payments SET gateway_status = ?3, updated_at = ?4
         WHERE id = ?1 AND gateway_status = ?2",
    )
    .bind(id)
    .bind(expected)
    .bind(gateway_status)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Payments of an outlet refunded at or after `since_ms`, newest first ("Perlu Pengembalian
/// Uang" lists them after the pending ones, 5.5).
pub async fn refunded_since<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    since_ms: i64,
) -> sqlx::Result<Vec<PaymentRow>> {
    sqlx::query_as(payment_select!(
        "WHERE outlet_id = ?1 AND status = 'refunded' AND refunded_at >= ?2
         ORDER BY refunded_at DESC"
    ))
    .bind(outlet)
    .bind(since_ms)
    .fetch_all(exec)
    .await
}
