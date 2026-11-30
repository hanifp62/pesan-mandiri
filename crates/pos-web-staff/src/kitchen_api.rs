//! Antrean JSON routes of BUILD_SPEC 5.4 (KitchenOps: every staff role): the board snapshot,
//! forward and return transitions (expected-status guarded, no idempotency key), the 5 s undo,
//! "Panggil Ulang" and the Ada/Habis switches. Kitchen payloads carry no money (06 SEC-58).

use axum::extract::State;
use axum::response::Response;
use pos_core::api::{AvailabilityRequest, TransitionRequest, UndoRequest};
use pos_core::auth::{KitchenOps, RequireRole};
use pos_core::http::ApiJson;
use pos_core::services;
use pos_core::{AppError, AppState};

use crate::common::{ItemPath, OptionPath, OrderPath, ok_json};

type Who = RequireRole<KitchenOps>;

/// `GET /api/staff/queue`: the board (`BoardSnapshot`; a background status read).
pub(crate) async fn queue(State(s): State<AppState>, who: Who) -> Result<Response, AppError> {
    Ok(ok_json(&services::kitchen::board(&s, &who).await?))
}

/// `POST /api/staff/orders/{id}/transition`: "Mulai Siapkan", "Tandai Siap", "Tandai Diambil"
/// and "Kembalikan" (3.4.1; 409 ORDER_STATUS_CONFLICT with `details.current`).
pub(crate) async fn transition(
    State(s): State<AppState>,
    who: Who,
    OrderPath(id): OrderPath,
    ApiJson(req): ApiJson<TransitionRequest>,
) -> Result<Response, AppError> {
    Ok(ok_json(
        &services::kitchen::transition_order(&s, &who, &id, req).await?,
    ))
}

/// `POST /api/staff/orders/{id}/undo`: "Urungkan" within 5 s of a forward step.
pub(crate) async fn undo(
    State(s): State<AppState>,
    who: Who,
    OrderPath(id): OrderPath,
    ApiJson(req): ApiJson<UndoRequest>,
) -> Result<Response, AppError> {
    Ok(ok_json(
        &services::kitchen::undo_transition(&s, &who, &id, req).await?,
    ))
}

/// `POST /api/staff/orders/{id}/announce`: "Panggil Ulang" (one call per 15 s per order).
pub(crate) async fn announce(
    State(s): State<AppState>,
    who: Who,
    OrderPath(id): OrderPath,
) -> Result<Response, AppError> {
    Ok(ok_json(&services::kitchen::announce(&s, &who, &id).await?))
}

/// `POST /api/staff/menu-items/{id}/availability`: the Ada/Habis switch of an item.
pub(crate) async fn item_availability(
    State(s): State<AppState>,
    who: Who,
    ItemPath(id): ItemPath,
    ApiJson(req): ApiJson<AvailabilityRequest>,
) -> Result<Response, AppError> {
    Ok(ok_json(
        &services::kitchen::set_item_availability(&s, &who, &id, req.available).await?,
    ))
}

/// `POST /api/staff/options/{id}/availability`: the Ada/Habis switch of an option.
pub(crate) async fn option_availability(
    State(s): State<AppState>,
    who: Who,
    OptionPath(id): OptionPath,
    ApiJson(req): ApiJson<AvailabilityRequest>,
) -> Result<Response, AppError> {
    Ok(ok_json(
        &services::kitchen::set_option_availability(&s, &who, &id, req.available).await?,
    ))
}
