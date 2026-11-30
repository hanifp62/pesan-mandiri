#![cfg(test)]
//! The full demo flow through the HTTP API (BUILD_SPEC 12.8, 13.2 scenario 1 without a
//! browser): a QR table order with QRIS, the demo settlement, the kitchen steps, ready, and the
//! TV snapshot that shows the code only after the 5 s hold (3.4.6), driven by the `/_test/*`
//! hooks exactly as the e2e suite drives the real server. Also the server half of 13.2
//! scenario 6: a void with a refund and "mark refunded" reach the open order stream.

use std::future::poll_fn;
use std::pin::Pin;
use std::time::Duration;

use axum::body::{Body, HttpBody as _};
use axum::http::{Request, header};
use pos_core::Role;
use pos_core::testing::{OWNER_PIN, TestApp, TestSession, read_json};
use serde_json::{Value, json};

use crate::common::{ORIGIN, router, send};

fn post_json(path: &str, body: &Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(path)
        .header("host", "localhost:8080")
        .header("origin", ORIGIN)
        .header("sec-fetch-site", "same-origin")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn staff_post(r: &axum::Router, who: &TestSession, path: &str, body: &Value) -> Value {
    let res = send(r, TestApp::with_session(post_json(path, body), who)).await;
    assert_eq!(res.status(), 200, "{path}");
    read_json(res).await
}

fn tv_has(snapshot: &Value, list: &str, code: &str) -> bool {
    snapshot[list]
        .as_array()
        .is_some_and(|entries| entries.iter().any(|e| e["code"] == code))
}

#[tokio::test]
async fn order_settle_kitchen_ready_and_the_tv_after_the_hold() {
    let app = TestApp::new().await;
    let r = router(&app);
    let table = app.table_token(5).await;
    let lines = json!([
        {"item_id": app.item_id("Mie Goreng Pedas").await, "qty": 1,
         "option_ids": [app.option_id("Level pedas", "Level 2").await]},
        {"item_id": app.item_id("Es Teh Manis").await, "qty": 1,
         "option_ids": [app.option_id("Penyajian", "Dingin").await]},
    ]);
    let context = json!({"kind": "table", "table_token": table});

    // the customer's quote and order (QRIS, Meja 5)
    let res = send(
        &r,
        post_json(
            "/api/orders/quote",
            &json!({"context": context, "service_mode": "dine_in", "lines": lines}),
        ),
    )
    .await;
    assert_eq!(res.status(), 200);
    let total = read_json(res).await["totals"]["total"].as_i64().unwrap();
    assert_eq!(
        total, 20_000,
        "Rp15.000 + Rp5.000, no tax or service in the demo"
    );
    let order = json!({
        "context": context, "service_mode": "dine_in", "payment_method": "qris",
        "lines": lines, "expected_total": total,
    });
    let (req, _key) = TestApp::with_idempotency_key(post_json("/api/orders", &order), None);
    let res = send(&r, req).await;
    assert_eq!(res.status(), 201);
    let created = read_json(res).await;
    let token = created["public_token"].as_str().unwrap().to_owned();
    assert_eq!(created["order"]["status"], "pending_payment");
    assert_eq!(created["order"]["table_label"], "Meja 5");
    assert!(
        created["order"]["qris"].is_object(),
        "the QRIS view is shown"
    );

    // the demo settlement (simulator, POS_DEMO=true)
    let res = send(
        &r,
        post_json(&format!("/api/demo/orders/{token}/settle"), &json!({})),
    )
    .await;
    assert_eq!(res.status(), 200);
    let paid = read_json(res).await;
    assert_eq!(paid["payment_status"], "paid");
    let code = paid["queue_code"].as_str().unwrap().to_owned();
    assert!(code.starts_with("A-"), "dine-in code {code}");

    // the kitchen board
    let kitchen = app.login(Role::Kitchen).await;
    let res = send(
        &r,
        TestApp::with_session(app.get("/api/staff/queue"), &kitchen),
    )
    .await;
    assert_eq!(res.status(), 200);
    let board = read_json(res).await;
    let ticket = board["queued"]
        .as_array()
        .and_then(|t| t.iter().find(|t| t["queue_code"] == code.as_str()).cloned())
        .expect("the paid order is queued in the kitchen");
    assert!(
        ticket.get("total").is_none() && ticket.get("totals").is_none(),
        "no money in the kitchen"
    );
    let id = ticket["order_id"].as_str().unwrap().to_owned();
    let transition = format!("/api/staff/orders/{id}/transition");
    let step = staff_post(
        &r,
        &kitchen,
        &transition,
        &json!({"expected": "queued", "to": "preparing"}),
    )
    .await;
    assert_eq!(step["applied"], true);
    let step = staff_post(
        &r,
        &kitchen,
        &transition,
        &json!({"expected": "preparing", "to": "ready"}),
    )
    .await;
    assert_eq!(step["ticket"]["status"], "ready");

    // inside the 5 s hold nothing public changed (3.4.6)
    let res = send(&r, post_json("/_test/run-jobs", &json!({}))).await;
    assert_eq!(res.status(), 204);
    let tv = read_json(send(&r, app.get("/api/tv/demo/snapshot")).await).await;
    assert!(!tv_has(&tv, "ready", &code), "still held: {tv}");
    assert!(tv["call"].is_null(), "no call during the hold");

    // after the hold the job announces it: the TV lists and calls the code
    let res = send(&r, post_json("/_test/advance-clock", &json!({"ms": 5_001}))).await;
    assert_eq!(res.status(), 204);
    let res = send(
        &r,
        post_json("/_test/run-jobs", &json!({"job": "announce_held"})),
    )
    .await;
    assert_eq!(res.status(), 204);
    let tv = read_json(send(&r, app.get("/api/tv/demo/snapshot")).await).await;
    assert!(tv_has(&tv, "ready", &code), "ready on the TV: {tv}");
    assert!(!tv_has(&tv, "preparing", &code));
    assert_eq!(tv["call"]["code"], code.as_str(), "the call names the code");
    assert!(
        !tv.to_string().contains(&token),
        "the TV never carries the order token"
    );

    // the customer's order page follows
    let res = send(&r, app.get(&format!("/api/orders/{token}"))).await;
    assert_eq!(res.status(), 200);
    let mine = read_json(res).await;
    assert_eq!(mine["status"], "ready");
    assert_eq!(mine["queue_code"], code.as_str());
}

/// A `text/event-stream` body read frame by frame (`event:` and `data:` lines).
struct Events {
    body: Body,
    buf: String,
}

impl Events {
    /// The next named event, or `None` when nothing complete arrives within `limit` (a bounded
    /// wait, not a sleep; a partial frame stays buffered).
    async fn within(&mut self, limit: Duration) -> Option<(String, Value)> {
        loop {
            if let Some(end) = self.buf.find("\n\n") {
                let frame: String = self.buf.drain(..end + 2).collect();
                let mut name = None;
                let mut data = String::new();
                for line in frame.lines() {
                    if let Some(v) = line.strip_prefix("event:") {
                        name = Some(v.trim().to_owned());
                    } else if let Some(v) = line.strip_prefix("data:") {
                        data.push_str(v.strip_prefix(' ').unwrap_or(v));
                    }
                }
                // a frame without `event:` is the keep-alive comment
                if let Some(name) = name {
                    let value = serde_json::from_str(&data).unwrap_or(Value::String(data));
                    return Some((name, value));
                }
                continue;
            }
            let frame =
                tokio::time::timeout(limit, poll_fn(|cx| Pin::new(&mut self.body).poll_frame(cx)))
                    .await
                    .ok()?
                    .expect("the stream is still open")
                    .expect("a readable frame");
            if let Ok(bytes) = frame.into_data() {
                self.buf.push_str(std::str::from_utf8(&bytes).unwrap());
            }
        }
    }

    /// The next `order` event within `limit` (`ping` and other events are skipped).
    async fn order(&mut self, limit: Duration) -> Value {
        loop {
            let (name, data) = self
                .within(limit)
                .await
                .unwrap_or_else(|| panic!("an `order` event within {limit:?}"));
            if name == "order" {
                return data;
            }
        }
    }
}

/// 13.2 scenario 6, server half (HCI-F12): the owner voids a paid QRIS order with "Dikembalikan
/// lewat dashboard Midtrans", then marks the refund done. The customer's open order stream,
/// requested as Chrome requests it (`Accept-Encoding: gzip, br`), is never compressed or held
/// and carries each change as `order` (6.4: `PaymentNeedsRefund`, `PaymentRefunded`) with a
/// newer `version` (6.5 rule 2), so the phone can follow the refund without a reload (10.1 C6:
/// "Uangmu sedang dikembalikan", then "Uang sudah dikembalikan pukul {jam}").
#[tokio::test]
async fn void_and_mark_refunded_reach_the_open_order_stream() {
    let app = TestApp::new().await;
    let r = router(&app);
    let context = json!({"kind": "table", "table_token": app.table_token(3).await});
    let lines = json!([{"item_id": app.item_id("Air Mineral").await, "qty": 1, "option_ids": []}]);
    let res = send(
        &r,
        post_json(
            "/api/orders/quote",
            &json!({"context": context, "service_mode": "dine_in", "lines": lines}),
        ),
    )
    .await;
    assert_eq!(res.status(), 200);
    let total = read_json(res).await["totals"]["total"].clone();
    let order = json!({
        "context": context, "service_mode": "dine_in", "payment_method": "qris",
        "lines": lines, "expected_total": total,
    });
    let (req, _key) = TestApp::with_idempotency_key(post_json("/api/orders", &order), None);
    let res = send(&r, req).await;
    assert_eq!(res.status(), 201);
    let token = read_json(res).await["public_token"]
        .as_str()
        .unwrap()
        .to_owned();
    let res = send(
        &r,
        post_json(&format!("/api/demo/orders/{token}/settle"), &json!({})),
    )
    .await;
    assert_eq!(res.status(), 200);
    let code = read_json(res).await["queue_code"]
        .as_str()
        .unwrap()
        .to_owned();

    // the phone's stream, opened after the payment
    let mut req = app.get(&format!("/api/orders/{token}/events"));
    let h = req.headers_mut();
    h.insert(header::ACCEPT, "text/event-stream".parse().unwrap());
    h.insert(header::ACCEPT_ENCODING, "gzip, br".parse().unwrap());
    let res = send(&r, req).await;
    assert_eq!(res.status(), 200);
    assert!(
        res.headers()
            .get(header::CONTENT_TYPE)
            .is_some_and(|v| v.as_bytes().starts_with(b"text/event-stream"))
    );
    assert!(
        res.headers().get(header::CONTENT_ENCODING).is_none(),
        "an event stream is never compressed (a compressor holds frames)"
    );
    let mut events = Events {
        body: res.into_body(),
        buf: String::new(),
    };
    let (first, _) = events.within(Duration::from_secs(10)).await.expect("hello");
    assert_eq!(first, "hello");

    // the owner voids it, the refund through the gateway dashboard
    let kitchen = app.login(Role::Kitchen).await;
    let res = send(
        &r,
        TestApp::with_session(app.get("/api/staff/queue"), &kitchen),
    )
    .await;
    let board = read_json(res).await;
    let id = board["queued"]
        .as_array()
        .and_then(|t| t.iter().find(|t| t["queue_code"] == code.as_str()))
        .and_then(|t| t["order_id"].as_str())
        .expect("the paid order is queued")
        .to_owned();
    let owner = app.login(Role::Owner).await;
    let void = json!({
        "reason": "Salah input menu", "step_up_pin": OWNER_PIN, "refund": "gateway_dashboard",
    });
    let (req, _key) = TestApp::with_idempotency_key(
        post_json(&format!("/api/admin/orders/{id}/void"), &void),
        None,
    );
    let res = send(&r, TestApp::with_session(req, &owner)).await;
    assert_eq!(res.status(), 200);
    let payment = read_json(res).await["refund"]["payment_id"]
        .as_str()
        .expect("a pending refund for the paid QRIS order")
        .to_owned();
    let voided = events.order(Duration::from_secs(10)).await;
    assert_eq!(voided["status"], "voided");
    assert_eq!(voided["payment_status"], "paid");
    assert_eq!(voided["refund"]["status"], "pending");
    let void_version = voided["version"].as_i64().unwrap();
    // drain the void's other events (the stream reads the order when it maps an event, so a
    // void event still queued at the mark would already carry the refund)
    while let Some((name, data)) = events.within(Duration::from_millis(500)).await {
        if name == "order" {
            assert_eq!(data["version"], void_version, "the void's own snapshot");
            assert_eq!(data["refund"]["status"], "pending");
        }
    }

    // "Tandai Sudah Dikembalikan"
    let res = send(
        &r,
        TestApp::with_session(
            post_json(
                &format!("/api/admin/payments/{payment}/mark-refunded"),
                &json!({"method": "gateway_dashboard"}),
            ),
            &owner,
        ),
    )
    .await;
    assert_eq!(res.status(), 200);
    let marked = read_json(res).await;
    assert_eq!(marked["status"], "refunded");
    let refunded = events.order(Duration::from_secs(5)).await;
    assert!(
        refunded["version"].as_i64().unwrap() > void_version,
        "a newer version, or 6.5 rule 2 drops it: {refunded}"
    );
    assert_eq!(refunded["status"], "voided");
    assert_eq!(refunded["payment_status"], "refunded");
    assert_eq!(refunded["refund"]["status"], "refunded");
    assert_eq!(refunded["refund"]["refunded_at"], marked["refunded_at"]);
}
