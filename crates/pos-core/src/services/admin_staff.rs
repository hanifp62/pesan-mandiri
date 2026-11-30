//! Staff accounts (4.2 `admin_staff.rs`; 06 SEC-41, SEC-42, SEC-64). ManagerOps with the SEC-64
//! rules: a manager lists, creates, changes, resets and unlocks only cashier and kitchen
//! accounts (403 FORBIDDEN otherwise); nobody changes their own role or deactivates themselves
//! (409 SELF_CHANGE_NOT_ALLOWED); granting owner or manager needs the owner's `step_up_pin`
//! (403 STEP_UP_REQUIRED before any other validation of the body); the last active owner cannot
//! be demoted or deactivated (409 LAST_OWNER); a PIN change or reset, a role change and a
//! deactivation revoke every session and known device of that staff member in the same
//! transaction (06 SEC-41, audit `session.revoked`).

use std::collections::HashMap;

use super::admin_menu::require_role;
use super::auth::{verify_own_pin, verify_step_up};
use super::flow::audit_entry;
use crate::api::{
    LoginContext, OwnPinChangeRequest, PinResetRequest, StaffInput, StaffPatch, StaffView,
};
use crate::auth::{StaffSession, hash_pin_blocking, permission, validate_new_pin};
use crate::domain::{ActorKind, OutletId, Role, StaffId};
use crate::error::{AppError, ErrorCode};
use crate::realtime::DomainEvent;
use crate::repo::{self, NewStaff, StaffRow};
use crate::state::AppState;

const MANAGERS: &[Role] = &[Role::Owner, Role::Manager];

fn view(row: &StaffRow, locks: &HashMap<StaffId, i64>) -> StaffView {
    StaffView {
        id: row.id.clone(),
        display_name: row.display_name.clone(),
        staff_code: row.staff_code.clone(),
        role: row.role,
        is_active: row.is_active,
        locked_until: locks.get(&row.id).copied(),
        last_login_at: row.last_login_at,
    }
}

async fn locks(s: &AppState, outlet: &OutletId) -> Result<HashMap<StaffId, i64>, AppError> {
    Ok(repo::staff::lock_ends(s.db.read(), outlet, s.now_ms())
        .await?
        .into_iter()
        .collect())
}

async fn target(s: &AppState, who: &StaffSession, id: &StaffId) -> Result<StaffRow, AppError> {
    repo::staff::get_in_outlet(s.db.read(), &who.outlet_id, id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))
}

async fn current_view(
    s: &AppState,
    who: &StaffSession,
    id: &StaffId,
) -> Result<StaffView, AppError> {
    let row = target(s, who, id).await?;
    Ok(view(&row, &locks(s, &who.outlet_id).await?))
}

fn display_name(raw: &str) -> Result<String, AppError> {
    crate::text::required(
        "display_name",
        raw,
        40,
        "Isi nama staf.",
        "Nama staf maksimal 40 karakter.",
    )
}

fn code_of(raw: &str) -> Result<String, AppError> {
    crate::text::staff_code(raw).ok_or_else(|| {
        AppError::field(
            "staff_code",
            "invalid",
            "Kode staf hanya boleh huruf dan angka, 3 sampai 12 karakter.",
        )
    })
}

fn unique_error(e: sqlx::Error) -> AppError {
    if crate::db::is_unique_violation(&e) {
        if repo::staff::is_staff_code_violation(&e) {
            AppError::coded(ErrorCode::StaffCodeTaken)
        } else {
            AppError::coded(ErrorCode::NameTaken)
        }
    } else {
        e.into()
    }
}

/// Owner and manager accounts: only an owner grants or changes them (06 SEC-64).
fn is_privileged(role: Role) -> bool {
    match role {
        Role::Owner | Role::Manager => true,
        Role::Cashier | Role::Kitchen => false,
    }
}

/// 403 FORBIDDEN (C-20) for a SEC-64 or SEC-42 limit: `details.permission` names the 06 2.6
/// row that sets the limit, `staff.manage` (the `{aksi}` phrase comes from
/// `pos_ui::copy::action_label`; see `crate::auth::permission`).
fn forbidden() -> AppError {
    AppError::coded(ErrorCode::Forbidden)
        .with_details(serde_json::json!({ "permission": permission::STAFF_MANAGE }))
        .for_staff()
}

/// SEC-64: a manager may only touch cashier and kitchen accounts.
fn manager_may(who: &StaffSession, roles: &[Role]) -> Result<(), AppError> {
    if who.role == Role::Manager && roles.iter().copied().any(is_privileged) {
        return Err(forbidden());
    }
    Ok(())
}

