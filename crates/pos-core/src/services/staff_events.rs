//! The staff SSE stream (6.4 staff table; 06 SEC-58, SEC-59). C = owner, manager, cashier;
//! K = every role; M = owner, manager. Payloads for K never contain money: tickets are 5.2
//! `KitchenTicket`s (no amounts, no token, no bill code; the nickname only when the outlet
//! shows it). On every 15 s tick and on `SessionRevoked` (this staff member or everyone) the
//! session is re-read; revoked, expired or idle-locked sends `session.ended` with the reason and
//! closes the stream (6.5 rule 3). A session that cannot be re-read even after one retry closes
//! the stream too (fail closed; the client reconnects through the session extractor).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::response::Response;
use axum::response::sse::Event;

use super::kitchen::ticket_of;
use super::views::{bill_list_item, is_cash_bill, name_of, staff_names, staff_view};
use crate::api::RefundReason;
use crate::auth::StaffSession;
use crate::domain::limits::{SESSION_IDLE_MS, UNDO_WINDOW_MS};
use crate::domain::{
    CancelReason, Channel, OrderId, OrderStatus, OutletId, PaymentMethod, Role, StaffId,
    TransitionKind,
};
use crate::error::AppError;
use crate::realtime::{
    DomainEvent, Envelope, SseInput, SseOutput, SseScope, json_event, ping_event, send_or_skip,
    sse_response, staff_events as names, stream_response,
};
use crate::repo::{self, OrderRow};
use crate::state::AppState;

/// `GET /api/staff/events` (6.4; retry 3000 ms; any role). The stream counts against
/// [`SseLimits`](crate::realtime::SseLimits) with `client_ip` (300 per IP, 1000 in total).
pub async fn staff_events(
    s: &AppState,
    who: &StaffSession,
    client_ip: std::net::IpAddr,
) -> Result<Response, AppError> {
    let permit = s.sse.acquire(client_ip, SseScope::Staff)?;
    let known: HashSet<OrderId> = repo::orders::list_pending_cash(s.db.read(), &who.outlet_id)
        .await?
        .into_iter()
        .map(|o| o.id)
        .collect();
    let ctx = Arc::new(StaffStream {
        state: s.clone(),
        token_hash: who.token_hash.clone(),
        staff_id: who.staff_id.clone(),
        outlet: who.outlet_id.clone(),
        role: who.role,
        known_bills: Mutex::new(known),
    });
    let sse = sse_response(
        &s.hub,
        s.shutdown.clone(),
        permit,
        Duration::from_millis(3000),
        serde_json::json!({ "server_time_ms": s.now_ms() }),
        move |input| {
            let ctx = Arc::clone(&ctx);
            async move { ctx.map(input).await }
        },
    );
    Ok(stream_response(sse))
}

/// Why a staff stream ends (`session.ended.reason`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ended {
    Revoked,
    Expired,
    Locked,
}

impl Ended {
    fn as_str(self) -> &'static str {
        match self {
            Self::Revoked => "revoked",
            Self::Expired => "expired",
            Self::Locked => "locked",
        }
    }
}

struct StaffStream {
    state: AppState,
    token_hash: String,
    staff_id: StaffId,
    outlet: OutletId,
    role: Role,
    /// Customer cash bills this stream knows as open: loaded when the stream starts, updated
    /// by `cash_bill.created` and `cash_bill.closed`, so a cash to QRIS switch can be told apart
    /// from any other payment change.
    known_bills: Mutex<HashSet<OrderId>>,
}

fn ev(name: &'static str, data: &serde_json::Value) -> Option<Event> {
    json_event(name, data)
}

impl StaffStream {
    /// C: owner, manager, cashier (money payloads).
    fn cashier_role(&self) -> bool {
        match self.role {
            Role::Owner | Role::Manager | Role::Cashier => true,
            Role::Kitchen => false,
        }
    }

    /// M: owner, manager.
    fn manager_role(&self) -> bool {
        match self.role {
            Role::Owner | Role::Manager => true,
            Role::Cashier | Role::Kitchen => false,
        }
    }

