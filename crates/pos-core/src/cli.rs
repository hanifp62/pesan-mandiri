//! CLI services of 2.11 (`pesan-mandiri init`, `pesan-mandiri staff reset-pin --owner`):
//! called only by pos-server's CLI, never by a route, with no `AppState` because no server
//! runs (4.2 `cli.rs`).

use crate::auth::{hash_pin, validate_new_pin};
use crate::codes;
use crate::db::Db;
use crate::domain::{ActorKind, OrganizationId, OutletId, Role, StaffId};
use crate::error::AppError;
use crate::repo;
use crate::services::flow::audit_entry;

/// `pesan-mandiri init` input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitRequest {
    /// Outlet display name.
    pub outlet_name: String,
    /// Outlet slug (3.8 slug rule).
    pub outlet_slug: String,
    /// Owner display name (default "Pemilik").
    pub owner_name: String,
    /// Owner staff code (default "PEMILIK").
    pub owner_code: String,
    /// The owner PIN, given or generated.
    pub pin: InitPin,
}

/// How the owner PIN is chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InitPin {
    /// Read from stdin by the CLI (never argv); `auth::validate_new_pin` applies.
    Given(String),
    /// `--generate-pin`: `codes::new_pin`, printed once.
    Generate,
}

/// What `cli_init` created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitOutcome {
    /// New tenant.
    pub organization_id: OrganizationId,
    /// New outlet.
    pub outlet_id: OutletId,
    /// The owner's staff code.
    pub owner_code: String,
    /// The generated PIN (`InitPin::Generate` only).
    pub generated_pin: Option<String>,
}

/// CLI failures and their exit codes (2.11).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CliError {
    /// An organization exists already (exit 1).
    #[error("installation already initialized")]
    AlreadyInitialized,
    /// A 3.8 field message (exit 2).
    #[error("{0}")]
    Invalid(String),
    /// No owner with that staff code (exit 1).
    #[error("owner not found")]
    OwnerNotFound,
    /// The code exists in several outlets: pass `--outlet` (exit 2).
    #[error("several outlets have this staff code: pass --outlet")]
    AmbiguousOwner,
    /// Database failure (exit 1).
    #[error("database error: {0}")]
    Db(String),
}

impl CliError {
    /// The process exit code of 2.11.
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::AlreadyInitialized | Self::OwnerNotFound | Self::Db(_) => 1,
            Self::Invalid(_) | Self::AmbiguousOwner => 2,
        }
    }
}

/// Organization name of a fresh installation (2.11).
pub const INIT_ORGANIZATION: &str = "Usaha Saya";

impl From<sqlx::Error> for CliError {
    fn from(e: sqlx::Error) -> Self {
        Self::Db(e.to_string())
    }
}

/// The field message of a validation error (3.8 copy), for `CliError::Invalid`.
fn invalid(e: AppError) -> CliError {
    match e {
        AppError::Validation(fields) => CliError::Invalid(
            fields
                .into_iter()
                .map(|f| f.message)
                .collect::<Vec<_>>()
                .join(" "),
        ),
        other => CliError::Invalid(other.message()),
    }
}

/// A new PIN for the CLI: `Given` passes `validate_new_pin` (3.8), `Generate` draws one with
/// `codes::new_pin` and returns it so the CLI prints it once.
fn chosen_pin(pin: InitPin) -> Result<(String, Option<String>), CliError> {
    match pin {
        InitPin::Given(p) => {
            validate_new_pin(&p).map_err(invalid)?;
            Ok((p, None))
        }
        InitPin::Generate => {
            let p = codes::new_pin().map_err(|e| CliError::Db(e.to_string()))?;
            Ok((p.clone(), Some(p)))
        }
    }
}

/// argon2 on the blocking pool, outside any transaction (06 SEC-69), with the exact pepper
/// bytes the server uses.
async fn hash(pin: &str, pepper: &[u8]) -> Result<String, CliError> {
    let (pin, pepper) = (pin.to_owned(), pepper.to_vec());
    tokio::task::spawn_blocking(move || hash_pin(&pin, &pepper))
        .await
        .map_err(|e| CliError::Db(format!("pin hash task: {e}")))?
        .map_err(|e| CliError::Db(e.to_string()))
}

