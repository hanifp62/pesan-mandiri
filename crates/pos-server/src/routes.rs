//! The pos-server routes of BUILD_SPEC 5.7 (05 7.6 with the 5.7 changes) and the 404 fallback.
//!
//! | Route | Answer |
//! |---|---|
//! | `GET /healthz` | 200 `ok` (liveness; the `Host` check skips it) |
//! | `GET /readyz` | 200 `ok`, or 503 once shutdown started or when the database ping fails |
//! | `GET /robots.txt` | `User-agent: *` and `Disallow: /` |
//! | `GET /favicon.ico` | the 192 px PWA icon |
//! | `GET /uploads/{name}` | a menu photo; `name` must match `^[0-9a-f-]{36}\.jpg$` (5.9) |
//! | `GET /sw.js`, `GET /manifest.webmanifest` | the PWA files of 9.5, `no-cache` |
//! | `POST /api/payments/midtrans/notify` | the raw body to `payments::handle_midtrans_notification` |
//! | `GET /_ui`, `GET /_ui/pelanggan` | the pos-ui styleguide, demo mode only (ui-contract D8) |
//! | `POST /_test/advance-clock`, `/_test/run-jobs`, `/_test/reset-limits`, `GET /_test/fixtures` | only with `POS_ENV=test`; otherwise not mounted, so 404 (06 SEC-91) |

use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use pos_core::config::AppEnv;
use pos_core::http::{ClientIp, MIDTRANS_WEBHOOK_PATH, json_response, parse_json};
use pos_core::services::payments::{self, NotificationAck};
use pos_core::{AppError, AppState, ErrorCode, seed, upload};
use pos_ui::assets::UiAssets;
use pos_ui::layout::{PermissionsSet, page_response};
use pos_ui::{PageError, Surface};
use serde_json::Value;

use crate::jobs::Job;
use crate::layers::{CORP, UPLOAD_CSP};

/// `robots.txt` (5.7): capability URLs must never be indexed.
pub(crate) const ROBOTS_TXT: &str = "User-agent: *\nDisallow: /\n";

/// The routes of this crate for `state` (the PWA files are rendered once for its version;
/// the styleguide and the test hooks are mounted only in demo and test mode).
pub(crate) fn router(state: &AppState) -> Router<AppState> {
    let pwa = Arc::new(Pwa::for_state(state));
    let worker = Arc::clone(&pwa);
    let mut router = Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .route("/robots.txt", get(robots_txt))
        .route("/favicon.ico", get(favicon))
        .route("/uploads/{name}", get(upload_file))
        .route(
            "/sw.js",
            get(move || {
                let body = worker.service_worker.clone();
                async move { pwa_file("text/javascript; charset=utf-8", body) }
            }),
        )
        .route(
            "/manifest.webmanifest",
            get(move || {
                let body = pwa.manifest.clone();
                async move { pwa_file("application/manifest+json", body) }
            }),
        )
        .route(MIDTRANS_WEBHOOK_PATH, post(midtrans_notify));
    if state.config.demo {
        router = router
            .route("/_ui", get(styleguide))
            .route("/_ui/pelanggan", get(styleguide_customer));
    }
    if state.config.env == AppEnv::Test {
        router = router.merge(test_hooks());
    }
    router
}

/// The URLs the service worker precaches (9.5, ui-contract D7 and 17): the pos-ui list, then
/// `/offline`, then every file of the customer crate, all under `/assets/{v}/`.
pub(crate) fn precache_urls(version: &str) -> Vec<String> {
    let mut urls = pos_ui::assets::precache_urls(version);
    urls.push("/offline".to_owned());
    urls.extend(pos_web_customer::precache_urls(version));
    urls
}

/// `/sw.js` and `/manifest.webmanifest`, rendered once per process (the version is fixed).
struct Pwa {
    service_worker: Bytes,
    manifest: Bytes,
}

impl Pwa {
    fn for_state(state: &AppState) -> Self {
        let version = state.asset_version();
        let service_worker = if state.config.sw_kill {
            // 9.5 item 5, 06 SEC-62: deletes every `pm-` cache and unregisters itself
            pos_ui::pwa::service_worker_kill_js()
        } else {
            pos_ui::pwa::service_worker_js(version, &precache_urls(version))
        };
        Self {
            service_worker: Bytes::from(service_worker),
            manifest: Bytes::from(pos_ui::pwa::manifest_json(version)),
        }
    }
}

/// A PWA file: `no-cache`, so a new deploy reaches every browser (06 SEC-62); never
/// `Service-Worker-Allowed` (scope `/` is the script's own).
fn pwa_file(content_type: &'static str, body: Bytes) -> Response {
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        body,
    )
        .into_response()
}

fn text(status: StatusCode, cache: &'static str, body: &'static str) -> Response {
    (
        status,
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::CACHE_CONTROL, cache),
        ],
        body,
    )
        .into_response()
}

/// `GET /healthz`: liveness (05 7.6); exempt from the `Host` check (06 SEC-51).
async fn healthz() -> Response {
    text(StatusCode::OK, "no-store", "ok")
}