    fn known(&self) -> std::sync::MutexGuard<'_, HashSet<OrderId>> {
        self.known_bills
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The session as the extractor would judge it now: `Ok(None)` while it is usable.
    async fn session_end(&self) -> Result<Option<Ended>, sqlx::Error> {
        let now = self.state.now_ms();
        let found = repo::sessions::get_live(self.state.db.read(), &self.token_hash).await?;
        Ok(match found {
            None => Some(Ended::Revoked),
            Some((_, staff)) if staff.id != self.staff_id || staff.role != self.role => {
                Some(Ended::Revoked)
            }
            Some((session, _)) if session.absolute_expires_at <= now => Some(Ended::Expired),
            Some((session, staff))
                if staff.role.idle_locks() && now - session.last_seen_at > SESSION_IDLE_MS =>
            {
                Some(Ended::Locked)
            }
            Some(_) => None,
        })
    }

    /// Re-reads the session (one retry on a database error, then fail closed).
    async fn recheck(&self, ok: SseOutput) -> SseOutput {
        let state = match self.session_end().await {
            Ok(state) => Ok(state),
            Err(_) => self.session_end().await,
        };
        match state {
            Ok(None) => ok,
            Ok(Some(reason)) => match ev(
                names::SESSION_ENDED,
                &serde_json::json!({ "reason": reason.as_str() }),
            ) {
                Some(e) => SseOutput::SendAndClose(e),
                None => SseOutput::Close,
            },
            Err(e) => {
                tracing::warn!(
                    event = "staff_stream_check_failed",
                    error = %e,
                    "staff stream session check failed; closing"
                );
                SseOutput::Close
            }
        }
    }

    async fn order(&self, id: &OrderId) -> Option<OrderRow> {
        repo::orders::get_in_outlet(self.state.db.read(), &self.outlet, id)
            .await
            .ok()
            .flatten()
    }

    async fn names(&self) -> HashMap<StaffId, String> {
        match self.state.db.read().acquire().await {
            Ok(mut conn) => staff_names(&mut conn, &self.outlet)
                .await
                .unwrap_or_default(),
            Err(_) => HashMap::new(),
        }
    }

    /// The kitchen ticket of `row` (no money, nickname per the outlet setting).
    async fn ticket(
        &self,
        row: &OrderRow,
        names: &HashMap<StaffId, String>,
    ) -> Option<crate::api::KitchenTicket> {
        let mut conn = self.state.db.read().acquire().await.ok()?;
        let show = repo::outlets::get_by_id(&mut *conn, &self.outlet)
            .await
            .ok()
            .flatten()
            .is_some_and(|o| o.kitchen_show_nickname);
        ticket_of(&mut conn, row, names, show).await.ok().flatten()
    }

    async fn map(&self, input: SseInput) -> SseOutput {
        let env = match input {
            SseInput::Tick => {
                let ping = send_or_skip(ping_event(self.state.now_ms()));
                return self.recheck(ping).await;
            }
            SseInput::Event(env) => env,
        };
        if env.outlet_id != self.outlet {
            return SseOutput::Skip;
        }
        if let DomainEvent::SessionRevoked { staff_id } = &env.event {
            if staff_id.as_ref().is_none_or(|id| *id == self.staff_id) {
                return self.recheck(SseOutput::Skip).await;
            }
            return SseOutput::Skip;
        }
        let events: Vec<Event> = self.messages(&env).await.into_iter().flatten().collect();
        match events.len() {
            0 => SseOutput::Skip,
            1 => events
                .into_iter()
                .next()
                .map_or(SseOutput::Skip, SseOutput::Send),
            _ => SseOutput::SendMany(events),
        }
    }

