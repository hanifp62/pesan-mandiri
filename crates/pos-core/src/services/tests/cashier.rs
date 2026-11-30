#![cfg(test)]
//! Cash bills, holds, confirmation with change, counter orders (05 13.1; 06 SEC-29 to SEC-33).

use super::*;
use crate::api::{CancelBillRequest, ConfirmCashRequest, CounterOrderRequest, CounterPayment};
use crate::domain::limits::{CASHIER_HOLD_MS, EXPIRY_GRACE_MS};
use crate::domain::{OrderId, OrderStatus, PaymentStatus};
use crate::services::{cashier, counter, kitchen, ordering};

fn confirm(amount: i64) -> ConfirmCashRequest {
    ConfirmCashRequest {
        amount_received: amount,
        ack_unavailable_items: false,
        expected_total: 4_000,
    }
}

#[tokio::test]
async fn cash_bill_lookup_hold_and_confirm_with_change() {
    let app = TestApp::new().await;
    let s = &app.state;
    let cashier_s = who(&app, Role::Cashier).await;
    let bill_order = air_order(&app, PaymentMethod::Cash).await;
    let bill = bill_order.order.bill.clone().unwrap();
    // typed, lowercase, with the scan prefix: all the same bill (06 SEC-29)
    for input in [
        bill.code.clone(),
        bill.display_code.to_lowercase(),
        bill.qr_payload.clone(),
        format!(" {} ", bill.display_code),
    ] {
        let d = cashier::bill_lookup(s, &cashier_s, &input).await.unwrap();
        assert_eq!(d.bill_code, bill.code, "{input}");
        assert_eq!(d.status, OrderStatus::PendingPayment);
        assert_eq!(d.public_token, None, "the token is shown only once paid");
    }
    let order_id = row(&app, &bill_order.public_token).await.id;
    app.advance(28 * 60_000);
    let held = cashier::hold_bill(s, &cashier_s, &order_id).await.unwrap();
    assert!(
        held.expires_at.unwrap() >= s.now_ms() + CASHIER_HOLD_MS,
        "the bill cannot expire under the cashier's hands"
    );
    app.advance(4 * 60_000);
    assert_eq!(crate::jobs::sweep_expired(s).await.unwrap().cash_expired, 0);
    let done = fresh(
        cashier::confirm_cash(s, &cashier_s, &order_id, confirm(20_000), &idem())
            .await
            .unwrap(),
    );
    assert_eq!(done.total, 4_000);
    assert_eq!(done.amount_received, 20_000);
    assert_eq!(done.change_due, 16_000);
    assert_eq!(done.queue_code, "Q-001", "takeaway prefix Q");
    assert!(
        done.receipt_url
            .ends_with(&format!("/r/{}", bill_order.public_token)),
        "absolute receipt link (5.2)"
    );
    assert!(done.receipt_url.starts_with("http"));
    assert!(
        done.tracking_url
            .ends_with(&format!("/pesanan/{}", bill_order.public_token))
    );
    // a second confirmation with another key is refused with what the cashier needs to know
    let again = cashier::confirm_cash(s, &cashier_s, &order_id, confirm(4_000), &idem())
        .await
        .unwrap_err();
    assert_eq!(again.error_code(), ErrorCode::OrderAlreadyPaid);
    let d = again.details().unwrap();
    assert_eq!(d["queue_code"], "Q-001");
    assert_eq!(d["method"], "cash");
    assert_eq!(d["confirmed_by_name"], "Kasir Demo");
    let after = cashier::bill_lookup(s, &cashier_s, &bill.code)
        .await
        .unwrap();
    assert_eq!(after.status, OrderStatus::Queued);
    assert_eq!(
        after.public_token.as_deref(),
        Some(bill_order.public_token.as_str())
    );
    assert_eq!(after.confirmed_by_name.as_deref(), Some("Kasir Demo"));
    assert_eq!(
        code(cashier::hold_bill(s, &cashier_s, &order_id).await),
        ErrorCode::OrderAlreadyPaid
    );
    let paid_row = row(&app, &bill_order.public_token).await;
    assert_eq!(paid_row.payment_status, PaymentStatus::Paid);
    assert_eq!(paid_row.cash_received, Some(20_000));
    assert!(
        audit_actions(&app)
            .await
            .contains(&"order.cash_confirmed".to_owned())
    );
}

