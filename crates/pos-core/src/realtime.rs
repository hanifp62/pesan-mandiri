//! One broadcast channel of thin domain events; each SSE endpoint maps them to its own
//! sanitized payload per audience (6.1 to 6.4; 06 SEC-58 to SEC-60).
//!
//! Publishing rule (6.1): services publish **after** `commit()`. Immediate kinds publish their
//! specific event **and** `PublicOrderChanged`; held forward steps publish `OrderStepped` now and
//! `PublicOrderChanged` later from `jobs::announce_held` (3.4.6).
//!
//! Every stream is built on [`sse_response`] (6.2, proven as P6) and wrapped by
//! [`stream_response`] (6.4 headers): first `hello` `{boot_id, seq, server_time_ms}` with
//! `retry`, `ping` `{server_time_ms}` on every 15 s tick (TV clients treat it as 04's `tv.ping`),
//! the keep-alive comment `: ka`, `resync` `{reason, missed}` on lag, and `id: <seq>` on every
//! domain-derived event. Each stream holds one [`SsePermit`] of [`SseLimits`] (6.3) until its
//! body is dropped. The mappers live next to the services that build their payloads
//! (`ordering::order_events`, `menu_query::menu_events`, `staff_events::staff_events`,
//! `tv::tv_events`) and filter the outlet themselves.

use std::convert::Infallible;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use axum::http::{HeaderValue, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures::StreamExt;
use futures::stream;
use serde::Serialize;
use tokio::sync::{broadcast, watch};

use crate::api::RefundReason;
use crate::domain::{
    CancelReason, MenuChangeKind, MenuItemId, OptionId, OrderId, OutletId, PaymentId, PublicChange,
    StaffId, TableId,
};
use crate::error::{AppError, ErrorCode};

/// A thin domain event: ids, never payloads. Audiences read the current state to build
/// their own JSON, so a payload is never stale and never carries data the audience may not see.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DomainEvent {
    /// A customer cash bill exists (cash bill list), including recreated bills.
    OrderCreated {
        /// The order.
        order_id: OrderId,
    },
    /// "Buat Ulang Tagihan" (4.2 `recreate_bill`): the old bill closes with reason `replaced`.
    BillReplaced {
        /// The expired bill.
        old_order_id: OrderId,
        /// Its replacement.
        new_order_id: OrderId,
    },
    /// Payment applied; the order is queued.
    OrderPaid {
        /// The order.
        order_id: OrderId,
    },
    /// A forward or return kitchen step (staff see it at once).
    OrderStepped {
        /// The order.
        order_id: OrderId,
        /// `order_status_events.id`.
        transition_id: i64,
    },
    /// The latest forward step was undone within 5 s.
    OrderStepUndone {
        /// The order.
        order_id: OrderId,
        /// The undone step.
        transition_id: i64,
    },
    /// "Panggil Ulang" (an `announce` status event).
    OrderAnnounced {
        /// The order.
        order_id: OrderId,
        /// The announce event.
        transition_id: i64,
    },
    /// Unpaid order cancelled (customer, cashier, expiry, switch or replacement).
    OrderCancelled {
        /// The order.
        order_id: OrderId,
        /// Why.
        reason: CancelReason,
    },
    /// Paid order voided.
    OrderVoided {
        /// The order.
        order_id: OrderId,
    },
    /// The only order event public audiences react to (3.4.5, 05 5.6).
    PublicOrderChanged {
        /// The order.
        order_id: OrderId,
        /// What public audiences are told.
        change: PublicChange,
    },
    /// Charge created or failed, method switched, bill extended or held.
    PaymentChanged {
        /// The order.
        order_id: OrderId,
    },
    /// Money needs to go back: a late or double payment, or a voided paid order (7.6).
    PaymentNeedsRefund {
        /// The order.
        order_id: OrderId,
        /// The attempt to refund.
        payment_id: PaymentId,
        /// Why.
        reason: RefundReason,
    },
    /// A refund was recorded ("Tandai Sudah Dikembalikan").
    PaymentRefunded {
        /// The order.
        order_id: OrderId,
        /// The refunded attempt.
        payment_id: PaymentId,
    },
    /// "Ada" / "Habis" for an item.
    ItemAvailability {
        /// The item.
        item_id: MenuItemId,
        /// New availability.
        available: bool,
        /// Staff member who changed it.
        by: Option<StaffId>,
    },
    /// "Ada" / "Habis" for an option.
    OptionAvailability {
        /// The option.
        option_id: OptionId,
        /// New availability.
        available: bool,
        /// Staff member who changed it.
        by: Option<StaffId>,
    },
    /// Menu structure changed; clients refetch the menu.
    MenuChanged {
        /// What changed.
        kind: MenuChangeKind,
        /// Id of the changed row.
        id: String,
    },
    /// Outlet settings changed (a settings write, the pause, or a `day_rollover` boundary).
    OutletChanged {
        /// Changed keys: `outlets` column names such as `["tax_rate_bp", "qris_enabled"]` or
        /// `["ordering_paused"]`, `"opening_hours"` for the hours, and `["is_open"]` when
        /// `day_rollover` passes an opening-hours boundary.
        keys: Vec<&'static str>,
    },
    /// A table was created, changed or got a new QR token.
    TableChanged {
        /// The table.
        table_id: TableId,
    },
    /// A new business day started (`day_rollover`): boards and the TV reset.
    BusinessDayChanged {
        /// The new business date.
        business_date: String,
    },
    /// "Tes Suara di TV".
    TvTest,
    /// Sessions were revoked (PIN reset, role change, deactivation, "Keluarkan Semua
    /// Perangkat"): staff streams re-validate their session at once (06 SEC-59). `None` means
    /// every session of the outlet.
    SessionRevoked {
        /// The staff member whose sessions were revoked.
        staff_id: Option<StaffId>,
    },
}

