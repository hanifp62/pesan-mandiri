//! Staff authentication (05 3.12, 8.1; 06 SEC-38 to SEC-44): peppered argon2id PINs, the PIN
//! rules, cookie helpers and the session extractors.
//!
//! Extractor rejections: JSON for paths under `/api/`, a 303 to
//! `/staff/login?next=<path>` for pages (UNAUTHENTICATED, SESSION_EXPIRED and SESSION_LOCKED
//! only).

use std::marker::PhantomData;

use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::{Algorithm, Argon2, Params, Version};
use axum::extract::{FromRef, FromRequestParts, OptionalFromRequestParts};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, Method, header};
use axum::response::{IntoResponse, Redirect, Response};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tokio::sync::Semaphore;
use zeroize::Zeroizing;

use crate::config::{Config, SecretString};
use crate::domain::limits::{
    CUSTOMER_DEVICE_MS, KNOWN_DEVICE_MS, PRE_SESSION_MS, SESSION_ABSOLUTE_MS, SESSION_IDLE_MS,
    SESSION_TOUCH_MS,
};
use crate::domain::{OrganizationId, OutletId, Role, StaffId};
use crate::error::{AppError, ErrorCode};
use crate::repo;
use crate::state::AppState;

/// PIN hashing failure.
#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    /// argon2 or PHC parsing failed.
    #[error("pin hashing failed: {0}")]
    Hash(String),
}

/// OWASP minimum for argon2id: m = 19 MiB, t = 2, p = 1, keyed with the server pepper
/// (`POS_PIN_PEPPER`, argon2 secret parameter; 06 SEC-38).
fn hasher(pepper: &[u8]) -> Result<Argon2<'_>, AuthError> {
    let params = Params::new(19_456, 2, 1, None).map_err(|e| AuthError::Hash(e.to_string()))?;
    Argon2::new_with_secret(pepper, Algorithm::Argon2id, Version::V0x13, params)
        .map_err(|e| AuthError::Hash(e.to_string()))
}

/// CPU-heavy: call through `tokio::task::spawn_blocking` (see [`hash_pin_blocking`]).
pub fn hash_pin(pin: &str, pepper: &[u8]) -> Result<String, AuthError> {
    let hash = hasher(pepper)?
        .hash_password(pin.as_bytes())
        .map_err(|e| AuthError::Hash(e.to_string()))?;
    Ok(hash.to_string())
}

/// CPU-heavy: call through `tokio::task::spawn_blocking` (see [`verify_pin_blocking`]).
pub fn verify_pin(pin: &str, phc: &str, pepper: &[u8]) -> Result<bool, AuthError> {
    let parsed = PasswordHash::new(phc).map_err(|e| AuthError::Hash(e.to_string()))?;
    Ok(hasher(pepper)?
        .verify_password(pin.as_bytes(), &parsed)
        .is_ok())
}

/// [`hash_pin`] on the blocking pool behind `slots` (`AppState::hash_slots`: at most two argon2
/// evaluations at once, the CPU exhaustion guard of 06 SEC-38).
pub async fn hash_pin_blocking(
    slots: &Semaphore,
    pin: String,
    pepper: SecretString,
) -> Result<String, AppError> {
    let pin = Zeroizing::new(pin);
    let _slot = slots
        .acquire()
        .await
        .map_err(|_| AppError::coded(ErrorCode::ServiceBusy))?;
    tokio::task::spawn_blocking(move || hash_pin(&pin, pepper.expose().as_bytes()))
        .await
        .map_err(|e| AppError::Internal(format!("pin hash task: {e}")))?
        .map_err(|e| AppError::Internal(e.to_string()))
}

/// [`verify_pin`] on the blocking pool behind `slots` (`AppState::hash_slots`). Never inside a
/// write transaction (06 SEC-69).
pub async fn verify_pin_blocking(
    slots: &Semaphore,
    pin: String,
    phc: String,
    pepper: SecretString,
) -> Result<bool, AppError> {
    let pin = Zeroizing::new(pin);
    let _slot = slots
        .acquire()
        .await
        .map_err(|_| AppError::coded(ErrorCode::ServiceBusy))?;
    tokio::task::spawn_blocking(move || verify_pin(&pin, &phc, pepper.expose().as_bytes()))
        .await
        .map_err(|e| AppError::Internal(format!("pin verify task: {e}")))?
        .map_err(|e| AppError::Internal(e.to_string()))
}

/// Why a new PIN is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PinRuleError {
    /// Not exactly six ASCII digits.
    #[error("must be exactly 6 digits")]
    NotSixDigits,
    /// All-equal digits, a straight run or a listed pattern.
    #[error("too easy to guess (repeated, sequential or a common pattern)")]
    Weak,
}

/// PIN rules (8.1, 06 SEC-38): exactly 6 ASCII digits; rejects all-equal digits, straight
/// ascending or descending runs (`012345` to `456789`, `987654` to `543210`) and `121212`,
/// `123123`, `112233`, `102030`.
pub fn check_pin_rules(pin: &str) -> Result<(), PinRuleError> {
    let digits = pin.as_bytes();
    if digits.len() != 6 || !digits.iter().all(u8::is_ascii_digit) {
        return Err(PinRuleError::NotSixDigits);
    }
    let all_equal = digits.iter().all(|d| *d == digits[0]);
    let ascending = digits.windows(2).all(|w| w[1] == w[0] + 1);
    let descending = digits.windows(2).all(|w| w[0] == w[1] + 1);
    let listed = ["121212", "123123", "112233", "102030"].contains(&pin);
    if all_equal || ascending || descending || listed {
        Err(PinRuleError::Weak)
    } else {
        Ok(())
    }
}

