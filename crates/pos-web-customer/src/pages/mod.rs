//! Server-rendered customer pages (BUILD_SPEC 10.1): every page is complete HTML at first paint
//! (the table badge, the menu, the order state), so the page modules under `assets/js/` only add
//! behavior. Shared pieces live here: the asset URLs of a page, the tenant theme link, time
//! formats and the order summary.

pub(crate) mod history;
pub(crate) mod landing;
pub(crate) mod menu;
pub(crate) mod offline;
pub(crate) mod order;
pub(crate) mod privacy;
pub(crate) mod receipt;

use axum::http::header;
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};
use pos_core::http::CustomerDevice;
use pos_core::{AppError, AppState, OrderLine, OrderSnapshot};
use pos_ui::assets::asset_url;
use pos_ui::components::{ButtonKind, ButtonSize, link_button, totals_block};
use pos_ui::format::{hhmm, rupiah};
use pos_ui::layout::{bare_shell, logo_mark};
use pos_ui::{PageError, PageMeta};

use crate::SURFACE;
use crate::copy;
use crate::http::{Index, page_with_status};

/// The stylesheet and the entry module of a page (9.8: one entry module per page; it imports
/// the pos-ui modules relatively).
pub(crate) struct PageAssets {
    /// `customer.css`.
    pub(crate) styles: Vec<String>,
    /// The page's entry module, when it has one.
    pub(crate) scripts: Vec<String>,
}

impl PageAssets {
    /// `customer.css` plus `js/{module}` (or no module).
    pub(crate) fn new(s: &AppState, module: Option<&str>) -> Self {
        let v = s.asset_version();
        Self {
            styles: vec![asset_url(v, SURFACE, "customer.css")],
            scripts: module
                .map(|m| vec![asset_url(v, SURFACE, &format!("js/{m}"))])
                .unwrap_or_default(),
        }
    }
}

/// `/api/outlets/{slug}/theme.css?v=...` when the tenant chose its own action color (DESIGN
/// 2.3). The default color is already in `tokens.css`, so the default outlet saves one
/// render-blocking request (02 4.1).
pub(crate) fn theme_href(slug: &str, brand_hex: &str) -> Option<String> {
    let custom = !brand_hex.eq_ignore_ascii_case(pos_ui::brand::DEFAULT_ACTION)
        && pos_ui::brand::is_valid_hex(brand_hex);
    custom.then(|| {
        format!(
            "/api/outlets/{slug}/theme.css?v={}",
            brand_hex.trim_start_matches('#').to_ascii_lowercase()
        )
    })
}

/// The tenant theme link for pages that only know the outlet slug (one read of the outlet's
/// color through `services::menu_query::theme_css`).
pub(crate) async fn theme_href_for(s: &AppState, slug: &str) -> Option<String> {
    match pos_core::services::menu_query::theme_css(s, slug).await {
        Ok((hex, _)) => theme_href(slug, &hex),
        Err(_) => None,
    }
}

/// The C-26 demo banner at the top of a bare page in demo mode (BUILD_SPEC 2.7, 7.7, 06
/// SEC-25: every demo page shows it). Pages with an outlet get it from `customer_page` when
/// the outlet is a demo one; here it sits inside `<main>`, so landmark navigation reaches it.
pub(crate) fn demo_notice(s: &AppState) -> Markup {
    html! {
        @if s.config.demo { (pos_ui::components::demo_banner()) }
    }
}

/// A service error of a page route as a customer recovery page: [`recovery_page`] without
/// anything between the message and its exits.
pub(crate) fn error_page(
    s: &AppState,
    err: AppError,
    index: Index,
    device: &CustomerDevice,
) -> Response {
    recovery_page(s, err, index, device, None)
}

