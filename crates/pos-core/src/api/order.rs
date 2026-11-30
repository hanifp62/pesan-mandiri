//! Customer quote, order and payment shapes (05 3.7 "customer: quote, order, payment", with
//! the BUILD_SPEC 5.2 replacements and additions).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{OrderLine, OutletBrief, Totals};
use crate::domain::{
    AttemptStatus, CancelledBy, Channel, MenuItemId, OptionId, OrderStatus, PaymentMethod,
    PaymentStatus, RefundMethod, ServiceMode, TableSource,
};
use crate::error::ErrorCode;

/// Where an order is placed; the outlet, table and channel come from here, never from other
/// body fields (06 SEC-11). 05's `ManualTable` is removed (D-66): its JSON is 400.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum OrderContextInput {
    /// Table QR.
    Table {
        /// The 16-char table token.
        table_token: String,
    },
    /// Counter entry (`/o/{slug}`, takeaway only).
    Counter {
        /// Outlet slug.
        outlet_slug: String,
    },
}

/// One cart line as the client sends it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineInput {
    /// Client cart key, echoed back.
    pub key: Option<String>,
    /// Menu item.
    pub item_id: MenuItemId,
    /// Quantity: 1..=20 for customers, 1..=50 at the counter (`quote::LineLimits`).
    pub qty: i64,
    /// Chosen options.
    #[serde(default)]
    pub option_ids: Vec<OptionId>,
    /// Note, at most 120 chars after normalization (3.8).
    pub note: Option<String>,
    /// Unit price the client showed; lets the quote report `price_changed_from`.
    pub seen_unit_price: Option<i64>,
}

/// `POST /api/orders/quote`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuoteRequest {
    /// Context.
    pub context: OrderContextInput,
    /// Service mode.
    pub service_mode: ServiceMode,
    /// 1 to 30 lines (02 4.5).
    pub lines: Vec<LineInput>,
    /// Menu version the client rendered.
    pub menu_version: Option<String>,
}

/// Server-computed prices; unavailable lines are data, not errors.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quote {
    /// Current menu version.
    pub menu_version: String,
    /// Priced lines.
    pub lines: Vec<QuoteLine>,
    /// Totals of the available lines.
    pub totals: Totals,
    /// Every line available.
    pub all_available: bool,
    /// Same-category available substitutes per unavailable item.
    pub substitutes: BTreeMap<MenuItemId, Vec<Substitute>>,
    /// Outlet state.
    pub outlet_state: OutletState,
}

/// One priced line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuoteLine {
    /// Echoed cart key.
    pub key: Option<String>,
    /// The line.
    #[serde(flatten)]
    pub line: OrderLine,
    /// Orderable now.
    pub available: bool,
    /// Why not.
    pub unavailable_reason: Option<UnavailableReason>,
    /// Options that are sold out or removed.
    pub unavailable_option_ids: Vec<OptionId>,
    /// The `seen_unit_price` when it differs from the current price.
    pub price_changed_from: Option<i64>,
}

/// Why a line cannot be ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnavailableReason {
    /// Item sold out ("Habis").
    SoldOut,
    /// Item archived.
    Removed,
    /// An option is sold out.
    OptionSoldOut,
    /// An option was removed.
    OptionRemoved,
}

/// A substitute suggestion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Substitute {
    /// Item.
    pub id: MenuItemId,
    /// Name.
    pub name: String,
    /// Price.
    pub price: i64,
    /// Has option groups (needs the item sheet before adding).
    pub has_groups: bool,
}

/// Outlet flags attached to a quote.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutletState {
    /// Open now.
    pub is_open: bool,
    /// Paused by staff.
    pub ordering_paused: bool,
    /// QRIS can be chosen.
    pub qris_available: bool,
}

/// `POST /api/orders`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateOrderRequest {
    /// Context.
    pub context: OrderContextInput,
    /// Service mode.
    pub service_mode: ServiceMode,
    /// Optional, 1 to 20 chars after normalization (3.8); discarded when the outlet's
    /// `collect_nickname` is off (06 SEC-84).
    pub nickname: Option<String>,
    /// QRIS or cash.
    pub payment_method: PaymentMethod,
    /// Lines.
    pub lines: Vec<LineInput>,
    /// Menu version the client rendered.
    pub menu_version: Option<String>,
    /// The total the customer saw; mismatch => 409 TOTAL_CHANGED.
    pub expected_total: i64,
}

