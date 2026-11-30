//! The no-JS form fallbacks of S5 to S8 (05 7.4, 4.1): every page form goes through
//! `StaffForm` (403 without or with a wrong `_csrf`, 415 for another body type), saves with a
//! 303 and a flash key, and re-renders with field errors and the typed values on a failure;
//! EDIT_CONFLICT re-renders with "Muat Ulang".

use pos_core::Role;
use pos_core::testing::read_text;
use serde_json::json;

use super::{Admin, code, encode, html, location};

const NAME_EMPTY: &str = "Isi nama menu, contoh: Mie Goreng Pedas.";
/// 03 S5.5 "Price errors" (binding, 10.0).
const PRICE_INVALID: &str = "Tulis harga tanpa koma desimal, contoh 15500.";
const CHOOSE_CATEGORY: &str = "Pilih kategori menu.";

#[tokio::test]
async fn every_page_form_needs_its_own_csrf_token() {
    let t = Admin::new().await;
    let owner = t.app.login(Role::Owner).await;
    let other = t.app.login(Role::Manager).await;
    let item = t.app.item_id("Es Teh Manis").await;
    let before = t
        .read(&format!("/api/admin/menu-items/{item}"), &owner)
        .await;
    let version = before["updated_at"].to_string();
    let item_page = format!("/staff/menu/{item}");
    let paths = [
        "/staff/menu",
        "/staff/menu/baru",
        "/staff/menu/opsi",
        item_page.as_str(),
        "/staff/meja",
        "/staff/laporan",
        "/staff/pengaturan",
    ];
    for path in paths {
        let fields = [
            ("intent", "price"),
            ("item_id", item.as_str()),
            ("expected_updated_at", version.as_str()),
            ("price", "99000"),
        ];
        let without = encode(&fields);
        let res = t
            .post_raw(
                path,
                Some(&owner),
                "application/x-www-form-urlencoded",
                without.into_bytes(),
            )
            .await;
        html(res, 403, &format!("{path} without _csrf")).await;
        for token in ["", "salah", other.csrf_token.as_str()] {
            let mut pairs = vec![("_csrf", token)];
            pairs.extend_from_slice(&fields);
            let res = t
                .post_raw(
                    path,
                    Some(&owner),
                    "application/x-www-form-urlencoded",
                    encode(&pairs).into_bytes(),
                )
                .await;
            html(res, 403, &format!("{path} with _csrf {token:?}")).await;
        }
        let res = t
            .post_raw(
                path,
                Some(&owner),
                "application/json",
                b"{\"_csrf\":\"x\"}".to_vec(),
            )
            .await;
        html(res, 415, &format!("{path} as JSON")).await;
    }
    let after = t
        .read(&format!("/api/admin/menu-items/{item}"), &owner)
        .await;
    assert_eq!(
        after["price"], before["price"],
        "no refused form changed the price"
    );
}

#[tokio::test]
async fn price_form_saves_and_a_stale_version_offers_reload() {
    let t = Admin::new().await;
    let manager = t.app.login(Role::Manager).await;
    let item = t.app.item_id("Es Teh Manis").await;
    let view = t
        .read(&format!("/api/admin/menu-items/{item}"), &manager)
        .await;
    let version = view["updated_at"].to_string();
    t.app.advance(1_000);

    let res = t
        .form(
            "/staff/menu",
            &manager,
            &[
                ("intent", "price"),
                ("item_id", item.as_str()),
                ("expected_updated_at", &version),
                ("price", "6.500"),
            ],
        )
        .await;
    assert_eq!(res.status(), 303);
    assert_eq!(
        location(&res),
        format!("/staff/menu?ok=price-saved#item-{item}")
    );
    let saved = t
        .read(&format!("/api/admin/menu-items/{item}"), &manager)
        .await;
    assert_eq!(saved["price"], 6500, "\"6.500\" is read as Rp6.500");

    let res = t
        .form(
            "/staff/menu",
            &manager,
            &[
                ("intent", "price"),
                ("item_id", item.as_str()),
                ("expected_updated_at", &version),
                ("price", "7000"),
            ],
        )
        .await;
    let body = html(res, 409, "stale price form").await;
    assert!(body.contains("Muat Ulang"), "EDIT_CONFLICT offers a reload");
    let kept = t
        .read(&format!("/api/admin/menu-items/{item}"), &manager)
        .await;
    assert_eq!(kept["price"], 6500, "the stale save changed nothing");

    let res = t
        .form(
            "/staff/menu",
            &manager,
            &[
                ("intent", "price"),
                ("item_id", item.as_str()),
                ("expected_updated_at", &saved["updated_at"].to_string()),
                ("price", "12,5"),
            ],
        )
        .await;
    let body = html(res, 422, "a decimal price").await;
    assert!(
        body.contains(PRICE_INVALID),
        "the S5 price message under the field"
    );
    assert!(body.contains("value=\"12,5\""), "the typed value is kept");
}

