#![cfg(test)]
//! The 2.10 pipeline and the 8.G headers through `pos_server::app` (BUILD_SPEC 8.C pos-server
//! list, 12.8): headers per surface, the CSRF matrix, Host 421, body limits, uploads and the
//! PWA files (performing-security-headers-audit: CSP, framing, sniffing, referrer, permissions,
//! cross-origin, cache and disclosure headers, one URL per surface).

use axum::body::Body;
use axum::http::StatusCode;
use pos_core::testing::{TestApp, read_json};
use pos_core::{PaymentMethod, Role};
use serde_json::{Value, json};

use crate::common::{
    HTML_CSP, ORIGIN, PERMISSIONS_DEFAULT, PERMISSIONS_KASIR, PERMISSIONS_TV,
    assert_every_response_headers, assert_html_headers, header_of, json, request, router, send,
    text,
};
use crate::png::png;

const ROBOTS: &str = "noindex, nofollow";

/// One row of the CSRF matrix: what, the request headers, the expected status.
type CsrfCase<'a> = (&'a str, &'a [(&'a str, &'a str)], u16);

#[tokio::test]
async fn every_surface_gets_its_exact_html_headers() {
    let app = TestApp::new().await;
    let r = router(&app);

    let res = send(&r, app.get("/o/demo")).await;
    assert_eq!(res.status(), 200);
    assert_html_headers(res.headers(), PERMISSIONS_DEFAULT, "customer counter menu");
    assert_eq!(
        header_of(res.headers(), "cache-control"),
        Some("no-cache"),
        "the page's own policy"
    );

    let table = app.table_token(5).await;
    let res = send(&r, app.get(&format!("/q/{table}"))).await;
    assert_eq!(res.status(), 200);
    assert_html_headers(res.headers(), PERMISSIONS_DEFAULT, "table token page");
    assert_eq!(header_of(res.headers(), "x-robots-tag"), Some(ROBOTS));
    assert_eq!(header_of(res.headers(), "cache-control"), Some("no-store"));

    let res = send(&r, app.get("/staff/login")).await;
    assert_eq!(res.status(), 200);
    assert_html_headers(res.headers(), PERMISSIONS_DEFAULT, "staff login");
    assert_eq!(header_of(res.headers(), "x-robots-tag"), Some(ROBOTS));
    assert_eq!(header_of(res.headers(), "cache-control"), Some("no-store"));

    let cashier = app.login(Role::Cashier).await;
    let res = send(&r, TestApp::with_session(app.get("/staff/kasir"), &cashier)).await;
    assert_eq!(res.status(), 200);
    assert_html_headers(res.headers(), PERMISSIONS_KASIR, "kasir");
    assert_eq!(header_of(res.headers(), "x-robots-tag"), Some(ROBOTS));
    assert_eq!(header_of(res.headers(), "cache-control"), Some("no-store"));

    let kitchen = app.login(Role::Kitchen).await;
    let res = send(
        &r,
        TestApp::with_session(app.get("/staff/antrean"), &kitchen),
    )
    .await;
    assert_eq!(res.status(), 200);
    assert_html_headers(res.headers(), PERMISSIONS_DEFAULT, "antrean");
    assert_eq!(header_of(res.headers(), "x-robots-tag"), Some(ROBOTS));
    assert_eq!(header_of(res.headers(), "cache-control"), Some("no-store"));

    let owner = app.login(Role::Owner).await;
    let res = send(&r, TestApp::with_session(app.get("/staff/menu"), &owner)).await;
    assert_eq!(res.status(), 200);
    assert_html_headers(res.headers(), PERMISSIONS_DEFAULT, "admin menu");
    assert_eq!(header_of(res.headers(), "x-robots-tag"), Some(ROBOTS));
    assert_eq!(header_of(res.headers(), "cache-control"), Some("no-store"));

    let res = send(&r, app.get("/tv/demo")).await;
    assert_eq!(res.status(), 200);
    assert_html_headers(res.headers(), PERMISSIONS_TV, "tv");
    assert_eq!(header_of(res.headers(), "x-robots-tag"), Some(ROBOTS));
    assert_eq!(header_of(res.headers(), "cache-control"), Some("no-store"));

    // the order and receipt token pages (5.1 no-store, 8.G noindex; VC-08)
    let order = app.place_paid_order(PaymentMethod::Cash).await;
    for path in [
        format!("/pesanan/{}", order.public_token),
        format!("/r/{}", order.public_token),
    ] {
        let what = path.split('/').nth(1).unwrap_or_default();
        let res = send(&r, app.get(&path)).await;
        assert_eq!(res.status(), 200, "{what} page of a paid order");
        assert_html_headers(res.headers(), PERMISSIONS_DEFAULT, what);
        assert_eq!(
            header_of(res.headers(), "x-robots-tag"),
            Some(ROBOTS),
            "{what}"
        );
        assert_eq!(
            header_of(res.headers(), "cache-control"),
            Some("no-store"),
            "{what}"
        );
    }

    for (path, robots) in [
        ("/nope", None),
        ("/staff/nope", Some(ROBOTS)),
        ("/tv/demo/nope", Some(ROBOTS)),
    ] {
        let res = send(&r, app.get(path)).await;
        assert_eq!(res.status(), 404, "{path}");
        assert_html_headers(res.headers(), PERMISSIONS_DEFAULT, path);
        assert_eq!(
            header_of(res.headers(), "cache-control"),
            Some("no-store"),
            "{path}"
        );
        assert_eq!(header_of(res.headers(), "x-robots-tag"), robots, "{path}");
    }
}

