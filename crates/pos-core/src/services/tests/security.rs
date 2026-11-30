#![cfg(test)]
//! Staff login, lockout, known devices, step-up, sessions and the audit chain (05 8.1, 13.1
//! "Security"; 06 SEC-38 to SEC-44, SEC-78).

use std::net::{IpAddr, Ipv4Addr};

use axum::extract::FromRequestParts;
use axum::http::StatusCode;
use tokio::task::JoinSet;

use super::*;
use crate::api::LoginContext;
use crate::api::{LoginRequest, RevokeAllRequest, StaffPatch};
use crate::auth::UnlockableSession;
use crate::domain::limits::{SESSION_IDLE_MS, UNKNOWN_DEVICE_CEILING};
use crate::login_guard::LOCK_MS;
use crate::realtime::DomainEvent;
use crate::services::{admin_staff, auth};
use crate::state::AppState;
use crate::testing::{CASHIER_PIN, KITCHEN_PIN, OWNER_PIN, read_json};

const WRONG_PIN: &str = "582047";

fn login_ctx(ip: u8) -> LoginContext {
    LoginContext {
        client_ip: IpAddr::V4(Ipv4Addr::new(192, 0, 2, ip)),
        known_device: None,
        user_agent_class: "other",
    }
}

fn login_req(code: &str, pin: &str) -> LoginRequest {
    LoginRequest {
        staff_code: code.into(),
        outlet_slug: Some("demo".into()),
        pin: pin.into(),
    }
}

async fn failed_evaluations(app: &TestApp) -> usize {
    audit_actions(app)
        .await
        .iter()
        .filter(|a| *a == "staff.login_failed")
        .count()
}

async fn valid(s: &AppState, hash: &str) -> bool {
    repo::sessions::get_valid(s.db.read(), hash, s.now_ms())
        .await
        .unwrap()
        .is_some()
}

/// A new process on the same database file (fresh rate limiter and hub).
async fn restart(app: &TestApp) -> AppState {
    let cfg = app.state.config.clone();
    let db = crate::db::Db::connect(&cfg.database_url, 2).await.unwrap();
    let gateway = crate::payments::PaymentGateway::from_config(&cfg).unwrap();
    let (_tx, rx) = tokio::sync::watch::channel(false);
    AppState::new(
        cfg,
        db,
        gateway,
        app.clock.clone(),
        rx,
        crate::state::TEST_ASSET_VERSION.to_owned(),
    )
}