/// One published event with its outlet and sequence number.
#[derive(Debug)]
pub struct Envelope {
    /// Monotonic per process, starting at 1.
    pub seq: u64,
    /// Every event belongs to one outlet.
    pub outlet_id: OutletId,
    /// Publish time (business clock).
    pub at_ms: i64,
    /// The event.
    pub event: DomainEvent,
}

/// The broadcast hub (capacity 1024). A subscriber that falls behind gets a `resync` event.
#[derive(Clone, Debug)]
pub struct RealtimeHub {
    tx: broadcast::Sender<Arc<Envelope>>,
    seq: Arc<AtomicU64>,
    /// Random per process start; clients refetch everything when it changes.
    pub boot_id: Arc<str>,
}

impl RealtimeHub {
    /// A hub with the given channel capacity.
    pub fn new(capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(capacity);
        Self {
            tx,
            seq: Arc::new(AtomicU64::new(0)),
            boot_id: crate::codes::new_id().into(),
        }
    }

    /// Publishes after commit. Having no subscribers is not an error. Returns the event's seq.
    pub fn publish(&self, outlet_id: &OutletId, at_ms: i64, event: DomainEvent) -> u64 {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = self.tx.send(Arc::new(Envelope {
            seq,
            outlet_id: outlet_id.clone(),
            at_ms,
            event,
        }));
        seq
    }

    /// The seq of the latest published event (0 before the first).
    pub fn current_seq(&self) -> u64 {
        self.seq.load(Ordering::Relaxed)
    }

    /// A new receiver; subscribe before reading `current_seq` so nothing is missed.
    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Envelope>> {
        self.tx.subscribe()
    }
}

/// SSE event names for the customer order stream (`GET /api/orders/{token}/events`, 6.4).
pub mod order_events {
    /// Full `OrderSnapshot` (public status, current `version`) on `PublicOrderChanged`,
    /// `PaymentChanged`, `PaymentNeedsRefund` and `PaymentRefunded` of this order.
    pub const ORDER: &str = "order";
}

/// SSE event names for the customer menu stream (`GET /api/outlets/{slug}/events`, 6.4).
pub mod menu_events {
    /// `{"menu_version","items":[{"id","available"}],"options":[{"id","available"}]}`.
    pub const AVAILABILITY: &str = "availability";
    /// `{"is_open","ordering_paused","paused_until","next_open_at","qris_available",
    /// "collect_nickname"}`.
    pub const OUTLET: &str = "outlet";
    /// `{"menu_version"}`: refetch `GET /api/outlets/{slug}/menu`.
    pub const MENU: &str = "menu";
}