#[tokio::test]
async fn confirm_cash_errors_and_replay() {
    let app = TestApp::new().await;
    let s = &app.state;
    let cashier_s = who(&app, Role::Cashier).await;
    let b = air_order(&app, PaymentMethod::Cash).await;
    let id = row(&app, &b.public_token).await.id;
    assert_eq!(
        code(cashier::confirm_cash(s, &cashier_s, &id, confirm(3_999), &idem()).await),
        ErrorCode::CashInsufficient
    );
    assert_eq!(
        code(cashier::confirm_cash(s, &cashier_s, &id, confirm(-1), &idem()).await),
        ErrorCode::ValidationFailed
    );
    // C-13: the total on screen differs from the bill (no money is recorded)
    let stale = ConfirmCashRequest {
        expected_total: 3_500,
        ..confirm(4_000)
    };
    let err = cashier::confirm_cash(s, &cashier_s, &id, stale, &idem())
        .await
        .unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::TotalChanged);
    assert_eq!(err.surface(), crate::error::ErrorSurface::Staff);
    assert!(
        err.message().starts_with("Total tagihan "),
        "{}",
        err.message()
    );
    // an item sold out after the bill was made needs an acknowledgement
    let kitchen_s = who(&app, Role::Kitchen).await;
    let air = app.item_id("Air Mineral").await;
    kitchen::set_item_availability(s, &kitchen_s, &air, false)
        .await
        .unwrap();
    let err = cashier::confirm_cash(s, &cashier_s, &id, confirm(4_000), &idem())
        .await
        .unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::UnavailableItemsNotAcknowledged);
    assert_eq!(err.details().unwrap()["items"][0], "Air Mineral");
    let lookup = cashier::bill_lookup(s, &cashier_s, &b.order.bill.clone().unwrap().code)
        .await
        .unwrap();
    assert!(!lookup.items[0].available_now);
    let key = idem();
    let ack = ConfirmCashRequest {
        ack_unavailable_items: true,
        ..confirm(5_000)
    };
    let first = fresh(
        cashier::confirm_cash(s, &cashier_s, &id, ack.clone(), &key)
            .await
            .unwrap(),
    );
    match cashier::confirm_cash(s, &cashier_s, &id, ack, &key)
        .await
        .unwrap()
    {
        Idempotent::Replayed { body, .. } => {
            assert_eq!(body["queue_code"], first.queue_code.as_str())
        }
        Idempotent::Fresh { .. } => panic!("same key must replay"),
    }
    assert_eq!(
        code(
            cashier::confirm_cash(s, &cashier_s, &OrderId::generate(), confirm(4_000), &idem())
                .await
        ),
        ErrorCode::BillNotFound
    );
    // an expired bill (deadline passed, sweeper not yet run) and a cancelled one
    kitchen::set_item_availability(s, &kitchen_s, &air, true)
        .await
        .unwrap();
    let late = air_order(&app, PaymentMethod::Cash).await;
    let late_id = row(&app, &late.public_token).await.id;
    app.advance(30 * 60_000 + 1);
    assert_eq!(
        code(cashier::confirm_cash(s, &cashier_s, &late_id, confirm(4_000), &idem()).await),
        ErrorCode::BillExpired
    );
    app.advance(EXPIRY_GRACE_MS);
    crate::jobs::sweep_expired(s).await.unwrap();
    assert_eq!(
        code(cashier::hold_bill(s, &cashier_s, &late_id).await),
        ErrorCode::BillExpired
    );
    let c = air_order(&app, PaymentMethod::Cash).await;
    let c_id = row(&app, &c.public_token).await.id;
    ordering::cancel_by_customer(s, &c.public_token, &idem())
        .await
        .unwrap();
    let err = cashier::confirm_cash(s, &cashier_s, &c_id, confirm(4_000), &idem())
        .await
        .unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::BillCancelled);
    assert!(err.details().unwrap()["at"].is_i64());
    // a QRIS order has no bill
    let q = air_order(&app, PaymentMethod::Qris).await;
    let q_id = row(&app, &q.public_token).await.id;
    assert_eq!(
        code(cashier::confirm_cash(s, &cashier_s, &q_id, confirm(4_000), &idem()).await),
        ErrorCode::BillNotFound
    );
}

