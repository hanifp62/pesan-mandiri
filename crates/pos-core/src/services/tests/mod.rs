//! Service tests on `TestApp` (05 13.1): every service function with a success and an error
//! test, the money flows end to end, concurrency, privacy and security. No sleeps: time moves
//! with `Clock::advance`, waits use notifications or bounded stream reads.

mod admin;
mod cashier;
mod concurrency;
mod flows;
mod kitchen;
mod logging;
mod midtrans;
mod ordering;
mod privacy;
mod realtime;
mod security;

use std::net::{IpAddr, Ipv4Addr};

use crate::api::{CreateOrderRequest, LineInput, OrderContextInput, OrderCreated};
use crate::auth::{StaffSession, token_hash};
use crate::domain::{MenuItemId, OptionId, PaymentMethod, Role, ServiceMode};
use crate::error::{AppError, ErrorCode};
use crate::http::{Idempotency, Idempotent};
use crate::repo;
use crate::services::ordering::CustomerCtx;
use crate::testing::TestApp;

/// A fresh idempotency key with a random request hash.
pub(crate) fn idem() -> Idempotency {
    Idempotency {
        key: uuid::Uuid::new_v4().to_string(),
        request_hash: token_hash(&uuid::Uuid::new_v4().to_string()),
    }
}

/// A customer context with its own IP and device (so tests do not share spam limits).
pub(crate) fn ctx(n: u32) -> CustomerCtx {
    let [a, b, c, d] = n.to_be_bytes();
    CustomerCtx {
        client_ip: IpAddr::V4(Ipv4Addr::new(10, a.wrapping_add(b), c, d)),
        device_hash: Some(token_hash(&format!("device-{n}"))),
    }
}

/// The unlockable view of a session (logout and unlock take it, 4.1).
pub(crate) fn unlockable(who: &StaffSession) -> crate::auth::UnlockableSession {
    crate::auth::UnlockableSession {
        session: who.clone(),
        idle_locked: false,
    }
}

/// A staff request context (`api::LoginContext`) from a fixed test IP.
pub(crate) fn staff_ctx() -> crate::api::LoginContext {
    crate::api::LoginContext {
        client_ip: IpAddr::V4(Ipv4Addr::new(10, 9, 9, 9)),
        known_device: None,
        user_agent_class: "desktop",
    }
}

/// A unique context per call.
pub(crate) fn fresh_ctx() -> CustomerCtx {
    ctx(rand_u32())
}

fn rand_u32() -> u32 {
    let b = uuid::Uuid::new_v4().into_bytes();
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

/// One cart line.
pub(crate) fn line(item: &MenuItemId, qty: i64, options: Vec<OptionId>) -> LineInput {
    LineInput {
        key: None,
        item_id: item.clone(),
        qty,
        option_ids: options,
        note: None,
        seen_unit_price: None,
    }
}

/// The counter context of the demo outlet.
pub(crate) fn counter(app: &TestApp) -> OrderContextInput {
    OrderContextInput::Counter {
        outlet_slug: app.outlet_slug().to_owned(),
    }
}

/// The table context of table `n`.
pub(crate) async fn table(app: &TestApp, n: i64) -> OrderContextInput {
    OrderContextInput::Table {
        table_token: app.table_token(n).await,
    }
}

/// An order request.
pub(crate) fn order_req(
    context: OrderContextInput,
    mode: ServiceMode,
    method: PaymentMethod,
    lines: Vec<LineInput>,
    expected_total: i64,
) -> CreateOrderRequest {
    CreateOrderRequest {
        context,
        service_mode: mode,
        nickname: None,
        payment_method: method,
        lines,
        menu_version: None,
        expected_total,
    }
}

/// The body of a fresh idempotent result (panics on a replay).
pub(crate) fn fresh<T>(r: Idempotent<T>) -> T {
    match r {
        Idempotent::Fresh { body, .. } => body,
        Idempotent::Replayed { .. } => panic!("expected a fresh result"),
    }
}

/// The error code of a result.
pub(crate) fn code<T: std::fmt::Debug>(r: Result<T, AppError>) -> ErrorCode {
    match r {
        Ok(v) => panic!("expected an error, got {v:?}"),
        Err(e) => e.error_code(),
    }
}

/// Places an order with a fresh context and key.
pub(crate) async fn place(app: &TestApp, req: CreateOrderRequest) -> OrderCreated {
    fresh(
        crate::services::ordering::place_order(&app.state, req, fresh_ctx(), &idem())
            .await
            .unwrap(),
    )
}

/// A counter takeaway order of one "Air Mineral" (Rp4.000, no options).
pub(crate) async fn air_order(app: &TestApp, method: PaymentMethod) -> OrderCreated {
    let air = app.item_id("Air Mineral").await;
    place(
        app,
        order_req(
            counter(app),
            ServiceMode::Takeaway,
            method,
            vec![line(&air, 1, vec![])],
            4_000,
        ),
    )
    .await
}

/// A staff session object for `role` (the row `TestApp::login` writes).
pub(crate) async fn who(app: &TestApp, role: Role) -> StaffSession {
    let t = app.login(role).await;
    let staff = repo::staff::get(app.state.db.read(), &t.staff_id)
        .await
        .unwrap()
        .unwrap();
    StaffSession {
        token_hash: token_hash(&t.token),
        staff_id: staff.id,
        organization_id: staff.organization_id,
        outlet_id: staff.outlet_id,
        display_name: staff.display_name,
        role: staff.role,
        csrf_token: t.csrf_token,
        staff_code: staff.staff_code,
    }
}

/// The order row of a public token.
pub(crate) async fn row(app: &TestApp, token: &str) -> repo::OrderRow {
    repo::orders::get_by_token(app.state.db.read(), token)
        .await
        .unwrap()
        .unwrap()
}

/// Every audit action in id order.
pub(crate) async fn audit_actions(app: &TestApp) -> Vec<String> {
    sqlx::query_scalar("SELECT action FROM audit_log ORDER BY id")
        .fetch_all(app.state.db.read())
        .await
        .unwrap()
}

/// Settles a QRIS order through the simulator pipeline.
pub(crate) async fn settle(app: &TestApp, token: &str) -> crate::api::OrderSnapshot {
    crate::services::payments::demo_settle(&app.state, token)
        .await
        .unwrap()
}

/// A paid QRIS dine-in order of one "Air Mineral" from table 1 (queue prefix `A`).
pub(crate) async fn paid_dine_in(app: &TestApp) -> OrderCreated {
    let air = app.item_id("Air Mineral").await;
    let created = place(
        app,
        order_req(
            table(app, 1).await,
            ServiceMode::DineIn,
            PaymentMethod::Qris,
            vec![line(&air, 1, vec![])],
            4_000,
        ),
    )
    .await;
    settle(app, &created.public_token).await;
    created
}
