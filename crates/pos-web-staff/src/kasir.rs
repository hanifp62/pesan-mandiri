//! S2 Kasir: Tagihan Tunai and S3 Kasir: Pesanan Bungkus as two tabs of `/staff/kasir`
//! (BUILD_SPEC 10.2 S2, S3, D-28; 03 S2, S3). The server renders the first paint (pending
//! bills, alerts, the takeaway catalog and every static control); `kasir.js` adds the scanner
//! input, bill panel, cash calculator, re-holds, the takeaway cart, the QRIS dialog and the live
//! updates. `Permissions-Policy: camera=(self)` (8.G) so a supported browser can scan with the
//! camera.

use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use maud::{Markup, html};
use pos_core::api::{BillListItem, MenuSnapshot, StaffAlert, StaffAlerts, StaffBrief};
use pos_core::auth::CashierOps;
use pos_core::{AlertKind, AppState, ErrorCode, GatewayMode, Role, ServiceMode};
use pos_ui::components::{
    Audience, ButtonExtras, ButtonKind, ButtonSize, ButtonSpec, CardMode, CardOptions, ChipKind,
    FieldExtras, FieldKind, FieldSpec, IdentifierKind, banner, button, button_with, dialog,
    empty_state, identifier_badge, locked_dialog, menu_item_card_with, noscript_note, radio_card,
    status_chip, text_field, text_field_with,
};
use pos_ui::copy as ui_copy;
use pos_ui::format::{display_bill_code, rupiah};
use pos_ui::icons::{Icon, IconSize, IconWeight};
use pos_ui::layout::{PageMeta, PermissionsSet, StaffNav, StaffShellNav, staff_shell};
use pos_ui::theme::theme_from_headers;
use serde::Deserialize;
use serde_json::json;

use crate::common::{
    PageRole, cashier_labels, catalogue, icon_templates, staff_asset, staff_error_page, staff_page,
};
use crate::copy;
use crate::login::see_other;

/// `?tab=tagihan` (default) or `?tab=bungkus`.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct TabQuery {
    tab: Option<String>,
}

/// The two Kasir tabs (D-28).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Bills,
    Takeaway,
}

impl Tab {
    fn parse(raw: Option<&str>) -> Self {
        match raw {
            Some("bungkus") => Self::Takeaway,
            _ => Self::Bills,
        }
    }
    fn key(self) -> &'static str {
        match self {
            Self::Bills => "tagihan",
            Self::Takeaway => "bungkus",
        }
    }
}

/// `GET /staff/kasir/bungkus`: 303 to `/staff/kasir?tab=bungkus` (D-28).
pub(crate) async fn bungkus_redirect(_who: PageRole<CashierOps>) -> Response {
    see_other("/staff/kasir?tab=bungkus")
}

/// Catalogue codes whose staff wording the page modules fill from lookup data.
const PAGE_CODES: [ErrorCode; 7] = [
    ErrorCode::OrderAlreadyPaid,
    ErrorCode::BillExpired,
    ErrorCode::BillCancelled,
    ErrorCode::BillCodeInvalid,
    ErrorCode::BillNotFound,
    ErrorCode::UnavailableItemsNotAcknowledged,
    ErrorCode::TotalChanged,
];

