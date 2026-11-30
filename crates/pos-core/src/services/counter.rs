//! Counter orders entered by a cashier (4.2 `counter.rs`; 06 SEC-33): always takeaway, channel
//! `cashier`, priced by the server with the `COUNTER` line limits; cash is paid in the same
//! transaction, QRIS is shown on the cashier screen.

use axum::http::StatusCode;

use super::cashier::{cash_insufficient, check_cash_amount};
use super::flow::{
    CashPay, ChargeExit, Effects, IdemSlot, audit_entry, cancel_order_in_tx, close_open_attempt,
    end_open_charge, finish_charge, pay_order_in_tx,
};
use super::ordering::{
    Created, NewNickname, NewOrderSpec, QrImageSource, active_qr_source, create_order,
    insert_cash_payment, snapshot_of,
};
use super::quote::{LineLimits, OrderContext};
use super::views::{absolute_url, cash_confirmed, staff_names, staff_view};
use super::{
    IdemStart, idempotency_begin, idempotency_complete_local, idempotency_peek, outlet_of,
    replayed, scopes,
};
use crate::api::{
    CashConfirmed, CounterOrderCreated, CounterOrderRequest, CounterOrderView, CounterPayment,
    QrTarget, SwitchToCashRequest,
};
use crate::auth::StaffSession;
use crate::domain::{
    ActorKind, AttemptStatus, CancelReason, Channel, OrderId, OrderStatus, PaymentMethod,
    PaymentStatus, ServiceMode,
};
use crate::error::{AppError, ErrorCode};
use crate::http::{Idempotency, Idempotent};
use crate::realtime::DomainEvent;
use crate::repo::{self, OrderRow, OrderUpdate};
use crate::state::AppState;

/// `POST /api/staff/orders` (201 `CounterOrderCreated`): cash is inserted as `queued` and paid
/// in one transaction (`amount_received >= total`, no bill code); QRIS starts a charge (7.2)
/// shown on the cashier screen. No price field exists (06 SEC-33). Scope
/// `counter.create:{staff}`; audits `order.counter_created`. The only function of
/// `counter.rs` whose errors keep the default Customer surface (5.8, D-74): a counter order is
/// a cart, not a bill, so a stale `expected_total` answers the cart variant of TOTAL_CHANGED.
pub async fn create_counter_order(
    s: &AppState,
    who: &StaffSession,
    req: CounterOrderRequest,
    idem: &Idempotency,
) -> Result<Idempotent<CounterOrderCreated>, AppError> {
    let outlet = outlet_of(s, &who.outlet_id).await?;
    let (method, counter_cash) = match req.payment {
        CounterPayment::Cash { amount_received } => {
            check_cash_amount("payment.amount_received", amount_received)?;
            if amount_received < req.expected_total {
                return Err(cash_insufficient(req.expected_total - amount_received));
            }
            (
                PaymentMethod::Cash,
                Some((amount_received, who.staff_id.clone())),
            )
        }
        CounterPayment::Qris => (PaymentMethod::Qris, None),
    };
    let scope = scopes::counter_create(&who.staff_id);
    let context = OrderContext {
        outlet: outlet.clone(),
        table: None,
        channel: Channel::Cashier,
        table_source: None,
    };
    let spec = NewOrderSpec {
        context: &context,
        service_mode: ServiceMode::Takeaway,
        nickname: NewNickname::Input(req.nickname.as_deref()),
        payment_method: method,
        lines: &req.lines,
        expected_total: Some(req.expected_total),
        created_by: Some(who.staff_id.clone()),
        customer: None,
        scope: scope.clone(),
        idem,
        counter_cash,
        replaces: None,
        device_hash: None,
        limits: LineLimits::COUNTER,
    };
    match create_order(s, spec).await? {
        Created::Replay {
            status,
            resource_id,
        } => {
            let id = OrderId(resource_id.unwrap_or_default());
            replayed(status, &created_view(s, who, &id).await?)
        }
        Created::Fresh {
            order_id,
            charge,
            outlet,
        } => {
            if let Some((payment_id, provider_ref)) = charge {
                let slot = IdemSlot {
                    scope,
                    idem: idem.clone(),
                    status: StatusCode::CREATED,
                };
                finish_charge(
                    s,
                    &outlet,
                    &order_id,
                    &payment_id,
                    &provider_ref,
                    Some(&slot),
                )
                .await?;
            }
            Ok(Idempotent::Fresh {
                status: StatusCode::CREATED,
                body: created_view(s, who, &order_id).await?,
            })
        }
    }
}

