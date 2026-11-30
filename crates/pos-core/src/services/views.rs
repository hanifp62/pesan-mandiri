//! View builders shared by the services: staff order views, bill views, outlet state and
//! opening hours. Reads only; callers pass a connection (the transaction's, after its
//! writes, or a reader).

use std::collections::{HashMap, HashSet};

use sqlx::SqliteConnection;

use super::{order_line, outlet_brief, qris_available, upload_url};
use crate::api::{
    BillDetail, BillLine, BillListItem, CashConfirmed, OpeningHours, OutletPublic, StaffOrderView,
    TransitionView,
};
use crate::codes::display_bill_code;
use crate::domain::limits::UNDO_WINDOW_MS;
use crate::domain::{
    AttemptStatus, OrderStatus, OutletId, PaymentMethod, PaymentStatus, PublicProjection, StaffId,
    TransitionKind, public_projection,
};
use crate::error::AppError;
use crate::repo::{self, OrderRow, OrderStatusEventRow, OutletRow};
use crate::state::AppState;

/// Display names of an outlet's staff (for `by_name` fields; staff screens only).
pub(crate) async fn staff_names(
    conn: &mut SqliteConnection,
    outlet: &OutletId,
) -> Result<HashMap<StaffId, String>, AppError> {
    Ok(repo::staff::list(&mut *conn, outlet)
        .await?
        .into_iter()
        .map(|s| (s.id, s.display_name))
        .collect())
}

/// The public projection of one order (3.4.6 rule 4 over its held run; BUILD_SPEC 20 OA-08 (a)
/// and OA-10 (a); RT-01): what the customer snapshot and stream, the status batch and the TV
/// snapshot show. Staff views always use the real status and times.
pub(crate) async fn public_projection_of(
    conn: &mut SqliteConnection,
    order: &OrderRow,
) -> Result<PublicProjection, AppError> {
    let run = repo::order_events::held_run_for_order(&mut *conn, &order.id).await?;
    let steps: Vec<_> = run.iter().map(OrderStatusEventRow::latest_step).collect();
    Ok(public_projection(order.status, &steps))
}

/// The name of an optional staff id.
pub(crate) fn name_of(names: &HashMap<StaffId, String>, id: Option<&StaffId>) -> Option<String> {
    id.and_then(|id| names.get(id).cloned())
}

/// A status event as the board shows it.
pub(crate) fn transition_view(
    ev: &OrderStatusEventRow,
    names: &HashMap<StaffId, String>,
) -> TransitionView {
    TransitionView {
        transition_id: ev.id,
        from: ev.from_status,
        to: ev.to_status,
        kind: ev.kind,
        at: ev.at,
        by_name: name_of(names, ev.staff_id.as_ref()),
        undo_until: (ev.kind == TransitionKind::Forward && ev.undone_at.is_none())
            .then_some(ev.at + UNDO_WINDOW_MS),
    }
}

/// One order as staff see it (real status, nickname included: staff screens only).
pub(crate) async fn staff_view(
    conn: &mut SqliteConnection,
    order: &OrderRow,
    names: &HashMap<StaffId, String>,
) -> Result<StaffOrderView, AppError> {
    let lines = repo::orders::get_lines(conn, &order.id).await?;
    let latest = repo::order_events::latest_for_order(&mut *conn, &order.id).await?;
    Ok(StaffOrderView {
        order_id: order.id.clone(),
        public_token: order.public_token.clone(),
        version: order.version,
        queue_code: order.queue_code.clone(),
        bill_code: order.bill_code.clone(),
        status: order.status,
        payment_status: order.payment_status,
        payment_method: order.payment_method,
        channel: order.channel,
        service_mode: order.service_mode,
        table_label: order.table_label.clone(),
        nickname: order.nickname.clone(),
        items: lines.iter().map(order_line).collect(),
        total: order.total,
        item_count: order.item_count,
        created_at: order.created_at,
        paid_at: order.paid_at,
        preparing_at: order.preparing_at,
        ready_at: order.ready_at,
        completed_at: order.completed_at,
        last_called_at: order.last_called_at,
        payment_expires_at: order.payment_expires_at,
        last_transition: latest.as_ref().map(|e| transition_view(e, names)),
    })
}

