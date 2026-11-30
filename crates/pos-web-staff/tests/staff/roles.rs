//! The role matrix of BUILD_SPEC 5.4 for every route: 401 (API) or 303 to the login page
//! (pages) without a session, 403 for a wrong role before the body is read, CSRF on every unsafe
//! method, and 404 for a malformed id before any body or service.

use axum::http::StatusCode;
use pos_core::testing::TestApp;
use pos_core::{MenuItemId, OptionId, OrderId, Role};

use crate::support::{
    assert_error, form, header_of, json_of, raw, send, text_of, with_cookie, with_cookie_only,
    with_header,
};

/// Who passes a route's gate (5.4 role column).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gate {
    /// Any staff session.
    Any,
    /// `UnlockableSession`: any staff, also idle-locked.
    Unlockable,
    /// `CashierOps`: owner, manager, cashier.
    Cashier,
    /// `KitchenOps`: owner, manager, cashier, kitchen.
    Kitchen,
}

impl Gate {
    fn allows(self, role: Role) -> bool {
        match self {
            Self::Any | Self::Unlockable | Self::Kitchen => true,
            Self::Cashier => role != Role::Kitchen,
        }
    }
}

/// Every protected route of 5.4 with well-formed (random) ids.
fn routes() -> Vec<(&'static str, String, Gate)> {
    let o = OrderId::generate();
    let i = MenuItemId::generate();
    let op = OptionId::generate();
    vec![
        ("GET", "/staff".to_owned(), Gate::Any),
        ("GET", "/staff/kasir".to_owned(), Gate::Cashier),
        ("GET", "/staff/kasir?tab=bungkus".to_owned(), Gate::Cashier),
        ("GET", "/staff/kasir/bungkus".to_owned(), Gate::Cashier),
        ("GET", "/staff/antrean".to_owned(), Gate::Kitchen),
        (
            "GET",
            format!("/staff/orders/{o}/qr.svg?target=receipt"),
            Gate::Cashier,
        ),
        ("GET", format!("/staff/orders/{o}/qris.png"), Gate::Cashier),
        ("POST", "/staff/logout".to_owned(), Gate::Unlockable),
        ("POST", "/api/staff/unlock".to_owned(), Gate::Unlockable),
        ("POST", "/api/staff/logout".to_owned(), Gate::Unlockable),
        ("GET", "/api/staff/me".to_owned(), Gate::Any),
        ("GET", "/api/staff/summary".to_owned(), Gate::Any),
        ("POST", "/api/staff/me/pin".to_owned(), Gate::Any),
        ("GET", "/api/staff/events".to_owned(), Gate::Any),
        ("GET", "/api/staff/menu".to_owned(), Gate::Cashier),
        ("GET", "/api/staff/bills".to_owned(), Gate::Cashier),
        ("GET", "/api/staff/bills/K7P4Q2".to_owned(), Gate::Cashier),
        ("POST", format!("/api/staff/bills/{o}/hold"), Gate::Cashier),
        (
            "POST",
            format!("/api/staff/bills/{o}/confirm-cash"),
            Gate::Cashier,
        ),
        (
            "POST",
            format!("/api/staff/bills/{o}/cancel"),
            Gate::Cashier,
        ),
        (
            "POST",
            format!("/api/staff/bills/{o}/recreate"),
            Gate::Cashier,
        ),
        ("GET", "/api/staff/alerts".to_owned(), Gate::Cashier),
        ("POST", "/api/staff/orders".to_owned(), Gate::Cashier),
        ("GET", format!("/api/staff/orders/{o}"), Gate::Cashier),
        (
            "POST",
            format!("/api/staff/orders/{o}/check-payment"),
            Gate::Cashier,
        ),
        (
            "POST",
            format!("/api/staff/orders/{o}/switch-to-cash"),
            Gate::Cashier,
        ),
        (
            "POST",
            format!("/api/staff/orders/{o}/cancel"),
            Gate::Cashier,
        ),
        (
            "POST",
            format!("/api/demo/staff/orders/{o}/settle"),
            Gate::Cashier,
        ),
        ("GET", "/api/staff/queue".to_owned(), Gate::Kitchen),
        (
            "POST",
            format!("/api/staff/orders/{o}/transition"),
            Gate::Kitchen,
        ),
        ("POST", format!("/api/staff/orders/{o}/undo"), Gate::Kitchen),
        (
            "POST",
            format!("/api/staff/orders/{o}/announce"),
            Gate::Kitchen,
        ),
        (
            "POST",
            format!("/api/staff/menu-items/{i}/availability"),
            Gate::Kitchen,
        ),
        (
            "POST",
            format!("/api/staff/options/{op}/availability"),
            Gate::Kitchen,
        ),
    ]
}