#[tokio::test]
async fn json_streams_and_plain_files_get_their_headers() {
    let app = TestApp::new().await;
    let r = router(&app);

    let res = send(&r, app.get("/api/outlets/demo/menu")).await;
    assert_eq!(res.status(), 200);
    let h = res.headers();
    assert_every_response_headers(h, "menu json");
    assert_eq!(
        header_of(h, "cross-origin-resource-policy"),
        Some("same-origin")
    );
    assert!(
        h.get("content-security-policy").is_none(),
        "the HTML CSP is for HTML"
    );
    assert!(h.get("x-frame-options").is_none());
    assert_eq!(
        header_of(h, "cache-control"),
        Some("no-cache"),
        "the crate's choice (9.5 worker cache)"
    );

    let res = send(&r, app.get("/api/nope")).await;
    assert_eq!(res.status(), 404);
    assert_every_response_headers(res.headers(), "api 404");
    assert_eq!(
        header_of(res.headers(), "cross-origin-resource-policy"),
        Some("same-origin")
    );
    assert_eq!(header_of(res.headers(), "cache-control"), Some("no-store"));
    assert_eq!(read_json(res).await["error"]["code"], "NOT_FOUND");

    let sse = request(
        "GET",
        "/api/tv/demo/events",
        &[
            ("accept", "text/event-stream"),
            ("accept-encoding", "gzip, br"),
        ],
        Body::empty(),
    );
    let res = send(&r, sse).await;
    assert_eq!(res.status(), 200);
    let h = res.headers();
    assert_every_response_headers(h, "tv stream");
    assert!(header_of(h, "content-type").is_some_and(|v| v.starts_with("text/event-stream")));
    assert_eq!(
        header_of(h, "cross-origin-resource-policy"),
        Some("same-origin")
    );
    assert_eq!(header_of(h, "cache-control"), Some("no-store"));
    assert!(
        h.get("content-encoding").is_none(),
        "streams are never compressed"
    );
    drop(res);

    let res = send(
        &r,
        request(
            "GET",
            "/o/demo",
            &[("accept-encoding", "gzip")],
            Body::empty(),
        ),
    )
    .await;
    assert_eq!(
        header_of(res.headers(), "content-encoding"),
        Some("gzip"),
        "pages are compressed"
    );

    let res = send(&r, app.get("/robots.txt")).await;
    assert_eq!(res.status(), 200);
    assert_every_response_headers(res.headers(), "robots.txt");
    assert_eq!(
        header_of(res.headers(), "content-type"),
        Some("text/plain; charset=utf-8")
    );
    assert_eq!(text(res).await, "User-agent: *\nDisallow: /\n");

    for path in ["/healthz", "/readyz"] {
        let res = send(&r, app.get(path)).await;
        assert_eq!(res.status(), 200, "{path}");
        assert_eq!(header_of(res.headers(), "cache-control"), Some("no-store"));
        assert_every_response_headers(res.headers(), path);
        assert_eq!(text(res).await, "ok");
    }
    app.shutdown();
    let res = send(&r, app.get("/readyz")).await;
    assert_eq!(res.status(), 503, "readiness flips at shutdown");
    let res = send(&r, app.get("/healthz")).await;
    assert_eq!(res.status(), 200, "liveness stays");

    let res = send(&r, app.get("/favicon.ico")).await;
    assert_eq!(res.status(), 200);
    assert_eq!(header_of(res.headers(), "content-type"), Some("image/png"));
}