/// A cash bill in the cashier list (`bill_code` is set for every pending cash order).
pub(crate) fn bill_list_item(order: &OrderRow) -> BillListItem {
    let code = order.bill_code.clone().unwrap_or_default();
    BillListItem {
        order_id: order.id.clone(),
        display_code: display_bill_code(&code),
        bill_code: code,
        total: order.total,
        service_mode: order.service_mode,
        table_label: order.table_label.clone(),
        nickname: order.nickname.clone(),
        item_count: order.item_count,
        channel: order.channel,
        created_at: order.created_at,
        expires_at: order.payment_expires_at.unwrap_or(order.created_at),
    }
}

/// A bill in any status with the current availability of its items (03 S2.5).
pub(crate) async fn bill_detail(
    conn: &mut SqliteConnection,
    order: &OrderRow,
    now: i64,
) -> Result<BillDetail, AppError> {
    let lines = repo::orders::get_lines(conn, &order.id).await?;
    let unavailable = unavailable_line_items(conn, order, &lines).await?;
    let names = staff_names(conn, &order.outlet_id).await?;
    let paid_payment = match order.payment_status {
        PaymentStatus::Paid | PaymentStatus::Refunded => {
            repo::payments::latest_for_order(&mut *conn, &order.id)
                .await?
                .filter(|p| matches!(p.status, AttemptStatus::Paid | AttemptStatus::Refunded))
        }
        PaymentStatus::Unpaid
        | PaymentStatus::Pending
        | PaymentStatus::Expired
        | PaymentStatus::Failed => None,
    };
    let paid = order.paid_at.is_some();
    let code = order.bill_code.clone().unwrap_or_default();
    let replacement = match &order.replaced_by_order_id {
        Some(id) => repo::orders::get_in_outlet(&mut *conn, &order.outlet_id, id).await?,
        None => None,
    };
    let can_recreate = order.status == OrderStatus::Cancelled
        && order.cancel_reason == Some(crate::domain::CancelReason::Expired)
        && order.payment_method == PaymentMethod::Cash
        && order.replaced_by_order_id.is_none();
    Ok(BillDetail {
        order_id: order.id.clone(),
        display_code: display_bill_code(&code),
        bill_code: code,
        status: order.status,
        payment_status: order.payment_status,
        service_mode: order.service_mode,
        table_label: order.table_label.clone(),
        nickname: order.nickname.clone(),
        channel: order.channel,
        items: lines
            .iter()
            .enumerate()
            .map(|(i, rows)| BillLine {
                line: order_line(rows),
                available_now: !unavailable.contains(&i),
            })
            .collect(),
        subtotal: order.subtotal,
        tax_bp: order.tax_rate_bp,
        tax_amount: order.tax_amount,
        service_bp: order.service_rate_bp,
        service_amount: order.service_amount,
        total: order.total,
        created_at: order.created_at,
        expires_at: order.payment_expires_at,
        paid_at: order.paid_at,
        paid_method: paid_payment.as_ref().map(|p| p.method),
        confirmed_by_name: name_of(&names, order.paid_confirmed_by_staff_id.as_ref()),
        queue_code: order.queue_code.clone(),
        cancelled_at: order.cancelled_at,
        cancel_reason: order.cancel_reason,
        version: order.version,
        public_token: paid.then(|| order.public_token.clone()),
        server_now: now,
        can_recreate,
        replaced_by_display_code: replacement
            .and_then(|r| r.bill_code.or(r.queue_code))
            .map(|c| {
                if c.contains('-') {
                    c
                } else {
                    display_bill_code(&c)
                }
            }),
    })
}

/// Indexes of lines whose item or an option is sold out or removed now.
pub(crate) async fn unavailable_line_items(
    conn: &mut SqliteConnection,
    order: &OrderRow,
    lines: &[repo::OrderLineRows],
) -> Result<HashSet<usize>, AppError> {
    let item_ids: Vec<String> = lines
        .iter()
        .filter_map(|(i, _)| i.menu_item_id.as_ref().map(ToString::to_string))
        .collect();
    let option_ids: Vec<String> = lines
        .iter()
        .flat_map(|(_, opts)| opts.iter().filter_map(|o| o.option_id.as_ref()))
        .map(ToString::to_string)
        .collect();
    let items =
        repo::menu::items_by_ids(&mut *conn, &order.outlet_id, &repo::json_list(&item_ids)).await?;
    let options =
        repo::menu::options_by_ids(&mut *conn, &order.outlet_id, &repo::json_list(&option_ids))
            .await?;
    let mut out = HashSet::new();
    for (i, (item, opts)) in lines.iter().enumerate() {
        let item_ok = item.menu_item_id.as_ref().is_some_and(|id| {
            items
                .iter()
                .any(|m| &m.id == id && m.is_available && m.archived_at.is_none())
        });
        let options_ok = opts.iter().all(|o| {
            o.option_id.as_ref().is_some_and(|id| {
                options
                    .iter()
                    .any(|x| &x.id == id && x.is_available && x.archived_at.is_none())
            })
        });
        if !(item_ok && options_ok) {
            out.insert(i);
        }
    }
    Ok(out)
}

