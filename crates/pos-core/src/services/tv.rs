//! Queue monitor (05 3.9 `tv.rs`, 6.3 merged with 04 3.11). Public status only, zero
//! personal data: queue codes, numbers, service modes and times. Never a nickname, item,
//! amount, note or table (06 SEC-58); the voice text is built from the queue code only.

use std::sync::Arc;
use std::time::Duration;

use axum::response::Response;

use super::active_outlet_by_slug;
use super::upload_url;
use crate::api::{
    TvCall, TvCallEvent, TvEntry, TvOrderEvent, TvOutlet, TvReadyEvent, TvRemovedEvent,
    TvResetEvent, TvSettings, TvSettingsEvent, TvSnapshot, TvTestEvent,
};
use crate::domain::{CallKind, OrderStatus, OutletId, PublicChange, TvState, tv_state};
use crate::error::AppError;
use crate::realtime::{
    DomainEvent, SseInput, SseOutput, SseScope, json_event, ping_event, send_or_skip, sse_response,
    stream_response, tv_events as names,
};
use crate::repo::{self, OrderRow, OutletRow};
use crate::state::AppState;

fn tv_outlet(o: &OutletRow) -> TvOutlet {
    TvOutlet {
        name: o.name.clone(),
        logo_url: o.logo_path.as_deref().map(upload_url),
        demo: o.is_demo,
    }
}

/// The `tv_*` columns of an outlet (6.4 `settings`).
pub(crate) fn tv_settings(o: &OutletRow) -> TvSettings {
    TvSettings {
        voice: o.tv_voice_enabled,
        new_order_chime: o.tv_new_order_chime,
        adaptive_volume: o.tv_adaptive_volume,
        ready_ttl_s: o.tv_ready_ttl_minutes * 60,
        theme: o.tv_theme,
        safe_margin_permille: o.tv_safe_margin_permille,
        reduce_motion: o.tv_reduce_motion,
    }
}

fn entry(row: &OrderRow, at_ms: i64) -> Option<TvEntry> {
    Some(TvEntry {
        code: row.queue_code.clone()?,
        no: row.queue_no?,
        mode: row.service_mode,
        at_ms,
    })
}

/// The call of one ready order in [`tv_snapshot`] (3.4.6 rule 4).
#[derive(Debug, Clone, Copy)]
struct ReadyCall {
    /// `orders.last_called_at`: the `TvCall.at_ms` the stream sent for this call too.
    at_ms: i64,
    /// `(announced_at, id)` of the announced event that called the order: the order in which
    /// the TV stream published the calls (see [`tv_snapshot`]).
    published: (i64, i64),
}

