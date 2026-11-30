//! Visual-QA dev server of the admin pages (WP-ADMIN, S5 to S8). Not part of the product.
//!
//! ```text
//! cargo build -p pos-web-admin --example dev-admin --locked
//! PORT=7103 target/<dir>/debug/examples/dev-admin
//! ```
//!
//! Builds an `AppState` with the demo seed through `pos_core::testing` (demo mode, simulator
//! gateway, a temporary database, the fixed test clock at 2026-11-27 10:00 WIB, a test manager),
//! merges `pos_web_admin::router()` with `pos_ui::assets::routes()`, mirrors the two staff routes
//! the admin scripts call (`GET /api/staff/events`, `POST /api/staff/menu-items/{id}/availability`,
//! the same pos-core services pos-web-staff calls), serves `/uploads/{name}`, sets the BUILD_SPEC
//! 8.G headers and CSP that pos-server sets in production, and listens on 127.0.0.1:$PORT
//! (default 7103). The `/_dev/*` routes sign in as a demo role and build report scenes through
//! the real pos-core services (orders paid by QRIS or cash across the day, kitchen steps, voids,
//! a pending refund), so every S5 to S8 state can be reached and screenshotted.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::Router;
use axum::extract::{FromRequestParts, Path, Query, Request, State};
use axum::http::{HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use maud::html;
use pos_core::api::{
    AvailabilityRequest, ConfirmCashRequest, CounterOrderRequest, CounterPayment,
    CreateOrderRequest, LineInput, LoginContext, MenuItemPatch, OrderContextInput,
    OutletSettingsPatch, QuoteRequest, TransitionRequest, VoidRequest,
};
use pos_core::auth::{KitchenOps, RequireRole, StaffSession};
use pos_core::http::{ApiJson, ClientIp, Idempotency, Idempotent, json_response, request_hash};
use pos_core::services::ordering::CustomerCtx;
use pos_core::services::{
    admin_menu, cashier, counter, kitchen, ordering, payments, quote, refunds, reports, settings,
    staff_events,
};
use pos_core::testing::{MANAGER_PIN, OWNER_PIN, TEST_START_MS, TestApp};
use pos_core::{
    AppError, AppState, ErrorCode, MenuItemId, OrderId, OrderStatus, PaymentMethod, RefundMethod,
    Role, ServiceMode,
};
use serde::Deserialize;
use serde_json::{Value, json};

/// 8.G HTML policy (exact), as pos-server sets it.
const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' blob:; font-src 'self'; connect-src 'self'; media-src 'self'; manifest-src 'self'; worker-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; require-trusted-types-for 'script'; trusted-types pm-sw";
/// 8.G default `Permissions-Policy` when a response names none.
const DEFAULT_PERMISSIONS: &str = "camera=(), microphone=(), geolocation=(), payment=(), usb=()";

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
/// 2026-11-27 00:00 WIB (the fixed test clock starts at 10:00 WIB).
const DAY_START: i64 = TEST_START_MS - 10 * HOUR;

type DevResult = Result<Response, Fail>;

/// A failed dev step: the response to send, boxed so every `Result` stays small.
struct Fail(Box<Response>);

impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        *self.0
    }
}

fn fail(e: AppError) -> Fail {
    Fail(Box::new(e.into_response()))
}

/// The demo world.
struct Dev {
    app: TestApp,
    keys: AtomicU64,
    orders: AtomicU64,
}

/// One basket of the scene: item name, option `(group, option)`, quantity.
type Basket = &'static [(&'static str, Option<(&'static str, &'static str)>, i64)];

