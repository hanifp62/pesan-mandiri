#![cfg(test)]
//! Customer menu, quote and ordering flows (05 13.1 integration rows).

use super::*;
use crate::api::{OpeningHours, OutletSettingsPatch, QuoteRequest, StatusBatchRequest};
use crate::api::{TransitionRequest, UnavailableReason};
use crate::domain::limits::{CASH_EXTENSION_MS, EXPIRY_GRACE_MS, MAX_CASH_EXTENSIONS};
use crate::domain::{
    AttemptStatus, CancelledBy, Channel, ContextKind, OrderStatus, PaymentStatus, TableSource,
    TvState,
};
use crate::services::ordering::QrImageSource;
use crate::services::{
    admin_menu, admin_tables, kitchen, menu_query, ordering, quote, settings, tv,
};

#[tokio::test]
async fn menu_reads_contexts_and_errors() {
    let app = TestApp::new().await;
    let s = &app.state;
    let token = app.table_token(5).await;
    let menu = menu_query::menu_for_table(s, &token).await.unwrap();
    let ctx = menu.context.clone().unwrap();
    assert_eq!(ctx.kind, ContextKind::Table);
    assert_eq!(ctx.table_label.as_deref(), Some("Meja 5"));
    assert_eq!(ctx.table_source, Some(TableSource::Qr));
    assert_eq!(menu.categories.len(), 3);
    let items: Vec<_> = menu.categories.iter().flat_map(|c| &c.items).collect();
    assert_eq!(items.len(), 12);
    let lumpia = items.iter().find(|i| i.name == "Lumpia Sayur").unwrap();
    assert!(!lumpia.available, "sold-out items stay on the menu");
    let mie = items.iter().find(|i| i.name == "Mie Goreng Pedas").unwrap();
    assert_eq!(mie.option_groups[0].name, "Level pedas");
    assert_eq!(mie.option_groups[0].options.len(), 6);
    assert!(menu.outlet.is_open && !menu.outlet.ordering_paused && menu.outlet.cash_enabled);
    assert_eq!(menu.boot_id, s.hub.boot_id.to_string());

    let counter_menu = menu_query::menu_for_outlet(s, "demo").await.unwrap();
    let c = counter_menu.context.unwrap();
    assert_eq!(c.kind, ContextKind::Counter);
    assert_eq!(c.table_token, None, "no manual-table entry exists (D-66)");

    assert_eq!(
        code(menu_query::menu_for_table(s, "../../x").await),
        ErrorCode::TableQrInvalid
    );
    assert_eq!(
        code(menu_query::menu_for_table(s, "AAAAAAAAAAAAAAAA").await),
        ErrorCode::TableQrInvalid
    );
    assert_eq!(
        code(menu_query::menu_for_outlet(s, "nope").await),
        ErrorCode::OutletNotFound
    );
    assert_eq!(
        code(menu_query::menu_for_outlet(s, "BAD SLUG").await),
        ErrorCode::OutletNotFound
    );

    // a rotated token answers 410 and names its outlet for the counter link (D-66)
    let manager = who(&app, Role::Manager).await;
    let tables = admin_tables::list_tables(s, &manager).await.unwrap();
    let t5 = tables.iter().find(|t| t.number == 5).unwrap();
    admin_tables::regenerate_table_token(s, &manager, &t5.id)
        .await
        .unwrap();
    assert_eq!(
        code(menu_query::menu_for_table(s, &token).await),
        ErrorCode::TableQrRevoked
    );
    let outlet = menu_query::revoked_table_outlet(s, &token).await.unwrap();
    assert_eq!(outlet.slug, "demo");
    assert_eq!(outlet.privacy_url, "/privasi?outlet=demo");
    assert_eq!(
        code(menu_query::revoked_table_outlet(s, "AAAAAAAAAAAAAAAA").await),
        ErrorCode::TableQrInvalid
    );
    let air = app.item_id("Air Mineral").await;
    let gone = ordering::place_order(
        s,
        order_req(
            OrderContextInput::Table {
                table_token: token.clone(),
            },
            ServiceMode::DineIn,
            PaymentMethod::Cash,
            vec![line(&air, 1, vec![])],
            4_000,
        ),
        fresh_ctx(),
        &idem(),
    )
    .await;
    assert_eq!(
        code(gone),
        ErrorCode::TableQrRevoked,
        "no order with an old card (06 SEC-04)"
    );

    let (color, _) = menu_query::theme_css(s, "demo").await.unwrap();
    assert_eq!(color, "#C2410C");
    assert_eq!(
        code(menu_query::theme_css(s, "nope").await),
        ErrorCode::OutletNotFound
    );
    assert_eq!(menu_query::landing(s).await.unwrap().len(), 1);
}

