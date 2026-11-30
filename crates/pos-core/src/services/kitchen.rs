//! Kitchen board (05 3.9 `kitchen.rs`, 5.1, 5.6; 06 SEC-35).

use std::collections::HashMap;

use sqlx::SqliteConnection;

use super::flow::audit_entry;
use super::outlet_of;
use super::views::{staff_names, transition_view};
use crate::api::{
    AvailabilityItem, AvailabilityOption, BoardSnapshot, KitchenLine, KitchenTicket, SlaThresholds,
    TransitionRequest, TransitionResult, UndoRequest,
};
use crate::auth::StaffSession;
use crate::domain::limits::{
    ANNOUNCE_HOLD_MS, BOARD_RECENT_COMPLETED_MS, BOARD_RECENT_VOIDED_MS, RETURN_WINDOW_MS,
    UNDO_WINDOW_MS,
};
use crate::domain::{
    ActorKind, MenuItemId, OptionId, OrderId, OrderStatus, OutletId, PublicChange, StaffId,
    TransitionKind, kitchen_step,
};
use crate::error::{AppError, ErrorCode};
use crate::ratelimit::Bucket;
use crate::realtime::DomainEvent;
use crate::repo::{self, NewStatusEvent, OrderRow, OrderUpdate, Patch};
use crate::state::AppState;

/// `GET /api/staff/queue` (KitchenOps): the board of 5.2 with kitchen tickets (no money
/// fields, 06 SEC-58), orders completed in the last 30 min ("Baru Selesai"), voided tickets of
/// the last 60 min (`BOARD_RECENT_VOIDED_MS`, 3.4.4), and the availability panel.
pub async fn board(s: &AppState, who: &StaffSession) -> Result<BoardSnapshot, AppError> {
    let seq = s.hub.current_seq();
    let now = s.now_ms();
    let outlet = outlet_of(s, &who.outlet_id).await?;
    let business_date = crate::time::business_date(now, outlet.utc_offset_minutes)
        .map_err(|e| AppError::internal(e.to_string()))?;
    let mut conn = s.db.read().acquire().await?;
    let rows = repo::orders::list_board(
        &mut *conn,
        &outlet.id,
        now - BOARD_RECENT_COMPLETED_MS,
        now - BOARD_RECENT_VOIDED_MS,
    )
    .await?;
    let names = staff_names(&mut conn, &outlet.id).await?;
    let (mut queued, mut preparing, mut ready, mut recently_completed, mut voided) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for row in &rows {
        let Some(ticket) = ticket_of(&mut conn, row, &names, outlet.kitchen_show_nickname).await?
        else {
            continue;
        };
        match row.status {
            OrderStatus::Queued => queued.push(ticket),
            OrderStatus::Preparing => preparing.push(ticket),
            OrderStatus::Ready => ready.push(ticket),
            OrderStatus::Completed => recently_completed.push(ticket),
            OrderStatus::Voided => voided.push(ticket),
            OrderStatus::PendingPayment | OrderStatus::Cancelled => {}
        }
    }
    recently_completed.sort_by_key(|t| std::cmp::Reverse(t.completed_at));
    voided.sort_by_key(|t| std::cmp::Reverse(t.voided_at));
    let availability = availability_items(&mut conn, &outlet.id).await?;
    let day_start = crate::time::business_day_bounds(&business_date, outlet.utc_offset_minutes)
        .map(|(start, _)| start)
        .unwrap_or(now);
    let habis_since_previous_day = availability
        .iter()
        .filter(|a| !a.available && a.changed_at < day_start)
        .map(|a| a.item_id.clone())
        .collect();
    Ok(BoardSnapshot {
        seq,
        boot_id: s.hub.boot_id.to_string(),
        server_now: now,
        business_date,
        sla: SlaThresholds {
            warn_minutes: outlet.kitchen_warn_minutes,
            critical_minutes: outlet.kitchen_critical_minutes,
        },
        queued,
        preparing,
        ready,
        recently_completed,
        voided,
        availability,
        habis_since_previous_day,
    })
}

