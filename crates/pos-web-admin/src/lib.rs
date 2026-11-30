#![forbid(unsafe_code)]
//! Admin pages under `/staff/...` (BUILD_SPEC 5.5, 10.2 S5 to S8, 12.6): Menu, Meja & QR,
//! Laporan Harian and Pengaturan, their no-JS form fallbacks, the `/api/admin/**` JSON routes and
//! the `GET /assets/{v}/admin/{*path}` asset route.
//!
//! Handlers call `pos_core::services` only, through the extractors of
//! `docs/impl/core-contract.md` 2.2 (the role extractor first, then path, context and body), and
//! render with the `pos_ui` staff shell and components. Pages are server-rendered and complete
//! without JavaScript: every form posts `application/x-www-form-urlencoded` (or, for the photo,
//! `multipart/form-data`) with `_csrf` to its own page path and answers `303` with a flash key or
//! re-renders with the field errors (5.1). The page modules in `assets/js/` add inline price
//! editing, instant switches, undo toasts, the report chart and live hints.

mod api;
mod copy;
mod form;
mod menu;
mod page;
mod parts;
mod report;
mod settings;
mod tables;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::{HeaderMap, HeaderName, HeaderValue, header};
use axum::response::Response;
use axum::routing::{get, post};
use pos_core::AppState;
use pos_ui::assets::AssetPath;
use rust_embed::RustEmbed;

/// This crate's `assets/` folder (`admin.css` and the page modules under `js/`), embedded with
/// rust-embed and served under `/assets/{v}/admin/` (BUILD_SPEC 9.8). Dotfiles and source maps
/// are excluded.
#[derive(RustEmbed)]
#[folder = "assets/"]
#[exclude = "*.map"]
#[exclude = ".*"]
pub struct AdminAssets;

/// The surface segment of this crate's asset URLs: `/assets/{v}/admin/{path}` (9.8).
pub const SURFACE: &str = "admin";

/// Body limit of the two photo routes: the 3 MB file of 5.9 plus room for the multipart framing
/// and the `_csrf` part. Every other route keeps pos-server's 64 KiB default (2.10).
///
/// Deviation from 2.10 step 10, which names `DefaultBodyLimit::max(3 * 1024 * 1024)` here: the
/// value (3,065,536) stays strictly below pos-server's 3 MiB `body_ceiling`. With both at 3 MiB
/// a chunked body that crosses 3 MiB before the photo part does (a large text part) trips the
/// ceiling first and the route answers 400 INVALID_REQUEST instead of the 413 UPLOAD_TOO_LARGE
/// of 5.5 and C-24 (06 SEC-56); 05 8.6 asks of the limit only that it fits a 3 MB file plus its
/// framing (docs/impl/core-contract.md section 8, Phase 3 round 2).
const PHOTO_BODY_LIMIT: usize = pos_core::domain::limits::PHOTO_MAX_BYTES + 64 * 1024;
// held on every build: a limit raised to the 3 MiB ceiling does not compile
const _: () = assert!(PHOTO_BODY_LIMIT < 3 * 1024 * 1024);

/// The routes of the admin pages and APIs (BUILD_SPEC 5.5), merged by pos-server
/// (`pos_server::app`): the S5 to S8 pages with their form fallbacks, the CSV export, the table
/// QR images, the `/api/admin/**` JSON routes and `GET /assets/{v}/admin/{*path}`. Every answer
/// of a `/staff/...` route, error pages and redirects included, carries the private page
/// headers (8.G `X-Robots-Tag`, 5.1 `no-store`).
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/staff/menu", get(menu::list_page).post(menu::list_post))
        .route("/staff/menu/baru", get(menu::new_page).post(menu::new_post))
        .route(
            "/staff/menu/opsi",
            get(menu::options_page).post(menu::options_post),
        )
        .route(
            "/staff/menu/{id}",
            get(menu::item_page).post(menu::item_post),
        )
        .route(
            "/staff/menu/{id}/foto",
            post(menu::photo_post).layer(DefaultBodyLimit::max(PHOTO_BODY_LIMIT)),
        )
        .route("/staff/meja", get(tables::page).post(tables::post))
        .route("/staff/meja/cetak", get(tables::print_page))
        .route("/staff/meja/{id}/qr.svg", get(tables::qr_svg))
        .route("/staff/laporan", get(report::page).post(report::post))
        .route("/staff/laporan/{file}", get(report::csv))
        .route(
            "/staff/pengaturan",
            get(settings::page).post(settings::post),
        )
        .layer(axum::middleware::map_response(page_headers))
        .merge(api::routes(PHOTO_BODY_LIMIT))
        .route("/assets/{v}/admin/{*path}", get(asset))
}