/// SSE event names for the staff stream (`GET /api/staff/events`, the 6.4 staff table).
/// C = owner, manager, cashier; K = every role; M = owner, manager. Payloads for K never
/// contain money.
pub mod staff_events {
    /// C: `BillListItem` of a customer cash bill.
    pub const CASH_BILL_CREATED: &str = "cash_bill.created";
    /// C: `{"order_id","bill_code","reason","at","by_name","queue_code"}`; reason `paid`,
    /// `cancelled`, `expired`, `switched` or `replaced` (plus `replaced_by_order_id`).
    pub const CASH_BILL_CLOSED: &str = "cash_bill.closed";
    /// K: `{"ticket": KitchenTicket, "method"}`; C streams also get `"order": StaffOrderView`.
    pub const ORDER_PAID: &str = "order.paid";
    /// K: `{"order_id","queue_code","from","to","kind","at","by_name","transition_id",
    /// "undo_until","ticket"}`.
    pub const ORDER_STATUS_CHANGED: &str = "order.status_changed";
    /// K: `{"order_id","transition_id","restored_status","ticket"}`.
    pub const ORDER_TRANSITION_UNDONE: &str = "order.transition_undone";
    /// K: `{"order_id","queue_code","at","by_name"}` ("Panggil Ulang").
    pub const ORDER_ANNOUNCED: &str = "order.announced";
    /// C: `{"order_id","bill_code","reason","at","by_name","queue_code":null}` (an unpaid order
    /// that is not a customer cash bill).
    pub const ORDER_CANCELLED: &str = "order.cancelled";
    /// C: `{"order_id"}` when a QRIS charge expired.
    pub const ORDER_PAYMENT_EXPIRED: &str = "order.payment_expired";
    /// K: `{"order_id","queue_code","at","by_name","reason","ticket"}`.
    pub const ORDER_VOIDED: &str = "order.voided";
    /// C: `{"order_id","payment_status","payment_method","expires_at"}`.
    pub const PAYMENT_CHANGED: &str = "payment.changed";
    /// C: the 5.2 `RefundNeeded`.
    pub const PAYMENT_NEEDS_REFUND: &str = "payment.needs_refund";
    /// C: `{"payment_id","order_id","at","by_name"}`.
    pub const PAYMENT_REFUNDED: &str = "payment.refunded";
    /// C: the 5.2 `StaffAlert` of a late or double payment.
    pub const ALERT_CREATED: &str = "alert.created";
    /// K: `{"item_id","option_id","available","at","by_name"}` (one id is null).
    pub const MENU_AVAILABILITY_CHANGED: &str = "menu.availability_changed";
    /// K: `{"kind","id"}`.
    pub const MENU_CHANGED: &str = "menu.changed";
    /// M: `{"table_id"}`.
    pub const TABLE_CHANGED: &str = "table.changed";
    /// K: `{"keys":[...]}`.
    pub const SETTINGS_CHANGED: &str = "settings.changed";
    /// K: `{"business_date"}`.
    pub const BUSINESS_DAY_CHANGED: &str = "business_day.changed";
    /// `{"reason": "revoked" | "expired" | "locked"}`, then the stream closes (6.4, 6.5 rule 3).
    pub const SESSION_ENDED: &str = "session.ended";
}

/// SSE event names for the TV stream (`GET /api/tv/{slug}/events`, the 6.4 TV table). Data
/// keys follow the binding TV allowlist.
pub mod tv_events {
    /// `{"seq","order": TvEntry}` (`at_ms` = `paid_at`).
    pub const ORDER_QUEUED: &str = "tv.order_queued";
    /// `{"seq","order": TvEntry,"call": TvCall}` (`at_ms` = `ready_at`).
    pub const ORDER_READY: &str = "tv.order_ready";
    /// `{"seq","call": TvCall}` (`kind = recall`): "Panggil Ulang".
    pub const ORDER_RECALLED: &str = "tv.order_recalled";
    /// `{"seq","order": TvEntry}`: back to "Sedang Disiapkan" (`at_ms` = `paid_at`).
    pub const ORDER_UNREADY: &str = "tv.order_unready";
    /// `{"seq","code"}`: collected or voided.
    pub const ORDER_REMOVED: &str = "tv.order_removed";
    /// `{"seq","outlet": TvOutlet,"settings": TvSettings}`.
    pub const SETTINGS: &str = "tv.settings";
    /// `{"seq","business_date"}`: new business day; refetch the snapshot.
    pub const RESET: &str = "tv.reset";
    /// `{"seq"}`: "Tes Suara di TV" (the TV speaks its constant test sentence, 11.4).
    pub const TEST: &str = "tv.test";
}

