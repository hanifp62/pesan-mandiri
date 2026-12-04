#![cfg(test)]
//! Log lines (BUILD_SPEC 2.12, 06 SEC-77, verifier findings VC-02 and RT-04): once pos-core
//! resolves who a request concerns it records the internal `staff_id` and `outlet_id` on the
//! request span (`http::log_identity`); a public request names only its outlet; a request
//! that names nobody records nothing; and every log call of pos-core names its event.
//!
//! The identity is read through `http::logged_identity` (what `log_identity` was given on this
//! thread): `tracing` does not export the type a subscriber returns for `Span::current()`.

use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use axum::Router;
use axum::http::{Method, StatusCode};
use axum::response::IntoResponse;
use axum::routing::get;
use tower::ServiceExt as _;

use super::*;
use crate::api::LoginRequest;
use crate::auth::{OwnerOnly, RequireRole};
use crate::domain::{OutletId, StaffId};
use crate::http::logged_identity;
use crate::payments::GatewayError;
use crate::services::{admin_tables, auth, menu_query, ordering, payments, tv};
use crate::testing::{CASHIER_PIN, TestApp};

/// What `http::log_identity` recorded while `fut` ran, oldest first.
pub(super) async fn identity_of<T>(
    fut: impl Future<Output = T>,
) -> (T, Vec<(OutletId, Option<StaffId>)>) {
    logged_identity::take();
    let out = fut.await;
    (out, logged_identity::take())
}

/// The span fields those records leave: a later record overwrites an earlier one, and a
/// record without a staff member keeps the staff id already there.
pub(super) fn span_identity(
    seen: &[(OutletId, Option<StaffId>)],
) -> (Option<OutletId>, Option<StaffId>) {
    let outlet = seen.last().map(|(outlet, _)| outlet.clone());
    let staff = seen.iter().rev().find_map(|(_, staff)| staff.clone());
    (outlet, staff)
}

/// One event: its level and its fields (`message` and `event` among them; a `&str` value
/// without quotes).
#[derive(Debug, Clone)]
struct Line {
    level: tracing::Level,
    fields: std::collections::BTreeMap<String, String>,
}

/// The events of this thread.
#[derive(Clone, Default)]
struct EventLog(Arc<Mutex<Vec<Line>>>);

impl EventLog {
    /// Installs a fresh capture as this thread's default subscriber until the guard drops.
    fn install() -> (Self, (tracing::Dispatch, tracing::subscriber::DefaultGuard)) {
        let log = Self::default();
        let second = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
        let guard = tracing::subscriber::set_default(log.clone());
        // Force multi-dispatcher interest so parallel test threads cannot cache callsites as disabled.
        tracing::callsite::rebuild_interest_cache();
        (log, (second, guard))
    }

    fn lines(&self) -> MutexGuard<'_, Vec<Line>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The last event named `event`.
    fn last(&self, event: &str) -> Line {
        let lines = self.lines();
        lines
            .iter()
            .rev()
            .find(|l| l.fields.get("event").map(String::as_str) == Some(event))
            .cloned()
            .unwrap_or_else(|| panic!("no `{event}` line in {:#?}", *lines))
    }
}

struct Visitor<'a>(&'a mut std::collections::BTreeMap<String, String>);

impl tracing::field::Visit for Visitor<'_> {
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        self.0.insert(field.name().to_owned(), value.to_owned());
    }

    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        self.0.insert(field.name().to_owned(), format!("{value:?}"));
    }
}

impl tracing::Subscriber for EventLog {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let mut fields = std::collections::BTreeMap::new();
        event.record(&mut Visitor(&mut fields));
        self.lines().push(Line {
            level: *event.metadata().level(),
            fields,
        });
    }

    fn enter(&self, _: &tracing::span::Id) {}

    fn exit(&self, _: &tracing::span::Id) {}
}

async fn probe(_: StaffSession) -> StatusCode {
    StatusCode::NO_CONTENT
}

async fn owner_probe(_: RequireRole<OwnerOnly>) -> StatusCode {
    StatusCode::NO_CONTENT
}

