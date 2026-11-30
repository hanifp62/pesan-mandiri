//! Audit chain verification (06 SEC-78, 4.4): recomputes every row's hash in id order.

use crate::db::Db;
use crate::error::AppError;
use crate::repo;

/// Result of [`verify_audit_chain`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditVerify {
    /// Every row matches its predecessor and its own content.
    Ok {
        /// Rows checked.
        rows: u64,
    },
    /// The first row whose `prev_hash` or `hash` does not match.
    Broken {
        /// Its `audit_log.id`.
        id: i64,
    },
}

/// Verifies the whole chain on the reader (`pesan-mandiri audit verify`, 2.11).
pub async fn verify_audit_chain(db: &Db) -> Result<AuditVerify, AppError> {
    let r = repo::audit::verify_chain(db.read()).await?;
    Ok(match r.first_broken_id {
        Some(id) => AuditVerify::Broken { id },
        None => AuditVerify::Ok { rows: r.rows },
    })
}
