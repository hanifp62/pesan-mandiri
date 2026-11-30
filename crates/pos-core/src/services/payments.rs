//! Payment pipeline (05 3.9 `payments.rs`, 5.3, 5.4; 06 SEC-16 to SEC-28).

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use super::flow::{ApplyOutcome, Effects, TxView, apply_status_in_tx, audit_entry};
use crate::api::{CounterOrderView, OrderSnapshot};
use crate::auth::StaffSession;
use crate::codes::is_public_token;
use crate::domain::{ActorKind, AttemptStatus, OrderId, OrderStatus, PaymentMethod, Provider};
use crate::error::{AppError, ErrorCode};
use crate::payments::{GatewayError, PaymentGateway, TxStatus, parse_gross_amount};
use crate::repo::{self, NewPaymentEvent};
use crate::state::AppState;

/// Largest notification body accepted: 16 KiB, 413 above (7.3; 06 SEC-16, SEC-67).
pub const MAX_NOTIFICATION_BYTES: usize = 16 * 1024;

/// Inbox rows handled per worker run, oldest first (7.3).
pub const WORKER_BATCH: usize = 50;

/// Largest raw body kept as evidence (DDL `payment_events.raw_body`).
const MAX_RAW_BODY: usize = 16_384;

/// Answer of `POST /api/payments/midtrans/notify` (4.2, 7.3): 200 `{"ok":true}`; 400, 401,
/// 404, 413, 429 (with `Retry-After`) and 500 with empty bodies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotificationAck {
    /// HTTP status.
    pub status: StatusCode,
    /// Seconds for `Retry-After` (429 only).
    pub retry_after_s: Option<u64>,
}

impl NotificationAck {
    const fn of(status: StatusCode) -> Self {
        Self {
            status,
            retry_after_s: None,
        }
    }
    /// Verified and stored (or a duplicate): 200.
    pub const STORED: Self = Self::of(StatusCode::OK);
    /// Verified but no payment has that `order_id` (another environment): 200.
    pub const UNKNOWN_PAYMENT: Self = Self::of(StatusCode::OK);
    /// Not JSON or required fields missing: 400 (Midtrans retries twice).
    pub const MALFORMED: Self = Self::of(StatusCode::BAD_REQUEST);
    /// Signature mismatch: 401, nothing stored (06 SEC-16).
    pub const INVALID_SIGNATURE: Self = Self::of(StatusCode::UNAUTHORIZED);
    /// Not in Midtrans mode: 404.
    pub const NOT_ENABLED: Self = Self::of(StatusCode::NOT_FOUND);
    /// Body above 16 KiB: 413 (06 SEC-30).
    pub const TOO_LARGE: Self = Self::of(StatusCode::PAYLOAD_TOO_LARGE);
    /// The inbox insert failed: 500 (Midtrans retries).
    pub const STORE_FAILED: Self = Self::of(StatusCode::INTERNAL_SERVER_ERROR);

    /// `Webhook` bucket exhausted: 429 with `Retry-After`.
    pub const fn rate_limited(retry_after_s: u64) -> Self {
        Self {
            status: StatusCode::TOO_MANY_REQUESTS,
            retry_after_s: Some(retry_after_s),
        }
    }

    /// HTTP status of the acknowledgement.
    pub fn status(self) -> StatusCode {
        self.status
    }
}

/// Every acknowledgement carries `Cache-Control: no-store` like every other `/api` answer
/// (5.1); a 429 also carries `Retry-After` (4.5).
impl IntoResponse for NotificationAck {
    fn into_response(self) -> Response {
        let mut res = if self.status == StatusCode::OK {
            (self.status, Json(serde_json::json!({ "ok": true }))).into_response()
        } else {
            self.status.into_response()
        };
        let headers = res.headers_mut();
        headers.insert(
            axum::http::header::CACHE_CONTROL,
            axum::http::HeaderValue::from_static("no-store"),
        );
        if let Some(secs) = self.retry_after_s
            && let Ok(v) = axum::http::HeaderValue::from_str(&secs.to_string())
        {
            headers.insert(axum::http::header::RETRY_AFTER, v);
        }
        res
    }
}

