//! Kasir JSON routes and images of BUILD_SPEC 5.4 (CashierOps on every route: owner, manager,
//! cashier; `RequireRole<CashierOps>` is listed first, so a kitchen session gets 403 before any
//! body is read, D2 of the core contract). Cash bills (lookup, hold, confirm, cancel, recreate),
//! late-payment alerts, the takeaway catalog, counter orders with cash or QRIS shown on the
//! cashier screen (check, switch to cash, cancel, demo settlement) and the success panel QR.

use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use pos_core::api::{
    CancelBillRequest, ConfirmCashRequest, CounterOrderRequest, QrTarget, SwitchToCashRequest,
};
use pos_core::auth::{CashierOps, RequireRole};
use pos_core::http::{Idempotency, IdempotencyKey, IdempotentJson, request_hash};
use pos_core::services::{self, ordering::QrImageSource};
use pos_core::{AppError, AppState, ErrorCode};
use serde::Deserialize;

use crate::common::{OrderPath, ok_json};

type Who = RequireRole<CashierOps>;

/// The idempotency input of a bodyless idempotent route (core contract 2.2).
fn bodyless(key: IdempotencyKey, method: &Method, uri: &Uri) -> Idempotency {
    Idempotency {
        key: key.0,
        request_hash: request_hash(method, uri.path(), b""),
    }
}

/// `GET /api/staff/menu`: the takeaway catalog, sold-out items included and flagged.
pub(crate) async fn menu(State(s): State<AppState>, who: Who) -> Result<Response, AppError> {
    Ok(ok_json(&services::cashier::staff_menu(&s, &who).await?))
}

/// `GET /api/staff/bills`: unpaid customer cash bills, newest first (a background status read).
pub(crate) async fn pending_bills(
    State(s): State<AppState>,
    who: Who,
) -> Result<Response, AppError> {
    Ok(ok_json(&services::cashier::pending_bills(&s, &who).await?))
}

/// `GET /api/staff/bills/{code}`: any scanned or typed input (URL-encoded); paid, expired and
/// cancelled bills are data (200), wrong QR kinds 422 BILL_CODE_INVALID with `details.kind`.
pub(crate) async fn bill_lookup(
    State(s): State<AppState>,
    who: Who,
    code: Result<Path<String>, PathRejection>,
) -> Result<Response, AppError> {
    let raw = code.map(|Path(v)| v).map_err(|_| {
        AppError::coded(ErrorCode::BillCodeInvalid)
            .with_details(serde_json::json!({ "kind": "unknown" }))
    })?;
    Ok(ok_json(
        &services::cashier::bill_lookup(&s, &who, &raw).await?,
    ))
}

/// `POST /api/staff/bills/{order_id}/hold`: keeps the bill open while money is counted
/// (`payment_expires_at = max(current, now + 5 min)`); never refreshes the idle timer (4.7).
pub(crate) async fn hold_bill(
    State(s): State<AppState>,
    who: Who,
    OrderPath(id): OrderPath,
) -> Result<Response, AppError> {
    Ok(ok_json(&services::cashier::hold_bill(&s, &who, &id).await?))
}

/// `POST /api/staff/bills/{order_id}/confirm-cash` (`bills.confirm:{order}`).
pub(crate) async fn confirm_cash(
    State(s): State<AppState>,
    who: Who,
    OrderPath(id): OrderPath,
    body: IdempotentJson<ConfirmCashRequest>,
) -> Result<Response, AppError> {
    let (idem, req) = body.into_parts();
    Ok(services::cashier::confirm_cash(&s, &who, &id, req, &idem)
        .await?
        .into_response())
}

/// `POST /api/staff/bills/{order_id}/cancel` (`bills.cancel:{order}`).
pub(crate) async fn cancel_bill(
    State(s): State<AppState>,
    who: Who,
    OrderPath(id): OrderPath,
    body: IdempotentJson<CancelBillRequest>,
) -> Result<Response, AppError> {
    let (idem, req) = body.into_parts();
    Ok(services::cashier::cancel_bill(&s, &who, &id, req, &idem)
        .await?
        .into_response())
}

/// `POST /api/staff/bills/{order_id}/recreate` (`bills.recreate:{order}`, no body): "Buat Ulang
/// Tagihan" for an expired customer cash bill (C-12); 201 `RecreatedBill`.
pub(crate) async fn recreate_bill(
    State(s): State<AppState>,
    who: Who,
    OrderPath(id): OrderPath,
    method: Method,
    uri: Uri,
    key: IdempotencyKey,
) -> Result<Response, AppError> {
    let idem = bodyless(key, &method, &uri);
    Ok(services::cashier::recreate_bill(&s, &who, &id, &idem)
        .await?
        .into_response())
}

/// `GET /api/staff/alerts`: late or double payments of the last 7 days not yet refunded.
pub(crate) async fn alerts(State(s): State<AppState>, who: Who) -> Result<Response, AppError> {
    Ok(ok_json(&services::alerts::staff_alerts(&s, &who).await?))
}