    async fn messages(&self, env: &Envelope) -> Vec<Option<Event>> {
        let cashier = self.cashier_role();
        match &env.event {
            DomainEvent::OrderCreated { order_id } => {
                if !cashier {
                    return Vec::new();
                }
                match self.order(order_id).await {
                    Some(row) if is_cash_bill(&row) => {
                        self.known().insert(row.id.clone());
                        vec![json_event(names::CASH_BILL_CREATED, &bill_list_item(&row))]
                    }
                    _ => Vec::new(),
                }
            }
            DomainEvent::OrderPaid { order_id } => {
                let Some(row) = self.order(order_id).await else {
                    return Vec::new();
                };
                let staff = self.names().await;
                let Some(ticket) = self.ticket(&row, &staff).await else {
                    return Vec::new();
                };
                let mut data =
                    serde_json::json!({ "ticket": ticket, "method": row.payment_method });
                if cashier
                    && let Ok(mut conn) = self.state.db.read().acquire().await
                    && let Ok(view) = staff_view(&mut conn, &row, &staff).await
                    && let Some(obj) = data.as_object_mut()
                {
                    obj.insert(
                        "order".to_owned(),
                        serde_json::to_value(view).unwrap_or_default(),
                    );
                }
                let mut out = vec![ev(names::ORDER_PAID, &data)];
                let was_bill = self.known().remove(&row.id);
                if cashier && (was_bill || is_customer_bill(&row)) {
                    // C-11: a cash confirmation, or a QRIS settlement that closed the bill (7.3
                    // step 3; then `bill_code` and `by_name` are null)
                    let by_cash = row.paid_confirmed_by_staff_id.is_some();
                    out.push(ev(
                        names::CASH_BILL_CLOSED,
                        &serde_json::json!({
                            "order_id": row.id, "bill_code": row.bill_code.filter(|_| by_cash),
                            "reason": "paid", "at": row.paid_at,
                            "by_name": name_of(&staff, row.paid_confirmed_by_staff_id.as_ref()),
                            "queue_code": row.queue_code,
                        }),
                    ));
                }
                out
            }
            DomainEvent::BillReplaced {
                old_order_id,
                new_order_id,
            } => {
                if !cashier {
                    return Vec::new();
                }
                self.known().remove(old_order_id);
                let bill_code = self.order(old_order_id).await.and_then(|o| o.bill_code);
                vec![ev(
                    names::CASH_BILL_CLOSED,
                    &serde_json::json!({
                        "order_id": old_order_id, "bill_code": bill_code, "reason": "replaced",
                        "at": env.at_ms, "by_name": serde_json::Value::Null,
                        "queue_code": serde_json::Value::Null,
                        "replaced_by_order_id": new_order_id,
                    }),
                )]
            }
            DomainEvent::OrderStepped {
                order_id,
                transition_id,
            } => {
                let Some(row) = self.order(order_id).await else {
                    return Vec::new();
                };
                let step = repo::order_events::get(self.state.db.read(), *transition_id)
                    .await
                    .ok()
                    .flatten();
                let Some(step) = step else { return Vec::new() };
                let staff = self.names().await;
                let Some(ticket) = self.ticket(&row, &staff).await else {
                    return Vec::new();
                };
                vec![ev(
                    names::ORDER_STATUS_CHANGED,
                    &serde_json::json!({
                        "order_id": row.id, "queue_code": row.queue_code, "from": step.from_status,
                        "to": step.to_status, "kind": step.kind, "at": step.at,
                        "by_name": name_of(&staff, step.staff_id.as_ref()),
                        "transition_id": step.id,
                        "undo_until": (step.kind == TransitionKind::Forward)
                            .then_some(step.at + UNDO_WINDOW_MS),
                        "ticket": ticket,
                    }),
                )]
            }
            DomainEvent::OrderStepUndone {
                order_id,
                transition_id,
            } => {
                let Some(row) = self.order(order_id).await else {
                    return Vec::new();
                };
                let staff = self.names().await;
                let Some(ticket) = self.ticket(&row, &staff).await else {
                    return Vec::new();
                };
                vec![ev(
                    names::ORDER_TRANSITION_UNDONE,
                    &serde_json::json!({
                        "order_id": row.id, "transition_id": transition_id,
                        "restored_status": row.status, "ticket": ticket,
                    }),
                )]
            }
            DomainEvent::OrderAnnounced {
                order_id,
                transition_id,
            } => {
                let Some(row) = self.order(order_id).await else {
                    return Vec::new();
                };
                let step = repo::order_events::get(self.state.db.read(), *transition_id)
                    .await
                    .ok()
                    .flatten();
                let staff = self.names().await;
                vec![ev(
                    names::ORDER_ANNOUNCED,
                    &serde_json::json!({
                        "order_id": row.id, "queue_code": row.queue_code,
                        "at": step.as_ref().map(|e| e.at),
                        "by_name": name_of(&staff, step.as_ref().and_then(|e| e.staff_id.as_ref())),
                    }),
                )]
            }
            DomainEvent::OrderCancelled { order_id, reason } => {
                if !cashier {
                    return Vec::new();
                }
                let Some(row) = self.order(order_id).await else {
                    return Vec::new();
                };
                self.known().remove(&row.id);
                let staff = self.names().await;
                let label = match reason {
                    CancelReason::Expired => "expired",
                    CancelReason::Customer | CancelReason::Cashier => "cancelled",
                };
                let data = serde_json::json!({
                    "order_id": row.id, "bill_code": row.bill_code, "reason": label,
                    "at": row.cancelled_at,
                    "by_name": name_of(&staff, row.cancelled_by_staff_id.as_ref()),
                    "queue_code": serde_json::Value::Null,
                });
                let mut out = vec![if is_customer_bill(&row) {
                    ev(names::CASH_BILL_CLOSED, &data)
                } else {
                    ev(names::ORDER_CANCELLED, &data)
                }];
                if *reason == CancelReason::Expired && row.payment_method == PaymentMethod::Qris {
                    out.push(ev(
                        names::ORDER_PAYMENT_EXPIRED,
                        &serde_json::json!({ "order_id": row.id }),
                    ));
                }
                out
            }
            DomainEvent::OrderVoided { order_id } => {
                let Some(row) = self.order(order_id).await else {
                    return Vec::new();
                };
                let staff = self.names().await;
                let initiator = repo::order_events::latest_for_order(self.state.db.read(), &row.id)
                    .await
                    .ok()
                    .flatten()
                    .and_then(|e| e.staff_id);
                let ticket = self.ticket(&row, &staff).await;
                vec![ev(
                    names::ORDER_VOIDED,
                    &serde_json::json!({
                        "order_id": row.id, "queue_code": row.queue_code, "at": row.voided_at,
                        "by_name": name_of(&staff, initiator.as_ref()), "reason": row.void_reason,
                        "ticket": ticket,
                    }),
                )]
            }
            DomainEvent::PaymentChanged { order_id } => {
                if !cashier {
                    return Vec::new();
                }
                let Some(row) = self.order(order_id).await else {
                    return Vec::new();
                };
                let mut out = vec![ev(
                    names::PAYMENT_CHANGED,
                    &serde_json::json!({
                        "order_id": row.id, "payment_status": row.payment_status,
                        "payment_method": row.payment_method, "expires_at": row.payment_expires_at,
                    }),
                )];
                let open_bill = is_cash_bill(&row);
                let was_bill = self.known().contains(&row.id);
                if was_bill
                    && !open_bill
                    && row.status == OrderStatus::PendingPayment
                    && row.payment_method == PaymentMethod::Qris
                {
                    // the customer switched this cash bill to QRIS: it leaves the bill list
                    self.known().remove(&row.id);
                    out.push(ev(
                        names::CASH_BILL_CLOSED,
                        &serde_json::json!({
                            "order_id": row.id, "bill_code": serde_json::Value::Null,
                            "reason": "switched", "at": env.at_ms,
                            "by_name": serde_json::Value::Null,
                            "queue_code": serde_json::Value::Null,
                        }),
                    ));
                } else if open_bill && !was_bill {
                    // a QRIS order switched to cash: a new bill to look up at the counter
                    self.known().insert(row.id.clone());
                    out.push(json_event(names::CASH_BILL_CREATED, &bill_list_item(&row)));
                }
                out
            }
            DomainEvent::PaymentNeedsRefund {
                order_id,
                payment_id,
                reason,
            } => {
                if !cashier {
                    return Vec::new();
                }
                let row = self.order(order_id).await;
                let payment = repo::payments::get(self.state.db.read(), payment_id)
                    .await
                    .ok()
                    .flatten()
                    .filter(|p| p.outlet_id == self.outlet);
                let Some(payment) = payment else {
                    return Vec::new();
                };
                let staff = self.names().await;
                let mut out = vec![json_event(
                    names::PAYMENT_NEEDS_REFUND,
                    &super::refunds::refund_row(&payment, row.as_ref(), &staff),
                )];
                if let (RefundReason::LatePayment | RefundReason::DoublePayment, Some(order)) =
                    (reason, row.as_ref())
                {
                    out.push(json_event(
                        names::ALERT_CREATED,
                        &super::alerts::alert_of(&payment, order),
                    ));
                }
                out
            }
            DomainEvent::PaymentRefunded {
                order_id,
                payment_id,
            } => {
                if !cashier {
                    return Vec::new();
                }
                let payment = repo::payments::get(self.state.db.read(), payment_id)
                    .await
                    .ok()
                    .flatten()
                    .filter(|p| p.outlet_id == self.outlet);
                let staff = self.names().await;
                vec![ev(
                    names::PAYMENT_REFUNDED,
                    &serde_json::json!({
                        "payment_id": payment_id, "order_id": order_id,
                        "at": payment.as_ref().and_then(|p| p.refunded_at),
                        "by_name": name_of(
                            &staff,
                            payment.as_ref().and_then(|p| p.refunded_by_staff_id.as_ref()),
                        ),
                    }),
                )]
            }
            DomainEvent::ItemAvailability {
                item_id,
                available,
                by,
            } => {
                let staff = self.names().await;
                vec![ev(
                    names::MENU_AVAILABILITY_CHANGED,
                    &serde_json::json!({
                        "item_id": item_id, "option_id": serde_json::Value::Null,
                        "available": available, "at": env.at_ms,
                        "by_name": name_of(&staff, by.as_ref()),
                    }),
                )]
            }
            DomainEvent::OptionAvailability {
                option_id,
                available,
                by,
            } => {
                let staff = self.names().await;
                vec![ev(
                    names::MENU_AVAILABILITY_CHANGED,
                    &serde_json::json!({
                        "item_id": serde_json::Value::Null, "option_id": option_id,
                        "available": available, "at": env.at_ms,
                        "by_name": name_of(&staff, by.as_ref()),
                    }),
                )]
            }
            DomainEvent::MenuChanged { kind, id } => vec![ev(
                names::MENU_CHANGED,
                &serde_json::json!({ "kind": kind, "id": id }),
            )],
            DomainEvent::TableChanged { table_id } => {
                if !self.manager_role() {
                    return Vec::new();
                }
                vec![ev(
                    names::TABLE_CHANGED,
                    &serde_json::json!({ "table_id": table_id }),
                )]
            }
            DomainEvent::OutletChanged { keys } => vec![ev(
                names::SETTINGS_CHANGED,
                &serde_json::json!({ "keys": keys }),
            )],
            DomainEvent::BusinessDayChanged { business_date } => vec![ev(
                names::BUSINESS_DAY_CHANGED,
                &serde_json::json!({ "business_date": business_date }),
            )],
            DomainEvent::PublicOrderChanged { .. }
            | DomainEvent::SessionRevoked { .. }
            | DomainEvent::TvTest => Vec::new(),
        }
    }
}

/// A customer cash bill (it carries a bill code; counter orders never do), in any status.
fn is_customer_bill(row: &OrderRow) -> bool {
    row.bill_code.is_some()
        && row.payment_method == PaymentMethod::Cash
        && row.channel != Channel::Cashier
}