const BASKETS: [Basket; 7] = [
    &[
        ("Mie Goreng Pedas", Some(("Level pedas", "Level 2")), 1),
        ("Es Teh Manis", Some(("Penyajian", "Dingin")), 1),
    ],
    &[
        ("Nasi Ayam Geprek", Some(("Level pedas", "Level 1")), 1),
        ("Air Mineral", None, 1),
    ],
    &[
        ("Mie Kuah Ayam", Some(("Level pedas", "Level 0")), 2),
        ("Kopi Susu", Some(("Penyajian", "Hangat")), 1),
    ],
    &[
        ("Pangsit Goreng", None, 1),
        ("Jeruk Peras", Some(("Penyajian", "Dingin")), 1),
    ],
    &[
        ("Nasi Goreng Telur", Some(("Level pedas", "Level 3")), 1),
        ("Tahu Crispy", None, 1),
        ("Es Teh Manis", Some(("Penyajian", "Dingin")), 2),
    ],
    &[
        ("Mie Goreng Pedas", Some(("Level pedas", "Level 4")), 1),
        ("Kentang Goreng", None, 1),
    ],
    &[("Kopi Susu", Some(("Penyajian", "Dingin")), 2)],
];

impl Dev {
    fn idem(&self, path: &str) -> Idempotency {
        let n = self.keys.fetch_add(1, Ordering::Relaxed);
        Idempotency {
            key: format!("dev-admin-{n:016}"),
            request_hash: request_hash(&Method::POST, path, n.to_string().as_bytes()),
        }
    }

    /// A fresh session of the demo account of `role`, read through the real extractor.
    async fn who(&self, role: Role) -> Result<StaffSession, Fail> {
        let login = self.app.login(role).await;
        let req = TestApp::with_session(self.app.get("/staff/menu"), &login);
        let (mut parts, _body) = req.into_parts();
        StaffSession::from_request_parts(&mut parts, &self.app.state)
            .await
            .map_err(|rejection| Fail(Box::new(rejection.into_response())))
    }

    fn login_ctx() -> LoginContext {
        LoginContext {
            client_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
            known_device: None,
            user_agent_class: "desktop",
        }
    }

    async fn lines(&self, basket: Basket) -> Vec<LineInput> {
        let mut out = Vec::new();
        for (name, option, qty) in basket {
            let option_ids = match option {
                Some((group, option)) => vec![self.app.option_id(group, option).await],
                None => vec![],
            };
            out.push(LineInput {
                key: None,
                item_id: self.app.item_id(name).await,
                qty: *qty,
                option_ids,
                note: None,
                seen_unit_price: None,
            });
        }
        out
    }

    /// Creates and pays one customer order (table QR or counter QR); returns its queue code.
    async fn order(&self, n: u64, method: PaymentMethod) -> Result<String, Fail> {
        let s = &self.app.state;
        let basket = BASKETS
            .get(usize::try_from(n % 7).unwrap_or(0))
            .copied()
            .unwrap_or(BASKETS[0]);
        let lines = self.lines(basket).await;
        let (context, mode) = if n % 3 == 2 {
            (
                OrderContextInput::Counter {
                    outlet_slug: self.app.outlet_slug().to_owned(),
                },
                ServiceMode::Takeaway,
            )
        } else {
            let table = i64::try_from(n % 10).unwrap_or(0) + 1;
            (
                OrderContextInput::Table {
                    table_token: self.app.table_token(table).await,
                },
                ServiceMode::DineIn,
            )
        };
        let q = quote::quote(
            s,
            &QuoteRequest {
                context: context.clone(),
                service_mode: mode,
                lines: lines.clone(),
                menu_version: None,
            },
        )
        .await
        .map_err(fail)?;
        let req = CreateOrderRequest {
            context,
            service_mode: mode,
            nickname: None,
            payment_method: method,
            lines,
            menu_version: None,
            expected_total: q.totals.total,
        };
        let ip = IpAddr::V4(Ipv4Addr::new(
            10,
            30,
            u8::try_from((n / 250) % 250).unwrap_or(0),
            u8::try_from(n % 250).unwrap_or(0) + 1,
        ));
        let ctx = CustomerCtx {
            client_ip: ip,
            device_hash: None,
        };
        let token = match ordering::place_order(s, req, ctx, &self.idem("/api/orders"))
            .await
            .map_err(fail)?
        {
            Idempotent::Fresh { body, .. } => body.public_token,
            Idempotent::Replayed { body, .. } => {
                body["public_token"].as_str().unwrap_or_default().to_owned()
            }
        };
        match method {
            PaymentMethod::Qris => payments::demo_settle(s, &token)
                .await
                .map_err(fail)?
                .queue_code
                .ok_or_else(|| fail(AppError::internal("settled without a queue code"))),
            PaymentMethod::Cash => {
                let snapshot = ordering::order_snapshot(s, &token).await.map_err(fail)?;
                let code = snapshot
                    .bill
                    .map(|b| b.code)
                    .ok_or_else(|| fail(AppError::internal("cash order without a bill")))?;
                let kasir = self.who(Role::Cashier).await?;
                let bill = cashier::bill_lookup(s, &kasir, &code).await.map_err(fail)?;
                let received = (bill.total / 10_000 + 1) * 10_000;
                let req = ConfirmCashRequest {
                    amount_received: received,
                    expected_total: bill.total,
                    ack_unavailable_items: false,
                };
                let path = format!("/api/staff/bills/{}/confirm-cash", bill.order_id.as_str());
                match cashier::confirm_cash(s, &kasir, &bill.order_id, req, &self.idem(&path))
                    .await
                    .map_err(fail)?
                {
                    Idempotent::Fresh { body, .. } => Ok(body.queue_code),
                    Idempotent::Replayed { body, .. } => {
                        Ok(body["queue_code"].as_str().unwrap_or_default().to_owned())
                    }
                }
            }
        }
    }

