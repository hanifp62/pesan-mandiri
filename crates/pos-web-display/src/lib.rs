#![forbid(unsafe_code)]
//! Queue TV (BUILD_SPEC 5.6, 10.3, 11, 12.7): the `/tv/{slug}` page, its snapshot, its event
//! stream and its assets.
//!
//! Handlers only parse the path, call `pos_core::services::tv` and render with `pos_ui`
//! (docs/impl/core-contract.md 2, docs/impl/ui-contract.md). Every byte that reaches the TV is
//! the 6.4 allowlist of `pos_core::api::tv` (06 SEC-58): queue codes, numbers, service modes,
//! times, the outlet header and the TV settings. The page never registers a service worker
//! (D-37) and is not controlled by one.
//!
//! Routes (5.6, 9.8):
//!
//! | Method | Path | Answer |
//! |---|---|---|
//! | GET | `/tv/{slug}` | D1 page (`no-store`, `noindex`, TV `Permissions-Policy`); 404 TV page |
//! | GET | `/api/tv/{slug}/snapshot` | 200 `TvSnapshot`; 404 `OUTLET_NOT_FOUND` |
//! | GET | `/api/tv/{slug}/events` | SSE TV stream (6.4); 404, 429, 503 JSON errors |
//! | GET | `/assets/{v}/tv/{*path}` | `tv.css` and `js/*` through `pos_ui::assets::serve` |

mod copy;
mod page;

use axum::Router;
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use pos_core::http::{ClientIp, json_response};
use pos_core::services::tv;
use pos_core::{AppError, AppState};
use pos_ui::{PageError, Surface};
use rust_embed::RustEmbed;

/// This crate's `assets/` folder (`tv.css`, `js/tv.js`, `js/tv-model.js`), embedded with
/// rust-embed and served under `/assets/{v}/tv/` (BUILD_SPEC 9.8). Dotfiles and source maps are
/// excluded.
#[derive(RustEmbed)]
#[folder = "assets/"]
#[exclude = "*.map"]
#[exclude = ".*"]
pub struct TvAssets;

/// The surface segment of this crate's asset URLs (`/assets/{v}/tv/...`, 9.8).
pub const SURFACE: &str = "tv";

/// Seconds after which a TV error page reloads itself, so the pos-ui line "Layar mencoba
/// memuat ulang otomatis." holds without JavaScript (04 3.10 Error state).
pub(crate) const ERROR_PAGE_REFRESH_S: u32 = 30;

/// The routes of the queue TV (5.6), merged by pos-server (`pos_server::app`): the page, the
/// snapshot, the stream and `GET /assets/{v}/tv/{*path}` (never pos-ui's `/ui/` route).
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/tv/{slug}", get(tv_page))
        .route("/api/tv/{slug}/snapshot", get(tv_snapshot))
        .route("/api/tv/{slug}/events", get(tv_events))
        .route("/assets/{v}/tv/{*path}", get(tv_asset))
}

/// This crate's share of the build-wide asset version (BUILD_SPEC 9.8):
/// `pos_ui::assets::digest` over [`TvAssets`].
pub fn asset_digest() -> [u8; 32] {
    pos_ui::assets::digest::<TvAssets>()
}

fn robots(res: &mut Response) {
    res.headers_mut().insert(
        HeaderName::from_static("x-robots-tag"),
        HeaderValue::from_static("noindex, nofollow"),
    );
}

/// The TV error page (pos-ui `PageError` on the display surface) with `noindex` and a reload
/// timer: an unknown or deactivated outlet shows the 04 3.10 copy and keeps retrying.
fn error_page(err: AppError) -> Response {
    let mut res = PageError::from(err).on(Surface::Display).into_response();
    robots(&mut res);
    if let Ok(v) = HeaderValue::from_str(&ERROR_PAGE_REFRESH_S.to_string()) {
        res.headers_mut()
            .insert(HeaderName::from_static("refresh"), v);
    }
    res
}

/// The `{slug}` segment, or an empty string when it is not UTF-8 after percent-decoding (`%FF`):
/// the service then answers `OUTLET_NOT_FOUND` before any query, so a malformed slug is the same
/// 404 as an unknown one and never axum's own 400 `text/plain` rejection (5.1).
fn slug_of(path: Result<Path<String>, PathRejection>) -> String {
    path.map(|Path(slug)| slug).unwrap_or_default()
}

/// `GET /tv/{slug}`: the D1 page rendered from the snapshot (a malformed or unknown slug is the
/// 404 TV page; the service validates the slug before any query, 5.1).
async fn tv_page(State(s): State<AppState>, path: Result<Path<String>, PathRejection>) -> Response {
    let slug = slug_of(path);
    match tv::tv_snapshot(&s, &slug).await {
        Ok(snap) => page::render(s.asset_version(), &slug, &snap),
        Err(e) => error_page(e),
    }
}

