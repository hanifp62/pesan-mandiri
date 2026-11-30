//! Visual-QA dev server of the customer PWA (WP-CUSTOMER). Not part of the product.
//!
//! ```text
//! cargo build -p pos-web-customer --example dev-customer --locked
//! PORT=7101 target/<dir>/debug/examples/dev-customer
//! ```
//!
//! Builds an `AppState` with the demo seed through `pos_core::testing::TestApp` (demo mode, the
//! simulator gateway, a temporary database), merges `pos_web_customer::router()` with
//! `pos_ui::assets::routes()`, `/sw.js` and `/manifest.webmanifest`, sets the BUILD_SPEC 8.G
//! headers and CSP that pos-server sets in production, runs the 2.11 jobs on their intervals,
//! lets the fixed test clock follow the wall clock from 2026-11-27 10:00 WIB, and listens on
//! 127.0.0.1:$PORT (default 7101). At start it creates one demo order in every order-document
//! state and prints their URLs (`GET /_dev/fixtures` lists them as JSON). The `/_dev/*` routes
//! move orders through the real pos-core services: order, pay (QRIS through the simulator, cash
//! at the cashier), fail, kitchen steps, void, pause, sold out, a table QR regeneration and the
//! clock.

#![forbid(unsafe_code)]

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{FromRequestParts, Query, Request, State};
use axum::http::{HeaderName, HeaderValue, Method, header};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use maud::html;
use pos_core::api::{
    ConfirmCashRequest, CreateOrderRequest, KitchenTicket, LineInput, LoginContext,
    OrderContextInput, PauseRequest, QuoteRequest, TransitionRequest, VoidRequest,
};
use pos_core::auth::StaffSession;
use pos_core::http::{Idempotency, Idempotent, request_hash};
use pos_core::services::ordering::CustomerCtx;
use pos_core::services::{
    admin_tables, cashier, kitchen, ordering, payments, quote, refunds, settings,
};
use pos_core::testing::{OWNER_PIN, TestApp};
use pos_core::{AppError, OrderStatus, PaymentMethod, RefundMethod, Role, ServiceMode};
use serde::Deserialize;
use serde_json::{Value, json};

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

/// The demo world, the clock offset of `/_dev/advance` and the fixture URLs.
struct Dev {
    app: TestApp,
    offset_ms: Arc<AtomicI64>,
    keys: AtomicU64,
    orders: AtomicU64,
    fixtures: std::sync::Mutex<Vec<(String, String)>>,
}

fn fail(e: AppError) -> Fail {
    Fail(Box::new(e.into_response()))
}

impl Dev {
    fn idem(&self, path: &str) -> Idempotency {
        let n = self.keys.fetch_add(1, Ordering::Relaxed);
        Idempotency {
            key: format!("customer-dev-{n:012}"),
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
            .map_err(|r| Fail(Box::new(r)))
    }

    fn login_ctx() -> LoginContext {
        LoginContext {
            client_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
            known_device: None,
            user_agent_class: "desktop",
        }
    }

    /// Places one unpaid order (two "Es Teh Manis" Dingin and one "Air Mineral"; table 5 for
    /// dine-in, the counter for takeaway) through the ordering service; returns its token.
    async fn place(
        &self,
        mode: ServiceMode,
        method: PaymentMethod,
        nickname: Option<&str>,
        note: Option<&str>,
    ) -> Result<String, Fail> {
        let s = &self.app.state;
        let n = self.orders.fetch_add(1, Ordering::Relaxed);
        let context = match mode {
            ServiceMode::DineIn => OrderContextInput::Table {
                table_token: self.app.table_token(5).await,
            },
            ServiceMode::Takeaway => OrderContextInput::Counter {
                outlet_slug: self.app.outlet_slug().to_owned(),
            },
        };
        let lines = vec![
            LineInput {
                key: None,
                item_id: self.app.item_id("Es Teh Manis").await,
                qty: 2,
                option_ids: vec![self.app.option_id("Penyajian", "Dingin").await],
                note: note.map(str::to_owned),
                seen_unit_price: None,
            },
            LineInput {
                key: None,
                item_id: self.app.item_id("Air Mineral").await,
                qty: 1,
                option_ids: vec![],
                note: None,
                seen_unit_price: None,
            },
        ];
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
            nickname: nickname.map(str::to_owned),
            payment_method: method,
            lines,
            menu_version: None,
            expected_total: q.totals.total,
        };
        let ctx = CustomerCtx {
            client_ip: IpAddr::V4(Ipv4Addr::new(
                10,
                30,
                u8::try_from((n / 250) % 250).unwrap_or(0),
                u8::try_from(n % 250).unwrap_or(0) + 1,
            )),
            device_hash: None,
        };
        match ordering::place_order(s, req, ctx, &self.idem("/api/orders"))
            .await
            .map_err(fail)?
        {
            Idempotent::Fresh { body, .. } => Ok(body.public_token),
            Idempotent::Replayed { body, .. } => {
                Ok(body["public_token"].as_str().unwrap_or_default().to_owned())
            }
        }
    }

