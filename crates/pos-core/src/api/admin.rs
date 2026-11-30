//! Admin shapes: menu, option groups, tables, staff, outlet settings (05 3.7 "admin" with the
//! BUILD_SPEC 5.2 additions).

use serde::{Deserialize, Serialize};

use super::{OpeningHours, OptionPublic, PaymentModeView, double_option};
use crate::domain::{
    CategoryId, MenuItemId, OptionGroupId, OptionId, ReduceMotion, Role, StaffId, TableId, TvTheme,
};

/// Create or update a category.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CategoryInput {
    /// Name (1 to 30 chars, 3.8).
    pub name: String,
    /// Position (default: last).
    pub sort_order: Option<i64>,
}

/// A category in the admin list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryView {
    /// Id.
    pub id: CategoryId,
    /// Name.
    pub name: String,
    /// Position.
    pub sort_order: i64,
    /// Live items.
    pub item_count: i64,
}

/// Full new order of categories or of a category's items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SortInput {
    /// Ids in the new order.
    pub ids: Vec<String>,
}

/// Create a menu item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MenuItemInput {
    /// Category.
    pub category_id: CategoryId,
    /// Name (1 to 60 chars).
    pub name: String,
    /// Description (at most 140 chars, 3.8).
    pub description: Option<String>,
    /// Price (Rp0 to Rp10.000.000).
    pub price: i64,
    /// Estimated minutes.
    pub prep_minutes: Option<i64>,
    /// Position.
    pub sort_order: Option<i64>,
    /// Linked option groups in order.
    #[serde(default)]
    pub option_group_ids: Vec<OptionGroupId>,
}

/// Edit a menu item: absent = unchanged; `null` clears a nullable field.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MenuItemPatch {
    /// Category.
    pub category_id: Option<CategoryId>,
    /// Name.
    pub name: Option<String>,
    /// Description.
    #[serde(default, deserialize_with = "double_option")]
    pub description: Option<Option<String>>,
    /// Price.
    pub price: Option<i64>,
    /// Estimated minutes.
    #[serde(default, deserialize_with = "double_option")]
    pub prep_minutes: Option<Option<i64>>,
    /// Position.
    pub sort_order: Option<i64>,
    /// Linked option groups (full replacement).
    pub option_group_ids: Option<Vec<OptionGroupId>>,
    /// The `updated_at` the client loaded; 409 EDIT_CONFLICT when another session saved first.
    pub expected_updated_at: i64,
}

/// A menu item in the admin screens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuItemAdminView {
    /// Id.
    pub id: MenuItemId,
    /// Category.
    pub category_id: CategoryId,
    /// Name.
    pub name: String,
    /// Description.
    pub description: Option<String>,
    /// Price.
    pub price: i64,
    /// Detail rendition URL.
    pub photo_url: Option<String>,
    /// Thumbnail URL.
    pub thumb_url: Option<String>,
    /// Estimated minutes.
    pub prep_minutes: Option<i64>,
    /// "Ada" or "Habis".
    pub available: bool,
    /// Position.
    pub sort_order: i64,
    /// Linked groups.
    pub option_group_ids: Vec<OptionGroupId>,
    /// Archived.
    pub archived: bool,
    /// Last change.
    pub updated_at: i64,
}

/// Create or replace an option group with its full option list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptionGroupInput {
    /// Name (1 to 30 chars, 3.8).
    pub name: String,
    /// Minimum selections.
    pub min_select: i64,
    /// Maximum selections.
    pub max_select: i64,
    /// Position.
    pub sort_order: Option<i64>,
    /// Options in order (existing ones keep their id).
    pub options: Vec<OptionInput>,
}

/// One option of an [`OptionGroupInput`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptionInput {
    /// Existing option id (absent for a new option).
    pub id: Option<OptionId>,
    /// Name.
    pub name: String,
    /// Extra price.
    pub price_delta: i64,
    /// Pre-selected.
    #[serde(default)]
    pub is_default: bool,
    /// Position.
    pub sort_order: Option<i64>,
}

/// An option group in the admin screens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptionGroupView {
    /// Id.
    pub id: OptionGroupId,
    /// Name.
    pub name: String,
    /// Minimum selections.
    pub min_select: i64,
    /// Maximum selections.
    pub max_select: i64,
    /// Position.
    pub sort_order: i64,
    /// Options.
    pub options: Vec<OptionPublic>,
    /// Items using it.
    pub used_by_item_count: i64,
}

/// Create a table (`POST /api/admin/tables`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableInput {
    /// Number (1 to 999).
    pub number: i64,
    /// Label, 1 to 20 chars (default "Meja {number}").
    pub label: Option<String>,
}

