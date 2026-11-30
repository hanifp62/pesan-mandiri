#![forbid(unsafe_code)]
//! Staff web (BUILD_SPEC 5.4, 10.2 S0 to S4, 12.5): login, the staff shell, Kasir (Tagihan
//! Tunai and Pesanan Bungkus) and Antrean Dapur.
//!
//! [`router`] defines exactly the routes of the BUILD_SPEC 5.4 table plus this crate's asset
//! route `GET /assets/{v}/staff/{*path}`. Every handler lists its staff extractor first
//! (`auth::RequireRole<R>` with the role column of 5.4, or `auth::UnlockableSession` on the three
//! unlock and logout routes), so a missing session answers 401 and a wrong role 403 before any
//! body is read (06 SEC-36). Handlers call `pos_core::services` only and render with `pos_ui`
//! (docs/impl/core-contract.md, docs/impl/ui-contract.md); this crate holds no SQL and no
//! business rule.

use axum::Router;
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get, post};
use pos_core::AppState;
use pos_ui::assets::AssetPath;
use rust_embed::RustEmbed;

mod antrean;
mod cashier_api;
mod common;
pub mod copy;
mod kasir;
mod kitchen_api;
mod login;
mod session_api;

/// This crate's `assets/` folder (`staff.css` and the page modules under `js/`), embedded with
/// rust-embed and served under `/assets/{v}/staff/` (BUILD_SPEC 9.8). Dotfiles and source
/// maps are excluded.
#[derive(RustEmbed)]
#[folder = "assets/"]
#[exclude = "*.map"]
#[exclude = ".*"]
pub struct StaffAssets;

/// The surface segment of this crate's asset URLs (`/assets/{v}/staff/...`).
pub const SURFACE: &str = "staff";

/// The routes of the staff pages and their JSON API (BUILD_SPEC 5.4), merged by pos-server
/// (`pos_server::app`). Path parameters that share a prefix use one name (`{bill}`, `{id}`,
/// `{order_id}`), as the router requires.
pub fn router() -> Router<AppState> {
    Router::new()
        // pages (5.4)
        .route("/staff", get(login::staff_home))
        .route(
            "/staff/login",
            get(login::login_page).post(login::login_form),
        )
        .route("/staff/logout", post(login::logout_form))
        .route("/staff/kasir", get(kasir::kasir_page))
        .route("/staff/kasir/bungkus", get(kasir::bungkus_redirect))
        .route("/staff/antrean", get(antrean::antrean_page))
        .route(
            "/staff/orders/{order_id}/qr.svg",
            get(cashier_api::order_qr_svg),
        )
        .route(
            "/staff/orders/{order_id}/qris.png",
            get(cashier_api::counter_qris_png),
        )
        // session and shell (5.4)
        .route("/api/staff/login", post(session_api::login))
        .route("/api/staff/unlock", post(session_api::unlock))
        .route("/api/staff/logout", post(session_api::logout))
        .route("/api/staff/me", get(session_api::me))
        .route("/api/staff/summary", get(session_api::summary))
        .route("/api/staff/me/pin", post(session_api::change_pin))
        .route("/api/staff/events", get(session_api::events))
        // cashier (5.4)
        .route("/api/staff/menu", get(cashier_api::menu))
        .route("/api/staff/bills", get(cashier_api::pending_bills))
        .route("/api/staff/bills/{bill}", get(cashier_api::bill_lookup))
        .route("/api/staff/bills/{bill}/hold", post(cashier_api::hold_bill))
        .route(
            "/api/staff/bills/{bill}/confirm-cash",
            post(cashier_api::confirm_cash),
        )
        .route(
            "/api/staff/bills/{bill}/cancel",
            post(cashier_api::cancel_bill),
        )
        .route(
            "/api/staff/bills/{bill}/recreate",
            post(cashier_api::recreate_bill),
        )
        .route("/api/staff/alerts", get(cashier_api::alerts))
        .route("/api/staff/orders", post(cashier_api::create_counter_order))
        .route("/api/staff/orders/{id}", get(cashier_api::staff_order))
        .route(
            "/api/staff/orders/{id}/check-payment",
            post(cashier_api::check_payment),
        )
        .route(
            "/api/staff/orders/{id}/switch-to-cash",
            post(cashier_api::switch_to_cash),
        )
        .route(
            "/api/staff/orders/{id}/cancel",
            post(cashier_api::cancel_counter_order),
        )
        .route(
            "/api/demo/staff/orders/{id}/settle",
            post(cashier_api::demo_settle),
        )
        // kitchen (5.4)
        .route("/api/staff/queue", get(kitchen_api::queue))
        .route(
            "/api/staff/orders/{id}/transition",
            post(kitchen_api::transition),
        )
        .route("/api/staff/orders/{id}/undo", post(kitchen_api::undo))
        .route(
            "/api/staff/orders/{id}/announce",
            post(kitchen_api::announce),
        )
        .route(
            "/api/staff/menu-items/{id}/availability",
            post(kitchen_api::item_availability),
        )
        .route(
            "/api/staff/options/{id}/availability",
            post(kitchen_api::option_availability),
        )
        // this crate's assets (9.8)
        .route("/assets/{v}/staff/{*path}", get(asset))
}

/// `GET /assets/{v}/staff/{*path}`: an embedded file (immutable for the current `{v}`, revalidated
/// with an ETag for any other). [`AssetPath`] answers a segment that is not UTF-8 with an empty
/// 404, as an unknown file (5.1: a malformed path value is a 404, never axum's English 400).
async fn asset(AssetPath { version, path }: AssetPath, headers: HeaderMap) -> Response {
    pos_ui::assets::serve::<StaffAssets>(&path, Some(&version), &headers)
}

/// This crate's share of the build-wide asset version (BUILD_SPEC 9.8):
/// `pos_ui::assets::digest` over [`StaffAssets`].
pub fn asset_digest() -> [u8; 32] {
    pos_ui::assets::digest::<StaffAssets>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_digest_covers_the_embedded_assets() {
        assert!(
            StaffAssets::get("staff.css").is_some(),
            "the surface stylesheet is embedded"
        );
        for module in [
            "js/login.js",
            "js/kasir.js",
            "js/bungkus.js",
            "js/antrean.js",
            "js/scanner.js",
            "js/rehold.js",
            "js/cash.js",
            "js/next.js",
            "js/kit.js",
            "js/copy.js",
            "js/success.js",
            "js/board.js",
        ] {
            assert!(StaffAssets::get(module).is_some(), "{module} is embedded");
        }
        // R2-01 is fixed in pos-ui sse.js: the billsync.js workaround is retired
        assert!(StaffAssets::get("js/billsync.js").is_none());
        assert!(
            StaffAssets::iter()
                .all(|p| !p.ends_with(".map") && !p.starts_with('.') && !p.contains("/.")),
            "dotfiles and source maps are excluded (9.8)"
        );
        assert_eq!(asset_digest(), asset_digest(), "stable");
        assert_ne!(asset_digest(), [0u8; 32]);
        assert_ne!(
            asset_digest(),
            pos_ui::asset_digest(),
            "its own assets, not pos-ui's"
        );
    }

    #[test]
    fn the_router_builds_without_route_conflicts() {
        // matchit panics on conflicting routes when the router is built
        let _ = router();
    }
}