#[tokio::test]
async fn quote_prices_lines_and_reports_unavailable_ones() {
    let app = TestApp::new().await;
    let s = &app.state;
    let mie = app.item_id("Mie Goreng Pedas").await;
    let lumpia = app.item_id("Lumpia Sayur").await;
    let lvl2 = app.option_id("Level pedas", "Level 2").await;
    let telur = app.option_id("Tambahan", "Telur ceplok").await;
    let mut l1 = line(&mie, 2, vec![lvl2.clone(), telur.clone()]);
    l1.key = Some("a".into());
    l1.seen_unit_price = Some(14_000);
    let q = quote::quote(
        s,
        &QuoteRequest {
            context: counter(&app),
            service_mode: ServiceMode::Takeaway,
            lines: vec![l1, line(&lumpia, 1, vec![])],
            menu_version: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(q.lines[0].line.line_total, 36_000, "(15.000 + 3.000) x 2");
    assert_eq!(
        q.lines[0].line.option_labels,
        vec!["Level 2", "Telur ceplok"]
    );
    assert_eq!(q.lines[0].price_changed_from, Some(14_000));
    assert_eq!(q.lines[0].key.as_deref(), Some("a"));
    assert!(!q.lines[1].available);
    assert_eq!(
        q.lines[1].unavailable_reason,
        Some(UnavailableReason::SoldOut)
    );
    assert!(!q.all_available);
    assert_eq!(q.totals.total, 36_000, "totals cover the available lines");
    assert_eq!(q.totals.qris_fee, 0);
    assert!(q.totals.tax.is_none(), "no tax line at 0%");
    let subs = q.substitutes.get(&lumpia).unwrap();
    assert!(!subs.is_empty() && subs.iter().all(|x| x.id != lumpia));
    assert!(q.outlet_state.qris_available);

    let quote_of = |lines: Vec<LineInput>| {
        let req = QuoteRequest {
            context: counter(&app),
            service_mode: ServiceMode::Takeaway,
            lines,
            menu_version: None,
        };
        async move { quote::quote(s, &req).await }
    };
    assert_eq!(code(quote_of(vec![]).await), ErrorCode::CartEmpty);
    let air = app.item_id("Air Mineral").await;
    assert_eq!(
        code(quote_of((0..31).map(|_| line(&air, 1, vec![])).collect()).await),
        ErrorCode::CartTooLarge
    );
    assert_eq!(
        code(quote_of((0..6).map(|_| line(&air, 20, vec![])).collect()).await),
        ErrorCode::CartTooLarge,
        "120 portions exceed the 100 cap"
    );
    assert_eq!(
        code(quote_of(vec![line(&air, 0, vec![])]).await),
        ErrorCode::ValidationFailed
    );
    assert_eq!(
        code(quote_of(vec![line(&air, 21, vec![])]).await),
        ErrorCode::ValidationFailed
    );
    let mut long_note = line(&air, 1, vec![]);
    long_note.note = Some("x".repeat(121));
    assert_eq!(
        code(quote_of(vec![long_note]).await),
        ErrorCode::ValidationFailed
    );
    assert_eq!(
        code(quote_of(vec![line(&MenuItemId::generate(), 1, vec![])]).await),
        ErrorCode::ValidationFailed
    );
    // option violations (06 SEC-10): required group missing, two of a max-1 group, duplicate,
    // an option of a group the item does not offer, an unknown (foreign) option
    let lvl3 = app.option_id("Level pedas", "Level 3").await;
    let dingin = app.option_id("Penyajian", "Dingin").await;
    for opts in [
        vec![],
        vec![lvl2.clone(), lvl3],
        vec![lvl2.clone(), lvl2.clone()],
        vec![lvl2.clone(), dingin],
        vec![OptionId::generate()],
    ] {
        assert_eq!(
            code(quote_of(vec![line(&mie, 1, opts.clone())]).await),
            ErrorCode::OptionSelectionInvalid,
            "{opts:?}"
        );
    }
    assert_eq!(
        code(
            quote::quote(
                s,
                &QuoteRequest {
                    context: OrderContextInput::Counter {
                        outlet_slug: "nope".into()
                    },
                    service_mode: ServiceMode::Takeaway,
                    lines: vec![line(&air, 1, vec![])],
                    menu_version: None,
                },
            )
            .await
        ),
        ErrorCode::OutletNotFound
    );
}

#[tokio::test]
async fn qris_order_to_settlement_queue_held_call_and_completion() {
    let app = TestApp::new().await;
    let s = &app.state;
    let created = paid_dine_in(&app).await;
    let token = created.public_token.clone();
    assert_eq!(created.order.status, OrderStatus::PendingPayment);
    assert_eq!(created.order.payment_status, PaymentStatus::Pending);
    let q = created.order.qris.clone().unwrap();
    assert_eq!(q.status, AttemptStatus::Pending);
    assert_eq!(q.merchant_name.as_deref(), Some("KANTIN DEMO"));
    let snap = ordering::order_snapshot(s, &token).await.unwrap();
    assert_eq!(snap.status, OrderStatus::Queued);
    assert_eq!(
        snap.queue_code.as_deref(),
        Some("A-001"),
        "dine-in prefix A, first of the day"
    );
    assert_eq!(snap.channel, Channel::QrTable);
    assert!(snap.receipt_url.is_some());

    let kitchen_staff = who(&app, Role::Kitchen).await;
    let order_id = row(&app, &token).await.id;
    let r = kitchen::transition_order(
        s,
        &kitchen_staff,
        &order_id,
        TransitionRequest {
            expected: OrderStatus::Queued,
            to: OrderStatus::Preparing,
        },
    )
    .await
    .unwrap();
    assert!(r.applied);
    assert_eq!(
        r.ticket.status,
        OrderStatus::Preparing,
        "staff see the real status at once"
    );
    let held = ordering::order_snapshot(s, &token).await.unwrap();
    assert_eq!(
        held.status,
        OrderStatus::Queued,
        "public status waits for the 5 s hold"
    );
    assert_eq!(held.preparing_at, None);
    app.advance(5_000);
    assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 1);
    let announced = ordering::order_snapshot(s, &token).await.unwrap();
    assert_eq!(announced.status, OrderStatus::Preparing);
    assert!(
        announced.version > held.version,
        "an announcement bumps the version clients cache by (BUILD_SPEC BS-03)"
    );

    kitchen::transition_order(
        s,
        &kitchen_staff,
        &order_id,
        TransitionRequest {
            expected: OrderStatus::Preparing,
            to: OrderStatus::Ready,
        },
    )
    .await
    .unwrap();
    let held = ordering::order_snapshot(s, &token).await.unwrap();
    assert_eq!(held.status, OrderStatus::Preparing);
    assert_eq!(held.last_called_at, None, "no phone chime during the hold");
    let tvs = tv::tv_snapshot(s, "demo").await.unwrap();
    assert!(tvs.ready.is_empty() && tvs.preparing.len() == 1);
    app.advance(5_000);
    crate::jobs::announce_held(s).await.unwrap();
    let tvs = tv::tv_snapshot(s, "demo").await.unwrap();
    assert_eq!(tvs.ready.len(), 1);
    assert_eq!(tvs.ready[0].code, "A-001");
    let call = tvs.call.unwrap();
    assert_eq!(
        call.speech.map(|sp| sp.primary).as_deref(),
        Some("Nomor antrean A satu, pesanan siap diambil.")
    );
    assert!(
        ordering::order_snapshot(s, &token)
            .await
            .unwrap()
            .last_called_at
            .is_some()
    );

    kitchen::transition_order(
        s,
        &kitchen_staff,
        &order_id,
        TransitionRequest {
            expected: OrderStatus::Ready,
            to: OrderStatus::Completed,
        },
    )
    .await
    .unwrap();
    app.advance(5_000);
    crate::jobs::announce_held(s).await.unwrap();
    let tvs = tv::tv_snapshot(s, "demo").await.unwrap();
    assert!(
        tvs.ready.is_empty() && tvs.preparing.is_empty(),
        "collected numbers leave the TV"
    );
    let done = ordering::order_snapshot(s, &token).await.unwrap();
    assert_eq!(done.status, OrderStatus::Completed);
    assert_eq!(crate::domain::tv_state(done.status), Some(TvState::Gone));
    let receipt = ordering::receipt(s, &token).await.unwrap();
    assert_eq!(receipt.totals.total, 4_000);
    // the QR of a paid order is gone
    assert_eq!(
        code(ordering::qris_image(s, &token).await),
        ErrorCode::OrderNotFound
    );
}

#[tokio::test]
async fn qris_image_receipt_and_snapshot_errors() {
    let app = TestApp::new().await;
    let s = &app.state;
    let qris = air_order(&app, PaymentMethod::Qris).await;
    match ordering::qris_image(s, &qris.public_token).await.unwrap() {
        QrImageSource::Payload(p) => assert!(p.starts_with(crate::payments::SIMULATOR_QR_PREFIX)),
        QrImageSource::Png(_) => panic!("the simulator always has a qr_string"),
    }
    let cash = air_order(&app, PaymentMethod::Cash).await;
    assert_eq!(
        code(ordering::qris_image(s, &cash.public_token).await),
        ErrorCode::OrderNotFound
    );
    assert_eq!(
        code(ordering::receipt(s, &cash.public_token).await),
        ErrorCode::OrderNotPayable
    );
    assert_eq!(
        code(ordering::order_snapshot(s, "AAAAAAAAAAAAAAAAAAAAAA").await),
        ErrorCode::OrderNotFound
    );
    assert_eq!(
        code(ordering::qris_image(s, "nope").await),
        ErrorCode::OrderNotFound
    );
    let bill = cash.order.bill.clone().unwrap();
    assert_eq!(bill.code.len(), 6);
    assert_eq!(bill.display_code.len(), 7);
    assert!(bill.qr_payload.starts_with("PM-"));
    assert!(
        cash.order
            .bill
            .unwrap()
            .code
            .bytes()
            .all(|b| crate::codes::BILL_ALPHABET.contains(&b))
    );
}

#[tokio::test]
async fn expiry_with_clock_advance_and_reorder() {
    let app = TestApp::new().await;
    let s = &app.state;
    let cash = air_order(&app, PaymentMethod::Cash).await;
    let qris = air_order(&app, PaymentMethod::Qris).await;
    app.advance(15 * 60_000 + EXPIRY_GRACE_MS);
    let report = crate::jobs::sweep_expired(s).await.unwrap();
    assert_eq!(
        (report.qris_expired, report.cash_expired),
        (1, 0),
        "only the 15-minute QRIS deadline has passed"
    );
    let q = ordering::order_snapshot(s, &qris.public_token)
        .await
        .unwrap();
    assert_eq!(q.status, OrderStatus::Cancelled);
    assert_eq!(q.payment_status, PaymentStatus::Expired);
    assert_eq!(q.cancelled_by, Some(CancelledBy::System));
    assert_eq!(q.qris.unwrap().status, AttemptStatus::Expired);
    assert_eq!(
        ordering::order_snapshot(s, &cash.public_token)
            .await
            .unwrap()
            .status,
        OrderStatus::PendingPayment
    );
    app.advance(15 * 60_000);
    let report = crate::jobs::sweep_expired(s).await.unwrap();
    assert_eq!(
        report.cash_expired, 1,
        "the 30-minute cash bill expires next"
    );
    assert_eq!(
        ordering::order_snapshot(s, &cash.public_token)
            .await
            .unwrap()
            .status,
        OrderStatus::Cancelled
    );

    // "Buat QRIS Baru": a new order replaces the expired one
    let again = fresh(
        ordering::reorder(
            s,
            &qris.public_token,
            crate::api::ReorderRequest {
                payment_method: PaymentMethod::Qris,
                expected_total: None,
            },
            fresh_ctx(),
            &idem(),
        )
        .await
        .unwrap(),
    );
    assert_eq!(again.order.status, OrderStatus::PendingPayment);
    let old = ordering::order_snapshot(s, &qris.public_token)
        .await
        .unwrap();
    assert_eq!(
        old.replaced_by.as_deref(),
        Some(again.public_token.as_str())
    );
    assert_eq!(
        code(
            ordering::reorder(
                s,
                &qris.public_token,
                crate::api::ReorderRequest {
                    payment_method: PaymentMethod::Qris,
                    expected_total: None,
                },
                fresh_ctx(),
                &idem()
            )
            .await
        ),
        ErrorCode::ReorderNotAllowed,
        "an order is replaced once"
    );
    assert_eq!(
        code(
            ordering::reorder(
                s,
                &again.public_token,
                crate::api::ReorderRequest {
                    payment_method: PaymentMethod::Cash,
                    expected_total: None,
                },
                fresh_ctx(),
                &idem()
            )
            .await
        ),
        ErrorCode::ReorderNotAllowed,
        "an active order cannot be reordered"
    );
    // a reorder with a changed price answers TOTAL_CHANGED against the old total
    let manager = who(&app, Role::Manager).await;
    let air = app.item_id("Air Mineral").await;
    let current = admin_menu::get_menu_item(s, &manager, &air).await.unwrap();
    admin_menu::patch_menu_item(
        s,
        &manager,
        &air,
        crate::api::MenuItemPatch {
            price: Some(4_500),
            expected_updated_at: current.updated_at,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(
        code(
            ordering::reorder(
                s,
                &cash.public_token,
                crate::api::ReorderRequest {
                    payment_method: PaymentMethod::Cash,
                    expected_total: None,
                },
                fresh_ctx(),
                &idem()
            )
            .await
        ),
        ErrorCode::TotalChanged
    );
}

#[tokio::test]
async fn cash_extension_rules() {
    let app = TestApp::new().await;
    let s = &app.state;
    let cash = air_order(&app, PaymentMethod::Cash).await;
    let t = &cash.public_token;
    assert_eq!(
        code(ordering::extend_bill(s, t, &idem()).await),
        ErrorCode::ExtendNotAllowed
    );
    app.advance(26 * 60_000);
    let snap = fresh(ordering::extend_bill(s, t, &idem()).await.unwrap());
    let bill = snap.bill.unwrap();
    assert_eq!(bill.extensions_left, MAX_CASH_EXTENSIONS - 1);
    assert_eq!(
        bill.expires_at,
        cash.order.bill.unwrap().expires_at + CASH_EXTENSION_MS
    );
    let qris = air_order(&app, PaymentMethod::Qris).await;
    assert_eq!(
        code(ordering::extend_bill(s, &qris.public_token, &idem()).await),
        ErrorCode::ExtendNotAllowed
    );
    // at most 10 extensions
    for _ in 1..MAX_CASH_EXTENSIONS {
        app.advance(CASH_EXTENSION_MS);
        ordering::extend_bill(s, t, &idem()).await.unwrap();
    }
    app.advance(CASH_EXTENSION_MS);
    assert_eq!(
        code(ordering::extend_bill(s, t, &idem()).await),
        ErrorCode::ExtendNotAllowed
    );
    // an extended bill can still switch to QRIS: the counter resets (BUILD_SPEC A-1)
    let switched = fresh(
        ordering::change_payment(s, t, PaymentMethod::Qris, &idem())
            .await
            .unwrap(),
    );
    assert_eq!(switched.payment_method, PaymentMethod::Qris);
    assert_eq!(row(&app, t).await.extensions_used, 0);
    let paid = paid_dine_in(&app).await;
    assert_eq!(
        code(ordering::extend_bill(s, &paid.public_token, &idem()).await),
        ErrorCode::OrderNotPayable
    );
}

/// F-CR-05 (3.4.4, 5.3): a cash bill past its deadline that the sweeper has not closed yet is
/// not extended back to life; the snapshot offers no extension and the next sweep cancels it.
#[tokio::test]
async fn a_bill_past_its_deadline_is_not_extended() {
    let app = TestApp::new().await;
    let s = &app.state;
    let cash = air_order(&app, PaymentMethod::Cash).await;
    let t = &cash.public_token;
    let expires_at = cash.order.bill.clone().unwrap().expires_at;
    app.advance(expires_at - s.now_ms() + 1_000);
    let snap = ordering::order_snapshot(s, t).await.unwrap();
    assert!(!snap.bill.unwrap().can_extend);
    assert_eq!(
        code(ordering::extend_bill(s, t, &idem()).await),
        ErrorCode::OrderNotPayable
    );
    let r = row(&app, t).await;
    assert_eq!(
        (r.payment_expires_at, r.extensions_used),
        (Some(expires_at), 0)
    );
    assert_eq!(crate::jobs::sweep_expired(s).await.unwrap().cash_expired, 1);
    assert_eq!(row(&app, t).await.status, OrderStatus::Cancelled);
}

#[tokio::test]
async fn idempotent_replay_key_reuse_and_in_progress() {
    let app = TestApp::new().await;
    let s = &app.state;
    let air = app.item_id("Air Mineral").await;
    let req = order_req(
        counter(&app),
        ServiceMode::Takeaway,
        PaymentMethod::Cash,
        vec![line(&air, 1, vec![])],
        4_000,
    );
    let key = idem();
    let c = ctx(7);
    let first = fresh(
        ordering::place_order(s, req.clone(), c.clone(), &key)
            .await
            .unwrap(),
    );
    match ordering::place_order(s, req.clone(), c.clone(), &key)
        .await
        .unwrap()
    {
        Idempotent::Replayed { status, body } => {
            assert_eq!(status, axum::http::StatusCode::CREATED);
            assert_eq!(body["public_token"], first.public_token.as_str());
        }
        Idempotent::Fresh { .. } => panic!("same key and body must replay"),
    }
    let reused = Idempotency {
        request_hash: token_hash("another body"),
        ..key.clone()
    };
    assert_eq!(
        code(ordering::place_order(s, req.clone(), c.clone(), &reused).await),
        ErrorCode::IdempotencyKeyReused
    );
    let busy = idem();
    let outlet = app.outlet().await;
    repo::idempotency::insert_in_progress(
        s.db.write(),
        &crate::services::scopes::orders_create(&outlet.id),
        &busy.key,
        &busy.request_hash,
        s.now_ms(),
        s.now_ms() + 60_000,
    )
    .await
    .unwrap();
    let err = ordering::place_order(s, req, c.clone(), &busy)
        .await
        .unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::IdempotencyInProgress);
    assert_eq!(err.retry_after_s(), Some(1));
    let orders: i64 = sqlx::query_scalar("SELECT count(*) FROM orders")
        .fetch_one(s.db.read())
        .await
        .unwrap();
    assert_eq!(orders, 1, "one side effect for the key");
}

/// RB-01: a 409 ITEM_SOLD_OUT at submit names the one sold-out menu (5.8 C-02 `{Nama menu}`),
/// the words the live sold-out path shows; two sold-out menus keep the generic form.
#[tokio::test]
async fn sold_out_at_submit_names_the_one_menu() {
    let app = TestApp::new().await;
    let s = &app.state;
    let air = app.item_id("Air Mineral").await;
    let lumpia = app.item_id("Lumpia Sayur").await;
    let place = || {
        let lines = vec![line(&air, 1, vec![]), line(&lumpia, 1, vec![])];
        let req = order_req(
            counter(&app),
            ServiceMode::Takeaway,
            PaymentMethod::Cash,
            lines,
            13_000,
        );
        async move { ordering::place_order(s, req, fresh_ctx(), &idem()).await }
    };
    let err = place().await.unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::ItemSoldOut);
    let details = err.details().unwrap();
    assert_eq!(details["Nama menu"], "Lumpia Sayur");
    assert_eq!(details["item_ids"][0], lumpia.as_str());
    assert!(
        err.message().starts_with(
            "Lumpia Sayur baru saja habis. Pesanan belum dibuat dan belum ada pembayaran."
        ),
        "{}",
        err.message()
    );

    let kitchen_s = who(&app, Role::Kitchen).await;
    kitchen::set_item_availability(s, &kitchen_s, &air, false)
        .await
        .unwrap();
    let err = place().await.unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::ItemSoldOut);
    assert!(err.details().unwrap().get("Nama menu").is_none());
    assert!(
        err.message().starts_with("Ada menu yang baru saja habis."),
        "{}",
        err.message()
    );
}

