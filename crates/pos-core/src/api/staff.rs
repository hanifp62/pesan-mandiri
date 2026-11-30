//! Staff shapes: login, cashier, counter orders, kitchen board, void and refunds (05 3.7
//! "staff" with the BUILD_SPEC 5.2 replacements and additions).

use serde::{Deserialize, Serialize};

use super::{AlertKind, OrderLine, OutletBrief, PaymentErrorView, QrisView, RefundStatus};
use crate::auth::KnownDevice;
use crate::domain::{
    CancelReason, Channel, GatewayMode, MenuItemId, OptionId, OrderId, OrderStatus, PaymentId,
    PaymentMethod, PaymentStatus, RefundMethod, Role, ServiceMode, StaffId, TransitionKind,
};
use crate::http::FormCsrf;

/// `POST /api/staff/login`: "Kode staf" + PIN; the login page lists no names (06 SEC-43).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoginRequest {
    /// "Kode staf".
    pub staff_code: String,
    /// Several outlets; default: the only active outlet.
    pub outlet_slug: Option<String>,
    /// 6 digits.
    pub pin: String,
}

/// `POST /staff/login`: the no-JS form fallback (4.7), read with `http::StaffForm`-like
/// pre-session CSRF (`auth::PreSession`). `outlet_slug` comes from the outlet select or a hidden
/// input; `next` is accepted only on the `/staff` allowlist (06 SEC-50).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoginForm {
    /// "Kode staf".
    pub staff_code: String,
    /// Required when several outlets are active (422 "Pilih outlet." otherwise).
    #[serde(default)]
    pub outlet_slug: Option<String>,
    /// 6 digits.
    pub pin: String,
    /// Where to go after login.
    #[serde(default)]
    pub next: Option<String>,
    /// The pre-session double-submit token.
    pub _csrf: String,
}

impl FormCsrf for LoginForm {
    fn csrf(&self) -> &str {
        &self._csrf
    }
}

/// `POST /staff/logout` (read with `http::StaffForm` after `auth::UnlockableSession`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogoutForm {
    /// The session's CSRF token.
    pub _csrf: String,
}

impl FormCsrf for LogoutForm {
    fn csrf(&self) -> &str {
        &self._csrf
    }
}

/// Login request context built by the handler (5.2): the user agent is reduced to a class and
/// the raw string is never stored (06 SEC-80).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginContext {
    /// `http::ClientIp`.
    pub client_ip: std::net::IpAddr,
    /// A valid known-device cookie of a staff member, when presented (`auth::KnownDevice`).
    pub known_device: Option<KnownDevice>,
    /// `"mobile"`, `"desktop"` or `"other"` (`auth::user_agent_class`), never the raw UA.
    pub user_agent_class: &'static str,
}

/// Successful login: the handler sets the cookies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginOutcome {
    /// Response body.
    pub response: LoginResponse,
    /// New session token for `auth::session_cookie`.
    pub session_token: String,
    /// New known-device token for `auth::known_device_cookie`, when one was issued.
    pub known_device_token: Option<String>,
}

/// `POST /api/staff/unlock`: idle-locked session, same staff (4.7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnlockRequest {
    /// The session owner's PIN.
    pub pin: String,
}

/// `POST /api/admin/sessions/revoke-all`: owner "Keluarkan Semua Perangkat" (06 SEC-42). An
/// absent PIN answers 403 STEP_UP_REQUIRED, not 400.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevokeAllRequest {
    /// The owner's PIN.
    #[serde(default)]
    pub step_up_pin: Option<String>,
}

/// `POST /api/staff/me/pin`: change one's own PIN (any role; 204, other sessions revoked).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnPinChangeRequest {
    /// The current PIN (lockout rules apply).
    pub current_pin: String,
    /// The new PIN (weak PINs refused).
    pub new_pin: String,
}

/// `200` of `POST /api/staff/login`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginResponse {
    /// Who logged in.
    pub staff: StaffBrief,
    /// The session's CSRF token (send as `X-CSRF-Token`).
    pub csrf_token: String,
    /// Role home (`/staff/kasir` or `/staff/antrean`).
    pub redirect_to: String,
    /// Server clock.
    pub server_now: i64,
}

/// The logged-in staff member.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaffBrief {
    /// Id.
    pub staff_id: StaffId,
    /// Display name.
    pub display_name: String,
    /// Role.
    pub role: Role,
    /// Outlet.
    pub outlet: OutletBrief,
}

