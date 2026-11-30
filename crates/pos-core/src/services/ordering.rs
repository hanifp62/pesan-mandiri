//! Customer ordering (05 3.9 `ordering.rs`, 5.1 to 5.3, 7.2; 06 SEC-06 to SEC-24).

use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use axum::response::Response;

use super::flow::{
    CashPay, ChargeExit, Effects, IdemSlot, audit_entry, cancel_order_in_tx, close_open_attempt,
    end_open_charge, finish_charge, insert_creating_attempt, pay_order_in_tx, recheck,
};
use super::quote::{
    LineLimits, OrderContext, check_max_total, outlet_state, price_cart, resolve_context,
};
use super::views::{opening_hours, pause_state};
use super::{
    IdemStart, idempotency_begin, idempotency_complete_local, idempotency_peek, order_line,
    order_totals, outlet_brief, outlet_of, qris_available, replayed, scopes,
};
use crate::api::{
    AlertKind, BillView, LatePaymentView, LineInput, OrderCreated, OrderSnapshot, PaymentErrorView,
    QrisView, RefundStatus, RefundView, ReorderRequest, StatusBatchItem, StatusBatchRequest,
};
use crate::codes::{bill_qr_payload, display_bill_code, is_public_token};
use crate::domain::limits::{
    CASH_EXTEND_WHEN_REMAINING_MS, CASH_EXTENSION_MS, MAX_CASH_EXTENSIONS, MAX_UNPAID_PER_DEVICE,
    MAX_UNPAID_PER_IP, MAX_UNPAID_PER_TABLE, STATUS_BATCH_MAX,
};
use crate::domain::{
    ActorKind, AttemptStatus, CancelReason, Channel, OrderId, OrderStatus, PaymentMethod,
    PaymentStatus, Provider, ServiceMode, StaffId, TableSource,
};
use crate::error::{AppError, ErrorCode};
use crate::http::{Idempotency, Idempotent};
use crate::ratelimit::Bucket;
use crate::realtime::{
    DomainEvent, SseInput, SseOutput, SseScope, json_event, order_events as names, ping_event,
    send_or_skip, sse_response, stream_response,
};
use crate::repo::{self, DiningTableRow, NewOrder, OrderRow, OrderUpdate, OutletRow, Patch};
use crate::state::AppState;

/// Draws of a bill code (and public token) on a unique collision, in the same transaction (2.9:
/// at most 5 retries).
const BILL_CODE_DRAWS: usize = 5;

/// Who is calling a customer endpoint, for the order-spam limits (4.5; 06 SEC-14, SEC-15).
/// Built by `http::CustomerDevice`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomerCtx {
    /// `http::ClientIp`.
    pub client_ip: std::net::IpAddr,
    /// SHA-256 of the `pm_dev` cookie.
    pub device_hash: Option<String>,
}

/// The QR image of an active QRIS charge (4.2): the QRIS payload to render, or, only when the
/// charge carries no `qr_string`, the PNG fetched from the gateway's `qr_image_url` (7.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QrImageSource {
    /// The QRIS payload (`qr_string`); the web crate renders it (`pos_ui::qr`).
    Payload(String),
    /// PNG bytes proxied from the gateway.
    Png(Vec<u8>),
}

/// `POST /api/orders` (201 `OrderCreated`; QRIS charge per 5.3; a gateway failure still
/// returns 201 with `payment_error`). Scope `orders.create:{outlet}`. Checks in the 4.2 order:
/// context (token, table active, `service_mode`), open and not paused, the 4.5 spam limits of
/// `ctx` (both order buckets and the unpaid caps per device, IP and table), the nickname (3.8),
/// pricing with the `CUSTOMER` limits, availability, `expected_total`, `max_order_total`, QRIS
/// availability.
pub async fn place_order(
    s: &AppState,
    req: crate::api::CreateOrderRequest,
    ctx: CustomerCtx,
    idem: &Idempotency,
) -> Result<Idempotent<OrderCreated>, AppError> {
    let ctx = &ctx;
    let oc = resolve_context(s, &req.context).await?;
    check_entry_service_mode(oc.channel, req.service_mode)?;
    let scope = scopes::orders_create(&oc.outlet.id);
    if let Some(IdemStart::Replay {
        status,
        resource_id,
        ..
    }) = idempotency_peek(s, &scope, idem).await?
    {
        return replay_created(s, status, resource_id).await;
    }
    // the rest of the 4.2 order (open and not paused, spam limits, the nickname, pricing,
    // availability, expected total, maximum total, QRIS) runs inside the order transaction
    let spec = NewOrderSpec {
        context: &oc,
        service_mode: req.service_mode,
        nickname: NewNickname::Input(req.nickname.as_deref()),
        payment_method: req.payment_method,
        lines: &req.lines,
        expected_total: Some(req.expected_total),
        created_by: None,
        customer: Some(ctx),
        scope,
        idem,
        counter_cash: None,
        replaces: None,
        device_hash: None,
        limits: LineLimits::CUSTOMER,
    };
    create_and_charge(s, spec).await
}

/// 06 SEC-11 (4.2 `service_mode`): counter entry is takeaway only, table entries choose either
/// mode; else 422 VALIDATION_FAILED on `service_mode`. Shared by `place_order` and `reorder`,
/// so no path creates a `qr_counter` order eaten at a table (NEW-C2-02).
fn check_entry_service_mode(channel: Channel, mode: ServiceMode) -> Result<(), AppError> {
    match (channel, mode) {
        (Channel::QrCounter, ServiceMode::DineIn) => Err(AppError::field(
            "service_mode",
            "invalid",
            "Pesanan dari QR konter hanya bisa dibungkus.",
        )),
        (Channel::QrCounter, ServiceMode::Takeaway)
        | (Channel::QrTable | Channel::Cashier, ServiceMode::DineIn | ServiceMode::Takeaway) => {
            Ok(())
        }
    }
}

/// Every spam limit of 4.5 for a customer order (06 SEC-14, SEC-15), run after the open and
/// paused checks and before pricing (4.2 order of checks), so a closed or paused outlet takes
/// no order token and a device or table at its cap gets 429 whatever else is wrong with the
/// cart. The unpaid caps (database counts and the per-IP tracker) take no token and run first;
/// then the two order buckets take one token each. Unpaid per device and per IP answer
/// TOO_MANY_UNPAID_ORDERS, unpaid per table TABLE_UNPAID_LIMIT (C-04), both order buckets
/// ORDER_RATE_LIMITED (C-03); every 429 carries `Retry-After`.
async fn check_spam_limits(
    s: &AppState,
    conn: &mut sqlx::SqliteConnection,
    ctx: &CustomerCtx,
    table: Option<&DiningTableRow>,
    now: i64,
) -> Result<(), AppError> {
    let ip = ctx.client_ip.to_string();
    if let Some(dev) = &ctx.device_hash
        && repo::orders::count_unpaid_by_device(&mut *conn, dev).await? >= MAX_UNPAID_PER_DEVICE
    {
        return Err(AppError::too_many(ErrorCode::TooManyUnpaidOrders, 60));
    }
    if s.limiter.unpaid_count(&ip) >= usize::try_from(MAX_UNPAID_PER_IP).unwrap_or(usize::MAX) {
        return Err(AppError::too_many(ErrorCode::TooManyUnpaidOrders, 60));
    }
    if let Some(table) = table {
        let unpaid = repo::orders::count_unpaid_by_table(&mut *conn, &table.id).await?;
        if unpaid >= MAX_UNPAID_PER_TABLE {
            return Err(AppError::too_many(ErrorCode::TableUnpaidLimit, 60)
                .with_details(serde_json::json!({ "table_label": table.label, "k": unpaid })));
        }
    }
    let limited = |retry_after_s| AppError::too_many(ErrorCode::OrderRateLimited, retry_after_s);
    if let Some(dev) = &ctx.device_hash {
        s.limiter
            .check(Bucket::OrderCreateDevice, dev, now)
            .map_err(limited)?;
    }
    s.limiter
        .check(Bucket::OrderCreateIp, &ip, now)
        .map_err(limited)
}

