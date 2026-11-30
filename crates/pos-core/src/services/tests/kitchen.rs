#![cfg(test)]
//! Kitchen board: transitions, undo, return, recall, void, availability (05 5.1; 06 SEC-35).

use super::*;
use crate::api::{RefundReason, TransitionRequest, UndoRequest, VoidRequest};
use crate::domain::limits::{RETURN_WINDOW_MS, UNDO_WINDOW_MS};
use crate::domain::{
    AttemptStatus, OrderId, OrderStatus, PaymentStatus, RefundMethod, StaffId, TransitionKind,
};
use crate::services::{kitchen, ordering, refunds};

fn step(expected: OrderStatus, to: OrderStatus) -> TransitionRequest {
    TransitionRequest { expected, to }
}

async fn paid_id(app: &TestApp) -> (String, OrderId) {
    let created = paid_dine_in(app).await;
    let id = row(app, &created.public_token).await.id;
    (created.public_token, id)
}

#[tokio::test]
async fn board_lists_tickets_and_hides_money_from_kitchen_sessions() {
    let app = TestApp::new().await;
    let s = &app.state;
    paid_id(&app).await;
    let cashier = who(&app, Role::Cashier).await;
    let kitchen_s = who(&app, Role::Kitchen).await;
    let b = kitchen::board(s, &cashier).await.unwrap();
    assert_eq!(b.queued.len(), 1);
    assert_eq!(b.sla.warn_minutes, 8);
    assert_eq!(b.business_date, "2026-11-27");
    let lumpia = app.item_id("Lumpia Sayur").await;
    assert!(
        b.availability
            .iter()
            .any(|a| a.item_id == lumpia && !a.available),
        "the availability panel lists sold-out items"
    );
    let k = kitchen::board(s, &kitchen_s).await.unwrap();
    // 5.2: kitchen tickets carry no money keys at all (06 SEC-58)
    let ticket = serde_json::to_string(&k.queued[0]).unwrap();
    for key in ["total", "price", "amount", "subtotal", "tax"] {
        assert!(!ticket.contains(&format!("\"{key}")), "{key} in {ticket}");
    }
    assert_eq!(k.queued[0].items[0].name, "Air Mineral");
}

#[tokio::test]
async fn transitions_conflicts_and_two_devices() {
    let app = TestApp::new().await;
    let s = &app.state;
    let (_, id) = paid_id(&app).await;
    let a = who(&app, Role::Kitchen).await;
    let b = who(&app, Role::Cashier).await;
    assert_eq!(
        code(
            kitchen::transition_order(
                s,
                &a,
                &id,
                step(OrderStatus::Queued, OrderStatus::Completed)
            )
            .await
        ),
        ErrorCode::TransitionNotAllowed
    );
    assert_eq!(
        code(
            kitchen::transition_order(
                s,
                &a,
                &id,
                step(OrderStatus::PendingPayment, OrderStatus::Queued)
            )
            .await
        ),
        ErrorCode::TransitionNotAllowed
    );
    let first = kitchen::transition_order(
        s,
        &a,
        &id,
        step(OrderStatus::Queued, OrderStatus::Preparing),
    )
    .await
    .unwrap();
    assert!(first.applied);
    let t = first.ticket.last_transition.clone().unwrap();
    assert_eq!(t.kind, TransitionKind::Forward);
    assert_eq!(t.undo_until, Some(t.at + UNDO_WINDOW_MS));
    let second = kitchen::transition_order(
        s,
        &b,
        &id,
        step(OrderStatus::Queued, OrderStatus::Preparing),
    )
    .await
    .unwrap();
    assert!(!second.applied, "the other device already did it");
    let err = kitchen::transition_order(s, &b, &id, step(OrderStatus::Queued, OrderStatus::Ready))
        .await
        .unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::OrderStatusConflict);
    assert_eq!(err.details().unwrap()["current"], "preparing");
    assert_eq!(
        code(
            kitchen::transition_order(
                s,
                &a,
                &OrderId::generate(),
                step(OrderStatus::Queued, OrderStatus::Preparing)
            )
            .await
        ),
        ErrorCode::OrderNotFound
    );
    // unpaid orders never reach the kitchen (prepaid invariant, 06 SEC-35)
    let unpaid = air_order(&app, PaymentMethod::Cash).await;
    let unpaid_id = row(&app, &unpaid.public_token).await.id;
    assert_eq!(
        code(
            kitchen::transition_order(
                s,
                &a,
                &unpaid_id,
                step(OrderStatus::Queued, OrderStatus::Preparing)
            )
            .await
        ),
        ErrorCode::OrderStatusConflict
    );
}

#[tokio::test]
async fn undo_within_five_seconds_and_return_within_thirty_minutes() {
    let app = TestApp::new().await;
    let s = &app.state;
    let (token, id) = paid_id(&app).await;
    let k = who(&app, Role::Kitchen).await;
    let r = kitchen::transition_order(s, &k, &id, step(OrderStatus::Queued, OrderStatus::Ready))
        .await
        .unwrap();
    let tid = r.ticket.last_transition.unwrap().transition_id;
    app.advance(4_000);
    let undone = kitchen::undo_transition(s, &k, &id, UndoRequest { transition_id: tid })
        .await
        .unwrap();
    assert!(undone.applied);
    assert_eq!(undone.ticket.status, OrderStatus::Queued);
    assert_eq!(
        undone.ticket.ready_at, None,
        "the step's timestamp is cleared"
    );
    app.advance(10_000);
    assert_eq!(
        crate::jobs::announce_held(s).await.unwrap(),
        0,
        "an undone step is never announced"
    );
    assert_eq!(
        ordering::order_snapshot(s, &token)
            .await
            .unwrap()
            .last_called_at,
        None
    );
    assert!(
        !kitchen::undo_transition(s, &k, &id, UndoRequest { transition_id: tid })
            .await
            .unwrap()
            .applied,
        "already undone"
    );

    let r = kitchen::transition_order(
        s,
        &k,
        &id,
        step(OrderStatus::Queued, OrderStatus::Preparing),
    )
    .await
    .unwrap();
    let tid = r.ticket.last_transition.unwrap().transition_id;
    app.advance(UNDO_WINDOW_MS + 1);
    assert_eq!(
        code(kitchen::undo_transition(s, &k, &id, UndoRequest { transition_id: tid }).await),
        ErrorCode::UndoWindowPassed
    );
    assert_eq!(
        code(
            kitchen::undo_transition(
                s,
                &k,
                &id,
                UndoRequest {
                    transition_id: 999_999
                }
            )
            .await
        ),
        ErrorCode::NotFound
    );
    let paid_event: i64 = sqlx::query_scalar(
        "SELECT id FROM order_status_events WHERE order_id = ?1 AND kind = 'paid'",
    )
    .bind(&id)
    .fetch_one(s.db.read())
    .await
    .unwrap();
    assert_eq!(
        code(
            kitchen::undo_transition(
                s,
                &k,
                &id,
                UndoRequest {
                    transition_id: paid_event
                }
            )
            .await
        ),
        ErrorCode::UndoWindowPassed,
        "NEW-C2-04: nothing to undo is the 5.4 code, not 422"
    );

    // "Kembalikan": ready -> preparing at once (public at once), completed -> ready within 30 min
    kitchen::transition_order(s, &k, &id, step(OrderStatus::Preparing, OrderStatus::Ready))
        .await
        .unwrap();
    app.advance(6_000);
    crate::jobs::announce_held(s).await.unwrap();
    let back =
        kitchen::transition_order(s, &k, &id, step(OrderStatus::Ready, OrderStatus::Preparing))
            .await
            .unwrap();
    assert_eq!(
        back.ticket.last_transition.unwrap().kind,
        TransitionKind::Return
    );
    assert_eq!(
        ordering::order_snapshot(s, &token).await.unwrap().status,
        OrderStatus::Preparing
    );
    kitchen::transition_order(s, &k, &id, step(OrderStatus::Preparing, OrderStatus::Ready))
        .await
        .unwrap();
    kitchen::transition_order(s, &k, &id, step(OrderStatus::Ready, OrderStatus::Completed))
        .await
        .unwrap();
    app.advance(RETURN_WINDOW_MS + 1);
    assert_eq!(
        code(
            kitchen::transition_order(s, &k, &id, step(OrderStatus::Completed, OrderStatus::Ready))
                .await
        ),
        ErrorCode::ReturnWindowPassed
    );
}