#[tokio::test]
async fn item_forms_list_every_problem_and_keep_the_values() {
    let t = Admin::new().await;
    let manager = t.app.login(Role::Manager).await;
    let res = t
        .form(
            "/staff/menu/baru",
            &manager,
            &[
                ("intent", "save"),
                ("name", ""),
                ("category_id", ""),
                ("price", "12,5"),
                ("description", "Kuah kaldu ayam"),
                ("prep_minutes", "x"),
            ],
        )
        .await;
    let body = html(res, 422, "invalid new item").await;
    assert!(
        body.contains("id=\"error-summary\""),
        "an error summary above the form"
    );
    for message in [NAME_EMPTY, PRICE_INVALID, CHOOSE_CATEGORY] {
        assert!(body.contains(message), "lists: {message}");
    }
    assert!(body.contains("Kuah kaldu ayam"), "the description is kept");
    assert!(
        body.contains("href=\"#item-price\""),
        "the summary links to the field"
    );

    let categories = t.read("/api/admin/categories", &manager).await;
    let category = categories[0]["id"].as_str().unwrap_or_default().to_owned();
    let res = t
        .form(
            "/staff/menu/baru",
            &manager,
            &[
                ("intent", "save"),
                ("name", "Mie Kuah Kaldu"),
                ("category_id", &category),
                ("price", "18000"),
                ("description", "Kuah kaldu ayam"),
                ("prep_minutes", "8"),
            ],
        )
        .await;
    assert_eq!(res.status(), 303);
    let to = location(&res);
    assert!(
        to.starts_with("/staff/menu/") && to.ends_with("?ok=menu-created"),
        "{to}"
    );
    let id = to
        .trim_start_matches("/staff/menu/")
        .trim_end_matches("?ok=menu-created")
        .to_owned();
    let created = t
        .read(&format!("/api/admin/menu-items/{id}"), &manager)
        .await;
    assert_eq!(created["name"], "Mie Kuah Kaldu");
    assert_eq!(created["price"], 18000);
    assert_eq!(created["prep_minutes"], 8);

    // the same name again: NAME_TAKEN re-renders with the value kept
    let res = t
        .form(
            "/staff/menu/baru",
            &manager,
            &[
                ("intent", "save"),
                ("name", "Mie Kuah Kaldu"),
                ("category_id", &category),
                ("price", "18000"),
            ],
        )
        .await;
    assert_eq!(res.status(), 409);
    let body = read_text(res).await;
    assert!(body.contains("value=\"Mie Kuah Kaldu\""));
}

