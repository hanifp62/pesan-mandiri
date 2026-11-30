//! Outlet settings (05 7.4; 06 SEC-42 step-up for QRIS settings, SEC-64 bounds).

use super::admin_menu::require_role;
use super::auth::verify_step_up;
use super::flow::audit_entry;
use super::upload_url;
use super::views::opening_hours;
use crate::api::{
    LoginContext, OpeningHours, OutletSettings, OutletSettingsPatch, PauseRequest, PaymentModeView,
    TvTestResult,
};
use crate::auth::{StaffSession, permission};
use crate::domain::{ActorKind, Role};
use crate::error::{AppError, ErrorCode, FieldError};
use crate::ratelimit::Bucket;
use crate::realtime::DomainEvent;
use crate::repo::{self, NewOpeningHours, OutletRow};
use crate::state::AppState;

const MANAGERS: &[Role] = &[Role::Owner, Role::Manager];

/// Settings keys that change money or the payment flow: an owner PIN is required (06 SEC-42).
const PAYMENT_KEYS: &[&str] = &[
    "qris_enabled",
    "qris_expiry_minutes",
    "qris_merchant_name",
    "cash_bill_expiry_minutes",
    "tax_rate_bp",
    "service_rate_bp",
    "max_order_total",
];

/// 403 STEP_UP_REQUIRED (C-22) for a payment setting.
fn step_up_required() -> AppError {
    AppError::coded(ErrorCode::StepUpRequired)
        .with_details(serde_json::json!({ "Aksi": "Mengubah pengaturan pembayaran" }))
        .for_staff()
}

/// `true` when the request asks to change a payment key of [`PAYMENT_KEYS`] (compared with the
/// stored row before any validation, so the PIN presence is checked first, 4.7).
fn touches_payment_keys(req: &OutletSettingsPatch, o: &OutletRow) -> bool {
    let text_differs = |v: &Option<Option<String>>, current: &Option<String>| {
        v.as_ref().is_some_and(|v| {
            let v = v.as_deref().map(crate::text::normalize_line);
            v.filter(|t| !t.is_empty()) != *current
        })
    };
    req.qris_enabled.is_some_and(|v| v != o.qris_enabled)
        || req
            .qris_expiry_minutes
            .is_some_and(|v| v != o.qris_expiry_minutes)
        || text_differs(&req.qris_merchant_name, &o.qris_merchant_name)
        || req
            .cash_bill_expiry_minutes
            .is_some_and(|v| v != o.cash_bill_expiry_minutes)
        || req.tax_rate_bp.is_some_and(|v| v != o.tax_rate_bp)
        || req.service_rate_bp.is_some_and(|v| v != o.service_rate_bp)
        || req.max_order_total.is_some_and(|v| v != o.max_order_total)
}

fn settings_of(s: &AppState, o: &OutletRow, hours: Vec<OpeningHours>) -> OutletSettings {
    OutletSettings {
        display_name: o.name.clone(),
        address: o.address.clone(),
        utc_offset_minutes: o.utc_offset_minutes,
        ordering_paused: o.ordering_paused,
        ordering_paused_until: o.ordering_paused_until,
        opening_hours: hours,
        qris_enabled: o.qris_enabled,
        qris_expiry_minutes: o.qris_expiry_minutes,
        qris_merchant_name: o.qris_merchant_name.clone(),
        cash_bill_expiry_minutes: o.cash_bill_expiry_minutes,
        tax_rate_bp: o.tax_rate_bp,
        service_rate_bp: o.service_rate_bp,
        queue_prefix_dine_in: o.queue_prefix_dine_in.clone(),
        queue_prefix_takeaway: o.queue_prefix_takeaway.clone(),
        pickup_instruction: o.pickup_instruction.clone(),
        brand_action_color: o.brand_action_color.clone(),
        logo_url: o.logo_path.as_deref().map(upload_url),
        tv_voice_enabled: o.tv_voice_enabled,
        sdg_card_enabled: o.sdg_card_enabled,
        sdg_grams_per_100_sheets: o.sdg_grams_per_100_sheets,
        collect_nickname: o.collect_nickname,
        kitchen_warn_minutes: o.kitchen_warn_minutes,
        kitchen_critical_minutes: o.kitchen_critical_minutes,
        updated_at: o.updated_at,
        privacy_contact: o.privacy_contact.clone(),
        max_order_total: o.max_order_total,
        tv_new_order_chime: o.tv_new_order_chime,
        tv_adaptive_volume: o.tv_adaptive_volume,
        tv_theme: o.tv_theme,
        tv_safe_margin_permille: o.tv_safe_margin_permille,
        tv_reduce_motion: o.tv_reduce_motion,
        tv_ready_ttl_minutes: o.tv_ready_ttl_minutes,
        kitchen_show_nickname: o.kitchen_show_nickname,
        gateway: PaymentModeView {
            kind: s.config.gateway_mode(),
            environment: s.config.payment_environment().map(str::to_owned),
        },
        midtrans_key_hint: s.config.midtrans_key_hint(),
    }
}

