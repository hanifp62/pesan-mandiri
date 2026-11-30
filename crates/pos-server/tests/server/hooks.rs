#![cfg(test)]
//! `/_test/*` (BUILD_SPEC 5.7, 06 SEC-91): mounted only with `POS_ENV=test`; 404 in development
//! and production even for a well-formed same-origin request.

use axum::body::Body;
use axum::http::Request;
use pos_core::testing::{TestApp, read_json};
use serde_json::json;

use crate::common::{router, send};

/// A same-origin request for `host` (the CSRF guard passes, so only the router decides).
fn hook(method: &str, path: &str, host: &str, origin: &str, body: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(path)
        .header("host", host)
        .header("origin", origin)
        .header("sec-fetch-site", "same-origin")
        .header("content-type", "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

const HOOKS: [(&str, &str, &str); 4] = [
    ("POST", "/_test/advance-clock", r#"{"minutes":1}"#),
    ("POST", "/_test/run-jobs", "{}"),
    ("POST", "/_test/reset-limits", ""),
    ("GET", "/_test/fixtures", ""),
];

#[tokio::test]
async fn the_hooks_work_in_test_mode() {
    let app = TestApp::new().await;
    let r = router(&app);
    let (host, origin) = ("localhost:8080", "http://localhost:8080");

    let before = app.state.now_ms();
    let res = send(
        &r,
        hook(
            "POST",
            "/_test/advance-clock",
            host,
            origin,
            r#"{"minutes":16}"#,
        ),
    )
    .await;
    assert_eq!(res.status(), 204);
    assert_eq!(app.state.now_ms() - before, 16 * 60_000);
    let res = send(
        &r,
        hook(
            "POST",
            "/_test/advance-clock",
            host,
            origin,
            r#"{"ms":1500}"#,
        ),
    )
    .await;
    assert_eq!(res.status(), 204);
    assert_eq!(app.state.now_ms() - before, 16 * 60_000 + 1500);
    let res = send(
        &r,
        hook(
            "POST",
            "/_test/advance-clock",
            host,
            origin,
            r#"{"days":1}"#,
        ),
    )
    .await;
    assert_eq!(res.status(), 400, "the 06 name is renamed to minutes (5.8)");
    assert_eq!(read_json(res).await["error"]["code"], "INVALID_REQUEST");

    for body in [
        "",
        "{}",
        r#"{"job":"purge_pii"}"#,
        r#"{"job":"maintenance"}"#,
        r#"{"job":"housekeeping"}"#,
    ] {
        let res = send(&r, hook("POST", "/_test/run-jobs", host, origin, body)).await;
        assert_eq!(res.status(), 204, "run-jobs {body}");
    }
    let res = send(
        &r,
        hook(
            "POST",
            "/_test/run-jobs",
            host,
            origin,
            r#"{"job":"pii_purge"}"#,
        ),
    )
    .await;
    assert_eq!(res.status(), 400);

    let res = send(&r, hook("POST", "/_test/reset-limits", host, origin, "")).await;
    assert_eq!(res.status(), 204);

    let res = send(&r, hook("GET", "/_test/fixtures", host, origin, "")).await;
    assert_eq!(
        res.status(),
        404,
        "no fixture without POS_TEST_FIXTURES=true"
    );

    let fixture = TestApp::fixture().await;
    let res = send(
        &router(&fixture),
        hook("GET", "/_test/fixtures", host, origin, ""),
    )
    .await;
    assert_eq!(res.status(), 200);
    assert_eq!(res.headers()["cache-control"], "no-store");
    let data = read_json(res).await;
    assert_eq!(data["outlet_a"], "demo");
    assert_eq!(data["outlet_b"], "uji-b");
    assert_eq!(data["tables_a"].as_array().map(Vec::len), Some(10));
    assert_eq!(data["staff"].as_array().map(Vec::len), Some(6));
    assert!(data["item_a"].is_string() && data["opt_b1"].is_string());
    let hook_without_origin = Request::builder()
        .method("POST")
        .uri("/_test/reset-limits")
        .header("host", host)
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        send(&r, hook_without_origin).await.status(),
        403,
        "the hooks still pass the CSRF guard"
    );
}

#[tokio::test]
async fn the_hooks_are_404_in_development_and_production() {
    let development = TestApp::with_env(&[("POS_ENV", "development"), ("POS_DEMO", "true")]).await;
    let production = TestApp::with_env(&[
        ("POS_ENV", "production"),
        ("POS_PUBLIC_BASE_URL", "https://pos.example"),
        ("POS_DATA_LOCATION", "Indonesia (Jakarta)"),
    ])
    .await;
    for (app, host, origin) in [
        (&development, "localhost:8080", "http://localhost:8080"),
        (&production, "pos.example", "https://pos.example"),
    ] {
        let r = router(app);
        let before = app.state.now_ms();
        for (method, path, body) in HOOKS {
            let res = send(&r, hook(method, path, host, origin, body)).await;
            assert_eq!(
                res.status(),
                404,
                "{:?} {method} {path}",
                app.state.config.env
            );
        }
        assert_eq!(app.state.now_ms(), before, "the clock did not move");
        let res = send(
            &r,
            hook(
                "POST",
                "/_test/run-jobs",
                host,
                origin,
                &json!({}).to_string(),
            ),
        )
        .await;
        assert_eq!(res.status(), 404);
    }
}