    /// A takeaway order taken at the cashier (channel "Kasir"), paid in cash at once.
    async fn counter_order(&self, n: u64) -> Result<String, Fail> {
        let s = &self.app.state;
        let kasir = self.who(Role::Cashier).await?;
        let basket = BASKETS
            .get(usize::try_from((n + 3) % 7).unwrap_or(0))
            .copied()
            .unwrap_or(BASKETS[0]);
        let lines = self.lines(basket).await;
        let q = quote::quote(
            s,
            &QuoteRequest {
                context: OrderContextInput::Counter {
                    outlet_slug: self.app.outlet_slug().to_owned(),
                },
                service_mode: ServiceMode::Takeaway,
                lines: lines.clone(),
                menu_version: None,
            },
        )
        .await
        .map_err(fail)?;
        let total = q.totals.total;
        let req = CounterOrderRequest {
            lines,
            nickname: None,
            expected_total: total,
            payment: CounterPayment::Cash {
                amount_received: (total / 10_000 + 1) * 10_000,
            },
        };
        match counter::create_counter_order(s, &kasir, req, &self.idem("/api/staff/orders"))
            .await
            .map_err(fail)?
        {
            Idempotent::Fresh { body, .. } => Ok(body.order.queue_code.unwrap_or_default()),
            Idempotent::Replayed { body, .. } => Ok(body["order"]["queue_code"]
                .as_str()
                .unwrap_or_default()
                .to_owned()),
        }
    }

    /// One kitchen step of the order with queue code `code`.
    async fn step(&self, code: &str, to: OrderStatus) -> Result<(), Fail> {
        let dapur = self.who(Role::Kitchen).await?;
        let b = kitchen::board(&self.app.state, &dapur)
            .await
            .map_err(fail)?;
        let Some(t) = b
            .queued
            .into_iter()
            .chain(b.preparing)
            .chain(b.ready)
            .find(|t| t.queue_code == code)
        else {
            return Ok(());
        };
        let req = TransitionRequest {
            expected: t.status,
            to,
        };
        kitchen::transition_order(&self.app.state, &dapur, &t.order_id, req)
            .await
            .map(|_| ())
            .map_err(fail)
    }