/// `GET /readyz`: 503 from the shutdown signal on (graceful-shutdown skill: readiness flips
/// first) and while the database does not answer.
async fn readyz(State(s): State<AppState>) -> Response {
    if !s.is_shutting_down() && s.db.ping().await {
        text(StatusCode::OK, "no-store", "ok")
    } else {
        text(StatusCode::SERVICE_UNAVAILABLE, "no-store", "unavailable")
    }
}

async fn robots_txt() -> Response {
    text(StatusCode::OK, "public, max-age=86400", ROBOTS_TXT)
}

/// `GET /favicon.ico`: the 192 px PWA icon (PNG; every browser accepts it there), revalidated
/// with its ETag like any asset outside the current version.
async fn favicon(headers: HeaderMap) -> Response {
    pos_ui::assets::serve::<UiAssets>(pos_ui::assets::PWA_ICONS[0], None, &headers)
}

/// `GET /uploads/{name}` (5.9, 06 SEC-57): only `^[0-9a-f-]{36}\.jpg$` names inside
/// `POS_UPLOAD_DIR`, so no path segment, dot or other extension ever reaches the filesystem.
/// The name is never reused (uuid), so the file is immutable.
async fn upload_file(
    State(s): State<AppState>,
    name: Result<Path<String>, PathRejection>,
) -> Response {
    let Ok(Path(name)) = name else {
        return upload_not_found();
    };
    if !upload::is_upload_name(&name) {
        return upload_not_found();
    }
    match tokio::fs::read(s.config.upload_dir.join(&name)).await {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, "image/jpeg"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (header::CONTENT_SECURITY_POLICY, UPLOAD_CSP),
                (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
            ],
            [(CORP, "same-origin")],
            bytes,
        )
            .into_response(),
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(event = "upload_read_failed", error = %e, "upload read failed");
            }
            upload_not_found()
        }
    }
}

fn upload_not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        [
            (header::CONTENT_SECURITY_POLICY, UPLOAD_CSP),
            (header::CACHE_CONTROL, "no-store"),
        ],
    )
        .into_response()
}

/// `POST /api/payments/midtrans/notify` (7.3): the raw bytes (never a parsed body) and the
/// client address go to pos-core, which verifies, stores and acknowledges. A body over the
/// 64 KiB router limit answers the service's own 413 (empty body, `no-store`).
async fn midtrans_notify(
    State(s): State<AppState>,
    ClientIp(ip): ClientIp,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    match body {
        Ok(raw) => payments::handle_midtrans_notification(&s, &raw, ip)
            .await
            .into_response(),
        Err(rejection) if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            NotificationAck::TOO_LARGE.into_response()
        }
        Err(_) => NotificationAck::MALFORMED.into_response(),
    }
}

/// `GET /_ui` (demo only): every token, component and state of pos-ui (ui-contract 14, D8).
async fn styleguide() -> Response {
    styleguide_page(page_response(
        pos_ui::styleguide::styleguide(),
        PermissionsSet::Default,
    ))
}

/// `GET /_ui/pelanggan` (demo only): the storefront section with exactly the customer CSS.
async fn styleguide_customer() -> Response {
    styleguide_page(page_response(
        pos_ui::styleguide::styleguide_customer(),
        PermissionsSet::Default,
    ))
}

fn styleguide_page(mut res: Response) -> Response {
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-cache"),
    );
    res
}

/// The 404 fallback (05 7.6): JSON `NOT_FOUND` under `/api/`, otherwise the error page of the
/// path's surface (staff, TV or customer), both `no-store`.
pub(crate) async fn not_found(uri: Uri) -> Response {
    let path = uri.path();
    let error = AppError::coded(ErrorCode::NotFound);
    if path.starts_with("/api/") {
        return error.into_response();
    }
    let surface = if path == "/staff" || path.starts_with("/staff/") {
        Surface::Staff
    } else if path.starts_with("/tv/") {
        Surface::Display
    } else {
        Surface::Customer
    };
    PageError::from(error).on(surface).into_response()
}

/// The test hooks of 5.7 (06 SEC-91), mounted only when `POS_ENV=test`. They still pass the
/// `Host` and CSRF guards like every other route.
fn test_hooks() -> Router<AppState> {
    Router::new()
        .route("/_test/advance-clock", post(advance_clock))
        .route("/_test/run-jobs", post(run_jobs))
        .route("/_test/reset-limits", post(reset_limits))
        .route("/_test/fixtures", get(fixtures))
}

/// `POST /_test/advance-clock` with `{"minutes": n}` or `{"ms": n}` (n at least 0): moves the
/// business clock forward; 204.
async fn advance_clock(State(s): State<AppState>, body: Bytes) -> Result<StatusCode, AppError> {
    let ms = advance_ms(&body)?;
    s.clock.advance(ms);
    tracing::info!(event = "test_clock_advanced", ms, "test clock advanced");
    Ok(StatusCode::NO_CONTENT)
}