/// [`check_pin_rules`] as an API error: VALIDATION_FAILED (field `pin`) for the format,
/// PIN_TOO_WEAK for weak PINs.
pub fn validate_new_pin(pin: &str) -> Result<(), AppError> {
    match check_pin_rules(pin) {
        Ok(()) => Ok(()),
        Err(PinRuleError::NotSixDigits) => Err(AppError::field(
            "pin",
            "invalid",
            crate::text::PIN_FORMAT_MSG,
        )),
        Err(PinRuleError::Weak) => Err(AppError::coded(ErrorCode::PinTooWeak)),
    }
}

/// Sessions and devices are stored as SHA-256(token) hex; the raw token only lives in the cookie.
pub fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

/// Constant-time string equality.
pub fn ct_eq(a: &str, b: &str) -> bool {
    bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

fn cookie_value(s: String) -> HeaderValue {
    HeaderValue::from_str(&s)
        .unwrap_or_else(|_| HeaderValue::from_static("pm_invalid=; Max-Age=0; Path=/"))
}

fn token_is_cookie_safe(token: &str) -> bool {
    !token.is_empty()
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn build_cookie(
    cfg: &Config,
    name: &str,
    token: &str,
    max_age_s: i64,
    same_site: &str,
) -> HeaderValue {
    let token = if token_is_cookie_safe(token) {
        token
    } else {
        ""
    };
    let secure = if cfg.cookie_secure { "; Secure" } else { "" };
    let max_age = if token.is_empty() { 0 } else { max_age_s };
    cookie_value(format!(
        "{name}={token}; HttpOnly; SameSite={same_site}; Path=/; Max-Age={max_age}{secure}"
    ))
}

/// Session cookie: `__Host-pm_sid=<token>; HttpOnly; SameSite=Strict; Path=/; Max-Age=43200; Secure`
/// (development: `pm_sid` without `Secure`).
pub fn session_cookie(cfg: &Config, token: &str) -> HeaderValue {
    build_cookie(
        cfg,
        cfg.session_cookie_name(),
        token,
        SESSION_ABSOLUTE_MS / 1000,
        "Strict",
    )
}

/// Expires the session cookie (logout).
pub fn clear_session_cookie(cfg: &Config) -> HeaderValue {
    let secure = if cfg.cookie_secure { "; Secure" } else { "" };
    cookie_value(format!(
        "{}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0{secure}",
        cfg.session_cookie_name()
    ))
}

/// Known-device cookie (180 days, `SameSite=Strict`), bound to one staff member (8.1).
pub fn known_device_cookie(cfg: &Config, token: &str) -> HeaderValue {
    build_cookie(
        cfg,
        cfg.known_device_cookie_name(),
        token,
        KNOWN_DEVICE_MS / 1000,
        "Strict",
    )
}

/// Customer device cookie `pm_dev` (30 days, `SameSite=Lax`, 06 SEC-15, SEC-71); a
/// rate-limit key only.
pub fn customer_device_cookie(cfg: &Config, token: &str) -> HeaderValue {
    build_cookie(
        cfg,
        cfg.customer_device_cookie_name(),
        token,
        CUSTOMER_DEVICE_MS / 1000,
        "Lax",
    )
}

/// Pre-session CSRF cookie for the no-JS login form (30 min, `SameSite=Strict`, 8.3).
pub fn pre_session_cookie(cfg: &Config, token: &str) -> HeaderValue {
    build_cookie(
        cfg,
        cfg.pre_session_cookie_name(),
        token,
        PRE_SESSION_MS / 1000,
        "Strict",
    )
}

/// Value of cookie `name` from the `Cookie` headers.
pub fn read_cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
        .filter(|v| !v.is_empty())
}

/// SEC-50: a login `next` value is accepted only when it matches `^/staff(/[a-z0-9-]+)*/?$`.
pub fn is_safe_next(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("/staff") else {
        return false;
    };
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    rest.is_empty()
        || rest.strip_prefix('/').is_some_and(|r| {
            r.split('/').all(|seg| {
                !seg.is_empty()
                    && seg
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            })
        })
}

/// Home page of a role after login: `/staff/kasir` (owner, manager, cashier) or
/// `/staff/antrean` (kitchen).
pub fn role_home(role: Role) -> &'static str {
    match role {
        Role::Owner | Role::Manager | Role::Cashier => "/staff/kasir",
        Role::Kitchen => "/staff/antrean",
    }
}

/// A valid staff session (05 3.12, 4.1). Rejection: JSON 401 UNAUTHENTICATED, SESSION_EXPIRED
/// (past the 12 h absolute expiry, C-19) or SESSION_LOCKED (15 idle minutes for owner,
/// manager and cashier, C-18) for paths starting with `/api`, 303 to `/staff/login?next=<path>`
/// for pages. For unsafe methods it checks `X-CSRF-Token` (constant time, 403 CSRF_REJECTED)
/// only when the path starts with `/api/`; an unsafe request to a page path is read with
/// `http::StaffForm` or `http::StaffPhotoForm`, which check `_csrf` against the token this
/// extractor stores in the request extensions (`http::SessionCsrf`). Background requests
/// ([`is_background_request`]) never refresh the idle timer. Once the token matches a live
/// session, the staff and outlet ids are recorded on the request span
/// ([`crate::http::log_identity`], BUILD_SPEC 2.12), so the expiry, lock and CSRF rejections
/// name them too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaffSession {
    /// SHA-256 of the session token.
    pub token_hash: String,
    /// Staff member.
    pub staff_id: StaffId,
    /// Tenant (every query filters by it, 06 SEC-37).
    pub organization_id: OrganizationId,
    /// Outlet (every query filters by it, 06 SEC-37).
    pub outlet_id: OutletId,
    /// Display name.
    pub display_name: String,
    /// Role.
    pub role: Role,
    /// Synchronizer token.
    pub csrf_token: String,
    /// "Kode staf".
    pub staff_code: String,
}

