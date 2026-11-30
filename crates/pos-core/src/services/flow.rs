//! Order and money flows shared by the services (05 5.1 to 5.4, 5.7; 06 SEC-16 to SEC-23):
//! paying an order (queue number from the shared daily counter), cancelling an unpaid order,
//! the two-transaction QRIS charge, and applying a gateway status. Every function here runs
//! inside the caller's write transaction except [`finish_charge`] and [`recheck`], which own
//! theirs; side effects that must wait for the commit (realtime events, the unpaid tracker,
//! gateway cancels) are collected in [`Effects`] and run after `commit()`.

use axum::http::StatusCode;
use sqlx::SqliteConnection;

use crate::api::RefundReason;
use crate::codes::queue_code;
use crate::domain::limits::IDEMPOTENCY_TTL_MS;
use crate::domain::{
    ActorKind, AttemptStatus, CancelReason, OrderId, OrderStatus, OutletId, PaymentId,
    PaymentMethod, PaymentStatus, PublicChange, ServiceMode, StaffId, TransitionKind,
};
use crate::error::{AppError, ErrorCode};
use crate::http::Idempotency;
use crate::payments::{ChargeRequest, GatewayError, GatewayStatus, TxStatus};
use crate::realtime::DomainEvent;
use crate::repo::{self, AuditEntry, NewStatusEvent, OrderRow, OrderUpdate, OutletRow, Patch};
use crate::state::AppState;

/// Something to do after the transaction committed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum After {
    /// Publish a domain event of an outlet.
    Publish(OutletId, DomainEvent),
    /// Forget an order in the in-memory unpaid tracker (06 SEC-14).
    ReleaseUnpaid(OrderId),
    /// Cancel a charge at the gateway (best effort; a 412 triggers a status re-check).
    GatewayCancel(String),
}

/// Post-commit work collected while a transaction runs.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Effects(pub(crate) Vec<After>);

impl Effects {
    /// Queues an event.
    pub(crate) fn publish(&mut self, outlet: &OutletId, event: DomainEvent) {
        self.0.push(After::Publish(outlet.clone(), event));
    }

    /// Queues an unpaid-tracker release.
    pub(crate) fn release_unpaid(&mut self, order: &OrderId) {
        self.0.push(After::ReleaseUnpaid(order.clone()));
    }

    /// Queues a gateway cancel.
    pub(crate) fn gateway_cancel(&mut self, provider_ref: String) {
        self.0.push(After::GatewayCancel(provider_ref));
    }

    /// Publishes and releases; gateway work is skipped (used by [`recheck`], which never
    /// produces any).
    pub(crate) fn run_local(&self, s: &AppState) {
        let now = s.now_ms();
        for a in &self.0 {
            match a {
                After::Publish(outlet, event) => {
                    s.hub.publish(outlet, now, event.clone());
                }
                After::ReleaseUnpaid(order) => s.limiter.release_unpaid(order.as_str()),
                After::GatewayCancel(_) => {}
            }
        }
    }

    /// Runs everything after commit: events first, then gateway cancels (awaited, errors
    /// logged, never surfaced: the local state is already final).
    pub(crate) async fn run(self, s: &AppState) {
        self.run_local(s);
        for a in self.0 {
            if let After::GatewayCancel(provider_ref) = a {
                cancel_at_gateway(s, &provider_ref).await;
            }
        }
    }
}

/// Best-effort gateway cancel after commit (05 5.3): a 412 means the charge can no longer be
/// modified, usually because it settled, so the status is fetched and applied at once.
pub(crate) async fn cancel_at_gateway(s: &AppState, provider_ref: &str) {
    match s.gateway.cancel(provider_ref).await {
        Ok(_) => {}
        Err(GatewayError::Rejected { status_code, .. }) if status_code == "412" => {
            if let Err(e) = recheck(s, provider_ref).await {
                tracing::warn!(
                    event = "cancel_recheck_failed",
                    error = %e,
                    "status re-check after cancel failed"
                );
            }
        }
        Err(e) => {
            tracing::warn!(event = "gateway_cancel_failed", error = %e, "gateway cancel failed")
        }
    }
}

/// A gateway status reduced to what the money decision needs (05 5.4, 06 SEC-17).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TxView {
    /// Parsed `transaction_status`.
    pub(crate) status: TxStatus,
    /// Parsed `gross_amount` (`None` for a fractional or missing amount).
    pub(crate) gross_amount: Option<i64>,
    /// `fraud_status` is `accept` or absent.
    pub(crate) fraud_ok: bool,
    /// `currency` is `IDR` or absent.
    pub(crate) currency_ok: bool,
}

impl TxView {
    /// From a status fetched from the gateway.
    pub(crate) fn from_gateway(st: &GatewayStatus) -> Self {
        Self {
            status: st.status.clone(),
            gross_amount: st.gross_amount,
            fraud_ok: st.fraud_status.as_deref().is_none_or(|f| f == "accept"),
            currency_ok: true,
        }
    }

