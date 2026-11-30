//! Tables and QR cards (05 7.4; 06 SEC-04). Role ManagerOps.

use super::admin_menu::require_role;
use super::flow::audit_entry;
use crate::api::{TableInput, TablePatch, TableRangeInput, TableView};
use crate::auth::{StaffSession, permission};
use crate::domain::{ActorKind, Role, TableId};
use crate::error::{AppError, ErrorCode};
use crate::realtime::DomainEvent;
use crate::repo::{self, DiningTableRow, NewTable};
use crate::state::AppState;

const MANAGERS: &[Role] = &[Role::Owner, Role::Manager];

fn table_view(s: &AppState, t: &DiningTableRow) -> TableView {
    TableView {
        id: t.id.clone(),
        number: t.number,
        label: t.label.clone(),
        qr_url: super::views::absolute_url(s, &format!("/q/{}", t.qr_token)),
        qr_svg_url: format!("/staff/meja/{}/qr.svg", t.id),
        is_active: t.is_active,
        rotated_at: t.qr_token_rotated_at,
    }
}

fn check_number(n: i64) -> Result<(), AppError> {
    if (1..=999).contains(&n) {
        Ok(())
    } else {
        Err(AppError::field(
            "number",
            "out_of_range",
            "Nomor meja 1 sampai 999.",
        ))
    }
}

fn table_label(raw: Option<&str>, number: i64) -> Result<String, AppError> {
    Ok(crate::text::TABLE_LABEL
        .optional("label", raw)?
        .unwrap_or_else(|| format!("Meja {number}")))
}

/// Most tables one bulk request creates (4.2 `create_table_range`).
pub const MAX_TABLE_RANGE: i64 = 50;

fn number_taken(e: sqlx::Error) -> AppError {
    if crate::db::is_unique_violation(&e) {
        AppError::coded(ErrorCode::TableNumberTaken)
    } else {
        e.into()
    }
}

/// `GET /api/admin/tables` (also `/staff/meja` and the printable cards).
pub async fn list_tables(s: &AppState, who: &StaffSession) -> Result<Vec<TableView>, AppError> {
    require_role(who, MANAGERS, permission::TABLES_MANAGE)?;
    let rows = repo::tables::list(s.db.read(), &who.outlet_id).await?;
    Ok(rows.iter().map(|t| table_view(s, t)).collect())
}

