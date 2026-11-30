//! HTTP plumbing shared by every web crate (05 3.13, 3.14, 7.1, 8.3): the exact CSRF guard,
//! the `Host` allowlist, the client IP, JSON bodies with our error format, and idempotency.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{
    ConnectInfo, FromRef, FromRequest, FromRequestParts, Multipart, Request, State,
};
use axum::http::request::Parts;
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};

use crate::config::{AppEnv, Config, TrustedProxy};
use crate::domain::{OutletId, StaffId};
use crate::error::{AppError, ErrorCode};
use crate::state::AppState;

/// The Midtrans notification route: the only path exempt from the CSRF guard.
pub const MIDTRANS_WEBHOOK_PATH: &str = "/api/payments/midtrans/notify";

/// Configuration of [`csrf_guard`].
#[derive(Clone, Debug)]
pub struct CsrfConfig {
    /// The exact origin of `POS_PUBLIC_BASE_URL`.
    pub origin: Arc<str>,
    /// Server-to-server paths (the webhook).
    pub exempt_paths: &'static [&'static str],
}

impl CsrfConfig {
    /// Origin from `POS_PUBLIC_BASE_URL`, webhook exempt.
    pub fn from_config(cfg: &Config) -> Self {
        Self {
            origin: cfg.public_base_url.as_str().into(),
            exempt_paths: &[MIDTRANS_WEBHOOK_PATH],
        }
    }
}

/// Exact cross-origin guard (06 SEC-45): an unsafe request passes only with
/// `Sec-Fetch-Site: same-origin`, or, when that header is absent, with `Origin` equal to the
/// configured public origin. `same-site`, `cross-site`, `none` and header-less requests are
/// rejected, except the exempt server-to-server paths (the Midtrans webhook).
pub async fn csrf_guard(State(cfg): State<CsrfConfig>, req: Request, next: Next) -> Response {
    let safe = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if safe || cfg.exempt_paths.contains(&req.uri().path()) {
        return next.run(req).await;
    }
    let fetch_site = req
        .headers()
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok());
    let origin = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok());
    let allowed = match fetch_site {
        Some(site) => site == "same-origin",
        None => origin == Some(cfg.origin.as_ref()),
    };
    if allowed {
        next.run(req).await
    } else {
        tracing::warn!(
            security = true,
            event = "csrf_rejected",
            check = "origin",
            "cross-origin unsafe request refused"
        );
        AppError::coded(ErrorCode::CsrfRejected).into_response()
    }
}

/// Configuration of [`host_guard`].
#[derive(Clone, Debug)]
pub struct HostConfig {
    /// `host[:port]` of `POS_PUBLIC_BASE_URL`.
    pub authority: Arc<str>,
    /// Allow `localhost` and `127.0.0.1` on any port (not in production; 2.12 item 5).
    pub allow_localhost: bool,
    /// Paths that skip the check (`/healthz`).
    pub exempt_paths: &'static [&'static str],
}

impl HostConfig {
    /// From `POS_PUBLIC_BASE_URL`; localhost allowed outside production; `/healthz` exempt.
    pub fn from_config(cfg: &Config) -> Self {
        Self {
            authority: cfg.public_base_url.authority().into(),
            allow_localhost: cfg.env != AppEnv::Production,
            exempt_paths: &["/healthz"],
        }
    }

    /// `true` when `host` (a `Host` header value) is allowed.
    pub fn allows(&self, host: &str) -> bool {
        let host = host.trim().to_ascii_lowercase();
        if host == *self.authority {
            return true;
        }
        if !self.allow_localhost {
            return false;
        }
        let name = if host.starts_with('[') {
            host.split_once(']')
                .map(|(h, _)| format!("{h}]"))
                .unwrap_or_default()
        } else {
            host.split(':').next().unwrap_or_default().to_owned()
        };
        matches!(name.as_str(), "localhost" | "127.0.0.1")
    }
}

/// `Host` allowlist (06 SEC-51): anything else gets 421 HOST_NOT_ALLOWED.
pub async fn host_guard(State(cfg): State<HostConfig>, req: Request, next: Next) -> Response {
    if cfg.exempt_paths.contains(&req.uri().path()) {
        return next.run(req).await;
    }
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
        .or_else(|| req.uri().authority().map(|a| a.as_str().to_owned()));
    match host {
        Some(h) if cfg.allows(&h) => next.run(req).await,
        _ => {
            // the header value is attacker-chosen and never logged
            tracing::warn!(
                security = true,
                event = "host_rejected",
                "host not in the allowlist"
            );
            AppError::coded(ErrorCode::HostNotAllowed).into_response()
        }
    }
}

/// Client address: the socket peer (`ConnectInfo<SocketAddr>`), or, when the peer is inside
/// `POS_TRUSTED_PROXIES`, the rightmost `X-Forwarded-For` entry that is not a trusted proxy
/// (06 SEC-67). Falls back to 0.0.0.0 (tests via `oneshot` have no ConnectInfo).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientIp(pub IpAddr);