    /// Settlement or capture with an acceptable fraud status.
    pub(crate) fn is_success(&self) -> bool {
        matches!(self.status, TxStatus::Settlement | TxStatus::Capture) && self.fraud_ok
    }
}

/// What applying a status did (mapped to `payment_events.outcome`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ApplyOutcome {
    /// State changed.
    Applied,
    /// Nothing to change: a duplicate, the same state, or a state already passed (7.3 step 6).
    NoChange,
    /// The amount or currency does not match; nothing applied.
    AmountMismatch,
    /// Money arrived for an order that is paid otherwise or cancelled.
    PaidUnapplied,
    /// No payment with that reference.
    UnknownPayment,
    /// The attempt is still `creating`: retry later, do not mark processed.
    Retry,
}

impl ApplyOutcome {
    /// The `payment_events.outcome` value (`None` for `Retry`).
    pub(crate) fn event_outcome(self) -> Option<crate::domain::EventOutcome> {
        use crate::domain::EventOutcome as E;
        match self {
            Self::Applied => Some(E::Applied),
            Self::NoChange => Some(E::NoChange),
            Self::AmountMismatch => Some(E::AmountMismatch),
            Self::PaidUnapplied => Some(E::PaidUnapplied),
            Self::UnknownPayment => Some(E::UnknownPayment),
            Self::Retry => None,
        }
    }
}

/// What an open attempt becomes when its order is paid by other means (cash confirmation or
/// another attempt's settlement, 3.4.3): a `creating` attempt never got a charge and fails, a
/// `pending` one is cancelled (and its charge expired at the gateway after commit). `None` for
/// every other status, which is not open (`repo::payments::open_for_order` returns only these
/// two); the exhaustive match makes a new status a compile error (3.3).
pub(crate) fn closed_open_attempt(open: AttemptStatus) -> Option<AttemptStatus> {
    match open {
        AttemptStatus::Creating => Some(AttemptStatus::Failed),
        AttemptStatus::Pending => Some(AttemptStatus::Cancelled),
        AttemptStatus::Paid
        | AttemptStatus::Expired
        | AttemptStatus::Failed
        | AttemptStatus::Cancelled
        | AttemptStatus::Refunded
        | AttemptStatus::PaidUnapplied => None,
    }
}

/// An audit entry with no actor details yet.
pub(crate) fn audit_entry(
    organization_id: &crate::domain::OrganizationId,
    outlet: Option<&OutletId>,
    at_ms: i64,
    actor: (ActorKind, Option<&StaffId>),
    action: &'static str,
    target: (&'static str, Option<String>),
) -> AuditEntry {
    AuditEntry {
        organization_id: organization_id.clone(),
        outlet_id: outlet.cloned(),
        at_ms,
        actor_kind: actor.0,
        actor_staff_id: actor.1.cloned(),
        action,
        target_type: target.0,
        target_id: target.1,
        before: None,
        after: None,
        reason: None,
        request_id: None,
    }
}

/// Cash details of a cashier confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CashPay {
    /// Money received.
    pub(crate) received: i64,
    /// Change given.
    pub(crate) change: i64,
    /// Confirming staff member.
    pub(crate) staff: StaffId,
}

