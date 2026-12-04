//! Static checks over the embedded assets: the 13.4 performance budgets per customer page type
//! (on the bytes `assets::serve` really sends), the 9.2 split (no staff, admin or TV rule in a
//! customer page's CSS or JS), the CSP and XSS rules for JavaScript (06 SEC-53), relative module
//! imports (0.4 item 14), the copy rules for every file, tokens-only component CSS, the motion
//! rules of 9.2, and the strings JavaScript shares with `copy`.

use std::collections::BTreeSet;

use crate::assets::{self, UiAssets};
use crate::copy;

fn text(path: &str) -> String {
    let file = UiAssets::get(path).unwrap_or_else(|| panic!("missing asset {path}"));
    String::from_utf8(file.data.into_owned()).unwrap_or_else(|_| panic!("{path} is not UTF-8"))
}

/// Bytes `serve` sends for `path` (CSS minified, JS without whole-line comments).
fn served(path: &str) -> usize {
    assets::served_len::<UiAssets>(path).unwrap_or_else(|| panic!("missing asset {path}"))
}

/// BUILD_SPEC 13.4: per customer page, uncompressed and without the font files.
const CSS_BUDGET: usize = 40_000;
/// BUILD_SPEC 13.4: per customer page, uncompressed.
const JS_BUDGET: usize = 60_000;

/// The stylesheets every customer page links from pos-ui (9.2 load order; never ops.css).
const CUSTOMER_CSS: [&str; 4] = [
    assets::FONTS_CSS,
    assets::TOKENS_CSS,
    assets::BASE_CSS,
    assets::COMPONENTS_CSS,
];

/// Served bytes kept free for the customer crate's `customer.css` and the tenant `theme.css`
/// on every customer page. pos-ui's own share must stay at or below `CSS_BUDGET` minus this.
const CUSTOMER_CSS_ALLOWANCE: usize = 6_000;

/// A customer page type: the pos-ui modules its entry module imports (the shell itself loads
/// `ui.js` and `sw-register.js`), and the served bytes kept free for the customer crate's own
/// JavaScript (its entry module and anything it imports from the customer crate).
struct CustomerPage {
    name: &'static str,
    imports: &'static [&'static str],
    customer_js_allowance: usize,
}

/// The contract of docs/impl/ui-contract.md ("Performance budget"): which pos-ui modules each
/// customer page may import, and how much JavaScript stays for the customer crate. No customer
/// entry module imports `live.js` (sse.js polls by itself), so no page counts it; it stays
/// precached (`CUSTOMER_MODULES`) for a page that adds it to its row here. BUILD_SPEC 20 OA-09
/// (c) raised the `menu` allowance from 24,000 to 25,000 bytes and the `order` allowance from
/// 18,000 to 19,000; `JS_BUDGET` is unchanged, so every page still fits inside 60,000 bytes.
const CUSTOMER_PAGES: [CustomerPage; 5] = [
    CustomerPage {
        name: "menu (C0 to C3)",
        imports: &[
            "js/api.js",
            "js/sse.js",
            "js/store.js",
            "js/format.js",
            "js/timeclock.js",
            "js/toast.js",
            "js/dom.js",
            "js/ui.js",
        ],
        customer_js_allowance: 25_000,
    },
    CustomerPage {
        name: "order (C4 to C7)",
        imports: &[
            "js/api.js",
            "js/sse.js",
            "js/store.js",
            "js/format.js",
            "js/timeclock.js",
            "js/toast.js",
            "js/dom.js",
            "js/ui.js",
            "js/audio.js",
            "js/wakelock.js",
        ],
        customer_js_allowance: 19_000,
    },
    CustomerPage {
        name: "receipt (C9)",
        imports: &["js/format.js", "js/dom.js", "js/store.js"],
        customer_js_allowance: 24_000,
    },
    CustomerPage {
        name: "history (C8)",
        imports: &[
            "js/api.js",
            "js/store.js",
            "js/format.js",
            "js/dom.js",
            "js/ui.js",
            "js/toast.js",
        ],
        customer_js_allowance: 24_000,
    },
    CustomerPage {
        name: "offline",
        imports: &["js/store.js", "js/format.js", "js/dom.js"],
        customer_js_allowance: 24_000,
    },
];