#[tokio::test]
async fn a_staff_request_records_its_staff_and_outlet() {
    let (log, _guard) = EventLog::install();
    let app = TestApp::new().await;
    let outlet = app.outlet().await;
    let router = Router::new()
        .route("/api/staff/probe", get(probe).post(probe))
        .route("/api/admin/probe", get(owner_probe))
        .with_state(app.state.clone());
    let send = |req: axum::http::Request<axum::body::Body>| {
        let router = router.clone();
        async move { router.oneshot(req).await.unwrap().status() }
    };

    let owner = app.login(Role::Owner).await;
    let req = TestApp::with_session(app.get("/api/staff/probe"), &owner);
    let (status, seen) = identity_of(send(req)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        seen,
        vec![(outlet.id.clone(), Some(owner.staff_id.clone()))]
    );

    // a role rejection names its event, and its lines name the staff member it refused
    let kitchen = app.login(Role::Kitchen).await;
    let req = TestApp::with_session(app.get("/api/admin/probe"), &kitchen);
    let (status, seen) = identity_of(send(req)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        seen,
        vec![(outlet.id.clone(), Some(kitchen.staff_id.clone()))]
    );
    let rejected = log.last("role_rejected");
    assert_eq!(rejected.level, tracing::Level::INFO);
    assert_eq!(rejected.fields["role"], "kitchen");

    // so do the lines of a CSRF rejection, recorded before the token check
    let mut forged = TestApp::with_session(app.get("/api/staff/probe"), &owner);
    *forged.method_mut() = Method::POST;
    forged.headers_mut().remove("x-csrf-token");
    let (status, seen) = identity_of(send(forged)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        seen,
        vec![(outlet.id.clone(), Some(owner.staff_id.clone()))]
    );
    log.last("csrf_rejected");

    // a session past its absolute expiry still names whose it was
    app.advance(crate::domain::limits::SESSION_ABSOLUTE_MS + 1);
    let req = TestApp::with_session(app.get("/api/staff/probe"), &owner);
    let (status, seen) = identity_of(send(req)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        seen,
        vec![(outlet.id.clone(), Some(owner.staff_id.clone()))]
    );

    // without a session, or with an unknown token, nobody is named
    for req in [
        app.get("/api/staff/probe"),
        TestApp::with_session(
            app.get("/api/staff/probe"),
            &crate::testing::TestSession {
                cookie: format!("{}=unknown", app.state.config.session_cookie_name()),
                ..owner.clone()
            },
        ),
    ] {
        let (status, seen) = identity_of(send(req)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(seen, vec![]);
    }
}

#[tokio::test]
async fn a_public_request_records_only_its_outlet() {
    let app = TestApp::new().await;
    let s = &app.state;
    let outlet = app.outlet().await;
    let only_outlet = |what: &str, seen: &[(OutletId, Option<StaffId>)]| {
        assert_eq!(
            span_identity(seen),
            (Some(outlet.id.clone()), None),
            "{what}: {seen:?}"
        );
    };

    let (menu, seen) = identity_of(menu_query::menu_for_outlet(s, app.outlet_slug())).await;
    menu.unwrap();
    only_outlet("menu by slug", &seen);

    let table_token = app.table_token(1).await;
    let (menu, seen) = identity_of(menu_query::menu_for_table(s, &table_token)).await;
    menu.unwrap();
    only_outlet("menu by table token", &seen);

    let (snapshot, seen) = identity_of(tv::tv_snapshot(s, app.outlet_slug())).await;
    snapshot.unwrap();
    only_outlet("tv snapshot", &seen);

    let air = app.item_id("Air Mineral").await;
    let req = order_req(
        table(&app, 2).await,
        ServiceMode::DineIn,
        PaymentMethod::Qris,
        vec![line(&air, 1, vec![])],
        4_000,
    );
    let key = idem();
    let (created, seen) = identity_of(ordering::place_order(s, req, fresh_ctx(), &key)).await;
    let created = fresh(created.unwrap());
    only_outlet("order from a table", &seen);

    let (snapshot, seen) = identity_of(ordering::order_snapshot(s, &created.public_token)).await;
    snapshot.unwrap();
    only_outlet("order by token", &seen);

    let (settled, seen) = identity_of(payments::demo_settle(s, &created.public_token)).await;
    settled.unwrap();
    only_outlet("demo settlement", &seen);

    // the outlet of a rotated table QR, for its 410 page
    let owner = who(&app, Role::Owner).await;
    let table_id = repo::tables::get_by_token(s.db.read(), &table_token)
        .await
        .unwrap()
        .unwrap()
        .id;
    admin_tables::regenerate_table_token(s, &owner, &table_id)
        .await
        .unwrap();
    let (revoked, seen) = identity_of(menu_query::menu_for_table(s, &table_token)).await;
    assert_eq!(code(revoked), ErrorCode::TableQrRevoked);
    only_outlet("menu by a rotated table token", &seen);
    let (brief, seen) = identity_of(menu_query::revoked_table_outlet(s, &table_token)).await;
    assert_eq!(brief.unwrap().id, outlet.id);
    only_outlet("410 page of a rotated table token", &seen);

    // unknown slugs and tokens name no outlet
    let (missing, seen) = identity_of(menu_query::menu_for_outlet(s, "tidak-ada")).await;
    assert_eq!(code(missing), ErrorCode::OutletNotFound);
    assert_eq!(seen, vec![], "unknown slug");
    let (missing, seen) = identity_of(ordering::order_snapshot(s, "AAAAAAAAAAAAAAAAAAAAAA")).await;
    assert_eq!(code(missing), ErrorCode::OrderNotFound);
    assert_eq!(seen, vec![], "unknown order token");
    let (missing, seen) = identity_of(menu_query::menu_for_table(s, "AAAAAAAAAAAAAAAA")).await;
    assert_eq!(code(missing), ErrorCode::TableQrInvalid);
    assert_eq!(seen, vec![], "unknown table token");
}

#[tokio::test]
async fn a_staff_login_names_the_staff_only_once_the_pin_verified() {
    let app = TestApp::new().await;
    let s = &app.state;
    let outlet = app.outlet().await;
    let cashier = app.staff_id(Role::Cashier).await;
    let login = |pin: &str, outlet_slug: Option<String>| LoginRequest {
        staff_code: "kasir".into(),
        pin: pin.into(),
        outlet_slug,
    };
    let slug = Some(app.outlet_slug().to_owned());

    // the login page of the only active outlet names it
    let (page, seen) = identity_of(auth::login_page_data(s, None)).await;
    assert_eq!(page.unwrap().outlet.map(|o| o.id), Some(outlet.id.clone()));
    assert_eq!(span_identity(&seen), (Some(outlet.id.clone()), None));

    let (failed, seen) =
        identity_of(auth::login(s, login("999999", slug.clone()), staff_ctx())).await;
    assert_eq!(code(failed), ErrorCode::PinInvalid);
    assert_eq!(
        span_identity(&seen),
        (Some(outlet.id.clone()), None),
        "a wrong PIN names nobody"
    );

    // the only active outlet, chosen without a slug, is named as well
    let (ok, seen) = identity_of(auth::login(s, login(CASHIER_PIN, None), staff_ctx())).await;
    ok.unwrap();
    assert_eq!(
        span_identity(&seen),
        (Some(outlet.id.clone()), Some(cashier))
    );
}

#[tokio::test]
async fn error_responses_name_their_event() {
    let (log, _guard) = EventLog::install();
    for (error, event, level) in [
        (
            AppError::internal("broken invariant"),
            "request_failed",
            tracing::Level::ERROR,
        ),
        (
            AppError::Db(sqlx::Error::RowNotFound),
            "request_failed",
            tracing::Level::ERROR,
        ),
        (
            AppError::Db(sqlx::Error::PoolTimedOut),
            "database_busy",
            tracing::Level::WARN,
        ),
        (
            AppError::Gateway(GatewayError::Timeout),
            "payment_gateway_error",
            tracing::Level::WARN,
        ),
    ] {
        let status = error.error_code().status();
        let res = error.into_response();
        assert_eq!(res.status(), status);
        let line = log.last(event);
        assert_eq!(line.level, level, "{event}");
        assert!(line.fields.contains_key("code"), "{line:?}");
    }
    // F-CR-06 (2.12, 06 SEC-77): a gateway rejection logs the status class and `status_code`,
    // never the gateway's `status_message`
    let _ = AppError::Gateway(GatewayError::Rejected {
        status_code: "412".to_owned(),
        message: "Transaksi untuk Budi ditolak".to_owned(),
    })
    .into_response();
    let line = log.last("payment_gateway_error");
    let logged = line.fields.get("error").cloned().unwrap_or_default();
    assert_eq!(
        logged, "payment gateway: gateway rejected: 4xx 412",
        "{line:?}"
    );
    assert!(
        line.fields.values().all(|v| !v.contains("Budi")),
        "{line:?}"
    );
    // a client error writes no line
    let before = log.lines().len();
    let _ = AppError::coded(ErrorCode::OrderNotFound).into_response();
    assert_eq!(log.lines().len(), before);
}

/// A mask of Rust source: comments blanked and the contents of string and char literals
/// replaced by `_`, one char for one char and line breaks kept, so brackets match naively and
/// a position maps back to the source.
fn mask(src: &[char]) -> Vec<char> {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    let blank = |c: char| if c == '\n' { '\n' } else { ' ' };
    let mut out = Vec::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        let c = src[i];
        let next = src.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            while i < src.len() && src[i] != '\n' {
                out.push(' ');
                i += 1;
            }
        } else if c == '/' && next == Some('*') {
            let mut depth = 0;
            while i < src.len() {
                if src[i] == '/' && src.get(i + 1) == Some(&'*') {
                    depth += 1;
                    out.extend([' ', ' ']);
                    i += 2;
                } else if src[i] == '*' && src.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    out.extend([' ', ' ']);
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    out.push(blank(src[i]));
                    i += 1;
                }
            }
        } else if c == 'r'
            && (i == 0 || !ident(src[i - 1]) || src[i - 1] == 'b')
            && matches!(next, Some('"' | '#'))
            && src[i + 1..].iter().find(|c| **c != '#') == Some(&'"')
        {
            let hashes = src[i + 1..].iter().take_while(|c| **c == '#').count();
            out.extend(&src[i..i + 2 + hashes]);
            i += 2 + hashes;
            while i < src.len() {
                let closes = src[i] == '"'
                    && src[i + 1..]
                        .iter()
                        .take(hashes)
                        .filter(|c| **c == '#')
                        .count()
                        == hashes;
                if closes {
                    out.extend(&src[i..i + 1 + hashes]);
                    i += 1 + hashes;
                    break;
                }
                out.push(if src[i] == '\n' { '\n' } else { '_' });
                i += 1;
            }
        } else if c == '"' {
            out.push('"');
            i += 1;
            while i < src.len() && src[i] != '"' {
                if src[i] == '\\' {
                    out.push('_');
                    i += 1;
                }
                if i < src.len() {
                    out.push(if src[i] == '\n' { '\n' } else { '_' });
                    i += 1;
                }
            }
            out.push('"');
            i += 1;
        } else if c == '\'' && next == Some('\\') {
            let end = src[i + 3..]
                .iter()
                .position(|c| *c == '\'')
                .map_or(src.len(), |p| i + 3 + p + 1);
            out.push('\'');
            out.extend(std::iter::repeat_n('_', end - i - 2));
            out.push('\'');
            i = end;
        } else if c == '\'' && src.get(i + 2) == Some(&'\'') {
            out.extend(['\'', '_', '\'']);
            i += 3;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

fn find(hay: &[char], needle: &str, from: usize) -> Option<usize> {
    let needle: Vec<char> = needle.chars().collect();
    hay.get(from..)?
        .windows(needle.len())
        .position(|w| w == needle.as_slice())
        .map(|p| p + from)
}

/// The index of the bracket that closes the `(` or `{` at `open`.
fn closing(code: &[char], open: usize) -> usize {
    let (o, c) = (code[open], if code[open] == '(' { ')' } else { '}' });
    let mut depth = 0;
    for (i, ch) in code.iter().enumerate().skip(open) {
        if *ch == o {
            depth += 1;
        } else if *ch == c {
            depth -= 1;
            if depth == 0 {
                return i;
            }
        }
    }
    code.len() - 1
}

/// Blanks every `#[cfg(test)]` item of a masked file (a `mod x;` line or a braced item).
fn blank_test_items(code: &mut [char]) {
    let mut from = 0;
    while let Some(at) = find(code, "#[cfg(test)]", from) {
        let end = match (find(code, ";", at), find(code, "{", at)) {
            (Some(semi), Some(brace)) if semi < brace => semi + 1,
            (_, Some(brace)) => closing(code, brace) + 1,
            (Some(semi), None) => semi + 1,
            (None, None) => code.len(),
        };
        for c in &mut code[at..end] {
            if *c != '\n' {
                *c = ' ';
            }
        }
        from = end;
    }
}

/// The literal of an `event = "..."` field between the brackets at `open` and `close`.
fn event_name(src: &[char], code: &[char], open: usize, close: usize) -> Option<String> {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    let mut from = open;
    while let Some(at) = find(code, "event", from).filter(|at| *at < close) {
        from = at + 1;
        if ident(code[at - 1]) || code.get(at + 5).copied().is_some_and(ident) {
            continue;
        }
        let mut i = at + 5;
        while code[i].is_whitespace() {
            i += 1;
        }
        if code[i] != '=' || code[i + 1] == '=' {
            continue;
        }
        i += 1;
        while code[i].is_whitespace() {
            i += 1;
        }
        if code[i] != '"' {
            return None;
        }
        let end = i + 1 + src[i + 1..].iter().position(|c| *c == '"')?;
        return Some(src[i + 1..end].iter().collect());
    }
    None
}

/// `tracing::<macro>!(..)` calls of one file outside its tests, as (line, event name).
fn log_calls(src: &str) -> Vec<(usize, Option<String>)> {
    let src: Vec<char> = src.chars().collect();
    let mut code = mask(&src);
    if find(&code, "#![cfg(test)]", 0).is_some() {
        return Vec::new();
    }
    blank_test_items(&mut code);
    let mut calls = Vec::new();
    for name in ["trace", "debug", "info", "warn", "error", "event"] {
        let needle = format!("tracing::{name}!");
        let mut from = 0;
        while let Some(at) = find(&code, &needle, from) {
            let Some(open) = find(&code, "(", at) else {
                break;
            };
            let close = closing(&code, open);
            let line = code[..at].iter().filter(|c| **c == '\n').count() + 1;
            calls.push((line, event_name(&src, &code, open, close)));
            from = close;
        }
    }
    calls
}

fn rust_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_owned();
        if path.is_dir() {
            if name != "tests" {
                rust_files(&path, out);
            }
        } else if name.ends_with(".rs") && name != "testing.rs" {
            out.push(path);
        }
    }
}