/// `pending_payment -> queued` (05 5.1 "paid"): today's business date, the next number of
/// the outlet's shared daily counter, `paid_at`, the payment status, the cash details, and
/// one `paid` status event, all in the caller's transaction. Returns `(queue_no,
/// queue_code)`. Queues `OrderPaid`, `PublicOrderChanged` and the unpaid release.
pub(crate) async fn pay_order_in_tx(
    conn: &mut SqliteConnection,
    outlet: &OutletRow,
    order: &OrderRow,
    now: i64,
    cash: Option<&CashPay>,
    effects: &mut Effects,
) -> Result<(i64, String), AppError> {
    if order.status != OrderStatus::PendingPayment
        || !crate::domain::payment_status_transition(order.payment_status, PaymentStatus::Paid)
    {
        return Err(AppError::coded(ErrorCode::OrderStatusConflict)
            .with_details(serde_json::json!({ "current": order.status })));
    }
    let business_date = crate::time::business_date(now, outlet.utc_offset_minutes)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    let no = repo::queue::next_queue_no(
        conn,
        outlet.organization_id.as_str(),
        outlet.id.as_str(),
        &business_date,
    )
    .await?;
    let prefix = match order.service_mode {
        ServiceMode::DineIn => &outlet.queue_prefix_dine_in,
        ServiceMode::Takeaway => &outlet.queue_prefix_takeaway,
    };
    let code = queue_code(prefix.chars().next().unwrap_or('A'), no);
    let mut u = OrderUpdate::to(OrderStatus::Queued);
    u.payment_status = Some(PaymentStatus::Paid);
    u.queue_no = Patch::Set(no);
    u.queue_code = Patch::Set(code.clone());
    u.business_date = Some(business_date);
    u.paid_at = Patch::Set(now);
    if let Some(c) = cash {
        u.cash_received = Patch::Set(c.received);
        u.change_due = Patch::Set(c.change);
        u.paid_confirmed_by_staff_id = Patch::Set(c.staff.clone());
    } else if order.payment_method == PaymentMethod::Cash {
        // a QRIS settlement closes a bill that was switched to cash (BUILD_SPEC D-69): the
        // method, the freed bill code and the extension counter change in one UPDATE (DDL CHECK)
        u.payment_method = Some(PaymentMethod::Qris);
        u.bill_code = Patch::Clear;
        u.extensions_used = Some(0);
    }
    let rows = repo::orders::set_status(
        conn,
        &order.outlet_id,
        &order.id,
        OrderStatus::PendingPayment,
        &u,
        now,
    )
    .await?;
    if rows != 1 {
        return Err(AppError::coded(ErrorCode::OrderStatusConflict));
    }
    repo::order_events::insert(
        conn,
        &NewStatusEvent {
            organization_id: order.organization_id.clone(),
            outlet_id: order.outlet_id.clone(),
            order_id: order.id.clone(),
            from_status: OrderStatus::PendingPayment,
            to_status: OrderStatus::Queued,
            kind: TransitionKind::Paid,
            staff_id: cash.map(|c| c.staff.clone()),
            at: now,
            announce_at: now,
            announced_at: Some(now),
        },
    )
    .await?;
    effects.publish(
        &order.outlet_id,
        DomainEvent::OrderPaid {
            order_id: order.id.clone(),
        },
    );
    effects.publish(
        &order.outlet_id,
        DomainEvent::PublicOrderChanged {
            order_id: order.id.clone(),
            change: PublicChange::Queued,
        },
    );
    effects.release_unpaid(&order.id);
    Ok((no, code))
}

/// `pending_payment -> cancelled` (05 5.1): the open charge is cancelled (customer, cashier;
/// the gateway cancel runs after commit) or expired (deadline), the payment status follows
/// 05 5.2, and one `cancelled` status event is written. Queues `OrderCancelled`,
/// `PublicOrderChanged` and the unpaid release.
pub(crate) async fn cancel_order_in_tx(
    conn: &mut SqliteConnection,
    order: &OrderRow,
    now: i64,
    reason: CancelReason,
    by_staff: Option<&StaffId>,
    effects: &mut Effects,
) -> Result<(), AppError> {
    if order.status != OrderStatus::PendingPayment {
        return Err(AppError::coded(ErrorCode::OrderNotCancellable));
    }
    let payment_status = match (reason, order.payment_status) {
        (_, PaymentStatus::Failed) => PaymentStatus::Failed,
        (CancelReason::Expired, _) => PaymentStatus::Expired,
        (CancelReason::Customer | CancelReason::Cashier, _) => PaymentStatus::Unpaid,
    };
    if let Some(open) = repo::payments::open_for_order(&mut *conn, &order.id).await? {
        let target = match (open.status, reason) {
            (AttemptStatus::Creating, _) => AttemptStatus::Failed,
            (_, CancelReason::Expired) => AttemptStatus::Expired,
            (_, CancelReason::Customer | CancelReason::Cashier) => AttemptStatus::Cancelled,
        };
        repo::payments::set_status(&mut *conn, &open.id, open.status, target, now).await?;
        if target == AttemptStatus::Cancelled
            && let Some(r) = open.provider_ref.clone()
        {
            effects.gateway_cancel(r);
        }
    }
    let mut u = OrderUpdate::to(OrderStatus::Cancelled);
    u.payment_status = Some(payment_status);
    u.cancel_reason = Patch::Set(reason);
    u.cancelled_at = Patch::Set(now);
    if let Some(staff) = by_staff {
        u.cancelled_by_staff_id = Patch::Set(staff.clone());
    }
    let rows = repo::orders::set_status(
        conn,
        &order.outlet_id,
        &order.id,
        OrderStatus::PendingPayment,
        &u,
        now,
    )
    .await?;
    if rows != 1 {
        return Err(AppError::coded(ErrorCode::OrderNotCancellable));
    }
    repo::order_events::insert(
        conn,
        &NewStatusEvent {
            organization_id: order.organization_id.clone(),
            outlet_id: order.outlet_id.clone(),
            order_id: order.id.clone(),
            from_status: OrderStatus::PendingPayment,
            to_status: OrderStatus::Cancelled,
            kind: TransitionKind::Cancelled,
            staff_id: by_staff.cloned(),
            at: now,
            announce_at: now,
            announced_at: Some(now),
        },
    )
    .await?;
    effects.publish(
        &order.outlet_id,
        DomainEvent::OrderCancelled {
            order_id: order.id.clone(),
            reason,
        },
    );
    effects.publish(
        &order.outlet_id,
        DomainEvent::PublicOrderChanged {
            order_id: order.id.clone(),
            change: PublicChange::Cancelled,
        },
    );
    effects.release_unpaid(&order.id);
    Ok(())
}

