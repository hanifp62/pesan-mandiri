//! Kasir over HTTP (S2, S3; 5.4): the page and its headers, cash bills from lookup to the
//! success-panel QR, the wrong-QR answers, counter orders in cash and with QRIS on the cashier
//! screen ("Terima Tunai Saja", cancel, demo settlement, the PNG) and the alerts endpoint.

use axum::http::StatusCode;
use pos_core::api::{CreateOrderRequest, LineInput, OrderContextInput, OrderCreated};
use pos_core::auth::token_hash;
use pos_core::http::{Idempotency, Idempotent};
use pos_core::repo::payment_events::NewPaymentEvent;
use pos_core::services::ordering::{CustomerCtx, place_order};
use pos_core::testing::{TEST_ORIGIN, TestApp, TestSession};
use pos_core::{OrderId, PaymentMethod, Provider, Role, ServiceMode};
use serde_json::{Value, json};

use crate::support::{api, api_idem, assert_error, get, header_of, island, json_of, send, text_of};

/// Percent-encodes a scanner input for the lookup path.
fn encode(raw: &str) -> String {
    raw.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// A customer order of one "Air Mineral" (Rp4.000): from table 5 when `table`, else the counter
/// QR (takeaway).
async fn customer_order(app: &TestApp, method: PaymentMethod, table: bool) -> OrderCreated {
    let air = app.item_id("Air Mineral").await;
    let (context, service_mode) = if table {
        (
            OrderContextInput::Table {
                table_token: app.table_token(5).await,
            },
            ServiceMode::DineIn,
        )
    } else {
        (
            OrderContextInput::Counter {
                outlet_slug: app.outlet_slug().to_owned(),
            },
            ServiceMode::Takeaway,
        )
    };
    let req = CreateOrderRequest {
        context,
        service_mode,
        nickname: Some("Budi".to_owned()),
        payment_method: method,
        lines: vec![LineInput {
            key: None,
            item_id: air,
            qty: 1,
            option_ids: vec![],
            note: None,
            seen_unit_price: None,
        }],
        menu_version: None,
        expected_total: 4_000,
    };
    let unique = OrderId::generate().to_string();
    let ctx = CustomerCtx {
        client_ip: std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 1, 2, 3)),
        device_hash: Some(token_hash(&unique)),
    };
    let idem = Idempotency {
        key: unique.clone(),
        request_hash: token_hash(&format!("order {unique}")),
    };
    match place_order(&app.state, req, ctx, &idem).await.unwrap() {
        Idempotent::Fresh { body, .. } => body,
        Idempotent::Replayed { .. } => panic!("a new key never replays"),
    }
}

/// The bill detail of a scanned or typed input.
async fn lookup(app: &TestApp, s: &TestSession, input: &str) -> (StatusCode, Value) {
    json_of(
        send(
            app,
            get(app, s, &format!("/api/staff/bills/{}", encode(input))),
        )
        .await,
    )
    .await
}

