//! Daily report (05 3.7 "reports" with the BUILD_SPEC 5.2 additions). Amounts in rupiah; the
//! SDG card is an estimate.

use serde::{Deserialize, Serialize};

use super::{OutletBrief, RefundNeeded};
use crate::domain::{
    Channel, MenuItemId, OrderId, OrderStatus, PaymentMethod, ServiceMode, StaffId,
};

/// `GET /api/admin/reports/daily?date=YYYY-MM-DD`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DailyReport {
    /// Business date.
    pub business_date: String,
    /// Generated at.
    pub generated_at: i64,
    /// Outlet.
    pub outlet: OutletBrief,
    /// Totals.
    pub totals: ReportTotals,
    /// By payment method.
    pub by_method: Vec<Breakdown>,
    /// By channel.
    pub by_channel: Vec<Breakdown>,
    /// By service mode.
    pub by_service_mode: Vec<Breakdown>,
    /// By local hour.
    pub by_hour: Vec<HourBucket>,
    /// Best sellers.
    pub top_items: Vec<TopItem>,
    /// Kitchen times.
    pub prep: PrepStats,
    /// Payments to refund.
    pub refunds_needed: Vec<RefundNeeded>,
    /// SDG card, only when enabled.
    pub sdg: Option<SdgCard>,
    /// Cash confirmed per cashier (06 SEC-34).
    pub cash_by_staff: Vec<CashByStaff>,
    /// Unpaid orders cancelled by the customer.
    pub cancelled_by_customer: i64,
    /// Unpaid orders cancelled by a cashier.
    pub cancelled_by_cashier: i64,
    /// Unpaid orders that expired.
    pub expired_unpaid: i64,
}

/// Cash confirmations of one cashier on the business date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CashByStaff {
    /// Staff id.
    pub staff_id: StaffId,
    /// Display name.
    pub display_name: String,
    /// Cash confirmations.
    pub confirmations: i64,
    /// Amount.
    pub amount: i64,
}

/// One paid or voided order of the business date ("Pesanan hari ini", S7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportOrderRow {
    /// Order.
    pub order_id: OrderId,
    /// `A-023`.
    pub queue_code: String,
    /// Paid.
    pub paid_at: i64,
    /// Channel.
    pub channel: Channel,
    /// Service mode.
    pub service_mode: ServiceMode,
    /// Table label.
    pub table_label: Option<String>,
    /// From the applied payment (5.10).
    pub payment_method: PaymentMethod,
    /// Portions.
    pub item_count: i64,
    /// Total.
    pub total: i64,
    /// Status.
    pub status: OrderStatus,
    /// Confirming cashier (cash).
    pub confirmed_by_name: Option<String>,
    /// The order can still be voided (queued, preparing, ready, completed).
    pub voidable: bool,
}

/// Headline numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportTotals {
    /// Paid orders of the business date, voided ones included (the S7 tile "Pesanan lunas"
    /// reads [`Self::kept_orders`]).
    pub paid_orders: i64,
    /// Paid orders that are not voided (`paid_orders - voided_orders`): the S7 "Pesanan lunas"
    /// tile, equal to the non-`Void` CSV rows of the date (10.2 S7 AC, 03 S7 "Cara Hitung").
    pub kept_orders: i64,
    /// Sum of paid totals.
    pub gross_sales: i64,
    /// Voided orders.
    pub voided_orders: i64,
    /// Voided amount.
    pub voided_amount: i64,
    /// Paid and not voided (03 glossary).
    pub omzet: i64,
    /// Unpaid orders cancelled.
    pub cancelled_unpaid: i64,
    /// Average ticket: `omzet / kept_orders` rounded half up to the nearest rupiah (03
    /// AC-S7-03, "dibulatkan ke rupiah terdekat"); 0 without kept orders.
    pub avg_ticket: i64,
    /// Items sold.
    pub items_sold: i64,
}

/// One breakdown row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Breakdown {
    /// `qris`, `cash`, `qr_table`, `dine_in`, ...
    pub key: String,
    /// Orders.
    pub orders: i64,
    /// Amount.
    pub amount: i64,
}

/// One hour of the day (outlet local hour).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HourBucket {
    /// 0 to 23.
    pub hour: u8,
    /// Orders.
    pub orders: i64,
    /// Amount.
    pub amount: i64,
}

/// One best seller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopItem {
    /// Item (NULL when gone).
    pub item_id: Option<MenuItemId>,
    /// Name snapshot.
    pub name: String,
    /// Quantity.
    pub qty: i64,
    /// Amount.
    pub amount: i64,
}

/// Paid-to-ready times.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrepStats {
    /// Orders that became ready.
    pub ready_count: i64,
    /// Median seconds.
    pub median_paid_to_ready_s: Option<i64>,
    /// 90th percentile seconds.
    pub p90_paid_to_ready_s: Option<i64>,
}

/// SDG impact card; labeled as an estimate, never invented grams.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SdgCard {
    /// Paid orders.
    pub orders_total: i64,
    /// Orders placed by the customer (QR).
    pub self_order_orders: i64,
    /// Share in basis points.
    pub self_order_ratio_bp: i64,
    /// One slip per paid order handled without paper.
    pub paper_slips_avoided_estimate: i64,
    /// Only when `sdg_grams_per_100_sheets` is measured.
    pub paper_grams_avoided_estimate: Option<i64>,
    /// Median paid-to-ready seconds.
    pub median_paid_to_ready_s: Option<i64>,
}
