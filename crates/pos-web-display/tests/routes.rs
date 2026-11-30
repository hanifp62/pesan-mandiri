#![cfg(test)]
//! Route tests of the queue TV (BUILD_SPEC 5.6, 6.4, 8.G, 10.3, 12.7) on `TestApp`
//! (docs/impl/core-contract.md 2.8): every response of `pos_web_display::router()` through
//! `tower::ServiceExt::oneshot`. Orders are created, paid and moved through the kitchen with the
//! pos-core services, so the TV sees exactly what production would publish.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes, HttpBody};
use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::{Method, StatusCode, header};
use axum::response::Response;
use pos_core::api::{
    ConfirmCashRequest, CreateOrderRequest, KitchenTicket, LineInput, OrderContextInput,
    OutletSettingsPatch, QuoteRequest, TransitionRequest, UndoRequest,
};
use pos_core::auth::StaffSession;
use pos_core::http::{Idempotency, Idempotent, request_hash};
use pos_core::services::ordering::CustomerCtx;
use pos_core::services::{cashier, kitchen, ordering, payments, quote, settings};
use pos_core::testing::{TestApp, read_json, read_text};
use pos_core::{OrderStatus, PaymentMethod, Role, ServiceMode, TvTheme};
use serde_json::Value;
use tower::ServiceExt;

/// Canaries of 5.8 / 8.B: a nickname and a note typed at checkout.
const NICK: &str = "ZXNICK481";
const NOTE: &str = "ZXNOTE482";

// ---- the 6.4 TV key allowlist (binding, 06 SEC-58, D-44) --------------------------------------
const ENTRY: &[&str] = &["code", "no", "mode", "at_ms"];
const CALL: &[&str] = &["code", "kind", "at_ms", "speech"];
const SPEECH: &[&str] = &["lang", "spoken_code", "primary", "repeat", "recall"];
const OUTLET: &[&str] = &["name", "logo_url", "demo"];
const SETTINGS: &[&str] = &[
    "voice",
    "new_order_chime",
    "adaptive_volume",
    "ready_ttl_s",
    "theme",
    "safe_margin_permille",
    "reduce_motion",
];
const SNAPSHOT: &[&str] = &[
    "v",
    "seq",
    "boot_id",
    "server_time_ms",
    "business_date",
    "utc_offset_minutes",
    "outlet",
    "settings",
    "preparing",
    "ready",
    "call",
];

fn message_keys(event: &str) -> &'static [&'static str] {
    match event {
        "hello" => &["boot_id", "seq", "server_time_ms"],
        "ping" => &["server_time_ms"],
        "resync" => &["reason", "missed"],
        "tv.order_queued" | "tv.order_unready" => &["seq", "order"],
        "tv.order_ready" => &["seq", "order", "call"],
        "tv.order_recalled" => &["seq", "call"],
        "tv.order_removed" => &["seq", "code"],
        "tv.settings" => &["seq", "outlet", "settings"],
        "tv.reset" => &["seq", "business_date"],
        "tv.test" => &["seq"],
        _ => &[],
    }
}

fn nested_keys(key: &str) -> Option<&'static [&'static str]> {
    match key {
        "order" | "preparing" | "ready" => Some(ENTRY),
        "call" => Some(CALL),
        "speech" => Some(SPEECH),
        "outlet" => Some(OUTLET),
        "settings" => Some(SETTINGS),
        _ => None,
    }
}

/// The keys of `v` are a subset of `allowed`, at every nesting level (6.4 tests, 8.C).
fn assert_allowlisted(v: &Value, allowed: &[&str], path: &str) {
    let Value::Object(map) = v else {
        panic!("{path}: expected an object, got {v}");
    };
    for (key, inner) in map {
        assert!(
            allowed.contains(&key.as_str()),
            "{path}.{key} is not in the 6.4 allowlist {allowed:?}"
        );
        match (nested_keys(key), inner) {
            (Some(list), Value::Object(_)) => {
                assert_allowlisted(inner, list, &format!("{path}.{key}"))
            }
            (Some(list), Value::Array(items)) => {
                for (i, item) in items.iter().enumerate() {
                    assert_allowlisted(item, list, &format!("{path}.{key}[{i}]"));
                }
            }
            (Some(_), Value::Null)
            | (None, Value::String(_) | Value::Number(_) | Value::Bool(_) | Value::Null) => {}
            (_, other) => panic!("{path}.{key}: unexpected value {other}"),
        }
    }
}

