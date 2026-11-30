//! Staff login, unlock, logout, revoke-all and the owner step-up (05 3.9 `auth.rs`, 8.1;
//! 06 SEC-38 to SEC-44). The PIN is evaluated only after one atomic reservation
//! (`login_guard::reserve`), argon2 runs on the blocking pool, and no write transaction is
//! open while it runs (06 SEC-69).

use tokio::sync::OnceCell;

use super::flow::audit_entry;
use super::{active_outlet_by_slug, outlet_brief, outlet_of};
use crate::api::{
    LoginContext, LoginOutcome, LoginPageData, LoginRequest, LoginResponse, RevokeAllRequest,
    StaffBrief,
};
use crate::auth::{
    StaffSession, UnlockableSession, permission, role_home, token_hash, verify_pin_blocking,
};
use crate::codes::secret_token;
use crate::domain::limits::{KNOWN_DEVICE_MS, SESSION_ABSOLUTE_MS};
use crate::domain::{ActorKind, Role, StaffId};
use crate::error::{AppError, ErrorCode};
use crate::login_guard;
use crate::ratelimit::Bucket;
use crate::realtime::DomainEvent;
use crate::repo::{self, NewKnownDevice, NewSession, OutletRow, StaffRow};
use crate::state::AppState;

/// `GET /staff/login?outlet={slug}`: the outlet to log into (the `?outlet=` one or the only
/// active outlet) and, in demo mode only, the demo accounts. Never staff names (06 SEC-43).
pub async fn login_page_data(
    s: &AppState,
    outlet_slug: Option<&str>,
) -> Result<LoginPageData, AppError> {
    let outlets = repo::outlets::list_active(s.db.read()).await?;
    let outlet = match outlet_slug {
        Some(slug) => Some(outlet_brief(s, &active_outlet_by_slug(s, slug).await?)),
        None if outlets.len() == 1 => outlets.first().map(|o| outlet_brief(s, o)),
        None => None,
    };
    if let Some(o) = &outlet {
        crate::http::log_identity(&o.id, None);
    }
    let listed = if outlet.is_none() {
        outlets.iter().map(|o| outlet_brief(s, o)).collect()
    } else {
        Vec::new()
    };
    Ok(LoginPageData {
        outlet,
        outlets: listed,
        demo_accounts: super::demo::demo_accounts(&s.config),
    })
}

fn is_six_digits(pin: &str) -> bool {
    pin.len() == 6 && pin.bytes().all(|b| b.is_ascii_digit())
}

/// A PHC string of the configured cost, verified against for unknown staff codes so they take
/// as long as known ones.
static DUMMY_PHC: OnceCell<String> = OnceCell::const_new();

async fn dummy_verify(s: &AppState, pin: &str) {
    let phc = DUMMY_PHC
        .get_or_try_init(|| {
            crate::auth::hash_pin_blocking(
                &s.hash_slots,
                "582047".to_owned(),
                s.config.pin_pepper.clone(),
            )
        })
        .await;
    if let Ok(phc) = phc {
        let _ = verify_pin_blocking(
            &s.hash_slots,
            pin.to_owned(),
            phc.clone(),
            s.config.pin_pepper.clone(),
        )
        .await;
    }
}

/// Why a PIN check was asked for: picks the lockout key and the audit actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Purpose {
    /// Login or unlock: keyed by the known device, else the client IP.
    Session,
    /// Owner approval inside another session (06 SEC-42): keyed by that session.
    StepUp,
}

/// The lockout key of a PIN check (SHA-256 hex, 64 chars).
fn client_key(
    purpose: Purpose,
    ctx: Option<&LoginContext>,
    device_valid: bool,
    session: Option<&str>,
) -> String {
    match (purpose, ctx) {
        (Purpose::StepUp, _) => token_hash(&format!("step-up:{}", session.unwrap_or_default())),
        (Purpose::Session, Some(c)) => match &c.known_device {
            Some(d) if device_valid => d.token_hash.clone(),
            _ => token_hash(&format!("ip:{}", c.client_ip)),
        },
        (Purpose::Session, None) => token_hash("ip:unknown"),
    }
}