/// Icons the page modules clone into dynamic markup (same calls as the pos-ui components).
const ICONS: [(&str, Icon, IconWeight, IconSize); 20] = [
    ("timer", Icon::Timer, IconWeight::Regular, IconSize::Xs),
    ("timer-sm", Icon::Timer, IconWeight::Regular, IconSize::Sm),
    (
        "bell-ringing",
        Icon::BellRinging,
        IconWeight::Regular,
        IconSize::Xs,
    ),
    (
        "fork-knife",
        Icon::ForkKnife,
        IconWeight::Regular,
        IconSize::Xs,
    ),
    ("bag", Icon::Bag, IconWeight::Regular, IconSize::Xs),
    (
        "prohibit",
        Icon::Prohibit,
        IconWeight::Regular,
        IconSize::Xs,
    ),
    ("check", Icon::Check, IconWeight::Regular, IconSize::Xs),
    (
        "check-circle",
        Icon::CheckCircle,
        IconWeight::Regular,
        IconSize::Md,
    ),
    (
        "warning-circle",
        Icon::WarningCircle,
        IconWeight::Regular,
        IconSize::Md,
    ),
    ("warning", Icon::Warning, IconWeight::Regular, IconSize::Md),
    ("info", Icon::Info, IconWeight::Regular, IconSize::Md),
    ("lock", Icon::LockKey, IconWeight::Regular, IconSize::Md),
    ("trash", Icon::Trash, IconWeight::Regular, IconSize::Sm),
    ("minus", Icon::Minus, IconWeight::Bold, IconSize::Sm),
    ("plus", Icon::Plus, IconWeight::Bold, IconSize::Sm),
    ("printer", Icon::Printer, IconWeight::Regular, IconSize::Sm),
    ("receipt", Icon::Receipt, IconWeight::Regular, IconSize::Sm),
    (
        "arrow-left",
        Icon::ArrowLeft,
        IconWeight::Regular,
        IconSize::Sm,
    ),
    ("money", Icon::Money, IconWeight::Regular, IconSize::Sm),
    ("x", Icon::X, IconWeight::Regular, IconSize::Md),
];

/// `GET /staff/kasir` (CashierOps; S2 and S3).
pub(crate) async fn kasir_page(
    State(s): State<AppState>,
    who: PageRole<CashierOps>,
    headers: HeaderMap,
    query: Result<Query<TabQuery>, axum::extract::rejection::QueryRejection>,
) -> Response {
    let Query(query) = query.unwrap_or_default();
    let tab = Tab::parse(query.tab.as_deref());
    let loaded = async {
        let staff = pos_core::services::auth::me(&s, &who).await?;
        let summary = pos_core::services::cashier::staff_summary(&s, &who).await?;
        let bills = pos_core::services::cashier::pending_bills(&s, &who).await?;
        let alerts = pos_core::services::alerts::staff_alerts(&s, &who).await?;
        let menu = pos_core::services::cashier::staff_menu(&s, &who).await?;
        Ok::<_, pos_core::AppError>((staff, summary, bills, alerts, menu))
    }
    .await;
    let (staff, summary, bills, alerts, menu) = match loaded {
        Ok(v) => v,
        Err(e) => return staff_error_page(e),
    };
    let theme = theme_from_headers(
        &headers,
        StaffNav::Kasir.theme_cookie(),
        StaffNav::Kasir.default_theme(),
    );
    let outlet = &staff.outlet;
    let data = json!({
        "server_now": summary.server_now,
        "utc_offset": outlet.utc_offset_minutes,
        "role": who.role,
        "simulator": outlet.gateway_mode == GatewayMode::Simulator,
        "demo": outlet.is_demo,
        "outlet_name": outlet.display_name,
        "tab": tab.key(),
        "bills": bills,
        "alerts": alerts,
        "menu": menu,
        "labels": cashier_labels(),
        "catalogue": catalogue(&PAGE_CODES),
    });
    let title = format!("Kasir \u{b7} {}", outlet.display_name);
    let styles = [staff_asset(&s, "staff.css")];
    let scripts = [staff_asset(&s, "js/kasir.js")];
    let meta = PageMeta::new(&title)
        .with_styles(&styles)
        .with_scripts(&scripts)
        .with_csrf(&who.csrf_token)
        .with_data("kasir-data", &data)
        .with_theme(theme)
        .with_body_class("ks-body")
        .with_permissions(PermissionsSet::Kasir);
    let nav = StaffShellNav::new(StaffNav::Kasir).with_summary(&summary);
    let body = page_body(
        &staff,
        tab,
        &bills.bills,
        &alerts,
        &menu,
        summary.server_now,
    );
    staff_page(staff_shell(&meta, &staff, nav, body), PermissionsSet::Kasir)
}

