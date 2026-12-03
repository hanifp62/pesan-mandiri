//! Antrean Dapur over HTTP (S4; 5.4, 06 SEC-36): the board and the page carry no money, the
//! kitchen steps with the undo window and the re-call throttle, and "Habis" toggles.

use std::pin::Pin;
use std::time::Duration;

use axum::body::{Body, HttpBody};
use axum::http::StatusCode;
use pos_core::domain::limits::UNDO_WINDOW_MS;
use pos_core::testing::TestApp;
use pos_core::{PaymentMethod, Role};
use serde_json::{Value, json};

use crate::support::{all_keys, all_strings, api, get, header_of, island, json_of, send, text_of};

/// Keys that would carry money; none may appear in a kitchen payload.
const MONEY_KEYS: [&str; 12] = [
    "total",
    "subtotal",
    "amount",
    "price",
    "unit_price",
    "line_total",
    "tax_amount",
    "service_amount",
    "change_due",
    "amount_received",
    "fee",
    "qris_fee",
];

fn assert_no_money(v: &Value, what: &str) {
    let mut keys = Vec::new();
    all_keys(v, &mut keys);
    for k in &keys {
        assert!(
            !MONEY_KEYS.contains(&k.as_str()) && !k.contains("price") && !k.contains("amount"),
            "{what}: money key {k}"
        );
    }
    let mut strings = Vec::new();
    all_strings(v, &mut strings);
    for s in &strings {
        assert!(!s.contains("Rp"), "{what}: money text {s}");
    }
}

#[tokio::test]
async fn the_board_and_the_page_carry_no_money() {
    let app = TestApp::new().await;
    let paid = app.place_paid_order(PaymentMethod::Cash).await;
    let kitchen = app.login(Role::Kitchen).await;
    let (status, board) = json_of(send(&app, get(&app, &kitchen, "/api/staff/queue")).await).await;
    assert_eq!(status, StatusCode::OK, "{board}");
    assert_no_money(&board, "GET /api/staff/queue");
    let queued = board["queued"].as_array().cloned().unwrap_or_default();
    assert_eq!(queued.len(), 1, "{board}");
    assert_eq!(
        queued[0]["queue_code"],
        paid.order.queue_code.clone().unwrap_or_default().as_str()
    );

    let res = send(&app, get(&app, &kitchen, "/staff/antrean")).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(header_of(&res, "permissions-policy").contains("camera=()"));
    let (_, html) = text_of(res).await;
    assert!(!html.contains("Rp"), "no money on the kitchen page");
    assert!(
        html.contains("data-theme=\"light\""),
        "light by default for consistent staff theming"
    );
    assert!(html.contains(paid.order.queue_code.clone().unwrap_or_default().as_str()));
    assert!(html.contains("Mulai Siapkan"));
    assert!(
        !html.contains(concat!("sty", "le=")),
        "no inline style (CSP)"
    );
    let data = island(&html, "antrean-data");
    assert_no_money(&data, "antrean-data");
    assert_eq!(data["board"]["queued"].as_array().map(Vec::len), Some(1));
    // UX-12: the page knows whose undo windows it may restore after a reload
    assert!(
        data["staff_name"].as_str().is_some_and(|n| !n.is_empty()),
        "{data}"
    );
}

