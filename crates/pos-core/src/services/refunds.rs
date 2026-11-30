//! Void and refunds (4.2 `refunds.rs`, 7.6; D-19, D-20, D-73; 06 SEC-42).

use std::collections::HashMap;

use axum::http::StatusCode;
use sqlx::SqliteConnection;

use super::auth::verify_step_up;
use super::flow::audit_entry;
use super::views::{name_of, staff_names, staff_view};
use super::{IdemStart, idempotency_begin, idempotency_complete_local, replayed, scopes};
use crate::api::{
    Approver, LoginContext, MarkRefundedRequest, RefundNeeded, RefundReason, RefundStatus,
    StaffOrderView, VoidRequest, VoidResult,
};
use crate::auth::{StaffSession, permission};
use crate::domain::{
    ActorKind, AttemptStatus, OrderId, OrderStatus, OutletId, PaymentId, PaymentMethod,
    PaymentStatus, PublicChange, RefundMethod, Role, StaffId, TransitionKind,
};
use crate::error::{AppError, ErrorCode};
use crate::http::{Idempotency, Idempotent};
use crate::realtime::DomainEvent;
use crate::repo::{self, NewStatusEvent, OrderRow, OrderUpdate, Patch, PaymentRow};
use crate::state::AppState;

/// How far back "Perlu Pengembalian Uang" looks (7 days, like the cashier alerts).
const REFUND_WINDOW_MS: i64 = 7 * 24 * 3_600_000;

/// Owner or manager (defense in depth behind `RequireRole<ManagerOps>`); 403 FORBIDDEN names
/// the route's permission (5.8 C-20; the phrase comes from `pos_ui::copy::action_label`).
fn require_managers(who: &StaffSession, permission: &'static str) -> Result<(), AppError> {
    if matches!(who.role, Role::Owner | Role::Manager) {
        Ok(())
    } else {
        Err(AppError::coded(ErrorCode::Forbidden)
            .with_details(serde_json::json!({ "permission": permission }))
            .for_staff())
    }
}

/// The 5.2 row of one payment that needs (or needed) a refund.
pub(crate) fn refund_row(
    p: &PaymentRow,
    order: Option<&OrderRow>,
    names: &HashMap<StaffId, String>,
) -> RefundNeeded {
    // the applied payment settled in the transaction that paid the order (same `paid_at`); a
    // late or double payment settled at another time, also after it is marked refunded
    let applied = |o: &OrderRow| {
        p.status != AttemptStatus::PaidUnapplied && o.paid_at.is_some() && p.paid_at == o.paid_at
    };
    let reason = match order {
        Some(o) if o.status == OrderStatus::Voided && applied(o) => RefundReason::Voided,
        Some(o) if o.paid_at.is_some() => RefundReason::DoublePayment,
        _ => RefundReason::LatePayment,
    };
    RefundNeeded {
        payment_id: p.id.clone(),
        order_id: p.order_id.clone(),
        queue_code: order.and_then(|o| o.queue_code.clone()),
        amount: p.amount,
        method: p.method,
        reason,
        at: match reason {
            RefundReason::Voided => order.and_then(|o| o.voided_at).unwrap_or(p.updated_at),
            RefundReason::LatePayment | RefundReason::DoublePayment => {
                p.paid_at.unwrap_or(p.updated_at)
            }
        },
        payment_ref: p.provider_ref.clone(),
        status: if p.status == AttemptStatus::Refunded {
            RefundStatus::Refunded
        } else {
            RefundStatus::Pending
        },
        refund_method: p.refund_method,
        refunded_at: p.refunded_at,
        refunded_by_name: name_of(names, p.refunded_by_staff_id.as_ref()),
    }
}

async fn row_of(
    conn: &mut SqliteConnection,
    outlet: &OutletId,
    p: &PaymentRow,
) -> Result<RefundNeeded, AppError> {
    let order = repo::orders::get_in_outlet(&mut *conn, outlet, &p.order_id).await?;
    let names = staff_names(conn, outlet).await?;
    Ok(refund_row(p, order.as_ref(), &names))
}

