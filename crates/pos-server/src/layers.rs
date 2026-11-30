//! The 2.10 request pipeline (outermost first) and the 8.G response headers.
//!
//! | Step | Layer |
//! |---|---|
//! | 1 | `SetRequestIdLayer` (`x-request-id`, UUID) and `PropagateRequestIdLayer` |
//! | 2 | `SetSensitiveRequestHeadersLayer` (`Cookie`, `Authorization`, `Idempotency-Key`, `X-CSRF-Token`) |
//! | 3 | `TraceLayer`: method, route template (`MatchedPath`), status, `latency_ms`, `request_id`, `client_ip`, and `outlet_id` and `staff_id` once recorded; the events `http_response` and `http_failure`; never the raw path or query (06 SEC-03, SEC-77) |
//! | 4 | `CatchPanicLayer`: 500 with the generic INTERNAL copy, the payload is never sent or logged (06 SEC-75) |
//! | 5 | `pos_core::http::host_guard`: 421 HOST_NOT_ALLOWED, `/healthz` exempt (06 SEC-51) |
//! | 6 | `GlobalConcurrencyLimitLayer::new(512)` (one semaphore shared by every route) |
//! | 7 | `TimeoutLayer::with_status_code(408, 15 s)`: it bounds the time until the response head, so an SSE stream, whose head leaves at once, keeps its own lifetime |
//! | 8 | `pos_core::http::csrf_guard`: exact origin, the Midtrans webhook exempt (06 SEC-45) |
//! | 9 | `CompressionLayer` (the default predicate skips `text/event-stream` and images) |
//! | 10 | the 3 MiB ceiling of `body_ceiling`, applied while the body is read (a deviation from `RequestBodyLimitLayer`, see there); `DefaultBodyLimit::max(64 KiB)` on the router, the photo routes raise their own (pos-web-admin) |
//! | 11 | the 8.G headers, each only when the response has none (`if_not_present` semantics) |
//!
//! Step 11 needs the request path for three of its headers (`Cache-Control` on private paths,
//! the sandbox CSP of `/uploads/*`, `X-Robots-Tag`), which `SetResponseHeaderLayer` cannot see,
//! so it is one middleware with the same `if_not_present` rule. The same middleware also runs
//! once more outside step 1: 8.G asks for `nosniff`, `Referrer-Policy` and HSTS on every
//! response, including the answers that steps 4 to 9 produce themselves (500, 421, 408, 403).
//! For a router response that outer pass finds every header present and changes nothing.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{ConnectInfo, DefaultBodyLimit, MatchedPath, Request, State};
use axum::http::header::IntoHeaderName;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Response, StatusCode, header};
use axum::middleware::{Next, from_fn, from_fn_with_state, map_request};
use axum::response::IntoResponse;
use axum::{RequestExt as _, Router};
use pos_core::config::TrustedProxy;
use pos_core::http::{CsrfConfig, HostConfig, client_ip, csrf_guard, host_guard};
use pos_core::{AppError, AppState, Config};
use pos_ui::layout::PermissionsSet;
use tower::ServiceBuilder;
use tower::limit::GlobalConcurrencyLimitLayer;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::classify::ServerErrorsFailureClass;
use tower_http::compression::CompressionLayer;
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::sensitive_headers::SetSensitiveRequestHeadersLayer;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::{MakeSpan, OnFailure, OnResponse, TraceLayer};
use tracing::Span;

/// 8.G `Content-Security-Policy` of every HTML response (exact; `; upgrade-insecure-requests`
/// is appended when `POS_COOKIE_SECURE=true`).
pub(crate) const HTML_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' blob:; font-src 'self'; connect-src 'self'; media-src 'self'; manifest-src 'self'; worker-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; require-trusted-types-for 'script'; trusted-types pm-sw";

/// `Content-Security-Policy` of `/uploads/*` (5.9, 06 SEC-57).
pub(crate) const UPLOAD_CSP: &str = "default-src 'none'; sandbox";

