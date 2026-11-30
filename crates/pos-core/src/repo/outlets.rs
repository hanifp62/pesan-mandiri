//! `organizations`, `outlets`, `outlet_opening_hours`.

use sqlx::{SqliteConnection, SqliteExecutor};

use crate::domain::{OrganizationId, OutletId, ReduceMotion, TvTheme};

/// `organizations` row.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct OrganizationRow {
    /// Id.
    pub id: OrganizationId,
    /// Name (1 to 120 chars).
    pub name: String,
    /// Created (ms).
    pub created_at: i64,
    /// Updated (ms).
    pub updated_at: i64,
}

/// `outlets` row (DDL order).
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct OutletRow {
    /// Id.
    pub id: OutletId,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// URL slug (`/o/{slug}`, `/tv/{slug}`).
    pub slug: String,
    /// Display name.
    pub name: String,
    /// Address.
    pub address: Option<String>,
    /// Outlet contact for privacy requests on `/privasi` (06 SEC-86; 3 to 120 chars).
    pub privacy_contact: Option<String>,
    /// Minutes east of UTC (420 = WIB).
    pub utc_offset_minutes: i32,
    /// Active outlet.
    pub is_active: bool,
    /// Demo outlet (`[Contoh Simulasi]` labels).
    pub is_demo: bool,
    /// Ordering paused by staff.
    pub ordering_paused: bool,
    /// NULL with `ordering_paused` means paused until staff resumes.
    pub ordering_paused_until: Option<i64>,
    /// QRIS offered.
    pub qris_enabled: bool,
    /// QRIS validity (5 to 30 min).
    pub qris_expiry_minutes: i64,
    /// Payee name customers see in their e-wallet.
    pub qris_merchant_name: Option<String>,
    /// Cash bill validity (10 to 120 min).
    pub cash_bill_expiry_minutes: i64,
    /// PB1 rate in basis points.
    pub tax_rate_bp: i64,
    /// Service charge rate in basis points.
    pub service_rate_bp: i64,
    /// Per-order ceiling in rupiah (06 SEC-08; Rp10.000 to Rp10.000.000, default Rp5.000.000).
    pub max_order_total: i64,
    /// Queue prefix for dine-in (`A`).
    pub queue_prefix_dine_in: String,
    /// Queue prefix for takeaway (`Q`).
    pub queue_prefix_takeaway: String,
    /// Pickup instruction shown after payment.
    pub pickup_instruction: String,
    /// Brand action color `#RRGGBB`.
    pub brand_action_color: String,
    /// Logo file name.
    pub logo_path: Option<String>,
    /// TV speaks calls.
    pub tv_voice_enabled: bool,
    /// TV plays the soft chime for a new paid order (04 5.2 S1).
    pub tv_new_order_chime: bool,
    /// TV adapts its volume to the hour (04 5.6).
    pub tv_adaptive_volume: bool,
    /// TV theme.
    pub tv_theme: TvTheme,
    /// Overscan safe margin in permille of the stage width: 0, 25 or 50.
    pub tv_safe_margin_permille: i64,
    /// TV motion preference.
    pub tv_reduce_motion: ReduceMotion,
    /// Minutes a ready number stays on the TV after `ready_at` (5 to 60, default 15; D-43).
    pub tv_ready_ttl_minutes: i64,
    /// SDG impact card on the report.
    pub sdg_card_enabled: bool,
    /// Measured grams per 100 paper slips.
    pub sdg_grams_per_100_sheets: Option<i64>,
    /// Nickname field shown (06 SEC-84).
    pub collect_nickname: bool,
    /// Kitchen warning threshold (min).
    pub kitchen_warn_minutes: i64,
    /// Kitchen critical threshold (min).
    pub kitchen_critical_minutes: i64,
    /// Nickname printed on kitchen tickets (default off; 06 SEC-58, Decision D-31).
    pub kitchen_show_nickname: bool,
    /// Created (ms).
    pub created_at: i64,
    /// Updated (ms); also the settings optimistic-lock token.
    pub updated_at: i64,
}

macro_rules! outlet_select {
    ($tail:literal) => {
        concat!(
            "SELECT id, organization_id, slug, name, address, privacy_contact, utc_offset_minutes,
                    is_active, is_demo, ordering_paused, ordering_paused_until, qris_enabled,
                    qris_expiry_minutes, qris_merchant_name, cash_bill_expiry_minutes, tax_rate_bp,
                    service_rate_bp, max_order_total, queue_prefix_dine_in, queue_prefix_takeaway,
                    pickup_instruction, brand_action_color, logo_path, tv_voice_enabled,
                    tv_new_order_chime, tv_adaptive_volume, tv_theme, tv_safe_margin_permille,
                    tv_reduce_motion, tv_ready_ttl_minutes, sdg_card_enabled, sdg_grams_per_100_sheets,
                    collect_nickname, kitchen_warn_minutes, kitchen_critical_minutes,
                    kitchen_show_nickname, created_at, updated_at
             FROM outlets ",
            $tail
        )
    };
}

