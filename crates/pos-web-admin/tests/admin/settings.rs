//! S8 step-up paths (4.2, 06 2.6): payment keys need the owner PIN (403 STEP_UP_REQUIRED, then
//! APPROVER_INVALID for a wrong PIN), other keys do not, a stale version is EDIT_CONFLICT with
//! "Muat Ulang"; managers pause ordering but never patch the outlet; revoke-all needs the PIN and
//! keeps the caller's session; sections follow the role (D-23); the TV margin field carries the
//! name the TV corner check cites (04 3.1, 4.3).

use pos_core::Role;
use pos_core::testing::{OWNER_PIN, read_json};
use serde_json::json;

use super::{Admin, code, html, location};

const OWNER_PIN_NEEDED: &str = "Masukkan PIN pemilik untuk menyimpan perubahan ini.";
const OWNER_PIN_WRONG: &str = "PIN pemilik tidak cocok. Periksa lalu coba lagi.";
const TAX_CONFIRM_NEEDED: &str = "Tarif baru belum dikonfirmasi. Tarif belum disimpan.";
const HOURS_NONE: &str = "Belum ada hari buka yang dipilih. Jam buka belum disimpan.";
const PIN_LOCKED: &str = "PIN pemilik dikunci sampai pukul";
const FORBIDDEN: &str = "Akun ini tidak punya izin untuk";
/// The overscan setting's name (04 3.1). The TV corner check tells staff to "atur Margin aman
/// layar" (04 4.3, pos-web-display `CORNERS_TEXT`), so Pengaturan must use this exact name.
const TV_MARGIN_LABEL: &str = "Margin aman layar";

#[tokio::test]
async fn payment_keys_need_the_owner_pin_on_the_api() {
    let t = Admin::new().await;
    let owner = t.app.login(Role::Owner).await;
    let outlet = t.read("/api/admin/outlet", &owner).await;
    let version = outlet["updated_at"].as_i64().unwrap_or_default();

    let res = t
        .api(
            "PATCH",
            "/api/admin/outlet",
            json!({"tax_rate_bp": 1000, "expected_updated_at": version}),
            &owner,
        )
        .await;
    assert_eq!(res.status(), 403);
    assert_eq!(code(res).await, "STEP_UP_REQUIRED");
    let res = t
        .api(
            "PATCH",
            "/api/admin/outlet",
            json!({"tax_rate_bp": 1000, "expected_updated_at": version, "step_up_pin": "909090"}),
            &owner,
        )
        .await;
    assert_eq!(res.status(), 403);
    assert_eq!(code(res).await, "APPROVER_INVALID");
    let res = t
        .api(
            "PATCH",
            "/api/admin/outlet",
            json!({"tax_rate_bp": 1000, "expected_updated_at": version, "step_up_pin": OWNER_PIN}),
            &owner,
        )
        .await;
    assert_eq!(res.status(), 200);
    let saved = read_json(res).await;
    assert_eq!(saved["tax_rate_bp"], 1000);
    let next = saved["updated_at"].as_i64().unwrap_or_default();
    t.app.advance(1_000);

    let res = t
        .api(
            "PATCH",
            "/api/admin/outlet",
            json!({"collect_nickname": false, "expected_updated_at": next}),
            &owner,
        )
        .await;
    assert_eq!(res.status(), 200, "a non-payment key needs no PIN");
    let res = t
        .api(
            "PATCH",
            "/api/admin/outlet",
            json!({"collect_nickname": true, "expected_updated_at": version}),
            &owner,
        )
        .await;
    assert_eq!(res.status(), 409);
    assert_eq!(code(res).await, "EDIT_CONFLICT");

    let manager = t.app.login(Role::Manager).await;
    let res = t
        .api(
            "POST",
            "/api/admin/outlet/pause",
            json!({"paused": true, "minutes": 15}),
            &manager,
        )
        .await;
    assert_eq!(res.status(), 200, "managers pause ordering");
    assert_eq!(read_json(res).await["ordering_paused"], true);
    let res = t
        .api(
            "POST",
            "/api/admin/tv/test-voice",
            serde_json::Value::Null,
            &manager,
        )
        .await;
    assert_eq!(res.status(), 200, "managers test the TV voice");
    assert!(read_json(res).await["delivered_to"].is_i64());
}