/// `POST /api/admin/orders/{id}/void` (ManagerOps + owner step-up, 7.6). Order of checks:
/// `step_up_pin` present (403 STEP_UP_REQUIRED, `details.form = "void"`); the approver: a
/// manager naming no owner while several are active is 422 VALIDATION_FAILED on
/// `approver_staff_id` (`required`, 4.7; nothing audited, no PIN attempt spent), a named
/// approver that is not an active owner of the outlet is 403 APPROVER_INVALID with
/// `details.field = "approver_staff_id"` (3.4.1, audited `order.void_denied`); the approver's
/// PIN (403 APPROVER_INVALID with `details.attempts_left`, audited `order.void_denied`; 423
/// STAFF_LOCKED); then `reason` 3..200 and `refund` (422; `gateway_dashboard` only for QRIS).
/// Scope `orders.void:{order}`.
pub async fn void_order(
    s: &AppState,
    who: &StaffSession,
    order: &OrderId,
    req: VoidRequest,
    ctx: LoginContext,
    idem: &Idempotency,
) -> Result<Idempotent<VoidResult>, AppError> {
    void_in(s, who, order, req, ctx, idem)
        .await
        .map_err(AppError::for_staff)
}

async fn void_in(
    s: &AppState,
    who: &StaffSession,
    order: &OrderId,
    req: VoidRequest,
    ctx: LoginContext,
    idem: &Idempotency,
) -> Result<Idempotent<VoidResult>, AppError> {
    require_managers(who, permission::ORDER_VOID)?;
    let Some(pin) = req.step_up_pin.as_deref().filter(|p| !p.is_empty()) else {
        return Err(AppError::coded(ErrorCode::StepUpRequired)
            .with_details(serde_json::json!({ "form": "void" })));
    };
    let approver = match verify_step_up(s, who, req.approver_staff_id.as_ref(), pin, &ctx).await {
        Ok(id) => id,
        Err(e) => {
            if e.error_code() == ErrorCode::ApproverInvalid {
                let now = s.now_ms();
                let mut entry = audit_entry(
                    &who.organization_id,
                    Some(&who.outlet_id),
                    now,
                    (ActorKind::Staff, Some(&who.staff_id)),
                    "order.void_denied",
                    ("order", Some(order.to_string())),
                );
                entry.after = Some(serde_json::json!({ "approver": req.approver_staff_id }));
                let mut tx = s.db.begin_write().await?;
                repo::audit::append(&mut tx, &entry).await?;
                tx.commit().await?;
            }
            return Err(e);
        }
    };
    let reason =
        crate::text::VOID_REASON.required("reason", req.reason.as_deref().unwrap_or(""))?;
    let Some(refund) = req.refund else {
        return Err(AppError::field(
            "refund",
            "required",
            "Pilih cara pengembalian uang.",
        ));
    };
    let scope = scopes::orders_void(order);
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    if let IdemStart::Replay {
        status,
        resource_id,
        ..
    } = idempotency_begin(&mut tx, &scope, idem, now).await?
    {
        let id = OrderId(resource_id.unwrap_or_default());
        let result = result_in_tx(&mut tx, who, &id).await?;
        tx.rollback().await?;
        return replayed(status, &result);
    }
    let row = repo::orders::get_in_outlet(&mut *tx, &who.outlet_id, order)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::OrderNotFound))?;
    if !matches!(
        row.status,
        OrderStatus::Queued | OrderStatus::Preparing | OrderStatus::Ready | OrderStatus::Completed
    ) || row.payment_status != PaymentStatus::Paid
    {
        return Err(
            AppError::coded(ErrorCode::OrderStatusConflict).with_details(serde_json::json!({
                "current": row.status,
                "queue_code": row.queue_code,
                "status": row.status.staff_label(),
            })),
        );
    }
    let paid = repo::payments::paid_for_order(&mut *tx, &row.id).await?;
    let method = paid.as_ref().map_or(row.payment_method, |p| p.method);
    if refund == RefundMethod::GatewayDashboard && method != PaymentMethod::Qris {
        return Err(AppError::field(
            "refund",
            "invalid",
            "Pesanan tunai dikembalikan dengan uang tunai.",
        ));
    }
    let refund_now = refund == RefundMethod::CashReturned;
    let mut u = OrderUpdate::to(OrderStatus::Voided);
    if refund_now {
        u.payment_status = Some(PaymentStatus::Refunded);
    }
    u.void_reason = Patch::Set(reason.clone());
    u.voided_by_staff_id = Patch::Set(approver.clone());
    u.voided_at = Patch::Set(now);
    let rows =
        repo::orders::set_status(&mut tx, &row.outlet_id, &row.id, row.status, &u, now).await?;
    if rows != 1 {
        return Err(AppError::coded(ErrorCode::OrderStatusConflict)
            .with_details(serde_json::json!({ "current": row.status })));
    }
    if let Some(p) = paid.as_ref().filter(|_| refund_now) {
        repo::payments::mark_refunded(
            &mut *tx,
            &p.id,
            AttemptStatus::Paid,
            RefundMethod::CashReturned,
            &approver,
            now,
        )
        .await?;
    }
    repo::order_events::insert(
        &mut tx,
        &NewStatusEvent {
            organization_id: row.organization_id.clone(),
            outlet_id: row.outlet_id.clone(),
            order_id: row.id.clone(),
            from_status: row.status,
            to_status: OrderStatus::Voided,
            kind: TransitionKind::Voided,
            staff_id: Some(who.staff_id.clone()),
            at: now,
            announce_at: now,
            announced_at: Some(now),
        },
    )
    .await?;
    let mut e = audit_entry(
        &row.organization_id,
        Some(&row.outlet_id),
        now,
        (ActorKind::Staff, Some(&who.staff_id)),
        "order.voided",
        ("order", Some(row.id.to_string())),
    );
    e.after = Some(serde_json::json!({
        "amount": row.total, "method": method, "refund": refund,
        "initiator": who.staff_id, "approver": approver,
    }));
    e.reason = Some(reason);
    repo::audit::append(&mut tx, &e).await?;
    idempotency_complete_local(
        &mut tx,
        &scope,
        idem,
        StatusCode::OK,
        Some(row.id.as_str()),
        None,
        now,
    )
    .await?;
    let result = result_in_tx(&mut tx, who, order).await?;
    tx.commit().await?;
    s.hub.publish(
        &row.outlet_id,
        now,
        DomainEvent::OrderVoided {
            order_id: row.id.clone(),
        },
    );
    s.hub.publish(
        &row.outlet_id,
        now,
        DomainEvent::PublicOrderChanged {
            order_id: row.id.clone(),
            change: PublicChange::Voided,
        },
    );
    if let (Some(p), false) = (paid.as_ref(), refund_now) {
        s.hub.publish(
            &row.outlet_id,
            now,
            DomainEvent::PaymentNeedsRefund {
                order_id: row.id.clone(),
                payment_id: p.id.clone(),
                reason: RefundReason::Voided,
            },
        );
    }
    Ok(Idempotent::Fresh {
        status: StatusCode::OK,
        body: result,
    })
}