#[tokio::test]
async fn item_edit_conflict_offers_reload_on_the_api_and_the_form() {
    let t = Admin::new().await;
    let manager = t.app.login(Role::Manager).await;
    let item = t.app.item_id("Es Teh Manis").await;
    let view = t
        .read(&format!("/api/admin/menu-items/{item}"), &manager)
        .await;
    let res = t
        .api(
            "PATCH",
            &format!("/api/admin/menu-items/{item}"),
            json!({"price": 6000, "expected_updated_at": view["updated_at"].as_i64().unwrap_or_default() - 1}),
            &manager,
        )
        .await;
    assert_eq!(res.status(), 409);
    assert_eq!(code(res).await, "EDIT_CONFLICT");

    let category = view["category_id"].as_str().unwrap_or_default().to_owned();
    let mut fields = vec![
        ("intent", "save".to_owned()),
        ("name", "Es Teh Manis".to_owned()),
        ("category_id", category),
        ("price", "6000".to_owned()),
        ("expected_updated_at", "1".to_owned()),
    ];
    for g in view["option_group_ids"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        fields.push(("group", g.as_str().unwrap_or_default().to_owned()));
    }
    let pairs: Vec<(&str, &str)> = fields.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let res = t
        .form(&format!("/staff/menu/{item}"), &manager, &pairs)
        .await;
    let body = html(res, 409, "stale item form").await;
    assert!(body.contains("Muat Ulang"));
    assert!(
        body.contains(&format!("href=\"/staff/menu/{item}\"")),
        "the reload opens the item again"
    );
    assert!(body.contains("value=\"6000\""), "the typed price is kept");
    let after = t
        .read(&format!("/api/admin/menu-items/{item}"), &manager)
        .await;
    assert_eq!(after["price"], view["price"]);

    let version = view["updated_at"].to_string();
    let mut fresh = pairs.clone();
    for pair in &mut fresh {
        if pair.0 == "expected_updated_at" {
            pair.1 = version.as_str();
        }
    }
    let res = t
        .form(&format!("/staff/menu/{item}"), &manager, &fresh)
        .await;
    assert_eq!(res.status(), 303);
    assert_eq!(
        location(&res),
        format!("/staff/menu?ok=menu-saved#item-{item}")
    );
    let saved = t
        .read(&format!("/api/admin/menu-items/{item}"), &manager)
        .await;
    assert_eq!(saved["price"], 6000);
}

#[tokio::test]
async fn category_forms_create_rename_and_refuse_a_full_archive() {
    let t = Admin::new().await;
    let manager = t.app.login(Role::Manager).await;
    let res = t
        .form(
            "/staff/menu",
            &manager,
            &[("intent", "category-create"), ("name", "Paket Hemat")],
        )
        .await;
    assert_eq!(res.status(), 303);
    let categories = t.read("/api/admin/categories", &manager).await;
    let list = categories.as_array().cloned().unwrap_or_default();
    let created = list
        .iter()
        .find(|c| c["name"] == "Paket Hemat")
        .cloned()
        .unwrap_or_default();
    let id = created["id"].as_str().unwrap_or_default().to_owned();
    assert!(!id.is_empty(), "the category exists");

    let res = t
        .form(
            "/staff/menu",
            &manager,
            &[
                ("intent", "category-rename"),
                ("category_id", &id),
                ("name", "Paket Sore"),
            ],
        )
        .await;
    assert_eq!(res.status(), 303);

    let full = list
        .iter()
        .find(|c| c["name"] != "Paket Hemat")
        .cloned()
        .unwrap_or_default();
    let full_id = full["id"].as_str().unwrap_or_default().to_owned();
    let res = t
        .form(
            "/staff/menu",
            &manager,
            &[("intent", "category-archive"), ("category_id", &full_id)],
        )
        .await;
    assert_eq!(
        res.status(),
        409,
        "a category with menu items is not archived"
    );

    let res = t
        .form(
            "/staff/menu",
            &manager,
            &[("intent", "category-archive"), ("category_id", &id)],
        )
        .await;
    assert_eq!(res.status(), 303, "an empty category is archived");
    let after = t.read("/api/admin/categories", &manager).await;
    assert!(
        !after
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .any(|c| c["id"] == id.as_str()),
        "the archived category left the list"
    );
}

