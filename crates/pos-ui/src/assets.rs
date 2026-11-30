//! Asset serving with one build-wide path version (BUILD_SPEC 9.8, 05 9.1 proven `serve`).
//!
//! Every crate embeds its own `assets/` folder and mounts `GET /assets/{v}/{surface}/{*path}`
//! with its literal surface (`ui`, `customer`, `staff`, `admin`, `tv`). `{v}` is the build-wide
//! version `AppState::asset_version()`: the first 12 hex of SHA-256 over the five crates'
//! [`digest`] values (ui, customer, staff, admin, tv; [`version_from_digests`]), computed once by
//! pos-server, which also hands it to [`set_asset_version`] so the shells print the same URLs.
//!
//! A request whose `v` equals the current version is cached for a year (`immutable`); any other
//! `v` gets the current file with `no-cache` and an ETag, so pages from a previous deploy keep
//! working. ES modules import only relative specifiers (`./x.js`, `../../ui/js/x.js`), so every
//! import inherits `{v}`: one URL, one instance per page (one `AudioContext`, one clock offset),
//! and the imports are precached. CSS `url()` references are relative too (`../fonts/<file>`).
//!
//! [`serve`] sends CSS minified and JavaScript without whole-line comments and indentation
//! ([`served_body`], `crate::minify`), so the sources keep their documentation while customer
//! pages stay inside the 13.4 budgets. The ETag stays the hash of the source file.

use std::borrow::Cow;
use std::sync::OnceLock;

use axum::Router;
use axum::body::Body;
use axum::extract::{FromRequestParts, Path};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use rust_embed::RustEmbed;
use sha2::{Digest, Sha256};

use crate::Surface;

/// The pos-ui asset folder (`crates/pos-ui/assets/`), mounted at `/assets/{v}/ui/`.
#[derive(RustEmbed)]
#[folder = "assets/"]
#[exclude = "*.map"]
#[exclude = ".*"]
#[exclude = "js/test-vectors.json"]
pub struct UiAssets;

/// The literal surface segment of pos-ui asset URLs.
pub const SURFACE: &str = "ui";
/// `Cache-Control` of a request for the current version.
pub const IMMUTABLE: &str = "public, max-age=31536000, immutable";
/// `Cache-Control` of a request for any other version: always revalidate with the ETag.
pub const REVALIDATE: &str = "no-cache";
/// Version used until [`set_asset_version`] runs; equals `TestApp`'s version (2.8).
pub const DEFAULT_VERSION: &str = "000000000000";

/// `@font-face` rules (9.4).
pub const FONTS_CSS: &str = "css/fonts.css";
/// Design tokens (9.1 verbatim plus additions).
pub const TOKENS_CSS: &str = "css/tokens.css";
/// Reset, typography, focus, utilities, reduced motion and print (9.2).
pub const BASE_CSS: &str = "css/base.css";
/// Shared components and the customer and bare shells (9.3).
pub const COMPONENTS_CSS: &str = "css/components.css";
/// Staff, admin and TV layer (dark variants, staff tokens, kitchen ticket, staff shell, PIN pad,
/// tables, money and PIN fields, TV shell); never on customer pages (9.2 split, 13.4 budget).
pub const OPS_CSS: &str = "css/ops.css";
/// Layout of the living styleguide (`/_ui`, demo mode).
pub const STYLEGUIDE_CSS: &str = "css/styleguide.css";
/// Shared component behavior (dialogs, busy buttons, steppers, countdowns); every shell.
pub const UI_JS: &str = "js/ui.js";
/// Staff-only behavior (PIN pad, reveal, kitchen timers); staff and bare-staff shells.
pub const OPS_JS: &str = "js/ops.js";
/// Staff shell behavior (menus, preferences, Ganti PIN, idle lock); imports `ops.js`.
pub const STAFF_SHELL_JS: &str = "js/staff-shell.js";
/// TV announcer (voice and queue); the TV page imports it, phones never do.
pub const ANNOUNCER_JS: &str = "js/announcer.js";
/// Service worker registration; customer pages only.
pub const SW_REGISTER_JS: &str = "js/sw-register.js";
/// Body font (Inter variable, latin), the only preloaded font (9.4).
pub const FONT_BODY: &str = "fonts/inter-latin-wght-5.3.0.woff2";
/// Display font (DM Sans variable, latin): headings and queue numbers.
pub const FONT_DISPLAY: &str = "fonts/dm-sans-latin-wght-5.3.0.woff2";
/// Manifest icons (192, 512, maskable 512) and the 180 px `apple-touch-icon` (9.5).
pub const PWA_ICONS: [&str; 4] = [
    "pwa/icon-192.png",
    "pwa/icon-512.png",
    "pwa/icon-maskable-512.png",
    "pwa/apple-touch-icon.png",
];
/// The original Pesan Mandiri logo mark (SVG favicon).
pub const LOGO_MARK: &str = "icons/logo-mark.svg";

