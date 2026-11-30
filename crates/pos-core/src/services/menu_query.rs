//! Customer menu reads (05 3.9 `menu_query.rs`, 7.2) and the menu stream (05 6.3).

use std::sync::Arc;
use std::time::Duration;

use axum::response::Response;

use super::quote::table_by_token;
use super::views::{opening_hours, outlet_public, pause_state, photo_urls};
use super::{active_outlet_by_slug, outlet_brief, qris_available};
use crate::api::{
    MenuCategory, MenuContext, MenuItemPublic, MenuSnapshot, OptionGroupPublic, OptionPublic,
    OutletBrief,
};
use crate::codes::is_table_token;
use crate::domain::{ContextKind, OutletId, TableSource};
use crate::error::{AppError, ErrorCode};
use crate::realtime::{
    DomainEvent, SseInput, SseOutput, SseScope, json_event, menu_events as names, ping_event,
    send_or_skip, sse_response, stream_response,
};
use crate::repo::{self, DiningTableRow, OutletRow};
use crate::state::AppState;

pub use super::privacy::privacy_page;

/// `GET /`: active outlets for the landing page, non-demo outlets first (4.2).
pub async fn landing(s: &AppState) -> Result<Vec<OutletBrief>, AppError> {
    let outlets = repo::outlets::list_active(s.db.read()).await?;
    Ok(outlets.iter().map(|o| outlet_brief(s, o)).collect())
}

/// `GET /q/{table_token}`: the menu with table context. 404 TABLE_QR_INVALID for unknown
/// tokens, 410 TABLE_QR_REVOKED for rotated ones and 410 TABLE_INACTIVE for a deactivated
/// table (then call [`revoked_table_outlet`] for the 410 page).
pub async fn menu_for_table(s: &AppState, table_token: &str) -> Result<MenuSnapshot, AppError> {
    let (outlet, table) = table_by_token(s, table_token).await?;
    let context = table_context(&table, TableSource::Qr);
    build_menu(s, &outlet, Some(context)).await
}

/// `GET /o/{outlet_slug}`: the counter entry (takeaway only, 06 SEC-11). 404
/// OUTLET_NOT_FOUND. There is no manual-table entry (D-66).
pub async fn menu_for_outlet(s: &AppState, slug: &str) -> Result<MenuSnapshot, AppError> {
    let outlet = active_outlet_by_slug(s, slug).await?;
    let context = MenuContext {
        kind: ContextKind::Counter,
        table_label: None,
        table_source: None,
        table_token: None,
        table_number: None,
    };
    build_menu(s, &outlet, Some(context)).await
}

fn table_context(table: &DiningTableRow, source: TableSource) -> MenuContext {
    MenuContext {
        kind: ContextKind::Table,
        table_label: Some(table.label.clone()),
        table_source: Some(source),
        table_token: (source == TableSource::Qr).then(|| table.qr_token.clone()),
        table_number: Some(table.number),
    }
}

/// The outlet of a revoked token or of an inactive table, for the 410 page (D-66): the page
/// sends the customer to that outlet's counter entry. 404 TABLE_QR_INVALID otherwise.
pub async fn revoked_table_outlet(s: &AppState, token: &str) -> Result<OutletBrief, AppError> {
    if !is_table_token(token) {
        return Err(AppError::coded(ErrorCode::TableQrInvalid));
    }
    let outlet_id = match repo::tables::get_by_token(s.db.read(), token).await? {
        Some(table) if !table.is_active => table.outlet_id,
        Some(_) => return Err(AppError::coded(ErrorCode::TableQrInvalid)),
        None => {
            repo::tables::revoked_token(s.db.read(), token)
                .await?
                .ok_or_else(|| AppError::coded(ErrorCode::TableQrInvalid))?
                .0
        }
    };
    let outlet = repo::outlets::get_by_id(s.db.read(), &outlet_id)
        .await?
        .filter(|o| o.is_active)
        .ok_or_else(|| AppError::coded(ErrorCode::TableQrInvalid))?;
    crate::http::log_identity(&outlet.id, None);
    Ok(outlet_brief(s, &outlet))
}

/// `GET /api/outlets/{slug}/theme.css`: `(brand_action_color hex, updated_at)`. pos-core
/// cannot call `pos-ui`, so the handler renders the CSS with `pos_ui::brand` and uses
/// `updated_at` for the `ETag`.
pub async fn theme_css(s: &AppState, slug: &str) -> Result<(String, i64), AppError> {
    let outlet = active_outlet_by_slug(s, slug).await?;
    Ok((outlet.brand_action_color, outlet.updated_at))
}