/// Names shared by every stream (6.4 Common).
pub mod common_events {
    /// First event: `{"boot_id","seq","server_time_ms"}` with `retry`.
    pub const HELLO: &str = "hello";
    /// `{"server_time_ms"}` every 15 s, without `id`.
    pub const PING: &str = "ping";
    /// On broadcast lag: `{"reason":"lagged","missed":n}`; the client refetches the snapshot.
    pub const RESYNC: &str = "resync";
}

/// A data event `name` with `data` serialized by `Event::json_data` (newline-safe, 06 SEC-60);
/// `None` (and an error log) if `data` cannot be represented as JSON.
pub fn json_event(name: &'static str, data: &impl Serialize) -> Option<Event> {
    match Event::default().event(name).json_data(data) {
        Ok(ev) => Some(ev),
        Err(e) => {
            tracing::error!(
                event = "sse_payload_unserializable",
                sse_event = name,
                error = %e,
                "sse payload serialization failed"
            );
            None
        }
    }
}

/// The common `ping` `{server_time_ms}` of every stream (6.4; no `id`).
pub fn ping_event(now_ms: i64) -> Option<Event> {
    json_event(
        common_events::PING,
        &crate::api::Ping {
            server_time_ms: now_ms,
        },
    )
}

/// `Send` when `event` was built, `Skip` otherwise.
pub fn send_or_skip(event: Option<Event>) -> SseOutput {
    event.map_or(SseOutput::Skip, SseOutput::Send)
}

/// The 6.4 response around an [`sse_response`] body: `Content-Type: text/event-stream`,
/// `Cache-Control: no-store`, `X-Accel-Buffering: no` (compression is skipped by the server's
/// predicate for this content type).
pub fn stream_response<S>(sse: Sse<S>) -> Response
where
    S: futures::Stream<Item = Result<Event, Infallible>> + Send + 'static,
{
    let mut res = sse.into_response();
    let headers = res.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert("x-accel-buffering", HeaderValue::from_static("no"));
    res
}

// ---------------------------------------------------------------------------------------
// 6.2 SSE helper (proven as P6) and 6.3 stream caps.

/// Interval of [`SseInput::Tick`] (`ping` and staff session revalidation, 06 SEC-59).
pub const SSE_TICK: Duration = Duration::from_secs(15);

/// What the mapper of [`sse_response`] receives.
#[derive(Debug)]
pub enum SseInput {
    /// A published event (the helper sets `id` to its seq).
    Event(Arc<Envelope>),
    /// Every [`SSE_TICK`] (no `id`).
    Tick,
}

/// What the mapper answers.
#[derive(Debug)]
pub enum SseOutput {
    /// Send this event (built with `Event::json_data`; never `id` or untrusted text).
    Send(Event),
    /// Send this event, then end the stream (`session.ended`).
    SendAndClose(Event),
    /// Send these events in order, all with the input's `id` (one domain event that the staff
    /// table of 6.4 maps to two messages, for example `order.paid` and `cash_bill.closed`).
    SendMany(Vec<Event>),
    /// Nothing for this audience.
    Skip,
    /// End the stream now.
    Close,
}

struct SseState<F> {
    rx: broadcast::Receiver<Arc<Envelope>>,
    shutdown: watch::Receiver<bool>,
    tick: tokio::time::Interval,
    map: F,
    _permit: SsePermit,
    done: bool,
    queued: std::collections::VecDeque<Event>,
}

fn with_id(ev: Event, id: Option<u64>) -> Event {
    match id {
        Some(id) => ev.id(id.to_string()),
        None => ev,
    }
}