/// Cuts `s` to at most `max` bytes on a character boundary.
fn truncate_utf8(mut s: String, max: usize) -> String {
    if s.len() > max {
        let mut cut = max;
        while cut > 0 && !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
    }
    s
}

fn len_between(v: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&v.len())
}

/// Verify, store in `payment_events` (dedupe), wake the worker, acknowledge; never touches
/// order state (05 5.4 steps 1 to 6).
pub async fn handle_midtrans_notification(
    s: &AppState,
    raw_body: &[u8],
    client_ip: std::net::IpAddr,
) -> NotificationAck {
    if !matches!(s.gateway, PaymentGateway::Midtrans(_)) {
        return NotificationAck::NOT_ENABLED;
    }
    if let Err(retry_after_s) = s.limiter.check(
        crate::ratelimit::Bucket::Webhook,
        &client_ip.to_string(),
        s.now_ms(),
    ) {
        return NotificationAck::rate_limited(retry_after_s);
    }
    if raw_body.len() > MAX_NOTIFICATION_BYTES {
        return NotificationAck::TOO_LARGE;
    }
    let n = match s.gateway.verify_notification(raw_body) {
        Ok(n) => n,
        Err(GatewayError::InvalidSignature) => {
            tracing::warn!(
                security = true,
                event = "webhook_bad_signature",
                "notification rejected"
            );
            return NotificationAck::INVALID_SIGNATURE;
        }
        Err(_) => return NotificationAck::MALFORMED,
    };
    if !len_between(&n.transaction_status, 1, 40)
        || !len_between(&n.status_code, 1, 8)
        || !len_between(&n.gross_amount, 1, 24)
        || !len_between(&n.transaction_id, 1, 200)
        || !len_between(&n.provider_ref, 1, 50)
    {
        return NotificationAck::MALFORMED;
    }
    let payment = match repo::payments::get_by_provider_ref(s.db.read(), &n.provider_ref).await {
        Ok(Some(p)) => p,
        Ok(None) => {
            tracing::warn!(
                security = true,
                event = "payment_unknown_attempt",
                "notification for an unknown attempt"
            );
            if let Err(e) = audit_unknown_attempt(s, &n.transaction_status).await {
                tracing::warn!(
                    event = "unknown_attempt_audit_failed",
                    error = %e,
                    "unknown attempt audit failed"
                );
            }
            return NotificationAck::UNKNOWN_PAYMENT;
        }
        Err(e) => {
            tracing::error!(
                event = "notification_lookup_failed",
                error = %e,
                "notification lookup failed"
            );
            return NotificationAck::STORE_FAILED;
        }
    };
    // 2.12: the webhook names the outlet of the payment it concerns
    crate::http::log_identity(&payment.outlet_id, None);
    let event = NewPaymentEvent {
        organization_id: payment.organization_id.clone(),
        outlet_id: payment.outlet_id.clone(),
        provider: Provider::Midtrans,
        provider_ref: n.provider_ref,
        provider_transaction_id: n.transaction_id,
        transaction_status: n.transaction_status,
        status_code: n.status_code,
        gross_amount: n.gross_amount,
        fraud_status: n.fraud_status,
        raw_body: truncate_utf8(n.raw_body, MAX_RAW_BODY),
        received_at: s.now_ms(),
    };
    let stored = async {
        let mut tx = s.db.begin_write().await?;
        let id = repo::payment_events::insert_dedup(&mut tx, &event).await?;
        tx.commit().await?;
        Ok::<_, sqlx::Error>(id)
    }
    .await;
    match stored {
        Ok(_) => {
            s.payment_wakeup.notify_one();
            NotificationAck::STORED
        }
        Err(e) => {
            tracing::error!(
                event = "notification_store_failed",
                error = %e,
                "notification inbox insert failed"
            );
            NotificationAck::STORE_FAILED
        }
    }
}