async fn result_in_tx(
    conn: &mut SqliteConnection,
    who: &StaffSession,
    order: &OrderId,
) -> Result<VoidResult, AppError> {
    let row = repo::orders::get_in_outlet(&mut *conn, &who.outlet_id, order)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::OrderNotFound))?;
    let names = staff_names(conn, &who.outlet_id).await?;
    let view: StaffOrderView = staff_view(conn, &row, &names).await?;
    let settled = repo::payments::settled_for_order(&mut *conn, &row.id).await?;
    let refund = settled
        .iter()
        .find(|p| p.status != AttemptStatus::PaidUnapplied)
        .map(|p| refund_row(p, Some(&row), &names));
    Ok(VoidResult {
        order: view,
        refund,
    })
}

/// `GET /api/admin/refunds` (ManagerOps, "Perlu Pengembalian Uang"): every pending refund
/// first (late or double payments still `paid_unapplied`, and `paid` payments of voided orders),
/// oldest first, then the payments marked refunded in the last 7 days, newest first.
pub async fn refunds_needed(
    s: &AppState,
    who: &StaffSession,
) -> Result<Vec<RefundNeeded>, AppError> {
    require_managers(who, permission::REPORT_VIEW)?;
    let now = s.now_ms();
    let mut conn = s.db.read().acquire().await?;
    let mut pending =
        repo::payments::refunds_needed(&mut *conn, &who.outlet_id, 0, i64::MAX).await?;
    pending.extend(repo::payments::void_refunds_pending(&mut *conn, &who.outlet_id, 0).await?);
    pending.sort_by_key(|p| (p.paid_at.unwrap_or(p.updated_at), p.created_at));
    let refunded =
        repo::payments::refunded_since(&mut *conn, &who.outlet_id, now - REFUND_WINDOW_MS).await?;
    let names = staff_names(&mut conn, &who.outlet_id).await?;
    let mut out = Vec::with_capacity(pending.len() + refunded.len());
    for p in pending.iter().chain(refunded.iter()) {
        let order = repo::orders::get_in_outlet(&mut *conn, &who.outlet_id, &p.order_id).await?;
        out.push(refund_row(p, order.as_ref(), &names));
    }
    Ok(out)
}