    /// Pays an order (QRIS through the simulator, cash at the cashier); returns its queue code.
    async fn pay(&self, token: &str) -> Result<String, Fail> {
        let s = &self.app.state;
        let snapshot = ordering::order_snapshot(s, token).await.map_err(fail)?;
        if snapshot.payment_method == PaymentMethod::Qris {
            return payments::demo_settle(s, token)
                .await
                .map_err(fail)?
                .queue_code
                .ok_or_else(|| fail(AppError::internal("settled without a queue code")));
        }
        let code = snapshot
            .bill
            .map(|b| b.code)
            .ok_or_else(|| fail(AppError::internal("cash order without a bill")))?;
        let kasir = self.who(Role::Cashier).await?;
        let bill = cashier::bill_lookup(s, &kasir, &code).await.map_err(fail)?;
        let req = ConfirmCashRequest {
            amount_received: bill.total.div_euclid(10_000) * 10_000 + 10_000,
            expected_total: bill.total,
            ack_unavailable_items: false,
        };
        let path = format!("/api/staff/bills/{}/confirm-cash", bill.order_id.as_str());
        match cashier::confirm_cash(s, &kasir, &bill.order_id, req, &self.idem(&path))
            .await
            .map_err(fail)?
        {
            Idempotent::Fresh { body, .. } => Ok(body.queue_code),
            Idempotent::Replayed { body, .. } => {
                Ok(body["queue_code"].as_str().unwrap_or_default().to_owned())
            }
        }
    }

    async fn ticket(&self, who: &StaffSession, token: &str) -> Result<KitchenTicket, Fail> {
        let code = ordering::order_snapshot(&self.app.state, token)
            .await
            .map_err(fail)?
            .queue_code
            .unwrap_or_default();
        let b = kitchen::board(&self.app.state, who).await.map_err(fail)?;
        b.queued
            .into_iter()
            .chain(b.preparing)
            .chain(b.ready)
            .chain(b.recently_completed)
            .find(|t| t.queue_code == code)
            .ok_or_else(|| fail(AppError::internal("no kitchen ticket for this order")))
    }

    /// One kitchen step, made public by the 5 s hold and the `announce_held` job.
    async fn step(&self, token: &str, to: OrderStatus) -> Result<(), Fail> {
        let dapur = self.who(Role::Kitchen).await?;
        let t = self.ticket(&dapur, token).await?;
        let expected = match to {
            OrderStatus::Preparing => OrderStatus::Queued,
            OrderStatus::Ready => OrderStatus::Preparing,
            _ => OrderStatus::Ready,
        };
        kitchen::transition_order(
            &self.app.state,
            &dapur,
            &t.order_id,
            TransitionRequest { expected, to },
        )
        .await
        .map_err(fail)?;
        self.advance(5_001).await;
        Ok(())
    }