/// The kitchen ticket of a paid order (5.2 `KitchenTicket`: no money keys, no token, no bill
/// code, 06 SEC-58); the nickname only when `outlets.kitchen_show_nickname = 1` (D-31). `None`
/// for an order without a queue number (never paid).
pub(crate) async fn ticket_of(
    conn: &mut SqliteConnection,
    row: &OrderRow,
    names: &HashMap<StaffId, String>,
    show_nickname: bool,
) -> Result<Option<KitchenTicket>, AppError> {
    let (Some(queue_code), Some(paid_at)) = (row.queue_code.clone(), row.paid_at) else {
        return Ok(None);
    };
    let lines = repo::orders::get_lines(&mut *conn, &row.id).await?;
    let latest = repo::order_events::latest_for_order(&mut *conn, &row.id).await?;
    Ok(Some(KitchenTicket {
        order_id: row.id.clone(),
        version: row.version,
        queue_code,
        status: row.status,
        service_mode: row.service_mode,
        channel: row.channel,
        table_label: row.table_label.clone(),
        nickname: row.nickname.clone().filter(|_| show_nickname),
        items: lines
            .iter()
            .map(|(item, options)| KitchenLine {
                name: item.name.clone(),
                qty: item.quantity,
                option_labels: options.iter().map(|o| o.option_name.clone()).collect(),
                note: item.note.clone(),
            })
            .collect(),
        item_count: row.item_count,
        paid_at,
        preparing_at: row.preparing_at,
        ready_at: row.ready_at,
        completed_at: row.completed_at,
        last_called_at: row.last_called_at,
        voided_at: row.voided_at,
        void_reason: row.void_reason.clone(),
        last_transition: latest.as_ref().map(|e| transition_view(e, names)),
    }))
}

/// The availability panel: every active item with its options, in menu order.
pub(crate) async fn availability_items(
    conn: &mut SqliteConnection,
    outlet: &OutletId,
) -> Result<Vec<AvailabilityItem>, AppError> {
    let rows = repo::menu::snapshot_rows(conn, outlet).await?;
    let mut out = Vec::with_capacity(rows.items.len());
    for c in &rows.categories {
        for m in rows.items.iter().filter(|m| m.category_id == c.id) {
            out.push(availability_item(&rows, m, &c.name));
        }
    }
    Ok(out)
}

fn availability_item(
    rows: &repo::MenuRows,
    m: &repo::MenuItemRow,
    category_name: &str,
) -> AvailabilityItem {
    let mut links: Vec<&repo::MenuItemOptionGroupRow> = rows
        .links
        .iter()
        .filter(|l| l.menu_item_id == m.id)
        .collect();
    links.sort_by_key(|l| l.sort_order);
    let options = links
        .iter()
        .filter_map(|l| rows.groups.iter().find(|g| g.id == l.option_group_id))
        .flat_map(|g| {
            rows.options
                .iter()
                .filter(move |o| o.group_id == g.id)
                .map(move |o| AvailabilityOption {
                    option_id: o.id.clone(),
                    group_name: g.name.clone(),
                    name: o.name.clone(),
                    available: o.is_available,
                })
        })
        .collect();
    AvailabilityItem {
        item_id: m.id.clone(),
        name: m.name.clone(),
        category_name: category_name.to_owned(),
        available: m.is_available,
        changed_at: m.availability_changed_at,
        options,
    }
}

async fn ticket_in_tx(
    conn: &mut SqliteConnection,
    who: &StaffSession,
    order: &OrderId,
) -> Result<(OrderRow, KitchenTicket), AppError> {
    let row = repo::orders::get_in_outlet(&mut *conn, &who.outlet_id, order)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::OrderNotFound).for_staff())?;
    let names = staff_names(conn, &who.outlet_id).await?;
    let show_nickname = repo::outlets::get_by_id(&mut *conn, &who.outlet_id)
        .await?
        .is_some_and(|o| o.kitchen_show_nickname);
    let Some(ticket) = ticket_of(conn, &row, &names, show_nickname).await? else {
        // never paid: not on the board (prepaid invariant, 06 SEC-35)
        return Err(AppError::coded(ErrorCode::OrderStatusConflict)
            .with_details(serde_json::json!({ "current": row.status }))
            .for_staff());
    };
    Ok((row, ticket))
}

