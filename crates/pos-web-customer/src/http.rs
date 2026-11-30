//! Response helpers shared by the page and API handlers: the cache policy of BUILD_SPEC 5.1 and
//! 5.3, `X-Robots-Tag` on token pages (06 SEC-05) and the `pm_dev` cookie of `CustomerDevice`
//! (06 SEC-15). Error pages of page routes are `pages::error_page`.

use axum::extract::Path;
use axum::extract::rejection::PathRejection;
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use maud::Markup;
use pos_core::http::CustomerDevice;
use pos_ui::layout::{PermissionsSet, page_response};

/// `X-Robots-Tag` of token pages, the receipt and their images (8.G, 06 SEC-05).
pub(crate) const ROBOTS: &str = "noindex, nofollow";

/// How a page may be cached (5.1, 5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cache {
    /// Order, receipt, table and privacy pages, their images and every error page.
    NoStore,
    /// The landing page, the counter menu, history and offline shells (revalidated each time).
    NoCache,
}

impl Cache {
    fn value(self) -> &'static str {
        match self {
            Self::NoStore => "no-store",
            Self::NoCache => "no-cache",
        }
    }
}

/// A path segment, or an empty string when it is not valid UTF-8 after percent-decoding: the
/// services then answer their not-found code, so a malformed token or slug is a 404 and never
/// a 400 (5.1), and it still counts toward `TokenProbe`.
pub(crate) fn segment(path: Result<Path<String>, PathRejection>) -> String {
    path.map(|Path(v)| v).unwrap_or_default()
}

/// Whether a page is a token page (its URL is a capability, 06 SEC-03, SEC-05).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Index {
    /// Public page.
    Allow,
    /// `X-Robots-Tag: noindex, nofollow`.
    Deny,
}

/// Adds the cache policy, the robots header of token pages and the device cookie when the
/// extractor created one.
pub(crate) fn finish(
    mut res: Response,
    cache: Cache,
    index: Index,
    device: &CustomerDevice,
) -> Response {
    let headers = res.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache.value()),
    );
    if index == Index::Deny {
        headers.insert(
            HeaderName::from_static("x-robots-tag"),
            HeaderValue::from_static(ROBOTS),
        );
    }
    if let Some(cookie) = &device.set_cookie {
        headers.append(header::SET_COOKIE, cookie.clone());
    }
    res
}

/// A 200 HTML page with the customer `Permissions-Policy` (8.G; pos-server adds the CSP).
pub(crate) fn page(
    markup: Markup,
    cache: Cache,
    index: Index,
    device: &CustomerDevice,
) -> Response {
    finish(
        page_response(markup, PermissionsSet::Default),
        cache,
        index,
        device,
    )
}

/// An HTML page with another status (the 404 and 410 pages of `/q/{token}`).
pub(crate) fn page_with_status(
    status: StatusCode,
    markup: Markup,
    index: Index,
    device: &CustomerDevice,
) -> Response {
    let mut res = page(markup, Cache::NoStore, index, device);
    *res.status_mut() = status;
    res
}

/// An error answer of a token image route, still `noindex` (06 SEC-05).
pub(crate) fn noindex(mut res: Response) -> Response {
    res.headers_mut().insert(
        HeaderName::from_static("x-robots-tag"),
        HeaderValue::from_static(ROBOTS),
    );
    res
}

/// Image and file responses of token routes: `no-store`, `noindex` and `nosniff`.
pub(crate) fn token_file(content_type: &'static str, body: Vec<u8>) -> Response {
    let mut res = (StatusCode::OK, body).into_response();
    let headers = res.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        HeaderName::from_static("x-robots-tag"),
        HeaderValue::from_static(ROBOTS),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    res
}