#[tokio::test]
async fn sold_out_price_change_paused_closed_and_qris_off() {
    let app = TestApp::new().await;
    let s = &app.state;
    let air = app.item_id("Air Mineral").await;
    let lumpia = app.item_id("Lumpia Sayur").await;
    let place_with = |lines: Vec<LineInput>, total: i64, method: PaymentMethod| {
        let req = order_req(counter(&app), ServiceMode::Takeaway, method, lines, total);
        async move { ordering::place_order(s, req, fresh_ctx(), &idem()).await }
    };
    let err = place_with(vec![line(&lumpia, 1, vec![])], 9_000, PaymentMethod::Cash)
        .await
        .unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::ItemSoldOut);
    let details = err.details().unwrap();
    assert_eq!(details["quote"]["all_available"], false);
    assert_eq!(details["item_ids"][0], lumpia.as_str());
    let err = place_with(vec![line(&air, 1, vec![])], 3_000, PaymentMethod::Cash)
        .await
        .unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::TotalChanged);
    assert_eq!(err.details().unwrap()["quote"]["totals"]["total"], 4_000);

    let owner = who(&app, Role::Owner).await;
    let current = settings::outlet_settings(s, &owner).await.unwrap();
    settings::patch_outlet_settings(
        s,
        &owner,
        OutletSettingsPatch {
            ordering_paused: Some(true),
            expected_updated_at: current.updated_at,
            ..Default::default()
        },
        staff_ctx(),
    )
    .await
    .unwrap();
    assert_eq!(
        code(place_with(vec![line(&air, 1, vec![])], 4_000, PaymentMethod::Cash).await),
        ErrorCode::OrderingPaused
    );
    // counter orders entered by the cashier still work while paused
    let cashier = who(&app, Role::Cashier).await;
    crate::services::counter::create_counter_order(
        s,
        &cashier,
        crate::api::CounterOrderRequest {
            lines: vec![line(&air, 1, vec![])],
            nickname: None,
            expected_total: 4_000,
            payment: crate::api::CounterPayment::Cash {
                amount_received: 5_000,
            },
        },
        &idem(),
    )
    .await
    .unwrap();
    app.advance(1);
    let current = settings::outlet_settings(s, &owner).await.unwrap();
    // closed: open only on a weekday that is not today (27 Nov 2026 is a Friday, weekday 5)
    settings::patch_outlet_settings(
        s,
        &owner,
        OutletSettingsPatch {
            ordering_paused: Some(false),
            opening_hours: Some(vec![OpeningHours {
                weekday: 1,
                open: "08:00".into(),
                close: "17:00".into(),
            }]),
            expected_updated_at: current.updated_at,
            ..Default::default()
        },
        staff_ctx(),
    )
    .await
    .unwrap();
    let err = place_with(vec![line(&air, 1, vec![])], 4_000, PaymentMethod::Cash)
        .await
        .unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::OutletClosed);
    assert!(err.details().unwrap()["next_open_at"].is_i64());
    app.advance(1);
    let current = settings::outlet_settings(s, &owner).await.unwrap();
    settings::patch_outlet_settings(
        s,
        &owner,
        OutletSettingsPatch {
            opening_hours: Some(vec![]),
            qris_enabled: Some(false),
            step_up_pin: Some(crate::testing::OWNER_PIN.into()),
            expected_updated_at: current.updated_at,
            ..Default::default()
        },
        staff_ctx(),
    )
    .await
    .unwrap();
    assert_eq!(
        code(place_with(vec![line(&air, 1, vec![])], 4_000, PaymentMethod::Qris).await),
        ErrorCode::QrisUnavailable
    );
    place_with(vec![line(&air, 1, vec![])], 4_000, PaymentMethod::Cash)
        .await
        .unwrap();
}