/// The nickname of a new order (3.8; dropped when the outlet does not collect it, 06 SEC-84).
pub(crate) enum NewNickname<'a> {
    /// Typed by the customer or the cashier: [`create_order`] normalizes it inside the order
    /// transaction, after the open, paused and spam checks and before pricing (4.2 order of
    /// checks), so a closed or paused outlet or a capped device answers first (NEW-C2-03).
    Input(Option<&'a str>),
    /// Carried over from the order being replaced (reorder, "Buat Ulang Tagihan"), stored
    /// normalized already.
    Stored(Option<String>),
}

/// Everything a new order needs (customer, reorder and counter orders share it, 06 SEC-33).
pub(crate) struct NewOrderSpec<'a> {
    /// Outlet, table and channel.
    pub(crate) context: &'a OrderContext,
    /// Service mode.
    pub(crate) service_mode: ServiceMode,
    /// Nickname, normalized by [`create_order`] in the 4.2 order.
    pub(crate) nickname: NewNickname<'a>,
    /// Method.
    pub(crate) payment_method: PaymentMethod,
    /// Cart lines.
    pub(crate) lines: &'a [LineInput],
    /// The total the caller saw (409 TOTAL_CHANGED when it differs); `None` accepts the
    /// re-priced total ("Buat Ulang Tagihan" re-prices with the current menu, 4.2).
    pub(crate) expected_total: Option<i64>,
    /// Cashier who entered it (counter orders).
    pub(crate) created_by: Option<StaffId>,
    /// Customer context: opening hours, pause and unpaid caps apply.
    pub(crate) customer: Option<&'a CustomerCtx>,
    /// Line limits: `CUSTOMER` for customer entries, `COUNTER` for cashier orders (4.2).
    pub(crate) limits: LineLimits,
    /// Idempotency scope.
    pub(crate) scope: String,
    /// Idempotency key and hash.
    pub(crate) idem: &'a Idempotency,
    /// Counter order paid in cash in the same transaction: `(amount_received, cashier)`.
    pub(crate) counter_cash: Option<(i64, StaffId)>,
    /// Reorder or recreate: the cancelled order this one replaces, and the code answered when
    /// another request replaced it first (`replaced_by_order_id IS NULL` guard, A-3).
    pub(crate) replaces: Option<(OrderId, ErrorCode)>,
    /// The device hash to store when there is no customer context (a recreated bill keeps the
    /// old order's).
    pub(crate) device_hash: Option<String>,
}

/// What [`create_order`] did.
pub(crate) enum Created {
    /// A new order (and, for QRIS, the attempt to charge after commit).
    Fresh {
        /// The order.
        order_id: OrderId,
        /// `(payment_id, provider_ref)` of the `creating` attempt.
        charge: Option<(crate::domain::PaymentId, String)>,
        /// The outlet as read in the transaction.
        outlet: Box<OutletRow>,
    },
    /// A completed key: the stored status and resource.
    Replay {
        /// Stored status.
        status: StatusCode,
        /// Stored resource id.
        resource_id: Option<String>,
    },
}

/// Creates an order and runs the QRIS charge flow (05 5.3) for QRIS orders.
async fn create_and_charge(
    s: &AppState,
    spec: NewOrderSpec<'_>,
) -> Result<Idempotent<OrderCreated>, AppError> {
    let scope = spec.scope.clone();
    let idem = spec.idem.clone();
    match create_order(s, spec).await? {
        Created::Replay {
            status,
            resource_id,
        } => replay_created(s, status, resource_id).await,
        Created::Fresh {
            order_id,
            charge,
            outlet,
        } => {
            if let Some((payment_id, provider_ref)) = charge {
                let slot = IdemSlot {
                    scope,
                    idem,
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
                body: render_created(s, &order_id).await?,
            })
        }
    }
}

async fn replay_created(
    s: &AppState,
    status: StatusCode,
    resource_id: Option<String>,
) -> Result<Idempotent<OrderCreated>, AppError> {
    let id = resource_id
        .map(OrderId)
        .ok_or_else(|| AppError::Internal("replay without resource".into()))?;
    replayed(status, &render_created(s, &id).await?)
}

/// `OrderCreated` for an order id (current representation).
pub(crate) async fn render_created(s: &AppState, id: &OrderId) -> Result<OrderCreated, AppError> {
    let order = repo::orders::get_by_id(s.db.read(), id)
        .await?
        .ok_or_else(|| AppError::Internal("created order missing".into()))?;
    let snapshot = snapshot_of(s, &order).await?;
    Ok(OrderCreated {
        order_url: format!("/pesanan/{}", order.public_token),
        public_token: order.public_token,
        order: snapshot,
    })
}