/// Bulk add (`POST /api/admin/tables/bulk`): numbers `from..=to`, at most 50 per call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableRangeInput {
    /// First number.
    pub from: i64,
    /// Last number.
    pub to: i64,
}

/// `PATCH /api/admin/tables/{id}`: the number never changes.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TablePatch {
    /// Label (1 to 20 chars).
    #[serde(default)]
    pub label: Option<String>,
    /// Active.
    #[serde(default)]
    pub is_active: Option<bool>,
}

/// A table with its QR URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableView {
    /// Id.
    pub id: TableId,
    /// Number.
    pub number: i64,
    /// Label.
    pub label: String,
    /// `"{POS_PUBLIC_BASE_URL}/q/{token}"`.
    pub qr_url: String,
    /// `"/staff/meja/{id}/qr.svg"`.
    pub qr_svg_url: String,
    /// Active.
    pub is_active: bool,
    /// When the current QR was issued.
    pub rotated_at: i64,
}

/// Create a staff member (owner; managers only cashier and kitchen accounts, 06 SEC-64).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaffInput {
    /// Display name.
    pub display_name: String,
    /// "Kode staf".
    pub staff_code: String,
    /// Role.
    pub role: Role,
    /// Initial PIN (weak PINs rejected).
    pub pin: String,
    /// Required to grant owner or manager.
    pub step_up_pin: Option<String>,
}

/// Edit a staff member (owner; managers only cashier and kitchen accounts, 06 SEC-64).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaffPatch {
    /// Display name.
    pub display_name: Option<String>,
    /// "Kode staf".
    pub staff_code: Option<String>,
    /// Role (granting owner or manager needs `step_up_pin`).
    pub role: Option<Role>,
    /// Active.
    pub is_active: Option<bool>,
    /// Owner PIN for privilege changes.
    pub step_up_pin: Option<String>,
}

/// `POST /api/admin/staff/{id}/reset-pin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinResetRequest {
    /// New PIN.
    pub new_pin: String,
}

/// A staff member in the owner's settings page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaffView {
    /// Id.
    pub id: StaffId,
    /// Display name.
    pub display_name: String,
    /// "Kode staf".
    pub staff_code: String,
    /// Role.
    pub role: Role,
    /// Active.
    pub is_active: bool,
    /// Locked on some device until (latest lock).
    pub locked_until: Option<i64>,
    /// Last login.
    pub last_login_at: Option<i64>,
}

/// Outlet settings (`GET /api/admin/outlet`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutletSettings {
    /// Display name.
    pub display_name: String,
    /// Address.
    pub address: Option<String>,
    /// Offset.
    pub utc_offset_minutes: i32,
    /// Paused.
    pub ordering_paused: bool,
    /// Pause end.
    pub ordering_paused_until: Option<i64>,
    /// Weekly hours.
    pub opening_hours: Vec<OpeningHours>,
    /// QRIS offered.
    pub qris_enabled: bool,
    /// QRIS validity.
    pub qris_expiry_minutes: i64,
    /// Payee name.
    pub qris_merchant_name: Option<String>,
    /// Cash bill validity.
    pub cash_bill_expiry_minutes: i64,
    /// Tax rate.
    pub tax_rate_bp: i64,
    /// Service rate.
    pub service_rate_bp: i64,
    /// Dine-in prefix.
    pub queue_prefix_dine_in: String,
    /// Takeaway prefix.
    pub queue_prefix_takeaway: String,
    /// Pickup instruction.
    pub pickup_instruction: String,
    /// Brand color.
    pub brand_action_color: String,
    /// Logo URL.
    pub logo_url: Option<String>,
    /// TV voice.
    pub tv_voice_enabled: bool,
    /// SDG card.
    pub sdg_card_enabled: bool,
    /// Measured grams per 100 slips.
    pub sdg_grams_per_100_sheets: Option<i64>,
    /// Nickname field shown.
    pub collect_nickname: bool,
    /// Kitchen warning threshold.
    pub kitchen_warn_minutes: i64,
    /// Kitchen critical threshold.
    pub kitchen_critical_minutes: i64,
    /// Optimistic lock token.
    pub updated_at: i64,
    /// Contact for privacy requests on `/privasi` (06 SEC-86).
    pub privacy_contact: Option<String>,
    /// Per-order ceiling in rupiah.
    pub max_order_total: i64,
    /// TV chime for a new paid order.
    pub tv_new_order_chime: bool,
    /// TV volume follows the hour.
    pub tv_adaptive_volume: bool,
    /// TV theme.
    pub tv_theme: TvTheme,
    /// TV safe margin in permille (0, 25, 50).
    pub tv_safe_margin_permille: i64,
    /// TV motion preference.
    pub tv_reduce_motion: ReduceMotion,
    /// Minutes a ready number stays on the TV (5 to 60).
    pub tv_ready_ttl_minutes: i64,
    /// Nickname on kitchen tickets (D-31).
    pub kitchen_show_nickname: bool,
    /// Configured gateway (never the key).
    pub gateway: PaymentModeView,
    /// The last 4 characters of `MIDTRANS_SERVER_KEY` only (06 SEC-26).
    pub midtrans_key_hint: Option<String>,
}