#[tokio::test]
async fn order_spam_limits_per_device_ip_and_table() {
    let app = TestApp::new().await;
    let s = &app.state;
    let air = app.item_id("Air Mineral").await;
    // counter entries are takeaway only (06 SEC-11); tables accept either mode
    let req = |context: OrderContextInput| {
        order_req(
            context,
            ServiceMode::Takeaway,
            PaymentMethod::Cash,
            vec![line(&air, 1, vec![])],
            4_000,
        )
    };
    let device = ctx(1);
    for _ in 0..3 {
        ordering::place_order(s, req(counter(&app)), device.clone(), &idem())
            .await
            .unwrap();
    }
    let err = ordering::place_order(s, req(counter(&app)), device.clone(), &idem())
        .await
        .unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::TooManyUnpaidOrders);
    assert_eq!(err.retry_after_s(), Some(60));
    // 8 unpaid orders per table, each from another device and IP
    let t2 = table(&app, 2).await;
    for i in 0..8 {
        ordering::place_order(s, req(t2.clone()), ctx(100 + i), &idem())
            .await
            .unwrap();
    }
    assert_eq!(
        code(ordering::place_order(s, req(t2.clone()), ctx(200), &idem()).await),
        ErrorCode::TableUnpaidLimit
    );
    // 20 unpaid orders per client IP across devices
    let ip_ctx = |n: u32| CustomerCtx {
        client_ip: IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1)),
        device_hash: Some(token_hash(&format!("nat-{n}"))),
    };
    for n in 0..20 {
        ordering::place_order(s, req(counter(&app)), ip_ctx(n), &idem())
            .await
            .unwrap();
    }
    assert_eq!(
        code(ordering::place_order(s, req(counter(&app)), ip_ctx(99), &idem()).await),
        ErrorCode::TooManyUnpaidOrders
    );
    // the device bucket: 5 orders per 10 minutes even when each is paid at once
    let fast = ctx(500);
    for _ in 0..5 {
        let c = fresh(
            ordering::place_order(s, req(counter(&app)), fast.clone(), &idem())
                .await
                .unwrap(),
        );
        let cashier = who(&app, Role::Cashier).await;
        crate::services::cashier::confirm_cash(
            s,
            &cashier,
            &row(&app, &c.public_token).await.id,
            crate::api::ConfirmCashRequest {
                amount_received: 4_000,
                ack_unavailable_items: false,
                expected_total: 4_000,
            },
            &idem(),
        )
        .await
        .unwrap();
    }
    let err = ordering::place_order(s, req(counter(&app)), fast.clone(), &idem())
        .await
        .unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::OrderRateLimited, "C-03 (4.5)");
    assert!(err.message().contains("menit"), "{}", err.message());
}

