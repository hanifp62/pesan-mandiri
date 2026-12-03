use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RealtimeEvent {
    pub outlet_id: Uuid,
    pub kind: String,
    pub order_id: Option<Uuid>,
    pub queue_code: Option<String>,
    pub table_label: Option<String>,
    pub recall: bool,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Outlet {
    pub id: Uuid,
    pub slug: String,
    pub display_name: String,
    pub address: String,
    pub phone: String,
    pub logo_url: Option<String>,
    pub brand_color: String,
    pub tax_bps: i32,
    pub service_bps: i32,
    pub accepting_orders: bool,
    pub is_demo: bool,
    pub utc_offset_minutes: i32,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct StaffProfile {
    pub id: Uuid,
    pub outlet_id: Uuid,
    pub auth_user_id: Option<Uuid>,
    pub staff_code: String,
    pub display_name: String,
    pub role: String,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct PublicStaffCard {
    pub id: Uuid,
    pub staff_code: String,
    pub display_name: String,
    pub role: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Category {
    pub id: Uuid,
    pub outlet_id: Uuid,
    pub name: String,
    pub sort_order: i32,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct MenuItemRow {
    pub id: Uuid,
    pub outlet_id: Uuid,
    pub category_id: Uuid,
    pub name: String,
    pub description: String,
    pub price_idr: i64,
    pub prep_minutes: i32,
    pub photo_url: Option<String>,
    pub is_available: bool,
    pub is_archived: bool,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct OptionGroupRow {
    pub id: Uuid,
    pub menu_item_id: Uuid,
    pub name: String,
    pub is_required: bool,
    pub max_select: i32,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct OptionChoiceRow {
    pub id: Uuid,
    pub group_id: Uuid,
    pub name: String,
    pub price_delta_idr: i64,
    pub is_available: bool,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct OptionGroupView {
    pub id: Uuid,
    pub name: String,
    pub is_required: bool,
    pub max_select: i32,
    pub choices: Vec<OptionChoiceRow>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MenuItemView {
    pub id: Uuid,
    pub category_id: Uuid,
    pub name: String,
    pub description: String,
    pub price_idr: i64,
    pub prep_minutes: i32,
    pub photo_url: Option<String>,
    pub is_available: bool,
    pub sort_order: i32,
    pub option_groups: Vec<OptionGroupView>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct DiningTable {
    pub id: Uuid,
    pub outlet_id: Uuid,
    pub table_number: i32,
    pub label: String,
    pub qr_token: String,
    pub is_active: bool,
    pub qr_issued_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct OrderRow {
    pub id: Uuid,
    pub outlet_id: Uuid,
    pub table_id: Option<Uuid>,
    pub table_label: Option<String>,
    pub order_type: String,
    pub customer_nickname: String,
    pub bill_code: String,
    pub queue_code: Option<String>,
    pub tracking_token: String,
    pub payment_method: String,
    pub payment_status: String,
    pub kitchen_status: String,
    pub subtotal_idr: i64,
    pub tax_idr: i64,
    pub service_idr: i64,
    pub total_idr: i64,
    pub notes: String,
    pub business_date: NaiveDate,
    pub paid_at: Option<DateTime<Utc>>,
    pub preparing_at: Option<DateTime<Utc>>,
    pub ready_at: Option<DateTime<Utc>>,
    pub completed_at: Option<DateTime<Utc>>,
    pub voided_at: Option<DateTime<Utc>>,
    pub void_reason: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct OrderItemRow {
    pub id: Uuid,
    pub order_id: Uuid,
    pub menu_item_id: Option<Uuid>,
    pub item_name: String,
    pub unit_price_idr: i64,
    pub quantity: i32,
    pub line_total_idr: i64,
    pub selected_options: Value,
    pub item_note: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct OrderView {
    #[serde(flatten)]
    pub order: OrderRow,
    pub items: Vec<OrderItemRow>,
}

#[derive(Debug, Clone, Serialize)]
pub struct KitchenTicket {
    pub id: Uuid,
    pub queue_code: String,
    pub order_type: String,
    pub table_label: Option<String>,
    pub customer_nickname: String,
    pub kitchen_status: String,
    pub notes: String,
    pub paid_at: Option<DateTime<Utc>>,
    pub preparing_at: Option<DateTime<Utc>>,
    pub ready_at: Option<DateTime<Utc>>,
    pub items: Vec<KitchenTicketItem>,
}

#[derive(Debug, Clone, Serialize)]
pub struct KitchenTicketItem {
    pub item_name: String,
    pub quantity: i32,
    pub selected_options: Value,
    pub item_note: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TvOrderCard {
    pub id: Uuid,
    pub queue_code: String,
    pub order_type: String,
    pub table_label: Option<String>,
    pub ready_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TvBoardResponse {
    pub outlet: Outlet,
    pub preparing: Vec<TvOrderCard>,
    pub ready: Vec<TvOrderCard>,
    pub server_now: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct CashierCashSummary {
    pub staff_name: String,
    pub cash_orders: i64,
    pub cash_total_idr: i64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct TopMenuRow {
    pub item_name: String,
    pub qty_sold: i64,
    pub revenue_idr: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DailyReportResponse {
    pub date: NaiveDate,
    pub total_revenue_idr: i64,
    pub paid_orders: i64,
    pub cash_total_idr: i64,
    pub qris_total_idr: i64,
    pub voided_orders: i64,
    pub avg_ticket_idr: i64,
    pub cash_by_cashier: Vec<CashierCashSummary>,
    pub top_items: Vec<TopMenuRow>,
    pub orders: Vec<OrderView>,
}