/// Inserts a `creating` attempt for `order` (05 5.3 transaction 1). Returns
/// `(payment_id, provider_ref)`. A `provider_ref` collision is retried with a fresh
/// `codes::gateway_ref()` (3.5, at most 5 draws); a second open attempt violates the partial
/// unique index: PAYMENT_IN_PROGRESS.
pub(crate) async fn insert_creating_attempt(
    conn: &mut SqliteConnection,
    s: &AppState,
    order: &OrderRow,
    now: i64,
) -> Result<(PaymentId, String), AppError> {
    for _ in 0..5 {
        let id = PaymentId::generate();
        let provider_ref =
            crate::codes::gateway_ref().map_err(|e| AppError::Internal(e.to_string()))?;
        let inserted = repo::payments::insert(
            conn,
            &repo::NewPayment {
                id: id.clone(),
                organization_id: order.organization_id.clone(),
                outlet_id: order.outlet_id.clone(),
                order_id: order.id.clone(),
                method: PaymentMethod::Qris,
                provider: s.gateway.provider(),
                provider_ref: Some(provider_ref.clone()),
                status: AttemptStatus::Creating,
                amount: order.total,
                paid_at: None,
                cash_received: None,
                change_due: None,
                confirmed_by_staff_id: None,
                now,
            },
        )
        .await;
        match inserted {
            Ok(()) => return Ok((id, provider_ref)),
            Err(e) if repo::payments::is_provider_ref_violation(&e) => continue,
            Err(e) if crate::db::is_unique_violation(&e) => {
                return Err(AppError::coded(ErrorCode::PaymentInProgress));
            }
            Err(e) => return Err(e.into()),
        }
    }
    Err(AppError::coded(ErrorCode::ServiceBusy))
}

/// The idempotency row of a gateway operation: inserted `in_progress` in transaction 1,
/// completed in transaction 2 (05 3.13 step 4).
#[derive(Debug, Clone)]
pub(crate) struct IdemSlot {
    /// Scope (`orders.create:{outlet}`, ...).
    pub(crate) scope: String,
    /// The key and request hash.
    pub(crate) idem: Idempotency,
    /// Status stored on completion.
    pub(crate) status: StatusCode,
}

impl IdemSlot {
    /// Inserts the `in_progress` row (inside transaction 1).
    pub(crate) async fn start(
        &self,
        conn: &mut SqliteConnection,
        now: i64,
    ) -> Result<(), AppError> {
        repo::idempotency::insert_in_progress(
            conn,
            &self.scope,
            &self.idem.key,
            &self.idem.request_hash,
            now,
            now + IDEMPOTENCY_TTL_MS,
        )
        .await?;
        Ok(())
    }
}