/// `"{POS_PUBLIC_BASE_URL}{path}"` (absolute links printed or shown as QR codes).
pub(crate) fn absolute_url(s: &AppState, path: &str) -> String {
    format!(
        "{}{path}",
        s.config.public_base_url.as_str().trim_end_matches('/')
    )
}

/// The cash result of a paid cash order (also the replay body of confirm-cash): receipt and
/// tracking links are absolute (5.2) because the cashier prints them as QR codes.
pub(crate) fn cash_confirmed(s: &AppState, order: &OrderRow) -> Result<CashConfirmed, AppError> {
    let missing = || AppError::internal("paid cash order without payment fields");
    let received = order.cash_received.ok_or_else(missing)?;
    Ok(CashConfirmed {
        order_id: order.id.clone(),
        queue_code: order.queue_code.clone().ok_or_else(missing)?,
        queue_no: order.queue_no.ok_or_else(missing)?,
        paid_at: order.paid_at.ok_or_else(missing)?,
        total: order.total,
        amount_received: received,
        change_due: order.change_due.unwrap_or(received - order.total),
        receipt_url: absolute_url(s, &format!("/r/{}", order.public_token)),
        tracking_url: absolute_url(s, &format!("/pesanan/{}", order.public_token)),
    })
}

/// Weekly opening hours of an outlet as `HH:MM` intervals.
pub(crate) async fn opening_hours(
    conn: &mut SqliteConnection,
    outlet: &OutletId,
) -> Result<Vec<OpeningHours>, AppError> {
    let rows = repo::outlets::opening_hours(&mut *conn, outlet).await?;
    Ok(rows
        .iter()
        .map(|r| OpeningHours {
            weekday: u8::try_from(r.weekday).unwrap_or(1),
            open: crate::time::format_hhmm(u16::try_from(r.open_minute).unwrap_or(0)),
            close: crate::time::format_hhmm(u16::try_from(r.close_minute).unwrap_or(0)),
        })
        .collect())
}

/// Effective pause: paused with no end, or with an end still in the future.
pub(crate) fn pause_state(o: &OutletRow, now: i64) -> (bool, Option<i64>) {
    let paused = o.ordering_paused && o.ordering_paused_until.is_none_or(|u| u > now);
    (
        paused,
        if paused {
            o.ordering_paused_until
        } else {
            None
        },
    )
}

/// Public outlet state for the menu and the menu stream.
pub(crate) fn outlet_public(
    s: &AppState,
    o: &OutletRow,
    hours: Vec<OpeningHours>,
    now: i64,
) -> OutletPublic {
    let (paused, until) = pause_state(o, now);
    OutletPublic {
        brief: outlet_brief(s, o),
        brand_action: o.brand_action_color.clone(),
        is_open: crate::time::is_open(&hours, now, o.utc_offset_minutes),
        next_open_at: crate::time::next_open_at(&hours, now, o.utc_offset_minutes),
        opening_hours: hours,
        ordering_paused: paused,
        paused_until: until,
        qris_enabled: o.qris_enabled,
        qris_available: qris_available(s, o),
        cash_enabled: true,
        tax_rate_bp: o.tax_rate_bp,
        service_rate_bp: o.service_rate_bp,
        qris_merchant_name: o.qris_merchant_name.clone(),
        collect_nickname: o.collect_nickname,
        max_order_total: o.max_order_total,
    }
}

/// Photo URLs of a menu item (`(detail, thumb)`).
pub(crate) fn photo_urls(item: &repo::MenuItemRow) -> (Option<String>, Option<String>) {
    (
        item.photo_path.as_deref().map(upload_url),
        item.photo_thumb_path.as_deref().map(upload_url),
    )
}

/// `true` for an unpaid cash bill (pending, cash, with a bill code).
pub(crate) fn is_cash_bill(order: &OrderRow) -> bool {
    order.status == OrderStatus::PendingPayment
        && order.payment_method == PaymentMethod::Cash
        && order.bill_code.is_some()
}
