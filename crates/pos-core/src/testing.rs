//! Test harness (05 3.18), compiled for this crate's tests and, through the `test-util`
//! feature, for other crates' tests:
//!
//! ```toml
//! [dev-dependencies]
//! pos-core = { workspace = true, features = ["test-util"] }
//! ```
//!
//! A real temporary SQLite file (never `:memory:`), the migrations, the simulator gateway, a
//! fixed clock (2026-11-27 10:00 WIB) and, for [`TestApp::new`], the demo seed of 05 11 plus a
//! test manager account. Web crates test their own router:
//! `my_crate::router().with_state(app.state.clone()).oneshot(req)` (`tower::ServiceExt`).
//! Fixture failures panic with a message: a broken fixture is a broken test.

use std::fmt::Display;

use axum::body::Body;
use axum::http::{Request, header};
use axum::response::Response;
use tokio::sync::watch;

use crate::api::OrderCreated;
use crate::codes::{bill_code, gateway_ref, public_token, queue_code, secret_token};
use crate::config::Config;
use crate::db::Db;
use crate::domain::limits::SESSION_ABSOLUTE_MS;
use crate::domain::{
    AttemptStatus, Channel, MenuItemId, OptionId, OrderId, OrderItemId, OrderStatus, PaymentId,
    PaymentMethod, PaymentStatus, Provider, Role, ServiceMode, StaffId, TransitionKind,
};
use crate::payments::{PaymentGateway, SimulatorGateway};
use crate::realtime::DomainEvent;
use crate::repo::{
    self, NewOrder, NewOrderLine, NewOrderLineOption, NewPayment, NewSession, NewStaff,
    NewStatusEvent, OrderUpdate, OutletRow, Patch,
};
use crate::state::{AppState, Clock};

/// 2026-11-27 10:00 WIB (03:00 UTC), the fixed start of every test clock.
pub const TEST_START_MS: i64 = 1_795_748_400_000;
/// The public origin of the test config (`POS_PUBLIC_BASE_URL`).
pub const TEST_ORIGIN: &str = "http://localhost:8080";
/// The test pepper.
pub const TEST_PEPPER: &str = "test-pepper-0123456789abcdef-0123456789";
/// Demo PINs (05 11) and the test manager's PIN.
pub const OWNER_PIN: &str = "111111";
/// Cashier demo PIN.
pub const CASHIER_PIN: &str = "222222";
/// Kitchen demo PIN.
pub const KITCHEN_PIN: &str = "333333";
/// Test manager PIN (account `MANAJER`, created by [`TestApp::new`] only).
pub const MANAGER_PIN: &str = "444444";

/// Panics with a message; a failed fixture means the test environment is broken.
#[track_caller]
#[expect(
    clippy::panic,
    reason = "test harness: a failed fixture must stop the test"
)]
fn fixture<T, E: Display>(what: &str, r: Result<T, E>) -> T {
    match r {
        Ok(v) => v,
        Err(e) => std::panic::panic_any(format!("test fixture failed ({what}): {e}")),
    }
}

#[track_caller]
#[expect(
    clippy::panic,
    reason = "test harness: a missing fixture row must stop the test"
)]
fn present<T>(what: &str, v: Option<T>) -> T {
    match v {
        Some(v) => v,
        None => std::panic::panic_any(format!("test fixture missing: {what}")),
    }
}

/// A running application state on a temporary database.
pub struct TestApp {
    /// The state handlers receive.
    pub state: AppState,
    /// The fixed clock (same instance as `state.clock`).
    pub clock: Clock,
    shutdown_tx: watch::Sender<bool>,
    _dir: tempfile::TempDir,
}

/// A logged-in staff member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestSession {
    /// `Cookie` header value, for example `pm_sid=<token>`.
    pub cookie: String,
    /// The session's CSRF token (`X-CSRF-Token`).
    pub csrf_token: String,
    /// The staff member.
    pub staff_id: StaffId,
    /// The raw session token.
    pub token: String,
}

impl TestApp {
    /// Migrations + demo seed (05 11, without photos), simulator gateway, demo PINs, plus a test
    /// manager (`MANAJER`, [`MANAGER_PIN`]).
    pub async fn new() -> Self {
        let app = Self::with_env(&[("POS_DEMO", "1")]).await;
        let seeded = crate::seed::seed_demo(&app.state, None).await;
        let outcome = fixture("demo seed", seeded);
        assert!(
            matches!(outcome, crate::seed::SeedOutcome::Demo { .. }),
            "a fresh test database gets the demo seed"
        );
        app.add_staff("Manajer Uji", "MANAJER", Role::Manager, MANAGER_PIN)
            .await;
        app
    }

    /// Migrations only (no organization).
    pub async fn empty() -> Self {
        Self::with_env(&[]).await
    }