/// The `order.transition` audit rows of kind `announce` of an order: (staff id, `after`).
async fn recall_audits(app: &TestApp, id: &OrderId) -> Vec<(Option<String>, serde_json::Value)> {
    let rows: Vec<(Option<String>, String)> = sqlx::query_as(
        "SELECT actor_staff_id, after_json FROM audit_log
          WHERE action = 'order.transition' AND target_id = ?1
            AND json_extract(after_json, '$.kind') = 'announce' ORDER BY id",
    )
    .bind(id)
    .fetch_all(app.state.db.read())
    .await
    .unwrap();
    rows.into_iter()
        .map(|(staff, after)| (staff, serde_json::from_str(&after).unwrap()))
        .collect()
}

#[tokio::test]
async fn recall_rules() {
    let app = TestApp::new().await;
    let s = &app.state;
    let (_, id) = paid_id(&app).await;
    let k = who(&app, Role::Kitchen).await;
    assert_eq!(
        code(kitchen::announce(s, &k, &id).await),
        ErrorCode::TransitionNotAllowed,
        "not ready yet"
    );
    kitchen::transition_order(s, &k, &id, step(OrderStatus::Queued, OrderStatus::Ready))
        .await
        .unwrap();
    assert!(
        !kitchen::announce(s, &k, &id).await.unwrap().applied,
        "the first call is still held"
    );
    assert!(
        recall_audits(&app, &id).await.is_empty(),
        "a held call audits nothing"
    );
    app.advance(5_000);
    crate::jobs::announce_held(s).await.unwrap();
    let r = kitchen::announce(s, &k, &id).await.unwrap();
    assert!(r.applied);
    assert_eq!(
        r.ticket.last_transition.unwrap().kind,
        TransitionKind::Announce
    );
    // F-CR-01 (3.4.1, 06 SEC-35): the applied recall appends `order.transition`
    let audits = recall_audits(&app, &id).await;
    assert_eq!(audits.len(), 1, "{audits:?}");
    assert_eq!(audits[0].0.as_deref(), Some(k.staff_id.as_str()));
    assert_eq!(
        audits[0].1,
        serde_json::json!({ "kind": "announce", "from": "ready", "to": "ready" })
    );
    let err = kitchen::announce(s, &k, &id).await.unwrap_err();
    assert_eq!(
        err.error_code(),
        ErrorCode::AnnounceTooSoon,
        "Announce bucket: 1 per 15 s per order (4.5)"
    );
    assert!(err.retry_after_s().is_some_and(|r| (1..=15).contains(&r)));
    assert_eq!(
        recall_audits(&app, &id).await.len(),
        1,
        "a refused recall audits nothing"
    );
    app.advance(15_000);
    assert!(kitchen::announce(s, &k, &id).await.unwrap().applied);
    assert_eq!(recall_audits(&app, &id).await.len(), 2);
}

#[tokio::test]
async fn void_needs_owner_step_up_and_is_audited() {
    let app = TestApp::new().await;
    let s = &app.state;
    let (token, id) = paid_id(&app).await;
    let manager = who(&app, Role::Manager).await;
    let owner_id = app.staff_id(Role::Owner).await;
    let req = |pin: &str, approver: &StaffId, reason: &str| VoidRequest {
        reason: Some(reason.into()),
        approver_staff_id: Some(approver.clone()),
        step_up_pin: Some(pin.into()),
        refund: Some(RefundMethod::CashReturned),
    };
    // 7.6: the PIN is checked first; without one the dialog asks for it (C-22)
    let err = refunds::void_order(
        s,
        &manager,
        &id,
        VoidRequest {
            step_up_pin: None,
            ..req(crate::testing::OWNER_PIN, &owner_id, "salah input")
        },
        staff_ctx(),
        &idem(),
    )
    .await
    .unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::StepUpRequired);
    assert_eq!(err.details().unwrap()["form"], "void");
    assert!(err.message().contains("PIN"), "{}", err.message());
    assert_eq!(
        code(
            refunds::void_order(
                s,
                &manager,
                &id,
                req(crate::testing::OWNER_PIN, &owner_id, "x"),
                staff_ctx(),
                &idem()
            )
            .await
        ),
        ErrorCode::ValidationFailed
    );
    let cashier_id = app.staff_id(Role::Cashier).await;
    assert_eq!(
        code(
            refunds::void_order(
                s,
                &manager,
                &id,
                req(crate::testing::CASHIER_PIN, &cashier_id, "salah input"),
                staff_ctx(),
                &idem()
            )
            .await
        ),
        ErrorCode::ApproverInvalid,
        "only an owner approves"
    );
    let err = refunds::void_order(
        s,
        &manager,
        &id,
        req("482915", &owner_id, "salah input"),
        staff_ctx(),
        &idem(),
    )
    .await
    .unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::ApproverInvalid);
    assert_eq!(err.details().unwrap()["attempts_left"], 2);
    assert!(
        audit_actions(&app)
            .await
            .contains(&"order.void_denied".to_owned())
    );
    let view = fresh(
        refunds::void_order(
            s,
            &manager,
            &id,
            req(crate::testing::OWNER_PIN, &owner_id, "salah input"),
            staff_ctx(),
            &idem(),
        )
        .await
        .unwrap(),
    );
    assert_eq!(view.order.status, OrderStatus::Voided);
    assert_eq!(view.order.payment_status, PaymentStatus::Refunded);
    assert_eq!(
        view.refund.as_ref().map(|r| r.status),
        Some(crate::api::RefundStatus::Refunded)
    );
    let snap = ordering::order_snapshot(s, &token).await.unwrap();
    assert_eq!(snap.void_reason.as_deref(), Some("salah input"));
    assert_eq!(snap.qris.unwrap().status, AttemptStatus::Refunded);
    let audit: String =
        sqlx::query_scalar("SELECT after_json FROM audit_log WHERE action = 'order.voided'")
            .fetch_one(s.db.read())
            .await
            .unwrap();
    assert!(audit.contains("cash_returned") && audit.contains(owner_id.as_str()));
    // voiding twice, voiding an unpaid order
    assert_eq!(
        code(
            refunds::void_order(
                s,
                &manager,
                &id,
                req(crate::testing::OWNER_PIN, &owner_id, "lagi"),
                staff_ctx(),
                &idem()
            )
            .await
        ),
        ErrorCode::OrderStatusConflict
    );
    let unpaid = air_order(&app, PaymentMethod::Cash).await;
    let unpaid_id = row(&app, &unpaid.public_token).await.id;
    assert_eq!(
        code(
            refunds::void_order(
                s,
                &manager,
                &unpaid_id,
                req(crate::testing::OWNER_PIN, &owner_id, "batal"),
                staff_ctx(),
                &idem()
            )
            .await
        ),
        ErrorCode::OrderStatusConflict
    );
    // three wrong approvals lock that owner on this session (06 SEC-42)
    let (_, other) = paid_id(&app).await;
    for expected in [
        ErrorCode::ApproverInvalid,
        ErrorCode::ApproverInvalid,
        ErrorCode::StaffLocked,
    ] {
        assert_eq!(
            code(
                refunds::void_order(
                    s,
                    &manager,
                    &other,
                    req("482915", &owner_id, "uji"),
                    staff_ctx(),
                    &idem()
                )
                .await
            ),
            expected
        );
    }
    assert_eq!(
        code(
            refunds::void_order(
                s,
                &manager,
                &other,
                req(crate::testing::OWNER_PIN, &owner_id, "uji"),
                staff_ctx(),
                &idem()
            )
            .await
        ),
        ErrorCode::StaffLocked
    );
}

#[tokio::test]
async fn availability_toggles_are_idempotent_by_value() {
    let app = TestApp::new().await;
    let s = &app.state;
    let k = who(&app, Role::Kitchen).await;
    let air = app.item_id("Air Mineral").await;
    let seq = s.hub.current_seq();
    let v = kitchen::set_item_availability(s, &k, &air, false)
        .await
        .unwrap();
    assert!(!v.available);
    assert_eq!(s.hub.current_seq(), seq + 1, "one event");
    kitchen::set_item_availability(s, &k, &air, false)
        .await
        .unwrap();
    assert_eq!(s.hub.current_seq(), seq + 1, "same value: no event");
    assert_eq!(
        code(
            kitchen::set_item_availability(s, &k, &crate::domain::MenuItemId::generate(), true)
                .await
        ),
        ErrorCode::NotFound
    );
    let hangat = app.option_id("Penyajian", "Hangat").await;
    let o = kitchen::set_option_availability(s, &k, &hangat, false)
        .await
        .unwrap();
    assert!(!o.available);
    assert!(
        kitchen::set_option_availability(s, &k, &hangat, true)
            .await
            .unwrap()
            .available
    );
    assert_eq!(
        code(kitchen::set_option_availability(s, &k, &OptionId::generate(), true).await),
        ErrorCode::NotFound
    );
    let audited = audit_actions(&app)
        .await
        .iter()
        .filter(|a| *a == "menu.availability_changed")
        .count();
    assert_eq!(audited, 3);
}