/// ui-contract D8: the pos-ui styleguide is mounted only in demo mode (VC-08).
#[tokio::test]
async fn the_styleguide_answers_only_in_demo_mode() {
    let demo = TestApp::new().await;
    let r = router(&demo);
    for path in ["/_ui", "/_ui/pelanggan"] {
        let res = send(&r, demo.get(path)).await;
        assert_eq!(res.status(), 200, "{path} in demo mode");
        assert!(
            header_of(res.headers(), "content-type").is_some_and(|v| v.starts_with("text/html")),
            "{path}"
        );
    }
    let plain = TestApp::empty().await;
    assert!(
        !plain.state.config.demo,
        "TestApp::empty runs without POS_DEMO"
    );
    let r = router(&plain);
    for path in ["/_ui", "/_ui/pelanggan"] {
        let res = send(&r, plain.get(path)).await;
        assert_eq!(res.status(), 404, "{path} outside demo mode");
    }
}

#[tokio::test]
async fn secure_cookies_upgrade_requests_and_opt_into_hsts() {
    let app =
        TestApp::with_env(&[("POS_COOKIE_SECURE", "true"), ("POS_HSTS_MAX_AGE", "300")]).await;
    let r = router(&app);
    let res = send(&r, app.get("/nope")).await;
    assert_eq!(res.status(), 404);
    let h = res.headers();
    let upgraded = format!("{HTML_CSP}; upgrade-insecure-requests");
    assert_eq!(
        header_of(h, "content-security-policy"),
        Some(upgraded.as_str())
    );
    assert_eq!(
        header_of(h, "strict-transport-security"),
        Some("max-age=300")
    );
    let res = send(&r, app.get("/healthz")).await;
    assert_eq!(
        header_of(res.headers(), "strict-transport-security"),
        Some("max-age=300"),
        "every response"
    );

    let off = TestApp::with_env(&[("POS_COOKIE_SECURE", "true")]).await;
    let res = send(&router(&off), off.get("/healthz")).await;
    assert!(
        res.headers().get("strict-transport-security").is_none(),
        "POS_HSTS_MAX_AGE=0 is off"
    );
    let plain = TestApp::with_env(&[("POS_HSTS_MAX_AGE", "300")]).await;
    let res = send(&router(&plain), plain.get("/healthz")).await;
    assert!(
        res.headers().get("strict-transport-security").is_none(),
        "only with secure cookies"
    );
}

#[tokio::test]
async fn request_ids_are_generated_or_propagated() {
    let app = TestApp::empty().await;
    let r = router(&app);
    let a = send(&r, app.get("/healthz")).await;
    let b = send(&r, app.get("/healthz")).await;
    let (ida, idb) = (
        header_of(a.headers(), "x-request-id")
            .unwrap_or_default()
            .to_owned(),
        header_of(b.headers(), "x-request-id")
            .unwrap_or_default()
            .to_owned(),
    );
    assert_eq!(ida.len(), 36);
    assert_ne!(ida, idb, "one id per request");
    let res = send(
        &r,
        request(
            "GET",
            "/healthz",
            &[("x-request-id", "kasir-1-abc")],
            Body::empty(),
        ),
    )
    .await;
    assert_eq!(
        header_of(res.headers(), "x-request-id"),
        Some("kasir-1-abc")
    );
}

/// A valid counter quote (takeaway, one Air Mineral): 200 when the guard lets it through.
async fn quote_body(app: &TestApp) -> String {
    json!({
        "context": {"kind": "counter", "outlet_slug": "demo"},
        "service_mode": "takeaway",
        "lines": [{"item_id": app.item_id("Air Mineral").await, "qty": 1}],
    })
    .to_string()
}