/// Header counters on every staff screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaffSummary {
    /// Server clock.
    pub server_now: i64,
    /// Unpaid cash bills.
    pub pending_cash_bills: i64,
    /// Queued tickets.
    pub queued_tickets: i64,
    /// Open and not paused.
    pub accepting_orders: bool,
    /// Gateway mode.
    pub payment_mode: PaymentModeView,
    /// Late or double payments of the last 7 days not yet refunded (`GET /api/staff/alerts`).
    pub open_alerts: i64,
}

/// Gateway mode shown to staff (never the key).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentModeView {
    /// Simulator or Midtrans.
    pub kind: GatewayMode,
    /// `"sandbox"` or `"production"`.
    pub environment: Option<String>,
}

/// One unpaid cash bill in the cashier list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BillListItem {
    /// Order.
    pub order_id: OrderId,
    /// `K7P4Q2`.
    pub bill_code: String,
    /// `K7P-4Q2`.
    pub display_code: String,
    /// Total.
    pub total: i64,
    /// Service mode.
    pub service_mode: ServiceMode,
    /// Table label.
    pub table_label: Option<String>,
    /// Nickname (staff see it; never the TV).
    pub nickname: Option<String>,
    /// Quantity.
    pub item_count: i64,
    /// Channel.
    pub channel: Channel,
    /// Created.
    pub created_at: i64,
    /// Deadline.
    pub expires_at: i64,
}

/// `GET /api/staff/bills`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingBills {
    /// Hub seq.
    pub seq: u64,
    /// Hub boot id.
    pub boot_id: String,
    /// Server clock.
    pub server_now: i64,
    /// Bills, newest first (10.2 S2: the pending list).
    pub bills: Vec<BillListItem>,
}

/// A bill line with current availability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BillLine {
    /// The line.
    #[serde(flatten)]
    pub line: OrderLine,
    /// Item still available.
    pub available_now: bool,
}

/// `GET /api/staff/bills/{code}`: a bill in any status (outcomes are data, 03 S2.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BillDetail {
    /// Order.
    pub order_id: OrderId,
    /// Code.
    pub bill_code: String,
    /// Display code.
    pub display_code: String,
    /// Status.
    pub status: OrderStatus,
    /// Payment status.
    pub payment_status: PaymentStatus,
    /// Service mode.
    pub service_mode: ServiceMode,
    /// Table label.
    pub table_label: Option<String>,
    /// Nickname.
    pub nickname: Option<String>,
    /// Channel.
    pub channel: Channel,
    /// Lines.
    pub items: Vec<BillLine>,
    /// Subtotal.
    pub subtotal: i64,
    /// Tax rate.
    pub tax_bp: i64,
    /// Tax amount.
    pub tax_amount: i64,
    /// Service rate.
    pub service_bp: i64,
    /// Service amount.
    pub service_amount: i64,
    /// Total.
    pub total: i64,
    /// Created.
    pub created_at: i64,
    /// Deadline.
    pub expires_at: Option<i64>,
    /// Paid.
    pub paid_at: Option<i64>,
    /// How it was paid.
    pub paid_method: Option<PaymentMethod>,
    /// Confirming cashier.
    pub confirmed_by_name: Option<String>,
    /// Queue code.
    pub queue_code: Option<String>,
    /// Cancelled.
    pub cancelled_at: Option<i64>,
    /// Cancel reason.
    pub cancel_reason: Option<CancelReason>,
    /// Order version.
    pub version: i64,
    /// Only once paid (03 S2.9).
    pub public_token: Option<String>,
    /// Server clock.
    pub server_now: i64,
    /// An expired bill that was not replaced yet: "Buat Ulang Tagihan" (06 SEC-31).
    pub can_recreate: bool,
    /// The display code of the bill that replaced this one.
    pub replaced_by_display_code: Option<String>,
}

/// `POST /api/staff/bills/{order_id}/confirm-cash`. No serde defaults on money: a missing
/// field is 400 (06 SEC-30, SEC-32). No `version` (D-70): holds and extensions bump
/// `orders.version`, and the conditional UPDATE of 4.2 guards status, method, deadline and total.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfirmCashRequest {
    /// Money received.
    pub amount_received: i64,
    /// The total the cashier saw (409 TOTAL_CHANGED, C-13).
    pub expected_total: i64,
    /// Sold-out items acknowledged.
    #[serde(default)]
    pub ack_unavailable_items: bool,
}

