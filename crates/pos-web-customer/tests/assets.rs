#![cfg(test)]
//! Static checks of the customer assets and sources: the ui contract 13 budgets measured on the
//! served bytes (`pos_ui::assets::served_len`), the CUSTOMER_PAGES module lists, relative module
//! imports only (BUILD_SPEC 0.4 item 14), the 06 SEC-53 sink ban, the 0.3 dash rule and the
//! DoD greps (no placeholders, no inline styles, no raw markup escape hatch, no SQL here).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use pos_ui::assets::served_len;
use pos_web_customer::CustomerAssets;

/// One customer page: its entry module, the ui contract 13 allowance for the closure of its own
/// modules (served bytes) and the pos-ui modules it may import (pos-ui `CUSTOMER_PAGES`).
struct Page {
    entry: &'static str,
    allowance: usize,
    ui: &'static [&'static str],
}

const MENU_UI: &[&str] = &[
    "api",
    "sse",
    "store",
    "format",
    "timeclock",
    "toast",
    "dom",
    "ui",
];
const ORDER_UI: &[&str] = &[
    "api",
    "sse",
    "store",
    "format",
    "timeclock",
    "toast",
    "dom",
    "ui",
    "audio",
    "wakelock",
];

const PAGES: [Page; 5] = [
    // BUILD_SPEC 20 OA-09 (c): menu 25,000 and order 19,000 (pos-ui `CUSTOMER_PAGES` agrees);
    // every page still fits the 13.4 `JS_BUDGET` of 60,000 bytes.
    Page {
        entry: "js/menu.js",
        allowance: 25_000,
        ui: MENU_UI,
    },
    Page {
        entry: "js/order.js",
        allowance: 19_000,
        ui: ORDER_UI,
    },
    Page {
        entry: "js/receipt.js",
        allowance: 24_000,
        ui: &["format", "dom", "store"],
    },
    Page {
        entry: "js/history.js",
        allowance: 24_000,
        ui: &["api", "store", "format", "dom", "ui", "toast"],
    },
    Page {
        entry: "js/offline.js",
        allowance: 24_000,
        ui: &["store", "format", "dom"],
    },
];

/// `customer.css` allowance (served bytes, ui contract 13).
const CSS_ALLOWANCE: usize = 6_000;

fn text(path: &str) -> String {
    let file = CustomerAssets::get(path).unwrap_or_else(|| panic!("{path} is embedded"));
    String::from_utf8(file.data.to_vec()).unwrap()
}

/// A module's imports: `Own("js/cart.js")` for this crate's modules, `Ui("dom")` for pos-ui's.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Import {
    Own(String),
    Ui(String),
}

fn imports_of(path: &str) -> Vec<Import> {
    text(path)
        .lines()
        .map(str::trim_start)
        .filter(|l| l.starts_with("import ") || l.starts_with("export ") && l.contains(" from "))
        .map(|line| {
            let spec = line
                .rsplit(" from ")
                .next()
                .unwrap_or(&line["import ".len()..])
                .trim_end()
                .trim_end_matches(';')
                .trim_matches('"');
            if let Some(ui) = spec.strip_prefix("../../ui/js/") {
                Import::Ui(ui.trim_end_matches(".js").to_owned())
            } else if let Some(own) = spec.strip_prefix("./") {
                Import::Own(format!("js/{own}"))
            } else {
                panic!("{path}: module imports must be relative (0.4 item 14): {line}");
            }
        })
        .collect()
}

/// Own modules (entry included) and pos-ui modules reached from an entry module.
fn closure(entry: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut own = BTreeSet::new();
    let mut ui = BTreeSet::new();
    let mut todo = vec![entry.to_owned()];
    while let Some(m) = todo.pop() {
        if !own.insert(m.clone()) {
            continue;
        }
        for i in imports_of(&m) {
            match i {
                Import::Own(p) => todo.push(p),
                Import::Ui(p) => {
                    ui.insert(p);
                }
            }
        }
    }
    (own, ui)
}

#[test]
fn customer_css_fits_its_allowance_and_is_reduced() {
    let served = served_len::<CustomerAssets>("customer.css").unwrap();
    let source = text("customer.css").len();
    println!("customer.css: {served} served, {source} source (allowance {CSS_ALLOWANCE})");
    assert!(
        served <= CSS_ALLOWANCE,
        "customer.css {served} > {CSS_ALLOWANCE}"
    );
    assert!(
        served < source,
        "the CSS reducer handled customer.css (no fallback)"
    );
}