/// `X-Robots-Tag` of token pages, staff pages and the TV (8.G, 06 SEC-05).
pub(crate) const ROBOTS: &str = "noindex, nofollow";

/// `Cross-Origin-Resource-Policy` (8.G: JSON, SSE and `/uploads/*`).
pub(crate) const CORP: &str = "cross-origin-resource-policy";

const COOP: &str = "cross-origin-opener-policy";
const PERMISSIONS_POLICY: &str = "permissions-policy";
const X_ROBOTS_TAG: &str = "x-robots-tag";
const X_POWERED_BY: &str = "x-powered-by";

/// Step 10: the largest request body (the 3 MB photo plus its multipart framing fits).
const MAX_BODY_BYTES: usize = 3 * 1024 * 1024;
/// Step 10: the router default for every route that does not raise it.
const DEFAULT_BODY_BYTES: usize = 64 * 1024;
/// Step 6.
const CONCURRENCY: usize = 512;
/// Step 7.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// Wraps the merged router in the 2.10 pipeline (steps 1 to 11 outermost first, plus the outer
/// 8.G pass described in the module docs) and the 64 KiB default body limit.
pub(crate) fn apply(router: Router<AppState>, config: &Config) -> Router<AppState> {
    let headers = Arc::new(HeaderPolicy::from_config(config));
    let pipeline = ServiceBuilder::new()
        .layer(from_fn_with_state(Arc::clone(&headers), security_headers))
        .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
        .layer(PropagateRequestIdLayer::x_request_id())
        .layer(from_fn(bind_audit_request_id))
        .layer(SetSensitiveRequestHeadersLayer::new([
            header::COOKIE,
            header::AUTHORIZATION,
            HeaderName::from_static("idempotency-key"),
            HeaderName::from_static("x-csrf-token"),
        ]))
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(RequestSpan {
                    trusted: config.trusted_proxies.clone().into(),
                })
                .on_response(LogResponse)
                .on_failure(LogFailure),
        )
        .layer(CatchPanicLayer::custom(panic_response))
        .layer(from_fn_with_state(
            HostConfig::from_config(config),
            host_guard,
        ))
        .layer(GlobalConcurrencyLimitLayer::new(CONCURRENCY))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            REQUEST_TIMEOUT,
        ))
        .layer(from_fn_with_state(
            CsrfConfig::from_config(config),
            csrf_guard,
        ))
        .layer(CompressionLayer::new())
        .layer(map_request(body_ceiling))
        .layer(from_fn_with_state(headers, security_headers));
    router
        .layer(DefaultBodyLimit::max(DEFAULT_BODY_BYTES))
        .layer(pipeline)
}

/// Step 10: the 3 MiB ceiling of every request body. A body without a declared length
/// (chunked) is wrapped in the same `http_body_util::Limited` that `RequestBodyLimitLayer`
/// uses, so reading past 3 MiB fails with the `LengthLimitError` every axum extractor knows.
/// A declared `Content-Length` already bounds its body (hyper reads exactly that many bytes;
/// h2 checks the DATA frames against it), so it is not wrapped: one that declares at most
/// 3 MiB is inside the ceiling, and one that declares more is refused by the route's own
/// limit, which is smaller and stops reading first (`DefaultBodyLimit`: 64 KiB, the photo
/// routes 3 MB plus framing; every body in this workspace is read through such an extractor).
///
/// Deviation from 2.10 step 10, which names `RequestBodyLimitLayer::new(3 MiB)` (RT-02): that
/// layer answers a declared length over 3 MiB itself, before any route runs, with an English
/// `text/plain` "length limit exceeded" and no 5.8 body. Here such a request gets the route's
/// answer, the same as a chunked one: 413 JSON `PAYLOAD_TOO_LARGE` or `UPLOAD_TOO_LARGE` (5.8),
/// and for the no-JS photo form the item page with the C-24 copy (5.9, 06 SEC-56 "rejections
/// use copies C-23 and C-24"). Wrapping a declared length too would break that: when one
/// network read crosses both the route limit and the ceiling, the ceiling trips first, its
/// error reaches the multipart parser wrapped twice, and axum then reports a 500 that the
/// photo routes turn into 400 `INVALID_REQUEST`.
async fn body_ceiling(mut req: Request) -> Request {
    if req.headers().contains_key(header::CONTENT_LENGTH) {
        return req;
    }
    DefaultBodyLimit::max(MAX_BODY_BYTES).apply(&mut req);
    req.with_limited_body()
}