/// `200` of confirm-cash, switch-to-cash and the cash part of a counter order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CashConfirmed {
    /// Order.
    pub order_id: OrderId,
    /// `A-023`.
    pub queue_code: String,
    /// 23.
    pub queue_no: i64,
    /// Paid.
    pub paid_at: i64,
    /// Total.
    pub total: i64,
    /// Received.
    pub amount_received: i64,
    /// Change.
    pub change_due: i64,
    /// Absolute `"{POS_PUBLIC_BASE_URL}/r/{token}"`.
    pub receipt_url: String,
    /// Absolute `"{POS_PUBLIC_BASE_URL}/pesanan/{token}"`.
    pub tracking_url: String,
}

/// `201` of `POST /api/staff/bills/{order_id}/recreate` ("Buat Ulang Tagihan", 06 SEC-31).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecreatedBill {
    /// The new bill.
    pub bill: BillDetail,
    /// The total of the expired bill.
    pub previous_total: i64,
    /// The re-priced total differs from `previous_total`.
    pub price_changed: bool,
}

/// `POST /api/staff/bills/{order_id}/cancel`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CancelBillRequest {
    /// Staff note (at most 140 chars).
    pub reason: Option<String>,
}

/// Payment part of a counter order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "method", rename_all = "snake_case", deny_unknown_fields)]
pub enum CounterPayment {
    /// Paid in cash at once.
    Cash {
        /// Money received.
        amount_received: i64,
    },
    /// QRIS shown on the cashier screen.
    Qris,
}

/// `POST /api/staff/orders`: always takeaway, channel `cashier` (D-30); no price fields exist
/// (06 SEC-33). Lines: qty 1..=50, at most 30 lines and 100 portions (`LineLimits::COUNTER`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CounterOrderRequest {
    /// Lines.
    pub lines: Vec<super::LineInput>,
    /// Nickname.
    pub nickname: Option<String>,
    /// Total shown.
    pub expected_total: i64,
    /// Payment.
    pub payment: CounterPayment,
}

/// `201` of `POST /api/staff/orders`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CounterOrderCreated {
    /// The order.
    pub order: StaffOrderView,
    /// Cash result.
    pub cash: Option<CashConfirmed>,
    /// QRIS charge.
    pub qris: Option<QrisView>,
}

/// A counter order on the cashier screen (check, cancel, demo settle).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CounterOrderView {
    /// The order.
    pub order: StaffOrderView,
    /// The live QRIS charge.
    pub qris: Option<QrisView>,
    /// The last charge failure.
    pub payment_error: Option<PaymentErrorView>,
}

/// `POST /api/staff/orders/{id}/switch-to-cash`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwitchToCashRequest {
    /// Money received.
    pub amount_received: i64,
    /// The total the cashier saw.
    pub expected_total: i64,
}

/// Which absolute URL `GET /staff/orders/{order_id}/qr.svg?target=` encodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QrTarget {
    /// `/r/{token}`.
    Receipt,
    /// `/pesanan/{token}`.
    Tracking,
}

/// `GET /api/staff/alerts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaffAlerts {
    /// Server clock.
    pub server_now: i64,
    /// Late or double payments of the last 7 days not yet refunded.
    pub alerts: Vec<StaffAlert>,
}

/// One late or double payment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaffAlert {
    /// Late or double.
    pub kind: AlertKind,
    /// The payment.
    pub payment_id: PaymentId,
    /// The order.
    pub order_id: OrderId,
    /// Queue code, when the order was paid.
    pub queue_code: Option<String>,
    /// Display code of the cash bill, when it had one.
    pub bill_display_code: Option<String>,
    /// Amount.
    pub amount: i64,
    /// When the money arrived.
    pub at: i64,
    /// Gateway reference.
    pub payment_ref: Option<String>,
}

/// One status change as the board shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransitionView {
    /// `order_status_events.id`.
    pub transition_id: i64,
    /// Before.
    pub from: OrderStatus,
    /// After.
    pub to: OrderStatus,
    /// Kind.
    pub kind: TransitionKind,
    /// When.
    pub at: i64,
    /// Actor.
    pub by_name: Option<String>,
    /// Undo allowed until (forward steps only).
    pub undo_until: Option<i64>,
}