    async fn void(&self, token: &str) -> Result<(), Fail> {
        let owner = self.who(Role::Owner).await?;
        let dapur = self.who(Role::Kitchen).await?;
        let t = self.ticket(&dapur, token).await?;
        let req = VoidRequest {
            reason: Some("Salah input pesanan".to_owned()),
            approver_staff_id: None,
            step_up_pin: Some(OWNER_PIN.to_owned()),
            refund: Some(RefundMethod::CashReturned),
        };
        let path = format!("/api/admin/orders/{}/void", t.order_id.as_str());
        refunds::void_order(
            &self.app.state,
            &owner,
            &t.order_id,
            req,
            Self::login_ctx(),
            &self.idem(&path),
        )
        .await
        .map_err(fail)?;
        Ok(())
    }

    /// Moves the clock and runs the jobs once (held steps become public after 5 s).
    async fn advance(&self, ms: i64) {
        self.offset_ms.fetch_add(ms, Ordering::Relaxed);
        self.app.advance(ms);
        self.app.run_jobs().await;
    }

    fn record(&self, state: &str, url: String) {
        if let Ok(mut f) = self.fixtures.lock() {
            f.push((state.to_owned(), url));
        }
    }
}

/// One demo order in every order-document state (and a receipt of each kind).
async fn create_fixtures(dev: &Dev) -> Result<(), Fail> {
    let s = &dev.app.state;
    let page = |t: &str| format!("/pesanan/{t}");
    // The two expired states first: the clock then jumps 31 minutes ahead of the others.
    let qris_old = dev
        .place(ServiceMode::Takeaway, PaymentMethod::Qris, None, None)
        .await?;
    let cash_old = dev
        .place(ServiceMode::DineIn, PaymentMethod::Cash, None, None)
        .await?;
    let cash_replaced = dev
        .place(ServiceMode::DineIn, PaymentMethod::Cash, None, None)
        .await?;
    let code = ordering::order_snapshot(s, &cash_replaced)
        .await
        .map_err(fail)?
        .bill
        .map(|b| b.code)
        .unwrap_or_default();
    let kasir = dev.who(Role::Cashier).await?;
    let found = cashier::bill_lookup(s, &kasir, &code).await.map_err(fail)?;
    dev.advance(31 * 60_000).await;
    // "Buat Ulang Tagihan" at the cashier: the expired bill points to its replacement.
    let path = format!("/api/staff/bills/{}/recreate", found.order_id.as_str());
    cashier::recreate_bill(s, &kasir, &found.order_id, &dev.idem(&path))
        .await
        .map_err(fail)?;
    dev.record("final-qris-expired", page(&qris_old));
    dev.record("final-cash-expired", page(&cash_old));
    dev.record("final-replaced", page(&cash_replaced));

    let pending = dev
        .place(
            ServiceMode::Takeaway,
            PaymentMethod::Qris,
            None,
            Some("tanpa es batu"),
        )
        .await?;
    dev.record("qris-pending", page(&pending));
    let bill = dev
        .place(ServiceMode::DineIn, PaymentMethod::Cash, Some("Rani"), None)
        .await?;
    dev.record("cash-pending", page(&bill));
    let failed = dev
        .place(ServiceMode::Takeaway, PaymentMethod::Qris, None, None)
        .await?;
    payments::demo_fail(s, &failed).await.map_err(fail)?;
    // The simulator shows a QR at once, so a failure after it is C7 `final-payment-failed`;
    // `qris-error` (C-07, no QR yet) needs a gateway that fails the charge itself (the route
    // and unit tests cover it).
    dev.record("final-payment-failed", page(&failed));
    let steps = [
        OrderStatus::Preparing,
        OrderStatus::Ready,
        OrderStatus::Completed,
    ];
    let names = [
        "tracking-queued",
        "tracking-preparing",
        "tracking-ready",
        "tracking-completed",
    ];
    for (n, name) in names.into_iter().enumerate() {
        let t = dev
            .place(
                ServiceMode::DineIn,
                PaymentMethod::Qris,
                Some("Rani"),
                Some("pedas sedang"),
            )
            .await?;
        dev.pay(&t).await?;
        for step in steps.iter().take(n) {
            dev.step(&t, *step).await?;
        }
        dev.record(name, page(&t));
        if name == "tracking-completed" {
            dev.record("receipt", format!("/r/{t}"));
        }
    }
    let cancelled = dev
        .place(ServiceMode::Takeaway, PaymentMethod::Cash, None, None)
        .await?;
    ordering::cancel_by_customer(s, &cancelled, &dev.idem("/api/orders/cancel"))
        .await
        .map_err(fail)?;
    dev.record("final-cancelled", page(&cancelled));
    let voided = dev
        .place(ServiceMode::Takeaway, PaymentMethod::Cash, None, None)
        .await?;
    dev.pay(&voided).await?;
    dev.void(&voided).await?;
    dev.record("final-voided", page(&voided));
    dev.record("receipt-voided", format!("/r/{voided}"));
    let late = dev
        .place(ServiceMode::Takeaway, PaymentMethod::Qris, None, None)
        .await?;
    ordering::cancel_by_customer(s, &late, &dev.idem("/api/orders/cancel"))
        .await
        .map_err(fail)?;
    if payments::demo_settle(s, &late).await.is_ok() {
        dev.record("final-late-payment", page(&late));
    }
    Ok(())
}