async fn audit_unknown_attempt(s: &AppState, transaction_status: &str) -> Result<(), AppError> {
    let Some(org) = repo::outlets::only_organization_id(s.db.read()).await? else {
        return Ok(());
    };
    let mut e = audit_entry(
        &org,
        None,
        s.now_ms(),
        (ActorKind::Gateway, None),
        "payment.unknown_attempt",
        ("payment", None),
    );
    e.after = Some(serde_json::json!({ "transaction_status": transaction_status }));
    let mut tx = s.db.begin_write().await?;
    repo::audit::append(&mut tx, &e).await?;
    tx.commit().await?;
    Ok(())
}

/// `currency` of a stored notification is `IDR` or absent (06 SEC-17).
fn currency_ok(raw_body: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(raw_body)
        .ok()
        .and_then(|v| {
            v.get("currency")
                .and_then(|c| c.as_str())
                .map(str::to_owned)
        })
        .is_none_or(|c| c == "IDR")
}

/// Worker (7.3): unprocessed inbox rows oldest first, at most [`WORKER_BATCH`] per run; Midtrans
/// rows apply the FETCHED status (06 SEC-17), simulator rows the row itself. A row whose status
/// fetch failed is retried at most every 30 s while unprocessed. Returns rows processed.
pub async fn process_payment_events(s: &AppState) -> Result<usize, AppError> {
    let events = repo::payment_events::unprocessed(s.db.read(), 4 * WORKER_BATCH as i64).await?;
    let mut processed = 0;
    let mut handled = 0;
    for ev in events {
        if handled >= WORKER_BATCH {
            break;
        }
        let key = ev.id.to_string();
        if ev.attempts > 0
            && s.limiter
                .peek(
                    crate::ratelimit::Bucket::PaymentEventRetry,
                    &key,
                    s.now_ms(),
                )
                .is_err()
        {
            continue;
        }
        handled += 1;
        let (view, actor) = match ev.provider {
            Provider::Midtrans => match s.gateway.status(&ev.provider_ref).await {
                Ok(Some(st)) => {
                    let mut v = TxView::from_gateway(&st);
                    v.currency_ok = currency_ok(&ev.raw_body);
                    (Some(v), ActorKind::Gateway)
                }
                Ok(None) => (None, ActorKind::Gateway),
                Err(e) => {
                    tracing::warn!(
                        event = "payment_status_fetch_failed",
                        error = %e,
                        event_id = ev.id,
                        outlet_id = %ev.outlet_id,
                        "status fetch failed; retried in 30 s"
                    );
                    let _ = s.limiter.check(
                        crate::ratelimit::Bucket::PaymentEventRetry,
                        &key,
                        s.now_ms(),
                    );
                    repo::payment_events::bump_attempts(s.db.write(), ev.id).await?;
                    continue;
                }
            },
            Provider::Simulator | Provider::Cash => (
                Some(TxView {
                    status: TxStatus::parse(&ev.transaction_status),
                    gross_amount: parse_gross_amount(&ev.gross_amount),
                    fraud_ok: ev.fraud_status.as_deref().is_none_or(|f| f == "accept"),
                    currency_ok: true,
                }),
                ActorKind::System,
            ),
        };
        let now = s.now_ms();
        let mut effects = Effects::default();
        let mut tx = s.db.begin_write().await?;
        if repo::payment_events::is_processed(&mut *tx, ev.id).await? {
            tx.rollback().await?;
            continue;
        }
        let payment = repo::payments::get_by_provider_ref(&mut *tx, &ev.provider_ref).await?;
        let outcome = match (payment, view) {
            (None, _) => ApplyOutcome::UnknownPayment,
            (Some(_), None) => ApplyOutcome::NoChange,
            (Some(p), Some(v)) => {
                apply_status_in_tx(&mut tx, &p.id, &v, now, actor, &mut effects).await?
            }
        };
        match outcome.event_outcome() {
            Some(o) => {
                repo::payment_events::mark_processed(&mut *tx, ev.id, o, now).await?;
                tx.commit().await?;
                effects.run(s).await;
                processed += 1;
            }
            None => {
                tx.rollback().await?;
                let _ = s.limiter.check(
                    crate::ratelimit::Bucket::PaymentEventRetry,
                    &key,
                    s.now_ms(),
                );
                repo::payment_events::bump_attempts(s.db.write(), ev.id).await?;
            }
        }
    }
    Ok(processed)
}