/// ORDER_STATUS_CONFLICT with the current ticket and the message keys `queue_code` and
/// `status` (the staff label, 5.8).
fn status_conflict(current: OrderStatus, ticket: &KitchenTicket) -> AppError {
    AppError::coded(ErrorCode::OrderStatusConflict)
        .with_details(serde_json::json!({
            "current": current,
            "order": ticket,
            "queue_code": ticket.queue_code,
            "status": current.staff_label(),
        }))
        .for_staff()
}

/// `POST /api/staff/orders/{id}/transition`: `domain::kitchen_step` pairs only, expected-status
/// update; `applied: false` when already in `to`, else 409 ORDER_STATUS_CONFLICT
/// (`details.current`); forward steps are held 5 s before public announcement.
pub async fn transition_order(
    s: &AppState,
    who: &StaffSession,
    order: &OrderId,
    req: TransitionRequest,
) -> Result<TransitionResult, AppError> {
    let kind = kitchen_step(req.expected, req.to)
        .ok_or_else(|| AppError::coded(ErrorCode::TransitionNotAllowed))?;
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let (row, view) = ticket_in_tx(&mut tx, who, order).await?;
    if row.status != req.expected {
        tx.rollback().await?;
        if row.status == req.to {
            return Ok(TransitionResult {
                applied: false,
                ticket: view,
            });
        }
        return Err(status_conflict(row.status, &view));
    }
    if kind == TransitionKind::Return {
        let entered = repo::order_events::latest_into_status(&mut *tx, &row.id, row.status)
            .await?
            .map(|e| e.at)
            .or(match row.status {
                OrderStatus::Preparing => row.preparing_at,
                OrderStatus::Ready => row.ready_at,
                OrderStatus::Completed => row.completed_at,
                OrderStatus::PendingPayment
                | OrderStatus::Queued
                | OrderStatus::Cancelled
                | OrderStatus::Voided => None,
            });
        if entered.is_some_and(|at| now - at > RETURN_WINDOW_MS) {
            return Err(AppError::coded(ErrorCode::ReturnWindowPassed));
        }
    }
    let mut u = OrderUpdate::to(req.to);
    match (kind, req.to) {
        (TransitionKind::Forward, OrderStatus::Preparing) => u.preparing_at = Patch::Set(now),
        (TransitionKind::Forward, OrderStatus::Ready) => {
            u.ready_at = Patch::Set(now);
            u.last_called_at = Patch::Set(now);
        }
        (TransitionKind::Forward, OrderStatus::Completed) => u.completed_at = Patch::Set(now),
        (TransitionKind::Return, OrderStatus::Queued) => u.preparing_at = Patch::Clear,
        (TransitionKind::Return, OrderStatus::Preparing) => {
            u.ready_at = Patch::Clear;
            u.last_called_at = Patch::Clear;
        }
        (TransitionKind::Return, OrderStatus::Ready) => {
            u.completed_at = Patch::Clear;
            u.last_called_at = Patch::Set(now);
        }
        (
            TransitionKind::Forward,
            OrderStatus::PendingPayment
            | OrderStatus::Queued
            | OrderStatus::Cancelled
            | OrderStatus::Voided,
        )
        | (
            TransitionKind::Return,
            OrderStatus::PendingPayment
            | OrderStatus::Completed
            | OrderStatus::Cancelled
            | OrderStatus::Voided,
        )
        | (
            TransitionKind::Paid
            | TransitionKind::Undo
            | TransitionKind::Announce
            | TransitionKind::Cancelled
            | TransitionKind::Voided,
            _,
        ) => return Err(AppError::coded(ErrorCode::TransitionNotAllowed)),
    }
    let rows =
        repo::orders::set_status(&mut tx, &row.outlet_id, &row.id, req.expected, &u, now).await?;
    if rows != 1 {
        return Err(status_conflict(row.status, &view));
    }
    let (announce_at, announced_at) = match kind {
        TransitionKind::Forward => (now + ANNOUNCE_HOLD_MS, None),
        TransitionKind::Paid
        | TransitionKind::Undo
        | TransitionKind::Return
        | TransitionKind::Announce
        | TransitionKind::Cancelled
        | TransitionKind::Voided => (now, Some(now)),
    };
    let transition_id = repo::order_events::insert(
        &mut tx,
        &NewStatusEvent {
            organization_id: row.organization_id.clone(),
            outlet_id: row.outlet_id.clone(),
            order_id: row.id.clone(),
            from_status: req.expected,
            to_status: req.to,
            kind,
            staff_id: Some(who.staff_id.clone()),
            at: now,
            announce_at,
            announced_at,
        },
    )
    .await?;
    let mut e = audit_entry(
        &row.organization_id,
        Some(&row.outlet_id),
        now,
        (ActorKind::Staff, Some(&who.staff_id)),
        "order.transition",
        ("order", Some(row.id.to_string())),
    );
    e.after = Some(serde_json::json!({ "kind": kind, "from": req.expected, "to": req.to }));
    repo::audit::append(&mut tx, &e).await?;
    let (_, view) = ticket_in_tx(&mut tx, who, order).await?;
    tx.commit().await?;
    s.hub.publish(
        &row.outlet_id,
        now,
        DomainEvent::OrderStepped {
            order_id: row.id.clone(),
            transition_id,
        },
    );
    if kind == TransitionKind::Return
        && let Some(change) = PublicChange::of_step(kind, req.to)
    {
        s.hub.publish(
            &row.outlet_id,
            now,
            DomainEvent::PublicOrderChanged {
                order_id: row.id.clone(),
                change,
            },
        );
    }
    Ok(TransitionResult {
        applied: true,
        ticket: view,
    })
}

