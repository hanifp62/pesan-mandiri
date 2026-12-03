use axum::extract::{Path, Query, State};
use axum::Json;
use chrono::{NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::auth::{hash_pin, random_token, StaffAuth};
use crate::error::{AppError, AppResult};
use crate::helpers::{
    attach_order_items, get_outlet_by_id, load_catalog, outlet_business_date, write_audit,
};
use crate::models::{
    CashierCashSummary, Category, DailyReportResponse, DiningTable, MenuItemView, OrderRow,
    Outlet, RealtimeEvent, StaffProfile, TopMenuRow,
};
use crate::AppState;

// ---- Catalog (Categories & Menu Items) ----

#[derive(Serialize)]
pub struct AdminCatalogResponse {
    pub categories: Vec<Category>,
    pub menu_items: Vec<MenuItemView>,
}

pub async fn get_catalog(
    State(state): State<AppState>,
    auth: StaffAuth,
) -> AppResult<Json<AdminCatalogResponse>> {
    auth.require_admin()?;
    let (categories, menu_items) = load_catalog(&state.db, auth.staff.outlet_id, false).await?;
    Ok(Json(AdminCatalogResponse {
        categories,
        menu_items,
    }))
}

#[derive(Deserialize)]
pub struct CreateCategoryRequest {
    pub name: String,
}

pub async fn create_category(
    State(state): State<AppState>,
    auth: StaffAuth,
    Json(req): Json<CreateCategoryRequest>,
) -> AppResult<Json<Category>> {
    auth.require_admin()?;
    let name = req.name.trim();
    if name.is_empty() || name.len() > 50 {
        return Err(AppError::BadRequest("Nama kategori wajib diisi (maks 50 karakter).".to_string()));
    }
    let next_sort: i32 = sqlx::query_scalar(
        "select coalesce(max(sort_order), 0) + 1 from public.categories where outlet_id = $1",
    )
    .bind(auth.staff.outlet_id)
    .fetch_one(&state.db)
    .await?;

    let cat = sqlx::query_as::<_, Category>(
        r#"
        insert into public.categories (outlet_id, name, sort_order)
        values ($1, $2, $3)
        returning id, outlet_id, name, sort_order, is_active
        "#,
    )
    .bind(auth.staff.outlet_id)
    .bind(name)
    .bind(next_sort)
    .fetch_one(&state.db)
    .await?;

    Ok(Json(cat))
}

#[derive(Deserialize)]
pub struct CreateMenuItemRequest {
    pub category_id: Uuid,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub price_idr: i64,
    pub prep_minutes: Option<i32>,
    pub photo_url: Option<String>,
}

pub async fn create_menu_item(
    State(state): State<AppState>,
    auth: StaffAuth,
    Json(req): Json<CreateMenuItemRequest>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_admin()?;
    let name = req.name.trim();
    if name.is_empty() || req.price_idr < 0 {
        return Err(AppError::BadRequest("Nama menu dan harga rupiah harus valid.".to_string()));
    }
    let id: Uuid = sqlx::query_scalar(
        r#"
        insert into public.menu_items (outlet_id, category_id, name, description, price_idr, prep_minutes, photo_url)
        values ($1, $2, $3, $4, $5, $6, $7)
        returning id
        "#,
    )
    .bind(auth.staff.outlet_id)
    .bind(req.category_id)
    .bind(name)
    .bind(req.description.trim())
    .bind(req.price_idr)
    .bind(req.prep_minutes.unwrap_or(8).clamp(1, 120))
    .bind(req.photo_url)
    .fetch_one(&state.db)
    .await?;

    let _ = write_audit(
        &state.db,
        auth.staff.outlet_id,
        Some(auth.staff.id),
        "menu.created",
        "menu_item",
        &id.to_string(),
        json!({ "name": name, "price_idr": req.price_idr }),
    )
    .await;

    Ok(Json(json!({ "id": id })))
}

#[derive(Deserialize)]
pub struct UpdateMenuItemRequest {
    pub category_id: Option<Uuid>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub price_idr: Option<i64>,
    pub prep_minutes: Option<i32>,
    pub photo_url: Option<String>,
    pub is_available: Option<bool>,
    pub is_archived: Option<bool>,
}

pub async fn update_menu_item(
    State(state): State<AppState>,
    auth: StaffAuth,
    Path(item_id): Path<Uuid>,
    Json(req): Json<UpdateMenuItemRequest>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_admin()?;
    if let Some(p) = req.price_idr {
        if p < 0 {
            return Err(AppError::BadRequest("Harga tidak boleh negatif.".to_string()));
        }
    }
    let res = sqlx::query(
        r#"
        update public.menu_items
        set category_id = coalesce($1, category_id),
            name = coalesce($2, name),
            description = coalesce($3, description),
            price_idr = coalesce($4, price_idr),
            prep_minutes = coalesce($5, prep_minutes),
            photo_url = coalesce($6, photo_url),
            is_available = coalesce($7, is_available),
            is_archived = coalesce($8, is_archived)
        where id = $9 and outlet_id = $10
        "#,
    )
    .bind(req.category_id)
    .bind(req.name.as_deref().map(str::trim))
    .bind(req.description.as_deref().map(str::trim))
    .bind(req.price_idr)
    .bind(req.prep_minutes)
    .bind(req.photo_url)
    .bind(req.is_available)
    .bind(req.is_archived)
    .bind(item_id)
    .bind(auth.staff.outlet_id)
    .execute(&state.db)
    .await?;

    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("Menu tidak ditemukan.".to_string()));
    }

    if let Some(price_idr) = req.price_idr {
        let _ = write_audit(
            &state.db,
            auth.staff.outlet_id,
            Some(auth.staff.id),
            "menu.price_updated",
            "menu_item",
            &item_id.to_string(),
            json!({ "price_idr": price_idr }),
        )
        .await;
    }

    Ok(Json(json!({ "ok": true })))
}