/// Steps 2 and 3 of the 05 5.3 charge flow after transaction 1 committed: the gateway call
/// outside any transaction, then transaction 2 (attempt `pending` or `failed`, order payment
/// status, idempotency completed). Publishes `PaymentChanged`. Gateway failures never
/// surface as errors: the snapshot carries `payment_error` (05 7.1).
pub(crate) async fn finish_charge(
    s: &AppState,
    outlet: &OutletRow,
    order_id: &OrderId,
    payment_id: &PaymentId,
    provider_ref: &str,
    idem: Option<&IdemSlot>,
) -> Result<(), AppError> {
    let start = s.now_ms();
    let amount = repo::payments::get(s.db.read(), payment_id)
        .await?
        .map(|p| p.amount)
        .ok_or_else(|| AppError::Internal("charge attempt missing".into()))?;
    let order_time = crate::time::midtrans_order_time(start, outlet.utc_offset_minutes)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    let result = s
        .gateway
        .create_qris(&ChargeRequest {
            provider_ref: provider_ref.to_owned(),
            amount,
            expiry_minutes: outlet.qris_expiry_minutes,
            order_time,
        })
        .await;
    let now = s.now_ms();
    let mut effects = Effects::default();
    let mut tx = s.db.begin_write().await?;
    let order = repo::orders::get_by_id(&mut *tx, order_id)
        .await?
        .ok_or_else(|| AppError::Internal("charged order missing".into()))?;
    match result {
        Ok(charge) => {
            let expires_at = start + outlet.qris_expiry_minutes * 60_000;
            let rows = repo::payments::set_pending(
                &mut *tx,
                payment_id,
                &charge.transaction_id,
                charge.qr_string.as_deref(),
                charge.qr_image_url.as_deref(),
                &charge.gateway_status,
                expires_at,
                now,
            )
            .await?;
            let order_open = order.status == OrderStatus::PendingPayment
                && matches!(
                    order.payment_status,
                    PaymentStatus::Unpaid | PaymentStatus::Failed | PaymentStatus::Pending
                );
            if rows == 1 && order_open {
                let mut u = OrderUpdate::to(OrderStatus::PendingPayment);
                u.payment_status = Some(PaymentStatus::Pending);
                u.payment_expires_at = Patch::Set(expires_at);
                repo::orders::set_status(
                    &mut tx,
                    &order.outlet_id,
                    &order.id,
                    OrderStatus::PendingPayment,
                    &u,
                    now,
                )
                .await?;
            } else if rows == 1 {
                // The order was cancelled or paid while the gateway answered: drop the charge.
                repo::payments::set_status(
                    &mut *tx,
                    payment_id,
                    AttemptStatus::Pending,
                    AttemptStatus::Cancelled,
                    now,
                )
                .await?;
                effects.gateway_cancel(provider_ref.to_owned());
            }
        }
        Err(e) => {
            tracing::warn!(event = "qris_charge_failed", error = %e, "qris charge failed");
            let kind = if AppError::Gateway(e).error_code() == ErrorCode::GatewayUnavailable {
                "charge_failed:unavailable"
            } else {
                "charge_failed:rejected"
            };
            repo::payments::mark_failed(&mut *tx, payment_id, AttemptStatus::Creating, kind, now)
                .await?;
            if order.status == OrderStatus::PendingPayment
                && crate::domain::payment_status_transition(
                    order.payment_status,
                    PaymentStatus::Failed,
                )
            {
                let mut u = OrderUpdate::to(OrderStatus::PendingPayment);
                u.payment_status = Some(PaymentStatus::Failed);
                repo::orders::set_status(
                    &mut tx,
                    &order.outlet_id,
                    &order.id,
                    OrderStatus::PendingPayment,
                    &u,
                    now,
                )
                .await?;
            }
        }
    }
    if let Some(slot) = idem {
        repo::idempotency::complete(
            &mut *tx,
            &slot.scope,
            &slot.idem.key,
            slot.status.as_u16(),
            Some(order_id.as_str()),
            None,
        )
        .await?;
    }
    tx.commit().await?;
    effects.publish(
        &outlet.id,
        DomainEvent::PaymentChanged {
            order_id: order_id.clone(),
        },
    );
    effects.run(s).await;
    Ok(())
}

