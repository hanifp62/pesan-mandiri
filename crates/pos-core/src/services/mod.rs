//! Rules, transactions and events (BUILD_SPEC 4.2, 4.3). Every service takes `&AppState`, owns
//! its transaction, maps errors to `AppError`, publishes events after commit (4.3) and writes
//! the audit entries of 4.4. Web crates call only these functions; the index of every public
//! signature lives in `docs/impl/core-contract.md`.

pub mod admin_menu;
pub mod admin_staff;
pub mod admin_tables;
pub mod alerts;
pub mod audit_verify;
pub mod auth;
pub mod cashier;
pub mod counter;
pub mod demo;
pub(crate) mod flow;
pub mod kitchen;
pub mod menu_query;
pub mod ordering;
pub mod payments;
pub mod privacy;
pub mod quote;
pub mod refunds;
pub mod reports;
pub mod settings;
pub mod staff_events;
pub mod tv;
pub(crate) mod views;

use axum::http::StatusCode;
use sqlx::SqliteConnection;
use subtle::ConstantTimeEq as _;

use crate::api::{LineOption, OrderLine, OutletBrief, RateLine, Totals};
use crate::domain::limits::IDEMPOTENCY_TTL_MS;
use crate::domain::{IdempotencyState, OutletId};
use crate::error::{AppError, ErrorCode};
use crate::http::Idempotency;
use crate::money::{service_label, tax_label};
use crate::repo::{self, OrderLineRows, OrderRow, OutletRow};
use crate::state::AppState;

/// How an idempotent operation starts (05 3.13).
#[derive(Debug, Clone, PartialEq)]
pub enum IdemStart {
    /// No row: do the work.
    Fresh,
    /// Completed before with the same request: replay.
    Replay {
        /// Stored status.
        status: StatusCode,
        /// Stored resource id (re-render the current representation).
        resource_id: Option<String>,
        /// Stored body, when no resource id applies.
        body: Option<serde_json::Value>,
    },
}

/// Steps 1 to 3 of the 05 3.13 algorithm inside the caller's write transaction: replay a
/// completed row with the same hash, 422 IDEMPOTENCY_KEY_REUSED for a different hash, 409
/// IDEMPOTENCY_IN_PROGRESS (`Retry-After: 1`) while the first call runs. Expired rows are
/// deleted and treated as absent.
pub async fn idempotency_begin(
    conn: &mut SqliteConnection,
    scope: &str,
    idem: &Idempotency,
    now: i64,
) -> Result<IdemStart, AppError> {
    let Some(row) = repo::idempotency::get(&mut *conn, scope, &idem.key).await? else {
        return Ok(IdemStart::Fresh);
    };
    if row.expires_at <= now {
        repo::idempotency::delete(&mut *conn, scope, &idem.key).await?;
        return Ok(IdemStart::Fresh);
    }
    if row.request_hash != idem.request_hash {
        return Err(AppError::coded(ErrorCode::IdempotencyKeyReused));
    }
    match row.state {
        IdempotencyState::InProgress => Err(AppError::coded(ErrorCode::IdempotencyInProgress)),
        IdempotencyState::Completed => {
            let status = row
                .response_status
                .and_then(|s| u16::try_from(s).ok())
                .and_then(|s| StatusCode::from_u16(s).ok())
                .unwrap_or(StatusCode::OK);
            let body = row
                .response_body
                .as_deref()
                .and_then(|b| serde_json::from_str(b).ok());
            Ok(IdemStart::Replay {
                status,
                resource_id: row.resource_id,
                body,
            })
        }
    }
}

/// Step 4 for purely local operations: store the completed row in the same transaction.
pub async fn idempotency_complete_local(
    conn: &mut SqliteConnection,
    scope: &str,
    idem: &Idempotency,
    status: StatusCode,
    resource_id: Option<&str>,
    body: Option<&serde_json::Value>,
    now: i64,
) -> Result<(), AppError> {
    let body = body.map(serde_json::Value::to_string);
    repo::idempotency::insert_completed(
        conn,
        scope,
        &idem.key,
        &idem.request_hash,
        status.as_u16(),
        resource_id,
        body.as_deref(),
        now,
        now + IDEMPOTENCY_TTL_MS,
    )
    .await?;
    Ok(())
}