fn is_api(path: &str) -> bool {
    path.starts_with("/api/")
}

/// A body no route accepts: the gates must answer before it is read.
const BAD_TYPE: &str = "text/plain";
const BAD_BODY: &str = "{";

#[tokio::test]
async fn without_a_session_every_route_answers_401_or_the_login_redirect() {
    let app = TestApp::new().await;
    for (method, path, _) in routes() {
        let res = send(&app, raw(method, &path, BAD_TYPE, BAD_BODY)).await;
        if is_api(&path) {
            assert_error(res, StatusCode::UNAUTHORIZED, "UNAUTHENTICATED").await;
        } else {
            assert_eq!(res.status(), StatusCode::SEE_OTHER, "{method} {path}");
            let to = header_of(&res, "location");
            assert!(to.starts_with("/staff/login"), "{method} {path}: {to}");
            assert_eq!(header_of(&res, "cache-control"), "no-store");
        }
    }
}

#[tokio::test]
async fn a_wrong_role_is_403_before_the_body_is_read() {
    let app = TestApp::new().await;
    let kitchen = app.login(Role::Kitchen).await;
    for (method, path, gate) in routes() {
        if gate.allows(Role::Kitchen) {
            continue;
        }
        let req = with_header(
            with_cookie_only(raw(method, &path, BAD_TYPE, BAD_BODY), &kitchen),
            "x-csrf-token",
            &kitchen.csrf_token,
        );
        let res = send(&app, req).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{method} {path}");
        if is_api(&path) {
            let (_, body) = json_of(res).await;
            assert_eq!(body["error"]["code"], "FORBIDDEN", "{path}: {body}");
        } else if path.starts_with("/staff/kasir") {
            // the page variant renders the staff FORBIDDEN page (03 S1.4)
            assert!(header_of(&res, "content-type").starts_with("text/html"));
            assert_eq!(header_of(&res, "cache-control"), "no-store");
            let (_, html) = text_of(res).await;
            assert!(html.contains("<main"), "{path}: a page, not JSON");
            assert!(!html.contains("Rp"), "{path}");
            // `details.permission` names the action (core-contract 7.3, pos-ui action_label)
            assert!(
                html.contains("mengonfirmasi pembayaran tunai"),
                "{path}: {html}"
            );
        }
    }
}

#[tokio::test]
async fn every_allowed_role_passes_the_gate() {
    let app = TestApp::new().await;
    for role in [Role::Owner, Role::Manager, Role::Cashier, Role::Kitchen] {
        for (method, path, gate) in routes() {
            if !gate.allows(role) {
                continue;
            }
            // a fresh session per request: the logout routes end the one they get
            let s = app.login(role).await;
            let req = with_header(
                with_cookie_only(raw(method, &path, BAD_TYPE, BAD_BODY), &s),
                "x-csrf-token",
                &s.csrf_token,
            );
            let res = send(&app, req).await;
            let status = res.status();
            assert!(
                status != StatusCode::UNAUTHORIZED && status != StatusCode::FORBIDDEN,
                "{role:?} {method} {path}: {status}"
            );
        }
    }
}