    /// The order id of a queue code of today.
    async fn order_id(&self, code: &str) -> Result<OrderId, Fail> {
        let owner = self.who(Role::Owner).await?;
        let date = pos_core::time::business_date(self.app.state.now_ms(), 420)
            .map_err(|e| fail(AppError::internal(e.to_string())))?;
        let rows = reports::daily_orders(&self.app.state, &owner, &date)
            .await
            .map_err(fail)?;
        rows.into_iter()
            .find(|r| r.queue_code == code)
            .map(|r| r.order_id)
            .ok_or_else(|| fail(AppError::coded(ErrorCode::OrderNotFound)))
    }

    async fn void(&self, code: &str, refund: RefundMethod, reason: &str) -> Result<(), Fail> {
        let owner = self.who(Role::Owner).await?;
        let id = self.order_id(code).await?;
        let req = VoidRequest {
            reason: Some(reason.to_owned()),
            approver_staff_id: None,
            step_up_pin: Some(OWNER_PIN.to_owned()),
            refund: Some(refund),
        };
        let path = format!("/api/admin/orders/{}/void", id.as_str());
        refunds::void_order(
            &self.app.state,
            &owner,
            &id,
            req,
            Self::login_ctx(),
            &self.idem(&path),
        )
        .await
        .map(|_| ())
        .map_err(fail)
    }

    /// Sets the clock to `at` (never backwards) and runs the jobs once.
    async fn at(&self, at: i64) {
        if at > self.app.state.now_ms() {
            self.app.clock.set(at);
        }
        self.app.run_jobs().await;
    }

    /// A day of orders from 08:00 to 14:50 WIB: per hour 2, 4, 6, 9, 12, 7 and 3 orders, QRIS
    /// and cash, table, counter QR and cashier channels; kitchen steps follow each order (the
    /// last ones are still in the kitchen); one cash order voided (refunded at once) and one QRIS
    /// order voided with its refund pending.
    async fn scene(&self) -> Result<Value, Fail> {
        let plan: [(i64, u64); 7] = [(8, 2), (9, 4), (10, 6), (11, 9), (12, 12), (13, 7), (14, 3)];
        let end = DAY_START + 14 * HOUR + 50 * MINUTE;
        if self.app.state.now_ms() > DAY_START + 8 * HOUR {
            self.app.clock.set(DAY_START + 8 * HOUR);
        }
        let mut events: BTreeMap<(i64, u64), (String, OrderStatus)> = BTreeMap::new();
        let mut seq: u64 = 0;
        let mut codes: Vec<(String, PaymentMethod)> = Vec::new();
        for (hour, count) in plan {
            for k in 0..count {
                let step = HOUR / i64::try_from(count).unwrap_or(1);
                let t = DAY_START + hour * HOUR + i64::try_from(k).unwrap_or(0) * step + 3 * MINUTE;
                let due: Vec<((i64, u64), (String, OrderStatus))> = events
                    .range(..(t, u64::MAX))
                    .map(|(k, v)| (*k, v.clone()))
                    .collect();
                for (key, (code, to)) in due {
                    events.remove(&key);
                    self.at(key.0).await;
                    self.step(&code, to).await?;
                }
                self.at(t).await;
                let n = self.orders.fetch_add(1, Ordering::Relaxed);
                let method = if n % 5 == 1 || n % 5 == 3 {
                    PaymentMethod::Cash
                } else {
                    PaymentMethod::Qris
                };
                let code = if n % 9 == 4 {
                    self.counter_order(n).await?
                } else {
                    self.order(n, method).await?
                };
                let method = if n % 9 == 4 {
                    PaymentMethod::Cash
                } else {
                    method
                };
                let prep = i64::try_from(6 + (n * 7) % 9).unwrap_or(8) * MINUTE;
                for (offset, to) in [
                    (2 * MINUTE, OrderStatus::Preparing),
                    (prep, OrderStatus::Ready),
                    (prep + 4 * MINUTE, OrderStatus::Completed),
                ] {
                    seq += 1;
                    events.insert((t + offset, seq), (code.clone(), to));
                }
                codes.push((code, method));
            }
        }
        let due: Vec<((i64, u64), (String, OrderStatus))> = events
            .range(..(end, u64::MAX))
            .map(|(k, v)| (*k, v.clone()))
            .collect();
        for (key, (code, to)) in due {
            self.at(key.0).await;
            self.step(&code, to).await?;
        }
        self.at(end - 6 * MINUTE).await;
        let cash = codes
            .iter()
            .find(|(c, m)| *m == PaymentMethod::Cash && c.starts_with('A'))
            .map(|(c, _)| c.clone())
            .unwrap_or_default();
        let qris = codes
            .iter()
            .rev()
            .find(|(c, m)| *m == PaymentMethod::Qris && c.starts_with('A'))
            .map(|(c, _)| c.clone())
            .unwrap_or_default();
        self.void(
            &cash,
            RefundMethod::CashReturned,
            "Pembeli salah pesan menu",
        )
        .await?;
        self.void(
            &qris,
            RefundMethod::GatewayDashboard,
            "Pesanan dobel dari pembeli",
        )
        .await?;
        self.at(end).await;
        Ok(json!({ "orders": codes.len(), "voided_cash": cash, "voided_qris": qris }))
    }