impl StaffSession {
    /// Constant-time check of a presented CSRF token (`_csrf` form field or header).
    pub fn verify_csrf(&self, presented: &str) -> Result<(), AppError> {
        if !presented.is_empty() && ct_eq(presented, &self.csrf_token) {
            Ok(())
        } else {
            Err(AppError::coded(ErrorCode::CsrfRejected))
        }
    }

    /// `true` when the session's role is in `roles`.
    pub fn has_role(&self, roles: &[Role]) -> bool {
        roles.contains(&self.role)
    }
}

/// Accepts a session that is not revoked and not past its absolute expiry, whether idle-locked
/// or not; same CSRF rule as [`StaffSession`]; never refreshes `last_seen_at` (4.1). The lock
/// is lifted only on `POST /api/staff/unlock`, `POST /api/staff/logout` and `POST
/// /staff/logout` ([`is_unlockable_route`]); on any other route this extractor behaves
/// exactly like [`StaffSession`] (401 SESSION_LOCKED when idle-locked).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnlockableSession {
    /// The session.
    pub session: StaffSession,
    /// `true` when the 15-minute idle lock applies right now.
    pub idle_locked: bool,
}

/// The three routes that read [`UnlockableSession`] with the idle lock lifted (4.1, 5.4):
/// `POST /api/staff/unlock`, `POST /api/staff/logout` and `POST /staff/logout`.
pub fn is_unlockable_route(method: &Method, path: &str) -> bool {
    *method == Method::POST
        && matches!(
            path,
            "/api/staff/unlock" | "/api/staff/logout" | "/staff/logout"
        )
}

fn is_unsafe(method: &Method) -> bool {
    !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

fn reject(parts: &Parts, code: ErrorCode) -> Response {
    let path = parts.uri.path();
    let is_api = path.starts_with("/api/") || path == "/api";
    let redirects = matches!(
        code,
        ErrorCode::Unauthenticated | ErrorCode::SessionLocked | ErrorCode::SessionExpired
    );
    if is_api || !redirects {
        return AppError::coded(code).into_response();
    }
    let target = if is_safe_next(path) {
        format!("/staff/login?next={path}")
    } else {
        "/staff/login".to_owned()
    };
    let mut res = Redirect::to(&target).into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// `true` when a request must not refresh the idle timer (4.7, 06 SEC-40, D-58): every
/// request with `X-PM-Background: 1`, the staff SSE stream, the status reads `GET
/// /api/staff/me`, `/summary`, `/bills` (the pending list), `/queue`, `/alerts`, and `POST
/// /api/staff/bills/{order_id}/hold`. A bill lookup `GET /api/staff/bills/{code}` is a scan and
/// refreshes it.
pub fn is_background_request(method: &Method, path: &str, headers: &HeaderMap) -> bool {
    let flagged = headers
        .get("x-pm-background")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim() == "1");
    if flagged {
        return true;
    }
    let path = path.strip_suffix('/').unwrap_or(path);
    let status_read = *method == Method::GET
        && matches!(
            path,
            "/api/staff/events"
                | "/api/staff/me"
                | "/api/staff/summary"
                | "/api/staff/bills"
                | "/api/staff/queue"
                | "/api/staff/alerts"
        );
    let hold = *method == Method::POST
        && path
            .strip_prefix("/api/staff/bills/")
            .and_then(|rest| rest.strip_suffix("/hold"))
            .is_some_and(|id| !id.is_empty() && !id.contains('/'));
    status_read || hold
}

async fn resolve_session(
    parts: &mut Parts,
    state: &AppState,
    unlockable: bool,
) -> Result<(StaffSession, bool), Box<Response>> {
    let Some(token) = read_cookie(&parts.headers, state.config.session_cookie_name()) else {
        return Err(Box::new(reject(parts, ErrorCode::Unauthenticated)));
    };
    let hash = token_hash(token);
    let now = state.now_ms();
    let found = repo::sessions::get_live(state.db.read(), &hash)
        .await
        .map_err(|e| Box::new(AppError::Db(e).into_response()))?;
    let Some((session, staff)) = found else {
        return Err(Box::new(reject(parts, ErrorCode::Unauthenticated)));
    };
    // 2.12: from here on every line of the request names the staff member and outlet of the
    // session, the expiry, lock and CSRF rejections below included (internal ids only)
    crate::http::log_identity(&staff.outlet_id, Some(&staff.id));
    if session.absolute_expires_at <= now {
        return Err(Box::new(reject(parts, ErrorCode::SessionExpired)));
    }
    let idle = staff.role.idle_locks() && now - session.last_seen_at > SESSION_IDLE_MS;
    if idle && !unlockable {
        return Err(Box::new(reject(parts, ErrorCode::SessionLocked)));
    }
    let path = parts.uri.path();
    if is_unsafe(&parts.method) && path.starts_with("/api/") {
        let presented = parts
            .headers
            .get("x-csrf-token")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        if presented.is_empty() || !ct_eq(presented, &session.csrf_token) {
            tracing::warn!(
                security = true,
                event = "csrf_rejected",
                staff_id = %staff.id,
                "x-csrf-token missing or wrong"
            );
            return Err(Box::new(
                AppError::coded(ErrorCode::CsrfRejected).into_response(),
            ));
        }
    }
    // Only user-initiated requests refresh the idle timer; the unlockable extractor never
    // does (a successful unlock refreshes it in the service).
    let touches = !unlockable
        && !idle
        && !is_background_request(&parts.method, path, &parts.headers)
        && now - session.last_seen_at >= SESSION_TOUCH_MS;
    if touches && let Err(e) = repo::sessions::touch(state.db.write(), &hash, now).await {
        tracing::warn!(event = "session_touch_failed", error = %e, "session touch failed");
    }
    parts
        .extensions
        .insert(crate::http::SessionCsrf(session.csrf_token.clone()));
    Ok((
        StaffSession {
            token_hash: hash,
            staff_id: staff.id,
            organization_id: staff.organization_id,
            outlet_id: staff.outlet_id,
            display_name: staff.display_name,
            role: staff.role,
            csrf_token: session.csrf_token,
            staff_code: staff.staff_code,
        },
        idle,
    ))
}

impl<S> FromRequestParts<S> for StaffSession
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let app = AppState::from_ref(state);
        resolve_session(parts, &app, false)
            .await
            .map(|(s, _)| s)
            .map_err(|r| *r)
    }
}