/// The client IP rule as a pure function.
pub fn client_ip(peer: Option<IpAddr>, forwarded_for: &[&str], trusted: &[TrustedProxy]) -> IpAddr {
    let Some(peer) = peer.map(|p| p.to_canonical()) else {
        return IpAddr::V4(Ipv4Addr::UNSPECIFIED);
    };
    let is_trusted = |ip: IpAddr| trusted.iter().any(|t| t.contains(ip));
    if !is_trusted(peer) {
        return peer;
    }
    let mut chain: Vec<IpAddr> = forwarded_for
        .iter()
        .flat_map(|v| v.split(','))
        .filter_map(|s| s.trim().parse::<IpAddr>().ok())
        .map(|ip| ip.to_canonical())
        .collect();
    while let Some(ip) = chain.pop() {
        if !is_trusted(ip) {
            return ip;
        }
    }
    peer
}

impl<S> FromRequestParts<S> for ClientIp
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let app = AppState::from_ref(state);
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ConnectInfo(addr)| addr.ip());
        let forwarded: Vec<&str> = parts
            .headers
            .get_all("x-forwarded-for")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .collect();
        Ok(Self(client_ip(
            peer,
            &forwarded,
            &app.config.trusted_proxies,
        )))
    }
}

/// Records who a request concerns on the current span (BUILD_SPEC 2.12, 06 SEC-77): the
/// internal `outlet_id` and, when a staff member is identified, the internal `staff_id`.
/// pos-server's request span declares both fields empty, so every later line of the request,
/// its `http_response` access line included, carries them. pos-core calls it where it
/// resolves them: the session extractors (staff and outlet of a live session), a successful
/// staff login, and the public lookups by outlet slug, table token, order token and the
/// payment of a gateway notification (outlet only). Only internal UUIDs are recorded, never a
/// staff code, a name or a token. Outside a span that declares the fields (jobs, the CLI,
/// tests) it does nothing; a second call overwrites the first.
pub fn log_identity(outlet: &OutletId, staff: Option<&StaffId>) {
    let span = tracing::Span::current();
    span.record(LOG_OUTLET_ID, outlet.as_str());
    if let Some(staff) = staff {
        span.record(LOG_STAFF_ID, staff.as_str());
    }
    #[cfg(test)]
    logged_identity::push(outlet, staff);
}

/// The request span field of [`log_identity`] for the outlet (BUILD_SPEC 2.12 `outlet_id`).
const LOG_OUTLET_ID: &str = "outlet_id";
/// The request span field of [`log_identity`] for the staff member (2.12 `staff_id`).
const LOG_STAFF_ID: &str = "staff_id";

/// What [`log_identity`] was given on this thread, for pos-core's tests: `tracing` does not
/// export the span type a subscriber needs to answer `Span::current()`, and pos-core has no
/// subscriber crate, so its tests read the identity here. pos-server's tests and its JSON log
/// show the span itself.
#[cfg(test)]
pub(crate) mod logged_identity {
    use std::cell::RefCell;

    use crate::domain::{OutletId, StaffId};

    thread_local! {
        static SEEN: RefCell<Vec<(OutletId, Option<StaffId>)>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn push(outlet: &OutletId, staff: Option<&StaffId>) {
        SEEN.with(|seen| seen.borrow_mut().push((outlet.clone(), staff.cloned())));
    }

    /// Everything recorded on this thread since the last call, oldest first.
    pub(crate) fn take() -> Vec<(OutletId, Option<StaffId>)> {
        SEEN.with(|seen| std::mem::take(&mut *seen.borrow_mut()))
    }
}

/// `Idempotency-Key` header (4.6): 16 to 64 characters of `[A-Za-z0-9_-]` (clients send
/// `crypto.randomUUID()`), stored exactly as sent. Missing => 400 IDEMPOTENCY_KEY_REQUIRED
/// (06 SEC-13); malformed => 400 INVALID_REQUEST.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdempotencyKey(pub String);

impl IdempotencyKey {
    /// Validates a header value.
    pub fn parse(raw: &str) -> Result<Self, AppError> {
        let valid = (16..=64).contains(&raw.len())
            && raw
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if valid {
            Ok(Self(raw.to_owned()))
        } else {
            Err(AppError::coded(ErrorCode::InvalidRequest))
        }
    }