/// Applies a gateway status to one attempt inside the caller's transaction (7.3 steps 2 to 6;
/// 06 SEC-17, SEC-18, SEC-23). Monotonic: a state already reached is `NoChange`, a paid
/// attempt never goes back.
///
/// - Paid (settlement or capture, fraud accepted) with an amount mismatch: audit
///   `payment.amount_mismatch`, security log, nothing applied.
/// - Paid and the order is still `pending_payment`: settle from `pending`, `expired` or
///   `cancelled` (also a bill switched to cash meanwhile, D-69); another open attempt of the
///   order is cancelled so it cannot be paid twice.
/// - Paid otherwise: `paid_unapplied`, audit `payment.double` (paid by other means) or
///   `payment.late` (cancelled, or a `failed` attempt), `PaymentNeedsRefund`. Never revives a
///   cancelled order (D-10).
/// - `expire` or `cancel` of a `pending` attempt: the attempt ends; when the order is an unpaid
///   QRIS order it is cancelled with reason `expired` and audited `payment.expired_at_gateway`
///   (same as 7.5).
/// - `deny` or `failure` of a `pending` attempt: `failed`, order `payment_status = 'failed'`
///   (the order stays payable).
pub(crate) async fn apply_status_in_tx(
    conn: &mut SqliteConnection,
    payment_id: &PaymentId,
    view: &TxView,
    now: i64,
    actor: ActorKind,
    effects: &mut Effects,
) -> Result<ApplyOutcome, AppError> {
    let Some(payment) = repo::payments::get(&mut *conn, payment_id).await? else {
        return Ok(ApplyOutcome::UnknownPayment);
    };
    let order = repo::orders::get_by_id(&mut *conn, &payment.order_id)
        .await?
        .ok_or_else(|| AppError::Internal("payment without order".into()))?;
    let outlet = repo::outlets::get_by_id(&mut *conn, &order.outlet_id)
        .await?
        .ok_or_else(|| AppError::Internal("order without outlet".into()))?;
    let audit = |action: &'static str| {
        audit_entry(
            &order.organization_id,
            Some(&order.outlet_id),
            now,
            (actor, None),
            action,
            ("payment", Some(payment.id.to_string())),
        )
    };
    if view.is_success() {
        if !view.currency_ok || view.gross_amount != Some(payment.amount) {
            tracing::warn!(
                security = true,
                event = "payment_amount_mismatch",
                "gateway amount differs from the attempt; nothing applied"
            );
            let mut e = audit("payment.amount_mismatch");
            e.after = Some(serde_json::json!({
                "order_id": order.id, "expected": payment.amount, "received": view.gross_amount,
                "currency_ok": view.currency_ok,
            }));
            repo::audit::append(conn, &e).await?;
            return Ok(ApplyOutcome::AmountMismatch);
        }
        return match payment.status {
            AttemptStatus::Paid | AttemptStatus::PaidUnapplied | AttemptStatus::Refunded => {
                Ok(ApplyOutcome::NoChange)
            }
            AttemptStatus::Creating => Ok(ApplyOutcome::Retry),
            // 7.3 step 3: money arrived for an unpaid order, whatever happened to the attempt
            // locally (a race with the sweeper inside the grace window, a switch to cash while
            // the gateway was unreachable, D-69)
            AttemptStatus::Pending | AttemptStatus::Expired | AttemptStatus::Cancelled
                if order.status == OrderStatus::PendingPayment =>
            {
                let rows = repo::payments::mark_paid(
                    &mut *conn,
                    &payment.id,
                    payment.status,
                    AttemptStatus::Paid,
                    now,
                    view.status.as_str(),
                    now,
                )
                .await?;
                if rows != 1 {
                    return Ok(ApplyOutcome::NoChange);
                }
                if let Some(other) = repo::payments::open_for_order(&mut *conn, &order.id).await?
                    && other.id != payment.id
                    && let Some(to) = closed_open_attempt(other.status)
                {
                    repo::payments::set_status(&mut *conn, &other.id, other.status, to, now)
                        .await?;
                    if to == AttemptStatus::Cancelled
                        && let Some(r) = other.provider_ref
                    {
                        effects.gateway_cancel(r);
                    }
                }
                let switched_bill = order.payment_method == PaymentMethod::Cash;
                pay_order_in_tx(conn, &outlet, &order, now, None, effects).await?;
                let mut e = audit("payment.settled");
                e.after = Some(serde_json::json!({
                    "order_id": order.id, "amount": payment.amount, "provider": payment.provider,
                    "switched_bill": switched_bill, "from": payment.status,
                }));
                repo::audit::append(conn, &e).await?;
                Ok(ApplyOutcome::Applied)
            }
            AttemptStatus::Pending
            | AttemptStatus::Expired
            | AttemptStatus::Cancelled
            | AttemptStatus::Failed => {
                let rows = repo::payments::mark_paid(
                    &mut *conn,
                    &payment.id,
                    payment.status,
                    AttemptStatus::PaidUnapplied,
                    now,
                    view.status.as_str(),
                    now,
                )
                .await?;
                if rows != 1 {
                    return Ok(ApplyOutcome::NoChange);
                }
                // the snapshot gains `late_payment` (C-09) with no other change to the order row:
                // bump its `version`, or a phone already on the order drops the `order` event
                // that PaymentNeedsRefund sends (6.5 rule 2; as for a held call, 3.4.6 rule 3)
                repo::orders::touch(&mut *conn, &order.outlet_id, &order.id, now).await?;
                // 7.3 step 4: a second payment of a paid order is `double`; money for a cancelled
                // order (or for an attempt that had already failed) is `late`
                let reason = match order.status {
                    OrderStatus::Queued
                    | OrderStatus::Preparing
                    | OrderStatus::Ready
                    | OrderStatus::Completed
                    | OrderStatus::Voided => RefundReason::DoublePayment,
                    OrderStatus::PendingPayment | OrderStatus::Cancelled => {
                        RefundReason::LatePayment
                    }
                };
                let mut e = audit(match reason {
                    RefundReason::DoublePayment => "payment.double",
                    RefundReason::LatePayment | RefundReason::Voided => "payment.late",
                });
                e.after = Some(serde_json::json!({
                    "order_id": order.id, "amount": payment.amount, "order_status": order.status,
                }));
                repo::audit::append(conn, &e).await?;
                effects.publish(
                    &order.outlet_id,
                    DomainEvent::PaymentNeedsRefund {
                        order_id: order.id.clone(),
                        payment_id: payment.id.clone(),
                        reason,
                    },
                );
                Ok(ApplyOutcome::PaidUnapplied)
            }
        };
    }
    match view.status {
        TxStatus::Pending => Ok(ApplyOutcome::NoChange),
        TxStatus::Expire | TxStatus::Cancel => {
            if payment.status != AttemptStatus::Pending {
                return Ok(ApplyOutcome::NoChange);
            }
            let to = if view.status == TxStatus::Expire {
                AttemptStatus::Expired
            } else {
                AttemptStatus::Cancelled
            };
            let rows = repo::payments::set_status_with_gateway(
                &mut *conn,
                &payment.id,
                AttemptStatus::Pending,
                to,
                view.status.as_str(),
                now,
            )
            .await?;
            if rows != 1 {
                return Ok(ApplyOutcome::NoChange);
            }
            if order.status == OrderStatus::PendingPayment
                && order.payment_method == PaymentMethod::Qris
            {
                cancel_order_in_tx(conn, &order, now, CancelReason::Expired, None, effects).await?;
                let mut e = audit("payment.expired_at_gateway");
                e.after = Some(serde_json::json!({
                    "order_id": order.id, "gateway_status": view.status.as_str(),
                }));
                repo::audit::append(conn, &e).await?;
            } else {
                effects.publish(
                    &order.outlet_id,
                    DomainEvent::PaymentChanged {
                        order_id: order.id.clone(),
                    },
                );
            }
            Ok(ApplyOutcome::Applied)
        }
        TxStatus::Deny | TxStatus::Failure => {
            if payment.status != AttemptStatus::Pending {
                return Ok(ApplyOutcome::NoChange);
            }
            let rows = repo::payments::set_status_with_gateway(
                &mut *conn,
                &payment.id,
                AttemptStatus::Pending,
                AttemptStatus::Failed,
                view.status.as_str(),
                now,
            )
            .await?;
            if rows != 1 {
                return Ok(ApplyOutcome::NoChange);
            }
            if order.status == OrderStatus::PendingPayment
                && order.payment_status == PaymentStatus::Pending
            {
                let mut u = OrderUpdate::to(OrderStatus::PendingPayment);
                u.payment_status = Some(PaymentStatus::Failed);
                repo::orders::set_status(
                    conn,
                    &order.outlet_id,
                    &order.id,
                    OrderStatus::PendingPayment,
                    &u,
                    now,
                )
                .await?;
            }
            effects.publish(
                &order.outlet_id,
                DomainEvent::PaymentChanged {
                    order_id: order.id.clone(),
                },
            );
            Ok(ApplyOutcome::Applied)
        }
        TxStatus::Settlement
        | TxStatus::Capture
        | TxStatus::Refund
        | TxStatus::PartialRefund
        | TxStatus::Authorize
        | TxStatus::Other(_) => Ok(ApplyOutcome::NoChange),
    }
}