/// Transaction 1 of every new order (05 5.1 "none -> pending_payment", 06 SEC-12, SEC-13,
/// SEC-14): idempotency, then the 4.2 order of checks (outlet active; for customers open, not
/// paused and every 4.5 spam limit; the nickname; pricing inside the transaction,
/// availability, expected total, maximum total, QRIS availability), the order rows, and either
/// a `creating` QRIS attempt, an unpaid cash bill, or (counter cash) the payment itself.
pub(crate) async fn create_order(
    s: &AppState,
    spec: NewOrderSpec<'_>,
) -> Result<Created, AppError> {
    let now = s.now_ms();
    let mut effects = Effects::default();
    let mut tx = s.db.begin_write().await?;
    if let IdemStart::Replay {
        status,
        resource_id,
        ..
    } = idempotency_begin(&mut tx, &spec.scope, spec.idem, now).await?
    {
        tx.rollback().await?;
        return Ok(Created::Replay {
            status,
            resource_id,
        });
    }
    let outlet = repo::outlets::get_by_id(&mut *tx, &spec.context.outlet.id)
        .await?
        .filter(|o| o.is_active)
        .ok_or_else(|| AppError::coded(ErrorCode::OutletNotFound))?;
    // 4.2 order of checks: context, open and not paused, spam limits, pricing with the line
    // limits, availability, expected total, maximum total, QRIS availability
    if let Some(ctx) = spec.customer {
        let hours = opening_hours(&mut tx, &outlet.id).await?;
        if !crate::time::is_open(&hours, now, outlet.utc_offset_minutes) {
            let next = crate::time::next_open_at(&hours, now, outlet.utc_offset_minutes);
            return Err(AppError::coded(ErrorCode::OutletClosed)
                .with_details(serde_json::json!({ "next_open_at": next })));
        }
        let (paused, until) = pause_state(&outlet, now);
        if paused {
            return Err(AppError::coded(ErrorCode::OrderingPaused)
                .with_details(serde_json::json!({ "paused_until": until })));
        }
        check_spam_limits(s, &mut tx, ctx, spec.context.table.as_ref(), now).await?;
    }
    // the nickname (3.8) after the open, paused and spam checks and before pricing, so the
    // contract holds: a closed or paused outlet takes no order token and a capped device or
    // table gets 429 whatever else is wrong (NEW-C2-03); dropped when not collected (SEC-84)
    let nickname = match (&spec.nickname, outlet.collect_nickname) {
        (_, false) => None,
        (NewNickname::Input(raw), true) => crate::text::nickname(*raw)?,
        (NewNickname::Stored(stored), true) => stored.clone(),
    };
    let priced = price_cart(&mut tx, &outlet, spec.lines, spec.limits).await?;
    if !priced.all_available {
        let state = outlet_state(s, &mut tx, &outlet, now).await?;
        let mut details = serde_json::json!({
            "quote": priced.quote(state), "item_ids": priced.unavailable_item_ids,
        });
        // C-02 names the menu when one item is gone, in the words the live sold-out path uses
        // (5.8 `{Nama menu}`; the generic form otherwise)
        if let Some(name) = priced.single_unavailable_name() {
            details["Nama menu"] = serde_json::Value::String(name);
        }
        return Err(AppError::coded(ErrorCode::ItemSoldOut).with_details(details));
    }
    if spec
        .expected_total
        .is_some_and(|seen| seen != priced.totals.total)
    {
        let state = outlet_state(s, &mut tx, &outlet, now).await?;
        return Err(AppError::coded(ErrorCode::TotalChanged)
            .with_details(serde_json::json!({ "quote": priced.quote(state) })));
    }
    check_max_total(&outlet, priced.totals.total)?;
    if spec.payment_method == PaymentMethod::Qris && !qris_available(s, &outlet) {
        return Err(AppError::coded(ErrorCode::QrisUnavailable));
    }
    let business_date = crate::time::business_date(now, outlet.utc_offset_minutes)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    let is_cash = spec.payment_method == PaymentMethod::Cash;
    let counter_cash = spec.counter_cash.as_ref();
    if let Some((received, _)) = counter_cash
        && *received < priced.totals.total
    {
        return Err(super::cashier::cash_insufficient(
            priced.totals.total - received,
        ));
    }
    let expires_at = match spec.payment_method {
        PaymentMethod::Cash => now + outlet.cash_bill_expiry_minutes * 60_000,
        PaymentMethod::Qris => now + outlet.qris_expiry_minutes * 60_000,
    };
    let channel = match spec.created_by {
        Some(_) => Channel::Cashier,
        None => spec.context.channel,
    };
    let order_id = OrderId::generate();
    let mut inserted = false;
    for _ in 0..BILL_CODE_DRAWS {
        let token = crate::codes::public_token().map_err(|e| AppError::Internal(e.to_string()))?;
        let bill_code = if is_cash && counter_cash.is_none() {
            Some(crate::codes::bill_code().map_err(|e| AppError::Internal(e.to_string()))?)
        } else {
            None
        };
        let row = NewOrder {
            id: order_id.clone(),
            organization_id: outlet.organization_id.clone(),
            outlet_id: outlet.id.clone(),
            public_token: token,
            channel,
            service_mode: spec.service_mode,
            table_id: spec.context.table.as_ref().map(|t| t.id.clone()),
            table_label: spec.context.table.as_ref().map(|t| t.label.clone()),
            table_source: spec.context.table_source,
            nickname: nickname.clone(),
            device_hash: spec
                .customer
                .and_then(|c| c.device_hash.clone())
                .or_else(|| spec.device_hash.clone()),
            payment_method: spec.payment_method,
            subtotal: priced.totals.subtotal,
            tax_rate_bp: outlet.tax_rate_bp,
            tax_amount: priced.totals.tax.as_ref().map_or(0, |t| t.amount),
            service_rate_bp: outlet.service_rate_bp,
            service_amount: priced.totals.service.as_ref().map_or(0, |t| t.amount),
            total: priced.totals.total,
            item_count: priced.totals.item_count,
            bill_code,
            payment_expires_at: Some(expires_at),
            business_date: business_date.clone(),
            created_by_staff_id: spec.created_by.clone(),
            created_at: now,
        };
        match repo::orders::insert(&mut tx, &row).await {
            Ok(()) => {
                inserted = true;
                break;
            }
            Err(e) if crate::db::is_unique_violation(&e) => continue,
            Err(e) => return Err(e.into()),
        }
    }
    if !inserted {
        return Err(AppError::coded(ErrorCode::ServiceBusy));
    }
    repo::orders::insert_lines(
        &mut tx,
        &outlet.organization_id,
        &outlet.id,
        &order_id,
        &priced.new_lines,
    )
    .await?;
    let order = repo::orders::get_by_id(&mut *tx, &order_id)
        .await?
        .ok_or_else(|| AppError::Internal("inserted order missing".into()))?;
    if let Some((old, conflict)) = &spec.replaces {
        // A-3: only one request can replace a cancelled order
        let rows = repo::orders::set_replaced_by(&mut tx, &outlet.id, old, &order_id).await?;
        if rows != 1 {
            return Err(AppError::coded(*conflict));
        }
    }
    let mut charge = None;
    match (spec.payment_method, counter_cash) {
        (PaymentMethod::Qris, _) => {
            let attempt = insert_creating_attempt(&mut tx, s, &order, now).await?;
            IdemSlot {
                scope: spec.scope.clone(),
                idem: spec.idem.clone(),
                status: StatusCode::CREATED,
            }
            .start(&mut tx, now)
            .await?;
            charge = Some(attempt);
        }
        (PaymentMethod::Cash, Some((received, cashier))) => {
            let pay = CashPay {
                received: *received,
                change: received - order.total,
                staff: cashier.clone(),
            };
            pay_order_in_tx(&mut tx, &outlet, &order, now, Some(&pay), &mut effects).await?;
            insert_cash_payment(&mut tx, &order, &pay, now).await?;
            idempotency_complete_local(
                &mut tx,
                &spec.scope,
                spec.idem,
                StatusCode::CREATED,
                Some(order_id.as_str()),
                None,
                now,
            )
            .await?;
        }
        (PaymentMethod::Cash, None) => {
            idempotency_complete_local(
                &mut tx,
                &spec.scope,
                spec.idem,
                StatusCode::CREATED,
                Some(order_id.as_str()),
                None,
                now,
            )
            .await?;
        }
    }
    if let Some(staff) = &spec.created_by {
        let mut e = audit_entry(
            &outlet.organization_id,
            Some(&outlet.id),
            now,
            (ActorKind::Staff, Some(staff)),
            "order.counter_created",
            ("order", Some(order_id.to_string())),
        );
        e.after = Some(serde_json::json!({
            "total": order.total, "method": spec.payment_method, "item_count": order.item_count,
        }));
        repo::audit::append(&mut tx, &e).await?;
    }
    tx.commit().await?;
    if let Some(ctx) = spec.customer {
        s.limiter
            .track_unpaid(&ctx.client_ip.to_string(), order_id.as_str());
    }
    s.hub.publish(
        &outlet.id,
        now,
        DomainEvent::OrderCreated {
            order_id: order_id.clone(),
        },
    );
    effects.run(s).await;
    Ok(Created::Fresh {
        order_id,
        charge,
        outlet: Box::new(outlet),
    })
}

/// The `paid` cash payment row of a confirmation (06 SEC-30).
pub(crate) async fn insert_cash_payment(
    conn: &mut sqlx::SqliteConnection,
    order: &OrderRow,
    pay: &CashPay,
    now: i64,
) -> Result<(), AppError> {
    repo::payments::insert(
        conn,
        &repo::NewPayment {
            id: crate::domain::PaymentId::generate(),
            organization_id: order.organization_id.clone(),
            outlet_id: order.outlet_id.clone(),
            order_id: order.id.clone(),
            method: PaymentMethod::Cash,
            provider: Provider::Cash,
            provider_ref: None,
            status: AttemptStatus::Paid,
            amount: order.total,
            paid_at: Some(now),
            cash_received: Some(pay.received),
            change_due: Some(pay.change),
            confirmed_by_staff_id: Some(pay.staff.clone()),
            now,
        },
    )
    .await
    .map_err(|e| {
        if crate::db::is_unique_violation(&e) {
            AppError::coded(ErrorCode::OrderAlreadyPaid)
        } else {
            e.into()
        }
    })
}

/// `GET /api/orders/{token}` and the `order` SSE data: the order as its token holder sees it
/// (public status, 05 5.6). 404 ORDER_NOT_FOUND for unknown or malformed tokens.
pub async fn order_snapshot(s: &AppState, token: &str) -> Result<OrderSnapshot, AppError> {
    let order = order_by_token(s, token).await?;
    snapshot_of(s, &order).await
}