#[tokio::test]
async fn login_success_failures_and_known_devices() {
    let app = TestApp::new().await;
    let s = &app.state;
    let page = auth::login_page_data(s, None).await.unwrap();
    assert_eq!(page.outlet.map(|o| o.slug), Some("demo".to_owned()));
    assert_eq!(
        page.demo_accounts.len(),
        3,
        "demo mode prints the demo accounts"
    );
    assert_eq!(
        code(auth::login_page_data(s, Some("tidak-ada")).await),
        ErrorCode::OutletNotFound
    );

    let ok = auth::login(s, login_req("kasir", CASHIER_PIN), login_ctx(1))
        .await
        .unwrap();
    assert_eq!(ok.response.staff.role, Role::Cashier);
    assert_eq!(
        ok.response.redirect_to,
        crate::auth::role_home(Role::Cashier)
    );
    assert!(valid(s, &token_hash(&ok.session_token)).await);
    let device = ok.known_device_token.clone().unwrap();
    let known = LoginContext {
        known_device: Some(crate::auth::KnownDevice {
            token_hash: token_hash(&device),
            staff_id: app.staff_id(Role::Cashier).await,
        }),
        ..login_ctx(2)
    };
    let again = auth::login(s, login_req("KASIR", CASHIER_PIN), known)
        .await
        .unwrap();
    assert_eq!(again.known_device_token, None, "a known device is reused");

    let err = auth::login(s, login_req("KASIR", WRONG_PIN), login_ctx(3))
        .await
        .unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::PinInvalid);
    assert_eq!(err.details().unwrap()["attempts_left"], 2);
    assert_eq!(err.details().unwrap()["staff_code"], "KASIR");
    assert_eq!(
        code(auth::login(s, login_req("TIDAKADA", CASHIER_PIN), login_ctx(3)).await),
        ErrorCode::LoginFailed,
        "an unknown code is not told apart from a wrong PIN by name"
    );
    assert_eq!(
        code(auth::login(s, login_req("KASIR", "12ab56"), login_ctx(3)).await),
        ErrorCode::ValidationFailed
    );
    let elsewhere = LoginRequest {
        outlet_slug: Some("tidak-ada".into()),
        ..login_req("KASIR", CASHIER_PIN)
    };
    assert_eq!(
        code(auth::login(s, elsewhere, login_ctx(3)).await),
        ErrorCode::LoginFailed,
        "4.7: an unknown outlet answers like an unknown code"
    );
    let actions = audit_actions(&app).await;
    assert!(actions.contains(&"staff.login_succeeded".to_owned()));
    assert!(actions.contains(&"staff.login_failed".to_owned()));
    // a deactivated account cannot log in
    let owner = who(&app, Role::Owner).await;
    let kitchen = app.staff_id(Role::Kitchen).await;
    admin_staff::patch_staff(
        s,
        &owner,
        &kitchen,
        StaffPatch {
            is_active: Some(false),
            ..Default::default()
        },
        staff_ctx(),
    )
    .await
    .unwrap();
    assert_eq!(
        code(auth::login(s, login_req("DAPUR", KITCHEN_PIN), login_ctx(4)).await),
        ErrorCode::LoginFailed
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ten_parallel_wrong_pins_evaluate_at_most_three_and_the_lock_survives_a_restart() {
    let app = TestApp::new().await;
    let mut set = JoinSet::new();
    for _ in 0..10 {
        let s = app.state.clone();
        set.spawn(
            async move { auth::login(&s, login_req("KASIR", WRONG_PIN), login_ctx(9)).await },
        );
    }
    let mut codes = Vec::new();
    while let Some(r) = set.join_next().await {
        codes.push(code(r.unwrap()));
    }
    let invalid = codes
        .iter()
        .filter(|c| **c == ErrorCode::PinInvalid)
        .count();
    let locked = codes
        .iter()
        .filter(|c| **c == ErrorCode::StaffLocked)
        .count();
    assert_eq!((invalid, locked), (2, 8), "{codes:?}");
    assert_eq!(
        failed_evaluations(&app).await,
        3,
        "exactly three PIN evaluations"
    );
    assert!(
        audit_actions(&app)
            .await
            .contains(&"staff.locked".to_owned())
    );
    assert_eq!(
        code(auth::login(&app.state, login_req("KASIR", CASHIER_PIN), login_ctx(9)).await),
        ErrorCode::StaffLocked,
        "the right PIN does not open a locked pair"
    );
    let restarted = restart(&app).await;
    let err = auth::login(&restarted, login_req("KASIR", CASHIER_PIN), login_ctx(9))
        .await
        .unwrap_err();
    assert_eq!(
        err.error_code(),
        ErrorCode::StaffLocked,
        "the lock lives in the database"
    );
    assert_eq!(err.details().unwrap()["staff_code"], "KASIR");
    assert!(err.details().unwrap()["jam"].is_string());
    auth::login(&restarted, login_req("KASIR", CASHIER_PIN), login_ctx(10))
        .await
        .unwrap();
    app.advance(LOCK_MS + 1);
    auth::login(&restarted, login_req("KASIR", CASHIER_PIN), login_ctx(9))
        .await
        .unwrap();
}

#[tokio::test]
async fn unknown_device_ceiling_blocks_new_devices_but_not_known_ones() {
    let app = TestApp::new().await;
    let s = &app.state;
    let first = auth::login(s, login_req("DAPUR", KITCHEN_PIN), login_ctx(200))
        .await
        .unwrap();
    let device = first.known_device_token.unwrap();
    for ip in 0..UNKNOWN_DEVICE_CEILING {
        let ctx = login_ctx(u8::try_from(ip).unwrap());
        assert_eq!(
            code(auth::login(s, login_req("DAPUR", WRONG_PIN), ctx).await),
            ErrorCode::PinInvalid
        );
    }
    assert_eq!(
        code(auth::login(s, login_req("DAPUR", KITCHEN_PIN), login_ctx(100)).await),
        ErrorCode::UnknownDeviceBlocked
    );
    let known = LoginContext {
        known_device: Some(crate::auth::KnownDevice {
            token_hash: token_hash(&device),
            staff_id: app.staff_id(Role::Kitchen).await,
        }),
        ..login_ctx(101)
    };
    auth::login(s, login_req("DAPUR", KITCHEN_PIN), known)
        .await
        .unwrap();
    let owner = who(&app, Role::Owner).await;
    admin_staff::unlock_staff(s, &owner, &app.staff_id(Role::Kitchen).await)
        .await
        .unwrap();
    auth::login(s, login_req("DAPUR", KITCHEN_PIN), login_ctx(102))
        .await
        .unwrap();
}

#[tokio::test]
async fn unlock_logout_and_me() {
    let app = TestApp::new().await;
    let s = &app.state;
    let cashier_s = who(&app, Role::Cashier).await;
    let me = auth::me(s, &cashier_s).await.unwrap();
    assert_eq!(me.role, Role::Cashier);
    assert_eq!(me.outlet.slug, "demo");
    let brief = auth::unlock_session(s, &unlockable(&cashier_s), CASHIER_PIN, login_ctx(1))
        .await
        .unwrap();
    assert_eq!(brief.staff_id, cashier_s.staff_id);
    assert_eq!(
        code(auth::unlock_session(s, &unlockable(&cashier_s), WRONG_PIN, login_ctx(1)).await),
        ErrorCode::PinInvalid
    );
    assert!(
        audit_actions(&app)
            .await
            .contains(&"staff.unlocked".to_owned()),
        "4.4: the self unlock is audited as staff.unlocked"
    );
    let mut rx = s.hub.subscribe();
    auth::logout(s, &unlockable(&cashier_s)).await.unwrap();
    assert!(!valid(s, &cashier_s.token_hash).await);
    assert!(matches!(
        rx.try_recv().unwrap().event,
        DomainEvent::SessionRevoked { staff_id: Some(_) }
    ));
    assert!(
        audit_actions(&app)
            .await
            .contains(&"staff.logout".to_owned())
    );
    // a deactivated staff member cannot unlock an old session
    let owner = who(&app, Role::Owner).await;
    let kitchen_s = who(&app, Role::Kitchen).await;
    admin_staff::patch_staff(
        s,
        &owner,
        &kitchen_s.staff_id,
        StaffPatch {
            is_active: Some(false),
            ..Default::default()
        },
        staff_ctx(),
    )
    .await
    .unwrap();
    assert_eq!(
        code(auth::unlock_session(s, &unlockable(&kitchen_s), KITCHEN_PIN, login_ctx(1)).await),
        ErrorCode::Unauthenticated
    );
}

#[tokio::test]
async fn revoke_all_needs_the_owner_step_up() {
    let app = TestApp::new().await;
    let s = &app.state;
    let owner = who(&app, Role::Owner).await;
    let cashier_s = who(&app, Role::Cashier).await;
    let manager = who(&app, Role::Manager).await;
    let kitchen_login = auth::login(s, login_req("DAPUR", KITCHEN_PIN), login_ctx(5))
        .await
        .unwrap();
    let pin = |p: &str| RevokeAllRequest {
        step_up_pin: Some(p.to_owned()),
    };
    assert_eq!(
        code(
            auth::revoke_all_sessions(
                s,
                &owner,
                RevokeAllRequest { step_up_pin: None },
                staff_ctx()
            )
            .await
        ),
        ErrorCode::StepUpRequired,
        "4.7: an absent PIN asks for it before anything else"
    );
    assert_eq!(
        code(auth::revoke_all_sessions(s, &manager, pin(OWNER_PIN), staff_ctx()).await),
        ErrorCode::Forbidden
    );
    let err = auth::revoke_all_sessions(s, &owner, pin(WRONG_PIN), staff_ctx())
        .await
        .unwrap_err();
    assert_eq!(err.error_code(), ErrorCode::ApproverInvalid);
    assert_eq!(err.details().unwrap()["attempts_left"], 2);
    assert!(
        valid(s, &cashier_s.token_hash).await,
        "nothing is revoked without the step-up"
    );
    let mut rx = s.hub.subscribe();
    auth::revoke_all_sessions(s, &owner, pin(OWNER_PIN), staff_ctx())
        .await
        .unwrap();
    assert!(
        valid(s, &owner.token_hash).await,
        "the caller keeps their session"
    );
    assert!(!valid(s, &cashier_s.token_hash).await);
    assert!(!valid(s, &manager.token_hash).await);
    assert!(!valid(s, &token_hash(&kitchen_login.session_token)).await);
    let device = kitchen_login.known_device_token.unwrap();
    assert!(
        repo::devices::get_valid(s.db.read(), &token_hash(&device), s.now_ms())
            .await
            .unwrap()
            .is_none(),
        "known devices are revoked too"
    );
    assert!(matches!(
        rx.try_recv().unwrap().event,
        DomainEvent::SessionRevoked { staff_id: None }
    ));
    assert!(
        audit_actions(&app)
            .await
            .contains(&"sessions.revoked_all".to_owned())
    );
    // three wrong step-up PINs lock the approver on this session only
    for expected in [
        ErrorCode::ApproverInvalid,
        ErrorCode::ApproverInvalid,
        ErrorCode::StaffLocked,
    ] {
        assert_eq!(
            code(auth::revoke_all_sessions(s, &owner, pin(WRONG_PIN), staff_ctx()).await),
            expected
        );
    }
    assert_eq!(
        code(auth::revoke_all_sessions(s, &owner, pin(OWNER_PIN), staff_ctx()).await),
        ErrorCode::StaffLocked
    );
    auth::login(s, login_req("PEMILIK", OWNER_PIN), login_ctx(6))
        .await
        .unwrap();
}

#[tokio::test]
async fn audit_chain_verifies_and_detects_tampering() {
    let app = TestApp::new().await;
    let s = &app.state;
    paid_dine_in(&app).await;
    let owner = who(&app, Role::Owner).await;
    auth::logout(s, &unlockable(&owner)).await.unwrap();
    let ok = repo::audit::verify_chain(s.db.read()).await.unwrap();
    assert!(ok.rows >= 3);
    assert_eq!(ok.first_broken_id, None);
    let target: i64 = sqlx::query_scalar("SELECT id FROM audit_log ORDER BY id LIMIT 1 OFFSET 1")
        .fetch_one(s.db.read())
        .await
        .unwrap();
    let edit = "UPDATE audit_log SET after_json = '{\"amount\":1}' WHERE id = ?1";
    assert!(
        sqlx::query(edit)
            .bind(target)
            .execute(s.db.write())
            .await
            .is_err(),
        "the table refuses edits"
    );
    // an edit made around the trigger breaks the chain exactly there
    sqlx::query("DROP TRIGGER audit_log_no_update")
        .execute(s.db.write())
        .await
        .unwrap();
    sqlx::query(edit)
        .bind(target)
        .execute(s.db.write())
        .await
        .unwrap();
    let broken = repo::audit::verify_chain(s.db.read()).await.unwrap();
    assert_eq!(broken.first_broken_id, Some(target));
}

#[tokio::test]
async fn session_extractor_rejects_missing_idle_and_csrf() {
    let app = TestApp::new().await;
    let s = &app.state;
    let error_code =
        |v: &serde_json::Value| v["error"]["code"].as_str().unwrap_or_default().to_owned();
    // no cookie: JSON 401 on the API, a redirect to the login page on pages
    let (mut parts, _body) = app.get("/api/staff/me").into_parts();
    let res = StaffSession::from_request_parts(&mut parts, s)
        .await
        .unwrap_err();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        error_code(&read_json(res).await),
        ErrorCode::Unauthenticated.as_str()
    );
    let (mut parts, _body) = app.get("/staff/kasir").into_parts();
    let res = StaffSession::from_request_parts(&mut parts, s)
        .await
        .unwrap_err();
    assert!(res.status().is_redirection());
    // a valid session
    let t = app.login(Role::Cashier).await;
    let (mut parts, _body) = TestApp::with_session(app.get("/api/staff/me"), &t).into_parts();
    let session = StaffSession::from_request_parts(&mut parts, s)
        .await
        .unwrap();
    assert_eq!(session.role, Role::Cashier);
    assert_eq!(code(session.verify_csrf("salah")), ErrorCode::CsrfRejected);
    session.verify_csrf(&t.csrf_token).unwrap();
    // an unsafe API call needs the CSRF header
    let mut req = app.json("POST", "/api/staff/logout", serde_json::json!({}));
    req.headers_mut()
        .insert(axum::http::header::COOKIE, t.cookie.parse().unwrap());
    let (mut parts, _body) = req.into_parts();
    let res = StaffSession::from_request_parts(&mut parts, s)
        .await
        .unwrap_err();
    assert_eq!(
        error_code(&read_json(res).await),
        ErrorCode::CsrfRejected.as_str()
    );
    // 15 idle minutes lock a cashier session; only the unlock screen still accepts it
    app.advance(SESSION_IDLE_MS + 1);
    let (mut parts, _body) = TestApp::with_session(app.get("/api/staff/me"), &t).into_parts();
    let res = StaffSession::from_request_parts(&mut parts, s)
        .await
        .unwrap_err();
    assert_eq!(
        error_code(&read_json(res).await),
        ErrorCode::SessionLocked.as_str()
    );
    // 8.C: `UnlockableSession` lifts the lock only on its three POST routes
    for path in ["/api/staff/unlock", "/api/staff/logout", "/staff/logout"] {
        let mut req = TestApp::with_session(app.json("POST", path, serde_json::json!({})), &t);
        req.headers_mut()
            .insert("x-csrf-token", t.csrf_token.parse().unwrap());
        let (mut parts, _body) = req.into_parts();
        let unlockable = UnlockableSession::from_request_parts(&mut parts, s)
            .await
            .unwrap();
        assert!(unlockable.idle_locked, "{path}");
    }
    // a page route answers the lock with a redirect to the login page
    let (mut parts, _body) = TestApp::with_session(app.get("/staff/kasir"), &t).into_parts();
    let res = UnlockableSession::from_request_parts(&mut parts, s)
        .await
        .unwrap_err();
    assert_eq!(res.status(), axum::http::StatusCode::SEE_OTHER);
    assert!(
        res.headers()[axum::http::header::LOCATION]
            .to_str()
            .unwrap()
            .starts_with("/staff/login")
    );
    for (method, path) in [
        ("GET", "/api/staff/unlock"),
        ("POST", "/api/staff/bills/x/hold"),
        ("GET", "/api/staff/me"),
        ("POST", "/api/staff/unlock/extra"),
    ] {
        let mut req = TestApp::with_session(app.json(method, path, serde_json::json!({})), &t);
        req.headers_mut()
            .insert("x-csrf-token", t.csrf_token.parse().unwrap());
        let (mut parts, _body) = req.into_parts();
        let res = UnlockableSession::from_request_parts(&mut parts, s)
            .await
            .unwrap_err();
        assert_eq!(
            error_code(&read_json(res).await),
            ErrorCode::SessionLocked.as_str(),
            "{method} {path} behaves as StaffSession"
        );
    }
}