#[tokio::test]
async fn a_ticket_moves_with_undo_and_recall() {
    let app = TestApp::new().await;
    app.place_paid_order(PaymentMethod::Cash).await;
    let kitchen = app.login(Role::Kitchen).await;
    let (_, board) = json_of(send(&app, get(&app, &kitchen, "/api/staff/queue")).await).await;
    let id = board["queued"][0]["order_id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let step = |expected: &str, to: &str| {
        api(
            &app,
            &kitchen,
            "POST",
            &format!("/api/staff/orders/{id}/transition"),
            json!({ "expected": expected, "to": to }),
        )
    };
    let (status, started) = json_of(send(&app, step("queued", "preparing")).await).await;
    assert_eq!(status, StatusCode::OK, "{started}");
    assert_eq!(started["applied"], true);
    assert_eq!(started["ticket"]["status"], "preparing");
    assert_no_money(&started, "transition");
    let transition_id = started["ticket"]["last_transition"]["transition_id"].clone();
    // "Urungkan" inside the window
    let undo = api(
        &app,
        &kitchen,
        "POST",
        &format!("/api/staff/orders/{id}/undo"),
        json!({ "transition_id": transition_id }),
    );
    let (status, undone) = json_of(send(&app, undo).await).await;
    assert_eq!(status, StatusCode::OK, "{undone}");
    assert_eq!(undone["ticket"]["status"], "queued");
    // a stale view is a conflict with the current status
    let (_, again) = json_of(send(&app, step("queued", "preparing")).await).await;
    let (status, conflict) = json_of(send(&app, step("queued", "preparing")).await).await;
    assert!(
        (status == StatusCode::OK && conflict["applied"] == false)
            || (status == StatusCode::CONFLICT
                && conflict["error"]["code"] == "ORDER_STATUS_CONFLICT"),
        "{status} {conflict}"
    );
    // past the undo window the step stays
    let late_id = again["ticket"]["last_transition"]["transition_id"].clone();
    app.advance(UNDO_WINDOW_MS + 1_000);
    let undo = api(
        &app,
        &kitchen,
        "POST",
        &format!("/api/staff/orders/{id}/undo"),
        json!({ "transition_id": late_id }),
    );
    let (status, refused) = json_of(send(&app, undo).await).await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    assert_eq!(refused["error"]["code"], "UNDO_WINDOW_PASSED");
    // ready, then "Panggil Ulang" after the throttle
    let (status, ready) = json_of(send(&app, step("preparing", "ready")).await).await;
    assert_eq!(status, StatusCode::OK, "{ready}");
    app.advance(30_000);
    app.run_jobs().await;
    let announce = api(
        &app,
        &kitchen,
        "POST",
        &format!("/api/staff/orders/{id}/announce"),
        json!({}),
    );
    let (status, called) = json_of(send(&app, announce).await).await;
    assert_eq!(status, StatusCode::OK, "{called}");
    let announce = api(
        &app,
        &kitchen,
        "POST",
        &format!("/api/staff/orders/{id}/announce"),
        json!({}),
    );
    let (status, too_soon) = json_of(send(&app, announce).await).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{too_soon}");
    assert_eq!(too_soon["error"]["code"], "ANNOUNCE_TOO_SOON");
    // a step the matrix does not allow
    let (status, bad) = json_of(send(&app, step("ready", "queued")).await).await;
    assert!(status.is_client_error(), "{bad}");
    // "Tandai Diambil"
    let (status, done) = json_of(send(&app, step("ready", "completed")).await).await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!(done["ticket"]["status"], "completed");
}

/// The next text chunk of an open SSE body; `None` at its end or after 5 s of silence.
async fn next_chunk(body: &mut Body) -> Option<String> {
    let frame = tokio::time::timeout(
        Duration::from_secs(5),
        std::future::poll_fn(|cx| Pin::new(&mut *body).poll_frame(cx)),
    )
    .await
    .ok()??
    .ok()?;
    frame
        .into_data()
        .ok()
        .map(|b| String::from_utf8_lossy(&b).into_owned())
}