/// Public events (`PublicOrderChanged`) published since the last call.
fn public_changes(
    rx: &mut tokio::sync::broadcast::Receiver<std::sync::Arc<crate::realtime::Envelope>>,
) -> Vec<crate::domain::PublicChange> {
    let mut out = Vec::new();
    while let Ok(env) = rx.try_recv() {
        if let crate::realtime::DomainEvent::PublicOrderChanged { change, .. } = env.event {
            out.push(change);
        }
    }
    out
}

/// The TV snapshot's ready codes.
async fn tv_ready(app: &TestApp) -> Vec<String> {
    crate::services::tv::tv_snapshot(&app.state, "demo")
        .await
        .unwrap()
        .ready
        .into_iter()
        .map(|e| e.code)
        .collect()
}

#[tokio::test]
async fn an_undo_that_wins_is_never_announced() {
    // interleaving 1 (3.4.6 rules 3 and 5): announce_held read the due step, then an undo
    // committed before the job's own write transaction
    let app = TestApp::new().await;
    let s = &app.state;
    let (token, id) = paid_id(&app).await;
    let k = who(&app, Role::Kitchen).await;
    let r = kitchen::transition_order(s, &k, &id, step(OrderStatus::Queued, OrderStatus::Ready))
        .await
        .unwrap();
    let t = r.ticket.last_transition.unwrap();
    app.advance(UNDO_WINDOW_MS); // at + 5000: due for the job and still inside the undo window
    let due = repo::order_events::held_due(s.db.read(), s.now_ms(), 100)
        .await
        .unwrap();
    assert_eq!(
        due.iter().map(|e| e.id).collect::<Vec<_>>(),
        vec![t.transition_id]
    );
    let version = row(&app, &token).await.version;
    let mut rx = s.hub.subscribe();
    let undone = kitchen::undo_transition(
        s,
        &k,
        &id,
        UndoRequest {
            transition_id: t.transition_id,
        },
    )
    .await
    .unwrap();
    assert!(undone.applied);
    assert!(
        !crate::jobs::announce_one(s, &due[0]).await.unwrap(),
        "the job's stale read marks nothing"
    );
    assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 0);
    assert!(
        public_changes(&mut rx).is_empty(),
        "no Ready or Removed reaches the TV or the phone"
    );
    let ev = repo::order_events::get(s.db.read(), t.transition_id)
        .await
        .unwrap()
        .unwrap();
    assert!(ev.undone_at.is_some() && ev.announced_at.is_none());
    let snap = ordering::order_snapshot(s, &token).await.unwrap();
    assert_eq!(snap.status, OrderStatus::Queued);
    assert_eq!(snap.last_called_at, None);
    assert!(
        row(&app, &token).await.version > version,
        "the undo itself changed the order"
    );
    assert!(tv_ready(&app).await.is_empty());
}

#[tokio::test]
async fn an_undo_after_the_announcement_is_refused() {
    // interleaving 2: the undo read its time at or before at + 5000 but reached the writer
    // after announce_held committed the announcement
    let app = TestApp::new().await;
    let s = &app.state;
    let (token, id) = paid_id(&app).await;
    let k = who(&app, Role::Kitchen).await;
    let r = kitchen::transition_order(s, &k, &id, step(OrderStatus::Queued, OrderStatus::Ready))
        .await
        .unwrap();
    let t = r.ticket.last_transition.unwrap();
    let version = row(&app, &token).await.version;
    app.advance(UNDO_WINDOW_MS);
    let mut rx = s.hub.subscribe();
    assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 1);
    assert_eq!(
        public_changes(&mut rx),
        vec![crate::domain::PublicChange::Ready {
            call: crate::domain::CallKind::First
        }]
    );
    assert_eq!(
        row(&app, &token).await.version,
        version + 1,
        "BS-03: the announcement bumps the version once"
    );
    let undo = || {
        kitchen::undo_transition(
            s,
            &k,
            &id,
            UndoRequest {
                transition_id: t.transition_id,
            },
        )
    };
    assert_eq!(code(undo().await), ErrorCode::UndoWindowPassed, "at + 5000");
    // even with a clock still inside the window, an announced step is never undone
    s.clock.set(t.at + 4_000);
    assert_eq!(code(undo().await), ErrorCode::UndoWindowPassed);
    let real = row(&app, &token).await;
    assert_eq!(real.status, OrderStatus::Ready);
    assert!(real.ready_at.is_some());
    assert_eq!(
        ordering::order_snapshot(s, &token).await.unwrap().status,
        OrderStatus::Ready
    );
    assert_eq!(tv_ready(&app).await, vec!["A-001".to_owned()]);
    assert!(public_changes(&mut rx).is_empty());
}

#[tokio::test]
async fn racing_undo_and_announcement_apply_exactly_one() {
    // both eligible at the same millisecond (at + 5000) and run concurrently: the single
    // writer lets exactly one of them change the step
    let app = TestApp::new().await;
    let s = &app.state;
    let k = who(&app, Role::Kitchen).await;
    for _ in 0..8 {
        let (token, id) = paid_id(&app).await;
        let r =
            kitchen::transition_order(s, &k, &id, step(OrderStatus::Queued, OrderStatus::Ready))
                .await
                .unwrap();
        let t = r.ticket.last_transition.unwrap();
        s.clock.set(t.at + UNDO_WINDOW_MS);
        let mut rx = s.hub.subscribe();
        let (announced, undo) = tokio::join!(
            crate::jobs::announce_held(s),
            kitchen::undo_transition(
                s,
                &k,
                &id,
                UndoRequest {
                    transition_id: t.transition_id
                }
            )
        );
        let announced = announced.unwrap();
        let ev = repo::order_events::get(s.db.read(), t.transition_id)
            .await
            .unwrap()
            .unwrap();
        let public = public_changes(&mut rx);
        match undo {
            Ok(res) => {
                assert!(res.applied);
                assert_eq!(announced, 0);
                assert!(ev.undone_at.is_some() && ev.announced_at.is_none());
                assert!(public.is_empty(), "{public:?}");
                assert_eq!(row(&app, &token).await.status, OrderStatus::Queued);
            }
            Err(e) => {
                assert_eq!(e.error_code(), ErrorCode::UndoWindowPassed);
                assert_eq!(announced, 1);
                assert!(ev.announced_at.is_some() && ev.undone_at.is_none());
                assert_eq!(public.len(), 1);
                assert_eq!(row(&app, &token).await.status, OrderStatus::Ready);
            }
        }
        s.clock.set(t.at + UNDO_WINDOW_MS + 10_000);
        assert_eq!(
            crate::jobs::announce_held(s).await.unwrap(),
            0,
            "nothing is left to announce"
        );
    }
}

/// The next `name` event whose `seq` (or envelope id order) comes after `after_seq`.
async fn next_after(
    sse: &mut super::realtime::Sse,
    name: &str,
    after_seq: u64,
) -> serde_json::Value {
    loop {
        let (n, v) = sse.event().await;
        if n == name
            && v.get("seq")
                .and_then(serde_json::Value::as_u64)
                .is_none_or(|q| q > after_seq)
        {
            return v;
        }
    }
}