/// The menu document of an outlet from one consistent read (sold-out items included with
/// `available: false`). The hub seq is read first so no later event is lost (05 6.4).
pub(crate) async fn build_menu(
    s: &AppState,
    outlet: &OutletRow,
    context: Option<MenuContext>,
) -> Result<MenuSnapshot, AppError> {
    let seq = s.hub.current_seq();
    let now = s.now_ms();
    let mut tx = s.db.read().begin().await?;
    let rows = repo::menu::snapshot_rows(&mut tx, &outlet.id).await?;
    let hours = opening_hours(&mut tx, &outlet.id).await?;
    let menu_version = repo::menu::menu_version(&mut *tx, &outlet.id).await?;
    tx.rollback().await?;
    let mut categories = Vec::with_capacity(rows.categories.len());
    for c in &rows.categories {
        let items = rows
            .items
            .iter()
            .filter(|m| m.category_id == c.id)
            .map(|m| {
                let mut links: Vec<&repo::MenuItemOptionGroupRow> = rows
                    .links
                    .iter()
                    .filter(|l| l.menu_item_id == m.id)
                    .collect();
                links.sort_by_key(|l| l.sort_order);
                let option_groups = links
                    .iter()
                    .filter_map(|l| rows.groups.iter().find(|g| g.id == l.option_group_id))
                    .map(|g| OptionGroupPublic {
                        id: g.id.clone(),
                        name: g.name.clone(),
                        min_select: g.min_select,
                        max_select: g.max_select,
                        options: rows
                            .options
                            .iter()
                            .filter(|o| o.group_id == g.id)
                            .map(|o| OptionPublic {
                                id: o.id.clone(),
                                name: o.name.clone(),
                                price_delta: o.price_delta,
                                is_default: o.is_default,
                                available: o.is_available,
                            })
                            .collect(),
                    })
                    .collect();
                let (photo_url, thumb_url) = photo_urls(m);
                MenuItemPublic {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    description: m.description.clone(),
                    price: m.price,
                    photo_url,
                    thumb_url,
                    prep_minutes: m.prep_minutes,
                    available: m.is_available,
                    option_groups,
                }
            })
            .collect();
        categories.push(MenuCategory {
            id: c.id.clone(),
            name: c.name.clone(),
            items,
        });
    }
    Ok(MenuSnapshot {
        menu_version,
        rendered_at: now,
        server_now: now,
        seq,
        boot_id: s.hub.boot_id.to_string(),
        context,
        outlet: outlet_public(s, outlet, hours, now),
        categories,
    })
}

/// `GET /api/outlets/{slug}/events` (6.4 "Customer menu"; retry 3000 ms): `availability`,
/// `outlet` and `menu` of that outlet, `ping` every 15 s. The stream counts against
/// [`SseLimits`](crate::realtime::SseLimits) with `client_ip` (300 per IP, 1000 in total).
pub async fn menu_events(
    s: &AppState,
    slug: &str,
    client_ip: std::net::IpAddr,
) -> Result<Response, AppError> {
    let outlet = active_outlet_by_slug(s, slug).await?;
    let permit = s.sse.acquire(client_ip, SseScope::Menu)?;
    let ctx = Arc::new(MenuStream {
        state: s.clone(),
        outlet: outlet.id.clone(),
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

/// Customer menu stream: availability, outlet state and menu structure only; never costs or
/// staff data (06 SEC-58).
struct MenuStream {
    state: AppState,
    outlet: OutletId,
}

impl MenuStream {
    async fn version(&self) -> String {
        repo::menu::menu_version(self.state.db.read(), &self.outlet)
            .await
            .unwrap_or_else(|_| "0".to_owned())
    }

    async fn map(&self, input: SseInput) -> SseOutput {
        let env = match input {
            SseInput::Tick => return send_or_skip(ping_event(self.state.now_ms())),
            SseInput::Event(env) => env,
        };
        if env.outlet_id != self.outlet {
            return SseOutput::Skip;
        }
        let event = match &env.event {
            DomainEvent::ItemAvailability {
                item_id, available, ..
            } => {
                let version = self.version().await;
                json_event(
                    names::AVAILABILITY,
                    &serde_json::json!({
                        "menu_version": version,
                        "items": [{ "id": item_id, "available": available }],
                        "options": [],
                    }),
                )
            }
            DomainEvent::OptionAvailability {
                option_id,
                available,
                ..
            } => {
                let version = self.version().await;
                json_event(
                    names::AVAILABILITY,
                    &serde_json::json!({
                        "menu_version": version,
                        "items": [],
                        "options": [{ "id": option_id, "available": available }],
                    }),
                )
            }
            DomainEvent::MenuChanged { .. } => {
                let version = self.version().await;
                json_event(names::MENU, &serde_json::json!({ "menu_version": version }))
            }
            DomainEvent::OutletChanged { .. } => {
                match repo::outlets::get_by_id(self.state.db.read(), &self.outlet).await {
                    Ok(Some(o)) if o.is_active => {
                        let now = self.state.now_ms();
                        let hours = match self.state.db.read().acquire().await {
                            Ok(mut conn) => {
                                opening_hours(&mut conn, &o.id).await.unwrap_or_default()
                            }
                            Err(_) => Vec::new(),
                        };
                        let (paused, until) = pause_state(&o, now);
                        json_event(
                            names::OUTLET,
                            &serde_json::json!({
                                "is_open": crate::time::is_open(&hours, now, o.utc_offset_minutes),
                                "ordering_paused": paused,
                                "paused_until": until,
                                "next_open_at": crate::time::next_open_at(&hours, now, o.utc_offset_minutes),
                                "qris_available": qris_available(&self.state, &o),
                                "collect_nickname": o.collect_nickname,
                            }),
                        )
                    }
                    Ok(_) => return SseOutput::Close,
                    Err(e) => {
                        tracing::warn!(
                            event = "menu_stream_read_failed",
                            error = %e,
                            "menu stream outlet read failed"
                        );
                        None
                    }
                }
            }
            DomainEvent::OrderCreated { .. }
            | DomainEvent::OrderPaid { .. }
            | DomainEvent::OrderStepped { .. }
            | DomainEvent::OrderStepUndone { .. }
            | DomainEvent::OrderAnnounced { .. }
            | DomainEvent::OrderCancelled { .. }
            | DomainEvent::OrderVoided { .. }
            | DomainEvent::PublicOrderChanged { .. }
            | DomainEvent::PaymentChanged { .. }
            | DomainEvent::PaymentNeedsRefund { .. }
            | DomainEvent::TableChanged { .. }
            | DomainEvent::BillReplaced { .. }
            | DomainEvent::PaymentRefunded { .. }
            | DomainEvent::BusinessDayChanged { .. }
            | DomainEvent::TvTest
            | DomainEvent::SessionRevoked { .. } => None,
        };
        send_or_skip(event)
    }
}