/// No personal or money data in a TV payload or page (5.8 SEC-58 mapping, 10.3 D6).
fn assert_public(text: &str, what: &str) {
    for secret in [
        NICK,
        NOTE,
        "\"total\"",
        "\"price\"",
        "\"table",
        "Rp",
        "Air Mineral",
        "Meja 3",
    ] {
        assert!(!text.contains(secret), "{what} carries {secret}");
    }
}

/// What identifies or prices one order and never reaches the TV, its payloads or its HTML
/// (04 8 and AC-PR-01): the public token, the order id, the cash bill code and the total.
struct Private {
    texts: Vec<String>,
    total: i64,
}

/// The token, bill code (cash) and total of an order, read before it is paid.
async fn private_of(app: &TestApp, token: &str) -> Private {
    let snap = ordering::order_snapshot(&app.state, token).await.unwrap();
    let mut texts = vec![token.to_owned()];
    if let Some(bill) = snap.bill {
        texts.push(bill.code);
        texts.push(bill.display_code);
    }
    Private {
        texts,
        total: snap.totals.total,
    }
}

/// Adds the order id once the order is on the kitchen board.
async fn with_order_id(app: &TestApp, who: &StaffSession, mut p: Private, code: &str) -> Private {
    let id = ticket(app, who, code).await.order_id;
    p.texts.push(id.as_str().to_owned());
    p
}

fn assert_private(text: &str, what: &str, orders: &[&Private]) {
    for p in orders {
        for secret in &p.texts {
            assert!(!text.contains(secret.as_str()), "{what} carries {secret}");
        }
    }
}

/// No JSON number of a TV payload equals an order total (money never reaches the TV, 10.3 D6).
fn assert_no_amount(v: &Value, orders: &[&Private], path: &str) {
    match v {
        Value::Number(n) => {
            for p in orders {
                assert_ne!(
                    n.as_i64(),
                    Some(p.total),
                    "{path} carries the total {}",
                    p.total
                );
            }
        }
        Value::Array(items) => {
            for (i, x) in items.iter().enumerate() {
                assert_no_amount(x, orders, &format!("{path}[{i}]"));
            }
        }
        Value::Object(map) => {
            for (k, x) in map {
                assert_no_amount(x, orders, &format!("{path}.{k}"));
            }
        }
        Value::String(_) | Value::Bool(_) | Value::Null => {}
    }
}

// ---- harness -------------------------------------------------------------------------------
fn app_router(app: &TestApp) -> Router {
    pos_web_display::router().with_state(app.state.clone())
}

async fn get(app: &TestApp, uri: &str) -> Response {
    app_router(app).oneshot(app.get(uri)).await.unwrap()
}

static KEYS: AtomicU64 = AtomicU64::new(1);

fn idem(path: &str) -> Idempotency {
    let n = KEYS.fetch_add(1, Ordering::Relaxed);
    Idempotency {
        key: format!("tv-route-test-{n:012}"),
        request_hash: request_hash(&Method::POST, path, n.to_string().as_bytes()),
    }
}

fn customer(n: u8) -> CustomerCtx {
    CustomerCtx {
        client_ip: IpAddr::V4(Ipv4Addr::new(10, 9, 0, n)),
        device_hash: None,
    }
}

/// A staff session read through the real extractor from a `TestApp` login.
async fn staff(app: &TestApp, role: Role) -> StaffSession {
    let login = app.login(role).await;
    let (mut parts, _body) = TestApp::with_session(app.get("/api/staff/me"), &login).into_parts();
    StaffSession::from_request_parts(&mut parts, &app.state)
        .await
        .unwrap()
}

/// Places one "Air Mineral" order (table 3 for dine-in, the counter for takeaway) and returns
/// its public token. `nickname` and `note` carry the canaries.
async fn place(
    app: &TestApp,
    mode: ServiceMode,
    method: PaymentMethod,
    nickname: Option<&str>,
    note: Option<&str>,
) -> String {
    let item = app.item_id("Air Mineral").await;
    let context = match mode {
        ServiceMode::DineIn => OrderContextInput::Table {
            table_token: app.table_token(3).await,
        },
        ServiceMode::Takeaway => OrderContextInput::Counter {
            outlet_slug: app.outlet_slug().to_owned(),
        },
    };
    let line = LineInput {
        key: None,
        item_id: item,
        qty: 1,
        option_ids: vec![],
        note: note.map(str::to_owned),
        seen_unit_price: None,
    };
    let q = quote::quote(
        &app.state,
        &QuoteRequest {
            context: context.clone(),
            service_mode: mode,
            lines: vec![line.clone()],
            menu_version: None,
        },
    )
    .await
    .unwrap();
    let req = CreateOrderRequest {
        context,
        service_mode: mode,
        nickname: nickname.map(str::to_owned),
        payment_method: method,
        lines: vec![line],
        menu_version: None,
        expected_total: q.totals.total,
    };
    match ordering::place_order(&app.state, req, customer(3), &idem("/api/orders"))
        .await
        .unwrap()
    {
        Idempotent::Fresh { body, .. } => body.public_token,
        Idempotent::Replayed { .. } => panic!("a fresh key never replays"),
    }
}