/// The recovery page of a page route that failed (an unknown order, receipt, table QR or
/// outlet, a throttled token, a busy server): the catalogue text with its first sentence as
/// the page's `<h1>` (10.0: one per view), the C-26 banner in demo mode (2.7, 7.7, 06 SEC-25),
/// `extra` (the 404's outlet list), "Muat Ulang Halaman" when a retry may help, "Lihat Pesanan
/// Saya" and the cashier hint. A token page also says `noindex` in a meta tag (5.3, 06
/// SEC-05). The status, `Retry-After` and the server log line are those of `pos_ui::PageError`,
/// so the answer matches the other surfaces; always `no-store`.
pub(crate) fn recovery_page(
    s: &AppState,
    err: AppError,
    index: Index,
    device: &CustomerDevice,
    extra: Option<Markup>,
) -> Response {
    let code = err.error_code();
    let message = pos_ui::copy::app_error_message(&err);
    let reference = PageError::from(err).into_response();
    let (title, rest) = pos_ui::copy::split_message(&message);
    let title = title.trim_end_matches('.');
    let retry = code.retryable() || code.status().is_server_error();
    let first = if retry || extra.is_some() {
        ButtonKind::Secondary
    } else {
        ButtonKind::Primary
    };
    let page_title = format!("{title} \u{b7} Pesan Mandiri");
    let assets = PageAssets::new(s, None);
    let mut meta = PageMeta::new(&page_title).with_styles(&assets.styles);
    if index == Index::Deny {
        meta = meta.with_robots("noindex");
    }
    let body = html! {
        (demo_notice(s))
        div class="bare-card stack stack-lg" data-recovery=(code.as_str()) {
            (logo_mark(Some("Pesan Mandiri")))
            h1 class="text-heading-lg" { (title) }
            @if !rest.is_empty() { p { (rest) } }
            @if let Some(extra) = extra { (extra) }
            @if retry {
                (link_button(pos_ui::copy::RELOAD_PAGE, "", ButtonKind::Primary, ButtonSize::Large))
            }
            (link_button(pos_ui::copy::MY_ORDERS, "/riwayat", first, ButtonSize::Large))
            p class="text-muted text-caption" { (pos_ui::copy::ASK_CASHIER) }
        }
    };
    let mut res = page_with_status(reference.status(), bare_shell(&meta, body), index, device);
    if let Some(v) = reference.headers().get(header::RETRY_AFTER) {
        res.headers_mut().insert(header::RETRY_AFTER, v.clone());
    }
    res
}

/// Outlet-local `HH.MM` of a timestamp (3.7).
pub(crate) fn clock(ms: i64, utc_offset_minutes: i32) -> String {
    hhmm(ms, utc_offset_minutes)
}

/// The option labels of a line ("Level 2, Telur ceplok").
pub(crate) fn option_text(line: &OrderLine) -> String {
    line.option_labels.join(", ")
}

/// The ordered lines and the honest totals inside a `<details>` disclosure (02 C4 to C6 "Lihat
/// rincian pesanan"). Notes show only on the token holder's own pages, never on the receipt.
pub(crate) fn order_details(s: &OrderSnapshot, summary_template: &str, show_notes: bool) -> Markup {
    let summary = copy::fill(summary_template, "n", &s.totals.item_count.to_string());
    html! {
        details class="order-details" {
            summary { (summary) }
            ul class="order-lines list-plain stack stack-sm" {
                @for line in &s.lines {
                    li class="order-line" {
                        span class="order-line-qty num" { (line.qty) "x" }
                        span class="order-line-main" {
                            span class="order-line-name" { (line.name) }
                            @if !line.option_labels.is_empty() {
                                span class="text-caption text-muted" { (option_text(line)) }
                            }
                            @if show_notes {
                                @if let Some(note) = &line.note {
                                    span class="text-caption text-muted" { (copy::NOTE_LABEL_SHORT) " " (note) }
                                }
                            }
                        }
                        span class="price num" { (rupiah(line.line_total)) }
                    }
                }
            }
            (totals_block(&s.totals))
        }
    }
}