/// The step-up PIN for granting owner or manager: present (else 403 STEP_UP_REQUIRED, checked
/// before any other validation of the body, 4.7).
fn step_up_pin(pin: Option<&str>) -> Result<&str, AppError> {
    pin.filter(|p| !p.is_empty()).ok_or_else(|| {
        AppError::coded(ErrorCode::StepUpRequired)
            .with_details(serde_json::json!({ "Aksi": "Memberi peran pemilik atau manajer" }))
            .for_staff()
    })
}

/// Revokes every session and known device of a staff member in the caller's transaction and
/// audits `session.revoked` (4.4).
async fn revoke_staff(
    conn: &mut sqlx::SqliteConnection,
    actor: (ActorKind, Option<&StaffId>),
    staff: &StaffRow,
    cause: &str,
    now: i64,
) -> Result<(), AppError> {
    let sessions = repo::sessions::revoke_for_staff(&mut *conn, &staff.id, now).await?;
    let devices = repo::devices::revoke_for_staff(&mut *conn, &staff.id, now).await?;
    let mut e = audit_entry(
        &staff.organization_id,
        Some(&staff.outlet_id),
        now,
        actor,
        "session.revoked",
        ("staff", Some(staff.id.to_string())),
    );
    e.after = Some(serde_json::json!({
        "cause": cause, "sessions": sessions, "devices": devices,
    }));
    repo::audit::append(conn, &e).await?;
    Ok(())
}

/// `GET /api/admin/staff` (ManagerOps): the owner sees every account of the outlet; a manager
/// sees only the cashier and kitchen accounts (S8, 06 SEC-64).
pub async fn list_staff(s: &AppState, who: &StaffSession) -> Result<Vec<StaffView>, AppError> {
    require_role(who, MANAGERS, permission::STAFF_MANAGE)?;
    let rows = repo::staff::list(s.db.read(), &who.outlet_id).await?;
    let locks = locks(s, &who.outlet_id).await?;
    // S8, SEC-64: a manager sees only cashier and kitchen accounts
    let visible = |r: &&repo::StaffRow| {
        who.role == Role::Owner || matches!(r.role, Role::Cashier | Role::Kitchen)
    };
    Ok(rows
        .iter()
        .filter(visible)
        .map(|r| view(r, &locks))
        .collect())
}

/// `POST /api/admin/staff` (ManagerOps, SEC-64): a manager creates only cashier and kitchen
/// accounts (403 FORBIDDEN); granting owner or manager needs the owner's `step_up_pin` (403
/// STEP_UP_REQUIRED when absent, before any other validation; 403 APPROVER_INVALID; 423
/// STAFF_LOCKED); 409 NAME_TAKEN, STAFF_CODE_TAKEN; 422 PIN_TOO_WEAK. Audits `staff.created`.
pub async fn create_staff(
    s: &AppState,
    who: &StaffSession,
    req: StaffInput,
    ctx: LoginContext,
) -> Result<StaffView, AppError> {
    require_role(who, MANAGERS, permission::STAFF_MANAGE)?;
    manager_may(who, &[req.role])?;
    let pin = if is_privileged(req.role) {
        Some(step_up_pin(req.step_up_pin.as_deref())?)
    } else {
        None
    };
    let name = display_name(&req.display_name)?;
    let code = code_of(&req.staff_code)?;
    validate_new_pin(&req.pin)?;
    if let Some(pin) = pin {
        verify_step_up(s, who, Some(&who.staff_id), pin, &ctx).await?;
    }
    let hash =
        hash_pin_blocking(&s.hash_slots, req.pin.clone(), s.config.pin_pepper.clone()).await?;
    let now = s.now_ms();
    let id = StaffId::generate();
    let mut tx = s.db.begin_write().await?;
    repo::staff::insert(
        &mut *tx,
        &NewStaff {
            id: id.clone(),
            organization_id: who.organization_id.clone(),
            outlet_id: who.outlet_id.clone(),
            display_name: name.clone(),
            staff_code: code.clone(),
            role: req.role,
            pin_hash: hash,
            now,
        },
    )
    .await
    .map_err(unique_error)?;
    let mut e = audit_entry(
        &who.organization_id,
        Some(&who.outlet_id),
        now,
        (ActorKind::Staff, Some(&who.staff_id)),
        "staff.created",
        ("staff", Some(id.to_string())),
    );
    e.after = Some(serde_json::json!({ "name": name, "code": code, "role": req.role }));
    repo::audit::append(&mut tx, &e).await?;
    tx.commit().await?;
    current_view(s, who, &id).await
}

