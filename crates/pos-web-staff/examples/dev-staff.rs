//! Visual-QA dev server of the staff pages (WP-STAFF). Not part of the product.
//!
//! ```text
//! cargo build -p pos-web-staff --example dev-staff --locked
//! PORT=7102 target/<dir>/debug/examples/dev-staff  # DEV_OUTLETS=2 for the outlet select
//! ```
//!
//! Builds an `AppState` through `pos_core::testing::TestApp` (demo mode, simulator gateway, a
//! temporary database, the demo seed; with `DEV_OUTLETS=2` also the two-outlet fixture of
//! 3.9.3), merges `pos_web_staff::router()` with `pos_ui::assets::routes()`, sets the 8.G headers
//! and CSP that pos-server sets in production, runs the 2.11 jobs on their intervals, lets the
//! fixed test clock follow the wall clock and listens on 127.0.0.1:$PORT (default 7102). The
//! `/_dev/*` routes reach every Kasir and Antrean state through the real pos-core services: a
//! session per demo role, customer cash bills, paid orders, kitchen steps, a void, a double
//! payment to return, sold-out items and the clock.

#![forbid(unsafe_code)]

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{FromRequestParts, Path, Query, Request, State};
use axum::http::{HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use maud::html;
use pos_core::api::{
    CounterOrderRequest, CounterPayment, CreateOrderRequest, KitchenTicket, LineInput,
    LoginContext, OrderContextInput, QuoteRequest, SwitchToCashRequest, TransitionRequest,
    VoidRequest,
};
use pos_core::auth::StaffSession;
use pos_core::http::{Idempotency, Idempotent, request_hash};
use pos_core::repo::payment_events::NewPaymentEvent;
use pos_core::services::ordering::CustomerCtx;
use pos_core::services::{cashier, counter, kitchen, ordering, payments, quote, refunds};
use pos_core::testing::{MANAGER_PIN, OWNER_PIN, TestApp};
use pos_core::{
    AppError, ErrorCode, OrderStatus, PaymentMethod, Provider, RefundMethod, Role, ServiceMode,
};
use serde::Deserialize;
use serde_json::json;

/// 8.G HTML policy (exact), as pos-server sets it.
const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' blob:; font-src 'self'; connect-src 'self'; media-src 'self'; manifest-src 'self'; worker-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; require-trusted-types-for 'script'; trusted-types pm-sw";
/// 8.G default `Permissions-Policy` when a response names none.
const DEFAULT_PERMISSIONS: &str = "camera=(), microphone=(), geolocation=(), payment=(), usb=()";

type DevResult = Result<Response, Fail>;

/// A failed dev step: the response to send, boxed so every `Result` stays small.
struct Fail(Box<Response>);

impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        *self.0
    }
}

fn fail(e: AppError) -> Fail {
    Fail(Box::new(e.into_response()))
}

fn wall_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// The demo world plus the clock offset of `/_dev/advance`.
struct Dev {
    app: TestApp,
    offset_ms: Arc<AtomicI64>,
    keys: AtomicU64,
    orders: AtomicU64,
}

impl Dev {
    fn idem(&self, path: &str) -> Idempotency {
        let n = self.keys.fetch_add(1, Ordering::Relaxed);
        Idempotency {
            key: format!("dev-{:013}-{n:08}", wall_now_ms()),
            request_hash: request_hash(&Method::POST, path, n.to_string().as_bytes()),
        }
    }

    /// A fresh session of the demo account of `role`, read through the real extractor.
    async fn who(&self, role: Role) -> Result<StaffSession, Fail> {
        let login = self.app.login(role).await;
        let req = TestApp::with_session(self.app.get("/api/staff/me"), &login);
        let (mut parts, _body) = req.into_parts();
        StaffSession::from_request_parts(&mut parts, &self.app.state)
            .await
            .map_err(|rejection| Fail(Box::new(rejection.into_response())))
    }

    fn login_ctx() -> LoginContext {
        LoginContext {
            client_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
            known_device: None,
            user_agent_class: "desktop",
        }
    }

    fn customer_ctx(&self) -> CustomerCtx {
        let n = self.orders.fetch_add(1, Ordering::Relaxed);
        CustomerCtx {
            client_ip: IpAddr::V4(Ipv4Addr::new(
                10,
                30,
                u8::try_from((n / 250) % 250).unwrap_or(0),
                u8::try_from(n % 250).unwrap_or(0) + 1,
            )),
            device_hash: None,
        }
    }