/// `201` of `POST /api/orders` and `/reorder`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderCreated {
    /// Capability token.
    pub public_token: String,
    /// `"/pesanan/{token}"`.
    pub order_url: String,
    /// The order as the token holder sees it.
    pub order: OrderSnapshot,
}

/// `POST /api/orders/{token}/payment`: switch method, or a new QRIS after a failure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaymentRequest {
    /// Target method.
    pub method: PaymentMethod,
}

/// `POST /api/orders/{token}/reorder`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReorderRequest {
    /// Method of the new order.
    pub payment_method: PaymentMethod,
    /// Absent: compared with the old order's total (05 7.2); present: with the re-priced total,
    /// so the confirm after 409 TOTAL_CHANGED can succeed (C7, BS-19).
    #[serde(default)]
    pub expected_total: Option<i64>,
}

/// `POST /api/orders/status` (local history page).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusBatchRequest {
    /// At most 30 tokens.
    pub tokens: Vec<String>,
}

/// One entry of the status batch; never a nickname or lines (02 C8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusBatchItem {
    /// The token asked for.
    pub token: String,
    /// Known token.
    pub found: bool,
    /// Public status.
    pub status: Option<OrderStatus>,
    /// Payment status.
    pub payment_status: Option<PaymentStatus>,
    /// Queue code.
    pub queue_code: Option<String>,
    /// Total.
    pub total: Option<i64>,
    /// Last change.
    pub updated_at: Option<i64>,
    /// Token of the replacement order.
    pub replaced_by: Option<String>,
}

/// One order as its token holder sees it. Also the data of every `order` SSE event (6.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderSnapshot {
    /// `orders.version`; clients ignore anything older.
    pub version: i64,
    /// Server clock.
    pub server_now: i64,
    /// Token.
    pub public_token: String,
    /// PUBLIC status: kitchen steps show after their 5 s hold (5.6).
    pub status: OrderStatus,
    /// Payment status.
    pub payment_status: PaymentStatus,
    /// Method.
    pub payment_method: PaymentMethod,
    /// Channel.
    pub channel: Channel,
    /// Service mode.
    pub service_mode: ServiceMode,
    /// Table label.
    pub table_label: Option<String>,
    /// Table source.
    pub table_source: Option<TableSource>,
    /// Only ever sent to the token holder.
    pub nickname: Option<String>,
    /// Outlet.
    pub outlet: OutletBrief,
    /// Lines.
    pub lines: Vec<OrderLine>,
    /// Totals.
    pub totals: Totals,
    /// Live or last QRIS charge.
    pub qris: Option<QrisView>,
    /// Cash bill.
    pub bill: Option<BillView>,
    /// Last payment failure (gateway errors never surface as error statuses, 05 7.1).
    pub payment_error: Option<PaymentErrorView>,
    /// The method a switch would choose.
    pub switchable_to: Option<PaymentMethod>,
    /// Customer may cancel.
    pub cancellable: bool,
    /// QRIS can be chosen now.
    pub qris_available: bool,
    /// Queue code once paid.
    pub queue_code: Option<String>,
    /// Paid orders of the same day not yet ready with a lower queue_no.
    pub ahead_count: Option<i64>,
    /// Created.
    pub created_at: i64,
    /// Paid.
    pub paid_at: Option<i64>,
    /// Preparing (public).
    pub preparing_at: Option<i64>,
    /// Ready (public).
    pub ready_at: Option<i64>,
    /// Completed (public).
    pub completed_at: Option<i64>,
    /// Cancelled.
    pub cancelled_at: Option<i64>,
    /// Voided.
    pub voided_at: Option<i64>,
    /// Refunded.
    pub refunded_at: Option<i64>,
    /// Increases on every call and recall: phones chime again.
    pub last_called_at: Option<i64>,
    /// Who cancelled.
    pub cancelled_by: Option<CancelledBy>,
    /// Void reason.
    pub void_reason: Option<String>,
    /// Public token of the replacement order.
    pub replaced_by: Option<String>,
    /// `"/r/{token}"` once paid.
    pub receipt_url: Option<String>,
    /// Where "Pesan Lagi" goes: `/q/{token}` for a table order while its table is active and
    /// its QR is still the one the order was placed with, else `/o/{slug}` (the counter menu;
    /// after a QR regeneration an old order never reveals the new token, 06 SEC-04).
    pub menu_url: String,
    /// Cash received (paid cash orders).
    pub cash_received: Option<i64>,
    /// Change given (paid cash orders).
    pub change_due: Option<i64>,
    /// `provider_ref` of the paid QRIS attempt, shown as "Ref. PM-..." on receipt and proof
    /// screens.
    pub payment_ref: Option<String>,
    /// A settlement recorded after cancel or a second payment (06 SEC-23, C-09).
    pub late_payment: Option<LatePaymentView>,
    /// Voided paid order: what is being returned.
    pub refund: Option<RefundView>,
    /// A nickname is stored ("Hapus Nama dari Pesanan Ini", 06 SEC-85).
    pub can_forget_name: bool,
    /// Unpaid cash bill with a QRIS attempt `cancelled` and `gateway_status = 'expire_pending'`
    /// (7.4 step 4): the C5 warning line.
    pub qris_disabled_notice: bool,
}

