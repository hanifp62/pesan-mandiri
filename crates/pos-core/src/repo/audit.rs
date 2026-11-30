//! `audit_log`: append-only and hash-chained (06 SEC-78, BUILD_SPEC 4.4).
//! `hash = sha256_hex(prev_hash_or_64_zeros || canonical)`, where `canonical` is
//! `serde_json::to_string` of `AuditCanonical` (`id` first, then every stored column in the
//! 4.4 order, `before_json`/`after_json` as the stored strings). The id is assigned inside the
//! single-writer transaction, so the chain is linear. Never personal data: orders are
//! referenced by id.

use std::future::Future;

use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::{SqliteConnection, SqliteExecutor};

use crate::domain::{ActorKind, OrganizationId, OutletId, StaffId};

tokio::task_local! {
    static CURRENT_REQUEST_ID: Option<String>;
}

/// Runs `fut` with `request_id` bound for automatic `audit_log.request_id` population.
pub async fn with_request_id<F: Future>(request_id: Option<String>, fut: F) -> F::Output {
    CURRENT_REQUEST_ID.scope(request_id, fut).await
}

/// Returns the active HTTP `x-request-id` bound by [`with_request_id`], if any.
pub fn current_request_id() -> Option<String> {
    CURRENT_REQUEST_ID.try_with(Clone::clone).ok().flatten()
}

/// `audit_log` row.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AuditLogRow {
    /// Id.
    pub id: i64,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: Option<OutletId>,
    /// When.
    pub at_ms: i64,
    /// Actor kind.
    pub actor_kind: ActorKind,
    /// Staff actor.
    pub actor_staff_id: Option<StaffId>,
    /// `menu.updated`, `order.voided`, ... (4.4).
    pub action: String,
    /// `order`, `menu_item`, `staff`, ...
    pub target_type: String,
    /// Target id.
    pub target_id: Option<String>,
    /// Before (JSON text).
    pub before_json: Option<String>,
    /// After (JSON text).
    pub after_json: Option<String>,
    /// Reason (voids).
    pub reason: Option<String>,
    /// `x-request-id`.
    pub request_id: Option<String>,
    /// Previous row's hash.
    pub prev_hash: Option<String>,
    /// This row's hash.
    pub hash: String,
}

/// One audit entry to append.
#[derive(Debug, Clone)]
pub struct AuditEntry {
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: Option<OutletId>,
    /// When.
    pub at_ms: i64,
    /// Actor kind.
    pub actor_kind: ActorKind,
    /// Staff actor.
    pub actor_staff_id: Option<StaffId>,
    /// Action name.
    pub action: &'static str,
    /// Target type.
    pub target_type: &'static str,
    /// Target id.
    pub target_id: Option<String>,
    /// Before values (never personal data; at most 4096 chars serialized).
    pub before: Option<serde_json::Value>,
    /// After values.
    pub after: Option<serde_json::Value>,
    /// Reason.
    pub reason: Option<String>,
    /// Request id.
    pub request_id: Option<String>,
}

/// Result of [`verify_chain`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditVerify {
    /// Rows checked.
    pub rows: u64,
    /// First row whose `prev_hash` or `hash` does not match, if any.
    pub first_broken_id: Option<i64>,
}

/// The hashed form of one row (4.4 `AuditCanonical`, field order as written there).
#[derive(Serialize)]
struct AuditCanonical<'a> {
    id: i64,
    organization_id: &'a str,
    outlet_id: Option<&'a str>,
    at_ms: i64,
    actor_kind: &'a str,
    actor_staff_id: Option<&'a str>,
    action: &'a str,
    target_type: &'a str,
    target_id: Option<&'a str>,
    before_json: Option<&'a str>,
    after_json: Option<&'a str>,
    reason: Option<&'a str>,
    request_id: Option<&'a str>,
}

/// The `prev_hash` of the first row (4.4 "prev_hash_or_64_zeros"); stored as NULL.
const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// SHA-256 hex of `(prev_hash or 64 zeros) || canonical JSON`.
fn chain_hash(prev_hash: Option<&str>, canonical: &AuditCanonical<'_>) -> String {
    let json = serde_json::to_string(canonical).unwrap_or_default();
    let mut h = Sha256::new();
    h.update(prev_hash.unwrap_or(GENESIS).as_bytes());
    h.update(json.as_bytes());
    hex::encode(h.finalize())
}