impl<S> FromRequestParts<S> for UnlockableSession
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let app = AppState::from_ref(state);
        // 4.1, 8.C: the idle lock is lifted only on the three unlock and logout routes; any
        // other route reading this extractor gets the plain `StaffSession` rules
        let unlockable = is_unlockable_route(&parts.method, parts.uri.path());
        resolve_session(parts, &app, unlockable)
            .await
            .map(|(session, idle_locked)| Self {
                session,
                idle_locked,
            })
            .map_err(|r| *r)
    }
}

/// The login-form double-submit pre-session (4.7, 8.F): `GET /staff/login` calls
/// [`PreSession::issue`], sets the returned cookie (`__Host-pm_pre`, dev `pm_pre`, 30 min) and
/// renders the same value in the form's `_csrf`; `POST /staff/login` reads this extractor and
/// calls [`PreSession::verify`] with the posted `_csrf` (constant time, 403 CSRF_REJECTED when
/// the cookie is missing or differs). The origin guard applies too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreSession {
    /// The presented cookie value, when well formed.
    pub token: Option<String>,
}

impl PreSession {
    /// A new 256-bit pre-session value and its cookie.
    pub fn issue(cfg: &Config) -> Result<(String, HeaderValue), AppError> {
        let token = crate::codes::secret_token()
            .map_err(|e| AppError::internal(format!("pre-session token: {e}")))?;
        let cookie = pre_session_cookie(cfg, &token);
        Ok((token, cookie))
    }

    /// Compares the posted `_csrf` with the cookie in constant time.
    pub fn verify(&self, presented: &str) -> Result<(), AppError> {
        match &self.token {
            Some(token) if !presented.is_empty() && ct_eq(presented, token) => Ok(()),
            _ => Err(AppError::coded(ErrorCode::CsrfRejected)),
        }
    }
}

impl<S> FromRequestParts<S> for PreSession
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let app = AppState::from_ref(state);
        let token = read_cookie(&parts.headers, app.config.pre_session_cookie_name())
            .filter(|v| token_is_cookie_safe(v) && v.len() <= 64)
            .map(str::to_owned);
        Ok(Self { token })
    }
}

/// The user agent class stored in audit rows and `LoginContext` (5.2): `"mobile"`,
/// `"desktop"` or `"other"`, never the raw header.
pub fn user_agent_class(headers: &HeaderMap) -> &'static str {
    let Some(ua) = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
    else {
        return "other";
    };
    let has = |needle: &str| ua.contains(needle);
    if has("Mobi") || has("Android") || has("iPhone") || has("iPad") {
        "mobile"
    } else if has("Windows") || has("Macintosh") || has("X11") || has("CrOS") || has("Linux") {
        "desktop"
    } else {
        "other"
    }
}