#[tokio::test]
async fn availability_and_archive_forms_round_trip() {
    let t = Admin::new().await;
    let manager = t.app.login(Role::Manager).await;
    let item = t.app.item_id("Es Teh Manis").await;
    let res = t
        .form(
            "/staff/menu",
            &manager,
            &[("intent", "availability"), ("item_id", item.as_str())],
        )
        .await;
    assert_eq!(
        res.status(),
        303,
        "an unticked switch marks the item sold out"
    );
    let view = t
        .read(&format!("/api/admin/menu-items/{item}"), &manager)
        .await;
    assert_eq!(view["available"], false);
    let flag = format!("avail-{item}");
    let res = t
        .form(
            "/staff/menu",
            &manager,
            &[
                ("intent", "availability"),
                ("item_id", item.as_str()),
                (flag.as_str(), "1"),
            ],
        )
        .await;
    assert_eq!(res.status(), 303);
    let view = t
        .read(&format!("/api/admin/menu-items/{item}"), &manager)
        .await;
    assert_eq!(view["available"], true);

    let res = t
        .form(
            "/staff/menu",
            &manager,
            &[("intent", "archive"), ("item_id", item.as_str())],
        )
        .await;
    assert_eq!(res.status(), 303);
    assert_eq!(location(&res), "/staff/menu?arsip=1&ok=menu-archived#arsip");
    let view = t
        .read(&format!("/api/admin/menu-items/{item}"), &manager)
        .await;
    assert_eq!(view["archived"], true);
    // the redirect target: the archive list with the flash of the 03 2.9 glossary ("pembeli")
    let page = html(
        t.get("/staff/menu?arsip=1&ok=menu-archived", Some(&manager))
            .await,
        200,
        "archive list",
    )
    .await;
    assert!(
        page.contains("Es Teh Manis"),
        "the archived item is listed with its restore form"
    );
    assert!(page.contains("Menu diarsipkan dan tidak tampil lagi di menu pembeli."));
    assert!(
        !page.to_lowercase().contains("pelanggan"),
        "the glossary word is pembeli (R2-08)"
    );
    let res = t
        .form(
            "/staff/menu",
            &manager,
            &[("intent", "restore"), ("item_id", item.as_str())],
        )
        .await;
    assert_eq!(res.status(), 303);
    let view = t
        .read(&format!("/api/admin/menu-items/{item}"), &manager)
        .await;
    assert_eq!(view["archived"], false);
}

#[tokio::test]
async fn option_group_form_creates_a_group_with_its_rows() {
    let t = Admin::new().await;
    let manager = t.app.login(Role::Manager).await;
    let res = t
        .form(
            "/staff/menu/opsi",
            &manager,
            &[
                ("intent", "group-save"),
                ("name", "Ukuran"),
                ("min_select", "1"),
                ("max_select", "1"),
                ("opt_name_0", "Reguler"),
                ("opt_price_0", "0"),
                ("opt_default_0", "1"),
                ("opt_name_1", "Besar"),
                ("opt_price_1", "3.000"),
                ("opt_name_2", ""),
            ],
        )
        .await;
    assert_eq!(res.status(), 303, "{}", location(&res));
    assert_eq!(
        location(&res),
        "/staff/menu/opsi?ok=options-saved#main",
        "the redirect names its own anchor, so the browser does not keep the form's #grup-form \
         and the flash at the top stays in view"
    );
    let groups = t.read("/api/admin/option-groups", &manager).await;
    let group = groups
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .find(|g| g["name"] == "Ukuran")
        .unwrap_or_default();
    let options = group["options"].as_array().cloned().unwrap_or_default();
    assert_eq!(options.len(), 2, "the blank row is dropped");
    assert_eq!(options[1]["name"], "Besar");
    assert_eq!(options[1]["price_delta"], 3000);

    let res = t
        .form(
            "/staff/menu/opsi",
            &manager,
            &[
                ("intent", "group-save"),
                ("name", "Topping"),
                ("min_select", "2"),
                ("max_select", "1"),
                ("opt_name_0", "Keju"),
            ],
        )
        .await;
    let body = html(res, 422, "min over max").await;
    assert!(body.contains("value=\"Topping\""), "the typed name is kept");
    assert!(
        body.contains(r##"action="/staff/menu/opsi#grup-form""##),
        "without JavaScript a failed save lands on the form and its error summary, below the \
         group list on a phone"
    );
    // the sentence of 10.2 S5, the one the page script shows while typing, in the summary and
    // under the field
    const MIN_OVER_MAX: &str = "Minimal pilihan tidak boleh lebih dari maksimal.";
    assert!(
        body.contains(&format!(r##"<a href="#group-max">{MIN_OVER_MAX}</a>"##)),
        "the error summary links the sentence to the field"
    );
    assert!(
        body.contains(&format!("<span>{MIN_OVER_MAX}</span>")),
        "the field shows the same sentence"
    );
    assert!(!body.contains("tidak kurang dari minimal"));

    // a maximum outside 1 sampai 10 keeps the range sentence
    let res = t
        .form(
            "/staff/menu/opsi",
            &manager,
            &[
                ("intent", "group-save"),
                ("name", "Topping"),
                ("min_select", "2"),
                ("max_select", "0"),
                ("opt_name_0", "Keju"),
            ],
        )
        .await;
    let body = html(res, 422, "max out of range").await;
    assert!(body.contains("Maksimal pilihan 1 sampai 10 dan tidak kurang dari minimal."));
}