/// [`apply_status_in_tx`] in its own write transaction; runs the effects after commit.
pub(crate) async fn apply_in_own_tx(
    s: &AppState,
    payment_id: &PaymentId,
    view: &TxView,
    actor: ActorKind,
) -> Result<ApplyOutcome, AppError> {
    let now = s.now_ms();
    let mut effects = Effects::default();
    let mut tx = s.db.begin_write().await?;
    let outcome = apply_status_in_tx(&mut tx, payment_id, view, now, actor, &mut effects).await?;
    tx.commit().await?;
    effects.run_local(s);
    Ok(outcome)
}

/// Fetches the gateway status of `provider_ref` and applies it (customer check, sweeper,
/// switch and cancel pre-checks, 412 after a cancel). `Ok(None)` when the gateway keeps no
/// record (simulator, Midtrans 404).
pub(crate) async fn recheck(
    s: &AppState,
    provider_ref: &str,
) -> Result<Option<ApplyOutcome>, AppError> {
    let Some(st) = s.gateway.status(provider_ref).await? else {
        return Ok(None);
    };
    let Some(payment) = repo::payments::get_by_provider_ref(s.db.read(), provider_ref).await?
    else {
        return Ok(None);
    };
    let outcome = apply_in_own_tx(
        s,
        &payment.id,
        &TxView::from_gateway(&st),
        ActorKind::Gateway,
    )
    .await?;
    Ok(Some(outcome))
}

/// The marker of a charge that was closed locally while the gateway could not be reached; the
/// sweeper retries its expire call (7.4 step 4, 7.5 "Pending expiries"), and the customer bill
/// shows `qris_disabled_notice` meanwhile (D-09).
pub(crate) const EXPIRE_PENDING: &str = "expire_pending";

/// What the 7.4 pre-step left for the caller's local transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChargeExit {
    /// No live charge remains at the gateway (none open, not pending, expired, or unknown to the
    /// gateway): the local transaction closes the open attempt, if any.
    Clear,
    /// The gateway could not be reached in step 2 or 3 (7.4 step 4): a new QRIS is refused with
    /// 503 GATEWAY_UNAVAILABLE; a switch to cash or a cancel proceeds and marks the attempt
    /// `cancelled` with `gateway_status = 'expire_pending'`.
    Unreachable,
}

