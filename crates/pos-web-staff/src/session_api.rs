//! Session JSON routes of BUILD_SPEC 5.4: login (the page script's path; the form fallback is
//! `login::login_form`), unlock and logout (`UnlockableSession`: they also work on an
//! idle-locked session), `me`, `summary`, the own PIN change and the staff SSE stream.

use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use pos_core::api::{LoginContext, LoginRequest, OwnPinChangeRequest, UnlockRequest};
use pos_core::auth::{self, AnyStaff, KnownDevice, RequireRole, UnlockableSession};
use pos_core::http::{ApiJson, ClientIp, json_response};
use pos_core::services;
use pos_core::{AppError, AppState};

use crate::common::ok_json;

fn context(
    client_ip: std::net::IpAddr,
    known_device: Option<KnownDevice>,
    headers: &HeaderMap,
) -> LoginContext {
    LoginContext {
        client_ip,
        known_device,
        user_agent_class: auth::user_agent_class(headers),
    }
}

/// `POST /api/staff/login`: 200 `LoginResponse` with the session cookie (and a known-device
/// cookie on a device this staff member has not used yet). The `StaffLogin` limit, the PIN
/// reservation and the lockout live in the service.
pub(crate) async fn login(
    State(s): State<AppState>,
    ClientIp(ip): ClientIp,
    known_device: Option<KnownDevice>,
    headers: HeaderMap,
    ApiJson(req): ApiJson<LoginRequest>,
) -> Result<Response, AppError> {
    let ctx = context(ip, known_device, &headers);
    let outcome = services::auth::login(&s, req, ctx).await?;
    let mut res = json_response(StatusCode::OK, &outcome.response);
    let h = res.headers_mut();
    h.append(
        header::SET_COOKIE,
        auth::session_cookie(&s.config, &outcome.session_token),
    );
    if let Some(device) = &outcome.known_device_token {
        h.append(
            header::SET_COOKIE,
            auth::known_device_cookie(&s.config, device),
        );
    }
    h.append(header::SET_COOKIE, auth::pre_session_cookie(&s.config, ""));
    Ok(res)
}

/// `POST /api/staff/unlock` (`UnlockableSession`, locked or not): the same staff member's PIN
/// under the login lockout rules; 200 `StaffBrief`.
pub(crate) async fn unlock(
    State(s): State<AppState>,
    who: UnlockableSession,
    ClientIp(ip): ClientIp,
    known_device: Option<KnownDevice>,
    headers: HeaderMap,
    ApiJson(req): ApiJson<UnlockRequest>,
) -> Result<Response, AppError> {
    let ctx = context(ip, known_device, &headers);
    let brief = services::auth::unlock_session(&s, &who, &req.pin, ctx).await?;
    Ok(ok_json(&brief))
}

/// `POST /api/staff/logout` (`UnlockableSession`): 204, the session cookie expired and
/// `Clear-Site-Data: "cache"` (also from a locked screen).
pub(crate) async fn logout(
    State(s): State<AppState>,
    who: UnlockableSession,
) -> Result<Response, AppError> {
    services::auth::logout(&s, &who).await?;
    let mut res = StatusCode::NO_CONTENT.into_response();
    let h = res.headers_mut();
    h.append(header::SET_COOKIE, auth::clear_session_cookie(&s.config));
    h.insert("clear-site-data", HeaderValue::from_static("\"cache\""));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(res)
}

/// `GET /api/staff/me` (any role; a status read that never refreshes the idle timer).
pub(crate) async fn me(
    State(s): State<AppState>,
    who: RequireRole<AnyStaff>,
) -> Result<Response, AppError> {
    Ok(ok_json(&services::auth::me(&s, &who).await?))
}

/// `GET /api/staff/summary` (any role): header counts, mode chips and the server clock.
pub(crate) async fn summary(
    State(s): State<AppState>,
    who: RequireRole<AnyStaff>,
) -> Result<Response, AppError> {
    Ok(ok_json(&services::cashier::staff_summary(&s, &who).await?))
}

/// `POST /api/staff/me/pin` (any role): 204; every other session of this account is revoked.
pub(crate) async fn change_pin(
    State(s): State<AppState>,
    who: RequireRole<AnyStaff>,
    ClientIp(ip): ClientIp,
    known_device: Option<KnownDevice>,
    headers: HeaderMap,
    ApiJson(req): ApiJson<OwnPinChangeRequest>,
) -> Result<Response, AppError> {
    let ctx = context(ip, known_device, &headers);
    services::admin_staff::change_own_pin(&s, &who, req, ctx).await?;
    let mut res = StatusCode::NO_CONTENT.into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(res)
}

/// `GET /api/staff/events` (any role): the staff stream of 6.4 (role-filtered, money-free for
/// kitchen sessions; `session.ended` on revocation, expiry or idle lock).
pub(crate) async fn events(
    State(s): State<AppState>,
    who: RequireRole<AnyStaff>,
    ClientIp(ip): ClientIp,
) -> Result<Response, AppError> {
    services::staff_events::staff_events(&s, &who, ip).await
}