/// The relative pos-ui modules a module imports (`import ... from "./x.js"` and the side-effect
/// form `import "./x.js";`), as asset paths.
fn imports_of(path: &str) -> Vec<String> {
    text(path)
        .lines()
        .map(str::trim_start)
        .filter(|l| l.starts_with("import "))
        .map(|line| {
            let spec = line
                .split(" from ")
                .nth(1)
                .unwrap_or(&line["import ".len()..]);
            assert!(
                spec.starts_with("\"./"),
                "{path}: imports must be relative pos-ui modules: {line}"
            );
            let target = spec
                .trim_end()
                .trim_matches(|c| c == '"' || c == ';')
                .trim_start_matches("./");
            format!("js/{target}")
        })
        .collect()
}

/// `roots` plus every module they import, transitively.
fn closure(roots: &[&str]) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut todo: Vec<String> = roots.iter().map(|r| (*r).to_owned()).collect();
    while let Some(path) = todo.pop() {
        if seen.insert(path.clone()) {
            todo.extend(imports_of(&path));
        }
    }
    seen
}

fn customer_css_served() -> usize {
    CUSTOMER_CSS.iter().map(|p| served(p)).sum()
}

fn customer_js(page: &CustomerPage) -> (BTreeSet<String>, usize) {
    let mut roots = vec![assets::UI_JS, assets::SW_REGISTER_JS];
    roots.extend(page.imports);
    let modules = closure(&roots);
    let bytes = modules.iter().map(|p| served(p)).sum();
    (modules, bytes)
}

#[test]
fn customer_pages_fit_the_13_4_budgets() {
    let css = customer_css_served();
    assert!(
        css + CUSTOMER_CSS_ALLOWANCE <= CSS_BUDGET,
        "customer CSS: pos-ui {css} + customer allowance {CUSTOMER_CSS_ALLOWANCE} > {CSS_BUDGET}"
    );
    for page in &CUSTOMER_PAGES {
        let (modules, js) = customer_js(page);
        for staff_only in [assets::OPS_JS, assets::STAFF_SHELL_JS, assets::ANNOUNCER_JS] {
            assert!(
                !modules.contains(staff_only),
                "{}: {staff_only} reached a customer page",
                page.name
            );
        }
        assert!(
            js + page.customer_js_allowance <= JS_BUDGET,
            "{}: pos-ui JS {js} + customer allowance {} > {JS_BUDGET}",
            page.name,
            page.customer_js_allowance
        );
        for m in &modules {
            assert!(
                assets::CUSTOMER_MODULES.contains(&m.as_str()),
                "{}: {m} is not precached (CUSTOMER_MODULES)",
                page.name
            );
        }
    }
    // Fonts: only the two variable latin files exist; 85,188 bytes together (9.4, P5).
    let fonts = served(assets::FONT_BODY) + served(assets::FONT_DISPLAY);
    assert_eq!(fonts, 85_188, "unexpected font files");
    let woff2 = UiAssets::iter().filter(|p| p.ends_with(".woff2")).count();
    assert_eq!(woff2, 2, "only the two 9.4 font files ship");
    for icon in assets::PWA_ICONS {
        assert!(served(icon) <= 16_384, "{icon}");
    }
    assert!(served(assets::LOGO_MARK) <= 2_048);
    // Staff and TV pages have no 13.4 budget; keep their layer bounded anyway (includes shared
    // staff-shell sidebar, clock, and view-transition rules consolidated from staff and admin CSS).
    assert!(served(assets::OPS_CSS) <= 27_000, "operational CSS");
    let total: usize = UiAssets::iter().map(|p| served(&p)).sum();
    assert!(total <= 400_000, "pos-ui assets total {total} bytes");
}