#[test]
fn each_page_closure_fits_the_13_4_allowance() {
    let mut reached = BTreeSet::new();
    for page in &PAGES {
        let (own, ui) = closure(page.entry);
        let bytes: usize = own
            .iter()
            .map(|m| served_len::<CustomerAssets>(m).unwrap_or_else(|| panic!("{m} exists")))
            .sum();
        println!(
            "{}: {bytes} served bytes over {own:?}; pos-ui {ui:?}",
            page.entry
        );
        assert!(
            bytes <= page.allowance,
            "{}: {bytes} > {}",
            page.entry,
            page.allowance
        );
        for m in &ui {
            assert!(
                page.ui.contains(&m.as_str()),
                "{}: pos-ui {m}.js is not in its CUSTOMER_PAGES list",
                page.entry
            );
        }
        reached.extend(own);
    }
    let files: BTreeSet<String> = CustomerAssets::iter()
        .map(|p| p.to_string())
        .filter(|p| p.ends_with(".js"))
        .collect();
    assert_eq!(
        files, reached,
        "every module belongs to a page and every import exists"
    );
}

#[test]
fn every_script_is_reduced_without_fallback() {
    for path in CustomerAssets::iter().filter(|p| p.ends_with(".js")) {
        let served = served_len::<CustomerAssets>(&path).unwrap();
        assert!(
            served < text(&path).len(),
            "{path} fell back to its source bytes"
        );
    }
}

#[test]
fn scripts_use_no_html_sinks() {
    let banned = [
        "innerHTML",
        "outerHTML",
        "insertAdjacentHTML",
        "document.write",
        "eval(",
        "new Function",
        "javascript:",
        "setAttribute(\"style\"",
        ".style.",
        "localStorage.",
        "console.",
    ];
    for path in CustomerAssets::iter().filter(|p| p.ends_with(".js")) {
        let body = text(&path);
        for b in banned {
            assert!(!body.contains(b), "{path} uses {b} (06 SEC-53, 02 4.5)");
        }
    }
}

fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files_under(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[test]
fn sources_and_assets_pass_the_dod_greps() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    files_under(&root.join("src"), &mut files);
    files_under(&root.join("assets"), &mut files);
    files_under(&root.join("examples"), &mut files);
    assert!(files.len() > 20, "found the crate files");
    // maud's raw-markup type, spelled at run time so this file never matches the 0.4 item 10
    // grep (`rg 'PreEsc...' crates/` may find only pos-ui's icons.rs and layout.rs).
    let raw_markup = ["Pre", "Escaped"].concat();
    for path in files {
        let body = std::fs::read_to_string(&path).unwrap();
        let name = path.display().to_string();
        assert!(
            !body.contains('\u{2014}') && !body.contains('\u{2013}'),
            "{name}: em or en dash (0.3)"
        );
        if name.ends_with(".rs") {
            assert!(!body.contains("style="), "{name}: inline style attribute");
            assert!(
                !body.contains(&raw_markup),
                "{name}: raw markup outside pos-ui"
            );
            assert!(!body.contains("sqlx"), "{name}: SQL belongs in pos-core");
        }
    }
}

/// The DoD item 6 markers and one more, checked in every file of the crate. Each is built from two
/// pieces so this file, which the check also reads, never spells one (pos-ui `asset_checks.rs`
/// and the pos-web-staff asset test spell their banned words the same way).
const PLACEHOLDERS: [&str; 7] = [
    concat!("to", "do!"),
    concat!("unimple", "mented!"),
    concat!("db", "g!"),
    concat!("pend", "ing:"),
    concat!("TO", "DO"),
    concat!("FIX", "ME"),
    concat!("XX", "X:"),
];

#[test]
fn no_file_in_the_crate_holds_a_placeholder() {
    // The workspace form of DoD item 6 greps all of `crates/`, so tests, tests-js, examples and
    // the manifest count here, not only the src and assets that BUILD_SPEC 0.4 item 6 names.
    // `rg` skips hidden entries and, outside a git checkout, reads every other file.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    files_under(root, &mut files);
    files.retain(|path| {
        !path
            .strip_prefix(root)
            .unwrap()
            .components()
            .any(|part| part.as_os_str().to_string_lossy().starts_with('.'))
    });
    assert!(
        files.iter().any(|path| path.ends_with("tests/assets.rs")),
        "the walk reaches the test sources"
    );
    for path in files {
        let bytes = std::fs::read(&path).unwrap();
        let body = String::from_utf8_lossy(&bytes);
        let name = path.display().to_string();
        for p in PLACEHOLDERS {
            assert!(!body.contains(p), "{name}: placeholder {p} (0.4 item 6)");
        }
    }
}