/// `POST /api/staff/orders/{id}/undo`: the order's latest forward step, within 5 s and before
/// `announce_held` announced it, else UNDO_WINDOW_PASSED. The time is read inside the write
/// transaction and the step must still be unannounced there, so an undo and an announcement
/// of the same step are exclusive under the single writer: an undo that wins never reaches the
/// TV or the phone, and one that comes after the announcement is refused (3.4.6 rule 5).
/// Orchestrator ruling NEW-C2-04: a `transition_id` that names a non-forward event (paid,
/// return, announce, void, an undo) answers 409 UNDO_WINDOW_PASSED (the 5.4 code; there is no
/// undoable step); a forward step that is already undone answers 200 with `applied: false`, an
/// idempotent repeat of a double tap like the 3.4.1 concurrency rule (core-contract D21).
pub async fn undo_transition(
    s: &AppState,
    who: &StaffSession,
    order: &OrderId,
    req: UndoRequest,
) -> Result<TransitionResult, AppError> {
    let transition_id = req.transition_id;
    let mut tx = s.db.begin_write().await?;
    let now = s.now_ms();
    let (row, view) = ticket_in_tx(&mut tx, who, order).await?;
    let step = repo::order_events::get(&mut *tx, transition_id)
        .await?
        .filter(|e| e.order_id == row.id)
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    if step.kind != TransitionKind::Forward {
        // NEW-C2-04: nothing to undo (5.4 lists 409 UNDO_WINDOW_PASSED, not 422)
        return Err(AppError::coded(ErrorCode::UndoWindowPassed));
    }
    if step.undone_at.is_some() {
        tx.rollback().await?;
        return Ok(TransitionResult {
            applied: false,
            ticket: view,
        });
    }
    let latest = repo::order_events::latest_for_order(&mut *tx, &row.id).await?;
    if latest.as_ref().map(|e| e.id) != Some(step.id) || row.status != step.to_status {
        return Err(status_conflict(row.status, &view));
    }
    // once announced the TV and the phone already show the step: too late to undo it silently
    if step.announced_at.is_some() || now > step.at + UNDO_WINDOW_MS {
        return Err(AppError::coded(ErrorCode::UndoWindowPassed));
    }
    let mut u = OrderUpdate::to(step.from_status);
    match step.to_status {
        OrderStatus::Preparing => u.preparing_at = Patch::Clear,
        OrderStatus::Ready => {
            u.ready_at = Patch::Clear;
            u.last_called_at = Patch::Clear;
        }
        OrderStatus::Completed => u.completed_at = Patch::Clear,
        OrderStatus::PendingPayment
        | OrderStatus::Queued
        | OrderStatus::Cancelled
        | OrderStatus::Voided => return Err(AppError::coded(ErrorCode::TransitionNotAllowed)),
    }
    let rows =
        repo::orders::set_status(&mut tx, &row.outlet_id, &row.id, step.to_status, &u, now).await?;
    if rows != 1 {
        return Err(status_conflict(row.status, &view));
    }
    let undo_id = repo::order_events::insert(
        &mut tx,
        &NewStatusEvent {
            organization_id: row.organization_id.clone(),
            outlet_id: row.outlet_id.clone(),
            order_id: row.id.clone(),
            from_status: step.to_status,
            to_status: step.from_status,
            kind: TransitionKind::Undo,
            staff_id: Some(who.staff_id.clone()),
            at: now,
            announce_at: now,
            announced_at: Some(now),
        },
    )
    .await?;
    if repo::order_events::mark_undone(&mut *tx, step.id, undo_id, now).await? != 1 {
        // unreachable under the write lock after the checks above; never apply half an undo
        return Err(AppError::coded(ErrorCode::UndoWindowPassed));
    }
    let mut e = audit_entry(
        &row.organization_id,
        Some(&row.outlet_id),
        now,
        (ActorKind::Staff, Some(&who.staff_id)),
        "order.transition_undone",
        ("order", Some(row.id.to_string())),
    );
    e.after = Some(serde_json::json!({
        "transition_id": step.id, "restored_status": step.from_status,
    }));
    repo::audit::append(&mut tx, &e).await?;
    let (_, view) = ticket_in_tx(&mut tx, who, order).await?;
    tx.commit().await?;
    s.hub.publish(
        &row.outlet_id,
        now,
        DomainEvent::OrderStepUndone {
            order_id: row.id.clone(),
            transition_id: step.id,
        },
    );
    Ok(TransitionResult {
        applied: true,
        ticket: view,
    })
}