// ---- /_dev routes --------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct Params {
    t: Option<String>,
    mode: Option<String>,
    pay: Option<String>,
    nick: Option<String>,
    note: Option<String>,
    to: Option<String>,
    minutes: Option<i64>,
    ms: Option<i64>,
    on: Option<u8>,
    item: Option<String>,
    table: Option<i64>,
    back: Option<u8>,
}

impl Params {
    fn token(&self) -> Result<&str, Fail> {
        self.t
            .as_deref()
            .ok_or_else(|| fail(AppError::internal("missing ?t=<public token>")))
    }
}

/// JSON for scripts, or back to the panel for its buttons (`back=1`).
fn done(p: &Params, body: Value) -> DevResult {
    if p.back == Some(1) {
        return Ok(Redirect::to("/_dev").into_response());
    }
    Ok(axum::Json(body).into_response())
}

async fn dev_order(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let mode = if p.mode.as_deref() == Some("dine_in") {
        ServiceMode::DineIn
    } else {
        ServiceMode::Takeaway
    };
    let method = if p.pay.as_deref() == Some("cash") {
        PaymentMethod::Cash
    } else {
        PaymentMethod::Qris
    };
    let t = dev
        .place(mode, method, p.nick.as_deref(), p.note.as_deref())
        .await?;
    done(&p, json!({ "token": t, "url": format!("/pesanan/{t}") }))
}

async fn dev_pay(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let code = dev.pay(p.token()?).await?;
    done(&p, json!({ "queue_code": code }))
}

async fn dev_fail(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    payments::demo_fail(&dev.app.state, p.token()?)
        .await
        .map_err(fail)?;
    done(&p, json!({ "failed": true }))
}

async fn dev_step(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let to = match p.to.as_deref() {
        Some("ready") => OrderStatus::Ready,
        Some("completed") => OrderStatus::Completed,
        _ => OrderStatus::Preparing,
    };
    dev.step(p.token()?, to).await?;
    done(&p, json!({ "status": to.as_str() }))
}

async fn dev_void(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    dev.void(p.token()?).await?;
    done(&p, json!({ "voided": true }))
}

async fn dev_advance(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let ms = p.ms.unwrap_or(0) + p.minutes.unwrap_or(0) * 60_000;
    dev.advance(ms.max(0)).await;
    done(&p, json!({ "now_ms": dev.app.state.now_ms() }))
}

async fn dev_pause(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let manager = dev.who(Role::Manager).await?;
    let req = PauseRequest {
        paused: p.on != Some(0),
        minutes: (p.on != Some(0)).then_some(30),
    };
    settings::set_ordering_pause(&dev.app.state, &manager, req)
        .await
        .map_err(fail)?;
    done(&p, json!({ "paused": p.on != Some(0) }))
}

async fn dev_sold(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let dapur = dev.who(Role::Kitchen).await?;
    let name = p.item.clone().unwrap_or_else(|| "Es Teh Manis".to_owned());
    let item = dev.app.item_id(&name).await;
    let available = p.on == Some(1);
    kitchen::set_item_availability(&dev.app.state, &dapur, &item, available)
        .await
        .map_err(fail)?;
    done(&p, json!({ "item": name, "available": available }))
}