/// `POST /api/staff/orders` (`counter.create:{staff}`): a takeaway order at the counter, paid in
/// cash in the same request or shown as QRIS on the cashier screen; 201 `CounterOrderCreated`.
pub(crate) async fn create_counter_order(
    State(s): State<AppState>,
    who: Who,
    body: IdempotentJson<CounterOrderRequest>,
) -> Result<Response, AppError> {
    let (idem, req) = body.into_parts();
    Ok(
        services::counter::create_counter_order(&s, &who, req, &idem)
            .await?
            .into_response(),
    )
}

/// `GET /api/staff/orders/{id}`: one order of the session outlet (`StaffOrderView`).
pub(crate) async fn staff_order(
    State(s): State<AppState>,
    who: Who,
    OrderPath(id): OrderPath,
) -> Result<Response, AppError> {
    Ok(ok_json(
        &services::cashier::staff_order(&s, &who, &id).await?,
    ))
}

/// `POST /api/staff/orders/{id}/check-payment`: the throttled QRIS check of a counter order.
pub(crate) async fn check_payment(
    State(s): State<AppState>,
    who: Who,
    OrderPath(id): OrderPath,
) -> Result<Response, AppError> {
    Ok(ok_json(
        &services::counter::check_counter_payment(&s, &who, &id).await?,
    ))
}

/// `POST /api/staff/orders/{id}/switch-to-cash` (`counter.cash:{order}`): "Terima Tunai Saja".
pub(crate) async fn switch_to_cash(
    State(s): State<AppState>,
    who: Who,
    OrderPath(id): OrderPath,
    body: IdempotentJson<SwitchToCashRequest>,
) -> Result<Response, AppError> {
    let (idem, req) = body.into_parts();
    Ok(
        services::counter::switch_counter_to_cash(&s, &who, &id, req, &idem)
            .await?
            .into_response(),
    )
}

/// `POST /api/staff/orders/{id}/cancel` (`counter.cancel:{order}`, no body).
pub(crate) async fn cancel_counter_order(
    State(s): State<AppState>,
    who: Who,
    OrderPath(id): OrderPath,
    method: Method,
    uri: Uri,
    key: IdempotencyKey,
) -> Result<Response, AppError> {
    let idem = bodyless(key, &method, &uri);
    Ok(
        services::counter::cancel_counter_order(&s, &who, &id, &idem)
            .await?
            .into_response(),
    )
}

/// `POST /api/demo/staff/orders/{id}/settle`: the simulator settlement of a counter QRIS order
/// (404 unless demo mode with the simulator, 06 SEC-25; the service decides).
pub(crate) async fn demo_settle(
    State(s): State<AppState>,
    who: Who,
    OrderPath(id): OrderPath,
) -> Result<Response, AppError> {
    Ok(ok_json(
        &services::payments::demo_settle_counter(&s, &who, &id).await?,
    ))
}

/// Query of the success panel QR: `?target=receipt` or `?target=tracking`.
#[derive(Debug, Deserialize)]
pub(crate) struct QrQuery {
    target: QrTarget,
}

/// `GET /staff/orders/{order_id}/qr.svg?target=receipt|tracking`: the absolute receipt or
/// tracking URL of a paid order as an SVG QR code (03 S2.9), `no-store`. A malformed id or an
/// unknown target is 404.
pub(crate) async fn order_qr_svg(
    State(s): State<AppState>,
    who: Who,
    OrderPath(id): OrderPath,
    query: Result<Query<QrQuery>, QueryRejection>,
) -> Result<Response, AppError> {
    let Ok(Query(query)) = query else {
        return Err(AppError::coded(ErrorCode::NotFound));
    };
    let url = services::counter::order_qr_target(&s, &who, &id, query.target).await?;
    let svg = pos_ui::qr::qr_svg(&url, 160)
        .ok_or_else(|| AppError::internal("success panel QR does not fit"))?;
    Ok(image(svg.into_string().into_bytes(), "image/svg+xml"))
}

/// `GET /staff/orders/{order_id}/qris.png`: the QRIS of a counter order shown on the cashier
/// screen (same rules as the customer PNG: at least 768 px, 1-bit, `no-store`; a gateway PNG is
/// passed through only from the 7.1 allowlist, which the service applies).
pub(crate) async fn counter_qris_png(
    State(s): State<AppState>,
    who: Who,
    OrderPath(id): OrderPath,
) -> Result<Response, AppError> {
    let bytes = match services::counter::counter_qris_image(&s, &who, &id).await? {
        QrImageSource::Payload(payload) => pos_ui::qr::qr_png(&payload, 768)
            .ok_or_else(|| AppError::internal("QRIS payload does not fit a QR code"))?,
        QrImageSource::Png(bytes) => bytes,
    };
    Ok(image(bytes, "image/png"))
}

fn image(bytes: Vec<u8>, content_type: &'static str) -> Response {
    let mut res = (StatusCode::OK, bytes).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}