/// A counter order of the session outlet (404 ORDER_NOT_FOUND otherwise, 06 SEC-37).
async fn counter_order(
    s: &AppState,
    who: &StaffSession,
    id: &OrderId,
) -> Result<OrderRow, AppError> {
    repo::orders::get_in_outlet(s.db.read(), &who.outlet_id, id)
        .await?
        .filter(|o| o.channel == Channel::Cashier)
        .ok_or_else(|| AppError::coded(ErrorCode::OrderNotFound).for_staff())
}

async fn created_view(
    s: &AppState,
    who: &StaffSession,
    id: &OrderId,
) -> Result<CounterOrderCreated, AppError> {
    let view = counter_view(s, who, id).await?;
    let row = counter_order(s, who, id).await?;
    let cash = (row.payment_method == PaymentMethod::Cash
        && row.payment_status == PaymentStatus::Paid
        && row.cash_received.is_some())
    .then(|| cash_confirmed(s, &row))
    .transpose()?;
    Ok(CounterOrderCreated {
        order: view.order,
        cash,
        qris: view.qris,
    })
}

/// The `CounterOrderView` of a counter order of the session outlet (also the demo settle and
/// cancel answers).
pub(crate) async fn counter_view(
    s: &AppState,
    who: &StaffSession,
    id: &OrderId,
) -> Result<CounterOrderView, AppError> {
    let row = counter_order(s, who, id).await?;
    let mut conn = s.db.read().acquire().await?;
    let names = staff_names(&mut conn, &who.outlet_id).await?;
    let order = staff_view(&mut conn, &row, &names).await?;
    drop(conn);
    let (qris, payment_error) = match row.payment_method {
        PaymentMethod::Qris => {
            let snapshot = snapshot_of(s, &row).await?;
            let qris = snapshot.qris.map(|mut q| {
                q.image_url = format!("/staff/orders/{}/qris.png", row.id);
                q
            });
            (qris, snapshot.payment_error)
        }
        PaymentMethod::Cash => (None, None),
    };
    Ok(CounterOrderView {
        order,
        qris,
        payment_error,
    })
}

/// `POST /api/staff/orders/{id}/check-payment`: the 7.4 throttled check of a counter QRIS
/// order (same buckets as the customer check).
pub async fn check_counter_payment(
    s: &AppState,
    who: &StaffSession,
    order: &OrderId,
) -> Result<CounterOrderView, AppError> {
    let row = counter_order(s, who, order).await?;
    super::ordering::check_payment(s, &row.public_token)
        .await
        .map_err(AppError::for_staff)?;
    counter_view(s, who, order).await
}

/// The staff answer for a counter order that is already paid (C-11 without a bill code:
/// "Tagihan ini sudah lunas lewat {metode} pukul {jam} ...").
async fn counter_already_paid(s: &AppState, who: &StaffSession, id: &OrderId) -> AppError {
    let outlet = match outlet_of(s, &who.outlet_id).await {
        Ok(o) => o,
        Err(e) => return e,
    };
    match repo::orders::get_in_outlet(s.db.read(), &who.outlet_id, id).await {
        Ok(Some(row)) => super::cashier::already_paid(s, &outlet, &row).await,
        Ok(None) => AppError::coded(ErrorCode::OrderNotFound).for_staff(),
        Err(e) => e.into(),
    }
}

/// An unpaid counter QRIS order may still switch or cancel; paid answers ORDER_ALREADY_PAID,
/// cancelled answers ORDER_NOT_CANCELLABLE.
async fn ensure_open_counter(
    s: &AppState,
    who: &StaffSession,
    row: &OrderRow,
) -> Result<(), AppError> {
    match row.status {
        OrderStatus::PendingPayment => Ok(()),
        OrderStatus::Queued
        | OrderStatus::Preparing
        | OrderStatus::Ready
        | OrderStatus::Completed
        | OrderStatus::Voided => Err(counter_already_paid(s, who, &row.id).await),
        OrderStatus::Cancelled => Err(AppError::coded(ErrorCode::OrderNotCancellable).for_staff()),
    }
}

/// The 7.4 pre-step for a counter order with the staff surface of ORDER_ALREADY_PAID.
async fn end_counter_charge(
    s: &AppState,
    who: &StaffSession,
    row: &OrderRow,
) -> Result<ChargeExit, AppError> {
    match end_open_charge(s, row).await {
        Ok(exit) => Ok(exit),
        Err(e) if e.error_code() == ErrorCode::OrderAlreadyPaid => {
            Err(counter_already_paid(s, who, &row.id).await)
        }
        Err(e) => Err(e.for_staff()),
    }
}