/// A read-only look at an idempotency row before any rate limit or gateway call: replays and
/// conflicts are answered without consuming tokens. The write transaction repeats the check
/// with [`idempotency_begin`], which stays authoritative.
pub(crate) async fn idempotency_peek(
    s: &AppState,
    scope: &str,
    idem: &Idempotency,
) -> Result<Option<IdemStart>, AppError> {
    let now = s.now_ms();
    let Some(row) = repo::idempotency::get(s.db.read(), scope, &idem.key).await? else {
        return Ok(None);
    };
    if row.expires_at <= now {
        return Ok(None);
    }
    if row.request_hash != idem.request_hash {
        return Err(AppError::coded(ErrorCode::IdempotencyKeyReused));
    }
    match row.state {
        IdempotencyState::InProgress => Err(AppError::coded(ErrorCode::IdempotencyInProgress)),
        IdempotencyState::Completed => {
            let status = row
                .response_status
                .and_then(|s| u16::try_from(s).ok())
                .and_then(|s| StatusCode::from_u16(s).ok())
                .unwrap_or(StatusCode::OK);
            let body = row
                .response_body
                .as_deref()
                .and_then(|b| serde_json::from_str(b).ok());
            Ok(Some(IdemStart::Replay {
                status,
                resource_id: row.resource_id,
                body,
            }))
        }
    }
}

/// Serializes a replayed representation (05 3.13 step 2).
pub(crate) fn replayed<T: serde::Serialize, U>(
    status: StatusCode,
    body: &T,
) -> Result<crate::http::Idempotent<U>, AppError> {
    let body = serde_json::to_value(body).map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(crate::http::Idempotent::Replayed { status, body })
}

/// Scope names of 4.6: every scope that acts on one order names that order (D-68).
pub mod scopes {
    use crate::domain::{OrderId, OutletId, StaffId};

    /// `orders.create:{outlet_id}`.
    pub fn orders_create(outlet: &OutletId) -> String {
        format!("orders.create:{outlet}")
    }
    /// `orders.payment:{order_id}`.
    pub fn orders_payment(order: &OrderId) -> String {
        format!("orders.payment:{order}")
    }
    /// `orders.extend:{order_id}`.
    pub fn orders_extend(order: &OrderId) -> String {
        format!("orders.extend:{order}")
    }
    /// `orders.cancel:{order_id}`.
    pub fn orders_cancel(order: &OrderId) -> String {
        format!("orders.cancel:{order}")
    }
    /// `orders.reorder:{order_id}`.
    pub fn orders_reorder(order: &OrderId) -> String {
        format!("orders.reorder:{order}")
    }
    /// `bills.confirm:{order_id}`.
    pub fn bills_confirm(order: &OrderId) -> String {
        format!("bills.confirm:{order}")
    }
    /// `bills.cancel:{order_id}`.
    pub fn bills_cancel(order: &OrderId) -> String {
        format!("bills.cancel:{order}")
    }
    /// `bills.recreate:{order_id}`.
    pub fn bills_recreate(order: &OrderId) -> String {
        format!("bills.recreate:{order}")
    }
    /// `counter.create:{staff_id}`.
    pub fn counter_create(staff: &StaffId) -> String {
        format!("counter.create:{staff}")
    }
    /// `counter.cash:{order_id}`.
    pub fn counter_cash(order: &OrderId) -> String {
        format!("counter.cash:{order}")
    }
    /// `counter.cancel:{order_id}`.
    pub fn counter_cancel(order: &OrderId) -> String {
        format!("counter.cancel:{order}")
    }
    /// `orders.void:{order_id}`.
    pub fn orders_void(order: &OrderId) -> String {
        format!("orders.void:{order}")
    }
}

/// `"/uploads/<name>"` for a stored photo or logo file name.
pub fn upload_url(name: &str) -> String {
    format!("/uploads/{name}")
}