/// Regenerates the QR of a demo table (`table`, default 5) as the admin "Buat Ulang QR" does: the
/// old card answers 410 and the older orders of that table lose their table link (06 SEC-04).
async fn dev_regen(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let manager = dev.who(Role::Manager).await?;
    let number = p.table.unwrap_or(5);
    let tables = admin_tables::list_tables(&dev.app.state, &manager)
        .await
        .map_err(fail)?;
    let Some(table) = tables.iter().find(|t| t.number == number) else {
        return Err(fail(AppError::internal("no table with that number")));
    };
    admin_tables::regenerate_table_token(&dev.app.state, &manager, &table.id)
        .await
        .map_err(fail)?;
    let fresh = dev.app.table_token(number).await;
    done(
        &p,
        json!({ "table": number, "table_menu": format!("/q/{fresh}") }),
    )
}

async fn dev_fixtures(State(dev): State<Arc<Dev>>) -> Response {
    let list: Vec<Value> = dev
        .fixtures
        .lock()
        .map(|f| {
            f.iter()
                .map(|(k, v)| json!({ "state": k, "url": v }))
                .collect()
        })
        .unwrap_or_default();
    let table = dev.app.table_token(5).await;
    // A second table of the outlet, for the "cart follows its outlet" check (02 4.5 rule 2).
    let other = dev.app.table_token(4).await;
    axum::Json(json!({
        "fixtures": list,
        "table_menu": format!("/q/{table}"),
        "table_menu_2": format!("/q/{other}"),
        "now_ms": dev.app.state.now_ms(),
    }))
    .into_response()
}

