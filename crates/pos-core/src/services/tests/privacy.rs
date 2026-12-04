#![cfg(test)]
//! Personal data (05 13.1 "Privacy"; 06 SEC-58, SEC-84 to SEC-86): a nickname or note never
//! reaches the TV, reports, the CSV, audit rows, gateway evidence or logs; the 30-day purge
//! erases it and keeps the money.

use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use super::*;
use crate::api::TransitionRequest;
use crate::domain::OrderStatus;
use crate::services::{kitchen, ordering, reports, tv};

const NICK: &str = "Budi Rahasia";
const NOTE: &str = "tanpa bawang ZXNOTE";

/// Every tracing event and span field recorded on this thread.
#[derive(Clone, Default)]
struct Capture(Arc<Mutex<String>>);

struct Fields<'a>(&'a mut String);

impl tracing::field::Visit for Fields<'_> {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        let _ = write!(self.0, " {}={value:?}", field.name());
    }
}

impl tracing::Subscriber for Capture {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        span.record(&mut Fields(&mut self.0.lock().unwrap()));
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, values: &tracing::span::Record<'_>) {
        values.record(&mut Fields(&mut self.0.lock().unwrap()));
    }

    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let mut out = self.0.lock().unwrap();
        out.push_str(event.metadata().target());
        event.record(&mut Fields(&mut out));
        out.push('\n');
    }

    fn enter(&self, _: &tracing::span::Id) {}

    fn exit(&self, _: &tracing::span::Id) {}
}

/// A paid QRIS dine-in order of table 2 with a nickname and a line note.
async fn personal_order(app: &TestApp) -> OrderCreated {
    let air = app.item_id("Air Mineral").await;
    let mut l = line(&air, 1, vec![]);
    l.note = Some(NOTE.into());
    let mut req = order_req(
        table(app, 2).await,
        ServiceMode::DineIn,
        PaymentMethod::Qris,
        vec![l],
        4_000,
    );
    req.nickname = Some(NICK.into());
    let created = place(app, req).await;
    settle(app, &created.public_token).await;
    created
}

#[tokio::test]
async fn nickname_and_notes_stay_with_the_order() {
    let log = Capture::default();
    let _second = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
    let _guard = tracing::subscriber::set_default(log.clone());
    // Force multi-dispatcher interest so parallel test threads cannot cache callsites as disabled.
    tracing::callsite::rebuild_interest_cache();
    let app = TestApp::new().await;
    let s = &app.state;
    let created = personal_order(&app).await;
    let mine = ordering::order_snapshot(s, &created.public_token)
        .await
        .unwrap();
    assert_eq!(
        mine.nickname.as_deref(),
        Some(NICK),
        "the token holder sees it"
    );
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
    let tv_json = serde_json::to_string(&tv::tv_snapshot(s, "demo").await.unwrap()).unwrap();
    assert!(tv_json.contains("A-001"));
    let owner = who(&app, Role::Owner).await;
    let (_, csv) = reports::daily_csv(s, &owner, "2026-11-27").await.unwrap();
    assert!(csv.contains("A-001"));
    let report = serde_json::to_string(
        &reports::daily_report(s, &owner, "2026-11-27")
            .await
            .unwrap(),
    )
    .unwrap();
    let batch = serde_json::to_string(
        &ordering::status_batch(
            s,
            &crate::api::StatusBatchRequest {
                tokens: vec![created.public_token.clone()],
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let audit: String = sqlx::query_scalar(
        "SELECT coalesce(group_concat(coalesce(before_json, '') || coalesce(after_json, '')
                || coalesce(reason, '') || coalesce(target_id, ''), ' '), '') FROM audit_log",
    )
    .fetch_one(s.db.read())
    .await
    .unwrap();
    let evidence: String =
        sqlx::query_scalar("SELECT coalesce(group_concat(raw_body, ' '), '') FROM payment_events")
            .fetch_one(s.db.read())
            .await
            .unwrap();
    // the purge job logs, so the capture is known to work
    app.advance(31 * 86_400_000);
    tracing::callsite::rebuild_interest_cache();
    assert_eq!(crate::jobs::purge_pii(s).await.unwrap(), 1);
    let logs = log.0.lock().unwrap().clone();
    assert!(logs.contains("pii purge done"), "capture works: {logs}");
    for (what, text) in [
        ("tv", &tv_json),
        ("csv", &csv),
        ("report", &report),
        ("status batch", &batch),
        ("audit", &audit),
        ("gateway evidence", &evidence),
        ("logs", &logs),
    ] {
        assert!(
            !text.contains("Budi") && !text.contains("ZXNOTE"),
            "{what} carries personal data"
        );
    }
}

#[tokio::test]
async fn purge_after_thirty_days_erases_personal_data_and_keeps_money() {
    let app = TestApp::new().await;
    let s = &app.state;
    let old = personal_order(&app).await;
    let before = row(&app, &old.public_token).await;
    assert_eq!(before.nickname.as_deref(), Some(NICK));
    assert!(before.device_hash.is_some());
    app.advance(29 * 86_400_000);
    let air = app.item_id("Air Mineral").await;
    let mut req = order_req(
        counter(&app),
        ServiceMode::Takeaway,
        PaymentMethod::Cash,
        vec![line(&air, 1, vec![])],
        4_000,
    );
    req.nickname = Some(NICK.into());
    let recent = place(&app, req).await;
    assert_eq!(
        crate::jobs::purge_pii(s).await.unwrap(),
        0,
        "nothing is 30 days old yet"
    );
    app.advance(86_400_000);
    assert_eq!(
        crate::jobs::purge_pii(s).await.unwrap(),
        0,
        "a business date exactly 30 days back is kept (3.8: more than 30 days)"
    );
    app.advance(86_400_000);
    assert_eq!(crate::jobs::purge_pii(s).await.unwrap(), 1);
    let purged = row(&app, &old.public_token).await;
    assert_eq!(purged.nickname, None);
    assert_eq!(purged.device_hash, None);
    assert!(purged.pii_purged_at.is_some());
    assert_eq!(
        (
            purged.total,
            purged.subtotal,
            purged.queue_code.clone(),
            purged.payment_status
        ),
        (
            before.total,
            before.subtotal,
            before.queue_code.clone(),
            before.payment_status
        ),
        "money and the queue record stay"
    );
    let notes: Vec<Option<String>> =
        sqlx::query_scalar("SELECT note FROM order_items WHERE order_id = ?1")
            .bind(&purged.id)
            .fetch_all(s.db.read())
            .await
            .unwrap();
    assert_eq!(notes, vec![None]);
    assert_eq!(
        row(&app, &recent.public_token).await.nickname.as_deref(),
        Some(NICK),
        "younger orders keep it"
    );
    assert_eq!(
        ordering::order_snapshot(s, &old.public_token)
            .await
            .unwrap()
            .nickname,
        None
    );
    let owner = who(&app, Role::Owner).await;
    let report = reports::daily_report(s, &owner, "2026-11-27")
        .await
        .unwrap();
    assert_eq!(
        (report.totals.paid_orders, report.totals.gross_sales),
        (1, 4_000)
    );
    assert_eq!(
        crate::jobs::purge_pii(s).await.unwrap(),
        0,
        "a purge runs once per order"
    );
}
