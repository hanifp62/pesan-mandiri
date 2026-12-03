use axum::extract::{Path, State};
use axum::Json;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::StaffAuth;
use crate::error::{AppError, AppResult};
use crate::helpers::{attach_order_items, load_catalog};
use crate::models::{KitchenTicket, KitchenTicketItem, OrderRow, RealtimeEvent};
use crate::AppState;

#[derive(Serialize)]
pub struct AvailabilityRow {
    pub id: Uuid,
    pub category_name: String,
    pub name: String,
    pub is_available: bool,
}

#[derive(Serialize)]
pub struct KitchenBoardResponse {
    pub queued: Vec<KitchenTicket>,
    pub preparing: Vec<KitchenTicket>,
    pub ready: Vec<KitchenTicket>,
    pub recently_completed: Vec<KitchenTicket>,
    pub availability: Vec<AvailabilityRow>,
    pub server_now: chrono::DateTime<Utc>,
}

/// Kitchen board intentionally omits prices & money totals so kitchen staff stay focused on prep.
pub async fn get_board(
    State(state): State<AppState>,
    auth: StaffAuth,
) -> AppResult<Json<KitchenBoardResponse>> {
    let rows = sqlx::query_as::<_, OrderRow>(
        r#"
        select id, outlet_id, table_id, table_label, order_type, customer_nickname,
               bill_code, queue_code, tracking_token, payment_method, payment_status, kitchen_status,
               subtotal_idr, tax_idr, service_idr, total_idr, notes, business_date,
               paid_at, preparing_at, ready_at, completed_at, voided_at, void_reason, expires_at, created_at
        from public.orders
        where outlet_id = $1
          and (
            kitchen_status in ('queued', 'preparing', 'ready')
            or (kitchen_status = 'completed' and completed_at > now() - interval '2 hours')
          )
        order by paid_at asc nulls last
        limit 100
        "#,
    )
    .bind(auth.staff.outlet_id)
    .fetch_all(&state.db)
    .await?;

    let views = attach_order_items(&state.db, rows).await?;
    let mut queued = Vec::new();
    let mut preparing = Vec::new();
    let mut ready = Vec::new();
    let mut recently_completed = Vec::new();

    for v in views {
        let ticket = KitchenTicket {
            id: v.order.id,
            queue_code: v.order.queue_code.unwrap_or_else(|| v.order.bill_code.clone()),
            order_type: v.order.order_type,
            table_label: v.order.table_label,
            customer_nickname: v.order.customer_nickname,
            kitchen_status: v.order.kitchen_status.clone(),
            notes: v.order.notes,
            paid_at: v.order.paid_at,
            preparing_at: v.order.preparing_at,
            ready_at: v.order.ready_at,
            items: v
                .items
                .into_iter()
                .map(|it| KitchenTicketItem {
                    item_name: it.item_name,
                    quantity: it.quantity,
                    selected_options: it.selected_options,
                    item_note: it.item_note,
                })
                .collect(),
        };
        match v.order.kitchen_status.as_str() {
            "queued" => queued.push(ticket),
            "preparing" => preparing.push(ticket),
            "ready" => ready.push(ticket),
            "completed" => recently_completed.push(ticket),
            _ => {}
        }
    }
    recently_completed.reverse();

    let (categories, items) = load_catalog(&state.db, auth.staff.outlet_id, false).await?;
    let cat_names: std::collections::HashMap<Uuid, String> =
        categories.into_iter().map(|c| (c.id, c.name)).collect();
    let availability = items
        .into_iter()
        .map(|it| AvailabilityRow {
            id: it.id,
            category_name: cat_names.get(&it.category_id).cloned().unwrap_or_default(),
            name: it.name,
            is_available: it.is_available,
        })
        .collect();

    Ok(Json(KitchenBoardResponse {
        queued,
        preparing,
        ready,
        recently_completed,
        availability,
        server_now: Utc::now(),
    }))
}

#[derive(Deserialize)]
pub struct TransitionStatusRequest {
    pub status: String,
    #[serde(default)]
    pub recall: bool,
}

pub async fn transition_status(
    State(state): State<AppState>,
    auth: StaffAuth,
    Path(order_id): Path<Uuid>,
    Json(req): Json<TransitionStatusRequest>,
) -> AppResult<Json<serde_json::Value>> {
    if !matches!(req.status.as_str(), "queued" | "preparing" | "ready" | "completed") {
        return Err(AppError::BadRequest("Status dapur tidak valid.".to_string()));
    }

    let updated: Option<(Uuid, Option<String>, Option<String>)> = match req.status.as_str() {
        "queued" => {
            sqlx::query_as(
                "update public.orders set kitchen_status = 'queued', preparing_at = null, ready_at = null where id = $1 and outlet_id = $2 returning id, queue_code, table_label",
            )
            .bind(order_id)
            .bind(auth.staff.outlet_id)
            .fetch_optional(&state.db)
            .await?
        }
        "preparing" => {
            sqlx::query_as(
                "update public.orders set kitchen_status = 'preparing', preparing_at = coalesce(preparing_at, now()), ready_at = null where id = $1 and outlet_id = $2 returning id, queue_code, table_label",
            )
            .bind(order_id)
            .bind(auth.staff.outlet_id)
            .fetch_optional(&state.db)
            .await?
        }
        "ready" => {
            sqlx::query_as(
                "update public.orders set kitchen_status = 'ready', ready_at = now() where id = $1 and outlet_id = $2 returning id, queue_code, table_label",
            )
            .bind(order_id)
            .bind(auth.staff.outlet_id)
            .fetch_optional(&state.db)
            .await?
        }
        "completed" => {
            sqlx::query_as(
                "update public.orders set kitchen_status = 'completed', completed_at = now() where id = $1 and outlet_id = $2 returning id, queue_code, table_label",
            )
            .bind(order_id)
            .bind(auth.staff.outlet_id)
            .fetch_optional(&state.db)
            .await?
        }
        _ => None,
    };

    let (id, queue_code, table_label) =
        updated.ok_or_else(|| AppError::NotFound("Pesanan tidak ditemukan.".to_string()))?;

    let kind = if req.recall {
        "order.recalled"
    } else if req.status == "ready" {
        "order.ready"
    } else {
        "order.updated"
    };

    state.publish(RealtimeEvent {
        outlet_id: auth.staff.outlet_id,
        kind: kind.to_string(),
        order_id: Some(id),
        queue_code,
        table_label,
        recall: req.recall,
        timestamp: Utc::now(),
    });

    Ok(Json(serde_json::json!({ "ok": true, "status": req.status })))
}

#[derive(Deserialize)]
pub struct ToggleAvailabilityRequest {
    pub is_available: bool,
}

pub async fn toggle_availability(
    State(state): State<AppState>,
    auth: StaffAuth,
    Path(item_id): Path<Uuid>,
    Json(req): Json<ToggleAvailabilityRequest>,
) -> AppResult<Json<serde_json::Value>> {
    let res = sqlx::query(
        "update public.menu_items set is_available = $1 where id = $2 and outlet_id = $3",
    )
    .bind(req.is_available)
    .bind(item_id)
    .bind(auth.staff.outlet_id)
    .execute(&state.db)
    .await?;

    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("Menu tidak ditemukan.".to_string()));
    }

    state.publish(RealtimeEvent {
        outlet_id: auth.staff.outlet_id,
        kind: "menu.updated".to_string(),
        order_id: None,
        queue_code: None,
        table_label: None,
        recall: false,
        timestamp: Utc::now(),
    });

    Ok(Json(serde_json::json!({ "ok": true, "is_available": req.is_available })))
}