/// Pays an order (QRIS through the demo simulator, cash at the cashier) and returns its code.
async fn pay(app: &TestApp, token: &str, method: PaymentMethod) -> String {
    match method {
        PaymentMethod::Qris => payments::demo_settle(&app.state, token)
            .await
            .unwrap()
            .queue_code
            .unwrap(),
        PaymentMethod::Cash => {
            let snapshot = ordering::order_snapshot(&app.state, token).await.unwrap();
            let code = snapshot.bill.unwrap().code;
            let kasir = staff(app, Role::Cashier).await;
            let bill = cashier::bill_lookup(&app.state, &kasir, &code)
                .await
                .unwrap();
            let req = ConfirmCashRequest {
                amount_received: bill.total + 1_000,
                expected_total: bill.total,
                ack_unavailable_items: false,
            };
            let path = format!("/api/staff/bills/{}/confirm-cash", bill.order_id.as_str());
            match cashier::confirm_cash(&app.state, &kasir, &bill.order_id, req, &idem(&path))
                .await
                .unwrap()
            {
                Idempotent::Fresh { body, .. } => body.queue_code,
                Idempotent::Replayed { .. } => panic!("a fresh key never replays"),
            }
        }
    }
}

async fn ticket(app: &TestApp, who: &StaffSession, code: &str) -> KitchenTicket {
    let b = kitchen::board(&app.state, who).await.unwrap();
    b.queued
        .into_iter()
        .chain(b.preparing)
        .chain(b.ready)
        .chain(b.recently_completed)
        .find(|t| t.queue_code == code)
        .unwrap()
}

/// One kitchen step (forward steps are held 5 s before the public sees them, 3.4.6).
async fn step(app: &TestApp, who: &StaffSession, code: &str, to: OrderStatus) -> KitchenTicket {
    let t = ticket(app, who, code).await;
    kitchen::transition_order(
        &app.state,
        who,
        &t.order_id,
        TransitionRequest {
            expected: t.status,
            to,
        },
    )
    .await
    .unwrap()
    .ticket
}

/// Lets a held step become public: the 5 s hold passes and `announce_held` runs.
async fn release_hold(app: &TestApp) {
    app.advance(5_000);
    app.run_jobs().await;
}

async fn snapshot(app: &TestApp) -> Value {
    let res = get(app, "/api/tv/demo/snapshot").await;
    assert_eq!(res.status(), StatusCode::OK);
    read_json(res).await
}

fn codes(v: &Value, list: &str) -> Vec<String> {
    v[list]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["code"].as_str().unwrap().to_owned())
        .collect()
}

/// A raw `text/event-stream` reader over the response body (bounded waits, no sleeps).
struct Sse {
    body: Body,
    buf: String,
    seen: Vec<(String, String)>,
}

impl Sse {
    fn new(res: Response) -> Self {
        Self {
            body: res.into_body(),
            buf: String::new(),
            seen: Vec::new(),
        }
    }

    async fn chunk(&mut self) -> Option<Bytes> {
        loop {
            let frame = tokio::time::timeout(
                Duration::from_secs(10),
                std::future::poll_fn(|cx| std::pin::Pin::new(&mut self.body).poll_frame(cx)),
            )
            .await
            .expect("an SSE frame within 10 s")?;
            if let Ok(data) = frame.unwrap().into_data() {
                return Some(data);
            }
        }
    }