/// `POST /api/staff/orders/{id}/announce` ("Panggil Ulang"; `Announce` bucket, 1 per 15 s per
/// order: 429 ANNOUNCE_TOO_SOON).
pub async fn announce(
    s: &AppState,
    who: &StaffSession,
    order: &OrderId,
) -> Result<TransitionResult, AppError> {
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let (row, view) = ticket_in_tx(&mut tx, who, order).await?;
    if row.status != OrderStatus::Ready {
        return Err(AppError::coded(ErrorCode::TransitionNotAllowed));
    }
    let latest = repo::order_events::latest_effective_for_order(&mut *tx, &row.id).await?;
    if latest.as_ref().is_some_and(|e| e.latest_step().is_held()) {
        // The first call is still held (05 5.6): `announce_held` announces it within 5 s, or
        // within a second of its due time. A recall now would supersede it (NEW-C2-01), so the
        // TV would hear a recall without the first call. An undone later step and its undo
        // event do not count (BUILD_SPEC 20 OA-10 (a)): after "Tandai Diambil" and its
        // "Urungkan" the held "Tandai Siap" is again the step the recall waits for.
        tx.rollback().await?;
        return Ok(TransitionResult {
            applied: false,
            ticket: view,
        });
    }
    if let Err(retry_after_s) = s.limiter.check(Bucket::Announce, row.id.as_str(), now) {
        tx.rollback().await?;
        return Err(AppError::too_many(ErrorCode::AnnounceTooSoon, retry_after_s).for_staff());
    }
    let mut u = OrderUpdate::to(OrderStatus::Ready);
    u.last_called_at = Patch::Set(now);
    repo::orders::set_status(
        &mut tx,
        &row.outlet_id,
        &row.id,
        OrderStatus::Ready,
        &u,
        now,
    )
    .await?;
    let transition_id = repo::order_events::insert(
        &mut tx,
        &NewStatusEvent {
            organization_id: row.organization_id.clone(),
            outlet_id: row.outlet_id.clone(),
            order_id: row.id.clone(),
            from_status: OrderStatus::Ready,
            to_status: OrderStatus::Ready,
            kind: TransitionKind::Announce,
            staff_id: Some(who.staff_id.clone()),
            at: now,
            announce_at: now,
            announced_at: Some(now),
        },
    )
    .await?;
    // 3.4.1: every applied transition, the recall included, appends `order.transition` (who
    // recalled the order and when, in the hash-chained log; 06 SEC-35, SEC-78)
    let mut e = audit_entry(
        &row.organization_id,
        Some(&row.outlet_id),
        now,
        (ActorKind::Staff, Some(&who.staff_id)),
        "order.transition",
        ("order", Some(row.id.to_string())),
    );
    e.after = Some(serde_json::json!({
        "kind": TransitionKind::Announce, "from": OrderStatus::Ready, "to": OrderStatus::Ready,
    }));
    repo::audit::append(&mut tx, &e).await?;
    let (_, view) = ticket_in_tx(&mut tx, who, order).await?;
    tx.commit().await?;
    s.hub.publish(
        &row.outlet_id,
        now,
        DomainEvent::OrderAnnounced {
            order_id: row.id.clone(),
            transition_id,
        },
    );
    s.hub.publish(
        &row.outlet_id,
        now,
        DomainEvent::PublicOrderChanged {
            order_id: row.id.clone(),
            change: PublicChange::Recalled,
        },
    );
    Ok(TransitionResult {
        applied: true,
        ticket: view,
    })
}