/// One order as staff see it (REAL status).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaffOrderView {
    /// Order.
    pub order_id: OrderId,
    /// Token.
    pub public_token: String,
    /// Version.
    pub version: i64,
    /// Queue code.
    pub queue_code: Option<String>,
    /// Bill code.
    pub bill_code: Option<String>,
    /// REAL status (staff see steps immediately).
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
    /// Nickname.
    pub nickname: Option<String>,
    /// Lines.
    pub items: Vec<OrderLine>,
    /// Total.
    pub total: i64,
    /// Quantity.
    pub item_count: i64,
    /// Created.
    pub created_at: i64,
    /// Paid.
    pub paid_at: Option<i64>,
    /// Preparing.
    pub preparing_at: Option<i64>,
    /// Ready.
    pub ready_at: Option<i64>,
    /// Completed.
    pub completed_at: Option<i64>,
    /// Last call.
    pub last_called_at: Option<i64>,
    /// Payment deadline.
    pub payment_expires_at: Option<i64>,
    /// Latest transition.
    pub last_transition: Option<TransitionView>,
}

/// One line of a kitchen ticket: no money fields (06 SEC-58).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KitchenLine {
    /// Name snapshot.
    pub name: String,
    /// Quantity.
    pub qty: i64,
    /// "Level 2", "Dingin".
    pub option_labels: Vec<String>,
    /// Line note.
    pub note: Option<String>,
}

/// A kitchen ticket: the board and the staff stream's kitchen payloads (5.2, 6.4). No money
/// keys, no public token, no bill code (06 SEC-58); the nickname only when
/// `outlets.kitchen_show_nickname = 1` (D-31).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KitchenTicket {
    /// Order.
    pub order_id: OrderId,
    /// `orders.version`.
    pub version: i64,
    /// `A-023`.
    pub queue_code: String,
    /// REAL status.
    pub status: OrderStatus,
    /// Service mode.
    pub service_mode: ServiceMode,
    /// Channel.
    pub channel: Channel,
    /// Table label.
    pub table_label: Option<String>,
    /// Only when `outlets.kitchen_show_nickname = 1`.
    pub nickname: Option<String>,
    /// Lines.
    pub items: Vec<KitchenLine>,
    /// Portions.
    pub item_count: i64,
    /// Paid.
    pub paid_at: i64,
    /// Preparing.
    pub preparing_at: Option<i64>,
    /// Ready.
    pub ready_at: Option<i64>,
    /// Completed.
    pub completed_at: Option<i64>,
    /// Last call.
    pub last_called_at: Option<i64>,
    /// Voided (void banner "BATAL / VOID: STOP MASAK").
    pub voided_at: Option<i64>,
    /// Void reason.
    pub void_reason: Option<String>,
    /// Latest transition.
    pub last_transition: Option<TransitionView>,
}

/// `GET /api/staff/queue`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardSnapshot {
    /// Hub seq.
    pub seq: u64,
    /// Hub boot id.
    pub boot_id: String,
    /// Server clock.
    pub server_now: i64,
    /// Today's business date (new-day reminder).
    pub business_date: String,
    /// SLA thresholds.
    pub sla: SlaThresholds,
    /// Queued, oldest paid first.
    pub queued: Vec<KitchenTicket>,
    /// Preparing, oldest paid first.
    pub preparing: Vec<KitchenTicket>,
    /// Ready, oldest paid first.
    pub ready: Vec<KitchenTicket>,
    /// Completed in the last 30 min, newest first ("Kembalikan").
    pub recently_completed: Vec<KitchenTicket>,
    /// Voided in the last 60 min after reaching the kitchen.
    pub voided: Vec<KitchenTicket>,
    /// Every non-archived item in category order ("Atur Ketersediaan").
    pub availability: Vec<AvailabilityItem>,
    /// Sold out with `availability_changed_at` before today's business date.
    pub habis_since_previous_day: Vec<MenuItemId>,
}

/// One item of the availability drawer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvailabilityItem {
    /// Item.
    pub item_id: MenuItemId,
    /// Name.
    pub name: String,
    /// Category name.
    pub category_name: String,
    /// "Ada" (true) or "Habis".
    pub available: bool,
    /// `availability_changed_at`.
    pub changed_at: i64,
    /// Options of the item's groups.
    pub options: Vec<AvailabilityOption>,
}