    /// The demo lines of an order: `items` portions over the first menu items with options.
    async fn lines(&self, items: u32, note: Option<String>) -> Vec<LineInput> {
        let mut lines = vec![LineInput {
            key: None,
            item_id: self.app.item_id("Air Mineral").await,
            qty: i64::from(items.clamp(1, 9)),
            option_ids: vec![],
            note,
            seen_unit_price: None,
        }];
        if items > 1 {
            lines.push(LineInput {
                key: None,
                item_id: self.app.item_id("Es Teh Manis").await,
                qty: 1,
                option_ids: vec![self.app.option_id("Penyajian", "Dingin").await],
                note: None,
                seen_unit_price: None,
            });
        }
        lines
    }

    /// Places a customer order through the real service; returns its public token.
    async fn place(
        &self,
        mode: ServiceMode,
        method: PaymentMethod,
        table: i64,
        nickname: Option<String>,
        lines: Vec<LineInput>,
    ) -> Result<String, Fail> {
        let s = &self.app.state;
        let context = match mode {
            ServiceMode::DineIn => OrderContextInput::Table {
                table_token: self.app.table_token(table.clamp(1, 10)).await,
            },
            ServiceMode::Takeaway => OrderContextInput::Counter {
                outlet_slug: self.app.outlet_slug().to_owned(),
            },
        };
        let q = quote::quote(
            s,
            &QuoteRequest {
                context: context.clone(),
                service_mode: mode,
                lines: lines.clone(),
                menu_version: None,
            },
        )
        .await
        .map_err(fail)?;
        let req = CreateOrderRequest {
            context,
            service_mode: mode,
            nickname,
            payment_method: method,
            lines,
            menu_version: None,
            expected_total: q.totals.total,
        };
        match ordering::place_order(s, req, self.customer_ctx(), &self.idem("/api/orders"))
            .await
            .map_err(fail)?
        {
            Idempotent::Fresh { body, .. } => Ok(body.public_token),
            Idempotent::Replayed { body, .. } => {
                Ok(body["public_token"].as_str().unwrap_or_default().to_owned())
            }
        }
    }

    /// A pending customer cash bill; returns its display code.
    async fn bill(
        &self,
        table: Option<i64>,
        nickname: Option<String>,
        items: u32,
    ) -> Result<String, Fail> {
        let mode = if table.is_some() {
            ServiceMode::DineIn
        } else {
            ServiceMode::Takeaway
        };
        let lines = self.lines(items, None).await;
        let token = self
            .place(
                mode,
                PaymentMethod::Cash,
                table.unwrap_or(1),
                nickname,
                lines,
            )
            .await?;
        let snapshot = ordering::order_snapshot(&self.app.state, &token)
            .await
            .map_err(fail)?;
        snapshot
            .bill
            .map(|b| b.display_code)
            .ok_or_else(|| fail(AppError::internal("cash order without a bill")))
    }

    /// A paid QRIS order (simulator settlement) for the kitchen; returns its queue code.
    async fn paid(
        &self,
        mode: ServiceMode,
        nickname: Option<String>,
        note: Option<String>,
        items: u32,
    ) -> Result<String, Fail> {
        let n = i64::try_from(self.orders.load(Ordering::Relaxed) % 10).unwrap_or(0) + 1;
        let lines = self.lines(items, note).await;
        let token = self
            .place(mode, PaymentMethod::Qris, n, nickname, lines)
            .await?;
        payments::demo_settle(&self.app.state, &token)
            .await
            .map_err(fail)?
            .queue_code
            .ok_or_else(|| fail(AppError::internal("settled without a queue code")))
    }

    async fn ticket(&self, who: &StaffSession, code: &str) -> Result<KitchenTicket, Fail> {
        let b = kitchen::board(&self.app.state, who).await.map_err(fail)?;
        b.queued
            .into_iter()
            .chain(b.preparing)
            .chain(b.ready)
            .chain(b.recently_completed)
            .find(|t| t.queue_code == code)
            .ok_or_else(|| fail(AppError::coded(ErrorCode::OrderNotFound)))
    }

