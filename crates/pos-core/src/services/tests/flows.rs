#![cfg(test)]
//! BUILD_SPEC 12.2 and 8.C scenarios that span several services: "Buat Ulang Tagihan", the
//! counter charge exits (7.4), the refunds list, the CLI, the day rollover publications, tenant
//! isolation with outlet B, the kitchen nickname switch and ticket key set, the receipt
//! projection, per-order idempotency scopes, the step-up lockout per session and idle
//! activity. Time moves with `Clock::advance`; nothing sleeps.

use std::collections::BTreeSet;

use axum::extract::FromRequestParts;
use axum::http::{Method, StatusCode};

use super::*;
use crate::api::{
    ConfirmCashRequest, CounterOrderRequest, CounterPayment, LoginRequest, MarkRefundedRequest,
    OpeningHours, OutletSettingsPatch, PauseRequest, RefundReason, RefundStatus,
    SwitchToCashRequest, VoidRequest,
};
use crate::cli::{CliError, InitPin, InitRequest};
use crate::domain::{
    AttemptStatus, CancelReason, OrderId, OrderStatus, PaymentStatus, PublicChange, RefundMethod,
    StaffId,
};
use crate::realtime::{DomainEvent, Envelope};
use crate::services::{auth, cashier, counter, kitchen, ordering, refunds, settings, tv};
use crate::testing::{OWNER_PIN, TestSession};

const WRONG: &str = "135790";

/// The service view of a fixture account logged in by code.
async fn session_of(app: &TestApp, code: &str, pin: &str) -> StaffSession {
    let t = app.login_code(code, pin).await;
    staff_session(app, &t).await
}

async fn staff_session(app: &TestApp, t: &TestSession) -> StaffSession {
    let staff = repo::staff::get(app.state.db.read(), &t.staff_id)
        .await
        .unwrap()
        .unwrap();
    StaffSession {
        token_hash: token_hash(&t.token),
        staff_id: staff.id,
        organization_id: staff.organization_id,
        outlet_id: staff.outlet_id,
        display_name: staff.display_name,
        role: staff.role,
        csrf_token: t.csrf_token.clone(),
        staff_code: staff.staff_code,
    }
}

/// Every event published since the last drain.
fn drain(rx: &mut tokio::sync::broadcast::Receiver<std::sync::Arc<Envelope>>) -> Vec<DomainEvent> {
    let mut out = Vec::new();
    while let Ok(env) = rx.try_recv() {
        out.push(env.event.clone());
    }
    out
}

fn login(code: &str, slug: &str, pin: &str) -> LoginRequest {
    LoginRequest {
        staff_code: code.to_owned(),
        outlet_slug: Some(slug.to_owned()),
        pin: pin.to_owned(),
    }
}

fn cash(received: i64, total: i64) -> ConfirmCashRequest {
    ConfirmCashRequest {
        amount_received: received,
        ack_unavailable_items: false,
        expected_total: total,
    }
}

#[tokio::test]
async fn an_expired_cash_bill_is_recreated_once_and_linked() {
    let app = TestApp::new().await;
    let s = &app.state;
    let cashier_s = who(&app, Role::Cashier).await;
    let bill = air_order(&app, PaymentMethod::Cash).await;
    let old_id = row(&app, &bill.public_token).await.id;
    assert_eq!(
        code(cashier::recreate_bill(s, &cashier_s, &old_id, &idem()).await),
        ErrorCode::OrderNotPayable,
        "an open bill is not recreated"
    );
    let minutes = app.outlet().await.cash_bill_expiry_minutes;
    app.advance(minutes * 60_000 + 1);
    assert_eq!(crate::jobs::sweep_expired(s).await.unwrap().cash_expired, 1);
    let old = row(&app, &bill.public_token).await;
    assert_eq!(
        (old.status, old.cancel_reason),
        (OrderStatus::Cancelled, Some(CancelReason::Expired))
    );
    let mut rx = s.hub.subscribe();
    let key = idem();
    let created = match cashier::recreate_bill(s, &cashier_s, &old_id, &key)
        .await
        .unwrap()
    {
        Idempotent::Fresh { status, body } => {
            assert_eq!(status, StatusCode::CREATED);
            body
        }
        Idempotent::Replayed { .. } => panic!("the first call is fresh"),
    };
    let new_id = created.bill.order_id.clone();
    assert_eq!(
        (created.previous_total, created.price_changed),
        (4_000, false)
    );
    assert_eq!(created.bill.status, OrderStatus::PendingPayment);
    assert_ne!(Some(created.bill.bill_code.clone()), old.bill_code);
    assert_eq!(
        row(&app, &bill.public_token).await.replaced_by_order_id,
        Some(new_id.clone())
    );
    let events = drain(&mut rx);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, DomainEvent::OrderCreated { order_id } if *order_id == new_id))
    );
    assert!(events.iter().any(|e| matches!(
        e,
        DomainEvent::BillReplaced { old_order_id, new_order_id }
            if *old_order_id == old_id && *new_order_id == new_id
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        DomainEvent::PublicOrderChanged { order_id, change: PublicChange::Replaced }
            if *order_id == old_id
    )));
    match cashier::recreate_bill(s, &cashier_s, &old_id, &key)
        .await
        .unwrap()
    {
        Idempotent::Replayed { body, .. } => {
            assert_eq!(body["bill"]["order_id"], new_id.as_str());
        }
        Idempotent::Fresh { .. } => panic!("the same key replays"),
    }
    let owner = who(&app, Role::Owner).await;
    assert_eq!(
        code(cashier::recreate_bill(s, &owner, &old_id, &idem()).await),
        ErrorCode::OrderNotPayable,
        "a second recreate (another cashier) is refused"
    );
}

