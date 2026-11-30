//! Every S5 to S8 page: rendered for managers and owners with the staff page headers, refused
//! for other roles before any work, malformed ids answered 404, the admin asset route.

use pos_core::Role;
use pos_core::testing::read_text;

use super::{Admin, code, header_of, html, location};

const PAGES: &[&str] = &[
    "/staff/menu",
    "/staff/menu?status=habis",
    "/staff/menu?arsip=1",
    "/staff/menu/baru",
    "/staff/menu/opsi",
    "/staff/meja",
    "/staff/meja/cetak",
    "/staff/meja/cetak?konter=1&per_page=8",
    "/staff/laporan",
    "/staff/laporan?tanggal=2026-11-26",
    "/staff/laporan?tanggal=2026-12-01",
    "/staff/pengaturan",
];

/// Every `<form method="post">` names `_csrf` before any other field (05 7.4, 4.1); returns
/// how many post forms the page has.
fn post_forms_start_with_csrf(page: &str, body: &str) -> usize {
    let mut count = 0;
    let mut rest = body;
    while let Some(start) = rest.find("<form") {
        let tail = &rest[start..];
        let end = tail.find("</form>").unwrap_or(tail.len());
        let form = &tail[..end];
        let tag_end = form.find('>').unwrap_or(form.len());
        if form[..tag_end].contains("method=\"post\"") {
            count += 1;
            let first = form[tag_end..]
                .split(" name=\"")
                .nth(1)
                .and_then(|s| s.split('"').next());
            assert_eq!(
                first,
                Some("_csrf"),
                "{page}: a post form starts with _csrf: {}",
                &form[..tag_end]
            );
        }
        rest = &tail[end.max(1)..];
    }
    count
}

#[tokio::test]
async fn every_page_renders_with_private_headers_and_csrf_first_forms() {
    let t = Admin::new().await;
    let item = t.app.item_id("Es Teh Manis").await;
    let mut pages: Vec<String> = PAGES.iter().map(|p| (*p).to_owned()).collect();
    pages.push(format!("/staff/menu/{item}"));
    for role in [Role::Manager, Role::Owner] {
        let who = t.app.login(role).await;
        let mut forms = 0;
        for page in &pages {
            let res = t.get(page, Some(&who)).await;
            let what = format!("{role:?} {page}");
            assert!(
                header_of(&res, "cache-control").contains("no-store"),
                "{what}: no-store"
            );
            assert!(
                header_of(&res, "x-robots-tag").contains("noindex"),
                "{what}: noindex"
            );
            let body = html(res, 200, &what).await;
            assert!(
                body.contains("/assets/000000000000/admin/admin.css"),
                "{what}: links admin.css under the admin prefix"
            );
            assert!(
                !body.contains("/assets/000000000000/ui/admin"),
                "{what}: never the ui prefix"
            );
            assert!(
                !body.contains(" style="),
                "{what}: no style attribute (0.4 item 9)"
            );
            assert!(
                !body.contains('\u{2014}') && !body.contains('\u{2013}'),
                "{what}: no em or en dash (0.3)"
            );
            assert!(body.contains("id=\"pm-admin\""), "{what}: the data island");
            forms += post_forms_start_with_csrf(&what, &body);
        }
        assert!(
            forms > 20,
            "{role:?}: the pages carry their no-JS forms ({forms})"
        );
    }
}

#[tokio::test]
async fn pages_redirect_without_a_session_and_refuse_other_roles() {
    let t = Admin::new().await;
    for page in PAGES {
        let res = t.get(page, None).await;
        assert_eq!(res.status(), 303, "{page}: login redirect");
        assert!(
            location(&res).starts_with("/staff/login"),
            "{page}: {}",
            location(&res)
        );
    }
    let res = t.get("/staff/laporan/2026-11-27.csv", None).await;
    assert_eq!(res.status(), 303, "the CSV needs a session too");
    for role in [Role::Cashier, Role::Kitchen] {
        let who = t.app.login(role).await;
        for page in PAGES {
            let res = t.get(page, Some(&who)).await;
            assert!(
                header_of(&res, "x-robots-tag").contains("noindex"),
                "{role:?} {page}: the 403 page is private too (8.G)"
            );
            let body = html(res, 403, &format!("{role:?} {page}")).await;
            // details.permission of the path names the action (route_permission, C-20)
            let action = if page.starts_with("/staff/menu") {
                "mengubah menu dan harga"
            } else if page.starts_with("/staff/meja") {
                "mengelola meja dan QR"
            } else if page.starts_with("/staff/laporan") {
                "melihat laporan"
            } else {
                "mengubah pengaturan outlet"
            };
            assert!(body.contains(action), "{role:?} {page}: names {action}");
            assert_eq!(
                body.matches("<h1").count(),
                1,
                "{role:?} {page}: the error page has one h1 (pos_ui error_page_message)"
            );
        }
        let res = t.get("/staff/laporan/2026-11-27.csv", Some(&who)).await;
        assert_eq!(res.status(), 403, "{role:?}: the CSV is for managers");
        // the role is checked before the body: a body that would be 415 still answers 403
        let res = t
            .post_raw(
                "/staff/menu",
                Some(&who),
                "application/json",
                b"{}".to_vec(),
            )
            .await;
        html(res, 403, &format!("{role:?} POST /staff/menu")).await;
    }
}

