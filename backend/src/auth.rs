use argon2::password_hash::rand_core::OsRng as ArgonOsRng;
use argon2::password_hash::SaltString;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use rand::rngs::OsRng;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::models::StaffProfile;
use crate::AppState;

/// Authenticated staff identity resolved from EITHER:
/// 1. Supabase Auth JWT (`Authorization: Bearer <token>`) -> Admin / Owner email+password login
/// 2. POS Quick-PIN session token (`X-Staff-Session: <token>`) -> Cashier / Kitchen fast shift login
#[derive(Debug, Clone)]
pub struct StaffAuth {
    pub staff: StaffProfile,
    pub auth_mode: &'static str,
}

impl StaffAuth {
    pub fn require_admin(&self) -> AppResult<()> {
        if matches!(self.staff.role.as_str(), "owner" | "manager") {
            Ok(())
        } else {
            Err(AppError::Forbidden(
                "Akses khusus Pemilik atau Manajer.".to_string(),
            ))
        }
    }

    pub fn require_cashier(&self) -> AppResult<()> {
        if matches!(self.staff.role.as_str(), "owner" | "manager" | "cashier") {
            Ok(())
        } else {
            Err(AppError::Forbidden(
                "Akses khusus Kasir, Manajer, atau Pemilik.".to_string(),
            ))
        }
    }
}

#[derive(Deserialize)]
struct SupabaseUser {
    id: Uuid,
    email: Option<String>,
}

impl FromRequestParts<AppState> for StaffAuth {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        // 1. Check Quick-PIN session header first (Cashier / Kitchen)
        if let Some(raw_token) = parts
            .headers
            .get("x-staff-session")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let token_hash = sha256_hex(raw_token);
            let staff = sqlx::query_as::<_, StaffProfile>(
                r#"
                select sp.id, sp.outlet_id, sp.auth_user_id, sp.staff_code, sp.display_name, sp.role, sp.is_active
                from private.staff_sessions ss
                join public.staff_profiles sp on sp.id = ss.staff_id
                where ss.token_hash = $1
                  and ss.revoked_at is null
                  and ss.expires_at > now()
                  and sp.is_active = true
                "#,
            )
            .bind(token_hash)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(|| {
                AppError::Unauthorized("Sesi PIN staf berakhir atau tidak valid. Silakan masuk kembali.".to_string())
            })?;

            return Ok(Self {
                staff,
                auth_mode: "pin",
            });
        }

        // 2. Check Supabase Auth Bearer JWT (Owner / Manager email+password login)
        if let Some(bearer) = parts
            .headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let user = verify_supabase_token(state, bearer).await?;
            let existing = sqlx::query_as::<_, StaffProfile>(
                r#"
                select id, outlet_id, auth_user_id, staff_code, display_name, role, is_active
                from public.staff_profiles
                where auth_user_id = $1 and is_active = true
                "#,
            )
            .bind(user.id)
            .fetch_optional(&state.db)
            .await?;

            if let Some(staff) = existing {
                return Ok(Self {
                    staff,
                    auth_mode: "supabase_jwt",
                });
            }

            // Auto-link the first Supabase Auth account to the unlinked default Owner profile
            let linked = sqlx::query_as::<_, StaffProfile>(
                r#"
                update public.staff_profiles
                set auth_user_id = $1,
                    display_name = coalesce(nullif(display_name, ''), $2)
                where id = (
                  select sp.id
                  from public.staff_profiles sp
                  join public.outlets o on o.id = sp.outlet_id
                  where sp.role = 'owner'
                    and sp.auth_user_id is null
                    and sp.is_active = true
                  order by o.created_at asc
                  limit 1
                )
                returning id, outlet_id, auth_user_id, staff_code, display_name, role, is_active
                "#,
            )
            .bind(user.id)
            .bind(user.email.unwrap_or_else(|| "Pemilik".to_string()))
            .fetch_optional(&state.db)
            .await?;

            if let Some(staff) = linked {
                return Ok(Self {
                    staff,
                    auth_mode: "supabase_jwt",
                });
            }

            return Err(AppError::Forbidden(
                "Akun email ini belum terdaftar sebagai staf aktif di outlet.".to_string(),
            ));
        }

        Err(AppError::Unauthorized(
            "Silakan masuk terlebih dahulu.".to_string(),
        ))
    }
}

async fn verify_supabase_token(state: &AppState, token: &str) -> AppResult<SupabaseUser> {
    let url = format!("{}/auth/v1/user", state.supabase_url.trim_end_matches('/'));
    let res = state
        .http
        .get(&url)
        .header("apikey", &state.supabase_publishable_key)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| AppError::Internal(anyhow::anyhow!("gagal menghubungi Supabase Auth: {e}")))?;

    if !res.status().is_success() {
        return Err(AppError::Unauthorized(
            "Sesi login Admin tidak valid atau sudah berakhir.".to_string(),
        ));
    }

    res.json::<SupabaseUser>()
        .await
        .map_err(|e| AppError::Internal(anyhow::anyhow!("respons Supabase Auth tidak valid: {e}")))
}

pub fn hash_pin(pin: &str) -> AppResult<String> {
    let salt = SaltString::generate(&mut ArgonOsRng);
    let hash = Argon2::default()
        .hash_password(pin.as_bytes(), &salt)
        .map_err(|e| AppError::Internal(anyhow::anyhow!("argon2 hash gagal: {e}")))?;
    Ok(hash.to_string())
}

pub fn verify_pin(pin: &str, encoded_hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(encoded_hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(pin.as_bytes(), &parsed)
        .is_ok()
}

pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn random_token(bytes_len: usize) -> String {
    use rand::RngCore;
    let mut buf = vec![0u8; bytes_len];
    OsRng.fill_bytes(&mut buf);
    hex::encode(buf)
}