#[tokio::test]
async fn voids_from_preparing_ready_and_completed_reach_every_audience() {
    // 3.4.1 void row (queued, preparing, ready, completed -> voided) and 12.2 "every
    // transition": staff `order.voided`, the customer's `order` with status voided, the TV's
    // `tv.order_removed`, and the refund recorded (7.6)
    let app = TestApp::new().await;
    let s = &app.state;
    let ip = std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 8));
    let k = who(&app, Role::Kitchen).await;
    let manager = who(&app, Role::Manager).await;
    let owner_id = app.staff_id(Role::Owner).await;
    let mut staff_sse = super::realtime::Sse::new(
        crate::services::staff_events::staff_events(s, &manager, ip)
            .await
            .unwrap(),
    );
    let mut tv_sse =
        super::realtime::Sse::new(crate::services::tv::tv_events(s, "demo", ip).await.unwrap());
    assert_eq!(staff_sse.event().await.0, "hello");
    assert_eq!(tv_sse.event().await.0, "hello");
    let cases = [
        (
            vec![(OrderStatus::Queued, OrderStatus::Preparing)],
            RefundMethod::CashReturned,
        ),
        (
            vec![(OrderStatus::Queued, OrderStatus::Ready)],
            RefundMethod::GatewayDashboard,
        ),
        (
            vec![
                (OrderStatus::Queued, OrderStatus::Ready),
                (OrderStatus::Ready, OrderStatus::Completed),
            ],
            RefundMethod::CashReturned,
        ),
    ];
    for (steps, refund) in cases {
        let (token, id) = paid_id(&app).await;
        let mut last = OrderStatus::Queued;
        for (expected, to) in steps {
            kitchen::transition_order(s, &k, &id, step(expected, to))
                .await
                .unwrap();
            app.advance(UNDO_WINDOW_MS);
            crate::jobs::announce_held(s).await.unwrap();
            last = to;
        }
        assert_eq!(
            ordering::order_snapshot(s, &token).await.unwrap().status,
            last,
            "announced before the void"
        );
        let mut order_sse =
            super::realtime::Sse::new(ordering::order_events(s, &token, ip).await.unwrap());
        assert_eq!(order_sse.event().await.0, "hello");
        let before = s.hub.current_seq();
        let voided = fresh(
            refunds::void_order(
                s,
                &manager,
                &id,
                VoidRequest {
                    reason: Some("Salah input pesanan".into()),
                    approver_staff_id: Some(owner_id.clone()),
                    step_up_pin: Some(crate::testing::OWNER_PIN.into()),
                    refund: Some(refund),
                },
                staff_ctx(),
                &idem(),
            )
            .await
            .unwrap(),
        );
        assert_eq!(voided.order.status, OrderStatus::Voided, "from {last:?}");
        let code_of = row(&app, &token).await.queue_code.unwrap();
        // staff: the board banner "BATAL / VOID: STOP MASAK"
        let (_, staff) = staff_sse.until("order.voided").await;
        assert_eq!(staff["order_id"], id.as_str());
        assert_eq!(staff["queue_code"], code_of.as_str());
        assert_eq!(staff["reason"], "Salah input pesanan");
        assert_eq!(staff["ticket"]["status"], "voided");
        // customer: the order page shows "Dibatalkan Outlet" with the refund
        let (_, snap) = order_sse.until("order").await;
        assert_eq!(snap["status"], "voided");
        assert_eq!(snap["void_reason"], "Salah input pesanan");
        // TV: the code leaves the screen
        let removed = next_after(&mut tv_sse, "tv.order_removed", before).await;
        assert_eq!(removed["code"], code_of.as_str());
        // the refund: returned in cash now, or listed for the Midtrans dashboard
        let paid = repo::payments::latest_for_order(s.db.read(), &id)
            .await
            .unwrap()
            .unwrap();
        let r = voided.refund.unwrap();
        assert_eq!(r.reason, RefundReason::Voided);
        match refund {
            RefundMethod::CashReturned => {
                assert_eq!(paid.status, AttemptStatus::Refunded);
                assert_eq!(paid.refund_method, Some(RefundMethod::CashReturned));
                assert_eq!(r.status, crate::api::RefundStatus::Refunded);
                assert_eq!(r.refund_method, Some(RefundMethod::CashReturned));
                assert_eq!(
                    row(&app, &token).await.payment_status,
                    PaymentStatus::Refunded
                );
            }
            RefundMethod::GatewayDashboard => {
                // stays paid until the owner marks the dashboard refund done (7.6)
                assert_eq!(paid.status, AttemptStatus::Paid);
                assert_eq!(r.status, crate::api::RefundStatus::Pending);
                assert!(
                    refunds::refunds_needed(s, &manager)
                        .await
                        .unwrap()
                        .iter()
                        .any(|n| n.order_id == id && n.status == crate::api::RefundStatus::Pending),
                    "Perlu Pengembalian Uang"
                );
            }
        }
        let event: (String, String) = sqlx::query_as(
            "SELECT from_status, kind FROM order_status_events WHERE order_id = ?1 ORDER BY id DESC LIMIT 1",
        )
        .bind(&id)
        .fetch_one(s.db.read())
        .await
        .unwrap();
        assert_eq!(event, (last.as_str().to_owned(), "voided".to_owned()));
    }
    let voids = audit_actions(&app)
        .await
        .iter()
        .filter(|a| *a == "order.voided")
        .count();
    assert_eq!(voids, 3);
}

/// The public projection as the TV and the phone read it: TV ready codes, TV preparing codes,
/// the TV call, and the customer's status.
async fn public_view(
    app: &TestApp,
    token: &str,
) -> (
    Vec<String>,
    Vec<String>,
    Option<(String, crate::domain::CallKind)>,
    OrderStatus,
) {
    let tv = crate::services::tv::tv_snapshot(&app.state, "demo")
        .await
        .unwrap();
    let codes = |list: Vec<crate::api::TvEntry>| list.into_iter().map(|e| e.code).collect();
    let call = tv.call.map(|c| (c.code, c.kind));
    let status = ordering::order_snapshot(&app.state, token)
        .await
        .unwrap()
        .status;
    (codes(tv.ready), codes(tv.preparing), call, status)
}

#[tokio::test]
async fn a_return_inside_the_hold_supersedes_the_held_step() {
    // Orchestrator ruling NEW-C2-01 on 3.4.6 rule 3, both return directions: the held step is
    // marked handled and never published, so nothing contradicts the TV snapshot or the
    // customer's order view
    use crate::domain::{CallKind, PublicChange};
    let app = TestApp::new().await;
    let s = &app.state;
    let k = who(&app, Role::Kitchen).await;

    // (a) "Tandai Siap", then "Kembalikan" ready -> preparing 2 s later
    let (token, id) = paid_id(&app).await;
    let a = row(&app, &token).await.queue_code.unwrap();
    let r = kitchen::transition_order(s, &k, &id, step(OrderStatus::Queued, OrderStatus::Ready))
        .await
        .unwrap();
    let held = r.ticket.last_transition.unwrap().transition_id;
    app.advance(2_000);
    let mut rx = s.hub.subscribe();
    kitchen::transition_order(s, &k, &id, step(OrderStatus::Ready, OrderStatus::Preparing))
        .await
        .unwrap();
    assert_eq!(
        public_changes(&mut rx),
        vec![PublicChange::Unready],
        "the return is public at once"
    );
    let version = row(&app, &token).await.version;
    app.advance(UNDO_WINDOW_MS);
    assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 0);
    assert!(
        public_changes(&mut rx).is_empty(),
        "no tv.order_ready and no first call for an order back in preparation"
    );
    let ev = repo::order_events::get(s.db.read(), held)
        .await
        .unwrap()
        .unwrap();
    assert!(
        ev.announced_at == Some(ev.at) && ev.undone_at.is_none(),
        "handled as superseded (never told), not undone"
    );
    assert_eq!(
        row(&app, &token).await.version,
        version,
        "nothing public changed"
    );
    assert_eq!(
        public_view(&app, &token).await,
        (vec![], vec![a.clone()], None, OrderStatus::Preparing)
    );

    // (b) "Tandai Diambil", then "Kembalikan" completed -> ready inside the hold
    let (token, id) = paid_id(&app).await;
    let b = row(&app, &token).await.queue_code.unwrap();
    kitchen::transition_order(s, &k, &id, step(OrderStatus::Queued, OrderStatus::Ready))
        .await
        .unwrap();
    app.advance(UNDO_WINDOW_MS);
    assert_eq!(
        crate::jobs::announce_held(s).await.unwrap(),
        1,
        "first call"
    );
    let r = kitchen::transition_order(s, &k, &id, step(OrderStatus::Ready, OrderStatus::Completed))
        .await
        .unwrap();
    let held = r.ticket.last_transition.unwrap().transition_id;
    app.advance(2_000);
    let mut rx = s.hub.subscribe();
    kitchen::transition_order(s, &k, &id, step(OrderStatus::Completed, OrderStatus::Ready))
        .await
        .unwrap();
    assert_eq!(
        public_changes(&mut rx),
        vec![PublicChange::Ready {
            call: CallKind::Recall
        }],
        "the return calls the order again at once"
    );
    app.advance(UNDO_WINDOW_MS);
    assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 0);
    assert!(
        public_changes(&mut rx).is_empty(),
        "no tv.order_removed for an order that is ready again"
    );
    let ev = repo::order_events::get(s.db.read(), held)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ev.announced_at, Some(ev.at), "handled as superseded");
    assert_eq!(
        public_view(&app, &token).await,
        (
            vec![b.clone()],
            vec![a],
            Some((b, CallKind::Recall)),
            OrderStatus::Ready
        )
    );
    assert_eq!(
        crate::jobs::announce_held(s).await.unwrap(),
        0,
        "nothing left"
    );
}