/// The order of a public token or 404 ORDER_NOT_FOUND; its outlet is recorded on the request
/// span (`http::log_identity`, 2.12).
async fn order_by_token(s: &AppState, token: &str) -> Result<OrderRow, AppError> {
    if !is_public_token(token) {
        return Err(AppError::coded(ErrorCode::OrderNotFound));
    }
    let order = repo::orders::get_by_token(s.db.read(), token)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::OrderNotFound))?;
    crate::http::log_identity(&order.outlet_id, None);
    Ok(order)
}

/// Builds the token-holder view of an order row.
pub async fn snapshot_of(s: &AppState, order: &repo::OrderRow) -> Result<OrderSnapshot, AppError> {
    let now = s.now_ms();
    let outlet = outlet_of(s, &order.outlet_id).await?;
    let mut conn = s.db.read().acquire().await?;
    let lines = repo::orders::get_lines(&mut conn, &order.id).await?;
    // the public projection over the order's held run (3.4.6 rule 4; BUILD_SPEC 20 OA-08 (a)
    // and OA-10 (a); RT-01)
    let projection = super::views::public_projection_of(&mut conn, order).await?;
    let payment = repo::payments::latest_for_order(&mut *conn, &order.id).await?;
    let settled = repo::payments::settled_for_order(&mut *conn, &order.id).await?;
    // 10.0 honesty rule (`QrisView.qr_shown`): only a QRIS order carries the view
    let qr_shown = order.payment_method == PaymentMethod::Qris
        && repo::payments::qr_shown_for_order(&mut *conn, &order.id).await?;
    // The applied payment is the first settlement of a paid order; any other settled attempt
    // is a late or double payment (06 SEC-23).
    let applied = order
        .paid_at
        .and_then(|_| {
            settled
                .iter()
                .find(|p| p.status != AttemptStatus::PaidUnapplied)
        })
        .cloned();
    let unapplied = settled
        .iter()
        .rev()
        .find(|p| applied.as_ref().is_none_or(|a| a.id != p.id))
        .cloned();
    let status = projection.status;
    let ahead_count = match (status, &order.queue_no) {
        (OrderStatus::Queued | OrderStatus::Preparing, Some(no)) => Some(
            repo::orders::ahead_count(&mut *conn, &order.outlet_id, &order.business_date, *no)
                .await?,
        ),
        (OrderStatus::Queued | OrderStatus::Preparing, None)
        | (
            OrderStatus::PendingPayment
            | OrderStatus::Ready
            | OrderStatus::Completed
            | OrderStatus::Cancelled
            | OrderStatus::Voided,
            _,
        ) => None,
    };
    let replaced_by = match &order.replaced_by_order_id {
        Some(id) => repo::orders::public_token_of(&mut *conn, id).await?,
        None => None,
    };
    // "Pesan Lagi": the table's QR only while it is the token this order was placed with; after
    // a regeneration (or for an inactive table) the counter menu, so an old order never hands
    // out the table's new token (06 SEC-04, SEC-11)
    let counter_menu = format!("/o/{}", outlet.slug);
    let menu_url = match (order.channel, &order.table_id) {
        (Channel::QrTable, Some(table)) => {
            let current = match repo::tables::get(&mut *conn, &order.outlet_id, table).await? {
                Some(t) if t.is_active && placed_with_current_qr(&mut *conn, order, &t).await? => {
                    Some(t.qr_token)
                }
                Some(_) | None => None,
            };
            current.map_or(counter_menu, |token| format!("/q/{token}"))
        }
        (Channel::QrTable, None) | (Channel::QrCounter | Channel::Cashier, _) => counter_menu,
    };
    drop(conn);

    let pending = order.status == OrderStatus::PendingPayment;
    let qris = match (order.payment_method, &payment) {
        (PaymentMethod::Qris, Some(p)) if p.provider != Provider::Cash => Some(QrisView {
            status: p.status,
            image_url: format!("/pesanan/{}/qris.png", order.public_token),
            amount: p.amount,
            expires_at: p
                .expires_at
                .or(order.payment_expires_at)
                .unwrap_or(p.created_at + outlet.qris_expiry_minutes * 60_000),
            merchant_name: outlet.qris_merchant_name.clone(),
            qr_shown,
        }),
        // a cash order, no attempt yet, or the cash row of a QRIS order paid by a switch
        (PaymentMethod::Qris | PaymentMethod::Cash, _) => None,
    };
    let bill = match (order.payment_method, &order.bill_code) {
        (PaymentMethod::Cash, Some(code)) if pending => {
            let expires_at = order.payment_expires_at.unwrap_or(order.created_at);
            let extensions_left = (MAX_CASH_EXTENSIONS - order.extensions_used).max(0);
            Some(BillView {
                code: code.clone(),
                display_code: display_bill_code(code),
                qr_payload: bill_qr_payload(code),
                expires_at,
                extensions_left,
                can_extend: extensions_left > 0
                    && expires_at > now
                    && expires_at - now <= CASH_EXTEND_WHEN_REMAINING_MS,
            })
        }
        // a QRIS order, a counter cash order (no bill code) or a bill that is no longer open
        (PaymentMethod::Cash | PaymentMethod::Qris, _) => None,
    };
    let rejected = payment
        .as_ref()
        .and_then(|p| p.gateway_status.as_deref())
        .is_some_and(|g| g == "charge_failed:rejected");
    let payment_error =
        (pending && order.payment_status == PaymentStatus::Failed).then_some(if rejected {
            PaymentErrorView {
                code: ErrorCode::GatewayRejected,
                retryable: false,
            }
        } else {
            PaymentErrorView {
                code: ErrorCode::GatewayUnavailable,
                retryable: true,
            }
        });
    let can_qris = qris_available(s, &outlet);
    let switchable_to = match order.payment_method {
        PaymentMethod::Qris if pending => Some(PaymentMethod::Cash),
        PaymentMethod::Cash if pending && can_qris => Some(PaymentMethod::Qris),
        PaymentMethod::Qris | PaymentMethod::Cash => None,
    };
    let paid = matches!(
        order.payment_status,
        PaymentStatus::Paid | PaymentStatus::Refunded
    );
    let refunded_at = payment
        .as_ref()
        .filter(|p| p.status == AttemptStatus::Refunded)
        .and_then(|p| p.refunded_at);
    let payment_ref = payment
        .as_ref()
        .filter(|p| {
            p.method == PaymentMethod::Qris
                && matches!(p.status, AttemptStatus::Paid | AttemptStatus::Refunded)
        })
        .and_then(|p| p.provider_ref.clone());
    let refund = applied
        .as_ref()
        .filter(|_| order.status == OrderStatus::Voided && paid)
        .map(|p| RefundView {
            amount: p.amount,
            method: p.refund_method,
            status: if p.status == AttemptStatus::Refunded {
                RefundStatus::Refunded
            } else {
                RefundStatus::Pending
            },
            refunded_at: p.refunded_at,
        });
    let late_payment = unapplied.as_ref().map(|p| LatePaymentView {
        kind: if order.paid_at.is_some() {
            AlertKind::DoublePayment
        } else {
            AlertKind::LatePayment
        },
        amount: p.amount,
        paid_at: p.paid_at.unwrap_or(p.updated_at),
        payment_ref: p.provider_ref.clone(),
        status: if p.status == AttemptStatus::Refunded {
            RefundStatus::Refunded
        } else {
            RefundStatus::Pending
        },
    });
    let qris_disabled_notice = pending
        && order.payment_method == PaymentMethod::Cash
        && order.bill_code.is_some()
        && payment.as_ref().is_some_and(|p| {
            p.method == PaymentMethod::Qris
                && p.status == AttemptStatus::Cancelled
                && p.gateway_status.as_deref() == Some("expire_pending")
        });
    Ok(OrderSnapshot {
        version: order.version,
        server_now: now,
        public_token: order.public_token.clone(),
        status,
        payment_status: order.payment_status,
        payment_method: order.payment_method,
        channel: order.channel,
        service_mode: order.service_mode,
        table_label: order.table_label.clone(),
        table_source: order.table_source,
        nickname: order.nickname.clone(),
        outlet: outlet_brief(s, &outlet),
        lines: lines.iter().map(order_line).collect(),
        totals: order_totals(order),
        qris,
        bill,
        payment_error,
        switchable_to,
        cancellable: pending,
        qris_available: can_qris,
        queue_code: order.queue_code.clone(),
        ahead_count,
        created_at: order.created_at,
        paid_at: order.paid_at,
        // while held steps keep the order behind, public views do not see the times they set
        preparing_at: projection.preparing_at(order.preparing_at),
        ready_at: projection.ready_at(order.ready_at),
        completed_at: projection.completed_at(order.completed_at),
        cancelled_at: order.cancelled_at,
        voided_at: order.voided_at,
        refunded_at,
        last_called_at: projection.last_called_at(order.last_called_at),
        cancelled_by: order.cancel_reason.map(|r| r.cancelled_by()),
        void_reason: order.void_reason.clone(),
        replaced_by,
        receipt_url: paid.then(|| format!("/r/{}", order.public_token)),
        menu_url,
        cash_received: order.cash_received,
        change_due: order.change_due,
        payment_ref,
        late_payment,
        refund,
        can_forget_name: order.nickname.is_some(),
        qris_disabled_notice,
    })
}