#[tokio::test]
async fn unsafe_api_methods_need_the_session_csrf_header() {
    let app = TestApp::new().await;
    let owner = app.login(Role::Owner).await;
    for (method, path, _) in routes() {
        if method != "POST" || !is_api(&path) {
            continue;
        }
        let missing = with_cookie_only(raw(method, &path, "application/json", "{}"), &owner);
        assert_error(
            send(&app, missing).await,
            StatusCode::FORBIDDEN,
            "CSRF_REJECTED",
        )
        .await;
        let wrong = with_header(
            with_cookie_only(raw(method, &path, "application/json", "{}"), &owner),
            "x-csrf-token",
            "bukan-token-sesi-ini",
        );
        assert_error(
            send(&app, wrong).await,
            StatusCode::FORBIDDEN,
            "CSRF_REJECTED",
        )
        .await;
    }
    // the session is still usable: a rejected request changed nothing
    let me = crate::support::get(&app, &owner, "/api/staff/me");
    assert_eq!(send(&app, me).await.status(), StatusCode::OK);
}

#[tokio::test]
async fn the_logout_form_needs_the_session_csrf_field() {
    let app = TestApp::new().await;
    let cashier = app.login(Role::Cashier).await;
    for body in ["", "_csrf=", "_csrf=salah"] {
        let res = send(
            &app,
            with_cookie(form("/staff/logout", body), &cashier.cookie),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "body {body:?}");
        assert!(header_of(&res, "content-type").starts_with("text/html"));
    }
    // a JSON body is not the form
    let json = with_cookie(
        raw("POST", "/staff/logout", "application/json", "{}"),
        &cashier.cookie,
    );
    assert!(send(&app, json).await.status().is_client_error());
    // the session survived every rejected attempt
    let me = crate::support::get(&app, &cashier, "/api/staff/me");
    assert_eq!(send(&app, me).await.status(), StatusCode::OK);
}

#[tokio::test]
async fn malformed_ids_are_404_before_the_body() {
    let app = TestApp::new().await;
    let owner = app.login(Role::Owner).await;
    for (method, path) in [
        ("GET", "/staff/orders/bukan-id/qr.svg?target=receipt"),
        ("GET", "/staff/orders/BUKAN/qris.png"),
        ("POST", "/api/staff/bills/123/hold"),
        ("POST", "/api/staff/bills/123/confirm-cash"),
        ("POST", "/api/staff/bills/123/cancel"),
        ("POST", "/api/staff/bills/123/recreate"),
        ("GET", "/api/staff/orders/123"),
        ("POST", "/api/staff/orders/123/check-payment"),
        ("POST", "/api/staff/orders/123/switch-to-cash"),
        ("POST", "/api/staff/orders/123/cancel"),
        ("POST", "/api/demo/staff/orders/123/settle"),
        ("POST", "/api/staff/orders/123/transition"),
        ("POST", "/api/staff/orders/123/undo"),
        ("POST", "/api/staff/orders/123/announce"),
        ("POST", "/api/staff/menu-items/123/availability"),
        ("POST", "/api/staff/options/123/availability"),
        (
            "POST",
            "/api/staff/orders/8D6F0F2E-2B51-4C79-9A8F-0D3E1B2C3D4E/transition",
        ),
    ] {
        let req = with_header(
            with_cookie_only(raw(method, path, BAD_TYPE, BAD_BODY), &owner),
            "x-csrf-token",
            &owner.csrf_token,
        );
        let res = send(&app, req).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{method} {path}");
    }
}

#[tokio::test]
async fn unknown_paths_and_methods_are_not_routes() {
    let app = TestApp::new().await;
    let owner = app.login(Role::Owner).await;
    for (method, path) in [
        ("GET", "/staff/kasir/tagihan"),
        ("GET", "/api/staff/bills/a/b"),
        ("DELETE", "/api/staff/me"),
        ("PUT", "/api/staff/orders"),
        ("GET", "/assets/000000000000/ui/css/tokens.css"),
    ] {
        let req = with_header(
            with_cookie_only(raw(method, path, "application/json", "{}"), &owner),
            "x-csrf-token",
            &owner.csrf_token,
        );
        let status = send(&app, req).await.status();
        assert!(
            status == StatusCode::NOT_FOUND || status == StatusCode::METHOD_NOT_ALLOWED,
            "{method} {path}: {status}"
        );
    }
    // a page route takes GET only
    let req = with_cookie_only(raw("POST", "/staff/kasir", BAD_TYPE, BAD_BODY), &owner);
    assert_eq!(
        send(&app, req).await.status(),
        StatusCode::METHOD_NOT_ALLOWED
    );
}