/// A late or double payment of this order (C-09 banner).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatePaymentView {
    /// Late (after cancel) or double (after another payment).
    pub kind: AlertKind,
    /// Amount.
    pub amount: i64,
    /// When the money arrived.
    pub paid_at: i64,
    /// Gateway reference (`PM-...`).
    pub payment_ref: Option<String>,
    /// Refund state.
    pub status: RefundStatus,
}

/// The refund of a voided paid order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefundView {
    /// Amount.
    pub amount: i64,
    /// How it is or was returned.
    pub method: Option<RefundMethod>,
    /// Refund state.
    pub status: RefundStatus,
    /// When it was marked refunded.
    pub refunded_at: Option<i64>,
}

/// Whether money still has to be returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefundStatus {
    /// Not returned yet ("Perlu Pengembalian Uang").
    Pending,
    /// Returned and recorded.
    Refunded,
}

/// Kind of a staff payment alert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertKind {
    /// Settled after the order was cancelled or expired.
    LatePayment,
    /// Settled after the order was already paid.
    DoublePayment,
}

/// The QRIS charge on the order page or the cashier screen (05 fields `payment_id`,
/// `svg_url`, `deeplink_url`, `app_name` removed, D-34).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QrisView {
    /// Attempt status.
    pub status: AttemptStatus,
    /// `"/pesanan/{token}/qris.png"` or `"/staff/orders/{id}/qris.png"`.
    pub image_url: String,
    /// Amount to pay.
    pub amount: i64,
    /// Deadline.
    pub expires_at: i64,
    /// Payee name to check in the e-wallet (06 SEC-89).
    pub merchant_name: Option<String>,
    /// `true` once any QRIS attempt of this order reached `pending` with a QR (a `qr_string` or
    /// a `qr_image_url`), so a QR may have been shown to the customer. It stays `true` when the
    /// latest attempt is `failed`, `expired` or `cancelled`. The 10.0 honesty rule (06 SEC-23,
    /// C-06, C-07): while it is `true` no text may claim "tidak ada saldo terpotong" or "belum
    /// ada saldo terpotong" for the order; while it is `false` (the charge failed before a QR
    /// existed) the claim is allowed. A payload without the key (one written before this field
    /// existed, such as a test vector) reads as `true`, the honest assumption.
    #[serde(default = "qr_maybe_shown")]
    pub qr_shown: bool,
}

/// Serde default of [`QrisView::qr_shown`]: without the key, assume a QR may have been shown,
/// so no text claims that no balance was deducted (C-06).
const fn qr_maybe_shown() -> bool {
    true
}

/// The cash bill on the order page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BillView {
    /// `"K7P4Q2"`.
    pub code: String,
    /// `"K7P-4Q2"`.
    pub display_code: String,
    /// `"PM-K7P-4Q2"` (3.15).
    pub qr_payload: String,
    /// Deadline.
    pub expires_at: i64,
    /// Extensions left.
    pub extensions_left: i64,
    /// Extension allowed now.
    pub can_extend: bool,
}

/// A payment failure shown with "Coba Lagi" and "Bayar Tunai di Kasir".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentErrorView {
    /// GATEWAY_UNAVAILABLE, GATEWAY_REJECTED, ...
    pub code: ErrorCode,
    /// Retry may help.
    pub retryable: bool,
}