#[tokio::test]
async fn token_probes_are_throttled_per_ip_and_known_tokens_never_count() {
    // 4.5 TokenProbe, 5.1, 06 SEC-02 (MUST): more than 30 unknown-token 404s from one client
    // IP in 10 min answer 429 for 10 min
    use crate::services::{ProbeToken, menu_query, ordering, token_route};
    let app = TestApp::new().await;
    let s = &app.state;
    let prober = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9));
    let neighbour = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 10));
    let mine = air_order(&app, PaymentMethod::Cash).await;
    let snapshot = |ip: IpAddr, token: String| async move {
        token_route(
            s,
            ip,
            ProbeToken::Order(&token),
            ordering::order_snapshot(s, &token),
        )
        .await
    };
    // a known token's 404 (no QRIS charge on a cash bill) is not a probe, however often
    for _ in 0..40 {
        let t = mine.public_token.clone();
        assert_eq!(
            code(
                token_route(
                    s,
                    prober,
                    ProbeToken::Order(&t),
                    ordering::qris_image(s, &t)
                )
                .await
            ),
            ErrorCode::OrderNotFound
        );
    }
    // 30 unknown or malformed tokens answer the uniform 404 (order and table tokens count)
    for i in 0..30 {
        let r = match i % 3 {
            0 => snapshot(prober, format!("{:0>22}", i)).await.map(|_| ()),
            1 => snapshot(prober, "pendek".to_owned()).await.map(|_| ()),
            _ => {
                let t = format!("{:A>16}", i);
                token_route(
                    s,
                    prober,
                    ProbeToken::Table(&t),
                    menu_query::menu_for_table(s, &t),
                )
                .await
                .map(|_| ())
            }
        };
        let e = r.unwrap_err();
        assert!(
            matches!(
                e.error_code(),
                ErrorCode::OrderNotFound | ErrorCode::TableQrInvalid
            ),
            "{i}: {:?}",
            e.error_code()
        );
    }
    assert!(
        snapshot(prober, mine.public_token.clone()).await.is_ok(),
        "30 probes do not block yet"
    );
    // the 31st becomes 429 RATE_LIMITED, and the address is blocked for 10 min, also for its
    // own valid tokens; another address is not affected
    let e = snapshot(prober, "B".repeat(22)).await.unwrap_err();
    assert_eq!(e.error_code(), ErrorCode::RateLimited);
    assert_eq!(e.retry_after_s(), Some(600));
    let blocked = snapshot(prober, mine.public_token.clone())
        .await
        .unwrap_err();
    assert_eq!(blocked.error_code(), ErrorCode::RateLimited);
    assert!(blocked.retry_after_s().is_some_and(|r| r > 0 && r <= 600));
    assert!(snapshot(neighbour, mine.public_token.clone()).await.is_ok());
    app.advance(600_000);
    assert!(
        snapshot(prober, mine.public_token.clone()).await.is_ok(),
        "the block ends after 10 min"
    );
    // a revoked table token (410) and an active one that the 410 helper refuses are known
    // tokens, not probes
    let manager = who(&app, Role::Manager).await;
    let five = crate::services::admin_tables::list_tables(s, &manager)
        .await
        .unwrap()
        .into_iter()
        .find(|t| t.number == 5)
        .unwrap();
    let old_token = app.table_token(5).await;
    crate::services::admin_tables::regenerate_table_token(s, &manager, &five.id)
        .await
        .unwrap();
    let active = app.table_token(6).await;
    for _ in 0..35 {
        assert_eq!(
            code(
                token_route(
                    s,
                    neighbour,
                    ProbeToken::Table(&old_token),
                    menu_query::menu_for_table(s, &old_token)
                )
                .await
            ),
            ErrorCode::TableQrRevoked
        );
        assert_eq!(
            code(
                token_route(
                    s,
                    neighbour,
                    ProbeToken::Table(&active),
                    menu_query::revoked_table_outlet(s, &active)
                )
                .await
            ),
            ErrorCode::TableQrInvalid
        );
    }
    assert!(snapshot(neighbour, mine.public_token.clone()).await.is_ok());
    // StatusBatch: burst 10 per client IP, then 429 with Retry-After
    let req = crate::api::StatusBatchRequest {
        tokens: vec![mine.public_token.clone()],
    };
    for _ in 0..10 {
        s.limiter.status_batch_check(neighbour, s.now_ms()).unwrap();
        assert_eq!(ordering::status_batch(s, &req).await.unwrap().len(), 1);
    }
    let e = s
        .limiter
        .status_batch_check(neighbour, s.now_ms())
        .unwrap_err();
    assert_eq!(e.error_code(), ErrorCode::RateLimited);
    assert_eq!(e.retry_after_s(), Some(6));
}