#[tokio::test]
async fn change_payment_switches_methods_and_recovers_from_failures() {
    let app = TestApp::new().await;
    let s = &app.state;
    let qris = air_order(&app, PaymentMethod::Qris).await;
    let t = &qris.public_token;
    let snap = fresh(
        ordering::change_payment(s, t, PaymentMethod::Cash, &idem())
            .await
            .unwrap(),
    );
    assert_eq!(snap.payment_method, PaymentMethod::Cash);
    assert!(snap.bill.is_some(), "a bill code replaces the QR");
    assert_eq!(snap.payment_status, PaymentStatus::Unpaid);
    let attempts: Vec<String> =
        sqlx::query_scalar("SELECT status FROM payments ORDER BY created_at")
            .fetch_all(s.db.read())
            .await
            .unwrap();
    assert_eq!(attempts, vec!["cancelled"]);
    let back = fresh(
        ordering::change_payment(s, t, PaymentMethod::Qris, &idem())
            .await
            .unwrap(),
    );
    assert_eq!(back.payment_method, PaymentMethod::Qris);
    assert!(back.bill.is_none());
    assert_eq!(back.qris.unwrap().status, AttemptStatus::Pending);
    // the payment-change bucket: burst 3, then one per minute
    ordering::change_payment(s, t, PaymentMethod::Cash, &idem())
        .await
        .unwrap();
    assert_eq!(
        code(ordering::change_payment(s, t, PaymentMethod::Qris, &idem()).await),
        ErrorCode::RateLimited
    );
    // a failed charge shows payment_error with the exit to cash, and "Coba Lagi" works
    let other = air_order(&app, PaymentMethod::Qris).await;
    let failed = crate::services::payments::demo_fail(s, &other.public_token)
        .await
        .unwrap();
    let pe = failed.payment_error.unwrap();
    assert_eq!(pe.code, ErrorCode::GatewayUnavailable);
    assert!(pe.retryable);
    assert_eq!(failed.switchable_to, Some(PaymentMethod::Cash));
    let retry = fresh(
        ordering::change_payment(s, &other.public_token, PaymentMethod::Qris, &idem())
            .await
            .unwrap(),
    );
    assert_eq!(retry.payment_status, PaymentStatus::Pending);
    assert!(retry.payment_error.is_none());
    // paid and cancelled orders
    let paid = paid_dine_in(&app).await;
    assert_eq!(
        code(ordering::change_payment(s, &paid.public_token, PaymentMethod::Cash, &idem()).await),
        ErrorCode::OrderAlreadyPaid
    );
    let gone = air_order(&app, PaymentMethod::Cash).await;
    ordering::cancel_by_customer(s, &gone.public_token, &idem())
        .await
        .unwrap();
    assert_eq!(
        code(ordering::change_payment(s, &gone.public_token, PaymentMethod::Qris, &idem()).await),
        ErrorCode::OrderNotPayable
    );
    assert_eq!(
        code(ordering::change_payment(s, "nope", PaymentMethod::Qris, &idem()).await),
        ErrorCode::OrderNotFound
    );
}

#[tokio::test]
async fn check_payment_status_batch_and_customer_cancel() {
    let app = TestApp::new().await;
    let s = &app.state;
    let qris = air_order(&app, PaymentMethod::Qris).await;
    ordering::check_payment(s, &qris.public_token)
        .await
        .unwrap();
    assert_eq!(
        code(ordering::check_payment(s, &qris.public_token).await),
        ErrorCode::PaymentCheckTooSoon,
        "4.5: one check per order per 5 s"
    );
    app.advance(5_000);
    ordering::check_payment(s, &qris.public_token)
        .await
        .unwrap();
    assert_eq!(
        code(ordering::check_payment(s, "nope").await),
        ErrorCode::OrderNotFound
    );

    let cash = air_order(&app, PaymentMethod::Cash).await;
    let batch = ordering::status_batch(
        s,
        &StatusBatchRequest {
            tokens: vec![
                cash.public_token.clone(),
                "AAAAAAAAAAAAAAAAAAAAAA".into(),
                "bad".into(),
            ],
        },
    )
    .await
    .unwrap();
    assert!(batch[0].found && batch[0].status == Some(OrderStatus::PendingPayment));
    assert!(!batch[1].found && !batch[2].found);
    let too_many = StatusBatchRequest {
        tokens: (0..31).map(|i| format!("t{i}")).collect(),
    };
    assert_eq!(
        code(ordering::status_batch(s, &too_many).await),
        ErrorCode::ValidationFailed
    );

    let snap = fresh(
        ordering::cancel_by_customer(s, &cash.public_token, &idem())
            .await
            .unwrap(),
    );
    assert_eq!(snap.status, OrderStatus::Cancelled);
    assert_eq!(snap.cancelled_by, Some(CancelledBy::Customer));
    let again = fresh(
        ordering::cancel_by_customer(s, &cash.public_token, &idem())
            .await
            .unwrap(),
    );
    assert_eq!(
        again.status,
        OrderStatus::Cancelled,
        "a second cancel answers the state"
    );
    let q = fresh(
        ordering::cancel_by_customer(s, &qris.public_token, &idem())
            .await
            .unwrap(),
    );
    assert_eq!(q.qris.unwrap().status, AttemptStatus::Cancelled);
    let paid = paid_dine_in(&app).await;
    assert_eq!(
        code(ordering::cancel_by_customer(s, &paid.public_token, &idem()).await),
        ErrorCode::OrderAlreadyPaid,
        "5.4: a paid order answers ORDER_ALREADY_PAID with its queue code"
    );
    assert_eq!(
        code(ordering::cancel_by_customer(s, "nope", &idem()).await),
        ErrorCode::OrderNotFound
    );
    // a deny needs a payable order; a cancelled cash bill showed no QR, so nothing settles
    // (a settlement on the cancelled QRIS order is a late payment: the test below)
    assert_eq!(
        code(crate::services::payments::demo_fail(s, &qris.public_token).await),
        ErrorCode::OrderNotPayable
    );
    assert_eq!(
        code(crate::services::payments::demo_settle(s, &cash.public_token).await),
        ErrorCode::OrderNotPayable
    );
}

