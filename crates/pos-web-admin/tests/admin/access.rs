//! The 5.5 role column and 06 SEC-64: every `/api/admin/**` route, both DELETE routes included,
//! answers 401 without a session and 403 FORBIDDEN for cashiers and kitchen staff before its
//! body is read; the owner routes refuse managers; managers manage only cashier and kitchen
//! accounts.

use pos_core::Role;
use pos_core::testing::{OWNER_PIN, TestSession, read_json};
use serde_json::{Value, json};

use super::{Admin, code};

type Call = (&'static str, String, Value);

async fn manager_routes(t: &Admin) -> Vec<Call> {
    let manager = t.app.login(Role::Manager).await;
    let item = t.app.item_id("Es Teh Manis").await.to_string();
    let categories = t.read("/api/admin/categories", &manager).await;
    let category = categories[0]["id"].as_str().unwrap_or_default().to_owned();
    let groups = t.read("/api/admin/option-groups", &manager).await;
    let group = groups[0]["id"].as_str().unwrap_or_default().to_owned();
    let tables = t.read("/api/admin/tables", &manager).await;
    let table = tables[0]["id"].as_str().unwrap_or_default().to_owned();
    let cashier = t.app.staff_id(Role::Cashier).await.to_string();
    let order = "00000000-0000-4000-8000-000000000000";
    vec![
        ("GET", "/api/admin/categories".into(), json!(null)),
        ("POST", "/api/admin/categories".into(), json!({})),
        (
            "PATCH",
            format!("/api/admin/categories/{category}"),
            json!({}),
        ),
        ("POST", "/api/admin/categories/sort".into(), json!({})),
        (
            "POST",
            format!("/api/admin/categories/{category}/items/sort"),
            json!({}),
        ),
        ("GET", "/api/admin/menu-items".into(), json!(null)),
        ("POST", "/api/admin/menu-items".into(), json!({})),
        ("GET", format!("/api/admin/menu-items/{item}"), json!(null)),
        ("PATCH", format!("/api/admin/menu-items/{item}"), json!({})),
        (
            "POST",
            format!("/api/admin/menu-items/{item}/archive"),
            json!(null),
        ),
        (
            "POST",
            format!("/api/admin/menu-items/{item}/restore"),
            json!(null),
        ),
        (
            "POST",
            format!("/api/admin/menu-items/{item}/photo"),
            json!({}),
        ),
        (
            "DELETE",
            format!("/api/admin/menu-items/{item}/photo"),
            json!(null),
        ),
        ("GET", "/api/admin/option-groups".into(), json!(null)),
        ("POST", "/api/admin/option-groups".into(), json!({})),
        (
            "PUT",
            format!("/api/admin/option-groups/{group}"),
            json!({}),
        ),
        ("GET", "/api/admin/tables".into(), json!(null)),
        ("POST", "/api/admin/tables".into(), json!({})),
        ("POST", "/api/admin/tables/bulk".into(), json!({})),
        ("PATCH", format!("/api/admin/tables/{table}"), json!({})),
        (
            "POST",
            format!("/api/admin/tables/{table}/regenerate-token"),
            json!(null),
        ),
        ("GET", "/api/admin/outlet".into(), json!(null)),
        ("POST", "/api/admin/outlet/pause".into(), json!({})),
        ("POST", "/api/admin/tv/test-voice".into(), json!(null)),
        (
            "GET",
            "/api/admin/reports/daily?date=2026-11-27".into(),
            json!(null),
        ),
        (
            "GET",
            "/api/admin/reports/daily/orders?date=2026-11-27".into(),
            json!(null),
        ),
        ("POST", format!("/api/admin/orders/{order}/void"), json!({})),
        ("GET", "/api/admin/approvers".into(), json!(null)),
        ("GET", "/api/admin/refunds".into(), json!(null)),
        ("GET", "/api/admin/staff".into(), json!(null)),
        ("POST", "/api/admin/staff".into(), json!({})),
        ("PATCH", format!("/api/admin/staff/{cashier}"), json!({})),
        (
            "POST",
            format!("/api/admin/staff/{cashier}/reset-pin"),
            json!({}),
        ),
        (
            "POST",
            format!("/api/admin/staff/{cashier}/unlock"),
            json!(null),
        ),
        // last: the two archive routes change the fixture for the calls above
        (
            "DELETE",
            format!("/api/admin/option-groups/{group}"),
            json!(null),
        ),
        (
            "DELETE",
            format!("/api/admin/categories/{category}"),
            json!(null),
        ),
    ]
}

fn owner_routes() -> Vec<Call> {
    vec![
        ("PATCH", "/api/admin/outlet".into(), json!({})),
        (
            "POST",
            "/api/admin/payments/00000000-0000-4000-8000-000000000000/mark-refunded".into(),
            json!({}),
        ),
        ("POST", "/api/admin/sessions/revoke-all".into(), json!({})),
    ]
}

async fn call(t: &Admin, (method, uri, body): &Call, who: Option<&TestSession>) -> (u16, String) {
    let res = match (who, *method) {
        (None, "GET") => t.get(uri, None).await,
        (None, _) => t.send(t.app.json(method, uri, body.clone())).await,
        (Some(s), "GET") => t.get(uri, Some(s)).await,
        (Some(s), _) => t.api(method, uri, body.clone(), s).await,
    };
    let status = res.status().as_u16();
    if status == 204 {
        // an archive (DELETE) succeeded: no body
        return (status, String::new());
    }
    let body = read_json(res).await;
    (
        status,
        body["error"]["code"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
    )
}

#[tokio::test]
async fn api_role_matrix_answers_before_the_body() {
    let t = Admin::new().await;
    let manager_calls = manager_routes(&t).await;
    let owner_calls = owner_routes();
    let everything: Vec<&Call> = manager_calls.iter().chain(owner_calls.iter()).collect();

    for c in &everything {
        let (status, code) = call(&t, c, None).await;
        assert_eq!(
            (status, code.as_str()),
            (401, "UNAUTHENTICATED"),
            "anonymous {} {}",
            c.0,
            c.1
        );
    }
    for role in [Role::Cashier, Role::Kitchen] {
        let who = t.app.login(role).await;
        for c in &everything {
            let (status, code) = call(&t, c, Some(&who)).await;
            assert_eq!(
                (status, code.as_str()),
                (403, "FORBIDDEN"),
                "{role:?} {} {}",
                c.0,
                c.1
            );
        }
    }
    let manager = t.app.login(Role::Manager).await;
    for c in &manager_calls {
        let (status, code) = call(&t, c, Some(&manager)).await;
        assert!(
            status != 401 && code != "FORBIDDEN" && code != "CSRF_REJECTED",
            "manager reaches {} {}: {status} {code}",
            c.0,
            c.1
        );
    }
    for c in &owner_calls {
        let (status, code) = call(&t, c, Some(&manager)).await;
        assert_eq!(
            (status, code.as_str()),
            (403, "FORBIDDEN"),
            "owner only: {} {}",
            c.0,
            c.1
        );
    }
    let owner = t.app.login(Role::Owner).await;
    for c in &everything {
        let (status, code) = call(&t, c, Some(&owner)).await;
        assert!(
            status != 401 && code != "FORBIDDEN" && code != "CSRF_REJECTED",
            "owner reaches {} {}: {status} {code}",
            c.0,
            c.1
        );
    }
    // an unsafe API call with the cookie but without X-CSRF-Token is refused
    let mut req = t
        .app
        .json("POST", "/api/admin/outlet/pause", json!({"paused": true}));
    if let Ok(v) = owner.cookie.parse() {
        req.headers_mut().insert(axum::http::header::COOKIE, v);
    }
    let res = t.send(req).await;
    assert_eq!(res.status(), 403);
    assert_eq!(code(res).await, "CSRF_REJECTED");
    let outlet = t.read("/api/admin/outlet", &owner).await;
    assert_eq!(
        outlet["ordering_paused"], false,
        "the refused pause changed nothing"
    );
}

#[tokio::test]
async fn staff_accounts_follow_sec_64() {
    let t = Admin::new().await;
    let manager = t.app.login(Role::Manager).await;
    let owner = t.app.login(Role::Owner).await;

    let roles = |list: &Value| -> Vec<String> {
        list.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|s| s["role"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    };
    let seen_by_manager = roles(&t.read("/api/admin/staff", &manager).await);
    assert!(!seen_by_manager.is_empty());
    assert!(
        seen_by_manager
            .iter()
            .all(|r| r == "cashier" || r == "kitchen"),
        "a manager lists only cashier and kitchen accounts: {seen_by_manager:?}"
    );
    let seen_by_owner = roles(&t.read("/api/admin/staff", &owner).await);
    assert!(
        seen_by_owner.iter().any(|r| r == "owner") && seen_by_owner.iter().any(|r| r == "manager")
    );

    let new_staff = |name: &str, code: &str, role: &str, step_up: Option<&str>| json!({"display_name": name, "staff_code": code, "role": role, "pin": "583920", "step_up_pin": step_up});
    let res = t
        .api(
            "POST",
            "/api/admin/staff",
            new_staff("Manajer Baru", "MNJBARU", "manager", None),
            &manager,
        )
        .await;
    assert_eq!(res.status(), 403);
    assert_eq!(
        code(res).await,
        "FORBIDDEN",
        "a manager never grants manager"
    );
    let res = t
        .api(
            "POST",
            "/api/admin/staff",
            new_staff("Kasir Sore", "KSRSORE", "cashier", None),
            &manager,
        )
        .await;
    assert_eq!(res.status(), 201, "a manager adds a cashier");

    let res = t
        .api(
            "POST",
            "/api/admin/staff",
            new_staff("Manajer Dua", "MNJDUA", "manager", None),
            &owner,
        )
        .await;
    assert_eq!(res.status(), 403);
    assert_eq!(
        code(res).await,
        "STEP_UP_REQUIRED",
        "granting manager needs the owner PIN"
    );
    let res = t
        .api(
            "POST",
            "/api/admin/staff",
            new_staff("Manajer Dua", "MNJDUA", "manager", Some(OWNER_PIN)),
            &owner,
        )
        .await;
    assert_eq!(res.status(), 201);

    let owner_id = t.app.staff_id(Role::Owner).await;
    let res = t
        .api(
            "PATCH",
            &format!("/api/admin/staff/{owner_id}"),
            json!({"display_name": "Bukan Pemilik"}),
            &manager,
        )
        .await;
    assert_eq!(res.status(), 403);
    assert_eq!(
        code(res).await,
        "FORBIDDEN",
        "a manager never edits the owner"
    );
    let res = t
        .api(
            "POST",
            &format!("/api/admin/staff/{owner_id}/reset-pin"),
            json!({"new_pin": "583920"}),
            &manager,
        )
        .await;
    assert_eq!(res.status(), 403, "nor resets the owner's PIN");
}