/// STAFF_LOCKED with the staff code and the local unlock time (06 C-16).
async fn staff_locked(
    s: &AppState,
    staff: &StaffRow,
    outlet: &OutletRow,
    key: &str,
    now: i64,
) -> AppError {
    let until = repo::staff::locked_until(s.db.read(), &staff.id, key, now)
        .await
        .ok()
        .flatten();
    let jam = until.and_then(|t| crate::time::local_hhmm(t, outlet.utc_offset_minutes).ok());
    AppError::coded(ErrorCode::StaffLocked).with_details(serde_json::json!({
        "staff_code": staff.staff_code, "jam": jam, "locked_until": until, "server_now": now,
    }))
}

/// A PIN that passed the reservation and argon2.
struct Verified {
    key: String,
    unknown_slot: bool,
    device_valid_for_staff: bool,
}

/// The race-proof PIN check (06 SEC-39): reserve, then verify. On failure audits
/// `staff.login_failed` (and `staff.locked` on the third reservation) and returns PIN_INVALID,
/// STAFF_LOCKED or (step-up) APPROVER_INVALID.
async fn check_pin(
    s: &AppState,
    staff: &StaffRow,
    outlet: &OutletRow,
    pin: &str,
    purpose: Purpose,
    ctx: Option<&LoginContext>,
    session: Option<&str>,
) -> Result<Verified, AppError> {
    let now = s.now_ms();
    let device = match ctx.and_then(|c| c.known_device.as_ref()) {
        Some(d) => repo::devices::get_valid(s.db.read(), &d.token_hash, now).await?,
        None => None,
    };
    let device_valid_for_staff = device.as_ref().is_some_and(|d| d.staff_id == staff.id);
    let key = client_key(purpose, ctx, device.is_some(), session);
    let mut conn = s.db.write().acquire().await?;
    let reserved = login_guard::reserve(
        &mut conn,
        staff.id.as_str(),
        &key,
        staff.organization_id.as_str(),
        staff.outlet_id.as_str(),
        now,
    )
    .await?;
    let Some(failures) = reserved else {
        drop(conn);
        tracing::warn!(
            security = true,
            event = "login_locked",
            "pin check refused while locked"
        );
        return Err(staff_locked(s, staff, outlet, &key, now).await);
    };
    let unknown_slot = purpose == Purpose::Session && !device_valid_for_staff;
    if unknown_slot
        && login_guard::reserve_unknown_device(&mut conn, staff.id.as_str(), now)
            .await?
            .is_none()
    {
        drop(conn);
        tracing::warn!(
            security = true,
            event = "unknown_device_blocked",
            "unknown-device ceiling reached"
        );
        let mut tx = s.db.begin_write().await?;
        let mut e = audit_entry(
            &staff.organization_id,
            Some(&staff.outlet_id),
            now,
            (ActorKind::System, None),
            "staff.unknown_device_blocked",
            ("staff", Some(staff.id.to_string())),
        );
        e.after = Some(serde_json::json!({ "client": "ip" }));
        repo::audit::append(&mut tx, &e).await?;
        tx.commit().await?;
        return Err(AppError::coded(ErrorCode::UnknownDeviceBlocked));
    }
    drop(conn);
    let ok = is_six_digits(pin)
        && verify_pin_blocking(
            &s.hash_slots,
            pin.to_owned(),
            staff.pin_hash.clone(),
            s.config.pin_pepper.clone(),
        )
        .await?;
    if ok {
        return Ok(Verified {
            key,
            unknown_slot,
            device_valid_for_staff,
        });
    }
    let client = if device.is_some() {
        "known_device"
    } else {
        "ip"
    };
    let mut tx = s.db.begin_write().await?;
    let mut e = audit_entry(
        &staff.organization_id,
        Some(&staff.outlet_id),
        now,
        (ActorKind::Staff, None),
        "staff.login_failed",
        ("staff", Some(staff.id.to_string())),
    );
    e.after = Some(serde_json::json!({
        "client": client, "step_up": purpose == Purpose::StepUp, "failures": failures,
    }));
    repo::audit::append(&mut tx, &e).await?;
    if failures >= 3 {
        let mut e = audit_entry(
            &staff.organization_id,
            Some(&staff.outlet_id),
            now,
            (ActorKind::System, None),
            "staff.locked",
            ("staff", Some(staff.id.to_string())),
        );
        e.after = Some(serde_json::json!({ "client": client }));
        repo::audit::append(&mut tx, &e).await?;
    }
    tx.commit().await?;
    if failures >= 3 {
        return Err(staff_locked(s, staff, outlet, &key, now).await);
    }
    let attempts_left = 3 - failures;
    Err(match purpose {
        Purpose::Session => AppError::coded(ErrorCode::PinInvalid),
        Purpose::StepUp => AppError::coded(ErrorCode::ApproverInvalid),
    }
    .with_details(serde_json::json!({
        "attempts_left": attempts_left, "staff_code": staff.staff_code,
    })))
}