    /// Migrations only, with extra configuration variables on top of the test defaults
    /// (`POS_ENV=test`, temp database and upload dir, the test pepper, [`TEST_ORIGIN`]).
    pub async fn with_env(extra: &[(&str, &str)]) -> Self {
        let dir = fixture("tempdir", tempfile::tempdir());
        let db_path = dir.path().join("pos.db");
        let upload_dir = dir.path().join("uploads");
        let mut vars: std::collections::HashMap<String, String> = [
            ("POS_ENV", "test"),
            ("POS_PIN_PEPPER", TEST_PEPPER),
            ("POS_PUBLIC_BASE_URL", TEST_ORIGIN),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        vars.insert(
            "POS_DATABASE_URL".to_owned(),
            format!("sqlite://{}", db_path.display()),
        );
        vars.insert(
            "POS_UPLOAD_DIR".to_owned(),
            upload_dir.display().to_string(),
        );
        for (k, v) in extra {
            vars.insert((*k).to_owned(), (*v).to_owned());
        }
        let config = fixture("config", Config::from_lookup(|k| vars.get(k).cloned()));
        let db = fixture(
            "database",
            Db::connect(&config.database_url, config.read_pool_size.min(4)).await,
        );
        let gateway = match PaymentGateway::from_config(&config) {
            Ok(g) => g,
            Err(_) => PaymentGateway::Simulator(SimulatorGateway),
        };
        let clock = Clock::fixed(TEST_START_MS);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let state = AppState::new(
            config,
            db,
            gateway,
            clock.clone(),
            shutdown_rx,
            crate::state::TEST_ASSET_VERSION.to_owned(),
        );
        Self {
            state,
            clock,
            shutdown_tx,
            _dir: dir,
        }
    }

    /// `"demo"` (the demo outlet slug, 3.9.1).
    pub fn outlet_slug(&self) -> &str {
        crate::seed::DEMO_OUTLET_SLUG
    }

    /// The demo outlet row.
    pub async fn outlet(&self) -> OutletRow {
        let row = repo::outlets::get_by_slug(self.state.db.read(), self.outlet_slug()).await;
        present("demo outlet", fixture("outlet query", row))
    }

    /// QR token of table `number` of the demo outlet.
    pub async fn table_token(&self, number: i64) -> String {
        let outlet = self.outlet().await;
        let row =
            repo::tables::get_active_by_number(self.state.db.read(), &outlet.id, number).await;
        present("table", fixture("table query", row)).qr_token
    }

    /// Id of a live demo menu item by exact name, for example `"Mie Goreng Pedas"`.
    pub async fn item_id(&self, name: &str) -> MenuItemId {
        let outlet = self.outlet().await;
        let row = repo::menu::item_by_name(self.state.db.read(), &outlet.id, name).await;
        present(name, fixture("item query", row)).id
    }

    /// Id of option `option` in group `group`, for example `("Level pedas", "Level 2")`.
    pub async fn option_id(&self, group: &str, option: &str) -> OptionId {
        let outlet = self.outlet().await;
        let mut conn = fixture("read connection", self.state.db.read().acquire().await);
        let rows = fixture(
            "menu rows",
            repo::menu::snapshot_rows(&mut conn, &outlet.id).await,
        );
        let gid = present(group, rows.groups.iter().find(|g| g.name == group))
            .id
            .clone();
        present(
            option,
            rows.options
                .iter()
                .find(|o| o.group_id == gid && o.name == option),
        )
        .id
        .clone()
    }

    /// The demo staff member of a role (`PEMILIK`, `MANAJER`, `KASIR`, `DAPUR`).
    pub async fn staff_id(&self, role: Role) -> StaffId {
        let code = match role {
            Role::Owner => "PEMILIK",
            Role::Manager => "MANAJER",
            Role::Cashier => "KASIR",
            Role::Kitchen => "DAPUR",
        };
        let outlet = self.outlet().await;
        let row = repo::staff::get_by_code(self.state.db.read(), &outlet.id, code).await;
        present(code, fixture("staff query", row)).id
    }

    /// Adds a staff member to the demo outlet (PIN rules are not applied to fixtures).
    pub async fn add_staff(&self, name: &str, code: &str, role: Role, pin: &str) -> StaffId {
        let outlet = self.outlet().await;
        let hash = fixture(
            "pin hash",
            crate::auth::hash_pin_blocking(
                &self.state.hash_slots,
                pin.to_owned(),
                self.state.config.pin_pepper.clone(),
            )
            .await,
        );
        let id = StaffId::generate();
        let inserted = repo::staff::insert(
            self.state.db.write(),
            &NewStaff {
                id: id.clone(),
                organization_id: outlet.organization_id.clone(),
                outlet_id: outlet.id.clone(),
                display_name: name.to_owned(),
                staff_code: code.to_owned(),
                role,
                pin_hash: hash,
                now: self.state.now_ms(),
            },
        )
        .await;
        fixture("insert staff", inserted);
        id
    }

    /// A fresh session for the demo staff member of `role` (the same rows the real login
    /// writes, without the PIN round trip).
    pub async fn login(&self, role: Role) -> TestSession {
        let staff_id = self.staff_id(role).await;
        let outlet = self.outlet().await;
        let token = fixture("token", secret_token());
        let csrf_token = fixture("csrf token", secret_token());
        let now = self.state.now_ms();
        let inserted = repo::sessions::insert(
            self.state.db.write(),
            &NewSession {
                token_hash: crate::auth::token_hash(&token),
                organization_id: outlet.organization_id,
                outlet_id: outlet.id,
                staff_id: staff_id.clone(),
                csrf_token: csrf_token.clone(),
                now,
                absolute_expires_at: now + SESSION_ABSOLUTE_MS,
                user_agent: Some("pos-core TestApp".to_owned()),
            },
        )
        .await;
        fixture("insert session", inserted);
        TestSession {
            cookie: format!("{}={token}", self.state.config.session_cookie_name()),
            csrf_token,
            staff_id,
            token,
        }
    }

    /// The demo seed plus the two-outlet security fixture of 3.9.3 (`POS_TEST_FIXTURES=true`).
    pub async fn fixture() -> Self {
        let app = Self::with_env(&[("POS_TEST_FIXTURES", "true")]).await;
        let outcome = fixture("demo seed", crate::seed::seed_demo(&app.state, None).await);
        assert!(
            matches!(outcome, crate::seed::SeedOutcome::Demo { .. }),
            "a fresh test database gets the demo seed"
        );
        fixture(
            "security fixture",
            crate::seed::seed_test_fixture(&app.state).await,
        );
        app
    }

    /// A session through the real login service (`services::auth::login`) on the outlet of
    /// `staff_code` (the demo outlet, or outlet B `uji-b` for `KASIRB` in [`TestApp::fixture`]).
    pub async fn login_code(&self, staff_code: &str, pin: &str) -> TestSession {
        let slug: Option<String> = fixture(
            "staff outlet query",
            sqlx::query_scalar(
                "SELECT o.slug FROM staff s JOIN outlets o ON o.id = s.outlet_id
                 WHERE s.staff_code = ?1 ORDER BY o.slug = ?2 DESC, o.slug LIMIT 1",
            )
            .bind(staff_code.to_ascii_uppercase())
            .bind(self.outlet_slug())
            .fetch_optional(self.state.db.read())
            .await,
        );
        let outcome = crate::services::auth::login(
            &self.state,
            crate::api::LoginRequest {
                staff_code: staff_code.to_owned(),
                outlet_slug: Some(slug.unwrap_or_else(|| self.outlet_slug().to_owned())),
                pin: pin.to_owned(),
            },
            crate::api::LoginContext {
                client_ip: std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
                known_device: None,
                user_agent_class: "other",
            },
        )
        .await;
        let outcome = fixture("login", outcome);
        TestSession {
            cookie: format!(
                "{}={}",
                self.state.config.session_cookie_name(),
                outcome.session_token
            ),
            csrf_token: outcome.response.csrf_token,
            staff_id: outcome.response.staff.staff_id,
            token: outcome.session_token,
        }
    }

    /// One pass of the background jobs in the `/_test/run-jobs` order (5.7): `announce_held`,
    /// `process_payment_events`, `sweep_expired`, `day_rollover`.
    pub async fn run_jobs(&self) {
        fixture(
            "announce_held",
            crate::jobs::announce_held(&self.state).await,
        );
        fixture(
            "process_payment_events",
            crate::jobs::process_payment_events(&self.state).await,
        );
        fixture(
            "sweep_expired",
            crate::jobs::sweep_expired(&self.state).await,
        );
        fixture("day_rollover", crate::jobs::day_rollover(&self.state).await);
    }

    /// The QR token of table `number` of outlet `outlet_slug`.
    pub async fn table_token_of(&self, outlet_slug: &str, number: i64) -> String {
        let token: Option<String> = fixture(
            "table token query",
            sqlx::query_scalar(
                "SELECT t.qr_token FROM dining_tables t JOIN outlets o ON o.id = t.outlet_id
                 WHERE o.slug = ?1 AND t.number = ?2",
            )
            .bind(outlet_slug)
            .bind(number)
            .fetch_optional(self.state.db.read())
            .await,
        );
        present("table token", token)
    }

    /// Audit actions in id order.
    pub async fn audit_actions(&self) -> Vec<String> {
        fixture(
            "audit query",
            sqlx::query_scalar("SELECT action FROM audit_log ORDER BY id")
                .fetch_all(self.state.db.read())
                .await,
        )
    }

    /// A same-origin JSON request (`Content-Type: application/json`, `Sec-Fetch-Site:
    /// same-origin`, `Origin` and `Host` of [`TEST_ORIGIN`]).
    pub fn json(&self, method: &str, uri: &str, body: serde_json::Value) -> Request<Body> {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .header("sec-fetch-site", "same-origin")
            .header(header::ORIGIN, TEST_ORIGIN)
            .header(header::HOST, "localhost:8080")
            .body(Body::from(body.to_string()));
        fixture("request", req)
    }

    /// A same-origin GET request.
    pub fn get(&self, uri: &str) -> Request<Body> {
        let req = Request::builder()
            .method("GET")
            .uri(uri)
            .header("sec-fetch-site", "same-origin")
            .header(header::HOST, "localhost:8080")
            .body(Body::empty());
        fixture("request", req)
    }

    /// Adds the session cookie and the `X-CSRF-Token` header.
    pub fn with_session(mut req: Request<Body>, s: &TestSession) -> Request<Body> {
        let headers = req.headers_mut();
        if let Ok(v) = s.cookie.parse() {
            headers.insert(header::COOKIE, v);
        }
        if let Ok(v) = s.csrf_token.parse() {
            headers.insert("x-csrf-token", v);
        }
        req
    }

    /// Adds `Idempotency-Key` (a new UUID v4 unless `key` is given); returns the key.
    pub fn with_idempotency_key(
        mut req: Request<Body>,
        key: Option<&str>,
    ) -> (Request<Body>, String) {
        let key = key.map_or_else(|| uuid::Uuid::new_v4().to_string(), str::to_owned);
        if let Ok(v) = key.parse() {
            req.headers_mut().insert("idempotency-key", v);
        }
        (req, key)
    }

    /// Moves the fixed clock forward.
    pub fn advance(&self, ms: i64) {
        self.clock.advance(ms);
    }

    /// Flips the shutdown signal (ends SSE streams and job loops).
    pub fn shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
    }