// ---- Tables & QR Codes ----

pub async fn list_tables(
    State(state): State<AppState>,
    auth: StaffAuth,
) -> AppResult<Json<Vec<DiningTable>>> {
    auth.require_admin()?;
    let tables = sqlx::query_as::<_, DiningTable>(
        r#"
        select id, outlet_id, table_number, label, qr_token, is_active, qr_issued_at
        from public.dining_tables
        where outlet_id = $1
        order by table_number asc
        "#,
    )
    .bind(auth.staff.outlet_id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(tables))
}

#[derive(Deserialize)]
pub struct BulkTablesRequest {
    pub from: i32,
    pub to: i32,
}

pub async fn bulk_create_tables(
    State(state): State<AppState>,
    auth: StaffAuth,
    Json(req): Json<BulkTablesRequest>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_admin()?;
    if req.from < 1 || req.to < req.from || (req.to - req.from + 1) > 50 {
        return Err(AppError::BadRequest(
            "Rentang meja harus valid (maksimal 50 meja sekali tambah).".to_string(),
        ));
    }

    let mut created = 0;
    for num in req.from..=req.to {
        let token = format!("tbl-{}", &random_token(8));
        let label = format!("Meja {num}");
        let res = sqlx::query(
            r#"
            insert into public.dining_tables (outlet_id, table_number, label, qr_token)
            values ($1, $2, $3, $4)
            on conflict (outlet_id, table_number) do nothing
            "#,
        )
        .bind(auth.staff.outlet_id)
        .bind(num)
        .bind(&label)
        .bind(&token)
        .execute(&state.db)
        .await?;
        created += res.rows_affected();
    }

    Ok(Json(json!({ "created": created })))
}