/// The milliseconds of an advance-clock body; anything else is 400 INVALID_REQUEST.
pub(crate) fn advance_ms(body: &[u8]) -> Result<i64, AppError> {
    let v: Value = parse_json(body)?;
    let obj = v.as_object().ok_or_else(invalid_request)?;
    let ms = match (obj.len(), obj.get("minutes"), obj.get("ms")) {
        (1, Some(minutes), None) => minutes
            .as_i64()
            .filter(|m| *m >= 0)
            .and_then(|m| m.checked_mul(60_000)),
        (1, None, Some(ms)) => ms.as_i64().filter(|ms| *ms >= 0),
        _ => None,
    };
    ms.ok_or_else(invalid_request)
}

/// `POST /_test/run-jobs`: `{}` (or no body) runs `announce_held`, `process_payment_events`,
/// `sweep_expired` and `day_rollover` in that order (the order of `TestApp::run_jobs`);
/// `{"job": "<2.11 job name>"}` runs only that job. 204, or the job's error.
async fn run_jobs(State(s): State<AppState>, body: Bytes) -> Result<StatusCode, AppError> {
    for job in jobs_to_run(&body)? {
        job.run(&s).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The jobs a run-jobs body names; an unknown name or key is 400 INVALID_REQUEST.
pub(crate) fn jobs_to_run(body: &[u8]) -> Result<Vec<Job>, AppError> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(Job::CYCLE.to_vec());
    }
    let v: Value = parse_json(body)?;
    let obj = v.as_object().ok_or_else(invalid_request)?;
    match (obj.len(), obj.get("job")) {
        (0, _) => Ok(Job::CYCLE.to_vec()),
        (1, Some(Value::String(name))) => Job::parse(name)
            .map(|job| vec![job])
            .ok_or_else(invalid_request),
        _ => Err(invalid_request()),
    }
}

/// `POST /_test/reset-limits`: clears every rate-limit bucket (4.5); 204.
async fn reset_limits(State(s): State<AppState>) -> StatusCode {
    s.limiter.reset();
    StatusCode::NO_CONTENT
}

/// `GET /_test/fixtures` (3.9.3): the fixture ids, tokens and PINs for the 06 harness
/// (NOT_FOUND unless `POS_TEST_FIXTURES=true` seeded them).
async fn fixtures(State(s): State<AppState>) -> Result<Response, AppError> {
    Ok(json_response(
        StatusCode::OK,
        &seed::test_fixture_data(&s).await?,
    ))
}

fn invalid_request() -> AppError {
    AppError::coded(ErrorCode::InvalidRequest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advance_clock_takes_minutes_or_ms() {
        assert_eq!(advance_ms(br#"{"minutes":16}"#).unwrap(), 16 * 60_000);
        assert_eq!(advance_ms(br#"{"ms":1500}"#).unwrap(), 1500);
        assert_eq!(advance_ms(br#"{"minutes":0}"#).unwrap(), 0);
        for bad in [
            &br#"{}"#[..],
            br#"{"minutes":1,"ms":1}"#,
            br#"{"days":1}"#,
            br#"{"minutes":-1}"#,
            br#"{"minutes":"5"}"#,
            br#"{"minutes":1.5}"#,
            br#"[1]"#,
            b"",
            b"minutes=5",
        ] {
            let err = advance_ms(bad).unwrap_err();
            assert_eq!(err.error_code(), ErrorCode::InvalidRequest, "{bad:?}");
        }
        let huge = format!(r#"{{"minutes":{}}}"#, i64::MAX);
        assert!(advance_ms(huge.as_bytes()).is_err(), "overflow is refused");
    }

    #[test]
    fn run_jobs_defaults_to_the_test_app_cycle() {
        assert_eq!(jobs_to_run(b"").unwrap(), Job::CYCLE.to_vec());
        assert_eq!(jobs_to_run(b" \n").unwrap(), Job::CYCLE.to_vec());
        assert_eq!(jobs_to_run(b"{}").unwrap(), Job::CYCLE.to_vec());
        assert_eq!(
            Job::CYCLE.map(Job::name),
            [
                "announce_held",
                "process_payment_events",
                "sweep_expired",
                "day_rollover"
            ]
        );
        assert_eq!(
            jobs_to_run(br#"{"job":"purge_pii"}"#).unwrap(),
            vec![Job::PurgePii]
        );
        for job in Job::ALL {
            let body = format!(r#"{{"job":"{}"}}"#, job.name());
            assert_eq!(jobs_to_run(body.as_bytes()).unwrap(), vec![job]);
        }
        for bad in [
            &br#"{"job":"pii_purge"}"#[..],
            br#"{"job":1}"#,
            br#"{"jobs":"purge_pii"}"#,
            br#"{"job":"purge_pii","x":1}"#,
            b"[]",
        ] {
            assert!(jobs_to_run(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_precache_list_is_ui_then_offline_then_customer() {
        let v = "0123456789ab";
        let list = precache_urls(v);
        let ui = pos_ui::assets::precache_urls(v);
        assert_eq!(&list[..ui.len()], &ui[..]);
        assert_eq!(list[ui.len()], "/offline");
        assert_eq!(
            &list[ui.len() + 1..],
            &pos_web_customer::precache_urls(v)[..]
        );
        assert!(
            list.iter()
                .all(|u| u == "/offline" || u.starts_with("/assets/0123456789ab/"))
        );
    }
}
