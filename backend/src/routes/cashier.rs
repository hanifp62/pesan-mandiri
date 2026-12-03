use std::collections::HashMap;

use axum::extract::{Path, State};
use axum::Json;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::auth::{random_token, StaffAuth};
use crate::error::{AppError, AppResult};
use crate::helpers::{
    attach_order_items, generate_bill_code, get_outlet_by_id, load_catalog, next_queue_code,
    normalize_bill_code, outlet_business_date, write_audit,
};
use crate::models::{MenuItemView, OrderRow, OrderView, RealtimeEvent};
use crate::routes::public::CreateOrderItemInput;
use crate::AppState;

pub async fn pending_bills(
    State(state): State<AppState>,
    auth: StaffAuth,
) -> AppResult<Json<Vec<OrderView>>> {
    auth.require_cashier()?;
    let rows = sqlx::query_as::<_, OrderRow>(
        r#"
        select id, outlet_id, table_id, table_label, order_type, customer_nickname,
               bill_code, queue_code, tracking_token, payment_method, payment_status, kitchen_status,
               subtotal_idr, tax_idr, service_idr, total_idr, notes, business_date,
               paid_at, preparing_at, ready_at, completed_at, voided_at, void_reason, expires_at, created_at
        from public.orders
        where outlet_id = $1
          and payment_status = 'unpaid'
          and payment_method = 'cash'
          and kitchen_status = 'pending_payment'
        order by created_at desc
        limit 50
        "#,
    )
    .bind(auth.staff.outlet_id)
    .fetch_all(&state.db)
    .await?;

    Ok(Json(attach_order_items(&state.db, rows).await?))
}

pub async fn lookup_bill(
    State(state): State<AppState>,
    auth: StaffAuth,
    Path(raw_code): Path<String>,
) -> AppResult<Json<OrderView>> {
    auth.require_cashier()?;
    let code = normalize_bill_code(&raw_code);
    let row = sqlx::query_as::<_, OrderRow>(
        r#"
        select id, outlet_id, table_id, table_label, order_type, customer_nickname,
               bill_code, queue_code, tracking_token, payment_method, payment_status, kitchen_status,
               subtotal_idr, tax_idr, service_idr, total_idr, notes, business_date,
               paid_at, preparing_at, ready_at, completed_at, voided_at, void_reason, expires_at, created_at
        from public.orders
        where outlet_id = $1 and bill_code = $2
        "#,
    )
    .bind(auth.staff.outlet_id)
    .bind(&code)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("Kode tagihan '{code}' tidak ditemukan.")))?;

    let mut views = attach_order_items(&state.db, vec![row]).await?;
    Ok(Json(views.remove(0)))
}

#[derive(Deserialize)]
pub struct ConfirmCashRequest {
    pub cash_received_idr: i64,
}

#[derive(Serialize)]
pub struct ConfirmCashResponse {
    pub order: OrderView,
    pub cash_received_idr: i64,
    pub change_idr: i64,
}