async fn dev_index(State(dev): State<Arc<Dev>>) -> Html<String> {
    let table = dev.app.table_token(5).await;
    let fixtures = dev.fixtures.lock().map(|f| f.clone()).unwrap_or_default();
    let actions = [
        ("Pesanan QRIS baru (bungkus)", "/_dev/order?pay=qris&back=1"),
        (
            "Pesanan tunai baru (meja 5)",
            "/_dev/order?pay=cash&mode=dine_in&back=1",
        ),
        ("Jeda pesanan 30 menit", "/_dev/pause?on=1&back=1"),
        ("Buka lagi pesanan", "/_dev/pause?on=0&back=1"),
        ("Es Teh Manis habis", "/_dev/sold?on=0&back=1"),
        ("Es Teh Manis ada lagi", "/_dev/sold?on=1&back=1"),
        ("Buat ulang QR meja 5", "/_dev/regen?table=5&back=1"),
        ("Majukan jam 5 menit", "/_dev/advance?minutes=5&back=1"),
    ];
    let page = html! {
        (maud::DOCTYPE)
        html lang="id" {
            head { meta charset="utf-8"; title { "Kontrol Uji Pelanggan" } }
            body {
                h1 { "Kontrol uji halaman pelanggan [Contoh Simulasi]" }
                ul {
                    li { a href="/" { "Beranda" } }
                    li { a href=(format!("/q/{table}")) { "Menu Meja 5" } }
                    li { a href="/o/demo" { "Menu bungkus" } }
                    li { a href="/riwayat" { "Riwayat" } }
                    li { a href="/privasi?outlet=demo" { "Privasi" } }
                    li { a href="/offline" { "Offline" } }
                    @for (state, url) in &fixtures { li { a href=(url) { (state) } } }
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
        .route("/_dev/fixtures", get(dev_fixtures))
        .route("/_dev/order", post(dev_order))
        .route("/_dev/pay", post(dev_pay))
        .route("/_dev/fail", post(dev_fail))
        .route("/_dev/step", post(dev_step))
        .route("/_dev/void", post(dev_void))
        .route("/_dev/advance", post(dev_advance))
        .route("/_dev/pause", post(dev_pause))
        .route("/_dev/sold", post(dev_sold))
        .route("/_dev/regen", post(dev_regen))
        .with_state(dev)
}

// ---- PWA files (pos-server serves them in production, 9.5) --------------------------------------

fn pwa_routes(version: String) -> Router {
    let mut precache = pos_ui::assets::precache_urls(&version);
    precache.extend(pos_web_customer::precache_urls(&version));
    let sw = pos_ui::pwa::service_worker_js(&version, &precache);
    let manifest = pos_ui::pwa::manifest_json(&version);
    Router::new()
        .route(
            "/sw.js",
            get(move || {
                let sw = sw.clone();
                async move {
                    (
                        [
                            (header::CONTENT_TYPE, "text/javascript"),
                            (header::CACHE_CONTROL, "no-cache"),
                        ],
                        sw,
                    )
                        .into_response()
                }
            }),
        )
        .route(
            "/manifest.webmanifest",
            get(move || {
                let manifest = manifest.clone();
                async move {
                    (
                        [(header::CONTENT_TYPE, "application/manifest+json")],
                        manifest,
                    )
                        .into_response()
                }
            }),
        )
}

// ---- 8.G headers --------------------------------------------------------------------------------

/// The pos-server response layer for this surface (8.G, 2.10 step 11): nosniff and same-origin
/// referrers everywhere, the CSP, frame and opener policies on HTML, the default
/// `Permissions-Policy` when a page names none, CORP on JSON and streams.
async fn headers_8g(req: Request, next: Next) -> Response {
    let api = req.uri().path().starts_with("/api/");
    let dev_panel = req.uri().path().starts_with("/_dev");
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
    if is_html && !dev_panel {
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

// ---- background work ------------------------------------------------------------------------------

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

/// From here on the fixed test clock follows the wall clock (plus `/_dev/advance`), so
/// countdowns, pings and deadlines behave as in production while time can still jump forward.
fn follow_wall_clock(dev: &Arc<Dev>) {
    let clock = dev.app.clock.clone();
    let offset = Arc::clone(&dev.offset_ms);
    let start_clock = clock.now_ms() - offset.load(Ordering::Relaxed);
    let start = Instant::now();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_millis(250));
        loop {
            tick.tick().await;
            let elapsed = i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX);
            clock.set(start_clock + elapsed + offset.load(Ordering::Relaxed));
        }
    });
}

#[expect(clippy::print_stdout, reason = "dev server: prints its URLs")]
fn print_urls(port: u16, table: &str, fixtures: &[(String, String)]) {
    let base = format!("http://127.0.0.1:{port}");
    println!("Pelanggan (dev, demo outlet \"Kantin Demo\") listening on {base}");
    println!("  landing:        {base}/");
    println!("  table menu:     {base}/q/{table}");
    println!("  counter menu:   {base}/o/demo");
    println!("  history:        {base}/riwayat");
    println!("  privacy:        {base}/privasi?outlet=demo");
    println!("  offline:        {base}/offline");
    for (state, url) in fixtures {
        println!("  {state:<20}{base}{url}");
    }
    println!("  dev panel:      {base}/_dev   (JSON: {base}/_dev/fixtures)");
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(7101);
    let dev = Arc::new(Dev {
        app: TestApp::new().await,
        offset_ms: Arc::new(AtomicI64::new(0)),
        keys: AtomicU64::new(1),
        orders: AtomicU64::new(0),
        fixtures: std::sync::Mutex::new(Vec::new()),
    });
    let version = dev.app.state.asset_version().to_owned();
    pos_ui::assets::set_asset_version(&version);
    if let Err(res) = create_fixtures(&dev).await {
        let body = axum::body::to_bytes(res.into_response().into_body(), 1 << 16)
            .await
            .unwrap_or_default();
        return Err(format!("fixture setup failed: {}", String::from_utf8_lossy(&body)).into());
    }
    follow_wall_clock(&dev);
    spawn_jobs(&dev);
    let app = pos_web_customer::router()
        .merge(pos_ui::assets::routes())
        .with_state(dev.app.state.clone())
        .merge(pwa_routes(version))
        .merge(dev_routes(Arc::clone(&dev)))
        .layer(middleware::from_fn(headers_8g));
    let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).await?;
    let table = dev.app.table_token(5).await;
    let fixtures = dev.fixtures.lock().map(|f| f.clone()).unwrap_or_default();
    print_urls(port, &table, &fixtures);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}
