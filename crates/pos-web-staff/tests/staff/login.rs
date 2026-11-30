//! S0 Masuk Staf (4.7, 06 SEC-43, SEC-50): the pre-session cookie, the form fallback without
//! JavaScript, the `next` allowlist, the outlet select or hidden input (422 when several outlets
//! are active and none is chosen), no staff names on the page, and the JSON login.

use axum::http::StatusCode;
use pos_core::testing::{CASHIER_PIN, KITCHEN_PIN, OWNER_PIN, TestApp};
use serde_json::json;

use crate::support::{
    cookie_pair, form, header_of, input_value, json_of, send, set_cookies, tag_with_id, text_of,
    with_cookie,
};

/// The login page's pre-session cookie pair and `_csrf` value.
async fn open_login(app: &TestApp, uri: &str) -> (String, String, String) {
    let res = send(app, app.get(uri)).await;
    assert_eq!(res.status(), StatusCode::OK, "{uri}");
    let cookie = cookie_pair(&res, "pm_pre").expect("pre-session cookie");
    let (_, html) = text_of(res).await;
    let csrf = input_value(&html, "_csrf").expect("_csrf field");
    assert_eq!(
        cookie,
        format!("pm_pre={csrf}"),
        "double submit: same value"
    );
    (cookie, csrf, html)
}

/// Posts the login form with the pre-session cookie.
async fn post_login(app: &TestApp, cookie: &str, body: &str) -> axum::response::Response {
    send(app, with_cookie(form("/staff/login", body), cookie)).await
}

#[tokio::test]
async fn the_login_page_sets_the_pre_session_and_names_no_staff() {
    let app = TestApp::new().await;
    let res = send(&app, app.get("/staff/login")).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(header_of(&res, "cache-control"), "no-store");
    assert_eq!(header_of(&res, "x-robots-tag"), "noindex, nofollow");
    assert!(header_of(&res, "permissions-policy").contains("camera=()"));
    let pre = set_cookies(&res)
        .into_iter()
        .find(|c| c.starts_with("pm_pre="))
        .expect("pre-session cookie");
    assert!(
        pre.contains("HttpOnly") && pre.contains("SameSite=Strict"),
        "{pre}"
    );
    let (_, html) = text_of(res).await;
    for name in ["Pemilik Demo", "Kasir Demo", "Dapur Demo", "Manajer Uji"] {
        assert!(
            !html.contains(name),
            "no staff name on the login page: {name}"
        );
    }
    assert!(html.contains("Masuk Staf"));
    assert!(html.contains("name=\"staff_code\""));
    assert!(html.contains("name=\"pin\""));
    assert!(html.contains("action=\"/staff/login\""));
    // one active outlet: no select, no hidden outlet
    assert!(!html.contains("name=\"outlet_slug\""));
    // demo mode prints the demo accounts as text
    assert!(html.contains("KASIR") && html.contains(CASHIER_PIN));
    assert!(
        !html.contains(concat!("sty", "le=")),
        "no inline style (CSP)"
    );
    assert!(!html.contains("\u{2014}") && !html.contains("\u{2013}"));
}