#[tokio::test]
async fn bill_lookup_classifies_scans_and_is_rate_limited() {
    let app = TestApp::new().await;
    let s = &app.state;
    let cashier_s = who(&app, Role::Cashier).await;
    let err = cashier::bill_lookup(s, &cashier_s, "https://pos.example/q/AbC123xyz_-0QwE")
        .await
        .unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::BillCodeInvalid);
    assert_eq!(err.details().unwrap()["kind"], "table_qr");
    let err = cashier::bill_lookup(s, &cashier_s, "https://pos.example/r/abc")
        .await
        .unwrap_err();
    assert_eq!(err.details().unwrap()["kind"], "receipt_qr");
    let err = cashier::bill_lookup(s, &cashier_s, "8991234567890")
        .await
        .unwrap_err();
    assert_eq!(err.details().unwrap()["kind"], "unknown");
    assert_eq!(
        code(cashier::bill_lookup(s, &cashier_s, "ZZZ-ZZZ").await),
        ErrorCode::BillNotFound
    );
    for _ in 0..26 {
        let _ = cashier::bill_lookup(s, &cashier_s, "ZZZ-ZZZ").await;
    }
    assert_eq!(
        code(cashier::bill_lookup(s, &cashier_s, "ZZZ-ZZZ").await),
        ErrorCode::RateLimited,
        "30 per minute per session"
    );
}

#[tokio::test]
async fn cancel_bill_summary_pending_list_menu_and_order_view() {
    let app = TestApp::new().await;
    let s = &app.state;
    let cashier_s = who(&app, Role::Cashier).await;
    let a = air_order(&app, PaymentMethod::Cash).await;
    app.advance(1);
    let b = air_order(&app, PaymentMethod::Cash).await;
    let list = cashier::pending_bills(s, &cashier_s).await.unwrap();
    assert_eq!(list.bills.len(), 2);
    assert_eq!(
        (
            list.bills[0].bill_code.clone(),
            list.bills[1].bill_code.clone()
        ),
        (
            b.order.bill.clone().unwrap().code,
            a.order.bill.clone().unwrap().code
        ),
        "10.2 S2: newest first"
    );
    let summary = cashier::staff_summary(s, &cashier_s).await.unwrap();
    assert_eq!(summary.pending_cash_bills, 2);
    assert!(summary.accepting_orders);
    assert_eq!(
        summary.payment_mode.kind,
        crate::domain::GatewayMode::Simulator
    );

    let b_id = row(&app, &b.public_token).await.id;
    let long = CancelBillRequest {
        reason: Some("x".repeat(141)),
    };
    assert_eq!(
        code(cashier::cancel_bill(s, &cashier_s, &b_id, long, &idem()).await),
        ErrorCode::ValidationFailed
    );
    let d = fresh(
        cashier::cancel_bill(
            s,
            &cashier_s,
            &b_id,
            CancelBillRequest {
                reason: Some("Pembeli batal".into()),
            },
            &idem(),
        )
        .await
        .unwrap(),
    );
    assert_eq!(d.status, OrderStatus::Cancelled);
    assert_eq!(d.cancel_reason, Some(crate::domain::CancelReason::Cashier));
    assert_eq!(
        code(
            cashier::cancel_bill(
                s,
                &cashier_s,
                &b_id,
                CancelBillRequest { reason: None },
                &idem()
            )
            .await
        ),
        ErrorCode::BillCancelled
    );
    let a_id = row(&app, &a.public_token).await.id;
    cashier::confirm_cash(s, &cashier_s, &a_id, confirm(4_000), &idem())
        .await
        .unwrap();
    assert_eq!(
        code(
            cashier::cancel_bill(
                s,
                &cashier_s,
                &a_id,
                CancelBillRequest { reason: None },
                &idem()
            )
            .await
        ),
        ErrorCode::OrderAlreadyPaid
    );
    assert_eq!(
        cashier::staff_summary(s, &cashier_s)
            .await
            .unwrap()
            .queued_tickets,
        1
    );

    let menu = cashier::staff_menu(s, &cashier_s).await.unwrap();
    assert!(
        menu.categories
            .iter()
            .flat_map(|c| &c.items)
            .any(|i| !i.available),
        "sold-out items included"
    );
    let view = cashier::staff_order(s, &cashier_s, &a_id).await.unwrap();
    assert_eq!(view.queue_code.as_deref(), Some("Q-001"));
    assert_eq!(
        code(cashier::staff_order(s, &cashier_s, &OrderId::generate()).await),
        ErrorCode::OrderNotFound
    );
}