    async fn step(&self, code: &str, to: OrderStatus) -> Result<KitchenTicket, Fail> {
        let dapur = self.who(Role::Kitchen).await?;
        let t = self.ticket(&dapur, code).await?;
        let req = TransitionRequest {
            expected: t.status,
            to,
        };
        kitchen::transition_order(&self.app.state, &dapur, &t.order_id, req)
            .await
            .map(|r| r.ticket)
            .map_err(fail)
    }

    /// Moves the clock and runs the jobs once (held steps become public after 5 s).
    async fn advance(&self, ms: i64) {
        self.offset_ms.fetch_add(ms, Ordering::Relaxed);
        self.app.advance(ms);
        self.app.run_jobs().await;
    }

    /// A counter QRIS order switched to cash, then the QRIS money arrives anyway: a double
    /// payment for "Perlu Pengembalian Uang".
    async fn double_payment(&self) -> Result<String, Fail> {
        let s = &self.app.state;
        let kasir = self.who(Role::Cashier).await?;
        let req = CounterOrderRequest {
            lines: self.lines(1, None).await,
            nickname: None,
            expected_total: 4_000,
            payment: CounterPayment::Qris,
        };
        let created =
            match counter::create_counter_order(s, &kasir, req, &self.idem("/api/staff/orders"))
                .await
                .map_err(fail)?
            {
                Idempotent::Fresh { body, .. } => body.order,
                Idempotent::Replayed { .. } => {
                    return Err(fail(AppError::internal("a new key never replays")));
                }
            };
        let attempt = pos_core::repo::payments::latest_for_order(s.db.read(), &created.order_id)
            .await
            .map_err(|e| fail(AppError::Db(e)))?
            .ok_or_else(|| fail(AppError::internal("no QRIS attempt")))?;
        let path = format!(
            "/api/staff/orders/{}/switch-to-cash",
            created.order_id.as_str()
        );
        let paid = counter::switch_counter_to_cash(
            s,
            &kasir,
            &created.order_id,
            SwitchToCashRequest {
                amount_received: 4_000,
                expected_total: 4_000,
            },
            &self.idem(&path),
        )
        .await
        .map_err(fail)?;
        let queue = match paid {
            Idempotent::Fresh { body, .. } => body.queue_code,
            Idempotent::Replayed { body, .. } => {
                body["queue_code"].as_str().unwrap_or_default().to_owned()
            }
        };
        let provider_ref = attempt.provider_ref.clone().unwrap_or_default();
        let mut tx =
            s.db.begin_write()
                .await
                .map_err(|e| fail(AppError::Db(e)))?;
        pos_core::repo::payment_events::insert_dedup(
            &mut tx,
            &NewPaymentEvent {
                organization_id: attempt.organization_id.clone(),
                outlet_id: attempt.outlet_id.clone(),
                provider: Provider::Simulator,
                provider_ref: provider_ref.clone(),
                provider_transaction_id: format!("SIM-{provider_ref}"),
                transaction_status: "settlement".to_owned(),
                status_code: "200".to_owned(),
                gross_amount: format!("{}.00", attempt.amount),
                fraud_status: None,
                raw_body: r#"{"demo":true}"#.to_owned(),
                received_at: s.now_ms(),
            },
        )
        .await
        .map_err(|e| fail(AppError::Db(e)))?;
        tx.commit().await.map_err(|e| fail(AppError::Db(e)))?;
        pos_core::jobs::process_payment_events(s)
            .await
            .map_err(fail)?;
        Ok(queue)
    }
}

// ---- /_dev routes ------------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
struct Params {
    mode: Option<String>,
    count: Option<u32>,
    items: Option<u32>,
    table: Option<i64>,
    nickname: Option<String>,
    note: Option<String>,
    code: Option<String>,
    to: Option<String>,
    minutes: Option<i64>,
    ms: Option<i64>,
    item: Option<String>,
    available: Option<bool>,
    next: Option<String>,
    back: Option<u8>,
    order: Option<String>,
}

impl Params {
    fn code(&self) -> Result<&str, Fail> {
        self.code
            .as_deref()
            .ok_or_else(|| fail(AppError::coded(ErrorCode::ValidationFailed)))
    }
}

fn done(p: &Params, body: serde_json::Value) -> DevResult {
    if p.back.is_some() {
        Ok(Redirect::to("/_dev").into_response())
    } else {
        Ok(axum::Json(body).into_response())
    }
}