    /// A paid counter order (one "Es Teh Manis", "Dingin", Rp5.000) written through the
    /// repositories: status `queued`, a queue code `Q-NNN`, a `paid` payment row (cash
    /// confirmed by `KASIR`, or a simulator QRIS settlement) and a `paid` status event; then
    /// `OrderPaid` and `PublicOrderChanged` are published. Requires [`TestApp::new`].
    pub async fn place_paid_order(&self, method: PaymentMethod) -> OrderCreated {
        let s = &self.state;
        let outlet = self.outlet().await;
        let item_id = self.item_id("Es Teh Manis").await;
        let option_id = self.option_id("Penyajian", "Dingin").await;
        let cashier = self.staff_id(Role::Cashier).await;
        let now = s.now_ms();
        let business_date = fixture(
            "business date",
            crate::time::business_date(now, outlet.utc_offset_minutes),
        );
        let order_id = OrderId::generate();
        let token = fixture("public token", public_token());
        let is_cash = method == PaymentMethod::Cash;
        let new_order = NewOrder {
            id: order_id.clone(),
            organization_id: outlet.organization_id.clone(),
            outlet_id: outlet.id.clone(),
            public_token: token.clone(),
            channel: Channel::QrCounter,
            service_mode: ServiceMode::Takeaway,
            table_id: None,
            table_label: None,
            table_source: None,
            nickname: None,
            device_hash: None,
            payment_method: method,
            subtotal: 5_000,
            tax_rate_bp: 0,
            tax_amount: 0,
            service_rate_bp: 0,
            service_amount: 0,
            total: 5_000,
            item_count: 1,
            bill_code: if is_cash {
                Some(fixture("bill code", bill_code()))
            } else {
                None
            },
            payment_expires_at: Some(now + 15 * 60_000),
            business_date: business_date.clone(),
            created_by_staff_id: None,
            created_at: now,
        };
        let line = NewOrderLine {
            id: OrderItemId::generate(),
            menu_item_id: Some(item_id),
            name: "Es Teh Manis".to_owned(),
            unit_price: 5_000,
            options_price: 0,
            quantity: 1,
            line_total: 5_000,
            note: None,
            sort_order: 0,
            options: vec![NewOrderLineOption {
                id: crate::codes::new_id(),
                option_id: Some(option_id),
                group_name: "Penyajian".to_owned(),
                option_name: "Dingin".to_owned(),
                price_delta: 0,
                sort_order: 0,
            }],
        };
        let mut tx = fixture("begin", s.db.begin_write().await);
        fixture(
            "insert order",
            repo::orders::insert(&mut tx, &new_order).await,
        );
        fixture(
            "insert lines",
            repo::orders::insert_lines(
                &mut tx,
                &outlet.organization_id,
                &outlet.id,
                &order_id,
                &[line],
            )
            .await,
        );
        let no = fixture(
            "queue number",
            repo::queue::next_queue_no(
                &mut tx,
                outlet.organization_id.as_str(),
                outlet.id.as_str(),
                &business_date,
            )
            .await,
        );
        let prefix = outlet.queue_prefix_takeaway.chars().next().unwrap_or('Q');
        let mut update = OrderUpdate::to(OrderStatus::Queued);
        update.payment_status = Some(PaymentStatus::Paid);
        update.queue_no = Patch::Set(no);
        update.queue_code = Patch::Set(queue_code(prefix, no));
        update.business_date = Some(business_date);
        update.paid_at = Patch::Set(now);
        if is_cash {
            update.cash_received = Patch::Set(5_000);
            update.change_due = Patch::Set(0);
            update.paid_confirmed_by_staff_id = Patch::Set(cashier.clone());
        }
        let changed = fixture(
            "pay order",
            repo::orders::set_status(
                &mut tx,
                &outlet.id,
                &order_id,
                OrderStatus::PendingPayment,
                &update,
                now,
            )
            .await,
        );
        assert_eq!(changed, 1, "fixture order paid once");
        let payment = NewPayment {
            id: PaymentId::generate(),
            organization_id: outlet.organization_id.clone(),
            outlet_id: outlet.id.clone(),
            order_id: order_id.clone(),
            method,
            provider: if is_cash {
                Provider::Cash
            } else {
                Provider::Simulator
            },
            provider_ref: if is_cash {
                None
            } else {
                Some(fixture("gateway id", gateway_ref()))
            },
            status: AttemptStatus::Paid,
            amount: 5_000,
            paid_at: Some(now),
            cash_received: is_cash.then_some(5_000),
            change_due: is_cash.then_some(0),
            confirmed_by_staff_id: is_cash.then(|| cashier.clone()),
            now,
        };
        fixture(
            "insert payment",
            repo::payments::insert(&mut tx, &payment).await,
        );
        let event = NewStatusEvent {
            organization_id: outlet.organization_id.clone(),
            outlet_id: outlet.id.clone(),
            order_id: order_id.clone(),
            from_status: OrderStatus::PendingPayment,
            to_status: OrderStatus::Queued,
            kind: TransitionKind::Paid,
            staff_id: is_cash.then_some(cashier),
            at: now,
            announce_at: now,
            announced_at: Some(now),
        };
        fixture(
            "insert event",
            repo::order_events::insert(&mut tx, &event).await,
        );
        fixture("commit", tx.commit().await);
        s.hub.publish(
            &outlet.id,
            now,
            DomainEvent::OrderPaid {
                order_id: order_id.clone(),
            },
        );
        s.hub.publish(
            &outlet.id,
            now,
            DomainEvent::PublicOrderChanged {
                order_id,
                change: crate::domain::PublicChange::Queued,
            },
        );
        let order = fixture(
            "snapshot",
            crate::services::ordering::order_snapshot(s, &token).await,
        );
        OrderCreated {
            order_url: format!("/pesanan/{token}"),
            public_token: token,
            order,
        }
    }
}