/// The 8.G and 5.1 headers of a staff page answer that its handler did not set itself: the
/// 403, 404 and 422 error pages, the rejected-form pages and the sign-in redirects get
/// `X-Robots-Tag: noindex, nofollow` and `Cache-Control: no-store` like the pages do.
async fn page_headers(mut res: Response) -> Response {
    let h = res.headers_mut();
    let robots = HeaderName::from_static("x-robots-tag");
    if !h.contains_key(&robots) {
        h.insert(robots, HeaderValue::from_static(page::ROBOTS));
    }
    if !h.contains_key(header::CACHE_CONTROL) {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    res
}

/// This crate's share of the build-wide asset version (BUILD_SPEC 9.8):
/// `pos_ui::assets::digest` over [`AdminAssets`].
pub fn asset_digest() -> [u8; 32] {
    pos_ui::assets::digest::<AdminAssets>()
}

/// `GET /assets/{v}/admin/{*path}`: the embedded file, immutable under the current version and
/// revalidated under any other (9.8). [`AssetPath`] answers a segment that is not UTF-8 with
/// the empty 404 of an unknown file (5.1), never axum's `text/plain` 400.
async fn asset(AssetPath { version, path }: AssetPath, headers: HeaderMap) -> Response {
    pos_ui::assets::serve::<AdminAssets>(&path, Some(&version), &headers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_digest_covers_the_embedded_assets() {
        assert!(
            AdminAssets::get("admin.css").is_some(),
            "the surface stylesheet is embedded"
        );
        for module in [
            "js/menu-admin.js",
            "js/tables.js",
            "js/report.js",
            "js/settings.js",
            "js/admin-page.js",
            "js/admin-lib.js",
        ] {
            assert!(AdminAssets::get(module).is_some(), "{module} is embedded");
        }
        assert!(
            AdminAssets::iter()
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

    /// V2-02: the photo form sends a file unchanged only while it fits `MAX_UPLOAD` and
    /// re-encodes it on the device otherwise, so `MAX_UPLOAD` must be the server's own photo
    /// limit (5.9 "3 MB", 05 8.6: a part over 3,000,000 bytes is 413). At 3 MiB a file of
    /// 3,000,001 to 3,145,728 bytes went up as it was and was refused with the C-24 error.
    #[test]
    fn the_photo_form_checks_the_server_photo_limit() {
        let file = AdminAssets::get("js/menu-admin.js").expect("menu-admin.js is embedded");
        let source = std::str::from_utf8(&file.data).expect("UTF-8");
        let declared = source
            .lines()
            .find_map(|l| l.trim().strip_prefix("const MAX_UPLOAD = "))
            .and_then(|rest| rest.strip_suffix(';'))
            .expect("menu-admin.js declares `const MAX_UPLOAD = <bytes>;`");
        assert_eq!(
            declared.parse::<usize>().ok(),
            Some(pos_core::domain::limits::PHOTO_MAX_BYTES),
            "MAX_UPLOAD is the byte count of PHOTO_MAX_BYTES, not `{declared}`"
        );
    }

    #[test]
    fn every_module_is_served_reduced() {
        for path in AdminAssets::iter() {
            if path.ends_with(".js") || path.ends_with(".css") {
                let Some(file) = AdminAssets::get(&path) else {
                    continue;
                };
                let served = pos_ui::assets::served_body(&path, &file.data);
                assert!(
                    matches!(served, std::borrow::Cow::Owned(_)),
                    "{path} must be reducible by the serve-time reducer (no multi-line template literal)"
                );
            }
        }
    }

    /// HCI-F10 (DESIGN 3: captions at least 13 px, never under 12): no screen rule of the
    /// stylesheet sets a size under the caption, and the S7 chart's axis labels and peak value
    /// use the caption token like every other caption (the table twin's body size is larger).
    #[test]
    fn no_screen_text_is_smaller_than_a_caption() {
        let file = AdminAssets::get("admin.css").expect("admin.css is embedded");
        let css = std::str::from_utf8(&file.data).expect("UTF-8");
        let mut sizes = 0;
        for (at, _) in css.match_indices("font-size:") {
            let value = css[at + "font-size:".len()..]
                .split(';')
                .next()
                .unwrap_or_default()
                .trim();
            // pixels and rems; tokens are DESIGN's own scale, points belong to the print sheets
            let px = value
                .strip_suffix("px")
                .and_then(|n| n.parse::<f64>().ok())
                .or_else(|| {
                    value
                        .strip_suffix("rem")
                        .and_then(|n| n.parse::<f64>().ok())
                        .map(|rem| rem * 16.0)
                });
            if let Some(px) = px {
                sizes += 1;
                assert!(
                    px >= 13.0,
                    "font-size: {value} is under the 13 px caption (DESIGN 3)"
                );
            }
        }
        assert!(sizes > 0, "the check reads the stylesheet's own sizes");
        for selector in [".adm-chart-svg .tick,", ".adm-chart-svg .peak {"] {
            let rule = css
                .split(selector)
                .nth(1)
                .and_then(|rest| rest.split('}').next())
                .unwrap_or_default();
            assert!(
                rule.contains("font-size: var(--fs-caption);"),
                "{selector} uses the caption size: {rule}"
            );
        }
    }
}
