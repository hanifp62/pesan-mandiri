//! Shared shapes and the customer menu (05 3.7 "shared" and "customer: menu", with the
//! BUILD_SPEC 5.2 additions).

use serde::{Deserialize, Serialize};

use crate::domain::{
    CategoryId, ContextKind, GatewayMode, MenuItemId, OptionGroupId, OptionId, OutletId,
    TableSource,
};

/// Outlet identity every surface shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutletBrief {
    /// Id.
    pub id: OutletId,
    /// Slug.
    pub slug: String,
    /// Display name.
    pub display_name: String,
    /// Logo URL.
    pub logo_url: Option<String>,
    /// Demo outlet (`[Contoh Simulasi]`).
    pub is_demo: bool,
    /// Offset for local times.
    pub utc_offset_minutes: i32,
    /// Configured gateway.
    pub gateway_mode: GatewayMode,
    /// Pickup instruction.
    pub pickup_instruction: String,
    /// `"/privasi?outlet={slug}"` (06 SEC-81).
    pub privacy_url: String,
}

/// One rate line of the totals block (rows exist only when the rate is above 0).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RateLine {
    /// `"Pajak (10%)"` or `"Biaya layanan (5%)"` (3.6).
    pub label: String,
    /// Rate in basis points.
    pub rate_bp: i64,
    /// Amount in rupiah.
    pub amount: i64,
}

/// Honest totals: nothing hidden between subtotal and total.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Totals {
    /// Sum of line totals.
    pub subtotal: i64,
    /// Tax line, only when the rate is above 0.
    pub tax: Option<RateLine>,
    /// Service line, only when the rate is above 0.
    pub service: Option<RateLine>,
    /// Always 0: the honest-total line "Biaya tambahan QRIS Rp0".
    pub qris_fee: i64,
    /// Grand total.
    pub total: i64,
    /// Total quantity.
    pub item_count: i64,
}

/// One chosen option of a line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineOption {
    /// Option id (NULL once the option is gone).
    pub option_id: Option<OptionId>,
    /// Group name ("Level pedas").
    pub group_name: String,
    /// Option name ("Level 2").
    pub option_name: String,
    /// Extra price.
    pub price_delta: i64,
}

/// One order line as every audience sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderLine {
    /// Menu item id (NULL once the item is gone).
    pub item_id: Option<MenuItemId>,
    /// Name snapshot.
    pub name: String,
    /// Quantity.
    pub qty: i64,
    /// Unit price.
    pub unit_price: i64,
    /// Chosen options.
    pub options: Vec<LineOption>,
    /// Short labels: "Level 2", "Dingin".
    pub option_labels: Vec<String>,
    /// Options price per unit.
    pub options_price: i64,
    /// `(unit_price + options_price) * qty`.
    pub line_total: i64,
    /// Line note.
    pub note: Option<String>,
}

/// The customer menu document data (`GET /api/outlets/{slug}/menu`, `/q/{token}`, `/o/{slug}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuSnapshot {
    /// max(updated_at) over the outlet's menu rows, as a string.
    pub menu_version: String,
    /// Render time.
    pub rendered_at: i64,
    /// Server clock (client offset).
    pub server_now: i64,
    /// Hub seq at render time (SSE de-duplication, 6.4).
    pub seq: u64,
    /// Hub boot id.
    pub boot_id: String,
    /// Table or counter context.
    pub context: Option<MenuContext>,
    /// Outlet state.
    pub outlet: OutletPublic,
    /// Categories with items.
    pub categories: Vec<MenuCategory>,
}

/// Where the customer is ordering from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuContext {
    /// Table or counter.
    pub kind: ContextKind,
    /// "Meja 5".
    pub table_label: Option<String>,
    /// Always `qr` for a table context in P0 (D-66).
    pub table_source: Option<TableSource>,
    /// The table QR token (table context only).
    pub table_token: Option<String>,
    /// Table number.
    pub table_number: Option<i64>,
}

/// Public outlet state for the menu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutletPublic {
    /// Identity.
    #[serde(flatten)]
    pub brief: OutletBrief,
    /// Validated brand hex.
    pub brand_action: String,
    /// Open now.
    pub is_open: bool,
    /// Next opening when closed.
    pub next_open_at: Option<i64>,
    /// Weekly hours (empty: always open).
    pub opening_hours: Vec<OpeningHours>,
    /// Ordering paused by staff.
    pub ordering_paused: bool,
    /// Pause end.
    pub paused_until: Option<i64>,
    /// Outlet setting.
    pub qris_enabled: bool,
    /// Setting and gateway configured.
    pub qris_available: bool,
    /// Always true: the cash exit can never be switched off (DESIGN 10).
    pub cash_enabled: bool,
    /// Tax rate.
    pub tax_rate_bp: i64,
    /// Service rate.
    pub service_rate_bp: i64,
    /// Payee name customers should see in their e-wallet (06 SEC-89).
    pub qris_merchant_name: Option<String>,
    /// The nickname field is shown (06 SEC-84).
    pub collect_nickname: bool,
    /// Per-order ceiling in rupiah (06 SEC-08).
    pub max_order_total: i64,
}

/// One opening-hours interval in outlet local time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpeningHours {
    /// 1 = Senin .. 7 = Minggu.
    pub weekday: u8,
    /// `"08:00"`.
    pub open: String,
    /// `"21:00"` (`"24:00"` for midnight).
    pub close: String,
}

/// A category with its items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuCategory {
    /// Id.
    pub id: CategoryId,
    /// Name.
    pub name: String,
    /// Items in display order (sold-out included, `available: false`).
    pub items: Vec<MenuItemPublic>,
}

/// One item on the customer menu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuItemPublic {
    /// Id.
    pub id: MenuItemId,
    /// Name.
    pub name: String,
    /// Description.
    pub description: Option<String>,
    /// Price.
    pub price: i64,
    /// 720 px detail rendition, `"/uploads/<uuid>.jpg"`.
    pub photo_url: Option<String>,
    /// 288 px square rendition for the list (02 4.1 budget).
    pub thumb_url: Option<String>,
    /// Estimated minutes.
    pub prep_minutes: Option<i64>,
    /// "Ada" (true) or "Habis".
    pub available: bool,
    /// Option groups.
    pub option_groups: Vec<OptionGroupPublic>,
}

/// One option group of an item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptionGroupPublic {
    /// Id.
    pub id: OptionGroupId,
    /// Name.
    pub name: String,
    /// Minimum selections.
    pub min_select: i64,
    /// Maximum selections.
    pub max_select: i64,
    /// Options.
    pub options: Vec<OptionPublic>,
}

/// One option.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptionPublic {
    /// Id.
    pub id: OptionId,
    /// Name.
    pub name: String,
    /// Extra price.
    pub price_delta: i64,
    /// Pre-selected.
    pub is_default: bool,
    /// Available.
    pub available: bool,
}