/// `hello` (retry + the given JSON object extended with `boot_id` and `seq`), then mapped
/// events. `resync` on lag; the stream ends on shutdown, on [`SseOutput::Close`], or after
/// [`SseOutput::SendAndClose`]. The hub carries every outlet's events: mappers skip the ones
/// of other outlets. Keep-alive comment `ka` every 10 s (axum resets it on every
/// event, so a comment still appears between the 15 s pings, 06 SEC-60). The stream owns its
/// [`SsePermit`] and releases it when the body is dropped.
pub fn sse_response<F, Fut>(
    hub: &RealtimeHub,
    shutdown: watch::Receiver<bool>,
    permit: SsePermit,
    retry: Duration,
    mut hello: serde_json::Value,
    map: F,
) -> Sse<impl futures::Stream<Item = Result<Event, Infallible>> + use<F, Fut>>
where
    F: Fn(SseInput) -> Fut + Send + 'static,
    Fut: Future<Output = SseOutput> + Send,
{
    let rx = hub.subscribe(); // subscribe before reading seq (05 6.2)
    if let Some(obj) = hello.as_object_mut() {
        obj.insert(
            "boot_id".to_owned(),
            serde_json::Value::from(hub.boot_id.to_string()),
        );
        obj.insert("seq".to_owned(), serde_json::Value::from(hub.current_seq()));
    }
    let first = Event::default()
        .event("hello")
        .retry(retry)
        .json_data(&hello)
        .unwrap_or_else(|_| Event::default().event("hello").data("{}"));
    let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + SSE_TICK, SSE_TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    enum Step {
        Stop,
        Got(Arc<Envelope>),
        Lagged(u64),
        Tick,
    }
    let state = SseState {
        rx,
        shutdown,
        tick,
        map,
        _permit: permit,
        done: false,
        queued: std::collections::VecDeque::new(),
    };
    let events = stream::unfold(state, |mut st| async move {
        if let Some(ev) = st.queued.pop_front() {
            return Some((Ok(ev), st));
        }
        if st.done {
            return None;
        }
        loop {
            let step = tokio::select! {
                biased;
                _ = st.shutdown.wait_for(|stop| *stop) => Step::Stop,
                msg = st.rx.recv() => match msg {
                    Ok(env) => Step::Got(env),
                    Err(broadcast::error::RecvError::Lagged(missed)) => Step::Lagged(missed),
                    Err(broadcast::error::RecvError::Closed) => Step::Stop,
                },
                _ = st.tick.tick() => Step::Tick,
            };
            let (input, id) = match step {
                Step::Stop => return None,
                Step::Lagged(missed) => {
                    let ev = Event::default()
                        .event("resync")
                        .data(format!(r#"{{"reason":"lagged","missed":{missed}}}"#));
                    return Some((Ok(ev), st));
                }
                Step::Got(env) => {
                    let id = env.seq;
                    (SseInput::Event(env), Some(id))
                }
                Step::Tick => (SseInput::Tick, None),
            };
            match (st.map)(input).await {
                SseOutput::Skip => continue,
                SseOutput::Close => return None,
                SseOutput::Send(ev) => return Some((Ok(with_id(ev, id)), st)),
                SseOutput::SendAndClose(ev) => {
                    st.done = true;
                    return Some((Ok(with_id(ev, id)), st));
                }
                SseOutput::SendMany(evs) => {
                    st.queued.extend(evs.into_iter().map(|ev| with_id(ev, id)));
                    if let Some(ev) = st.queued.pop_front() {
                        return Some((Ok(ev), st));
                    }
                }
            }
        }
    });
    Sse::new(stream::once(async move { Ok::<_, Infallible>(first) }).chain(events)).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(10))
            .text("ka"),
    )
}

/// What a stream counts against (6.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SseScope {
    /// One order token's stream (at most [`SseLimits::PER_ORDER`]).
    Order {
        /// SHA-256 of the token (the raw token never becomes a key).
        token_hash: String,
    },
    /// A menu stream.
    Menu,
    /// A staff stream.
    Staff,
    /// A queue monitor stream of one outlet (counted for `TvTestResult::delivered_to`).
    Tv {
        /// The outlet.
        outlet_id: OutletId,
    },
}

#[derive(Debug, Default)]
struct SseCounts {
    global: usize,
    per_ip: std::collections::HashMap<std::net::IpAddr, usize>,
    per_order: std::collections::HashMap<String, usize>,
    tv: std::collections::HashMap<OutletId, usize>,
}

/// Concurrent stream caps (06 SEC-60). The mutex is never held across `.await`.
#[derive(Debug, Default)]
pub struct SseLimits {
    counts: Arc<std::sync::Mutex<SseCounts>>,
}

/// One open stream; decrements every counter it incremented on drop.
#[derive(Debug)]
pub struct SsePermit {
    counts: Arc<std::sync::Mutex<SseCounts>>,
    ip: std::net::IpAddr,
    scope: SseScope,
}

fn decrement<K: std::hash::Hash + Eq>(map: &mut std::collections::HashMap<K, usize>, key: &K) {
    if let Some(n) = map.get_mut(key) {
        *n = n.saturating_sub(1);
        if *n == 0 {
            map.remove(key);
        }
    }
}