fn page_body(
    staff: &StaffBrief,
    tab: Tab,
    bills: &[BillListItem],
    alerts: &StaffAlerts,
    menu: &MenuSnapshot,
    server_now: i64,
) -> Markup {
    let takeaway = tab == Tab::Takeaway;
    html! {
        (noscript_note(ui_copy::NOSCRIPT_KASIR))
        div class="ks" data-kasir data-tab=(tab.key()) {
            (alerts_region(alerts, staff.role))
            div class="ks-tabs" role="tablist" aria-label=(copy::KASIR_MODES) {
                a class="ks-tab" role="tab" id="ks-tab-tagihan" href="/staff/kasir?tab=tagihan"
                    aria-controls="ks-panel-tagihan" aria-selected=(if takeaway { "false" } else { "true" })
                    tabindex=[takeaway.then_some("-1")] data-tab="tagihan" {
                    span { (copy::TAB_BILLS) }
                    span class="count-badge" data-bill-count hidden[bills.is_empty()] { (bills.len()) }
                }
                a class="ks-tab" role="tab" id="ks-tab-bungkus" href="/staff/kasir?tab=bungkus"
                    aria-controls="ks-panel-bungkus" aria-selected=(if takeaway { "true" } else { "false" })
                    tabindex=[(!takeaway).then_some("-1")] data-tab="bungkus" {
                    span { (copy::TAB_TAKEAWAY) }
                    span class="ks-tab-note" data-cart-count hidden {}
                }
            }
            section class="ks-panel ks-tagihan" id="ks-panel-tagihan" role="tabpanel"
                aria-labelledby="ks-tab-tagihan" hidden[takeaway] {
                (bills_panel(bills, server_now))
            }
            section class="ks-panel ks-bungkus" id="ks-panel-bungkus" role="tabpanel"
                aria-labelledby="ks-tab-bungkus" hidden[!takeaway] {
                (takeaway_panel(menu))
            }
        }
        (dialogs())
        div class="ks-print-only" id="ks-receipt" {}
        (icon_templates(&ICONS))
    }
}

/// The refund-needed alerts banner (10.2 S2, 06 SEC-23): one banner, whatever the count, with
/// one "Lihat Detail" (the dialog lists each payment); the line of the payment itself when there
/// is one, the count when there are more; empty and hidden when there is nothing to refund.
fn alerts_region(alerts: &StaffAlerts, role: Role) -> Markup {
    let count = alerts.alerts.len();
    let line = match alerts.alerts.as_slice() {
        [] => None,
        [one] => Some(alert_line(one)),
        _ => Some(copy::alerts_summary(count)),
    };
    html! {
        section class="ks-alerts" id="ks-alerts" aria-labelledby="ks-alerts-title" hidden[count == 0]
            data-role=(role.as_str()) {
            h2 class="sr-only" id="ks-alerts-title" { (copy::REFUNDS_TITLE) }
            div class="stack stack-sm" data-alert-list {
                @if let Some(line) = &line {
                    (banner(ChipKind::Warning, Icon::WarningCircle, line, None,
                        Some(button(&ButtonSpec::new(copy::ALERT_DETAIL).data(&[("dialog-open", "ks-alerts-dialog")])))))
                }
            }
        }
    }
}

/// "Pembayaran QRIS terlambat Rp{n} untuk pesanan {kode}. Uang pembeli perlu dikembalikan."
fn alert_line(alert: &StaffAlert) -> String {
    let code = alert
        .bill_display_code
        .as_deref()
        .or(alert.queue_code.as_deref());
    let what = match alert.kind {
        AlertKind::LatePayment => "Pembayaran QRIS terlambat",
        AlertKind::DoublePayment => "Pembayaran QRIS ganda",
    };
    let target = code.map_or_else(|| "pesanan ini".to_owned(), |c| format!("pesanan {c}"));
    format!(
        "{what} {} untuk {target}. Uang pembeli perlu dikembalikan.",
        rupiah(alert.amount)
    )
}

/// "Sisa 24 mnt" (minutes rounded up) or "Kedaluwarsa".
fn time_left(expires_at: i64, now: i64) -> (String, bool, bool) {
    let left = expires_at - now;
    if left <= 0 {
        return (ui_copy::EXPIRED.to_owned(), false, true);
    }
    let minutes = (left + 59_999) / 60_000;
    (format!("Sisa {minutes} mnt"), left <= 5 * 60_000, false)
}

