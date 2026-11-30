#![cfg(test)]
//! The real binary (BUILD_SPEC 12.8 AC, 2.11, 2.12, 8.C): the demo start with its links and
//! JSON logs (route templates, security events, no secret), the asset version across a restart,
//! demo data without `POS_DEMO` (exit 2), a production start that hides `/_test/*`, and the
//! 2.9 file modes.

use std::time::Duration;

use crate::common::{Server, client};

/// The `url` of the first demo link log line whose label starts with `label`.
fn demo_link(logs: &str, label: &str) -> Option<String> {
    logs.lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["event"] == "demo_link")
        .find(|v| v["label"].as_str().is_some_and(|s| s.starts_with(label)))
        .and_then(|v| v["url"].as_str().map(str::to_owned))
}

/// `const VERSION = "...";` of `/sw.js`.
async fn worker_version(client: &reqwest::Client, base: &str) -> String {
    let worker = client
        .get(format!("{base}/sw.js"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let start = worker.find("const VERSION = \"").expect("VERSION") + "const VERSION = \"".len();
    worker[start..start + 12].to_owned()
}

#[tokio::test]
async fn the_demo_start_logs_its_links_and_keeps_secrets_out_of_the_logs() {
    let http = client();
    let mut server = Server::start(&[("POS_ENV", "development"), ("POS_DEMO", "true")]);
    server.wait_healthy(&http).await;
    let base = server.base();
    let logs = server.logs();

    let table = demo_link(&logs, "Pelanggan Meja 5").expect("the Meja 5 link is printed");
    let token = table
        .strip_prefix(&format!("{base}/q/"))
        .expect("a local table QR link")
        .to_owned();
    assert_eq!(token.len(), 16, "a 96-bit table token");
    for (label, path) in [
        ("Pelanggan di konter", "/o/demo"),
        ("Masuk staf", "/staff/login"),
        ("Kasir", "/staff/kasir"),
        ("Antrean dapur", "/staff/antrean"),
        ("Admin", "/staff/menu"),
        ("Layar antrean TV", "/tv/demo"),
    ] {
        let url = demo_link(&logs, label).unwrap_or_else(|| panic!("{label} link in {logs}"));
        assert_eq!(url, format!("{base}{path}"));
        let res = http.get(&url).send().await.unwrap();
        assert!(res.status().is_success(), "{label}: {}", res.status());
    }
    for secret in [
        "111111",
        "222222",
        "333333",
        pos_core::config::DEV_PIN_PEPPER,
    ] {
        assert!(
            !logs.contains(secret),
            "no PIN or pepper in the startup logs"
        );
    }

    // request logs: the route template, never the raw path with its token
    let res = http.get(&table).send().await.unwrap();
    assert_eq!(res.status(), 200);
    let res = http
        .get(format!("{base}/o/demo"))
        .header("host", "evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 421);
    let res = http
        .post(format!("{base}/api/orders/quote"))
        .header("sec-fetch-site", "cross-site")
        .header("content-type", "application/json")
        .body("{}")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 403);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let logs = server.logs();
    let responses: Vec<&str> = logs
        .lines()
        .filter(|l| l.contains("\"message\":\"response\""))
        .collect();
    assert!(
        responses
            .iter()
            .any(|l| l.contains("\"route\":\"/q/{table_token}\"")),
        "the template is logged: {logs}"
    );
    assert!(
        responses.iter().all(|l| !l.contains(&token)),
        "no request line carries the token"
    );
    assert!(
        responses
            .iter()
            .all(|l| l.contains("\"event\":\"http_response\"")
                && l.contains("\"latency_ms\"")
                && l.contains("\"request_id\"")
                && l.contains("\"client_ip\"")),
        "2.12 fields, the event name included (06 SEC-77): {responses:?}"
    );
    for event in ["host_rejected", "csrf_rejected"] {
        let line = logs
            .lines()
            .find(|l| l.contains(&format!("\"event\":\"{event}\"")))
            .unwrap_or_else(|| panic!("{event} logged: {logs}"));
        assert!(line.contains("\"security\":true"), "{line}");
    }
    assert!(
        !logs.contains("evil.example"),
        "the rejected Host value is never logged"
    );

    // the same build gives the same asset version after a restart (8.C)
    let version = worker_version(&http, &base).await;
    assert_eq!(
        version,
        pos_server::asset_version(),
        "the binary computes the build version"
    );
    let dir = server.stop_keep_dir().await;
    let mut again = Server::start_in(dir, &[("POS_ENV", "development"), ("POS_DEMO", "true")]);
    again.wait_healthy(&http).await;
    assert_eq!(
        worker_version(&http, &again.base()).await,
        version,
        "stable across restarts"
    );
    let logs = again.logs();
    assert_eq!(
        demo_link(&logs, "Pelanggan Meja 5"),
        Some(format!("{}/q/{token}", again.base())),
        "every demo start logs the table links, with the same token (3.9.1, RT-05): {logs}"
    );
    let tables = logs
        .lines()
        .filter(|l| l.contains("\"event\":\"demo_link\"") && l.contains("/q/"))
        .count();
    assert_eq!(tables, 10, "Meja 1 to Meja 10: {logs}");
    assert!(
        demo_link(&logs, "QR meja (Admin").is_none(),
        "the Meja page pointer is only for a demo without tables"
    );

    // the same database without POS_DEMO: demo PINs are public, so startup refuses (2.7)
    let dir = again.stop_keep_dir().await;
    let mut refused = Server::start_in(dir, &[("POS_ENV", "development")]);
    let status = refused.wait_exit(Duration::from_secs(30)).await;
    assert_eq!(status.code(), Some(2), "demo data without POS_DEMO exits 2");
    assert!(
        refused.logs().contains("demo_data_refused"),
        "{}",
        refused.logs()
    );
}

#[tokio::test]
async fn a_production_start_serves_health_and_hides_the_test_hooks() {
    let http = client();
    let mut server = Server::start(&[
        ("POS_PUBLIC_BASE_URL", "https://pos.example"),
        ("POS_PIN_PEPPER", "0123456789abcdef0123456789abcdef-pepper"),
        ("POS_DATA_LOCATION", "Indonesia (Jakarta)"),
    ]);
    server.wait_healthy(&http).await;
    let base = server.base();
    let logs = server.logs();
    assert!(
        logs.contains("\"event\":\"needs_init\""),
        "the init hint on an empty database: {logs}"
    );
    assert!(
        logs.contains("Database kosong. Jalankan `pesan-mandiri init`"),
        "{logs}"
    );
    assert!(
        !logs.contains("demo_link"),
        "no demo links outside demo mode"
    );

    for (method, path) in [
        ("POST", "/_test/advance-clock"),
        ("POST", "/_test/run-jobs"),
        ("POST", "/_test/reset-limits"),
        ("GET", "/_test/fixtures"),
    ] {
        let req = match method {
            "POST" => http.post(format!("{base}{path}")).body(r#"{"minutes":1}"#),
            _ => http.get(format!("{base}{path}")),
        };
        let res = req
            .header("host", "pos.example")
            .header("origin", "https://pos.example")
            .header("content-type", "application/json")
            .send()
            .await
            .unwrap();
        assert_eq!(
            res.status(),
            404,
            "{method} {path} in production (06 SEC-91)"
        );
    }
    let res = http
        .get(format!("{base}/robots.txt"))
        .header("host", "pos.example")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let csp = res
        .headers()
        .get("x-content-type-options")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    assert_eq!(csp.as_deref(), Some("nosniff"));
    let res = http.get(format!("{base}/robots.txt")).send().await.unwrap();
    assert_eq!(res.status(), 421, "production allows only its own host");
    let res = http
        .get(format!("{base}/nope"))
        .header("host", "pos.example")
        .send()
        .await
        .unwrap();
    let csp = res
        .headers()
        .get("content-security-policy")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    assert!(
        csp.ends_with("; upgrade-insecure-requests"),
        "secure cookies in production: {csp}"
    );
    let status = server.terminate(Duration::from_secs(30)).await;
    assert!(status.success(), "{status}");
}

#[cfg(unix)]
#[tokio::test]
async fn data_files_are_private() {
    use std::os::unix::fs::PermissionsExt as _;
    let http = client();
    let mut server = Server::start(&[("POS_ENV", "test"), ("POS_DEMO", "true")]);
    server.wait_healthy(&http).await;
    let data = server.dir.path().join("data");
    let mode = |p: &std::path::Path| {
        std::fs::metadata(p)
            .map(|m| m.permissions().mode() & 0o777)
            .ok()
    };
    assert_eq!(mode(&data), Some(0o700), "database directory");
    assert_eq!(mode(&data.join("pos.db")), Some(0o600), "database file");
    if data.join("pos.db-wal").exists() {
        assert_eq!(mode(&data.join("pos.db-wal")), Some(0o600), "WAL");
    }
    if data.join("pos.db-shm").exists() {
        assert_eq!(mode(&data.join("pos.db-shm")), Some(0o600), "SHM");
    }
    assert_eq!(
        mode(&server.dir.path().join("uploads")),
        Some(0o700),
        "upload directory"
    );
    let status = server.terminate(Duration::from_secs(30)).await;
    assert!(status.success());
}

/// `POS_ENV=test` (13.2 server): the business clock starts at the wall clock, follows it, and
/// `/_test/advance-clock` moves it forward on the live server; the fixture hook answers.
#[tokio::test]
async fn the_test_clock_follows_the_wall_clock_and_the_hooks_move_it() {
    let http = client();
    let mut server = Server::start(&[
        ("POS_ENV", "test"),
        ("POS_DEMO", "true"),
        ("POS_TEST_FIXTURES", "true"),
    ]);
    server.wait_healthy(&http).await;
    let base = server.base();
    let now_ms = || {
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap();
        i64::try_from(since.as_millis()).unwrap()
    };
    let server_time = |http: reqwest::Client, base: String| async move {
        let snapshot: serde_json::Value = http
            .get(format!("{base}/api/tv/demo/snapshot"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        snapshot["server_time_ms"].as_i64().unwrap()
    };
    let t1 = server_time(http.clone(), base.clone()).await;
    assert!(
        (t1 - now_ms()).abs() < 2_000,
        "the test clock starts at the wall clock: {t1}"
    );
    let res = http
        .post(format!("{base}/_test/advance-clock"))
        .header("origin", base.as_str())
        .header("content-type", "application/json")
        .body(r#"{"minutes":16}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 204);
    let t2 = server_time(http.clone(), base.clone()).await;
    assert!(t2 >= t1 + 16 * 60_000, "advanced: {t1} -> {t2}");
    tokio::time::sleep(Duration::from_millis(400)).await;
    let t3 = server_time(http.clone(), base.clone()).await;
    assert!(
        t3 > t2,
        "and it keeps following the wall clock: {t2} -> {t3}"
    );
    let fixtures: serde_json::Value = http
        .get(format!("{base}/_test/fixtures"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(fixtures["outlet_b"], "uji-b");
    let status = server.terminate(Duration::from_secs(30)).await;
    assert!(status.success());
}