/// `pesan-mandiri init` (2.11, 06 SEC-72): only on a database without an organization
/// (`AlreadyInitialized`, exit 1). Validates the slug, the outlet and owner names, the owner
/// code and a given PIN (`Invalid` with the 3.8 field message, exit 2), hashes the PIN with
/// `pepper` before the write transaction, then creates in one transaction the organization
/// `Usaha Saya`, the outlet (not demo, offset 420, no menu, no tables) and the owner, and audits
/// `staff.created` with `actor_kind = 'system'`.
pub async fn cli_init(
    db: &Db,
    pepper: &[u8],
    req: InitRequest,
    now_ms: i64,
) -> Result<InitOutcome, CliError> {
    if repo::outlets::count_organizations(db.read()).await? > 0 {
        return Err(CliError::AlreadyInitialized);
    }
    if !crate::config::is_valid_slug(&req.outlet_slug) {
        return Err(CliError::Invalid(
            "Slug outlet harus 3 sampai 40 huruf kecil, angka, atau tanda hubung.".to_owned(),
        ));
    }
    let outlet_name = crate::text::OUTLET_NAME
        .required("outlet_name", &req.outlet_name)
        .map_err(invalid)?;
    let owner_name = crate::text::STAFF_DISPLAY_NAME
        .required("owner_name", &req.owner_name)
        .map_err(invalid)?;
    let owner_code = crate::text::staff_code(&req.owner_code).ok_or_else(|| {
        CliError::Invalid("Kode staf hanya boleh huruf dan angka, 3 sampai 12 karakter.".to_owned())
    })?;
    let (pin, generated_pin) = chosen_pin(req.pin)?;
    let pin_hash = hash(&pin, pepper).await?;
    let organization_id = OrganizationId::generate();
    let outlet_id = OutletId::generate();
    let owner_id = StaffId::generate();
    let mut tx = db.begin_write().await?;
    if repo::outlets::count_organizations(&mut *tx).await? > 0 {
        tx.rollback().await?;
        return Err(CliError::AlreadyInitialized);
    }
    repo::outlets::insert_organization(
        &mut *tx,
        &repo::OrganizationRow {
            id: organization_id.clone(),
            name: INIT_ORGANIZATION.to_owned(),
            created_at: now_ms,
            updated_at: now_ms,
        },
    )
    .await?;
    repo::outlets::insert_outlet(
        &mut *tx,
        &repo::NewOutlet {
            id: outlet_id.clone(),
            organization_id: organization_id.clone(),
            slug: req.outlet_slug.clone(),
            name: outlet_name,
            is_demo: false,
            utc_offset_minutes: 420,
            qris_merchant_name: None,
            privacy_contact: None,
            sdg_card_enabled: false,
            now: now_ms,
        },
    )
    .await?;
    repo::staff::insert(
        &mut *tx,
        &repo::NewStaff {
            id: owner_id.clone(),
            organization_id: organization_id.clone(),
            outlet_id: outlet_id.clone(),
            display_name: owner_name,
            staff_code: owner_code.clone(),
            role: Role::Owner,
            pin_hash,
            now: now_ms,
        },
    )
    .await?;
    let mut e = audit_entry(
        &organization_id,
        Some(&outlet_id),
        now_ms,
        (ActorKind::System, None),
        "staff.created",
        ("staff", Some(owner_id.to_string())),
    );
    e.after = Some(serde_json::json!({
        "code": owner_code, "role": Role::Owner, "via": "cli_init",
    }));
    repo::audit::append(&mut tx, &e).await?;
    tx.commit().await?;
    Ok(InitOutcome {
        organization_id,
        outlet_id,
        owner_code,
        generated_pin,
    })
}

/// `pesan-mandiri staff reset-pin --owner --code <CODE> [--outlet <slug>]` (2.11, 06 SEC-42):
/// finds the owner with that staff code (`OwnerNotFound`, exit 1; `AmbiguousOwner`, exit 2,
/// when owners of several outlets share the code and no slug is given), validates the new PIN
/// (`Invalid`), hashes it before the transaction, then in one transaction stores it, revokes
/// every session and known device of that owner, clears its lockouts and audits
/// `staff.pin_reset` and `session.revoked` with `actor_kind = 'system'`. A running server
/// honours the revocation at the next request and ends that owner's streams within one tick.
pub async fn cli_reset_owner_pin(
    db: &Db,
    pepper: &[u8],
    staff_code: &str,
    outlet_slug: Option<&str>,
    pin: &str,
    now_ms: i64,
) -> Result<(), CliError> {
    let code = crate::text::staff_code(staff_code).ok_or(CliError::OwnerNotFound)?;
    let owners = repo::staff::owners_by_code(db.read(), &code).await?;
    let owner_id = match (outlet_slug, owners.as_slice()) {
        (_, []) => return Err(CliError::OwnerNotFound),
        (Some(slug), list) => list
            .iter()
            .find(|(_, s)| s == slug)
            .map(|(id, _)| id.clone())
            .ok_or(CliError::OwnerNotFound)?,
        (None, [(id, _)]) => id.clone(),
        (None, _) => return Err(CliError::AmbiguousOwner),
    };
    validate_new_pin(pin).map_err(invalid)?;
    let pin_hash = hash(pin, pepper).await?;
    let mut tx = db.begin_write().await?;
    let Some(owner) = repo::staff::get(&mut *tx, &owner_id).await? else {
        tx.rollback().await?;
        return Err(CliError::OwnerNotFound);
    };
    repo::staff::set_pin(&mut *tx, &owner.id, &pin_hash, now_ms).await?;
    let sessions = repo::sessions::revoke_for_staff(&mut *tx, &owner.id, now_ms).await?;
    let devices = repo::devices::revoke_for_staff(&mut *tx, &owner.id, now_ms).await?;
    crate::login_guard::clear_staff(&mut tx, owner.id.as_str()).await?;
    repo::staff::reset_unknown_failures(&mut *tx, &owner.id, now_ms).await?;
    let e = audit_entry(
        &owner.organization_id,
        Some(&owner.outlet_id),
        now_ms,
        (ActorKind::System, None),
        "staff.pin_reset",
        ("staff", Some(owner.id.to_string())),
    );
    repo::audit::append(&mut tx, &e).await?;
    let mut e = audit_entry(
        &owner.organization_id,
        Some(&owner.outlet_id),
        now_ms,
        (ActorKind::System, None),
        "session.revoked",
        ("staff", Some(owner.id.to_string())),
    );
    e.after = Some(serde_json::json!({
        "cause": "pin_reset", "sessions": sessions, "devices": devices,
    }));
    repo::audit::append(&mut tx, &e).await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_follow_2_11() {
        assert_eq!(CliError::AlreadyInitialized.exit_code(), 1);
        assert_eq!(CliError::Invalid("x".into()).exit_code(), 2);
        assert_eq!(CliError::OwnerNotFound.exit_code(), 1);
        assert_eq!(CliError::AmbiguousOwner.exit_code(), 2);
        assert_eq!(CliError::Db("x".into()).exit_code(), 1);
    }
}