    async fn patch(&self, patch: OutletSettingsPatch) -> Result<(), Fail> {
        let owner = self.who(Role::Owner).await?;
        let current = settings::outlet_settings(&self.app.state, &owner)
            .await
            .map_err(fail)?;
        let patch = OutletSettingsPatch {
            expected_updated_at: current.updated_at,
            step_up_pin: Some(OWNER_PIN.to_owned()),
            ..patch
        };
        settings::patch_outlet_settings(&self.app.state, &owner, patch, Self::login_ctx())
            .await
            .map(|_| ())
            .map_err(fail)
    }
}

// ---- /_dev routes ------------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
struct Params {
    role: Option<String>,
    next: Option<String>,
    count: Option<u32>,
    pay: Option<String>,
    code: Option<String>,
    refund: Option<String>,
    minutes: Option<i64>,
    state: Option<String>,
    what: Option<String>,
    name: Option<String>,
    back: Option<u8>,
}

fn done(p: &Params, body: Value) -> DevResult {
    if p.back.is_some() {
        Ok(Redirect::to("/_dev").into_response())
    } else {
        Ok(axum::Json(body).into_response())
    }
}

fn role_of(raw: Option<&str>) -> Role {
    match raw {
        Some("owner" | "pemilik") => Role::Owner,
        Some("cashier" | "kasir") => Role::Cashier,
        Some("kitchen" | "dapur") => Role::Kitchen,
        _ => Role::Manager,
    }
}