#[tokio::test]
async fn settings_forms_ask_for_the_owner_pin_and_keep_the_values() {
    let t = Admin::new().await;
    let owner = t.app.login(Role::Owner).await;
    let outlet = t.read("/api/admin/outlet", &owner).await;
    let version = outlet["updated_at"].to_string();
    let unconfirmed = [
        ("intent", "tax"),
        ("expected_updated_at", version.as_str()),
        ("tax_rate_bp", "11"),
        ("service_rate_bp", "5"),
        ("step_up_pin", OWNER_PIN),
    ];
    // from 0 to above 0 the owner confirms first (03 S8.5, AC-S8-03): the no-JS checkbox
    let res = t.form("/staff/pengaturan", &owner, &unconfirmed).await;
    let body = html(res, 422, "tax raised from 0 without the confirmation").await;
    assert!(
        body.contains(TAX_CONFIRM_NEEDED),
        "the confirmation is asked"
    );
    assert!(body.contains("id=\"set-confirm_rates\""));
    assert!(body.contains("aria-invalid=\"true\""));
    assert_eq!(
        t.read("/api/admin/outlet", &owner).await["tax_rate_bp"],
        0,
        "nothing saved without the confirmation"
    );
    let tax = [
        ("intent", "tax"),
        ("expected_updated_at", version.as_str()),
        ("tax_rate_bp", "11"),
        ("service_rate_bp", "5"),
        ("confirm_rates", "1"),
    ];
    let res = t.form("/staff/pengaturan", &owner, &tax).await;
    let body = html(res, 403, "tax without PIN").await;
    assert!(body.contains(OWNER_PIN_NEEDED), "C-22 under the PIN");
    assert!(body.contains("id=\"pin-tax\""));
    assert!(body.contains("value=\"11\""), "the typed rate is kept");
    assert_eq!(
        t.read("/api/admin/outlet", &owner).await["tax_rate_bp"],
        0,
        "nothing saved"
    );

    let mut wrong = tax.to_vec();
    wrong.push(("step_up_pin", "909090"));
    let res = t.form("/staff/pengaturan", &owner, &wrong).await;
    let body = html(res, 403, "tax with a wrong PIN").await;
    assert!(body.contains(OWNER_PIN_WRONG));

    t.app.advance(1_000);
    let mut right = tax.to_vec();
    right.push(("step_up_pin", OWNER_PIN));
    let res = t.form("/staff/pengaturan", &owner, &right).await;
    assert_eq!(res.status(), 303);
    assert_eq!(location(&res), "/staff/pengaturan?ok=tax-saved#pajak");
    let saved = t.read("/api/admin/outlet", &owner).await;
    assert_eq!(saved["tax_rate_bp"], 1100);
    assert_eq!(saved["service_rate_bp"], 500);

    // the old version again on a section without payment keys: EDIT_CONFLICT with "Muat Ulang"
    let res = t
        .form(
            "/staff/pengaturan",
            &owner,
            &[
                ("intent", "outlet"),
                ("expected_updated_at", version.as_str()),
                ("display_name", "Kantin Demo Baru"),
                ("pickup_instruction", "Ambil di konter depan."),
            ],
        )
        .await;
    let body = html(res, 409, "stale outlet section").await;
    assert!(body.contains("Muat Ulang"));
    assert!(
        body.contains("value=\"Kantin Demo Baru\""),
        "the typed name is kept"
    );
    assert_eq!(
        t.read("/api/admin/outlet", &owner).await["display_name"],
        saved["display_name"]
    );
}