/// The measured numbers recorded in docs/impl/ui-contract.md (run with `--nocapture`). It also
/// proves that no CSS or JS file silently falls back to its source bytes at serve time.
#[test]
fn print_budget_report() {
    let raw = |p: &str| UiAssets::get(p).map_or(0, |f| f.data.len());
    let mut lines = vec![format!(
        "CSS customer pages: pos-ui {} served ({} source), allowance {CUSTOMER_CSS_ALLOWANCE}, budget {CSS_BUDGET}",
        customer_css_served(),
        CUSTOMER_CSS.iter().map(|p| raw(p)).sum::<usize>()
    )];
    for p in CUSTOMER_CSS.iter().chain([assets::OPS_CSS].iter()) {
        lines.push(format!("  {p}: {} served, {} source", served(p), raw(p)));
    }
    for page in &CUSTOMER_PAGES {
        let (modules, js) = customer_js(page);
        let source: usize = modules.iter().map(|p| raw(p)).sum();
        lines.push(format!(
            "JS {}: pos-ui {js} served ({source} source), allowance {}, budget {JS_BUDGET}: {}",
            page.name,
            page.customer_js_allowance,
            modules.iter().cloned().collect::<Vec<_>>().join(" ")
        ));
    }
    for p in UiAssets::iter().filter(|p| p.ends_with(".js")) {
        lines.push(format!("  {p}: {} served, {} source", served(&p), raw(&p)));
    }
    let report = lines.join("\n");
    println!("{report}");
    for p in UiAssets::iter().filter(|p| p.ends_with(".css") || p.ends_with(".js")) {
        assert!(
            served(&p) < raw(&p),
            "{p}: the serve-time reducer fell back to the source bytes"
        );
    }
}

/// 9.2: staff, admin and TV-only rules stay out of the CSS every customer page loads.
#[test]
fn customer_css_holds_no_staff_admin_or_tv_rule() {
    for path in CUSTOMER_CSS {
        let css = without_comments(&text(path));
        for marker in [
            "[data-theme=\"dark\"]",
            ".surface-staff",
            ".surface-display",
            ".ticket",
            ".ss-",
            ".ds-",
            ".pinpad",
            ".count-badge",
            ".figure-cash",
            ".figure-kpi",
            ".btn-success",
            ".btn-info",
            ".input-affix",
            ".skel-board",
            // The switch itself is shared (02 C6); its state words and staff refinements are not.
            ".switch-state",
            ".switch-row",
            ".switch-text",
            ".switch-label",
            ".switch-input:disabled",
            "--color-on-switch",
            "kbd",
            ".reduce-motion",
            "@page",
            "--rail-w",
            "--sidebar-w",
            "--fu",
        ] {
            assert!(
                !css.contains(marker),
                "{path} holds {marker} (belongs in ops.css)"
            );
        }
    }
    // tokens.css keeps the 9.1 tiers everyone needs; the 9.1 dark, staff and TV tiers open
    // ops.css verbatim (tokens::tests reassembles 9.1 from both). The additions add no theme.
    let tokens = text(assets::TOKENS_CSS);
    let additions = &tokens[tokens.find("\n/* ======").unwrap()..];
    assert!(
        !without_comments(additions).contains("data-theme"),
        "no dark additions in tokens.css"
    );
    let ops = text(assets::OPS_CSS);
    for needed in [
        "[data-theme=\"dark\"] .banner",
        ".ticket",
        ".ss-layout",
        ".pinpad",
        ".switch-state-on",
        ".surface-display",
        "@page qr",
        "@media (min-width: 1024px)",
    ] {
        assert!(ops.contains(needed), "ops.css lacks {needed}");
    }
}