/// `GET /api/tv/{slug}/snapshot`: 200 `TvSnapshot` (`no-store`), or the JSON error of 5.8.
async fn tv_snapshot(
    State(s): State<AppState>,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    match tv::tv_snapshot(&s, &slug_of(path)).await {
        Ok(snap) => {
            let mut res = json_response(StatusCode::OK, &snap);
            robots(&mut res);
            res
        }
        Err(e) => e.into_response(),
    }
}

/// `GET /api/tv/{slug}/events`: the 6.4 TV stream (retry 5000 ms), counted against the 6.3 caps
/// with the client address.
async fn tv_events(
    State(s): State<AppState>,
    ClientIp(ip): ClientIp,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    match tv::tv_events(&s, &slug_of(path), ip).await {
        Ok(res) => res,
        Err(e) => e.into_response(),
    }
}

/// `GET /assets/{v}/tv/{*path}` (9.8): immutable for the current `{v}`, revalidated otherwise. A
/// segment that is not UTF-8 after percent-decoding is answered like a missing file (404
/// `no-store`), never with axum's own 400 (5.1).
async fn tv_asset(
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Response {
    let mut res = match path {
        Ok(Path((version, path))) => {
            pos_ui::assets::serve::<TvAssets>(&path, Some(&version), &headers)
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    };
    if res.status() == StatusCode::NOT_FOUND {
        res.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_digest_covers_the_embedded_assets() {
        for path in ["tv.css", "js/tv.js", "js/tv-model.js"] {
            assert!(TvAssets::get(path).is_some(), "{path} is embedded");
        }
        assert!(
            TvAssets::iter()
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

    fn text(path: &str) -> String {
        TvAssets::get(path)
            .map(|f| String::from_utf8_lossy(&f.data).into_owned())
            .unwrap_or_default()
    }

    #[test]
    fn the_scripts_import_pos_ui_relatively_and_never_register_a_worker() {
        let tv = text("js/tv.js");
        for module in [
            "../../ui/js/sse.js",
            "../../ui/js/audio.js",
            "../../ui/js/announcer.js",
            "../../ui/js/wakelock.js",
            "../../ui/js/timeclock.js",
            "./tv-model.js",
        ] {
            assert!(
                tv.contains(&format!("\"{module}\"")),
                "tv.js imports {module}"
            );
        }
        assert!(
            tv.contains("conn = connect({\n  ...M.STREAM_OPTIONS,"),
            "tv.js connects with the options tests/js/tv-stream.test.mjs runs (20 OA-09 a)"
        );
        assert!(
            !tv.contains("gapRefetch"),
            "the gap rule lives in STREAM_OPTIONS only"
        );
        for path in ["js/tv.js", "js/tv-model.js"] {
            let js = text(path);
            assert!(
                !js.contains("serviceWorker"),
                "{path}: no service worker (D-37)"
            );
            assert!(
                !js.contains("sw-register"),
                "{path}: no worker registration"
            );
            assert!(
                !js.contains("localStorage"),
                "{path}: only sessionStorage on the TV (8.F)"
            );
            for sink in [
                "innerHTML",
                "outerHTML",
                "insertAdjacentHTML",
                "document.write",
                "eval(",
            ] {
                assert!(!js.contains(sink), "{path}: no {sink} (06 SEC-53)");
            }
        }
    }

    /// 8.F with 20 OA-09 (b): the TV stores its mute flag, the announced-code registry and the
    /// single-key shortcuts flag, in sessionStorage only, and every access goes through the one
    /// read and the one write wrapper (try/catch: refused storage keeps the value in memory).
    #[test]
    fn the_tv_keeps_only_the_8f_session_keys_behind_one_wrapper() {
        let tv = text("js/tv.js");
        let mut keys: Vec<&str> = tv
            .match_indices("\"pm_")
            .map(|(at, _)| {
                let rest = &tv[at + 1..];
                &rest[..rest.find('"').unwrap_or(0)]
            })
            .collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys, ["pm_tv_announced", "pm_tv_muted", "pm_tv_shortcuts"]);
        assert_eq!(tv.matches("sessionStorage.getItem(").count(), 1);
        assert_eq!(tv.matches("sessionStorage.setItem(").count(), 1);
        assert_eq!(
            tv.matches("sessionStorage.").count(),
            2,
            "no other storage call"
        );
        assert!(
            tv.contains("M.shortcutsSetting(sessionGet(SHORTCUTS_KEY))")
                && tv.contains("sessionSet(SHORTCUTS_KEY, shortcutsOn)"),
            "the shortcuts switch is read and written through the wrappers"
        );
    }

    /// `(enclosing @media queries, selector list, declarations)` for every style rule of a
    /// stylesheet, comments removed (enough for this crate's own `tv.css`).
    fn css_rules(css: &str) -> Vec<(String, String, String)> {
        let mut clean = String::with_capacity(css.len());
        let mut rest = css;
        while let Some(start) = rest.find("/*") {
            clean.push_str(&rest[..start]);
            rest = rest[start + 2..]
                .find("*/")
                .map_or("", |end| &rest[start + 2 + end + 2..]);
        }
        clean.push_str(rest);
        let mut rules = Vec::new();
        let mut open: Vec<String> = Vec::new();
        let mut buf = String::new();
        for c in clean.chars() {
            match c {
                '{' => {
                    open.push(buf.trim().to_owned());
                    buf.clear();
                }
                '}' => {
                    if let Some(head) = open.pop()
                        && !head.starts_with('@')
                    {
                        let media: Vec<&str> = open
                            .iter()
                            .filter(|h| h.starts_with("@media"))
                            .map(String::as_str)
                            .collect();
                        rules.push((media.join(" "), head, buf.trim().to_owned()));
                    }
                    buf.clear();
                }
                _ => buf.push(c),
            }
        }
        rules
    }

    /// R2-DSP-03: side by side, the sound panel needs 11 to 17 fu more than its row has, so the
    /// round-1 "everything may shrink and wrap" squeezed the X of "Tutup" to a dot and put every
    /// label on two lines at 1080p. Outside the small-screen query nothing in the panel shrinks
    /// or wraps and each picker sits under its label; only inside it may text wrap.
    #[test]
    fn the_sound_panel_keeps_one_line_outside_the_small_screen_query() {
        const SMALL: &str = "@media (max-width: 1259px), (max-height: 708px)";
        let rules = css_rules(&text("tv.css"));
        let has = |media: &str, selector: &str, decl: &str| {
            rules.iter().any(|(m, sel, body)| {
                m == media
                    && sel.split(',').any(|s| s.trim() == selector)
                    && body.split(';').any(|d| d.trim() == decl)
            })
        };
        assert!(
            rules.len() > 100 && has("", ".tv-panel", "display: flex"),
            "the scan reads tv.css ({} rules)",
            rules.len()
        );
        assert!(
            has("", ".tv-panel .btn-icon-slot", "flex: none"),
            "an icon never gives way (pos-ui's svg max-width: 100% has no minimum)"
        );
        assert!(has("", ".tv-panel .btn", "flex: none"));
        assert!(has("", ".tv-panel .btn", "white-space: nowrap"));
        assert!(has("", ".tv-panel .tv-actions", "flex: none"));
        assert!(
            has("", ".tv-field", "flex-direction: column"),
            "a picker sits under its label"
        );
        for selector in [
            ".tv-panel .tv-field label",
            ".tv-panel .btn",
            ".tv-panel .switch-label",
        ] {
            assert!(
                !has("", selector, "white-space: normal"),
                "{selector} wraps only on small screens"
            );
            assert!(
                has(SMALL, selector, "white-space: normal"),
                "{selector} may wrap below 1260 x 709"
            );
        }
        assert!(has(SMALL, ".tv-field", "flex-direction: row"));
        assert!(has(SMALL, ".tv-panel .btn-icon-slot", "display: none"));
    }

    /// 10.0 "one h1 per view" with 04 3.10 (HCI-F04): the banner replaces the header, so tv.js
    /// never hides the header (its h1 would leave the accessibility tree); it marks the header
    /// replaced, and tv.css hides it visually only (the .sr-only pattern) and drops its logo,
    /// badge and controls.
    #[test]
    fn the_banner_replaces_the_header_but_keeps_its_h1() {
        let tv = text("js/tv.js");
        assert!(
            !tv.contains("el.header.hidden"),
            "the header and its h1 stay in the document"
        );
        assert!(tv.contains(r#"el.header.classList.toggle("tv-header-replaced", down);"#));
        let rules = css_rules(&text("tv.css"));
        let decls = |selector: &str| -> Vec<String> {
            rules
                .iter()
                .filter(|(m, sel, _)| m.is_empty() && sel.split(',').any(|s| s.trim() == selector))
                .flat_map(|(_, _, body)| body.split(';').map(|d| d.trim().to_owned()))
                .filter(|d| !d.is_empty())
                .collect()
        };
        let replaced = decls(".tv-header-replaced");
        for decl in [
            "position: absolute",
            "width: 1px",
            "height: 1px",
            "overflow: hidden",
            "clip: rect(0, 0, 0, 0)",
        ] {
            assert!(replaced.iter().any(|d| d == decl), "{decl}: {replaced:?}");
        }
        for gone in ["display: none", "visibility: hidden"] {
            assert!(
                !replaced.iter().any(|d| d == gone),
                "the h1 stays in the accessibility tree: {replaced:?}"
            );
        }
        for part in [
            ".tv-header-replaced .tv-status",
            ".tv-header-replaced .tv-logo-slot",
            ".tv-header-replaced .tv-demo",
        ] {
            assert!(
                decls(part).iter().any(|d| d == "display: none"),
                "{part} leaves the accessibility tree and the tab order"
            );
        }
    }

    #[test]
    fn served_assets_are_reduced_without_fallback() {
        for path in ["tv.css", "js/tv.js", "js/tv-model.js"] {
            let source = TvAssets::get(path).map(|f| f.data.len()).unwrap_or(0);
            let served = pos_ui::assets::served_len::<TvAssets>(path).unwrap_or(usize::MAX);
            assert!(
                served < source,
                "{path} is reduced at serve time ({served} of {source} bytes)"
            );
        }
    }
}