/// `PATCH /api/admin/staff/{id}` (ManagerOps, SEC-64). A manager changes only cashier and
/// kitchen accounts and never grants owner or manager (403 FORBIDDEN); a change of one's own
/// role or a self deactivation is 409 SELF_CHANGE_NOT_ALLOWED; granting owner or manager needs
/// the owner's `step_up_pin` (403 STEP_UP_REQUIRED before any other validation); 409
/// LAST_OWNER; a role change or deactivation revokes that staff member's sessions and known
/// devices in the same transaction. Audits `staff.updated` with the changed fields only.
pub async fn patch_staff(
    s: &AppState,
    who: &StaffSession,
    id: &StaffId,
    req: StaffPatch,
    ctx: LoginContext,
) -> Result<StaffView, AppError> {
    require_role(who, MANAGERS, permission::STAFF_MANAGE)?;
    let before = target(s, who, id).await?;
    let new_role = req.role.unwrap_or(before.role);
    manager_may(who, &[before.role, new_role])?;
    let role_changed = new_role != before.role;
    let deactivated = before.is_active && req.is_active == Some(false);
    if id == &who.staff_id && (role_changed || deactivated) {
        return Err(AppError::coded(ErrorCode::SelfChangeNotAllowed).for_staff());
    }
    let pin = if role_changed && is_privileged(new_role) {
        Some(step_up_pin(req.step_up_pin.as_deref())?)
    } else {
        None
    };
    let mut row = before.clone();
    row.role = new_role;
    if let Some(n) = &req.display_name {
        row.display_name = display_name(n)?;
    }
    if let Some(c) = &req.staff_code {
        row.staff_code = code_of(c)?;
    }
    if let Some(a) = req.is_active {
        row.is_active = a;
    }
    if let Some(pin) = pin {
        verify_step_up(s, who, Some(&who.staff_id), pin, &ctx).await?;
    }
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let losing_owner = before.role == Role::Owner
        && before.is_active
        && (row.role != Role::Owner || !row.is_active);
    if losing_owner && repo::staff::count_active_owners(&mut *tx, &who.outlet_id).await? <= 1 {
        return Err(AppError::coded(ErrorCode::LastOwner).for_staff());
    }
    repo::staff::update(&mut *tx, &row, now)
        .await
        .map_err(unique_error)?;
    let revoke = role_changed || deactivated;
    if revoke {
        let cause = if deactivated {
            "deactivated"
        } else {
            "role_changed"
        };
        revoke_staff(
            &mut tx,
            (ActorKind::Staff, Some(&who.staff_id)),
            &row,
            cause,
            now,
        )
        .await?;
    }
    let mut changed_before = serde_json::Map::new();
    let mut changed_after = serde_json::Map::new();
    let mut note = |key: &str, b: serde_json::Value, a: serde_json::Value| {
        if b != a {
            changed_before.insert(key.to_owned(), b);
            changed_after.insert(key.to_owned(), a);
        }
    };
    note(
        "name",
        before.display_name.clone().into(),
        row.display_name.clone().into(),
    );
    note(
        "code",
        before.staff_code.clone().into(),
        row.staff_code.clone().into(),
    );
    note(
        "role",
        serde_json::json!(before.role),
        serde_json::json!(row.role),
    );
    note("active", before.is_active.into(), row.is_active.into());
    if !changed_after.is_empty() {
        let mut e = audit_entry(
            &who.organization_id,
            Some(&who.outlet_id),
            now,
            (ActorKind::Staff, Some(&who.staff_id)),
            "staff.updated",
            ("staff", Some(id.to_string())),
        );
        e.before = Some(serde_json::Value::Object(changed_before));
        e.after = Some(serde_json::Value::Object(changed_after));
        repo::audit::append(&mut tx, &e).await?;
    }
    tx.commit().await?;
    if revoke {
        s.hub.publish(
            &who.outlet_id,
            now,
            DomainEvent::SessionRevoked {
                staff_id: Some(id.clone()),
            },
        );
    }
    current_view(s, who, id).await
}

