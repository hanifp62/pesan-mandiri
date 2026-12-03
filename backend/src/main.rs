mod auth;
mod error;
mod helpers;
mod models;
mod routes;

use std::net::SocketAddr;
use std::time::Duration;

use axum::http::{HeaderValue, Method};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use tokio::sync::broadcast;
use tower_http::cors::{Any, CorsLayer};
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;
use uuid::Uuid;

use crate::auth::hash_pin;
use crate::models::RealtimeEvent;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub http: reqwest::Client,
    pub supabase_url: String,
    pub supabase_publishable_key: String,
    pub default_outlet_slug: String,
    pub events: broadcast::Sender<RealtimeEvent>,
}

impl AppState {
    pub fn publish(&self, ev: RealtimeEvent) {
        let _ = self.events.send(ev);
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("info,websitepos_backend=debug")),
        )
        .init();

    let database_url = std::env::var("DATABASE_URL")
        .expect("DATABASE_URL wajib diisi di backend/.env (Supabase PostgreSQL)");
    let supabase_url = std::env::var("SUPABASE_URL")
        .unwrap_or_else(|_| "https://lkzdszuhfvxfcyryzojv.supabase.co".to_string());
    let supabase_publishable_key = std::env::var("SUPABASE_PUBLISHABLE_KEY")
        .unwrap_or_else(|_| "sb_publishable_pRyLZUriGaCSyJbim40r-w_JPCrKQBf".to_string());
    let default_outlet_slug =
        std::env::var("DEFAULT_OUTLET_SLUG").unwrap_or_else(|_| "demo".to_string());
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8080);

    tracing::info!("menghubungkan ke Supabase PostgreSQL...");
    let db = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(15))
        .connect(&database_url)
        .await?;

    seed_default_demo_pins(&db).await?;

    let (events, _) = broadcast::channel::<RealtimeEvent>(256);
    let state = AppState {
        db,
        http: reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()?,
        supabase_url,
        supabase_publishable_key,
        default_outlet_slug,
        events,
    };

    let cors = build_cors();

    let app = Router::new()
        .route("/api/health", get(health))
        // Auth (Hybrid: Admin Supabase Email+Password JWT & Kasir/Dapur Quick-PIN)
        .route("/api/staff/profiles", get(routes::auth::list_pin_profiles))
        .route("/api/auth/pin-login", post(routes::auth::pin_login))
        .route("/api/auth/me", get(routes::auth::me))
        .route("/api/auth/logout", post(routes::auth::logout))
        // Public Storefront (QR Meja / Konter — Tanpa Login) & Monitor TV Light Mode
        .route("/api/public/table/{qr_token}", get(routes::public::get_table_menu))
        .route("/api/public/outlet/{slug}", get(routes::public::get_counter_menu))
        .route("/api/public/orders", post(routes::public::create_public_order))
        .route("/api/public/orders/{tracking_token}", get(routes::public::get_public_order))
        .route(
            "/api/public/orders/{tracking_token}/simulate-qris",
            post(routes::public::simulate_qris_paid),
        )
        .route("/api/public/tv/{slug}", get(routes::public::get_tv_board))
        .route("/api/events/stream", get(routes::public::sse_events))
        // Kasir
        .route("/api/cashier/pending-bills", get(routes::cashier::pending_bills))
        .route("/api/cashier/lookup/{bill_code}", get(routes::cashier::lookup_bill))
        .route(
            "/api/cashier/orders/{id}/confirm-cash",
            post(routes::cashier::confirm_cash),
        )
        .route(
            "/api/cashier/counter-order",
            post(routes::cashier::create_counter_order),
        )
        // Dapur (KDS)
        .route("/api/kitchen/board", get(routes::kitchen::get_board))
        .route(
            "/api/kitchen/orders/{id}/status",
            post(routes::kitchen::transition_status),
        )
        .route(
            "/api/kitchen/menu/{id}/availability",
            patch(routes::kitchen::toggle_availability),
        )
        // Admin / Pemilik
        .route("/api/admin/catalog", get(routes::admin::get_catalog))
        .route("/api/admin/categories", post(routes::admin::create_category))
        .route("/api/admin/menu", post(routes::admin::create_menu_item))
        .route("/api/admin/menu/{id}", patch(routes::admin::update_menu_item))
        .route("/api/admin/tables", get(routes::admin::list_tables))
        .route("/api/admin/tables/bulk", post(routes::admin::bulk_create_tables))
        .route(
            "/api/admin/tables/{id}/regenerate-qr",
            post(routes::admin::regenerate_table_qr),
        )
        .route("/api/admin/tables/{id}", patch(routes::admin::toggle_table))
        .route(
            "/api/admin/staff",
            get(routes::admin::list_staff).post(routes::admin::create_staff),
        )
        .route("/api/admin/staff/{id}/pin", post(routes::admin::reset_staff_pin))
        .route("/api/admin/reports/daily", get(routes::admin::daily_report))
        .route("/api/admin/orders/{id}/void", post(routes::admin::void_order))
        .route(
            "/api/admin/settings",
            get(routes::admin::get_settings).patch(routes::admin::update_settings),
        )
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    tracing::info!(%addr, "WebsitePos Rust API berjalan (terhubung ke Supabase PostgreSQL)");
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "status": "ok",
        "backend": "rust-axum",
        "database": "supabase-postgresql"
    }))
}

fn build_cors() -> CorsLayer {
    let raw = std::env::var("CORS_ORIGINS").unwrap_or_default();
    let origins: Vec<HeaderValue> = raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter_map(|s| HeaderValue::from_str(s).ok())
        .collect();

    let base = CorsLayer::new()
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PATCH,
            Method::PUT,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers(Any);

    if origins.is_empty() {
        base.allow_origin(Any)
    } else {
        base.allow_origin(origins)
    }
}

/// Seeds Argon2id hashes for default demo Kasir (`222222`) & Dapur (`333333`) profiles if absent.
async fn seed_default_demo_pins(db: &PgPool) -> anyhow::Result<()> {
    let rows: Vec<(Uuid, String, String)> = sqlx::query_as(
        r#"
        select sp.id, sp.staff_code, sp.role
        from public.staff_profiles sp
        join public.outlets o on o.id = sp.outlet_id
        left join private.staff_pins pp on pp.staff_id = sp.id
        where o.is_demo = true
          and sp.role in ('cashier', 'kitchen')
          and pp.staff_id is null
        "#,
    )
    .fetch_all(db)
    .await?;

    for (staff_id, code, role) in rows {
        let default_pin = if role == "cashier" { "222222" } else { "333333" };
        let hashed = hash_pin(default_pin)?;
        sqlx::query(
            "insert into private.staff_pins (staff_id, pin_hash) values ($1, $2) on conflict do nothing",
        )
        .bind(staff_id)
        .bind(hashed)
        .execute(db)
        .await?;
        tracing::info!(staff_code = %code, role = %role, "seeded default demo PIN hash");
    }
    Ok(())
}