#[tokio::test]
async fn malformed_ids_answer_404() {
    let t = Admin::new().await;
    let who = t.app.login(Role::Manager).await;
    for page in [
        "/staff/menu/bukan-id",
        "/staff/menu/1",
        "/staff/meja/bukan-id/qr.svg",
    ] {
        let res = t.get(page, Some(&who)).await;
        assert!(
            header_of(&res, "x-robots-tag").contains("noindex"),
            "{page}"
        );
        assert!(
            header_of(&res, "cache-control").contains("no-store"),
            "{page}"
        );
        let body = html(res, 404, page).await;
        assert_eq!(body.matches("<h1").count(), 1, "{page}: one h1");
    }
    for api in [
        "/api/admin/menu-items/bukan-id",
        "/api/admin/menu-items/..%2F..%2Fetc",
    ] {
        let res = t.get(api, Some(&who)).await;
        assert_eq!(res.status(), 404, "{api}");
        assert_eq!(code(res).await, "NOT_FOUND", "{api}");
    }
    let res = t
        .api(
            "PATCH",
            "/api/admin/tables/bukan-id",
            serde_json::json!({}),
            &who,
        )
        .await;
    assert_eq!(res.status(), 404);
}

#[tokio::test]
async fn admin_assets_are_served_from_their_own_prefix() {
    let t = Admin::new().await;
    let res = t.get("/assets/000000000000/admin/admin.css", None).await;
    assert_eq!(res.status(), 200);
    assert!(header_of(&res, "content-type").starts_with("text/css"));
    let css = read_text(res).await;
    assert!(
        css.contains(".adm-qr-card"),
        "the print card styles are served"
    );
    assert!(!css.contains('\u{2014}') && !css.contains('\u{2013}'));
    // pos-ui provides these: the 9.2 scroll padding (with the safe-area inset) of base.css, and
    // the .table-wrap containing block and the print .ss-layout of ops.css
    assert!(
        !css.contains("scroll-padding"),
        "admin.css never replaces the 9.2 scroll padding"
    );
    assert!(
        !css.contains(".adm .table-wrap"),
        "no local table-wrap copy"
    );
    assert!(
        !css.contains(".adm .ss-layout"),
        "no local print layout copy"
    );
    assert!(
        !css.contains("calc(-1 *"),
        "no negative margin pulls an element over its neighbour (the regenerate row overlap)"
    );
    assert!(
        css.contains(".adm-row-flash > td > *") && css.contains("100cqi"),
        "a row flash keeps to the visible width of a table that scrolls sideways"
    );
    for js in [
        "menu-admin.js",
        "tables.js",
        "report.js",
        "settings.js",
        "admin-lib.js",
        "admin-page.js",
    ] {
        let res = t
            .get(&format!("/assets/000000000000/admin/js/{js}"), None)
            .await;
        assert_eq!(res.status(), 200, "{js}");
        assert!(
            header_of(&res, "content-type").contains("javascript"),
            "{js}: {}",
            header_of(&res, "content-type")
        );
        let body = read_text(res).await;
        assert!(
            body.contains("../../ui/js/") || js == "admin-lib.js",
            "{js}: relative pos-ui imports"
        );
        assert!(!body.contains("innerHTML"), "{js}: no HTML injection sinks");
    }
    for missing in [
        "/assets/000000000000/admin/js/missing.js",
        "/assets/000000000000/admin/../Cargo.toml",
        "/assets/000000000000/admin/.hidden",
        // F-CR-03 (5.1): a segment that is not UTF-8 is a 404 like an unknown file, never
        // axum's English 400 text
        "/assets/000000000000/admin/%FF",
        "/assets/x/admin/js/%C3%28.js",
        "/assets/%FF/admin/admin.css",
    ] {
        let res = t.get(missing, None).await;
        assert_eq!(res.status(), 404, "{missing}");
    }
}

#[tokio::test]
async fn error_pages_are_private_and_inline_403s_name_the_action() {
    let t = Admin::new().await;
    let manager = t.app.login(Role::Manager).await;
    // a form without _csrf (403) and an impossible CSV date (422) are staff pages too
    let res = t
        .post_raw(
            "/staff/menu",
            Some(&manager),
            "application/x-www-form-urlencoded",
            b"intent=archive".to_vec(),
        )
        .await;
    assert_eq!(res.status(), 403);
    assert!(
        header_of(&res, "x-robots-tag").contains("noindex"),
        "CSRF 403"
    );
    let res = t.get("/staff/laporan/2026-13-45.csv", Some(&manager)).await;
    assert_eq!(res.status(), 422);
    assert!(
        header_of(&res, "x-robots-tag").contains("noindex"),
        "CSV 422"
    );
    assert!(
        header_of(&res, "cache-control").contains("no-store"),
        "CSV 422"
    );

    // a manager granting the manager role: the inline banner names the action (NEW-U2-02)
    let res = t
        .form(
            "/staff/pengaturan",
            &manager,
            &[
                ("intent", "staff-create"),
                ("display_name", "Manajer Baru"),
                ("staff_code", "MNJBARU"),
                ("role", "manager"),
                ("pin", "583920"),
                ("pin_again", "583920"),
            ],
        )
        .await;
    let body = html(res, 403, "a manager grants manager").await;
    assert!(
        body.contains("mengelola akun staf"),
        "the 403 banner names the action of details.permission"
    );
    assert!(!body.contains("melakukan aksi ini"));
}