/// `POST /api/staff/orders/{id}/switch-to-cash` ("Terima Tunai Saja"): `amount_received` below
/// `expected_total` is 422 CASH_INSUFFICIENT before anything else; then the 7.4 sequence on the
/// open charge (a settlement found answers 409 ORDER_ALREADY_PAID; an unreachable gateway never
/// blocks the cash exit: the attempt is closed with `expire_pending`, 06 SEC-68), then one
/// transaction: total check (409 TOTAL_CHANGED, C-13), method `cash`, the cash payment row, the
/// queue number and audit `order.cash_confirmed`. Scope `counter.cash:{order}`.
pub async fn switch_counter_to_cash(
    s: &AppState,
    who: &StaffSession,
    order: &OrderId,
    req: SwitchToCashRequest,
    idem: &Idempotency,
) -> Result<Idempotent<CashConfirmed>, AppError> {
    switch(s, who, order, req, idem)
        .await
        .map_err(AppError::for_staff)
}

async fn switch(
    s: &AppState,
    who: &StaffSession,
    order: &OrderId,
    req: SwitchToCashRequest,
    idem: &Idempotency,
) -> Result<Idempotent<CashConfirmed>, AppError> {
    check_cash_amount("amount_received", req.amount_received)?;
    check_cash_amount("expected_total", req.expected_total)?;
    if req.amount_received < req.expected_total {
        return Err(cash_insufficient(req.expected_total - req.amount_received));
    }
    let scope = scopes::counter_cash(order);
    if let Some(IdemStart::Replay {
        status,
        resource_id,
        ..
    }) = idempotency_peek(s, &scope, idem).await?
    {
        let id = OrderId(resource_id.unwrap_or_default());
        return replayed(
            status,
            &cash_confirmed(s, &counter_order(s, who, &id).await?)?,
        );
    }
    let row = counter_order(s, who, order).await?;
    ensure_open_counter(s, who, &row).await?;
    let exit = end_counter_charge(s, who, &row).await?;
    let outlet = outlet_of(s, &who.outlet_id).await?;
    let now = s.now_ms();
    let mut effects = Effects::default();
    let mut tx = s.db.begin_write().await?;
    if let IdemStart::Replay {
        status,
        resource_id,
        ..
    } = idempotency_begin(&mut tx, &scope, idem, now).await?
    {
        tx.rollback().await?;
        let id = OrderId(resource_id.unwrap_or_default());
        return replayed(
            status,
            &cash_confirmed(s, &counter_order(s, who, &id).await?)?,
        );
    }
    let fresh = repo::orders::get_in_outlet(&mut *tx, &who.outlet_id, order)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::OrderNotFound))?;
    if fresh.status != OrderStatus::PendingPayment {
        tx.rollback().await?;
        return Err(match fresh.status {
            OrderStatus::Cancelled => AppError::coded(ErrorCode::OrderNotCancellable),
            OrderStatus::PendingPayment
            | OrderStatus::Queued
            | OrderStatus::Preparing
            | OrderStatus::Ready
            | OrderStatus::Completed
            | OrderStatus::Voided => counter_already_paid(s, who, order).await,
        });
    }
    if fresh.total != req.expected_total {
        tx.rollback().await?;
        return Err(super::cashier::total_changed(&fresh));
    }
    close_open_attempt(&mut tx, &fresh.id, AttemptStatus::Cancelled, exit, now).await?;
    let mut u = OrderUpdate::to(OrderStatus::PendingPayment);
    u.payment_method = Some(PaymentMethod::Cash);
    u.payment_status = Some(PaymentStatus::Unpaid);
    repo::orders::set_status(
        &mut tx,
        &fresh.outlet_id,
        &fresh.id,
        OrderStatus::PendingPayment,
        &u,
        now,
    )
    .await?;
    let cash_row = repo::orders::get_in_outlet(&mut *tx, &who.outlet_id, order)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::OrderNotFound))?;
    let pay = CashPay {
        received: req.amount_received,
        change: req.amount_received - cash_row.total,
        staff: who.staff_id.clone(),
    };
    pay_order_in_tx(&mut tx, &outlet, &cash_row, now, Some(&pay), &mut effects).await?;
    insert_cash_payment(&mut tx, &cash_row, &pay, now).await?;
    let mut e = audit_entry(
        &cash_row.organization_id,
        Some(&cash_row.outlet_id),
        now,
        (ActorKind::Staff, Some(&who.staff_id)),
        "order.cash_confirmed",
        ("order", Some(cash_row.id.to_string())),
    );
    e.after = Some(serde_json::json!({
        "total": cash_row.total, "amount_received": pay.received, "change": pay.change,
        "switched_from": "qris",
    }));
    repo::audit::append(&mut tx, &e).await?;
    idempotency_complete_local(
        &mut tx,
        &scope,
        idem,
        StatusCode::OK,
        Some(cash_row.id.as_str()),
        None,
        now,
    )
    .await?;
    let paid = repo::orders::get_in_outlet(&mut *tx, &who.outlet_id, order)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::OrderNotFound))?;
    tx.commit().await?;
    effects.publish(
        &paid.outlet_id,
        DomainEvent::PaymentChanged {
            order_id: paid.id.clone(),
        },
    );
    effects.run(s).await;
    Ok(Idempotent::Fresh {
        status: StatusCode::OK,
        body: cash_confirmed(s, &paid)?,
    })
}

