//! Cashier: cash bills and counter orders (05 3.9 `cashier.rs`, 7.3; 06 SEC-29 to SEC-33).

use axum::http::StatusCode;

use super::flow::{CashPay, Effects, audit_entry, cancel_order_in_tx, pay_order_in_tx};
use super::menu_query::build_menu;
use super::ordering::{Created, NewNickname, NewOrderSpec, create_order, insert_cash_payment};
use super::quote::{LineLimits, OrderContext};
use super::views::{
    bill_detail, bill_list_item, cash_confirmed, name_of, opening_hours, pause_state, staff_names,
    staff_view, unavailable_line_items,
};
use super::{
    IdemStart, idempotency_begin, idempotency_complete_local, outlet_of, replayed, scopes,
};
use crate::api::{
    BillDetail, CancelBillRequest, CashConfirmed, ConfirmCashRequest, MenuSnapshot,
    PaymentModeView, PendingBills, RecreatedBill, StaffOrderView, StaffSummary,
};
use crate::auth::{StaffSession, permission};
use crate::codes::{ScanKind, classify_scan, display_bill_code};
use crate::domain::limits::CASHIER_HOLD_MS;
use crate::domain::{
    ActorKind, CancelReason, OrderId, OrderStatus, PaymentMethod, PublicChange, TableSource,
};
use crate::error::{AppError, ErrorCode};
use crate::http::{Idempotency, Idempotent};
use crate::ratelimit::Bucket;
use crate::realtime::DomainEvent;
use crate::repo::{self, OrderRow, OrderUpdate, OutletRow, Patch};
use crate::state::AppState;

/// Largest cash amount a cashier can enter (a typo guard; the drawer never holds more).
pub const MAX_CASH_RECEIVED: i64 = 100_000_000;

/// `GET /api/staff/summary` (any role).
pub async fn staff_summary(s: &AppState, who: &StaffSession) -> Result<StaffSummary, AppError> {
    let now = s.now_ms();
    let outlet = outlet_of(s, &who.outlet_id).await?;
    let mut conn = s.db.read().acquire().await?;
    let pending_cash_bills = repo::orders::count_pending_cash(&mut *conn, &outlet.id).await?;
    let queued_tickets =
        repo::orders::count_in_status(&mut *conn, &outlet.id, OrderStatus::Queued).await?;
    let hours = opening_hours(&mut conn, &outlet.id).await?;
    let open = crate::time::is_open(&hours, now, outlet.utc_offset_minutes);
    let open_alerts = super::alerts::open_alert_count(&mut conn, &outlet.id, now).await?;
    Ok(StaffSummary {
        server_now: now,
        pending_cash_bills,
        queued_tickets,
        accepting_orders: open && !pause_state(&outlet, now).0,
        payment_mode: PaymentModeView {
            kind: s.config.gateway_mode(),
            environment: s.config.payment_environment().map(str::to_owned),
        },
        open_alerts,
    })
}

/// `GET /api/staff/bills`: unpaid cash bills of the session's outlet, newest first (10.2 S2).
pub async fn pending_bills(s: &AppState, who: &StaffSession) -> Result<PendingBills, AppError> {
    let seq = s.hub.current_seq();
    let rows = repo::orders::list_pending_cash(s.db.read(), &who.outlet_id).await?;
    Ok(PendingBills {
        seq,
        boot_id: s.hub.boot_id.to_string(),
        server_now: s.now_ms(),
        bills: rows.iter().map(bill_list_item).collect(),
    })
}