/// Step 3 span: method, route template, request id and client address (06 SEC-67 rule of
/// `pos_core::http::client_ip`); the raw path and query never enter a log line. It also
/// declares the 2.12 fields `outlet_id` and `staff_id` (06 SEC-77) empty: whoever resolves
/// the outlet or the staff session while the request runs records the internal id with
/// `tracing::Span::current().record("staff_id", ..)` (recording a name the span does not
/// declare is a silent no-op in `tracing`), and every later line of the request, the access
/// line included, carries it. A field nobody recorded is left out of the JSON, so a public
/// request never shows a staff id.
#[derive(Clone)]
struct RequestSpan {
    trusted: Arc<[TrustedProxy]>,
}

impl<B> MakeSpan<B> for RequestSpan {
    fn make_span(&mut self, req: &axum::http::Request<B>) -> Span {
        let route = req
            .extensions()
            .get::<MatchedPath>()
            .map_or("-", MatchedPath::as_str);
        let request_id = req
            .headers()
            .get("x-request-id")
            .and_then(|v| v.to_str().ok())
            .filter(|v| is_loggable_id(v))
            .unwrap_or("-");
        let peer = req
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ConnectInfo(addr)| addr.ip());
        let forwarded: Vec<&str> = req
            .headers()
            .get_all("x-forwarded-for")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .collect();
        let ip = client_ip(peer, &forwarded, &self.trusted);
        tracing::info_span!(
            "request",
            method = %req.method(),
            route,
            request_id,
            client_ip = %ip,
            outlet_id = tracing::field::Empty,
            staff_id = tracing::field::Empty,
        )
    }
}

/// A request id worth logging: the UUID of step 1, or a client-sent id of at most 64 letters,
/// digits, `-`, `_` or `.` (anything else is logged as `-`).
fn is_loggable_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Binds the sanitized `x-request-id` to task-local storage so `audit_log.request_id` captures
/// the HTTP request identifier for every audited write.
async fn bind_audit_request_id(req: Request, next: Next) -> axum::response::Response {
    let request_id = req
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .filter(|v| is_loggable_id(v))
        .map(str::to_owned);
    pos_core::repo::audit::with_request_id(request_id, next.run(req)).await
}

/// Step 3 access line: the event `http_response` with status and `latency_ms`, inside the
/// request span (2.12). A 5xx answer also gets the error line of [`LogFailure`].
#[derive(Clone, Copy)]
struct LogResponse;

impl<B> OnResponse<B> for LogResponse {
    fn on_response(self, response: &Response<B>, latency: Duration, _span: &Span) {
        tracing::info!(
            event = "http_response",
            status = response.status().as_u16(),
            latency_ms = millis(latency),
            "response"
        );
    }
}

/// Step 3 failure line (2.12 "error: 5xx"): the event `http_failure` at error level with the
/// failure class (`Status code: 500 Internal Server Error`) and `latency_ms`, inside the
/// request span; it replaces the default hook, whose line has no event name.
#[derive(Clone, Copy)]
struct LogFailure;

impl OnFailure<ServerErrorsFailureClass> for LogFailure {
    fn on_failure(&mut self, class: ServerErrorsFailureClass, latency: Duration, _span: &Span) {
        tracing::error!(
            event = "http_failure",
            classification = %class,
            latency_ms = millis(latency),
            "response failed"
        );
    }
}

/// Whole milliseconds, saturating.
fn millis(latency: Duration) -> u64 {
    u64::try_from(latency.as_millis()).unwrap_or(u64::MAX)
}