#[tokio::test]
async fn the_csrf_guard_follows_the_matrix() {
    let app = TestApp::new().await;
    let r = router(&app);
    let body = quote_body(&app).await;
    let post = |headers: &[(&str, &str)]| {
        let mut all = vec![("content-type", "application/json")];
        all.extend_from_slice(headers);
        request("POST", "/api/orders/quote", &all, Body::from(body.clone()))
    };
    let cases: [CsrfCase<'_>; 9] = [
        ("same-origin", &[("sec-fetch-site", "same-origin")], 200),
        (
            "same-origin wins over a foreign Origin",
            &[
                ("sec-fetch-site", "same-origin"),
                ("origin", "https://evil.example"),
            ],
            200,
        ),
        (
            "exact Origin without Sec-Fetch-Site",
            &[("origin", ORIGIN)],
            200,
        ),
        (
            "cross-site",
            &[("sec-fetch-site", "cross-site"), ("origin", ORIGIN)],
            403,
        ),
        ("same-site", &[("sec-fetch-site", "same-site")], 403),
        ("none", &[("sec-fetch-site", "none")], 403),
        ("wrong Origin", &[("origin", "https://evil.example")], 403),
        (
            "Origin with a longer host",
            &[("origin", "http://localhost:8080.evil.example")],
            403,
        ),
        ("no header at all", &[], 403),
    ];
    for (what, headers, status) in cases {
        let res = send(&r, post(headers)).await;
        assert_eq!(res.status().as_u16(), status, "{what}");
        if status == 403 {
            assert_every_response_headers(res.headers(), what);
            assert_eq!(header_of(res.headers(), "cache-control"), Some("no-store"));
            assert_eq!(
                read_json(res).await["error"]["code"],
                "CSRF_REJECTED",
                "{what}"
            );
        }
    }
    let res = send(
        &r,
        request(
            "GET",
            "/api/outlets/demo/menu",
            &[("sec-fetch-site", "cross-site")],
            Body::empty(),
        ),
    )
    .await;
    assert_eq!(res.status(), 200, "safe methods pass");
    let form = request(
        "POST",
        "/staff/login",
        &[
            ("sec-fetch-site", "cross-site"),
            ("content-type", "application/x-www-form-urlencoded"),
        ],
        Body::from("staff_code=KASIR&pin=222222"),
    );
    assert_eq!(send(&r, form).await.status(), 403, "forms too");
    let hook = request(
        "POST",
        "/api/payments/midtrans/notify",
        &[
            ("sec-fetch-site", "cross-site"),
            ("content-type", "application/json"),
        ],
        Body::from("{}"),
    );
    let res = send(&r, hook).await;
    assert_eq!(
        res.status(),
        404,
        "the webhook path is exempt; the simulator answers NOT_ENABLED"
    );
    assert_eq!(header_of(res.headers(), "cache-control"), Some("no-store"));
    assert!(
        text(res).await.is_empty(),
        "webhook answers carry empty bodies"
    );
}

#[tokio::test]
async fn hosts_outside_the_allowlist_get_421_except_healthz() {
    let app = TestApp::new().await;
    let r = router(&app);
    let evil = request("GET", "/o/demo", &[], Body::empty());
    let mut evil = evil;
    evil.headers_mut()
        .insert("host", "evil.example".parse().unwrap());
    let res = send(&r, evil).await;
    assert_eq!(res.status(), StatusCode::MISDIRECTED_REQUEST);
    assert_every_response_headers(res.headers(), "421");
    assert_eq!(
        header_of(res.headers(), "cross-origin-resource-policy"),
        Some("same-origin")
    );
    assert_eq!(read_json(res).await["error"]["code"], "HOST_NOT_ALLOWED");
    for (host, path, status) in [
        ("evil.example", "/healthz", 200),
        ("evil.example", "/readyz", 421),
        ("localhost:9999", "/o/demo", 200),
        ("127.0.0.1:1234", "/o/demo", 200),
        ("localhost.evil.example", "/o/demo", 421),
    ] {
        let mut req = request("GET", path, &[], Body::empty());
        req.headers_mut().insert("host", host.parse().unwrap());
        assert_eq!(
            send(&r, req).await.status().as_u16(),
            status,
            "{host} {path}"
        );
    }

    let prod = TestApp::with_env(&[
        ("POS_ENV", "production"),
        ("POS_PUBLIC_BASE_URL", "https://pos.example"),
        ("POS_DATA_LOCATION", "Indonesia (Jakarta)"),
    ])
    .await;
    let r = router(&prod);
    for (host, status) in [
        ("localhost:8080", 421),
        ("127.0.0.1", 421),
        ("pos.example", 200),
        ("POS.example", 200),
    ] {
        let mut req = request("GET", "/robots.txt", &[], Body::empty());
        req.headers_mut().insert("host", host.parse().unwrap());
        assert_eq!(
            send(&r, req).await.status().as_u16(),
            status,
            "production {host}"
        );
    }
}

