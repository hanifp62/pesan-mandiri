//! Customer JSON and stream routes (BUILD_SPEC 5.3): each validates its path, runs the
//! extractors of `docs/impl/core-contract.md` 2.2 (bodies through `ApiJson` and
//! `IdempotentJson`, never `axum::Json`, 06 SEC-75) and calls one `pos_core::services`
//! function. Errors are the pos-core catalogue JSON (`AppError: IntoResponse`, `no-store`,
//! `Retry-After` on 429 and 503). Token routes run under `services::token_route` (4.5
//! `TokenProbe`); `POST /api/orders/status` takes the `StatusBatch` bucket first.

use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{OriginalUri, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use pos_core::http::{
    ApiJson, ClientIp, CustomerDevice, Idempotency, IdempotencyKey, IdempotentJson,
    PresentedDevice, json_response, request_hash,
};
use pos_core::services::{
    ProbeToken, menu_query, ordering, payments, quote as quoting, token_route,
    token_route_for_device,
};
use pos_core::{
    AppError, AppState, CreateOrderRequest, ErrorCode, OrderContextInput, PaymentRequest,
    QuoteRequest, ReorderRequest, StatusBatchRequest,
};
use serde::Deserialize;

use crate::http::segment;

/// A service result as a JSON response (200 with `no-store`, or the catalogue error).
fn reply<T: serde::Serialize>(result: Result<T, AppError>) -> Response {
    match result {
        Ok(body) => json_response(StatusCode::OK, &body),
        Err(e) => e.into_response(),
    }
}

/// The idempotency input of a route without a body (4.6: the hash covers the method, the
/// concrete path and the empty body).
fn bodyless(key: IdempotencyKey, uri: &OriginalUri) -> Idempotency {
    Idempotency {
        key: key.0,
        request_hash: request_hash(&Method::POST, uri.0.path(), b""),
    }
}

/// Adds the `pm_dev` cookie of a new device to an order creation answer (06 SEC-15).
fn with_device(mut res: Response, device: &CustomerDevice) -> Response {
    if let Some(cookie) = &device.set_cookie {
        res.headers_mut().append(header::SET_COOKIE, cookie.clone());
    }
    res
}

/// The table token of an order context, for `TokenProbe`.
fn table_token(context: &OrderContextInput) -> Option<String> {
    match context {
        OrderContextInput::Table { table_token } => Some(table_token.clone()),
        OrderContextInput::Counter { .. } => None,
    }
}

/// `?table_token=` of the menu snapshot.
#[derive(Debug, Deserialize)]
pub(crate) struct MenuQuery {
    table_token: Option<String>,
}

/// `GET /api/outlets/{slug}/menu` (optional `?table_token=`): the menu snapshot, `no-cache`
/// (the only API response the service worker may keep, D-38). A table token of another outlet
/// is 404 `TABLE_QR_INVALID`.
pub(crate) async fn menu(
    State(s): State<AppState>,
    ClientIp(ip): ClientIp,
    path: Result<Path<String>, PathRejection>,
    query: Result<Query<MenuQuery>, QueryRejection>,
) -> Response {
    let slug = segment(path);
    let token = query.ok().and_then(|Query(q)| q.table_token);
    let result = match token {
        Some(t) => token_route(
            &s,
            ip,
            ProbeToken::Table(&t),
            menu_query::menu_for_table(&s, &t),
        )
        .await
        .and_then(|m| {
            if m.outlet.brief.slug == slug {
                Ok(m)
            } else {
                Err(AppError::coded(ErrorCode::TableQrInvalid))
            }
        }),
        None => menu_query::menu_for_outlet(&s, &slug).await,
    };
    match result {
        Ok(snapshot) => {
            let mut res = (StatusCode::OK, axum::Json(snapshot)).into_response();
            res.headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
            res
        }
        Err(e) => e.into_response(),
    }
}

/// `GET /api/outlets/{slug}/theme.css`: the tenant action color (`pos_ui::brand`), `no-cache`
/// with an `ETag` from the outlet's `updated_at` (5.1).
pub(crate) async fn theme_css(
    State(s): State<AppState>,
    path: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
) -> Response {
    let slug = segment(path);
    match menu_query::theme_css(&s, &slug).await {
        Ok((hex, updated_at)) => {
            let etag = format!("\"t{updated_at}\"");
            let fresh = headers
                .get(header::IF_NONE_MATCH)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.split(',').any(|t| t.trim() == etag));
            let css = pos_ui::brand::theme_css(&pos_ui::brand::brand_tokens(&hex));
            let mut res = if fresh {
                StatusCode::NOT_MODIFIED.into_response()
            } else {
                (StatusCode::OK, css).into_response()
            };
            let h = res.headers_mut();
            h.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/css; charset=utf-8"),
            );
            h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
            if let Ok(v) = HeaderValue::from_str(&etag) {
                h.insert(header::ETAG, v);
            }
            res
        }
        Err(e) => e.into_response(),
    }
}