/// `GET /api/staff/bills/{code}`: any scan or typed input (`codes::classify_scan`); 422
/// BILL_CODE_INVALID with `details.kind`, 404 BILL_NOT_FOUND; paid, expired and cancelled
/// outcomes are data. 30 lookups per minute per session (06 SEC-29).
pub async fn bill_lookup(
    s: &AppState,
    who: &StaffSession,
    raw: &str,
) -> Result<BillDetail, AppError> {
    let now = s.now_ms();
    s.limiter
        .check(Bucket::BillLookup, &who.token_hash, now)
        .map_err(|retry_after_s| AppError::RateLimited { retry_after_s })?;
    let mut conn = s.db.read().acquire().await?;
    let code = match classify_scan(raw) {
        ScanKind::Bill(code) => code,
        ScanKind::TableQr { token } => {
            // name the table when the token belongs to this outlet (5.4); never log the token
            let label = if crate::codes::is_table_token(&token) {
                repo::tables::get_by_token(&mut *conn, &token)
                    .await?
                    .filter(|t| t.outlet_id == who.outlet_id)
                    .map(|t| t.label)
            } else {
                None
            };
            return Err(invalid_code("table_qr", label.map(|l| ("table_label", l))));
        }
        ScanKind::ReceiptQr { token } => {
            let queue_code = queue_code_of(&mut conn, who, &token).await?;
            return Err(invalid_code(
                "receipt_qr",
                queue_code.map(|q| ("queue_code", q)),
            ));
        }
        ScanKind::OrderPageQr { token } => {
            let queue_code = queue_code_of(&mut conn, who, &token).await?;
            return Err(invalid_code(
                "order_page_qr",
                queue_code.map(|q| ("queue_code", q)),
            ));
        }
        ScanKind::Unknown => return Err(invalid_code("unknown", None)),
    };
    let order = repo::orders::find_by_bill_code(&mut *conn, &who.outlet_id, &code)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::BillNotFound))?;
    bill_detail(&mut conn, &order, now).await
}

/// Queue code of the order behind a scanned receipt or order-page token, when it belongs to
/// the session outlet.
async fn queue_code_of(
    conn: &mut sqlx::SqliteConnection,
    who: &StaffSession,
    token: &str,
) -> Result<Option<String>, AppError> {
    if !crate::codes::is_public_token(token) {
        return Ok(None);
    }
    Ok(repo::orders::get_by_token(&mut *conn, token)
        .await?
        .filter(|o| o.outlet_id == who.outlet_id)
        .and_then(|o| o.queue_code))
}

/// 422 BILL_CODE_INVALID with `details.kind` (`table_qr`, `receipt_qr`, `order_page_qr` or
/// `unknown`) plus `table_label` or `queue_code` when the token resolves in the session outlet
/// (5.4); the message is the single catalogue text (5.8, D-74).
fn invalid_code(kind: &str, resolved: Option<(&str, String)>) -> AppError {
    let mut details = serde_json::json!({ "kind": kind });
    if let (Some((key, value)), Some(obj)) = (resolved, details.as_object_mut()) {
        obj.insert(key.to_owned(), serde_json::Value::String(value));
    }
    AppError::coded(ErrorCode::BillCodeInvalid).with_details(details)
}

/// The local `HH.MM` of `ms` in the outlet's zone (empty on an out-of-range time).
fn jam(outlet: &OutletRow, ms: i64) -> String {
    crate::time::local_hhmm(ms, outlet.utc_offset_minutes).unwrap_or_default()
}

/// `details.kode` for the staff messages (`K7P-4Q2`), when the order still has a bill code.
fn kode_details(order: &OrderRow) -> serde_json::Map<String, serde_json::Value> {
    let mut d = serde_json::Map::new();
    if let Some(code) = &order.bill_code {
        d.insert("kode".into(), display_bill_code(code).into());
    }
    d
}

/// ORDER_ALREADY_PAID with what the cashier needs to refuse a second payment (06 SEC-31):
/// `paid_at`, `method`, `confirmed_by_name`, `queue_code`, plus the message keys `kode`,
/// `metode` and `jam` (5.8, C-11).
pub(crate) async fn already_paid(s: &AppState, outlet: &OutletRow, order: &OrderRow) -> AppError {
    let mut conn = match s.db.read().acquire().await {
        Ok(c) => c,
        Err(e) => return e.into(),
    };
    let names = staff_names(&mut conn, &order.outlet_id)
        .await
        .unwrap_or_default();
    let method = repo::payments::latest_for_order(&mut *conn, &order.id)
        .await
        .ok()
        .flatten()
        .filter(|p| p.paid_at.is_some())
        .map_or(order.payment_method, |p| p.method);
    let mut d = kode_details(order);
    d.insert("queue_code".into(), order.queue_code.clone().into());
    d.insert("paid_at".into(), order.paid_at.into());
    d.insert("method".into(), serde_json::json!(method));
    d.insert(
        "confirmed_by_name".into(),
        name_of(&names, order.paid_confirmed_by_staff_id.as_ref()).into(),
    );
    d.insert("metode".into(), method.label_id().into());
    if let Some(at) = order.paid_at {
        d.insert("jam".into(), jam(outlet, at).into());
    }
    AppError::coded(ErrorCode::OrderAlreadyPaid)
        .with_details(serde_json::Value::Object(d))
        .for_staff()
}

