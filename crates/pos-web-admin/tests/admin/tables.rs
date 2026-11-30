//! S6 tables and QR: the add, bulk add (check step and taken numbers), regenerate (needs the
//! acknowledgement) and active forms; the printable cards; the per-table QR SVG (`no-store`,
//! sandboxed, never a script).

use pos_core::Role;
use pos_core::testing::{TestSession, read_text};
use serde_json::Value;

use super::{Admin, header_of, html, location};

async fn tables(t: &Admin, who: &TestSession) -> Vec<Value> {
    t.read("/api/admin/tables", who)
        .await
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn by_number(list: &[Value], n: i64) -> Value {
    list.iter()
        .find(|t| t["number"] == n)
        .cloned()
        .unwrap_or_default()
}

#[tokio::test]
async fn table_forms_add_check_ranges_and_list_taken_numbers() {
    let t = Admin::new().await;
    let manager = t.app.login(Role::Manager).await;
    let res = t
        .form(
            "/staff/meja",
            &manager,
            &[("intent", "create"), ("number", "11"), ("label", "Teras")],
        )
        .await;
    assert_eq!(res.status(), 303);
    let eleven = by_number(&tables(&t, &manager).await, 11);
    assert_eq!(eleven["label"], "Teras");
    let eleven_id = eleven["id"].as_str().unwrap_or_default().to_owned();
    assert_eq!(
        location(&res),
        format!("/staff/meja?ok=table-created&meja={eleven_id}#table-{eleven_id}")
    );
    // the flash shows in a row under the new table, where the page opens (no JS needed)
    let page = html(
        t.get(&location(&res), Some(&manager)).await,
        200,
        "after create",
    )
    .await;
    let row = page.find(&format!("id=\"table-{eleven_id}\"")).unwrap_or(0);
    let flash = page.find("Meja baru tersimpan.").unwrap_or(0);
    assert!(flash > row, "the flash follows the new row");
    assert!(
        page[row..flash].matches("<tr").count() <= 1,
        "in the next row"
    );
    assert!(
        page.contains("\"numbers\":["),
        "the island lists the table numbers"
    );

    let res = t
        .form(
            "/staff/meja",
            &manager,
            &[("intent", "create"), ("number", "")],
        )
        .await;
    let body = html(res, 422, "a table without a number").await;
    assert!(body.contains("Isi nomor meja, 1 sampai 999."));

    let res = t
        .form(
            "/staff/meja",
            &manager,
            &[("intent", "bulk-check"), ("from", "10"), ("to", "13")],
        )
        .await;
    let body = html(res, 200, "bulk check with taken numbers").await;
    assert!(
        body.contains("Nomor yang sudah dipakai: 10, 11."),
        "the taken numbers are named"
    );
    assert!(
        !body.contains("name=\"intent\" value=\"bulk\""),
        "no add button while numbers are taken"
    );

    let res = t
        .form(
            "/staff/meja",
            &manager,
            &[("intent", "bulk-check"), ("from", "12"), ("to", "14")],
        )
        .await;
    let body = html(res, 200, "bulk check of a free range").await;
    assert!(body.contains("data-bulk-confirm"));
    assert!(
        body.contains("value=\"bulk\""),
        "the confirm step posts intent=bulk"
    );

    let res = t
        .form(
            "/staff/meja",
            &manager,
            &[("intent", "bulk"), ("from", "12"), ("to", "14")],
        )
        .await;
    assert_eq!(res.status(), 303);
    assert_eq!(location(&res), "/staff/meja?ok=tables-created");
    assert_eq!(tables(&t, &manager).await.len(), 14);

    let res = t
        .form(
            "/staff/meja",
            &manager,
            &[("intent", "bulk"), ("from", "14"), ("to", "15")],
        )
        .await;
    let body = html(res, 409, "bulk add over a taken number").await;
    let card = body.find("id=\"tambah-beberapa\"").unwrap_or(body.len());
    assert!(
        body[card..].contains("Nomor yang sudah dipakai: 14."),
        "the 409 names the taken number inside the bulk form, where the page opens"
    );
    assert!(
        !body[..card].contains("data-error-code=\"TABLE_NUMBER_TAKEN\""),
        "not at the page top"
    );
    assert_eq!(tables(&t, &manager).await.len(), 14, "nothing was added");
    let page = html(
        t.get("/staff/meja?ok=tables-created", Some(&manager)).await,
        200,
        "after a bulk add",
    )
    .await;
    let card = page.find("id=\"tambah-beberapa\"").unwrap_or(page.len());
    assert!(
        page[card..].contains("Meja baru tersimpan. Cetak QR setiap meja sebelum dipakai."),
        "the redirect keeps #tambah-beberapa, so the flash sits in that card"
    );

    for (from, to) in [("5", "2"), ("1", "60")] {
        let res = t
            .form(
                "/staff/meja",
                &manager,
                &[("intent", "bulk-check"), ("from", from), ("to", to)],
            )
            .await;
        html(res, 422, &format!("range {from} to {to}")).await;
    }
}

#[tokio::test]
async fn regenerate_needs_the_acknowledgement_and_deactivation_round_trips() {
    let t = Admin::new().await;
    let manager = t.app.login(Role::Manager).await;
    let before = by_number(&tables(&t, &manager).await, 1);
    let id = before["id"].as_str().unwrap_or_default().to_owned();

    let res = t
        .form(
            "/staff/meja",
            &manager,
            &[("intent", "regenerate"), ("table_id", &id)],
        )
        .await;
    let body = html(res, 422, "regenerate without the acknowledgement").await;
    assert!(body.contains("Centang pernyataan penggantian kartu dulu. QR lama masih berlaku."));
    assert_eq!(
        by_number(&tables(&t, &manager).await, 1)["qr_url"],
        before["qr_url"]
    );

    let res = t
        .form(
            "/staff/meja",
            &manager,
            &[("intent", "regenerate"), ("table_id", &id), ("ack", "1")],
        )
        .await;
    assert_eq!(res.status(), 303);
    assert_eq!(
        location(&res),
        format!("/staff/meja?ok=qr-regenerated&meja={id}#table-{id}")
    );
    let after = by_number(&tables(&t, &manager).await, 1);
    assert_ne!(after["qr_url"], before["qr_url"], "a new QR token");
    let page = html(
        t.get(&location(&res), Some(&manager)).await,
        200,
        "after regenerate",
    )
    .await;
    assert!(
        page.contains(&format!("/staff/meja/cetak?ids={id}")),
        "one card can be printed at once"
    );
    assert!(
        page.contains("QR baru untuk Meja 1 sudah aktif. Kartu lama tidak berlaku lagi."),
        "03 S6.5 Regenerated, in the row under the table"
    );
    // a table cell has no gap of its own: the banner and the print action sit in one stack, so
    // the button never overlaps the banner
    let row = page
        .split(r#"<tr class="adm-row-flash">"#)
        .nth(1)
        .and_then(|rest| rest.split("</tr>").next())
        .unwrap_or_default();
    assert!(
        row.starts_with(
            r#"<td colspan="6"><div class="stack stack-sm"><div class="banner banner-success""#
        ),
        "the flash row stacks the banner and the action: {row}"
    );
    assert!(
        row.contains(&format!("/staff/meja/cetak?ids={id}")) && !row.contains("adm-flash-action"),
        "the print action is the stack's second item"
    );

    let res = t
        .form(
            "/staff/meja",
            &manager,
            &[("intent", "active"), ("table_id", &id), ("active", "0")],
        )
        .await;
    assert_eq!(res.status(), 303);
    assert_eq!(
        by_number(&tables(&t, &manager).await, 1)["is_active"],
        false
    );
    let res = t
        .form(
            "/staff/meja",
            &manager,
            &[("intent", "active"), ("table_id", &id), ("active", "1")],
        )
        .await;
    assert_eq!(res.status(), 303);
    assert_eq!(by_number(&tables(&t, &manager).await, 1)["is_active"], true);
}

#[tokio::test]
async fn print_cards_and_the_qr_file() {
    let t = Admin::new().await;
    let manager = t.app.login(Role::Manager).await;
    let list = tables(&t, &manager).await;
    let one = by_number(&list, 1)["id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let two = by_number(&list, 2)["id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let cards = |body: &str| body.matches("class=\"adm-qr-card").count();

    let all = html(
        t.get("/staff/meja/cetak", Some(&manager)).await,
        200,
        "all cards",
    )
    .await;
    assert_eq!(cards(&all), 10, "every active table by default");
    let picked = html(
        t.get(
            &format!("/staff/meja/cetak?ids={one}&ids={two}"),
            Some(&manager),
        )
        .await,
        200,
        "two cards",
    )
    .await;
    assert_eq!(cards(&picked), 2);
    let joined = html(
        t.get(
            &format!("/staff/meja/cetak?ids={one},{two}&per_page=8"),
            Some(&manager),
        )
        .await,
        200,
        "comma ids",
    )
    .await;
    assert_eq!(cards(&joined), 2);
    assert!(joined.contains("per-8"), "eight cards per A4 sheet");
    assert!(
        picked.contains("role=\"img\""),
        "the card QR has a text alternative"
    );
    assert!(!picked.contains("Mie Gacoan"), "original branding only");

    let res = t
        .get(&format!("/staff/meja/{one}/qr.svg"), Some(&manager))
        .await;
    assert_eq!(res.status(), 200);
    assert_eq!(header_of(&res, "content-type"), "image/svg+xml");
    assert!(header_of(&res, "cache-control").contains("no-store"));
    assert!(header_of(&res, "content-security-policy").contains("sandbox"));
    assert_eq!(header_of(&res, "x-content-type-options"), "nosniff");
    let svg = read_text(res).await;
    assert!(svg.contains("<svg"));
    assert!(!svg.contains("<script"), "a QR file never carries script");
}
