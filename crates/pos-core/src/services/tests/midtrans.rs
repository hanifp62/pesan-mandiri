#![cfg(test)]
//! Payment pipeline against a local axum mock of the Midtrans Core API (05 13.1 "Payment
//! pipeline"; 06 SEC-16 to SEC-24).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};
use tokio::sync::Notify;

use super::*;
use crate::domain::limits::EXPIRY_GRACE_MS;
use crate::domain::{AttemptStatus, EventOutcome, OrderStatus, PaymentStatus};
use crate::payments::midtrans_signature;
use crate::services::ordering::QrImageSource;
use crate::services::payments::{
    NotificationAck, handle_midtrans_notification, process_payment_events,
};
use crate::services::{cashier, ordering};

const KEY: &str = "SB-Mid-server-TEST-KEY";

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum ChargeMode {
    #[default]
    Ok,
    NoQrString,
    /// No `qr_string` and a `generate-qr-code` URL outside `midtrans.com` (7.1).
    ForeignQrUrl,
    Http500,
    Reject,
}

/// What `GET /qr/{name}` answers.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum QrBody {
    #[default]
    Png,
    Text,
    Jpeg,
    /// A PNG over the 512 KiB cap.
    Huge,
}

#[derive(Default)]
struct Script {
    requests: Vec<String>,
    amounts: HashMap<String, i64>,
    status: HashMap<String, Value>,
    status_failures: usize,
    /// `POST /v2/{id}/expire` answers 500 this many more times.
    expire_failures: usize,
    charge: ChargeMode,
    hold_charge: bool,
    qr: QrBody,
    /// `Authorization` header values seen by the QR route.
    qr_auth: Vec<Option<String>>,
}

#[derive(Clone)]
struct Mock {
    script: Arc<Mutex<Script>>,
    received: Arc<Notify>,
    release: Arc<Notify>,
    base: String,
}

impl Mock {
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let mock = Self {
            script: Arc::new(Mutex::new(Script::default())),
            received: Arc::new(Notify::new()),
            release: Arc::new(Notify::new()),
            base,
        };
        let app = Router::new()
            .route("/v2/charge", post(charge))
            .route("/v2/{id}/status", get(status))
            .route("/v2/{id}/cancel", post(cancel))
            .route("/v2/{id}/expire", post(expire))
            .route("/qr/{name}", get(qr))
            .with_state(mock.clone());
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        mock
    }

    fn with<R>(&self, f: impl FnOnce(&mut Script) -> R) -> R {
        let mut guard = self.script.lock().unwrap();
        f(&mut guard)
    }

    fn requests(&self) -> Vec<String> {
        self.with(|s| s.requests.clone())
    }

    /// Scripts the status answer of one attempt.
    fn set_status(&self, id: &str, tx_status: &str, gross: Option<&str>) {
        let id = id.to_owned();
        let tx = tx_status.to_owned();
        let gross = gross.map(str::to_owned);
        self.with(move |s| {
            let amount = s.amounts.get(&id).copied().unwrap_or(0);
            let gross = gross.unwrap_or_else(|| format!("{amount}.00"));
            let code = if tx == "settlement" { "200" } else { "201" };
            s.status.insert(
                id.clone(),
                json!({
                    "status_code": code, "transaction_status": tx, "order_id": id,
                    "transaction_id": format!("tx-{id}"), "gross_amount": gross,
                    "fraud_status": "accept", "currency": "IDR",
                }),
            );
        });
    }
}

fn pending_body(id: &str, amount: i64) -> Value {
    json!({
        "status_code": "201", "transaction_status": "pending", "order_id": id,
        "transaction_id": format!("tx-{id}"), "gross_amount": format!("{amount}.00"),
    })
}