/// `true` when the demo settlement endpoints exist: `POS_DEMO=true` with the simulator
/// (06 SEC-25, 7.7); otherwise every demo call answers 404.
fn demo_enabled(s: &AppState) -> bool {
    s.config.demo_payments_enabled() && matches!(s.gateway, PaymentGateway::Simulator(_))
}

/// The order of a demo payment call: simulator and demo only (06 SEC-25), else 404.
async fn demo_order(s: &AppState, token: &str) -> Result<repo::OrderRow, AppError> {
    if !demo_enabled(s) {
        return Err(AppError::coded(ErrorCode::NotFound));
    }
    if !is_public_token(token) {
        return Err(AppError::coded(ErrorCode::OrderNotFound));
    }
    let order = repo::orders::get_by_token(s.db.read(), token)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::OrderNotFound))?;
    crate::http::log_identity(&order.outlet_id, None);
    Ok(order)
}

/// The open simulator charge of an unpaid QRIS order (409 ORDER_NOT_PAYABLE otherwise).
async fn demo_charge(s: &AppState, order: &repo::OrderRow) -> Result<repo::PaymentRow, AppError> {
    if order.status != OrderStatus::PendingPayment || order.payment_method != PaymentMethod::Qris {
        return Err(AppError::coded(ErrorCode::OrderNotPayable));
    }
    repo::payments::open_for_order(s.db.read(), &order.id)
        .await?
        .filter(|p| p.status == AttemptStatus::Pending && p.provider == Provider::Simulator)
        .ok_or_else(|| AppError::coded(ErrorCode::OrderNotPayable))
}

/// What a demo settlement pays (7.7, 13.2 "late payment after cancel"): the open simulator charge
/// of an unpaid QRIS order ([`demo_charge`]) or, on a cancelled order, its latest simulator
/// attempt whose QR was shown and that took no money yet; the real pipeline then records that
/// money as a late payment (7.3 step 4, D-10: the order is never revived). `Ok(None)` when the
/// late payment is already recorded, so a repeat answers the state; 409 ORDER_NOT_PAYABLE for a
/// cancelled order that never showed a simulator QR.
async fn demo_settle_target(
    s: &AppState,
    order: &repo::OrderRow,
) -> Result<Option<repo::PaymentRow>, AppError> {
    if order.status != OrderStatus::Cancelled {
        return demo_charge(s, order).await.map(Some);
    }
    let latest = repo::payments::latest_for_order(s.db.read(), &order.id)
        .await?
        .filter(|p| {
            p.provider == Provider::Simulator && (p.qr_string.is_some() || p.qr_image_url.is_some())
        })
        .ok_or_else(|| AppError::coded(ErrorCode::OrderNotPayable))?;
    match latest.status {
        AttemptStatus::Pending
        | AttemptStatus::Expired
        | AttemptStatus::Cancelled
        | AttemptStatus::Failed => Ok(Some(latest)),
        AttemptStatus::PaidUnapplied | AttemptStatus::Refunded => Ok(None),
        AttemptStatus::Creating | AttemptStatus::Paid => {
            Err(AppError::coded(ErrorCode::OrderNotPayable))
        }
    }
}