/// One option of the availability drawer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvailabilityOption {
    /// Option.
    pub option_id: OptionId,
    /// Group name.
    pub group_name: String,
    /// Name.
    pub name: String,
    /// Available.
    pub available: bool,
}

/// Kitchen SLA thresholds (outlet settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlaThresholds {
    /// Warning after.
    pub warn_minutes: i64,
    /// Critical after.
    pub critical_minutes: i64,
}

/// `POST /api/staff/orders/{id}/transition`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransitionRequest {
    /// Status the device saw.
    pub expected: OrderStatus,
    /// Target status.
    pub to: OrderStatus,
}

/// `200` of transition, undo and announce.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransitionResult {
    /// `false` when the order was already in `to` (another device did it).
    pub applied: bool,
    /// The ticket now.
    pub ticket: KitchenTicket,
}

/// `POST /api/staff/orders/{id}/undo`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UndoRequest {
    /// The step to undo.
    pub transition_id: i64,
}

/// `POST /api/admin/orders/{id}/void`. Every field is optional so a missing PIN is 403
/// STEP_UP_REQUIRED, not 400 (4.7, 7.6).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoidRequest {
    /// 3 to 200 chars.
    #[serde(default)]
    pub reason: Option<String>,
    /// An active owner; needed only when the session is not an owner.
    #[serde(default)]
    pub approver_staff_id: Option<StaffId>,
    /// The approving owner's PIN, checked under the lockout rules.
    #[serde(default)]
    pub step_up_pin: Option<String>,
    /// How the money is returned (`gateway_dashboard` only for QRIS).
    #[serde(default)]
    pub refund: Option<RefundMethod>,
}

/// `200` of a void.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoidResult {
    /// The order now.
    pub order: StaffOrderView,
    /// The refund still to make (`gateway_dashboard`), or the one recorded now.
    pub refund: Option<RefundNeeded>,
}

/// One payment to return ("Perlu Pengembalian Uang", D-20).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefundNeeded {
    /// Payment.
    pub payment_id: PaymentId,
    /// Order.
    pub order_id: OrderId,
    /// Queue code.
    pub queue_code: Option<String>,
    /// Amount.
    pub amount: i64,
    /// QRIS or cash.
    pub method: PaymentMethod,
    /// Voided, late or double.
    pub reason: RefundReason,
    /// When the money arrived (or the void happened).
    pub at: i64,
    /// Gateway reference.
    pub payment_ref: Option<String>,
    /// Pending or refunded.
    pub status: RefundStatus,
    /// How it was returned.
    pub refund_method: Option<RefundMethod>,
    /// When it was marked refunded.
    pub refunded_at: Option<i64>,
    /// Who marked it.
    pub refunded_by_name: Option<String>,
}

/// Why money must be returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefundReason {
    /// A paid order was voided.
    Voided,
    /// Settled after the order was cancelled or expired.
    LatePayment,
    /// Settled after the order was already paid.
    DoublePayment,
}

/// `POST /api/admin/payments/{payment_id}/mark-refunded` (owner only).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkRefundedRequest {
    /// How the money was returned.
    pub method: RefundMethod,
}

/// An active owner of the session outlet (`GET /api/admin/approvers`, D-73).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approver {
    /// Staff id.
    pub staff_id: StaffId,
    /// Display name.
    pub display_name: String,
}

/// `POST /api/staff/menu-items/{id}/availability` and `/options/{id}/availability`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AvailabilityRequest {
    /// "Ada" (true) or "Habis".
    pub available: bool,
}

/// Data of the login page; never staff names (06 SEC-43).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginPageData {
    /// The outlet the form logs into (`?outlet=` or the only active outlet).
    pub outlet: Option<OutletBrief>,
    /// Active outlets, only when several are active.
    pub outlets: Vec<OutletBrief>,
    /// Demo mode only: the demo accounts printed as text (3.9.1).
    pub demo_accounts: Vec<DemoAccount>,
}

/// One demo account shown on the demo login page (empty unless `POS_DEMO`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DemoAccount {
    /// Role label ("Pemilik").
    pub role_label: String,
    /// "Kode staf".
    pub staff_code: String,
    /// Demo PIN.
    pub pin: String,
}
