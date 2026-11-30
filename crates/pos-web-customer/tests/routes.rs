#![cfg(test)]
//! Route tests of the customer PWA (BUILD_SPEC 5.3, 10.1, 12.4) on `TestApp`
//! (docs/impl/core-contract.md 2.8): every response of `pos_web_customer::router()` through
//! `tower::ServiceExt::oneshot`. Orders are created, paid, moved through the kitchen and voided
//! with the pos-core services, so the pages see exactly what production publishes.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicU64, Ordering};

use axum::Router;
use axum::body::Body;
use axum::extract::FromRequestParts;
use axum::http::{Method, Request, StatusCode, header};
use axum::response::Response;
use pos_core::api::{
    ConfirmCashRequest, CreateOrderRequest, KitchenTicket, LineInput, LoginContext,
    OrderContextInput, OutletSettingsPatch, QuoteRequest, TransitionRequest, VoidRequest,
};
use pos_core::auth::StaffSession;
use pos_core::http::{Idempotency, Idempotent, request_hash};
use pos_core::services::ordering::CustomerCtx;
use pos_core::services::{
    admin_tables, cashier, kitchen, ordering, payments, quote, refunds, settings,
};
use pos_core::testing::{OWNER_PIN, TestApp, read_json, read_text};
use pos_core::{OrderStatus, PaymentMethod, RefundMethod, Role, ServiceMode};
use serde_json::{Value, json};
use tower::ServiceExt;

/// Canaries of 5.8 / 8.B: a nickname and a note typed at checkout.
const NICK: &str = "ZXNICK481";
const NOTE: &str = "ZXNOTE482";
/// 06 SEC-05.
const ROBOTS: &str = "noindex, nofollow";

// ---- harness -------------------------------------------------------------------------------
fn app_router(app: &TestApp) -> Router {
    pos_web_customer::router().with_state(app.state.clone())
}

async fn send(app: &TestApp, req: Request<Body>) -> Response {
    app_router(app).oneshot(req).await.unwrap()
}

async fn get(app: &TestApp, uri: &str) -> Response {
    send(app, app.get(uri)).await
}

fn head<'a>(res: &'a Response, name: &str) -> &'a str {
    res.headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
}

/// `POST` with a JSON body and a fresh `Idempotency-Key`.
async fn post(app: &TestApp, uri: &str, body: Value) -> Response {
    let (req, _) = TestApp::with_idempotency_key(app.json("POST", uri, body), None);
    send(app, req).await
}

/// `POST` without a body (check, extend, cancel, forget-name, demo routes) and with a key.
async fn post_bare(app: &TestApp, uri: &str) -> Response {
    let req = Request::builder()
        .method("POST")
        .uri(uri)
        .header("sec-fetch-site", "same-origin")
        .header(header::ORIGIN, pos_core::testing::TEST_ORIGIN)
        .header(header::HOST, "localhost:8080")
        .body(Body::empty())
        .unwrap();
    let (req, _) = TestApp::with_idempotency_key(req, None);
    send(app, req).await
}

static KEYS: AtomicU64 = AtomicU64::new(1);

fn idem(path: &str) -> Idempotency {
    let n = KEYS.fetch_add(1, Ordering::Relaxed);
    Idempotency {
        key: format!("customer-route-test-{n:012}"),
        request_hash: request_hash(&Method::POST, path, n.to_string().as_bytes()),
    }
}

fn customer(n: u8) -> CustomerCtx {
    CustomerCtx {
        client_ip: IpAddr::V4(Ipv4Addr::new(10, 7, 0, n)),
        device_hash: None,
    }
}