#[tokio::test]
async fn a_void_inside_the_hold_supersedes_the_held_step() {
    // NEW-C2-01: a void inside the hold of a queued -> ready step; the TV hears the removal and
    // never a first call for a voided order
    use crate::domain::PublicChange;
    let app = TestApp::new().await;
    let s = &app.state;
    let k = who(&app, Role::Kitchen).await;
    let manager = who(&app, Role::Manager).await;
    let owner_id = app.staff_id(Role::Owner).await;
    let (token, id) = paid_id(&app).await;
    let r = kitchen::transition_order(s, &k, &id, step(OrderStatus::Queued, OrderStatus::Ready))
        .await
        .unwrap();
    let held = r.ticket.last_transition.unwrap().transition_id;
    app.advance(2_000);
    let mut rx = s.hub.subscribe();
    fresh(
        refunds::void_order(
            s,
            &manager,
            &id,
            VoidRequest {
                reason: Some("Salah input pesanan".into()),
                approver_staff_id: Some(owner_id),
                step_up_pin: Some(crate::testing::OWNER_PIN.into()),
                refund: Some(RefundMethod::CashReturned),
            },
            staff_ctx(),
            &idem(),
        )
        .await
        .unwrap(),
    );
    assert_eq!(public_changes(&mut rx), vec![PublicChange::Voided]);
    app.advance(UNDO_WINDOW_MS);
    assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 0);
    assert!(
        public_changes(&mut rx).is_empty(),
        "no tv.order_ready with a first call for a voided order"
    );
    let ev = repo::order_events::get(s.db.read(), held)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ev.announced_at, Some(ev.at), "handled as superseded");
    assert_eq!(
        public_view(&app, &token).await,
        (vec![], vec![], None, OrderStatus::Voided)
    );
}

#[tokio::test]
async fn a_second_step_inside_the_hold_is_the_only_one_announced() {
    // NEW-C2-01 "another step" as refined by OA-10 (a): "Tandai Siap" then "Tandai Diambil"
    // inside one hold. The first step waits, unmarked, while the second is held, and is marked
    // handled (never announced) when the second is announced, so the TV never calls the order:
    // the snapshot takes a call only from an announced event (3.4.6 rule 4), and the removal
    // comes once
    use crate::domain::PublicChange;
    let app = TestApp::new().await;
    let s = &app.state;
    let k = who(&app, Role::Kitchen).await;
    let (token, id) = paid_id(&app).await;
    kitchen::transition_order(s, &k, &id, step(OrderStatus::Queued, OrderStatus::Ready))
        .await
        .unwrap();
    app.advance(2_000);
    kitchen::transition_order(s, &k, &id, step(OrderStatus::Ready, OrderStatus::Completed))
        .await
        .unwrap();
    let mut rx = s.hub.subscribe();
    let (_, _, call, _) = public_view(&app, &token).await;
    assert_eq!(call, None, "no call from a step that was never announced");
    app.advance(3_000); // the first step is due, the second one is still held
    assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 0);
    assert!(
        public_changes(&mut rx).is_empty(),
        "the waiting step stays silent"
    );
    // OA-10 (a): it waits unmarked while the second step is held; a reloaded TV and the
    // customer still see the order before the first step, as the live TV does (RT-01)
    let first: i64 = sqlx::query_scalar(
        "SELECT id FROM order_status_events WHERE order_id = ?1 AND to_status = 'ready'",
    )
    .bind(&id)
    .fetch_one(s.db.read())
    .await
    .unwrap();
    let event = |id: i64| async move {
        repo::order_events::get(s.db.read(), id)
            .await
            .unwrap()
            .unwrap()
    };
    let waiting = event(first).await;
    assert_eq!(
        (waiting.announced_at, waiting.undone_at),
        (None, None),
        "unmarked while the later step is held (OA-10 (a))"
    );
    let code = row(&app, &token).await.queue_code.unwrap();
    assert_eq!(
        public_view(&app, &token).await,
        (vec![], vec![code], None, OrderStatus::Queued),
        "the projection shows the first held step's `from`: no ready column, no call nobody \
         heard (RT-01)"
    );
    assert!(
        repo::order_events::latest_announced_for_order(s.db.read(), &id)
            .await
            .unwrap()
            .is_some_and(|e| e.kind == TransitionKind::Paid),
        "the superseded step never counts as told"
    );
    app.advance(2_000);
    assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 1);
    assert_eq!(public_changes(&mut rx), vec![PublicChange::Removed]);
    let handled = event(first).await;
    assert_eq!(
        handled.announced_at,
        Some(handled.at),
        "marked superseded when the later step was announced"
    );
    assert_eq!(
        public_view(&app, &token).await,
        (vec![], vec![], None, OrderStatus::Completed)
    );
    assert_eq!(
        crate::jobs::announce_held(s).await.unwrap(),
        0,
        "nothing left"
    );
}

#[tokio::test]
async fn a_recall_waits_for_the_first_call_of_a_due_step() {
    // "Panggil Ulang" after the hold but before announce_held ran would supersede the first
    // call (NEW-C2-01): it answers applied: false and the job then announces the first call
    use crate::domain::{CallKind, PublicChange};
    let app = TestApp::new().await;
    let s = &app.state;
    let k = who(&app, Role::Kitchen).await;
    let (_, id) = paid_id(&app).await;
    kitchen::transition_order(s, &k, &id, step(OrderStatus::Queued, OrderStatus::Ready))
        .await
        .unwrap();
    app.advance(UNDO_WINDOW_MS + 500);
    let mut rx = s.hub.subscribe();
    assert!(
        !kitchen::announce(s, &k, &id).await.unwrap().applied,
        "the due first call goes first"
    );
    assert!(public_changes(&mut rx).is_empty());
    assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 1);
    assert_eq!(
        public_changes(&mut rx),
        vec![PublicChange::Ready {
            call: CallKind::First
        }]
    );
    assert!(
        kitchen::announce(s, &k, &id).await.unwrap().applied,
        "the waiting recall took no Announce token"
    );
    assert_eq!(public_changes(&mut rx), vec![PublicChange::Recalled]);
}

#[tokio::test]
async fn undo_of_a_non_forward_event_or_an_undone_step() {
    // Orchestrator ruling NEW-C2-04: an undo naming a non-forward event (paid, return, undo)
    // answers 409 UNDO_WINDOW_PASSED; a second undo of an undone step answers 200 with
    // applied: false, an idempotent repeat that changes and publishes nothing (D21)
    let app = TestApp::new().await;
    let s = &app.state;
    let k = who(&app, Role::Kitchen).await;
    let (token, id) = paid_id(&app).await;
    let undo =
        |transition_id: i64| kitchen::undo_transition(s, &k, &id, UndoRequest { transition_id });
    let r = kitchen::transition_order(
        s,
        &k,
        &id,
        step(OrderStatus::Queued, OrderStatus::Preparing),
    )
    .await
    .unwrap();
    let forward = r.ticket.last_transition.unwrap().transition_id;
    assert!(undo(forward).await.unwrap().applied);
    let undo_event: i64 = sqlx::query_scalar(
        "SELECT id FROM order_status_events WHERE order_id = ?1 AND kind = 'undo'",
    )
    .bind(&id)
    .fetch_one(s.db.read())
    .await
    .unwrap();
    let version = row(&app, &token).await.version;
    let mut rx = s.hub.subscribe();
    let again = undo(forward).await.unwrap();
    assert!(!again.applied, "the double tap is a no-op success");
    assert_eq!(again.ticket.status, OrderStatus::Queued);
    assert_eq!(row(&app, &token).await.version, version, "nothing changed");
    assert!(rx.try_recv().is_err(), "nothing published");
    assert_eq!(code(undo(undo_event).await), ErrorCode::UndoWindowPassed);
    kitchen::transition_order(
        s,
        &k,
        &id,
        step(OrderStatus::Queued, OrderStatus::Preparing),
    )
    .await
    .unwrap();
    app.advance(UNDO_WINDOW_MS);
    crate::jobs::announce_held(s).await.unwrap();
    let back = kitchen::transition_order(
        s,
        &k,
        &id,
        step(OrderStatus::Preparing, OrderStatus::Queued),
    )
    .await
    .unwrap();
    let returned = back.ticket.last_transition.unwrap();
    assert_eq!(returned.kind, TransitionKind::Return);
    assert_eq!(
        code(undo(returned.transition_id).await),
        ErrorCode::UndoWindowPassed,
        "a return is not undone (it was public at once)"
    );
    assert_eq!(row(&app, &token).await.status, OrderStatus::Queued);
}

/// A paid QRIS counter takeaway order (queue prefix `Q`): its token and id.
async fn paid_takeaway_id(app: &TestApp) -> (String, OrderId) {
    let created = air_order(app, PaymentMethod::Qris).await;
    settle(app, &created.public_token).await;
    let id = row(app, &created.public_token).await.id;
    (created.public_token, id)
}

/// The `call.code` of every `tv.order_ready` and `tv.order_recalled` the TV stream sends until
/// it has sent `n` of them.
async fn stream_calls(sse: &mut super::realtime::Sse, n: usize) -> Vec<String> {
    let mut calls = Vec::new();
    while calls.len() < n {
        let (name, v) = sse.event().await;
        if name == "tv.order_ready" || name == "tv.order_recalled" {
            calls.push(v["call"]["code"].as_str().unwrap().to_owned());
        }
    }
    calls
}