/// `POST /api/orders/status`: at most 30 tokens; never a nickname or lines (02 C8).
pub async fn status_batch(
    s: &AppState,
    req: &StatusBatchRequest,
) -> Result<Vec<StatusBatchItem>, AppError> {
    if req.tokens.len() > STATUS_BATCH_MAX {
        return Err(AppError::field(
            "tokens",
            "too_many",
            format!("Maksimal {STATUS_BATCH_MAX} pesanan sekali periksa."),
        ));
    }
    let valid: Vec<&String> = req.tokens.iter().filter(|t| is_public_token(t)).collect();
    let mut conn = s.db.read().acquire().await?;
    let rows = repo::orders::status_batch(&mut *conn, &repo::json_list(&valid)).await?;
    let mut out = Vec::with_capacity(req.tokens.len());
    for token in &req.tokens {
        let Some(order) = rows.iter().find(|o| &o.public_token == token) else {
            out.push(StatusBatchItem {
                token: token.clone(),
                found: false,
                status: None,
                payment_status: None,
                queue_code: None,
                total: None,
                updated_at: None,
                replaced_by: None,
            });
            continue;
        };
        // the public projection over the order's held run (3.4.6 rule 4; RT-01)
        let status = super::views::public_projection_of(&mut conn, order)
            .await?
            .status;
        let replaced_by = match &order.replaced_by_order_id {
            Some(id) => repo::orders::public_token_of(&mut *conn, id).await?,
            None => None,
        };
        out.push(StatusBatchItem {
            token: token.clone(),
            found: true,
            status: Some(status),
            payment_status: Some(order.payment_status),
            queue_code: order.queue_code.clone(),
            total: Some(order.total),
            updated_at: Some(order.updated_at),
            replaced_by,
        });
    }
    Ok(out)
}

/// The customer-facing "already paid" answer (customer surface of 5.8).
fn already_paid_customer(order: &OrderRow) -> AppError {
    AppError::coded(ErrorCode::OrderAlreadyPaid)
        .with_details(serde_json::json!({ "queue_code": order.queue_code }))
}

/// Rejects orders that can no longer take a payment change.
fn ensure_payable(order: &OrderRow) -> Result<(), AppError> {
    match order.status {
        OrderStatus::PendingPayment => Ok(()),
        OrderStatus::Queued
        | OrderStatus::Preparing
        | OrderStatus::Ready
        | OrderStatus::Completed => Err(already_paid_customer(order)),
        OrderStatus::Cancelled | OrderStatus::Voided => {
            Err(AppError::coded(ErrorCode::OrderNotPayable))
        }
    }
}

/// `POST /api/orders/{token}/payment`: switch method or create a new QRIS after a failure.
/// The 7.4 sequence runs first on a live charge (`flow::end_open_charge`): a charge in flight is
/// 409 PAYMENT_IN_PROGRESS, a settlement found is 409 ORDER_ALREADY_PAID (nothing new is
/// created, 06 SEC-21), and an unreachable gateway refuses a new QRIS with 503
/// GATEWAY_UNAVAILABLE while a switch to cash proceeds with the old attempt marked
/// `expire_pending` (7.4 step 4, D-09). Cash to QRIS frees the bill code and resets
/// `extensions_used` in the same UPDATE (P9). `PaymentChange` bucket. Scope
/// `orders.payment:{order}`.
pub async fn change_payment(
    s: &AppState,
    token: &str,
    method: PaymentMethod,
    idem: &Idempotency,
) -> Result<Idempotent<OrderSnapshot>, AppError> {
    let order = order_by_token(s, token).await?;
    let scope = scopes::orders_payment(&order.id);
    if let Some(IdemStart::Replay { status, .. }) = idempotency_peek(s, &scope, idem).await? {
        return replayed(status, &snapshot_of(s, &order).await?);
    }
    ensure_payable(&order)?;
    let outlet = outlet_of(s, &order.outlet_id).await?;
    if method == PaymentMethod::Qris && !qris_available(s, &outlet) {
        return Err(AppError::coded(ErrorCode::QrisUnavailable));
    }
    s.limiter
        .check(Bucket::PaymentChange, order.id.as_str(), s.now_ms())
        .map_err(|retry_after_s| AppError::too_many(ErrorCode::RateLimited, retry_after_s))?;
    let exit = end_open_charge(s, &order).await?;
    if method == PaymentMethod::Qris && exit == ChargeExit::Unreachable {
        return Err(AppError::coded(ErrorCode::GatewayUnavailable));
    }

    let now = s.now_ms();
    let mut effects = Effects::default();
    let mut tx = s.db.begin_write().await?;
    if let IdemStart::Replay { status, .. } = idempotency_begin(&mut tx, &scope, idem, now).await? {
        tx.rollback().await?;
        return replayed(status, &snapshot_of(s, &order).await?);
    }
    let order = repo::orders::get_by_id(&mut *tx, &order.id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::OrderNotFound))?;
    ensure_payable(&order)?;
    let closed_to = match method {
        PaymentMethod::Cash => AttemptStatus::Cancelled,
        PaymentMethod::Qris => AttemptStatus::Expired,
    };
    close_open_attempt(&mut tx, &order.id, closed_to, exit, now).await?;
    let mut charge = None;
    match method {
        PaymentMethod::Cash => {
            let mut done = false;
            for _ in 0..BILL_CODE_DRAWS {
                let mut u = OrderUpdate::to(OrderStatus::PendingPayment);
                u.payment_method = Some(PaymentMethod::Cash);
                u.payment_status = Some(PaymentStatus::Unpaid);
                if order.bill_code.is_none() || order.payment_method != PaymentMethod::Cash {
                    u.bill_code = Patch::Set(
                        crate::codes::bill_code().map_err(|e| AppError::Internal(e.to_string()))?,
                    );
                    u.payment_expires_at =
                        Patch::Set(now + outlet.cash_bill_expiry_minutes * 60_000);
                }
                match repo::orders::set_status(
                    &mut tx,
                    &order.outlet_id,
                    &order.id,
                    OrderStatus::PendingPayment,
                    &u,
                    now,
                )
                .await
                {
                    Ok(1) => {
                        done = true;
                        break;
                    }
                    Ok(_) => return Err(AppError::coded(ErrorCode::OrderNotPayable)),
                    Err(e) if crate::db::is_unique_violation(&e) => continue,
                    Err(e) => return Err(e.into()),
                }
            }
            if !done {
                return Err(AppError::coded(ErrorCode::ServiceBusy));
            }
            idempotency_complete_local(
                &mut tx,
                &scope,
                idem,
                StatusCode::OK,
                Some(order.id.as_str()),
                None,
                now,
            )
            .await?;
        }
        PaymentMethod::Qris => {
            let mut u = OrderUpdate::to(OrderStatus::PendingPayment);
            u.payment_method = Some(PaymentMethod::Qris);
            u.bill_code = Patch::Clear;
            u.extensions_used = Some(0);
            u.payment_expires_at = Patch::Set(now + outlet.qris_expiry_minutes * 60_000);
            if order.payment_status == PaymentStatus::Pending {
                u.payment_status = Some(PaymentStatus::Unpaid);
            }
            repo::orders::set_status(
                &mut tx,
                &order.outlet_id,
                &order.id,
                OrderStatus::PendingPayment,
                &u,
                now,
            )
            .await?;
            let fresh = repo::orders::get_by_id(&mut *tx, &order.id)
                .await?
                .ok_or_else(|| AppError::Internal("order vanished".into()))?;
            charge = Some(insert_creating_attempt(&mut tx, s, &fresh, now).await?);
            IdemSlot {
                scope: scope.clone(),
                idem: idem.clone(),
                status: StatusCode::OK,
            }
            .start(&mut tx, now)
            .await?;
        }
    }
    tx.commit().await?;
    effects.publish(
        &order.outlet_id,
        DomainEvent::PaymentChanged {
            order_id: order.id.clone(),
        },
    );
    effects.run(s).await;
    if let Some((payment_id, provider_ref)) = charge {
        let slot = IdemSlot {
            scope,
            idem: idem.clone(),
            status: StatusCode::OK,
        };
        finish_charge(
            s,
            &outlet,
            &order.id,
            &payment_id,
            &provider_ref,
            Some(&slot),
        )
        .await?;
    }
    Ok(Idempotent::Fresh {
        status: StatusCode::OK,
        body: order_snapshot(s, token).await?,
    })
}