/// `POST /api/staff/orders/{id}/cancel`: cancels an unpaid counter order after the 7.4 sequence
/// on its charge (a settlement found answers 409 ORDER_ALREADY_PAID; an unreachable gateway
/// never blocks the cancel). Audits `order.cancelled_by_staff`. Scope `counter.cancel:{order}`.
pub async fn cancel_counter_order(
    s: &AppState,
    who: &StaffSession,
    order: &OrderId,
    idem: &Idempotency,
) -> Result<Idempotent<CounterOrderView>, AppError> {
    cancel(s, who, order, idem)
        .await
        .map_err(AppError::for_staff)
}

async fn cancel(
    s: &AppState,
    who: &StaffSession,
    order: &OrderId,
    idem: &Idempotency,
) -> Result<Idempotent<CounterOrderView>, AppError> {
    let scope = scopes::counter_cancel(order);
    if let Some(IdemStart::Replay { status, .. }) = idempotency_peek(s, &scope, idem).await? {
        return replayed(status, &counter_view(s, who, order).await?);
    }
    let row = counter_order(s, who, order).await?;
    ensure_open_counter(s, who, &row).await?;
    let exit = end_counter_charge(s, who, &row).await?;
    let now = s.now_ms();
    let mut effects = Effects::default();
    let mut tx = s.db.begin_write().await?;
    if let IdemStart::Replay { status, .. } = idempotency_begin(&mut tx, &scope, idem, now).await? {
        tx.rollback().await?;
        return replayed(status, &counter_view(s, who, order).await?);
    }
    let fresh = repo::orders::get_in_outlet(&mut *tx, &who.outlet_id, order)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::OrderNotFound))?;
    if fresh.status != OrderStatus::PendingPayment {
        tx.rollback().await?;
        return Err(match fresh.status {
            OrderStatus::Cancelled => AppError::coded(ErrorCode::OrderNotCancellable),
            OrderStatus::PendingPayment
            | OrderStatus::Queued
            | OrderStatus::Preparing
            | OrderStatus::Ready
            | OrderStatus::Completed
            | OrderStatus::Voided => counter_already_paid(s, who, order).await,
        });
    }
    close_open_attempt(&mut tx, &fresh.id, AttemptStatus::Cancelled, exit, now).await?;
    cancel_order_in_tx(
        &mut tx,
        &fresh,
        now,
        CancelReason::Cashier,
        Some(&who.staff_id),
        &mut effects,
    )
    .await?;
    let mut e = audit_entry(
        &fresh.organization_id,
        Some(&fresh.outlet_id),
        now,
        (ActorKind::Staff, Some(&who.staff_id)),
        "order.cancelled_by_staff",
        ("order", Some(fresh.id.to_string())),
    );
    e.after = Some(serde_json::json!({ "total": fresh.total, "method": fresh.payment_method }));
    repo::audit::append(&mut tx, &e).await?;
    idempotency_complete_local(
        &mut tx,
        &scope,
        idem,
        StatusCode::OK,
        Some(fresh.id.as_str()),
        None,
        now,
    )
    .await?;
    tx.commit().await?;
    effects.run(s).await;
    Ok(Idempotent::Fresh {
        status: StatusCode::OK,
        body: counter_view(s, who, order).await?,
    })
}

/// `GET /staff/orders/{id}/qris.png`: the QR of a counter order's active charge (404
/// ORDER_NOT_FOUND without one).
pub async fn counter_qris_image(
    s: &AppState,
    who: &StaffSession,
    order: &OrderId,
) -> Result<QrImageSource, AppError> {
    let row = counter_order(s, who, order).await?;
    active_qr_source(s, &row).await.map_err(AppError::for_staff)
}

/// `GET /staff/orders/{id}/qr.svg?target=receipt|tracking`: the absolute URL encoded in the
/// receipt or tracking QR printed by the cashier (any order of the session outlet).
pub async fn order_qr_target(
    s: &AppState,
    who: &StaffSession,
    order: &OrderId,
    target: QrTarget,
) -> Result<String, AppError> {
    let row = repo::orders::get_in_outlet(s.db.read(), &who.outlet_id, order)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::OrderNotFound).for_staff())?;
    let path = match target {
        QrTarget::Receipt => format!("/r/{}", row.public_token),
        QrTarget::Tracking => format!("/pesanan/{}", row.public_token),
    };
    Ok(absolute_url(s, &path))
}