fn login_ctx() -> LoginContext {
    LoginContext {
        client_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
        known_device: None,
        user_agent_class: "desktop",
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

/// Places one "Air Mineral" order (table 3 for dine-in, the counter for takeaway) through the
/// ordering service and returns its public token.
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
    let n = u8::try_from(KEYS.load(Ordering::Relaxed) % 200).unwrap() + 1;
    match ordering::place_order(&app.state, req, customer(n), &idem("/api/orders"))
        .await
        .unwrap()
    {
        Idempotent::Fresh { body, .. } => body.public_token,
        Idempotent::Replayed { .. } => panic!("a fresh key never replays"),
    }
}

/// Pays an order (QRIS through the demo simulator, cash at the cashier); returns its code.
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
                amount_received: bill.total,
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

/// One kitchen step, made public by the 5 s hold and the `announce_held` job.
async fn step(app: &TestApp, code: &str, expected: OrderStatus, to: OrderStatus) {
    let dapur = staff(app, Role::Kitchen).await;
    let t = ticket(app, &dapur, code).await;
    kitchen::transition_order(
        &app.state,
        &dapur,
        &t.order_id,
        TransitionRequest { expected, to },
    )
    .await
    .unwrap();
    app.advance(5_001);
    app.run_jobs().await;
}

/// The `data-order-state` of the order document.
async fn state_of(app: &TestApp, token: &str) -> (String, String) {
    let res = get(app, &format!("/pesanan/{token}")).await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = read_text(res).await;
    let state = body
        .split("data-order-state=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap()
        .to_owned();
    (state, body)
}

/// Copy rules of 0.3 on rendered output (02 7 item 1: no U+2014 or U+2013, kode tagihan).
fn assert_copy_rules(body: &str, what: &str) {
    assert!(
        !body.contains('\u{2014}') && !body.contains('\u{2013}'),
        "{what}: em or en dash"
    );
    assert!(!body.contains("Kode Bayar"), "{what}: say kode tagihan");
    for banned in [
        ">OK<",
        ">Submit<",
        ">Proses<",
        "Klik di Sini",
        "Lanjut Saja",
    ] {
        assert!(!body.contains(banned), "{what}: banned CTA {banned}");
    }
    assert!(
        !body.contains("tidak ada saldo terpotong"),
        "{what}: C-06 honesty rule"
    );
}

// ---- headers -------------------------------------------------------------------------------

#[tokio::test]
async fn pages_answer_with_their_cache_policy_and_robots_header() {
    let app = TestApp::new().await;
    let table = app.table_token(5).await;
    let unpaid = place(&app, ServiceMode::Takeaway, PaymentMethod::Cash, None, None).await;
    let paid = app.place_paid_order(PaymentMethod::Cash).await.public_token;
    let pages = [
        ("/".to_owned(), "no-cache", false),
        ("/o/demo".to_owned(), "no-cache", false),
        (format!("/q/{table}"), "no-store", true),
        ("/riwayat".to_owned(), "no-cache", false),
        ("/privasi".to_owned(), "no-store", false),
        ("/offline".to_owned(), "no-cache", false),
        (format!("/pesanan/{unpaid}"), "no-store", true),
        (format!("/r/{paid}"), "no-store", true),
    ];
    for (uri, cache, token_page) in pages {
        let res = get(&app, &uri).await;
        assert_eq!(res.status(), StatusCode::OK, "{uri}");
        assert_eq!(head(&res, "cache-control"), cache, "{uri}");
        assert!(head(&res, "content-type").starts_with("text/html"), "{uri}");
        assert!(
            head(&res, "permissions-policy").contains("camera=()"),
            "{uri}"
        );
        if token_page {
            assert_eq!(head(&res, "x-robots-tag"), ROBOTS, "{uri}");
        } else {
            assert!(res.headers().get("x-robots-tag").is_none(), "{uri}");
        }
        let body = read_text(res).await;
        // 5.3, 06 SEC-05: token pages also carry the meta tag (kept by saved copies).
        assert_eq!(
            body.contains("<meta name=\"robots\" content=\"noindex\">"),
            token_page,
            "{uri}: meta robots"
        );
        assert!(body.contains("<html lang=\"id\""), "{uri}");
        assert!(body.contains("<h1"), "{uri}: a page heading");
        assert_copy_rules(&body, &uri);
    }
}

#[tokio::test]
async fn api_routes_answer_json_with_their_cache_policy() {
    let app = TestApp::new().await;
    let token = place(&app, ServiceMode::Takeaway, PaymentMethod::Cash, None, None).await;

    let menu = get(&app, "/api/outlets/demo/menu").await;
    assert_eq!(menu.status(), StatusCode::OK);
    assert!(head(&menu, "content-type").starts_with("application/json"));
    assert_eq!(head(&menu, "cache-control"), "no-cache");
    let snapshot = read_json(menu).await;
    assert!(
        snapshot["categories"]
            .as_array()
            .is_some_and(|c| !c.is_empty())
    );

    let order = get(&app, &format!("/api/orders/{token}")).await;
    assert_eq!(order.status(), StatusCode::OK);
    assert_eq!(head(&order, "cache-control"), "no-store");
    assert_eq!(read_json(order).await["public_token"], token.as_str());

    let item = app.item_id("Air Mineral").await;
    let quote = send(
        &app,
        app.json(
            "POST",
            "/api/orders/quote",
            json!({
                "context": { "kind": "counter", "outlet_slug": "demo" },
                "service_mode": "takeaway",
                "lines": [{ "item_id": item.as_str(), "qty": 2 }],
            }),
        ),
    )
    .await;
    assert_eq!(quote.status(), StatusCode::OK);
    assert_eq!(head(&quote, "cache-control"), "no-store");
    assert!(read_json(quote).await["totals"]["total"].as_i64().unwrap() > 0);

    let batch = send(
        &app,
        app.json(
            "POST",
            "/api/orders/status",
            json!({ "tokens": [token, "AAAAAAAAAAAAAAAAAAAAAA"] }),
        ),
    )
    .await;
    assert_eq!(batch.status(), StatusCode::OK);
    let items = read_json(batch).await;
    let items = items.as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["found"], true);
    assert_eq!(items[0]["status"], "pending_payment");
    assert!(
        items[0].get("nickname").is_none(),
        "02 C8: nothing personal"
    );
    assert_eq!(items[1]["found"], false);

    let events = get(&app, &format!("/api/orders/{token}/events")).await;
    assert_eq!(events.status(), StatusCode::OK);
    assert!(head(&events, "content-type").starts_with("text/event-stream"));
    drop(events);
    let menu_events = get(&app, "/api/outlets/demo/events").await;
    assert_eq!(menu_events.status(), StatusCode::OK);
    drop(menu_events);
    app.shutdown();
}

#[tokio::test]
async fn place_order_over_http_sets_pm_dev_once() {
    let app = TestApp::new().await;
    let item = app.item_id("Air Mineral").await;
    let body = |total: i64| {
        json!({
            "context": { "kind": "counter", "outlet_slug": "demo" },
            "service_mode": "takeaway",
            "payment_method": "cash",
            "lines": [{ "item_id": item.as_str(), "qty": 1 }],
            "expected_total": total,
        })
    };
    let total = {
        let q = quote::quote(
            &app.state,
            &QuoteRequest {
                context: OrderContextInput::Counter {
                    outlet_slug: "demo".to_owned(),
                },
                service_mode: ServiceMode::Takeaway,
                lines: vec![LineInput {
                    key: None,
                    item_id: item.clone(),
                    qty: 1,
                    option_ids: vec![],
                    note: None,
                    seen_unit_price: None,
                }],
                menu_version: None,
            },
        )
        .await
        .unwrap();
        q.totals.total
    };
    let first = post(&app, "/api/orders", body(total)).await;
    assert_eq!(first.status(), StatusCode::CREATED, "5.3: 201 OrderCreated");
    let cookie = head(&first, "set-cookie").to_owned();
    assert!(cookie.starts_with("pm_dev="), "{cookie}");
    let created = read_json(first).await;
    assert_eq!(
        created["order_url"],
        format!("/pesanan/{}", created["public_token"].as_str().unwrap())
    );

    let pair = cookie.split(';').next().unwrap().to_owned();
    let (mut req, _) =
        TestApp::with_idempotency_key(app.json("POST", "/api/orders", body(total)), None);
    req.headers_mut()
        .insert(header::COOKIE, pair.parse().unwrap());
    let second = send(&app, req).await;
    assert!(second.status().is_success());
    assert!(
        second
            .headers()
            .get_all("set-cookie")
            .iter()
            .all(|v| !v.to_str().unwrap_or("").starts_with("pm_dev=")),
        "the device cookie is set once"
    );

    // Pages set it too, once.
    let page = get(&app, "/").await;
    assert!(head(&page, "set-cookie").starts_with("pm_dev="));
    let mut again = app.get("/");
    again
        .headers_mut()
        .insert(header::COOKIE, pair.parse().unwrap());
    let page = send(&app, again).await;
    assert!(page.headers().get("set-cookie").is_none());
}

#[tokio::test]
async fn malformed_tokens_and_slugs_are_404_never_400() {
    let app = TestApp::new().await;
    for uri in [
        "/pesanan/abc",
        "/pesanan/%FF%FE",
        "/pesanan/AAAAAAAAAAAAAAAAAAAAAA",
        "/pesanan/abc/qris.png",
        "/pesanan/abc/bill.svg",
        "/r/abc",
        "/r/%C0",
        "/q/zz",
        "/q/%FF",
        "/o/NOPE",
        "/o/%FF",
        "/api/orders/abc",
        "/api/outlets/nope/menu",
        "/api/outlets/nope/theme.css",
    ] {
        let res = get(&app, uri).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{uri}");
        assert_eq!(head(&res, "cache-control"), "no-store", "{uri}");
        if uri.starts_with("/pesanan") || uri.starts_with("/r/") || uri.starts_with("/q/") {
            assert_eq!(head(&res, "x-robots-tag"), ROBOTS, "{uri}");
        }
    }
}

// ---- C0, C1 -----------------------------------------------------------------------------------

#[tokio::test]
async fn table_menu_shows_the_table_badge_at_first_paint() {
    let app = TestApp::new().await;
    let table = app.table_token(5).await;
    let body = read_text(get(&app, &format!("/q/{table}")).await).await;
    let header_end = body.find("</header>").unwrap();
    assert!(
        body[..header_end].contains("Meja 5"),
        "badge in the server HTML"
    );
    assert!(body.contains("id=\"keranjang\""), "checkout view rendered");
    assert!(body.contains("data-sheet-item"), "item sheets rendered");
    assert!(
        body.contains("\"kind\":\"table\""),
        "table context in the island"
    );
    assert!(
        body.contains("value=\"dine_in\""),
        "a table entry offers both modes"
    );
}

#[tokio::test]
async fn counter_menu_ignores_the_meja_query() {
    let app = TestApp::new().await;
    let res = get(&app, "/o/demo?meja=5").await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = read_text(res).await;
    assert!(!body.contains("Meja 5"), "D-66: no table from the query");
    assert!(
        !body.contains("value=\"dine_in\""),
        "takeaway only (06 SEC-11)"
    );
    assert!(body.contains("Bungkus"));
}

#[tokio::test]
async fn the_cart_fragment_names_the_focusable_checkout_heading() {
    // 02 2.5: a page opened at #keranjang (C7 "Ubah Pesanan", "Pesan Ulang Menu Ini", the
    // takeaway path after a QR change) gets the browser's fragment focus. On a section that
    // cannot take focus that focus clears to the body; on the heading it lands where menu.js
    // puts it.
    let app = TestApp::new().await;
    let body = read_text(get(&app, "/o/demo").await).await;
    assert!(body.contains("<h1 class=\"text-heading-lg\" id=\"keranjang\" tabindex=\"-1\">"));
    assert!(body.contains(
        "<section class=\"checkout page-pad stack\" aria-labelledby=\"keranjang\" hidden data-checkout>"
    ));
    assert_eq!(body.matches("id=\"keranjang\"").count(), 1);
    assert!(body.contains("href=\"#keranjang\""), "the cart bar link");
}

#[tokio::test]
async fn replaced_table_qr_is_410_with_the_counter_link_only() {
    let app = TestApp::new().await;
    let old = app.table_token(5).await;
    let manager = staff(&app, Role::Manager).await;
    let tables = admin_tables::list_tables(&app.state, &manager)
        .await
        .unwrap();
    let five = tables.iter().find(|t| t.number == 5).unwrap();
    admin_tables::regenerate_table_token(&app.state, &manager, &five.id)
        .await
        .unwrap();
    let res = get(&app, &format!("/q/{old}")).await;
    assert_eq!(res.status(), StatusCode::GONE);
    assert_eq!(head(&res, "cache-control"), "no-store");
    assert_eq!(head(&res, "x-robots-tag"), ROBOTS);
    let body = read_text(res).await;
    assert!(body.contains("href=\"/o/demo\""), "counter link");
    assert!(!body.contains("href=\"/q/"), "no table picker");
    assert!(
        !body.to_lowercase().contains("pilih meja"),
        "no table picker"
    );
    assert!(body.contains("Kantin Demo"), "names the outlet");
    assert_copy_rules(&body, "410");
    let fresh = app.table_token(5).await;
    assert_eq!(
        get(&app, &format!("/q/{fresh}")).await.status(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn unknown_table_qr_is_404_with_the_outlet_list() {
    let app = TestApp::new().await;
    let res = get(&app, "/q/AAAAAAAAAAAAAAAA").await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let body = read_text(res).await;
    assert!(body.contains("href=\"/o/demo\""));
    assert!(body.contains("href=\"/riwayat\""));
}

#[tokio::test]
async fn nickname_field_is_absent_when_collection_is_off() {
    let app = TestApp::new().await;
    let table = app.table_token(2).await;
    let before = read_text(get(&app, &format!("/q/{table}")).await).await;
    assert!(before.contains("id=\"nickname\""));
    // DESIGN 4.2 and WCAG 2.5.8: the privacy link under the field is a 44 px ghost link, not a
    // 16 px caption the sticky pay bar can crowd.
    assert!(before.contains(
        "<a class=\"btn btn-ghost\" href=\"/privasi?outlet=demo\">Baca Pemberitahuan Privasi</a>"
    ));
    let owner = staff(&app, Role::Owner).await;
    let current = settings::outlet_settings(&app.state, &owner).await.unwrap();
    let patch: OutletSettingsPatch = serde_json::from_value(json!({
        "collect_nickname": false,
        "expected_updated_at": current.updated_at,
    }))
    .unwrap();
    settings::patch_outlet_settings(&app.state, &owner, patch, login_ctx())
        .await
        .unwrap();
    for uri in [format!("/q/{table}"), "/o/demo".to_owned()] {
        let body = read_text(get(&app, &uri).await).await;
        assert!(!body.contains("id=\"nickname\""), "{uri}: 06 SEC-84");
        assert!(!body.contains("name=\"nickname\""), "{uri}");
    }
}

#[tokio::test]
async fn theme_css_has_an_etag_and_answers_304() {
    let app = TestApp::new().await;
    let res = get(&app, "/api/outlets/demo/theme.css").await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(head(&res, "content-type").starts_with("text/css"));
    let etag = head(&res, "etag").to_owned();
    assert!(etag.starts_with('"'), "{etag}");
    let mut again = app.get("/api/outlets/demo/theme.css");
    again
        .headers_mut()
        .insert(header::IF_NONE_MATCH, etag.parse().unwrap());
    assert_eq!(send(&app, again).await.status(), StatusCode::NOT_MODIFIED);
}

#[tokio::test]
async fn customer_assets_are_served_under_their_surface() {
    let app = TestApp::new().await;
    let v = pos_ui::assets::asset_version();
    let css = get(&app, &format!("/assets/{v}/customer/customer.css")).await;
    assert_eq!(css.status(), StatusCode::OK);
    assert!(head(&css, "content-type").starts_with("text/css"));
    assert!(head(&css, "cache-control").contains("immutable"));
    let js = get(&app, &format!("/assets/{v}/customer/js/menu.js")).await;
    assert_eq!(head(&js, "content-type"), "text/javascript");
    let stale = get(&app, "/assets/0123456789ab/customer/js/menu.js").await;
    assert_eq!(stale.status(), StatusCode::OK);
    assert!(!head(&stale, "cache-control").contains("immutable"));
    assert_eq!(
        get(&app, &format!("/assets/{v}/customer/js/nope.js"))
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&app, &format!("/assets/{v}/ui/css/base.css"))
            .await
            .status(),
        StatusCode::NOT_FOUND,
        "pos-ui assets are mounted by pos-server, not here"
    );
    // 5.1 (CR-5.1-path, RR1-P01): a segment that is not UTF-8 is a 404 like an unknown file,
    // never axum's English text/plain 400
    for uri in [
        "/assets/x/customer/%FF".to_owned(),
        format!("/assets/{v}/customer/js/%FF.js"),
        "/assets/%FF/customer/customer.css".to_owned(),
    ] {
        let res = get(&app, &uri).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{uri}");
        assert!(
            !head(&res, "content-type").starts_with("text/plain"),
            "{uri}: no English text body"
        );
    }
}

// ---- C4 to C7 ---------------------------------------------------------------------------------

#[tokio::test]
async fn qris_order_document_and_image() {
    let app = TestApp::new().await;
    let token = place(&app, ServiceMode::DineIn, PaymentMethod::Qris, None, None).await;
    let (state, body) = state_of(&app, &token).await;
    assert_eq!(state, "qris-pending");
    assert!(body.contains(&format!("src=\"/pesanan/{token}/qris.png\"")));
    assert!(body.contains("data-countdown"));
    assert!(
        body.contains("data-view=\"track\""),
        "C6 kept hidden for the in-place switch"
    );
    assert_copy_rules(&body, "qris-pending");
    let png = get(&app, &format!("/pesanan/{token}/qris.png")).await;
    assert_eq!(png.status(), StatusCode::OK);
    assert_eq!(head(&png, "content-type"), "image/png");
    assert_eq!(head(&png, "cache-control"), "no-store");
    assert_eq!(head(&png, "x-robots-tag"), ROBOTS);
    assert_eq!(head(&png, "x-content-type-options"), "nosniff");

    // C-08: one check per 5 s.
    let check = post_bare(&app, &format!("/api/orders/{token}/check")).await;
    assert_eq!(check.status(), StatusCode::OK);
    assert_eq!(read_json(check).await["public_token"], token.as_str());
    let again = post_bare(&app, &format!("/api/orders/{token}/check")).await;
    assert_eq!(again.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        read_json(again).await["error"]["code"],
        "PAYMENT_CHECK_TOO_SOON"
    );

    // The simulator showed its QR, so a failure now is C7 final-payment-failed: no claim
    // about the balance (10.0 honesty rule), the small print, retry and cash on the order.
    payments::demo_fail(&app.state, &token).await.unwrap();
    let (state, body) = state_of(&app, &token).await;
    assert_eq!(state, "final-payment-failed");
    assert!(body.contains(
        "<h1 class=\"text-heading-lg\" id=\"final-title\" tabindex=\"-1\">Pembayaran gagal</h1>"
    ));
    assert!(
        body.contains("<title>Pembayaran gagal \u{b7} "),
        "a title of its own"
    );
    assert!(body.contains("Saldo terpotong padahal gagal?"));
    assert!(
        !body.contains("belum ada saldo terpotong"),
        "C-07 only before a QR"
    );
    assert!(body.contains("data-action=\"retry-qris\""));
    assert!(body.contains("data-action=\"to-cash\""));
    assert_copy_rules(&body, "final-payment-failed");
    let retry = post(
        &app,
        &format!("/api/orders/{token}/payment"),
        json!({ "method": "qris" }),
    )
    .await;
    assert_eq!(retry.status(), StatusCode::OK);
    assert_eq!(state_of(&app, &token).await.0, "qris-pending");
}

#[tokio::test]
async fn cash_bill_document_and_svg() {
    let app = TestApp::new().await;
    let token = place(&app, ServiceMode::Takeaway, PaymentMethod::Cash, None, None).await;
    let (state, body) = state_of(&app, &token).await;
    assert_eq!(state, "cash-pending");
    let snap = ordering::order_snapshot(&app.state, &token).await.unwrap();
    let bill = snap.bill.unwrap();
    assert!(body.contains(&bill.display_code), "bill code on the page");
    assert!(body.contains("Kode tagihan"), "spelled for screen readers");
    let svg = get(&app, &format!("/pesanan/{token}/bill.svg")).await;
    assert_eq!(svg.status(), StatusCode::OK);
    assert_eq!(head(&svg, "content-type"), "image/svg+xml");
    assert_eq!(head(&svg, "content-security-policy"), "default-src 'none'");
    assert_eq!(head(&svg, "x-robots-tag"), ROBOTS);
    assert!(read_text(svg).await.starts_with("<svg"));
    let qris = get(&app, &format!("/pesanan/{token}/qris.png")).await;
    assert_eq!(
        qris.status(),
        StatusCode::NOT_FOUND,
        "no QRIS charge on a cash bill"
    );

    let receipt = get(&app, &format!("/r/{token}")).await;
    assert_eq!(
        receipt.status(),
        StatusCode::SEE_OTHER,
        "unpaid: no receipt yet"
    );
    assert_eq!(head(&receipt, "location"), format!("/pesanan/{token}"));
    assert_eq!(head(&receipt, "cache-control"), "no-store");

    let cancel = post_bare(&app, &format!("/api/orders/{token}/cancel")).await;
    assert!(cancel.status().is_success(), "{}", cancel.status());
    let (state, body) = state_of(&app, &token).await;
    assert_eq!(state, "final-cancelled");
    assert!(
        body.contains("data-action=\"restore\""),
        "C7 recovery without retyping"
    );
    assert_copy_rules(&body, "final-cancelled");
}

#[tokio::test]
async fn tracking_follows_the_kitchen_and_the_receipt_has_no_personal_data() {
    let app = TestApp::new().await;
    let token = place(
        &app,
        ServiceMode::DineIn,
        PaymentMethod::Qris,
        Some(NICK),
        Some(NOTE),
    )
    .await;
    let code = pay(&app, &token, PaymentMethod::Qris).await;
    let (state, body) = state_of(&app, &token).await;
    assert_eq!(state, "tracking-queued");
    assert!(body.contains(&code), "hero queue code");
    assert!(
        body.contains(NICK),
        "the token holder sees the nickname (atas nama)"
    );
    assert!(body.contains("data-forget"), "Hapus Nama dari Pesanan Ini");

    step(&app, &code, OrderStatus::Queued, OrderStatus::Preparing).await;
    assert_eq!(state_of(&app, &token).await.0, "tracking-preparing");
    step(&app, &code, OrderStatus::Preparing, OrderStatus::Ready).await;
    let (state, body) = state_of(&app, &token).await;
    assert_eq!(state, "tracking-ready");
    assert!(body.contains("idb-hero is-ready"));
    step(&app, &code, OrderStatus::Ready, OrderStatus::Completed).await;
    assert_eq!(state_of(&app, &token).await.0, "tracking-completed");

    let receipt = get(&app, &format!("/r/{token}")).await;
    assert_eq!(receipt.status(), StatusCode::OK);
    assert_eq!(head(&receipt, "x-robots-tag"), ROBOTS);
    let body = read_text(receipt).await;
    assert!(
        !body.contains(NICK),
        "06 SEC-83: no nickname on the receipt"
    );
    assert!(!body.contains(NOTE), "06 SEC-83: no notes on the receipt");
    assert!(body.contains(&code));
    assert_copy_rules(&body, "receipt");

    let forget = post_bare(&app, &format!("/api/orders/{token}/forget-name")).await;
    assert_eq!(forget.status(), StatusCode::OK);
    assert!(read_json(forget).await["nickname"].is_null());
    assert!(!state_of(&app, &token).await.1.contains(NICK));
}

#[tokio::test]
async fn expired_and_voided_orders_reach_their_final_views() {
    let app = TestApp::new().await;
    let qris = place(&app, ServiceMode::Takeaway, PaymentMethod::Qris, None, None).await;
    let cash = place(&app, ServiceMode::Takeaway, PaymentMethod::Cash, None, None).await;
    app.advance(31 * 60_000);
    app.run_jobs().await;
    let (state, body) = state_of(&app, &qris).await;
    assert_eq!(state, "final-qris-expired");
    assert_copy_rules(&body, "final-qris-expired");
    assert!(body.contains("data-method=\"qris\"") || body.contains("data-method=\"cash\""));
    assert_eq!(state_of(&app, &cash).await.0, "final-cash-expired");

    let paid = place(&app, ServiceMode::Takeaway, PaymentMethod::Cash, None, None).await;
    let code = pay(&app, &paid, PaymentMethod::Cash).await;
    let owner = staff(&app, Role::Owner).await;
    let dapur = staff(&app, Role::Kitchen).await;
    let t = ticket(&app, &dapur, &code).await;
    let req = VoidRequest {
        reason: Some("Salah input pesanan".to_owned()),
        approver_staff_id: None,
        step_up_pin: Some(OWNER_PIN.to_owned()),
        refund: Some(RefundMethod::CashReturned),
    };
    let path = format!("/api/admin/orders/{}/void", t.order_id.as_str());
    refunds::void_order(
        &app.state,
        &owner,
        &t.order_id,
        req,
        login_ctx(),
        &idem(&path),
    )
    .await
    .unwrap();
    let (state, body) = state_of(&app, &paid).await;
    assert_eq!(state, "final-voided");
    assert!(
        body.contains("Salah input pesanan"),
        "the void reason is shown"
    );
    let receipt = read_text(get(&app, &format!("/r/{paid}")).await).await;
    assert!(receipt.contains("Dibatalkan oleh outlet setelah dibayar."));
}

#[tokio::test]
async fn reorder_and_payment_switch_answer_through_the_routes() {
    let app = TestApp::new().await;
    let token = place(&app, ServiceMode::Takeaway, PaymentMethod::Qris, None, None).await;
    let switched = post(
        &app,
        &format!("/api/orders/{token}/payment"),
        json!({ "method": "cash" }),
    )
    .await;
    assert_eq!(switched.status(), StatusCode::OK);
    assert_eq!(state_of(&app, &token).await.0, "cash-pending");
    let cancel = post_bare(&app, &format!("/api/orders/{token}/cancel")).await;
    assert!(cancel.status().is_success());
    let again = post(
        &app,
        &format!("/api/orders/{token}/reorder"),
        json!({ "payment_method": "cash" }),
    )
    .await;
    assert_eq!(again.status(), StatusCode::CREATED, "5.3: reorder creates");
    let created = read_json(again).await;
    let fresh = created["public_token"].as_str().unwrap();
    assert_ne!(fresh, token);
    assert_eq!(state_of(&app, fresh).await.0, "cash-pending");
}

#[tokio::test]
async fn an_order_from_a_replaced_table_qr_never_reaches_the_new_qr() {
    // 06 SEC-04 and SEC-11 (pos-core round 2): once the table's QR is regenerated, the C7 page of
    // an older order of that table links to the counter menu only ("Lihat Menu", "Ubah Pesanan"
    // through `menu_url`), its reorder answers 410 TABLE_QR_REVOKED, and the island carries the
    // takeaway action order.js offers for it and a retry text that promises nothing it cannot
    // know (no answer: the new order may exist).
    let app = TestApp::new().await;
    let token = place(&app, ServiceMode::DineIn, PaymentMethod::Cash, None, None).await;
    assert!(
        post_bare(&app, &format!("/api/orders/{token}/cancel"))
            .await
            .status()
            .is_success()
    );
    let old_qr = app.table_token(3).await;
    let (state, before) = state_of(&app, &token).await;
    assert_eq!(state, "final-cancelled");
    assert!(
        before.contains(&format!("\"menu_url\":\"/q/{old_qr}\"")),
        "before: the table menu"
    );
    let manager = staff(&app, Role::Manager).await;
    let tables = admin_tables::list_tables(&app.state, &manager)
        .await
        .unwrap();
    let three = tables.iter().find(|t| t.number == 3).unwrap();
    admin_tables::regenerate_table_token(&app.state, &manager, &three.id)
        .await
        .unwrap();
    let fresh = app.table_token(3).await;
    assert_ne!(fresh, old_qr);
    let (_, after) = state_of(&app, &token).await;
    assert!(
        !after.contains(&fresh),
        "the new QR never reaches an old order"
    );
    assert!(!after.contains("/q/"), "no table menu link at all");
    assert!(after.contains("\"menu_url\":\"/o/demo\""));
    assert!(
        after.contains("href=\"/o/demo\""),
        "Lihat Menu: the counter menu"
    );
    assert!(after.contains("\"takeaway\":\"Pesan Bungkus di Konter\""));
    assert!(after.contains("\"retry_error\":\"Pesanan baru belum terkonfirmasi"));
    assert!(!after.contains("belum terbuat"), "no claim about the order");
    assert_copy_rules(&after, "C7 after a QR change");
    let again = post(
        &app,
        &format!("/api/orders/{token}/reorder"),
        json!({ "payment_method": "cash" }),
    )
    .await;
    assert_eq!(again.status(), StatusCode::GONE);
    assert_eq!(read_json(again).await["error"]["code"], "TABLE_QR_REVOKED");
}

#[tokio::test]
async fn demo_endpoints_are_404_outside_demo() {
    // Without POS_DEMO the simulator offers no QRIS at all; the routes still answer 404 for a
    // real order token (06 SEC-25), and the order stays unpaid.
    let app = TestApp::fixture().await;
    let token = place(&app, ServiceMode::Takeaway, PaymentMethod::Cash, None, None).await;
    for action in ["settle", "fail"] {
        let res = post_bare(&app, &format!("/api/demo/orders/{token}/{action}")).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{action}");
    }
    let (state, body) = state_of(&app, &token).await;
    assert_eq!(state, "cash-pending");
    assert!(
        !body.contains("data-action=\"demo-settle\""),
        "no demo panel outside demo"
    );

    let demo = TestApp::new().await;
    let token = place(
        &demo,
        ServiceMode::Takeaway,
        PaymentMethod::Qris,
        None,
        None,
    )
    .await;
    assert!(
        state_of(&demo, &token)
            .await
            .1
            .contains("data-action=\"demo-settle\"")
    );
    let res = post_bare(&demo, &format!("/api/demo/orders/{token}/settle")).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(state_of(&demo, &token).await.0, "tracking-queued");
}

// ---- C8 to C10 --------------------------------------------------------------------------------

#[tokio::test]
async fn privacy_page_names_the_outlet_and_the_gateway() {
    let app = TestApp::new().await;
    let body = read_text(get(&app, "/privasi?outlet=demo").await).await;
    assert!(body.contains("Kantin Demo"));
    assert!(
        body.contains(
            "Midtrans hanya menerima nomor referensi pembayaran dan jumlah yang dibayar."
        )
    );
    assert!(
        body.contains("Kasir Kantin Demo"),
        "the outlet's privacy contact"
    );
    let generic = read_text(get(&app, "/privasi").await).await;
    assert!(generic.contains("outlet tempat kamu memesan"));
    assert_copy_rules(&generic, "privacy");
}

#[tokio::test]
async fn history_and_offline_shells_carry_no_order_data() {
    let app = TestApp::new().await;
    let _ = place(
        &app,
        ServiceMode::Takeaway,
        PaymentMethod::Cash,
        Some(NICK),
        None,
    )
    .await;
    for uri in ["/riwayat", "/offline"] {
        let body = read_text(get(&app, uri).await).await;
        assert!(!body.contains(NICK), "{uri}");
        assert!(
            !body.contains("/pesanan/"),
            "{uri}: entries come from this device only"
        );
        assert!(
            body.contains("<template"),
            "{uri}: rows are cloned from templates"
        );
    }
}

#[tokio::test]
async fn landing_lists_the_counter_menus() {
    let app = TestApp::new().await;
    let body = read_text(get(&app, "/").await).await;
    assert!(body.contains("href=\"/o/demo\""));
    // "Masuk Staf" is a 44 px target (10.0, DESIGN 4.2; F-A11Y-04), not a bare text link.
    assert!(body.contains("<a class=\"btn btn-ghost\" href=\"/staff/login\">Masuk Staf</a>"));
    assert!(body.contains("name=\"description\""));
}

// ---- 4.5 throttles, 4.6 idempotency, 5.1 JSON-only bodies, 6.3 streams --------------------------

/// A well-formed order token no order has (22 characters of the token alphabet).
fn unknown_token(n: usize) -> String {
    format!("ZqUnknownProbeToken{n:03}")
}

#[tokio::test]
async fn every_token_route_runs_under_the_probe_throttle() {
    let app = TestApp::new().await;
    let order = place(&app, ServiceMode::Takeaway, PaymentMethod::Cash, None, None).await;
    let table = app.table_token(5).await;
    assert_eq!(
        get(&app, &format!("/pesanan/{order}")).await.status(),
        StatusCode::OK
    );
    // 06 SEC-02: unknown tokens from one address until TokenProbe blocks it.
    let mut blocked = None;
    for n in 0..40 {
        let res = get(&app, &format!("/pesanan/{}", unknown_token(n))).await;
        if res.status() == StatusCode::TOO_MANY_REQUESTS {
            blocked = Some(res);
            break;
        }
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    }
    let res = blocked.expect("TokenProbe answers 429 within 40 misses");
    assert!(
        head(&res, "retry-after")
            .parse::<u64>()
            .is_ok_and(|s| s > 0)
    );
    assert_eq!(head(&res, "cache-control"), "no-store");
    assert!(
        head(&res, "content-type").starts_with("text/html"),
        "a page, not JSON"
    );
    let page = read_text(res).await;
    assert!(page.contains("data-recovery=\"RATE_LIMITED\""));
    assert!(page.contains(
        "<h1 class=\"text-heading-lg\">Terlalu banyak percobaan dalam waktu singkat</h1>"
    ));
    assert!(page.contains("<meta name=\"robots\" content=\"noindex\">"));
    assert!(page.contains("Muat Ulang Halaman"), "a retry may help");
    let api = get(&app, &format!("/api/orders/{}", unknown_token(99))).await;
    assert_eq!(api.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(read_json(api).await["error"]["code"], "RATE_LIMITED");
    // While blocked, each token route answers 429 before its service runs, known token or not:
    // a route outside `token_route` would answer 200, 303 or 404 here.
    let gets = [
        format!("/pesanan/{order}"),
        format!("/pesanan/{order}/qris.png"),
        format!("/pesanan/{order}/bill.svg"),
        format!("/r/{order}"),
        format!("/q/{table}"),
        format!("/api/orders/{order}"),
        format!("/api/orders/{order}/events"),
        format!("/api/outlets/demo/menu?table_token={table}"),
    ];
    for uri in &gets {
        let res = get(&app, uri).await;
        assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS, "{uri}");
        assert!(!head(&res, "retry-after").is_empty(), "{uri}");
    }
    for action in ["check", "extend", "cancel", "forget-name"] {
        let res = post_bare(&app, &format!("/api/orders/{order}/{action}")).await;
        assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS, "{action}");
    }
    for action in ["settle", "fail"] {
        let res = post_bare(&app, &format!("/api/demo/orders/{order}/{action}")).await;
        assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS, "demo {action}");
    }
    let posts = [
        (
            format!("/api/orders/{order}/payment"),
            json!({ "method": "qris" }),
        ),
        (
            format!("/api/orders/{order}/reorder"),
            json!({ "payment_method": "cash" }),
        ),
    ];
    for (uri, body) in posts {
        let res = post(&app, &uri, body).await;
        assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS, "{uri}");
    }
    let item = app.item_id("Air Mineral").await;
    let table_order = json!({
        "context": { "kind": "table", "table_token": table },
        "service_mode": "dine_in",
        "payment_method": "cash",
        "lines": [{ "item_id": item.as_str(), "qty": 1 }],
        "expected_total": 1,
    });
    let table_quote = json!({
        "context": { "kind": "table", "table_token": table },
        "service_mode": "dine_in",
        "lines": [{ "item_id": item.as_str(), "qty": 1 }],
    });
    let quote = send(&app, app.json("POST", "/api/orders/quote", table_quote)).await;
    assert_eq!(
        quote.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "quote with a table"
    );
    let create = post(&app, "/api/orders", table_order).await;
    assert_eq!(
        create.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "order with a table"
    );
    // Routes without a token stay open for the same address.
    for uri in ["/o/demo", "/riwayat", "/"] {
        assert_eq!(get(&app, uri).await.status(), StatusCode::OK, "{uri}");
    }
    app.shutdown();
}