/// Reads a response body as JSON (1 MiB limit).
pub async fn read_json(res: Response) -> serde_json::Value {
    let bytes = fixture("body", axum::body::to_bytes(res.into_body(), 1 << 20).await);
    fixture("json", serde_json::from_slice(&bytes))
}

/// Reads a response body as UTF-8 text (1 MiB limit).
pub async fn read_text(res: Response) -> String {
    let bytes = fixture("body", axum::body::to_bytes(res.into_body(), 1 << 20).await);
    fixture("utf-8", String::from_utf8(bytes.to_vec()))
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::http::StatusCode;
    use axum::routing::{get, post};
    use tower::ServiceExt;

    use super::*;
    use crate::auth::{CashierOps, OwnerOnly, RequireRole, StaffSession, UnlockableSession};
    use crate::error::ErrorCode;

    fn router() -> Router<AppState> {
        Router::new()
            .route(
                "/api/staff/me",
                get(|who: StaffSession| async move { who.display_name }),
            )
            .route(
                "/api/staff/thing",
                post(|who: RequireRole<CashierOps>| async move { who.staff_code.clone() }),
            )
            .route(
                "/api/admin/owner",
                get(|_who: RequireRole<OwnerOnly>| async { "ok" }),
            )
            .route(
                "/api/staff/bills",
                get(|_who: RequireRole<CashierOps>| async { "bills" }),
            )
            .route(
                "/api/admin/payments/{id}/mark-refunded",
                post(|_who: RequireRole<OwnerOnly>| async { "marked" }),
            )
            .route(
                "/api/staff/unlock",
                post(|who: UnlockableSession| async move { who.idle_locked.to_string() }),
            )
            .route("/staff/kasir", get(|_who: StaffSession| async { "page" }))
            .route(
                "/api/staff/device",
                get(|dev: Option<crate::auth::KnownDevice>| async move {
                    dev.map(|d| d.staff_id.to_string()).unwrap_or_default()
                }),
            )
    }

    async fn call(app: &TestApp, req: Request<Body>) -> Response {
        router()
            .with_state(app.state.clone())
            .oneshot(req)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn seed_and_fixtures() {
        let app = TestApp::new().await;
        assert_eq!(app.outlet_slug(), "demo");
        let outlet = app.outlet().await;
        assert!(outlet.is_demo);
        assert_eq!(outlet.qris_merchant_name.as_deref(), Some("KANTIN DEMO"));
        assert_eq!(app.table_token(5).await.len(), 16);
        let _ = app.item_id("Mie Goreng Pedas").await;
        let lumpia = repo::menu::item_by_name(app.state.db.read(), &outlet.id, "Lumpia Sayur")
            .await
            .unwrap()
            .unwrap();
        assert!(!lumpia.is_available, "seeded as Habis");
        let _ = app.option_id("Level pedas", "Level 5").await;
        let mut conn = app.state.db.read().acquire().await.unwrap();
        let rows = repo::menu::snapshot_rows(&mut conn, &outlet.id)
            .await
            .unwrap();
        assert_eq!(rows.categories.len(), 3);
        assert_eq!(rows.items.len(), 12);
        assert_eq!(rows.groups.len(), 3);
        assert_eq!(rows.options.len(), 10);
        assert_eq!(rows.links.len(), 10);
        let tables = repo::tables::list(app.state.db.read(), &outlet.id)
            .await
            .unwrap();
        assert_eq!(tables.len(), 10);
        let staff = repo::staff::list(app.state.db.read(), &outlet.id)
            .await
            .unwrap();
        assert_eq!(staff.len(), 4, "3 demo accounts + the test manager");
        let owner = staff.iter().find(|s| s.staff_code == "PEMILIK").unwrap();
        assert!(
            crate::auth::verify_pin(OWNER_PIN, &owner.pin_hash, TEST_PEPPER.as_bytes()).unwrap()
        );
        // ensure_seed is a no-op once an organization exists
        assert_eq!(
            crate::seed::ensure_seed(&app.state).await.unwrap(),
            crate::seed::SeedOutcome::AlreadySeeded
        );
        let empty = TestApp::empty().await;
        assert_eq!(
            crate::seed::ensure_seed(&empty.state).await.unwrap(),
            crate::seed::SeedOutcome::NeedsInit,
            "outside demo mode the CLI creates the owner (06 SEC-72)"
        );
    }

    #[tokio::test]
    async fn forbidden_names_the_permission_of_the_route() {
        // NEW-U2-02 (5.8 C-20): the extractor's 403 carries the 06 2.6 permission of the route
        // in `details.permission`; pos_ui::copy::action_label turns it into `{aksi}`. pos-core
        // renders no phrase of its own, so the JSON message keeps the default action.
        let app = TestApp::new().await;
        let kitchen = app.login(Role::Kitchen).await;
        let manager = app.login(Role::Manager).await;
        let res = call(
            &app,
            TestApp::with_session(app.get("/api/staff/bills"), &kitchen),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        let body = read_json(res).await;
        assert_eq!(body["error"]["code"], "FORBIDDEN");
        assert_eq!(body["error"]["details"]["permission"], "cash.confirm");
        assert_eq!(
            body["error"]["message"],
            crate::AppError::coded(ErrorCode::Forbidden).message(),
            "no {{aksi}} phrase in pos-core"
        );
        let req = app.json(
            "POST",
            "/api/admin/payments/00000000-0000-4000-8000-000000000000/mark-refunded",
            serde_json::json!({}),
        );
        let res = call(&app, TestApp::with_session(req, &manager)).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert_eq!(
            read_json(res).await["error"]["details"]["permission"],
            "order.void",
            "4.7 Mark refund done names its 06 2.6 row (SEC-18)"
        );
        // a path outside the 5.4 and 5.5 tables names no permission (default `{aksi}`)
        let req = app.json("POST", "/api/staff/thing", serde_json::json!({}));
        let res = call(&app, TestApp::with_session(req, &kitchen)).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert!(read_json(res).await["error"]["details"].is_null());
    }

    #[tokio::test]
    async fn sessions_roles_csrf_and_idle_lock() {
        let app = TestApp::new().await;
        let cashier = app.login(Role::Cashier).await;
        let kitchen = app.login(Role::Kitchen).await;

        let res = call(
            &app,
            TestApp::with_session(app.get("/api/staff/me"), &cashier),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(read_text(res).await, "Kasir Demo");

        let res = call(&app, app.get("/api/staff/me")).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(read_json(res).await["error"]["code"], "UNAUTHENTICATED");

        let res = call(&app, app.get("/staff/kasir")).await;
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            res.headers()[header::LOCATION],
            "/staff/login?next=/staff/kasir"
        );

        // role check
        let req = app.json("POST", "/api/staff/thing", serde_json::json!({}));
        let res = call(&app, TestApp::with_session(req, &kitchen)).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert_eq!(read_json(res).await["error"]["code"], "FORBIDDEN");
        let res = call(
            &app,
            TestApp::with_session(app.get("/api/admin/owner"), &cashier),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        let owner = app.login(Role::Owner).await;
        let res = call(
            &app,
            TestApp::with_session(app.get("/api/admin/owner"), &owner),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);

        // CSRF token on unsafe /api methods
        let req = app.json("POST", "/api/staff/thing", serde_json::json!({}));
        let res = call(&app, TestApp::with_session(req, &cashier)).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(read_text(res).await, "KASIR");
        let mut req = TestApp::with_session(
            app.json("POST", "/api/staff/thing", serde_json::json!({})),
            &cashier,
        );
        req.headers_mut()
            .insert("x-csrf-token", "wrong".parse().unwrap());
        let res = call(&app, req).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert_eq!(
            read_json(res).await["error"]["code"],
            ErrorCode::CsrfRejected.as_str()
        );

        // idle lock after 15 minutes for the cashier, not for the kitchen
        app.advance(16 * 60_000);
        let res = call(
            &app,
            TestApp::with_session(app.get("/api/staff/me"), &cashier),
        )
        .await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(read_json(res).await["error"]["code"], "SESSION_LOCKED");
        let res = call(
            &app,
            TestApp::with_session(app.get("/api/staff/me"), &kitchen),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        let req = app.json("POST", "/api/staff/unlock", serde_json::json!({}));
        let res = call(&app, TestApp::with_session(req, &cashier)).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            read_text(res).await,
            "true",
            "unlock sees the idle-locked session"
        );

        // known-device cookie (8.1): valid until revoked or expired
        let outlet = app.outlet().await;
        let device_token = crate::codes::secret_token().unwrap();
        repo::devices::insert(
            app.state.db.write(),
            &repo::NewKnownDevice {
                token_hash: crate::auth::token_hash(&device_token),
                organization_id: outlet.organization_id.clone(),
                outlet_id: outlet.id.clone(),
                staff_id: cashier.staff_id.clone(),
                now: app.state.now_ms(),
                expires_at: app.state.now_ms() + crate::domain::limits::KNOWN_DEVICE_MS,
            },
        )
        .await
        .unwrap();
        let mut req = app.get("/api/staff/device");
        req.headers_mut().insert(
            header::COOKIE,
            format!("pm_kd={device_token}").parse().unwrap(),
        );
        let res = call(&app, req).await;
        assert_eq!(read_text(res).await, cashier.staff_id.to_string());
        let res = call(&app, app.get("/api/staff/device")).await;
        assert_eq!(read_text(res).await, "", "no cookie, no device");

        // revoked sessions are gone; absolute expiry after 12 h
        crate::services::auth::logout(
            &app.state,
            &crate::auth::UnlockableSession {
                session: StaffSession {
                    token_hash: crate::auth::token_hash(&kitchen.token),
                    staff_id: kitchen.staff_id.clone(),
                    organization_id: app.outlet().await.organization_id,
                    outlet_id: app.outlet().await.id,
                    display_name: String::new(),
                    role: Role::Kitchen,
                    csrf_token: kitchen.csrf_token.clone(),
                    staff_code: "DAPUR".into(),
                },
                idle_locked: false,
            },
        )
        .await
        .unwrap();
        let res = call(
            &app,
            TestApp::with_session(app.get("/api/staff/me"), &kitchen),
        )
        .await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        app.advance(12 * 3_600_000);
        let res = call(
            &app,
            TestApp::with_session(app.get("/api/staff/me"), &owner),
        )
        .await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn paid_order_fixture_and_snapshot() {
        let app = TestApp::new().await;
        let cash = app.place_paid_order(PaymentMethod::Cash).await;
        assert_eq!(cash.public_token.len(), 22);
        assert_eq!(cash.order_url, format!("/pesanan/{}", cash.public_token));
        let o = &cash.order;
        assert_eq!(o.status, OrderStatus::Queued);
        assert_eq!(o.payment_status, PaymentStatus::Paid);
        assert_eq!(o.queue_code.as_deref(), Some("Q-001"));
        assert_eq!(o.totals.total, 5_000);
        assert_eq!(o.totals.qris_fee, 0);
        assert_eq!(o.lines[0].option_labels, vec!["Dingin".to_owned()]);
        assert_eq!(o.ahead_count, Some(0));
        assert_eq!(o.receipt_url, Some(format!("/r/{}", cash.public_token)));
        assert!(o.bill.is_none(), "paid bills are not shown");
        assert!(!o.cancellable);
        let qris = app.place_paid_order(PaymentMethod::Qris).await;
        assert_eq!(qris.order.queue_code.as_deref(), Some("Q-002"));
        assert_eq!(qris.order.ahead_count, Some(1));
        let view = qris.order.qris.clone().unwrap();
        assert_eq!(view.status, AttemptStatus::Paid);
        assert_eq!(view.merchant_name.as_deref(), Some("KANTIN DEMO"));
        let receipt = crate::services::ordering::receipt(&app.state, &qris.public_token)
            .await
            .unwrap();
        assert_eq!(receipt.public_token, qris.public_token);
        let missing =
            crate::services::ordering::order_snapshot(&app.state, "AAAAAAAAAAAAAAAAAAAAAA").await;
        assert_eq!(missing.unwrap_err().error_code(), ErrorCode::OrderNotFound);
        let malformed = crate::services::ordering::order_snapshot(&app.state, "../etc").await;
        assert_eq!(
            malformed.unwrap_err().error_code(),
            ErrorCode::OrderNotFound
        );
        // the hub carried the fixture events
        assert!(app.state.hub.current_seq() >= 4);
    }

    #[tokio::test]
    async fn audit_chain_and_idempotency_algorithm() {
        let app = TestApp::new().await;
        let outlet = app.outlet().await;
        let mut tx = app.state.db.begin_write().await.unwrap();
        for action in ["menu.updated", "order.voided"] {
            repo::audit::append(
                &mut tx,
                &repo::AuditEntry {
                    organization_id: outlet.organization_id.clone(),
                    outlet_id: Some(outlet.id.clone()),
                    at_ms: app.state.now_ms(),
                    actor_kind: crate::domain::ActorKind::Staff,
                    actor_staff_id: None,
                    action,
                    target_type: "order",
                    target_id: Some("x".into()),
                    before: Some(serde_json::json!({"price": 15000})),
                    after: Some(serde_json::json!({"price": 16000})),
                    reason: None,
                    request_id: None,
                },
            )
            .await
            .unwrap();
        }
        tx.commit().await.unwrap();
        let v = repo::audit::verify_chain(app.state.db.read())
            .await
            .unwrap();
        assert_eq!(
            v,
            repo::AuditVerify {
                rows: 2,
                first_broken_id: None
            }
        );

        use crate::http::Idempotency;
        use crate::services::{IdemStart, idempotency_begin, idempotency_complete_local};
        let idem = Idempotency {
            key: uuid::Uuid::new_v4().to_string(),
            request_hash: "a".repeat(64),
        };
        let now = app.state.now_ms();
        let mut tx = app.state.db.begin_write().await.unwrap();
        assert_eq!(
            idempotency_begin(&mut tx, "orders.create:x", &idem, now)
                .await
                .unwrap(),
            IdemStart::Fresh
        );
        idempotency_complete_local(
            &mut tx,
            "orders.create:x",
            &idem,
            StatusCode::CREATED,
            Some("order-1"),
            None,
            now,
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let mut tx = app.state.db.begin_write().await.unwrap();
        assert_eq!(
            idempotency_begin(&mut tx, "orders.create:x", &idem, now)
                .await
                .unwrap(),
            IdemStart::Replay {
                status: StatusCode::CREATED,
                resource_id: Some("order-1".into()),
                body: None
            }
        );
        let other = Idempotency {
            request_hash: "b".repeat(64),
            ..idem.clone()
        };
        assert_eq!(
            idempotency_begin(&mut tx, "orders.create:x", &other, now)
                .await
                .unwrap_err()
                .error_code(),
            ErrorCode::IdempotencyKeyReused
        );
        repo::idempotency::insert_in_progress(
            &mut *tx,
            "orders.payment:y",
            &idem.key,
            &idem.request_hash,
            now,
            now + 1,
        )
        .await
        .unwrap();
        assert_eq!(
            idempotency_begin(&mut tx, "orders.payment:y", &idem, now)
                .await
                .unwrap_err()
                .error_code(),
            ErrorCode::IdempotencyInProgress
        );
        tx.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn unknown_device_ceiling_and_housekeeping() {
        let app = TestApp::new().await;
        let staff = app.staff_id(Role::Cashier).await;
        let now = app.state.now_ms();
        let mut conn = app.state.db.write().acquire().await.unwrap();
        for n in 1..=20 {
            assert_eq!(
                crate::login_guard::reserve_unknown_device(&mut conn, staff.as_str(), now)
                    .await
                    .unwrap(),
                Some(n)
            );
        }
        assert_eq!(
            crate::login_guard::reserve_unknown_device(&mut conn, staff.as_str(), now + 1)
                .await
                .unwrap(),
            None,
            "21st failure from unknown devices is refused without hashing"
        );
        crate::login_guard::release_unknown_device(&mut conn, staff.as_str())
            .await
            .unwrap();
        assert!(
            crate::login_guard::reserve_unknown_device(&mut conn, staff.as_str(), now + 2)
                .await
                .unwrap()
                .is_some()
        );
        assert_eq!(
            crate::login_guard::reserve_unknown_device(
                &mut conn,
                staff.as_str(),
                now + crate::domain::limits::UNKNOWN_DEVICE_WINDOW_MS
            )
            .await
            .unwrap(),
            Some(1),
            "the window restarts after 24 h"
        );
        drop(conn);
        crate::jobs::housekeeping(&app.state).await.unwrap();
        assert_eq!(crate::jobs::purge_pii(&app.state).await.unwrap(), 0);
    }
}