/// `GET /api/admin/outlet` (also `/staff/pengaturan`; ManagerOps may read).
pub async fn outlet_settings(s: &AppState, who: &StaffSession) -> Result<OutletSettings, AppError> {
    require_role(who, MANAGERS, permission::SETTINGS_MANAGE)?;
    let mut conn = s.db.read().acquire().await?;
    let outlet = repo::outlets::get_by_id(&mut *conn, &who.outlet_id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::OutletNotFound))?;
    let hours = opening_hours(&mut conn, &outlet.id).await?;
    Ok(settings_of(s, &outlet, hours))
}

fn in_range(
    fields: &mut Vec<FieldError>,
    field: &str,
    v: i64,
    lo: i64,
    hi: i64,
    msg: &str,
) -> bool {
    let ok = (lo..=hi).contains(&v);
    if !ok {
        fields.push(FieldError::new(field, "out_of_range", msg));
    }
    ok
}

fn prefix(fields: &mut Vec<FieldError>, field: &str, raw: &str) -> Option<String> {
    let v = raw.trim().to_ascii_uppercase();
    if v.len() == 1 && v.bytes().all(|b| b.is_ascii_uppercase()) {
        Some(v)
    } else {
        fields.push(FieldError::new(
            field,
            "invalid",
            "Awalan nomor antrean berupa satu huruf A sampai Z.",
        ));
        None
    }
}

fn parse_hours(fields: &mut Vec<FieldError>, hours: &[OpeningHours]) -> Vec<NewOpeningHours> {
    let mut out = Vec::with_capacity(hours.len());
    if hours.len() > 21 {
        fields.push(FieldError::new(
            "opening_hours",
            "too_many",
            "Maksimal 3 rentang jam buka per hari.",
        ));
        return out;
    }
    for (i, h) in hours.iter().enumerate() {
        let open = crate::time::parse_hhmm(&h.open);
        let close = crate::time::parse_hhmm(&h.close);
        match (open, close) {
            (Some(o), Some(c)) if (1..=7).contains(&h.weekday) && o < 1440 && c > o => {
                out.push(NewOpeningHours {
                    weekday: i64::from(h.weekday),
                    open_minute: i64::from(o),
                    close_minute: i64::from(c),
                });
            }
            _ => fields.push(FieldError::new(
                format!("opening_hours[{i}]"),
                "invalid",
                "Jam buka harus format JJ:MM dan jam tutup setelah jam buka.",
            )),
        }
    }
    let mut keys: Vec<(i64, i64)> = out.iter().map(|h| (h.weekday, h.open_minute)).collect();
    keys.sort_unstable();
    keys.dedup();
    if keys.len() != out.len() {
        fields.push(FieldError::new(
            "opening_hours",
            "duplicate",
            "Ada jam buka yang sama dua kali pada hari yang sama.",
        ));
    }
    out
}