#[tokio::test]
async fn counter_qris_switches_to_cash_or_cancels_through_the_charge_exit() {
    let app = TestApp::new().await;
    let s = &app.state;
    let cashier_s = who(&app, Role::Cashier).await;
    let air = app.item_id("Air Mineral").await;
    let qris = |n: i64| CounterOrderRequest {
        lines: vec![line(&air, n, vec![])],
        nickname: None,
        expected_total: 4_000 * n,
        payment: CounterPayment::Qris,
    };
    let a = fresh(
        counter::create_counter_order(s, &cashier_s, qris(1), &idem())
            .await
            .unwrap(),
    );
    assert!(a.qris.is_some());
    let a_id = a.order.order_id.clone();
    let switch = |received: i64, total: i64| SwitchToCashRequest {
        amount_received: received,
        expected_total: total,
    };
    let paid = fresh(
        counter::switch_counter_to_cash(s, &cashier_s, &a_id, switch(5_000, 4_000), &idem())
            .await
            .unwrap(),
    );
    assert_eq!((paid.total, paid.change_due), (4_000, 1_000));
    let r = repo::orders::get_by_id(s.db.read(), &a_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (r.status, r.payment_method, r.payment_status),
        (
            OrderStatus::Queued,
            PaymentMethod::Cash,
            PaymentStatus::Paid
        )
    );
    let attempts: Vec<(String, String)> = sqlx::query_as(
        "SELECT method, status FROM payments WHERE order_id = ?1 ORDER BY created_at",
    )
    .bind(&a_id)
    .fetch_all(s.db.read())
    .await
    .unwrap();
    assert_eq!(
        attempts,
        vec![
            ("qris".to_owned(), "cancelled".to_owned()),
            ("cash".to_owned(), "paid".to_owned())
        ],
        "the charge is closed before the cash payment exists"
    );
    let b = fresh(
        counter::create_counter_order(s, &cashier_s, qris(2), &idem())
            .await
            .unwrap(),
    );
    let b_id = b.order.order_id.clone();
    assert_eq!(
        code(
            counter::switch_counter_to_cash(s, &cashier_s, &b_id, switch(7_999, 8_000), &idem())
                .await
        ),
        ErrorCode::CashInsufficient
    );
    assert_eq!(
        code(
            counter::switch_counter_to_cash(s, &cashier_s, &b_id, switch(9_000, 4_000), &idem())
                .await
        ),
        ErrorCode::TotalChanged
    );
    let cancelled = fresh(
        counter::cancel_counter_order(s, &cashier_s, &b_id, &idem())
            .await
            .unwrap(),
    );
    assert_eq!(cancelled.order.status, OrderStatus::Cancelled);
    assert_eq!(
        cancelled.qris.map(|q| q.status),
        Some(AttemptStatus::Cancelled),
        "the charge is closed, so no QR is shown"
    );
    assert_eq!(
        code(counter::counter_qris_image(s, &cashier_s, &b_id).await),
        ErrorCode::OrderNotFound
    );
    assert_eq!(
        code(counter::cancel_counter_order(s, &cashier_s, &a_id, &idem()).await),
        ErrorCode::OrderAlreadyPaid
    );
    assert_eq!(
        code(
            counter::switch_counter_to_cash(s, &cashier_s, &a_id, switch(5_000, 4_000), &idem())
                .await
        ),
        ErrorCode::OrderAlreadyPaid
    );
}

/// A paid QRIS order voided with the refund left for the Midtrans dashboard.
async fn voided_qris(app: &TestApp, owner: &StaffSession) -> OrderId {
    let created = paid_dine_in(app).await;
    let id = row(app, &created.public_token).await.id;
    refunds::void_order(
        &app.state,
        owner,
        &id,
        VoidRequest {
            reason: Some("Pesanan dobel".into()),
            approver_staff_id: None,
            step_up_pin: Some(OWNER_PIN.into()),
            refund: Some(RefundMethod::GatewayDashboard),
        },
        staff_ctx(),
        &idem(),
    )
    .await
    .unwrap();
    id
}