/// BILL_EXPIRED with `kode` and `jam` (the deadline) for the staff message (C-12).
fn bill_expired(outlet: &OutletRow, order: &OrderRow) -> AppError {
    let mut d = kode_details(order);
    if let Some(at) = order.payment_expires_at.or(order.cancelled_at) {
        d.insert("jam".into(), jam(outlet, at).into());
        d.insert("expired_at".into(), at.into());
    }
    AppError::coded(ErrorCode::BillExpired)
        .with_details(serde_json::Value::Object(d))
        .for_staff()
}

/// TOTAL_CHANGED for a cashier (C-13): the bill total differs from the one on screen.
pub(crate) fn total_changed(order: &OrderRow) -> AppError {
    let mut d = kode_details(order);
    d.insert("total".into(), order.total.into());
    AppError::coded(ErrorCode::TotalChanged)
        .with_details(serde_json::Value::Object(d))
        .for_staff()
}

/// CASH_INSUFFICIENT with `selisih` (display rupiah without the `Rp` prefix, C-14).
pub(crate) fn cash_insufficient(shortfall: i64) -> AppError {
    let selisih = crate::money::format_rupiah(shortfall);
    AppError::coded(ErrorCode::CashInsufficient)
        .with_details(serde_json::json!({
            "selisih": selisih.trim_start_matches("Rp"),
            "shortfall": shortfall,
        }))
        .for_staff()
}

/// The cash amount typo guard shared by confirmation and counter orders.
pub(crate) fn check_cash_amount(field: &str, amount: i64) -> Result<(), AppError> {
    if (0..=MAX_CASH_RECEIVED).contains(&amount) {
        Ok(())
    } else {
        Err(AppError::field(
            field,
            "invalid",
            "Isi jumlah uang diterima dengan angka rupiah yang benar.",
        ))
    }
}

/// The bill of `order` in the session's outlet, or the cashier-facing outcome error in the
/// 4.2 priority: already paid, expired, cancelled.
async fn open_bill(
    s: &AppState,
    outlet: &OutletRow,
    order: &OrderRow,
    now: i64,
) -> Result<(), AppError> {
    match order.status {
        OrderStatus::PendingPayment => {}
        OrderStatus::Queued
        | OrderStatus::Preparing
        | OrderStatus::Ready
        | OrderStatus::Completed
        | OrderStatus::Voided => return Err(already_paid(s, outlet, order).await),
        OrderStatus::Cancelled => {
            return Err(if order.cancel_reason == Some(CancelReason::Expired) {
                bill_expired(outlet, order)
            } else {
                AppError::coded(ErrorCode::BillCancelled)
                    .with_details(serde_json::json!({ "at": order.cancelled_at }))
                    .for_staff()
            });
        }
    }
    if order.payment_method != PaymentMethod::Cash || order.bill_code.is_none() {
        return Err(AppError::coded(ErrorCode::BillNotFound).for_staff());
    }
    if order.payment_expires_at.is_some_and(|e| e <= now) {
        return Err(bill_expired(outlet, order));
    }
    Ok(())
}

async fn order_in_outlet(
    conn: &mut sqlx::SqliteConnection,
    who: &StaffSession,
    order: &OrderId,
) -> Result<OrderRow, AppError> {
    repo::orders::get_in_outlet(&mut *conn, &who.outlet_id, order)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::BillNotFound))
}

/// `POST /api/staff/bills/{order_id}/hold` (a background request: it never refreshes the idle
/// timer, 4.7): only an unpaid customer cash bill of the session outlet (404 otherwise; 409
/// ORDER_ALREADY_PAID; 410 BILL_EXPIRED, also for a bill past its deadline that the sweeper has
/// not closed yet; 410 BILL_CANCELLED); sets `payment_expires_at = max(current, now + 5 min)` and
/// publishes `PaymentChanged`.
pub async fn hold_bill(
    s: &AppState,
    who: &StaffSession,
    order: &OrderId,
) -> Result<BillDetail, AppError> {
    let now = s.now_ms();
    let outlet = outlet_of(s, &who.outlet_id).await?;
    let mut tx = s.db.begin_write().await?;
    let row = order_in_outlet(&mut tx, who, order).await?;
    if let Err(e) = open_bill(s, &outlet, &row, now).await {
        tx.rollback().await?;
        return Err(e);
    }
    let hold_until = now + CASHIER_HOLD_MS;
    if row.payment_expires_at.is_none_or(|e| e < hold_until) {
        let mut u = OrderUpdate::to(OrderStatus::PendingPayment);
        u.payment_expires_at = Patch::Set(hold_until);
        repo::orders::set_status(
            &mut tx,
            &row.outlet_id,
            &row.id,
            OrderStatus::PendingPayment,
            &u,
            now,
        )
        .await?;
    }
    let fresh = order_in_outlet(&mut tx, who, order).await?;
    let detail = bill_detail(&mut tx, &fresh, now).await?;
    tx.commit().await?;
    s.hub.publish(
        &row.outlet_id,
        now,
        DomainEvent::PaymentChanged {
            order_id: row.id.clone(),
        },
    );
    Ok(detail)
}