/// 9.2 motion: transitions animate only opacity and transform, nothing loops forever, durations
/// come from tokens. 9.2 targets: every filled primary is 48 px; steppers keep 8 px gaps.
#[test]
fn css_follows_the_9_2_motion_and_target_rules() {
    for path in UiAssets::iter().filter(|p| p.ends_with(".css")) {
        let css = without_comments(&text(&path));
        assert!(!css.contains("infinite"), "{path}: no infinite animation");
        for decl in css.split(';') {
            let decl = decl.trim();
            let Some(value) = decl.strip_prefix("transition:") else {
                continue;
            };
            for part in value.split(',') {
                let property = part.split_whitespace().next().unwrap_or_default();
                assert!(
                    matches!(property, "transform" | "opacity"),
                    "{path}: transition of {property}"
                );
                assert!(
                    part.contains("var(--motion-") && part.contains("var(--ease-standard)"),
                    "{path}: transition {part} uses token durations and --ease-standard"
                );
            }
        }
    }
    let components = without_comments(&text(assets::COMPONENTS_CSS));
    assert!(components.contains(".btn-primary,\n.btn-lg {\n  min-height: var(--target-primary);"));
    assert!(components.contains(
        ".stepper {\n  display: inline-flex;\n  align-items: center;\n  gap: var(--target-gap);"
    ));
    assert!(components.contains(".qr-figure-code img {\n  width: 256px;"));
    // 10.1 C4: the QRIS figure's 12 px white padding shrinks to 0 before the code does, so the
    // image keeps 256 px in any container from 258 px up (Chrome QA in docs/impl/ui-contract.md).
    assert!(components.contains(
        ".qr-figure-image {\n  padding-inline: clamp(0px, calc((100% - 258px) / 2), var(--space-md));"
    ));
    let served = String::from_utf8(
        assets::served_body(
            assets::COMPONENTS_CSS,
            text(assets::COMPONENTS_CSS).as_bytes(),
        )
        .into_owned(),
    )
    .unwrap();
    assert!(
        served.contains("calc((100% - 258px) / 2)"),
        "the reducer keeps the spaces calc needs"
    );
}

#[test]
fn javascript_follows_the_csp_and_dom_rules() {
    // Patterns the CI grep bans in assets (06 SEC-53); listed here as data, never executed.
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
    ];
    let mut checked = 0;
    for path in UiAssets::iter().filter(|p| p.ends_with(".js")) {
        let src = text(&path);
        for word in banned {
            assert!(!src.contains(word), "{path} contains {word}");
        }
        assert!(
            !src.contains("createPolicy") || path == "js/sw-register.js",
            "{path}: only sw-register.js may create a Trusted Types policy"
        );
        for target in imports_of(&path) {
            assert!(
                UiAssets::get(&target).is_some(),
                "{path} imports missing {target}"
            );
        }
        checked += 1;
    }
    assert!(
        checked >= 15,
        "expected the 9.7 modules plus ui.js, ops.js and announcer.js, found {checked}"
    );
}

/// 0.4 item 14: ES modules import only relative specifiers, never absolute or bare ones, and
/// CSS `url()` stays relative, so everything inherits the versioned path (9.8).
#[test]
fn no_absolute_specifiers_or_urls() {
    for path in UiAssets::iter().filter(|p| p.ends_with(".js") || p.ends_with(".css")) {
        let src = text(&path);
        for bad in [
            "from \"/",
            "from '/",
            "import(\"/",
            "import('/",
            "import \"/",
            "url(\"/",
            "url('/",
            "url(/",
        ] {
            assert!(!src.contains(bad), "{path}: {bad}");
        }
    }
}

#[test]
fn every_text_asset_follows_the_copy_rules() {
    for path in UiAssets::iter().filter(|p| {
        [".js", ".css", ".svg", ".md", ".txt"]
            .iter()
            .any(|e| p.ends_with(e))
    }) {
        let src = text(&path);
        assert!(!src.contains('\u{2014}'), "{path}: em dash");
        assert!(!src.contains('\u{2013}'), "{path}: en dash");
    }
}

/// Strips `/* ... */` comments.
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