/// `PATCH /api/admin/outlet` (owner only): every editable field of [`OutletSettings`], each
/// optional (`Option<Option<_>>` for nullable ones), plus the optimistic lock and the step-up
/// PIN required when a payment key changes (`qris_enabled`, `qris_expiry_minutes`,
/// `qris_merchant_name`, `cash_bill_expiry_minutes`, `tax_rate_bp`, `service_rate_bp`,
/// `max_order_total`; 06 SEC-42).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutletSettingsPatch {
    /// Display name.
    pub display_name: Option<String>,
    /// Address.
    #[serde(default, deserialize_with = "double_option")]
    pub address: Option<Option<String>>,
    /// Offset.
    pub utc_offset_minutes: Option<i32>,
    /// Paused.
    pub ordering_paused: Option<bool>,
    /// Pause end.
    #[serde(default, deserialize_with = "double_option")]
    pub ordering_paused_until: Option<Option<i64>>,
    /// Weekly hours (full replacement).
    pub opening_hours: Option<Vec<OpeningHours>>,
    /// QRIS offered (owner step-up).
    pub qris_enabled: Option<bool>,
    /// QRIS validity (owner step-up).
    pub qris_expiry_minutes: Option<i64>,
    /// Payee name (owner step-up).
    #[serde(default, deserialize_with = "double_option")]
    pub qris_merchant_name: Option<Option<String>>,
    /// Cash bill validity.
    pub cash_bill_expiry_minutes: Option<i64>,
    /// Tax rate.
    pub tax_rate_bp: Option<i64>,
    /// Service rate.
    pub service_rate_bp: Option<i64>,
    /// Dine-in prefix.
    pub queue_prefix_dine_in: Option<String>,
    /// Takeaway prefix.
    pub queue_prefix_takeaway: Option<String>,
    /// Pickup instruction.
    pub pickup_instruction: Option<String>,
    /// Brand color.
    pub brand_action_color: Option<String>,
    /// Logo (`null` removes it).
    #[serde(default, deserialize_with = "double_option")]
    pub logo_url: Option<Option<String>>,
    /// TV voice.
    pub tv_voice_enabled: Option<bool>,
    /// SDG card.
    pub sdg_card_enabled: Option<bool>,
    /// Measured grams.
    #[serde(default, deserialize_with = "double_option")]
    pub sdg_grams_per_100_sheets: Option<Option<i64>>,
    /// Nickname field shown.
    pub collect_nickname: Option<bool>,
    /// Kitchen warning threshold.
    pub kitchen_warn_minutes: Option<i64>,
    /// Kitchen critical threshold.
    pub kitchen_critical_minutes: Option<i64>,
    /// Privacy contact (`null` clears it).
    #[serde(default, deserialize_with = "double_option")]
    pub privacy_contact: Option<Option<String>>,
    /// Per-order ceiling (owner step-up).
    pub max_order_total: Option<i64>,
    /// TV chime for a new paid order.
    pub tv_new_order_chime: Option<bool>,
    /// TV adaptive volume.
    pub tv_adaptive_volume: Option<bool>,
    /// TV theme.
    pub tv_theme: Option<TvTheme>,
    /// TV safe margin in permille.
    pub tv_safe_margin_permille: Option<i64>,
    /// TV motion preference.
    pub tv_reduce_motion: Option<ReduceMotion>,
    /// Minutes a ready number stays on the TV.
    pub tv_ready_ttl_minutes: Option<i64>,
    /// Nickname on kitchen tickets.
    pub kitchen_show_nickname: Option<bool>,
    /// The `updated_at` the client loaded; 409 EDIT_CONFLICT when another session saved first.
    pub expected_updated_at: i64,
    /// Owner PIN, required when a payment key changes (403 STEP_UP_REQUIRED when absent).
    pub step_up_pin: Option<String>,
}

/// `POST /api/admin/outlet/pause` (owner or manager).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PauseRequest {
    /// Pause (true) or resume.
    pub paused: bool,
    /// 15, 30 or 60; `null` pauses until resumed.
    #[serde(default)]
    pub minutes: Option<i64>,
}

/// `200` of `POST /api/admin/tv/test-voice`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TvTestResult {
    /// TV streams open for the outlet when the test was published (`SseLimits::tv_streams`).
    pub delivered_to: i64,
}