/// `POST /api/staff/login`. Sequence (05 3.9): find the staff row by (outlet, code) on the
/// reader; `login_guard::reserve` in autocommit (plus `reserve_unknown_device` without a known
/// device); `auth::verify_pin_blocking`; on success one write transaction inserts the session,
/// clears the guard, returns the slot, sets `last_login_at` and audits `staff.login_succeeded`;
/// on failure audit `staff.login_failed` (and `staff.locked` when the reservation returned 3;
/// the 4.4 action names). No transaction spans the hash. Errors: 401 PIN_INVALID
/// (`details.attempts_left`, `staff_code`) or LOGIN_FAILED, 423 STAFF_LOCKED or
/// UNKNOWN_DEVICE_BLOCKED, 429 LOGIN_RATE_LIMITED (StaffLogin bucket, C-17).
pub async fn login(
    s: &AppState,
    req: LoginRequest,
    ctx: LoginContext,
) -> Result<LoginOutcome, AppError> {
    let now = s.now_ms();
    s.limiter
        .check(Bucket::StaffLogin, &ctx.client_ip.to_string(), now)
        .map_err(|retry_after_s| AppError::too_many(ErrorCode::LoginRateLimited, retry_after_s))?;
    // 4.7: several active outlets need `outlet_slug` (422 before any PIN work); an unknown
    // slug answers LOGIN_FAILED after the dummy verification, like an unknown code.
    let outlet = match req.outlet_slug.as_deref() {
        Some(slug) => match active_outlet_by_slug(s, slug).await {
            Ok(o) => Some(o),
            Err(e) if e.error_code() == ErrorCode::OutletNotFound => None,
            Err(e) => return Err(e),
        },
        None => {
            let mut list = repo::outlets::list_active(s.db.read()).await?;
            match list.len() {
                0 => None,
                1 => Some(list.remove(0)),
                _ => {
                    return Err(AppError::field("outlet_slug", "required", "Pilih outlet."));
                }
            }
        }
    };
    if let Some(outlet) = &outlet {
        crate::http::log_identity(&outlet.id, None);
    }
    if !is_six_digits(&req.pin) {
        return Err(AppError::field(
            "pin",
            "invalid",
            crate::text::PIN_FORMAT_MSG,
        ));
    }
    let staff = match (&outlet, crate::text::staff_code(&req.staff_code)) {
        (Some(outlet), Some(code)) => repo::staff::get_by_code(s.db.read(), &outlet.id, &code)
            .await?
            .filter(|st| st.is_active),
        _ => None,
    };
    let (Some(outlet), Some(staff)) = (outlet, staff) else {
        dummy_verify(s, &req.pin).await;
        tracing::info!(
            event = "login_unknown_code",
            "login with an unknown staff code or outlet"
        );
        return Err(AppError::coded(ErrorCode::LoginFailed));
    };
    let verified = check_pin(
        s,
        &staff,
        &outlet,
        &req.pin,
        Purpose::Session,
        Some(&ctx),
        None,
    )
    .await?;
    // 2.12: the staff member is named once the PIN verified, not on a failed attempt
    crate::http::log_identity(&staff.outlet_id, Some(&staff.id));
    let now = s.now_ms();
    let session_token = secret_token().map_err(|e| AppError::Internal(e.to_string()))?;
    let csrf_token = secret_token().map_err(|e| AppError::Internal(e.to_string()))?;
    let known_device_token = if verified.device_valid_for_staff {
        None
    } else {
        Some(secret_token().map_err(|e| AppError::Internal(e.to_string()))?)
    };
    // Only the class is stored, never the raw header (5.2 `LoginContext`).
    let user_agent = Some(ctx.user_agent_class.to_owned());
    let mut tx = s.db.begin_write().await?;
    repo::sessions::insert(
        &mut *tx,
        &NewSession {
            token_hash: token_hash(&session_token),
            organization_id: staff.organization_id.clone(),
            outlet_id: staff.outlet_id.clone(),
            staff_id: staff.id.clone(),
            csrf_token: csrf_token.clone(),
            now,
            absolute_expires_at: now + SESSION_ABSOLUTE_MS,
            user_agent,
        },
    )
    .await?;
    login_guard::clear(&mut tx, staff.id.as_str(), &verified.key).await?;
    if verified.unknown_slot {
        login_guard::release_unknown_device(&mut tx, staff.id.as_str()).await?;
    }
    repo::staff::set_last_login(&mut *tx, &staff.id, now).await?;
    match &known_device_token {
        Some(t) => {
            repo::devices::insert(
                &mut *tx,
                &NewKnownDevice {
                    token_hash: token_hash(t),
                    organization_id: staff.organization_id.clone(),
                    outlet_id: staff.outlet_id.clone(),
                    staff_id: staff.id.clone(),
                    now,
                    expires_at: now + KNOWN_DEVICE_MS,
                },
            )
            .await?;
        }
        None => {
            if let Some(d) = &ctx.known_device {
                repo::devices::touch(&mut *tx, &d.token_hash, now).await?;
            }
        }
    }
    let mut e = audit_entry(
        &staff.organization_id,
        Some(&staff.outlet_id),
        now,
        (ActorKind::Staff, Some(&staff.id)),
        "staff.login_succeeded",
        ("staff", Some(staff.id.to_string())),
    );
    e.after = Some(serde_json::json!({
        "client": if verified.device_valid_for_staff { "known_device" } else { "ip" },
    }));
    repo::audit::append(&mut tx, &e).await?;
    tx.commit().await?;
    Ok(LoginOutcome {
        response: LoginResponse {
            staff: StaffBrief {
                staff_id: staff.id.clone(),
                display_name: staff.display_name.clone(),
                role: staff.role,
                outlet: outlet_brief(s, &outlet),
            },
            csrf_token,
            redirect_to: role_home(staff.role).to_owned(),
            server_now: now,
        },
        session_token,
        known_device_token,
    })
}