#[tokio::test]
async fn refunds_list_pending_first_then_refunds_of_the_last_seven_days() {
    let app = TestApp::new().await;
    let s = &app.state;
    let owner = who(&app, Role::Owner).await;
    let manager = who(&app, Role::Manager).await;
    let first = voided_qris(&app, &owner).await;
    app.advance(60_000);
    let second = voided_qris(&app, &owner).await;
    let shape = |list: &[crate::api::RefundNeeded]| -> Vec<(OrderId, RefundStatus, RefundReason)> {
        list.iter()
            .map(|r| (r.order_id.clone(), r.status, r.reason))
            .collect()
    };
    let list = refunds::refunds_needed(s, &manager).await.unwrap();
    assert_eq!(
        shape(&list),
        vec![
            (first.clone(), RefundStatus::Pending, RefundReason::Voided),
            (second.clone(), RefundStatus::Pending, RefundReason::Voided)
        ]
    );
    let payment = list[0].payment_id.clone();
    let mark = || MarkRefundedRequest {
        method: RefundMethod::GatewayDashboard,
    };
    let err = refunds::mark_refunded(s, &manager, &payment, mark())
        .await
        .unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::Forbidden, "owner only");
    assert_eq!(
        err.details().unwrap()["permission"],
        crate::auth::permission::ORDER_VOID,
        "4.7 Mark refund done names its 06 2.6 row, the void flow (SEC-18, NEW-U2-02)"
    );
    let marked = refunds::mark_refunded(s, &owner, &payment, mark())
        .await
        .unwrap();
    assert_eq!(marked.status, RefundStatus::Refunded);
    assert_eq!(marked.refunded_by_name.as_deref(), Some("Pemilik Demo"));
    assert_eq!(
        code(refunds::mark_refunded(s, &owner, &payment, mark()).await),
        ErrorCode::RefundNotNeeded
    );
    assert_eq!(
        repo::orders::get_by_id(s.db.read(), &first)
            .await
            .unwrap()
            .unwrap()
            .payment_status,
        PaymentStatus::Refunded
    );
    let list = refunds::refunds_needed(s, &manager).await.unwrap();
    assert_eq!(
        shape(&list),
        vec![
            (second.clone(), RefundStatus::Pending, RefundReason::Voided),
            (first.clone(), RefundStatus::Refunded, RefundReason::Voided)
        ],
        "pending first, then the refunded ones"
    );
    // a refund marked more than 7 days ago leaves the list; a pending one never does
    app.advance(8 * 86_400_000);
    let list = refunds::refunds_needed(s, &manager).await.unwrap();
    assert_eq!(
        shape(&list),
        vec![(second, RefundStatus::Pending, RefundReason::Voided)]
    );
    assert!(
        audit_actions(&app)
            .await
            .contains(&"payment.refunded".to_owned())
    );
}

#[tokio::test]
async fn cli_init_creates_the_installation_once_with_a_given_or_generated_pin() {
    let app = TestApp::empty().await;
    let s = &app.state;
    let pepper = s.config.pin_pepper.expose().as_bytes().to_vec();
    let req = |slug: &str, pin: InitPin| InitRequest {
        outlet_name: "Warung Bu Sari".into(),
        outlet_slug: slug.into(),
        owner_name: "Sari".into(),
        owner_code: "sari".into(),
        pin,
    };
    let given = || InitPin::Given("583920".into());
    let bad_slug = crate::cli::cli_init(&s.db, &pepper, req("Bad Slug", given()), s.now_ms()).await;
    assert!(
        matches!(&bad_slug, Err(CliError::Invalid(_))),
        "{bad_slug:?}"
    );
    assert_eq!(bad_slug.unwrap_err().exit_code(), 2);
    let weak = crate::cli::cli_init(
        &s.db,
        &pepper,
        req("warung-sari", InitPin::Given("123456".into())),
        s.now_ms(),
    )
    .await;
    assert!(
        matches!(weak, Err(CliError::Invalid(_))),
        "the PIN blocklist applies"
    );
    let out = crate::cli::cli_init(&s.db, &pepper, req("warung-sari", given()), s.now_ms())
        .await
        .unwrap();
    assert_eq!(
        (out.owner_code.as_str(), out.generated_pin.as_deref()),
        ("SARI", None)
    );
    auth::login(s, login("SARI", "warung-sari", "583920"), staff_ctx())
        .await
        .unwrap();
    let outlet = repo::outlets::get_by_slug(s.db.read(), "warung-sari")
        .await
        .unwrap()
        .unwrap();
    assert!(!outlet.is_demo);
    let org: String = sqlx::query_scalar("SELECT name FROM organizations")
        .fetch_one(s.db.read())
        .await
        .unwrap();
    assert_eq!(org, crate::cli::INIT_ORGANIZATION);
    let (actor, action): (String, String) =
        sqlx::query_as("SELECT actor_kind, action FROM audit_log ORDER BY id LIMIT 1")
            .fetch_one(s.db.read())
            .await
            .unwrap();
    assert_eq!(
        (actor.as_str(), action.as_str()),
        ("system", "staff.created")
    );
    let again =
        crate::cli::cli_init(&s.db, &pepper, req("lain", InitPin::Generate), s.now_ms()).await;
    assert_eq!(again, Err(CliError::AlreadyInitialized));
    assert_eq!(CliError::AlreadyInitialized.exit_code(), 1);
    // `--generate-pin` on another fresh database: printed once, and it works
    let other = TestApp::empty().await;
    let generated = crate::cli::cli_init(
        &other.state.db,
        &pepper,
        req("warung-dua", InitPin::Generate),
        other.state.now_ms(),
    )
    .await
    .unwrap();
    let pin = generated.generated_pin.unwrap();
    assert!(pin.len() == 6 && pin.chars().all(|c| c.is_ascii_digit()));
    auth::login(&other.state, login("SARI", "warung-dua", &pin), staff_ctx())
        .await
        .unwrap();
}