/// pos-ui modules a customer page loads or may import (precached by the worker, 9.5). Not
/// listed: `ops.js`, `staff-shell.js` and `announcer.js`, which only staff and TV pages use.
pub const CUSTOMER_MODULES: [&str; 12] = [
    "js/ui.js",
    "js/dom.js",
    "js/format.js",
    "js/timeclock.js",
    "js/api.js",
    "js/sse.js",
    "js/live.js",
    "js/toast.js",
    "js/store.js",
    "js/audio.js",
    "js/wakelock.js",
    "js/sw-register.js",
];

static VERSION: OnceLock<String> = OnceLock::new();

/// `true` for a 12-character lowercase hex version.
pub fn is_valid_version(v: &str) -> bool {
    v.len() == 12
        && v.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Records the build-wide version once (pos-server at startup, with `AppState::asset_version()`).
/// Returns `false` when the value is not 12 lowercase hex or a different version is already set.
pub fn set_asset_version(version: &str) -> bool {
    if !is_valid_version(version) {
        return false;
    }
    VERSION.get_or_init(|| version.to_owned()) == version
}

/// The build-wide version the shells print and [`serve`] treats as current.
pub fn asset_version() -> &'static str {
    VERSION.get().map_or(DEFAULT_VERSION, String::as_str)
}

/// SHA-256 over a crate's sorted `(path, rust-embed sha256)` list: each entry adds the path
/// bytes, a `0` byte and the file's 32-byte hash. Changes whenever any embedded file changes.
pub fn digest<E: RustEmbed>() -> [u8; 32] {
    let mut files: Vec<(String, [u8; 32])> = E::iter()
        .filter_map(|p| E::get(&p).map(|f| (p.into_owned(), f.metadata.sha256_hash())))
        .collect();
    files.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let mut hasher = Sha256::new();
    for (path, hash) in &files {
        hasher.update(path.as_bytes());
        hasher.update([0u8]);
        hasher.update(hash);
    }
    hasher.finalize().into()
}

/// pos-ui's share of the build version (9.8): [`digest`] over [`UiAssets`].
pub fn asset_digest() -> [u8; 32] {
    digest::<UiAssets>()
}

/// The build-wide version `{v}` (9.8): the first 12 lowercase hex characters of SHA-256 over the
/// crates' [`asset_digest`] values in the given order. pos-server passes the five digests in the
/// order ui, customer, staff, admin, tv, stores the result in `AppState` and hands it to
/// [`set_asset_version`]. Any change to any embedded file of any crate changes it.
pub fn version_from_digests(digests: &[[u8; 32]]) -> String {
    let mut hasher = Sha256::new();
    for d in digests {
        hasher.update(d);
    }
    let mut v = hex::encode(hasher.finalize());
    v.truncate(12);
    v
}

/// `asset_url("3fa2c1b9d0e4", "ui", "css/tokens.css")` -> `/assets/3fa2c1b9d0e4/ui/css/tokens.css`.
pub fn asset_url(version: &str, surface: &str, path: &str) -> String {
    format!(
        "/assets/{version}/{surface}/{}",
        path.trim_start_matches('/')
    )
}

/// URL of a pos-ui asset at the current build version.
pub fn ui_url(path: &str) -> String {
    asset_url(asset_version(), SURFACE, path)
}

/// The pos-ui stylesheets every page links, in load order (fonts, tokens, base, components).
pub fn ui_stylesheets() -> Vec<String> {
    [FONTS_CSS, TOKENS_CSS, BASE_CSS, COMPONENTS_CSS]
        .iter()
        .map(|p| ui_url(p))
        .collect()
}