/// `GET /api/outlets/{slug}/events`: the menu stream (6.4: `availability`, `outlet`, `menu`).
pub(crate) async fn menu_events(
    State(s): State<AppState>,
    ClientIp(ip): ClientIp,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    let slug = segment(path);
    match menu_query::menu_events(&s, &slug, ip).await {
        Ok(stream) => stream,
        Err(e) => e.into_response(),
    }
}

/// `POST /api/orders/quote` (no side effects).
pub(crate) async fn quote(
    State(s): State<AppState>,
    ClientIp(ip): ClientIp,
    ApiJson(req): ApiJson<QuoteRequest>,
) -> Response {
    let result = match table_token(&req.context) {
        Some(t) => token_route(&s, ip, ProbeToken::Table(&t), quoting::quote(&s, &req)).await,
        None => quoting::quote(&s, &req).await,
    };
    reply(result)
}

/// `POST /api/orders`: 201 `OrderCreated` (`orders.create:{outlet}`; 409 `TOTAL_CHANGED`
/// with `details.quote`, `ITEM_SOLD_OUT`; 429 spam limits; 503 `QRIS_UNAVAILABLE`).
pub(crate) async fn place_order(
    State(s): State<AppState>,
    device: CustomerDevice,
    body: IdempotentJson<CreateOrderRequest>,
) -> Response {
    let (idem, req) = body.into_parts();
    let ctx = device.ctx.clone();
    let ip = ctx.client_ip;
    let result = match table_token(&req.context) {
        Some(t) => {
            token_route(
                &s,
                ip,
                ProbeToken::Table(&t),
                ordering::place_order(&s, req, ctx, &idem),
            )
            .await
        }
        None => ordering::place_order(&s, req, ctx, &idem).await,
    };
    match result {
        Ok(created) => with_device(created.into_response(), &device),
        Err(e) => with_device(e.into_response(), &device),
    }
}

/// `POST /api/orders/status`: at most 30 tokens; never a nickname or lines (02 C8).
pub(crate) async fn status_batch(
    State(s): State<AppState>,
    ClientIp(ip): ClientIp,
    ApiJson(req): ApiJson<StatusBatchRequest>,
) -> Response {
    if let Err(e) = s.limiter.status_batch_check(ip, s.now_ms()) {
        return e.into_response();
    }
    reply(ordering::status_batch(&s, &req).await)
}

/// `GET /api/orders/{token}`: the public snapshot.
pub(crate) async fn order(
    State(s): State<AppState>,
    ClientIp(ip): ClientIp,
    PresentedDevice(dev): PresentedDevice,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    let token = segment(path);
    reply(
        token_route_for_device(
            &s,
            ip,
            dev.as_deref(),
            ProbeToken::Order(&token),
            ordering::order_snapshot(&s, &token),
        )
        .await,
    )
}

/// `GET /api/orders/{token}/events`: the order stream (6.4; the sixth stream on one token is
/// 429).
pub(crate) async fn order_events(
    State(s): State<AppState>,
    ClientIp(ip): ClientIp,
    PresentedDevice(dev): PresentedDevice,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    let token = segment(path);
    match token_route_for_device(
        &s,
        ip,
        dev.as_deref(),
        ProbeToken::Order(&token),
        ordering::order_events(&s, &token, ip),
    )
    .await
    {
        Ok(stream) => stream,
        Err(e) => e.into_response(),
    }
}

/// `POST /api/orders/{token}/payment` (`orders.payment:{order}`, 7.4).
pub(crate) async fn change_payment(
    State(s): State<AppState>,
    ClientIp(ip): ClientIp,
    PresentedDevice(dev): PresentedDevice,
    path: Result<Path<String>, PathRejection>,
    body: IdempotentJson<PaymentRequest>,
) -> Response {
    let token = segment(path);
    let (idem, req) = body.into_parts();
    let result = token_route_for_device(
        &s,
        ip,
        dev.as_deref(),
        ProbeToken::Order(&token),
        ordering::change_payment(&s, &token, req.method, &idem),
    )
    .await;
    match result {
        Ok(done) => done.into_response(),
        Err(e) => e.into_response(),
    }
}