/// `GET /api/admin/approvers` (ManagerOps): the active owners of the session outlet for the
/// void dialog (D-73).
pub async fn void_approvers(s: &AppState, who: &StaffSession) -> Result<Vec<Approver>, AppError> {
    require_managers(who, permission::ORDER_VOID)?;
    let staff = repo::staff::list(s.db.read(), &who.outlet_id).await?;
    Ok(staff
        .into_iter()
        .filter(|st| st.role == Role::Owner && st.is_active)
        .map(|st| Approver {
            staff_id: st.id,
            display_name: st.display_name,
        })
        .collect())
}

/// `POST /api/admin/payments/{payment_id}/mark-refunded` (OwnerOnly, 7.6): a `paid` payment of
/// a voided order or a `paid_unapplied` payment (else 409 REFUND_NOT_NEEDED).
pub async fn mark_refunded(
    s: &AppState,
    who: &StaffSession,
    payment: &PaymentId,
    req: MarkRefundedRequest,
) -> Result<RefundNeeded, AppError> {
    if who.role != Role::Owner {
        // 4.7 "Mark refund done" has no 06 2.6 row; SEC-18 puts `paid -> refunded` in the
        // void flow, so the 403 names `order.void` (owner only, like the void approval)
        return Err(AppError::coded(ErrorCode::Forbidden)
            .with_details(serde_json::json!({ "permission": permission::ORDER_VOID }))
            .for_staff());
    }
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let p = repo::payments::get(&mut *tx, payment)
        .await?
        .filter(|p| p.outlet_id == who.outlet_id)
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    let order = repo::orders::get_in_outlet(&mut *tx, &who.outlet_id, &p.order_id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    let voided_paid = p.status == AttemptStatus::Paid && order.status == OrderStatus::Voided;
    if !(voided_paid || p.status == AttemptStatus::PaidUnapplied) {
        return Err(AppError::coded(ErrorCode::RefundNotNeeded).for_staff());
    }
    let rows =
        repo::payments::mark_refunded(&mut *tx, &p.id, p.status, req.method, &who.staff_id, now)
            .await?;
    if rows != 1 {
        return Err(AppError::coded(ErrorCode::RefundNotNeeded).for_staff());
    }
    if voided_paid {
        let mut u = OrderUpdate::to(OrderStatus::Voided);
        u.payment_status = Some(PaymentStatus::Refunded);
        repo::orders::set_status(
            &mut tx,
            &order.outlet_id,
            &order.id,
            OrderStatus::Voided,
            &u,
            now,
        )
        .await?;
    } else {
        // only the payment row changes for a late or double payment: bump the order's `version`
        // so the phone's C-09 shows the refund (PaymentRefunded sends `order`, 6.5 rule 2)
        repo::orders::touch(&mut tx, &order.outlet_id, &order.id, now).await?;
    }
    let mut e = audit_entry(
        &who.organization_id,
        Some(&who.outlet_id),
        now,
        (ActorKind::Staff, Some(&who.staff_id)),
        "payment.refunded",
        ("payment", Some(p.id.to_string())),
    );
    e.after = Some(serde_json::json!({ "amount": p.amount, "method": req.method }));
    repo::audit::append(&mut tx, &e).await?;
    let fresh = repo::payments::get(&mut *tx, payment)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    let view = row_of(&mut tx, &who.outlet_id, &fresh).await?;
    tx.commit().await?;
    s.hub.publish(
        &who.outlet_id,
        now,
        DomainEvent::PaymentRefunded {
            order_id: p.order_id.clone(),
            payment_id: p.id.clone(),
        },
    );
    Ok(view)
}
