#![cfg(test)]
//! SSE streams per audience (05 6.3; 06 SEC-58 to SEC-60): `hello` first, sanitized payloads,
//! role gating, revocation, per-token and global slot limits, shutdown. Every read is bounded
//! by a timeout; nothing sleeps.

use std::time::Duration;

use axum::response::Response;
use futures::StreamExt;
use serde_json::Value;

use super::*;
use crate::api::TransitionRequest;
use crate::domain::OrderStatus;
use crate::realtime::{SseLimits, SseScope};
use crate::services::{auth, kitchen, menu_query, ordering, staff_events, tv};

/// The client address the streams count against (6.3).
fn ip() -> std::net::IpAddr {
    std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 7))
}

/// A parsed `text/event-stream` body.
pub(crate) struct Sse {
    body: axum::body::BodyDataStream,
    buf: String,
}

impl Sse {
    pub(crate) fn new(res: Response) -> Self {
        assert_eq!(res.headers()["content-type"], "text/event-stream");
        assert_eq!(res.headers()["cache-control"], "no-store");
        Self {
            body: res.into_body().into_data_stream(),
            buf: String::new(),
        }
    }

    /// The next `(event, data)`; `None` once the server ended the stream. Panics when nothing
    /// arrives within 10 s (a bounded wait, not a sleep).
    pub(crate) async fn next(&mut self) -> Option<(String, String)> {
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
                // a frame without `event:` is the `: ka` keep-alive comment
                if let Some(event) = event {
                    return Some((event, data));
                }
                continue;
            }
            let chunk = tokio::time::timeout(Duration::from_secs(10), self.body.next())
                .await
                .expect("no SSE frame within 10 s")?;
            self.buf
                .push_str(std::str::from_utf8(&chunk.unwrap()).unwrap());
        }
    }

    /// The next event; panics when the stream ended.
    pub(crate) async fn event(&mut self) -> (String, Value) {
        let (name, data) = self.next().await.expect("the stream ended");
        let value = serde_json::from_str(&data).unwrap_or(Value::String(data));
        (name, value)
    }

    /// Skips events until `name`, returning every name seen before it.
    pub(crate) async fn until(&mut self, name: &str) -> (Vec<String>, Value) {
        let mut seen = Vec::new();
        loop {
            let (n, v) = self.event().await;
            if n == name {
                return (seen, v);
            }
            seen.push(n);
        }
    }
}

/// A distinctive line note (6.4 tests: a nickname and a note canary never reach the TV).
const NOTE_CANARY: &str = "Sambal dipisah kanari7";