async fn charge(State(m): State<Mock>, Json(body): Json<Value>) -> Response {
    assert!(
        body.get("customer_details").is_none() && body.get("item_details").is_none(),
        "06 SEC-20"
    );
    let order_id = body["transaction_details"]["order_id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let amount = body["transaction_details"]["gross_amount"]
        .as_i64()
        .unwrap_or(0);
    let (mode, hold) = m.with(|s| {
        s.requests.push("POST /v2/charge".into());
        s.amounts.insert(order_id.clone(), amount);
        (s.charge, s.hold_charge)
    });
    if hold {
        m.received.notify_one();
        m.release.notified().await;
    }
    let ok = |actions: Value, qr: Option<&str>| {
        let mut v = json!({
            "status_code": "201", "status_message": "QRIS transaction is created",
            "transaction_id": format!("tx-{order_id}"), "order_id": order_id,
            "gross_amount": format!("{amount}.00"), "transaction_status": "pending",
            "actions": actions,
        });
        if let Some(q) = qr {
            v["qr_string"] = json!(q);
        }
        Json(v).into_response()
    };
    match mode {
        ChargeMode::Ok => ok(json!([]), Some("00020101021226-MOCK")),
        ChargeMode::NoQrString => ok(
            json!([{ "name": "generate-qr-code", "url": format!("{}/qr/{order_id}.png", m.base) }]),
            None,
        ),
        ChargeMode::ForeignQrUrl => ok(
            json!([{ "name": "generate-qr-code", "url": "https://qr.example.test/x.png" }]),
            None,
        ),
        ChargeMode::Http500 => (StatusCode::INTERNAL_SERVER_ERROR, "down").into_response(),
        ChargeMode::Reject => {
            Json(json!({"status_code": "400", "status_message": "bad"})).into_response()
        }
    }
}

async fn status(State(m): State<Mock>, Path(id): Path<String>) -> Response {
    let answer = m.with(|s| {
        s.requests.push(format!("GET /v2/{id}/status"));
        if s.status_failures > 0 {
            s.status_failures -= 1;
            return None;
        }
        Some(
            s.status
                .get(&id)
                .cloned()
                .unwrap_or_else(|| pending_body(&id, s.amounts.get(&id).copied().unwrap_or(0))),
        )
    });
    match answer {
        Some(v) => Json(v).into_response(),
        None => (StatusCode::INTERNAL_SERVER_ERROR, "down").into_response(),
    }
}

async fn cancel(State(m): State<Mock>, Path(id): Path<String>) -> Response {
    let settled = m.with(|s| {
        s.requests.push(format!("POST /v2/{id}/cancel"));
        s.status
            .get(&id)
            .is_some_and(|v| v["transaction_status"] == "settlement")
    });
    if settled {
        return Json(json!({"status_code": "412", "status_message": "cannot modify"}))
            .into_response();
    }
    Json(json!({"status_code": "200", "transaction_status": "cancel", "order_id": id}))
        .into_response()
}

async fn expire(State(m): State<Mock>, Path(id): Path<String>) -> Response {
    let (settled, amount, down) = m.with(|s| {
        s.requests.push(format!("POST /v2/{id}/expire"));
        let down = s.expire_failures > 0;
        if down {
            s.expire_failures -= 1;
        }
        (
            s.status
                .get(&id)
                .is_some_and(|v| v["transaction_status"] == "settlement"),
            s.amounts.get(&id).copied().unwrap_or(0),
            down,
        )
    });
    if down {
        return (StatusCode::INTERNAL_SERVER_ERROR, "down").into_response();
    }
    if settled {
        return Json(json!({"status_code": "412", "status_message": "cannot modify"}))
            .into_response();
    }
    m.set_status(&id, "expire", None);
    Json(json!({
        "status_code": "407", "transaction_status": "expire", "order_id": id,
        "transaction_id": format!("tx-{id}"), "gross_amount": format!("{amount}.00"),
    }))
    .into_response()
}

async fn qr(
    State(m): State<Mock>,
    Path(_name): Path<String>,
    headers: axum::http::HeaderMap,
) -> Response {
    let auth = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let body = m.with(|s| {
        s.qr_auth.push(auth);
        s.qr
    });
    let png = vec![0x89_u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    match body {
        QrBody::Png => ([(header::CONTENT_TYPE, "image/png")], png).into_response(),
        QrBody::Text => ([(header::CONTENT_TYPE, "text/plain")], "nope").into_response(),
        QrBody::Jpeg => ([(header::CONTENT_TYPE, "image/jpeg")], png).into_response(),
        QrBody::Huge => {
            let mut big = png;
            big.resize(crate::payments::QR_IMAGE_MAX_BYTES + 1, 0);
            ([(header::CONTENT_TYPE, "image/png")], big).into_response()
        }
    }
}

fn webhook_ip() -> std::net::IpAddr {
    std::net::IpAddr::V4(std::net::Ipv4Addr::new(103, 208, 23, 6))
}

async fn midtrans_app(m: &Mock) -> TestApp {
    let app = TestApp::with_env(&[
        ("POS_PAYMENT_MODE", "midtrans"),
        ("MIDTRANS_SERVER_KEY", KEY),
        ("MIDTRANS_BASE_URL_OVERRIDE", m.base.as_str()),
        ("POS_PUBLIC_BASE_URL", "https://pos.example.test"),
    ])
    .await;
    assert!(matches!(
        crate::seed::seed_demo(&app.state, None).await.unwrap(),
        crate::seed::SeedOutcome::Demo { .. }
    ));
    app
}

fn notification(
    order_id: &str,
    status_code: &str,
    gross: &str,
    tx_status: &str,
    key: &str,
) -> String {
    json!({
        "transaction_time": "2026-11-27 10:00:00", "transaction_status": tx_status,
        "transaction_id": format!("tx-{order_id}"), "status_message": "notification",
        "status_code": status_code, "signature_key": midtrans_signature(order_id, status_code, gross, key),
        "payment_type": "qris", "order_id": order_id, "merchant_id": "G1", "gross_amount": gross,
        "fraud_status": "accept", "currency": "IDR", "acquirer": "gopay", "new_field": {"x": 1},
    })
    .to_string()
}

async fn provider_ref(app: &TestApp, token: &str) -> String {
    let order = row(app, token).await;
    repo::payments::latest_for_order(app.state.db.read(), &order.id)
        .await
        .unwrap()
        .unwrap()
        .provider_ref
        .unwrap()
}

async fn event_outcomes(app: &TestApp) -> Vec<Option<EventOutcome>> {
    sqlx::query_scalar("SELECT outcome FROM payment_events ORDER BY id")
        .fetch_all(app.state.db.read())
        .await
        .unwrap()
}

#[tokio::test]
async fn notification_stored_once_and_settled_with_the_fetched_status() {
    let m = Mock::start().await;
    let app = midtrans_app(&m).await;
    let s = &app.state;
    let order = air_order(&app, PaymentMethod::Qris).await;
    let q = order.order.qris.clone().unwrap();
    assert_eq!(q.status, AttemptStatus::Pending);
    let gw = provider_ref(&app, &order.public_token).await;
    assert!(
        gw.starts_with("PM-") && gw != order.public_token,
        "06 SEC-20 gateway id"
    );
    match ordering::qris_image(s, &order.public_token).await.unwrap() {
        QrImageSource::Payload(p) => assert_eq!(p, "00020101021226-MOCK"),
        QrImageSource::Png(_) => panic!("qr_string preferred"),
    }
    m.set_status(&gw, "settlement", None);
    let body = notification(&gw, "200", "4000.00", "settlement", KEY);
    for _ in 0..3 {
        assert_eq!(
            handle_midtrans_notification(s, body.as_bytes(), webhook_ip()).await,
            NotificationAck::STORED
        );
    }
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM payment_events")
        .fetch_one(s.db.read())
        .await
        .unwrap();
    assert_eq!(
        stored, 1,
        "duplicates of the same status are stored once (06 SEC-18)"
    );
    assert_eq!(process_payment_events(s).await.unwrap(), 1);
    let snap = ordering::order_snapshot(s, &order.public_token)
        .await
        .unwrap();
    assert_eq!(snap.status, OrderStatus::Queued);
    assert_eq!(snap.payment_status, PaymentStatus::Paid);
    assert_eq!(snap.queue_code.as_deref(), Some("Q-001"));
    assert_eq!(
        event_outcomes(&app).await,
        vec![Some(EventOutcome::Applied)]
    );
    assert!(
        audit_actions(&app)
            .await
            .contains(&"payment.settled".to_owned())
    );
    // a repeated settlement is a no-op: no second queue number
    let again = notification(&gw, "200", "4000.00", "settlement", KEY).replace("tx-", "tx2-");
    assert_eq!(
        handle_midtrans_notification(s, again.as_bytes(), webhook_ip()).await,
        NotificationAck::STORED
    );
    process_payment_events(s).await.unwrap();
    let paid: i64 = sqlx::query_scalar("SELECT count(*) FROM payments WHERE status = 'paid'")
        .fetch_one(s.db.read())
        .await
        .unwrap();
    assert_eq!(paid, 1);
    assert_eq!(
        event_outcomes(&app).await.last().cloned().flatten(),
        Some(EventOutcome::NoChange)
    );
}

/// 2.12 `outlet_id` (VC-02): a verified notification names the outlet of its payment on the
/// request span; one for an unknown attempt or with a bad signature names no outlet.
#[tokio::test]
async fn a_notification_names_the_outlet_of_its_payment() {
    use super::logging::{identity_of, span_identity};
    let m = Mock::start().await;
    let app = midtrans_app(&m).await;
    let s = &app.state;
    let outlet = app.outlet().await;
    let order = air_order(&app, PaymentMethod::Qris).await;
    let gw = provider_ref(&app, &order.public_token).await;
    m.set_status(&gw, "settlement", None);
    let body = notification(&gw, "200", "4000.00", "settlement", KEY);
    let (ack, seen) = identity_of(handle_midtrans_notification(
        s,
        body.as_bytes(),
        webhook_ip(),
    ))
    .await;
    assert_eq!(ack, NotificationAck::STORED);
    assert_eq!(span_identity(&seen), (Some(outlet.id.clone()), None));
    for (body, expected) in [
        (
            notification("PM-AAAAAAAAAAAA", "200", "4000.00", "settlement", KEY),
            NotificationAck::UNKNOWN_PAYMENT,
        ),
        (
            notification(&gw, "200", "4000.00", "settlement", "SB-Mid-server-OTHER"),
            NotificationAck::INVALID_SIGNATURE,
        ),
    ] {
        let (ack, seen) = identity_of(handle_midtrans_notification(
            s,
            body.as_bytes(),
            webhook_ip(),
        ))
        .await;
        assert_eq!(ack, expected);
        assert_eq!(
            seen,
            vec![],
            "an unverified or unknown notification names no outlet"
        );
    }
}

#[tokio::test]
async fn invalid_signature_malformed_and_disabled_notifications() {
    let m = Mock::start().await;
    let app = midtrans_app(&m).await;
    let s = &app.state;
    let order = air_order(&app, PaymentMethod::Qris).await;
    let gw = provider_ref(&app, &order.public_token).await;
    let forged = notification(&gw, "200", "4000.00", "settlement", "SB-Mid-server-WRONG");
    assert_eq!(
        handle_midtrans_notification(s, forged.as_bytes(), webhook_ip()).await,
        NotificationAck::INVALID_SIGNATURE
    );
    let tampered =
        notification(&gw, "200", "4000.00", "settlement", KEY).replace("4000.00", "1.00");
    assert_eq!(
        handle_midtrans_notification(s, tampered.as_bytes(), webhook_ip()).await,
        NotificationAck::INVALID_SIGNATURE
    );
    assert_eq!(
        handle_midtrans_notification(s, b"{not json", webhook_ip()).await,
        NotificationAck::MALFORMED
    );
    assert_eq!(
        handle_midtrans_notification(s, br#"{"order_id":"x"}"#, webhook_ip()).await,
        NotificationAck::MALFORMED
    );
    let huge = vec![b' '; crate::services::payments::MAX_NOTIFICATION_BYTES + 1];
    assert_eq!(
        handle_midtrans_notification(s, &huge, webhook_ip()).await,
        NotificationAck::TOO_LARGE,
        "06 SEC-30: 413 above 16 KiB"
    );
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM payment_events")
        .fetch_one(s.db.read())
        .await
        .unwrap();
    assert_eq!(
        stored, 0,
        "nothing stored without a valid signature (06 SEC-16)"
    );
    assert_eq!(
        ordering::order_snapshot(s, &order.public_token)
            .await
            .unwrap()
            .status,
        OrderStatus::PendingPayment
    );
    // an attempt of another environment: acknowledged, audited, nothing applied
    let unknown = notification("PM-AAAAAAAAAAAA", "200", "4000.00", "settlement", KEY);
    assert_eq!(
        handle_midtrans_notification(s, unknown.as_bytes(), webhook_ip()).await,
        NotificationAck::UNKNOWN_PAYMENT
    );
    assert!(
        audit_actions(&app)
            .await
            .contains(&"payment.unknown_attempt".to_owned())
    );
    assert_eq!(
        NotificationAck::INVALID_SIGNATURE.status(),
        StatusCode::UNAUTHORIZED
    );
    // the simulator has no webhook
    let sim = TestApp::new().await;
    assert_eq!(
        handle_midtrans_notification(&sim.state, b"{}", webhook_ip()).await,
        NotificationAck::NOT_ENABLED
    );
    // 5.1: every answer of the webhook route is no-store; only 200 has a body, only 429 has
    // Retry-After (4.5)
    assert_ack_response(handle_midtrans_notification(s, forged.as_bytes(), webhook_ip()).await)
        .await;
    assert_ack_response(handle_midtrans_notification(s, unknown.as_bytes(), webhook_ip()).await)
        .await;
    for ack in [
        NotificationAck::STORED,
        NotificationAck::MALFORMED,
        NotificationAck::TOO_LARGE,
        NotificationAck::NOT_ENABLED,
        NotificationAck::STORE_FAILED,
        NotificationAck::rate_limited(7),
    ] {
        assert_ack_response(ack).await;
    }
}

/// The HTTP answer of one acknowledgement (4.2 `NotificationAck`, 5.1, 7.3).
async fn assert_ack_response(ack: NotificationAck) {
    let res = ack.into_response();
    let status = res.status();
    assert_eq!(status, ack.status());
    assert_eq!(
        res.headers()[header::CACHE_CONTROL],
        "no-store",
        "{status} without no-store"
    );
    let retry_after = res
        .headers()
        .get(header::RETRY_AFTER)
        .map(|v| v.to_str().unwrap().to_owned());
    let body = axum::body::to_bytes(res.into_body(), 1024).await.unwrap();
    if status == StatusCode::OK {
        assert_eq!(&body[..], br#"{"ok":true}"#);
    } else {
        assert!(body.is_empty(), "{status} has a body");
    }
    if status == StatusCode::TOO_MANY_REQUESTS {
        assert_eq!(retry_after.as_deref(), Some("7"));
    } else {
        assert_eq!(retry_after, None, "{status} has Retry-After");
    }
}

#[tokio::test]
async fn out_of_order_delivery_and_amount_mismatch() {
    let m = Mock::start().await;
    let app = midtrans_app(&m).await;
    let s = &app.state;
    // settlement first, then a late "pending": monotonic, stays paid
    let a = air_order(&app, PaymentMethod::Qris).await;
    let gw = provider_ref(&app, &a.public_token).await;
    m.set_status(&gw, "settlement", None);
    handle_midtrans_notification(
        s,
        notification(&gw, "200", "4000.00", "settlement", KEY).as_bytes(),
        webhook_ip(),
    )
    .await;
    handle_midtrans_notification(
        s,
        notification(&gw, "201", "4000.00", "pending", KEY).as_bytes(),
        webhook_ip(),
    )
    .await;
    process_payment_events(s).await.unwrap();
    let snap = ordering::order_snapshot(s, &a.public_token).await.unwrap();
    assert_eq!(snap.payment_status, PaymentStatus::Paid);
    assert_eq!(
        event_outcomes(&app).await,
        vec![Some(EventOutcome::Applied), Some(EventOutcome::NoChange)]
    );
    // the gateway reports another amount: recorded, audited, not applied (06 SEC-17)
    let b = air_order(&app, PaymentMethod::Qris).await;
    let gw_b = provider_ref(&app, &b.public_token).await;
    m.set_status(&gw_b, "settlement", Some("1.00"));
    handle_midtrans_notification(
        s,
        notification(&gw_b, "200", "4000.00", "settlement", KEY).as_bytes(),
        webhook_ip(),
    )
    .await;
    process_payment_events(s).await.unwrap();
    assert_eq!(
        ordering::order_snapshot(s, &b.public_token)
            .await
            .unwrap()
            .status,
        OrderStatus::PendingPayment
    );
    assert_eq!(
        event_outcomes(&app).await.last().cloned().flatten(),
        Some(EventOutcome::AmountMismatch)
    );
    assert!(
        audit_actions(&app)
            .await
            .contains(&"payment.amount_mismatch".to_owned())
    );
    // the notification body said settlement but the status API still reports a pending charge, so nothing is applied
    let c = air_order(&app, PaymentMethod::Qris).await;
    let gw_c = provider_ref(&app, &c.public_token).await;
    handle_midtrans_notification(
        s,
        notification(&gw_c, "200", "4000.00", "settlement", KEY).as_bytes(),
        webhook_ip(),
    )
    .await;
    process_payment_events(s).await.unwrap();
    assert_eq!(
        ordering::order_snapshot(s, &c.public_token)
            .await
            .unwrap()
            .payment_status,
        PaymentStatus::Pending
    );
}

#[tokio::test]
async fn status_fetch_failure_is_retried() {
    let m = Mock::start().await;
    let app = midtrans_app(&m).await;
    let s = &app.state;
    let a = air_order(&app, PaymentMethod::Qris).await;
    let gw = provider_ref(&app, &a.public_token).await;
    m.set_status(&gw, "settlement", None);
    m.with(|x| x.status_failures = 1);
    handle_midtrans_notification(
        s,
        notification(&gw, "200", "4000.00", "settlement", KEY).as_bytes(),
        webhook_ip(),
    )
    .await;
    assert_eq!(process_payment_events(s).await.unwrap(), 0);
    let attempts: i64 = sqlx::query_scalar("SELECT attempts FROM payment_events")
        .fetch_one(s.db.read())
        .await
        .unwrap();
    assert_eq!(attempts, 1);
    assert_eq!(
        ordering::order_snapshot(s, &a.public_token)
            .await
            .unwrap()
            .payment_status,
        PaymentStatus::Pending
    );
    assert_eq!(
        process_payment_events(s).await.unwrap(),
        0,
        "7.3: an unprocessed row waits 30 s between tries"
    );
    app.advance(30_000);
    assert_eq!(
        process_payment_events(s).await.unwrap(),
        1,
        "retried once the 30 s passed"
    );
    assert_eq!(
        ordering::order_snapshot(s, &a.public_token)
            .await
            .unwrap()
            .payment_status,
        PaymentStatus::Paid
    );
}

#[tokio::test]
async fn switch_to_cash_checks_expires_then_late_settlement_is_paid_unapplied() {
    let m = Mock::start().await;
    let app = midtrans_app(&m).await;
    let s = &app.state;
    let a = air_order(&app, PaymentMethod::Qris).await;
    let gw = provider_ref(&app, &a.public_token).await;
    fresh(
        ordering::change_payment(s, &a.public_token, PaymentMethod::Cash, &idem())
            .await
            .unwrap(),
    );
    assert_eq!(
        m.requests(),
        vec![
            "POST /v2/charge".to_owned(),
            format!("GET /v2/{gw}/status"),
            format!("POST /v2/{gw}/expire"),
        ],
        "06 SEC-21: status check, then expire, then the bill code"
    );
    let cashier_s = who(&app, Role::Cashier).await;
    let id = row(&app, &a.public_token).await.id;
    cashier::confirm_cash(
        s,
        &cashier_s,
        &id,
        crate::api::ConfirmCashRequest {
            amount_received: 5_000,
            ack_unavailable_items: false,
            expected_total: 4_000,
        },
        &idem(),
    )
    .await
    .unwrap();
    // the customer had also paid the QR: the money is recorded, flagged and reported
    m.set_status(&gw, "settlement", None);
    let mut rx = s.hub.subscribe();
    handle_midtrans_notification(
        s,
        notification(&gw, "200", "4000.00", "settlement", KEY).as_bytes(),
        webhook_ip(),
    )
    .await;
    process_payment_events(s).await.unwrap();
    let attempt = repo::payments::get_by_provider_ref(s.db.read(), &gw)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(attempt.status, AttemptStatus::PaidUnapplied);
    let mut saw_refund = false;
    while let Ok(env) = rx.try_recv() {
        if matches!(
            env.event,
            crate::realtime::DomainEvent::PaymentNeedsRefund { .. }
        ) {
            saw_refund = true;
        }
    }
    assert!(saw_refund, "staff alert payment.needs_refund");
    assert!(
        audit_actions(&app)
            .await
            .contains(&"payment.double".to_owned())
    );
    let owner = who(&app, Role::Owner).await;
    let report = crate::services::reports::daily_report(s, &owner, "2026-11-27")
        .await
        .unwrap();
    assert_eq!(report.refunds_needed.len(), 1);
    assert_eq!(report.refunds_needed[0].amount, 4_000);
    assert_eq!(
        report.totals.paid_orders, 1,
        "the order was paid once, in cash"
    );
}

#[tokio::test]
async fn charge_failures_return_201_with_payment_error() {
    let m = Mock::start().await;
    let app = midtrans_app(&m).await;
    m.with(|x| x.charge = ChargeMode::Http500);
    let down = air_order(&app, PaymentMethod::Qris).await;
    let pe = down.order.payment_error.clone().unwrap();
    assert_eq!(pe.code, ErrorCode::GatewayUnavailable);
    assert!(pe.retryable);
    let failed = down.order.qris.clone().unwrap();
    assert_eq!(failed.status, AttemptStatus::Failed);
    assert!(
        !failed.qr_shown,
        "the charge failed before any QR existed: C-07's 'belum ada saldo terpotong' is honest"
    );
    assert_eq!(
        down.order.switchable_to,
        Some(PaymentMethod::Cash),
        "always an exit to cash"
    );
    m.with(|x| x.charge = ChargeMode::Reject);
    let rejected = air_order(&app, PaymentMethod::Qris).await;
    let pe = rejected.order.payment_error.clone().unwrap();
    assert_eq!(pe.code, ErrorCode::GatewayRejected);
    assert!(!pe.retryable);
    m.with(|x| x.charge = ChargeMode::Ok);
    let retry = fresh(
        ordering::change_payment(&app.state, &down.public_token, PaymentMethod::Qris, &idem())
            .await
            .unwrap(),
    );
    assert_eq!(retry.payment_status, PaymentStatus::Pending);
    assert!(
        retry.qris.unwrap().qr_shown,
        "the retried charge reached pending with a QR (10.0 honesty rule)"
    );
}

#[tokio::test]
async fn sweeper_rechecks_and_expires_at_the_gateway() {
    let m = Mock::start().await;
    let app = midtrans_app(&m).await;
    let s = &app.state;
    let paid_late = air_order(&app, PaymentMethod::Qris).await;
    let expired = air_order(&app, PaymentMethod::Qris).await;
    let gw_paid = provider_ref(&app, &paid_late.public_token).await;
    let gw_exp = provider_ref(&app, &expired.public_token).await;
    m.set_status(&gw_paid, "settlement", None);
    app.advance(15 * 60_000 + EXPIRY_GRACE_MS);
    let report = crate::jobs::sweep_expired(s).await.unwrap();
    assert_eq!((report.qris_expired, report.qris_settled), (1, 1));
    let p = ordering::order_snapshot(s, &paid_late.public_token)
        .await
        .unwrap();
    assert_eq!(
        p.status,
        OrderStatus::Queued,
        "a settlement found at the deadline wins (06 SEC-22)"
    );
    let e = ordering::order_snapshot(s, &expired.public_token)
        .await
        .unwrap();
    assert_eq!(e.status, OrderStatus::Cancelled);
    assert_eq!(e.payment_status, PaymentStatus::Expired);
    let reqs = m.requests();
    assert!(reqs.contains(&format!("POST /v2/{gw_exp}/expire")));
    assert!(!reqs.contains(&format!("POST /v2/{gw_paid}/expire")));
}

#[tokio::test]
async fn customer_cancel_of_a_settled_charge_settles_and_answers_already_paid() {
    let m = Mock::start().await;
    let app = midtrans_app(&m).await;
    let s = &app.state;
    let a = air_order(&app, PaymentMethod::Qris).await;
    let gw = provider_ref(&app, &a.public_token).await;
    m.set_status(&gw, "settlement", None);
    // 7.4 step 2: the gateway says paid, so the settlement is applied and nothing is cancelled
    let err = ordering::cancel_by_customer(s, &a.public_token, &idem())
        .await
        .unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::OrderAlreadyPaid);
    let queue_code = row(&app, &a.public_token).await.queue_code.unwrap();
    assert_eq!(
        err.details().and_then(|d| d.get("queue_code").cloned()),
        Some(serde_json::json!(queue_code))
    );
    assert_eq!(
        ordering::order_snapshot(s, &a.public_token)
            .await
            .unwrap()
            .status,
        OrderStatus::Queued
    );
    // 7.4 steps 2, 3 and 5: a still-pending charge is checked, then expired at the gateway,
    // then the order is cancelled locally
    let b = air_order(&app, PaymentMethod::Qris).await;
    let gw_b = provider_ref(&app, &b.public_token).await;
    ordering::cancel_by_customer(s, &b.public_token, &idem())
        .await
        .unwrap();
    let calls: Vec<String> = m
        .requests()
        .into_iter()
        .filter(|r| r.contains(&gw_b))
        .collect();
    assert_eq!(
        calls,
        vec![
            format!("GET /v2/{gw_b}/status"),
            format!("POST /v2/{gw_b}/expire")
        ]
    );
    let closed =
        repo::payments::latest_for_order(s.db.read(), &row(&app, &b.public_token).await.id)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(closed.status, AttemptStatus::Cancelled);
    assert_ne!(closed.gateway_status.as_deref(), Some("expire_pending"));
    assert_eq!(
        row(&app, &b.public_token).await.status,
        OrderStatus::Cancelled
    );
    // the customer's "Cek Status" applies a settlement at most once per 10 s per order
    let c = air_order(&app, PaymentMethod::Qris).await;
    let gw_c = provider_ref(&app, &c.public_token).await;
    m.set_status(&gw_c, "settlement", None);
    let checked = ordering::check_payment(s, &c.public_token).await.unwrap();
    assert_eq!(checked.payment_status, PaymentStatus::Paid);
    let before = m.requests().len();
    app.advance(5_000);
    ordering::check_payment(s, &c.public_token).await.unwrap();
    assert_eq!(
        m.requests().len(),
        before,
        "a paid order is answered from local state"
    );
}

#[tokio::test]
async fn slow_gateway_gives_idempotency_in_progress() {
    let m = Mock::start().await;
    let app = midtrans_app(&m).await;
    m.with(|x| x.hold_charge = true);
    let air = app.item_id("Air Mineral").await;
    let req = order_req(
        counter(&app),
        ServiceMode::Takeaway,
        PaymentMethod::Qris,
        vec![line(&air, 1, vec![])],
        4_000,
    );
    let key = idem();
    let state = app.state.clone();
    let (req2, key2) = (req.clone(), key.clone());
    let first =
        tokio::spawn(async move { ordering::place_order(&state, req2, ctx(1), &key2).await });
    m.received.notified().await;
    assert_eq!(
        code(ordering::place_order(&app.state, req, ctx(1), &key).await),
        ErrorCode::IdempotencyInProgress
    );
    m.release.notify_one();
    let created = fresh(first.await.unwrap().unwrap());
    assert_eq!(created.order.payment_status, PaymentStatus::Pending);
}

#[tokio::test]
async fn qr_image_is_proxied_when_the_charge_has_no_qr_string() {
    let m = Mock::start().await;
    let app = midtrans_app(&m).await;
    let s = &app.state;
    m.with(|x| x.charge = ChargeMode::NoQrString);
    let a = air_order(&app, PaymentMethod::Qris).await;
    match ordering::qris_image(s, &a.public_token).await.unwrap() {
        QrImageSource::Png(bytes) => assert!(bytes.starts_with(&[0x89, b'P'])),
        QrImageSource::Payload(_) => panic!("no qr_string in this charge"),
    }
    assert_eq!(
        m.with(|x| x.qr_auth.clone()),
        vec![None],
        "7.1: the proxy never sends the server key"
    );
    // cached per attempt: a second view does not fetch again
    m.with(|x| x.qr = QrBody::Text);
    assert!(matches!(
        ordering::qris_image(s, &a.public_token).await.unwrap(),
        QrImageSource::Png(_)
    ));
    assert_eq!(m.with(|x| x.qr_auth.len()), 1);
    assert_eq!(s.qr_png_cache.len(), 1);
    // another attempt: not image/png, image/jpeg and over 512 KiB are refused
    for body in [QrBody::Text, QrBody::Jpeg, QrBody::Huge] {
        m.with(|x| x.qr = body);
        let b = air_order(&app, PaymentMethod::Qris).await;
        assert_eq!(
            code(ordering::qris_image(s, &b.public_token).await),
            ErrorCode::GatewayRejected
        );
    }
    // the cache entry is dropped at the attempt's expires_at
    app.advance(16 * 60_000);
    assert!(
        s.qr_png_cache
            .get(
                &repo::payments::latest_for_order(
                    s.db.read(),
                    &row(&app, &a.public_token).await.id
                )
                .await
                .unwrap()
                .unwrap()
                .id,
                s.now_ms()
            )
            .is_none()
    );
}

#[tokio::test]
async fn a_foreign_qr_image_url_fails_the_charge() {
    let m = Mock::start().await;
    let app = midtrans_app(&m).await;
    m.with(|x| x.charge = ChargeMode::ForeignQrUrl);
    let a = air_order(&app, PaymentMethod::Qris).await;
    assert_eq!(a.order.payment_status, PaymentStatus::Failed);
    let pe = a.order.payment_error.clone().unwrap();
    assert_eq!((pe.code, pe.retryable), (ErrorCode::GatewayRejected, false));
    let attempt =
        repo::payments::latest_for_order(app.state.db.read(), &row(&app, &a.public_token).await.id)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(attempt.status, AttemptStatus::Failed);
    assert_eq!(attempt.qr_image_url, None);
}

#[test]
fn qr_cache_holds_at_most_100_attempts() {
    use crate::domain::PaymentId;
    use crate::payments::{QR_CACHE_MAX, QrPngCache};
    let cache = QrPngCache::default();
    let ids: Vec<PaymentId> = (0..=QR_CACHE_MAX).map(|_| PaymentId::generate()).collect();
    for (n, id) in ids.iter().enumerate() {
        cache.put(id.clone(), 1_000 + i64::try_from(n).unwrap(), vec![1], 0);
    }
    assert_eq!(cache.len(), QR_CACHE_MAX);
    assert!(
        cache.get(&ids[0], 0).is_none(),
        "the attempt expiring first is evicted"
    );
    assert_eq!(cache.get(&ids[QR_CACHE_MAX], 0), Some(vec![1]));
    assert!(
        cache.get(&ids[QR_CACHE_MAX], 2_000).is_none(),
        "dropped at expires_at"
    );
    cache.put(PaymentId::generate(), 10, vec![2], 10);
    assert!(
        cache.len() < QR_CACHE_MAX,
        "an expired entry is never stored"
    );
}

#[tokio::test]
async fn settlement_of_a_switched_bill_that_is_still_unpaid_pays_it_by_qris() {
    let m = Mock::start().await;
    let app = midtrans_app(&m).await;
    let s = &app.state;
    let a = air_order(&app, PaymentMethod::Qris).await;
    let gw = provider_ref(&app, &a.public_token).await;
    let switched = fresh(
        ordering::change_payment(s, &a.public_token, PaymentMethod::Cash, &idem())
            .await
            .unwrap(),
    );
    assert!(switched.bill.is_some());
    app.advance(26 * 60_000);
    fresh(
        ordering::extend_bill(s, &a.public_token, &idem())
            .await
            .unwrap(),
    );
    assert_eq!(row(&app, &a.public_token).await.extensions_used, 1);
    // the customer had paid the QR before switching: the money pays the unpaid bill (D-69)
    m.set_status(&gw, "settlement", None);
    let body = notification(&gw, "200", "4000.00", "settlement", KEY);
    assert_eq!(
        handle_midtrans_notification(s, body.as_bytes(), webhook_ip()).await,
        NotificationAck::STORED
    );
    assert_eq!(process_payment_events(s).await.unwrap(), 1);
    let r = row(&app, &a.public_token).await;
    assert_eq!(
        (r.status, r.payment_status, r.payment_method),
        (
            OrderStatus::Queued,
            PaymentStatus::Paid,
            PaymentMethod::Qris
        )
    );
    assert_eq!(
        (r.bill_code, r.extensions_used),
        (None, 0),
        "bill freed, extensions reset"
    );
    assert_eq!(r.queue_code.as_deref(), Some("Q-001"));
    let attempt = repo::payments::get_by_provider_ref(s.db.read(), &gw)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(attempt.status, AttemptStatus::Paid);
    let actions = audit_actions(&app).await;
    assert!(actions.contains(&"payment.settled".to_owned()));
    assert!(
        !actions
            .iter()
            .any(|a| a == "payment.late" || a == "payment.double")
    );
    let paid: i64 = sqlx::query_scalar("SELECT count(*) FROM payments WHERE status = 'paid'")
        .fetch_one(s.db.read())
        .await
        .unwrap();
    assert_eq!(paid, 1);
}

#[tokio::test]
async fn switch_to_cash_with_the_gateway_down_proceeds_and_the_sweeper_retries_the_expire() {
    let m = Mock::start().await;
    let app = midtrans_app(&m).await;
    let s = &app.state;
    let a = air_order(&app, PaymentMethod::Qris).await;
    let gw = provider_ref(&app, &a.public_token).await;
    m.with(|x| {
        x.status_failures = 100;
        x.expire_failures = 100;
    });
    // 7.4 step 4: a new QRIS needs the gateway
    assert_eq!(
        code(ordering::change_payment(s, &a.public_token, PaymentMethod::Qris, &idem()).await),
        ErrorCode::GatewayUnavailable
    );
    // the cash exit is never blocked (06 SEC-68)
    let switched = fresh(
        ordering::change_payment(s, &a.public_token, PaymentMethod::Cash, &idem())
            .await
            .unwrap(),
    );
    assert!(switched.bill.is_some());
    assert!(switched.qris_disabled_notice, "D-09 line on the bill page");
    let attempt = repo::payments::get_by_provider_ref(s.db.read(), &gw)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(attempt.status, AttemptStatus::Cancelled);
    assert_eq!(attempt.gateway_status.as_deref(), Some("expire_pending"));
    // the sweeper retries while the gateway stays down
    let report = crate::jobs::sweep_expired(s).await.unwrap();
    assert_eq!((report.expire_retried, report.gateway_unreachable), (0, 1));
    // back up: the retry records the gateway's answer and the notice goes away
    m.with(|x| {
        x.status_failures = 0;
        x.expire_failures = 0;
    });
    let report = crate::jobs::sweep_expired(s).await.unwrap();
    assert_eq!(report.expire_retried, 1);
    let attempt = repo::payments::get_by_provider_ref(s.db.read(), &gw)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(attempt.status, AttemptStatus::Cancelled);
    assert_eq!(attempt.gateway_status.as_deref(), Some("expire"));
    let snap = ordering::order_snapshot(s, &a.public_token).await.unwrap();
    assert!(!snap.qris_disabled_notice);
    assert_eq!(
        (snap.status, snap.payment_method),
        (OrderStatus::PendingPayment, PaymentMethod::Cash),
        "the cash bill stays payable"
    );
    let expires: usize = m
        .requests()
        .iter()
        .filter(|r| **r == format!("POST /v2/{gw}/expire"))
        .count();
    assert_eq!(
        expires, 2,
        "no expire after an unreachable status check (7.4 step 4), then two sweeper tries"
    );
    assert_eq!(
        crate::jobs::sweep_expired(s).await.unwrap().expire_retried,
        0
    );
}

#[tokio::test]
async fn worker_expire_deny_and_late_payment_paths() {
    let m = Mock::start().await;
    let app = midtrans_app(&m).await;
    let s = &app.state;
    // 7.3 step 5: `expire` cancels the unpaid order as expired
    let a = air_order(&app, PaymentMethod::Qris).await;
    let gw = provider_ref(&app, &a.public_token).await;
    m.set_status(&gw, "expire", None);
    handle_midtrans_notification(
        s,
        notification(&gw, "407", "4000.00", "expire", KEY).as_bytes(),
        webhook_ip(),
    )
    .await;
    process_payment_events(s).await.unwrap();
    let r = row(&app, &a.public_token).await;
    assert_eq!(
        (r.status, r.cancel_reason),
        (
            OrderStatus::Cancelled,
            Some(crate::domain::CancelReason::Expired)
        )
    );
    let attempt = repo::payments::get_by_provider_ref(s.db.read(), &gw)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(attempt.status, AttemptStatus::Expired);
    // the money still arrives: a late payment, the cancelled order is never revived (D-10)
    m.set_status(&gw, "settlement", None);
    handle_midtrans_notification(
        s,
        notification(&gw, "200", "4000.00", "settlement", KEY).as_bytes(),
        webhook_ip(),
    )
    .await;
    process_payment_events(s).await.unwrap();
    assert_eq!(
        row(&app, &a.public_token).await.status,
        OrderStatus::Cancelled
    );
    let attempt = repo::payments::get_by_provider_ref(s.db.read(), &gw)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(attempt.status, AttemptStatus::PaidUnapplied);
    assert!(
        audit_actions(&app)
            .await
            .contains(&"payment.late".to_owned())
    );
    let owner = who(&app, Role::Owner).await;
    let list = crate::services::refunds::refunds_needed(s, &owner)
        .await
        .unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].reason, crate::api::RefundReason::LatePayment);
    let cashier_s = who(&app, Role::Cashier).await;
    let alerts = crate::services::alerts::staff_alerts(s, &cashier_s)
        .await
        .unwrap();
    assert_eq!(
        alerts.alerts.len(),
        1,
        "alert.created for the cashier screens"
    );
    // `deny`: the attempt fails, the order stays payable (another method or a new QRIS)
    let b = air_order(&app, PaymentMethod::Qris).await;
    let gw_b = provider_ref(&app, &b.public_token).await;
    m.set_status(&gw_b, "deny", None);
    handle_midtrans_notification(
        s,
        notification(&gw_b, "202", "4000.00", "deny", KEY).as_bytes(),
        webhook_ip(),
    )
    .await;
    process_payment_events(s).await.unwrap();
    let r = row(&app, &b.public_token).await;
    assert_eq!(
        (r.status, r.payment_status),
        (OrderStatus::PendingPayment, PaymentStatus::Failed)
    );
    let attempt = repo::payments::get_by_provider_ref(s.db.read(), &gw_b)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(attempt.status, AttemptStatus::Failed);
}

#[tokio::test]
async fn worker_cancel_notification_cancels_the_unpaid_order_once() {
    // 7.3 step 5: `cancel` (like `expire`) cancels the attempt while it is still `pending`
    // and, as the order's open attempt of an unpaid order, the order as expired
    let m = Mock::start().await;
    let app = midtrans_app(&m).await;
    let s = &app.state;
    let order = air_order(&app, PaymentMethod::Qris).await;
    let gw = provider_ref(&app, &order.public_token).await;
    m.set_status(&gw, "cancel", None);
    assert_eq!(
        handle_midtrans_notification(
            s,
            notification(&gw, "202", "4000.00", "cancel", KEY).as_bytes(),
            webhook_ip(),
        )
        .await,
        NotificationAck::STORED
    );
    assert_eq!(process_payment_events(s).await.unwrap(), 1);
    let r = row(&app, &order.public_token).await;
    assert_eq!(
        (r.status, r.cancel_reason),
        (
            OrderStatus::Cancelled,
            Some(crate::domain::CancelReason::Expired)
        )
    );
    let attempt = repo::payments::get_by_provider_ref(s.db.read(), &gw)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(attempt.status, AttemptStatus::Cancelled);
    assert_eq!(attempt.gateway_status.as_deref(), Some("cancel"));
    assert_eq!(
        event_outcomes(&app).await,
        vec![Some(EventOutcome::Applied)]
    );
    assert!(
        audit_actions(&app)
            .await
            .contains(&"payment.expired_at_gateway".to_owned())
    );
    let snap = ordering::order_snapshot(s, &order.public_token)
        .await
        .unwrap();
    assert_eq!(snap.status, OrderStatus::Cancelled);
    assert!(!snap.cancellable);
    // a repeated `cancel` (another transaction id) changes nothing: monotonic (7.3 step 6)
    let again = notification(&gw, "202", "4000.00", "cancel", KEY).replace("tx-", "tx2-");
    handle_midtrans_notification(s, again.as_bytes(), webhook_ip()).await;
    process_payment_events(s).await.unwrap();
    assert_eq!(
        event_outcomes(&app).await,
        vec![Some(EventOutcome::Applied), Some(EventOutcome::NoChange)]
    );
    // a late `cancel` for the attempt of an order that switched to cash and was paid leaves
    // the order alone (the attempt is no longer `pending`)
    let paid = air_order(&app, PaymentMethod::Qris).await;
    let gw_paid = provider_ref(&app, &paid.public_token).await;
    fresh(
        ordering::change_payment(s, &paid.public_token, PaymentMethod::Cash, &idem())
            .await
            .unwrap(),
    );
    let cashier = who(&app, Role::Cashier).await;
    fresh(
        cashier::confirm_cash(
            s,
            &cashier,
            &row(&app, &paid.public_token).await.id,
            crate::api::ConfirmCashRequest {
                amount_received: 5_000,
                ack_unavailable_items: false,
                expected_total: 4_000,
            },
            &idem(),
        )
        .await
        .unwrap(),
    );
    m.set_status(&gw_paid, "cancel", None);
    handle_midtrans_notification(
        s,
        notification(&gw_paid, "202", "4000.00", "cancel", KEY).as_bytes(),
        webhook_ip(),
    )
    .await;
    process_payment_events(s).await.unwrap();
    let r = row(&app, &paid.public_token).await;
    assert_eq!(
        (r.status, r.payment_status),
        (OrderStatus::Queued, PaymentStatus::Paid)
    );
    assert_eq!(
        event_outcomes(&app).await.last().cloned().flatten(),
        Some(EventOutcome::NoChange)
    );
}