/// `GET /api/tv/{slug}/snapshot` (404 OUTLET_NOT_FOUND). `call` is the latest announced call
/// (5.2): the call the TV stream published last, so a screen that loads now shows the number
/// every screen that followed the stream shows (04 3.7, 6.5, AC-TV-04; R2-DSP-04). The stream
/// publishes calls in the order of their announcement: a held first call when `announce_held`
/// releases it (held events in id order within one run), a return to ready and a recall at
/// once. So the newest call is the one with the latest `announced_at`, then the highest event
/// id; never the call time (a first call released after a recall made during its 5 s hold is
/// the newer call although its `at_ms` is older) and never the queue number. Announcements
/// that race each other within a few milliseconds are ordered by their recorded time and id,
/// which can differ from their commit order.
pub async fn tv_snapshot(s: &AppState, slug: &str) -> Result<TvSnapshot, AppError> {
    let outlet = active_outlet_by_slug(s, slug).await?;
    let seq = s.hub.current_seq();
    let now = s.now_ms();
    let business_date = crate::time::business_date(now, outlet.utc_offset_minutes)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    let mut conn = s.db.read().acquire().await?;
    // tv_ready_ttl_minutes (5 to 60, default 15; Decision D-43); voided orders never show.
    let ttl_ms = outlet.tv_ready_ttl_minutes * 60_000;
    let rows = repo::orders::list_board(&mut *conn, &outlet.id, now - ttl_ms, i64::MAX).await?;
    let mut preparing = Vec::new();
    let mut ready: Vec<(TvEntry, Option<ReadyCall>, i64)> = Vec::new();
    for row in rows.iter().filter(|r| r.business_date == business_date) {
        // the public projection over the order's held run (3.4.6 rule 4; BUILD_SPEC 20
        // OA-08 (a) and OA-10 (a); RT-01): a held "Tandai Siap" under a held "Tandai Diambil"
        // keeps the order under "Sedang Disiapkan", as on the live TV
        let public = super::views::public_projection_of(&mut conn, row)
            .await?
            .status;
        match tv_state(public) {
            Some(TvState::Preparing) => {
                if let Some(e) = entry(row, row.paid_at.unwrap_or(row.created_at)) {
                    preparing.push(e);
                }
            }
            Some(TvState::Ready) => {
                let ready_at = row.ready_at.unwrap_or(now);
                if now - ready_at <= ttl_ms
                    && let Some(e) = entry(row, ready_at)
                {
                    // 3.4.6 rule 4: a call only from an announced event that called the order
                    // (a step into ready, a return to ready, a recall). A ready step that a
                    // later event superseded before its announcement (NEW-C2-01; still held,
                    // or marked superseded) calls nobody.
                    let called =
                        repo::order_events::latest_announced_for_order(&mut *conn, &row.id)
                            .await?
                            .filter(|ev| ev.to_status == OrderStatus::Ready);
                    let call = called.zip(row.last_called_at).map(|(ev, at_ms)| ReadyCall {
                        at_ms,
                        published: (ev.announced_at.unwrap_or(ev.announce_at), ev.id),
                    });
                    ready.push((e, call, ready_at));
                }
            }
            Some(TvState::Gone) | None => {}
        }
    }
    drop(conn);
    preparing.sort_by_key(|e| (e.at_ms, e.no));
    ready.sort_by_key(|(e, _, _)| std::cmp::Reverse((e.at_ms, e.no)));
    // the call the stream published last (see the doc comment above)
    let latest_call = ready
        .iter()
        .filter_map(|(e, call, ready_at)| call.map(|c| (e, c, *ready_at)))
        .max_by_key(|(_, c, _)| c.published)
        .map(|(e, c, ready_at)| {
            let kind = if c.at_ms > ready_at {
                CallKind::Recall
            } else {
                CallKind::First
            };
            TvCall::new(&e.code, c.at_ms, kind)
        });
    Ok(TvSnapshot {
        v: 1,
        seq,
        boot_id: s.hub.boot_id.to_string(),
        server_time_ms: now,
        business_date,
        utc_offset_minutes: outlet.utc_offset_minutes,
        outlet: tv_outlet(&outlet),
        settings: tv_settings(&outlet),
        preparing,
        ready: ready.into_iter().map(|(e, _, _)| e).collect(),
        call: latest_call,
    })
}

/// `GET /api/tv/{slug}/events` (6.4 TV table; retry 5000 ms): the `tv.*` events of
/// `realtime::tv_events`, driven only by `PublicOrderChanged { change }` (3.4.5), plus
/// `tv.settings`, `tv.reset` (from `day_rollover`'s `BusinessDayChanged`), `tv.test` and `ping`
/// every 15 s. Every payload is a 6.4 allowlisted DTO; nothing personal ever reaches the TV
/// (06 SEC-58). The stream counts against [`SseLimits`](crate::realtime::SseLimits) with
/// `client_ip` and the outlet (`TvTestResult::delivered_to`).
pub async fn tv_events(
    s: &AppState,
    slug: &str,
    client_ip: std::net::IpAddr,
) -> Result<Response, AppError> {
    let outlet = active_outlet_by_slug(s, slug).await?;
    let permit = s.sse.acquire(
        client_ip,
        SseScope::Tv {
            outlet_id: outlet.id.clone(),
        },
    )?;
    let ctx = Arc::new(TvStream {
        state: s.clone(),
        outlet: outlet.id.clone(),
    });
    let sse = sse_response(
        &s.hub,
        s.shutdown.clone(),
        permit,
        Duration::from_millis(5000),
        serde_json::json!({ "server_time_ms": s.now_ms() }),
        move |input| {
            let ctx = Arc::clone(&ctx);
            async move { ctx.map(input).await }
        },
    );
    Ok(stream_response(sse))
}

/// The TV projection of 6.4: one message per public change.
struct TvStream {
    state: AppState,
    outlet: OutletId,
}

