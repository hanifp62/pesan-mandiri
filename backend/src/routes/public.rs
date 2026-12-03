use std::collections::HashMap;
use std::convert::Infallible;
use std::time::Duration;

use async_stream::stream;
use axum::extract::{Path, State};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::Json;
use chrono::Utc;
use futures_core::Stream;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::auth::random_token;
use crate::error::{AppError, AppResult};
use crate::helpers::{
    attach_order_items, generate_bill_code, load_catalog, next_queue_code, outlet_business_date,
};
use crate::models::{
    Category, DiningTable, MenuItemView, OrderRow, OrderView, Outlet, RealtimeEvent,
    TvBoardResponse, TvOrderCard,
};
use crate::AppState;

#[derive(Serialize)]
pub struct StorefrontResponse {
    pub outlet: Outlet,
    pub table: Option<DiningTable>,
    pub categories: Vec<Category>,
    pub menu_items: Vec<MenuItemView>,
}

pub async fn get_table_menu(
    State(state): State<AppState>,
    Path(qr_token): Path<String>,
) -> AppResult<Json<StorefrontResponse>> {
    let table = sqlx::query_as::<_, DiningTable>(
        r#"
        select id, outlet_id, table_number, label, qr_token, is_active, qr_issued_at
        from public.dining_tables
        where qr_token = $1 and is_active = true
        "#,
    )
    .bind(qr_token.trim())
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Kode QR meja tidak valid atau sudah diganti.".to_string()))?;

    let outlet = sqlx::query_as::<_, Outlet>(
        r#"
        select id, slug, display_name, address, phone, logo_url, brand_color,
               tax_bps, service_bps, accepting_orders, is_demo, utc_offset_minutes
        from public.outlets
        where id = $1 and is_active = true
        "#,
    )
    .bind(table.outlet_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Outlet tidak aktif.".to_string()))?;

    let (categories, menu_items) = load_catalog(&state.db, outlet.id, false).await?;

    Ok(Json(StorefrontResponse {
        outlet,
        table: Some(table),
        categories,
        menu_items,
    }))
}

pub async fn get_counter_menu(
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> AppResult<Json<StorefrontResponse>> {
    let outlet = sqlx::query_as::<_, Outlet>(
        r#"
        select id, slug, display_name, address, phone, logo_url, brand_color,
               tax_bps, service_bps, accepting_orders, is_demo, utc_offset_minutes
        from public.outlets
        where slug = $1 and is_active = true
        "#,
    )
    .bind(slug.trim())
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Outlet tidak ditemukan.".to_string()))?;

    let (categories, menu_items) = load_catalog(&state.db, outlet.id, false).await?;

    Ok(Json(StorefrontResponse {
        outlet,
        table: None,
        categories,
        menu_items,
    }))
}

#[derive(Deserialize)]
pub struct CreateOrderItemInput {
    pub menu_item_id: Uuid,
    pub quantity: i32,
    #[serde(default)]
    pub choice_ids: Vec<Uuid>,
    #[serde(default)]
    pub item_note: String,
}

#[derive(Deserialize)]
pub struct CreatePublicOrderRequest {
    pub outlet_slug: Option<String>,
    pub qr_token: Option<String>,
    #[serde(default)]
    pub customer_nickname: String,
    pub payment_method: String,
    #[serde(default)]
    pub notes: String,
    pub items: Vec<CreateOrderItemInput>,
}

pub async fn create_public_order(
    State(state): State<AppState>,
    Json(req): Json<CreatePublicOrderRequest>,
) -> AppResult<Json<OrderView>> {
    if req.items.is_empty() {
        return Err(AppError::BadRequest("Keranjang pesanan masih kosong.".to_string()));
    }
    if !matches!(req.payment_method.as_str(), "cash" | "qris") {
        return Err(AppError::BadRequest("Metode pembayaran harus Tunai atau QRIS.".to_string()));
    }

    let (outlet, table, order_type) = if let Some(qr) = req.qr_token.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let table = sqlx::query_as::<_, DiningTable>(
            "select id, outlet_id, table_number, label, qr_token, is_active, qr_issued_at from public.dining_tables where qr_token = $1 and is_active = true",
        )
        .bind(qr)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Meja tidak valid.".to_string()))?;

        let outlet = sqlx::query_as::<_, Outlet>(
            "select id, slug, display_name, address, phone, logo_url, brand_color, tax_bps, service_bps, accepting_orders, is_demo, utc_offset_minutes from public.outlets where id = $1 and is_active = true",
        )
        .bind(table.outlet_id)
        .fetch_one(&state.db)
        .await?;
        (outlet, Some(table), "dine_in")
    } else {
        let slug = req.outlet_slug.unwrap_or_else(|| state.default_outlet_slug.clone());
        let outlet = sqlx::query_as::<_, Outlet>(
            "select id, slug, display_name, address, phone, logo_url, brand_color, tax_bps, service_bps, accepting_orders, is_demo, utc_offset_minutes from public.outlets where slug = $1 and is_active = true",
        )
        .bind(slug)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Outlet tidak ditemukan.".to_string()))?;
        (outlet, None, "takeaway")
    };

    if !outlet.accepting_orders {
        return Err(AppError::Conflict(
            "Outlet sedang menjeda pesanan mandiri sementara waktu.".to_string(),
        ));
    }

    let (_, catalog) = load_catalog(&state.db, outlet.id, false).await?;
    let by_id: HashMap<Uuid, MenuItemView> = catalog.into_iter().map(|m| (m.id, m)).collect();

    struct PreparedLine {
        menu_item_id: Uuid,
        item_name: String,
        unit_price_idr: i64,
        quantity: i32,
        line_total_idr: i64,
        selected_options: serde_json::Value,
        item_note: String,
    }

    let mut prepared = Vec::with_capacity(req.items.len());
    let mut subtotal_idr: i64 = 0;

    for line in &req.items {
        if line.quantity < 1 || line.quantity > 99 {
            return Err(AppError::BadRequest("Jumlah porsi tidak valid (1 sampai 99).".to_string()));
        }
        let item = by_id
            .get(&line.menu_item_id)
            .ok_or_else(|| AppError::BadRequest("Salah satu menu tidak ditemukan.".to_string()))?;
        if !item.is_available {
            return Err(AppError::Conflict(format!("Menu '{}' sedang habis.", item.name)));
        }

        let mut choice_map = HashMap::new();
        for g in &item.option_groups {
            for ch in &g.choices {
                choice_map.insert(ch.id, (&g.name, ch));
            }
        }

        let mut delta: i64 = 0;
        let mut selected = Vec::new();
        for cid in &line.choice_ids {
            if let Some((group_name, ch)) = choice_map.get(cid) {
                if !ch.is_available {
                    return Err(AppError::Conflict(format!("Pilihan '{}' sedang habis.", ch.name)));
                }
                delta += ch.price_delta_idr;
                selected.push(json!({
                    "group": group_name,
                    "name": ch.name,
                    "price_delta_idr": ch.price_delta_idr
                }));
            }
        }

        let unit_price = item.price_idr + delta;
        let line_total = unit_price * i64::from(line.quantity);
        subtotal_idr += line_total;

        prepared.push(PreparedLine {
            menu_item_id: item.id,
            item_name: item.name.clone(),
            unit_price_idr: unit_price,
            quantity: line.quantity,
            line_total_idr: line_total,
            selected_options: serde_json::Value::Array(selected),
            item_note: line.item_note.trim().chars().take(120).collect(),
        });
    }

    let service_idr = (subtotal_idr * i64::from(outlet.service_bps) + 5_000) / 10_000;
    let tax_idr = ((subtotal_idr + service_idr) * i64::from(outlet.tax_bps) + 5_000) / 10_000;
    let total_idr = subtotal_idr + service_idr + tax_idr;

    let bill_code = generate_bill_code();
    let tracking_token = random_token(16);
    let bdate = outlet_business_date(outlet.utc_offset_minutes);
    let expires_at = Utc::now() + chrono::Duration::minutes(30);

    let mut tx = state.db.begin().await?;
    let order = sqlx::query_as::<_, OrderRow>(
        r#"
        insert into public.orders (
          outlet_id, table_id, table_label, order_type, customer_nickname,
          bill_code, tracking_token, payment_method, payment_status, kitchen_status,
          subtotal_idr, tax_idr, service_idr, total_idr, notes, business_date, expires_at
        )
        values ($1, $2, $3, $4, $5, $6, $7, $8, 'unpaid', 'pending_payment', $9, $10, $11, $12, $13, $14, $15)
        returning id, outlet_id, table_id, table_label, order_type, customer_nickname,
                  bill_code, queue_code, tracking_token, payment_method, payment_status, kitchen_status,
                  subtotal_idr, tax_idr, service_idr, total_idr, notes, business_date,
                  paid_at, preparing_at, ready_at, completed_at, voided_at, void_reason, expires_at, created_at
        "#,
    )
    .bind(outlet.id)
    .bind(table.as_ref().map(|t| t.id))
    .bind(table.as_ref().map(|t| t.label.clone()))
    .bind(order_type)
    .bind(req.customer_nickname.trim().chars().take(40).collect::<String>())
    .bind(&bill_code)
    .bind(&tracking_token)
    .bind(&req.payment_method)
    .bind(subtotal_idr)
    .bind(tax_idr)
    .bind(service_idr)
    .bind(total_idr)
    .bind(req.notes.trim().chars().take(200).collect::<String>())
    .bind(bdate)
    .bind(expires_at)
    .fetch_one(&mut *tx)
    .await?;

    for line in prepared {
        sqlx::query(
            r#"
            insert into public.order_items (
              order_id, menu_item_id, item_name, unit_price_idr, quantity,
              line_total_idr, selected_options, item_note
            )
            values ($1, $2, $3, $4, $5, $6, $7, $8)
            "#,
        )
        .bind(order.id)
        .bind(line.menu_item_id)
        .bind(line.item_name)
        .bind(line.unit_price_idr)
        .bind(line.quantity)
        .bind(line.line_total_idr)
        .bind(line.selected_options)
        .bind(line.item_note)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;

    state.publish(RealtimeEvent {
        outlet_id: outlet.id,
        kind: "order.created".to_string(),
        order_id: Some(order.id),
        queue_code: None,
        table_label: order.table_label.clone(),
        recall: false,
        timestamp: Utc::now(),
    });

    let mut views = attach_order_items(&state.db, vec![order]).await?;
    Ok(Json(views.remove(0)))
}

pub async fn get_public_order(
    State(state): State<AppState>,
    Path(tracking_token): Path<String>,
) -> AppResult<Json<OrderView>> {
    let order = sqlx::query_as::<_, OrderRow>(
        r#"
        select id, outlet_id, table_id, table_label, order_type, customer_nickname,
               bill_code, queue_code, tracking_token, payment_method, payment_status, kitchen_status,
               subtotal_idr, tax_idr, service_idr, total_idr, notes, business_date,
               paid_at, preparing_at, ready_at, completed_at, voided_at, void_reason, expires_at, created_at
        from public.orders
        where tracking_token = $1
        "#,
    )
    .bind(tracking_token.trim())
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Pesanan tidak ditemukan.".to_string()))?;

    let mut views = attach_order_items(&state.db, vec![order]).await?;
    Ok(Json(views.remove(0)))
}

/// Demo-mode QRIS simulator so users can test full QRIS -> Kitchen -> TV flow without real money.
pub async fn simulate_qris_paid(
    State(state): State<AppState>,
    Path(tracking_token): Path<String>,
) -> AppResult<Json<OrderView>> {
    let mut tx = state.db.begin().await?;
    let order = sqlx::query_as::<_, OrderRow>(
        r#"
        select o.id, o.outlet_id, o.table_id, o.table_label, o.order_type, o.customer_nickname,
               o.bill_code, o.queue_code, o.tracking_token, o.payment_method, o.payment_status, o.kitchen_status,
               o.subtotal_idr, o.tax_idr, o.service_idr, o.total_idr, o.notes, o.business_date,
               o.paid_at, o.preparing_at, o.ready_at, o.completed_at, o.voided_at, o.void_reason, o.expires_at, o.created_at
        from public.orders o
        join public.outlets outl on outl.id = o.outlet_id
        where o.tracking_token = $1 and outl.is_demo = true
        for update of o
        "#,
    )
    .bind(tracking_token.trim())
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Simulasi QRIS hanya tersedia pada outlet demo.".to_string()))?;

    if order.payment_status == "paid" {
        tx.commit().await?;
        let mut views = attach_order_items(&state.db, vec![order]).await?;
        return Ok(Json(views.remove(0)));
    }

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
        insert into public.payments (order_id, outlet_id, method, amount_idr, provider_reference)
        values ($1, $2, 'qris', $3, 'SIMULATOR-QRIS')
        "#,
    )
    .bind(updated.id)
    .bind(updated.outlet_id)
    .bind(updated.total_idr)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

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
    Ok(Json(views.remove(0)))
}

pub async fn get_tv_board(
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> AppResult<Json<TvBoardResponse>> {
    let outlet = sqlx::query_as::<_, Outlet>(
        r#"
        select id, slug, display_name, address, phone, logo_url, brand_color,
               tax_bps, service_bps, accepting_orders, is_demo, utc_offset_minutes
        from public.outlets
        where slug = $1 and is_active = true
        "#,
    )
    .bind(slug.trim())
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Outlet tidak ditemukan.".to_string()))?;

    let rows: Vec<(Uuid, Option<String>, String, Option<String>, String, Option<chrono::DateTime<Utc>>)> =
        sqlx::query_as(
            r#"
            select id, queue_code, order_type, table_label, kitchen_status, ready_at
            from public.orders
            where outlet_id = $1
              and kitchen_status in ('queued', 'preparing', 'ready')
              and queue_code is not null
            order by coalesce(ready_at, paid_at) desc
            limit 40
            "#,
        )
        .bind(outlet.id)
        .fetch_all(&state.db)
        .await?;

    let mut preparing = Vec::new();
    let mut ready = Vec::new();
    for (id, queue_code, order_type, table_label, status, ready_at) in rows {
        let card = TvOrderCard {
            id,
            queue_code: queue_code.unwrap_or_default(),
            order_type,
            table_label,
            ready_at,
        };
        if status == "ready" {
            ready.push(card);
        } else {
            preparing.push(card);
        }
    }

    Ok(Json(TvBoardResponse {
        outlet,
        preparing,
        ready,
        server_now: Utc::now(),
    }))
}

pub async fn sse_events(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let mut rx = state.events.subscribe();
    let s = stream! {
        yield Ok(Event::default().event("hello").data(json!({ "ok": true }).to_string()));
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    if let Ok(data) = serde_json::to_string(&ev) {
                        yield Ok(Event::default().event(ev.kind.clone()).data(data));
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    yield Ok(Event::default().event("resync").data("{}"));
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    };
    Sse::new(s).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}