    /// The next `(event, data)`; `None` when the stream ended.
    async fn next(&mut self) -> Option<(String, String)> {
        loop {
            if let Some(end) = self.buf.find("\n\n") {
                let frame: String = self.buf.drain(..end + 2).collect();
                let mut event = None;
                let mut data = String::new();
                for line in frame.lines() {
                    if let Some(v) = line.strip_prefix("event:") {
                        event = Some(v.trim().to_owned());
                    } else if let Some(v) = line.strip_prefix("data:") {
                        data.push_str(v.strip_prefix(' ').unwrap_or(v));
                    }
                }
                if let Some(event) = event {
                    self.seen.push((event.clone(), data.clone()));
                    return Some((event, data));
                }
                continue;
            }
            let chunk = self.chunk().await?;
            self.buf.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    }

    /// Reads until a `name` event about `code` (`order.code`), returning its data.
    async fn until_order(&mut self, name: &str, code: &str) -> Value {
        loop {
            let v = self.until(name).await;
            if v["order"]["code"] == code {
                return v;
            }
        }
    }

    /// True when a call (ready or recall) for `code` reached this stream.
    fn called(&self, code: &str) -> bool {
        self.seen.iter().any(|(name, data)| {
            (name == "tv.order_ready" || name == "tv.order_recalled")
                && serde_json::from_str::<Value>(data).is_ok_and(|v| v["call"]["code"] == code)
        })
    }

    /// Reads until `name`, returning its data.
    async fn until(&mut self, name: &str) -> Value {
        loop {
            let (event, data) = self
                .next()
                .await
                .unwrap_or_else(|| panic!("stream ended before {name}"));
            if event == name {
                return serde_json::from_str(&data).unwrap();
            }
        }
    }
}

// ---- page, headers, errors ------------------------------------------------------------------

#[tokio::test]
async fn the_page_renders_the_queue_with_the_tv_headers_and_no_worker() {
    let app = TestApp::new().await;
    let token = place(&app, ServiceMode::DineIn, PaymentMethod::Qris, None, None).await;
    let code = pay(&app, &token, PaymentMethod::Qris).await;
    let res = get(&app, "/tv/demo").await;
    assert_eq!(res.status(), StatusCode::OK);
    let h = res.headers();
    assert_eq!(h[header::CONTENT_TYPE], "text/html; charset=utf-8");
    assert_eq!(h[header::CACHE_CONTROL], "no-store", "5.6: no-store");
    assert_eq!(h["x-robots-tag"], "noindex, nofollow", "5.6: noindex");
    assert_eq!(
        h["permissions-policy"],
        "camera=(), microphone=(), geolocation=(), payment=(), usb=(), fullscreen=(self), screen-wake-lock=(self)",
        "8.G TV set"
    );
    let html = read_text(res).await;
    assert!(html.contains(r#"<html lang="id" translate="no" data-theme="dark">"#));
    assert!(html.contains(r#"<meta name="robots" content="noindex, nofollow">"#));
    assert!(html.contains(r#"<meta name="google" content="notranslate">"#));
    assert!(html.contains(r#"<script type="module" src="/assets/000000000000/tv/js/tv.js">"#));
    assert!(html.contains(r#"href="/assets/000000000000/tv/tv.css""#));
    assert!(html.contains(r#"<script type="application/json" id="tv-data">"#));
    assert!(
        html.contains(&format!(r#"data-key="{code}">{code}</li>"#)),
        "first paint shows {code}"
    );
    assert!(html.contains("Sedang Disiapkan") && html.contains("Siap Diambil"));
    assert!(html.contains("Kantin Demo") && html.contains("[Contoh Simulasi]"));
    // 12.7: the page never registers a service worker and is not an installable app (D-37)
    for absent in [
        "sw-register",
        "serviceWorker",
        r#"rel="manifest""#,
        "style=",
    ] {
        assert!(!html.contains(absent), "the TV page carries no {absent}");
    }
    assert_eq!(
        html.matches("<script type=\"module\"").count(),
        1,
        "one entry module (9.8)"
    );
    assert_eq!(html.matches("<h1").count(), 1, "one h1 per view");
}

#[tokio::test]
async fn unknown_and_malformed_outlets_answer_404_everywhere() {
    let app = TestApp::new().await;
    for uri in ["/tv/tidak-ada", "/tv/BAD_SLUG", "/tv/ab"] {
        let res = get(&app, uri).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{uri}");
        assert_eq!(res.headers()["x-robots-tag"], "noindex, nofollow");
        assert_eq!(
            res.headers()["refresh"],
            "30",
            "the error page reloads itself"
        );
        assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
        let html = read_text(res).await;
        assert!(
            html.contains(pos_ui::copy::TV_UNKNOWN_TITLE),
            "04 3.10 error copy"
        );
        assert!(html.contains(pos_ui::copy::TV_UNKNOWN_BODY));
        // UX-DISP-09 (10.0): the error title is the view's one h1 (pos_ui error_page_message)
        assert_eq!(html.matches("<h1").count(), 1, "{uri}: one h1 per view");
        assert!(
            html.contains(&format!(
                r#"<h1 class="state-title">{}</h1>"#,
                pos_ui::copy::TV_UNKNOWN_TITLE
            )),
            "{uri}: the h1 is the error title"
        );
        assert!(!html.contains("<h2"), "{uri}: the title is no longer an h2");
    }
    for uri in [
        "/api/tv/tidak-ada/snapshot",
        "/api/tv/BAD/events",
        "/api/tv/tidak-ada/events",
    ] {
        let res = get(&app, uri).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{uri}");
        assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(
            read_json(res).await["error"]["code"],
            "OUTLET_NOT_FOUND",
            "{uri}"
        );
    }
}

/// 5.1: "Path parameters are validated before any query and a malformed value is a 404 (never
/// 400)", and `/api/**` answers JSON. `%FF` is not UTF-8 after percent-decoding, so a raw
/// `Path<String>` would let axum answer 400 `text/plain` in English (F-CR-02).
#[tokio::test]
async fn a_path_that_is_not_utf8_answers_404_never_400() {
    let app = TestApp::new().await;
    let page = get(&app, "/tv/%FF").await;
    assert_eq!(page.status(), StatusCode::NOT_FOUND, "/tv/%FF");
    assert_eq!(page.headers()["x-robots-tag"], "noindex, nofollow");
    assert_eq!(
        page.headers()["refresh"],
        "30",
        "the error page reloads itself"
    );
    assert_eq!(
        page.headers()[header::CONTENT_TYPE],
        "text/html; charset=utf-8"
    );
    let html = read_text(page).await;
    assert!(
        html.contains(pos_ui::copy::TV_UNKNOWN_TITLE),
        "the 04 3.10 TV error page, not axum's text"
    );
    assert!(!html.contains("Invalid URL"), "no English rejection text");
    for uri in ["/api/tv/%FF/snapshot", "/api/tv/%FF/events"] {
        let res = get(&app, uri).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{uri}");
        assert!(
            res.headers()[header::CONTENT_TYPE]
                .to_str()
                .unwrap_or_default()
                .starts_with("application/json"),
            "{uri}: /api/** is JSON only (5.1)"
        );
        assert_eq!(
            read_json(res).await["error"]["code"],
            "OUTLET_NOT_FOUND",
            "{uri}: the same 404 as an unknown slug"
        );
    }
    for uri in [
        "/assets/%FF/tv/js/tv.js",
        "/assets/000000000000/tv/%FF",
        "/assets/000000000000/tv/js/%FF.js",
    ] {
        let res = get(&app, uri).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{uri}");
        assert_eq!(
            res.headers()[header::CACHE_CONTROL],
            "no-store",
            "{uri}: the same answer as a missing file"
        );
        assert!(
            !read_text(res).await.contains("Invalid URL"),
            "{uri}: no English rejection text"
        );
    }
}

#[tokio::test]
async fn assets_are_served_under_the_tv_surface_only() {
    let app = TestApp::new().await;
    let css = get(&app, "/assets/000000000000/tv/tv.css").await;
    assert_eq!(css.status(), StatusCode::OK);
    assert_eq!(css.headers()[header::CONTENT_TYPE], "text/css");
    assert_eq!(
        css.headers()[header::CACHE_CONTROL],
        "public, max-age=31536000, immutable"
    );
    let js = get(&app, "/assets/000000000000/tv/js/tv.js").await;
    assert_eq!(js.headers()[header::CONTENT_TYPE], "text/javascript");
    let body = read_text(js).await;
    assert!(
        body.contains("../../ui/js/sse.js"),
        "relative pos-ui imports (9.8)"
    );
    let model = get(&app, "/assets/000000000000/tv/js/tv-model.js").await;
    assert_eq!(model.status(), StatusCode::OK);
    let old = get(&app, "/assets/0123456789ab/tv/tv.css").await;
    assert_eq!(
        old.headers()[header::CACHE_CONTROL],
        "no-cache",
        "a previous deploy revalidates"
    );
    assert!(old.headers().contains_key(header::ETAG));
    for missing in [
        "/assets/000000000000/tv/nope.css",
        "/assets/000000000000/tv/../Cargo.toml",
        "/assets/000000000000/tv/.hidden",
        "/assets/000000000000/ui/css/tokens.css",
    ] {
        assert_eq!(
            get(&app, missing).await.status(),
            StatusCode::NOT_FOUND,
            "{missing}"
        );
    }
}

// ---- data: allowlist, held steps, TTL, privacy ----------------------------------------------

#[tokio::test]
async fn snapshot_keys_are_the_6_4_allowlist_at_every_level() {
    let app = TestApp::new().await;
    let kitchen_s = staff(&app, Role::Kitchen).await;
    let a = place(
        &app,
        ServiceMode::DineIn,
        PaymentMethod::Qris,
        Some(NICK),
        Some(NOTE),
    )
    .await;
    let a_private = private_of(&app, &a).await;
    let a = pay(&app, &a, PaymentMethod::Qris).await;
    let a_private = with_order_id(&app, &kitchen_s, a_private, &a).await;
    let q = place(
        &app,
        ServiceMode::Takeaway,
        PaymentMethod::Cash,
        Some(NICK),
        Some(NOTE),
    )
    .await;
    let q_private = private_of(&app, &q).await;
    assert_eq!(
        q_private.texts.len(),
        3,
        "token, bill code and its display form"
    );
    let q = pay(&app, &q, PaymentMethod::Cash).await;
    let q_private = with_order_id(&app, &kitchen_s, q_private, &q).await;
    let privates = [&a_private, &q_private];
    assert!(
        a.starts_with("A-") && q.starts_with("Q-"),
        "dine-in A, takeaway Q: {a} {q}"
    );
    step(&app, &kitchen_s, &a, OrderStatus::Ready).await;
    release_hold(&app).await;
    let snap = snapshot(&app).await;
    let keys: Vec<&str> = snap
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    let mut expected = SNAPSHOT.to_vec();
    expected.sort_unstable();
    assert_eq!(
        sorted, expected,
        "the snapshot carries exactly its 6.4 keys"
    );
    assert_allowlisted(&snap, SNAPSHOT, "snapshot");
    assert_eq!(
        codes(&snap, "preparing"),
        [q.as_str()],
        "the cash order is queued"
    );
    assert_eq!(codes(&snap, "ready"), [a.as_str()]);
    assert_eq!(snap["call"]["code"], a.as_str());
    assert_eq!(snap["call"]["speech"]["lang"], "id-ID");
    assert_eq!(snap["ready"][0]["mode"], "dine_in");
    assert_public(&snap.to_string(), "the snapshot");
    assert_private(&snap.to_string(), "the snapshot", &privates);
    assert_no_amount(&snap, &privates, "snapshot");
    // the page shows the same and nothing personal
    let html = read_text(get(&app, "/tv/demo").await).await;
    assert_public(&html, "the TV HTML");
    assert_private(&html, "the TV HTML", &privates);
    assert!(html.contains(r#"data-call="live""#) && html.contains(&format!(">{a}</p>")));
    assert!(
        html.contains("Makan di sini"),
        "the live card names the service mode"
    );
}

#[tokio::test]
async fn a_snapshot_during_a_held_step_shows_neither_the_step_nor_its_call() {
    let app = TestApp::new().await;
    let kitchen_s = staff(&app, Role::Kitchen).await;
    let token = place(&app, ServiceMode::DineIn, PaymentMethod::Qris, None, None).await;
    let code = pay(&app, &token, PaymentMethod::Qris).await;
    step(&app, &kitchen_s, &code, OrderStatus::Preparing).await;
    release_hold(&app).await;
    step(&app, &kitchen_s, &code, OrderStatus::Ready).await;
    app.advance(2_000);
    app.run_jobs().await;
    let held = snapshot(&app).await;
    assert_eq!(
        codes(&held, "preparing"),
        [code.as_str()],
        "still in the kitchen column"
    );
    assert!(
        codes(&held, "ready").is_empty(),
        "the held ready step is hidden"
    );
    assert!(held["call"].is_null(), "no call during the hold (3.4.6)");
    let html = read_text(get(&app, "/tv/demo").await).await;
    assert!(
        html.contains(r#"data-call="idle_empty""#),
        "the page shows no call either"
    );
    // an undo inside the 5 s never reaches the TV
    let t = ticket(&app, &kitchen_s, &code).await;
    let undo = kitchen::undo_transition(
        &app.state,
        &kitchen_s,
        &t.order_id,
        UndoRequest {
            transition_id: t.last_transition.unwrap().transition_id,
        },
    )
    .await
    .unwrap();
    assert_eq!(undo.ticket.status, OrderStatus::Preparing);
    release_hold(&app).await;
    let after_undo = snapshot(&app).await;
    assert!(codes(&after_undo, "ready").is_empty() && after_undo["call"].is_null());
    // the same step without undo becomes public after the hold
    step(&app, &kitchen_s, &code, OrderStatus::Ready).await;
    release_hold(&app).await;
    let public = snapshot(&app).await;
    assert_eq!(codes(&public, "ready"), [code.as_str()]);
    assert!(codes(&public, "preparing").is_empty());
    assert_eq!(public["call"]["code"], code.as_str());
    assert_eq!(public["call"]["kind"], "first");
}

#[tokio::test]
async fn ready_numbers_leave_the_snapshot_after_the_ttl() {
    let app = TestApp::new().await;
    let kitchen_s = staff(&app, Role::Kitchen).await;
    let token = place(&app, ServiceMode::Takeaway, PaymentMethod::Qris, None, None).await;
    let code = pay(&app, &token, PaymentMethod::Qris).await;
    step(&app, &kitchen_s, &code, OrderStatus::Ready).await;
    release_hold(&app).await;
    let fresh = snapshot(&app).await;
    assert_eq!(
        fresh["settings"]["ready_ttl_s"], 900,
        "15 minutes by default (D-43)"
    );
    assert_eq!(codes(&fresh, "ready"), [code.as_str()]);
    app.advance(14 * 60_000);
    assert_eq!(
        codes(&snapshot(&app).await, "ready"),
        [code.as_str()],
        "within the TTL"
    );
    app.advance(60_000 + 1);
    let expired = snapshot(&app).await;
    assert!(codes(&expired, "ready").is_empty(), "older than the TTL");
    assert!(expired["call"].is_null(), "the call leaves with it");
    assert!(
        codes(&expired, "preparing").is_empty(),
        "the order is still ready, only hidden"
    );
}

#[tokio::test]
async fn every_stream_message_keeps_to_its_allowlist_and_carries_no_personal_data() {
    let app = TestApp::new().await;
    let res = get(&app, "/api/tv/demo/events").await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CONTENT_TYPE], "text/event-stream");
    assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
    let mut sse = Sse::new(res);
    let hello = sse.until("hello").await;
    assert_allowlisted(&hello, message_keys("hello"), "hello");
    let kitchen_s = staff(&app, Role::Kitchen).await;
    let owner = staff(&app, Role::Owner).await;
    // a cash order paid at the cashier and a QRIS order paid through the simulator both appear
    let cash = place(
        &app,
        ServiceMode::DineIn,
        PaymentMethod::Cash,
        Some(NICK),
        Some(NOTE),
    )
    .await;
    let cash_private = private_of(&app, &cash).await;
    let cash = pay(&app, &cash, PaymentMethod::Cash).await;
    let cash_private = with_order_id(&app, &kitchen_s, cash_private, &cash).await;
    let queued = sse.until("tv.order_queued").await;
    assert_eq!(queued["order"]["code"], cash.as_str());
    let qris = place(
        &app,
        ServiceMode::Takeaway,
        PaymentMethod::Qris,
        Some(NICK),
        Some(NOTE),
    )
    .await;
    let qris_private = private_of(&app, &qris).await;
    let qris = pay(&app, &qris, PaymentMethod::Qris).await;
    let qris_private = with_order_id(&app, &kitchen_s, qris_private, &qris).await;
    let privates = [&cash_private, &qris_private];
    assert_eq!(
        sse.until("tv.order_queued").await["order"]["code"],
        qris.as_str()
    );
    // ready after the hold, a recall, "Kembalikan", ready again and collected
    step(&app, &kitchen_s, &cash, OrderStatus::Ready).await;
    release_hold(&app).await;
    let ready = sse.until("tv.order_ready").await;
    assert_eq!(ready["call"]["code"], cash.as_str());
    let t = ticket(&app, &kitchen_s, &cash).await;
    kitchen::announce(&app.state, &kitchen_s, &t.order_id)
        .await
        .unwrap();
    assert_eq!(
        sse.until("tv.order_recalled").await["call"]["kind"],
        "recall"
    );
    app.advance(16_000);
    step(&app, &kitchen_s, &cash, OrderStatus::Preparing).await;
    sse.until("tv.order_unready").await;
    step(&app, &kitchen_s, &cash, OrderStatus::Ready).await;
    release_hold(&app).await;
    sse.until("tv.order_ready").await;
    step(&app, &kitchen_s, &cash, OrderStatus::Completed).await;
    release_hold(&app).await;
    assert_eq!(sse.until("tv.order_removed").await["code"], cash.as_str());
    // settings, the remote sound test and a new business day
    let current = settings::outlet_settings(&app.state, &owner).await.unwrap();
    settings::patch_outlet_settings(
        &app.state,
        &owner,
        OutletSettingsPatch {
            tv_theme: Some(TvTheme::Light),
            expected_updated_at: current.updated_at,
            ..OutletSettingsPatch::default()
        },
        pos_core::api::LoginContext {
            client_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
            known_device: None,
            user_agent_class: "other",
        },
    )
    .await
    .unwrap();
    assert_eq!(sse.until("tv.settings").await["settings"]["theme"], "light");
    settings::tv_test_voice(&app.state, &owner).await.unwrap();
    sse.until("tv.test").await;
    app.advance(14 * 3_600_000);
    app.run_jobs().await;
    sse.until("tv.reset").await;
    app.shutdown();
    while sse.next().await.is_some() {}
    let names: Vec<&str> = sse.seen.iter().map(|(n, _)| n.as_str()).collect();
    for name in [
        "hello",
        "tv.order_queued",
        "tv.order_ready",
        "tv.order_recalled",
        "tv.order_unready",
        "tv.order_removed",
        "tv.settings",
        "tv.test",
        "tv.reset",
    ] {
        assert!(names.contains(&name), "{name} reached the TV: {names:?}");
    }
    for (name, data) in &sse.seen {
        assert!(!message_keys(name).is_empty(), "{name} is a 6.4 TV message");
        let value: Value = serde_json::from_str(data).unwrap();
        assert_allowlisted(&value, message_keys(name), name);
        assert_public(data, name);
        assert_private(data, name, &privates);
        assert_no_amount(&value, &privates, name);
    }
    // the page after all of this still names nobody (light theme now)
    let html = read_text(get(&app, "/tv/demo").await).await;
    assert!(html.contains(r#"data-theme="light""#));
    assert_public(&html, "the TV HTML");
    assert_private(&html, "the TV HTML", &privates);
}

/// Pays a fresh QRIS order and returns its code: a public event that proves the stream flows.
async fn marker(app: &TestApp) -> String {
    let token = place(app, ServiceMode::Takeaway, PaymentMethod::Qris, None, None).await;
    pay(app, &token, PaymentMethod::Qris).await
}

#[tokio::test]
async fn the_stream_never_carries_a_held_step_or_one_undone_inside_the_hold() {
    let app = TestApp::new().await;
    let mut sse = Sse::new(get(&app, "/api/tv/demo/events").await);
    sse.until("hello").await;
    let kitchen_s = staff(&app, Role::Kitchen).await;
    let token = place(&app, ServiceMode::DineIn, PaymentMethod::Qris, None, None).await;
    let code = pay(&app, &token, PaymentMethod::Qris).await;
    sse.until_order("tv.order_queued", &code).await;
    // 2 s into the 5 s hold (3.4.6): a later public event arrives, the held call did not
    step(&app, &kitchen_s, &code, OrderStatus::Ready).await;
    app.advance(2_000);
    app.run_jobs().await;
    let first = marker(&app).await;
    sse.until_order("tv.order_queued", &first).await;
    assert!(!sse.called(&code), "no call during the hold");
    // undone inside the hold: never public, also after the hold has passed
    let t = ticket(&app, &kitchen_s, &code).await;
    kitchen::undo_transition(
        &app.state,
        &kitchen_s,
        &t.order_id,
        UndoRequest {
            transition_id: t.last_transition.unwrap().transition_id,
        },
    )
    .await
    .unwrap();
    release_hold(&app).await;
    let second = marker(&app).await;
    sse.until_order("tv.order_queued", &second).await;
    assert!(!sse.called(&code), "an undone step never reaches the TV");
    // control: the same step without an undo is called once its hold ends
    step(&app, &kitchen_s, &code, OrderStatus::Ready).await;
    release_hold(&app).await;
    let ready = sse.until_order("tv.order_ready", &code).await;
    assert_eq!(ready["call"]["code"], code.as_str());
    assert!(sse.called(&code));
    app.shutdown();
}

#[tokio::test]
async fn the_stream_cap_counts_streams_per_client_address() {
    let app = TestApp::new().await;
    let router = app_router(&app);
    let from = |ip: [u8; 4]| {
        let mut req = app.get("/api/tv/demo/events");
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from((ip, 40_000))));
        req
    };
    let campus = [10, 20, 30, 40];
    let mut open = Vec::new();
    for _ in 0..300 {
        let res = router.clone().oneshot(from(campus)).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        open.push(res);
    }
    // the 301st stream of one address is refused (6.3 PER_IP 300, 06 SEC-60)
    let refused = router.clone().oneshot(from(campus)).await.unwrap();
    assert_eq!(refused.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(refused.headers()[header::RETRY_AFTER], "5");
    let body = read_json(refused).await;
    assert_eq!(body["error"]["code"], "RATE_LIMITED");
    // the cap is per address: another TV elsewhere still connects
    let other = router
        .clone()
        .oneshot(from([10, 20, 30, 41]))
        .await
        .unwrap();
    assert_eq!(other.status(), StatusCode::OK);
    // a closed stream frees its place
    drop(open.pop());
    let again = router.clone().oneshot(from(campus)).await.unwrap();
    assert_eq!(again.status(), StatusCode::OK);
    drop(open);
    app.shutdown();
}