#[tokio::test]
async fn two_calls_released_in_one_run_leave_the_snapshot_on_the_last_one() {
    // R2-DSP-04 (04 3.7, 6.5, AC-TV-04; 5.2 `TvSnapshot.call` is the latest announced call):
    // two held first calls released by one announce_held run share one call time; a TV that
    // loads afterwards names the number the stream published last, for both step orders
    for dine_in_first in [true, false] {
        let app = TestApp::new().await;
        let s = &app.state;
        let k = who(&app, Role::Kitchen).await;
        let (a_token, a) = paid_id(&app).await;
        let (q_token, q) = paid_takeaway_id(&app).await;
        let ip = std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 9));
        let mut tv_sse =
            super::realtime::Sse::new(crate::services::tv::tv_events(s, "demo", ip).await.unwrap());
        assert_eq!(tv_sse.event().await.0, "hello");
        let steps = if dine_in_first { [&a, &q] } else { [&q, &a] };
        for id in steps {
            kitchen::transition_order(s, &k, id, step(OrderStatus::Queued, OrderStatus::Ready))
                .await
                .unwrap();
        }
        app.advance(UNDO_WINDOW_MS);
        assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 2);
        let calls = stream_calls(&mut tv_sse, 2).await;
        let expected = if dine_in_first {
            ["A-001", "Q-002"]
        } else {
            ["Q-002", "A-001"]
        };
        assert_eq!(calls, expected, "held events go out in id order");
        let snap = crate::services::tv::tv_snapshot(s, "demo").await.unwrap();
        let call = snap.call.expect("a call");
        assert_eq!(
            call.code, calls[1],
            "the snapshot names the call the stream sent last"
        );
        assert_eq!(call.kind, crate::domain::CallKind::First);
        assert_eq!(
            row(&app, &a_token).await.last_called_at,
            row(&app, &q_token).await.last_called_at,
            "one call time: only the announcement order tells them apart"
        );
    }
}

#[tokio::test]
async fn a_first_call_released_after_a_recall_is_the_snapshot_call() {
    // R2-DSP-04: a recall made during another order's 5 s hold goes out first; the held first
    // call released later is the newer call on the stream although its call time (the step
    // time) is older, so the snapshot names it too
    let app = TestApp::new().await;
    let s = &app.state;
    let k = who(&app, Role::Kitchen).await;
    let (a_token, a) = paid_id(&app).await;
    let (q_token, q) = paid_takeaway_id(&app).await;
    kitchen::transition_order(s, &k, &a, step(OrderStatus::Queued, OrderStatus::Ready))
        .await
        .unwrap();
    app.advance(UNDO_WINDOW_MS);
    assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 1);
    let ip = std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 10));
    let mut tv_sse =
        super::realtime::Sse::new(crate::services::tv::tv_events(s, "demo", ip).await.unwrap());
    assert_eq!(tv_sse.event().await.0, "hello");
    kitchen::transition_order(s, &k, &q, step(OrderStatus::Queued, OrderStatus::Ready))
        .await
        .unwrap();
    app.advance(2_000);
    assert!(kitchen::announce(s, &k, &a).await.unwrap().applied);
    app.advance(UNDO_WINDOW_MS);
    assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 1);
    assert_eq!(stream_calls(&mut tv_sse, 2).await, ["A-001", "Q-002"]);
    assert!(
        row(&app, &q_token).await.last_called_at < row(&app, &a_token).await.last_called_at,
        "the recall carries the later call time"
    );
    let call = crate::services::tv::tv_snapshot(s, "demo")
        .await
        .unwrap()
        .call
        .expect("a call");
    assert_eq!(
        (call.code.as_str(), call.kind),
        ("Q-002", crate::domain::CallKind::First),
        "the call the stream sent last"
    );
}

/// The held "Tandai Siap" event of an order (the forward step into `ready`).
async fn ready_step(app: &TestApp, id: &OrderId) -> repo::OrderStatusEventRow {
    let step: i64 = sqlx::query_scalar(
        "SELECT id FROM order_status_events
         WHERE order_id = ?1 AND kind = 'forward' AND to_status = 'ready'",
    )
    .bind(id)
    .fetch_one(app.state.db.read())
    .await
    .unwrap();
    repo::order_events::get(app.state.db.read(), step)
        .await
        .unwrap()
        .unwrap()
}

/// "Tandai Siap", then "Tandai Diambil" `gap_ms` later, then `undo_after_ms` later "Urungkan"
/// of that second step, on a paid order: the second step's transition id.
async fn siap_diambil_urungkan(
    app: &TestApp,
    id: &OrderId,
    gap_ms: i64,
    undo_after_ms: i64,
) -> i64 {
    let s = &app.state;
    let k = who(app, Role::Kitchen).await;
    kitchen::transition_order(s, &k, id, step(OrderStatus::Queued, OrderStatus::Ready))
        .await
        .unwrap();
    app.advance(gap_ms);
    let r = kitchen::transition_order(s, &k, id, step(OrderStatus::Ready, OrderStatus::Completed))
        .await
        .unwrap();
    let second = r.ticket.last_transition.unwrap().transition_id;
    app.advance(undo_after_ms);
    let undone = kitchen::undo_transition(
        s,
        &k,
        id,
        UndoRequest {
            transition_id: second,
        },
    )
    .await
    .unwrap();
    assert!(undone.applied, "inside the second step's undo window");
    assert_eq!(undone.ticket.status, OrderStatus::Ready);
    second
}

#[tokio::test]
async fn an_undone_later_step_leaves_the_ready_call_to_be_published_once() {
    // BUILD_SPEC 20 OA-10 (a), case 1: "Tandai Siap", "Tandai Diambil" and "Urungkan" of the
    // second step, all inside the holds. The undone step and its undo event do not supersede
    // the held ready step: while it is held every public view still shows the order in the
    // kitchen (as the live TV does), and once its hold ends the ready call is published exactly
    // once, to the TV and the order streams, matching what a reloaded TV and the customer's
    // order view show
    use crate::domain::{CallKind, PublicChange};
    let app = TestApp::new().await;
    let s = &app.state;
    let k = who(&app, Role::Kitchen).await;
    let (token, id) = paid_id(&app).await;
    let code = row(&app, &token).await.queue_code.unwrap();
    let ip = std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 21));
    let mut tv_sse =
        super::realtime::Sse::new(crate::services::tv::tv_events(s, "demo", ip).await.unwrap());
    assert_eq!(tv_sse.event().await.0, "hello");
    let mut order_sse =
        super::realtime::Sse::new(ordering::order_events(s, &token, ip).await.unwrap());
    assert_eq!(order_sse.event().await.0, "hello");
    let mut rx = s.hub.subscribe();
    siap_diambil_urungkan(&app, &id, 1_000, 1_000).await;
    assert_eq!(
        crate::jobs::announce_held(s).await.unwrap(),
        0,
        "still held"
    );
    assert!(public_changes(&mut rx).is_empty(), "nothing public yet");
    assert_eq!(
        public_view(&app, &token).await,
        (vec![], vec![code.clone()], None, OrderStatus::Queued),
        "a reloaded TV and the order view agree with the live TV: still in the kitchen"
    );
    let held = ordering::order_snapshot(s, &token).await.unwrap();
    assert_eq!(
        (held.ready_at, held.last_called_at),
        (None, None),
        "the held step's times stay hidden"
    );
    assert!(
        !kitchen::announce(s, &k, &id).await.unwrap().applied,
        "a recall waits for the held first call"
    );
    let version = row(&app, &token).await.version;

    app.advance(3_000); // the ready step's own hold ends
    assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 1);
    assert_eq!(
        public_changes(&mut rx),
        vec![PublicChange::Ready {
            call: CallKind::First
        }],
        "the ready call, published once"
    );
    let ev = ready_step(&app, &id).await;
    assert!(
        ev.announced_at.is_some_and(|at| at >= ev.announce_at),
        "announced, not handled"
    );
    let order = row(&app, &token).await;
    assert!(order.version > version, "the phone refetches (P9)");
    // what the TV stream and the order stream sent is what a reload shows
    let (before, tv_ready) = tv_sse.until("tv.order_ready").await;
    assert!(before.is_empty(), "no other TV event first: {before:?}");
    let snap = crate::services::tv::tv_snapshot(s, "demo").await.unwrap();
    let call = snap.call.clone().expect("the reloaded TV shows the call");
    assert_eq!(tv_ready["call"], serde_json::to_value(&call).unwrap());
    assert_eq!(
        (call.code.as_str(), call.kind),
        (code.as_str(), CallKind::First)
    );
    assert_eq!(Some(call.at_ms), order.last_called_at);
    assert_eq!(
        snap.ready
            .iter()
            .map(|e| e.code.clone())
            .collect::<Vec<_>>(),
        vec![code.clone()]
    );
    assert!(snap.preparing.is_empty());
    let (before, sent) = order_sse.until("order").await;
    assert!(before.is_empty(), "no other order event first: {before:?}");
    let view = ordering::order_snapshot(s, &token).await.unwrap();
    assert_eq!(view.status, OrderStatus::Ready);
    assert_eq!(sent["status"], "ready");
    assert_eq!(sent["version"], view.version);
    assert_eq!(
        view.last_called_at, order.last_called_at,
        "the call time is public now"
    );
    assert_eq!(
        crate::jobs::announce_held(s).await.unwrap(),
        0,
        "published once"
    );
    assert!(public_changes(&mut rx).is_empty());
    assert!(
        kitchen::announce(s, &k, &id).await.unwrap().applied,
        "a recall is possible after the first call"
    );
}

