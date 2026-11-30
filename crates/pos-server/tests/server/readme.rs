#![cfg(test)]
//! The root README (BUILD_SPEC 12.8: WP-SERVER owns it) against the rendered product: the kiosk
//! TV steps (04 4.4) name the TV safe margin field and its Pengaturan section exactly as the
//! owner's settings page shows them (04 3.1 and 4.3, the name the TV corner check cites; V2-01).

use axum::http::StatusCode;
use pos_core::Role;
use pos_core::testing::TestApp;

use crate::common::{router, send, text};

/// The text that follows `marker` in `page`, up to the next tag.
fn text_after<'a>(page: &'a str, marker: &str) -> &'a str {
    let start = page
        .find(marker)
        .unwrap_or_else(|| panic!("{marker} in the settings page"))
        + marker.len();
    let rest = &page[start..];
    &rest[..rest.find('<').unwrap_or(rest.len())]
}

#[tokio::test]
async fn the_readme_names_the_tv_margin_field_as_pengaturan_shows_it() {
    let app = TestApp::new().await;
    let r = router(&app);
    let owner = app.login(Role::Owner).await;
    let res = send(
        &r,
        TestApp::with_session(app.get("/staff/pengaturan"), &owner),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let page = text(res).await;
    let section = text_after(&page, r#"id="layar-title" tabindex="-1">"#);
    let label = text_after(&page, r#"for="set-tv_safe_margin_permille">"#);
    assert!(
        !section.trim().is_empty() && !label.trim().is_empty(),
        "section {section:?}, label {label:?}"
    );

    let readme = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../README.md"))
        .expect("the root README");
    let step = format!("atur **{label}** di **Pengaturan** bagian {section}.");
    assert!(
        readme.contains(&step),
        "the README kiosk TV step names the field as Pengaturan shows it: {step}"
    );
}