pub async fn regenerate_table_qr(
    State(state): State<AppState>,
    auth: StaffAuth,
    Path(table_id): Path<Uuid>,
) -> AppResult<Json<DiningTable>> {
    auth.require_admin()?;
    let token = format!("tbl-{}", &random_token(8));
    let table = sqlx::query_as::<_, DiningTable>(
        r#"
        update public.dining_tables
        set qr_token = $1, qr_issued_at = now()
        where id = $2 and outlet_id = $3
        returning id, outlet_id, table_number, label, qr_token, is_active, qr_issued_at
        "#,
    )
    .bind(&token)
    .bind(table_id)
    .bind(auth.staff.outlet_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Meja tidak ditemukan.".to_string()))?;

    Ok(Json(table))
}

#[derive(Deserialize)]
pub struct ToggleTableRequest {
    pub is_active: bool,
}

pub async fn toggle_table(
    State(state): State<AppState>,
    auth: StaffAuth,
    Path(table_id): Path<Uuid>,
    Json(req): Json<ToggleTableRequest>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_admin()?;
    sqlx::query("update public.dining_tables set is_active = $1 where id = $2 and outlet_id = $3")
        .bind(req.is_active)
        .bind(table_id)
        .bind(auth.staff.outlet_id)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({ "ok": true })))
}

// ---- Staff Management (Kasir & Dapur Quick-PIN accounts) ----