#[tokio::test]
async fn bodies_over_64_kib_are_413_and_errors_hide_serde() {
    let app = TestApp::new().await;
    let r = router(&app);
    let padded = |bytes: usize| format!(r#"{{"pad":"{}"}}"#, "x".repeat(bytes));
    let post = |body: String, extra: &[(&str, &str)]| {
        let mut headers = vec![
            ("content-type", "application/json"),
            ("sec-fetch-site", "same-origin"),
        ];
        headers.extend_from_slice(extra);
        request("POST", "/api/orders/quote", &headers, Body::from(body))
    };
    let res = send(&r, post(padded(60 * 1024), &[])).await;
    assert_eq!(
        res.status(),
        400,
        "under 64 KiB the body is read and refused by its schema"
    );
    let body = text(res).await;
    assert!(body.contains("INVALID_REQUEST"), "{body}");
    for leak in ["unknown field", "expected", "serde", "line ", "column"] {
        assert!(!body.contains(leak), "06 SEC-75: {leak:?} in {body}");
    }
    let res = send(&r, post(padded(70 * 1024), &[])).await;
    assert_eq!(res.status(), 413, "64 KiB router default");
    assert_eq!(read_json(res).await["error"]["code"], "PAYLOAD_TOO_LARGE");

    let big = padded(3 * 1024 * 1024 + 10);
    let len = big.len().to_string();
    let res = send(&r, post(big, &[("content-length", len.as_str())])).await;
    assert_eq!(res.status(), 413, "3 MiB request limit");
    assert_every_response_headers(res.headers(), "outer 413");
    assert_eq!(
        read_json(res).await["error"]["code"],
        "PAYLOAD_TOO_LARGE",
        "a declared length over 3 MiB gets the 5.8 body, as a chunked body does (RT-02)"
    );

    let hook = request(
        "POST",
        "/api/payments/midtrans/notify",
        &[("content-type", "application/json")],
        Body::from(padded(70 * 1024)),
    );
    let res = send(&r, hook).await;
    assert_eq!(
        res.status(),
        413,
        "the webhook keeps the 64 KiB limit (06 SEC-67)"
    );
    assert!(text(res).await.is_empty());
}

fn multipart(boundary: &str, file: &[u8]) -> Vec<u8> {
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"photo\"; filename=\"foto.png\"\r\nContent-Type: image/png\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(file);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

#[tokio::test]
async fn the_photo_route_takes_3_mb_and_uploads_are_served_sandboxed() {
    let app = TestApp::new().await;
    let r = router(&app);
    let owner = app.login(Role::Owner).await;
    let item = app.item_id("Mie Goreng Pedas").await;
    let path = format!("/api/admin/menu-items/{item}/photo");
    let boundary = "pm-test-boundary-7f3a";
    let content_type = format!("multipart/form-data; boundary={boundary}");
    let upload = |body: Vec<u8>, length: Option<String>| {
        let mut headers = vec![
            ("content-type", content_type.as_str()),
            ("sec-fetch-site", "same-origin"),
            ("origin", ORIGIN),
        ];
        let length = length.unwrap_or_default();
        if !length.is_empty() {
            headers.push(("content-length", length.as_str()));
        }
        TestApp::with_session(request("POST", &path, &headers, Body::from(body)), &owner)
    };
    let photo = png(200, 120);
    let body = multipart(boundary, &photo);
    assert!(
        body.len() > 64 * 1024,
        "a body the 64 KiB default would refuse: {}",
        body.len()
    );
    let res = send(&r, upload(body, None)).await;
    assert_eq!(res.status(), 200, "the photo route raises the limit (5.9)");

    let menu = json(send(&r, app.get("/api/outlets/demo/menu")).await).await;
    let photo_url = menu["categories"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|c| c["items"].as_array().cloned().unwrap_or_default())
        .find(|i| i["name"] == "Mie Goreng Pedas")
        .and_then(|i| i["photo_url"].as_str().map(str::to_owned))
        .expect("photo_url");
    assert!(
        photo_url.starts_with("/uploads/") && photo_url.ends_with(".jpg"),
        "{photo_url}"
    );
    let res = send(&r, app.get(&photo_url)).await;
    assert_eq!(res.status(), 200);
    let h = res.headers();
    assert_every_response_headers(h, "upload");
    assert_eq!(header_of(h, "content-type"), Some("image/jpeg"));
    assert_eq!(
        header_of(h, "content-security-policy"),
        Some("default-src 'none'; sandbox")
    );
    assert_eq!(h.get_all("content-security-policy").iter().count(), 1);
    assert_eq!(
        header_of(h, "cross-origin-resource-policy"),
        Some("same-origin")
    );
    assert_eq!(
        header_of(h, "cache-control"),
        Some("public, max-age=31536000, immutable")
    );
    let jpeg = axum::body::to_bytes(res.into_body(), 1 << 22)
        .await
        .unwrap();
    assert_eq!(&jpeg[..3], &[0xFF, 0xD8, 0xFF], "a re-encoded JPEG");

    let png_name = photo_url.replace(".jpg", ".png");
    for bad in [
        png_name.as_str(),
        "/uploads/..%2Fdata%2Fpos.db",
        "/uploads/a/b.jpg",
        "/uploads/ZZZZ.jpg",
    ] {
        let res = send(&r, app.get(bad)).await;
        assert_eq!(res.status(), 404, "{bad}");
        assert_eq!(
            header_of(res.headers(), "content-security-policy"),
            Some("default-src 'none'; sandbox"),
            "{bad}"
        );
    }

    let huge = vec![0_u8; 3 * 1024 * 1024 + 100_000];
    let body = multipart(boundary, &huge);
    let length = body.len().to_string();
    let res = send(&r, upload(body, Some(length))).await;
    assert_eq!(res.status(), 413, "over 3 MiB");
    assert_eq!(
        read_json(res).await["error"]["code"],
        "UPLOAD_TOO_LARGE",
        "the C-24 code of the route, not a bare 413 (06 SEC-56, RT-02)"
    );
}

/// RT-02 (5.8, 5.9, 06 SEC-56 "rejections use copies C-23 and C-24"): a no-JS photo form whose
/// declared length is over the 3 MiB ceiling, such as a 4 MB phone photo, gets the item page
/// again with the C-24 copy under the photo field, never tower-http's English `text/plain`.
#[tokio::test]
async fn an_oversized_photo_form_gets_the_item_page_with_the_c24_copy() {
    let app = TestApp::new().await;
    let r = router(&app);
    let owner = app.login(Role::Owner).await;
    let item = app.item_id("Mie Goreng Pedas").await;
    let boundary = "pm-form-boundary-41c2";
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"_csrf\"\r\n\r\n{}\r\n",
        owner.csrf_token
    )
    .into_bytes();
    body.extend_from_slice(&multipart(boundary, &vec![0_u8; 4_000_000]));
    let length = body.len().to_string();
    let content_type = format!("multipart/form-data; boundary={boundary}");
    let form = request(
        "POST",
        &format!("/staff/menu/{item}/foto"),
        &[
            ("content-type", content_type.as_str()),
            ("content-length", length.as_str()),
            ("origin", ORIGIN),
        ],
        Body::from(body),
    );
    let res = send(&r, TestApp::with_session(form, &owner)).await;
    assert_eq!(res.status(), 413);
    assert_html_headers(res.headers(), PERMISSIONS_DEFAULT, "photo form 413");
    let page = text(res).await;
    assert!(
        page.contains("Foto terlalu besar (maksimal 3 MB dan 4096 x 4096 piksel)."),
        "C-24 under the photo field: {page}"
    );
    assert!(!page.contains("length limit exceeded"), "{page}");
}

/// The precache list written into the worker.
fn precache_of(worker: &str) -> Vec<String> {
    let start = worker.find("const PRECACHE = ").expect("PRECACHE") + "const PRECACHE = ".len();
    let end = start + worker[start..].find(";\n").expect("end of PRECACHE");
    serde_json::from_str(&worker[start..end]).expect("PRECACHE json")
}

#[tokio::test]
async fn the_pwa_files_are_served_and_every_precached_url_answers() {
    let app = TestApp::new().await;
    let r = router(&app);
    let v = app.state.asset_version().to_owned();

    let res = send(&r, app.get("/sw.js")).await;
    assert_eq!(res.status(), 200);
    let h = res.headers().clone();
    assert_every_response_headers(&h, "sw.js");
    assert_eq!(
        header_of(&h, "content-type"),
        Some("text/javascript; charset=utf-8")
    );
    assert_eq!(header_of(&h, "cache-control"), Some("no-cache"));
    assert!(h.get("service-worker-allowed").is_none());
    let worker = text(res).await;
    assert!(
        worker.contains(&format!("const VERSION = \"{v}\";")),
        "the build version names the caches"
    );
    let list = precache_of(&worker);
    assert_eq!(list.first().map(String::as_str), Some("/offline"));
    let mut expected = pos_ui::assets::precache_urls(&v);
    expected.extend(pos_web_customer::precache_urls(&v));
    for url in &expected {
        assert!(list.contains(url), "{url} is precached");
    }
    assert_eq!(
        list.len(),
        expected.len() + 1,
        "pos-ui, /offline and the customer files, once each"
    );
    for url in &list {
        let res = send(&r, app.get(url)).await;
        assert_eq!(res.status(), 200, "{url}");
        if url.starts_with("/assets/") {
            assert_eq!(
                header_of(res.headers(), "cache-control"),
                Some("public, max-age=31536000, immutable"),
                "{url} is the current version"
            );
        }
    }

    let res = send(&r, app.get("/manifest.webmanifest")).await;
    assert_eq!(res.status(), 200);
    assert_every_response_headers(res.headers(), "manifest");
    assert_eq!(
        header_of(res.headers(), "content-type"),
        Some("application/manifest+json")
    );
    assert_eq!(header_of(res.headers(), "cache-control"), Some("no-cache"));
    let manifest: Value = json(res).await;
    assert_eq!(manifest["start_url"], "/riwayat?src=pwa");
    let icons = manifest["icons"].as_array().cloned().unwrap_or_default();
    assert_eq!(icons.len(), 3);
    for icon in icons {
        let src = icon["src"].as_str().unwrap_or_default().to_owned();
        assert!(src.starts_with(&format!("/assets/{v}/ui/pwa/")), "{src}");
        let res = send(&r, app.get(&src)).await;
        assert_eq!(res.status(), 200, "{src}");
        assert_eq!(header_of(res.headers(), "content-type"), Some("image/png"));
    }

    let res = send(
        &r,
        app.get(&format!(
            "/assets/111111111111/ui/{}",
            pos_ui::assets::TOKENS_CSS
        )),
    )
    .await;
    assert_eq!(
        res.status(),
        200,
        "an older page's version still gets the file"
    );
    assert_eq!(header_of(res.headers(), "cache-control"), Some("no-cache"));
}

#[tokio::test]
async fn the_kill_switch_serves_the_self_destructing_worker() {
    let app = TestApp::with_env(&[("POS_SW_KILL", "true")]).await;
    let res = send(&router(&app), app.get("/sw.js")).await;
    assert_eq!(res.status(), 200);
    assert_eq!(header_of(res.headers(), "cache-control"), Some("no-cache"));
    assert_eq!(text(res).await, pos_ui::pwa::service_worker_kill_js());
}

#[test]
fn the_asset_version_is_twelve_hex_and_stable() {
    let v = pos_server::asset_version();
    assert!(pos_ui::assets::is_valid_version(&v), "{v}");
    assert_eq!(v, pos_server::asset_version());
    assert_ne!(
        v,
        pos_ui::assets::DEFAULT_VERSION,
        "computed from the five digests"
    );
}

#[tokio::test]
async fn audit_log_captures_http_request_id_and_keeps_chain_valid() {
    let app = TestApp::new().await;
    let r = router(&app);
    let body = json!({
        "outlet_slug": "demo",
        "staff_code": "PEMILIK",
        "pin": pos_core::testing::OWNER_PIN,
    })
    .to_string();
    let res = send(
        &r,
        request(
            "POST",
            "/api/staff/login",
            &[
                ("content-type", "application/json"),
                ("sec-fetch-site", "same-origin"),
                ("x-request-id", "audit-trace-123"),
            ],
            Body::from(body),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        header_of(res.headers(), "x-request-id"),
        Some("audit-trace-123")
    );
    let recorded =
        pos_core::repo::audit::latest_request_id(app.state.db.read(), "staff.login_succeeded")
            .await
            .unwrap();
    assert_eq!(recorded.as_deref(), Some("audit-trace-123"));
    let verify = pos_core::repo::audit::verify_chain(app.state.db.read())
        .await
        .unwrap();
    assert_eq!(verify.first_broken_id, None, "hash chain stays intact");
}