impl Drop for SsePermit {
    fn drop(&mut self) {
        let mut c = match self.counts.lock() {
            Ok(c) => c,
            Err(poisoned) => poisoned.into_inner(),
        };
        c.global = c.global.saturating_sub(1);
        decrement(&mut c.per_ip, &self.ip);
        match &self.scope {
            SseScope::Order { token_hash } => decrement(&mut c.per_order, token_hash),
            SseScope::Tv { outlet_id } => decrement(&mut c.tv, outlet_id),
            SseScope::Menu | SseScope::Staff => {}
        }
    }
}

impl SseLimits {
    /// Streams in total.
    pub const GLOBAL: usize = 1000;
    /// Streams per client IP (campus NAT).
    pub const PER_IP: usize = 300;
    /// Streams per order token: the sixth gets 429.
    pub const PER_ORDER: usize = 5;

    /// Empty counters.
    pub fn new() -> Self {
        Self::default()
    }

    /// Counts a new stream: 503 SERVICE_BUSY over [`Self::GLOBAL`], 429 RATE_LIMITED over
    /// [`Self::PER_IP`] or [`Self::PER_ORDER`].
    pub fn acquire(&self, ip: std::net::IpAddr, scope: SseScope) -> Result<SsePermit, AppError> {
        let mut c = match self.counts.lock() {
            Ok(c) => c,
            Err(poisoned) => poisoned.into_inner(),
        };
        if c.global >= Self::GLOBAL {
            return Err(AppError::coded(ErrorCode::ServiceBusy));
        }
        if c.per_ip.get(&ip).copied().unwrap_or(0) >= Self::PER_IP {
            return Err(AppError::too_many(ErrorCode::RateLimited, 5));
        }
        if let SseScope::Order { token_hash } = &scope
            && c.per_order.get(token_hash).copied().unwrap_or(0) >= Self::PER_ORDER
        {
            return Err(AppError::too_many(ErrorCode::RateLimited, 5));
        }
        c.global += 1;
        *c.per_ip.entry(ip).or_default() += 1;
        match &scope {
            SseScope::Order { token_hash } => {
                *c.per_order.entry(token_hash.clone()).or_default() += 1
            }
            SseScope::Tv { outlet_id } => *c.tv.entry(outlet_id.clone()).or_default() += 1,
            SseScope::Menu | SseScope::Staff => {}
        }
        drop(c);
        Ok(SsePermit {
            counts: Arc::clone(&self.counts),
            ip,
            scope,
        })
    }

