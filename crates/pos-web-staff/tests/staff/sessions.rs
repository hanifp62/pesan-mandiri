//! The 15-minute idle lock (4.7, 06 SEC-40): an idle-locked session reaches only unlock and
//! the two logouts (`UnlockableSession`); every other route answers SESSION_LOCKED (pages: the
//! login redirect). The kitchen role never locks, and background requests never refresh the
//! idle timer.

use axum::http::StatusCode;
use pos_core::domain::limits::SESSION_IDLE_MS;
use pos_core::testing::{CASHIER_PIN, TestApp};
use pos_core::{OrderId, Role};
use serde_json::json;

use crate::support::{
    api, assert_error, cookie_pair, form, get, header_of, json_of, send, set_cookies, with_cookie,
    with_header,
};

const PAST_IDLE: i64 = SESSION_IDLE_MS + 60_000;

#[tokio::test]
async fn an_idle_locked_session_reaches_only_unlock_and_logout() {
    let app = TestApp::new().await;
    let cashier = app.login(Role::Cashier).await;
    app.advance(PAST_IDLE);
    let o = OrderId::generate();
    for uri in [
        "/api/staff/me",
        "/api/staff/summary",
        "/api/staff/bills",
        "/api/staff/menu",
        "/api/staff/alerts",
        "/api/staff/queue",
        "/api/staff/events",
    ] {
        assert_error(
            send(&app, get(&app, &cashier, uri)).await,
            StatusCode::UNAUTHORIZED,
            "SESSION_LOCKED",
        )
        .await;
    }
    for uri in [
        format!("/api/staff/bills/{o}/hold"),
        format!("/api/staff/bills/{o}/confirm-cash"),
        "/api/staff/orders".to_owned(),
        format!("/api/staff/orders/{o}/transition"),
        "/api/staff/me/pin".to_owned(),
    ] {
        assert_error(
            send(&app, api(&app, &cashier, "POST", &uri, json!({}))).await,
            StatusCode::UNAUTHORIZED,
            "SESSION_LOCKED",
        )
        .await;
    }
    for page in ["/staff/kasir", "/staff/antrean", "/staff"] {
        let res = send(&app, get(&app, &cashier, page)).await;
        assert_eq!(res.status(), StatusCode::SEE_OTHER, "{page}");
        assert!(header_of(&res, "location").starts_with("/staff/login"));
    }
    // a wrong PIN keeps it locked
    let wrong = api(
        &app,
        &cashier,
        "POST",
        "/api/staff/unlock",
        json!({ "pin": "000000" }),
    );
    let (status, body) = json_of(send(&app, wrong).await).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(body["error"]["code"], "PIN_INVALID");
    assert_error(
        send(&app, get(&app, &cashier, "/api/staff/me")).await,
        StatusCode::UNAUTHORIZED,
        "SESSION_LOCKED",
    )
    .await;
    // the own PIN unlocks the same session
    let unlock = api(
        &app,
        &cashier,
        "POST",
        "/api/staff/unlock",
        json!({ "pin": CASHIER_PIN }),
    );
    let (status, brief) = json_of(send(&app, unlock).await).await;
    assert_eq!(status, StatusCode::OK, "{brief}");
    assert_eq!(brief["role"], "cashier");
    assert_eq!(
        send(&app, get(&app, &cashier, "/api/staff/me"))
            .await
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        send(&app, get(&app, &cashier, "/staff/kasir"))
            .await
            .status(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn an_idle_locked_session_logs_out_by_api_and_by_form() {
    let app = TestApp::new().await;
    let by_api = app.login(Role::Cashier).await;
    let by_form = app.login(Role::Owner).await;
    app.advance(PAST_IDLE);
    let res = send(
        &app,
        api(&app, &by_api, "POST", "/api/staff/logout", json!({})),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(header_of(&res, "clear-site-data"), "\"cache\"");
    assert!(
        set_cookies(&res)
            .iter()
            .any(|c| c.starts_with("pm_sid=;") || c.contains("Max-Age=0")),
        "{:?}",
        set_cookies(&res)
    );
    assert_error(
        send(&app, get(&app, &by_api, "/api/staff/me")).await,
        StatusCode::UNAUTHORIZED,
        "UNAUTHENTICATED",
    )
    .await;

    let body = format!("_csrf={}", by_form.csrf_token);
    let res = send(
        &app,
        with_cookie(form("/staff/logout", &body), &by_form.cookie),
    )
    .await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(header_of(&res, "location"), "/staff/login");
    assert_eq!(header_of(&res, "clear-site-data"), "\"cache\"");
    assert_eq!(header_of(&res, "cache-control"), "no-store");
    let cleared = cookie_pair(&res, "pm_sid").unwrap_or_default();
    assert_eq!(cleared, "pm_sid=", "the session cookie is expired");
    assert_error(
        send(&app, get(&app, &by_form, "/api/staff/me")).await,
        StatusCode::UNAUTHORIZED,
        "UNAUTHENTICATED",
    )
    .await;
}

#[tokio::test]
async fn the_logout_form_works_without_javascript_while_unlocked() {
    let app = TestApp::new().await;
    let kitchen = app.login(Role::Kitchen).await;
    let body = format!("_csrf={}", kitchen.csrf_token);
    let res = send(
        &app,
        with_cookie(form("/staff/logout", &body), &kitchen.cookie),
    )
    .await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(header_of(&res, "location"), "/staff/login");
    assert_eq!(
        send(&app, get(&app, &kitchen, "/staff/antrean"))
            .await
            .status(),
        StatusCode::SEE_OTHER,
        "the old cookie no longer opens the board"
    );
}

#[tokio::test]
async fn the_kitchen_session_never_idle_locks() {
    let app = TestApp::new().await;
    let kitchen = app.login(Role::Kitchen).await;
    app.advance(4 * PAST_IDLE);
    let (status, board) = json_of(send(&app, get(&app, &kitchen, "/api/staff/queue")).await).await;
    assert_eq!(status, StatusCode::OK, "{board}");
    assert_eq!(
        send(&app, get(&app, &kitchen, "/staff/antrean"))
            .await
            .status(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn background_requests_never_refresh_the_idle_timer() {
    let app = TestApp::new().await;
    let quiet = app.login(Role::Cashier).await;
    let active = app.login(Role::Cashier).await;
    app.advance(SESSION_IDLE_MS - 5 * 60_000);
    // status reads, flagged requests and holds are background (4.7)
    for uri in [
        "/api/staff/bills",
        "/api/staff/summary",
        "/api/staff/me",
        "/api/staff/alerts",
    ] {
        assert_eq!(
            send(&app, get(&app, &quiet, uri)).await.status(),
            StatusCode::OK,
            "{uri}"
        );
    }
    let flagged = with_header(get(&app, &quiet, "/api/staff/menu"), "x-pm-background", "1");
    assert_eq!(send(&app, flagged).await.status(), StatusCode::OK);
    // a page view and a scan are the cashier's own actions
    assert_eq!(
        send(&app, get(&app, &active, "/staff/kasir"))
            .await
            .status(),
        StatusCode::OK
    );
    let scan = send(&app, get(&app, &active, "/api/staff/bills/K7P4Q2")).await;
    assert_eq!(scan.status(), StatusCode::NOT_FOUND);
    app.advance(6 * 60_000);
    assert_error(
        send(&app, get(&app, &quiet, "/api/staff/me")).await,
        StatusCode::UNAUTHORIZED,
        "SESSION_LOCKED",
    )
    .await;
    assert_eq!(
        send(&app, get(&app, &active, "/api/staff/me"))
            .await
            .status(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn me_and_summary_describe_the_session() {
    let app = TestApp::new().await;
    let cashier = app.login(Role::Cashier).await;
    let (status, me) = json_of(send(&app, get(&app, &cashier, "/api/staff/me")).await).await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert_eq!(me["role"], "cashier");
    assert_eq!(me["display_name"], "Kasir Demo");
    assert_eq!(me["outlet"]["slug"], "demo");
    let (status, summary) =
        json_of(send(&app, get(&app, &cashier, "/api/staff/summary")).await).await;
    assert_eq!(status, StatusCode::OK, "{summary}");
    assert_eq!(summary["pending_cash_bills"], 0);
    // the own PIN change: a weak PIN is refused, the right one revokes the other sessions
    let other = app.login(Role::Cashier).await;
    let weak = api(
        &app,
        &cashier,
        "POST",
        "/api/staff/me/pin",
        json!({ "current_pin": CASHIER_PIN, "new_pin": "123456" }),
    );
    let (status, body) = json_of(send(&app, weak).await).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["code"], "PIN_TOO_WEAK");
    let strong = api(
        &app,
        &cashier,
        "POST",
        "/api/staff/me/pin",
        json!({ "current_pin": CASHIER_PIN, "new_pin": "580317" }),
    );
    assert_eq!(send(&app, strong).await.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        send(&app, get(&app, &cashier, "/api/staff/me"))
            .await
            .status(),
        StatusCode::OK,
        "this session stays"
    );
    assert_error(
        send(&app, get(&app, &other, "/api/staff/me")).await,
        StatusCode::UNAUTHORIZED,
        "UNAUTHENTICATED",
    )
    .await;
}

#[tokio::test]
async fn the_staff_stream_opens_for_every_role() {
    let app = TestApp::new().await;
    for role in [Role::Owner, Role::Cashier, Role::Kitchen] {
        let s = app.login(role).await;
        let res = send(&app, get(&app, &s, "/api/staff/events")).await;
        assert_eq!(res.status(), StatusCode::OK, "{role:?}");
        assert!(
            header_of(&res, "content-type").starts_with("text/event-stream"),
            "{role:?}"
        );
    }
    app.shutdown();
}