/// `outlet_opening_hours` row.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct OpeningHoursRow {
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// ISO weekday, 1 = Senin .. 7 = Minggu.
    pub weekday: i64,
    /// Opening minute of the day (0 to 1439).
    pub open_minute: i64,
    /// Closing minute (1 to 1440, after `open_minute`).
    pub close_minute: i64,
}

/// One opening-hours interval to store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewOpeningHours {
    /// ISO weekday.
    pub weekday: i64,
    /// Opening minute.
    pub open_minute: i64,
    /// Closing minute.
    pub close_minute: i64,
}

/// Values for a new outlet; the other columns take their DDL defaults.
#[derive(Debug, Clone)]
pub struct NewOutlet {
    /// Id.
    pub id: OutletId,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Slug.
    pub slug: String,
    /// Name.
    pub name: String,
    /// Demo flag.
    pub is_demo: bool,
    /// Offset (420 = WIB).
    pub utc_offset_minutes: i32,
    /// Payee name for QRIS.
    pub qris_merchant_name: Option<String>,
    /// Privacy contact shown on `/privasi`.
    pub privacy_contact: Option<String>,
    /// SDG impact card on the report.
    pub sdg_card_enabled: bool,
    /// Created and updated (ms).
    pub now: i64,
}

/// Inserts an organization.
pub async fn insert_organization<'e, E: SqliteExecutor<'e>>(
    exec: E,
    org: &OrganizationRow,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO organizations (id, name, created_at, updated_at) VALUES (?1, ?2, ?3, ?4)",
    )
    .bind(&org.id)
    .bind(&org.name)
    .bind(org.created_at)
    .bind(org.updated_at)
    .execute(exec)
    .await?;
    Ok(())
}

/// Number of organizations (0 means first start).
pub async fn count_organizations<'e, E: SqliteExecutor<'e>>(exec: E) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT count(*) FROM organizations")
        .fetch_one(exec)
        .await
}

/// Inserts an outlet with DDL defaults for every setting not in [`NewOutlet`].
pub async fn insert_outlet<'e, E: SqliteExecutor<'e>>(exec: E, o: &NewOutlet) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO outlets (id, organization_id, slug, name, is_demo, utc_offset_minutes,
                              qris_merchant_name, privacy_contact, sdg_card_enabled, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
    )
    .bind(&o.id)
    .bind(&o.organization_id)
    .bind(&o.slug)
    .bind(&o.name)
    .bind(o.is_demo)
    .bind(o.utc_offset_minutes)
    .bind(&o.qris_merchant_name)
    .bind(&o.privacy_contact)
    .bind(o.sdg_card_enabled)
    .bind(o.now)
    .execute(exec)
    .await?;
    Ok(())
}

/// Outlet by slug (active or not; services decide).
pub async fn get_by_slug<'e, E: SqliteExecutor<'e>>(
    exec: E,
    slug: &str,
) -> sqlx::Result<Option<OutletRow>> {
    sqlx::query_as(outlet_select!("WHERE slug = ?1"))
        .bind(slug)
        .fetch_optional(exec)
        .await
}

/// Outlet by id.
pub async fn get_by_id<'e, E: SqliteExecutor<'e>>(
    exec: E,
    id: &OutletId,
) -> sqlx::Result<Option<OutletRow>> {
    sqlx::query_as(outlet_select!("WHERE id = ?1"))
        .bind(id)
        .fetch_optional(exec)
        .await
}

/// Active outlets, non-demo outlets first, then by name (landing page, default login outlet).
pub async fn list_active<'e, E: SqliteExecutor<'e>>(exec: E) -> sqlx::Result<Vec<OutletRow>> {
    sqlx::query_as(outlet_select!(
        "WHERE is_active = 1 ORDER BY is_demo, name, slug"
    ))
    .fetch_all(exec)
    .await
}

/// Every outlet, active or not (jobs that work per outlet: PII purge, day rollover).
pub async fn list_all<'e, E: SqliteExecutor<'e>>(exec: E) -> sqlx::Result<Vec<OutletRow>> {
    sqlx::query_as(outlet_select!("ORDER BY created_at, id"))
        .fetch_all(exec)
        .await
}