/// EXA-01 (13.2 "late payment after cancel", 7.7): the simulator settles a cancelled QRIS order
/// through the real pipeline, which records the money as a late payment (7.3 step 4): the order
/// stays cancelled (D-10), the phone gets C-09, the cashier an alert and the owner a refund entry.
#[tokio::test]
async fn demo_settle_on_a_cancelled_order_records_a_late_payment() {
    let app = TestApp::new().await;
    let s = &app.state;
    let qris = air_order(&app, PaymentMethod::Qris).await;
    let cancelled = fresh(
        ordering::cancel_by_customer(s, &qris.public_token, &idem())
            .await
            .unwrap(),
    );
    assert_eq!(cancelled.status, OrderStatus::Cancelled);
    assert!(cancelled.late_payment.is_none());

    let snap = crate::services::payments::demo_settle(s, &qris.public_token)
        .await
        .unwrap();
    assert_eq!(snap.status, OrderStatus::Cancelled, "never revived (D-10)");
    // the `order` event a phone already on C7 receives must be newer than what it holds (6.5
    // rule 2: order streams drop anything not newer), as for a held call (3.4.6 rule 3)
    assert!(
        snap.version > cancelled.version,
        "{} then {}",
        cancelled.version,
        snap.version
    );
    let late = snap.late_payment.clone().unwrap();
    assert_eq!(
        (late.kind, late.amount),
        (crate::api::AlertKind::LatePayment, 4_000)
    );
    let id = row(&app, &qris.public_token).await.id;
    let attempt = repo::payments::latest_for_order(s.db.read(), &id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(attempt.status, AttemptStatus::PaidUnapplied);
    let actions = audit_actions(&app).await;
    assert!(
        actions.contains(&"demo.settlement".to_owned()),
        "{actions:?}"
    );
    assert!(actions.contains(&"payment.late".to_owned()), "{actions:?}");
    let owner = who(&app, Role::Owner).await;
    let refunds = crate::services::refunds::refunds_needed(s, &owner)
        .await
        .unwrap();
    assert_eq!(refunds.len(), 1);
    assert_eq!(refunds[0].reason, crate::api::RefundReason::LatePayment);
    let cashier_s = who(&app, Role::Cashier).await;
    let alerts = crate::services::alerts::staff_alerts(s, &cashier_s)
        .await
        .unwrap();
    assert_eq!(
        alerts.alerts.len(),
        1,
        "alert.created for the cashier screens"
    );

    // a repeat answers the recorded state and records nothing new
    let again = crate::services::payments::demo_settle(s, &qris.public_token)
        .await
        .unwrap();
    assert_eq!(again.late_payment, snap.late_payment);
    assert_eq!(audit_actions(&app).await.len(), actions.len());
    let refunds = crate::services::refunds::refunds_needed(s, &owner)
        .await
        .unwrap();
    assert_eq!(refunds.len(), 1);

    // the owner marks it returned: the phone's C-09 learns it through a newer `order` event
    crate::services::refunds::mark_refunded(
        s,
        &owner,
        &refunds[0].payment_id,
        crate::api::MarkRefundedRequest {
            method: crate::domain::RefundMethod::GatewayDashboard,
        },
    )
    .await
    .unwrap();
    let refunded = ordering::order_snapshot(s, &qris.public_token)
        .await
        .unwrap();
    assert!(refunded.version > again.version);
    assert_eq!(
        refunded.late_payment.map(|l| l.status),
        Some(crate::api::RefundStatus::Refunded)
    );
    assert_eq!(refunded.status, OrderStatus::Cancelled);
}

#[tokio::test]
async fn nickname_is_normalized_or_discarded_per_outlet_setting() {
    let app = TestApp::new().await;
    let s = &app.state;
    let air = app.item_id("Air Mineral").await;
    let mut req = order_req(
        counter(&app),
        ServiceMode::Takeaway,
        PaymentMethod::Cash,
        vec![line(&air, 1, vec![])],
        4_000,
    );
    req.nickname = Some(" Bu\u{202e}di\u{200b} ".into());
    let c = fresh(
        ordering::place_order(s, req.clone(), fresh_ctx(), &idem())
            .await
            .unwrap(),
    );
    assert_eq!(c.order.nickname.as_deref(), Some("Budi"));
    req.nickname = Some("<b>x</b>".into());
    assert_eq!(
        code(ordering::place_order(s, req.clone(), fresh_ctx(), &idem()).await),
        ErrorCode::ValidationFailed
    );
    let owner = who(&app, Role::Owner).await;
    let current = settings::outlet_settings(s, &owner).await.unwrap();
    settings::patch_outlet_settings(
        s,
        &owner,
        OutletSettingsPatch {
            collect_nickname: Some(false),
            expected_updated_at: current.updated_at,
            ..Default::default()
        },
        staff_ctx(),
    )
    .await
    .unwrap();
    req.nickname = Some("ZXNICK481".into());
    let c = fresh(
        ordering::place_order(s, req, fresh_ctx(), &idem())
            .await
            .unwrap(),
    );
    assert_eq!(c.order.nickname, None, "06 SEC-84: discarded, not stored");
    assert_eq!(row(&app, &c.public_token).await.nickname, None);
}

#[tokio::test]
async fn place_order_runs_the_4_2_checks_in_order() {
    let app = TestApp::new().await;
    let s = &app.state;
    let air = app.item_id("Air Mineral").await;
    let lumpia = app.item_id("Lumpia Sayur").await; // sold out in the demo seed
    let manager = who(&app, Role::Manager).await;
    let cash = |context: OrderContextInput, lines: Vec<LineInput>, total: i64| {
        order_req(
            context,
            ServiceMode::Takeaway,
            PaymentMethod::Cash,
            lines,
            total,
        )
    };
    let one_air = || vec![line(&air, 1, vec![])];
    let pause = |paused: bool| crate::api::PauseRequest {
        paused,
        minutes: None,
    };
    // open and not paused come before the spam limits: refused attempts take no order token
    settings::set_ordering_pause(s, &manager, pause(true))
        .await
        .unwrap();
    let device = ctx(7_001);
    for _ in 0..6 {
        assert_eq!(
            code(
                ordering::place_order(
                    s,
                    cash(counter(&app), one_air(), 4_000),
                    device.clone(),
                    &idem()
                )
                .await
            ),
            ErrorCode::OrderingPaused
        );
    }
    settings::set_ordering_pause(s, &manager, pause(false))
        .await
        .unwrap();
    for _ in 0..3 {
        ordering::place_order(
            s,
            cash(counter(&app), one_air(), 4_000),
            device.clone(),
            &idem(),
        )
        .await
        .expect("six paused attempts used none of the 5 order tokens");
    }
    // the spam limits come before pricing: at its unpaid cap the device gets 429 whatever else
    // is wrong with the cart (stale total, sold-out item)
    for (lines, total) in [(one_air(), 1_000), (vec![line(&lumpia, 1, vec![])], 9_000)] {
        let err = ordering::place_order(
            s,
            cash(counter(&app), lines, total),
            device.clone(),
            &idem(),
        )
        .await
        .unwrap_err();
        assert_eq!(err.error_code(), ErrorCode::TooManyUnpaidOrders);
        assert!(
            err.retry_after_s().is_some(),
            "every 429 carries Retry-After"
        );
    }
    let t4 = table(&app, 4).await;
    for i in 0..8 {
        ordering::place_order(
            s,
            cash(t4.clone(), one_air(), 4_000),
            ctx(7_100 + i),
            &idem(),
        )
        .await
        .unwrap();
    }
    let err = ordering::place_order(
        s,
        cash(t4.clone(), vec![line(&lumpia, 1, vec![])], 1),
        ctx(7_200),
        &idem(),
    )
    .await
    .unwrap_err();
    assert_eq!(
        err.error_code(),
        ErrorCode::TableUnpaidLimit,
        "C-04 before 409"
    );
    assert_eq!(err.details().unwrap()["table_label"], "Meja 4");
    // then pricing: availability before the expected total, the expected total before the
    // maximum total, the maximum total before QRIS availability
    sqlx::query("UPDATE outlets SET max_order_total = 10000, qris_enabled = 0 WHERE slug = 'demo'")
        .execute(s.db.write())
        .await
        .unwrap();
    let place_fresh = |req: CreateOrderRequest| async move {
        code(ordering::place_order(s, req, fresh_ctx(), &idem()).await)
    };
    assert_eq!(
        place_fresh(cash(counter(&app), vec![line(&lumpia, 1, vec![])], 1)).await,
        ErrorCode::ItemSoldOut
    );
    assert_eq!(
        place_fresh(cash(counter(&app), vec![line(&air, 3, vec![])], 1)).await,
        ErrorCode::TotalChanged
    );
    let mut qris_large = cash(counter(&app), vec![line(&air, 3, vec![])], 12_000);
    qris_large.payment_method = PaymentMethod::Qris;
    assert_eq!(place_fresh(qris_large).await, ErrorCode::OrderTotalTooLarge);
    let mut qris = cash(counter(&app), one_air(), 4_000);
    qris.payment_method = PaymentMethod::Qris;
    assert_eq!(place_fresh(qris).await, ErrorCode::QrisUnavailable);
    // a closed outlet answers OUTLET_CLOSED before any spam limit, also for a capped device
    app.advance(1);
    let owner = who(&app, Role::Owner).await;
    let current = settings::outlet_settings(s, &owner).await.unwrap();
    // open only on Monday (27 Nov 2026 is a Friday)
    settings::patch_outlet_settings(
        s,
        &owner,
        OutletSettingsPatch {
            expected_updated_at: current.updated_at,
            opening_hours: Some(vec![OpeningHours {
                weekday: 1,
                open: "08:00".into(),
                close: "17:00".into(),
            }]),
            ..OutletSettingsPatch::default()
        },
        staff_ctx(),
    )
    .await
    .unwrap();
    assert_eq!(
        code(
            ordering::place_order(
                s,
                cash(counter(&app), one_air(), 4_000),
                device.clone(),
                &idem()
            )
            .await
        ),
        ErrorCode::OutletClosed
    );
}

#[tokio::test]
async fn reorder_answers_like_place_order_for_its_table_or_counter() {
    // Orchestrator ruling NEW-C2-02: a reorder from a table that is no longer active answers
    // 410 TABLE_INACTIVE exactly like POST /api/orders on that table's QR (no counter
    // fallback), a counter original reorders as a counter takeaway order, and no path creates
    // a qr_counter order with service_mode dine_in (06 SEC-11)
    let app = TestApp::new().await;
    let s = &app.state;
    let air = app.item_id("Air Mineral").await;
    let manager = who(&app, Role::Manager).await;
    let table_3 = table(&app, 3).await;
    let at_table = place(
        &app,
        order_req(
            table_3.clone(),
            ServiceMode::DineIn,
            PaymentMethod::Cash,
            vec![line(&air, 1, vec![])],
            4_000,
        ),
    )
    .await;
    let at_counter = air_order(&app, PaymentMethod::Cash).await;
    for token in [&at_table.public_token, &at_counter.public_token] {
        ordering::cancel_by_customer(s, token, &idem())
            .await
            .unwrap();
    }
    let table_id = row(&app, &at_table.public_token).await.table_id.unwrap();
    let set_active = |active: bool| crate::api::TablePatch {
        is_active: Some(active),
        ..Default::default()
    };
    admin_tables::update_table(s, &manager, &table_id, set_active(false))
        .await
        .unwrap();
    let cash = || crate::api::ReorderRequest {
        payment_method: PaymentMethod::Cash,
        expected_total: None,
    };
    assert_eq!(
        code(ordering::reorder(s, &at_table.public_token, cash(), fresh_ctx(), &idem()).await),
        ErrorCode::TableInactive,
        "no silent counter fallback"
    );
    assert_eq!(
        code(
            ordering::place_order(
                s,
                order_req(
                    table_3,
                    ServiceMode::DineIn,
                    PaymentMethod::Cash,
                    vec![line(&air, 1, vec![])],
                    4_000,
                ),
                fresh_ctx(),
                &idem()
            )
            .await
        ),
        ErrorCode::TableInactive,
        "the same answer as POST /api/orders"
    );
    assert!(
        row(&app, &at_table.public_token)
            .await
            .replaced_by_order_id
            .is_none(),
        "the refused reorder replaced nothing"
    );
    let again = fresh(
        ordering::reorder(s, &at_counter.public_token, cash(), fresh_ctx(), &idem())
            .await
            .unwrap(),
    );
    assert_eq!(
        (
            again.order.channel,
            again.order.service_mode,
            again.order.table_label.clone()
        ),
        (Channel::QrCounter, ServiceMode::Takeaway, None),
        "a counter original reorders as a counter takeaway order"
    );
    // with the table active again, the table order reorders at its table
    admin_tables::update_table(s, &manager, &table_id, set_active(true))
        .await
        .unwrap();
    let again = fresh(
        ordering::reorder(s, &at_table.public_token, cash(), fresh_ctx(), &idem())
            .await
            .unwrap(),
    );
    assert_eq!(
        (again.order.channel, again.order.service_mode),
        (Channel::QrTable, ServiceMode::DineIn)
    );
    assert_eq!(again.order.table_label.as_deref(), Some("Meja 3"));
    let counter_dine_in: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM orders WHERE channel = 'qr_counter' AND service_mode = 'dine_in'",
    )
    .fetch_one(s.db.read())
    .await
    .unwrap();
    assert_eq!(counter_dine_in, 0);
}