/// One pending bill row (03 S2.3; `kasir.js` builds the same markup for live rows).
pub(crate) fn bill_row(bill: &BillListItem, now: i64) -> Markup {
    let display = if bill.display_code.is_empty() {
        display_bill_code(&bill.bill_code)
    } else {
        bill.display_code.clone()
    };
    let place = match (bill.service_mode, bill.table_label.as_deref()) {
        (ServiceMode::DineIn, Some(t)) => t.to_owned(),
        (mode, _) => ui_copy::service_mode_label(mode, Audience::Staff).to_owned(),
    };
    let (left, soon, expired) = time_left(bill.expires_at, now);
    let chip_kind = if expired {
        ChipKind::Neutral
    } else if soon {
        ChipKind::Warning
    } else {
        ChipKind::Neutral
    };
    html! {
        li class="ks-bill-item" {
            // the visible text is the name (WCAG 2.5.3): no aria-label, a space between parts
            button class="ks-bill" type="button" data-action="open-bill" data-order-id=(bill.order_id.as_str())
                data-code=(bill.bill_code) {
                span class="ks-bill-top" {
                    span class="ks-bill-code" { (display) }
                    " "
                    @if bill.service_mode == ServiceMode::DineIn && bill.table_label.is_some() {
                        (identifier_badge(IdentifierKind::Table, &place))
                    } @else {
                        (identifier_badge(IdentifierKind::Takeaway, &place))
                    }
                }
                " "
                span class="ks-bill-meta" {
                    @if let Some(n) = &bill.nickname { "a.n. " (n) " \u{b7} " }
                    (bill.item_count) " item"
                }
                " "
                span class="ks-bill-bottom" {
                    span class="price num" { (rupiah(bill.total)) }
                    " "
                    span data-expires-at=(bill.expires_at) { (status_chip(chip_kind, Icon::Timer, &left)) }
                }
            }
        }
    }
}

fn bills_panel(bills: &[BillListItem], now: i64) -> Markup {
    // newest first as `pending_bills` lists them (10.2 S2, core-contract 7.3)
    let code = FieldSpec {
        id: "ks-code",
        name: "code",
        label: copy::SCAN_LABEL,
        help: Some(copy::SCAN_HELP),
        maxlength: Some(200),
        inputmode: Some("text"),
        autocomplete: Some("off"),
        ..FieldSpec::default()
    };
    let amount = FieldSpec {
        id: "ks-amount",
        name: "amount_received",
        label: copy::AMOUNT_RECEIVED,
        kind: FieldKind::Money,
        inputmode: Some("numeric"),
        autocomplete: Some("off"),
        maxlength: Some(13),
        ..FieldSpec::default()
    };
    html! {
        div class="ks-work" {
            form class="ks-scan" id="ks-scan-form" role="search" novalidate data-scan-form {
                div class="ks-scan-row" {
                    (text_field_with(&code, &FieldExtras {
                        autocapitalize: Some("characters"),
                        autofocus: true,
                        enterkeyhint: Some("search"),
                        ..FieldExtras::default()
                    }))
                    div class="ks-scan-actions" {
                        (button(&ButtonSpec::new(copy::SCAN_BUTTON).submit().size(ButtonSize::Large).icon(Icon::MagnifyingGlass)))
                        (button(&ButtonSpec::new(copy::CAMERA_BUTTON).kind(ButtonKind::Ghost).icon(Icon::Camera).id("ks-camera").data(&[("action", "camera")])))
                    }
                }
                p class="field-help" id="ks-camera-hint" data-camera-hint { (copy::CAMERA_HINT) }
                div class="ks-scan-msg" id="ks-scan-msg" data-scan-msg aria-live="polite" {}
            }
            div class="ks-split" {
                section class="ks-list" aria-labelledby="ks-list-title" {
                    div class="ks-list-head" {
                        h2 class="text-heading-md" id="ks-list-title" {
                            (copy::BILLS_TITLE) " (" span data-bill-total { (bills.len()) } ")"
                        }
                        span class="text-caption text-muted" { (copy::BILLS_ORDER) }
                    }
                    ul class="ks-bills list-plain" id="ks-bills" role="list" data-bills {
                        @for bill in bills { (bill_row(bill, now)) }
                    }
                    div class="ks-bills-empty" data-bills-empty hidden[!bills.is_empty()] {
                        (empty_state(Icon::Receipt, copy::BILLS_EMPTY_TITLE, copy::BILLS_EMPTY_BODY, None))
                    }
                    p class="ks-fresh text-caption text-muted" data-bills-fresh hidden {}
                }
                section class="ks-bill-panel" id="ks-bill" aria-label="Tagihan dibuka" data-bill-panel {}
            }
        }
        aside class="ks-pay" id="ks-pay" aria-labelledby="ks-pay-title" data-pay {
            h2 class="text-heading-md" id="ks-pay-title" { (copy::PAY_TITLE) }
            p class="ks-pay-idle text-muted" data-pay-idle { (copy::PAY_IDLE) }
            form class="ks-pay-form stack" id="ks-pay-form" novalidate hidden data-pay-form {
                div class="ks-total" {
                    span class="text-ui-label text-muted" { (ui_copy::TOTAL) }
                    span class="figure-cash" data-pay-total {}
                }
                (text_field(&amount))
                div class="ks-tiles" role="group" aria-label="Uang diterima cepat" data-tiles {}
                div class="ks-change" data-change {}
                (button_with(&ButtonSpec::new("Konfirmasi Tunai").kind(ButtonKind::Primary).size(ButtonSize::Large)
                    .submit().id("ks-confirm").disabled(true).described_by("ks-confirm-reason").busy_label("Mengonfirmasi\u{2026}"),
                    &ButtonExtras::BLOCK))
                p class="field-help ks-reason" id="ks-confirm-reason" data-confirm-reason {}
            }
        }
        section class="ks-success" id="ks-success" aria-labelledby="ks-success-title" tabindex="-1" hidden data-success {}
    }
}