#[tokio::test]
async fn a_due_step_waits_unmarked_while_a_later_step_is_held() {
    // OA-10 (a), case 3: "Tandai Siap" is due while "Tandai Diambil" is still inside its own
    // hold: the first step stays unmarked (still in the held queue) through every run until the
    // second resolves. Here both are due in one late run (a restart): the job reaches the first
    // step while the second is still unannounced, then announces the second, whose transaction
    // marks the first handled, so only the removal is published
    use crate::domain::PublicChange;
    let app = TestApp::new().await;
    let s = &app.state;
    let k = who(&app, Role::Kitchen).await;
    let (token, id) = paid_id(&app).await;
    let mut rx = s.hub.subscribe();
    // Siap at 0 (due at 5000), Diambil at 3000 (held until 8000)
    kitchen::transition_order(s, &k, &id, step(OrderStatus::Queued, OrderStatus::Ready))
        .await
        .unwrap();
    app.advance(3_000);
    kitchen::transition_order(s, &k, &id, step(OrderStatus::Ready, OrderStatus::Completed))
        .await
        .unwrap();
    let first = ready_step(&app, &id).await;
    app.advance(2_000);
    for _ in 0..3 {
        // runs at 5000, 5900 and 6800: the first step is due, the second still held
        assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 0);
        let due = repo::order_events::held_due(s.db.read(), s.now_ms(), 100)
            .await
            .unwrap();
        assert_eq!(due.iter().map(|e| e.id).collect::<Vec<_>>(), vec![first.id]);
        assert!(!crate::jobs::announce_one(s, &first).await.unwrap());
        let now = ready_step(&app, &id).await;
        assert_eq!((now.announced_at, now.undone_at), (None, None), "unmarked");
        app.advance(900);
    }
    assert!(public_changes(&mut rx).is_empty());
    app.advance(10_000); // a late run: both steps are due
    let due = repo::order_events::held_due(s.db.read(), s.now_ms(), 100)
        .await
        .unwrap();
    assert_eq!(due.len(), 2, "both steps in one run");
    assert_eq!(due[0].id, first.id, "the first one first");
    assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 1);
    assert_eq!(public_changes(&mut rx), vec![PublicChange::Removed]);
    let handled = ready_step(&app, &id).await;
    assert_eq!(
        handled.announced_at,
        Some(handled.at),
        "handled, never told"
    );
    assert!(
        repo::order_events::latest_announced_for_order(s.db.read(), &id)
            .await
            .unwrap()
            .is_some_and(|e| e.to_status == OrderStatus::Completed),
        "the told step is the removal"
    );
    assert_eq!(
        public_view(&app, &token).await,
        (vec![], vec![], None, OrderStatus::Completed)
    );
}

#[tokio::test]
async fn a_later_step_undone_after_the_first_hold_ended_releases_the_first_call() {
    // OA-10 (a), case 4: the ready step's own hold ended while "Tandai Diambil" was held, so it
    // waited; "Urungkan" of the second step then lets the next run publish the ready call, while
    // in between every public view still shows the order in the kitchen
    use crate::domain::{CallKind, PublicChange};
    let app = TestApp::new().await;
    let s = &app.state;
    let k = who(&app, Role::Kitchen).await;
    let (token, id) = paid_id(&app).await;
    let code = row(&app, &token).await.queue_code.unwrap();
    let mut rx = s.hub.subscribe();
    // Siap at 0 (due at 5000), Diambil at 3000 (held until 8000); runs at 5000 and 6000 find
    // the ready step waiting, then the undo comes at 6000
    kitchen::transition_order(s, &k, &id, step(OrderStatus::Queued, OrderStatus::Ready))
        .await
        .unwrap();
    app.advance(3_000);
    let r = kitchen::transition_order(s, &k, &id, step(OrderStatus::Ready, OrderStatus::Completed))
        .await
        .unwrap();
    let second = r.ticket.last_transition.unwrap().transition_id;
    app.advance(2_000);
    assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 0);
    app.advance(1_000);
    assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 0);
    assert_eq!(ready_step(&app, &id).await.announced_at, None, "waiting");
    let undone = kitchen::undo_transition(
        s,
        &k,
        &id,
        UndoRequest {
            transition_id: second,
        },
    )
    .await
    .unwrap();
    assert!(undone.applied, "still inside the second step's undo window");
    assert!(
        public_changes(&mut rx).is_empty(),
        "the undo itself is not public"
    );
    assert_eq!(
        public_view(&app, &token).await,
        (vec![], vec![code.clone()], None, OrderStatus::Queued),
        "until the next run every public view keeps the order in the kitchen"
    );
    assert_eq!(
        crate::jobs::announce_held(s).await.unwrap(),
        1,
        "the next run"
    );
    assert_eq!(
        public_changes(&mut rx),
        vec![PublicChange::Ready {
            call: CallKind::First
        }]
    );
    assert_eq!(
        public_view(&app, &token).await,
        (
            vec![code.clone()],
            vec![],
            Some((code, CallKind::First)),
            OrderStatus::Ready
        )
    );
    app.advance(1_000);
    assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 0, "once");
    assert!(public_changes(&mut rx).is_empty());
}

#[tokio::test]
async fn a_return_or_a_void_after_an_undone_later_step_still_supersede() {
    // OA-10 (a): an undone later step does not supersede the held ready step, but a "Kembalikan"
    // return or a void made after it still does (an announced later step too, see
    // a_due_step_waits_unmarked_while_a_later_step_is_held): the held step is handled and never
    // published, and only the return's or the void's own public change goes out
    use crate::domain::PublicChange;
    let app = TestApp::new().await;
    let s = &app.state;
    let k = who(&app, Role::Kitchen).await;

    // a return ready -> preparing after the undo, still inside the ready step's hold
    let (token, id) = paid_id(&app).await;
    let code = row(&app, &token).await.queue_code.unwrap();
    let mut rx = s.hub.subscribe();
    siap_diambil_urungkan(&app, &id, 1_000, 1_000).await;
    kitchen::transition_order(s, &k, &id, step(OrderStatus::Ready, OrderStatus::Preparing))
        .await
        .unwrap();
    assert_eq!(public_changes(&mut rx), vec![PublicChange::Unready]);
    app.advance(UNDO_WINDOW_MS);
    assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 0);
    assert!(
        public_changes(&mut rx).is_empty(),
        "no first call after the return"
    );
    let handled = ready_step(&app, &id).await;
    assert_eq!(
        handled.announced_at,
        Some(handled.at),
        "handled as superseded"
    );
    assert_eq!(
        public_view(&app, &token).await,
        (vec![], vec![code], None, OrderStatus::Preparing)
    );

    // a void after the undo
    let manager = who(&app, Role::Manager).await;
    let owner_id = app.staff_id(Role::Owner).await;
    let (token, id) = paid_id(&app).await;
    let _ = public_changes(&mut rx); // the payment's own change
    siap_diambil_urungkan(&app, &id, 1_000, 1_000).await;
    fresh(
        refunds::void_order(
            s,
            &manager,
            &id,
            VoidRequest {
                reason: Some("Salah input pesanan".into()),
                approver_staff_id: Some(owner_id),
                step_up_pin: Some(crate::testing::OWNER_PIN.into()),
                refund: Some(RefundMethod::CashReturned),
            },
            staff_ctx(),
            &idem(),
        )
        .await
        .unwrap(),
    );
    assert_eq!(public_changes(&mut rx), vec![PublicChange::Voided]);
    app.advance(UNDO_WINDOW_MS);
    assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 0);
    assert!(
        public_changes(&mut rx).is_empty(),
        "no first call for a voided order"
    );
    let handled = ready_step(&app, &id).await;
    assert_eq!(
        handled.announced_at,
        Some(handled.at),
        "handled as superseded"
    );
    let (ready, _, call, status) = public_view(&app, &token).await;
    assert_eq!((ready, call, status), (vec![], None, OrderStatus::Voided));
}