/// `POST /api/staff/unlock` (read with `UnlockableSession`): the session's own PIN under the
/// lockout rules; success refreshes the idle timer.
pub async fn unlock_session(
    s: &AppState,
    who: &UnlockableSession,
    pin: &str,
    ctx: LoginContext,
) -> Result<StaffBrief, AppError> {
    let who = &who.session;
    let staff = repo::staff::get(s.db.read(), &who.staff_id)
        .await?
        .filter(|st| st.is_active)
        .ok_or_else(|| AppError::coded(ErrorCode::Unauthenticated))?;
    let outlet = outlet_of(s, &who.outlet_id).await?;
    let verified = check_pin(s, &staff, &outlet, pin, Purpose::Session, Some(&ctx), None).await?;
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    repo::sessions::touch(&mut *tx, &who.token_hash, now).await?;
    login_guard::clear(&mut tx, staff.id.as_str(), &verified.key).await?;
    if verified.unknown_slot {
        login_guard::release_unknown_device(&mut tx, staff.id.as_str()).await?;
    }
    let mut e = audit_entry(
        &staff.organization_id,
        Some(&staff.outlet_id),
        now,
        (ActorKind::Staff, Some(&staff.id)),
        "staff.unlocked",
        ("staff", Some(staff.id.to_string())),
    );
    e.after = Some(serde_json::json!({
        "client": if verified.device_valid_for_staff { "known_device" } else { "ip" },
        "screen": true,
    }));
    repo::audit::append(&mut tx, &e).await?;
    tx.commit().await?;
    Ok(StaffBrief {
        staff_id: staff.id,
        display_name: staff.display_name,
        role: staff.role,
        outlet: outlet_brief(s, &outlet),
    })
}