#[tokio::test]
async fn counter_cash_in_one_request_qris_on_screen_and_errors() {
    let app = TestApp::new().await;
    let s = &app.state;
    let cashier_s = who(&app, Role::Cashier).await;
    let es = app.item_id("Es Teh Manis").await;
    let hangat = app.option_id("Penyajian", "Hangat").await;
    let req = |payment: CounterPayment, total: i64| CounterOrderRequest {
        lines: vec![line(&es, 2, vec![hangat.clone()])],
        nickname: Some("Rina".into()),
        expected_total: total,
        payment,
    };
    let key = idem();
    let cash = fresh(
        counter::create_counter_order(
            s,
            &cashier_s,
            req(
                CounterPayment::Cash {
                    amount_received: 20_000,
                },
                10_000,
            ),
            &key,
        )
        .await
        .unwrap(),
    );
    let paid = cash.cash.clone().unwrap();
    assert_eq!(paid.change_due, 10_000);
    assert_eq!(paid.queue_code, "Q-001");
    assert_eq!(cash.order.status, OrderStatus::Queued);
    assert_eq!(cash.order.channel, crate::domain::Channel::Cashier);
    assert_eq!(cash.order.nickname.as_deref(), Some("Rina"));
    match counter::create_counter_order(
        s,
        &cashier_s,
        req(
            CounterPayment::Cash {
                amount_received: 20_000,
            },
            10_000,
        ),
        &key,
    )
    .await
    .unwrap()
    {
        Idempotent::Replayed { body, .. } => assert_eq!(body["cash"]["queue_code"], "Q-001"),
        Idempotent::Fresh { .. } => panic!("same key must replay"),
    }
    let qris = fresh(
        counter::create_counter_order(s, &cashier_s, req(CounterPayment::Qris, 10_000), &idem())
            .await
            .unwrap(),
    );
    assert!(qris.cash.is_none());
    assert_eq!(
        qris.qris.unwrap().status,
        crate::domain::AttemptStatus::Pending
    );
    assert_eq!(qris.order.status, OrderStatus::PendingPayment);
    assert_eq!(
        code(
            counter::create_counter_order(
                s,
                &cashier_s,
                req(
                    CounterPayment::Cash {
                        amount_received: 9_999
                    },
                    10_000
                ),
                &idem()
            )
            .await
        ),
        ErrorCode::CashInsufficient
    );
    let stale = counter::create_counter_order(
        s,
        &cashier_s,
        req(
            CounterPayment::Cash {
                amount_received: 20_000,
            },
            9_000,
        ),
        &idem(),
    )
    .await
    .unwrap_err();
    assert_eq!(
        stale.error_code(),
        ErrorCode::TotalChanged,
        "no price override (06 SEC-33)"
    );
    // 5.8 (D-74): a counter order is a cart, so it keeps the Customer surface and the cart text
    assert_eq!(stale.surface(), crate::error::ErrorSurface::Customer);
    assert_eq!(
        stale.message(),
        "Harga beberapa menu berubah sejak menu dibuka. Pesanan belum dibuat dan belum ada pembayaran. Cek total baru sebelum memesan."
    );
    assert!(
        stale.details().unwrap()["quote"]["totals"]["total"] == 10_000,
        "the fresh quote comes along: {:?}",
        stale.details()
    );
    let stale_qris =
        counter::create_counter_order(s, &cashier_s, req(CounterPayment::Qris, 1), &idem())
            .await
            .unwrap_err();
    assert_eq!(
        (stale_qris.error_code(), stale_qris.surface()),
        (
            ErrorCode::TotalChanged,
            crate::error::ErrorSurface::Customer
        )
    );
    let lumpia = app.item_id("Lumpia Sayur").await;
    let sold = CounterOrderRequest {
        lines: vec![line(&lumpia, 1, vec![])],
        nickname: None,
        expected_total: 9_000,
        payment: CounterPayment::Cash {
            amount_received: 9_000,
        },
    };
    assert_eq!(
        code(counter::create_counter_order(s, &cashier_s, sold, &idem()).await),
        ErrorCode::ItemSoldOut
    );
    let counter_orders: i64 =
        sqlx::query_scalar("SELECT count(*) FROM orders WHERE created_by_staff_id IS NOT NULL")
            .fetch_one(s.db.read())
            .await
            .unwrap();
    assert_eq!(counter_orders, 2);
    assert!(
        audit_actions(&app)
            .await
            .contains(&"order.counter_created".to_owned())
    );
}

#[tokio::test]
async fn hold_errors() {
    let app = TestApp::new().await;
    let s = &app.state;
    let cashier_s = who(&app, Role::Cashier).await;
    assert_eq!(
        code(cashier::hold_bill(s, &cashier_s, &OrderId::generate()).await),
        ErrorCode::BillNotFound
    );
    let c = air_order(&app, PaymentMethod::Cash).await;
    let id = row(&app, &c.public_token).await.id;
    cashier::cancel_bill(
        s,
        &cashier_s,
        &id,
        CancelBillRequest { reason: None },
        &idem(),
    )
    .await
    .unwrap();
    assert_eq!(
        code(cashier::hold_bill(s, &cashier_s, &id).await),
        ErrorCode::BillCancelled
    );
}