/// What the customer surfaces read about one order: the snapshot's status, its four step times
/// (`preparing_at`, `ready_at`, `last_called_at`, `completed_at`), whether it carries an
/// `ahead_count`, and the status batch's status.
async fn public_times(
    app: &TestApp,
    token: &str,
) -> (OrderStatus, [Option<i64>; 4], bool, Option<OrderStatus>) {
    let snap = ordering::order_snapshot(&app.state, token).await.unwrap();
    let batch = ordering::status_batch(
        &app.state,
        &crate::api::StatusBatchRequest {
            tokens: vec![token.to_owned()],
        },
    )
    .await
    .unwrap();
    (
        snap.status,
        [
            snap.preparing_at,
            snap.ready_at,
            snap.last_called_at,
            snap.completed_at,
        ],
        snap.ahead_count.is_some(),
        batch[0].status,
    )
}

#[tokio::test]
async fn two_held_steps_keep_every_public_view_before_the_first_one() {
    // RT-01 (BUILD_SPEC 20 OA-10 (a) and OA-08 (a); 3.4.6 rules 4 and 5): "Tandai Siap", then
    // "Tandai Diambil" 1 s later, both inside their holds and never undone. Neither step was
    // announced, so the live TV and the order stream heard nothing, and without an undo the
    // ready call is never made. A reloaded TV, the customer's order view and the status batch
    // therefore keep the order "Sedang Disiapkan" without the ready, call and pickup times both
    // steps set, until the removal is published
    use crate::domain::PublicChange;
    let app = TestApp::new().await;
    let s = &app.state;
    let k = who(&app, Role::Kitchen).await;
    let (token, id) = paid_id(&app).await;
    let code = row(&app, &token).await.queue_code.unwrap();
    kitchen::transition_order(
        s,
        &k,
        &id,
        step(OrderStatus::Queued, OrderStatus::Preparing),
    )
    .await
    .unwrap();
    app.advance(UNDO_WINDOW_MS + 1_000);
    assert_eq!(
        crate::jobs::announce_held(s).await.unwrap(),
        1,
        "\"Mulai Siapkan\" is public"
    );
    let preparing_at = row(&app, &token).await.preparing_at;
    assert!(preparing_at.is_some());
    let mut rx = s.hub.subscribe();
    kitchen::transition_order(s, &k, &id, step(OrderStatus::Preparing, OrderStatus::Ready))
        .await
        .unwrap();
    let kitchen_view = (vec![], vec![code.clone()], None, OrderStatus::Preparing);
    let in_kitchen = (
        OrderStatus::Preparing,
        [preparing_at, None, None, None],
        true,
        Some(OrderStatus::Preparing),
    );
    assert_eq!(
        public_view(&app, &token).await,
        kitchen_view,
        "one held step"
    );
    assert_eq!(public_times(&app, &token).await, in_kitchen);
    app.advance(1_000);
    kitchen::transition_order(s, &k, &id, step(OrderStatus::Ready, OrderStatus::Completed))
        .await
        .unwrap();
    let real = row(&app, &token).await;
    assert!(
        real.ready_at.is_some() && real.last_called_at.is_some() && real.completed_at.is_some()
    );
    assert_eq!(
        public_view(&app, &token).await,
        kitchen_view,
        "two held steps: the reloaded TV agrees with the live TV (no ready column, no call)"
    );
    assert_eq!(
        public_times(&app, &token).await,
        in_kitchen,
        "two held steps: the order view and the status batch show neither step nor its times"
    );
    app.advance(4_500); // the ready step is due and waits; the pickup step is still held
    assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 0);
    assert!(public_changes(&mut rx).is_empty(), "nothing public yet");
    assert_eq!(public_view(&app, &token).await, kitchen_view);
    assert_eq!(public_times(&app, &token).await, in_kitchen);
    app.advance(1_000); // the pickup step's own hold ends
    assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 1);
    assert_eq!(
        public_changes(&mut rx),
        vec![PublicChange::Removed],
        "only the removal, never a ready call"
    );
    assert_eq!(
        public_view(&app, &token).await,
        (vec![], vec![], None, OrderStatus::Completed)
    );
    let (status, times, ahead, batch) = public_times(&app, &token).await;
    assert_eq!(
        (status, times[3], ahead, batch),
        (
            OrderStatus::Completed,
            real.completed_at,
            false,
            Some(OrderStatus::Completed)
        ),
        "the announced pickup is public with its time"
    );
}

#[tokio::test]
async fn three_held_steps_hide_every_time_they_set() {
    // RT-01: "Mulai Siapkan", "Tandai Siap" and "Tandai Diambil" inside their holds. Public views
    // show the `from` of the first held step and hide every time the three steps set (3.4.6
    // rule 4 for a run of held steps); "Urungkan" of the last step leaves the first two held
    let app = TestApp::new().await;
    let s = &app.state;
    let k = who(&app, Role::Kitchen).await;
    let (token, id) = paid_id(&app).await;
    let code = row(&app, &token).await.queue_code.unwrap();
    for (from, to) in [
        (OrderStatus::Queued, OrderStatus::Preparing),
        (OrderStatus::Preparing, OrderStatus::Ready),
    ] {
        kitchen::transition_order(s, &k, &id, step(from, to))
            .await
            .unwrap();
        app.advance(500);
    }
    let r = kitchen::transition_order(s, &k, &id, step(OrderStatus::Ready, OrderStatus::Completed))
        .await
        .unwrap();
    let last = r.ticket.last_transition.unwrap().transition_id;
    let queued_view = (vec![], vec![code.clone()], None, OrderStatus::Queued);
    let queued = (
        OrderStatus::Queued,
        [None, None, None, None],
        true,
        Some(OrderStatus::Queued),
    );
    assert_eq!(public_view(&app, &token).await, queued_view);
    assert_eq!(
        public_times(&app, &token).await,
        queued,
        "every held time hidden"
    );
    app.advance(500);
    let undone = kitchen::undo_transition(
        s,
        &k,
        &id,
        UndoRequest {
            transition_id: last,
        },
    )
    .await
    .unwrap();
    assert!(undone.applied);
    assert_eq!(undone.ticket.status, OrderStatus::Ready);
    assert_eq!(
        public_view(&app, &token).await,
        queued_view,
        "still two held steps"
    );
    assert_eq!(public_times(&app, &token).await, queued);
}

#[tokio::test]
async fn ahead_count_follows_the_public_status_of_the_orders_ahead() {
    // 3.4.6 rule 4 lists `ahead_count` among the public views: an order ahead whose kitchen
    // steps are still held counts by the status before them, as the TV shows it, so a mistaken
    // "Tandai Siap" undone inside its hold never changes the count on another phone (rule 5),
    // and two held steps count like the first one (RT-01)
    let app = TestApp::new().await;
    let s = &app.state;
    let k = who(&app, Role::Kitchen).await;
    let (_, first) = paid_id(&app).await;
    let (mine, _) = paid_id(&app).await;
    let ahead = || async {
        ordering::order_snapshot(s, &mine)
            .await
            .unwrap()
            .ahead_count
    };
    assert_eq!(ahead().await, Some(1));
    let r = kitchen::transition_order(s, &k, &first, step(OrderStatus::Queued, OrderStatus::Ready))
        .await
        .unwrap();
    assert_eq!(
        ahead().await,
        Some(1),
        "held: still publicly in the kitchen"
    );
    let siap = r.ticket.last_transition.unwrap().transition_id;
    app.advance(1_000);
    let undone = kitchen::undo_transition(
        s,
        &k,
        &first,
        UndoRequest {
            transition_id: siap,
        },
    )
    .await
    .unwrap();
    assert!(undone.applied);
    assert_eq!(
        ahead().await,
        Some(1),
        "undone: nothing ever changed in public"
    );
    kitchen::transition_order(s, &k, &first, step(OrderStatus::Queued, OrderStatus::Ready))
        .await
        .unwrap();
    app.advance(1_000);
    kitchen::transition_order(
        s,
        &k,
        &first,
        step(OrderStatus::Ready, OrderStatus::Completed),
    )
    .await
    .unwrap();
    assert_eq!(
        ahead().await,
        Some(1),
        "two held steps: still before the first"
    );
    app.advance(UNDO_WINDOW_MS);
    assert_eq!(crate::jobs::announce_held(s).await.unwrap(), 1);
    assert_eq!(ahead().await, Some(0), "the announced removal is public");
}