/// `GET /_dev/login?role=manager&next=/staff/menu`: a fresh session cookie, then the page.
async fn dev_login(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> Response {
    let session = dev.app.login(role_of(p.role.as_deref())).await;
    let next = p
        .next
        .filter(|n| n.starts_with("/staff/") && !n.starts_with("//"))
        .unwrap_or_else(|| "/staff/menu".to_owned());
    let mut res = Redirect::to(&next).into_response();
    let cookie = format!("{}; Path=/; HttpOnly; SameSite=Strict", session.cookie);
    if let Ok(v) = HeaderValue::from_str(&cookie) {
        res.headers_mut().insert(header::SET_COOKIE, v);
    }
    res
}

async fn dev_scene(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let r = dev.scene().await?;
    done(&p, r)
}

async fn dev_orders(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let mut codes = Vec::new();
    for _ in 0..p.count.unwrap_or(1).clamp(1, 40) {
        let n = dev.orders.fetch_add(1, Ordering::Relaxed);
        let method = match p.pay.as_deref() {
            Some("cash") => PaymentMethod::Cash,
            Some("qris") => PaymentMethod::Qris,
            _ if n % 2 == 0 => PaymentMethod::Cash,
            _ => PaymentMethod::Qris,
        };
        codes.push(dev.order(n, method).await?);
    }
    done(&p, json!({ "codes": codes }))
}

async fn dev_void(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let code = p.code.clone().unwrap_or_default();
    let refund = if p.refund.as_deref() == Some("gateway_dashboard") {
        RefundMethod::GatewayDashboard
    } else {
        RefundMethod::CashReturned
    };
    dev.void(&code, refund, "Uji pembatalan dari layar dev")
        .await?;
    done(&p, json!({ "voided": code }))
}

async fn dev_advance(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    dev.app.advance(p.minutes.unwrap_or(1).max(0) * MINUTE);
    dev.app.run_jobs().await;
    done(&p, json!({ "now_ms": dev.app.state.now_ms() }))
}

/// `state=empty` archives every live item (the S5 empty state), `state=full` restores them.
async fn dev_menu(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    let manager = dev.who(Role::Manager).await?;
    let s = &dev.app.state;
    let empty = p.state.as_deref() == Some("empty");
    let mut changed = 0;
    for item in admin_menu::list_menu_items(s, &manager)
        .await
        .map_err(fail)?
    {
        if empty && !item.archived {
            admin_menu::archive_menu_item(s, &manager, &item.id)
                .await
                .map_err(fail)?;
            changed += 1;
        } else if !empty && item.archived {
            admin_menu::restore_menu_item(s, &manager, &item.id)
                .await
                .map_err(fail)?;
            changed += 1;
        }
    }
    done(&p, json!({ "changed": changed }))
}

/// `what=outlet` saves the outlet from another session, `what=item&name=` saves an item: an
/// open form then answers EDIT_CONFLICT (the clock moves 1 s first, the fixed clock would keep
/// `updated_at`).
async fn dev_touch(State(dev): State<Arc<Dev>>, Query(p): Query<Params>) -> DevResult {
    dev.app.advance(1_000);
    if p.what.as_deref() == Some("item") {
        let manager = dev.who(Role::Manager).await?;
        let name = p.name.clone().unwrap_or_else(|| "Es Teh Manis".to_owned());
        let id = dev.app.item_id(&name).await;
        let item = admin_menu::get_menu_item(&dev.app.state, &manager, &id)
            .await
            .map_err(fail)?;
        let patch = MenuItemPatch {
            description: Some(Some(format!(
                "Diubah dari sesi lain pukul {}",
                dev.app.state.now_ms() % 100_000
            ))),
            expected_updated_at: item.updated_at,
            ..MenuItemPatch::default()
        };
        admin_menu::patch_menu_item(&dev.app.state, &manager, &id, patch)
            .await
            .map_err(fail)?;
    } else {
        let note = format!(
            "Ambil di konter depan ({}).",
            dev.app.state.now_ms() % 1_000
        );
        dev.patch(OutletSettingsPatch {
            pickup_instruction: Some(note),
            ..OutletSettingsPatch::default()
        })
        .await?;
    }
    done(&p, json!({ "touched": p.what }))
}

async fn dev_index() -> Html<String> {
    let logins = [
        (
            "Masuk sebagai Manajer",
            "/_dev/login?role=manager&next=/staff/menu",
        ),
        (
            "Masuk sebagai Pemilik",
            "/_dev/login?role=owner&next=/staff/pengaturan",
        ),
        (
            "Laporan sebagai Pemilik",
            "/_dev/login?role=owner&next=/staff/laporan",
        ),
        (
            "Masuk sebagai Kasir (403)",
            "/_dev/login?role=cashier&next=/staff/menu",
        ),
    ];
    let actions = [
        (
            "Isi laporan hari ini (43 pesanan, 2 dibatalkan)",
            "/_dev/scene?back=1",
        ),
        ("Tambah 3 pesanan sekarang", "/_dev/orders?count=3&back=1"),
        (
            "Kosongkan menu (arsipkan semua)",
            "/_dev/menu?state=empty&back=1",
        ),
        ("Pulihkan menu", "/_dev/menu?state=full&back=1"),
        (
            "Ubah outlet dari sesi lain",
            "/_dev/touch?what=outlet&back=1",
        ),
        (
            "Ubah Es Teh Manis dari sesi lain",
            "/_dev/touch?what=item&back=1",
        ),
        ("Majukan jam 10 menit", "/_dev/advance?minutes=10&back=1"),
    ];
    let page = html! {
        (maud::DOCTYPE)
        html lang="id" {
            head { meta charset="utf-8"; title { "Kontrol Uji Admin" } }
            body {
                h1 { "Kontrol uji halaman admin [Contoh Simulasi]" }
                ul { @for (label, href) in logins { li { a href=(href) { (label) } } } }
                @for (label, action) in actions {
                    form method="post" action=(action) { button type="submit" { (label) } }
                }
            }
        }
    };
    Html(page.into_string())
}

/// The login target of the 401 redirect: links to the dev sign-in (no staff names, 06 SEC-43).
async fn staff_login(Query(p): Query<Params>) -> Html<String> {
    let next = p.next.unwrap_or_else(|| "/staff/menu".to_owned());
    let page = html! {
        (maud::DOCTYPE)
        html lang="id" {
            head { meta charset="utf-8"; title { "Masuk Staf (dev)" } }
            body {
                h1 { "Masuk staf (dev)" }
                ul {
                    @for (label, role) in [("Pemilik", "owner"), ("Manajer", "manager"), ("Kasir", "cashier"), ("Dapur", "kitchen")] {
                        li { a href=(format!("/_dev/login?role={role}&next={next}")) { (label) } }
                    }
                }
            }
        }
    };
    Html(page.into_string())
}

async fn staff_logout() -> Response {
    let mut res = Redirect::to("/staff/login").into_response();
    res.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_static("pm_sid=; Path=/; Max-Age=0; HttpOnly; SameSite=Strict"),
    );
    res
}