/// `POST /api/staff/bills/{order_id}/confirm-cash`: exactly-once confirmation in one
/// `BEGIN IMMEDIATE` transaction (06 SEC-30, SEC-31; 4.2). `amount_received` below
/// `expected_total` is 422 CASH_INSUFFICIENT before the transaction; inside it the bill is
/// re-read under the write lock and answers ORDER_ALREADY_PAID, BILL_EXPIRED, BILL_CANCELLED or
/// TOTAL_CHANGED in that priority (the single writer makes this read-check-write equivalent to
/// the conditional UPDATE of 4.2). Scope `bills.confirm:{order}`.
pub async fn confirm_cash(
    s: &AppState,
    who: &StaffSession,
    order: &OrderId,
    req: ConfirmCashRequest,
    idem: &Idempotency,
) -> Result<Idempotent<CashConfirmed>, AppError> {
    check_cash_amount("amount_received", req.amount_received)?;
    check_cash_amount("expected_total", req.expected_total)?;
    if req.amount_received < req.expected_total {
        return Err(cash_insufficient(req.expected_total - req.amount_received));
    }
    let scope = scopes::bills_confirm(order);
    let now = s.now_ms();
    let outlet = outlet_of(s, &who.outlet_id).await?;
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
        let row = repo::orders::get_in_outlet(s.db.read(), &who.outlet_id, &id)
            .await?
            .ok_or_else(|| AppError::coded(ErrorCode::BillNotFound).for_staff())?;
        return replayed(status, &cash_confirmed(s, &row)?);
    }
    let row = order_in_outlet(&mut tx, who, order).await?;
    if let Err(e) = open_bill(s, &outlet, &row, now).await {
        tx.rollback().await?;
        return Err(e);
    }
    if row.total != req.expected_total {
        tx.rollback().await?;
        return Err(total_changed(&row));
    }
    let lines = repo::orders::get_lines(&mut tx, &row.id).await?;
    let unavailable = unavailable_line_items(&mut tx, &row, &lines).await?;
    if !unavailable.is_empty() && !req.ack_unavailable_items {
        tx.rollback().await?;
        let mut idx: Vec<usize> = unavailable.into_iter().collect();
        idx.sort_unstable();
        let names: Vec<&str> = idx
            .iter()
            .filter_map(|i| lines.get(*i).map(|(item, _)| item.name.as_str()))
            .collect();
        return Err(AppError::coded(ErrorCode::UnavailableItemsNotAcknowledged)
            .with_details(serde_json::json!({ "items": names }))
            .for_staff());
    }
    if let Some(open) = repo::payments::open_for_order(&mut *tx, &row.id).await?
        && let Some(target) = super::flow::closed_open_attempt(open.status)
    {
        repo::payments::set_status(&mut *tx, &open.id, open.status, target, now).await?;
        if target == crate::domain::AttemptStatus::Cancelled
            && let Some(r) = open.provider_ref
        {
            effects.gateway_cancel(r);
        }
    }
    let pay = CashPay {
        received: req.amount_received,
        change: req.amount_received - row.total,
        staff: who.staff_id.clone(),
    };
    pay_order_in_tx(&mut tx, &outlet, &row, now, Some(&pay), &mut effects).await?;
    insert_cash_payment(&mut tx, &row, &pay, now).await?;
    let mut e = audit_entry(
        &row.organization_id,
        Some(&row.outlet_id),
        now,
        (ActorKind::Staff, Some(&who.staff_id)),
        "order.cash_confirmed",
        ("order", Some(row.id.to_string())),
    );
    e.after = Some(serde_json::json!({
        "total": row.total, "amount_received": pay.received, "change": pay.change,
    }));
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
    let paid = order_in_outlet(&mut tx, who, order).await?;
    tx.commit().await?;
    effects.run(s).await;
    Ok(Idempotent::Fresh {
        status: StatusCode::OK,
        body: cash_confirmed(s, &paid)?,
    })
}