/// The outlet identity every surface shows.
pub fn outlet_brief(s: &AppState, o: &OutletRow) -> OutletBrief {
    OutletBrief {
        id: o.id.clone(),
        slug: o.slug.clone(),
        display_name: o.name.clone(),
        logo_url: o.logo_path.as_deref().map(upload_url),
        is_demo: o.is_demo,
        utc_offset_minutes: o.utc_offset_minutes,
        gateway_mode: s.config.gateway_mode(),
        pickup_instruction: o.pickup_instruction.clone(),
        privacy_url: format!("/privasi?outlet={}", o.slug),
    }
}

/// The token of a customer route, for 4.5 `TokenProbe` ([`token_route`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeToken<'a> {
    /// An order token (`/pesanan/{token}`, `/pesanan/{token}/qris.png`, `/bill.svg`,
    /// `/r/{token}`, `/api/orders/{token}` and every route under it).
    Order(&'a str),
    /// A table token (`/q/{table_token}`, `?table_token=` of the menu API, the
    /// `OrderContextInput::Table` of a quote or an order).
    Table(&'a str),
}

/// Runs the service call of a customer token route under 4.5 `TokenProbe` (06 SEC-02 MUST,
/// 5.1): while `client_ip` is blocked it answers 429 RATE_LIMITED (`Retry-After`) without
/// running `call`; after `call`, a not-found answer for a token that is malformed or matches
/// nothing (ORDER_NOT_FOUND for an order token that is no order's; TABLE_QR_INVALID for a table
/// token that is neither a current nor a revoked token) counts one probe, and the probe that
/// exceeds 30 within 10 min answers 429 instead of the 404 and blocks the address for 10 min.
/// A 404 for a known token (a QR image without an active charge, the bill image of a paid
/// order) is not a probe, so a customer on a shared campus IP is never blocked by a stale page.
pub async fn token_route<T, F>(
    s: &AppState,
    client_ip: std::net::IpAddr,
    token: ProbeToken<'_>,
    call: F,
) -> Result<T, AppError>
where
    F: std::future::Future<Output = Result<T, AppError>>,
{
    token_route_for_device(s, client_ip, None, token, call).await
}

/// Like [`token_route`], additionally accepting the SHA-256 hash of an already-present `pm_dev`
/// cookie. When `client_ip` is `TokenProbe`-blocked (for example behind a shared outlet Wi-Fi
/// NAT), an unblocked device that proves ownership of an existing order (`orders.device_hash`
/// matches in constant time) can still view and track its own order without weakening `SEC-02`.
pub async fn token_route_for_device<T, F>(
    s: &AppState,
    client_ip: std::net::IpAddr,
    presented_device_hash: Option<&str>,
    token: ProbeToken<'_>,
    call: F,
) -> Result<T, AppError>
where
    F: std::future::Future<Output = Result<T, AppError>>,
{
    let now = s.now_ms();
    if let Some(dh) = presented_device_hash {
        s.limiter.token_probe_device_guard(dh, now)?;
    }
    if let Err(blocked) = s.limiter.token_probe_guard(client_ip, now)
        && !is_verified_order_owner(s, presented_device_hash, token).await?
    {
        if let Some(dh) = presented_device_hash {
            let _ = s.limiter.token_probe_device_miss(dh, now);
        }
        return Err(blocked);
    }
    let result = call.await;
    if let Err(e) = &result
        && is_token_miss(s, token, e.error_code()).await?
    {
        let ip_res = s.limiter.token_probe_miss(client_ip, now);
        let dev_res = match presented_device_hash {
            Some(dh) => s.limiter.token_probe_device_miss(dh, now),
            None => Ok(()),
        };
        ip_res?;
        dev_res?;
    }
    result
}

/// `true` only when `token` is a valid existing order token whose stored `device_hash` matches
/// `presented_device_hash` in constant time.
async fn is_verified_order_owner(
    s: &AppState,
    presented_device_hash: Option<&str>,
    token: ProbeToken<'_>,
) -> Result<bool, AppError> {
    let (Some(dh), ProbeToken::Order(t)) = (presented_device_hash, token) else {
        return Ok(false);
    };
    if !crate::codes::is_public_token(t) {
        return Ok(false);
    }
    let Some(order) = repo::orders::get_by_token(s.db.read(), t).await? else {
        return Ok(false);
    };
    let Some(stored) = order.device_hash.as_deref() else {
        return Ok(false);
    };
    Ok(bool::from(stored.as_bytes().ct_eq(dh.as_bytes())))
}

/// `true` when a not-found answer was caused by a malformed or unknown token (4.5 TokenProbe).
async fn is_token_miss(
    s: &AppState,
    token: ProbeToken<'_>,
    code: ErrorCode,
) -> Result<bool, AppError> {
    Ok(match (token, code) {
        (ProbeToken::Order(t), ErrorCode::OrderNotFound) => {
            !crate::codes::is_public_token(t)
                || repo::orders::get_by_token(s.db.read(), t).await?.is_none()
        }
        (ProbeToken::Table(t), ErrorCode::TableQrInvalid) => {
            !crate::codes::is_table_token(t)
                || (repo::tables::get_by_token(s.db.read(), t).await?.is_none()
                    && repo::tables::revoked_token(s.db.read(), t).await?.is_none())
        }
        (ProbeToken::Order(_) | ProbeToken::Table(_), _) => false,
    })
}

/// QRIS can be offered (5.2): the outlet setting is on, a merchant name is configured and the
/// gateway supports QRIS (`Config::qris_supported`: Midtrans, or the simulator only with
/// `POS_DEMO=true`; a production simulator is cash only, 06 SEC-25).
pub fn qris_available(s: &AppState, o: &OutletRow) -> bool {
    o.qris_enabled && o.qris_merchant_name.is_some() && s.config.qris_supported()
}

/// Totals from a stored order (amounts are immutable after creation).
pub fn order_totals(o: &OrderRow) -> Totals {
    Totals {
        subtotal: o.subtotal,
        tax: (o.tax_rate_bp > 0).then(|| RateLine {
            label: tax_label(o.tax_rate_bp),
            rate_bp: o.tax_rate_bp,
            amount: o.tax_amount,
        }),
        service: (o.service_rate_bp > 0).then(|| RateLine {
            label: service_label(o.service_rate_bp),
            rate_bp: o.service_rate_bp,
            amount: o.service_amount,
        }),
        qris_fee: 0,
        total: o.total,
        item_count: o.item_count,
    }
}

/// One stored line as every audience sees it.
pub fn order_line(rows: &OrderLineRows) -> OrderLine {
    let (item, options) = rows;
    OrderLine {
        item_id: item.menu_item_id.clone(),
        name: item.name.clone(),
        qty: item.quantity,
        unit_price: item.unit_price,
        options: options
            .iter()
            .map(|o| LineOption {
                option_id: o.option_id.clone(),
                group_name: o.group_name.clone(),
                option_name: o.option_name.clone(),
                price_delta: o.price_delta,
            })
            .collect(),
        option_labels: options.iter().map(|o| o.option_name.clone()).collect(),
        options_price: item.options_price,
        line_total: item.line_total,
        note: item.note.clone(),
    }
}

/// Outlet by id or INTERNAL (an order's outlet always exists).
pub async fn outlet_of(s: &AppState, id: &OutletId) -> Result<OutletRow, AppError> {
    repo::outlets::get_by_id(s.db.read(), id)
        .await?
        .ok_or_else(|| AppError::Internal(format!("outlet {id} missing")))
}

/// Active outlet by slug or 404 OUTLET_NOT_FOUND (malformed slugs never reach SQL). The
/// outlet found is recorded on the request span (`http::log_identity`, 2.12).
pub async fn active_outlet_by_slug(s: &AppState, slug: &str) -> Result<OutletRow, AppError> {
    if !crate::config::is_valid_slug(slug) {
        return Err(AppError::coded(ErrorCode::OutletNotFound));
    }
    let outlet = repo::outlets::get_by_slug(s.db.read(), slug)
        .await?
        .filter(|o| o.is_active)
        .ok_or_else(|| AppError::coded(ErrorCode::OutletNotFound))?;
    crate::http::log_identity(&outlet.id, None);
    Ok(outlet)
}

#[cfg(test)]
mod tests;
