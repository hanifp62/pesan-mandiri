//! S7 and the CSV (5.10): report numbers against fixture orders with a voided order (S7 AC),
//! the CSV route shape (`2026-11-27.csv` 200, other names 404), headers, BOM, CRLF and cell
//! escaping, the void with and without the owner PIN, approvers, refunds pending first.

use axum::http::Method;
use pos_core::http::{Idempotency, request_hash, request_hash_without_pin};
use pos_core::services::reports::CSV_HEADER;
use pos_core::testing::{OWNER_PIN, TestApp, TestSession, read_json, read_text};
use pos_core::{PaymentMethod, Role, ServiceMode};
use serde_json::{Value, json};

use super::{Admin, DATE, code, csv_rows, header_of, html, location};

/// 5.8 STEP_UP_REQUIRED, void form (C-22): the text under the empty owner PIN of a void.
const C22_VOID: &str = "Membatalkan pesanan yang sudah lunas butuh PIN pemilik. Pesanan belum dibatalkan. Minta pemilik memasukkan PIN.";

/// The text of the field error under the control `id` of a re-rendered form (`{id}-error`).
fn field_error(body: &str, id: &str) -> String {
    body.split(&format!(r#"id="{id}-error""#))
        .nth(1)
        .and_then(|rest| rest.split("</p>").next())
        .and_then(|p| p.split("<span>").nth(1))
        .and_then(|s| s.split("</span>").next())
        .unwrap_or_default()
        .to_owned()
}

/// RB-03: a void without the owner PIN shows C-22 under the PIN, as the dialog does, and no
/// banner says it a second time; nothing speaks of saving a change.
fn assert_c22_under_the_pin(body: &str, what: &str) {
    assert_eq!(
        field_error(body, "void-inline-pin"),
        C22_VOID,
        "{what}: C-22 under the PIN"
    );
    assert!(
        !body.contains(r#"data-error-code="STEP_UP_REQUIRED""#),
        "{what}: the PIN field carries C-22, no banner repeats it"
    );
    assert!(!body.contains("menyimpan perubahan ini"), "{what}");
}

/// The `ReportOrderRow` of queue code `q`.
async fn order_row(t: &Admin, who: &TestSession, q: &str) -> Value {
    let rows = t
        .read(&format!("/api/admin/reports/daily/orders?date={DATE}"), who)
        .await;
    rows.as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .find(|r| r["queue_code"] == q)
        .unwrap_or_default()
}

async fn void(
    t: &Admin,
    who: &TestSession,
    order: &str,
    body: Value,
    key: &str,
) -> axum::response::Response {
    t.api_idem(&format!("/api/admin/orders/{order}/void"), body, who, key)
        .await
}

#[tokio::test]
async fn report_numbers_match_the_csv_with_a_voided_order() {
    let t = Admin::new().await;
    let owner = t.app.login(Role::Owner).await;
    let first = t.app.place_paid_order(PaymentMethod::Cash).await;
    let second = t.app.place_paid_order(PaymentMethod::Cash).await;
    let third = t.app.place_paid_order(PaymentMethod::Qris).await;
    let total = first.order.totals.total;
    assert_eq!(total, second.order.totals.total);
    assert_eq!(total, third.order.totals.total);

    let voided_code = second.order.queue_code.clone().unwrap_or_default();
    let row = order_row(&t, &owner, &voided_code).await;
    assert_eq!(row["voidable"], true);
    let order = row["order_id"].as_str().unwrap_or_default().to_owned();
    let res = void(
        &t,
        &owner,
        &order,
        json!({"reason": "Salah input pesanan", "step_up_pin": OWNER_PIN, "refund": "cash_returned"}),
        "void-test-key-0000000001",
    )
    .await;
    assert_eq!(res.status(), 200, "the owner voids with the own PIN");

    let report = t
        .read(&format!("/api/admin/reports/daily?date={DATE}"), &owner)
        .await;
    let totals = &report["totals"];
    let kept = totals["kept_orders"].as_i64().unwrap_or_default();
    assert_eq!(
        kept,
        totals["paid_orders"].as_i64().unwrap_or_default()
            - totals["voided_orders"].as_i64().unwrap_or_default()
    );
    assert_eq!(totals["voided_orders"], 1);
    assert_eq!(kept, 2, "two paid orders stay");
    assert_eq!(
        totals["omzet"],
        2 * total,
        "omzet leaves the voided order out"
    );

    let res = t
        .get(&format!("/staff/laporan/{DATE}.csv"), Some(&owner))
        .await;
    assert_eq!(res.status(), 200);
    let body = read_text(res).await;
    let rows = csv_rows(&body);
    assert_eq!(
        rows.first().cloned().unwrap_or_default(),
        CSV_HEADER.to_vec()
    );
    let data = &rows[1..];
    assert_eq!(data.len(), 3, "every paid or voided order is a row");
    let status = CSV_HEADER
        .iter()
        .position(|h| *h == "status")
        .unwrap_or_default();
    let total_col = CSV_HEADER
        .iter()
        .position(|h| *h == "total")
        .unwrap_or_default();
    let kept_rows: Vec<&Vec<String>> = data.iter().filter(|r| r[status] != "Void").collect();
    assert_eq!(
        i64::try_from(kept_rows.len()).unwrap_or_default(),
        kept,
        "non-Void rows equal the paid orders tile"
    );
    let sum: i64 = kept_rows
        .iter()
        .map(|r| r[total_col].parse::<i64>().unwrap_or_default())
        .sum();
    assert_eq!(
        sum,
        totals["omzet"].as_i64().unwrap_or_default(),
        "non-Void totals equal omzet"
    );
    let col = |name: &str| {
        CSV_HEADER
            .iter()
            .position(|h| *h == name)
            .unwrap_or_default()
    };
    let number = |row: &Vec<String>, name: &str| row[col(name)].parse::<i64>().unwrap_or_default();
    let items: i64 = kept_rows.iter().map(|r| number(r, "jumlah_item")).sum();
    assert_eq!(
        totals["items_sold"].as_i64(),
        Some(items),
        "Item terjual equals the non-Void jumlah_item"
    );
    for (key, label) in [("cash", "Tunai"), ("qris", "QRIS")] {
        let rows: Vec<&&Vec<String>> = kept_rows
            .iter()
            .filter(|r| r[col("metode_bayar")] == label)
            .collect();
        let amount: i64 = rows.iter().map(|r| number(r, "total")).sum();
        let by = report["by_method"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .find(|b| b["key"] == key)
            .unwrap_or_default();
        assert_eq!(
            (
                by["orders"].as_i64().unwrap_or_default(),
                by["amount"].as_i64().unwrap_or_default()
            ),
            (i64::try_from(rows.len()).unwrap_or_default(), amount),
            "{label} split equals the non-Void {label} rows"
        );
    }
    let void_rows: Vec<&Vec<String>> = data.iter().filter(|r| r[status] == "Void").collect();
    let void_amount: i64 = void_rows.iter().map(|r| number(r, "total")).sum();
    assert_eq!(
        totals["voided_amount"].as_i64(),
        Some(void_amount),
        "the void line equals the Void rows"
    );
    assert_eq!(void_rows.len(), 1);

    let page = html(
        t.get(&format!("/staff/laporan?tanggal={DATE}"), Some(&owner))
            .await,
        200,
        "S7",
    )
    .await;
    let omzet = pos_ui::format::rupiah(2 * total);
    assert!(
        page.contains(&format!("data-kpi=\"omzet\">{omzet}<")),
        "the omzet tile: {omzet}"
    );
    assert!(
        page.contains("data-kpi=\"paid\">2<"),
        "the paid orders tile counts kept orders"
    );
    assert!(
        page.contains("data-chart-twin"),
        "the hourly table twin is server-rendered"
    );
    assert!(page.contains(&voided_code), "the voided order is listed");
    assert!(
        page.contains(&format!("href=\"/staff/laporan/{DATE}.csv\"")),
        "the CSV link"
    );
}

#[tokio::test]
async fn csv_route_accepts_only_dated_names() {
    let t = Admin::new().await;
    let manager = t.app.login(Role::Manager).await;
    let res = t
        .get(&format!("/staff/laporan/{DATE}.csv"), Some(&manager))
        .await;
    assert_eq!(res.status(), 200);
    assert_eq!(header_of(&res, "content-type"), "text/csv; charset=utf-8");
    assert_eq!(
        header_of(&res, "content-disposition"),
        format!("attachment; filename=\"laporan-{DATE}.csv\"")
    );
    assert_eq!(header_of(&res, "x-content-type-options"), "nosniff");
    assert!(header_of(&res, "cache-control").contains("no-store"));
    let body = read_text(res).await;
    assert!(body.starts_with('\u{feff}'), "UTF-8 BOM for spreadsheets");
    let header_line = CSV_HEADER
        .iter()
        .map(|h| format!("\"{h}\""))
        .collect::<Vec<_>>()
        .join(",");
    assert!(
        body.starts_with(&format!("\u{feff}{header_line}\r\n")),
        "quoted header, CRLF"
    );

    for name in [
        "2026-11-27.txt",
        "27-11-2026.csv",
        "2026-1-27.csv",
        "2026-11-27.csv.csv",
        "20261127.csv",
        "laporan.csv",
        "..%2Fpos.db",
        // F-CR-03 (5.1): a segment that is not UTF-8 is a malformed value, the staff 404 page,
        // never axum's English 400 text
        "%FF",
        "2026-11-27%FF.csv",
        "%C3%28.csv",
    ] {
        let res = t
            .get(&format!("/staff/laporan/{name}"), Some(&manager))
            .await;
        html(res, 404, name).await;
    }
    let res = t.get("/staff/laporan/2026-13-45.csv", Some(&manager)).await;
    assert_eq!(
        res.status(),
        422,
        "a well-shaped impossible date is REPORT_DATE_INVALID"
    );
}

#[tokio::test]
async fn csv_cells_are_quoted_and_formula_guarded() {
    let t = Admin::new().await;
    let owner = t.app.login(Role::Owner).await;
    let cashier = t.app.staff_id(Role::Cashier).await;
    let name = "=Kasir \"Pagi\", Satu";
    let res = t
        .api(
            "PATCH",
            &format!("/api/admin/staff/{cashier}"),
            json!({"display_name": name}),
            &owner,
        )
        .await;
    assert_eq!(res.status(), 200);
    t.app.place_paid_order(PaymentMethod::Cash).await;
    let res = t
        .get(&format!("/staff/laporan/{DATE}.csv"), Some(&owner))
        .await;
    let body = read_text(res).await;
    assert!(
        body.contains("\"'=Kasir \"\"Pagi\"\", Satu\""),
        "quotes doubled, a leading = guarded: {body}"
    );
    let rows = csv_rows(&body);
    let by = CSV_HEADER
        .iter()
        .position(|h| *h == "dikonfirmasi_oleh")
        .unwrap_or_default();
    assert_eq!(rows[1][by], format!("'{name}"));
}

#[tokio::test]
async fn void_needs_the_owner_pin_on_the_api_and_the_form() {
    let t = Admin::new().await;
    let manager = t.app.login(Role::Manager).await;
    let paid = t.app.place_paid_order(PaymentMethod::Cash).await;
    let q = paid.order.queue_code.clone().unwrap_or_default();
    let order = order_row(&t, &manager, &q).await["order_id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let owner_id = t.app.staff_id(Role::Owner).await.to_string();

    let res = void(
        &t,
        &manager,
        &order,
        json!({"reason": "Pelanggan batal", "refund": "cash_returned"}),
        "void-test-key-0000000002",
    )
    .await;
    assert_eq!(res.status(), 403);
    let body = read_json(res).await;
    assert_eq!(body["error"]["code"], "STEP_UP_REQUIRED");
    assert_eq!(body["error"]["details"]["form"], "void");

    let res = void(
        &t,
        &manager,
        &order,
        json!({"reason": "Pelanggan batal", "refund": "cash_returned", "approver_staff_id": owner_id, "step_up_pin": "909090"}),
        "void-test-key-0000000003",
    )
    .await;
    assert_eq!(res.status(), 403);
    assert_eq!(code(res).await, "APPROVER_INVALID", "a wrong owner PIN");

    // the no-JS form: without the PIN the page comes back with C-22 under the PIN field
    let form = [
        ("intent", "void"),
        ("tanggal", DATE),
        ("idem", "void-form-key-000000000001"),
        ("order_id", order.as_str()),
        ("reason", "Pelanggan batal"),
        ("refund", "cash_returned"),
        ("approver_staff_id", owner_id.as_str()),
    ];
    let res = t.form("/staff/laporan", &manager, &form).await;
    let body = html(res, 403, "void form without PIN").await;
    assert_c22_under_the_pin(&body, "void form without PIN");
    assert!(
        body.contains(">Pelanggan batal</textarea>"),
        "the reason is kept"
    );

    let mut with_pin = form.to_vec();
    with_pin.push(("step_up_pin", OWNER_PIN));
    let res = t.form("/staff/laporan", &manager, &with_pin).await;
    assert_eq!(res.status(), 303);
    assert_eq!(
        location(&res),
        format!("/staff/laporan?tanggal={DATE}&ok=order-voided#pesanan")
    );
    let row = order_row(&t, &manager, &q).await;
    assert_eq!(row["status"], "voided");
    assert_eq!(row["voidable"], false);

    // the same form again (a double submit) replays instead of voiding twice
    let res = t.form("/staff/laporan", &manager, &with_pin).await;
    assert_eq!(
        res.status(),
        303,
        "the idempotency key replays the first answer"
    );
}

const APPROVER_NEEDED: &str = "Pilih pemilik yang menyetujui pembatalan ini.";
const APPROVER_GONE: &str = "Pemilik yang dipilih sudah tidak aktif.";

/// The no-JS void form of a manager; `pin` empty leaves the PIN field out.
async fn void_form(
    t: &Admin,
    who: &TestSession,
    order: &str,
    approver: &str,
    pin: &str,
    key: &str,
) -> axum::response::Response {
    let mut form = vec![
        ("intent", "void"),
        ("tanggal", DATE),
        ("idem", key),
        ("order_id", order),
        ("reason", "Salah input menu"),
        ("refund", "cash_returned"),
        ("approver_staff_id", approver),
    ];
    if !pin.is_empty() {
        form.push(("step_up_pin", pin));
    }
    t.form("/staff/laporan", who, &form).await
}

#[tokio::test]
async fn a_manager_names_the_owner_when_several_can_approve() {
    let t = Admin::new().await;
    let owner = t.app.login(Role::Owner).await;
    let manager = t.app.login(Role::Manager).await;
    let second = t
        .app
        .add_staff("Pemilik Kedua", "PEMILIKDUA", Role::Owner, "583920")
        .await
        .to_string();
    let first = t.app.staff_id(Role::Owner).await.to_string();
    let paid = t.app.place_paid_order(PaymentMethod::Cash).await;
    let q = paid.order.queue_code.clone().unwrap_or_default();
    let order = order_row(&t, &manager, &q).await["order_id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();

    let page = html(
        t.get(&format!("/staff/laporan?tanggal={DATE}"), Some(&manager))
            .await,
        200,
        "report of a manager",
    )
    .await;
    assert!(
        page.contains(r#"name="approver_staff_id" required aria-required="true""#),
        "two owners: the dialog asks which one approves"
    );

    // the right owner PIN without a chosen owner: the select carries the message (WCAG 3.3.1);
    // the PIN was never checked, so nothing says it is wrong
    let res = void_form(
        &t,
        &manager,
        &order,
        "",
        OWNER_PIN,
        "void-form-key-000000000101",
    )
    .await;
    let body = html(res, 422, "void without an owner").await;
    assert!(body.contains(APPROVER_NEEDED));
    assert!(
        body.contains(r#"aria-invalid="true" aria-describedby="void-inline-approver-error""#)
            && body.contains(r#"id="void-inline-approver-error""#),
        "the select is marked and described by the message"
    );
    assert!(
        !body.contains("tidak cocok"),
        "no wrong-PIN text for a PIN that was not checked"
    );
    let inline_select = body
        .split(r#"id="void-inline-approver""#)
        .nth(1)
        .and_then(|rest| rest.split("</select>").next())
        .unwrap_or_default();
    assert!(
        inline_select
            .contains(r#"<option value="" disabled selected>Pemilik yang menyetujui</option>"#),
        "the placeholder stays chosen: the browser never picks an owner by itself: {inline_select}"
    );
    assert!(
        body.contains(">Salah input menu</textarea>"),
        "the reason is kept"
    );
    assert!(
        body.contains(r##"action="/staff/laporan#void-form""##)
            && body.contains(r#"id="void-form-title""#),
        "the next re-render lands on the card whose heading names the order"
    );
    let heading = body
        .split(r#"id="void-form-title" tabindex="-1">"#)
        .nth(1)
        .and_then(|rest| rest.split("</h2>").next())
        .unwrap_or_default();
    assert!(
        heading.starts_with(r#"Batalkan pesanan <span class="code-keep">"#)
            && heading.contains("</span> (Rp"),
        "L-02: the queue code in the heading never breaks at its hyphen: {heading}"
    );

    let denied = |actions: Vec<String>| actions.iter().any(|a| a == "order.void_denied");
    assert!(
        !denied(t.app.audit_actions().await),
        "an unchosen owner is not a denied PIN: pos-core answers 422 before the PIN check"
    );

    // neither the owner nor the PIN: pos-core asks for the PIN first (STEP_UP_REQUIRED comes
    // before the approver, 4.7), so the PIN field says so; the owner follows on the next submit
    let res = void_form(&t, &manager, &order, "", "", "void-form-key-000000000102").await;
    let body = html(res, 403, "void without owner and PIN").await;
    assert_c22_under_the_pin(&body, "void without owner and PIN");
    assert!(!body.contains("tidak cocok"));
    assert!(!denied(t.app.audit_actions().await));
    assert_eq!(order_row(&t, &manager, &q).await["voidable"], true);

    // the chosen owner is deactivated while the form is open: pos-core's APPROVER_INVALID names
    // the approver (details.field), so the owner carries the message and nothing says the PIN
    // is wrong, neither the PIN field nor a catalogue banner
    let res = t
        .api(
            "PATCH",
            &format!("/api/admin/staff/{second}"),
            json!({"is_active": false, "step_up_pin": OWNER_PIN}),
            &owner,
        )
        .await;
    assert_eq!(res.status(), 200);
    let res = void_form(
        &t,
        &manager,
        &order,
        &second,
        "583920",
        "void-form-key-000000000103",
    )
    .await;
    let body = html(res, 403, "void with an inactive owner").await;
    assert!(
        body.contains(APPROVER_GONE),
        "the single owner line carries the message"
    );
    assert!(body.contains(r#"id="void-inline-approver-error""#));
    assert!(!body.contains("tidak cocok"));
    assert!(
        !body.contains(r#"data-error-code="APPROVER_INVALID""#),
        "no banner with the wrong-PIN text of the catalogue"
    );
    assert!(
        denied(t.app.audit_actions().await),
        "pos-core still audits a named approver that is not an active owner (3.4.1)"
    );
    assert_eq!(order_row(&t, &manager, &q).await["voidable"], true);

    let res = void_form(
        &t,
        &manager,
        &order,
        &first,
        OWNER_PIN,
        "void-form-key-000000000104",
    )
    .await;
    assert_eq!(res.status(), 303, "the remaining owner approves");
    assert_eq!(order_row(&t, &manager, &q).await["status"], "voided");
}

/// What the void dialog (`report.js`, `voidErrorPlace`) reads from the JSON route when the owner
/// is the problem, not the PIN: the 422 field and its sentence, and `details.field` on the 403.
#[tokio::test]
async fn the_void_route_tells_the_dialog_when_the_owner_is_the_problem() {
    let t = Admin::new().await;
    let owner = t.app.login(Role::Owner).await;
    let manager = t.app.login(Role::Manager).await;
    let second = t
        .app
        .add_staff("Pemilik Kedua", "PEMILIKDUA", Role::Owner, "583920")
        .await
        .to_string();
    let paid = t.app.place_paid_order(PaymentMethod::Cash).await;
    let q = paid.order.queue_code.clone().unwrap_or_default();
    let order = order_row(&t, &manager, &q).await["order_id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();

    // no owner named among two: 422 on approver_staff_id with the dialog's own sentence
    let res = void(
        &t,
        &manager,
        &order,
        json!({"reason": "Salah input menu", "step_up_pin": OWNER_PIN, "refund": "cash_returned"}),
        "void-api-owner-key-0000001",
    )
    .await;
    assert_eq!(res.status(), 422);
    let body = read_json(res).await;
    assert_eq!(body["error"]["code"], "VALIDATION_FAILED");
    assert_eq!(body["error"]["fields"][0]["field"], "approver_staff_id");
    assert_eq!(body["error"]["fields"][0]["message"], APPROVER_NEEDED);

    // the named owner is no longer active: APPROVER_INVALID that names the field, no attempts
    let res = t
        .api(
            "PATCH",
            &format!("/api/admin/staff/{second}"),
            json!({"is_active": false, "step_up_pin": OWNER_PIN}),
            &owner,
        )
        .await;
    assert_eq!(res.status(), 200);
    let res = void(
        &t,
        &manager,
        &order,
        json!({"reason": "Salah input menu", "approver_staff_id": second, "step_up_pin": "583920", "refund": "cash_returned"}),
        "void-api-owner-key-0000002",
    )
    .await;
    assert_eq!(res.status(), 403);
    let body = read_json(res).await;
    assert_eq!(body["error"]["code"], "APPROVER_INVALID");
    assert_eq!(body["error"]["details"]["field"], "approver_staff_id");
    assert!(
        body["error"]["details"]["attempts_left"].is_null(),
        "the PIN was not checked"
    );
    assert_eq!(order_row(&t, &manager, &q).await["voidable"], true);
}

#[tokio::test]
async fn approvers_are_the_active_owners_only() {
    let t = Admin::new().await;
    let owner = t.app.login(Role::Owner).await;
    let manager = t.app.login(Role::Manager).await;
    t.app
        .add_staff("Pemilik Kedua", "PEMILIKDUA", Role::Owner, "583920")
        .await;
    let former = t
        .app
        .add_staff("Pemilik Lama", "PEMILIKLAMA", Role::Owner, "583921")
        .await;
    let res = t
        .api(
            "PATCH",
            &format!("/api/admin/staff/{former}"),
            json!({"is_active": false, "step_up_pin": OWNER_PIN}),
            &owner,
        )
        .await;
    assert_eq!(res.status(), 200, "the former owner is deactivated");

    let list = t.read("/api/admin/approvers", &manager).await;
    let mut names: Vec<String> = list
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|a| a["display_name"].as_str().map(str::to_owned))
        .collect();
    names.sort();
    assert_eq!(
        names,
        vec!["Pemilik Demo".to_owned(), "Pemilik Kedua".to_owned()]
    );
}

#[tokio::test]
async fn refunds_list_pending_first_and_marking_is_owner_only() {
    let t = Admin::new().await;
    let owner = t.app.login(Role::Owner).await;
    let manager = t.app.login(Role::Manager).await;
    let cash = t.app.place_paid_order(PaymentMethod::Cash).await;
    let qris = t.app.place_paid_order(PaymentMethod::Qris).await;
    for (paid, refund, key) in [
        (&cash, "cash_returned", "void-test-key-0000000010"),
        (&qris, "gateway_dashboard", "void-test-key-0000000011"),
    ] {
        let q = paid.order.queue_code.clone().unwrap_or_default();
        let order = order_row(&t, &owner, &q).await["order_id"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let res = void(
            &t,
            &owner,
            &order,
            json!({"reason": "Pesanan dobel", "step_up_pin": OWNER_PIN, "refund": refund}),
            key,
        )
        .await;
        assert_eq!(res.status(), 200, "{refund}");
    }
    let list = t.read("/api/admin/refunds", &manager).await;
    let items = list.as_array().cloned().unwrap_or_default();
    assert!(!items.is_empty());
    assert_eq!(items[0]["status"], "pending", "pending refunds come first");
    assert_eq!(items[0]["method"], "qris");
    let first_refunded = items
        .iter()
        .position(|r| r["status"] == "refunded")
        .unwrap_or(items.len());
    assert!(
        items[first_refunded..]
            .iter()
            .all(|r| r["status"] == "refunded"),
        "no pending refund after a refunded one"
    );
    let payment = items[0]["payment_id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let uri = format!("/api/admin/payments/{payment}/mark-refunded");
    let res = t
        .api(
            "POST",
            &uri,
            json!({"method": "gateway_dashboard"}),
            &manager,
        )
        .await;
    assert_eq!(res.status(), 403, "marking is owner only");
    let res = t
        .api("POST", &uri, json!({"method": "gateway_dashboard"}), &owner)
        .await;
    assert_eq!(res.status(), 200);
    let marked = read_json(res).await;
    assert_eq!(marked["status"], "refunded");
    assert_eq!(marked["refunded_by_name"], "Pemilik Demo");
    let res = t
        .api("POST", &uri, json!({"method": "gateway_dashboard"}), &owner)
        .await;
    assert_eq!(res.status(), 409);
    assert_eq!(code(res).await, "REFUND_NOT_NEEDED");

    let page = html(
        t.get(&format!("/staff/laporan?tanggal={DATE}"), Some(&manager))
            .await,
        200,
        "S7 refunds",
    )
    .await;
    assert!(
        page.contains("oleh Pemilik Demo"),
        "the refunded line names who marked it"
    );
}

/// The stored request digest of the void of `order` under `key`.
async fn stored_digest(t: &Admin, order: &str, key: &str) -> String {
    pos_core::repo::idempotency::get(t.app.state.db.read(), &format!("orders.void:{order}"), key)
        .await
        .ok()
        .flatten()
        .map(|row| row.request_hash)
        .unwrap_or_default()
}

/// The 4.6 digest of `body` without its `step_up_pin` member, written out by hand (06 SEC-38).
fn pin_free(path: &str, body: &Value) -> String {
    let mut rest = body.clone();
    if let Some(members) = rest.as_object_mut() {
        members.remove("step_up_pin");
    }
    request_hash(&Method::POST, path, rest.to_string().as_bytes())
}

#[tokio::test]
async fn void_digests_never_carry_the_owner_pin() {
    let t = Admin::new().await;
    let owner = t.app.login(Role::Owner).await;
    let manager = t.app.login(Role::Manager).await;
    let api_order = t.app.place_paid_order(PaymentMethod::Cash).await;
    let form_order = t.app.place_paid_order(PaymentMethod::Cash).await;
    let id_of = |r: Value| r["order_id"].as_str().unwrap_or_default().to_owned();
    let api_id = id_of(
        order_row(
            &t,
            &owner,
            api_order.order.queue_code.as_deref().unwrap_or_default(),
        )
        .await,
    );
    let form_id = id_of(
        order_row(
            &t,
            &owner,
            form_order.order.queue_code.as_deref().unwrap_or_default(),
        )
        .await,
    );

    // the JSON route: the raw body has the PIN, the stored digest is the extractor's, without it
    // (`IdempotentJson`, D24); the route builds no digest of its own any more
    let key = "void-digest-key-000000001";
    let raw = json!({"reason": "Salah input pesanan", "step_up_pin": OWNER_PIN, "refund": "cash_returned"});
    let res = void(&t, &owner, &api_id, raw.clone(), key).await;
    assert_eq!(res.status(), 200);
    let path = format!("/api/admin/orders/{api_id}/void");
    let stored = stored_digest(&t, &api_id, key).await;
    assert_eq!(
        stored,
        request_hash_without_pin(&Method::POST, &path, raw.to_string().as_bytes())
    );
    assert_eq!(stored, pin_free(&path, &raw));
    assert_ne!(
        stored,
        request_hash(&Method::POST, &path, raw.to_string().as_bytes()),
        "the digest of the raw body (with the PIN) is not what is stored"
    );
    // a second void of the same order with the same key and a wrong PIN never replays the first
    // answer: the PIN is checked before the key is read
    let wrong = json!({"reason": "Salah input pesanan", "step_up_pin": "000000", "refund": "cash_returned"});
    let res = void(&t, &owner, &api_id, wrong, key).await;
    assert_eq!(res.status(), 403);
    assert_eq!(code(res).await, "APPROVER_INVALID");

    // the no-JS form of a manager with the owner's PIN
    let approver = t.app.staff_id(Role::Owner).await.to_string();
    let key = "void-form-key-0000000000042";
    let res = t
        .form(
            "/staff/laporan",
            &manager,
            &[
                ("intent", "void"),
                ("tanggal", DATE),
                ("idem", key),
                ("order_id", &form_id),
                ("reason", "Pesanan dobel"),
                ("refund", "cash_returned"),
                ("approver_staff_id", &approver),
                ("step_up_pin", OWNER_PIN),
            ],
        )
        .await;
    assert_eq!(res.status(), 303);
    let stored = stored_digest(&t, &form_id, key).await;
    // the page path names no order: the JSON of the dialog plus the order id, through the same
    // pos-core rule as the JSON route
    let form_body = json!({
        "order_id": form_id,
        "reason": "Pesanan dobel",
        "approver_staff_id": approver,
        "step_up_pin": OWNER_PIN,
        "refund": "cash_returned",
    });
    assert_eq!(
        stored,
        request_hash_without_pin(
            &Method::POST,
            "/staff/laporan",
            form_body.to_string().as_bytes()
        )
    );
    assert_eq!(stored, pin_free("/staff/laporan", &form_body));
    assert_ne!(
        stored,
        request_hash(
            &Method::POST,
            "/staff/laporan",
            form_body.to_string().as_bytes()
        ),
        "the PIN is not part of the stored digest"
    );
    let old_shape = json!({"order_id": form_id, "void": {"reason": "Pesanan dobel", "approver_staff_id": approver, "step_up_pin": OWNER_PIN, "refund": "cash_returned"}});
    assert_ne!(
        stored,
        request_hash(
            &Method::POST,
            "/staff/laporan",
            old_shape.to_string().as_bytes()
        ),
        "a candidate PIN cannot be tested against the stored digest"
    );
}

#[tokio::test]
async fn report_page_explains_its_figures_and_follows_the_copy_rules() {
    let t = Admin::new().await;
    let owner = t.app.login(Role::Owner).await;
    let page = html(
        t.get("/staff/laporan", Some(&owner)).await,
        200,
        "today, no orders",
    )
    .await;
    assert!(
        page.contains("Cara Hitung"),
        "every figure has a definition (03 S7.5)"
    );
    assert!(
        page.contains("Total omzet dibagi jumlah pesanan lunas, dibulatkan ke rupiah terdekat."),
        "the average states pos-core's rounding (half up, AC-S7-03)"
    );
    assert!(page.contains("Tampilkan Sebagai Tabel") || !page.contains("data-chart-twin"));
    assert!(
        page.contains("data-kpi=\"voids\" hidden"),
        "the void line exists for the live refresh, hidden at 0"
    );
    assert!(
        page.contains("Tampilkan Laporan"),
        "the date form keeps its button: no navigation while typing (WCAG 3.2.2)"
    );

    let future = html(
        t.get("/staff/laporan?tanggal=2027-01-10", Some(&owner))
            .await,
        200,
        "a future date",
    )
    .await;
    assert!(
        future.contains("Tanggal Minggu, 10 Januari 2027 belum terjadi."),
        "dates in the 0.3 format"
    );
    assert!(!future.contains("2027-01-10 belum"));

    // the SDG card of a day without paid orders shows no 0 of 0 ratio (UX-24)
    let version = t.read("/api/admin/outlet", &owner).await["updated_at"].clone();
    let res = t
        .api(
            "PATCH",
            "/api/admin/outlet",
            json!({"sdg_card_enabled": true, "expected_updated_at": version}),
            &owner,
        )
        .await;
    assert_eq!(res.status(), 200);
    let empty = html(
        t.get("/staff/laporan?tanggal=2026-11-20", Some(&owner))
            .await,
        200,
        "an empty past day with the SDG card",
    )
    .await;
    assert!(
        empty.contains("data-kpi=\"sdg-ratio\">Belum ada<"),
        "no 0% for 0 of 0"
    );
    assert!(
        empty.contains("data-kpi=\"sdg-of\" hidden"),
        "no \"0 dari 0\" line"
    );

    // a voided cash order: the cash per cashier figure explains its gap to Tunai (SEC-34)
    let cash = t.app.place_paid_order(PaymentMethod::Cash).await;
    t.app.place_paid_order(PaymentMethod::Cash).await;
    let code = cash.order.queue_code.clone().unwrap_or_default();
    let row = order_row(&t, &owner, &code).await;
    let order = row["order_id"].as_str().unwrap_or_default().to_owned();
    let res = void(
        &t,
        &owner,
        &order,
        json!({"reason": "Salah input pesanan", "step_up_pin": OWNER_PIN, "refund": "cash_returned"}),
        "void-test-key-0000000077",
    )
    .await;
    assert_eq!(res.status(), 200);
    let total = row["total"].as_i64().unwrap_or_default();
    let page = html(
        t.get(
            &format!("/staff/laporan?tanggal={DATE}&ok=order-voided"),
            Some(&owner),
        )
        .await,
        200,
        "after a void",
    )
    .await;
    let amount = pos_ui::format::rupiah(total);
    assert!(
        page.contains(&format!("Selisih {amount} dengan angka Tunai berasal dari 1 pesanan tunai yang dibatalkan (void).")),
        "the gap between Tunai per kasir and Tunai is named"
    );
    let orders = page.find("id=\"pesanan\"").unwrap_or(page.len());
    assert!(
        page[orders..].contains("Pesanan dibatalkan. Dapur dan layar antrean sudah diperbarui."),
        "the void flash sits in the orders card the page opens at"
    );
    assert!(
        !page.contains("btn btn-danger-ghost\" href=\"/staff/laporan?tanggal="),
        "row actions are neutral; red is for the confirm step"
    );
    assert!(page.contains("adm-void-open"));
}

/// A cash order of one `item` taken at the counter by the demo cashier through pos-core's
/// counter service (real menu prices, unlike `place_paid_order`); returns its total.
async fn counter_cash_order(t: &Admin, item: &str, key: &str) -> i64 {
    use axum::extract::FromRequestParts;
    use pos_core::api::{
        CounterOrderRequest, CounterPayment, LineInput, OrderContextInput, QuoteRequest,
    };
    let login = t.app.login(Role::Cashier).await;
    let (mut parts, _) = TestApp::with_session(t.app.get("/staff/kasir"), &login).into_parts();
    let kasir = pos_core::auth::StaffSession::from_request_parts(&mut parts, &t.app.state)
        .await
        .expect("the cashier's session");
    let lines = vec![LineInput {
        key: None,
        item_id: t.app.item_id(item).await,
        qty: 1,
        option_ids: vec![],
        note: None,
        seen_unit_price: None,
    }];
    let quote = pos_core::services::quote::quote(
        &t.app.state,
        &QuoteRequest {
            context: OrderContextInput::Counter {
                outlet_slug: t.app.outlet_slug().to_owned(),
            },
            service_mode: ServiceMode::Takeaway,
            lines: lines.clone(),
            menu_version: None,
        },
    )
    .await
    .expect("a quote");
    let total = quote.totals.total;
    let req = CounterOrderRequest {
        lines,
        nickname: None,
        expected_total: total,
        payment: CounterPayment::Cash {
            amount_received: total,
        },
    };
    let idem = Idempotency {
        key: key.to_owned(),
        request_hash: request_hash(&Method::POST, "/api/staff/orders", key.as_bytes()),
    };
    pos_core::services::counter::create_counter_order(&t.app.state, &kasir, req, &idem)
        .await
        .expect("a paid counter order");
    total
}

/// AC-S7-03 and UX-20: "Rata-rata per pesanan" is the omzet over the kept orders rounded to the
/// nearest rupiah (half up, pos-core `reports::avg_ticket`), as "Cara Hitung" says, never cut off.
#[tokio::test]
async fn the_average_ticket_is_rounded_to_the_nearest_rupiah() {
    let t = Admin::new().await;
    let owner = t.app.login(Role::Owner).await;
    t.app.place_paid_order(PaymentMethod::Cash).await;
    t.app.place_paid_order(PaymentMethod::Qris).await;
    counter_cash_order(&t, "Pangsit Goreng", "avg-counter-key-0000000001").await;
    let report = t
        .read(&format!("/api/admin/reports/daily?date={DATE}"), &owner)
        .await;
    let omzet = report["totals"]["omzet"].as_i64().unwrap_or_default();
    let kept = report["totals"]["kept_orders"].as_i64().unwrap_or_default();
    assert_eq!(kept, 3);
    assert!(
        (omzet % kept) * 2 >= kept,
        "the fixture needs a remainder of at least half: {omzet} / {kept}"
    );
    let rounded = (omzet + kept / 2) / kept;
    assert_eq!(
        rounded,
        omzet / kept + 1,
        "cutting off would show one rupiah less"
    );
    assert_eq!(report["totals"]["avg_ticket"], rounded);
    let page = html(
        t.get(&format!("/staff/laporan?tanggal={DATE}"), Some(&owner))
            .await,
        200,
        "report with a fractional average",
    )
    .await;
    let tile = format!(r#"data-kpi="avg">{}</p>"#, pos_ui::format::rupiah(rounded));
    assert!(page.contains(&tile), "the tile shows {tile}");
}
