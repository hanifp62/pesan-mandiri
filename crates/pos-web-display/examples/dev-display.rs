//! Visual-QA dev server of the queue TV (WP-DISPLAY). Not part of the product.
//!
//! ```text
//! cargo build -p pos-web-display --example dev-display --locked
//! PORT=7104 target/<dir>/debug/examples/dev-display
//! ```
//!
//! Builds an `AppState` with the demo seed through `pos_core::testing::TestApp` (demo mode,
//! simulator gateway, a temporary database), merges `pos_web_display::router()` with
//! `pos_ui::assets::routes()`, sets the BUILD_SPEC 8.G headers and CSP that pos-server sets in
//! production, runs the 2.11 jobs on their intervals, lets the fixed test clock follow the wall
//! clock, and listens on 127.0.0.1:$PORT (default 7104). The `/_dev/*` routes move demo orders
//! through the real pos-core services so every TV state can be reached and screenshotted:
//! order and pay (QRIS through the simulator or cash at the cashier), kitchen steps, undo,
//! recall, return, void, settings, the remote sound test and the clock.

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
    ConfirmCashRequest, CounterOrderRequest, CounterPayment, CreateOrderRequest, KitchenTicket,
    LineInput, LoginContext, OrderContextInput, OutletSettingsPatch, QuoteRequest,
    TransitionRequest, UndoRequest, VoidRequest,
};
use pos_core::auth::StaffSession;
use pos_core::http::{Idempotency, Idempotent, request_hash};
use pos_core::services::ordering::CustomerCtx;
use pos_core::services::{cashier, counter, kitchen, ordering, payments, quote, refunds, settings};
use pos_core::testing::{OWNER_PIN, TestApp};
use pos_core::{
    AppError, OrderStatus, PaymentMethod, ReduceMotion, RefundMethod, Role, ServiceMode, TvTheme,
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

/// The demo world plus the clock offset of `/_dev/advance`.
struct Dev {
    app: TestApp,
    offset_ms: Arc<AtomicI64>,
    keys: AtomicU64,
    orders: AtomicU64,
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

    /// Creates and pays one order; returns its queue code.
    async fn order(
        &self,
        mode: ServiceMode,
        method: PaymentMethod,
        nickname: Option<String>,
        note: Option<String>,
    ) -> Result<String, Fail> {
        let s = &self.app.state;
        let n = self.orders.fetch_add(1, Ordering::Relaxed);
        let item = self.app.item_id("Air Mineral").await;
        let context = match mode {
            ServiceMode::DineIn => OrderContextInput::Table {
                table_token: self
                    .app
                    .table_token(i64::try_from(n % 10).unwrap_or(0) + 1)
                    .await,
            },
            ServiceMode::Takeaway => OrderContextInput::Counter {
                outlet_slug: self.app.outlet_slug().to_owned(),
            },
        };
        let line = LineInput {
            key: None,
            item_id: item,
            qty: 1,
            option_ids: vec![],
            note,
            seen_unit_price: None,
        };
        let q = quote::quote(
            s,
            &QuoteRequest {
                context: context.clone(),
                service_mode: mode,
                lines: vec![line.clone()],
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
            lines: vec![line],
            menu_version: None,
            expected_total: q.totals.total,
        };
        let ip = IpAddr::V4(Ipv4Addr::new(
            10,
            20,
            u8::try_from((n / 250) % 250).unwrap_or(0),
            u8::try_from(n % 250).unwrap_or(0) + 1,
        ));
        let ctx = CustomerCtx {
            client_ip: ip,
            device_hash: None,
        };
        let token = match ordering::place_order(s, req, ctx, &self.idem("/api/orders"))
            .await
            .map_err(fail)?
        {
            Idempotent::Fresh { body, .. } => body.public_token,
            Idempotent::Replayed { body, .. } => {
                body["public_token"].as_str().unwrap_or_default().to_owned()
            }
        };
        match method {
            PaymentMethod::Qris => payments::demo_settle(s, &token)
                .await
                .map_err(fail)?
                .queue_code
                .ok_or_else(|| fail(AppError::internal("settled without a queue code"))),
            PaymentMethod::Cash => {
                let snapshot = ordering::order_snapshot(s, &token).await.map_err(fail)?;
                let code = snapshot
                    .bill
                    .map(|b| b.code)
                    .ok_or_else(|| fail(AppError::internal("cash order without a bill")))?;
                let kasir = self.who(Role::Cashier).await?;
                let bill = cashier::bill_lookup(s, &kasir, &code).await.map_err(fail)?;
                let req = ConfirmCashRequest {
                    amount_received: bill.total,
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
        }
    }

    /// A counter takeaway order paid in cash in one request (S3): `Q-` codes, fast.
    async fn counter_order(&self) -> Result<String, Fail> {
        let s = &self.app.state;
        let kasir = self.who(Role::Cashier).await?;
        let line = LineInput {
            key: None,
            item_id: self.app.item_id("Air Mineral").await,
            qty: 1,
            option_ids: vec![],
            note: None,
            seen_unit_price: None,
        };
        let req = CounterOrderRequest {
            lines: vec![line],
            nickname: None,
            expected_total: 4_000,
            payment: CounterPayment::Cash {
                amount_received: 4_000,
            },
        };
        match counter::create_counter_order(s, &kasir, req, &self.idem("/api/staff/orders"))
            .await
            .map_err(fail)?
        {
            Idempotent::Fresh { body, .. } => Ok(body.order.queue_code.unwrap_or_default()),
            Idempotent::Replayed { body, .. } => Ok(body["order"]["queue_code"]
                .as_str()
                .unwrap_or_default()
                .to_owned()),
        }
    }

    async fn ticket(&self, who: &StaffSession, code: &str) -> Result<KitchenTicket, Fail> {
        let b = kitchen::board(&self.app.state, who).await.map_err(fail)?;
        b.queued
            .into_iter()
            .chain(b.preparing)
            .chain(b.ready)
            .chain(b.recently_completed)
            .find(|t| t.queue_code == code)
            .ok_or_else(|| fail(AppError::coded(pos_core::ErrorCode::OrderNotFound)))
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

    async fn patch(&self, patch: OutletSettingsPatch) -> Result<(), Fail> {
        let owner = self.who(Role::Owner).await?;
        let current = settings::outlet_settings(&self.app.state, &owner)
            .await
            .map_err(fail)?;
        let patch = OutletSettingsPatch {
            expected_updated_at: current.updated_at,
            ..patch
        };
        settings::patch_outlet_settings(&self.app.state, &owner, patch, Self::login_ctx())
            .await
            .map(|_| ())
            .map_err(fail)
    }
}

// ---- /_dev routes ------------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
struct Params {
    mode: Option<String>,
    pay: Option<String>,
    count: Option<u32>,
    nickname: Option<String>,
    note: Option<String>,
    code: Option<String>,
    to: Option<String>,
    minutes: Option<i64>,
    ms: Option<i64>,
    theme: Option<String>,
    margin: Option<i64>,
    motion: Option<String>,
    ttl: Option<i64>,
    voice: Option<bool>,
    chime: Option<bool>,
    adaptive: Option<bool>,
    name: Option<String>,
    preparing: Option<u32>,
    ready: Option<u32>,
    back: Option<u8>,
}

impl Params {
    fn code(&self) -> Result<&str, Fail> {
        self.code
            .as_deref()
            .ok_or_else(|| fail(AppError::coded(pos_core::ErrorCode::ValidationFailed)))
    }
}

fn done(p: &Params, body: serde_json::Value) -> DevResult {
    if p.back.is_some() {
        Ok(Redirect::to("/_dev").into_response())
    } else {
        Ok(axum::Json(body).into_response())
    }
}

fn mode_of(p: &Params, n: u32) -> ServiceMode {
    match p.mode.as_deref() {
        Some("takeaway") => ServiceMode::Takeaway,
        Some("dine_in") => ServiceMode::DineIn,
        _ if n.is_multiple_of(3) => ServiceMode::Takeaway,
        _ => ServiceMode::DineIn,
    }
}

fn pay_of(p: &Params, n: u32) -> PaymentMethod {
    match p.pay.as_deref() {
        Some("cash") => PaymentMethod::Cash,
        Some("qris") => PaymentMethod::Qris,
        _ if n.is_multiple_of(2) => PaymentMethod::Cash,
        _ => PaymentMethod::Qris,
    }
}

async fn dev_order(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let mut codes = Vec::new();
    for n in 0..p.count.unwrap_or(1).clamp(1, 60) {
        codes.push(
            dev.order(
                mode_of(&p, n),
                pay_of(&p, n),
                p.nickname.clone(),
                p.note.clone(),
            )
            .await?,
        );
    }
    done(&p, json!({ "codes": codes }))
}

async fn dev_counter(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let mut last = String::new();
    for _ in 0..p.count.unwrap_or(1).clamp(1, 1_200) {
        last = dev.counter_order().await?;
    }
    done(&p, json!({ "last": last }))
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

async fn dev_undo(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let dapur = dev.who(Role::Kitchen).await?;
    let t = dev.ticket(&dapur, p.code()?).await?;
    let id = t
        .last_transition
        .map(|tr| tr.transition_id)
        .ok_or_else(|| fail(AppError::coded(pos_core::ErrorCode::TransitionNotAllowed)))?;
    let r = kitchen::undo_transition(
        &dev.app.state,
        &dapur,
        &t.order_id,
        UndoRequest { transition_id: id },
    )
    .await
    .map_err(fail)?;
    done(
        &p,
        json!({ "code": r.ticket.queue_code, "status": r.ticket.status }),
    )
}

async fn dev_recall(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let dapur = dev.who(Role::Kitchen).await?;
    let t = dev.ticket(&dapur, p.code()?).await?;
    kitchen::announce(&dev.app.state, &dapur, &t.order_id)
        .await
        .map_err(fail)?;
    done(&p, json!({ "code": t.queue_code }))
}

async fn dev_void(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let owner = dev.who(Role::Owner).await?;
    let dapur = dev.who(Role::Kitchen).await?;
    let t = dev.ticket(&dapur, p.code()?).await?;
    let req = VoidRequest {
        reason: Some("Uji layar antrean".to_owned()),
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

async fn dev_advance(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let ms = p.ms.unwrap_or(0) + p.minutes.unwrap_or(0) * 60_000;
    dev.advance(ms.max(0)).await;
    done(&p, json!({ "now_ms": dev.app.state.now_ms() }))
}

async fn dev_jobs(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    dev.app.run_jobs().await;
    done(&p, json!({ "ran": true }))
}

async fn dev_test_voice(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let manager = dev.who(Role::Manager).await?;
    let r = settings::tv_test_voice(&dev.app.state, &manager)
        .await
        .map_err(fail)?;
    done(&p, json!({ "delivered_to": r.delivered_to }))
}

async fn dev_settings(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let patch = OutletSettingsPatch {
        display_name: p.name.clone(),
        tv_theme: p.theme.as_deref().map(|t| {
            if t == "light" {
                TvTheme::Light
            } else {
                TvTheme::Dark
            }
        }),
        tv_safe_margin_permille: p.margin,
        tv_reduce_motion: p.motion.as_deref().map(|m| match m {
            "on" => ReduceMotion::On,
            "off" => ReduceMotion::Off,
            _ => ReduceMotion::Auto,
        }),
        tv_ready_ttl_minutes: p.ttl,
        tv_voice_enabled: p.voice,
        tv_new_order_chime: p.chime,
        tv_adaptive_volume: p.adaptive,
        ..OutletSettingsPatch::default()
    };
    dev.patch(patch).await?;
    done(&p, json!({ "saved": true }))
}

/// A busy screen: `preparing` paid orders in the kitchen and `ready` called numbers (the last
/// one live), mixed `A-` (dine-in) and `Q-` (takeaway) codes, cash and QRIS.
async fn dev_scene(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let ready_n = p.ready.unwrap_or(10).min(30);
    let prep_n = p.preparing.unwrap_or(23).min(60);
    let mut ready = Vec::new();
    for n in 0..ready_n {
        ready.push(dev.order(mode_of(&p, n), pay_of(&p, n), None, None).await?);
    }
    for n in 0..prep_n {
        dev.order(mode_of(&p, n + 1), pay_of(&p, n + 1), None, None)
            .await?;
    }
    for code in &ready {
        dev.step(code, OrderStatus::Ready).await?;
        dev.advance(5_000).await;
    }
    done(&p, json!({ "ready": ready, "preparing": prep_n }))
}

async fn dev_index() -> Html<String> {
    let actions = [
        (
            "Pesanan QRIS makan di sini",
            "/_dev/order?mode=dine_in&pay=qris&back=1",
        ),
        (
            "Pesanan tunai bungkus",
            "/_dev/order?mode=takeaway&pay=cash&back=1",
        ),
        ("Antrean ramai (23 dan 10)", "/_dev/scene?back=1"),
        ("Majukan jam 5 detik", "/_dev/advance?ms=5000&back=1"),
        ("Majukan jam 16 menit", "/_dev/advance?minutes=16&back=1"),
        ("Tes suara di TV", "/_dev/test-voice?back=1"),
        ("Tema terang", "/_dev/settings?theme=light&back=1"),
        ("Tema gelap", "/_dev/settings?theme=dark&back=1"),
    ];
    let page = html! {
        (maud::DOCTYPE)
        html lang="id" {
            head { meta charset="utf-8"; title { "Kontrol Uji Layar Antrean" } }
            body {
                h1 { "Kontrol uji layar antrean [Contoh Simulasi]" }
                p { a href="/tv/demo" { "Buka layar antrean" } }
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
        .route("/_dev/order", post(dev_order))
        .route("/_dev/counter", post(dev_counter))
        .route("/_dev/step", post(dev_step))
        .route("/_dev/undo", post(dev_undo))
        .route("/_dev/recall", post(dev_recall))
        .route("/_dev/void", post(dev_void))
        .route("/_dev/advance", post(dev_advance))
        .route("/_dev/jobs", post(dev_jobs))
        .route("/_dev/test-voice", post(dev_test_voice))
        .route("/_dev/settings", post(dev_settings))
        .route("/_dev/scene", post(dev_scene))
        .with_state(dev)
}

// ---- 8.G headers -------------------------------------------------------------------------------

/// The pos-server response layer for this surface (8.G, 2.10 step 11): nosniff and
/// same-origin referrers everywhere, the CSP, frame and opener policies on HTML, the default
/// `Permissions-Policy` when a page names none, CORP on JSON and streams.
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

/// The fixed test clock follows the wall clock (plus the `/_dev/advance` offset), so the TV
/// clock, pings and TTLs behave as in production while time can still jump forward.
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

#[expect(clippy::print_stdout, reason = "dev server: prints its URLs")]
fn print_urls(port: u16) {
    let base = format!("http://127.0.0.1:{port}");
    println!("Layar antrean (dev, demo outlet \"Kantin Demo\") listening on {base}");
    println!("  TV page:        {base}/tv/demo");
    println!("  snapshot:       {base}/api/tv/demo/snapshot");
    println!("  events (SSE):   {base}/api/tv/demo/events");
    println!("  unknown outlet: {base}/tv/tidak-ada");
    println!("  dev controls:   {base}/_dev");
    println!(
        "  POST {base}/_dev/order?mode=dine_in|takeaway&pay=qris|cash&count=n&nickname=&note="
    );
    println!("  POST {base}/_dev/scene?preparing=23&ready=10");
    println!("  POST {base}/_dev/counter?count=n   (cash counter orders, Q- codes)");
    println!("  POST {base}/_dev/step?code=A-001&to=preparing|ready|completed|queued");
    println!("  POST {base}/_dev/undo?code=A-001   POST {base}/_dev/recall?code=A-001");
    println!("  POST {base}/_dev/void?code=A-001   POST {base}/_dev/jobs");
    println!("  POST {base}/_dev/advance?ms=5000|minutes=16   POST {base}/_dev/test-voice");
    println!(
        "  POST {base}/_dev/settings?theme=light&margin=25&motion=on&ttl=5&voice=false&chime=false&adaptive=false&name="
    );
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(7104);
    let dev = Arc::new(Dev {
        app: TestApp::new().await,
        offset_ms: Arc::new(AtomicI64::new(0)),
        keys: AtomicU64::new(1),
        orders: AtomicU64::new(0),
    });
    follow_wall_clock(&dev);
    spawn_jobs(&dev);
    let app = pos_web_display::router()
        .merge(pos_ui::assets::routes())
        .with_state(dev.app.state.clone())
        .merge(dev_routes(Arc::clone(&dev)))
        .layer(middleware::from_fn(headers_8g));
    let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).await?;
    print_urls(port);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}