/// 2.12 "`event`" on every line: each `tracing` call of pos-core outside its tests carries an
/// `event = "snake_case"` literal (the verifier's scan of VC-02 and V2-03, kept as a test).
#[test]
fn every_log_call_of_pos_core_names_its_event() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&root, &mut files);
    let mut seen = 0;
    let mut missing = Vec::new();
    for path in files {
        let src = std::fs::read_to_string(&path).unwrap();
        for (line, event) in log_calls(&src) {
            seen += 1;
            let snake = event.as_deref().is_some_and(|e| {
                e.starts_with(|c: char| c.is_ascii_lowercase())
                    && e.chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
            });
            if !snake {
                missing.push(format!("{}:{line}: {event:?}", path.display()));
            }
        }
    }
    assert!(seen >= 40, "the scan finds the log calls ({seen})");
    assert!(
        missing.is_empty(),
        "log calls without an event name: {missing:#?}"
    );
}

#[test]
fn the_scan_sees_through_comments_strings_and_test_modules() {
    let src = r##"
// tracing::warn!("in a comment");
/* tracing::warn!("in a block comment") */
fn a() {
    let _ = "tracing::warn!(\"in a string\")";
    let _ = r#"tracing::warn!("in a raw string")"#;
    tracing::info!(event = "named", note = "a ) in a string", "ok");
    tracing::warn!(error = %e, event_id = 3, "no name");
    tracing::error!(event = name, "not a literal");
    let _ = (')', '\'', "x");
}
#[cfg(test)]
mod tests {
    fn b() { tracing::warn!("in a test"); }
}
fn c() { tracing::debug!(
    event = "last",
    "multi line"
); }
"##;
    assert_eq!(
        log_calls(src),
        vec![
            (16, Some("last".into())),
            (7, Some("named".into())),
            (8, None),
            (9, None),
        ]
    );
}