#[tokio::test]
async fn status_batch_has_its_own_bucket() {
    let app = TestApp::new().await;
    let order = place(&app, ServiceMode::Takeaway, PaymentMethod::Cash, None, None).await;
    let tokens: Vec<String> = (0..29).map(unknown_token).chain([order.clone()]).collect();
    // 4.5 StatusBatch: burst 10 per address, then 429 with Retry-After.
    for n in 0..10 {
        let res = send(
            &app,
            app.json("POST", "/api/orders/status", json!({ "tokens": tokens })),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK, "batch {n}");
    }
    let res = send(
        &app,
        app.json("POST", "/api/orders/status", json!({ "tokens": [order] })),
    )
    .await;
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(
        head(&res, "retry-after")
            .parse::<u64>()
            .is_ok_and(|s| s > 0)
    );
    // The 290 unknown tokens above were batch entries, not TokenProbe misses.
    assert_eq!(
        get(&app, &format!("/pesanan/{order}")).await.status(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn order_creation_is_idempotent_and_json_only() {
    let app = TestApp::new().await;
    let item = app.item_id("Air Mineral").await;
    let total = read_json(
        send(
            &app,
            app.json(
                "POST",
                "/api/orders/quote",
                json!({
                    "context": { "kind": "counter", "outlet_slug": "demo" },
                    "service_mode": "takeaway",
                    "lines": [{ "item_id": item.as_str(), "qty": 1 }],
                }),
            ),
        )
        .await,
    )
    .await["totals"]["total"]
        .as_i64()
        .unwrap();
    let body = |qty: i64| {
        json!({
            "context": { "kind": "counter", "outlet_slug": "demo" },
            "service_mode": "takeaway",
            "payment_method": "cash",
            "lines": [{ "item_id": item.as_str(), "qty": qty }],
            "expected_total": total * qty,
        })
    };
    let key = "customer-route-idempotency-0001";
    let keyed =
        |b: Value| TestApp::with_idempotency_key(app.json("POST", "/api/orders", b), Some(key)).0;
    let first = send(&app, keyed(body(1))).await;
    assert_eq!(first.status(), StatusCode::CREATED);
    assert!(first.headers().get("idempotency-replayed").is_none());
    let token = read_json(first).await["public_token"]
        .as_str()
        .unwrap()
        .to_owned();
    // 4.6: the same key and body replays the first answer; nothing new is created.
    let replay = send(&app, keyed(body(1))).await;
    assert_eq!(replay.status(), StatusCode::CREATED);
    assert_eq!(head(&replay, "idempotency-replayed"), "true");
    assert_eq!(read_json(replay).await["public_token"], token.as_str());
    // The same key with another body is refused, and so is a request without a key.
    let reused = send(&app, keyed(body(2))).await;
    assert_eq!(reused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        read_json(reused).await["error"]["code"],
        "IDEMPOTENCY_KEY_REUSED"
    );
    let unkeyed = send(&app, app.json("POST", "/api/orders", body(1))).await;
    assert_eq!(unkeyed.status(), StatusCode::BAD_REQUEST);
    // 5.1: only application/json bodies reach a service (no cross-site form or text POST).
    let quote_body = json!({
        "context": { "kind": "counter", "outlet_slug": "demo" },
        "service_mode": "takeaway",
        "lines": [{ "item_id": item.as_str(), "qty": 1 }],
    });
    for ctype in ["text/plain", "application/x-www-form-urlencoded"] {
        let mut req = app.json("POST", "/api/orders/quote", quote_body.clone());
        req.headers_mut()
            .insert(header::CONTENT_TYPE, ctype.parse().unwrap());
        let res = send(&app, req).await;
        assert_eq!(res.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE, "{ctype}");
    }
}

#[tokio::test]
async fn extend_opens_in_the_last_five_minutes_of_a_bill() {
    let app = TestApp::new().await;
    let token = place(&app, ServiceMode::Takeaway, PaymentMethod::Cash, None, None).await;
    let early = post_bare(&app, &format!("/api/orders/{token}/extend")).await;
    assert_eq!(early.status(), StatusCode::CONFLICT);
    assert_eq!(
        read_json(early).await["error"]["code"],
        "EXTEND_NOT_ALLOWED"
    );
    let before = ordering::order_snapshot(&app.state, &token)
        .await
        .unwrap()
        .bill
        .unwrap();
    app.advance(before.expires_at - app.state.now_ms() - 4 * 60_000);
    let extended = post_bare(&app, &format!("/api/orders/{token}/extend")).await;
    assert_eq!(extended.status(), StatusCode::OK);
    let after = read_json(extended).await;
    assert!(after["bill"]["expires_at"].as_i64().unwrap() > before.expires_at);
    assert_eq!(state_of(&app, &token).await.0, "cash-pending");
}

#[tokio::test]
async fn order_streams_answer_with_stream_headers_and_a_per_token_cap() {
    let app = TestApp::new().await;
    let token = place(&app, ServiceMode::Takeaway, PaymentMethod::Cash, None, None).await;
    let uri = format!("/api/orders/{token}/events");
    let mut open = Vec::new();
    for n in 0..5 {
        let res = get(&app, &uri).await;
        assert_eq!(res.status(), StatusCode::OK, "stream {n}");
        assert!(head(&res, "content-type").starts_with("text/event-stream"));
        assert_eq!(head(&res, "cache-control"), "no-store");
        assert_eq!(head(&res, "x-accel-buffering"), "no");
        open.push(res);
    }
    // 6.3: a sixth open stream on one token is refused.
    let sixth = get(&app, &uri).await;
    assert_eq!(sixth.status(), StatusCode::TOO_MANY_REQUESTS);
    drop(open);
    app.shutdown();
}

#[tokio::test]
async fn demo_mode_shows_the_demo_banner_on_bare_pages() {
    let app = TestApp::new().await;
    for uri in [
        "/",
        "/riwayat",
        "/offline",
        "/privasi",
        "/q/AAAAAAAAAAAAAAAA",
    ] {
        let body = read_text(get(&app, uri).await).await;
        assert!(body.contains("data-demo-banner"), "{uri}: C-26 (06 SEC-25)");
        let main = body.split("<main").nth(1).unwrap_or_default();
        assert!(main.contains("data-demo-banner"), "{uri}: inside <main>");
    }
    let real = TestApp::fixture().await;
    for uri in ["/", "/riwayat", "/offline", "/privasi"] {
        let body = read_text(get(&real, uri).await).await;
        assert!(
            !body.contains("data-demo-banner"),
            "{uri}: no banner outside demo"
        );
    }
}

#[tokio::test]
async fn unknown_outlet_is_a_404_page_with_its_heading_and_the_outlet_list() {
    let app = TestApp::new().await;
    let res = get(&app, "/o/tidak-ada").await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(head(&res, "cache-control"), "no-store");
    assert!(
        res.headers().get("x-robots-tag").is_none(),
        "not a token page"
    );
    let body = read_text(res).await;
    assert!(body.contains("data-recovery=\"OUTLET_NOT_FOUND\""));
    assert!(body.contains("<h1 class=\"text-heading-lg\">Outlet tidak ditemukan</h1>"));
    assert!(
        body.contains("href=\"/o/demo\""),
        "the counter menus to choose from"
    );
    assert_copy_rules(&body, "/o/tidak-ada");
}

#[tokio::test]
async fn order_pages_render_the_offline_lines_hidden_by_class() {
    let app = TestApp::new().await;
    let qris = place(&app, ServiceMode::Takeaway, PaymentMethod::Qris, None, None).await;
    let (_, body) = state_of(&app, &qris).await;
    assert!(body.contains("Koneksi terputus.</p>"), "02 c4.offline");
    // AC-C4-09: the check's name is its label alone; offline order.js points its
    // aria-describedby at the visible reason, which is display none online, so the server
    // never renders the button described as blocked.
    assert!(body.contains(
        "<span class=\"btn-label\">Cek Status Pembayaran</span></button><p class=\"text-caption when-offline when-down\" id=\"check-why\">Cek status butuh internet.</p>"
    ));
    assert!(!body.contains("aria-describedby=\"check-why\""));
    assert!(
        !body.contains("sr-only when-offline"),
        "R2-05: no hidden name part"
    );
    // 10.0 honesty rule: the island carries the C-06 wording order.js shows for a failed QRIS
    // action once a QR may have been shown.
    assert!(body.contains("\"qris_down\":\"QRIS belum bisa dibuat. Pesanan belum masuk dapur. Kalau saldomu sempat terpotong"));
    let cash = place(&app, ServiceMode::Takeaway, PaymentMethod::Cash, None, None).await;
    let (_, body) = state_of(&app, &cash).await;
    assert!(
        body.contains("Kode tagihan tetap bisa ditunjukkan ke kasir."),
        "02 c5.offline"
    );
    assert!(
        body.contains("<p class=\"text-caption when-offline when-down\">Sinyal lemah?"),
        "02 c5.screenshot_tip: offline and reconnecting only"
    );
    let menu = read_text(get(&app, "/o/demo").await).await;
    assert!(
        menu.contains("<div class=\"when-offline\" data-banner=\"offline\">"),
        "02 c1.offline"
    );
    assert!(
        menu.contains("\"offline\":\"Kamu sedang offline. Kamu masih bisa melihat menu"),
        "menu.js announces c1.offline (WCAG 4.1.3)"
    );
    assert!(
        menu.contains("data-action=\"cat\""),
        "chips mark themselves when tapped"
    );
}

#[tokio::test]
async fn unknown_order_and_receipt_are_recovery_pages_with_their_heading() {
    let app = TestApp::new().await;
    for uri in [
        "/pesanan/ZZZZZZZZZZZZZZZZZZZZZZ",
        "/r/ZZZZZZZZZZZZZZZZZZZZZZ",
        "/pesanan/short",
    ] {
        let res = get(&app, uri).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{uri}");
        assert_eq!(head(&res, "cache-control"), "no-store", "{uri}");
        assert_eq!(head(&res, "x-robots-tag"), ROBOTS, "{uri}");
        let body = read_text(res).await;
        // 10.0: one h1 per view, from the catalogue text; 5.3 and 06 SEC-05: a token page also
        // says noindex in a meta tag; 06 SEC-25: the demo banner inside <main>.
        assert!(body.contains("data-recovery=\"ORDER_NOT_FOUND\""), "{uri}");
        assert_eq!(body.matches("<h1").count(), 1, "{uri}");
        assert!(
            body.contains("<h1 class=\"text-heading-lg\">Pesanan tidak ditemukan</h1>"),
            "{uri}"
        );
        assert!(
            body.contains("<meta name=\"robots\" content=\"noindex\">"),
            "{uri}"
        );
        let main = body.split("<main").nth(1).unwrap_or_default();
        assert!(
            main.contains("data-demo-banner"),
            "{uri}: C-26 inside <main>"
        );
        assert!(
            body.contains("href=\"/riwayat\""),
            "{uri}: Lihat Pesanan Saya"
        );
        assert!(!body.contains("Muat Ulang Halaman"), "{uri}: not retryable");
        assert_copy_rules(&body, uri);
    }
    let real = TestApp::fixture().await;
    let body = read_text(get(&real, "/pesanan/ZZZZZZZZZZZZZZZZZZZZZZ").await).await;
    assert!(!body.contains("data-demo-banner"), "no banner outside demo");
}

#[tokio::test]
async fn a_pending_cart_locks_the_lines_but_keeps_the_pay_bar_live() {
    let app = TestApp::new().await;
    let body = read_text(get(&app, "/o/demo").await).await;
    // 02 C3 "Pending order exists": menu.js disables the data-lock fieldset (lines and choices
    // stay in the accessibility tree), and the pay bar after it carries the one primary button.
    assert!(body.contains("<fieldset class=\"fieldset stack\" role=\"none\" data-lock>"));
    assert!(
        body.contains("</section></fieldset><div class=\"checkout-bar\">"),
        "the pay bar sits outside the locked fieldset"
    );
    assert!(!body.contains(" inert"), "nothing in the checkout is inert");
    assert!(
        body.contains("data-cart-lines></ul><a class=\"btn btn-ghost\" href=\"#menu\" data-action=\"close-cart\">"),
        "Tambah Menu Lain is the lock's own link (menu.js hides it while an order waits)"
    );
    let pending = body
        .split("data-pending hidden>")
        .nth(1)
        .and_then(|rest| rest.split("data-cart-empty").next())
        .expect("the pending banner");
    assert!(!pending.contains("btn-primary"), "no second primary button");
    assert!(body.contains("\"cta_resume\":\"Lanjutkan Pembayaran\""));
}

#[tokio::test]
async fn token_probe_preserves_order_owner_on_shared_nat_while_blocking_probers() {
    let app = TestApp::new().await;
    let item = app.item_id("Air Mineral").await;
    let table = app.table_token(5).await;
    let quote_body = json!({
        "context": { "kind": "table", "table_token": table },
        "service_mode": "dine_in",
        "lines": [{ "item_id": item.as_str(), "qty": 1 }],
    });
    let quoted =
        read_json(send(&app, app.json("POST", "/api/orders/quote", quote_body)).await).await;
    let total = quoted["totals"]["total"].as_i64().unwrap();
    let create_res = post(
        &app,
        "/api/orders",
        json!({
            "context": { "kind": "table", "table_token": table },
            "service_mode": "dine_in",
            "payment_method": "cash",
            "lines": [{ "item_id": item.as_str(), "qty": 1 }],
            "expected_total": total,
        }),
    )
    .await;
    assert_eq!(create_res.status(), StatusCode::CREATED);
    let owner_cookie = head(&create_res, "set-cookie")
        .split(';')
        .next()
        .expect("pm_dev cookie")
        .to_owned();
    let created = read_json(create_res).await;
    let order = created["public_token"].as_str().unwrap().to_owned();

    // Another device on the same shared Wi-Fi NAT triggers the IP TokenProbe block.
    let mut blocked = false;
    for n in 0..40 {
        let res = get(&app, &format!("/pesanan/BADTOKEN{:014}", n)).await;
        if res.status() == StatusCode::TOO_MANY_REQUESTS {
            blocked = true;
            break;
        }
    }
    assert!(blocked, "IP TokenProbe block must still trigger");

    // Anonymous requests (and wrong device cookies) on the same IP remain blocked (06 SEC-02).
    assert_eq!(
        get(&app, &format!("/pesanan/{order}")).await.status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    let mut wrong_dev_req = app.get(&format!("/api/orders/{order}"));
    wrong_dev_req.headers_mut().insert(
        header::COOKIE,
        "pm_dev=AAAAAAAAAAAAAAAAAAAAAA".parse().unwrap(),
    );
    assert_eq!(
        send(&app, wrong_dev_req).await.status(),
        StatusCode::TOO_MANY_REQUESTS
    );

    // The legitimate owner presenting their matching pm_dev cookie keeps tracking their own order.
    let mut owner_page = app.get(&format!("/pesanan/{order}"));
    owner_page
        .headers_mut()
        .insert(header::COOKIE, owner_cookie.parse().unwrap());
    assert_eq!(send(&app, owner_page).await.status(), StatusCode::OK);
    let mut owner_api = app.get(&format!("/api/orders/{order}"));
    owner_api
        .headers_mut()
        .insert(header::COOKIE, owner_cookie.parse().unwrap());
    assert_eq!(send(&app, owner_api).await.status(), StatusCode::OK);

    // If the owner device itself probes unknown tokens past the limit, its device is blocked too.
    app.state.limiter.reset();
    let mut dev_blocked = false;
    for n in 0..40 {
        let mut req = app.get(&format!("/pesanan/OWNBAD{:016}", n));
        req.headers_mut()
            .insert(header::COOKIE, owner_cookie.parse().unwrap());
        if send(&app, req).await.status() == StatusCode::TOO_MANY_REQUESTS {
            dev_blocked = true;
            break;
        }
    }
    assert!(
        dev_blocked,
        "probing with a pm_dev cookie must block that device"
    );
    let mut blocked_owner = app.get(&format!("/api/orders/{order}"));
    blocked_owner
        .headers_mut()
        .insert(header::COOKIE, owner_cookie.parse().unwrap());
    assert_eq!(
        send(&app, blocked_owner).await.status(),
        StatusCode::TOO_MANY_REQUESTS
    );
}