/// `POST /api/orders/{token}/check` (7.4): the endpoint answers 1 per 5 s per order (429
/// PAYMENT_CHECK_TOO_SOON, C-08); the gateway is asked at most 1 per 10 s per order (else the
/// local state); final orders answer from local state; a paid answer settles as 7.3 (06 SEC-24).
pub async fn check_payment(s: &AppState, token: &str) -> Result<OrderSnapshot, AppError> {
    let order = order_by_token(s, token).await?;
    let now = s.now_ms();
    s.limiter
        .check(Bucket::PaymentCheck, order.id.as_str(), now)
        .map_err(|retry_after_s| {
            AppError::too_many(ErrorCode::PaymentCheckTooSoon, retry_after_s)
        })?;
    if order.status == OrderStatus::PendingPayment
        && order.payment_method == PaymentMethod::Qris
        && let Some(open) = repo::payments::open_for_order(s.db.read(), &order.id).await?
        && open.status == AttemptStatus::Pending
        && let Some(provider_ref) = open.provider_ref
        && s.limiter
            .check(Bucket::GatewayCheck, order.id.as_str(), now)
            .is_ok()
        && let Err(e) = recheck(s, &provider_ref).await
    {
        tracing::warn!(
            event = "payment_check_unreachable",
            error = %e,
            "payment check could not reach the gateway"
        );
    }
    order_snapshot(s, token).await
}

/// `POST /api/orders/{token}/extend`: +15 min when 5 min or less remain, at most 10 times.
/// Scope `orders.extend:{order}`.
pub async fn extend_bill(
    s: &AppState,
    token: &str,
    idem: &Idempotency,
) -> Result<Idempotent<OrderSnapshot>, AppError> {
    let order = order_by_token(s, token).await?;
    let scope = scopes::orders_extend(&order.id);
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    if let IdemStart::Replay { status, .. } = idempotency_begin(&mut tx, &scope, idem, now).await? {
        tx.rollback().await?;
        return replayed(status, &snapshot_of(s, &order).await?);
    }
    let order = repo::orders::get_by_id(&mut *tx, &order.id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::OrderNotFound))?;
    if order.status != OrderStatus::PendingPayment {
        return Err(AppError::coded(ErrorCode::OrderNotPayable));
    }
    if order.payment_method != PaymentMethod::Cash || order.bill_code.is_none() {
        return Err(AppError::coded(ErrorCode::ExtendNotAllowed)
            .with_details(serde_json::json!({ "reason": "not_cash_bill" })));
    }
    if order.extensions_used >= MAX_CASH_EXTENSIONS {
        return Err(AppError::coded(ErrorCode::ExtendNotAllowed)
            .with_details(serde_json::json!({ "reason": "limit_reached" })));
    }
    // a bill past its deadline is over although the sweeper has not closed it yet (3.4.4; confirm
    // and hold refuse it the same way): an extension would bring it back to life
    if order.payment_expires_at.is_some_and(|e| e <= now) {
        return Err(AppError::coded(ErrorCode::OrderNotPayable));
    }
    let expires = order.payment_expires_at.unwrap_or(now);
    if expires - now > CASH_EXTEND_WHEN_REMAINING_MS {
        return Err(AppError::coded(ErrorCode::ExtendNotAllowed));
    }
    let mut u = OrderUpdate::to(OrderStatus::PendingPayment);
    u.payment_expires_at = Patch::Set(expires.max(now) + CASH_EXTENSION_MS);
    u.extensions_used = Some(order.extensions_used + 1);
    let rows = repo::orders::set_status(
        &mut tx,
        &order.outlet_id,
        &order.id,
        OrderStatus::PendingPayment,
        &u,
        now,
    )
    .await?;
    if rows != 1 {
        return Err(AppError::coded(ErrorCode::OrderNotPayable));
    }
    idempotency_complete_local(
        &mut tx,
        &scope,
        idem,
        StatusCode::OK,
        Some(order.id.as_str()),
        None,
        now,
    )
    .await?;
    tx.commit().await?;
    s.hub.publish(
        &order.outlet_id,
        now,
        DomainEvent::PaymentChanged {
            order_id: order.id.clone(),
        },
    );
    Ok(Idempotent::Fresh {
        status: StatusCode::OK,
        body: order_snapshot(s, token).await?,
    })
}

/// `POST /api/orders/{token}/cancel` (unpaid only). The 7.4 sequence runs first on a live
/// charge: a charge in flight is 409 PAYMENT_IN_PROGRESS, a settlement found is settled and
/// answers 409 ORDER_ALREADY_PAID, otherwise the charge is expired at the gateway before the
/// local cancel; an unreachable gateway never blocks the cancel (the attempt is marked
/// `expire_pending` and the sweeper retries, 06 SEC-68). Scope `orders.cancel:{order}`.
pub async fn cancel_by_customer(
    s: &AppState,
    token: &str,
    idem: &Idempotency,
) -> Result<Idempotent<OrderSnapshot>, AppError> {
    let order = order_by_token(s, token).await?;
    let scope = scopes::orders_cancel(&order.id);
    if let Some(IdemStart::Replay { status, .. }) = idempotency_peek(s, &scope, idem).await? {
        return replayed(status, &snapshot_of(s, &order).await?);
    }
    match order.status {
        OrderStatus::PendingPayment => {}
        OrderStatus::Cancelled => {
            return Ok(Idempotent::Fresh {
                status: StatusCode::OK,
                body: snapshot_of(s, &order).await?,
            });
        }
        OrderStatus::Queued
        | OrderStatus::Preparing
        | OrderStatus::Ready
        | OrderStatus::Completed => {
            return Err(already_paid_customer(&order));
        }
        OrderStatus::Voided => return Err(AppError::coded(ErrorCode::OrderNotCancellable)),
    }
    let exit = end_open_charge(s, &order).await?;
    let now = s.now_ms();
    let mut effects = Effects::default();
    let mut tx = s.db.begin_write().await?;
    if let IdemStart::Replay { status, .. } = idempotency_begin(&mut tx, &scope, idem, now).await? {
        tx.rollback().await?;
        return replayed(status, &snapshot_of(s, &order).await?);
    }
    let order = repo::orders::get_by_id(&mut *tx, &order.id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::OrderNotFound))?;
    match order.status {
        OrderStatus::PendingPayment => {}
        OrderStatus::Queued
        | OrderStatus::Preparing
        | OrderStatus::Ready
        | OrderStatus::Completed => {
            return Err(already_paid_customer(&order));
        }
        OrderStatus::Cancelled | OrderStatus::Voided => {
            return Err(AppError::coded(ErrorCode::OrderNotCancellable));
        }
    }
    close_open_attempt(&mut tx, &order.id, AttemptStatus::Cancelled, exit, now).await?;
    cancel_order_in_tx(
        &mut tx,
        &order,
        now,
        CancelReason::Customer,
        None,
        &mut effects,
    )
    .await?;
    idempotency_complete_local(
        &mut tx,
        &scope,
        idem,
        StatusCode::OK,
        Some(order.id.as_str()),
        None,
        now,
    )
    .await?;
    tx.commit().await?;
    effects.run(s).await;
    Ok(Idempotent::Fresh {
        status: StatusCode::OK,
        body: order_snapshot(s, token).await?,
    })
}