    fn from_parts(parts: &Parts) -> Result<Self, AppError> {
        match parts.headers.get("idempotency-key") {
            None => Err(AppError::coded(ErrorCode::IdempotencyKeyRequired)),
            Some(v) => Self::parse(v.to_str().unwrap_or_default()),
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for IdempotencyKey {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Self::from_parts(parts)
    }
}

/// What services receive for an idempotent call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Idempotency {
    /// The key.
    pub key: String,
    /// SHA-256 hex of (method, concrete request path, body bytes); [`IdempotentJson`] leaves a
    /// top-level `step_up_pin` out of the body ([`request_hash_without_pin`]).
    pub request_hash: String,
}

/// Reads the raw body once: SHA-256 of (method, concrete request path without the query, body
/// bytes) for the request hash (4.6: a key reused for another order never replays the first
/// order's result), with a top-level `step_up_pin` left out of the body
/// ([`request_hash_without_pin`], 06 SEC-38), then deserializes `T` (415 if not
/// `application/json`, 400 INVALID_REQUEST on bad JSON or unknown fields).
#[derive(Debug)]
pub struct IdempotentJson<T> {
    /// The key.
    pub key: IdempotencyKey,
    /// Request hash.
    pub request_hash: String,
    /// The body.
    pub body: T,
}

impl<T> IdempotentJson<T> {
    /// Splits into what services receive and the body.
    pub fn into_parts(self) -> (Idempotency, T) {
        (
            Idempotency {
                key: self.key.0,
                request_hash: self.request_hash,
            },
            self.body,
        )
    }
}

/// SHA-256 hex of method, concrete request path (no query) and body (4.6).
pub fn request_hash(method: &Method, path: &str, body: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(method.as_str().as_bytes());
    h.update(b"\n");
    h.update(path.as_bytes());
    h.update(b"\n");
    h.update(body);
    hex::encode(h.finalize())
}

/// The body member that carries an owner PIN (4.7 step-up; `VoidRequest.step_up_pin`).
const STEP_UP_PIN: &str = "step_up_pin";

/// The request hash that [`IdempotentJson`] stores: [`request_hash`] over the body, except that
/// a JSON object body with a top-level `step_up_pin` member is hashed without it (the rest of
/// the object re-serialized, so one body always gives one digest). A plain SHA-256 over a body
/// that holds a 6-digit owner PIN, kept 24 h in `idempotency_keys` and in the backups, gives
/// the PIN back to an offline search in seconds, which the peppered PIN hash exists to prevent
/// (06 SEC-38; ADM-V01). Leaving the PIN out never lets a wrong PIN replay a stored result:
/// every route whose body carries `step_up_pin` (the void, 4.6) verifies the PIN before it
/// reads the key, and a failed step-up stores no key. Any other body (no such member, not an
/// object, not JSON) hashes exactly as [`request_hash`]. Web crates that build an idempotency
/// digest for a form can call it with the same JSON.
pub fn request_hash_without_pin(method: &Method, path: &str, body: &[u8]) -> String {
    if let Ok(serde_json::Value::Object(mut members)) =
        serde_json::from_slice::<serde_json::Value>(body)
        && members.remove(STEP_UP_PIN).is_some()
    {
        let rest = serde_json::Value::Object(members).to_string();
        return request_hash(method, path, rest.as_bytes());
    }
    request_hash(method, path, body)
}

fn is_json(parts: &Parts) -> bool {
    parts
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|mime| {
            let mime = mime.trim().to_ascii_lowercase();
            mime == "application/json"
                || (mime.starts_with("application/") && mime.ends_with("+json"))
        })
}

fn body_error(e: BytesRejection) -> AppError {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        AppError::coded(ErrorCode::PayloadTooLarge)
    } else {
        AppError::coded(ErrorCode::InvalidRequest)
    }
}

/// Parses JSON without leaking serde's schema hints: any syntax, unknown-field, missing-field
/// or type error is 400 INVALID_REQUEST (06 SEC-75). Semantic checks after parsing answer 422
/// VALIDATION_FAILED with `fields`.
pub fn parse_json<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, AppError> {
    serde_json::from_slice(bytes).map_err(|e| {
        // Only the category and position: serde's text can echo body content.
        tracing::debug!(
            event = "json_body_rejected",
            category = ?e.classify(),
            line = e.line(),
            column = e.column(),
            "json body rejected"
        );
        AppError::coded(ErrorCode::InvalidRequest)
    })
}

impl<S, T> FromRequest<S> for IdempotentJson<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = AppError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let (parts, body) = req.into_parts();
        let key = IdempotencyKey::from_parts(&parts)?;
        if !is_json(&parts) {
            return Err(AppError::coded(ErrorCode::UnsupportedMediaType));
        }
        let path = parts.uri.path().to_owned();
        let method = parts.method.clone();
        let req = Request::from_parts(parts, body);
        let bytes = Bytes::from_request(req, state).await.map_err(body_error)?;
        let request_hash = request_hash_without_pin(&method, &path, &bytes);
        let body = parse_json(&bytes)?;
        Ok(Self {
            key,
            request_hash,
            body,
        })
    }
}

/// JSON body extractor with our error format: 415 UNSUPPORTED_MEDIA_TYPE unless
/// `application/json`, 413 PAYLOAD_TOO_LARGE over the body limit, 400 INVALID_REQUEST on bad
/// JSON or unknown fields (never serde's message, 06 SEC-75). Use instead of `axum::Json`
/// for every `/api` request body.
#[derive(Debug, Clone)]
pub struct ApiJson<T>(pub T);

impl<S, T> FromRequest<S> for ApiJson<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = AppError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let (parts, body) = req.into_parts();
        if !is_json(&parts) {
            return Err(AppError::coded(ErrorCode::UnsupportedMediaType));
        }
        let req = Request::from_parts(parts, body);
        let bytes = Bytes::from_request(req, state).await.map_err(body_error)?;
        Ok(Self(parse_json(&bytes)?))
    }
}

/// Form DTOs carry their token in a field named `_csrf` (as `LoginForm` does).
pub trait FormCsrf {
    /// The submitted `_csrf` value.
    fn csrf(&self) -> &str;
}

/// The session's synchronizer token, stored in the request extensions by the staff session
/// extractors (`auth::StaffSession`, `auth::UnlockableSession`, `auth::RequireRole`) for
/// [`StaffForm`] and [`StaffPhotoForm`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionCsrf(pub String);

fn content_type_is(parts: &Parts, wanted: &str) -> bool {
    parts
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|mime| mime.trim().eq_ignore_ascii_case(wanted))
}

fn session_csrf(parts: &Parts) -> Result<String, AppError> {
    parts
        .extensions
        .get::<SessionCsrf>()
        .map(|c| c.0.clone())
        .ok_or_else(|| AppError::internal("staff form read without a session extractor"))
}