/// `POST /api/staff/menu-items/{id}/availability` ("Ada" / "Habis"); idempotent by value.
pub async fn set_item_availability(
    s: &AppState,
    who: &StaffSession,
    item: &MenuItemId,
    available: bool,
) -> Result<AvailabilityItem, AppError> {
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let row = repo::menu::get_item(&mut *tx, &who.outlet_id, item)
        .await?
        .filter(|m| m.archived_at.is_none())
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    if row.is_available == available {
        let view = availability_of(&mut tx, &who.outlet_id, item).await?;
        tx.rollback().await?;
        return Ok(view);
    }
    repo::menu::set_item_available(&mut *tx, &who.outlet_id, item, available, now).await?;
    let mut e = audit_entry(
        &who.organization_id,
        Some(&who.outlet_id),
        now,
        (ActorKind::Staff, Some(&who.staff_id)),
        "menu.availability_changed",
        ("menu_item", Some(item.to_string())),
    );
    e.before = Some(serde_json::json!({ "available": row.is_available }));
    e.after = Some(serde_json::json!({ "available": available }));
    repo::audit::append(&mut tx, &e).await?;
    let view = availability_of(&mut tx, &who.outlet_id, item).await?;
    tx.commit().await?;
    s.hub.publish(
        &who.outlet_id,
        now,
        DomainEvent::ItemAvailability {
            item_id: item.clone(),
            available,
            by: Some(who.staff_id.clone()),
        },
    );
    Ok(view)
}

/// `POST /api/staff/options/{id}/availability`.
pub async fn set_option_availability(
    s: &AppState,
    who: &StaffSession,
    option: &OptionId,
    available: bool,
) -> Result<AvailabilityOption, AppError> {
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let row = repo::menu::get_option(&mut *tx, &who.outlet_id, option)
        .await?
        .filter(|o| o.archived_at.is_none())
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    let group_name = repo::menu::get_option_group(&mut *tx, &who.outlet_id, &row.group_id)
        .await?
        .map(|g| g.name)
        .unwrap_or_default();
    let view = AvailabilityOption {
        option_id: row.id.clone(),
        group_name,
        name: row.name.clone(),
        available,
    };
    if row.is_available == available {
        tx.rollback().await?;
        return Ok(view);
    }
    repo::menu::set_option_available(&mut *tx, &who.outlet_id, option, available, now).await?;
    let mut e = audit_entry(
        &who.organization_id,
        Some(&who.outlet_id),
        now,
        (ActorKind::Staff, Some(&who.staff_id)),
        "menu.availability_changed",
        ("option", Some(option.to_string())),
    );
    e.before = Some(serde_json::json!({ "available": row.is_available }));
    e.after = Some(serde_json::json!({ "available": available }));
    repo::audit::append(&mut tx, &e).await?;
    tx.commit().await?;
    s.hub.publish(
        &who.outlet_id,
        now,
        DomainEvent::OptionAvailability {
            option_id: option.clone(),
            available,
            by: Some(who.staff_id.clone()),
        },
    );
    Ok(view)
}

/// The availability row of one item after a change.
async fn availability_of(
    conn: &mut SqliteConnection,
    outlet: &OutletId,
    item: &MenuItemId,
) -> Result<AvailabilityItem, AppError> {
    let rows = repo::menu::snapshot_rows(conn, outlet).await?;
    let m = rows
        .items
        .iter()
        .find(|m| &m.id == item)
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    let category = rows
        .categories
        .iter()
        .find(|c| c.id == m.category_id)
        .map(|c| c.name.as_str())
        .unwrap_or_default();
    Ok(availability_item(&rows, m, category))
}