/// `true` while the QR token a table order was placed with is still its table's current token.
/// Every table order comes from the table's QR (`table_source = qr`; there is no manual table,
/// D-66), and the token that was current at the order's `created_at` is revoked once the table's
/// QR is regenerated at or after that time (06 SEC-04). A token issued before the order
/// (`qr_token_rotated_at < created_at`) is the order's own, with no query; otherwise the token
/// history decides, so a table created in the same millisecond as the order still counts as
/// current. A regeneration that races the order's own write within one millisecond counts as
/// revoked (the safe side).
async fn placed_with_current_qr<'e, E: sqlx::SqliteExecutor<'e>>(
    exec: E,
    order: &OrderRow,
    table: &DiningTableRow,
) -> sqlx::Result<bool> {
    if table.qr_token_rotated_at < order.created_at {
        return Ok(true);
    }
    let revoked =
        repo::tables::revoked_since(exec, &table.outlet_id, &table.id, order.created_at).await?;
    Ok(!revoked)
}

/// `POST /api/orders/{token}/reorder` ("Buat QRIS Baru" after expiry): new order, the old
/// one gets `replaced_by_order_id`. Scope `orders.reorder:{order}`. The checks answer exactly
/// like `POST /api/orders` would for the table QR the old order was placed with (5.3,
/// orchestrator ruling NEW-C2-02): a table whose QR was regenerated since is 410
/// TABLE_QR_REVOKED (06 SEC-04: the old token, and so its orders, no longer reach the table),
/// a table that is no longer active is 410 TABLE_INACTIVE (no counter fallback), a counter
/// original reorders as a counter takeaway order, and a `qr_counter` order is never dine-in
/// (06 SEC-11).
pub async fn reorder(
    s: &AppState,
    token: &str,
    req: ReorderRequest,
    ctx: CustomerCtx,
    idem: &Idempotency,
) -> Result<Idempotent<OrderCreated>, AppError> {
    let ctx = &ctx;
    let method = req.payment_method;
    let old = order_by_token(s, token).await?;
    let scope = scopes::orders_reorder(&old.id);
    if let Some(IdemStart::Replay {
        status,
        resource_id,
        ..
    }) = idempotency_peek(s, &scope, idem).await?
    {
        return replay_created(s, status, resource_id).await;
    }
    if old.status != OrderStatus::Cancelled || old.replaced_by_order_id.is_some() {
        return Err(AppError::coded(ErrorCode::ReorderNotAllowed));
    }
    let outlet = outlet_of(s, &old.outlet_id).await?;
    if !outlet.is_active {
        return Err(AppError::coded(ErrorCode::OutletNotFound));
    }
    // 4.2 context, as `place_order` answers for the table QR the old order was placed with
    // (NEW-C2-02): a regenerated QR is 410 TABLE_QR_REVOKED (06 SEC-04: no order with the old
    // token, also through its orders), then an inactive table is 410 TABLE_INACTIVE
    let table: Option<DiningTableRow> = match &old.table_id {
        Some(id) => {
            let table = repo::tables::get(s.db.read(), &outlet.id, id)
                .await?
                .ok_or_else(|| AppError::coded(ErrorCode::TableInactive))?;
            if !placed_with_current_qr(s.db.read(), &old, &table).await? {
                return Err(AppError::coded(ErrorCode::TableQrRevoked));
            }
            if !table.is_active {
                return Err(AppError::coded(ErrorCode::TableInactive));
            }
            Some(table)
        }
        None => None,
    };
    let channel = if table.is_some() {
        Channel::QrTable
    } else {
        Channel::QrCounter
    };
    check_entry_service_mode(channel, old.service_mode)?;
    let context = OrderContext {
        channel,
        table_source: table
            .as_ref()
            .map(|_| old.table_source.unwrap_or(TableSource::Qr)),
        table,
        outlet,
    };
    let lines = lines_of(s, &old).await?;
    // spam limits run in the order transaction after the open and paused checks (4.2)
    let spec = NewOrderSpec {
        context: &context,
        service_mode: old.service_mode,
        nickname: NewNickname::Stored(old.nickname.clone()),
        payment_method: method,
        lines: &lines,
        // 5.2: absent compares with the old total (05 7.2); present with the re-priced total,
        // so the confirm after 409 TOTAL_CHANGED can succeed (C7)
        expected_total: Some(req.expected_total.unwrap_or(old.total)),
        created_by: None,
        customer: Some(ctx),
        scope,
        idem,
        counter_cash: None,
        replaces: Some((old.id.clone(), ErrorCode::ReorderNotAllowed)),
        device_hash: None,
        limits: LineLimits::CUSTOMER,
    };
    create_and_charge(s, spec).await
}

/// The cart of a stored order as new line inputs (reorder and "Buat Ulang Tagihan"): same items,
/// options, quantities and notes; a line whose item no longer exists is 409 ITEM_SOLD_OUT.
pub(crate) async fn lines_of(s: &AppState, order: &OrderRow) -> Result<Vec<LineInput>, AppError> {
    let mut conn = s.db.read().acquire().await?;
    let old_lines = repo::orders::get_lines(&mut conn, &order.id).await?;
    drop(conn);
    let mut lines = Vec::with_capacity(old_lines.len());
    for (item, options) in &old_lines {
        let Some(item_id) = item.menu_item_id.clone() else {
            return Err(AppError::coded(ErrorCode::ItemSoldOut)
                .with_details(serde_json::json!({ "Nama menu": item.name })));
        };
        lines.push(LineInput {
            key: None,
            item_id,
            qty: item.quantity,
            option_ids: options.iter().filter_map(|o| o.option_id.clone()).collect(),
            note: item.note.clone(),
            seen_unit_price: Some(item.unit_price),
        });
    }
    Ok(lines)
}

/// `GET /pesanan/{token}/qris.png`: the active charge's QR (4.2): the payload, or the PNG
/// proxied from `qr_image_url` when the charge has no `qr_string` (7.1; cached per attempt
/// until its `expires_at`). 404 ORDER_NOT_FOUND without an active charge.
pub async fn qris_image(s: &AppState, token: &str) -> Result<QrImageSource, AppError> {
    let order = order_by_token(s, token).await?;
    active_qr_source(s, &order).await
}