fn form_csrf_rejected() -> AppError {
    tracing::warn!(
        security = true,
        event = "csrf_rejected",
        check = "form",
        "_csrf missing or wrong"
    );
    AppError::coded(ErrorCode::CsrfRejected)
}

fn check_form_csrf(expected: &str, presented: &str) -> Result<(), AppError> {
    if !presented.is_empty() && crate::auth::ct_eq(presented, expected) {
        Ok(())
    } else {
        Err(form_csrf_rejected())
    }
}

/// A no-JS staff form (4.1): `application/x-www-form-urlencoded` only (415 otherwise); the
/// `_csrf` field is compared first with the token the session extractor stored, in constant
/// time (missing, empty or different: 403 CSRF_REJECTED, whatever else the body holds); then
/// `T` is deserialized (400 INVALID_REQUEST, never serde's text). Listed after the session
/// extractor (06 SEC-36); without one it answers 500.
#[derive(Debug, Clone)]
pub struct StaffForm<T: DeserializeOwned + FormCsrf>(pub T);

impl<S, T> FromRequest<S> for StaffForm<T>
where
    S: Send + Sync,
    T: DeserializeOwned + FormCsrf,
{
    type Rejection = AppError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        const URLENCODED: &str = "application/x-www-form-urlencoded";
        #[derive(serde::Deserialize)]
        struct Probe {
            #[serde(rename = "_csrf", default)]
            csrf: String,
        }
        let (parts, body) = req.into_parts();
        let expected = session_csrf(&parts)?;
        if !content_type_is(&parts, URLENCODED) {
            return Err(AppError::coded(ErrorCode::UnsupportedMediaType));
        }
        let bytes = match Bytes::from_request(Request::from_parts(parts, body), state).await {
            Ok(b) => b,
            Err(e) if e.status() == StatusCode::PAYLOAD_TOO_LARGE => {
                return Err(AppError::coded(ErrorCode::PayloadTooLarge));
            }
            Err(_) => return Err(AppError::coded(ErrorCode::InvalidRequest)),
        };
        let replay = || {
            Request::post("/")
                .header(header::CONTENT_TYPE, URLENCODED)
                .body(axum::body::Body::from(bytes.clone()))
                .map_err(|_| AppError::internal("form replay request"))
        };
        let invalid = |_| {
            tracing::debug!(event = "form_body_rejected", "form body rejected");
            AppError::coded(ErrorCode::InvalidRequest)
        };
        // the token first: a missing or wrong `_csrf` is 403 whatever else the body holds
        let axum::Form(probe) = axum::Form::<Probe>::from_request(replay()?, &())
            .await
            .map_err(invalid)?;
        check_form_csrf(&expected, &probe.csrf)?;
        let axum::Form(value) = axum::Form::<T>::from_request(replay()?, &())
            .await
            .map_err(invalid)?;
        check_form_csrf(&expected, value.csrf())?;
        Ok(Self(value))
    }
}

/// The no-JS photo upload (4.1, 5.9): `multipart/form-data` whose first part is the text field
/// `_csrf` (checked like [`StaffForm`] before the file is read) and whose second and last part
/// is the file field `photo` (at most 3 MB: 413 UPLOAD_TOO_LARGE). A missing, misnamed or
/// extra part is 422 VALIDATION_FAILED (field `photo`); a body that is not multipart is 415.
#[derive(Debug, Clone)]
pub struct StaffPhotoForm {
    /// The file bytes, unvalidated (the upload service checks the magic bytes and size).
    pub bytes: Bytes,
}

fn photo_field_error() -> AppError {
    AppError::field("photo", "invalid", crate::text::PHOTO_FIELD_MSG)
}

impl<S> FromRequest<S> for StaffPhotoForm
where
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let (parts, body) = req.into_parts();
        let expected = session_csrf(&parts)?;
        if !content_type_is(&parts, "multipart/form-data") {
            return Err(AppError::coded(ErrorCode::UnsupportedMediaType));
        }
        let req = Request::from_parts(parts, body);
        let mut form = Multipart::from_request(req, state)
            .await
            .map_err(|_| AppError::coded(ErrorCode::InvalidRequest))?;
        let multipart_error = |e: axum::extract::multipart::MultipartError| {
            if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
                AppError::coded(ErrorCode::UploadTooLarge)
            } else {
                AppError::coded(ErrorCode::InvalidRequest)
            }
        };
        let first = form.next_field().await.map_err(multipart_error)?;
        let Some(first) = first.filter(|f| f.name() == Some("_csrf") && f.file_name().is_none())
        else {
            return Err(form_csrf_rejected());
        };
        let presented = first.text().await.map_err(multipart_error)?;
        check_form_csrf(&expected, presented.trim())?;
        let Some(mut photo) = form.next_field().await.map_err(multipart_error)? else {
            return Err(photo_field_error());
        };
        if photo.name() != Some("photo") {
            return Err(photo_field_error());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = photo.chunk().await.map_err(multipart_error)? {
            if bytes.len() + chunk.len() > crate::domain::limits::PHOTO_MAX_BYTES {
                return Err(AppError::coded(ErrorCode::UploadTooLarge));
            }
            bytes.extend_from_slice(&chunk);
        }
        drop(photo);
        if form.next_field().await.map_err(multipart_error)?.is_some() {
            return Err(photo_field_error());
        }
        if bytes.is_empty() {
            return Err(photo_field_error());
        }
        Ok(Self {
            bytes: Bytes::from(bytes),
        })
    }
}