fn takeaway_panel(menu: &MenuSnapshot) -> Markup {
    let search = FieldSpec {
        id: "ks-search",
        name: "q",
        label: copy::SEARCH_MENU,
        kind: FieldKind::Search,
        placeholder: Some(copy::SEARCH_PLACEHOLDER),
        autocomplete: Some("off"),
        maxlength: Some(60),
        ..FieldSpec::default()
    };
    let nickname = FieldSpec {
        id: "ks-nickname",
        name: "nickname",
        label: copy::NICKNAME,
        help: Some(copy::NICKNAME_HELP),
        maxlength: Some(20),
        autocomplete: Some("off"),
        ..FieldSpec::default()
    };
    let amount = FieldSpec {
        id: "ks-cart-amount",
        name: "amount_received",
        label: copy::AMOUNT_RECEIVED,
        kind: FieldKind::Money,
        inputmode: Some("numeric"),
        autocomplete: Some("off"),
        maxlength: Some(13),
        ..FieldSpec::default()
    };
    let sellable = menu
        .categories
        .iter()
        .filter(|c| !c.items.is_empty())
        .count();
    html! {
        div class="ks-catalog" {
            div class="ks-search" {
                (text_field(&search))
                (button(&ButtonSpec::new(copy::SEARCH_CLEAR).kind(ButtonKind::Ghost).icon(Icon::X).id("ks-search-clear").data(&[("action", "clear-search")])))
            }
            div class="ks-cats" role="group" aria-label=(copy::CATEGORIES) data-categories {
                button class="ks-cat" type="button" aria-pressed="true" data-category-id="" { (copy::ALL_CATEGORIES) }
                @for c in menu.categories.iter().filter(|c| !c.items.is_empty()) {
                    button class="ks-cat" type="button" aria-pressed="false" data-category-id=(c.id.as_str()) { (c.name) }
                }
            }
            div class="item-tile-grid ks-grid" id="ks-menu" role="region" aria-label=(copy::MENU_LIST) data-menu-grid {
                @for c in &menu.categories {
                    @for item in &c.items {
                        div class="ks-tile" data-category-id=(c.id.as_str()) data-name=(item.name.to_lowercase()) data-item-id=(item.id.as_str()) {
                            (menu_item_card_with(item, CardMode::StaffPicker, &CardOptions::default()))
                        }
                    }
                }
            }
            p class="ks-menu-empty text-muted" data-menu-empty hidden[sellable > 0] { (copy::MENU_EMPTY) }
        }
        aside class="ks-cart" aria-labelledby="ks-cart-title" data-cart {
            // wide layout: the lines and the payment fields scroll in this region, and the order
            // button below it never covers one of them (R2-02)
            div class="ks-cart-body" data-cart-body {
                div class="ks-cart-head" {
                    h2 class="text-heading-md" id="ks-cart-title" { (copy::CART_TITLE) }
                    (button(&ButtonSpec::new(copy::CART_CLEAR).kind(ButtonKind::Ghost).data(&[("action", "clear-cart")]).id("ks-cart-clear").disabled(true)))
                }
                p class="text-caption text-muted" data-cart-summary { "0 item" }
                ul class="ks-cart-lines list-plain" role="list" data-cart-lines {}
                p class="ks-cart-empty text-muted" data-cart-empty { (copy::CART_EMPTY) }
                @if menu.outlet.collect_nickname {
                    (text_field(&nickname))
                }
                div class="ks-cart-totals" data-cart-totals {}
                fieldset class="fieldset ks-method" data-method {
                    legend class="field-label" { (copy::PAY_METHOD) }
                    div class="ks-method-options" {
                        (radio_card("ks-method", "cash", ui_copy::payment_method_label(pos_core::PaymentMethod::Cash), None, Icon::Money, true))
                        @if menu.outlet.qris_available {
                            (radio_card("ks-method", "qris", ui_copy::payment_method_label(pos_core::PaymentMethod::Qris), Some("Tampil di layar kasir"), Icon::QrCode, false))
                        }
                    }
                    @if !menu.outlet.qris_available {
                        p class="field-help" { "QRIS tidak tersedia di outlet ini. Pesanan bungkus dibayar tunai." }
                    }
                }
                div class="stack" data-cart-cash {
                    (text_field(&amount))
                    div class="ks-tiles" role="group" aria-label="Uang diterima cepat" data-cart-tiles {}
                    div class="ks-change" data-cart-change {}
                }
            }
            // the order button stays in view below the scrolling region (wide layout)
            div class="ks-cart-actions" {
                (button_with(&ButtonSpec::new("Buat Pesanan dan Terima Tunai").kind(ButtonKind::Primary).size(ButtonSize::Large)
                    .id("ks-cart-cash").disabled(true).described_by("ks-cart-reason").busy_label("Membuat pesanan\u{2026}").data(&[("action", "create-cash")]),
                    &ButtonExtras::BLOCK))
                (button_with(&ButtonSpec::new("Tampilkan QRIS").kind(ButtonKind::Primary).size(ButtonSize::Large)
                    .id("ks-cart-qris").disabled(true).described_by("ks-cart-reason").busy_label("Membuat QRIS\u{2026}").data(&[("action", "create-qris")]),
                    &ButtonExtras::BLOCK))
                p class="field-help ks-reason" id="ks-cart-reason" data-cart-reason {}
            }
        }
        section class="ks-success" id="ks-success-bungkus" aria-labelledby="ks-success-bungkus-title" tabindex="-1" hidden data-success-bungkus {}
    }
}