/// The QR source of an order's active charge (shared with the counter screen).
pub(crate) async fn active_qr_source(
    s: &AppState,
    order: &OrderRow,
) -> Result<QrImageSource, AppError> {
    let not_found = || AppError::coded(ErrorCode::OrderNotFound);
    if order.status != OrderStatus::PendingPayment || order.payment_method != PaymentMethod::Qris {
        return Err(not_found());
    }
    let open = repo::payments::open_for_order(s.db.read(), &order.id)
        .await?
        .filter(|p| p.status == AttemptStatus::Pending)
        .ok_or_else(not_found)?;
    if let Some(qr) = open.qr_string {
        return Ok(QrImageSource::Payload(qr));
    }
    let url = open.qr_image_url.ok_or_else(not_found)?;
    let now = s.now_ms();
    if let Some(png) = s.qr_png_cache.get(&open.id, now) {
        return Ok(QrImageSource::Png(png));
    }
    let (content_type, bytes) = s.gateway.fetch_qr_image(&url).await?;
    let png = bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    if !png || content_type != "image/png" {
        tracing::warn!(
            event = "gateway_qr_not_png",
            "gateway qr image is not a png"
        );
        return Err(AppError::coded(ErrorCode::GatewayUnavailable));
    }
    if let Some(expires_at) = open.expires_at {
        s.qr_png_cache
            .put(open.id.clone(), expires_at, bytes.clone(), now);
    }
    Ok(QrImageSource::Png(bytes))
}

/// `GET /pesanan/{token}/bill.svg` payload (4.2): `"PM-K7P-4Q2"` for an unpaid customer cash
/// bill; 404 ORDER_NOT_FOUND otherwise.
pub async fn bill_payload(s: &AppState, token: &str) -> Result<String, AppError> {
    let order = order_by_token(s, token).await?;
    match (&order.bill_code, order.status, order.payment_method) {
        (Some(code), OrderStatus::PendingPayment, PaymentMethod::Cash) => Ok(bill_qr_payload(code)),
        (None, _, _)
        | (Some(_), OrderStatus::PendingPayment, PaymentMethod::Qris)
        | (
            Some(_),
            OrderStatus::Queued
            | OrderStatus::Preparing
            | OrderStatus::Ready
            | OrderStatus::Completed
            | OrderStatus::Cancelled
            | OrderStatus::Voided,
            _,
        ) => Err(AppError::coded(ErrorCode::OrderNotFound)),
    }
}

/// `POST /api/orders/{token}/forget-name` (06 SEC-85, 3.8): clears the nickname at once in any
/// order state and audits `order.name_forgotten` (`actor_kind = 'customer'`, no nickname in the
/// row) in the same transaction; after commit `PaymentChanged` makes open order pages (and the
/// cashier list) refetch. Idempotent by value.
pub async fn forget_name(s: &AppState, token: &str) -> Result<OrderSnapshot, AppError> {
    let order = order_by_token(s, token).await?;
    let now = s.now_ms();
    if order.nickname.is_some() {
        let mut tx = s.db.begin_write().await?;
        let changed = repo::orders::forget_nickname(&mut tx, &order.id, now).await?;
        if changed > 0 {
            let e = audit_entry(
                &order.organization_id,
                Some(&order.outlet_id),
                now,
                (ActorKind::Customer, None),
                "order.name_forgotten",
                ("order", Some(order.id.to_string())),
            );
            repo::audit::append(&mut tx, &e).await?;
        }
        tx.commit().await?;
        if changed > 0 {
            s.hub.publish(
                &order.outlet_id,
                now,
                DomainEvent::PaymentChanged {
                    order_id: order.id.clone(),
                },
            );
        }
    }
    order_snapshot(s, token).await
}

/// `GET /r/{token}`: paid, voided or refunded orders only (unpaid answers ORDER_NOT_PAYABLE so
/// the page redirects to `/pesanan/{token}`). The receipt projection carries no nickname and no
/// line notes, on screen and in print (10.1 C9, 06 SEC-83, BS-11).
pub async fn receipt(s: &AppState, token: &str) -> Result<OrderSnapshot, AppError> {
    let mut snapshot = order_snapshot(s, token).await?;
    if !matches!(
        snapshot.payment_status,
        PaymentStatus::Paid | PaymentStatus::Refunded
    ) {
        return Err(AppError::coded(ErrorCode::OrderNotPayable));
    }
    snapshot.nickname = None;
    snapshot.can_forget_name = false;
    for line in &mut snapshot.lines {
        line.note = None;
    }
    Ok(snapshot)
}

/// The token holder's order stream (6.4 "Customer order"): `PublicOrderChanged`,
/// `PaymentChanged`, `PaymentNeedsRefund` and `PaymentRefunded` of this order give `order` with
/// the full snapshot (public status, current `version`); other orders' events never reach it.
struct OrderStream {
    state: AppState,
    order_id: OrderId,
    outlet_id: crate::domain::OutletId,
}

impl OrderStream {
    async fn map(&self, input: SseInput) -> SseOutput {
        let env = match input {
            SseInput::Tick => return send_or_skip(ping_event(self.state.now_ms())),
            SseInput::Event(env) => env,
        };
        if env.outlet_id != self.outlet_id {
            return SseOutput::Skip;
        }
        let concerns_us = match &env.event {
            DomainEvent::PublicOrderChanged { order_id, .. }
            | DomainEvent::PaymentChanged { order_id }
            | DomainEvent::PaymentNeedsRefund { order_id, .. }
            | DomainEvent::PaymentRefunded { order_id, .. } => *order_id == self.order_id,
            DomainEvent::OrderCreated { .. }
            | DomainEvent::OrderPaid { .. }
            | DomainEvent::OrderStepped { .. }
            | DomainEvent::OrderStepUndone { .. }
            | DomainEvent::OrderAnnounced { .. }
            | DomainEvent::OrderCancelled { .. }
            | DomainEvent::OrderVoided { .. }
            | DomainEvent::ItemAvailability { .. }
            | DomainEvent::OptionAvailability { .. }
            | DomainEvent::MenuChanged { .. }
            | DomainEvent::OutletChanged { .. }
            | DomainEvent::TableChanged { .. }
            | DomainEvent::BillReplaced { .. }
            | DomainEvent::BusinessDayChanged { .. }
            | DomainEvent::TvTest
            | DomainEvent::SessionRevoked { .. } => false,
        };
        if !concerns_us {
            return SseOutput::Skip;
        }
        let row = match repo::orders::get_by_id(self.state.db.read(), &self.order_id).await {
            Ok(Some(row)) => row,
            Ok(None) => return SseOutput::Close,
            Err(e) => {
                tracing::warn!(
                    event = "order_stream_read_failed",
                    error = %e,
                    "order stream read failed"
                );
                return SseOutput::Skip;
            }
        };
        match snapshot_of(&self.state, &row).await {
            Ok(snapshot) => send_or_skip(json_event(names::ORDER, &snapshot)),
            Err(e) => {
                tracing::warn!(
                    event = "order_stream_snapshot_failed",
                    error = %e,
                    "order stream snapshot failed"
                );
                SseOutput::Skip
            }
        }
    }
}

/// `GET /api/orders/{token}/events` (6.4; retry 3000 ms): SSE `order` with the full snapshot.
/// The stream counts against [`SseLimits`](crate::realtime::SseLimits) with `client_ip` and the
/// token's hash: 5 streams per token (the sixth is 429), 300 per IP, 1000 in total (503).
pub async fn order_events(
    s: &AppState,
    token: &str,
    client_ip: std::net::IpAddr,
) -> Result<Response, AppError> {
    let order = order_by_token(s, token).await?;
    let permit = s.sse.acquire(
        client_ip,
        SseScope::Order {
            token_hash: crate::auth::token_hash(token),
        },
    )?;
    let ctx = Arc::new(OrderStream {
        state: s.clone(),
        order_id: order.id.clone(),
        outlet_id: order.outlet_id.clone(),
    });
    let sse = sse_response(
        &s.hub,
        s.shutdown.clone(),
        permit,
        Duration::from_millis(3000),
        serde_json::json!({ "server_time_ms": s.now_ms() }),
        move |input| {
            let ctx = Arc::clone(&ctx);
            async move { ctx.map(input).await }
        },
    );
    Ok(stream_response(sse))
}