/// The owner step-up of 06 SEC-42 (4.7): `approver` (or, when `None`, the session itself when
/// it is an owner, else the outlet's only active owner, see [`implicit_approver`]) must be an
/// active owner of the session's outlet; the PIN is checked under the lockout rules with a key
/// bound to the session (3 failures lock that approver on that session for 5 minutes). Returns
/// the owner id. Errors, in this order: 422 VALIDATION_FAILED on `approver_staff_id`
/// (`required`) when no approver is named and none is implied (4.7: the request carries
/// `approver_staff_id` when the session is not an owner); 403 APPROVER_INVALID with
/// `details.field = "approver_staff_id"` when the named approver is not an active owner of the
/// session's outlet (3.4.1; the PIN was not checked, so a client can mark the approver instead
/// of the PIN); 403 APPROVER_INVALID with `details.attempts_left` and `details.staff_code` for a
/// wrong PIN; 423 STAFF_LOCKED. Only the void step-up passes `None` (every other step-up names
/// the owner session itself).
pub(crate) async fn verify_step_up(
    s: &AppState,
    who: &StaffSession,
    approver: Option<&StaffId>,
    pin: &str,
    ctx: &LoginContext,
) -> Result<StaffId, AppError> {
    let _ = ctx; // the lockout key is bound to the session, not the device (4.7)
    let not_an_owner = || {
        AppError::coded(ErrorCode::ApproverInvalid)
            .with_details(serde_json::json!({ "field": APPROVER_FIELD }))
    };
    let approver = match approver {
        Some(id) => repo::staff::get_in_outlet(s.db.read(), &who.outlet_id, id)
            .await?
            .ok_or_else(not_an_owner)?,
        None => implicit_approver(s, who).await?,
    };
    if approver.role != Role::Owner || !approver.is_active || approver.outlet_id != who.outlet_id {
        return Err(not_an_owner());
    }
    let outlet = outlet_of(s, &who.outlet_id).await?;
    let verified = check_pin(
        s,
        &approver,
        &outlet,
        pin,
        Purpose::StepUp,
        None,
        Some(&who.token_hash),
    )
    .await?;
    let mut conn = s.db.write().acquire().await?;
    login_guard::clear(&mut conn, approver.id.as_str(), &verified.key).await?;
    Ok(approver.id)
}

/// The session's own current PIN under the login lockout rules (own PIN change, 4.2
/// `change_own_pin`): 401 PIN_INVALID (`attempts_left`), 423 STAFF_LOCKED. Clears the guard on
/// success.
pub(crate) async fn verify_own_pin(
    s: &AppState,
    who: &StaffSession,
    pin: &str,
    ctx: &LoginContext,
) -> Result<StaffRow, AppError> {
    let staff = repo::staff::get(s.db.read(), &who.staff_id)
        .await?
        .filter(|st| st.is_active)
        .ok_or_else(|| AppError::coded(ErrorCode::Unauthenticated))?;
    let outlet = outlet_of(s, &who.outlet_id).await?;
    let verified = check_pin(s, &staff, &outlet, pin, Purpose::Session, Some(ctx), None).await?;
    let mut conn = s.db.write().acquire().await?;
    login_guard::clear(&mut conn, staff.id.as_str(), &verified.key).await?;
    if verified.unknown_slot {
        login_guard::release_unknown_device(&mut conn, staff.id.as_str()).await?;
    }
    Ok(staff)
}

/// The body field that names the approving owner of a step-up (`VoidRequest`, 5.2).
const APPROVER_FIELD: &str = "approver_staff_id";

/// The field message when a manager's void names no owner while several are active (10.2 S7:
/// the owner select is required then; the PIN was not checked, so nothing calls it wrong).
const APPROVER_REQUIRED: &str = "Pilih pemilik yang menyetujui pembatalan ini.";