/// Step 4: a handler panic answers the generic 500 of 5.8 (`INTERNAL`, `no-store`). The panic
/// payload is dropped unread; the binary's panic hook logs only the location.
fn panic_response(_payload: Box<dyn std::any::Any + Send + 'static>) -> axum::response::Response {
    AppError::internal("a request handler panicked").into_response()
}

/// The 8.G values that depend on the configuration.
pub(crate) struct HeaderPolicy {
    html_csp: HeaderValue,
    hsts: Option<HeaderValue>,
}

impl HeaderPolicy {
    /// The HTML CSP (with `upgrade-insecure-requests` when `POS_COOKIE_SECURE=true`) and HSTS
    /// (`max-age=<POS_HSTS_MAX_AGE>` only when secure and above 0, 06 SEC-73).
    pub(crate) fn from_config(cfg: &Config) -> Self {
        let csp = if cfg.cookie_secure {
            format!("{HTML_CSP}; upgrade-insecure-requests")
        } else {
            HTML_CSP.to_owned()
        };
        let hsts = (cfg.cookie_secure && cfg.hsts_max_age > 0)
            .then(|| format!("max-age={}", cfg.hsts_max_age))
            .and_then(|v| HeaderValue::from_str(&v).ok());
        Self {
            html_csp: HeaderValue::from_str(&csp)
                .unwrap_or_else(|_| HeaderValue::from_static(HTML_CSP)),
            hsts,
        }
    }

    /// Applies 8.G to one response. Never sent: `Server`, `X-Powered-By`, `Access-Control-*`
    /// (06 SEC-46). Every other header is set only when the response has none, so a page's own
    /// `Permissions-Policy` (`pos_ui::layout::page_response`), `Cache-Control`, `X-Robots-Tag`
    /// or image CSP is never duplicated or contradicted.
    pub(crate) fn apply(&self, class: PathClass, h: &mut HeaderMap) {
        h.remove(header::SERVER);
        h.remove(X_POWERED_BY);
        let cors: Vec<HeaderName> = h
            .keys()
            .filter(|k| k.as_str().starts_with("access-control-"))
            .cloned()
            .collect();
        for name in cors {
            h.remove(name);
        }
        set_default(
            h,
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        );
        set_default(
            h,
            header::REFERRER_POLICY,
            HeaderValue::from_static("same-origin"),
        );
        if let Some(hsts) = &self.hsts {
            set_default(h, header::STRICT_TRANSPORT_SECURITY, hsts.clone());
        }
        if class.uploads {
            set_default(
                h,
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_static(UPLOAD_CSP),
            );
        }
        if content_type_is(h, "text/html") {
            set_default(h, header::CONTENT_SECURITY_POLICY, self.html_csp.clone());
            set_default(h, header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
            set_default(h, COOP, HeaderValue::from_static("same-origin"));
        }
        set_default(
            h,
            PERMISSIONS_POLICY,
            HeaderValue::from_static(PermissionsSet::Default.header_value()),
        );
        if class.private {
            set_default(
                h,
                header::CACHE_CONTROL,
                HeaderValue::from_static("no-store"),
            );
        }
        if class.uploads
            || content_type_is(h, "application/json")
            || content_type_is(h, "text/event-stream")
        {
            set_default(h, CORP, HeaderValue::from_static("same-origin"));
        }
        if class.robots {
            set_default(h, X_ROBOTS_TAG, HeaderValue::from_static(ROBOTS));
        }
    }
}

/// What the request path says about the 8.G and 5.1 defaults.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PathClass {
    /// `Cache-Control: no-store` unless the handler chose: the APIs, token pages, staff pages,
    /// the TV, the test hooks and the health checks (05 8.4, 06 SEC-05).
    pub(crate) private: bool,
    /// `X-Robots-Tag: noindex, nofollow`: token pages, staff pages and the TV (8.G).
    pub(crate) robots: bool,
    /// `/uploads/*`: the sandbox CSP and CORP (5.9).
    pub(crate) uploads: bool,
}