/// The customer device for the spam limits (06 SEC-15): reads `pm_dev` (22 base64url chars)
/// or creates one with `codes::device_token()`. Handlers add `set_cookie` (8.F attributes) to
/// the response when it is `Some`.
#[derive(Debug, Clone)]
pub struct CustomerDevice {
    /// Client IP and the SHA-256 of the device token.
    pub ctx: crate::services::ordering::CustomerCtx,
    /// `Set-Cookie` value for a newly created device token.
    pub set_cookie: Option<HeaderValue>,
}

impl CustomerDevice {
    /// SHA-256 hash of a `pm_dev` cookie already presented by the client, or `None` when a fresh
    /// cookie was minted on this request.
    pub fn presented_device_hash(&self) -> Option<&str> {
        self.set_cookie
            .is_none()
            .then_some(self.ctx.device_hash.as_deref())
            .flatten()
    }
}

/// SHA-256 hash of an existing valid `pm_dev` cookie presented by the client without minting a
/// new cookie. Used by order routes to preserve legitimate owner access under shared NAT while
/// keeping `TokenProbe` strict for anonymous probers.
#[derive(Debug, Clone, Default)]
pub struct PresentedDevice(pub Option<String>);

impl<S> FromRequestParts<S> for PresentedDevice
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let app = AppState::from_ref(state);
        let name = app.config.customer_device_cookie_name();
        let hash = crate::auth::read_cookie(&parts.headers, name)
            .filter(|v| crate::codes::is_public_token(v))
            .map(crate::auth::token_hash);
        Ok(Self(hash))
    }
}

impl<S> FromRequestParts<S> for CustomerDevice
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let app = AppState::from_ref(state);
        let Ok(ClientIp(client_ip)) = ClientIp::from_request_parts(parts, state).await;
        let name = app.config.customer_device_cookie_name();
        let existing = crate::auth::read_cookie(&parts.headers, name)
            .filter(|v| crate::codes::is_public_token(v))
            .map(str::to_owned);
        let (token, set_cookie) = match existing {
            Some(token) => (token, None),
            None => {
                let token = crate::codes::device_token()
                    .map_err(|e| AppError::internal(format!("device token: {e}")))?;
                let cookie = crate::auth::customer_device_cookie(&app.config, &token);
                (token, Some(cookie))
            }
        };
        Ok(Self {
            ctx: crate::services::ordering::CustomerCtx {
                client_ip,
                device_hash: Some(crate::auth::token_hash(&token)),
            },
            set_cookie,
        })
    }
}