/// `POST /api/staff/bills/{order_id}/cancel`. Scope `bills.cancel:{order}` (4.6, D-68).
pub async fn cancel_bill(
    s: &AppState,
    who: &StaffSession,
    order: &OrderId,
    req: CancelBillRequest,
    idem: &Idempotency,
) -> Result<Idempotent<BillDetail>, AppError> {
    let reason = crate::text::BILL_CANCEL_REASON.optional("reason", req.reason.as_deref())?;
    let scope = scopes::bills_cancel(order);
    let now = s.now_ms();
    let outlet = outlet_of(s, &who.outlet_id).await?;
    let mut effects = Effects::default();
    let mut tx = s.db.begin_write().await?;
    if let IdemStart::Replay {
        status,
        resource_id,
        ..
    } = idempotency_begin(&mut tx, &scope, idem, now).await?
    {
        let id = OrderId(resource_id.unwrap_or_default());
        let row = order_in_outlet(&mut tx, who, &id).await?;
        let detail = bill_detail(&mut tx, &row, now).await?;
        tx.rollback().await?;
        return replayed(status, &detail);
    }
    let row = order_in_outlet(&mut tx, who, order).await?;
    if let Err(e) = open_bill(s, &outlet, &row, now).await {
        tx.rollback().await?;
        return Err(e);
    }
    cancel_order_in_tx(
        &mut tx,
        &row,
        now,
        CancelReason::Cashier,
        Some(&who.staff_id),
        &mut effects,
    )
    .await?;
    let mut e = audit_entry(
        &row.organization_id,
        Some(&row.outlet_id),
        now,
        (ActorKind::Staff, Some(&who.staff_id)),
        "order.cancelled_by_staff",
        ("order", Some(row.id.to_string())),
    );
    e.after = Some(serde_json::json!({ "total": row.total, "method": row.payment_method }));
    e.reason = reason;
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
    let fresh = order_in_outlet(&mut tx, who, order).await?;
    let detail = bill_detail(&mut tx, &fresh, now).await?;
    tx.commit().await?;
    effects.run(s).await;
    Ok(Idempotent::Fresh {
        status: StatusCode::OK,
        body: detail,
    })
}

/// `POST /api/staff/bills/{order_id}/recreate` ("Buat Ulang Tagihan", 06 SEC-31, 4.2; 201
/// `RecreatedBill`): only for a customer cash bill cancelled with reason `expired` (else 409
/// ORDER_NOT_PAYABLE). The old lines are re-priced with the current menu under the customer
/// limits that applied originally (a sold-out line is 409 ITEM_SOLD_OUT with `details.quote`);
/// the new cash order keeps the channel, table, service mode, nickname and device hash, gets a
/// new bill code and the deadline `now + cash_bill_expiry_minutes` (never sooner than the 5 min
/// hold). The old order is linked with `replaced_by_order_id IS NULL` as the guard: a second
/// recreate (another cashier) is 409 ORDER_NOT_PAYABLE (A-3). After commit: `OrderCreated`,
/// `BillReplaced` and `PublicOrderChanged { Replaced }` for the old order. Scope
/// `bills.recreate:{order}`.
pub async fn recreate_bill(
    s: &AppState,
    who: &StaffSession,
    order: &OrderId,
    idem: &Idempotency,
) -> Result<Idempotent<RecreatedBill>, AppError> {
    recreate(s, who, order, idem)
        .await
        .map_err(AppError::for_staff)
}