/// Opening hours of an outlet, by weekday then opening minute.
pub async fn opening_hours<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
) -> sqlx::Result<Vec<OpeningHoursRow>> {
    sqlx::query_as(
        "SELECT organization_id, outlet_id, weekday, open_minute, close_minute
         FROM outlet_opening_hours WHERE outlet_id = ?1 ORDER BY weekday, open_minute",
    )
    .bind(outlet)
    .fetch_all(exec)
    .await
}

/// Replaces every opening-hours row of an outlet (inside the caller's transaction).
pub async fn replace_opening_hours(
    conn: &mut SqliteConnection,
    organization_id: &OrganizationId,
    outlet: &OutletId,
    hours: &[NewOpeningHours],
) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM outlet_opening_hours WHERE outlet_id = ?1")
        .bind(outlet)
        .execute(&mut *conn)
        .await?;
    for h in hours {
        sqlx::query(
            "INSERT INTO outlet_opening_hours (organization_id, outlet_id, weekday, open_minute, close_minute)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )
        .bind(organization_id)
        .bind(outlet)
        .bind(h.weekday)
        .bind(h.open_minute)
        .bind(h.close_minute)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Writes the outlet settings from a full, already validated row (`updated_at` set to `now`)
/// only when the stored `updated_at` still equals `expected_updated_at` (optimistic lock;
/// 0 rows means EDIT_CONFLICT).
pub async fn update_settings(
    conn: &mut SqliteConnection,
    row: &OutletRow,
    expected_updated_at: i64,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE outlets SET name = ?3, address = ?4, utc_offset_minutes = ?5, ordering_paused = ?6,
                ordering_paused_until = ?7, qris_enabled = ?8, qris_expiry_minutes = ?9,
                qris_merchant_name = ?10, cash_bill_expiry_minutes = ?11, tax_rate_bp = ?12,
                service_rate_bp = ?13, queue_prefix_dine_in = ?14, queue_prefix_takeaway = ?15,
                pickup_instruction = ?16, brand_action_color = ?17, logo_path = ?18,
                tv_voice_enabled = ?19, sdg_card_enabled = ?20, sdg_grams_per_100_sheets = ?21,
                collect_nickname = ?22, kitchen_warn_minutes = ?23, kitchen_critical_minutes = ?24,
                updated_at = ?25, privacy_contact = ?26, max_order_total = ?27,
                tv_new_order_chime = ?28, tv_adaptive_volume = ?29, tv_theme = ?30,
                tv_safe_margin_permille = ?31, tv_reduce_motion = ?32, tv_ready_ttl_minutes = ?33,
                kitchen_show_nickname = ?34
         WHERE id = ?1 AND updated_at = ?2",
    )
    .bind(&row.id)
    .bind(expected_updated_at)
    .bind(&row.name)
    .bind(&row.address)
    .bind(row.utc_offset_minutes)
    .bind(row.ordering_paused)
    .bind(row.ordering_paused_until)
    .bind(row.qris_enabled)
    .bind(row.qris_expiry_minutes)
    .bind(&row.qris_merchant_name)
    .bind(row.cash_bill_expiry_minutes)
    .bind(row.tax_rate_bp)
    .bind(row.service_rate_bp)
    .bind(&row.queue_prefix_dine_in)
    .bind(&row.queue_prefix_takeaway)
    .bind(&row.pickup_instruction)
    .bind(&row.brand_action_color)
    .bind(&row.logo_path)
    .bind(row.tv_voice_enabled)
    .bind(row.sdg_card_enabled)
    .bind(row.sdg_grams_per_100_sheets)
    .bind(row.collect_nickname)
    .bind(row.kitchen_warn_minutes)
    .bind(row.kitchen_critical_minutes)
    .bind(now)
    .bind(&row.privacy_contact)
    .bind(row.max_order_total)
    .bind(row.tv_new_order_chime)
    .bind(row.tv_adaptive_volume)
    .bind(row.tv_theme)
    .bind(row.tv_safe_margin_permille)
    .bind(row.tv_reduce_motion)
    .bind(row.tv_ready_ttl_minutes)
    .bind(row.kitchen_show_nickname)
    .execute(conn)
    .await?;
    Ok(res.rows_affected())
}

/// The organization id when exactly one organization exists (audit rows of events that
/// belong to no outlet, such as a notification for an unknown attempt).
pub async fn only_organization_id<'e, E: SqliteExecutor<'e>>(
    exec: E,
) -> sqlx::Result<Option<OrganizationId>> {
    sqlx::query_scalar(
        "SELECT id FROM organizations WHERE (SELECT count(*) FROM organizations) = 1 LIMIT 1",
    )
    .fetch_optional(exec)
    .await
}