/// 7.7: stores a simulator inbox row (`provider = 'simulator'`, `status_code = '200'`,
/// `gross_amount = "<amount>.00"`, `raw_body = '{"demo":true}'`) for `transaction_status`, audits
/// `demo.settlement` for a settlement, wakes the worker and runs the same pipeline once, so the
/// answer already shows the result.
async fn demo_event(
    s: &AppState,
    payment: &repo::PaymentRow,
    transaction_status: &str,
) -> Result<(), AppError> {
    let provider_ref = payment
        .provider_ref
        .clone()
        .ok_or_else(|| AppError::Internal("simulator attempt without reference".into()))?;
    let now = s.now_ms();
    let transaction_id = payment
        .provider_transaction_id
        .clone()
        .unwrap_or_else(|| format!("SIM-{provider_ref}"));
    let mut tx = s.db.begin_write().await?;
    repo::payment_events::insert_dedup(
        &mut tx,
        &NewPaymentEvent {
            organization_id: payment.organization_id.clone(),
            outlet_id: payment.outlet_id.clone(),
            provider: Provider::Simulator,
            provider_ref,
            provider_transaction_id: transaction_id,
            transaction_status: transaction_status.to_owned(),
            status_code: "200".to_owned(),
            gross_amount: format!("{}.00", payment.amount),
            fraud_status: None,
            raw_body: r#"{"demo":true}"#.to_owned(),
            received_at: now,
        },
    )
    .await?;
    if transaction_status == "settlement" {
        let mut e = audit_entry(
            &payment.organization_id,
            Some(&payment.outlet_id),
            now,
            (ActorKind::System, None),
            "demo.settlement",
            ("payment", Some(payment.id.to_string())),
        );
        e.after =
            Some(serde_json::json!({ "order_id": payment.order_id, "amount": payment.amount }));
        repo::audit::append(&mut tx, &e).await?;
    }
    tx.commit().await?;
    s.payment_wakeup.notify_one();
    process_payment_events(s).await?;
    Ok(())
}

/// `POST /api/demo/orders/{token}/settle` (demo and simulator only, 06 SEC-25, 7.7): a
/// simulator `settlement` through the real pipeline. A paid order answers its snapshot; on a
/// cancelled order whose QR was shown the money becomes a late payment (C-09, 13.2).
pub async fn demo_settle(s: &AppState, token: &str) -> Result<OrderSnapshot, AppError> {
    let order = demo_order(s, token).await?;
    if order.status != OrderStatus::PendingPayment
        && order.payment_status == crate::domain::PaymentStatus::Paid
    {
        return super::ordering::snapshot_of(s, &order).await;
    }
    let Some(payment) = demo_settle_target(s, &order).await? else {
        return super::ordering::snapshot_of(s, &order).await;
    };
    demo_event(s, &payment, "settlement").await?;
    let fresh = repo::orders::get_by_id(s.db.read(), &order.id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::OrderNotFound))?;
    super::ordering::snapshot_of(s, &fresh).await
}

/// `POST /api/demo/orders/{token}/fail`: a simulator `deny` through the same pipeline (7.7);
/// the snapshot then carries `payment_error`.
pub async fn demo_fail(s: &AppState, token: &str) -> Result<OrderSnapshot, AppError> {
    let order = demo_order(s, token).await?;
    let payment = demo_charge(s, &order).await?;
    demo_event(s, &payment, "deny").await?;
    let fresh = repo::orders::get_by_id(s.db.read(), &order.id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::OrderNotFound))?;
    super::ordering::snapshot_of(s, &fresh).await
}

/// `POST /api/demo/staff/orders/{id}/settle` (CashierOps; demo and simulator only, 7.7): settles
/// the QRIS charge of a counter order shown on the cashier screen through the real pipeline.
pub async fn demo_settle_counter(
    s: &AppState,
    who: &StaffSession,
    order: &OrderId,
) -> Result<CounterOrderView, AppError> {
    if !demo_enabled(s) {
        return Err(AppError::coded(ErrorCode::NotFound).for_staff());
    }
    let row = repo::orders::get_in_outlet(s.db.read(), &who.outlet_id, order)
        .await?
        .filter(|o| o.channel == crate::domain::Channel::Cashier)
        .ok_or_else(|| AppError::coded(ErrorCode::OrderNotFound).for_staff())?;
    if row.payment_status != crate::domain::PaymentStatus::Paid
        && let Some(payment) = demo_settle_target(s, &row)
            .await
            .map_err(AppError::for_staff)?
    {
        demo_event(s, &payment, "settlement").await?;
    }
    super::counter::counter_view(s, who, order).await
}
