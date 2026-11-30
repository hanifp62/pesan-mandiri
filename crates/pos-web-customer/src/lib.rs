#![forbid(unsafe_code)]
//! Customer PWA (BUILD_SPEC 5.3, 10.1, 12.4): the table and counter menus, checkout, payment,
//! tracking, receipt, history, offline and privacy pages, their JSON and stream routes, and the
//! customer assets under `/assets/{v}/customer/`.
//!
//! Handlers are thin (BUILD_SPEC 2.1): they validate the path, run the pos-core extractors of
//! `docs/impl/core-contract.md` 2.2, call `pos_core::services` and render with `pos_ui`. No SQL
//! and no business rule live here. Every page takes `CustomerDevice` and sets `pm_dev` when the
//! browser has none (06 SEC-15); token routes go through `services::token_route` (4.5
//! `TokenProbe`), answer `no-store` and `X-Robots-Tag: noindex, nofollow` (06 SEC-05).

mod api;
mod copy;
mod http;
mod pages;
mod view;

use axum::Router;
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get, post};
use pos_core::AppState;
use pos_ui::assets::AssetPath;
use rust_embed::RustEmbed;

/// This crate's `assets/` folder (`customer.css` and the page modules under `js/`), embedded
/// with rust-embed and served under `/assets/{v}/customer/` (BUILD_SPEC 9.8). Dotfiles and
/// source maps are excluded.
#[derive(RustEmbed)]
#[folder = "assets/"]
#[exclude = "*.map"]
#[exclude = ".*"]
pub struct CustomerAssets;

/// The surface segment of this crate's asset URLs (`/assets/{v}/customer/...`, 9.8).
pub const SURFACE: &str = "customer";

/// The routes of the customer PWA (BUILD_SPEC 5.3), merged by pos-server (`pos_server::app`):
/// the pages, the customer JSON and stream routes, the demo settlement routes (they answer 404
/// unless `POS_DEMO=true` with the simulator, 06 SEC-25) and `GET /assets/{v}/customer/{*path}`.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(pages::landing::landing))
        .route("/q/{table_token}", get(pages::menu::table_menu))
        .route("/o/{slug}", get(pages::menu::counter_menu))
        .route("/pesanan/{token}", get(pages::order::order_page))
        .route("/pesanan/{token}/qris.png", get(pages::order::qris_png))
        .route("/pesanan/{token}/bill.svg", get(pages::order::bill_svg))
        .route("/r/{token}", get(pages::receipt::receipt_page))
        .route("/riwayat", get(pages::history::history_page))
        .route("/privasi", get(pages::privacy::privacy_page))
        .route("/offline", get(pages::offline::offline_page))
        .route("/api/outlets/{slug}/menu", get(api::menu))
        .route("/api/outlets/{slug}/theme.css", get(api::theme_css))
        .route("/api/outlets/{slug}/events", get(api::menu_events))
        .route("/api/orders/quote", post(api::quote))
        .route("/api/orders", post(api::place_order))
        .route("/api/orders/status", post(api::status_batch))
        .route("/api/orders/{token}", get(api::order))
        .route("/api/orders/{token}/events", get(api::order_events))
        .route("/api/orders/{token}/payment", post(api::change_payment))
        .route("/api/orders/{token}/check", post(api::check_payment))
        .route("/api/orders/{token}/extend", post(api::extend_bill))
        .route("/api/orders/{token}/cancel", post(api::cancel_order))
        .route("/api/orders/{token}/reorder", post(api::reorder))
        .route("/api/orders/{token}/forget-name", post(api::forget_name))
        .route("/api/demo/orders/{token}/settle", post(api::demo_settle))
        .route("/api/demo/orders/{token}/fail", post(api::demo_fail))
        .route("/assets/{v}/customer/{*path}", get(asset))
}

/// This crate's share of the build-wide asset version (BUILD_SPEC 9.8):
/// `pos_ui::assets::digest` over [`CustomerAssets`].
pub fn asset_digest() -> [u8; 32] {
    pos_ui::assets::digest::<CustomerAssets>()
}

/// Every customer asset URL under `/assets/{version}/customer/` (the stylesheet and every
/// module a customer page loads or imports), sorted. pos-server appends them, with `/offline`,
/// to `pos_ui::assets::precache_urls` before it renders `/sw.js` (BUILD_SPEC 9.5;
/// docs/impl/ui-contract.md deviation D7).
pub fn precache_urls(version: &str) -> Vec<String> {
    let mut paths: Vec<String> = CustomerAssets::iter().map(|p| p.into_owned()).collect();
    paths.sort();
    paths
        .iter()
        .map(|p| pos_ui::assets::asset_url(version, SURFACE, p))
        .collect()
}

/// `GET /assets/{v}/customer/{*path}`: the embedded file through `pos_ui::assets::serve`
/// (immutable for the current version, `no-cache` with an `ETag` for any other, 9.8).
/// [`AssetPath`] answers a segment that is not UTF-8 with an empty 404, as an unknown file
/// (5.1: a malformed path value is a 404, never axum's English 400).
async fn asset(AssetPath { version, path }: AssetPath, headers: HeaderMap) -> Response {
    pos_ui::assets::serve::<CustomerAssets>(&path, Some(&version), &headers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_digest_covers_the_embedded_assets() {
        assert!(
            CustomerAssets::get("customer.css").is_some(),
            "the surface stylesheet is embedded"
        );
        assert!(
            CustomerAssets::iter()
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
    fn precache_lists_every_customer_file_under_the_version() {
        let urls = precache_urls("0123456789ab");
        assert!(urls.contains(&"/assets/0123456789ab/customer/customer.css".to_owned()));
        assert!(urls.contains(&"/assets/0123456789ab/customer/js/menu.js".to_owned()));
        assert!(urls.contains(&"/assets/0123456789ab/customer/js/order.js".to_owned()));
        assert!(
            urls.iter()
                .all(|u| u.starts_with("/assets/0123456789ab/customer/")),
            "{urls:?}"
        );
        assert_eq!(urls.len(), CustomerAssets::iter().count());
    }
}