#[tokio::test]
async fn the_kasir_page_renders_both_tabs_with_the_camera_allowed() {
    let app = TestApp::new().await;
    let cashier = app.login(Role::Cashier).await;
    let res = send(&app, get(&app, &cashier, "/staff/kasir")).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(header_of(&res, "cache-control"), "no-store");
    assert_eq!(header_of(&res, "x-robots-tag"), "noindex, nofollow");
    assert!(
        header_of(&res, "permissions-policy").contains("camera=(self)"),
        "{}",
        header_of(&res, "permissions-policy")
    );
    let (_, html) = text_of(res).await;
    assert!(html.contains("id=\"ks-tab-tagihan\""));
    assert!(html.contains("id=\"ks-tab-bungkus\""));
    assert!(html.contains("id=\"ks-code\""), "the scanner field");
    assert!(html.contains("Cari Tagihan"));
    assert!(html.contains("Konfirmasi Tunai"));
    assert!(html.contains("/assets/000000000000/staff/js/kasir.js"));
    assert!(html.contains("/assets/000000000000/staff/staff.css"));
    assert!(
        !html.contains(concat!("sty", "le=")),
        "no inline style (CSP)"
    );
    assert!(!html.contains("\u{2014}") && !html.contains("\u{2013}"));
    assert!(!html.contains("Kode Bayar"));
    let data = island(&html, "kasir-data");
    assert_eq!(data["tab"], "tagihan");
    assert_eq!(data["role"], "cashier");
    assert!(data["menu"].is_object());
    assert_eq!(data["labels"]["total"], "Total");
    assert!(data["catalogue"]["ORDER_ALREADY_PAID"]["message"].is_string());

    let res = send(&app, get(&app, &cashier, "/staff/kasir?tab=bungkus")).await;
    let (_, html) = text_of(res).await;
    assert_eq!(island(&html, "kasir-data")["tab"], "bungkus");
    // an unknown tab is the default one
    let res = send(&app, get(&app, &cashier, "/staff/kasir?tab=lain")).await;
    assert_eq!(res.status(), StatusCode::OK);
    let (_, html) = text_of(res).await;
    assert_eq!(island(&html, "kasir-data")["tab"], "tagihan");

    let res = send(&app, get(&app, &cashier, "/staff/kasir/bungkus")).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(header_of(&res, "location"), "/staff/kasir?tab=bungkus");
}

#[tokio::test]
async fn the_order_buttons_sit_below_the_scrolling_part_of_the_cart() {
    // R2-02: the payment fields scroll in their own region and the order buttons come after it,
    // so a pinned button can never cover the method cards, the money field or the change
    let app = TestApp::new().await;
    let cashier = app.login(Role::Cashier).await;
    let res = send(&app, get(&app, &cashier, "/staff/kasir?tab=bungkus")).await;
    let (_, html) = text_of(res).await;
    let start = html
        .find("data-cart-body")
        .expect("the cart's scrolling region");
    // the region ends where its <div> closes
    let mut depth = 0_i32;
    let mut end = None;
    let mut i = html[..start].rfind("<div").expect("region tag");
    while i < html.len() {
        if html[i..].starts_with("<div") {
            depth += 1;
        } else if html[i..].starts_with("</div>") {
            depth -= 1;
            if depth == 0 {
                end = Some(i);
                break;
            }
        }
        i += html[i..].chars().next().map_or(1, char::len_utf8);
    }
    let end = end.expect("the region closes");
    for inside in [
        "data-cart-lines",
        "data-method",
        "id=\"ks-cart-amount\"",
        "data-cart-tiles",
        "data-cart-change",
    ] {
        let at = html.find(inside).expect(inside);
        assert!(start < at && at < end, "{inside} scrolls with the cart");
    }
    for below in [
        "class=\"ks-cart-actions\"",
        "id=\"ks-cart-cash\"",
        "id=\"ks-cart-qris\"",
        "id=\"ks-cart-reason\"",
    ] {
        let at = html.find(below).expect(below);
        assert!(at > end, "{below} sits below the scrolling region");
    }
}

#[tokio::test]
async fn the_camera_is_allowed_on_the_kasir_page_only() {
    let app = TestApp::new().await;
    let owner = app.login(Role::Owner).await;
    let kasir = send(&app, get(&app, &owner, "/staff/kasir")).await;
    assert!(header_of(&kasir, "permissions-policy").contains("camera=(self)"));
    for page in ["/staff/antrean", "/staff/login"] {
        let res = send(&app, get(&app, &owner, page)).await;
        assert_eq!(res.status(), StatusCode::OK, "{page}");
        let policy = header_of(&res, "permissions-policy");
        assert!(policy.contains("camera=()"), "{page}: {policy}");
        assert!(!policy.contains("camera=(self)"), "{page}: {policy}");
    }
}

