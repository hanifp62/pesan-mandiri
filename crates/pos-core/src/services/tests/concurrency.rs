#![cfg(test)]
//! Races on real worker threads (05 13.1 "Concurrency"; 06 SEC-30, SEC-35, SEC-39): one
//! winner per money change, gapless queue numbers, one order per idempotency key, one kitchen
//! step per ticket. The single writer connection serializes every write transaction.

use tokio::task::JoinSet;

use super::*;
use crate::api::{ConfirmCashRequest, TransitionRequest};
use crate::domain::{OrderStatus, PaymentStatus};
use crate::services::{cashier, kitchen, ordering, payments};

fn cash(amount: i64) -> ConfirmCashRequest {
    ConfirmCashRequest {
        amount_received: amount,
        ack_unavailable_items: false,
        expected_total: 4_000,
    }
}

async fn count(app: &TestApp, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(app.state.db.read())
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn twenty_cash_confirmations_record_exactly_one_payment() {
    let app = TestApp::new().await;
    let order = air_order(&app, PaymentMethod::Cash).await;
    let id = row(&app, &order.public_token).await.id;
    let cashier_s = who(&app, Role::Cashier).await;
    let owner = who(&app, Role::Owner).await;
    let mut set = JoinSet::new();
    // 12.2, 8.C: 20 concurrent confirmations (two cashier screens, distinct keys)
    for n in 0..20 {
        let staff = if n % 2 == 0 {
            cashier_s.clone()
        } else {
            owner.clone()
        };
        let (s, id) = (app.state.clone(), id.clone());
        set.spawn(
            async move { cashier::confirm_cash(&s, &staff, &id, cash(5_000), &idem()).await },
        );
    }
    let (mut won, mut refused) = (0, 0);
    while let Some(r) = set.join_next().await {
        match r.unwrap() {
            Ok(done) => {
                assert_eq!(fresh(done).change_due, 1_000);
                won += 1;
            }
            Err(e) => {
                assert_eq!(e.error_code(), ErrorCode::OrderAlreadyPaid);
                refused += 1;
            }
        }
    }
    assert_eq!((won, refused), (1, 19));
    assert_eq!(
        count(&app, "SELECT count(*) FROM payments WHERE status = 'paid'").await,
        1
    );
    assert_eq!(
        count(&app, "SELECT count(*) FROM payments").await,
        1,
        "no extra payment row of any status"
    );
    assert_eq!(row(&app, &order.public_token).await.queue_no, Some(1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn forty_concurrent_payments_get_queue_numbers_one_to_forty() {
    let app = TestApp::new().await;
    let cashier_s = who(&app, Role::Cashier).await;
    let mut set = JoinSet::new();
    let mut pending = Vec::new();
    for i in 0..40 {
        let method = if i % 2 == 0 {
            PaymentMethod::Cash
        } else {
            PaymentMethod::Qris
        };
        let created = air_order(&app, method).await;
        let id = row(&app, &created.public_token).await.id;
        pending.push((method, created.public_token, id));
    }
    for (method, token, id) in pending {
        let s = app.state.clone();
        let staff = cashier_s.clone();
        set.spawn(async move {
            match method {
                PaymentMethod::Cash => cashier::confirm_cash(&s, &staff, &id, cash(4_000), &idem())
                    .await
                    .map(|_| ()),
                PaymentMethod::Qris => payments::demo_settle(&s, &token).await.map(|_| ()),
            }
        });
    }
    while let Some(r) = set.join_next().await {
        r.unwrap().unwrap();
    }
    let numbers: Vec<i64> = sqlx::query_scalar(
        "SELECT queue_no FROM orders WHERE queue_no IS NOT NULL ORDER BY queue_no",
    )
    .fetch_all(app.state.db.read())
    .await
    .unwrap();
    assert_eq!(
        numbers,
        (1..=40).collect::<Vec<i64>>(),
        "unique and gapless"
    );
    let codes: Vec<String> = sqlx::query_scalar(
        "SELECT queue_code FROM orders WHERE queue_code IS NOT NULL ORDER BY queue_no",
    )
    .fetch_all(app.state.db.read())
    .await
    .unwrap();
    assert_eq!(codes.first().map(String::as_str), Some("Q-001"));
    assert_eq!(codes.last().map(String::as_str), Some("Q-040"));
    assert_eq!(
        count(&app, "SELECT count(*) FROM payments WHERE status = 'paid'").await,
        40
    );
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM payment_events WHERE processed_at IS NULL"
        )
        .await,
        0
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn qris_settlement_racing_a_switch_to_cash_pays_once() {
    let app = TestApp::new().await;
    let cashier_s = who(&app, Role::Cashier).await;
    for round in 1..=5_i64 {
        let created = air_order(&app, PaymentMethod::Qris).await;
        let token = created.public_token.clone();
        let id = row(&app, &token).await.id;
        let (s1, t1) = (app.state.clone(), token.clone());
        let settle = tokio::spawn(async move { payments::demo_settle(&s1, &t1).await });
        let (s2, t2, staff) = (app.state.clone(), token.clone(), cashier_s.clone());
        let switch = tokio::spawn(async move {
            ordering::change_payment(&s2, &t2, PaymentMethod::Cash, &idem()).await?;
            cashier::confirm_cash(&s2, &staff, &id, cash(4_000), &idem())
                .await
                .map(|_| ())
        });
        // either side may lose; the money rules decide what the loser sees
        let _ = settle.await.unwrap();
        let _ = switch.await.unwrap();
        let r = row(&app, &token).await;
        assert_eq!(r.payment_status, PaymentStatus::Paid, "round {round}");
        assert_eq!(r.status, OrderStatus::Queued);
        assert_eq!(r.queue_no, Some(round), "one queue number per order");
        let paid: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM payments WHERE order_id = ?1 AND status = 'paid'",
        )
        .bind(&r.id)
        .fetch_one(app.state.db.read())
        .await
        .unwrap();
        assert_eq!(paid, 1, "round {round}: applied exactly once");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_kitchen_devices_one_step_applies() {
    let app = TestApp::new().await;
    let created = paid_dine_in(&app).await;
    let id = row(&app, &created.public_token).await.id;
    let mut set = JoinSet::new();
    for _ in 0..2 {
        let device = who(&app, Role::Kitchen).await;
        let (s, id) = (app.state.clone(), id.clone());
        set.spawn(async move {
            kitchen::transition_order(
                &s,
                &device,
                &id,
                TransitionRequest {
                    expected: OrderStatus::Queued,
                    to: OrderStatus::Preparing,
                },
            )
            .await
        });
    }
    let mut applied = 0;
    while let Some(r) = set.join_next().await {
        if r.unwrap().unwrap().applied {
            applied += 1;
        }
    }
    assert_eq!(applied, 1, "the other device sees applied: false");
    let steps: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM order_status_events WHERE order_id = ?1 AND to_status = 'preparing'",
    )
    .bind(&id)
    .fetch_one(app.state.db.read())
    .await
    .unwrap();
    assert_eq!(steps, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_order_per_idempotency_key_under_concurrency() {
    let app = TestApp::new().await;
    let air = app.item_id("Air Mineral").await;
    let req = order_req(
        counter(&app),
        ServiceMode::Takeaway,
        PaymentMethod::Qris,
        vec![line(&air, 1, vec![])],
        4_000,
    );
    let key = idem();
    let mut set = JoinSet::new();
    for _ in 0..5 {
        let (s, req, key) = (app.state.clone(), req.clone(), key.clone());
        set.spawn(async move { ordering::place_order(&s, req, ctx(7), &key).await });
    }
    let (mut first, mut replays, mut busy) = (0, 0, 0);
    while let Some(r) = set.join_next().await {
        match r.unwrap() {
            Ok(Idempotent::Fresh { .. }) => first += 1,
            Ok(Idempotent::Replayed { .. }) => replays += 1,
            Err(e) => {
                assert_eq!(e.error_code(), ErrorCode::IdempotencyInProgress);
                busy += 1;
            }
        }
    }
    assert_eq!(first, 1);
    assert_eq!(first + replays + busy, 5);
    assert_eq!(count(&app, "SELECT count(*) FROM orders").await, 1);
    assert_eq!(
        count(&app, "SELECT count(*) FROM payments").await,
        1,
        "one charge"
    );
}