/// The pos-ui stylesheets of a surface: staff and TV pages also get `ops.css`.
pub fn ui_stylesheets_for(surface: Surface) -> Vec<String> {
    let mut v = ui_stylesheets();
    if surface != Surface::Customer {
        v.push(ui_url(OPS_CSS));
    }
    v
}

/// The bytes [`serve`] sends for an embedded file at `path`: `.css` minified, `.js` and `.mjs`
/// without whole-line comments, indentation and blank lines (`crate::minify`), everything else
/// unchanged. A file the reducer cannot handle safely is sent as it is. Web crates use this in
/// their own budget tests to measure what a page really downloads.
pub fn served_body<'a>(path: &str, data: &'a [u8]) -> Cow<'a, [u8]> {
    let reduce: fn(&str) -> Option<String> = if path.ends_with(".css") {
        crate::minify::css
    } else if path.ends_with(".js") || path.ends_with(".mjs") {
        crate::minify::js
    } else {
        return Cow::Borrowed(data);
    };
    match std::str::from_utf8(data).ok().and_then(reduce) {
        Some(text) => Cow::Owned(text.into_bytes()),
        None => Cow::Borrowed(data),
    }
}

/// Size in bytes of what [`serve`] sends for `path` of crate `E`, or `None` when it is missing.
pub fn served_len<E: RustEmbed>(path: &str) -> Option<usize> {
    E::get(path).map(|f| served_body(path, &f.data).len())
}

/// Serves one embedded file. `requested` is the `{v}` path segment of the request: the current
/// [`asset_version`] answers [`IMMUTABLE`], any other value [`REVALIDATE`]; both carry an ETag
/// (the hash of the source file). CSS and JavaScript are reduced with [`served_body`].
pub fn serve<E: RustEmbed>(
    path: &str,
    requested: Option<&str>,
    request_headers: &HeaderMap,
) -> Response {
    let Some(file) = E::get(path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let etag = format!("\"{}\"", hex::encode(&file.metadata.sha256_hash()[..8]));
    let cache = if requested == Some(asset_version()) {
        IMMUTABLE
    } else {
        REVALIDATE
    };
    let not_modified = request_headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|t| t.trim() == etag));
    let mut headers = HeaderMap::new();
    if let Ok(v) = HeaderValue::from_str(&etag) {
        headers.insert(header::ETAG, v);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    if not_modified {
        return (StatusCode::NOT_MODIFIED, headers).into_response();
    }
    let mime = if path.ends_with(".js") || path.ends_with(".mjs") {
        "text/javascript"
    } else {
        file.metadata.mimetype()
    };
    if let Ok(v) = HeaderValue::from_str(mime) {
        headers.insert(header::CONTENT_TYPE, v);
    }
    let reduced = match served_body(path, &file.data) {
        Cow::Owned(bytes) => Some(bytes),
        Cow::Borrowed(_) => None,
    };
    let body = match (reduced, file.data) {
        (Some(bytes), _) => Body::from(bytes),
        (None, Cow::Borrowed(bytes)) => Body::from(bytes),
        (None, Cow::Owned(bytes)) => Body::from(bytes),
    };
    (StatusCode::OK, headers, body).into_response()
}

/// The `{v}` and `{*path}` segments of a versioned asset URL (`/assets/{v}/{surface}/{*path}`,
/// 9.8). Any path rejection, such as a segment that is not valid UTF-8 (`/assets/x/ui/%FF`),
/// answers 404 with an empty body, as [`serve`] answers an unknown file (5.1: a malformed path
/// value is a 404, never axum's English `text/plain` 400). Every crate's asset handler takes it
/// in place of `Path<(String, String)>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetPath {
    /// The requested `{v}`.
    pub version: String,
    /// The file path below the surface (`{*path}`).
    pub path: String,
}

impl<S: Send + Sync> FromRequestParts<S> for AssetPath {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match Path::<(String, String)>::from_request_parts(parts, state).await {
            Ok(Path((version, path))) => Ok(Self { version, path }),
            Err(_) => Err(StatusCode::NOT_FOUND.into_response()),
        }
    }
}

async fn ui_asset(AssetPath { version, path }: AssetPath, headers: HeaderMap) -> Response {
    serve::<UiAssets>(&path, Some(&version), &headers)
}