pub async fn confirm_cash(
    State(state): State<AppState>,
    auth: StaffAuth,
    Path(order_id): Path<Uuid>,
    Json(req): Json<ConfirmCashRequest>,
) -> AppResult<Json<ConfirmCashResponse>> {
    auth.require_cashier()?;
    let mut tx = state.db.begin().await?;

    let order = sqlx::query_as::<_, OrderRow>(
        r#"
        select id, outlet_id, table_id, table_label, order_type, customer_nickname,
               bill_code, queue_code, tracking_token, payment_method, payment_status, kitchen_status,
               subtotal_idr, tax_idr, service_idr, total_idr, notes, business_date,
               paid_at, preparing_at, ready_at, completed_at, voided_at, void_reason, expires_at, created_at
        from public.orders
        where id = $1 and outlet_id = $2
        for update
        "#,
    )
    .bind(order_id)
    .bind(auth.staff.outlet_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Tagihan tidak ditemukan.".to_string()))?;

    if order.payment_status != "unpaid" {
        return Err(AppError::Conflict("Tagihan ini sudah dibayar atau tidak aktif.".to_string()));
    }
    if req.cash_received_idr < order.total_idr {
        return Err(AppError::BadRequest(
            "Uang diterima lebih kecil dari total tagihan.".to_string(),
        ));
    }

    let change_idr = req.cash_received_idr - order.total_idr;
    let queue_code = next_queue_code(&mut tx, order.outlet_id, order.business_date).await?;

    let updated = sqlx::query_as::<_, OrderRow>(
        r#"
        update public.orders
        set payment_status = 'paid',
            kitchen_status = 'queued',
            queue_code = $2,
            paid_at = now()
        where id = $1
        returning id, outlet_id, table_id, table_label, order_type, customer_nickname,
                  bill_code, queue_code, tracking_token, payment_method, payment_status, kitchen_status,
                  subtotal_idr, tax_idr, service_idr, total_idr, notes, business_date,
                  paid_at, preparing_at, ready_at, completed_at, voided_at, void_reason, expires_at, created_at
        "#,
    )
    .bind(order.id)
    .bind(&queue_code)
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query(
        r#"
        insert into public.payments (
          order_id, outlet_id, method, amount_idr, cash_received_idr, change_idr, confirmed_by_staff_id
        )
        values ($1, $2, 'cash', $3, $4, $5, $6)
        "#,
    )
    .bind(updated.id)
    .bind(updated.outlet_id)
    .bind(updated.total_idr)
    .bind(req.cash_received_idr)
    .bind(change_idr)
    .bind(auth.staff.id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    let _ = write_audit(
        &state.db,
        auth.staff.outlet_id,
        Some(auth.staff.id),
        "payment.cash_confirmed",
        "order",
        &updated.id.to_string(),
        json!({
            "bill_code": updated.bill_code,
            "queue_code": updated.queue_code,
            "total_idr": updated.total_idr,
            "cash_received_idr": req.cash_received_idr,
            "change_idr": change_idr
        }),
    )
    .await;

    state.publish(RealtimeEvent {
        outlet_id: updated.outlet_id,
        kind: "order.paid".to_string(),
        order_id: Some(updated.id),
        queue_code: updated.queue_code.clone(),
        table_label: updated.table_label.clone(),
        recall: false,
        timestamp: Utc::now(),
    });

    let mut views = attach_order_items(&state.db, vec![updated]).await?;
    Ok(Json(ConfirmCashResponse {
        order: views.remove(0),
        cash_received_idr: req.cash_received_idr,
        change_idr,
    }))
}

#[derive(Deserialize)]
pub struct CreateCounterOrderRequest {
    #[serde(default)]
    pub customer_nickname: String,
    pub payment_method: String,
    pub cash_received_idr: Option<i64>,
    #[serde(default)]
    pub notes: String,
    pub items: Vec<CreateOrderItemInput>,
}

pub async fn create_counter_order(
    State(state): State<AppState>,
    auth: StaffAuth,
    Json(req): Json<CreateCounterOrderRequest>,
) -> AppResult<Json<ConfirmCashResponse>> {
    auth.require_cashier()?;
    if req.items.is_empty() {
        return Err(AppError::BadRequest("Pilih minimal satu menu terlebih dahulu.".to_string()));
    }
    if !matches!(req.payment_method.as_str(), "cash" | "qris") {
        return Err(AppError::BadRequest("Metode pembayaran tidak didukung.".to_string()));
    }

    let outlet = get_outlet_by_id(&state.db, auth.staff.outlet_id).await?;
    let (_, catalog) = load_catalog(&state.db, outlet.id, false).await?;
    let by_id: HashMap<Uuid, MenuItemView> = catalog.into_iter().map(|m| (m.id, m)).collect();

    let mut subtotal_idr: i64 = 0;
    let mut lines = Vec::new();
    for line in &req.items {
        if line.quantity < 1 || line.quantity > 99 {
            return Err(AppError::BadRequest("Jumlah item tidak valid.".to_string()));
        }
        let item = by_id
            .get(&line.menu_item_id)
            .ok_or_else(|| AppError::BadRequest("Menu tidak ditemukan.".to_string()))?;
        if !item.is_available {
            return Err(AppError::Conflict(format!("Menu '{}' sedang habis.", item.name)));
        }

        let mut choice_map = HashMap::new();
        for g in &item.option_groups {
            for ch in &g.choices {
                choice_map.insert(ch.id, (&g.name, ch));
            }
        }
        let mut delta = 0_i64;
        let mut selected = Vec::new();
        for cid in &line.choice_ids {
            if let Some((group_name, ch)) = choice_map.get(cid) {
                delta += ch.price_delta_idr;
                selected.push(json!({
                    "group": group_name,
                    "name": ch.name,
                    "price_delta_idr": ch.price_delta_idr
                }));
            }
        }
        let unit = item.price_idr + delta;
        let line_total = unit * i64::from(line.quantity);
        subtotal_idr += line_total;
        lines.push((
            item.id,
            item.name.clone(),
            unit,
            line.quantity,
            line_total,
            serde_json::Value::Array(selected),
            line.item_note.trim().to_string(),
        ));
    }

    let service_idr = (subtotal_idr * i64::from(outlet.service_bps) + 5_000) / 10_000;
    let tax_idr = ((subtotal_idr + service_idr) * i64::from(outlet.tax_bps) + 5_000) / 10_000;
    let total_idr = subtotal_idr + service_idr + tax_idr;

    let cash_received = if req.payment_method == "cash" {
        let received = req.cash_received_idr.unwrap_or(total_idr);
        if received < total_idr {
            return Err(AppError::BadRequest("Uang diterima kurang dari total pesanan.".to_string()));
        }
        received
    } else {
        total_idr
    };
    let change_idr = cash_received - total_idr;

    let mut tx = state.db.begin().await?;
    let bdate = outlet_business_date(outlet.utc_offset_minutes);
    let queue_code = next_queue_code(&mut tx, outlet.id, bdate).await?;
    let bill_code = generate_bill_code();
    let tracking_token = random_token(16);

    let order = sqlx::query_as::<_, OrderRow>(
        r#"
        insert into public.orders (
          outlet_id, order_type, customer_nickname, bill_code, queue_code, tracking_token,
          payment_method, payment_status, kitchen_status,
          subtotal_idr, tax_idr, service_idr, total_idr, notes, business_date, paid_at
        )
        values ($1, 'takeaway', $2, $3, $4, $5, $6, 'paid', 'queued', $7, $8, $9, $10, $11, $12, now())
        returning id, outlet_id, table_id, table_label, order_type, customer_nickname,
                  bill_code, queue_code, tracking_token, payment_method, payment_status, kitchen_status,
                  subtotal_idr, tax_idr, service_idr, total_idr, notes, business_date,
                  paid_at, preparing_at, ready_at, completed_at, voided_at, void_reason, expires_at, created_at
        "#,
    )
    .bind(outlet.id)
    .bind(req.customer_nickname.trim().chars().take(40).collect::<String>())
    .bind(&bill_code)
    .bind(&queue_code)
    .bind(&tracking_token)
    .bind(&req.payment_method)
    .bind(subtotal_idr)
    .bind(tax_idr)
    .bind(service_idr)
    .bind(total_idr)
    .bind(req.notes.trim().chars().take(200).collect::<String>())
    .bind(bdate)
    .fetch_one(&mut *tx)
    .await?;

    for (mid, name, unit, qty, total, opts, note) in lines {
        sqlx::query(
            r#"
            insert into public.order_items (
              order_id, menu_item_id, item_name, unit_price_idr, quantity, line_total_idr, selected_options, item_note
            ) values ($1, $2, $3, $4, $5, $6, $7, $8)
            "#,
        )
        .bind(order.id)
        .bind(mid)
        .bind(name)
        .bind(unit)
        .bind(qty)
        .bind(total)
        .bind(opts)
        .bind(note)
        .execute(&mut *tx)
        .await?;
    }

    sqlx::query(
        r#"
        insert into public.payments (
          order_id, outlet_id, method, amount_idr, cash_received_idr, change_idr, confirmed_by_staff_id
        ) values ($1, $2, $3, $4, $5, $6, $7)
        "#,
    )
    .bind(order.id)
    .bind(outlet.id)
    .bind(&req.payment_method)
    .bind(total_idr)
    .bind(if req.payment_method == "cash" { Some(cash_received) } else { None })
    .bind(if req.payment_method == "cash" { Some(change_idr) } else { None })
    .bind(auth.staff.id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    state.publish(RealtimeEvent {
        outlet_id: outlet.id,
        kind: "order.paid".to_string(),
        order_id: Some(order.id),
        queue_code: order.queue_code.clone(),
        table_label: None,
        recall: false,
        timestamp: Utc::now(),
    });

    let mut views = attach_order_items(&state.db, vec![order]).await?;
    Ok(Json(ConfirmCashResponse {
        order: views.remove(0),
        cash_received_idr: cash_received,
        change_idr,
    }))
}