/// Appends an entry inside the caller's write transaction; returns its id. The newest row's
/// id and hash are read in the same transaction (the single writer serializes the chain).
pub async fn append(conn: &mut SqliteConnection, e: &AuditEntry) -> sqlx::Result<i64> {
    let last: Option<(i64, String)> =
        sqlx::query_as("SELECT id, hash FROM audit_log ORDER BY id DESC LIMIT 1")
            .fetch_optional(&mut *conn)
            .await?;
    let id = last.as_ref().map_or(1, |(id, _)| id + 1);
    let prev_hash = last.map(|(_, hash)| hash);
    let before_json = e.before.as_ref().map(serde_json::Value::to_string);
    let after_json = e.after.as_ref().map(serde_json::Value::to_string);
    let scoped_request_id = if e.request_id.is_none() {
        current_request_id()
    } else {
        None
    };
    let request_id = e.request_id.as_deref().or(scoped_request_id.as_deref());
    let canonical = AuditCanonical {
        id,
        organization_id: e.organization_id.as_str(),
        outlet_id: e.outlet_id.as_ref().map(OutletId::as_str),
        at_ms: e.at_ms,
        actor_kind: e.actor_kind.as_str(),
        actor_staff_id: e.actor_staff_id.as_ref().map(StaffId::as_str),
        action: e.action,
        target_type: e.target_type,
        target_id: e.target_id.as_deref(),
        before_json: before_json.as_deref(),
        after_json: after_json.as_deref(),
        reason: e.reason.as_deref(),
        request_id,
    };
    let hash = chain_hash(prev_hash.as_deref(), &canonical);
    sqlx::query_scalar(
        "INSERT INTO audit_log (id, organization_id, outlet_id, at_ms, actor_kind, actor_staff_id,
                                action, target_type, target_id, before_json, after_json, reason,
                                request_id, prev_hash, hash)
         VALUES (?15, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14) RETURNING id",
    )
    .bind(&e.organization_id)
    .bind(&e.outlet_id)
    .bind(e.at_ms)
    .bind(e.actor_kind)
    .bind(&e.actor_staff_id)
    .bind(e.action)
    .bind(e.target_type)
    .bind(&e.target_id)
    .bind(&before_json)
    .bind(&after_json)
    .bind(&e.reason)
    .bind(request_id)
    .bind(&prev_hash)
    .bind(&hash)
    .bind(id)
    .fetch_one(conn)
    .await
}

/// Recomputes the chain in id order (`pesan-mandiri audit verify`).
pub async fn verify_chain<'e, E: SqliteExecutor<'e>>(exec: E) -> sqlx::Result<AuditVerify> {
    let rows: Vec<AuditLogRow> = sqlx::query_as(
        "SELECT id, organization_id, outlet_id, at_ms, actor_kind, actor_staff_id, action, target_type,
                target_id, before_json, after_json, reason, request_id, prev_hash, hash
         FROM audit_log ORDER BY id",
    )
    .fetch_all(exec)
    .await?;
    let mut expected_prev: Option<String> = None;
    let mut checked = 0_u64;
    for row in &rows {
        checked += 1;
        let canonical = AuditCanonical {
            id: row.id,
            organization_id: row.organization_id.as_str(),
            outlet_id: row.outlet_id.as_ref().map(OutletId::as_str),
            at_ms: row.at_ms,
            actor_kind: row.actor_kind.as_str(),
            actor_staff_id: row.actor_staff_id.as_ref().map(StaffId::as_str),
            action: &row.action,
            target_type: &row.target_type,
            target_id: row.target_id.as_deref(),
            before_json: row.before_json.as_deref(),
            after_json: row.after_json.as_deref(),
            reason: row.reason.as_deref(),
            request_id: row.request_id.as_deref(),
        };
        let recomputed = chain_hash(row.prev_hash.as_deref(), &canonical);
        if row.prev_hash != expected_prev || recomputed != row.hash {
            return Ok(AuditVerify {
                rows: checked,
                first_broken_id: Some(row.id),
            });
        }
        expected_prev = Some(row.hash.clone());
    }
    Ok(AuditVerify {
        rows: checked,
        first_broken_id: None,
    })
}

/// Returns the `request_id` of the newest `audit_log` row matching `action`, if present.
pub async fn latest_request_id<'e, E: SqliteExecutor<'e>>(
    exec: E,
    action: &str,
) -> sqlx::Result<Option<String>> {
    let row: Option<(Option<String>,)> = sqlx::query_as(
        "SELECT request_id FROM audit_log WHERE action = ?1 ORDER BY id DESC LIMIT 1",
    )
    .bind(action)
    .fetch_optional(exec)
    .await?;
    Ok(row.and_then(|(id,)| id))
}