#[test]
fn component_css_uses_tokens_only() {
    for path in [
        "css/fonts.css",
        "css/base.css",
        "css/components.css",
        "css/ops.css",
        "css/styleguide.css",
    ] {
        let css = without_comments(&text(path));
        let bytes = css.as_bytes();
        for (i, _) in css.match_indices('#') {
            let hex = bytes[i + 1..]
                .iter()
                .take_while(|b| b.is_ascii_hexdigit())
                .count();
            assert!(
                !(hex == 3 || hex == 6 || hex == 8),
                "{path}: raw color near byte {i}"
            );
        }
        assert!(!css.contains("@import"), "{path}: no runtime @import");
        assert!(
            !css.contains("url(http") && !css.contains("url(\"http"),
            "{path}: no third-party URL"
        );
        assert!(!css.contains("100vh"), "{path}: use 100dvh (DESIGN 4.2)");
    }
    let fonts = text(assets::FONTS_CSS);
    assert_eq!(fonts.matches("@font-face").count(), 2);
    assert_eq!(fonts.matches("font-display: swap").count(), 2);
    assert_eq!(fonts.matches("font-weight: 100 900;").count(), 2);
    assert!(fonts.contains(&format!("url(\"../{}\")", assets::FONT_BODY)));
    assert!(fonts.contains(&format!("url(\"../{}\")", assets::FONT_DISPLAY)));
    let base = text(assets::BASE_CSS);
    assert!(base.contains("prefers-reduced-motion: reduce"));
    assert!(base.contains(":focus-visible"));
    assert!(base.contains("font-variant-numeric: tabular-nums"));
    assert!(base.contains("min-height: 100dvh"));
    assert!(base.contains("[hidden]") && base.contains(".sr-only") && base.contains(".skip-link"));
    assert!(
        base.contains(".paper-58") && base.contains(".paper-80") && base.contains("@media print")
    );
}

#[test]
fn javascript_copy_matches_the_rust_copy() {
    let sse = text("js/sse.js");
    assert!(sse.contains(copy::RECONNECTING_BANNER));
    assert!(sse.contains("Menyambungkan ulang. Data terakhir pukul"));
    assert!(sse.contains("\"pm:auth\"") && sse.contains("\"pm:unlocked\""));
    assert!(sse.contains("server_time_ms"), "6.5 rule 6: the TV clock");
    let shell = text("js/staff-shell.js");
    for s in [
        copy::RECONNECTED,
        copy::CONNECTED,
        copy::CONNECTING,
        copy::DISCONNECTED,
        copy::CONNECTION_LOST,
        copy::UNLOCKED,
        copy::LOCK_PIN_FORMAT,
        copy::PIN_FORMAT,
        copy::PIN_MISMATCH,
        copy::PIN_CHANGED,
        copy::PREFS_SAVED,
        copy::SOUND_UNSUPPORTED,
    ] {
        assert!(shell.contains(s), "staff-shell.js lacks {s:?}");
    }
    assert!(
        shell.contains("\"pm_staff_prefs\"") && shell.contains("/api/staff/me/pin"),
        "8.F device preference key and the 5.4 PIN route"
    );
    let audio = text("js/audio.js");
    for f in [
        "659.26", "783.99", "1046.5", "1174.66", "1318.51", "1567.98",
    ] {
        assert!(audio.contains(f), "04 5.2 frequency {f}");
    }
    let announcer = text(assets::ANNOUNCER_JS);
    assert!(
        announcer.contains("rate = 0.95"),
        "BUILD_SPEC 11.5 utterance rate"
    );
    assert!(announcer.contains("pesanan siap diambil."));
    assert!(announcer.contains("tvCall.code"), "5.2 TvCall key");
    let api = text("js/api.js");
    assert!(api.contains("pm_intent_${intent}"), "8.F intent key name");
    assert!(api.contains("background === true") && api.contains("\"X-PM-Background\""));
}