/// `PATCH /api/admin/outlet` (OwnerOnly, 4.2): 409 EDIT_CONFLICT when `expected_updated_at`
/// is stale; a change to a payment key (`PAYMENT_KEYS`) needs `step_up_pin` (403
/// STEP_UP_REQUIRED when absent, 06 SEC-42); publishes `OutletChanged`; audits
/// `settings.updated`.
pub async fn patch_outlet_settings(
    s: &AppState,
    who: &StaffSession,
    req: OutletSettingsPatch,
    ctx: LoginContext,
) -> Result<OutletSettings, AppError> {
    if who.role != Role::Owner {
        return Err(AppError::coded(ErrorCode::Forbidden)
            .with_details(serde_json::json!({ "permission": permission::SETTINGS_MANAGE }))
            .for_staff());
    }
    let now = s.now_ms();
    let before = repo::outlets::get_by_id(s.db.read(), &who.outlet_id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::OutletNotFound))?;
    // 4.7: an absent PIN for a payment key is 403 STEP_UP_REQUIRED before any other validation
    let step_up_pin = req.step_up_pin.as_deref().filter(|p| !p.is_empty());
    if touches_payment_keys(&req, &before) && step_up_pin.is_none() {
        return Err(step_up_required());
    }
    let mut row = before.clone();
    let mut fields = Vec::new();
    let mut keys: Vec<&'static str> = Vec::new();
    if let Some(v) = &req.display_name {
        match crate::text::OUTLET_NAME.required("display_name", v) {
            Ok(n) => row.name = n,
            Err(AppError::Validation(mut f)) => fields.append(&mut f),
            Err(e) => return Err(e),
        }
    }
    if let Some(v) = &req.address {
        match crate::text::OUTLET_ADDRESS.optional("address", v.as_deref()) {
            Ok(a) => row.address = a,
            Err(AppError::Validation(mut f)) => fields.append(&mut f),
            Err(e) => return Err(e),
        }
    }
    if let Some(v) = req.utc_offset_minutes
        && in_range(
            &mut fields,
            "utc_offset_minutes",
            i64::from(v),
            -720,
            840,
            "Zona waktu tidak valid.",
        )
    {
        row.utc_offset_minutes = v;
    }
    if let Some(v) = req.ordering_paused {
        row.ordering_paused = v;
        if !v {
            row.ordering_paused_until = None;
        }
    }
    if let Some(v) = req.ordering_paused_until {
        match v {
            Some(t) if t <= now => fields.push(FieldError::new(
                "ordering_paused_until",
                "in_past",
                "Waktu jeda harus di masa depan.",
            )),
            other => row.ordering_paused_until = if row.ordering_paused { other } else { None },
        }
    }
    let hours = req
        .opening_hours
        .as_deref()
        .map(|h| parse_hours(&mut fields, h));
    if let Some(v) = req.qris_enabled {
        row.qris_enabled = v;
    }
    if let Some(v) = req.qris_expiry_minutes
        && in_range(
            &mut fields,
            "qris_expiry_minutes",
            v,
            5,
            30,
            "Batas waktu QRIS 5 sampai 30 menit.",
        )
    {
        row.qris_expiry_minutes = v;
    }
    if let Some(v) = &req.qris_merchant_name {
        match crate::text::QRIS_MERCHANT_NAME.optional("qris_merchant_name", v.as_deref()) {
            Ok(n) => row.qris_merchant_name = n,
            Err(AppError::Validation(mut f)) => fields.append(&mut f),
            Err(e) => return Err(e),
        }
    }
    if let Some(v) = req.cash_bill_expiry_minutes
        && in_range(
            &mut fields,
            "cash_bill_expiry_minutes",
            v,
            10,
            120,
            "Batas waktu tagihan tunai 10 sampai 120 menit.",
        )
    {
        row.cash_bill_expiry_minutes = v;
    }
    if let Some(v) = req.tax_rate_bp
        && in_range(
            &mut fields,
            "tax_rate_bp",
            v,
            0,
            2500,
            "Isi angka 0 sampai 25.",
        )
    {
        row.tax_rate_bp = v;
    }
    if let Some(v) = req.service_rate_bp
        && in_range(
            &mut fields,
            "service_rate_bp",
            v,
            0,
            2500,
            "Isi angka 0 sampai 25.",
        )
    {
        row.service_rate_bp = v;
    }
    if let Some(v) = &req.queue_prefix_dine_in
        && let Some(p) = prefix(&mut fields, "queue_prefix_dine_in", v)
    {
        row.queue_prefix_dine_in = p;
    }
    if let Some(v) = &req.queue_prefix_takeaway
        && let Some(p) = prefix(&mut fields, "queue_prefix_takeaway", v)
    {
        row.queue_prefix_takeaway = p;
    }
    if row.queue_prefix_dine_in == row.queue_prefix_takeaway {
        fields.push(FieldError::new(
            "queue_prefix_takeaway",
            "same_prefix",
            "Awalan makan di tempat dan bungkus harus berbeda.",
        ));
    }
    if let Some(v) = &req.pickup_instruction {
        match crate::text::PICKUP_INSTRUCTION.required("pickup_instruction", v) {
            Ok(p) => row.pickup_instruction = p,
            Err(AppError::Validation(mut f)) => fields.append(&mut f),
            Err(e) => return Err(e),
        }
    }
    if let Some(v) = &req.brand_action_color {
        match crate::text::brand_color(v) {
            Some(c) => row.brand_action_color = c,
            None => fields.push(FieldError::new(
                "brand_action_color",
                "invalid",
                "Warna harus format heksadesimal, contoh #C2410C.",
            )),
        }
    }
    if let Some(v) = &req.logo_url {
        match v.as_deref().map(|u| u.strip_prefix("/uploads/")) {
            None => row.logo_path = None,
            Some(Some(name)) if crate::upload::is_upload_name(name) => {
                row.logo_path = Some(name.to_owned());
            }
            Some(_) => fields.push(FieldError::new(
                "logo_url",
                "invalid",
                "Logo harus foto yang sudah diunggah.",
            )),
        }
    }
    if let Some(v) = req.tv_voice_enabled {
        row.tv_voice_enabled = v;
    }
    if let Some(v) = req.sdg_card_enabled {
        row.sdg_card_enabled = v;
    }
    if let Some(v) = req.sdg_grams_per_100_sheets {
        match v {
            Some(g) if !(1..=5000).contains(&g) => fields.push(FieldError::new(
                "sdg_grams_per_100_sheets",
                "out_of_range",
                "Berat 100 lembar kertas 1 sampai 5000 gram.",
            )),
            other => row.sdg_grams_per_100_sheets = other,
        }
    }
    if let Some(v) = req.collect_nickname {
        row.collect_nickname = v;
    }
    if let Some(v) = &req.privacy_contact {
        match crate::text::PRIVACY_CONTACT.optional("privacy_contact", v.as_deref()) {
            Ok(c) => row.privacy_contact = c,
            Err(AppError::Validation(mut f)) => fields.append(&mut f),
            Err(e) => return Err(e),
        }
    }
    if let Some(v) = req.max_order_total
        && in_range(
            &mut fields,
            "max_order_total",
            v,
            10_000,
            10_000_000,
            "Batas total pesanan Rp10.000 sampai Rp10.000.000.",
        )
    {
        row.max_order_total = v;
    }
    if let Some(v) = req.tv_new_order_chime {
        row.tv_new_order_chime = v;
    }
    if let Some(v) = req.tv_adaptive_volume {
        row.tv_adaptive_volume = v;
    }
    if let Some(v) = req.tv_theme {
        row.tv_theme = v;
    }
    if let Some(v) = req.tv_safe_margin_permille {
        if matches!(v, 0 | 25 | 50) {
            row.tv_safe_margin_permille = v;
        } else {
            fields.push(FieldError::new(
                "tv_safe_margin_permille",
                "invalid",
                "Pilih batas aman layar 0%, 2,5% atau 5%.",
            ));
        }
    }
    if let Some(v) = req.tv_reduce_motion {
        row.tv_reduce_motion = v;
    }
    if let Some(v) = req.tv_ready_ttl_minutes
        && in_range(
            &mut fields,
            "tv_ready_ttl_minutes",
            v,
            5,
            60,
            "Lama nomor tampil 5 sampai 60 menit.",
        )
    {
        row.tv_ready_ttl_minutes = v;
    }
    if let Some(v) = req.kitchen_show_nickname {
        row.kitchen_show_nickname = v;
    }
    if let Some(v) = req.kitchen_warn_minutes
        && in_range(
            &mut fields,
            "kitchen_warn_minutes",
            v,
            1,
            120,
            "Batas peringatan 1 sampai 120 menit.",
        )
    {
        row.kitchen_warn_minutes = v;
    }
    if let Some(v) = req.kitchen_critical_minutes
        && in_range(
            &mut fields,
            "kitchen_critical_minutes",
            v,
            2,
            180,
            "Batas kritis 2 sampai 180 menit.",
        )
    {
        row.kitchen_critical_minutes = v;
    }
    if row.kitchen_critical_minutes <= row.kitchen_warn_minutes {
        fields.push(FieldError::new(
            "kitchen_critical_minutes",
            "order",
            "Batas kritis harus lebih lama dari batas peringatan.",
        ));
    }
    if !fields.is_empty() {
        return Err(AppError::Validation(fields));
    }
    let mut changed_before = serde_json::Map::new();
    let mut changed_after = serde_json::Map::new();
    let mut note = |key: &'static str, b: serde_json::Value, a: serde_json::Value| {
        if b != a {
            keys.push(key);
            changed_before.insert(key.to_owned(), b);
            changed_after.insert(key.to_owned(), a);
        }
    };
    use serde_json::json;
    note("name", json!(before.name), json!(row.name));
    note("address", json!(before.address), json!(row.address));
    note(
        "utc_offset_minutes",
        json!(before.utc_offset_minutes),
        json!(row.utc_offset_minutes),
    );
    note(
        "ordering_paused",
        json!(before.ordering_paused),
        json!(row.ordering_paused),
    );
    note(
        "ordering_paused_until",
        json!(before.ordering_paused_until),
        json!(row.ordering_paused_until),
    );
    note(
        "qris_enabled",
        json!(before.qris_enabled),
        json!(row.qris_enabled),
    );
    note(
        "qris_expiry_minutes",
        json!(before.qris_expiry_minutes),
        json!(row.qris_expiry_minutes),
    );
    note(
        "qris_merchant_name",
        json!(before.qris_merchant_name),
        json!(row.qris_merchant_name),
    );
    note(
        "cash_bill_expiry_minutes",
        json!(before.cash_bill_expiry_minutes),
        json!(row.cash_bill_expiry_minutes),
    );
    note(
        "tax_rate_bp",
        json!(before.tax_rate_bp),
        json!(row.tax_rate_bp),
    );
    note(
        "service_rate_bp",
        json!(before.service_rate_bp),
        json!(row.service_rate_bp),
    );
    note(
        "max_order_total",
        json!(before.max_order_total),
        json!(row.max_order_total),
    );
    note(
        "queue_prefix_dine_in",
        json!(before.queue_prefix_dine_in),
        json!(row.queue_prefix_dine_in),
    );
    note(
        "queue_prefix_takeaway",
        json!(before.queue_prefix_takeaway),
        json!(row.queue_prefix_takeaway),
    );
    note(
        "pickup_instruction",
        json!(before.pickup_instruction),
        json!(row.pickup_instruction),
    );
    note(
        "brand_action_color",
        json!(before.brand_action_color),
        json!(row.brand_action_color),
    );
    note("logo_path", json!(before.logo_path), json!(row.logo_path));
    note(
        "tv_voice_enabled",
        json!(before.tv_voice_enabled),
        json!(row.tv_voice_enabled),
    );
    note(
        "sdg_card_enabled",
        json!(before.sdg_card_enabled),
        json!(row.sdg_card_enabled),
    );
    note(
        "sdg_grams_per_100_sheets",
        json!(before.sdg_grams_per_100_sheets),
        json!(row.sdg_grams_per_100_sheets),
    );
    note(
        "collect_nickname",
        json!(before.collect_nickname),
        json!(row.collect_nickname),
    );
    note(
        "kitchen_warn_minutes",
        json!(before.kitchen_warn_minutes),
        json!(row.kitchen_warn_minutes),
    );
    note(
        "kitchen_critical_minutes",
        json!(before.kitchen_critical_minutes),
        json!(row.kitchen_critical_minutes),
    );
    // the contact is the outlet's own published channel (3.8), not personal data of a customer
    note(
        "privacy_contact",
        json!(before.privacy_contact),
        json!(row.privacy_contact),
    );
    note(
        "tv_new_order_chime",
        json!(before.tv_new_order_chime),
        json!(row.tv_new_order_chime),
    );
    note(
        "tv_adaptive_volume",
        json!(before.tv_adaptive_volume),
        json!(row.tv_adaptive_volume),
    );
    note("tv_theme", json!(before.tv_theme), json!(row.tv_theme));
    note(
        "tv_safe_margin_permille",
        json!(before.tv_safe_margin_permille),
        json!(row.tv_safe_margin_permille),
    );
    note(
        "tv_reduce_motion",
        json!(before.tv_reduce_motion),
        json!(row.tv_reduce_motion),
    );
    note(
        "tv_ready_ttl_minutes",
        json!(before.tv_ready_ttl_minutes),
        json!(row.tv_ready_ttl_minutes),
    );
    note(
        "kitchen_show_nickname",
        json!(before.kitchen_show_nickname),
        json!(row.kitchen_show_nickname),
    );
    if hours.is_some() {
        keys.push("opening_hours");
        changed_after.insert("opening_hours".to_owned(), json!("replaced"));
    }
    if keys.iter().any(|k| PAYMENT_KEYS.contains(k)) {
        let Some(pin) = step_up_pin else {
            return Err(step_up_required());
        };
        verify_step_up(s, who, Some(&who.staff_id), pin, &ctx)
            .await
            .map_err(AppError::for_staff)?;
    }
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let rows = repo::outlets::update_settings(&mut tx, &row, req.expected_updated_at, now).await?;
    if rows != 1 {
        return Err(AppError::coded(ErrorCode::EditConflict).for_staff());
    }
    if let Some(h) = &hours {
        repo::outlets::replace_opening_hours(&mut tx, &row.organization_id, &row.id, h).await?;
    }
    if !keys.is_empty() {
        let mut e = audit_entry(
            &who.organization_id,
            Some(&who.outlet_id),
            now,
            (ActorKind::Staff, Some(&who.staff_id)),
            "settings.updated",
            ("outlet", Some(row.id.to_string())),
        );
        e.before = Some(serde_json::Value::Object(changed_before));
        e.after = Some(serde_json::Value::Object(changed_after));
        repo::audit::append(&mut tx, &e).await?;
    }
    tx.commit().await?;
    if !keys.is_empty() {
        s.hub
            .publish(&row.id, now, DomainEvent::OutletChanged { keys });
    }
    outlet_settings(s, who).await
}