/// The 06 2.6 permission names, the only values of `details.permission` in a 403 FORBIDDEN
/// (5.8 C-20; orchestrator ruling on NEW-U2-02, the contract shared with pos-ui). pos-core owns
/// no `{aksi}` phrase: `pos_ui::copy::action_label(permission)` is its only source. Two 4.7
/// capabilities have no 06 2.6 row of their own and name the row that governs them: the SEC-64
/// limits of a manager and the CLI-only owner PIN reset (SEC-42) are
/// [`STAFF_MANAGE`](permission::STAFF_MANAGE), and "Mark refund done" is
/// [`ORDER_VOID`](permission::ORDER_VOID) (06 SEC-18: `paid -> refunded` happens only through the
/// void flow; owner only, like the void approval).
pub mod permission {
    /// Kasir: confirm cash, look up, hold and recreate bills, alerts, the staff order view.
    pub const CASH_CONFIRM: &str = "cash.confirm";
    /// Kasir: counter (takeaway) orders, their QRIS screen and the cashier menu.
    pub const ORDER_COUNTER_CREATE: &str = "order.counter.create";
    /// Kasir: cancel an unpaid bill or counter order.
    pub const ORDER_UNPAID_CANCEL: &str = "order.unpaid.cancel";
    /// Antrean: board, transitions, undo, return, recall.
    pub const KITCHEN_TRANSITION: &str = "kitchen.transition";
    /// Antrean and Menu: the "Ada" / "Habis" switches.
    pub const MENU_AVAILABILITY: &str = "menu.availability";
    /// Menu: items, categories, options, prices, photos.
    pub const MENU_EDIT: &str = "menu.edit";
    /// Meja & QR.
    pub const TABLES_MANAGE: &str = "tables.manage";
    /// Laporan, the refunds list.
    pub const REPORT_VIEW: &str = "report.view";
    /// The CSV export.
    pub const REPORT_EXPORT: &str = "report.export";
    /// Staff accounts, with the SEC-64 limits of a manager and the CLI-only owner PIN reset.
    pub const STAFF_MANAGE: &str = "staff.manage";
    /// Pengaturan: outlet settings, pause, TV voice test.
    pub const SETTINGS_MANAGE: &str = "settings.manage";
    /// Void a paid order, its approver list, and "Mark refund done" (06 SEC-18).
    pub const ORDER_VOID: &str = "order.void";
    /// Audit log.
    pub const AUDIT_VIEW: &str = "audit.view";
    /// "Keluarkan Semua Perangkat".
    pub const SESSIONS_REVOKE_ALL: &str = "sessions.revoke_all";
    /// Every name above in the 06 2.6 order: the complete set pos-core may send, so a test on
    /// either side of the contract can check that each one has its own `action_label` phrase.
    pub const ALL: [&str; 14] = [
        CASH_CONFIRM,
        ORDER_COUNTER_CREATE,
        ORDER_UNPAID_CANCEL,
        KITCHEN_TRANSITION,
        MENU_AVAILABILITY,
        MENU_EDIT,
        TABLES_MANAGE,
        REPORT_VIEW,
        REPORT_EXPORT,
        STAFF_MANAGE,
        SETTINGS_MANAGE,
        ORDER_VOID,
        AUDIT_VIEW,
        SESSIONS_REVOKE_ALL,
    ];
}

/// The 06 2.6 permission a role-gated staff route needs (5.4 and 5.5 tables, 4.7), from its
/// request path; [`RequireRole`] puts it in `details.permission` of its 403 FORBIDDEN, and a
/// page may use it to name the action of its own 403 page. `None` for paths no role set
/// refuses (login, logout, unlock, `me`, `summary`, events, own PIN) and unknown paths.
pub fn route_permission(path: &str) -> Option<&'static str> {
    use permission as p;
    let path = path.trim_end_matches('/');
    let seg: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let found = match seg.as_slice() {
        ["staff", "kasir", ..] | ["api", "staff", "alerts"] => p::CASH_CONFIRM,
        ["api", "staff", "bills", _, "cancel"] | ["api", "staff", "orders", _, "cancel"] => {
            p::ORDER_UNPAID_CANCEL
        }
        ["api", "staff", "bills", ..] => p::CASH_CONFIRM,
        ["staff", "antrean", ..] | ["api", "staff", "queue"] => p::KITCHEN_TRANSITION,
        [
            "api",
            "staff",
            "orders",
            _,
            "transition" | "undo" | "announce",
        ] => p::KITCHEN_TRANSITION,
        ["api", "staff", "orders", _] => p::CASH_CONFIRM,
        ["staff", "orders", ..]
        | ["api", "staff", "orders", ..]
        | ["api", "staff", "menu"]
        | ["api", "demo", "staff", ..] => p::ORDER_COUNTER_CREATE,
        ["api", "staff", "menu-items" | "options", _, "availability"] => p::MENU_AVAILABILITY,
        ["staff", "menu", ..]
        | [
            "api",
            "admin",
            "categories" | "menu-items" | "option-groups",
            ..,
        ] => p::MENU_EDIT,
        ["staff", "meja", ..] | ["api", "admin", "tables", ..] => p::TABLES_MANAGE,
        ["staff", "laporan", _] => p::REPORT_EXPORT,
        ["staff", "laporan"] | ["api", "admin", "reports" | "refunds", ..] => p::REPORT_VIEW,
        ["api", "admin", "orders", _, "void"]
        | ["api", "admin", "approvers"]
        | ["api", "admin", "payments", _, "mark-refunded"] => p::ORDER_VOID,
        ["api", "admin", "staff", ..] => p::STAFF_MANAGE,
        ["api", "admin", "sessions", "revoke-all"] => p::SESSIONS_REVOKE_ALL,
        ["staff", "pengaturan", ..] | ["api", "admin", "outlet" | "tv", ..] => p::SETTINGS_MANAGE,
        _ => return None,
    };
    Some(found)
}

/// A set of roles allowed on a route (05 8.2).
pub trait RoleSet: Send + Sync + 'static {
    /// Allowed roles.
    const ALLOWED: &'static [Role];
    /// Name for logs.
    const NAME: &'static str;
}

/// Owner, manager, cashier, kitchen.
#[derive(Debug, Clone, Copy)]
pub struct AnyStaff;
/// Owner, manager, cashier, kitchen: board, transitions, availability.
#[derive(Debug, Clone, Copy)]
pub struct KitchenOps;
/// Owner, manager, cashier: bills, takeaway, cancel unpaid.
#[derive(Debug, Clone, Copy)]
pub struct CashierOps;
/// Owner, manager: menu, tables, reports, settings (QRIS settings need owner step-up).
#[derive(Debug, Clone, Copy)]
pub struct ManagerOps;
/// Owner: staff, PIN reset, unlock, revoke all sessions.
#[derive(Debug, Clone, Copy)]
pub struct OwnerOnly;