#[tokio::test]
async fn the_form_logs_in_without_javascript_and_goes_to_the_role_home() {
    let app = TestApp::new().await;
    let (cookie, csrf, _) = open_login(&app, "/staff/login").await;
    let res = post_login(
        &app,
        &cookie,
        &format!("_csrf={csrf}&staff_code=kasir&pin={CASHIER_PIN}"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(header_of(&res, "location"), "/staff/kasir");
    let session = cookie_pair(&res, "pm_sid").expect("session cookie");
    assert_eq!(
        cookie_pair(&res, "pm_pre").as_deref(),
        Some("pm_pre="),
        "the pre-session is spent"
    );
    let page = send(&app, with_cookie(app.get("/staff/kasir"), &session)).await;
    assert_eq!(page.status(), StatusCode::OK);
    let home = send(&app, with_cookie(app.get("/staff"), &session)).await;
    assert_eq!(header_of(&home, "location"), "/staff/kasir");

    let (cookie, csrf, _) = open_login(&app, "/staff/login").await;
    let res = post_login(
        &app,
        &cookie,
        &format!("_csrf={csrf}&staff_code=DAPUR&pin={KITCHEN_PIN}"),
    )
    .await;
    assert_eq!(header_of(&res, "location"), "/staff/antrean");
}

#[tokio::test]
async fn next_is_followed_only_on_the_allowlist_and_for_the_role() {
    let app = TestApp::new().await;
    for (code, pin, next, expected) in [
        ("KASIR", CASHIER_PIN, "/staff/antrean", "/staff/antrean"),
        (
            "KASIR",
            CASHIER_PIN,
            "https://evil.example/staff",
            "/staff/kasir",
        ),
        ("KASIR", CASHIER_PIN, "//evil.example", "/staff/kasir"),
        ("KASIR", CASHIER_PIN, "/staff/laporan", "/staff/kasir"),
        ("KASIR", CASHIER_PIN, "/staff/login", "/staff/kasir"),
        ("DAPUR", KITCHEN_PIN, "/staff/kasir", "/staff/antrean"),
        ("PEMILIK", OWNER_PIN, "/staff/laporan", "/staff/laporan"),
        (
            "PEMILIK",
            OWNER_PIN,
            "/staff/kasir?tab=bungkus",
            "/staff/kasir",
        ),
    ] {
        let (cookie, csrf, _) = open_login(&app, "/staff/login").await;
        let next_enc = next
            .replace(':', "%3A")
            .replace('/', "%2F")
            .replace('?', "%3F")
            .replace('=', "%3D");
        let res = post_login(
            &app,
            &cookie,
            &format!("_csrf={csrf}&staff_code={code}&pin={pin}&next={next_enc}"),
        )
        .await;
        assert_eq!(res.status(), StatusCode::SEE_OTHER, "{code} {next}");
        assert_eq!(header_of(&res, "location"), expected, "{code} {next}");
    }
    // the page keeps only an accepted `next`
    let (_, _, html) = open_login(&app, "/staff/login?next=%2Fstaff%2Fantrean").await;
    assert_eq!(
        input_value(&html, "next").as_deref(),
        Some("/staff/antrean")
    );
    let (_, _, html) = open_login(&app, "/staff/login?next=https%3A%2F%2Fevil.example").await;
    assert_eq!(input_value(&html, "next"), None);
}

#[tokio::test]
async fn a_missing_or_wrong_pre_session_value_is_refused() {
    let app = TestApp::new().await;
    let (cookie, csrf, _) = open_login(&app, "/staff/login").await;
    let body = format!("staff_code=KASIR&pin={CASHIER_PIN}");
    // no cookie at all
    let res = send(&app, form("/staff/login", &format!("_csrf={csrf}&{body}"))).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert!(cookie_pair(&res, "pm_sid").is_none());
    let (_, html) = text_of(res).await;
    assert!(
        html.contains("action=\"/staff/login\""),
        "the form is shown again"
    );
    // no field, an empty field, another value
    for csrf_part in ["", "_csrf=&", "_csrf=bukan-nilai-ini&"] {
        let res = post_login(&app, &cookie, &format!("{csrf_part}{body}")).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{csrf_part:?}");
        assert!(cookie_pair(&res, "pm_sid").is_none());
    }
    // not a form
    let res = send(
        &app,
        with_cookie(
            crate::support::raw("POST", "/staff/login", "application/json", "{}"),
            &cookie,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
}

#[tokio::test]
async fn a_wrong_pin_shows_the_form_again_with_the_code_and_without_the_pin() {
    let app = TestApp::new().await;
    let (cookie, csrf, _) = open_login(&app, "/staff/login").await;
    let res = post_login(
        &app,
        &cookie,
        &format!("_csrf={csrf}&staff_code=kasir&pin=864209"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert!(cookie_pair(&res, "pm_sid").is_none());
    let fresh = cookie_pair(&res, "pm_pre").expect("a new pre-session");
    let (_, html) = text_of(res).await;
    assert_eq!(input_value(&html, "staff_code").as_deref(), Some("KASIR"));
    assert_eq!(input_value(&html, "pin"), None, "the PIN is never echoed");
    assert!(!html.contains("864209"), "the PIN is never echoed");
    assert!(html.contains("role=\"alert\""), "the error is announced");
    // the new pre-session works for the next try
    let csrf = input_value(&html, "_csrf").expect("_csrf");
    assert_eq!(fresh, format!("pm_pre={csrf}"));
    let res = post_login(
        &app,
        &fresh,
        &format!("_csrf={csrf}&staff_code=KASIR&pin={CASHIER_PIN}"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
}

/// Whether the field's tag is marked invalid and described by the `#lg-error` banner.
fn points_at_banner(html: &str, id: &str) -> bool {
    let tag = tag_with_id(html, id).unwrap_or_else(|| panic!("no #{id} in the form"));
    let described = tag
        .split("aria-describedby=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap_or_default();
    let invalid = tag.contains("aria-invalid=\"true\"");
    assert_eq!(
        invalid,
        described.split(' ').any(|x| x == "lg-error"),
        "aria-invalid and the banner reference come together: {tag}"
    );
    invalid
}

#[tokio::test]
async fn the_form_error_banner_is_tied_to_the_fields_it_names() {
    // UX-16: without JavaScript the re-rendered form marks the field the banner talks about,
    // as login.js does: PIN_INVALID the PIN, LOGIN_FAILED the code and the PIN
    let app = TestApp::new().await;
    let (cookie, csrf, html) = open_login(&app, "/staff/login").await;
    assert!(!points_at_banner(&html, "lg-code") && !points_at_banner(&html, "lg-pin"));

    let res = post_login(
        &app,
        &cookie,
        &format!("_csrf={csrf}&staff_code=KASIR&pin=864209"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let (_, html) = text_of(res).await;
    assert!(html.contains(r#"id="lg-error""#), "the banner keeps its id");
    assert!(
        points_at_banner(&html, "lg-pin"),
        "PIN_INVALID names the PIN"
    );
    assert!(!points_at_banner(&html, "lg-code"), "the code was right");

    let (cookie, csrf, _) = open_login(&app, "/staff/login").await;
    let res = post_login(
        &app,
        &cookie,
        &format!("_csrf={csrf}&staff_code=TIDAKADA&pin=864209"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let (_, html) = text_of(res).await;
    assert!(
        points_at_banner(&html, "lg-code"),
        "LOGIN_FAILED names both"
    );
    assert!(points_at_banner(&html, "lg-pin"), "LOGIN_FAILED names both");
}

#[tokio::test]
async fn repeated_wrong_pins_show_the_lockout_copy() {
    let app = TestApp::new().await;
    let mut last = StatusCode::OK;
    let mut html = String::new();
    for _ in 0..8 {
        let (cookie, csrf, _) = open_login(&app, "/staff/login").await;
        let res = post_login(
            &app,
            &cookie,
            &format!("_csrf={csrf}&staff_code=KASIR&pin=000000"),
        )
        .await;
        last = res.status();
        html = text_of(res).await.1;
        if last == StatusCode::LOCKED {
            break;
        }
    }
    assert_eq!(
        last,
        StatusCode::LOCKED,
        "STAFF_LOCKED after repeated wrong PINs"
    );
    assert!(html.contains("Lupa PIN?"), "C-16 help line");
    assert_eq!(input_value(&html, "staff_code").as_deref(), Some("KASIR"));
    // UX-16: the lock belongs to the code, not to the PIN just typed
    assert!(
        points_at_banner(&html, "lg-code"),
        "STAFF_LOCKED names the code"
    );
    assert!(!points_at_banner(&html, "lg-pin"));
    // another code still logs in on the same device (C-16)
    let (cookie, csrf, _) = open_login(&app, "/staff/login").await;
    let res = post_login(
        &app,
        &cookie,
        &format!("_csrf={csrf}&staff_code=PEMILIK&pin={OWNER_PIN}"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn the_form_429_carries_retry_after_as_the_json_login_does() {
    // STAFF-V-04: every 429 has Retry-After (4.5), the re-rendered form as well
    let app = TestApp::new().await;
    let mut limited = None;
    for i in 0..60 {
        let (cookie, csrf, _) = open_login(&app, "/staff/login").await;
        let res = post_login(
            &app,
            &cookie,
            &format!("_csrf={csrf}&staff_code=TIDAKADA{i}&pin=000000"),
        )
        .await;
        if res.status() == StatusCode::TOO_MANY_REQUESTS {
            limited = Some(res);
            break;
        }
    }
    let res = limited.expect("the login limit answers 429");
    assert!(header_of(&res, "content-type").starts_with("text/html"));
    let secs: u64 = header_of(&res, "retry-after")
        .parse()
        .expect("Retry-After in seconds");
    assert!(secs >= 1, "{secs}");
    let (_, html) = text_of(res).await;
    assert!(
        html.contains("role=\"alert\""),
        "the form shows the 429 copy"
    );
}

#[tokio::test]
async fn several_outlets_need_a_choice_from_the_select() {
    let app = TestApp::fixture().await;
    let (cookie, csrf, html) = open_login(&app, "/staff/login").await;
    assert!(html.contains("<select"), "several outlets: a select");
    assert!(html.contains("value=\"demo\"") && html.contains("value=\"uji-b\""));
    // missing: 422 before any PIN work, the select comes back with the field error
    let res = post_login(
        &app,
        &cookie,
        &format!("_csrf={csrf}&staff_code=KASIRB&pin=926475"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let (_, html) = text_of(res).await;
    assert!(html.contains("Pilih outlet."), "the field error");
    assert!(html.contains("aria-invalid=\"true\""));
    assert_eq!(input_value(&html, "staff_code").as_deref(), Some("KASIRB"));
    // an empty choice is the same as none
    let csrf = input_value(&html, "_csrf").expect("_csrf");
    let (cookie, csrf) = (format!("pm_pre={csrf}"), csrf);
    let res = post_login(
        &app,
        &cookie,
        &format!("_csrf={csrf}&outlet_slug=&staff_code=KASIRB&pin=926475"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    // chosen: the outlet of that code logs in
    let (cookie, csrf, _) = open_login(&app, "/staff/login").await;
    let res = post_login(
        &app,
        &cookie,
        &format!("_csrf={csrf}&outlet_slug=uji-b&staff_code=KASIRB&pin=926475"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(header_of(&res, "location"), "/staff/kasir");
}

#[tokio::test]
async fn a_known_outlet_query_becomes_a_hidden_input() {
    let app = TestApp::fixture().await;
    let (cookie, csrf, html) = open_login(&app, "/staff/login?outlet=uji-b").await;
    assert!(!html.contains("<select"));
    assert_eq!(input_value(&html, "outlet_slug").as_deref(), Some("uji-b"));
    assert!(
        html.contains("Outlet Uji B"),
        "the outlet name heads the form"
    );
    let res = post_login(
        &app,
        &cookie,
        &format!("_csrf={csrf}&outlet_slug=uji-b&staff_code=KASIRB&pin=926475"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    // an unknown or malformed outlet is ignored: the select again
    for q in ["?outlet=tidak-ada", "?outlet=..%2F", "?outlet="] {
        let (_, _, html) = open_login(&app, &format!("/staff/login{q}")).await;
        assert!(html.contains("<select"), "{q}");
    }
    // one outlet: `?outlet=` of that outlet is a hidden input too
    let single = TestApp::new().await;
    let (_, _, html) = open_login(&single, "/staff/login?outlet=demo").await;
    assert_eq!(input_value(&html, "outlet_slug").as_deref(), Some("demo"));
}

#[tokio::test]
async fn the_json_login_sets_the_session_and_reports_errors() {
    let app = TestApp::new().await;
    let req = app.json(
        "POST",
        "/api/staff/login",
        json!({ "staff_code": "KASIR", "outlet_slug": null, "pin": CASHIER_PIN }),
    );
    let res = send(&app, req).await;
    assert_eq!(res.status(), StatusCode::OK);
    let session = cookie_pair(&res, "pm_sid").expect("session cookie");
    let (_, body) = json_of(res).await;
    assert_eq!(body["staff"]["role"], "cashier");
    assert_eq!(body["redirect_to"], "/staff/kasir");
    let csrf = body["csrf_token"].as_str().unwrap_or_default().to_owned();
    assert!(!csrf.is_empty());
    let me = send(&app, with_cookie(app.get("/api/staff/me"), &session)).await;
    assert_eq!(me.status(), StatusCode::OK);

    let wrong = app.json(
        "POST",
        "/api/staff/login",
        json!({ "staff_code": "KASIR", "outlet_slug": null, "pin": "000000" }),
    );
    let (status, body) = json_of(send(&app, wrong).await).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(body["error"]["code"], "PIN_INVALID");
    // unknown fields are refused
    let extra = app.json(
        "POST",
        "/api/staff/login",
        json!({ "staff_code": "KASIR", "pin": CASHIER_PIN, "role": "owner" }),
    );
    assert_eq!(send(&app, extra).await.status(), StatusCode::BAD_REQUEST);
}