#[tokio::test]
async fn a_cash_bill_goes_from_lookup_to_the_success_panel() {
    let app = TestApp::new().await;
    let cashier = app.login(Role::Cashier).await;
    let order = customer_order(&app, PaymentMethod::Cash, true).await;
    let bill = order.order.bill.clone().expect("a cash bill");

    let (status, pending) =
        json_of(send(&app, get(&app, &cashier, "/api/staff/bills")).await).await;
    assert_eq!(status, StatusCode::OK, "{pending}");
    assert!(
        pending["bills"]
            .as_array()
            .is_some_and(|b| b.iter().any(|x| x["bill_code"] == bill.code.as_str())),
        "{pending}"
    );
    // typed lowercase with the dash, typed with spaces, or scanned: the same bill
    for input in [
        bill.display_code.to_lowercase(),
        format!(" {} ", bill.display_code),
        bill.qr_payload.clone(),
        bill.code.clone(),
    ] {
        let (status, detail) = lookup(&app, &cashier, &input).await;
        assert_eq!(status, StatusCode::OK, "{input}: {detail}");
        assert_eq!(detail["bill_code"], bill.code.as_str());
        assert_eq!(detail["status"], "pending_payment");
        assert_eq!(detail["public_token"], Value::Null, "only once paid");
        assert_eq!(detail["table_label"], "Meja 5");
        assert_eq!(detail["nickname"], "Budi");
    }
    let (_, detail) = lookup(&app, &cashier, &bill.code).await;
    let id = detail["order_id"].as_str().unwrap_or_default().to_owned();
    let total = detail["total"].as_i64().unwrap_or_default();
    assert_eq!(total, 4_000);

    let held = send(
        &app,
        api(
            &app,
            &cashier,
            "POST",
            &format!("/api/staff/bills/{id}/hold"),
            json!({}),
        ),
    )
    .await;
    let (status, held) = json_of(held).await;
    assert_eq!(status, StatusCode::OK, "{held}");

    let confirm_uri = format!("/api/staff/bills/{id}/confirm-cash");
    let body = json!({ "amount_received": 20_000, "expected_total": total, "ack_unavailable_items": false });
    // no key: 400 before anything is written
    let res = send(
        &app,
        api(&app, &cashier, "POST", &confirm_uri, body.clone()),
    )
    .await;
    assert_error(res, StatusCode::BAD_REQUEST, "IDEMPOTENCY_KEY_REQUIRED").await;
    let (req, key) = api_idem(&app, &cashier, "POST", &confirm_uri, body.clone());
    let (status, done) = json_of(send(&app, req).await).await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!(done["change_due"], 16_000);
    assert_eq!(done["amount_received"], 20_000);
    let queue = done["queue_code"].as_str().unwrap_or_default().to_owned();
    assert!(queue.starts_with("A-"), "dine-in prefix: {queue}");
    assert!(
        done["receipt_url"]
            .as_str()
            .unwrap_or_default()
            .starts_with(TEST_ORIGIN)
    );
    // the same key and body replays the same answer (a double tap, a retry after a timeout)
    let replay = TestApp::with_idempotency_key(
        api(&app, &cashier, "POST", &confirm_uri, body.clone()),
        Some(&key),
    )
    .0;
    let (status, again) = json_of(send(&app, replay).await).await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(again["queue_code"], queue.as_str());
    // the same key with another body is refused
    let other = json!({ "amount_received": 50_000, "expected_total": total, "ack_unavailable_items": false });
    let reuse =
        TestApp::with_idempotency_key(api(&app, &cashier, "POST", &confirm_uri, other), Some(&key))
            .0;
    let (status, reused) = json_of(send(&app, reuse).await).await;
    assert!(status.is_client_error(), "{reused}");
    assert_eq!(reused["error"]["code"], "IDEMPOTENCY_KEY_REUSED");
    // another key: already paid, with what the cashier needs to know
    let (req, _) = api_idem(&app, &cashier, "POST", &confirm_uri, body);
    let (status, paid) = json_of(send(&app, req).await).await;
    assert_eq!(status, StatusCode::CONFLICT, "{paid}");
    assert_eq!(paid["error"]["code"], "ORDER_ALREADY_PAID");
    assert_eq!(paid["error"]["details"]["queue_code"], queue.as_str());
    // the lookup now shows the paid bill as data
    let (status, after) = lookup(&app, &cashier, &bill.code).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(after["status"], "queued");
    assert_eq!(after["confirmed_by_name"], "Kasir Demo");
    assert_eq!(after["public_token"], order.public_token.as_str());

    // the success panel QR codes
    for target in ["receipt", "tracking"] {
        let res = send(
            &app,
            get(
                &app,
                &cashier,
                &format!("/staff/orders/{id}/qr.svg?target={target}"),
            ),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK, "{target}");
        assert_eq!(header_of(&res, "content-type"), "image/svg+xml");
        assert_eq!(header_of(&res, "cache-control"), "no-store");
        let (_, svg) = text_of(res).await;
        assert!(svg.starts_with("<svg"), "{target}");
    }
    for q in ["", "?target=lain", "?target="] {
        let res = send(
            &app,
            get(&app, &cashier, &format!("/staff/orders/{id}/qr.svg{q}")),
        )
        .await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{q}");
    }
    let unknown = OrderId::generate();
    let res = send(
        &app,
        get(
            &app,
            &cashier,
            &format!("/staff/orders/{unknown}/qr.svg?target=receipt"),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn confirm_cash_refuses_short_money_stale_totals_and_loose_bodies() {
    let app = TestApp::new().await;
    let cashier = app.login(Role::Cashier).await;
    let order = customer_order(&app, PaymentMethod::Cash, false).await;
    let bill = order.order.bill.clone().expect("bill");
    let (_, detail) = lookup(&app, &cashier, &bill.code).await;
    let id = detail["order_id"].as_str().unwrap_or_default().to_owned();
    let uri = format!("/api/staff/bills/{id}/confirm-cash");
    for (body, status, error) in [
        (
            json!({ "amount_received": 3_999, "expected_total": 4_000 }),
            StatusCode::UNPROCESSABLE_ENTITY,
            "CASH_INSUFFICIENT",
        ),
        (
            json!({ "amount_received": 5_000, "expected_total": 3_500 }),
            StatusCode::CONFLICT,
            "TOTAL_CHANGED",
        ),
        (
            json!({ "expected_total": 4_000 }),
            StatusCode::BAD_REQUEST,
            "INVALID_REQUEST",
        ),
        (
            json!({ "amount_received": 5_000, "expected_total": 4_000, "change_due": 0 }),
            StatusCode::BAD_REQUEST,
            "INVALID_REQUEST",
        ),
    ] {
        let (req, _) = api_idem(&app, &cashier, "POST", &uri, body.clone());
        let (got, answer) = json_of(send(&app, req).await).await;
        assert_eq!(got, status, "{body}: {answer}");
        assert_eq!(answer["error"]["code"], error, "{body}: {answer}");
    }
    // nothing was recorded: the bill is still payable
    let (_, still) = lookup(&app, &cashier, &bill.code).await;
    assert_eq!(still["status"], "pending_payment");
    // a cancelled bill cannot be confirmed
    let cancel = format!("/api/staff/bills/{id}/cancel");
    let (req, _) = api_idem(
        &app,
        &cashier,
        "POST",
        &cancel,
        json!({ "reason": "Pembeli pergi" }),
    );
    let (status, cancelled) = json_of(send(&app, req).await).await;
    assert_eq!(status, StatusCode::OK, "{cancelled}");
    assert_eq!(cancelled["status"], "cancelled");
    let (req, _) = api_idem(
        &app,
        &cashier,
        "POST",
        &uri,
        json!({ "amount_received": 5_000, "expected_total": 4_000 }),
    );
    let (status, answer) = json_of(send(&app, req).await).await;
    assert_eq!(status, StatusCode::GONE, "{answer}");
    assert_eq!(answer["error"]["code"], "BILL_CANCELLED");
}

#[tokio::test]
async fn an_expired_bill_can_be_recreated() {
    let app = TestApp::new().await;
    let cashier = app.login(Role::Cashier).await;
    let order = customer_order(&app, PaymentMethod::Cash, false).await;
    let bill = order.order.bill.clone().expect("bill");
    let (_, detail) = lookup(&app, &cashier, &bill.code).await;
    let id = detail["order_id"].as_str().unwrap_or_default().to_owned();
    app.advance(31 * 60_000);
    app.run_jobs().await;
    // 31 minutes idle locked that session; the cashier comes back with a fresh one
    let cashier = app.login(Role::Cashier).await;
    let (status, expired) = lookup(&app, &cashier, &bill.code).await;
    assert_eq!(status, StatusCode::OK, "{expired}");
    assert_eq!(expired["can_recreate"], true, "{expired}");
    let uri = format!("/api/staff/bills/{id}/recreate");
    let res = send(&app, api(&app, &cashier, "POST", &uri, json!({}))).await;
    assert_error(res, StatusCode::BAD_REQUEST, "IDEMPOTENCY_KEY_REQUIRED").await;
    let (req, _) = api_idem(&app, &cashier, "POST", &uri, json!({}));
    let (status, recreated) = json_of(send(&app, req).await).await;
    assert_eq!(status, StatusCode::CREATED, "{recreated}");
    assert_eq!(recreated["bill"]["status"], "pending_payment");
    assert_eq!(recreated["previous_total"], 4_000);
    assert_ne!(recreated["bill"]["bill_code"], bill.code.as_str());
    let (_, old) = lookup(&app, &cashier, &bill.code).await;
    assert_eq!(
        old["replaced_by_display_code"],
        recreated["bill"]["display_code"]
    );
}

#[tokio::test]
async fn wrong_qr_kinds_are_named_and_unknown_input_is_422() {
    let app = TestApp::new().await;
    let cashier = app.login(Role::Cashier).await;
    let table = format!("{TEST_ORIGIN}/q/{}", app.table_token(5).await);
    let (status, body) = lookup(&app, &cashier, &table).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["code"], "BILL_CODE_INVALID");
    assert_eq!(body["error"]["details"]["kind"], "table_qr");
    assert_eq!(body["error"]["details"]["table_label"], "Meja 5");
    let paid = app.place_paid_order(PaymentMethod::Cash).await;
    for (path, kind) in [("r", "receipt_qr"), ("pesanan", "order_page_qr")] {
        let input = format!("{TEST_ORIGIN}/{path}/{}", paid.public_token);
        let (status, body) = lookup(&app, &cashier, &input).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body["error"]["details"]["kind"], kind);
        assert!(body["error"]["details"]["queue_code"].is_string(), "{body}");
    }
    for junk in ["!!!", "ABCDEFGHIJKLMNOP", "0O1IL5"] {
        let (status, body) = lookup(&app, &cashier, junk).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{junk}: {body}");
        assert_eq!(body["error"]["details"]["kind"], "unknown");
    }
    let (status, body) = lookup(&app, &cashier, "K7P-4Q2").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"]["code"], "BILL_NOT_FOUND");
}

/// A counter order body of one "Air Mineral" (Rp4.000).
fn counter_body(app_air: &str, payment: Value) -> Value {
    json!({
        "lines": [{ "item_id": app_air, "qty": 1, "option_ids": [] }],
        "nickname": null,
        "expected_total": 4_000,
        "payment": payment,
    })
}

#[tokio::test]
async fn a_counter_order_paid_in_cash_comes_back_with_the_change() {
    let app = TestApp::new().await;
    let cashier = app.login(Role::Cashier).await;
    let air = app.item_id("Air Mineral").await;
    let body = counter_body(
        air.as_str(),
        json!({ "method": "cash", "amount_received": 10_000 }),
    );
    let (req, _) = api_idem(&app, &cashier, "POST", "/api/staff/orders", body);
    let (status, created) = json_of(send(&app, req).await).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["cash"]["change_due"], 6_000);
    assert!(
        created["cash"]["queue_code"]
            .as_str()
            .unwrap_or_default()
            .starts_with("Q-")
    );
    assert_eq!(created["order"]["channel"], "cashier");
    assert_eq!(created["order"]["service_mode"], "takeaway");
    let id = created["order"]["order_id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let (status, view) = json_of(
        send(
            &app,
            get(&app, &cashier, &format!("/api/staff/orders/{id}")),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    // short money and a stale total are refused before anything is written
    for (payment, total, status, error) in [
        (
            json!({ "method": "cash", "amount_received": 3_000 }),
            4_000,
            StatusCode::UNPROCESSABLE_ENTITY,
            "CASH_INSUFFICIENT",
        ),
        (
            json!({ "method": "cash", "amount_received": 5_000 }),
            3_000,
            StatusCode::CONFLICT,
            "TOTAL_CHANGED",
        ),
    ] {
        let mut body = counter_body(air.as_str(), payment);
        body["expected_total"] = json!(total);
        let (req, _) = api_idem(&app, &cashier, "POST", "/api/staff/orders", body);
        let (got, answer) = json_of(send(&app, req).await).await;
        assert_eq!(got, status, "{answer}");
        assert_eq!(answer["error"]["code"], error, "{answer}");
    }
    // there is no price field to send (06 SEC-33)
    let mut priced = counter_body(
        air.as_str(),
        json!({ "method": "cash", "amount_received": 5_000 }),
    );
    priced["lines"][0]["unit_price"] = json!(1);
    let (req, _) = api_idem(&app, &cashier, "POST", "/api/staff/orders", priced);
    assert_eq!(send(&app, req).await.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_counter_qris_order_shows_its_code_and_can_switch_cancel_or_settle() {
    let app = TestApp::new().await;
    let cashier = app.login(Role::Cashier).await;
    let air = app.item_id("Air Mineral").await;
    let mut ids = Vec::new();
    for _ in 0..3 {
        let body = counter_body(air.as_str(), json!({ "method": "qris" }));
        let (req, _) = api_idem(&app, &cashier, "POST", "/api/staff/orders", body);
        let (status, created) = json_of(send(&app, req).await).await;
        assert_eq!(status, StatusCode::CREATED, "{created}");
        assert!(created["qris"].is_object(), "{created}");
        assert_eq!(created["cash"], Value::Null);
        ids.push(
            created["order"]["order_id"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        );
    }
    // the QRIS image on the cashier screen
    let res = send(
        &app,
        get(
            &app,
            &cashier,
            &format!("/staff/orders/{}/qris.png", ids[0]),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(header_of(&res, "content-type"), "image/png");
    assert_eq!(header_of(&res, "cache-control"), "no-store");
    // demo settlement (demo mode with the simulator)
    let settle = send(
        &app,
        api(
            &app,
            &cashier,
            "POST",
            &format!("/api/demo/staff/orders/{}/settle", ids[0]),
            json!({}),
        ),
    )
    .await;
    let (status, settled) = json_of(settle).await;
    assert_eq!(status, StatusCode::OK, "{settled}");
    assert_eq!(settled["order"]["payment_status"], "paid");
    // "Terima Tunai Saja"
    let (req, _) = api_idem(
        &app,
        &cashier,
        "POST",
        &format!("/api/staff/orders/{}/switch-to-cash", ids[1]),
        json!({ "amount_received": 5_000, "expected_total": 4_000 }),
    );
    let (status, cash) = json_of(send(&app, req).await).await;
    assert_eq!(status, StatusCode::OK, "{cash}");
    assert_eq!(cash["change_due"], 1_000);
    // cancel (no body)
    let uri = format!("/api/staff/orders/{}/cancel", ids[2]);
    let (req, _) = api_idem(&app, &cashier, "POST", &uri, json!({}));
    let (status, cancelled) = json_of(send(&app, req).await).await;
    assert_eq!(status, StatusCode::OK, "{cancelled}");
    assert_eq!(cancelled["order"]["status"], "cancelled");
    // a paid order cannot be cancelled here
    let (req, _) = api_idem(
        &app,
        &cashier,
        "POST",
        &format!("/api/staff/orders/{}/cancel", ids[0]),
        json!({}),
    );
    let (status, refused) = json_of(send(&app, req).await).await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    // the payment check of a settled order answers with the order
    let res = send(
        &app,
        api(
            &app,
            &cashier,
            "POST",
            &format!("/api/staff/orders/{}/check-payment", ids[0]),
            json!({}),
        ),
    )
    .await;
    assert!(res.status() == StatusCode::OK || res.status() == StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn demo_settlement_is_404_outside_demo_mode() {
    let app = TestApp::new().await;
    let cashier = app.login(Role::Cashier).await;
    let air = app.item_id("Air Mineral").await;
    let body = counter_body(air.as_str(), json!({ "method": "qris" }));
    let (req, _) = api_idem(&app, &cashier, "POST", "/api/staff/orders", body);
    let (_, created) = json_of(send(&app, req).await).await;
    let id = created["order"]["order_id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    // another outlet's session never sees it
    let fixture = TestApp::fixture().await;
    let b = fixture.login_code("KASIRB", "926475").await;
    let res = send(
        &fixture,
        api(
            &fixture,
            &b,
            "POST",
            &format!("/api/demo/staff/orders/{id}/settle"),
            json!({}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_alerts_endpoint_lists_money_to_return() {
    let app = TestApp::new().await;
    let cashier = app.login(Role::Cashier).await;
    let (status, empty) = json_of(send(&app, get(&app, &cashier, "/api/staff/alerts")).await).await;
    assert_eq!(status, StatusCode::OK, "{empty}");
    assert_eq!(empty["alerts"], json!([]));
    assert!(empty["server_now"].is_i64());
    // a counter QRIS order switched to cash, then the QRIS money arrives anyway: a double
    // payment the owner must return ("Perlu Pengembalian Uang")
    let air = app.item_id("Air Mineral").await;
    let (req, _) = api_idem(
        &app,
        &cashier,
        "POST",
        "/api/staff/orders",
        counter_body(air.as_str(), json!({ "method": "qris" })),
    );
    let (_, created) = json_of(send(&app, req).await).await;
    let id = created["order"]["order_id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let order_id = OrderId::parse(&id).expect("order id");
    let attempt = pos_core::repo::payments::latest_for_order(app.state.db.read(), &order_id)
        .await
        .unwrap()
        .expect("the QRIS attempt");
    let (req, _) = api_idem(
        &app,
        &cashier,
        "POST",
        &format!("/api/staff/orders/{id}/switch-to-cash"),
        json!({ "amount_received": 4_000, "expected_total": 4_000 }),
    );
    assert_eq!(send(&app, req).await.status(), StatusCode::OK);
    let mut tx = app.state.db.begin_write().await.unwrap();
    pos_core::repo::payment_events::insert_dedup(
        &mut tx,
        &NewPaymentEvent {
            organization_id: attempt.organization_id.clone(),
            outlet_id: attempt.outlet_id.clone(),
            provider: Provider::Simulator,
            provider_ref: attempt.provider_ref.clone().expect("simulator reference"),
            provider_transaction_id: format!(
                "SIM-{}",
                attempt.provider_ref.clone().unwrap_or_default()
            ),
            transaction_status: "settlement".to_owned(),
            status_code: "200".to_owned(),
            gross_amount: format!("{}.00", attempt.amount),
            fraud_status: None,
            raw_body: r#"{"demo":true}"#.to_owned(),
            received_at: app.state.now_ms(),
        },
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    app.run_jobs().await;
    let (status, alerts) =
        json_of(send(&app, get(&app, &cashier, "/api/staff/alerts")).await).await;
    assert_eq!(status, StatusCode::OK, "{alerts}");
    let list = alerts["alerts"].as_array().cloned().unwrap_or_default();
    assert_eq!(list.len(), 1, "{alerts}");
    // the page shows it in the alert area: one banner with one "Lihat Detail" (UX-07)
    let (_, html) = text_of(send(&app, get(&app, &cashier, "/staff/kasir")).await).await;
    let region = &html[html.find("id=\"ks-alerts\"").expect("alerts region")..];
    let region = &region[..region.find("</section>").expect("end of the region")];
    assert!(
        region.contains("Uang pembeli perlu dikembalikan."),
        "{region}"
    );
    assert_eq!(region.matches("Lihat Detail").count(), 1, "{region}");
    assert!(!region.contains("data-payment-id"), "{region}");
    assert_eq!(
        island(&html, "kasir-data")["alerts"]["alerts"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
}