/// UI-04 (5.8, D-74): no JavaScript file repeats a catalogue message (the lock and session texts
/// reach `staff-shell.js` through the markup, `layout::session_dialogs_render_the_pos_core_texts`).
/// The only copies are api.js's fallbacks for answers without a server body (deviation D19), and
/// those must equal pos-core's text, so a catalogue change cannot drift there unnoticed.
#[test]
fn javascript_repeats_no_catalogue_message() {
    use pos_core::ErrorCode;
    use pos_core::error::ErrorSurface;
    let api = text("js/api.js");
    let fallback_of = |key: &str| -> String {
        let start = api
            .find(&format!("  {key}: \""))
            .unwrap_or_else(|| panic!("api.js ERROR_COPY.{key}"))
            + key.len()
            + 5;
        let end = start + api[start..].find("\",\n").unwrap();
        api[start..end].to_owned()
    };
    let mirrored = [
        (ErrorCode::RateLimited, "RATE_LIMITED"),
        (ErrorCode::ServiceBusy, "SERVICE_BUSY"),
        (ErrorCode::Internal, "INTERNAL"),
    ];
    for (code, key) in mirrored {
        assert_eq!(
            fallback_of(key),
            code.fallback_message(ErrorSurface::Customer),
            "api.js {key} mirrors pos-core"
        );
    }
    let mut checked = 0;
    for path in UiAssets::iter().filter(|p| p.ends_with(".js")) {
        let src = text(&path);
        for code in ErrorCode::ALL {
            for surface in [ErrorSurface::Customer, ErrorSurface::Staff] {
                for message in [code.message(surface), code.fallback_message(surface)] {
                    let allowed = path == "js/api.js" && mirrored.iter().any(|(c, _)| *c == code);
                    assert!(
                        allowed || !src.contains(message),
                        "{path} repeats the 5.8 text of {code}"
                    );
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 0);
    // The pm:auth codes are exactly pos-core's 401 session codes (no invented SESSION_REVOKED).
    let line = api
        .lines()
        .find(|l| l.starts_with("const AUTH_CODES"))
        .expect("AUTH_CODES");
    let named: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
    assert_eq!(
        named,
        [
            ErrorCode::Unauthenticated.as_str(),
            ErrorCode::SessionLocked.as_str(),
            ErrorCode::SessionExpired.as_str()
        ]
    );
    for code in named {
        assert!(
            ErrorCode::ALL
                .iter()
                .any(|c| c.as_str() == code && c.status().as_u16() == 401),
            "{code} is a 401 code of pos-core"
        );
    }
}

/// 9.7 test-vectors.json: the vectors JS and Rust share agree with pos-core where pos-core owns
/// the rule (3.5 bill codes, 3.6 admin parsers, 3.7 business dates) and with pos-ui's own
/// formatters otherwise.
#[test]
fn shared_vectors_agree_with_pos_core() {
    let vectors: serde_json::Value =
        serde_json::from_str(include_str!("../assets/js/test-vectors.json")).unwrap();
    for case in vectors["business_date"].as_array().unwrap() {
        let ms = case[0].as_i64().unwrap();
        let offset = i32::try_from(case[1].as_i64().unwrap()).unwrap();
        assert_eq!(
            pos_core::time::business_date(ms, offset).unwrap(),
            case[2].as_str().unwrap(),
            "business_date({ms}, {offset})"
        );
    }
    for case in vectors["long_date"].as_array().unwrap() {
        let ms = case[0].as_i64().unwrap();
        let offset = i32::try_from(case[1].as_i64().unwrap()).unwrap();
        assert_eq!(
            crate::format::long_date(ms, offset),
            case[2].as_str().unwrap()
        );
    }
    // 3.5 binding vectors against pos_core::codes::normalize_bill_code (the server rule).
    for case in vectors["bill_code"].as_array().unwrap() {
        let input = case[0].as_str().unwrap();
        let expected = case[1].as_str();
        let got = pos_core::codes::normalize_bill_code(input).ok();
        assert_eq!(
            got.as_deref(),
            expected,
            "normalize_bill_code({input:?}), 3.5 says {expected:?}"
        );
    }
    // 3.6 admin parsers: format.js follows the same vectors (tests-js/format.test.mjs).
    for case in vectors["parse_rupiah"].as_array().unwrap() {
        let input = case[0].as_str().unwrap();
        assert_eq!(
            pos_core::money::parse_rupiah_input(input).ok(),
            case[1].as_i64(),
            "parse_rupiah_input({input:?})"
        );
    }
    for case in vectors["parse_percent"].as_array().unwrap() {
        let input = case[0].as_str().unwrap();
        assert_eq!(
            pos_core::money::parse_percent_bp(input).ok(),
            case[1].as_i64(),
            "parse_percent_bp({input:?})"
        );
    }
}