#[tokio::test]
async fn the_board_page_puts_the_second_actions_under_lainnya() {
    // STAFF-V-06 (10.2 S4): one primary action per ticket; "Kembalikan" in the overflow menu
    let app = TestApp::new().await;
    let paid = app.place_paid_order(PaymentMethod::Cash).await;
    let code = paid.order.queue_code.clone().unwrap_or_default();
    let kitchen = app.login(Role::Kitchen).await;
    let (_, board) = json_of(send(&app, get(&app, &kitchen, "/api/staff/queue")).await).await;
    let id = board["queued"][0]["order_id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let step = api(
        &app,
        &kitchen,
        "POST",
        &format!("/api/staff/orders/{id}/transition"),
        json!({ "expected": "queued", "to": "preparing" }),
    );
    assert_eq!(send(&app, step).await.status(), StatusCode::OK);
    let (status, html) = text_of(send(&app, get(&app, &kitchen, "/staff/antrean")).await).await;
    assert_eq!(status, StatusCode::OK);
    let at = html
        .find(&format!(r#"data-order-id="{id}" data-status="preparing""#))
        .expect("the preparing ticket");
    let ticket = &html[at..at + html[at..].find("</article>").expect("article end")];
    let menu = &ticket[ticket
        .find(r#"<details class="ticket-more">"#)
        .expect("the Lainnya menu")..];
    assert!(
        menu.contains(&format!(r#"aria-label="Lainnya, {code}""#)),
        "{menu}"
    );
    assert!(
        menu.contains(r#"data-action="return" data-to="queued""#),
        "{menu}"
    );
    let primary = &ticket[..ticket.find("<details").unwrap_or(ticket.len())];
    assert!(primary.contains(r#"data-to="ready""#), "{primary}");
    assert!(!primary.contains(r#"data-action="return""#), "{primary}");
}

#[tokio::test]
async fn an_availability_switch_reaches_the_staff_stream_with_its_fields() {
    // the admin S5 switch and the live sold-out marks read this message from this crate's
    // `GET /api/staff/events` (5.4, 6.4): item_id, option_id, available, at, by_name
    let app = TestApp::new().await;
    let kitchen = app.login(Role::Kitchen).await;
    let cashier = app.login(Role::Cashier).await;
    let res = send(&app, get(&app, &cashier, "/api/staff/events")).await;
    assert_eq!(res.status(), StatusCode::OK);
    let mut body = res.into_body();
    let air = app.item_id("Air Mineral").await;
    let uri = format!("/api/staff/menu-items/{air}/availability");
    let switch = api(&app, &kitchen, "POST", &uri, json!({ "available": false }));
    assert_eq!(send(&app, switch).await.status(), StatusCode::OK);
    let mut seen = String::new();
    let data = loop {
        let Some(chunk) = next_chunk(&mut body).await else {
            panic!("no menu.availability_changed in: {seen}");
        };
        seen.push_str(&chunk);
        let Some(at) = seen.find("event: menu.availability_changed") else {
            continue;
        };
        let rest = &seen[at..];
        if let Some(line) = rest.lines().find_map(|l| l.strip_prefix("data:"))
            && rest.contains("\n\n")
        {
            break serde_json::from_str::<Value>(line.trim()).expect("JSON data");
        }
    };
    assert_eq!(data["item_id"], air.as_str(), "{data}");
    assert!(data["option_id"].is_null(), "{data}");
    assert_eq!(data["available"], false, "{data}");
    assert!(data["at"].as_i64().is_some_and(|at| at > 0), "{data}");
    assert!(
        data["by_name"].as_str().is_some_and(|n| !n.is_empty()),
        "{data}"
    );
    assert_no_money(&data, "menu.availability_changed");
    app.shutdown();
}

#[tokio::test]
async fn sold_out_toggles_reach_the_cashier_menu() {
    let app = TestApp::new().await;
    let kitchen = app.login(Role::Kitchen).await;
    let cashier = app.login(Role::Cashier).await;
    let air = app.item_id("Air Mineral").await;
    let uri = format!("/api/staff/menu-items/{air}/availability");
    let (status, item) = json_of(
        send(
            &app,
            api(&app, &kitchen, "POST", &uri, json!({ "available": false })),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{item}");
    assert_eq!(item["available"], false);
    let (_, menu) = json_of(send(&app, get(&app, &cashier, "/api/staff/menu")).await).await;
    let text = menu.to_string();
    assert!(
        text.contains(air.as_str()),
        "the sold-out item stays listed"
    );
    let (status, item) = json_of(
        send(
            &app,
            api(&app, &kitchen, "POST", &uri, json!({ "available": true })),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{item}");
    assert_eq!(item["available"], true);
    // options too
    let option = app.option_id("Penyajian", "Dingin").await;
    let uri = format!("/api/staff/options/{option}/availability");
    let (status, opt) = json_of(
        send(
            &app,
            api(&app, &kitchen, "POST", &uri, json!({ "available": false })),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{opt}");
    assert_eq!(opt["available"], false);
    // unknown ids and loose bodies
    let unknown = format!(
        "/api/staff/menu-items/{}/availability",
        pos_core::MenuItemId::generate()
    );
    assert_eq!(
        send(
            &app,
            api(
                &app,
                &kitchen,
                "POST",
                &unknown,
                json!({ "available": false })
            )
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
    let loose = format!("/api/staff/menu-items/{air}/availability");
    assert_eq!(
        send(
            &app,
            api(
                &app,
                &kitchen,
                "POST",
                &loose,
                json!({ "available": false, "price": 1 })
            )
        )
        .await
        .status(),
        StatusCode::BAD_REQUEST
    );
}