#[tokio::test]
async fn managers_pause_from_the_form_but_never_patch_the_outlet() {
    let t = Admin::new().await;
    let manager = t.app.login(Role::Manager).await;
    let res = t
        .form(
            "/staff/pengaturan",
            &manager,
            &[("intent", "pause"), ("minutes", "30")],
        )
        .await;
    assert_eq!(res.status(), 303);
    assert_eq!(
        location(&res),
        "/staff/pengaturan?ok=ordering-paused#operasional"
    );
    assert_eq!(
        t.read("/api/admin/outlet", &manager).await["ordering_paused"],
        true
    );
    let res = t
        .form("/staff/pengaturan", &manager, &[("intent", "resume")])
        .await;
    assert_eq!(res.status(), 303);
    assert_eq!(
        t.read("/api/admin/outlet", &manager).await["ordering_paused"],
        false
    );

    let version = t.read("/api/admin/outlet", &manager).await["updated_at"].to_string();
    let res = t
        .form(
            "/staff/pengaturan",
            &manager,
            &[
                ("intent", "tax"),
                ("expected_updated_at", &version),
                ("tax_rate_bp", "10"),
                ("step_up_pin", OWNER_PIN),
            ],
        )
        .await;
    let body = html(res, 403, "a manager on an owner section").await;
    assert!(
        position(&body, FORBIDDEN) < position(&body, r#"class="adm-settings-layout""#),
        "the manager's page has no tax section, so the refusal shows at the top"
    );
    assert_eq!(
        t.read("/api/admin/outlet", &manager).await["tax_rate_bp"],
        0
    );
}

#[tokio::test]
async fn errors_for_a_row_the_role_no_longer_sees_stay_in_view() {
    let t = Admin::new().await;
    let owner = t.app.login(Role::Owner).await;
    let manager = t.app.login(Role::Manager).await;
    let cashier = t.app.staff_id(Role::Cashier).await.to_string();
    let row = format!(r#"id="staff-{cashier}""#);
    let page = html(
        t.get("/staff/pengaturan", Some(&manager)).await,
        200,
        "settings of a manager",
    )
    .await;
    assert!(page.contains(&row), "the manager manages the cashier");
    assert!(!page.contains(FORBIDDEN));

    // the owner makes the cashier a manager while the manager's page is still open
    let res = t
        .form(
            "/staff/pengaturan",
            &owner,
            &[
                ("intent", "staff-update"),
                ("staff_id", &cashier),
                ("role", "manager"),
                ("step_up_pin", OWNER_PIN),
            ],
        )
        .await;
    assert_eq!(res.status(), 303);

    for (intent, extra) in [
        (
            "staff-update",
            [("display_name", "Kasir Baru"), ("staff_code", "KASIR")],
        ),
        (
            "staff-reset-pin",
            [("new_pin", "482915"), ("new_pin_again", "482915")],
        ),
    ] {
        let mut form = vec![("intent", intent), ("staff_id", cashier.as_str())];
        form.extend_from_slice(&extra);
        let body = html(
            t.form("/staff/pengaturan", &manager, &form).await,
            403,
            intent,
        )
        .await;
        assert!(
            !body.contains(&row),
            "{intent}: the row is no longer on the manager's page"
        );
        // the form posted to #staf, so the page opens at the staff section: the refusal is at
        // its top, in view without JavaScript
        let section = position(&body, r#"id="staf-title""#);
        let at = position(&body, FORBIDDEN);
        assert!(
            section < at && at < position(&body, r#"id="tambah-staf""#),
            "{intent}: the refusal is shown in the staff section, not dropped with the row"
        );
        assert_eq!(body.matches(FORBIDDEN).count(), 1, "{intent}: shown once");
    }
}

/// The byte offset of `needle` in `body` (`usize::MAX` when absent).
fn position(body: &str, needle: &str) -> usize {
    body.find(needle).unwrap_or(usize::MAX)
}

#[tokio::test]
async fn sections_follow_the_role() {
    let t = Admin::new().await;
    let manager = t.app.login(Role::Manager).await;
    let owner = t.app.login(Role::Owner).await;
    let page = html(
        t.get("/staff/pengaturan", Some(&manager)).await,
        200,
        "manager S8",
    )
    .await;
    for id in ["operasional", "layar", "staf", "perangkat"] {
        assert!(page.contains(&format!("id=\"{id}\"")), "manager sees {id}");
    }
    for id in ["pembayaran", "pajak", "outlet", "dapur", "keamanan"] {
        assert!(
            !page.contains(&format!("id=\"{id}\"")),
            "manager does not see {id}"
        );
    }
    assert!(
        !page.contains("PEMILIK"),
        "a manager's staff list has no owner account"
    );
    let page = html(
        t.get("/staff/pengaturan", Some(&owner)).await,
        200,
        "owner S8",
    )
    .await;
    for id in [
        "operasional",
        "pembayaran",
        "pajak",
        "outlet",
        "layar",
        "dapur",
        "laporan",
        "staf",
        "keamanan",
        "perangkat",
    ] {
        assert!(page.contains(&format!("id=\"{id}\"")), "owner sees {id}");
    }
}

#[tokio::test]
async fn revoke_all_needs_the_pin_and_keeps_the_caller() {
    let t = Admin::new().await;
    let owner = t.app.login(Role::Owner).await;
    let manager = t.app.login(Role::Manager).await;
    let res = t
        .api("POST", "/api/admin/sessions/revoke-all", json!({}), &owner)
        .await;
    assert_eq!(res.status(), 403);
    assert_eq!(code(res).await, "STEP_UP_REQUIRED");
    assert_eq!(
        t.get("/api/admin/outlet", Some(&manager)).await.status(),
        200,
        "nothing revoked yet"
    );
    let res = t
        .api(
            "POST",
            "/api/admin/sessions/revoke-all",
            json!({"step_up_pin": OWNER_PIN}),
            &owner,
        )
        .await;
    assert_eq!(res.status(), 204);
    assert_eq!(
        t.get("/api/admin/outlet", Some(&manager)).await.status(),
        401,
        "other sessions end"
    );
    assert_eq!(
        t.get("/api/admin/outlet", Some(&owner)).await.status(),
        200,
        "the caller stays"
    );
}

/// The section of `id` in a settings page: from its `<section id>` to the next section.
fn section_of<'a>(page: &'a str, id: &str) -> &'a str {
    let start = page
        .find(&format!(
            "<section class=\"adm-card adm-section\" id=\"{id}\""
        ))
        .unwrap_or(page.len());
    let rest = &page[start..];
    let end = rest[1..].find("<section").map_or(rest.len(), |i| i + 1);
    &rest[..end]
}

#[tokio::test]
async fn hours_on_without_an_open_day_is_refused() {
    let t = Admin::new().await;
    let owner = t.app.login(Role::Owner).await;
    let version = t.read("/api/admin/outlet", &owner).await["updated_at"].to_string();
    let res = t
        .form(
            "/staff/pengaturan",
            &owner,
            &[
                ("intent", "hours"),
                ("expected_updated_at", version.as_str()),
                ("hours_limited", "1"),
                ("day_1_open", "1"),
                ("day_1_from", "08:00"),
                ("day_1_to", "17:00"),
            ],
        )
        .await;
    assert_eq!(res.status(), 303, "one open day saves");
    let stored = t.read("/api/admin/outlet", &owner).await;
    assert_eq!(stored["opening_hours"].as_array().map(Vec::len), Some(1));
    t.app.advance(1_000);

    let version = stored["updated_at"].to_string();
    let res = t
        .form(
            "/staff/pengaturan",
            &owner,
            &[
                ("intent", "hours"),
                ("expected_updated_at", version.as_str()),
                ("hours_limited", "1"),
            ],
        )
        .await;
    let body = html(res, 422, "limited hours without an open day").await;
    assert!(body.contains(HOURS_NONE), "the empty week is named");
    assert!(
        body.contains("aria-describedby=\"hours-error\""),
        "the switch points to the message"
    );
    assert_eq!(
        t.read("/api/admin/outlet", &owner).await["opening_hours"]
            .as_array()
            .map(Vec::len),
        Some(1),
        "the hours were not replaced by an always-open week"
    );
}

#[tokio::test]
async fn owner_rows_offer_no_pin_reset() {
    let t = Admin::new().await;
    let owner = t.app.login(Role::Owner).await;
    let owner_id = t.app.staff_id(Role::Owner).await.to_string();
    let cashier_id = t.app.staff_id(Role::Cashier).await.to_string();
    let page = html(
        t.get("/staff/pengaturan", Some(&owner)).await,
        200,
        "owner S8",
    )
    .await;
    let row = |id: &str| -> String {
        let start = page.find(&format!("<tr id=\"staff-{id}\"")).unwrap_or(0);
        let rest = &page[start..];
        rest[..rest.find("</tr>").unwrap_or(rest.len())].to_owned()
    };
    let own = row(&owner_id);
    assert!(own.contains("Pemilik"), "the owner row is found");
    assert!(
        !own.contains("staff-reset-pin"),
        "an owner PIN is reset only through the CLI (SEC-42)"
    );
    assert!(own.contains("Ganti PIN"), "the own row points to Ganti PIN");
    let cashier = row(&cashier_id);
    assert!(
        cashier.contains("staff-reset-pin"),
        "other roles keep the reset"
    );
}

#[tokio::test]
async fn step_up_lockout_names_the_lock_under_the_pin() {
    let t = Admin::new().await;
    let owner = t.app.login(Role::Owner).await;
    let before = t.read("/api/admin/outlet", &owner).await;
    let version = before["updated_at"].to_string();
    let wanted = if before["qris_expiry_minutes"] == 13 {
        "14"
    } else {
        "13"
    };
    let send = |pin: &'static str| {
        let version = version.clone();
        let owner = &owner;
        let t = &t;
        async move {
            let pairs: [(&str, &str); 6] = [
                ("intent", "payment"),
                ("expected_updated_at", &version),
                ("qris_expiry_minutes", wanted),
                ("cash_bill_expiry_minutes", "30"),
                ("qris_enabled", "1"),
                ("step_up_pin", pin),
            ];
            t.form("/staff/pengaturan", owner, &pairs).await
        }
    };
    for _ in 0..2 {
        let body = html(send("909090").await, 403, "a wrong owner PIN").await;
        assert!(body.contains(OWNER_PIN_WRONG));
    }
    let body = html(send("909090").await, 423, "the third wrong PIN locks").await;
    assert!(body.contains("STAFF_LOCKED"));
    assert!(body.contains(PIN_LOCKED), "the PIN field names the lock");
    assert!(
        !body.contains(OWNER_PIN_WRONG),
        "a locked PIN is not called wrong"
    );
    let body = html(send(OWNER_PIN).await, 423, "the right PIN while locked").await;
    assert!(body.contains(PIN_LOCKED) && !body.contains(OWNER_PIN_WRONG));
    assert_eq!(
        t.read("/api/admin/outlet", &owner).await["qris_expiry_minutes"],
        before["qris_expiry_minutes"],
        "nothing saved while locked"
    );

    // the void API of another owner session locks the same way (423 on the third)
    let other = t.app.login(Role::Owner).await;
    t.app.place_paid_order(pos_core::PaymentMethod::Cash).await;
    let rows = t
        .read("/api/admin/reports/daily/orders?date=2026-11-27", &other)
        .await;
    let order = rows[0]["order_id"].as_str().unwrap_or_default().to_owned();
    assert!(!order.is_empty(), "the paid order is listed");
    for (i, expected) in [(1, 403), (2, 403), (3, 423)] {
        let res = t
            .api_idem(
                &format!("/api/admin/orders/{order}/void"),
                json!({"reason": "Salah input", "step_up_pin": "909090", "refund": "cash_returned"}),
                &other,
                &format!("void-lock-key-00000000000{i}"),
            )
            .await;
        assert_eq!(res.status(), expected, "void attempt {i}");
    }
}

#[tokio::test]
async fn flashes_show_in_their_section_with_the_tv_count() {
    let t = Admin::new().await;
    let owner = t.app.login(Role::Owner).await;
    let page = html(
        t.get("/staff/pengaturan?ok=payment-saved", Some(&owner))
            .await,
        200,
        "after a payment save",
    )
    .await;
    assert!(
        section_of(&page, "pembayaran").contains("Pengaturan pembayaran tersimpan."),
        "the flash sits in the section the page opens at"
    );
    assert_eq!(page.matches("Pengaturan pembayaran tersimpan.").count(), 1);
    let page = html(
        t.get("/staff/pengaturan?ok=voice-test-sent&layar=2", Some(&owner))
            .await,
        200,
        "after a TV test",
    )
    .await;
    assert!(section_of(&page, "layar").contains("Terkirim ke 2 layar antrean."));
    let page = html(
        t.get(
            "/staff/pengaturan?ok=voice-test-sent&layar=dua",
            Some(&owner),
        )
        .await,
        200,
        "an unreadable count",
    )
    .await;
    assert!(!page.contains("dua layar"), "query text is never echoed");
    assert!(
        section_of(&page, "layar").contains("Tes suara terkirim ke layar antrean yang terhubung.")
    );
    let res = t
        .form("/staff/pengaturan", &owner, &[("intent", "tv-test")])
        .await;
    assert_eq!(res.status(), 303);
    assert_eq!(
        location(&res),
        "/staff/pengaturan?ok=voice-test-no-display#layar",
        "no TV connected in the test app"
    );
}

#[tokio::test]
async fn the_tv_margin_field_has_the_name_the_tv_cites() {
    let t = Admin::new().await;
    let owner = t.app.login(Role::Owner).await;
    let page = html(
        t.get("/staff/pengaturan", Some(&owner)).await,
        200,
        "owner S8",
    )
    .await;
    let label = format!(
        "<label class=\"field-label\" for=\"set-tv_safe_margin_permille\">{TV_MARGIN_LABEL}</label>"
    );
    assert!(
        section_of(&page, "layar").contains(&label),
        "the margin select in Layar Antrean is labelled {TV_MARGIN_LABEL:?}, the name on the TV"
    );
    assert!(
        !page.contains("Batas aman tepi layar"),
        "no other name for the setting is left on the page"
    );
}