fn role_of(name: &str) -> Option<Role> {
    match name {
        "owner" | "pemilik" => Some(Role::Owner),
        "manager" | "manajer" => Some(Role::Manager),
        "cashier" | "kasir" => Some(Role::Cashier),
        "kitchen" | "dapur" => Some(Role::Kitchen),
        _ => None,
    }
}

/// `GET /_dev/login/{role}?next=`: a session of the demo account, then the page.
async fn dev_login(
    State(dev): State<Arc<Dev>>,
    Path(role): Path<String>,
    Query(p): Query<Params>,
) -> DevResult {
    let role = role_of(&role).ok_or_else(|| fail(AppError::coded(ErrorCode::NotFound)))?;
    let session = dev.app.login(role).await;
    let target = p
        .next
        .filter(|n| pos_core::auth::is_safe_next(n))
        .unwrap_or_else(|| pos_core::auth::role_home(role).to_owned());
    let mut res = Redirect::to(&target).into_response();
    res.headers_mut().append(
        header::SET_COOKIE,
        pos_core::auth::session_cookie(&dev.app.state.config, &session.token),
    );
    Ok(res)
}

async fn dev_bill(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let mut codes = Vec::new();
    for n in 0..p.count.unwrap_or(1).clamp(1, 30) {
        let table = match p.mode.as_deref() {
            Some("takeaway") => None,
            _ => Some(p.table.unwrap_or(1) + i64::from(n)),
        };
        codes.push(
            dev.bill(table, p.nickname.clone(), p.items.unwrap_or(1))
                .await?,
        );
    }
    done(&p, json!({ "bills": codes }))
}

async fn dev_order(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let mut codes = Vec::new();
    for n in 0..p.count.unwrap_or(1).clamp(1, 40) {
        let mode = match p.mode.as_deref() {
            Some("takeaway") => ServiceMode::Takeaway,
            Some("dine_in") => ServiceMode::DineIn,
            _ if n.is_multiple_of(3) => ServiceMode::Takeaway,
            _ => ServiceMode::DineIn,
        };
        codes.push(
            dev.paid(
                mode,
                p.nickname.clone(),
                p.note.clone(),
                p.items.unwrap_or(1),
            )
            .await?,
        );
    }
    done(&p, json!({ "codes": codes }))
}

async fn dev_step(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let to = match p.to.as_deref() {
        Some("queued") => OrderStatus::Queued,
        Some("preparing") => OrderStatus::Preparing,
        Some("completed") => OrderStatus::Completed,
        _ => OrderStatus::Ready,
    };
    let t = dev.step(p.code()?, to).await?;
    done(&p, json!({ "code": t.queue_code, "status": t.status }))
}

async fn dev_void(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let owner = dev.who(Role::Owner).await?;
    let dapur = dev.who(Role::Kitchen).await?;
    let t = dev.ticket(&dapur, p.code()?).await?;
    let req = VoidRequest {
        reason: Some("Pembeli membatalkan [Contoh Simulasi]".to_owned()),
        approver_staff_id: None,
        step_up_pin: Some(OWNER_PIN.to_owned()),
        refund: Some(RefundMethod::CashReturned),
    };
    let path = format!("/api/admin/orders/{}/void", t.order_id.as_str());
    refunds::void_order(
        &dev.app.state,
        &owner,
        &t.order_id,
        req,
        Dev::login_ctx(),
        &dev.idem(&path),
    )
    .await
    .map_err(fail)?;
    done(&p, json!({ "voided": t.queue_code }))
}

/// `POST /_dev/qris-fail?order=<order_id>`: the simulator denies the order's open QRIS charge
/// (`payments::demo_fail`), a gateway deny after the QR was shown on the cashier screen.
async fn dev_qris_fail(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let kasir = dev.who(Role::Cashier).await?;
    let id = pos_core::OrderId(
        p.order
            .clone()
            .ok_or_else(|| fail(AppError::coded(ErrorCode::ValidationFailed)))?,
    );
    let view = cashier::staff_order(&dev.app.state, &kasir, &id)
        .await
        .map_err(fail)?;
    payments::demo_fail(&dev.app.state, &view.public_token)
        .await
        .map_err(fail)?;
    done(&p, json!({ "failed": id.as_str() }))
}

