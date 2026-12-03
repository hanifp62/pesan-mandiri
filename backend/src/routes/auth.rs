use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::Json;
use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::{random_token, sha256_hex, verify_pin, StaffAuth};
use crate::error::{AppError, AppResult};
use crate::helpers::get_outlet_by_id;
use crate::models::{Outlet, PublicStaffCard, StaffProfile};
use crate::AppState;

#[derive(Deserialize)]
pub struct ProfilesQuery {
    pub outlet_slug: Option<String>,
}

#[derive(Serialize)]
pub struct StaffProfilesResponse {
    pub outlet: Outlet,
    pub profiles: Vec<PublicStaffCard>,
}

/// Public list of active Cashier & Kitchen cards for the fast POS PIN shift picker.
pub async fn list_pin_profiles(
    State(state): State<AppState>,
    Query(q): Query<ProfilesQuery>,
) -> AppResult<Json<StaffProfilesResponse>> {
    let slug = q.outlet_slug.unwrap_or_else(|| state.default_outlet_slug.clone());
    let outlet = sqlx::query_as::<_, Outlet>(
        r#"
        select id, slug, display_name, address, phone, logo_url, brand_color,
               tax_bps, service_bps, accepting_orders, is_demo, utc_offset_minutes
        from public.outlets
        where slug = $1 and is_active = true
        "#,
    )
    .bind(slug)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Outlet tidak ditemukan.".to_string()))?;

    let profiles = sqlx::query_as::<_, PublicStaffCard>(
        r#"
        select id, staff_code, display_name, role
        from public.staff_profiles
        where outlet_id = $1
          and is_active = true
          and role in ('cashier', 'kitchen')
        order by role asc, display_name asc
        "#,
    )
    .bind(outlet.id)
    .fetch_all(&state.db)
    .await?;

    Ok(Json(StaffProfilesResponse { outlet, profiles }))
}

#[derive(Deserialize)]
pub struct PinLoginRequest {
    pub outlet_slug: Option<String>,
    pub staff_code: String,
    pub pin: String,
}

#[derive(Serialize)]
pub struct PinLoginResponse {
    pub session_token: String,
    pub staff: StaffProfile,
    pub outlet: Outlet,
}

pub async fn pin_login(
    State(state): State<AppState>,
    Json(req): Json<PinLoginRequest>,
) -> AppResult<Json<PinLoginResponse>> {
    let pin = req.pin.trim();
    if pin.len() != 6 || !pin.chars().all(|c| c.is_ascii_digit()) {
        return Err(AppError::BadRequest("PIN harus terdiri dari 6 angka.".to_string()));
    }
    let code = req.staff_code.trim().to_ascii_uppercase();
    let slug = req.outlet_slug.unwrap_or_else(|| state.default_outlet_slug.clone());

    let row: Option<(Uuid, Uuid, Option<Uuid>, String, String, String, bool, String)> =
        sqlx::query_as(
            r#"
            select sp.id, sp.outlet_id, sp.auth_user_id, sp.staff_code, sp.display_name,
                   sp.role, sp.is_active, pp.pin_hash
            from public.staff_profiles sp
            join public.outlets o on o.id = sp.outlet_id
            join private.staff_pins pp on pp.staff_id = sp.id
            where o.slug = $1
              and sp.staff_code = $2
              and sp.is_active = true
              and sp.role in ('cashier', 'kitchen')
            "#,
        )
        .bind(&slug)
        .bind(&code)
        .fetch_optional(&state.db)
        .await?;

    let Some((id, outlet_id, auth_user_id, staff_code, display_name, role, is_active, pin_hash)) =
        row
    else {
        return Err(AppError::Unauthorized(
            "Kode staf atau PIN tidak cocok.".to_string(),
        ));
    };

    if !verify_pin(pin, &pin_hash) {
        return Err(AppError::Unauthorized(
            "Kode staf atau PIN tidak cocok.".to_string(),
        ));
    }

    let raw_token = random_token(32);
    let token_hash = sha256_hex(&raw_token);
    let expires_at = Utc::now() + Duration::hours(12);

    sqlx::query(
        r#"
        insert into private.staff_sessions (staff_id, outlet_id, token_hash, expires_at)
        values ($1, $2, $3, $4)
        "#,
    )
    .bind(id)
    .bind(outlet_id)
    .bind(token_hash)
    .bind(expires_at)
    .execute(&state.db)
    .await?;

    let outlet = get_outlet_by_id(&state.db, outlet_id).await?;
    let staff = StaffProfile {
        id,
        outlet_id,
        auth_user_id,
        staff_code,
        display_name,
        role,
        is_active,
    };

    Ok(Json(PinLoginResponse {
        session_token: raw_token,
        staff,
        outlet,
    }))
}

#[derive(Serialize)]
pub struct MeResponse {
    pub staff: StaffProfile,
    pub outlet: Outlet,
    pub auth_mode: &'static str,
}

pub async fn me(State(state): State<AppState>, auth: StaffAuth) -> AppResult<Json<MeResponse>> {
    let outlet = get_outlet_by_id(&state.db, auth.staff.outlet_id).await?;
    Ok(Json(MeResponse {
        staff: auth.staff,
        outlet,
        auth_mode: auth.auth_mode,
    }))
}

pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> AppResult<Json<serde_json::Value>> {
    if let Some(raw_token) = headers
        .get("x-staff-session")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let token_hash = sha256_hex(raw_token);
        sqlx::query("update private.staff_sessions set revoked_at = now() where token_hash = $1")
            .bind(token_hash)
            .execute(&state.db)
            .await?;
    }
    Ok(Json(serde_json::json!({ "ok": true })))
}