/// The approver of a step-up when the request names none: the session's own staff row when it
/// is an owner, else the outlet's only active owner (D8: the no-JS void form shows a single
/// owner as text and posts no id). Otherwise the request lacks a field that 4.7 requires when
/// the session is not an owner: 422 VALIDATION_FAILED on `approver_staff_id` (`required`),
/// before any PIN check, so no lockout attempt is spent and nothing is audited (R2-01). The
/// outlet always keeps one active owner (409 LAST_OWNER), so "none" means "several".
pub(crate) async fn implicit_approver(
    s: &AppState,
    who: &StaffSession,
) -> Result<StaffRow, AppError> {
    let staff = repo::staff::list(s.db.read(), &who.outlet_id).await?;
    if let Some(me) = staff
        .iter()
        .find(|st| st.id == who.staff_id && st.role == Role::Owner && st.is_active)
    {
        return Ok(me.clone());
    }
    let owners: Vec<&StaffRow> = staff
        .iter()
        .filter(|st| st.role == Role::Owner && st.is_active)
        .collect();
    match owners.as_slice() {
        [only] => Ok((*only).clone()),
        _ => Err(AppError::field(
            APPROVER_FIELD,
            "required",
            APPROVER_REQUIRED,
        )),
    }
}

/// `POST /api/staff/logout` and the `POST /staff/logout` form (read with
/// `UnlockableSession`, so a locked screen can still log out): deletes the server session row
/// (4.7, 06 SEC-40; the handler expires the cookie and sends `Clear-Site-Data: "cache"`) and
/// ends the open streams of this staff member that use it.
pub async fn logout(s: &AppState, who: &UnlockableSession) -> Result<(), AppError> {
    let who = &who.session;
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    repo::sessions::delete(&mut *tx, &who.token_hash).await?;
    let e = audit_entry(
        &who.organization_id,
        Some(&who.outlet_id),
        now,
        (ActorKind::Staff, Some(&who.staff_id)),
        "staff.logout",
        ("staff", Some(who.staff_id.to_string())),
    );
    repo::audit::append(&mut tx, &e).await?;
    tx.commit().await?;
    s.hub.publish(
        &who.outlet_id,
        now,
        DomainEvent::SessionRevoked {
            staff_id: Some(who.staff_id.clone()),
        },
    );
    Ok(())
}

/// `POST /api/admin/sessions/revoke-all` ("Keluarkan Semua Perangkat", OwnerOnly + step-up, 06
/// SEC-41, SEC-42): an absent `step_up_pin` is 403 STEP_UP_REQUIRED; every session of the
/// outlet except the caller's is revoked, and every known device of the outlet (the caller's
/// too: a lost tablet must lose its unknown-device exemption); audits `sessions.revoked_all`;
/// publishes `SessionRevoked { staff_id: None }`.
pub async fn revoke_all_sessions(
    s: &AppState,
    who: &StaffSession,
    req: RevokeAllRequest,
    ctx: LoginContext,
) -> Result<(), AppError> {
    if who.role != Role::Owner {
        return Err(AppError::coded(ErrorCode::Forbidden)
            .with_details(serde_json::json!({ "permission": permission::SESSIONS_REVOKE_ALL }))
            .for_staff());
    }
    let Some(pin) = req.step_up_pin.as_deref().filter(|p| !p.is_empty()) else {
        return Err(AppError::coded(ErrorCode::StepUpRequired)
            .with_details(serde_json::json!({ "Aksi": "Mengeluarkan semua perangkat" }))
            .for_staff());
    };
    verify_step_up(s, who, Some(&who.staff_id), pin, &ctx).await?;
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let sessions =
        repo::sessions::revoke_outlet_except(&mut *tx, &who.outlet_id, &who.token_hash, now)
            .await?;
    let devices = repo::devices::revoke_outlet(&mut *tx, &who.outlet_id, now).await?;
    let mut e = audit_entry(
        &who.organization_id,
        Some(&who.outlet_id),
        now,
        (ActorKind::Staff, Some(&who.staff_id)),
        "sessions.revoked_all",
        ("outlet", Some(who.outlet_id.to_string())),
    );
    e.after = Some(serde_json::json!({ "sessions": sessions, "devices": devices }));
    repo::audit::append(&mut tx, &e).await?;
    tx.commit().await?;
    s.hub.publish(
        &who.outlet_id,
        now,
        DomainEvent::SessionRevoked { staff_id: None },
    );
    Ok(())
}

/// `GET /api/staff/me`.
pub async fn me(s: &AppState, who: &StaffSession) -> Result<StaffBrief, AppError> {
    let outlet = outlet_of(s, &who.outlet_id).await?;
    Ok(StaffBrief {
        staff_id: who.staff_id.clone(),
        display_name: who.display_name.clone(),
        role: who.role,
        outlet: outlet_brief(s, &outlet),
    })
}