#[tokio::test]
async fn cli_reset_owner_pin_needs_the_outlet_when_owners_share_a_code() {
    let app = TestApp::fixture().await;
    let s = &app.state;
    let b = repo::outlets::get_by_slug(s.db.read(), crate::seed::FIXTURE_OUTLET_B_SLUG)
        .await
        .unwrap()
        .unwrap();
    let hash =
        crate::auth::hash_pin_blocking(&s.hash_slots, "583920".into(), s.config.pin_pepper.clone())
            .await
            .unwrap();
    let mut tx = s.db.begin_write().await.unwrap();
    repo::staff::insert(
        &mut *tx,
        &repo::NewStaff {
            id: StaffId::generate(),
            organization_id: b.organization_id.clone(),
            outlet_id: b.id.clone(),
            display_name: "Pemilik B".into(),
            staff_code: "PEMILIK".into(),
            role: Role::Owner,
            pin_hash: hash,
            now: s.now_ms(),
        },
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let pepper = s.config.pin_pepper.expose().as_bytes().to_vec();
    let reset = |slug: Option<&'static str>, pin: &'static str| {
        crate::cli::cli_reset_owner_pin(&s.db, &pepper, "pemilik", slug, pin, s.now_ms())
    };
    let ambiguous = reset(None, "692047").await;
    assert_eq!(ambiguous, Err(CliError::AmbiguousOwner));
    assert_eq!(CliError::AmbiguousOwner.exit_code(), 2);
    assert!(matches!(
        reset(Some("uji-b"), "123456").await,
        Err(CliError::Invalid(_))
    ));
    reset(Some("uji-b"), "692047").await.unwrap();
    auth::login(s, login("PEMILIK", "uji-b", "692047"), staff_ctx())
        .await
        .unwrap();
    auth::login(s, login("PEMILIK", "demo", OWNER_PIN), staff_ctx())
        .await
        .unwrap();
    let actions = audit_actions(&app).await;
    assert!(actions.contains(&"staff.pin_reset".to_owned()));
    assert!(actions.contains(&"session.revoked".to_owned()));
}

#[tokio::test]
async fn day_rollover_publishes_pause_end_opening_boundary_and_new_day_once() {
    let app = TestApp::new().await;
    let s = &app.state;
    let owner = who(&app, Role::Owner).await;
    let manager = who(&app, Role::Manager).await;
    let mut rx = s.hub.subscribe();
    assert_eq!(crate::jobs::day_rollover(s).await.unwrap(), 0);
    assert!(drain(&mut rx).is_empty(), "the first run only records");
    // a timed pause: the write publishes its own event and the job adds nothing
    settings::set_ordering_pause(
        s,
        &manager,
        PauseRequest {
            paused: true,
            minutes: Some(15),
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        drain(&mut rx).as_slice(),
        [DomainEvent::OutletChanged { keys }] if keys.contains(&"ordering_paused")
    ));
    crate::jobs::day_rollover(s).await.unwrap();
    assert!(
        drain(&mut rx).is_empty(),
        "no duplicate after a settings write"
    );
    // the pause ends on its own: published once
    app.advance(15 * 60_000 + 1);
    crate::jobs::day_rollover(s).await.unwrap();
    assert!(matches!(
        drain(&mut rx).as_slice(),
        [DomainEvent::OutletChanged { keys }] if *keys == ["ordering_paused"]
    ));
    crate::jobs::day_rollover(s).await.unwrap();
    assert!(drain(&mut rx).is_empty());
    // Friday 2026-11-27 open until 11:00 WIB (it is 10:15)
    let current = settings::outlet_settings(s, &owner).await.unwrap();
    settings::patch_outlet_settings(
        s,
        &owner,
        OutletSettingsPatch {
            opening_hours: Some(vec![OpeningHours {
                weekday: 5,
                open: "08:00".into(),
                close: "11:00".into(),
            }]),
            expected_updated_at: current.updated_at,
            ..Default::default()
        },
        staff_ctx(),
    )
    .await
    .unwrap();
    assert!(matches!(
        drain(&mut rx).as_slice(),
        [DomainEvent::OutletChanged { keys }] if keys.contains(&"opening_hours")
    ));
    crate::jobs::day_rollover(s).await.unwrap();
    assert!(drain(&mut rx).is_empty());
    app.advance(45 * 60_000);
    crate::jobs::day_rollover(s).await.unwrap();
    assert!(matches!(
        drain(&mut rx).as_slice(),
        [DomainEvent::OutletChanged { keys }] if *keys == ["is_open"]
    ));
    // midnight WIB: a new business date (still closed on Saturday: no outlet event)
    app.advance(13 * 3_600_000);
    assert_eq!(crate::jobs::day_rollover(s).await.unwrap(), 1);
    assert!(matches!(
        drain(&mut rx).as_slice(),
        [DomainEvent::BusinessDayChanged { business_date }] if business_date == "2026-11-28"
    ));
}

#[tokio::test]
async fn outlet_b_staff_never_reach_outlet_a_orders_or_accounts() {
    let app = TestApp::fixture().await;
    let s = &app.state;
    let fx = crate::seed::test_fixture_data(s).await.unwrap();
    let kasir_a = session_of(&app, "KASIRA", "640281").await;
    let kasir_b = session_of(&app, "KASIRB", "926475").await;
    assert_ne!(kasir_a.outlet_id, kasir_b.outlet_id);
    let bill = air_order(&app, PaymentMethod::Cash).await;
    let bill_id = row(&app, &bill.public_token).await.id;
    let bill_code = bill.order.bill.clone().unwrap().code;
    assert_eq!(
        code(cashier::bill_lookup(s, &kasir_b, &bill_code).await),
        ErrorCode::BillNotFound
    );
    assert_eq!(
        code(cashier::confirm_cash(s, &kasir_b, &bill_id, cash(5_000, 4_000), &idem()).await),
        ErrorCode::BillNotFound
    );
    assert_eq!(
        code(cashier::staff_order(s, &kasir_b, &bill_id).await),
        ErrorCode::OrderNotFound
    );
    assert!(
        cashier::pending_bills(s, &kasir_b)
            .await
            .unwrap()
            .bills
            .iter()
            .all(|b| b.order_id != bill_id),
        "outlet B's list never shows outlet A's bills"
    );
    assert!(
        cashier::pending_bills(s, &kasir_a)
            .await
            .unwrap()
            .bills
            .iter()
            .any(|b| b.order_id == bill_id)
    );
    // an outlet A code does not log in at outlet B, and a menu item of A is unknown in B
    assert_eq!(
        code(auth::login(s, login("KASIRA", "uji-b", "640281"), staff_ctx()).await),
        ErrorCode::LoginFailed
    );
    let in_b = order_req(
        crate::api::OrderContextInput::Table {
            table_token: fx.tables_b[0].token.clone(),
        },
        ServiceMode::DineIn,
        PaymentMethod::Cash,
        vec![line(&fx.item_a, 1, vec![])],
        0,
    );
    assert_eq!(
        code(ordering::place_order(s, in_b, fresh_ctx(), &idem()).await),
        ErrorCode::ValidationFailed
    );
    // outlet A's cashier confirms its own bill
    cashier::confirm_cash(s, &kasir_a, &bill_id, cash(5_000, 4_000), &idem())
        .await
        .unwrap();
}

#[tokio::test]
async fn kitchen_tickets_show_the_nickname_only_when_enabled_and_carry_no_money() {
    let app = TestApp::new().await;
    let s = &app.state;
    let air = app.item_id("Air Mineral").await;
    let mut req = order_req(
        table(&app, 2).await,
        ServiceMode::DineIn,
        PaymentMethod::Qris,
        vec![line(&air, 1, vec![])],
        4_000,
    );
    req.nickname = Some("Budi".into());
    let created = place(&app, req).await;
    settle(&app, &created.public_token).await;
    let kitchen_s = who(&app, Role::Kitchen).await;
    let board = kitchen::board(s, &kitchen_s).await.unwrap();
    assert_eq!(
        board.queued[0].nickname, None,
        "kitchen_show_nickname is off by default"
    );
    // 8.C: the serialized ticket has exactly the K keys, none of them money
    let v = serde_json::to_value(&board.queued[0]).unwrap();
    let keys: BTreeSet<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    let expected: BTreeSet<&str> = [
        "order_id",
        "version",
        "queue_code",
        "status",
        "service_mode",
        "channel",
        "table_label",
        "nickname",
        "items",
        "item_count",
        "paid_at",
        "preparing_at",
        "ready_at",
        "completed_at",
        "last_called_at",
        "voided_at",
        "void_reason",
        "last_transition",
    ]
    .into_iter()
    .collect();
    assert_eq!(keys, expected);
    let line_keys: BTreeSet<&str> = v["items"][0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        line_keys,
        ["name", "qty", "option_labels", "note"]
            .into_iter()
            .collect()
    );
    let owner = who(&app, Role::Owner).await;
    let current = settings::outlet_settings(s, &owner).await.unwrap();
    settings::patch_outlet_settings(
        s,
        &owner,
        OutletSettingsPatch {
            kitchen_show_nickname: Some(true),
            expected_updated_at: current.updated_at,
            ..Default::default()
        },
        staff_ctx(),
    )
    .await
    .unwrap();
    let board = kitchen::board(s, &kitchen_s).await.unwrap();
    assert_eq!(board.queued[0].nickname.as_deref(), Some("Budi"));
    let tv_json = serde_json::to_string(&tv::tv_snapshot(s, "demo").await.unwrap()).unwrap();
    assert!(
        !tv_json.contains("Budi") && !tv_json.contains("nickname"),
        "never on the TV: {tv_json}"
    );
}

#[tokio::test]
async fn the_receipt_has_no_nickname_and_no_notes() {
    let app = TestApp::new().await;
    let s = &app.state;
    let air = app.item_id("Air Mineral").await;
    let mut l = line(&air, 1, vec![]);
    l.note = Some("tanpa es ZXNOTE482".into());
    let mut req = order_req(
        table(&app, 2).await,
        ServiceMode::DineIn,
        PaymentMethod::Qris,
        vec![l],
        4_000,
    );
    req.nickname = Some("ZXNICK481".into());
    let created = place(&app, req).await;
    settle(&app, &created.public_token).await;
    let snap = ordering::order_snapshot(s, &created.public_token)
        .await
        .unwrap();
    assert_eq!(
        snap.nickname.as_deref(),
        Some("ZXNICK481"),
        "the token holder sees it"
    );
    let receipt = ordering::receipt(s, &created.public_token).await.unwrap();
    assert_eq!(receipt.nickname, None);
    assert!(receipt.lines.iter().all(|l| l.note.is_none()));
    let json = serde_json::to_string(&receipt).unwrap();
    assert!(
        !json.contains("ZXNICK481") && !json.contains("ZXNOTE482"),
        "8.A canaries: {json}"
    );
    assert_eq!(receipt.totals.total, 4_000);
}

#[tokio::test]
async fn one_idempotency_key_confirms_two_different_bills() {
    let app = TestApp::new().await;
    let s = &app.state;
    let cashier_s = who(&app, Role::Cashier).await;
    let a = row(
        &app,
        &air_order(&app, PaymentMethod::Cash).await.public_token,
    )
    .await
    .id;
    let b = row(
        &app,
        &air_order(&app, PaymentMethod::Cash).await.public_token,
    )
    .await
    .id;
    let body = br#"{"amount_received":5000,"ack_unavailable_items":false,"expected_total":4000}"#;
    // the client reuses one key; the hash covers the concrete path (4.6, D-68)
    let key = |order: &OrderId| Idempotency {
        key: "kunci-yang-sama-0123".into(),
        request_hash: crate::http::request_hash(
            &Method::POST,
            &format!("/api/staff/bills/{order}/confirm-cash"),
            body,
        ),
    };
    let first = fresh(
        cashier::confirm_cash(s, &cashier_s, &a, cash(5_000, 4_000), &key(&a))
            .await
            .unwrap(),
    );
    let second = fresh(
        cashier::confirm_cash(s, &cashier_s, &b, cash(5_000, 4_000), &key(&b))
            .await
            .unwrap(),
    );
    assert_eq!(
        (first.order_id.clone(), second.order_id.clone()),
        (a.clone(), b.clone())
    );
    assert_ne!(first.queue_code, second.queue_code);
    match cashier::confirm_cash(s, &cashier_s, &a, cash(5_000, 4_000), &key(&a))
        .await
        .unwrap()
    {
        Idempotent::Replayed { body, .. } => assert_eq!(body["order_id"], a.as_str()),
        Idempotent::Fresh { .. } => panic!("a retry of the first intent replays it"),
    }
    let paid: i64 = sqlx::query_scalar("SELECT count(*) FROM payments WHERE status = 'paid'")
        .fetch_one(s.db.read())
        .await
        .unwrap();
    assert_eq!(paid, 2);
}

#[tokio::test]
async fn step_up_lockout_is_keyed_per_session() {
    let app = TestApp::new().await;
    let s = &app.state;
    let owner_id = app.staff_id(Role::Owner).await;
    let first = who(&app, Role::Manager).await;
    let second = who(&app, Role::Manager).await;
    assert_ne!(first.token_hash, second.token_hash);
    let paid = paid_dine_in(&app).await;
    let id = row(&app, &paid.public_token).await.id;
    let void = |pin: &str| VoidRequest {
        reason: Some("Salah input".into()),
        approver_staff_id: Some(owner_id.clone()),
        step_up_pin: Some(pin.into()),
        refund: Some(RefundMethod::GatewayDashboard),
    };
    for _ in 0..2 {
        assert_eq!(
            code(refunds::void_order(s, &first, &id, void(WRONG), staff_ctx(), &idem()).await),
            ErrorCode::ApproverInvalid
        );
    }
    assert_eq!(
        code(refunds::void_order(s, &first, &id, void(WRONG), staff_ctx(), &idem()).await),
        ErrorCode::StaffLocked,
        "the third wrong PIN locks this session's step-up"
    );
    assert_eq!(
        code(refunds::void_order(s, &first, &id, void(OWNER_PIN), staff_ctx(), &idem()).await),
        ErrorCode::StaffLocked,
        "this session is locked even with the right PIN"
    );
    let done = refunds::void_order(s, &second, &id, void(OWNER_PIN), staff_ctx(), &idem())
        .await
        .unwrap();
    assert_eq!(fresh(done).order.status, OrderStatus::Voided);
    auth::login(s, login("PEMILIK", "demo", OWNER_PIN), staff_ctx())
        .await
        .unwrap();
    assert!(
        audit_actions(&app)
            .await
            .contains(&"order.void_denied".to_owned())
    );
}

#[tokio::test]
async fn background_requests_never_keep_a_session_alive_but_a_user_request_does() {
    let app = TestApp::new().await;
    let s = &app.state;
    let extract = |req: axum::http::Request<axum::body::Body>| async move {
        let (mut parts, _body) = req.into_parts();
        StaffSession::from_request_parts(&mut parts, s)
            .await
            .map(|_| ())
            .map_err(|r| r.status())
    };
    let t = app.login(Role::Cashier).await;
    for _ in 0..14 {
        app.advance(60_000);
        extract(TestApp::with_session(app.get("/api/staff/me"), &t))
            .await
            .unwrap();
        let hold = app.json("POST", "/api/staff/bills/0b5c/hold", serde_json::json!({}));
        extract(TestApp::with_session(hold, &t)).await.unwrap();
        let mut flagged = TestApp::with_session(
            app.json(
                "POST",
                "/api/staff/bills/0b5c/confirm-cash",
                serde_json::json!({}),
            ),
            &t,
        );
        flagged
            .headers_mut()
            .insert("x-pm-background", "1".parse().unwrap());
        extract(flagged).await.unwrap();
    }
    app.advance(60_001);
    assert_eq!(
        extract(TestApp::with_session(app.get("/api/staff/me"), &t)).await,
        Err(StatusCode::UNAUTHORIZED),
        "15 minutes of background traffic only: locked"
    );
    // a user-initiated request (a scan lookup) at minute 14 resets the timer
    let u = app.login(Role::Cashier).await;
    app.advance(14 * 60_000);
    extract(TestApp::with_session(
        app.get("/api/staff/bills/K7P4Q2"),
        &u,
    ))
    .await
    .unwrap();
    app.advance(14 * 60_000);
    extract(TestApp::with_session(app.get("/api/staff/me"), &u))
        .await
        .unwrap();
    app.advance(60_001);
    assert_eq!(
        extract(TestApp::with_session(app.get("/api/staff/me"), &u)).await,
        Err(StatusCode::UNAUTHORIZED)
    );
    let session = staff_session(&app, &u).await;
    assert_eq!(session.role, Role::Cashier);
}

#[tokio::test]
async fn a_late_or_expired_charge_follows_the_worker_rules_with_the_simulator() {
    // the simulator pipeline: a failed charge leaves the order payable (7.7)
    let app = TestApp::new().await;
    let s = &app.state;
    let a = air_order(&app, PaymentMethod::Qris).await;
    crate::services::payments::demo_fail(s, &a.public_token)
        .await
        .unwrap();
    let r = row(&app, &a.public_token).await;
    assert_eq!(
        (r.status, r.payment_status),
        (OrderStatus::PendingPayment, PaymentStatus::Failed)
    );
    let attempt = repo::payments::latest_for_order(s.db.read(), &r.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(attempt.status, AttemptStatus::Failed);
}

#[tokio::test]
async fn the_sweeper_fails_stale_creating_attempts_and_drops_stale_in_progress_keys() {
    let app = TestApp::new().await;
    let s = &app.state;
    // a crash between the charge's two transactions (7.2 step 5): the attempt stays
    // `creating` and the request's key stays `in_progress`
    let a = air_order(&app, PaymentMethod::Qris).await;
    let id = row(&app, &a.public_token).await.id;
    sqlx::query("UPDATE payments SET status = 'creating' WHERE order_id = ?1")
        .bind(&id)
        .execute(s.db.write())
        .await
        .unwrap();
    let key = idem();
    repo::idempotency::insert_in_progress(
        s.db.write(),
        &format!("orders.payment:{id}"),
        &key.key,
        &key.request_hash,
        s.now_ms(),
        s.now_ms() + crate::domain::limits::IDEMPOTENCY_TTL_MS,
    )
    .await
    .unwrap();
    let report = crate::jobs::sweep_expired(s).await.unwrap();
    assert_eq!(
        (report.attempts_failed, report.keys_deleted),
        (0, 0),
        "younger than 2 min: left alone"
    );
    app.advance(crate::domain::limits::STALE_CREATING_MS + 1);
    let report = crate::jobs::sweep_expired(s).await.unwrap();
    assert_eq!((report.attempts_failed, report.keys_deleted), (1, 1));
    let attempt = repo::payments::latest_for_order(s.db.read(), &id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(attempt.status, AttemptStatus::Failed);
    let r = row(&app, &a.public_token).await;
    assert_eq!(
        (r.status, r.payment_status),
        (OrderStatus::PendingPayment, PaymentStatus::Failed),
        "the order stays payable with a payment error"
    );
    let keys: i64 =
        sqlx::query_scalar("SELECT count(*) FROM idempotency_keys WHERE state = 'in_progress'")
            .fetch_one(s.db.read())
            .await
            .unwrap();
    assert_eq!(keys, 0);
}

#[tokio::test]
async fn demo_data_without_pos_demo_refuses_to_start() {
    // 2.7 fail-closed list: POS_DEMO=false on a database holding a demo outlet (public PINs)
    let app = TestApp::with_env(&[("POS_DEMO", "0")]).await;
    let s = &app.state;
    assert!(!s.config.demo);
    assert_eq!(
        crate::seed::ensure_seed(s).await.unwrap(),
        crate::seed::SeedOutcome::NeedsInit,
        "an empty database without demo mode waits for `pesan-mandiri init`"
    );
    assert!(matches!(
        crate::seed::seed_demo(s, None).await.unwrap(),
        crate::seed::SeedOutcome::Demo { .. }
    ));
    assert_eq!(
        crate::seed::ensure_seed(s).await.unwrap(),
        crate::seed::SeedOutcome::DemoDataWithoutDemo
    );
    assert!(crate::seed::DEMO_DATA_REFUSED.contains("POS_DEMO"));
    // with POS_DEMO the same kind of database starts normally
    let demo = TestApp::new().await;
    assert_eq!(
        crate::seed::ensure_seed(&demo.state).await.unwrap(),
        crate::seed::SeedOutcome::AlreadySeeded
    );
}

/// Serialize, deserialize, compare: the response DTOs keep their shape over the wire.
fn round_trip<T>(what: &str, v: &T)
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let json = serde_json::to_value(v).unwrap();
    let back: T = serde_json::from_value(json.clone())
        .unwrap_or_else(|e| panic!("{what} does not read back: {e}: {json}"));
    assert_eq!(&back, v, "{what}");
}

#[tokio::test]
async fn every_response_dto_round_trips_with_real_data() {
    let app = TestApp::new().await;
    let s = &app.state;
    let owner = who(&app, Role::Owner).await;
    let cashier_s = who(&app, Role::Cashier).await;
    let kitchen_s = who(&app, Role::Kitchen).await;
    let qris = paid_dine_in(&app).await;
    round_trip("OrderCreated", &qris);
    let bill = air_order(&app, PaymentMethod::Cash).await;
    let bill_id = row(&app, &bill.public_token).await.id;
    round_trip(
        "OrderSnapshot",
        &ordering::order_snapshot(s, &bill.public_token)
            .await
            .unwrap(),
    );
    round_trip(
        "MenuSnapshot",
        &crate::services::menu_query::menu_for_outlet(s, "demo")
            .await
            .unwrap(),
    );
    round_trip(
        "OutletBrief list",
        &crate::services::menu_query::landing(s).await.unwrap(),
    );
    round_trip(
        "PendingBills",
        &cashier::pending_bills(s, &cashier_s).await.unwrap(),
    );
    round_trip(
        "StaffSummary",
        &cashier::staff_summary(s, &cashier_s).await.unwrap(),
    );
    round_trip(
        "BillDetail",
        &cashier::hold_bill(s, &cashier_s, &bill_id).await.unwrap(),
    );
    round_trip(
        "CashConfirmed",
        &fresh(
            cashier::confirm_cash(s, &cashier_s, &bill_id, cash(5_000, 4_000), &idem())
                .await
                .unwrap(),
        ),
    );
    round_trip(
        "StaffOrderView",
        &cashier::staff_order(s, &cashier_s, &bill_id).await.unwrap(),
    );
    round_trip(
        "BoardSnapshot",
        &kitchen::board(s, &kitchen_s).await.unwrap(),
    );
    round_trip("TvSnapshot", &tv::tv_snapshot(s, "demo").await.unwrap());
    round_trip(
        "DailyReport",
        &crate::services::reports::daily_report(s, &owner, "2026-11-27")
            .await
            .unwrap(),
    );
    round_trip(
        "ReportOrderRow list",
        &crate::services::reports::daily_orders(s, &owner, "2026-11-27")
            .await
            .unwrap(),
    );
    round_trip(
        "OutletSettings",
        &settings::outlet_settings(s, &owner).await.unwrap(),
    );
    round_trip(
        "StaffView list",
        &crate::services::admin_staff::list_staff(s, &owner)
            .await
            .unwrap(),
    );
    round_trip(
        "TableView list",
        &crate::services::admin_tables::list_tables(s, &owner)
            .await
            .unwrap(),
    );
    round_trip(
        "MenuItemAdminView list",
        &crate::services::admin_menu::list_menu_items(s, &owner)
            .await
            .unwrap(),
    );
    round_trip(
        "CategoryView list",
        &crate::services::admin_menu::list_categories(s, &owner)
            .await
            .unwrap(),
    );
    round_trip(
        "OptionGroupView list",
        &crate::services::admin_menu::list_option_groups(s, &owner)
            .await
            .unwrap(),
    );
    round_trip("StaffBrief", &auth::me(s, &cashier_s).await.unwrap());
    round_trip(
        "LoginPageData",
        &auth::login_page_data(s, Some("demo")).await.unwrap(),
    );
    round_trip(
        "StaffAlerts",
        &crate::services::alerts::staff_alerts(s, &cashier_s)
            .await
            .unwrap(),
    );
    round_trip(
        "PrivacyPage",
        &crate::services::privacy::privacy_page(s, Some("demo"))
            .await
            .unwrap(),
    );
    let id = row(&app, &qris.public_token).await.id;
    let voided = fresh(
        refunds::void_order(
            s,
            &owner,
            &id,
            VoidRequest {
                reason: Some("Pesanan dobel".into()),
                approver_staff_id: None,
                step_up_pin: Some(OWNER_PIN.into()),
                refund: Some(RefundMethod::GatewayDashboard),
            },
            staff_ctx(),
            &idem(),
        )
        .await
        .unwrap(),
    );
    round_trip("VoidResult", &voided);
    round_trip(
        "RefundNeeded list",
        &refunds::refunds_needed(s, &owner).await.unwrap(),
    );
    let air = app.item_id("Air Mineral").await;
    let counter_order = fresh(
        counter::create_counter_order(
            s,
            &cashier_s,
            CounterOrderRequest {
                lines: vec![line(&air, 1, vec![])],
                nickname: None,
                expected_total: 4_000,
                payment: CounterPayment::Qris,
            },
            &idem(),
        )
        .await
        .unwrap(),
    );
    round_trip("CounterOrderCreated", &counter_order);
    round_trip(
        "CounterOrderView",
        &counter::check_counter_payment(s, &cashier_s, &counter_order.order.order_id)
            .await
            .unwrap(),
    );
}