impl RoleSet for AnyStaff {
    const ALLOWED: &'static [Role] = &[Role::Owner, Role::Manager, Role::Cashier, Role::Kitchen];
    const NAME: &'static str = "AnyStaff";
}
impl RoleSet for KitchenOps {
    const ALLOWED: &'static [Role] = &[Role::Owner, Role::Manager, Role::Cashier, Role::Kitchen];
    const NAME: &'static str = "KitchenOps";
}
impl RoleSet for CashierOps {
    const ALLOWED: &'static [Role] = &[Role::Owner, Role::Manager, Role::Cashier];
    const NAME: &'static str = "CashierOps";
}
impl RoleSet for ManagerOps {
    const ALLOWED: &'static [Role] = &[Role::Owner, Role::Manager];
    const NAME: &'static str = "ManagerOps";
}
impl RoleSet for OwnerOnly {
    const ALLOWED: &'static [Role] = &[Role::Owner];
    const NAME: &'static str = "OwnerOnly";
}

/// `RequireRole<CashierOps>` derefs to the StaffSession; rejection 403 FORBIDDEN. Runs before
/// any body extractor when listed first (06 SEC-36).
#[derive(Debug, Clone)]
pub struct RequireRole<R: RoleSet>(pub StaffSession, pub PhantomData<R>);

impl<R: RoleSet> std::ops::Deref for RequireRole<R> {
    type Target = StaffSession;
    fn deref(&self) -> &StaffSession {
        &self.0
    }
}

impl<R: RoleSet> RequireRole<R> {
    /// The session.
    pub fn into_session(self) -> StaffSession {
        self.0
    }
}

impl<S, R> FromRequestParts<S> for RequireRole<R>
where
    AppState: FromRef<S>,
    S: Send + Sync,
    R: RoleSet,
{
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let session = StaffSession::from_request_parts(parts, state).await?;
        if session.has_role(R::ALLOWED) {
            Ok(Self(session, PhantomData))
        } else {
            tracing::info!(
                event = "role_rejected",
                role = session.role.as_str(),
                required = R::NAME,
                "role rejected"
            );
            // 5.8 C-20: the permission of the route names the action (`details.permission`,
            // filled into `{aksi}` by `pos_ui::copy::action_label`)
            let mut err = AppError::coded(ErrorCode::Forbidden);
            if let Some(name) = route_permission(parts.uri.path()) {
                err = err.with_details(serde_json::json!({ "permission": name }));
            }
            Err(err.into_response())
        }
    }
}

/// Present when the request carries a valid, unexpired known-device cookie of a staff member
/// (8.1). Use as `Option<KnownDevice>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownDevice {
    /// SHA-256 of the device token (also the login guard `client_key`).
    pub token_hash: String,
    /// The staff member the device is bound to.
    pub staff_id: StaffId,
}