#[tokio::test]
async fn the_nickname_is_checked_after_the_open_paused_and_spam_checks() {
    // NEW-C2-03 (4.2 order of checks): the nickname is normalized inside the order transaction
    // after the open, paused and spam checks and before pricing, so a paused outlet answers
    // 409 and a capped device 429 whatever the nickname is
    let app = TestApp::new().await;
    let s = &app.state;
    let air = app.item_id("Air Mineral").await;
    let manager = who(&app, Role::Manager).await;
    let order = |nickname: Option<&str>, expected_total: i64| {
        let mut req = order_req(
            counter(&app),
            ServiceMode::Takeaway,
            PaymentMethod::Cash,
            vec![line(&air, 1, vec![])],
            expected_total,
        );
        req.nickname = nickname.map(str::to_owned);
        req
    };
    let bad = Some("<b>x</b>");
    let pause = |paused: bool| crate::api::PauseRequest {
        paused,
        minutes: None,
    };
    settings::set_ordering_pause(s, &manager, pause(true))
        .await
        .unwrap();
    assert_eq!(
        code(ordering::place_order(s, order(bad, 4_000), fresh_ctx(), &idem()).await),
        ErrorCode::OrderingPaused,
        "a paused outlet answers 409 before the nickname"
    );
    settings::set_ordering_pause(s, &manager, pause(false))
        .await
        .unwrap();
    let device = ctx(8_001);
    for _ in 0..3 {
        ordering::place_order(s, order(Some("Budi"), 4_000), device.clone(), &idem())
            .await
            .unwrap();
    }
    let err = ordering::place_order(s, order(bad, 4_000), device, &idem())
        .await
        .unwrap_err();
    assert_eq!(
        err.error_code(),
        ErrorCode::TooManyUnpaidOrders,
        "a capped device answers 429 before the nickname"
    );
    assert!(err.retry_after_s().is_some());
    // otherwise the nickname is the first problem, before pricing (a stale total)
    let err = ordering::place_order(s, order(bad, 1), fresh_ctx(), &idem())
        .await
        .unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::ValidationFailed);
    assert_eq!(
        err.message(),
        AppError::coded(ErrorCode::ValidationFailed).message()
    );
    // the counter (cashier) entry normalizes its nickname in the same place
    let cashier = who(&app, Role::Cashier).await;
    let counter_order = |nickname: &str| crate::api::CounterOrderRequest {
        lines: vec![line(&air, 1, vec![])],
        nickname: Some(nickname.to_owned()),
        payment: crate::api::CounterPayment::Cash {
            amount_received: 4_000,
        },
        expected_total: 4_000,
    };
    assert_eq!(
        code(
            crate::services::counter::create_counter_order(
                s,
                &cashier,
                counter_order("<b>x</b>"),
                &idem()
            )
            .await
        ),
        ErrorCode::ValidationFailed
    );
    let made = fresh(
        crate::services::counter::create_counter_order(
            s,
            &cashier,
            counter_order(" Bu\u{200b}di "),
            &idem(),
        )
        .await
        .unwrap(),
    );
    assert_eq!(made.order.nickname.as_deref(), Some("Budi"));
}