/// `POST /api/orders/{token}/check` (1 per 5 s, `PAYMENT_CHECK_TOO_SOON`, C-08).
pub(crate) async fn check_payment(
    State(s): State<AppState>,
    ClientIp(ip): ClientIp,
    PresentedDevice(dev): PresentedDevice,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    let token = segment(path);
    reply(
        token_route_for_device(
            &s,
            ip,
            dev.as_deref(),
            ProbeToken::Order(&token),
            ordering::check_payment(&s, &token),
        )
        .await,
    )
}

/// `POST /api/orders/{token}/extend` (`orders.extend:{order}`).
pub(crate) async fn extend_bill(
    State(s): State<AppState>,
    ClientIp(ip): ClientIp,
    PresentedDevice(dev): PresentedDevice,
    uri: OriginalUri,
    path: Result<Path<String>, PathRejection>,
    key: IdempotencyKey,
) -> Response {
    let token = segment(path);
    let idem = bodyless(key, &uri);
    let result = token_route_for_device(
        &s,
        ip,
        dev.as_deref(),
        ProbeToken::Order(&token),
        ordering::extend_bill(&s, &token, &idem),
    )
    .await;
    match result {
        Ok(done) => done.into_response(),
        Err(e) => e.into_response(),
    }
}

/// `POST /api/orders/{token}/cancel` (`orders.cancel:{order}`; the 7.4 charge exit first).
pub(crate) async fn cancel_order(
    State(s): State<AppState>,
    ClientIp(ip): ClientIp,
    PresentedDevice(dev): PresentedDevice,
    uri: OriginalUri,
    path: Result<Path<String>, PathRejection>,
    key: IdempotencyKey,
) -> Response {
    let token = segment(path);
    let idem = bodyless(key, &uri);
    let result = token_route_for_device(
        &s,
        ip,
        dev.as_deref(),
        ProbeToken::Order(&token),
        ordering::cancel_by_customer(&s, &token, &idem),
    )
    .await;
    match result {
        Ok(done) => done.into_response(),
        Err(e) => e.into_response(),
    }
}

/// `POST /api/orders/{token}/reorder` (`orders.reorder:{order}`; 409 `TOTAL_CHANGED` against
/// `expected_total`, else against the old total).
pub(crate) async fn reorder(
    State(s): State<AppState>,
    device: CustomerDevice,
    path: Result<Path<String>, PathRejection>,
    body: IdempotentJson<ReorderRequest>,
) -> Response {
    let token = segment(path);
    let (idem, req) = body.into_parts();
    let ctx = device.ctx.clone();
    let ip = ctx.client_ip;
    let result = token_route_for_device(
        &s,
        ip,
        device.presented_device_hash(),
        ProbeToken::Order(&token),
        ordering::reorder(&s, &token, req, ctx, &idem),
    )
    .await;
    match result {
        Ok(created) => with_device(created.into_response(), &device),
        Err(e) => with_device(e.into_response(), &device),
    }
}

/// `POST /api/orders/{token}/forget-name` (06 SEC-85; idempotent by value).
pub(crate) async fn forget_name(
    State(s): State<AppState>,
    ClientIp(ip): ClientIp,
    PresentedDevice(dev): PresentedDevice,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    let token = segment(path);
    reply(
        token_route_for_device(
            &s,
            ip,
            dev.as_deref(),
            ProbeToken::Order(&token),
            ordering::forget_name(&s, &token),
        )
        .await,
    )
}

/// `POST /api/demo/orders/{token}/settle`: 404 unless `POS_DEMO=true` with the simulator
/// (06 SEC-25; the service decides).
pub(crate) async fn demo_settle(
    State(s): State<AppState>,
    ClientIp(ip): ClientIp,
    PresentedDevice(dev): PresentedDevice,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    let token = segment(path);
    reply(
        token_route_for_device(
            &s,
            ip,
            dev.as_deref(),
            ProbeToken::Order(&token),
            payments::demo_settle(&s, &token),
        )
        .await,
    )
}

/// `POST /api/demo/orders/{token}/fail`: a simulator `deny` (same rule as settle).
pub(crate) async fn demo_fail(
    State(s): State<AppState>,
    ClientIp(ip): ClientIp,
    PresentedDevice(dev): PresentedDevice,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    let token = segment(path);
    reply(
        token_route_for_device(
            &s,
            ip,
            dev.as_deref(),
            ProbeToken::Order(&token),
            payments::demo_fail(&s, &token),
        )
        .await,
    )
}