/// A JSON success response with `Cache-Control: no-store` (05 7.1).
pub fn json_response<T: Serialize>(status: StatusCode, body: &T) -> Response {
    let mut res = (status, Json(body)).into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// Result of an idempotent service call.
#[derive(Debug, Clone, PartialEq)]
pub enum Idempotent<T> {
    /// First execution.
    Fresh {
        /// 200 or 201.
        status: StatusCode,
        /// The resource.
        body: T,
    },
    /// Replay: same status, current representation of the stored resource (or the stored
    /// body), plus the header `Idempotency-Replayed: true`.
    Replayed {
        /// The original status.
        status: StatusCode,
        /// The body to send.
        body: serde_json::Value,
    },
}

impl<T: Serialize> IntoResponse for Idempotent<T> {
    fn into_response(self) -> Response {
        match self {
            Self::Fresh { status, body } => json_response(status, &body),
            Self::Replayed { status, body } => {
                let mut res = json_response(status, &body);
                res.headers_mut()
                    .insert("idempotency-replayed", HeaderValue::from_static("true"));
                res
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_ip_rule() {
        let trusted = [TrustedProxy::parse("127.0.0.1/32").unwrap()];
        let peer: IpAddr = "127.0.0.1".parse().unwrap();
        // behind the trusted proxy: rightmost untrusted entry wins (spoofed left entries ignored)
        assert_eq!(
            client_ip(Some(peer), &["6.6.6.6, 10.1.2.3", "127.0.0.1"], &trusted),
            "10.1.2.3".parse::<IpAddr>().unwrap()
        );
        // an untrusted peer's header is ignored
        let outsider: IpAddr = "203.0.113.9".parse().unwrap();
        assert_eq!(client_ip(Some(outsider), &["1.2.3.4"], &trusted), outsider);
        // no ConnectInfo (oneshot tests)
        assert_eq!(
            client_ip(None, &[], &trusted),
            IpAddr::V4(Ipv4Addr::UNSPECIFIED)
        );
        // trusted peer without a usable header
        assert_eq!(client_ip(Some(peer), &["garbage"], &trusted), peer);
    }

    #[test]
    fn idempotency_keys_follow_4_6() {
        let k = uuid::Uuid::new_v4().to_string();
        assert_eq!(IdempotencyKey::parse(&k).unwrap().0, k);
        let upper = k.to_uppercase();
        assert_eq!(
            IdempotencyKey::parse(&upper).unwrap().0,
            upper,
            "stored exactly as sent"
        );
        for ok in ["abcdefghijklmnop", "A_b-C_d-0123456789", &"x".repeat(64)] {
            assert!(IdempotencyKey::parse(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "abc",
            "abcdefghijklmno",
            &"x".repeat(65),
            "has space inside 01",
            "dots.are.not.allowed",
        ] {
            assert_eq!(
                IdempotencyKey::parse(bad).unwrap_err().error_code(),
                ErrorCode::InvalidRequest,
                "{bad}"
            );
        }
        let h1 = request_hash(&Method::POST, "/api/orders", b"{}");
        assert_eq!(h1.len(), 64);
        assert_ne!(h1, request_hash(&Method::POST, "/api/orders", b"{ }"));
    }

    #[test]
    fn host_allowlist() {
        let cfg = HostConfig {
            authority: "pos.example.id".into(),
            allow_localhost: false,
            exempt_paths: &["/healthz"],
        };
        assert!(cfg.allows("pos.example.id"));
        assert!(cfg.allows("POS.EXAMPLE.ID"));
        assert!(!cfg.allows("pos.example.id:8443"));
        assert!(!cfg.allows("evil.example"));
        assert!(!cfg.allows("localhost:8080"));
        let dev = HostConfig {
            allow_localhost: true,
            ..cfg
        };
        assert!(dev.allows("localhost:8080"));
        assert!(dev.allows("127.0.0.1:3000"));
        assert!(
            !dev.allows("[::1]:8080"),
            "2.12 item 5 lists localhost and 127.0.0.1 only"
        );
        assert!(!dev.allows("localhost.evil.example"));
    }

    #[tokio::test]
    async fn extractors_map_errors_to_our_codes() {
        use axum::body::Body;
        use axum::routing::post;
        use tower::ServiceExt;

        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Body1 {
            #[expect(dead_code, reason = "only deserialization is under test")]
            a: i64,
        }
        let app = axum::Router::new()
            .route(
                "/plain",
                post(|ApiJson(_b): ApiJson<Body1>| async { StatusCode::NO_CONTENT }),
            )
            .route(
                "/idem/{id}",
                post(|j: IdempotentJson<Body1>| async move {
                    let (idem, _) = j.into_parts();
                    idem.request_hash
                }),
            );
        let call = |uri: &str, ct: Option<&str>, key: Option<&str>, body: &'static str| {
            let mut b = Request::post(uri);
            if let Some(ct) = ct {
                b = b.header(header::CONTENT_TYPE, ct);
            }
            if let Some(key) = key {
                b = b.header("idempotency-key", key);
            }
            b.body(Body::from(body)).unwrap()
        };
        let r = app
            .clone()
            .oneshot(call("/plain", Some("application/json"), None, r#"{"a":1}"#))
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 204);
        let r = app
            .clone()
            .oneshot(call("/plain", Some("text/plain"), None, r#"{"a":1}"#))
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 415);
        let r = app
            .clone()
            .oneshot(call(
                "/plain",
                Some("application/json"),
                None,
                r#"{"a":1,"b":2}"#,
            ))
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 400, "unknown field is INVALID_REQUEST");
        let bytes = axum::body::to_bytes(r.into_body(), 1 << 16).await.unwrap();
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(
            !text.contains("unknown field"),
            "serde hints never leak: {text}"
        );
        let r = app
            .clone()
            .oneshot(call(
                "/idem/1",
                Some("application/json"),
                None,
                r#"{"a":1}"#,
            ))
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 400, "missing key (06 SEC-13)");
        let key = uuid::Uuid::new_v4().to_string();
        let r = app
            .clone()
            .oneshot(call(
                "/idem/1",
                Some("application/json"),
                Some(&key),
                r#"{"a":1}"#,
            ))
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 200);
        let bytes = axum::body::to_bytes(r.into_body(), 1 << 16).await.unwrap();
        let expected = request_hash(&Method::POST, "/idem/1", br#"{"a":1}"#);
        assert_eq!(
            bytes,
            expected.as_bytes(),
            "hash uses the concrete path (4.6)"
        );
        let r = app
            .clone()
            .oneshot(call(
                "/idem/2?x=1",
                Some("application/json"),
                Some(&key),
                r#"{"a":1}"#,
            ))
            .await
            .unwrap();
        let bytes = axum::body::to_bytes(r.into_body(), 1 << 16).await.unwrap();
        assert_ne!(
            bytes,
            expected.as_bytes(),
            "another order's path never shares the hash"
        );
        assert_eq!(
            bytes,
            request_hash(&Method::POST, "/idem/2", br#"{"a":1}"#).as_bytes(),
            "the query is not part of the hash"
        );
    }

    #[test]
    fn the_stored_digest_carries_nothing_about_the_owner_pin() {
        // ADM-V01 (06 SEC-38): the digest of a body with `step_up_pin` is the digest of the
        // same body without it, so no stored row can be searched for the PIN
        let path = "/api/admin/orders/0b6f2c1e-0000-4000-8000-000000000001/void";
        let post = |body: &str| request_hash_without_pin(&Method::POST, path, body.as_bytes());
        let with_pin = |pin: &str, reason: &str| {
            format!(
                r#"{{"reason":"{reason}","approver_staff_id":null,"step_up_pin":"{pin}","refund":"cash_returned"}}"#
            )
        };
        let digest = post(&with_pin("111111", "Salah input"));
        assert_eq!(digest, post(&with_pin("582047", "Salah input")));
        assert_eq!(
            digest,
            request_hash(
                &Method::POST,
                path,
                br#"{"approver_staff_id":null,"reason":"Salah input","refund":"cash_returned"}"#
            ),
            "the body without the member, re-serialized"
        );
        assert_ne!(
            digest,
            request_hash(
                &Method::POST,
                path,
                with_pin("111111", "Salah input").as_bytes()
            ),
            "never the plain digest of the body that holds the PIN"
        );
        assert_ne!(
            digest,
            post(&with_pin("111111", "Dobel input")),
            "the rest of the body still tells two voids apart"
        );
        assert_eq!(
            post(r#"{"reason":"Salah input","step_up_pin":null}"#),
            post(r#"{"reason":"Salah input"}"#)
        );
        // any other body hashes exactly as `request_hash` (4.6)
        for raw in [
            r#"{"a":1}"#,
            r#"{ "b" : [1, 2], "a": "x" }"#,
            r#"{"nested":{"step_up_pin":"111111"}}"#,
            r#"["step_up_pin","111111"]"#,
            "not json",
            "",
        ] {
            assert_eq!(
                post(raw),
                request_hash(&Method::POST, path, raw.as_bytes()),
                "{raw}"
            );
        }
    }

    #[tokio::test]
    async fn idempotent_json_stores_the_digest_without_the_pin() {
        use axum::body::Body;
        use axum::routing::post;
        use tower::ServiceExt;

        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Void {
            #[expect(dead_code, reason = "only deserialization is under test")]
            reason: String,
            step_up_pin: Option<String>,
        }
        let app = axum::Router::new().route(
            "/void/{id}",
            post(|j: IdempotentJson<Void>| async move {
                let (idem, body) = j.into_parts();
                // the service still receives the PIN; only the stored digest leaves it out
                format!(
                    "{} {}",
                    idem.request_hash,
                    body.step_up_pin.unwrap_or_default()
                )
            }),
        );
        let mut seen = Vec::new();
        for pin in ["111111", "582047"] {
            let body = format!(r#"{{"reason":"Salah input","step_up_pin":"{pin}"}}"#);
            let req = Request::post("/void/7")
                .header(header::CONTENT_TYPE, "application/json")
                .header("idempotency-key", uuid::Uuid::new_v4().to_string())
                .body(Body::from(body.clone()))
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            assert_eq!(res.status().as_u16(), 200);
            let text = axum::body::to_bytes(res.into_body(), 1 << 16)
                .await
                .unwrap();
            let text = String::from_utf8(text.to_vec()).unwrap();
            let (hash, got_pin) = text.split_once(' ').unwrap();
            assert_eq!(got_pin, pin);
            assert_ne!(
                hash,
                request_hash(&Method::POST, "/void/7", body.as_bytes())
            );
            assert_eq!(
                hash,
                request_hash(&Method::POST, "/void/7", br#"{"reason":"Salah input"}"#)
            );
            seen.push(hash.to_owned());
        }
        assert_eq!(
            seen[0], seen[1],
            "the PIN changes nothing in the stored digest"
        );
    }

    #[tokio::test]
    async fn idempotent_replay_header() {
        let res = Idempotent::<serde_json::Value>::Replayed {
            status: StatusCode::CREATED,
            body: serde_json::json!({"ok": true}),
        }
        .into_response();
        assert_eq!(res.status(), StatusCode::CREATED);
        assert_eq!(res.headers()["idempotency-replayed"], "true");
        assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
        let res = Idempotent::Fresh {
            status: StatusCode::OK,
            body: serde_json::json!({}),
        }
        .into_response();
        assert!(res.headers().get("idempotency-replayed").is_none());
    }

    #[derive(Debug, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct NoteForm {
        note: String,
        _csrf: String,
    }

    impl FormCsrf for NoteForm {
        fn csrf(&self) -> &str {
            &self._csrf
        }
    }

    /// Stands in for the session extractor: stores the token like `auth::StaffSession` does.
    async fn with_session(mut req: Request, next: Next) -> Response {
        req.extensions_mut()
            .insert(SessionCsrf("sess-token-0123456789".into()));
        next.run(req).await
    }

    #[tokio::test]
    async fn staff_form_checks_type_body_and_csrf() {
        use axum::body::Body;
        use axum::routing::post;
        use tower::ServiceExt;

        let routes = axum::Router::new()
            .route(
                "/staff/x",
                post(|StaffForm(f): StaffForm<NoteForm>| async move { f.note }),
            )
            .route(
                "/staff/foto",
                post(|f: StaffPhotoForm| async move { f.bytes.len().to_string() }),
            );
        let app = routes
            .clone()
            .layer(axum::middleware::from_fn(with_session));
        let form = |ct: &str, body: &'static str| {
            Request::post("/staff/x")
                .header(header::CONTENT_TYPE, ct)
                .body(Body::from(body))
                .unwrap()
        };
        let urlenc = "application/x-www-form-urlencoded";
        let status = |r: Response| r.status().as_u16();
        let r = app
            .clone()
            .oneshot(form(urlenc, "note=halo&_csrf=sess-token-0123456789"))
            .await
            .unwrap();
        assert_eq!(status(r), 200);
        let r = app
            .clone()
            .oneshot(form(urlenc, "note=halo&_csrf=salah"))
            .await
            .unwrap();
        assert_eq!(status(r), 403, "wrong _csrf is CSRF_REJECTED");
        let r = app
            .clone()
            .oneshot(form(urlenc, "note=halo&_csrf="))
            .await
            .unwrap();
        assert_eq!(status(r), 403, "empty _csrf is CSRF_REJECTED");
        let r = app
            .clone()
            .oneshot(form(urlenc, "note=halo"))
            .await
            .unwrap();
        assert_eq!(
            status(r),
            403,
            "missing _csrf is CSRF_REJECTED, not a body error"
        );
        let r = app
            .clone()
            .oneshot(form(urlenc, "note=halo&_csrf=x&extra=1"))
            .await
            .unwrap();
        assert_eq!(status(r), 403, "the token is checked before the body shape");
        let r = app
            .clone()
            .oneshot(form(
                urlenc,
                "note=halo&_csrf=sess-token-0123456789&extra=1",
            ))
            .await
            .unwrap();
        assert_eq!(status(r), 400, "unknown field is INVALID_REQUEST");
        let r = app
            .clone()
            .oneshot(form("application/json", r#"{"note":"x","_csrf":"y"}"#))
            .await
            .unwrap();
        assert_eq!(status(r), 415);
        let r = routes
            .clone()
            .oneshot(form(urlenc, "note=halo&_csrf=sess-token-0123456789"))
            .await
            .unwrap();
        assert_eq!(
            status(r),
            500,
            "a StaffForm without a session extractor is a bug"
        );

        // the no-JS photo form: `_csrf` first, then `photo`
        let multipart = |parts: &[(&str, Option<&str>, &[u8])]| {
            let mut body = Vec::new();
            for (name, file, data) in parts {
                body.extend_from_slice(b"--XyZ\r\n");
                match file {
                    Some(f) => body.extend_from_slice(
                        format!(
                            "Content-Disposition: form-data; name=\"{name}\"; filename=\"{f}\"\r\nContent-Type: image/png\r\n\r\n"
                        )
                        .as_bytes(),
                    ),
                    None => body.extend_from_slice(
                        format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n")
                            .as_bytes(),
                    ),
                }
                body.extend_from_slice(data);
                body.extend_from_slice(b"\r\n");
            }
            body.extend_from_slice(b"--XyZ--\r\n");
            Request::post("/staff/foto")
                .header(header::CONTENT_TYPE, "multipart/form-data; boundary=XyZ")
                .body(Body::from(body))
                .unwrap()
        };
        let ok = multipart(&[
            ("_csrf", None, b"sess-token-0123456789"),
            ("photo", Some("a.png"), b"\x89PNG-bytes"),
        ]);
        let r = app.clone().oneshot(ok).await.unwrap();
        assert_eq!(status(r), 200);
        let bad = multipart(&[("_csrf", None, b"salah"), ("photo", Some("a.png"), b"x")]);
        assert_eq!(status(app.clone().oneshot(bad).await.unwrap()), 403);
        let photo_first = multipart(&[
            ("photo", Some("a.png"), b"x"),
            ("_csrf", None, b"sess-token-0123456789"),
        ]);
        assert_eq!(
            status(app.clone().oneshot(photo_first).await.unwrap()),
            403,
            "the token is checked before any file is read"
        );
        let two = multipart(&[
            ("_csrf", None, b"sess-token-0123456789"),
            ("photo", Some("a.png"), b"x"),
            ("photo", Some("b.png"), b"y"),
        ]);
        assert_eq!(status(app.clone().oneshot(two).await.unwrap()), 422);
        let none = multipart(&[("_csrf", None, b"sess-token-0123456789")]);
        assert_eq!(status(app.clone().oneshot(none).await.unwrap()), 422);
    }

    #[tokio::test]
    async fn customer_device_reuses_or_creates_pm_dev() {
        let app = crate::testing::TestApp::new().await;
        let state = app.state.clone();
        let (mut parts, ()) = Request::get("/o/demo").body(()).unwrap().into_parts();
        let fresh = CustomerDevice::from_request_parts(&mut parts, &state)
            .await
            .unwrap();
        let cookie = fresh.set_cookie.clone().unwrap();
        let cookie = cookie.to_str().unwrap();
        assert!(
            cookie.starts_with("pm_dev=") && cookie.contains("SameSite=Lax"),
            "{cookie}"
        );
        let token = cookie
            .trim_start_matches("pm_dev=")
            .split(';')
            .next()
            .unwrap()
            .to_owned();
        assert_eq!(token.len(), 22);
        assert_eq!(
            fresh.ctx.device_hash.as_deref(),
            Some(crate::auth::token_hash(&token).as_str())
        );
        let (mut parts, ()) = Request::get("/o/demo")
            .header(header::COOKIE, format!("pm_dev={token}"))
            .body(())
            .unwrap()
            .into_parts();
        let again = CustomerDevice::from_request_parts(&mut parts, &state)
            .await
            .unwrap();
        assert!(
            again.set_cookie.is_none(),
            "an existing device keeps its cookie"
        );
        assert_eq!(again.ctx.device_hash, fresh.ctx.device_hash);
        let (mut parts, ()) = Request::get("/o/demo")
            .header(header::COOKIE, "pm_dev=../../etc")
            .body(())
            .unwrap()
            .into_parts();
        let replaced = CustomerDevice::from_request_parts(&mut parts, &state)
            .await
            .unwrap();
        assert!(
            replaced.set_cookie.is_some(),
            "a malformed value is replaced"
        );
    }
}