/// Keys and texts a public screen must never carry (06 SEC-58).
fn assert_public_only(v: &Value) {
    const KEYS: [&str; 10] = [
        "nickname",
        "items",
        "lines",
        "total",
        "totals",
        "subtotal",
        "amount",
        "price",
        "table_label",
        "note",
    ];
    match v {
        Value::Object(map) => {
            for (k, inner) in map {
                assert!(
                    !KEYS.contains(&k.as_str()),
                    "public payload carries {k}: {v}"
                );
                assert_public_only(inner);
            }
        }
        Value::Array(list) => list.iter().for_each(assert_public_only),
        Value::String(s) => {
            for secret in ["Budi", "Air Mineral", "Meja", "kanari7", NOTE_CANARY] {
                assert!(!s.contains(secret), "public payload carries {secret}: {s}");
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// 8.C: every TV event's keys are a subset of its 6.4 row, at every level.
fn assert_tv_keys(name: &str, v: &Value) {
    let subset = |v: &Value, allowed: &[&str], what: &str| {
        for k in v
            .as_object()
            .map(|m| m.keys().collect::<Vec<_>>())
            .unwrap_or_default()
        {
            assert!(
                allowed.contains(&k.as_str()),
                "{name} {what} carries {k}: {v}"
            );
        }
    };
    let top: &[&str] = match name {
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
        other => panic!("not a 6.4 TV event: {other}"),
    };
    subset(v, top, "data");
    if let Some(order) = v.get("order") {
        subset(order, &["at_ms", "code", "mode", "no"], "order");
    }
    if let Some(call) = v.get("call") {
        subset(call, &["at_ms", "code", "kind", "speech"], "call");
        if let Some(speech) = call.get("speech") {
            subset(
                speech,
                &["lang", "primary", "recall", "repeat", "spoken_code"],
                "speech",
            );
        }
    }
}

/// No money key at any depth (6.4 K rows, 06 SEC-58).
fn assert_no_money(v: &Value) {
    const MONEY: [&str; 8] = [
        "total",
        "subtotal",
        "unit_price",
        "line_total",
        "amount",
        "price",
        "price_delta",
        "tax_amount",
    ];
    match v {
        Value::Object(map) => {
            for (k, inner) in map {
                assert!(!MONEY.contains(&k.as_str()), "money key {k} in {v}");
                assert_no_money(inner);
            }
        }
        Value::Array(list) => list.iter().for_each(assert_no_money),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

#[tokio::test]
async fn order_stream_says_hello_then_follows_only_its_own_order() {
    let app = TestApp::new().await;
    let s = &app.state;
    let mine = air_order(&app, PaymentMethod::Qris).await;
    let other = air_order(&app, PaymentMethod::Qris).await;
    let seq = s.hub.current_seq();
    let mut sse = Sse::new(
        ordering::order_events(s, &mine.public_token, ip())
            .await
            .unwrap(),
    );
    let (name, hello) = sse.event().await;
    assert_eq!(name, "hello");
    assert_eq!(hello["seq"], seq);
    assert_eq!(hello["boot_id"], s.hub.boot_id.as_ref());
    settle(&app, &other.public_token).await;
    settle(&app, &mine.public_token).await;
    let (name, snap) = sse.event().await;
    assert_eq!(name, "order");
    assert_eq!(
        snap["public_token"],
        mine.public_token.as_str(),
        "other orders never reach it"
    );
    assert_eq!(snap["status"], "queued");
    assert_eq!(snap["queue_code"], "Q-002");
    assert_eq!(
        code(ordering::order_events(s, "tidak-ada", ip()).await),
        ErrorCode::OrderNotFound
    );
}

#[tokio::test]
async fn five_streams_per_order_token() {
    let app = TestApp::new().await;
    let s = &app.state;
    let order = air_order(&app, PaymentMethod::Cash).await;
    let mut open = Vec::new();
    for _ in 0..SseLimits::PER_ORDER {
        open.push(
            ordering::order_events(s, &order.public_token, ip())
                .await
                .unwrap(),
        );
    }
    assert_eq!(
        code(ordering::order_events(s, &order.public_token, ip()).await),
        ErrorCode::RateLimited
    );
    drop(open.pop());
    open.push(
        ordering::order_events(s, &order.public_token, ip())
            .await
            .unwrap(),
    );
}

#[tokio::test]
async fn tv_stream_carries_queue_codes_and_speech_only() {
    let app = TestApp::new().await;
    let s = &app.state;
    let mut sse = Sse::new(tv::tv_events(s, "demo", ip()).await.unwrap());
    let (name, hello) = sse.event().await;
    assert_eq!(name, "hello");
    assert_tv_keys("hello", &hello);
    let air = app.item_id("Air Mineral").await;
    let mut noted = line(&air, 2, vec![]);
    noted.note = Some(NOTE_CANARY.into());
    let mut req = order_req(
        table(&app, 3).await,
        ServiceMode::DineIn,
        PaymentMethod::Qris,
        vec![noted],
        8_000,
    );
    req.nickname = Some("Budi Santoso".into());
    let created = place(&app, req).await;
    assert_eq!(
        created.order.lines[0].note.as_deref(),
        Some(NOTE_CANARY),
        "the canary is stored with the order"
    );
    assert_eq!(created.order.nickname.as_deref(), Some("Budi Santoso"));
    settle(&app, &created.public_token).await;
    let (seen, queued) = sse.until("tv.order_queued").await;
    assert!(seen.iter().all(|n| n.starts_with("tv.")), "{seen:?}");
    assert_eq!(queued["order"]["code"], "A-001");
    assert_public_only(&queued);
    assert_tv_keys("tv.order_queued", &queued);
    let kitchen_s = who(&app, Role::Kitchen).await;
    let id = row(&app, &created.public_token).await.id;
    for (expected, to) in [
        (OrderStatus::Queued, OrderStatus::Preparing),
        (OrderStatus::Preparing, OrderStatus::Ready),
    ] {
        kitchen::transition_order(s, &kitchen_s, &id, TransitionRequest { expected, to })
            .await
            .unwrap();
        app.advance(5_000);
        crate::jobs::announce_held(s).await.unwrap();
    }
    let (_, ready) = sse.until("tv.order_ready").await;
    assert_eq!(
        ready["call"]["speech"]["primary"],
        "Nomor antrean A satu, pesanan siap diambil."
    );
    assert_eq!(ready["call"]["kind"], "first");
    assert_public_only(&ready);
    assert_tv_keys("tv.order_ready", &ready);
    kitchen::announce(s, &kitchen_s, &id).await.unwrap();
    let (_, recalled) = sse.until("tv.order_recalled").await;
    assert_public_only(&recalled);
    assert_tv_keys("tv.order_recalled", &recalled);
    // "Tes Suara di TV" and a settings change reach the TV with their 6.4 keys only
    let manager = who(&app, Role::Manager).await;
    let tested = crate::services::settings::tv_test_voice(s, &manager)
        .await
        .unwrap();
    assert_eq!(tested.delivered_to, 1, "this one open TV stream");
    let (_, test) = sse.until("tv.test").await;
    assert_tv_keys("tv.test", &test);
    crate::services::settings::set_ordering_pause(
        s,
        &manager,
        crate::api::PauseRequest {
            paused: true,
            minutes: None,
        },
    )
    .await
    .unwrap();
    let (_, settings) = sse.until("tv.settings").await;
    assert_tv_keys("tv.settings", &settings);
    assert_public_only(&settings);
    // "Kembalikan" from ready, then ready again and collected: unready and removed
    crate::jobs::day_rollover(s).await.unwrap();
    app.advance(16_000);
    kitchen::transition_order(
        s,
        &kitchen_s,
        &id,
        TransitionRequest {
            expected: OrderStatus::Ready,
            to: OrderStatus::Preparing,
        },
    )
    .await
    .unwrap();
    let (_, unready) = sse.until("tv.order_unready").await;
    assert_tv_keys("tv.order_unready", &unready);
    assert_public_only(&unready);
    for (expected, to) in [
        (OrderStatus::Preparing, OrderStatus::Ready),
        (OrderStatus::Ready, OrderStatus::Completed),
    ] {
        kitchen::transition_order(s, &kitchen_s, &id, TransitionRequest { expected, to })
            .await
            .unwrap();
        app.advance(5_000);
        crate::jobs::announce_held(s).await.unwrap();
    }
    let (_, removed) = sse.until("tv.order_removed").await;
    assert_tv_keys("tv.order_removed", &removed);
    assert_public_only(&removed);
    assert_eq!(removed["code"], "A-001");
    // a new business day resets the screen
    app.advance(14 * 3_600_000);
    assert_eq!(crate::jobs::day_rollover(s).await.unwrap(), 1);
    let (_, reset) = sse.until("tv.reset").await;
    assert_tv_keys("tv.reset", &reset);
    assert_public_only(&reset);
    assert_eq!(reset["business_date"], "2026-11-28");
    assert_eq!(
        code(tv::tv_events(s, "tidak-ada", ip()).await),
        ErrorCode::OutletNotFound
    );
}

#[tokio::test]
async fn tv_stream_ping_and_resync_keep_their_6_4_keys() {
    let app = TestApp::new().await;
    let s = &app.state;
    let outlet = app.outlet().await.id;
    let mut sse = Sse::new(tv::tv_events(s, "demo", ip()).await.unwrap());
    let (name, hello) = sse.event().await;
    assert_eq!(name, "hello");
    assert_tv_keys("hello", &hello);
    // the 15 s tick on a paused clock (the TV mapper builds `ping` without the database); the
    // `: ka` comment before it is skipped by the reader
    tokio::time::pause();
    let (seen, ping) = sse.until("ping").await;
    tokio::time::resume();
    assert!(seen.is_empty(), "{seen:?}");
    assert_tv_keys("ping", &ping);
    assert_public_only(&ping);
    assert!(ping["server_time_ms"].is_i64());
    // a TV that falls more than the hub capacity behind gets `resync`, then the newest events
    for _ in 0..crate::state::HUB_CAPACITY + 5 {
        s.hub
            .publish(&outlet, s.now_ms(), crate::realtime::DomainEvent::TvTest);
    }
    let (name, resync) = sse.event().await;
    assert_eq!(name, "resync");
    assert_tv_keys("resync", &resync);
    assert_eq!(resync["reason"], "lagged");
    assert_eq!(resync["missed"], 5);
    let (name, test) = sse.event().await;
    assert_eq!(name, "tv.test");
    assert_tv_keys("tv.test", &test);
}

#[tokio::test]
async fn staff_streams_gate_money_by_role_and_end_on_logout() {
    let app = TestApp::new().await;
    let s = &app.state;
    let cashier_s = who(&app, Role::Cashier).await;
    let kitchen_s = who(&app, Role::Kitchen).await;
    let mut cash_sse = Sse::new(
        staff_events::staff_events(s, &cashier_s, ip())
            .await
            .unwrap(),
    );
    let mut kitchen_sse = Sse::new(
        staff_events::staff_events(s, &kitchen_s, ip())
            .await
            .unwrap(),
    );
    assert_eq!(cash_sse.event().await.0, "hello");
    assert_eq!(kitchen_sse.event().await.0, "hello");
    let bill = air_order(&app, PaymentMethod::Cash).await;
    paid_dine_in(&app).await;
    let (_, created) = cash_sse.until("cash_bill.created").await;
    assert_eq!(created["bill_code"], bill.order.bill.unwrap().code.as_str());
    let (_, paid) = cash_sse.until("order.paid").await;
    assert_eq!(paid["order"]["total"], 4_000);
    let (seen, paid) = kitchen_sse.until("order.paid").await;
    assert!(
        seen.iter()
            .all(|n| !n.starts_with("cash_bill") && !n.starts_with("payment")),
        "the kitchen never sees cash bills or payments: {seen:?}"
    );
    assert!(
        paid.get("order").is_none(),
        "no StaffOrderView on kitchen streams"
    );
    assert_no_money(&paid["ticket"]);
    assert!(
        paid["ticket"]["items"]
            .as_array()
            .is_some_and(|i| !i.is_empty())
    );
    auth::logout(s, &unlockable(&kitchen_s)).await.unwrap();
    let (_, ended) = kitchen_sse.until("session.ended").await;
    assert_eq!(ended["reason"], "revoked");
    assert!(
        kitchen_sse.next().await.is_none(),
        "a revoked session's stream ends after session.ended"
    );
    // the cashier's stream stays open
    air_order(&app, PaymentMethod::Cash).await;
    cash_sse.until("cash_bill.created").await;
}

#[tokio::test]
async fn menu_stream_sends_availability() {
    let app = TestApp::new().await;
    let s = &app.state;
    let mut sse = Sse::new(menu_query::menu_events(s, "demo", ip()).await.unwrap());
    assert_eq!(sse.event().await.0, "hello");
    let kitchen_s = who(&app, Role::Kitchen).await;
    let air = app.item_id("Air Mineral").await;
    kitchen::set_item_availability(s, &kitchen_s, &air, false)
        .await
        .unwrap();
    let (_, v) = sse.until("availability").await;
    assert_eq!(v["items"][0]["id"], air.as_str());
    assert_eq!(v["items"][0]["available"], false);
    assert_eq!(
        code(menu_query::menu_events(s, "tidak-ada", ip()).await),
        ErrorCode::OutletNotFound
    );
}

#[tokio::test]
async fn no_free_slot_answers_service_busy() {
    let app = TestApp::new().await;
    let s = &app.state;
    let order = air_order(&app, PaymentMethod::Cash).await;
    let staff = who(&app, Role::Cashier).await;
    // every one of the 1000 slots taken by other clients (250 per address, under the 300 cap)
    let mut all = Vec::with_capacity(SseLimits::GLOBAL);
    for n in 0..SseLimits::GLOBAL {
        let [hi, lo] = u16::try_from(n).unwrap().to_be_bytes();
        let other = std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 9, hi, lo));
        all.push(s.sse.acquire(other, SseScope::Menu).unwrap());
    }
    assert_eq!(
        code(tv::tv_events(s, "demo", ip()).await),
        ErrorCode::ServiceBusy
    );
    assert_eq!(
        code(menu_query::menu_events(s, "demo", ip()).await),
        ErrorCode::ServiceBusy
    );
    assert_eq!(
        code(staff_events::staff_events(s, &staff, ip()).await),
        ErrorCode::ServiceBusy
    );
    for _ in 0..=SseLimits::PER_ORDER {
        assert_eq!(
            code(ordering::order_events(s, &order.public_token, ip()).await),
            ErrorCode::ServiceBusy,
            "a refused stream gives its per-token slot back"
        );
    }
    drop(all);
    ordering::order_events(s, &order.public_token, ip())
        .await
        .unwrap();
}

#[tokio::test]
async fn shutdown_ends_open_streams() {
    let app = TestApp::new().await;
    let s = &app.state;
    let mut sse = Sse::new(tv::tv_events(s, "demo", ip()).await.unwrap());
    assert_eq!(sse.event().await.0, "hello");
    app.shutdown();
    assert!(sse.next().await.is_none());
}