/// `POST /_dev/switch?code=<bill code>&to=qris|cash`: the customer changes the payment method of
/// a pending order through the real customer service (`ordering::change_payment`). Cash to QRIS
/// takes the bill off the cashier list (`cash_bill.closed` reason `switched`); QRIS to cash adds
/// one (`cash_bill.created`). Both follow a `payment.changed` of the same domain event.
async fn dev_switch(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let kasir = dev.who(Role::Cashier).await?;
    let method = match p.to.as_deref() {
        Some("cash") => PaymentMethod::Cash,
        _ => PaymentMethod::Qris,
    };
    let id = match p.order.clone() {
        Some(order) => pos_core::OrderId(order),
        None => {
            cashier::bill_lookup(&dev.app.state, &kasir, p.code()?)
                .await
                .map_err(fail)?
                .order_id
        }
    };
    let view = cashier::staff_order(&dev.app.state, &kasir, &id)
        .await
        .map_err(fail)?;
    let path = format!("/api/orders/{}/payment-method", view.public_token);
    ordering::change_payment(&dev.app.state, &view.public_token, method, &dev.idem(&path))
        .await
        .map_err(fail)?;
    done(
        &p,
        json!({ "order_id": id.as_str(), "bill_code": view.bill_code, "to": method }),
    )
}

async fn dev_alert(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let code = dev.double_payment().await?;
    done(&p, json!({ "double_payment": code }))
}

async fn dev_soldout(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let dapur = dev.who(Role::Kitchen).await?;
    let name = p.item.clone().unwrap_or_else(|| "Air Mineral".to_owned());
    let id = dev.app.item_id(&name).await;
    let item =
        kitchen::set_item_availability(&dev.app.state, &dapur, &id, p.available.unwrap_or(false))
            .await
            .map_err(fail)?;
    done(
        &p,
        json!({ "item": item.name, "available": item.available }),
    )
}

/// `GET /_dev/table-url?table=n`: the URL a table QR encodes (to scan it at the cashier by
/// mistake, 10.2 S2 wrong-QR outcomes).
async fn dev_table_url(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let token = dev.app.table_token(p.table.unwrap_or(5).clamp(1, 10)).await;
    let base = dev.app.state.config.public_base_url.as_str();
    Ok(axum::Json(json!({ "url": format!("{base}/q/{token}") })).into_response())
}

async fn dev_advance(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let ms = p.ms.unwrap_or(0) + p.minutes.unwrap_or(0) * 60_000;
    dev.advance(ms.max(0)).await;
    done(&p, json!({ "now_ms": dev.app.state.now_ms() }))
}

async fn dev_jobs(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    dev.app.run_jobs().await;
    done(&p, json!({ "ran": true }))
}

async fn dev_index() -> Html<String> {
    let links = [
        ("Masuk Staf", "/staff/login"),
        ("Kasir sebagai KASIR", "/_dev/login/cashier"),
        (
            "Pesanan Bungkus",
            "/_dev/login/cashier?next=/staff/kasir/bungkus",
        ),
        ("Antrean Dapur sebagai DAPUR", "/_dev/login/kitchen"),
        ("Kasir sebagai PEMILIK", "/_dev/login/owner"),
    ];
    let actions = [
        (
            "Tagihan tunai Meja 3",
            "/_dev/bill?table=3&nickname=Budi&items=3&back=1",
        ),
        ("Tagihan tunai bungkus", "/_dev/bill?mode=takeaway&back=1"),
        ("Pesanan lunas untuk dapur", "/_dev/order?count=3&back=1"),
        ("Uang ganda perlu dikembalikan", "/_dev/alert?back=1"),
        (
            "Air Mineral Habis",
            "/_dev/soldout?item=Air%20Mineral&available=false&back=1",
        ),
        (
            "Air Mineral Ada",
            "/_dev/soldout?item=Air%20Mineral&available=true&back=1",
        ),
        ("Majukan jam 5 detik", "/_dev/advance?ms=5000&back=1"),
        ("Majukan jam 16 menit", "/_dev/advance?minutes=16&back=1"),
        ("Jalankan pekerjaan latar", "/_dev/jobs?back=1"),
    ];
    let page = html! {
        (maud::DOCTYPE)
        html lang="id" {
            head { meta charset="utf-8"; title { "Kontrol Uji Halaman Staf" } }
            body {
                h1 { "Kontrol uji halaman staf [Contoh Simulasi]" }
                ul {
                    @for (label, href) in links {
                        li { a href=(href) { (label) } }
                    }
                }
                @for (label, action) in actions {
                    form method="post" action=(action) { button type="submit" { (label) } }
                }
            }
        }
    };
    Html(page.into_string())
}