impl TvStream {
    async fn order(&self, id: &crate::domain::OrderId) -> Option<OrderRow> {
        repo::orders::get_in_outlet(self.state.db.read(), &self.outlet, id)
            .await
            .ok()
            .flatten()
    }

    fn public_change(seq: u64, row: &OrderRow, change: PublicChange) -> SseOutput {
        let Some(code) = row.queue_code.clone() else {
            return SseOutput::Skip;
        };
        let paid_at = row.paid_at.unwrap_or(row.created_at);
        let called_at = row.last_called_at.or(row.ready_at).unwrap_or(paid_at);
        let event = match change {
            PublicChange::Queued => entry(row, paid_at)
                .and_then(|order| json_event(names::ORDER_QUEUED, &TvOrderEvent { seq, order })),
            PublicChange::Ready { call } => {
                entry(row, row.ready_at.unwrap_or(called_at)).and_then(|order| {
                    json_event(
                        names::ORDER_READY,
                        &TvReadyEvent {
                            seq,
                            order,
                            call: TvCall::new(&code, called_at, call),
                        },
                    )
                })
            }
            PublicChange::Recalled => json_event(
                names::ORDER_RECALLED,
                &TvCallEvent {
                    seq,
                    call: TvCall::new(&code, called_at, CallKind::Recall),
                },
            ),
            PublicChange::Unready => entry(row, paid_at)
                .and_then(|order| json_event(names::ORDER_UNREADY, &TvOrderEvent { seq, order })),
            PublicChange::Removed | PublicChange::Voided => {
                json_event(names::ORDER_REMOVED, &TvRemovedEvent { seq, code })
            }
            PublicChange::Preparing
            | PublicChange::Requeued
            | PublicChange::Cancelled
            | PublicChange::Replaced => None,
        };
        send_or_skip(event)
    }

    async fn map(&self, input: SseInput) -> SseOutput {
        let env = match input {
            SseInput::Tick => return send_or_skip(ping_event(self.state.now_ms())),
            SseInput::Event(env) => env,
        };
        if env.outlet_id != self.outlet {
            return SseOutput::Skip;
        }
        match &env.event {
            DomainEvent::PublicOrderChanged { order_id, change } => {
                match self.order(order_id).await {
                    Some(row) => Self::public_change(env.seq, &row, *change),
                    None => SseOutput::Skip,
                }
            }
            DomainEvent::OutletChanged { .. } => {
                match repo::outlets::get_by_id(self.state.db.read(), &self.outlet).await {
                    Ok(Some(o)) if o.is_active => send_or_skip(json_event(
                        names::SETTINGS,
                        &TvSettingsEvent {
                            seq: env.seq,
                            outlet: tv_outlet(&o),
                            settings: tv_settings(&o),
                        },
                    )),
                    Ok(_) => SseOutput::Close,
                    Err(e) => {
                        tracing::warn!(
                            event = "tv_stream_read_failed",
                            error = %e,
                            "tv stream outlet read failed"
                        );
                        SseOutput::Skip
                    }
                }
            }
            DomainEvent::BusinessDayChanged { business_date } => send_or_skip(json_event(
                names::RESET,
                &TvResetEvent {
                    seq: env.seq,
                    business_date: business_date.clone(),
                },
            )),
            DomainEvent::TvTest => {
                send_or_skip(json_event(names::TEST, &TvTestEvent { seq: env.seq }))
            }
            DomainEvent::OrderCreated { .. }
            | DomainEvent::BillReplaced { .. }
            | DomainEvent::OrderPaid { .. }
            | DomainEvent::OrderStepped { .. }
            | DomainEvent::OrderStepUndone { .. }
            | DomainEvent::OrderAnnounced { .. }
            | DomainEvent::OrderCancelled { .. }
            | DomainEvent::OrderVoided { .. }
            | DomainEvent::PaymentChanged { .. }
            | DomainEvent::PaymentNeedsRefund { .. }
            | DomainEvent::PaymentRefunded { .. }
            | DomainEvent::ItemAvailability { .. }
            | DomainEvent::OptionAvailability { .. }
            | DomainEvent::MenuChanged { .. }
            | DomainEvent::TableChanged { .. }
            | DomainEvent::SessionRevoked { .. } => SseOutput::Skip,
        }
    }
}