impl PathClass {
    /// Classifies a request path.
    pub(crate) fn of(path: &str) -> Self {
        let staff = path == "/staff" || path.starts_with("/staff/");
        let token_page = ["/q/", "/pesanan/", "/r/"]
            .iter()
            .any(|p| path.starts_with(p));
        let tv = path.starts_with("/tv/");
        Self {
            private: staff
                || token_page
                || tv
                || path.starts_with("/api/")
                || path.starts_with("/_test/")
                || matches!(path, "/healthz" | "/readyz"),
            robots: staff || token_page || tv,
            uploads: path.starts_with("/uploads/"),
        }
    }
}

/// Step 11 (and the outer pass): the 8.G headers with `if_not_present` semantics.
async fn security_headers(
    State(policy): State<Arc<HeaderPolicy>>,
    req: Request,
    next: Next,
) -> axum::response::Response {
    let class = PathClass::of(req.uri().path());
    let mut res = next.run(req).await;
    policy.apply(class, res.headers_mut());
    res
}

fn set_default(h: &mut HeaderMap, name: impl IntoHeaderName, value: HeaderValue) {
    h.entry(name).or_insert(value);
}

/// `true` when the `Content-Type` media type starts with `prefix` (ASCII case-insensitive).
fn content_type_is(h: &HeaderMap, prefix: &str) -> bool {
    h.get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.trim_start()
                .get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use axum::body::{Body, Bytes};
    use axum::routing::{get, post};
    use pos_core::testing::TestApp;
    use tower::ServiceExt as _;

    use super::*;

    /// Every byte the subscriber wrote (the binary writes the same lines to stdout).
    #[derive(Clone, Default)]
    struct Lines(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Lines {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0
                .lock()
                .map_err(|_| std::io::Error::other("log buffer poisoned"))?
                .extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Lines {
        fn json(&self) -> Vec<serde_json::Value> {
            let bytes = self.0.lock().expect("log buffer").clone();
            String::from_utf8(bytes)
                .expect("utf-8 log")
                .lines()
                .map(|l| serde_json::from_str(l).expect("one JSON object per line"))
                .collect()
        }
    }

    /// A request with the `TestApp` host (step 5) that passes the CSRF guard (step 8).
    fn req(method: &str, uri: &str, body: Body) -> Request {
        axum::http::Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "localhost:8080")
            .header("sec-fetch-site", "same-origin")
            .body(body)
            .expect("request")
    }

    /// VC-02, RT-04 (2.12, 06 SEC-77): through the binary's own subscriber, the access line is
    /// the event `http_response`, and it carries `outlet_id` and `staff_id` once something
    /// recorded them on the request span, and neither when nothing did; a 5xx also writes the
    /// event `http_failure` at error level.
    #[tokio::test]
    async fn the_access_line_names_its_event_and_carries_the_recorded_identity() {
        let app = TestApp::empty().await;
        let routes = Router::new()
            .route(
                "/whoami",
                get(|| async {
                    let span = Span::current();
                    span.record("outlet_id", "outlet-3");
                    span.record("staff_id", "staff-7");
                    span.record("pin", "123456");
                    "ok"
                }),
            )
            .route("/public", get(|| async { "ok" }))
            .route("/boom", get(|| async { StatusCode::INTERNAL_SERVER_ERROR }));
        let router = apply(routes, &app.state.config).with_state(app.state.clone());
        let lines = Lines::default();
        let sink = lines.clone();
        let subscriber =
            crate::json_subscriber(tracing_subscriber::EnvFilter::new("info"), move || {
                sink.clone()
            });
        // With a single registered dispatcher, tracing caches a callsite's interest from the
        // thread that reaches it first; a parallel test thread (no subscriber) would cache the
        // request span as disabled for this one too. A second registered dispatcher makes it
        // combine the interest of all of them instead.
        let _second = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
        let _guard = tracing::subscriber::set_default(subscriber);
        for (uri, status) in [("/whoami", 200), ("/public", 200), ("/boom", 500)] {
            let res = router
                .clone()
                .oneshot(req("GET", uri, Body::empty()))
                .await
                .expect("infallible");
            assert_eq!(res.status(), status, "{uri}");
        }

        let logged = lines.json();
        let access = |route: &str| {
            logged
                .iter()
                .find(|v| v["event"] == "http_response" && v["span"]["route"] == route)
                .cloned()
                .unwrap_or_else(|| panic!("access line of {route}: {logged:?}"))
        };
        let me = access("/whoami");
        assert_eq!(me["message"], "response");
        assert_eq!(me["level"], "INFO");
        assert_eq!(me["status"], 200);
        assert!(me["latency_ms"].is_u64(), "{me}");
        assert_eq!(me["span"]["staff_id"], "staff-7", "{me}");
        assert_eq!(me["span"]["outlet_id"], "outlet-3", "{me}");
        assert!(
            me["span"].get("pin").is_none(),
            "a name the span does not declare is never recorded: {me}"
        );
        let public = access("/public");
        assert!(
            public["span"].get("staff_id").is_none() && public["span"].get("outlet_id").is_none(),
            "left out when nothing recorded them: {public}"
        );
        assert_eq!(access("/boom")["status"], 500);
        let failure = logged
            .iter()
            .find(|v| v["event"] == "http_failure")
            .unwrap_or_else(|| panic!("the 5xx error line: {logged:?}"));
        assert_eq!(failure["level"], "ERROR");
        assert_eq!(failure["span"]["route"], "/boom");
        assert_eq!(
            failure["classification"],
            "Status code: 500 Internal Server Error"
        );
    }

    /// Step 10: a body without a declared length is still cut off at 3 MiB, even on a route
    /// that switched its own limit off (the backstop for any reader without an extractor).
    #[tokio::test]
    async fn a_body_without_a_declared_length_stops_at_the_ceiling() {
        let app = TestApp::empty().await;
        let routes = Router::new().route(
            "/sink",
            post(|body: Bytes| async move { body.len().to_string() })
                .layer(DefaultBodyLimit::disable()),
        );
        let router = apply(routes, &app.state.config).with_state(app.state.clone());
        let chunked = |bytes: usize| req("POST", "/sink", Body::from(vec![b'x'; bytes]));
        let res = router
            .clone()
            .oneshot(chunked(MAX_BODY_BYTES))
            .await
            .expect("infallible");
        assert_eq!(res.status(), StatusCode::OK, "exactly 3 MiB is read");
        let res = router
            .clone()
            .oneshot(chunked(MAX_BODY_BYTES + 1))
            .await
            .expect("infallible");
        assert_eq!(
            res.status(),
            StatusCode::PAYLOAD_TOO_LARGE,
            "one byte more is not"
        );
    }

    fn policy(secure: bool, hsts: u64) -> HeaderPolicy {
        let csp = if secure {
            format!("{HTML_CSP}; upgrade-insecure-requests")
        } else {
            HTML_CSP.to_owned()
        };
        HeaderPolicy {
            html_csp: HeaderValue::from_str(&csp).unwrap(),
            hsts: (secure && hsts > 0)
                .then(|| HeaderValue::from_str(&format!("max-age={hsts}")).unwrap()),
        }
    }

    #[test]
    fn paths_are_classified_by_their_prefix() {
        let staff = PathClass::of("/staff/kasir");
        assert!(staff.private && staff.robots && !staff.uploads);
        assert_eq!(PathClass::of("/staff"), staff);
        for token_page in ["/q/abc", "/pesanan/abc", "/pesanan/abc/qris.png", "/r/abc"] {
            let c = PathClass::of(token_page);
            assert!(c.private && c.robots, "{token_page}");
        }
        let tv = PathClass::of("/tv/demo");
        assert!(tv.private && tv.robots);
        let api = PathClass::of("/api/outlets/demo/menu");
        assert!(api.private && !api.robots);
        for public in [
            "/",
            "/o/demo",
            "/riwayat",
            "/privasi",
            "/offline",
            "/sw.js",
            "/assets/x/ui/a.css",
        ] {
            assert_eq!(PathClass::of(public), PathClass::default(), "{public}");
        }
        assert!(PathClass::of("/uploads/x.jpg").uploads);
        assert!(
            !PathClass::of("/staffing").private,
            "a prefix needs the slash"
        );
        assert!(PathClass::of("/healthz").private && PathClass::of("/readyz").private);
    }

    #[test]
    fn headers_are_only_added_when_absent() {
        let mut h = HeaderMap::new();
        h.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/html; charset=utf-8"),
        );
        h.insert(
            PERMISSIONS_POLICY,
            HeaderValue::from_static(PermissionsSet::Kasir.header_value()),
        );
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        h.insert(header::SERVER, HeaderValue::from_static("hyper"));
        h.insert(
            HeaderName::from_static("access-control-allow-origin"),
            HeaderValue::from_static("*"),
        );
        policy(false, 0).apply(PathClass::of("/staff/kasir"), &mut h);
        assert_eq!(h[header::CONTENT_SECURITY_POLICY], HTML_CSP);
        assert_eq!(h[header::X_FRAME_OPTIONS], "DENY");
        assert_eq!(h[COOP], "same-origin");
        assert_eq!(h[PERMISSIONS_POLICY], PermissionsSet::Kasir.header_value());
        assert_eq!(
            h[header::CACHE_CONTROL],
            "no-cache",
            "the handler's choice stays"
        );
        assert_eq!(h[X_ROBOTS_TAG], ROBOTS);
        assert!(h.get(header::SERVER).is_none());
        assert!(h.get("access-control-allow-origin").is_none());
        assert!(h.get(header::STRICT_TRANSPORT_SECURITY).is_none());
        assert!(h.get(CORP).is_none(), "CORP is for JSON, SSE and uploads");
        assert_eq!(h.get_all(header::CONTENT_SECURITY_POLICY).iter().count(), 1);
    }

    #[test]
    fn secure_cookies_add_upgrade_and_opt_in_hsts() {
        let mut h = HeaderMap::new();
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static("TEXT/HTML"));
        policy(true, 300).apply(PathClass::default(), &mut h);
        assert_eq!(
            h[header::CONTENT_SECURITY_POLICY],
            format!("{HTML_CSP}; upgrade-insecure-requests").as_str()
        );
        assert_eq!(h[header::STRICT_TRANSPORT_SECURITY], "max-age=300");
        let mut h = HeaderMap::new();
        policy(true, 0).apply(PathClass::default(), &mut h);
        assert!(
            h.get(header::STRICT_TRANSPORT_SECURITY).is_none(),
            "0 means off"
        );
        assert!(h.get(header::CONTENT_SECURITY_POLICY).is_none(), "not HTML");
    }

    #[test]
    fn json_streams_and_uploads_get_corp_and_uploads_the_sandbox() {
        for ct in ["application/json", "text/event-stream"] {
            let mut h = HeaderMap::new();
            h.insert(header::CONTENT_TYPE, HeaderValue::from_static(ct));
            policy(false, 0).apply(PathClass::of("/api/x"), &mut h);
            assert_eq!(h[CORP], "same-origin", "{ct}");
            assert_eq!(h[header::CACHE_CONTROL], "no-store");
        }
        let mut h = HeaderMap::new();
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html"));
        policy(false, 0).apply(PathClass::of("/uploads/x.jpg"), &mut h);
        assert_eq!(
            h[header::CONTENT_SECURITY_POLICY],
            UPLOAD_CSP,
            "the sandbox wins on /uploads"
        );
        assert_eq!(h[CORP], "same-origin");
    }

    #[test]
    fn only_tame_request_ids_are_logged() {
        assert!(is_loggable_id("3fa2c1b9-d0e4-4a5b-9c1d-2e3f4a5b6c7d"));
        assert!(!is_loggable_id(""));
        assert!(!is_loggable_id("a b"));
        assert!(!is_loggable_id(&"x".repeat(65)));
        assert!(!is_loggable_id("id\"}"));
    }
}