#[tokio::test]
async fn qris_view_says_whether_a_qr_was_ever_shown() {
    // 10.0 honesty rule (06 SEC-23, C-06, C-07): `qr_shown` turns true when an attempt reaches
    // pending with a QR and stays true when the attempt then fails or expires
    let app = TestApp::new().await;
    let s = &app.state;
    let shown = air_order(&app, PaymentMethod::Qris).await;
    let q = shown.order.qris.clone().unwrap();
    assert_eq!((q.status, q.qr_shown), (AttemptStatus::Pending, true));
    let failed = crate::services::payments::demo_fail(s, &shown.public_token)
        .await
        .unwrap();
    let q = failed.qris.unwrap();
    assert_eq!(
        (q.status, q.qr_shown),
        (AttemptStatus::Failed, true),
        "a QR was on screen before the gateway failed it"
    );
    let expiring = air_order(&app, PaymentMethod::Qris).await;
    app.advance(15 * 60_000 + EXPIRY_GRACE_MS);
    crate::jobs::sweep_expired(s).await.unwrap();
    let snap = ordering::order_snapshot(s, &expiring.public_token)
        .await
        .unwrap();
    assert_eq!(snap.status, OrderStatus::Cancelled);
    let q = snap.qris.unwrap();
    assert_eq!((q.status, q.qr_shown), (AttemptStatus::Expired, true));
}

#[tokio::test]
async fn an_order_from_a_regenerated_table_qr_never_reaches_the_table_again() {
    // 06 SEC-04 and SEC-11 (pos-web-customer request, /pesanan/{token} C7 "Ubah Pesanan" and
    // "Pesan Lagi"): once a table QR is regenerated, an order placed with the old token neither
    // reveals the new token (menu_url is the counter menu) nor orders for the table again
    // (reorder answers 410 TABLE_QR_REVOKED, like POST /api/orders with the old card)
    let app = TestApp::new().await;
    let s = &app.state;
    let air = app.item_id("Air Mineral").await;
    let manager = who(&app, Role::Manager).await;
    let old_token = app.table_token(4).await;
    let dine_in = |context: OrderContextInput| {
        order_req(
            context,
            ServiceMode::DineIn,
            PaymentMethod::Cash,
            vec![line(&air, 1, vec![])],
            4_000,
        )
    };
    let cash = || crate::api::ReorderRequest {
        payment_method: PaymentMethod::Cash,
        expected_total: None,
    };
    let at_table = place(&app, dine_in(table(&app, 4).await)).await;
    // the table was created in the same millisecond as the order (fixed test clock): still
    // the order's own token
    assert_eq!(
        ordering::order_snapshot(s, &at_table.public_token)
            .await
            .unwrap()
            .menu_url,
        format!("/q/{old_token}")
    );
    ordering::cancel_by_customer(s, &at_table.public_token, &idem())
        .await
        .unwrap();
    let t4 = admin_tables::list_tables(s, &manager)
        .await
        .unwrap()
        .into_iter()
        .find(|t| t.number == 4)
        .unwrap();
    admin_tables::regenerate_table_token(s, &manager, &t4.id)
        .await
        .unwrap();
    let new_token = app.table_token(4).await;
    assert_ne!(new_token, old_token);
    let snap = ordering::order_snapshot(s, &at_table.public_token)
        .await
        .unwrap();
    assert_eq!(
        snap.menu_url, "/o/demo",
        "the counter menu, never the new QR"
    );
    assert!(
        !serde_json::to_string(&snap).unwrap().contains(&new_token),
        "the new token appears nowhere in the old order"
    );
    assert_eq!(
        code(ordering::reorder(s, &at_table.public_token, cash(), fresh_ctx(), &idem()).await),
        ErrorCode::TableQrRevoked
    );
    assert_eq!(
        code(
            ordering::place_order(
                s,
                dine_in(OrderContextInput::Table {
                    table_token: old_token.clone()
                }),
                fresh_ctx(),
                &idem()
            )
            .await
        ),
        ErrorCode::TableQrRevoked,
        "the same answer as POST /api/orders with the old card"
    );
    // a revoked QR answers first, also for a table deactivated since (as the old card does)
    let set_active = |active: bool| crate::api::TablePatch {
        is_active: Some(active),
        ..Default::default()
    };
    admin_tables::update_table(s, &manager, &t4.id, set_active(false))
        .await
        .unwrap();
    assert_eq!(
        code(ordering::reorder(s, &at_table.public_token, cash(), fresh_ctx(), &idem()).await),
        ErrorCode::TableQrRevoked
    );
    admin_tables::update_table(s, &manager, &t4.id, set_active(true))
        .await
        .unwrap();
    assert!(
        row(&app, &at_table.public_token)
            .await
            .replaced_by_order_id
            .is_none(),
        "the refused reorders replaced nothing"
    );
    // an order placed with the new QR reaches the table and links to the new QR
    app.advance(1);
    let fresh_order = place(&app, dine_in(table(&app, 4).await)).await;
    assert_eq!(
        ordering::order_snapshot(s, &fresh_order.public_token)
            .await
            .unwrap()
            .menu_url,
        format!("/q/{new_token}")
    );
    ordering::cancel_by_customer(s, &fresh_order.public_token, &idem())
        .await
        .unwrap();
    let again = fresh(
        ordering::reorder(s, &fresh_order.public_token, cash(), fresh_ctx(), &idem())
            .await
            .unwrap(),
    );
    assert_eq!(again.order.channel, Channel::QrTable);
    assert_eq!(again.order.table_label.as_deref(), Some("Meja 4"));
    assert_eq!(again.order.menu_url, format!("/q/{new_token}"));
}