fn dev_routes(dev: Arc<Dev>) -> Router {
    Router::new()
        .route("/_dev", get(dev_index))
        .route("/_dev/login/{role}", get(dev_login))
        .route("/_dev/bill", post(dev_bill))
        .route("/_dev/order", post(dev_order))
        .route("/_dev/step", post(dev_step))
        .route("/_dev/void", post(dev_void))
        .route("/_dev/alert", post(dev_alert))
        .route("/_dev/qris-fail", post(dev_qris_fail))
        .route("/_dev/switch", post(dev_switch))
        .route("/_dev/soldout", post(dev_soldout))
        .route("/_dev/table-url", get(dev_table_url))
        .route("/_dev/advance", post(dev_advance))
        .route("/_dev/jobs", post(dev_jobs))
        .with_state(dev)
}

// ---- 8.G headers -------------------------------------------------------------------------------

/// The pos-server response layer (8.G, 2.10 step 11): nosniff and same-origin referrers
/// everywhere, the CSP, frame and opener policies on HTML, the default `Permissions-Policy` when
/// a page names none (the Kasir page names its own camera policy), CORP on JSON and streams.
async fn headers_8g(req: Request, next: Next) -> Response {
    let api = req.uri().path().starts_with("/api/");
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    let set = |h: &mut axum::http::HeaderMap, name: &'static str, value: &'static str| {
        h.insert(
            HeaderName::from_static(name),
            HeaderValue::from_static(value),
        );
    };
    set(h, "x-content-type-options", "nosniff");
    set(h, "referrer-policy", "same-origin");
    let is_html = h
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/html"));
    if is_html {
        set(h, "content-security-policy", CSP);
        set(h, "x-frame-options", "DENY");
        set(h, "cross-origin-opener-policy", "same-origin");
    }
    if !h.contains_key("permissions-policy") {
        set(h, "permissions-policy", DEFAULT_PERMISSIONS);
    }
    if api {
        set(h, "cross-origin-resource-policy", "same-origin");
    }
    res
}

// ---- background work ---------------------------------------------------------------------------

#[expect(
    clippy::print_stderr,
    reason = "dev server: job failures go to the terminal"
)]
fn report<T>(job: &str, r: Result<T, AppError>) {
    if let Err(e) = r {
        eprintln!("job {job} failed: {e}");
    }
}

/// The 2.11 jobs at their intervals: announce_held 1 s, payments 10 s, sweeper 15 s,
/// day_rollover 30 s.
fn spawn_jobs(dev: &Arc<Dev>) {
    let s = dev.app.state.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        let mut n: u64 = 0;
        loop {
            tick.tick().await;
            n += 1;
            report("announce_held", pos_core::jobs::announce_held(&s).await);
            if n.is_multiple_of(10) {
                report(
                    "process_payment_events",
                    pos_core::jobs::process_payment_events(&s).await,
                );
            }
            if n.is_multiple_of(15) {
                report("sweep_expired", pos_core::jobs::sweep_expired(&s).await);
            }
            if n.is_multiple_of(30) {
                report("day_rollover", pos_core::jobs::day_rollover(&s).await);
            }
        }
    });
}

/// The fixed test clock follows the wall clock (plus the `/_dev/advance` offset), so timers,
/// deadlines and the idle lock behave as in production while time can still jump forward.
fn follow_wall_clock(dev: &Arc<Dev>) {
    let clock = dev.app.clock.clone();
    let offset = Arc::clone(&dev.offset_ms);
    let start_wall = wall_now_ms();
    let start = Instant::now();
    clock.set(start_wall);
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_millis(250));
        loop {
            tick.tick().await;
            let elapsed = i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX);
            clock.set(start_wall + elapsed + offset.load(Ordering::Relaxed));
        }
    });
}