/// 7.4 steps 1 to 4 on the open charge of `order`, before `change_payment`,
/// `cancel_by_customer`, `switch_counter_to_cash` and `cancel_counter_order` run their local
/// transaction (06 SEC-21, SEC-68):
///
/// 1. a `creating` attempt (a charge in flight): 409 PAYMENT_IN_PROGRESS;
/// 2. `gateway.status(ref)`: a paid answer is settled as 7.3 step 3 and answers 409
///    ORDER_ALREADY_PAID (customer surface; callers re-shape it for staff);
/// 3. otherwise `gateway.expire(ref)`; a settlement in that answer is handled as step 2;
/// 4. a gateway that cannot be reached in 2 or 3 gives [`ChargeExit::Unreachable`].
///
/// Non-paid answers are not applied here: the caller's transaction closes the attempt, so a
/// switch to cash never cancels the order.
pub(crate) async fn end_open_charge(
    s: &AppState,
    order: &OrderRow,
) -> Result<ChargeExit, AppError> {
    let Some(open) = repo::payments::open_for_order(s.db.read(), &order.id).await? else {
        return Ok(ChargeExit::Clear);
    };
    if open.status == AttemptStatus::Creating {
        return Err(AppError::coded(ErrorCode::PaymentInProgress));
    }
    let Some(provider_ref) = open.provider_ref.clone() else {
        return Ok(ChargeExit::Clear);
    };
    let settled = |view: &TxView| view.is_success();
    match s.gateway.status(&provider_ref).await {
        Ok(Some(st)) => {
            let view = TxView::from_gateway(&st);
            if settled(&view) {
                return settle_then_already_paid(s, &open.id, &view, &order.id).await;
            }
            if matches!(
                st.status,
                TxStatus::Expire | TxStatus::Cancel | TxStatus::Deny | TxStatus::Failure
            ) {
                // the gateway already ended this charge: nothing live remains
                return Ok(ChargeExit::Clear);
            }
        }
        Ok(None) => {}
        Err(e) => {
            tracing::warn!(
                event = "switch_status_check_failed",
                error = %e,
                "status check before a switch or cancel failed"
            );
            return Ok(ChargeExit::Unreachable);
        }
    }
    match s.gateway.expire(&provider_ref).await {
        Ok(Some(st)) => {
            let view = TxView::from_gateway(&st);
            if settled(&view) {
                return settle_then_already_paid(s, &open.id, &view, &order.id).await;
            }
            Ok(ChargeExit::Clear)
        }
        Ok(None) => Ok(ChargeExit::Clear),
        Err(GatewayError::Rejected { status_code, .. }) if status_code == "412" => {
            // the charge can no longer be modified: find out why before giving up the QR
            match s.gateway.status(&provider_ref).await {
                Ok(Some(st)) => {
                    let view = TxView::from_gateway(&st);
                    if settled(&view) {
                        return settle_then_already_paid(s, &open.id, &view, &order.id).await;
                    }
                    Ok(if st.status == TxStatus::Pending {
                        ChargeExit::Unreachable
                    } else {
                        ChargeExit::Clear
                    })
                }
                Ok(None) => Ok(ChargeExit::Clear),
                Err(_) => Ok(ChargeExit::Unreachable),
            }
        }
        Err(e) => {
            tracing::warn!(
                event = "switch_expire_failed",
                error = %e,
                "gateway expire before a switch or cancel failed"
            );
            Ok(ChargeExit::Unreachable)
        }
    }
}

/// Settles a paid answer found by [`end_open_charge`] (7.3 step 3, or step 4 when the order was
/// paid otherwise meanwhile) and answers 409 ORDER_ALREADY_PAID (customer surface): nothing new
/// is created (06 SEC-21).
async fn settle_then_already_paid(
    s: &AppState,
    payment_id: &PaymentId,
    view: &TxView,
    order_id: &OrderId,
) -> Result<ChargeExit, AppError> {
    apply_in_own_tx(s, payment_id, view, ActorKind::Gateway).await?;
    let fresh = repo::orders::get_by_id(s.db.read(), order_id).await?;
    Err(
        AppError::coded(ErrorCode::OrderAlreadyPaid).with_details(serde_json::json!({
            "queue_code": fresh.and_then(|o| o.queue_code),
        })),
    )
}

/// 7.4 step 5, inside the caller's local transaction: the open attempt of `order` becomes `to`
/// (`cancelled` for a switch to cash or a cancel, `expired` before a new QRIS); after
/// [`ChargeExit::Unreachable`] it also gets `gateway_status = 'expire_pending'` so the sweeper
/// retries the expire call. A `creating` attempt found now (a charge started meanwhile) answers
/// 409 PAYMENT_IN_PROGRESS.
pub(crate) async fn close_open_attempt(
    conn: &mut SqliteConnection,
    order: &OrderId,
    to: AttemptStatus,
    exit: ChargeExit,
    now: i64,
) -> Result<(), AppError> {
    let Some(open) = repo::payments::open_for_order(&mut *conn, order).await? else {
        return Ok(());
    };
    if open.status == AttemptStatus::Creating {
        return Err(AppError::coded(ErrorCode::PaymentInProgress));
    }
    let rows = match exit {
        ChargeExit::Unreachable => {
            repo::payments::set_status_with_gateway(
                &mut *conn,
                &open.id,
                open.status,
                AttemptStatus::Cancelled,
                EXPIRE_PENDING,
                now,
            )
            .await?
        }
        ChargeExit::Clear => {
            repo::payments::set_status(&mut *conn, &open.id, open.status, to, now).await?
        }
    };
    if rows == 1 {
        Ok(())
    } else {
        Err(AppError::coded(ErrorCode::PaymentInProgress))
    }
}