fn dev_routes(dev: Arc<Dev>) -> Router {
    Router::new()
        .route("/_dev", get(dev_index))
        .route("/_dev/login", get(dev_login))
        .route("/_dev/scene", post(dev_scene))
        .route("/_dev/orders", post(dev_orders))
        .route("/_dev/void", post(dev_void))
        .route("/_dev/advance", post(dev_advance))
        .route("/_dev/menu", post(dev_menu))
        .route("/_dev/touch", post(dev_touch))
        .route("/staff/login", get(staff_login))
        .route("/staff/logout", post(staff_logout))
        .with_state(dev)
}

// ---- the staff routes the admin scripts call (pos-web-staff in production) ----------------------

async fn staff_stream(who: StaffSession, State(s): State<AppState>, ip: ClientIp) -> Response {
    match staff_events::staff_events(&s, &who, ip.0).await {
        Ok(res) => res,
        Err(e) => e.into_response(),
    }
}

async fn availability(
    who: RequireRole<KitchenOps>,
    State(s): State<AppState>,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<AvailabilityRequest>,
) -> Response {
    let Some(id) = MenuItemId::parse(&id) else {
        return AppError::coded(ErrorCode::NotFound).into_response();
    };
    match kitchen::set_item_availability(&s, &who, &id, req.available).await {
        Ok(v) => json_response(StatusCode::OK, &v),
        Err(e) => e.into_response(),
    }
}