/// `POST /api/admin/outlet/pause` (ManagerOps): "Jeda Pesanan" for 15, 30 or 60 minutes or
/// until resumed; publishes `OutletChanged { keys: ["ordering_paused"] }`.
pub async fn set_ordering_pause(
    s: &AppState,
    who: &StaffSession,
    req: PauseRequest,
) -> Result<OutletSettings, AppError> {
    require_role(who, MANAGERS, permission::SETTINGS_MANAGE)?;
    let now = s.now_ms();
    let until = match (req.paused, req.minutes) {
        (true, Some(m @ (15 | 30 | 60))) => Some(now + m * 60_000),
        (true, None) | (false, _) => None,
        (true, Some(_)) => {
            return Err(AppError::field(
                "minutes",
                "invalid",
                "Pilih jeda 15, 30 atau 60 menit.",
            ));
        }
    };
    let mut tx = s.db.begin_write().await?;
    let mut row = repo::outlets::get_by_id(&mut *tx, &who.outlet_id)
        .await?
        .ok_or_else(|| AppError::coded(ErrorCode::OutletNotFound))?;
    let before_pause = row.clone();
    let expected = row.updated_at;
    row.ordering_paused = req.paused;
    row.ordering_paused_until = until;
    if repo::outlets::update_settings(&mut tx, &row, expected, now).await? != 1 {
        return Err(AppError::coded(ErrorCode::EditConflict).for_staff());
    }
    let mut e = audit_entry(
        &who.organization_id,
        Some(&who.outlet_id),
        now,
        (ActorKind::Staff, Some(&who.staff_id)),
        "settings.ordering_paused",
        ("outlet", Some(row.id.to_string())),
    );
    e.before = Some(serde_json::json!({
        "ordering_paused": crate::services::views::pause_state(&before_pause, now).0,
    }));
    e.after = Some(serde_json::json!({ "ordering_paused": req.paused, "until": until }));
    repo::audit::append(&mut tx, &e).await?;
    tx.commit().await?;
    s.hub.publish(
        &who.outlet_id,
        now,
        DomainEvent::OutletChanged {
            keys: vec!["ordering_paused"],
        },
    );
    outlet_settings(s, who).await
}

/// `POST /api/admin/tv/test-voice` (ManagerOps; `TvTest` bucket, 1 per 10 s): publishes
/// `TvTest`; `delivered_to` is the number of TV streams open for the outlet.
pub async fn tv_test_voice(s: &AppState, who: &StaffSession) -> Result<TvTestResult, AppError> {
    require_role(who, MANAGERS, permission::SETTINGS_MANAGE)?;
    let now = s.now_ms();
    s.limiter
        .check(Bucket::TvTest, who.outlet_id.as_str(), now)
        .map_err(|retry_after_s| AppError::too_many(ErrorCode::RateLimited, retry_after_s))?;
    s.hub.publish(&who.outlet_id, now, DomainEvent::TvTest);
    Ok(TvTestResult {
        delivered_to: s.sse.tv_streams(&who.outlet_id),
    })
}