    /// Open queue monitor streams of an outlet (`TvTestResult::delivered_to`).
    pub fn tv_streams(&self, outlet: &OutletId) -> i64 {
        let c = match self.counts.lock() {
            Ok(c) => c,
            Err(poisoned) => poisoned.into_inner(),
        };
        i64::try_from(c.tv.get(outlet).copied().unwrap_or(0)).unwrap_or(i64::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn chunk(
        body: &mut (impl futures::Stream<Item = Result<axum::body::Bytes, axum::Error>> + Unpin),
    ) -> Option<String> {
        body.next()
            .await
            .map(|c| String::from_utf8(c.unwrap().to_vec()).unwrap())
    }

    #[tokio::test(start_paused = true)]
    async fn sse_helper_hello_ids_ping_close_and_permit() {
        let hub = RealtimeHub::new(16);
        let limits = SseLimits::new();
        let outlet = OutletId::generate();
        let ip = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
        let permit = limits
            .acquire(
                ip,
                SseScope::Tv {
                    outlet_id: outlet.clone(),
                },
            )
            .unwrap();
        assert_eq!(limits.tv_streams(&outlet), 1);
        let (_stop, rx) = watch::channel(false);
        let sse = sse_response(
            &hub,
            rx,
            permit,
            Duration::from_millis(3000),
            serde_json::json!({ "v": 1 }),
            |input| async move {
                match input {
                    SseInput::Tick => SseOutput::Send(
                        Event::default()
                            .event("ping")
                            .json_data(serde_json::json!({}))
                            .unwrap(),
                    ),
                    SseInput::Event(env) => match env.event {
                        DomainEvent::TvTest => SseOutput::SendAndClose(
                            Event::default()
                                .event("bye")
                                .json_data(serde_json::json!({}))
                                .unwrap(),
                        ),
                        DomainEvent::OrderPaid { .. } => SseOutput::Skip,
                        _ => SseOutput::Send(
                            Event::default()
                                .event("x")
                                .json_data(serde_json::json!({ "seq": env.seq }))
                                .unwrap(),
                        ),
                    },
                }
            },
        );
        let mut body = sse.into_response().into_body().into_data_stream();
        let hello = chunk(&mut body).await.unwrap();
        assert!(
            hello.contains("event: hello") && hello.contains("retry: 3000"),
            "{hello}"
        );
        assert!(
            hello.contains("\"boot_id\"")
                && hello.contains("\"seq\":0")
                && hello.contains("\"v\":1")
        );
        let day = || DomainEvent::BusinessDayChanged {
            business_date: "2026-11-28".into(),
        };
        hub.publish(&outlet, 1, day());
        hub.publish(
            &outlet,
            2,
            DomainEvent::OrderPaid {
                order_id: OrderId::generate(),
            },
        );
        hub.publish(&outlet, 3, day());
        let first = chunk(&mut body).await.unwrap();
        assert!(
            first.contains("id: 1") && first.contains("event: x"),
            "{first}"
        );
        let third = chunk(&mut body).await.unwrap();
        assert!(
            third.contains("id: 3"),
            "a skipped event leaves a gap: {third}"
        );
        // with no traffic a keep-alive comment arrives before the 15 s ping, which has no id
        let mut saw_comment = false;
        let ping = loop {
            let c = chunk(&mut body).await.unwrap();
            if c.starts_with(':') {
                saw_comment = true;
                continue;
            }
            break c;
        };
        assert!(saw_comment, "06 SEC-60 keep-alive line");
        assert!(
            ping.contains("event: ping") && !ping.contains("id:"),
            "{ping}"
        );
        hub.publish(&outlet, 4, DomainEvent::TvTest);
        let bye = chunk(&mut body).await.unwrap();
        assert!(bye.contains("event: bye") && bye.contains("id: 4"), "{bye}");
        assert!(
            chunk(&mut body).await.is_none(),
            "SendAndClose ends the stream"
        );
        drop(body);
        assert_eq!(
            limits.tv_streams(&outlet),
            0,
            "dropping the body releases the permit"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn keep_alive_comes_at_10_s_and_between_the_15_s_pings() {
        // 6.2 and 6.4: the comment `: ka` 10 s after the last frame, `ping` (no id) every
        // 15 s, and a comment between two pings (06 SEC-60)
        let hub = RealtimeHub::new(8);
        let limits = SseLimits::new();
        let ip = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
        let (_stop, rx) = watch::channel(false);
        let sse = sse_response(
            &hub,
            rx,
            limits.acquire(ip, SseScope::Menu).unwrap(),
            Duration::from_millis(3000),
            serde_json::json!({}),
            |input| async move {
                match input {
                    SseInput::Tick => send_or_skip(ping_event(1)),
                    SseInput::Event(_) => SseOutput::Skip,
                }
            },
        );
        let mut body = stream_response(sse).into_body().into_data_stream();
        let start = tokio::time::Instant::now();
        assert!(chunk(&mut body).await.unwrap().contains("event: hello"));
        let at = |c: &str| (start.elapsed(), c.to_owned());
        let frames = [
            (Duration::from_secs(10), ": ka\n\n"),
            (Duration::from_secs(15), "ping"),
            (Duration::from_secs(25), ": ka\n\n"),
            (Duration::from_secs(30), "ping"),
        ];
        for (when, what) in frames {
            let c = chunk(&mut body).await.unwrap();
            let (elapsed, text) = at(&c);
            assert_eq!(elapsed, when, "{what} at {elapsed:?}: {text:?}");
            if what == "ping" {
                assert!(
                    text.contains("event: ping") && text.contains("\"server_time_ms\":1"),
                    "{text:?}"
                );
                assert!(!text.contains("id:"), "a ping carries no id: {text:?}");
            } else {
                assert_eq!(text, what, "the 6.4 keep-alive comment is exactly `: ka`");
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn sse_helper_resync_on_lag_and_shutdown() {
        let hub = RealtimeHub::new(1);
        let limits = SseLimits::new();
        let ip = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
        let (stop, rx) = watch::channel(false);
        let sse = sse_response(
            &hub,
            rx,
            limits.acquire(ip, SseScope::Menu).unwrap(),
            Duration::from_millis(3000),
            serde_json::json!({}),
            |input| async move {
                match input {
                    SseInput::Event(env) => SseOutput::Send(
                        Event::default()
                            .event("x")
                            .json_data(serde_json::json!({ "seq": env.seq }))
                            .unwrap(),
                    ),
                    SseInput::Tick => SseOutput::Skip,
                }
            },
        );
        let mut body = sse.into_response().into_body().into_data_stream();
        assert!(chunk(&mut body).await.unwrap().contains("event: hello"));
        let outlet = OutletId::generate();
        for at in 1..=3 {
            hub.publish(&outlet, at, DomainEvent::TvTest);
        }
        let resync = chunk(&mut body).await.unwrap();
        assert!(
            resync.contains("event: resync") && resync.contains("\"missed\":2"),
            "{resync}"
        );
        let newest = chunk(&mut body).await.unwrap();
        assert!(newest.contains("id: 3"), "{newest}");
        stop.send(true).unwrap();
        assert!(chunk(&mut body).await.is_none(), "shutdown ends the stream");
    }

    #[tokio::test(start_paused = true)]
    async fn send_many_shares_the_id_and_stream_response_sets_the_6_4_headers() {
        let hub = RealtimeHub::new(8);
        let limits = SseLimits::new();
        let ip = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
        let (_stop, rx) = watch::channel(false);
        let sse = sse_response(
            &hub,
            rx,
            limits.acquire(ip, SseScope::Staff).unwrap(),
            Duration::from_millis(3000),
            serde_json::json!({ "server_time_ms": 7 }),
            |input| async move {
                match input {
                    SseInput::Event(_) => SseOutput::SendMany(vec![
                        json_event("a", &serde_json::json!({ "n": 1 })).unwrap(),
                        json_event("b", &serde_json::json!({ "n": 2 })).unwrap(),
                    ]),
                    SseInput::Tick => send_or_skip(ping_event(9)),
                }
            },
        );
        let res = stream_response(sse);
        assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(res.headers()["x-accel-buffering"], "no");
        assert!(
            res.headers()[header::CONTENT_TYPE]
                .to_str()
                .unwrap()
                .starts_with("text/event-stream")
        );
        let mut body = res.into_body().into_data_stream();
        let hello = chunk(&mut body).await.unwrap();
        assert!(hello.contains("\"server_time_ms\":7"), "{hello}");
        hub.publish(&OutletId::generate(), 1, DomainEvent::TvTest);
        let a = chunk(&mut body).await.unwrap();
        let b = chunk(&mut body).await.unwrap();
        assert!(a.contains("event: a") && a.contains("id: 1"), "{a}");
        assert!(b.contains("event: b") && b.contains("id: 1"), "{b}");
        let ping = loop {
            let c = chunk(&mut body).await.unwrap();
            if !c.starts_with(':') {
                break c;
            }
        };
        assert!(
            ping.contains("event: ping") && ping.contains("\"server_time_ms\":9"),
            "{ping}"
        );
        assert!(!ping.contains("id:"), "ping carries no id: {ping}");
    }

    #[test]
    fn sse_limits_per_order_ip_and_global() {
        let limits = SseLimits::new();
        let ip = std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 1));
        let order = || SseScope::Order {
            token_hash: "h".into(),
        };
        let mut held: Vec<SsePermit> = (0..SseLimits::PER_ORDER)
            .map(|_| limits.acquire(ip, order()).unwrap())
            .collect();
        let sixth = limits.acquire(ip, order()).unwrap_err();
        assert_eq!(sixth.error_code(), ErrorCode::RateLimited);
        assert!(sixth.retry_after_s().is_some());
        held.pop();
        held.push(limits.acquire(ip, order()).unwrap());
        let mut many = Vec::new();
        for i in 0..(SseLimits::PER_IP - SseLimits::PER_ORDER) {
            many.push(
                limits
                    .acquire(ip, SseScope::Staff)
                    .unwrap_or_else(|e| panic!("{i}: {e:?}")),
            );
        }
        assert_eq!(
            limits.acquire(ip, SseScope::Menu).unwrap_err().error_code(),
            ErrorCode::RateLimited,
            "300 per IP (campus NAT)"
        );
        let mut others = Vec::new();
        for n in 0..(SseLimits::GLOBAL - SseLimits::PER_IP) {
            let other = std::net::IpAddr::V4(std::net::Ipv4Addr::new(
                10,
                1,
                u8::try_from(n / 250).unwrap(),
                u8::try_from(n % 250).unwrap(),
            ));
            others.push(limits.acquire(other, SseScope::Menu).unwrap());
        }
        let busy = std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 2, 0, 1));
        assert_eq!(
            limits
                .acquire(busy, SseScope::Menu)
                .unwrap_err()
                .error_code(),
            ErrorCode::ServiceBusy
        );
        drop(others);
        assert!(limits.acquire(busy, SseScope::Menu).is_ok());
    }
}