/// `POST /api/admin/staff/{id}/reset-pin` (ManagerOps, SEC-64: a manager resets only cashier
/// and kitchen PINs; an owner's PIN is reset only with the CLI `staff reset-pin --owner`, 06
/// SEC-42). Revokes sessions and known devices, clears lockouts, audits `staff.pin_reset`.
pub async fn reset_staff_pin(
    s: &AppState,
    who: &StaffSession,
    id: &StaffId,
    req: PinResetRequest,
) -> Result<StaffView, AppError> {
    require_role(who, MANAGERS, permission::STAFF_MANAGE)?;
    let row = target(s, who, id).await?;
    manager_may(who, &[row.role])?;
    if row.role == Role::Owner {
        // SEC-42: an owner's PIN is reset only through the CLI (2.11)
        return Err(forbidden());
    }
    validate_new_pin(&req.new_pin)?;
    let hash = hash_pin_blocking(
        &s.hash_slots,
        req.new_pin.clone(),
        s.config.pin_pepper.clone(),
    )
    .await?;
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    repo::staff::set_pin(&mut *tx, &row.id, &hash, now).await?;
    let actor = (ActorKind::Staff, Some(&who.staff_id));
    revoke_staff(&mut tx, actor, &row, "pin_reset", now).await?;
    crate::login_guard::clear_staff(&mut tx, row.id.as_str()).await?;
    repo::staff::reset_unknown_failures(&mut *tx, &row.id, now).await?;
    let e = audit_entry(
        &row.organization_id,
        Some(&row.outlet_id),
        now,
        actor,
        "staff.pin_reset",
        ("staff", Some(row.id.to_string())),
    );
    repo::audit::append(&mut tx, &e).await?;
    tx.commit().await?;
    s.hub.publish(
        &row.outlet_id,
        now,
        DomainEvent::SessionRevoked {
            staff_id: Some(row.id.clone()),
        },
    );
    current_view(s, who, id).await
}

/// `POST /api/admin/staff/{id}/unlock` (ManagerOps, SEC-64): clears lockouts and the
/// unknown-device ceiling (audit `staff.unlocked`).
pub async fn unlock_staff(
    s: &AppState,
    who: &StaffSession,
    id: &StaffId,
) -> Result<StaffView, AppError> {
    require_role(who, MANAGERS, permission::STAFF_MANAGE)?;
    let row = target(s, who, id).await?;
    manager_may(who, &[row.role])?;
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let cleared = crate::login_guard::clear_staff(&mut tx, row.id.as_str()).await?;
    repo::staff::reset_unknown_failures(&mut *tx, &row.id, now).await?;
    let mut e = audit_entry(
        &who.organization_id,
        Some(&who.outlet_id),
        now,
        (ActorKind::Staff, Some(&who.staff_id)),
        "staff.unlocked",
        ("staff", Some(row.id.to_string())),
    );
    e.after = Some(serde_json::json!({ "cleared_locks": cleared }));
    repo::audit::append(&mut tx, &e).await?;
    tx.commit().await?;
    current_view(s, who, id).await
}

/// `POST /api/staff/me/pin` (any role, 204): the new PIN must pass the 3.8 rules (422
/// PIN_TOO_WEAK, or the field message for a malformed one); the current PIN is checked under
/// the login lockout rules (401 PIN_INVALID, 423 STAFF_LOCKED). In one transaction the PIN is
/// stored, every other session and every known device of this staff member is revoked (the
/// calling session stays), and `staff.pin_changed` plus `session.revoked` are audited; then
/// `SessionRevoked` ends the other sessions' streams.
pub async fn change_own_pin(
    s: &AppState,
    who: &StaffSession,
    req: OwnPinChangeRequest,
    ctx: LoginContext,
) -> Result<(), AppError> {
    validate_new_pin(&req.new_pin).map_err(|e| match e {
        AppError::Validation(mut fields) => {
            for f in &mut fields {
                f.field = "new_pin".to_owned();
            }
            AppError::Validation(fields)
        }
        other => other,
    })?;
    let staff = verify_own_pin(s, who, &req.current_pin, &ctx)
        .await
        .map_err(AppError::for_staff)?;
    let hash = hash_pin_blocking(
        &s.hash_slots,
        req.new_pin.clone(),
        s.config.pin_pepper.clone(),
    )
    .await?;
    let now = s.now_ms();
    let actor = (ActorKind::Staff, Some(&who.staff_id));
    let mut tx = s.db.begin_write().await?;
    repo::staff::set_pin(&mut *tx, &staff.id, &hash, now).await?;
    let sessions =
        repo::sessions::revoke_for_staff_except(&mut *tx, &staff.id, &who.token_hash, now).await?;
    let devices = repo::devices::revoke_for_staff(&mut *tx, &staff.id, now).await?;
    let e = audit_entry(
        &staff.organization_id,
        Some(&staff.outlet_id),
        now,
        actor,
        "staff.pin_changed",
        ("staff", Some(staff.id.to_string())),
    );
    repo::audit::append(&mut tx, &e).await?;
    let mut e = audit_entry(
        &staff.organization_id,
        Some(&staff.outlet_id),
        now,
        actor,
        "session.revoked",
        ("staff", Some(staff.id.to_string())),
    );
    e.after = Some(serde_json::json!({
        "cause": "pin_changed", "sessions": sessions, "devices": devices,
    }));
    repo::audit::append(&mut tx, &e).await?;
    tx.commit().await?;
    s.hub.publish(
        &staff.outlet_id,
        now,
        DomainEvent::SessionRevoked {
            staff_id: Some(staff.id.clone()),
        },
    );
    Ok(())
}