/// `/uploads/{name}` (pos-server in production): only `<uuid>.jpg` names of the upload dir.
async fn upload(State(s): State<AppState>, Path(name): Path<String>) -> Response {
    if !pos_core::upload::is_upload_name(&name) {
        return StatusCode::NOT_FOUND.into_response();
    }
    match tokio::fs::read(s.config.upload_dir.join(&name)).await {
        Ok(bytes) => ([(header::CONTENT_TYPE, "image/jpeg")], bytes).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

fn staff_routes() -> Router<AppState> {
    Router::new()
        .route("/api/staff/events", get(staff_stream))
        .route(
            "/api/staff/menu-items/{id}/availability",
            post(availability),
        )
        .route("/uploads/{name}", get(upload))
}

// ---- 8.G headers -------------------------------------------------------------------------------

/// The pos-server response layer (8.G, 2.10 step 11): nosniff and same-origin referrers
/// everywhere, the CSP, frame and opener policies on HTML, the default `Permissions-Policy`
/// when a page names none, CORP on JSON and streams.
async fn headers_8g(req: Request, next: Next) -> Response {
    let api = req.uri().path().starts_with("/api/");
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    let set = |h: &mut axum::http::HeaderMap, name: &'static str, value: &'static str| {
        h.insert(
            HeaderName::from_static(name),
            HeaderValue::from_static(value),
        );
    };
    set(h, "x-content-type-options", "nosniff");
    set(h, "referrer-policy", "same-origin");
    let is_html = h
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/html"));
    if is_html {
        set(h, "content-security-policy", CSP);
        set(h, "x-frame-options", "DENY");
        set(h, "cross-origin-opener-policy", "same-origin");
    }
    if !h.contains_key("permissions-policy") {
        set(h, "permissions-policy", DEFAULT_PERMISSIONS);
    }
    if api {
        set(h, "cross-origin-resource-policy", "same-origin");
    }
    res
}

#[expect(clippy::print_stdout, reason = "dev server: prints its URLs")]
fn print_urls(port: u16) {
    let base = format!("http://127.0.0.1:{port}");
    println!("Admin (dev, demo outlet \"Kantin Demo\", 2026-11-27 10:00 WIB) on {base}");
    println!("  dev controls:     {base}/_dev");
    for (label, role, page) in [
        ("menu (manager)", "manager", "/staff/menu"),
        ("new item", "manager", "/staff/menu/baru"),
        ("option groups", "manager", "/staff/menu/opsi"),
        ("tables and QR", "manager", "/staff/meja"),
        ("QR cards (print)", "manager", "/staff/meja/cetak"),
        ("daily report", "owner", "/staff/laporan"),
        ("settings (owner)", "owner", "/staff/pengaturan"),
        ("settings (manager)", "manager", "/staff/pengaturan"),
    ] {
        println!("  {label:<18}{base}/_dev/login?role={role}&next={page}");
    }
    println!("  POST {base}/_dev/scene            a day of orders, one cash and one QRIS void");
    println!("  POST {base}/_dev/orders?count=3&pay=cash|qris");
    println!("  POST {base}/_dev/void?code=A-001&refund=cash_returned|gateway_dashboard");
    println!("  POST {base}/_dev/menu?state=empty|full");
    println!("  POST {base}/_dev/touch?what=outlet|item&name=Es%20Teh%20Manis");
    println!("  POST {base}/_dev/advance?minutes=10");
    println!("  demo PINs: owner {OWNER_PIN}, manager {MANAGER_PIN}");
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(7103);
    let origin = format!("http://127.0.0.1:{port}");
    let app =
        TestApp::with_env(&[("POS_DEMO", "1"), ("POS_PUBLIC_BASE_URL", origin.as_str())]).await;
    match pos_core::seed::seed_demo(&app.state, None).await? {
        pos_core::seed::SeedOutcome::Demo { .. } => {}
        _ => return Err("the dev database did not get the demo seed".into()),
    }
    app.add_staff("Manajer Uji", "MANAJER", Role::Manager, MANAGER_PIN)
        .await;
    let dev = Arc::new(Dev {
        app,
        keys: AtomicU64::new(1),
        orders: AtomicU64::new(0),
    });
    let router = pos_web_admin::router()
        .merge(pos_ui::assets::routes())
        .merge(staff_routes())
        .with_state(dev.app.state.clone())
        .merge(dev_routes(Arc::clone(&dev)))
        .layer(middleware::from_fn(headers_8g));
    let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).await?;
    print_urls(port);
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}