pub async fn list_staff(
    State(state): State<AppState>,
    auth: StaffAuth,
) -> AppResult<Json<Vec<StaffProfile>>> {
    auth.require_admin()?;
    let rows = sqlx::query_as::<_, StaffProfile>(
        r#"
        select id, outlet_id, auth_user_id, staff_code, display_name, role, is_active
        from public.staff_profiles
        where outlet_id = $1
        order by role asc, display_name asc
        "#,
    )
    .bind(auth.staff.outlet_id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct CreateStaffRequest {
    pub staff_code: String,
    pub display_name: String,
    pub role: String,
    pub pin: String,
}

pub async fn create_staff(
    State(state): State<AppState>,
    auth: StaffAuth,
    Json(req): Json<CreateStaffRequest>,
) -> AppResult<Json<StaffProfile>> {
    auth.require_admin()?;
    if !matches!(req.role.as_str(), "cashier" | "kitchen" | "manager") {
        return Err(AppError::BadRequest("Peran harus Kasir, Dapur, atau Manajer.".to_string()));
    }
    let pin = req.pin.trim();
    if pin.len() != 6 || !pin.chars().all(|c| c.is_ascii_digit()) {
        return Err(AppError::BadRequest("PIN harus tepat 6 angka.".to_string()));
    }
    let code = req.staff_code.trim().to_ascii_uppercase();
    let display_name = req.display_name.trim();
    if code.is_empty() || display_name.is_empty() {
        return Err(AppError::BadRequest(
            "Kode staf dan nama tampilan wajib diisi.".to_string(),
        ));
    }
    let pin_hash = hash_pin(pin)?;

    let mut tx = state.db.begin().await?;
    let staff = sqlx::query_as::<_, StaffProfile>(
        r#"
        insert into public.staff_profiles (outlet_id, staff_code, display_name, role)
        values ($1, $2, $3, $4)
        returning id, outlet_id, auth_user_id, staff_code, display_name, role, is_active
        "#,
    )
    .bind(auth.staff.outlet_id)
    .bind(&code)
    .bind(req.display_name.trim())
    .bind(&req.role)
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query("insert into private.staff_pins (staff_id, pin_hash) values ($1, $2)")
        .bind(staff.id)
        .bind(pin_hash)
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;
    Ok(Json(staff))
}

#[derive(Deserialize)]
pub struct ResetPinRequest {
    pub pin: String,
}

pub async fn reset_staff_pin(
    State(state): State<AppState>,
    auth: StaffAuth,
    Path(staff_id): Path<Uuid>,
    Json(req): Json<ResetPinRequest>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_admin()?;
    let pin = req.pin.trim();
    if pin.len() != 6 || !pin.chars().all(|c| c.is_ascii_digit()) {
        return Err(AppError::BadRequest("PIN baru harus tepat 6 angka.".to_string()));
    }
    let belongs: bool = sqlx::query_scalar(
        "select exists(select 1 from public.staff_profiles where id = $1 and outlet_id = $2)",
    )
    .bind(staff_id)
    .bind(auth.staff.outlet_id)
    .fetch_one(&state.db)
    .await?;
    if !belongs {
        return Err(AppError::NotFound("Staf tidak ditemukan di outlet ini.".to_string()));
    }
    let pin_hash = hash_pin(pin)?;
    let mut tx = state.db.begin().await?;
    sqlx::query(
        r#"
        insert into private.staff_pins (staff_id, pin_hash)
        values ($1, $2)
        on conflict (staff_id) do update set pin_hash = excluded.pin_hash, updated_at = now()
        "#,
    )
    .bind(staff_id)
    .bind(pin_hash)
    .execute(&mut *tx)
    .await?;
    sqlx::query("update private.staff_sessions set revoked_at = now() where staff_id = $1 and revoked_at is null")
        .bind(staff_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

// ---- Daily Reports & Void ----

#[derive(Deserialize)]
pub struct ReportQuery {
    pub date: Option<NaiveDate>,
}

pub async fn daily_report(
    State(state): State<AppState>,
    auth: StaffAuth,
    Query(q): Query<ReportQuery>,
) -> AppResult<Json<DailyReportResponse>> {
    auth.require_admin()?;
    let outlet = get_outlet_by_id(&state.db, auth.staff.outlet_id).await?;
    let date = q
        .date
        .unwrap_or_else(|| outlet_business_date(outlet.utc_offset_minutes));

    let orders = sqlx::query_as::<_, OrderRow>(
        r#"
        select id, outlet_id, table_id, table_label, order_type, customer_nickname,
               bill_code, queue_code, tracking_token, payment_method, payment_status, kitchen_status,
               subtotal_idr, tax_idr, service_idr, total_idr, notes, business_date,
               paid_at, preparing_at, ready_at, completed_at, voided_at, void_reason, expires_at, created_at
        from public.orders
        where outlet_id = $1 and business_date = $2
        order by created_at desc
        "#,
    )
    .bind(outlet.id)
    .bind(date)
    .fetch_all(&state.db)
    .await?;

    let mut total_revenue_idr = 0_i64;
    let mut paid_orders = 0_i64;
    let mut cash_total_idr = 0_i64;
    let mut qris_total_idr = 0_i64;
    let mut voided_orders = 0_i64;

    for o in &orders {
        if o.kitchen_status == "voided" || o.payment_status == "refunded" {
            voided_orders += 1;
        } else if o.payment_status == "paid" {
            paid_orders += 1;
            total_revenue_idr += o.total_idr;
            if o.payment_method == "cash" {
                cash_total_idr += o.total_idr;
            } else {
                qris_total_idr += o.total_idr;
            }
        }
    }
    let avg_ticket_idr = if paid_orders > 0 {
        total_revenue_idr / paid_orders
    } else {
        0
    };

    let cash_by_cashier = sqlx::query_as::<_, CashierCashSummary>(
        r#"
        select coalesce(sp.display_name, 'Kasir') as staff_name,
               count(*)::bigint as cash_orders,
               coalesce(sum(p.amount_idr), 0)::bigint as cash_total_idr
        from public.payments p
        join public.orders o on o.id = p.order_id
        left join public.staff_profiles sp on sp.id = p.confirmed_by_staff_id
        where p.outlet_id = $1
          and o.business_date = $2
          and p.method = 'cash'
          and o.payment_status = 'paid'
          and o.kitchen_status <> 'voided'
        group by sp.display_name
        order by cash_total_idr desc
        "#,
    )
    .bind(outlet.id)
    .bind(date)
    .fetch_all(&state.db)
    .await?;

    let top_items = sqlx::query_as::<_, TopMenuRow>(
        r#"
        select oi.item_name,
               coalesce(sum(oi.quantity), 0)::bigint as qty_sold,
               coalesce(sum(oi.line_total_idr), 0)::bigint as revenue_idr
        from public.order_items oi
        join public.orders o on o.id = oi.order_id
        where o.outlet_id = $1
          and o.business_date = $2
          and o.payment_status = 'paid'
          and o.kitchen_status <> 'voided'
        group by oi.item_name
        order by qty_sold desc, revenue_idr desc
        limit 10
        "#,
    )
    .bind(outlet.id)
    .bind(date)
    .fetch_all(&state.db)
    .await?;

    let views = attach_order_items(&state.db, orders).await?;
    Ok(Json(DailyReportResponse {
        date,
        total_revenue_idr,
        paid_orders,
        cash_total_idr,
        qris_total_idr,
        voided_orders,
        avg_ticket_idr,
        cash_by_cashier,
        top_items,
        orders: views,
    }))
}

#[derive(Deserialize)]
pub struct VoidOrderRequest {
    pub reason: String,
}

pub async fn void_order(
    State(state): State<AppState>,
    auth: StaffAuth,
    Path(order_id): Path<Uuid>,
    Json(req): Json<VoidOrderRequest>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_admin()?;
    let reason = req.reason.trim();
    if reason.len() < 3 {
        return Err(AppError::BadRequest("Alasan pembatalan wajib diisi.".to_string()));
    }
    let res = sqlx::query(
        r#"
        update public.orders
        set kitchen_status = 'voided',
            payment_status = case when payment_status = 'paid' then 'refunded' else 'expired' end,
            voided_at = now(),
            void_reason = $1
        where id = $2 and outlet_id = $3
        "#,
    )
    .bind(reason)
    .bind(order_id)
    .bind(auth.staff.outlet_id)
    .execute(&state.db)
    .await?;

    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("Pesanan tidak ditemukan.".to_string()));
    }

    let _ = write_audit(
        &state.db,
        auth.staff.outlet_id,
        Some(auth.staff.id),
        "order.voided",
        "order",
        &order_id.to_string(),
        json!({ "reason": reason }),
    )
    .await;

    state.publish(RealtimeEvent {
        outlet_id: auth.staff.outlet_id,
        kind: "order.voided".to_string(),
        order_id: Some(order_id),
        queue_code: None,
        table_label: None,
        recall: false,
        timestamp: Utc::now(),
    });

    Ok(Json(json!({ "ok": true })))
}

// ---- Outlet Settings ----

pub async fn get_settings(
    State(state): State<AppState>,
    auth: StaffAuth,
) -> AppResult<Json<Outlet>> {
    auth.require_admin()?;
    Ok(Json(get_outlet_by_id(&state.db, auth.staff.outlet_id).await?))
}

#[derive(Deserialize)]
pub struct UpdateSettingsRequest {
    pub display_name: Option<String>,
    pub address: Option<String>,
    pub phone: Option<String>,
    pub tax_bps: Option<i32>,
    pub service_bps: Option<i32>,
    pub accepting_orders: Option<bool>,
}

pub async fn update_settings(
    State(state): State<AppState>,
    auth: StaffAuth,
    Json(req): Json<UpdateSettingsRequest>,
) -> AppResult<Json<Outlet>> {
    auth.require_admin()?;
    let outlet = sqlx::query_as::<_, Outlet>(
        r#"
        update public.outlets
        set display_name = coalesce($1, display_name),
            address = coalesce($2, address),
            phone = coalesce($3, phone),
            tax_bps = coalesce($4, tax_bps),
            service_bps = coalesce($5, service_bps),
            accepting_orders = coalesce($6, accepting_orders)
        where id = $7
        returning id, slug, display_name, address, phone, logo_url, brand_color,
                  tax_bps, service_bps, accepting_orders, is_demo, utc_offset_minutes
        "#,
    )
    .bind(req.display_name.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(req.address.as_deref().map(str::trim))
    .bind(req.phone.as_deref().map(str::trim))
    .bind(req.tax_bps)
    .bind(req.service_bps)
    .bind(req.accepting_orders)
    .bind(auth.staff.outlet_id)
    .fetch_one(&state.db)
    .await?;

    Ok(Json(outlet))
}