/// One table (`/staff/meja/{id}/qr.svg` encodes its `qr_url`).
pub async fn get_table(
    s: &AppState,
    who: &StaffSession,
    id: &TableId,
) -> Result<TableView, AppError> {
    require_role(who, MANAGERS, permission::TABLES_MANAGE)?;
    let row = repo::tables::get(s.db.read(), &who.outlet_id, id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    Ok(table_view(s, &row))
}

/// `POST /api/admin/tables` (409 TABLE_NUMBER_TAKEN; audit `table.created`).
pub async fn create_table(
    s: &AppState,
    who: &StaffSession,
    req: TableInput,
) -> Result<TableView, AppError> {
    require_role(who, MANAGERS, permission::TABLES_MANAGE)?;
    check_number(req.number)?;
    let label = table_label(req.label.as_deref(), req.number)?;
    let token = crate::codes::table_token().map_err(|e| AppError::Internal(e.to_string()))?;
    let now = s.now_ms();
    let id = TableId::generate();
    let mut tx = s.db.begin_write().await?;
    repo::tables::insert(
        &mut *tx,
        &NewTable {
            id: id.clone(),
            organization_id: who.organization_id.clone(),
            outlet_id: who.outlet_id.clone(),
            number: req.number,
            label: label.clone(),
            qr_token: token,
            now,
        },
    )
    .await
    .map_err(number_taken)?;
    let mut e = audit_entry(
        &who.organization_id,
        Some(&who.outlet_id),
        now,
        (ActorKind::Staff, Some(&who.staff_id)),
        "table.created",
        ("table", Some(id.to_string())),
    );
    e.after = Some(serde_json::json!({ "number": req.number, "label": label }));
    repo::audit::append(&mut tx, &e).await?;
    let row = repo::tables::get(&mut *tx, &who.outlet_id, &id)
        .await?
        .ok_or_else(|| AppError::Internal("created table missing".into()))?;
    tx.commit().await?;
    s.hub.publish(
        &who.outlet_id,
        now,
        DomainEvent::TableChanged { table_id: id },
    );
    Ok(table_view(s, &row))
}

/// `POST /api/admin/tables/bulk`: tables `from..=to` (at most 50) labelled "Meja {n}", in one
/// transaction; 409 TABLE_NUMBER_TAKEN with `details.numbers` when any number exists. Audits
/// `table.created` for each table (target the table, after `{number, label}`).
pub async fn create_table_range(
    s: &AppState,
    who: &StaffSession,
    req: TableRangeInput,
) -> Result<Vec<TableView>, AppError> {
    require_role(who, MANAGERS, permission::TABLES_MANAGE)?;
    check_number(req.from)?;
    check_number(req.to)?;
    if req.to < req.from || req.to - req.from + 1 > MAX_TABLE_RANGE {
        return Err(AppError::field(
            "to",
            "out_of_range",
            "Buat paling banyak 50 meja sekaligus, nomor akhir tidak boleh lebih kecil.",
        ));
    }
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let existing = repo::tables::list(&mut *tx, &who.outlet_id).await?;
    let taken: Vec<i64> = (req.from..=req.to)
        .filter(|n| existing.iter().any(|t| t.number == *n))
        .collect();
    if !taken.is_empty() {
        return Err(AppError::coded(ErrorCode::TableNumberTaken)
            .with_details(serde_json::json!({ "numbers": taken }))
            .for_staff());
    }
    let mut ids = Vec::new();
    for number in req.from..=req.to {
        let token = crate::codes::table_token().map_err(|e| AppError::internal(e.to_string()))?;
        let id = TableId::generate();
        let label = format!("Meja {number}");
        repo::tables::insert(
            &mut *tx,
            &NewTable {
                id: id.clone(),
                organization_id: who.organization_id.clone(),
                outlet_id: who.outlet_id.clone(),
                number,
                label: label.clone(),
                qr_token: token,
                now,
            },
        )
        .await
        .map_err(number_taken)?;
        // 5.5 "table.created each": one row per table, as `create_table` writes (4.4: never
        // the token)
        let mut e = audit_entry(
            &who.organization_id,
            Some(&who.outlet_id),
            now,
            (ActorKind::Staff, Some(&who.staff_id)),
            "table.created",
            ("table", Some(id.to_string())),
        );
        e.after = Some(serde_json::json!({ "number": number, "label": label }));
        repo::audit::append(&mut tx, &e).await?;
        ids.push(id);
    }
    let mut views = Vec::with_capacity(ids.len());
    for id in &ids {
        let row = repo::tables::get(&mut *tx, &who.outlet_id, id)
            .await?
            .ok_or_else(|| AppError::internal("created table missing"))?;
        views.push(table_view(s, &row));
    }
    tx.commit().await?;
    for id in ids {
        s.hub.publish(
            &who.outlet_id,
            now,
            DomainEvent::TableChanged { table_id: id },
        );
    }
    Ok(views)
}

/// `GET /staff/meja/{id}/qr.svg` payload: `"{POS_PUBLIC_BASE_URL}/q/{token}"`.
pub async fn table_qr_url(
    s: &AppState,
    who: &StaffSession,
    id: &TableId,
) -> Result<String, AppError> {
    Ok(get_table(s, who, id).await?.qr_url)
}

/// `PATCH /api/admin/tables/{id}`.
pub async fn update_table(
    s: &AppState,
    who: &StaffSession,
    id: &TableId,
    req: TablePatch,
) -> Result<TableView, AppError> {
    require_role(who, MANAGERS, permission::TABLES_MANAGE)?;
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let before = repo::tables::get(&mut *tx, &who.outlet_id, id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    // The number is fixed after creation (5.2 `TablePatch`): printed cards keep their token.
    let number = before.number;
    let label = match &req.label {
        None => before.label.clone(),
        Some(l) => table_label(Some(l), number)?,
    };
    repo::tables::update(&mut *tx, &who.outlet_id, id, number, &label, now)
        .await
        .map_err(number_taken)?;
    if let Some(active) = req.is_active
        && active != before.is_active
    {
        repo::tables::set_active(&mut *tx, &who.outlet_id, id, active, now)
            .await
            .map_err(number_taken)?;
    }
    let after = repo::tables::get(&mut *tx, &who.outlet_id, id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    let mut e = audit_entry(
        &who.organization_id,
        Some(&who.outlet_id),
        now,
        (ActorKind::Staff, Some(&who.staff_id)),
        "table.updated",
        ("table", Some(id.to_string())),
    );
    e.before = Some(serde_json::json!({
        "number": before.number, "label": before.label, "active": before.is_active,
    }));
    e.after = Some(serde_json::json!({
        "number": after.number, "label": after.label, "active": after.is_active,
    }));
    repo::audit::append(&mut tx, &e).await?;
    tx.commit().await?;
    s.hub.publish(
        &who.outlet_id,
        now,
        DomainEvent::TableChanged {
            table_id: id.clone(),
        },
    );
    Ok(table_view(s, &after))
}

/// `POST /api/admin/tables/{id}/regenerate-token`: old printed cards answer 410 at once
/// (audit `table.token_regenerated`, the 06 SEC-04 name).
pub async fn regenerate_table_token(
    s: &AppState,
    who: &StaffSession,
    id: &TableId,
) -> Result<TableView, AppError> {
    require_role(who, MANAGERS, permission::TABLES_MANAGE)?;
    let token = crate::codes::table_token().map_err(|e| AppError::Internal(e.to_string()))?;
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let before = repo::tables::get(&mut *tx, &who.outlet_id, id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    repo::tables::rotate_token(&mut tx, &who.outlet_id, id, &token, now).await?;
    let mut e = audit_entry(
        &who.organization_id,
        Some(&who.outlet_id),
        now,
        (ActorKind::Staff, Some(&who.staff_id)),
        "table.token_regenerated",
        ("table", Some(id.to_string())),
    );
    e.after = Some(serde_json::json!({ "number": before.number }));
    repo::audit::append(&mut tx, &e).await?;
    let after = repo::tables::get(&mut *tx, &who.outlet_id, id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::NotFound))?;
    tx.commit().await?;
    s.hub.publish(
        &who.outlet_id,
        now,
        DomainEvent::TableChanged {
            table_id: id.clone(),
        },
    );
    Ok(table_view(s, &after))
}