impl<S> OptionalFromRequestParts<S> for KnownDevice
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &S,
    ) -> Result<Option<Self>, Self::Rejection> {
        let app = AppState::from_ref(state);
        let Some(token) = read_cookie(&parts.headers, app.config.known_device_cookie_name()) else {
            return Ok(None);
        };
        let hash = token_hash(token);
        let row = repo::devices::get_valid(app.db.read(), &hash, app.now_ms())
            .await
            .map_err(|e| AppError::Db(e).into_response())?;
        Ok(row.map(|r| Self {
            token_hash: r.token_hash,
            staff_id: r.staff_id,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_roundtrip() {
        let started = std::time::Instant::now();
        let pepper = b"0123456789abcdef0123456789abcdef";
        let phc = hash_pin("246813", pepper).unwrap();
        let hash_ms = started.elapsed().as_millis();
        assert!(phc.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"), "{phc}");
        assert!(verify_pin("246813", &phc, pepper).unwrap());
        assert!(!verify_pin("246814", &phc, pepper).unwrap());
        assert!(!verify_pin("246813", &phc, b"another-pepper-another-pepper-xx").unwrap());
        println!("argon2id hash took {hash_ms} ms");
    }

    #[test]
    fn hashes_token() {
        assert_eq!(token_hash("abc").len(), 64);
    }

    #[test]
    fn pin_rules() {
        for weak in [
            "000000", "111111", "999999", "012345", "123456", "456789", "987654", "543210",
            "654321", "121212", "123123", "112233", "102030",
        ] {
            assert_eq!(check_pin_rules(weak), Err(PinRuleError::Weak), "{weak}");
        }
        for bad in ["12345", "1234567", "12a456", "", "１２３４５６"] {
            assert_eq!(
                check_pin_rules(bad),
                Err(PinRuleError::NotSixDigits),
                "{bad}"
            );
        }
        for ok in ["482915", "246813", "567890", "135790", "975310"] {
            assert_eq!(check_pin_rules(ok), Ok(()), "{ok}");
        }
        assert_eq!(
            validate_new_pin("111111").unwrap_err().error_code(),
            ErrorCode::PinTooWeak
        );
        assert_eq!(
            validate_new_pin("12").unwrap_err().error_code(),
            ErrorCode::ValidationFailed
        );
    }

    #[test]
    fn safe_next_paths() {
        for ok in [
            "/staff",
            "/staff/",
            "/staff/kasir",
            "/staff/menu/baru",
            "/staff/laporan/",
        ] {
            assert!(is_safe_next(ok), "{ok}");
        }
        for bad in [
            "//evil.example",
            "/staffx",
            "/staff//kasir",
            "/staff/Kasir",
            "/staff/../api",
            "https://evil.example/staff",
            "/staff/kasir?x=1",
            "/staff/%2e%2e",
        ] {
            assert!(!is_safe_next(bad), "{bad}");
        }
        assert_eq!(role_home(Role::Kitchen), "/staff/antrean");
        assert_eq!(role_home(Role::Owner), "/staff/kasir");
    }

    #[test]
    fn cookies() {
        let map = |pairs: &[(&str, &str)]| {
            let m: std::collections::HashMap<String, String> = pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect();
            Config::from_lookup(|k| m.get(k).cloned()).unwrap()
        };
        let dev = map(&[
            ("POS_ENV", "development"),
            ("POS_PIN_PEPPER", "0123456789abcdef0123456789abcdef"),
        ]);
        let v = session_cookie(&dev, "abc_DEF-123");
        assert_eq!(
            v.to_str().unwrap(),
            "pm_sid=abc_DEF-123; HttpOnly; SameSite=Strict; Path=/; Max-Age=43200"
        );
        assert_eq!(
            clear_session_cookie(&dev).to_str().unwrap(),
            "pm_sid=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0"
        );
        let prod = map(&[
            ("POS_PUBLIC_BASE_URL", "https://pos.example.id"),
            ("POS_COOKIE_SECURE", "1"),
            ("POS_PIN_PEPPER", "0123456789abcdef0123456789abcdef"),
            ("POS_DATA_LOCATION", "Indonesia (Jakarta)"),
        ]);
        assert_eq!(
            known_device_cookie(&prod, "tok").to_str().unwrap(),
            "__Host-pm_kd=tok; HttpOnly; SameSite=Strict; Path=/; Max-Age=15552000; Secure"
        );
        assert_eq!(
            customer_device_cookie(&prod, "dev").to_str().unwrap(),
            "pm_dev=dev; HttpOnly; SameSite=Lax; Path=/; Max-Age=2592000; Secure"
        );
        assert!(
            session_cookie(&dev, "bad;token")
                .to_str()
                .unwrap()
                .contains("Max-Age=0"),
            "unsafe tokens never reach a cookie"
        );
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            HeaderValue::from_static("a=1; pm_sid=xyz; b=2"),
        );
        assert_eq!(read_cookie(&headers, "pm_sid"), Some("xyz"));
        assert_eq!(read_cookie(&headers, "pm_kd"), None);
        assert!(ct_eq("abc", "abc") && !ct_eq("abc", "abd"));
    }

    #[test]
    fn background_requests_never_refresh_the_idle_timer() {
        let none = HeaderMap::new();
        let mut flagged = HeaderMap::new();
        flagged.insert("x-pm-background", HeaderValue::from_static("1"));
        let bg = |m: Method, p: &str| is_background_request(&m, p, &none);
        for p in [
            "/api/staff/events",
            "/api/staff/me",
            "/api/staff/summary",
            "/api/staff/bills",
            "/api/staff/queue",
            "/api/staff/alerts",
        ] {
            assert!(bg(Method::GET, p), "{p}");
        }
        assert!(bg(Method::POST, "/api/staff/bills/0b5c/hold"));
        assert!(
            !bg(Method::GET, "/api/staff/bills/K7P4Q2"),
            "a lookup is a scan"
        );
        assert!(!bg(Method::POST, "/api/staff/bills/0b5c/confirm-cash"));
        assert!(!bg(Method::POST, "/api/staff/me/pin"));
        assert!(is_background_request(
            &Method::POST,
            "/api/staff/bills/0b5c/confirm-cash",
            &flagged
        ));
    }

    #[test]
    fn pre_session_double_submit_and_user_agent_class() {
        let pre = PreSession {
            token: Some("abc_DEF-123".into()),
        };
        assert!(pre.verify("abc_DEF-123").is_ok());
        assert_eq!(
            pre.verify("abc_DEF-124").unwrap_err().error_code(),
            ErrorCode::CsrfRejected
        );
        assert_eq!(
            PreSession { token: None }
                .verify("x")
                .unwrap_err()
                .error_code(),
            ErrorCode::CsrfRejected
        );
        let ua = |v: &'static str| {
            let mut h = HeaderMap::new();
            h.insert(header::USER_AGENT, HeaderValue::from_static(v));
            user_agent_class(&h)
        };
        assert_eq!(
            ua("Mozilla/5.0 (Linux; Android 14) Mobile Safari"),
            "mobile"
        );
        assert_eq!(ua("Mozilla/5.0 (Windows NT 10.0; Win64; x64)"), "desktop");
        assert_eq!(ua("curl/8.0"), "other");
        assert_eq!(user_agent_class(&HeaderMap::new()), "other");
    }

    #[test]
    fn every_role_gated_route_names_its_permission() {
        // 5.4 and 5.5 role column -> 06 2.6 (with the 4.7 additions); `None` where every staff
        // role may call the route (so a 403 cannot happen) or the path is unknown
        let id = "0b1c2d3e-4f50-4a61-8b72-9c8d7e6f5a40";
        let cases: Vec<(String, Option<&str>)> = vec![
            ("/staff/kasir".into(), Some(permission::CASH_CONFIRM)),
            (
                "/staff/kasir/bungkus".into(),
                Some(permission::CASH_CONFIRM),
            ),
            (
                "/staff/antrean".into(),
                Some(permission::KITCHEN_TRANSITION),
            ),
            (
                format!("/staff/orders/{id}/qr.svg"),
                Some(permission::ORDER_COUNTER_CREATE),
            ),
            (
                format!("/staff/orders/{id}/qris.png"),
                Some(permission::ORDER_COUNTER_CREATE),
            ),
            (
                "/api/staff/menu".into(),
                Some(permission::ORDER_COUNTER_CREATE),
            ),
            ("/api/staff/bills".into(), Some(permission::CASH_CONFIRM)),
            (
                "/api/staff/bills/K7P-4Q2".into(),
                Some(permission::CASH_CONFIRM),
            ),
            (
                format!("/api/staff/bills/{id}/hold"),
                Some(permission::CASH_CONFIRM),
            ),
            (
                format!("/api/staff/bills/{id}/confirm-cash"),
                Some(permission::CASH_CONFIRM),
            ),
            (
                format!("/api/staff/bills/{id}/recreate"),
                Some(permission::CASH_CONFIRM),
            ),
            (
                format!("/api/staff/bills/{id}/cancel"),
                Some(permission::ORDER_UNPAID_CANCEL),
            ),
            ("/api/staff/alerts".into(), Some(permission::CASH_CONFIRM)),
            (
                "/api/staff/orders".into(),
                Some(permission::ORDER_COUNTER_CREATE),
            ),
            (
                format!("/api/staff/orders/{id}"),
                Some(permission::CASH_CONFIRM),
            ),
            (
                format!("/api/staff/orders/{id}/check-payment"),
                Some(permission::ORDER_COUNTER_CREATE),
            ),
            (
                format!("/api/staff/orders/{id}/switch-to-cash"),
                Some(permission::ORDER_COUNTER_CREATE),
            ),
            (
                format!("/api/staff/orders/{id}/cancel"),
                Some(permission::ORDER_UNPAID_CANCEL),
            ),
            (
                format!("/api/demo/staff/orders/{id}/settle"),
                Some(permission::ORDER_COUNTER_CREATE),
            ),
            (
                "/api/staff/queue".into(),
                Some(permission::KITCHEN_TRANSITION),
            ),
            (
                format!("/api/staff/orders/{id}/transition"),
                Some(permission::KITCHEN_TRANSITION),
            ),
            (
                format!("/api/staff/orders/{id}/undo"),
                Some(permission::KITCHEN_TRANSITION),
            ),
            (
                format!("/api/staff/orders/{id}/announce"),
                Some(permission::KITCHEN_TRANSITION),
            ),
            (
                format!("/api/staff/menu-items/{id}/availability"),
                Some(permission::MENU_AVAILABILITY),
            ),
            (
                format!("/api/staff/options/{id}/availability"),
                Some(permission::MENU_AVAILABILITY),
            ),
            ("/staff/menu".into(), Some(permission::MENU_EDIT)),
            (
                format!("/staff/menu/{id}/foto"),
                Some(permission::MENU_EDIT),
            ),
            (
                "/api/admin/categories/sort".into(),
                Some(permission::MENU_EDIT),
            ),
            (
                format!("/api/admin/menu-items/{id}/photo"),
                Some(permission::MENU_EDIT),
            ),
            (
                "/api/admin/option-groups".into(),
                Some(permission::MENU_EDIT),
            ),
            ("/staff/meja/cetak".into(), Some(permission::TABLES_MANAGE)),
            (
                "/api/admin/tables/bulk".into(),
                Some(permission::TABLES_MANAGE),
            ),
            ("/staff/laporan".into(), Some(permission::REPORT_VIEW)),
            (
                "/staff/laporan/2026-11-27.csv".into(),
                Some(permission::REPORT_EXPORT),
            ),
            (
                "/api/admin/reports/daily/orders".into(),
                Some(permission::REPORT_VIEW),
            ),
            ("/api/admin/refunds".into(), Some(permission::REPORT_VIEW)),
            (
                format!("/api/admin/orders/{id}/void"),
                Some(permission::ORDER_VOID),
            ),
            ("/api/admin/approvers".into(), Some(permission::ORDER_VOID)),
            (
                format!("/api/admin/payments/{id}/mark-refunded"),
                Some(permission::ORDER_VOID),
            ),
            (
                format!("/api/admin/staff/{id}/reset-pin"),
                Some(permission::STAFF_MANAGE),
            ),
            (
                "/api/admin/sessions/revoke-all".into(),
                Some(permission::SESSIONS_REVOKE_ALL),
            ),
            (
                "/staff/pengaturan".into(),
                Some(permission::SETTINGS_MANAGE),
            ),
            (
                "/api/admin/outlet/pause".into(),
                Some(permission::SETTINGS_MANAGE),
            ),
            (
                "/api/admin/tv/test-voice".into(),
                Some(permission::SETTINGS_MANAGE),
            ),
            ("/staff".into(), None),
            ("/staff/login".into(), None),
            ("/api/staff/me".into(), None),
            ("/api/staff/me/pin".into(), None),
            ("/api/staff/events".into(), None),
            ("/api/staff/unlock".into(), None),
            ("/api/orders".into(), None),
        ];
        for (path, expected) in cases {
            let found = route_permission(&path);
            assert_eq!(found, expected, "{path}");
            // the shared contract with pos-ui: only 06 2.6 names ever reach `details.permission`
            assert!(
                found.is_none_or(|name| permission::ALL.contains(&name)),
                "{path}"
            );
        }
        assert_eq!(
            route_permission("/staff/laporan/"),
            Some(permission::REPORT_VIEW)
        );
    }

    #[test]
    fn permission_names_are_the_14_names_of_06_2_6() {
        let all = permission::ALL;
        let distinct: std::collections::BTreeSet<&str> = all.iter().copied().collect();
        assert_eq!(distinct.len(), 14, "no name twice");
        assert_eq!(
            all,
            [
                "cash.confirm",
                "order.counter.create",
                "order.unpaid.cancel",
                "kitchen.transition",
                "menu.availability",
                "menu.edit",
                "tables.manage",
                "report.view",
                "report.export",
                "staff.manage",
                "settings.manage",
                "order.void",
                "audit.view",
                "sessions.revoke_all",
            ]
        );
    }
}
