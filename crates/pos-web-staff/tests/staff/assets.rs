//! The staff asset route (`/assets/{v}/staff/{*path}`, 9.8) and static checks over the embedded
//! files: the CSP and DOM rules for JavaScript (06 SEC-53), relative module imports that resolve
//! (0.4 item 14), tokens-only CSS with the 9.2 motion rules, and the 0.3 copy rules.

use axum::http::StatusCode;
use pos_core::state::TEST_ASSET_VERSION;
use pos_core::testing::TestApp;
use pos_ui::assets::UiAssets;
use pos_web_staff::StaffAssets;

use crate::support::{header_of, send};

fn text(path: &str) -> String {
    let file = StaffAssets::get(path).unwrap_or_else(|| panic!("missing {path}"));
    String::from_utf8(file.data.into_owned()).unwrap()
}

fn without_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        match rest[start..].find("*/") {
            Some(end) => rest = &rest[start + end + 2..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// The relative specifiers of every static `import ... from "..."` in a module.
fn imports(src: &str) -> Vec<String> {
    src.lines()
        .filter(|l| l.trim_start().starts_with("import "))
        .filter_map(|l| {
            let at = l.rfind(" from ")? + " from ".len();
            let spec = l[at..].trim().trim_end_matches(';');
            Some(spec.trim_matches(|c| c == '"' || c == '\'').to_owned())
        })
        .collect()
}

#[tokio::test]
async fn the_asset_route_serves_the_versioned_files() {
    let app = TestApp::new().await;
    for (path, kind) in [
        ("staff.css", "text/css"),
        ("js/kasir.js", "text/javascript"),
        ("js/bungkus.js", "text/javascript"),
        ("js/antrean.js", "text/javascript"),
        ("js/login.js", "text/javascript"),
        ("js/scanner.js", "text/javascript"),
    ] {
        let uri = format!("/assets/{TEST_ASSET_VERSION}/staff/{path}");
        let res = send(&app, app.get(&uri)).await;
        assert_eq!(res.status(), StatusCode::OK, "{uri}");
        assert!(header_of(&res, "content-type").starts_with(kind), "{uri}");
        assert!(
            header_of(&res, "cache-control").contains("immutable"),
            "{uri}"
        );
    }
    for uri in [
        format!("/assets/{TEST_ASSET_VERSION}/staff/js/tidak-ada.js"),
        format!("/assets/{TEST_ASSET_VERSION}/staff/../ui/js/api.js"),
        format!("/assets/{TEST_ASSET_VERSION}/staff/"),
    ] {
        let status = send(&app, app.get(&uri)).await.status();
        assert!(
            status == StatusCode::NOT_FOUND || status.is_redirection(),
            "{uri}: {status}"
        );
    }
    // 5.1 (CR-5.1-path): a segment that is not UTF-8 is a 404 like an unknown file, never
    // axum's English text/plain 400
    for uri in [
        "/assets/x/staff/%FF".to_owned(),
        format!("/assets/{TEST_ASSET_VERSION}/staff/js/%FF.js"),
        "/assets/%FF/staff/staff.css".to_owned(),
    ] {
        let res = send(&app, app.get(&uri)).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{uri}");
        assert!(
            !header_of(&res, "content-type").starts_with("text/plain"),
            "{uri}: no English text body"
        );
    }
}

#[test]
fn javascript_follows_the_csp_dom_and_import_rules() {
    let banned = [
        "innerHTML",
        "outerHTML",
        "insertAdjacentHTML",
        "document.write",
        "eval(",
        "new Function",
        "javascript:",
        "setTimeout(\"",
        "setInterval(\"",
        concat!("TO", "DO"),
        concat!("FIX", "ME"),
        "localStorage.setItem(\"pm_cart",
    ];
    let mut checked = 0;
    for path in StaffAssets::iter().filter(|p| p.ends_with(".js")) {
        let src = text(&path);
        for word in banned {
            assert!(!src.contains(word), "{path} contains {word}");
        }
        for bad in [
            "from \"/",
            "from '/",
            "import(\"/",
            "import('/",
            "import \"/",
        ] {
            assert!(!src.contains(bad), "{path}: absolute specifier {bad}");
        }
        for spec in imports(&src) {
            assert!(
                spec.starts_with("./") || spec.starts_with("../"),
                "{path}: {spec}"
            );
            if let Some(ui) = spec.strip_prefix("../../ui/") {
                assert!(
                    UiAssets::get(ui).is_some(),
                    "{path} imports missing pos-ui {ui}"
                );
            } else if let Some(own) = spec.strip_prefix("./") {
                assert!(
                    StaffAssets::get(&format!("js/{own}")).is_some(),
                    "{path} imports missing {own}"
                );
            } else {
                panic!("{path}: unexpected specifier {spec}");
            }
        }
        checked += 1;
    }
    assert!(checked >= 10, "the staff modules: {checked}");
}

#[test]
fn css_uses_tokens_and_the_motion_rules() {
    let css = without_comments(&text("staff.css"));
    let bytes = css.as_bytes();
    for (i, _) in css.match_indices('#') {
        let hex = bytes[i + 1..]
            .iter()
            .take_while(|b| b.is_ascii_hexdigit())
            .count();
        assert!(
            !(hex == 3 || hex == 6 || hex == 8),
            "raw color near byte {i}"
        );
    }
    for bad in [
        "@import",
        "url(http",
        "url(\"http",
        "url(/",
        "100vh",
        "infinite",
    ] {
        assert!(!css.contains(bad), "staff.css: {bad}");
    }
    assert!(
        !css.contains("rgb(") && !css.contains("hsl("),
        "colors come from tokens"
    );
    for decl in css.split(';') {
        let decl = decl.trim();
        let Some(value) = decl.strip_prefix("transition:") else {
            continue;
        };
        for part in value.split(',') {
            let property = part.split_whitespace().next().unwrap_or_default();
            assert!(
                matches!(property, "transform" | "opacity"),
                "transition of {property}"
            );
            assert!(part.contains("var(--motion-") && part.contains("var(--ease-standard)"));
        }
    }
    // every custom property the sheet reads is a pos-ui token
    let tokens =
        String::from_utf8(UiAssets::get("css/tokens.css").unwrap().data.into_owned()).unwrap();
    let mut names: Vec<&str> = css
        .match_indices("var(--")
        .map(|(i, _)| {
            let rest = &css[i + 4..];
            let end = rest.find([')', ',', ' ']).unwrap_or(rest.len());
            &rest[..end]
        })
        .collect();
    names.sort_unstable();
    names.dedup();
    let defined = |name: &str| {
        let decl = format!("{name}:");
        tokens.contains(&decl)
            || ["css/base.css", "css/components.css", "css/ops.css"]
                .iter()
                .any(|p| {
                    String::from_utf8(UiAssets::get(p).unwrap().data.into_owned())
                        .unwrap()
                        .contains(&decl)
                })
    };
    for name in names {
        assert!(defined(name), "staff.css reads undefined {name}");
    }
}

#[test]
fn a_sold_out_option_never_dims_its_habis_chip() {
    // UX-05 in this crate: the options dialog's sold-out row once had `opacity: 0.6` on the whole
    // row, which drew its "Habis" chip at 3.24:1 (DESIGN 7.3 asks 4.5:1). Only the name and the
    // price may be dimmed.
    let css = without_comments(&text("staff.css"));
    for block in css.split('}') {
        let Some((selector, body)) = block.split_once('{') else {
            continue;
        };
        let selector = selector.trim();
        if !selector.contains(".ks-opt") || !body.contains("opacity") {
            continue;
        }
        assert!(
            selector.contains(":is(.ks-opt-name, .ks-opt-price)"),
            "staff.css dims more than the option's name and price: {selector}"
        );
    }
    assert!(
        css.contains(".ks-opt:has(input:disabled) :is(.ks-opt-name, .ks-opt-price)"),
        "the sold-out option still reads as unavailable"
    );
}

#[test]
fn every_text_asset_follows_the_copy_rules() {
    for path in StaffAssets::iter() {
        let src = text(&path);
        assert!(!src.contains('\u{2014}'), "{path}: em dash");
        assert!(!src.contains('\u{2013}'), "{path}: en dash");
        for word in [
            "Kode Bayar",
            "Submit",
            "Klik di Sini",
            "Lanjut Saja",
            "Mulai Sekarang",
            "Gacoan",
        ] {
            assert!(!src.contains(word), "{path}: {word}");
        }
    }
}

/// D-74: pos-core owns every 5.8 text. A staff module shows catalogue messages from the server
/// (the error body or the page's data island), never a copy of its own; and the session codes the
/// modules leave to the lock overlay are exactly pos-core's 401 session codes.
#[test]
fn javascript_repeats_no_catalogue_message() {
    use pos_core::ErrorCode;
    use pos_core::error::ErrorSurface;
    let mut checked = 0;
    for path in StaffAssets::iter().filter(|p| p.ends_with(".js")) {
        let src = text(&path);
        for code in ErrorCode::ALL {
            for surface in [ErrorSurface::Customer, ErrorSurface::Staff] {
                for message in [code.message(surface), code.fallback_message(surface)] {
                    assert!(
                        !src.contains(message),
                        "{path} repeats the 5.8 text of {code}"
                    );
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 0);
    let kit = text("js/kit.js");
    let line = kit
        .lines()
        .find(|l| l.starts_with("const AUTH_CODES"))
        .expect("AUTH_CODES in kit.js");
    let named: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
    assert_eq!(
        named,
        [
            ErrorCode::Unauthenticated.as_str(),
            ErrorCode::SessionLocked.as_str(),
            ErrorCode::SessionExpired.as_str()
        ]
    );
}