/// `GET /assets/{v}/ui/{*path}` for any router state (merged by pos-server).
pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new().route("/assets/{v}/ui/{*path}", get(ui_asset))
}

/// pos-ui URLs the service worker precaches at `version` (9.5): the customer CSS, every pos-ui
/// module a customer page loads or imports, both fonts and the PWA icons. pos-server adds
/// `/offline` and the customer crate's own files.
pub fn precache_urls(version: &str) -> Vec<String> {
    [FONTS_CSS, TOKENS_CSS, BASE_CSS, COMPONENTS_CSS]
        .iter()
        .chain(CUSTOMER_MODULES.iter())
        .chain([FONT_BODY, FONT_DISPLAY].iter())
        .chain(PWA_ICONS.iter())
        .map(|p| asset_url(version, SURFACE, p))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use axum::http::Request;
    use tower::ServiceExt;

    #[test]
    fn urls_are_path_versioned() {
        assert_eq!(
            asset_url("3fa2c1b9d0e4", "ui", "css/tokens.css"),
            "/assets/3fa2c1b9d0e4/ui/css/tokens.css"
        );
        assert_eq!(
            asset_url("3fa2c1b9d0e4", "customer", "/js/menu.js"),
            "/assets/3fa2c1b9d0e4/customer/js/menu.js"
        );
        assert_eq!(asset_version(), DEFAULT_VERSION, "unset in unit tests");
        assert!(ui_url(TOKENS_CSS).starts_with("/assets/000000000000/ui/"));
        let v = "0123456789ab";
        let urls = precache_urls(v);
        assert_eq!(urls.len(), 4 + CUSTOMER_MODULES.len() + 2 + PWA_ICONS.len());
        for url in &urls {
            assert!(url.starts_with("/assets/0123456789ab/ui/"), "{url}");
            let path = url.trim_start_matches("/assets/0123456789ab/ui/");
            assert!(
                UiAssets::get(path).is_some(),
                "precached file missing: {path}"
            );
            assert!(!url.contains('?'), "no query versioning: {url}");
        }
        for url in ui_stylesheets_for(Surface::Staff) {
            assert!(url.starts_with("/assets/") && url.ends_with(".css"));
        }
        assert_eq!(ui_stylesheets_for(Surface::Customer).len(), 4);
        assert_eq!(ui_stylesheets_for(Surface::Display).len(), 5);
        assert!(
            is_valid_version("0123456789ab")
                && !is_valid_version("0123456789AB")
                && !is_valid_version("../x")
        );
        assert!(!set_asset_version("nope"), "invalid versions are refused");
    }

    #[test]
    fn the_build_version_is_sha256_over_the_digests_in_order() {
        let digests: Vec<[u8; 32]> = (0u8..5).map(|i| [i; 32]).collect();
        // python3: hashlib.sha256(b"".join(bytes([i]) * 32 for i in range(5))).hexdigest()[:12]
        assert_eq!(version_from_digests(&digests), "8320262bf702");
        let swapped = [digests[1], digests[0], digests[2], digests[3], digests[4]];
        assert_eq!(
            version_from_digests(&swapped),
            "cb33d803dae3",
            "order matters"
        );
        let v = version_from_digests(&[asset_digest(); 5]);
        assert!(is_valid_version(&v), "{v}");
    }

    #[test]
    fn digest_covers_every_file_and_is_stable() {
        let a = asset_digest();
        assert_eq!(a, asset_digest());
        assert_ne!(a, [0u8; 32]);
        assert_eq!(a, digest::<UiAssets>());
    }

    #[test]
    fn excluded_files_are_not_embedded() {
        // test-vectors.json sits in assets/js/ for the JS tests and is excluded like dotfiles and
        // source maps (9.8); nothing excluded is listed by the embed.
        assert!(UiAssets::get("js/test-vectors.json").is_none());
        assert!(
            UiAssets::iter()
                .all(|p| !p.ends_with(".map") && !p.starts_with('.') && !p.contains("/."))
        );
        for required in [
            FONTS_CSS,
            TOKENS_CSS,
            BASE_CSS,
            COMPONENTS_CSS,
            OPS_CSS,
            FONT_BODY,
            FONT_DISPLAY,
            LOGO_MARK,
        ] {
            assert!(UiAssets::get(required).is_some(), "{required}");
        }
        for p in PWA_ICONS
            .iter()
            .chain(CUSTOMER_MODULES.iter())
            .chain([UI_JS, OPS_JS, STAFF_SHELL_JS, ANNOUNCER_JS, SW_REGISTER_JS].iter())
        {
            assert!(UiAssets::get(p).is_some(), "{p}");
        }
        for staff_only in [OPS_JS, STAFF_SHELL_JS, ANNOUNCER_JS, OPS_CSS] {
            assert!(
                !precache_urls("0123456789ab")
                    .iter()
                    .any(|u| u.ends_with(staff_only)),
                "{staff_only} is not precached for customers"
            );
        }
    }

    #[test]
    fn served_bodies_are_reduced_and_other_files_untouched() {
        for path in UiAssets::iter() {
            let source = UiAssets::get(&path).unwrap().data;
            let served = served_body(&path, &source);
            if path.ends_with(".css") || path.ends_with(".js") {
                assert!(
                    matches!(served, Cow::Owned(_)),
                    "{path}: the reducer must handle every pos-ui source"
                );
                assert!(served.len() < source.len(), "{path}");
            } else {
                assert!(matches!(served, Cow::Borrowed(_)), "{path}");
            }
            assert_eq!(served_len::<UiAssets>(&path), Some(served.len()));
        }
        assert_eq!(served_len::<UiAssets>("css/nope.css"), None);
    }

    #[tokio::test]
    async fn current_version_is_immutable_and_others_revalidate() {
        let app: Router = routes();
        let res = app
            .clone()
            .oneshot(Request::get(ui_url(BASE_CSS)).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()[header::CACHE_CONTROL], IMMUTABLE);
        assert!(
            res.headers()[header::CONTENT_TYPE]
                .to_str()
                .unwrap()
                .starts_with("text/css")
        );
        let etag = res.headers()[header::ETAG].clone();
        let body = to_bytes(res.into_body(), 1 << 20).await.unwrap();
        // Served minified: no comment, no indentation, same rules.
        assert!(body.starts_with(b"*,*::before,*::after{box-sizing:border-box}"));
        let source = UiAssets::get(BASE_CSS).unwrap().data;
        assert!(body.len() < source.len() && !body.windows(2).any(|w| w == b"/*"));
        // A page from a previous deploy asks with its old version: current file, revalidated.
        let old = asset_url("aaaaaaaaaaaa", SURFACE, BASE_CSS);
        let res = app
            .clone()
            .oneshot(Request::get(&old).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()[header::CACHE_CONTROL], REVALIDATE);
        let res = app
            .clone()
            .oneshot(
                Request::get(&old)
                    .header(header::IF_NONE_MATCH, etag)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NOT_MODIFIED);
        let res = app
            .clone()
            .oneshot(
                Request::get(ui_url("js/api.js"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.headers()[header::CONTENT_TYPE], "text/javascript");
        let res = app
            .clone()
            .oneshot(Request::get(ui_url(FONT_BODY)).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.headers()[header::CONTENT_TYPE], "font/woff2");
        assert_eq!(res.headers()[header::CACHE_CONTROL], IMMUTABLE);
        for missing in [
            "/assets/000000000000/ui/js/debug.js.map",
            "/assets/000000000000/ui/css/nope.css",
            "/assets/ui/css/base.css",
        ] {
            let res = app
                .clone()
                .oneshot(Request::get(missing).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::NOT_FOUND, "{missing}");
        }
    }

    /// F-CR-04 (5.1): a `{v}` or `{*path}` segment that is not valid UTF-8 answers the same empty
    /// 404 as an unknown file, never axum's English `text/plain` 400.
    #[tokio::test]
    async fn a_malformed_path_segment_is_a_404() {
        let app: Router = routes();
        for malformed in [
            "/assets/x/ui/%FF",
            "/assets/%FF/ui/css/base.css",
            "/assets/000000000000/ui/css/%C3%28.css",
        ] {
            let res = app
                .clone()
                .oneshot(Request::get(malformed).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::NOT_FOUND, "{malformed}");
            assert!(
                res.headers().get(header::CONTENT_TYPE).is_none(),
                "{malformed}"
            );
            let body = to_bytes(res.into_body(), 1 << 10).await.unwrap();
            assert!(body.is_empty(), "{malformed}: {body:?}");
        }
    }
}