/// The demo world (D-56 outlet, simulator, every demo account), optionally with outlet B.
async fn world(base: &str, two_outlets: bool) -> Result<TestApp, Fail> {
    let mut env = vec![("POS_DEMO", "1"), ("POS_PUBLIC_BASE_URL", base)];
    if two_outlets {
        env.push(("POS_TEST_FIXTURES", "true"));
    }
    let app = TestApp::with_env(&env).await;
    let outcome = pos_core::seed::seed_demo(&app.state, None)
        .await
        .map_err(fail)?;
    if !matches!(outcome, pos_core::seed::SeedOutcome::Demo { .. }) {
        return Err(fail(AppError::internal("the demo seed did not run")));
    }
    app.add_staff("Manajer Uji", "MANAJER", Role::Manager, MANAGER_PIN)
        .await;
    if two_outlets {
        pos_core::seed::seed_test_fixture(&app.state)
            .await
            .map_err(fail)?;
    }
    Ok(app)
}

/// A first scene: three pending bills and tickets in every column.
async fn scene(dev: &Dev) -> Result<Vec<String>, Fail> {
    let mut bills = Vec::new();
    bills.push(dev.bill(Some(5), Some("Budi".to_owned()), 3).await?);
    bills.push(dev.bill(Some(7), None, 1).await?);
    bills.push(dev.bill(None, Some("Sari".to_owned()), 2).await?);
    let mut paid = Vec::new();
    for n in 0..6_u32 {
        let mode = if n.is_multiple_of(3) {
            ServiceMode::Takeaway
        } else {
            ServiceMode::DineIn
        };
        let note = (n == 1).then(|| "Tidak pakai es".to_owned());
        paid.push(dev.paid(mode, None, note, 1 + n % 3).await?);
    }
    if let [_, _, _, p3, p4, p5] = paid.as_slice() {
        dev.step(p3, OrderStatus::Preparing).await?;
        dev.step(p4, OrderStatus::Preparing).await?;
        dev.step(p5, OrderStatus::Preparing).await?;
        dev.step(p5, OrderStatus::Ready).await?;
    }
    dev.advance(6_000).await;
    Ok(bills)
}

#[expect(clippy::print_stdout, reason = "dev server: prints its URLs")]
fn print_urls(port: u16, bills: &[String]) {
    let base = format!("http://127.0.0.1:{port}");
    println!("Halaman staf (dev, demo outlet \"Kantin Demo\") listening on {base}");
    println!(
        "  login:            {base}/staff/login   (KASIR 222222, DAPUR 333333, PEMILIK 111111)"
    );
    println!("  kasir (session):  {base}/_dev/login/cashier");
    println!("  bungkus:          {base}/_dev/login/cashier?next=/staff/kasir/bungkus");
    println!("  antrean:          {base}/_dev/login/kitchen");
    println!("  as owner:         {base}/_dev/login/owner");
    println!("  pending bills:    {}", bills.join(", "));
    println!("  dev controls:     {base}/_dev");
    println!("  POST {base}/_dev/bill?table=3&nickname=Budi&items=3&count=n | mode=takeaway");
    println!("  POST {base}/_dev/order?count=n&mode=dine_in|takeaway&note=&nickname=&items=");
    println!("  POST {base}/_dev/step?code=A-001&to=preparing|ready|completed|queued");
    println!("  POST {base}/_dev/void?code=A-001   POST {base}/_dev/alert   POST {base}/_dev/jobs");
    println!("  POST {base}/_dev/soldout?item=Air%20Mineral&available=false");
    println!("  POST {base}/_dev/advance?ms=5000|minutes=16");
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(7102);
    let two_outlets = std::env::var("DEV_OUTLETS").is_ok_and(|v| v.trim() == "2");
    let base = format!("http://127.0.0.1:{port}");
    let app = match world(&base, two_outlets).await {
        Ok(app) => app,
        Err(_) => return Err("demo world failed to start".into()),
    };
    let dev = Arc::new(Dev {
        app,
        offset_ms: Arc::new(AtomicI64::new(0)),
        keys: AtomicU64::new(1),
        orders: AtomicU64::new(0),
    });
    follow_wall_clock(&dev);
    let bills = match scene(&dev).await {
        Ok(b) => b,
        Err(f) => {
            let status = f.into_response().status();
            return Err(format!("demo scene failed: {status}").into());
        }
    };
    spawn_jobs(&dev);
    let app = pos_web_staff::router()
        .merge(pos_ui::assets::routes())
        .with_state(dev.app.state.clone())
        .merge(dev_routes(Arc::clone(&dev)))
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(middleware::from_fn(headers_8g));
    let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).await?;
    print_urls(port, &bills);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}