fn dialogs() -> Markup {
    let reason = FieldSpec {
        id: "ks-cancel-reason",
        name: "reason",
        label: "Alasan (opsional)",
        kind: FieldKind::TextArea { rows: 2 },
        maxlength: Some(140),
        ..FieldSpec::default()
    };
    let note = FieldSpec {
        id: "ks-opt-note",
        name: "note",
        label: "Catatan untuk dapur (opsional)",
        kind: FieldKind::TextArea { rows: 2 },
        maxlength: Some(120),
        placeholder: Some("contoh: tanpa daun bawang, saus dipisah"),
        ..FieldSpec::default()
    };
    html! {
        (dialog("ks-cancel", "Batalkan tagihan?", html! {
            div class="stack" {
                p data-cancel-text { "Pesanan tidak akan masuk ke dapur. Belum ada uang yang diterima untuk tagihan ini. Jika pembeli ingin mengubah pesanan, minta pembeli memesan ulang dari HP setelah tagihan dibatalkan." }
                (text_field(&reason))
                p class="field-error" id="ks-cancel-error" role="alert" hidden {}
            }
        }, html! {
            (button(&ButtonSpec::new("Kembali").data(&[("dialog-close", "")])))
            (button(&ButtonSpec::new("Batalkan Tagihan").kind(ButtonKind::Danger).id("ks-cancel-confirm").busy_label("Membatalkan\u{2026}").data(&[("action", "confirm-cancel")])))
        }))
        (dialog("ks-alerts-dialog", copy::REFUNDS_TITLE, html! {
            div class="stack" {
                ul class="stack list-plain" role="list" data-alert-details {}
                p class="text-muted" { "Pemilik mengembalikan uang pembeli, lalu menandainya selesai di halaman Laporan, bagian Perlu Pengembalian Uang." }
            }
        }, html! {
            (button(&ButtonSpec::new(ui_copy::CLOSE).data(&[("dialog-close", "")])))
        }))
        (dialog("ks-camera-dialog", copy::CAMERA_BUTTON, html! {
            div class="stack" {
                p { "Arahkan kamera ke QR di HP pembeli." }
                video class="ks-camera-video" id="ks-camera-video" muted playsinline aria-hidden="true" {}
                p class="field-error" id="ks-camera-error" role="alert" hidden {}
            }
        }, html! {
            (button(&ButtonSpec::new(ui_copy::CLOSE).data(&[("dialog-close", "")])))
        }))
        (dialog("ks-logout-guard", "Keluar sekarang?", html! {
            p data-guard-text {}
        }, html! {
            (button(&ButtonSpec::new("Tetap di Kasir").kind(ButtonKind::Primary).data(&[("dialog-close", "")]).id("ks-guard-stay")))
            (button(&ButtonSpec::new(ui_copy::LOGOUT).icon(Icon::SignOut).id("ks-guard-leave").data(&[("action", "leave")])))
        }))
        (dialog("ks-options", "Pilihan menu", html! {
            div class="stack" {
                p class="price num ks-opt-price" data-opt-price {}
                div class="stack" data-opt-groups {}
                (text_field(&note))
                div class="ks-opt-qty" data-opt-qty {}
            }
        }, html! {
            p class="field-help ks-reason" id="ks-opt-hint" data-opt-hint {}
            (button_with(&ButtonSpec::new("Tambah ke Pesanan").kind(ButtonKind::Primary).size(ButtonSize::Large).id("ks-opt-add")
                .described_by("ks-opt-hint").data(&[("action", "add-options")]), &ButtonExtras::BLOCK))
        }))
        (locked_dialog("ks-qris", "Pembayaran QRIS", html! {
            div class="ks-qris-body" data-qris-body {}
        }, html! {
            div class="ks-qris-actions" data-qris-actions {}
        }))
        (dialog("ks-qris-cancel", "Batalkan pesanan ini?", html! {
            p { "QRIS yang tampil tidak bisa dipakai lagi dan pesanan tidak masuk ke dapur. Bila saldo pembeli sempat terpotong, pembayarannya akan muncul sebagai peringatan di layar Kasir." }
        }, html! {
            (button(&ButtonSpec::new("Kembali").data(&[("dialog-close", "")])))
            (button(&ButtonSpec::new(ui_copy::CANCEL_ORDER).kind(ButtonKind::Danger).id("ks-qris-cancel-confirm").busy_label("Membatalkan\u{2026}").data(&[("action", "confirm-qris-cancel")])))
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pos_core::{Channel, OrderId, PaymentId};

    fn bill(nickname: Option<&str>, table: Option<&str>) -> BillListItem {
        BillListItem {
            order_id: OrderId("8d6f0f2e-2b51-4c79-9a8f-0d3e1b2c3d4e".into()),
            bill_code: "K7P4Q2".into(),
            display_code: "K7P-4Q2".into(),
            total: 38_000,
            service_mode: if table.is_some() {
                ServiceMode::DineIn
            } else {
                ServiceMode::Takeaway
            },
            table_label: table.map(str::to_owned),
            nickname: nickname.map(str::to_owned),
            item_count: 3,
            channel: Channel::QrTable,
            created_at: 0,
            expires_at: 24 * 60_000,
        }
    }

    /// The text of rendered markup with tags removed and spaces collapsed.
    fn visible_text(html: &str) -> String {
        let mut out = String::new();
        let mut in_tag = false;
        for ch in html.chars() {
            match ch {
                '<' => in_tag = true,
                '>' => in_tag = false,
                c if !in_tag => out.push(c),
                _ => {}
            }
        }
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn bill_rows_name_code_place_items_total_and_time() {
        let html = bill_row(&bill(Some("Budi"), Some("Meja 5")), 0).into_string();
        // the button's text is its name (WCAG 2.5.3): code, place, nickname, items, total, time
        assert!(!html.contains("aria-label"), "{html}");
        let text = visible_text(&html);
        assert_eq!(
            text, "K7P-4Q2 Meja 5 a.n. Budi \u{b7} 3 item Rp38.000 Sisa 24 mnt",
            "{html}"
        );
        assert!(html.contains(r#"data-code="K7P4Q2""#));
        let takeaway = bill_row(&bill(None, None), 20 * 60_000).into_string();
        assert!(takeaway.contains("Bungkus") && takeaway.contains("chip chip-warning"));
        let expired = bill_row(&bill(None, None), 25 * 60_000).into_string();
        assert!(expired.contains("Kedaluwarsa"));
    }

    #[test]
    fn alert_lines_state_the_amount_the_order_and_the_refund() {
        let alert = StaffAlert {
            kind: AlertKind::LatePayment,
            payment_id: PaymentId("p".into()),
            order_id: OrderId("o".into()),
            queue_code: None,
            bill_display_code: Some("K7P-4Q2".into()),
            amount: 27_000,
            at: 0,
            payment_ref: None,
        };
        assert_eq!(
            alert_line(&alert),
            "Pembayaran QRIS terlambat Rp27.000 untuk pesanan K7P-4Q2. Uang pembeli perlu dikembalikan."
        );
        let double = StaffAlert {
            kind: AlertKind::DoublePayment,
            bill_display_code: None,
            queue_code: None,
            ..alert
        };
        assert!(alert_line(&double).contains("ganda Rp27.000 untuk pesanan ini."));
    }

    #[test]
    fn refund_alerts_share_one_banner_and_one_detail_button() {
        let alert = |code: &str| StaffAlert {
            kind: AlertKind::LatePayment,
            payment_id: PaymentId(format!("p-{code}")),
            order_id: OrderId(format!("o-{code}")),
            queue_code: None,
            bill_display_code: Some(code.into()),
            amount: 27_000,
            at: 0,
            payment_ref: None,
        };
        let region = |alerts: Vec<StaffAlert>| {
            alerts_region(
                &StaffAlerts {
                    server_now: 0,
                    alerts,
                },
                Role::Cashier,
            )
            .into_string()
        };
        let none = region(Vec::new());
        assert!(
            none.contains("hidden") && !none.contains("banner-warning"),
            "{none}"
        );
        let one = region(vec![alert("K7P-4Q2")]);
        assert_eq!(one.matches("Lihat Detail").count(), 1, "{one}");
        // L-02 (UX-21): pos-ui's banner keeps the bill code on one line in a code-keep span
        assert!(
            one.contains(
                r#"terlambat Rp27.000 untuk pesanan <span class="code-keep">K7P-4Q2</span>."#
            ),
            "{one}"
        );
        // UX-07: four late payments are one banner with one button, not four of each
        let many = region(vec![alert("A"), alert("B"), alert("C"), alert("D")]);
        assert_eq!(many.matches("Lihat Detail").count(), 1, "{many}");
        assert_eq!(many.matches("banner banner-warning").count(), 1, "{many}");
        assert!(many.contains(&copy::alerts_summary(4)), "{many}");
        assert!(!many.contains("payment-id"), "{many}");
    }

    #[test]
    fn tabs_default_to_bills() {
        assert_eq!(Tab::parse(None), Tab::Bills);
        assert_eq!(Tab::parse(Some("bungkus")), Tab::Takeaway);
        assert_eq!(Tab::parse(Some("lain")), Tab::Bills);
    }
}