async fn recreate(
    s: &AppState,
    who: &StaffSession,
    order: &OrderId,
    idem: &Idempotency,
) -> Result<Idempotent<RecreatedBill>, AppError> {
    let scope = scopes::bills_recreate(order);
    let old = repo::orders::get_in_outlet(s.db.read(), &who.outlet_id, order)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::BillNotFound))?;
    if let Some(IdemStart::Replay {
        status,
        resource_id,
        ..
    }) = super::idempotency_peek(s, &scope, idem).await?
    {
        let id = OrderId(resource_id.unwrap_or_default());
        return replayed(status, &recreated_view(s, who, &old, &id).await?);
    }
    let recreatable = old.status == OrderStatus::Cancelled
        && old.cancel_reason == Some(CancelReason::Expired)
        && old.payment_method == PaymentMethod::Cash
        && old.bill_code.is_some()
        && old.replaced_by_order_id.is_none();
    if !recreatable {
        return Err(AppError::coded(ErrorCode::OrderNotPayable));
    }
    let outlet = outlet_of(s, &who.outlet_id).await?;
    let table = match &old.table_id {
        Some(id) => repo::tables::get(s.db.read(), &outlet.id, id).await?,
        None => None,
    };
    let context = OrderContext {
        channel: old.channel,
        table_source: table
            .as_ref()
            .map(|_| old.table_source.unwrap_or(TableSource::Qr)),
        table,
        outlet: outlet.clone(),
    };
    let lines = super::ordering::lines_of(s, &old).await?;
    let spec = NewOrderSpec {
        context: &context,
        service_mode: old.service_mode,
        nickname: NewNickname::Stored(old.nickname.clone()),
        payment_method: PaymentMethod::Cash,
        lines: &lines,
        expected_total: None,
        created_by: None,
        customer: None,
        scope,
        idem,
        counter_cash: None,
        replaces: Some((old.id.clone(), ErrorCode::OrderNotPayable)),
        device_hash: old.device_hash.clone(),
        limits: LineLimits::CUSTOMER,
    };
    let (status, new_id) = match create_order(s, spec).await? {
        Created::Replay {
            status,
            resource_id,
        } => (status, OrderId(resource_id.unwrap_or_default())),
        Created::Fresh { order_id, .. } => {
            let now = s.now_ms();
            s.hub.publish(
                &old.outlet_id,
                now,
                DomainEvent::BillReplaced {
                    old_order_id: old.id.clone(),
                    new_order_id: order_id.clone(),
                },
            );
            s.hub.publish(
                &old.outlet_id,
                now,
                DomainEvent::PublicOrderChanged {
                    order_id: old.id.clone(),
                    change: PublicChange::Replaced,
                },
            );
            return Ok(Idempotent::Fresh {
                status: StatusCode::CREATED,
                body: recreated_view(s, who, &old, &order_id).await?,
            });
        }
    };
    replayed(status, &recreated_view(s, who, &old, &new_id).await?)
}

/// `RecreatedBill` of the replacement `new` of the expired bill `old` (also the replay body).
async fn recreated_view(
    s: &AppState,
    who: &StaffSession,
    old: &OrderRow,
    new: &OrderId,
) -> Result<RecreatedBill, AppError> {
    let mut conn = s.db.read().acquire().await?;
    let row = repo::orders::get_in_outlet(&mut *conn, &who.outlet_id, new)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::BillNotFound))?;
    let bill = bill_detail(&mut conn, &row, s.now_ms()).await?;
    Ok(RecreatedBill {
        previous_total: old.total,
        price_changed: row.total != old.total,
        bill,
    })
}

/// `GET /api/staff/menu`: the menu including sold-out items.
pub async fn staff_menu(s: &AppState, who: &StaffSession) -> Result<MenuSnapshot, AppError> {
    let outlet = outlet_of(s, &who.outlet_id).await?;
    build_menu(s, &outlet, None).await
}

/// `GET /api/staff/orders/{id}` (CashierOps): one order of the session's outlet (404
/// otherwise, 06 SEC-37). The view carries money, so a kitchen session is refused (06 SEC-58;
/// the kitchen reads `KitchenTicket`s from the board).
pub async fn staff_order(
    s: &AppState,
    who: &StaffSession,
    order: &OrderId,
) -> Result<StaffOrderView, AppError> {
    if who.role == crate::domain::Role::Kitchen {
        return Err(AppError::coded(ErrorCode::Forbidden)
            .with_details(serde_json::json!({ "permission": permission::CASH_CONFIRM }))
            .for_staff());
    }
    let mut conn = s.db.read().acquire().await?;
    let row = repo::orders::get_in_outlet(&mut *conn, &who.outlet_id, order)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::OrderNotFound))?;
    let names = staff_names(&mut conn, &who.outlet_id).await?;
    staff_view(&mut conn, &row, &names).await
}
