//! The digital receipt `/r/{token}` (BUILD_SPEC 10.1 C9; 02 C9): paid, voided or refunded
//! orders only (an unpaid order answers 303 to its order page). The projection of
//! `services::ordering::receipt` carries no nickname and no line notes, on screen and in print
//! (06 SEC-83, BS-11); `assets/js/receipt.js` adds "Simpan sebagai PDF" and "Bagikan".

use axum::extract::rejection::PathRejection;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use maud::html;
use pos_core::http::{ClientIp, CustomerDevice};
use pos_core::services::{ProbeToken, ordering, token_route_for_device};
use pos_core::{
    AppState, ErrorCode, OrderSnapshot, OrderStatus, PaymentMethod, PaymentStatus, RefundStatus,
};
use pos_ui::PageMeta;
use pos_ui::components::{
    Audience, ChipKind, IdentifierKind, identifier_badge, order_status_chip, status_chip,
    totals_block,
};
use pos_ui::format::{long_date, rupiah};
use pos_ui::icons::{Icon, IconSize, IconWeight, icon_with};
use pos_ui::layout::{CustomerChrome, customer_page};

use super::{PageAssets, clock, option_text, theme_href_for};
use crate::copy::{self, fill};
use crate::http::{Cache, Index, finish, page, segment};

/// `GET /r/{token}` (5.3): `no-store`, `noindex`; 303 to `/pesanan/{token}` while unpaid.
pub(crate) async fn receipt_page(
    State(s): State<AppState>,
    ClientIp(ip): ClientIp,
    device: CustomerDevice,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    let token = segment(path);
    let found = token_route_for_device(
        &s,
        ip,
        device.presented_device_hash(),
        ProbeToken::Order(&token),
        ordering::receipt(&s, &token),
    )
    .await;
    match found {
        Ok(snapshot) => render(&s, &snapshot, &device).await,
        Err(e) if e.error_code() == ErrorCode::OrderNotPayable => {
            let mut res = StatusCode::SEE_OTHER.into_response();
            if let Ok(location) = HeaderValue::from_str(&format!("/pesanan/{token}")) {
                res.headers_mut().insert(header::LOCATION, location);
            }
            finish(res, Cache::NoStore, Index::Deny, &device)
        }
        Err(e) => super::error_page(&s, e, Index::Deny, &device),
    }
}

async fn render(s: &AppState, r: &OrderSnapshot, device: &CustomerDevice) -> Response {
    let off = r.outlet.utc_offset_minutes;
    let code = r.queue_code.clone().unwrap_or_default();
    let title = format!("Struk {code} \u{b7} {}", r.outlet.display_name);
    let assets = PageAssets::new(s, Some("receipt.js"));
    let data = serde_json::json!({ "copy": {
        "copied": copy::LINK_COPIED,
        "copy_failed": copy::LINK_COPY_FAILED,
    }});
    let mut meta = PageMeta::new(&title)
        .with_styles(&assets.styles)
        .with_scripts(&assets.scripts)
        .with_data("pm-receipt", &data)
        .with_robots("noindex");
    meta.theme_css_url = theme_href_for(s, &r.outlet.slug).await;
    let paid_at = r.paid_at.unwrap_or(r.created_at);
    let when = format!("{} {}", long_date(paid_at, off), clock(paid_at, off));
    let voided = r.status == OrderStatus::Voided;
    let refunded = r.payment_status == PaymentStatus::Refunded
        || r.refund
            .as_ref()
            .is_some_and(|f| f.status == RefundStatus::Refunded);
    let body = html! {
        article class="receipt page-pad stack" data-receipt aria-labelledby="receipt-title" {
            div class="receipt-actions cluster no-print" {
                button class="btn btn-secondary" type="button" data-action="print" {
                    (icon_with(Icon::Printer, IconWeight::Regular, IconSize::Sm, None))
                    span { (copy::SAVE_PDF) }
                }
                button class="btn btn-secondary" type="button" data-action="share" {
                    (icon_with(Icon::ShareNetwork, IconWeight::Regular, IconSize::Sm, None))
                    span { (copy::SHARE) }
                }
                p class="text-caption receipt-status" role="status" data-share-status {}
            }
            h1 class="text-heading-lg" id="receipt-title" { (copy::RECEIPT_H1) }
            p class="receipt-outlet" { (r.outlet.display_name) }
            @if r.outlet.is_demo { p class="demo-label" { (pos_ui::copy::DEMO_LABEL) } }
            dl class="receipt-meta" {
                div class="cluster cluster-between" { dt { (copy::ROW_QUEUE) } dd class="num" { (code) } }
                div class="cluster cluster-between" { dt { (copy::ROW_DATE) } dd { (when) } }
                @if let Some(table) = &r.table_label {
                    div class="cluster cluster-between" { dt { (copy::ROW_TABLE) } dd { (table) } }
                }
                div class="cluster cluster-between" { dt { (copy::ROW_MODE) } dd { (pos_ui::copy::service_mode_label(r.service_mode, Audience::Customer)) } }
            }
            div class="scroll-x" role="region" aria-label=(copy::LINES_CAPTION) tabindex="0" { table class="receipt-lines" {
                caption class="sr-only" { (copy::LINES_CAPTION) }
                thead { tr {
                    th scope="col" { (copy::COL_QTY) }
                    th scope="col" { (copy::COL_ITEM) }
                    th scope="col" class="num" { (copy::COL_PRICE) }
                } }
                tbody {
                    @for line in &r.lines {
                        tr {
                            td class="num" { (line.qty) "x" }
                            td {
                                (line.name)
                                @if !line.option_labels.is_empty() {
                                    br; span class="text-caption text-muted" { (option_text(line)) }
                                }
                            }
                            td class="num" { (rupiah(line.line_total)) }
                        }
                    }
                }
            } }
            (totals_block(&r.totals))
            div class="receipt-pay stack stack-sm" {
                p class="cluster cluster-between" {
                    span { @if r.payment_method == PaymentMethod::Qris { (copy::PAID_WITH_QRIS) } @else { (copy::PAID_IN_CASH) } }
                    @if voided {
                        (order_status_chip(OrderStatus::Voided, Audience::Customer))
                    } @else {
                        (status_chip(ChipKind::Success, Icon::CheckCircle, pos_ui::copy::payment_status_label(PaymentStatus::Paid)))
                    }
                }
                @if let Some(received) = r.cash_received {
                    p class="cluster cluster-between" { span { (copy::CASH_RECEIVED) } span class="num" { (rupiah(received)) } }
                }
                @if let Some(change) = r.change_due {
                    p class="cluster cluster-between" { span { (copy::CHANGE) } span class="num" { (rupiah(change)) } }
                }
                @if let Some(reference) = &r.payment_ref {
                    p class="cluster cluster-between" { span { (copy::PAYMENT_REF) } span class="code" { (reference) } }
                }
            }
            @if voided {
                div class="banner banner-danger" {
                    (icon_with(Icon::WarningOctagon, IconWeight::Regular, IconSize::Md, None))
                    p class="banner-title" { (copy::RECEIPT_VOIDED) }
                    div class="banner-body" {
                        @if let Some(reason) = &r.void_reason { p { (fill(copy::VOID_REASON, "alasan", reason)) } }
                        @let amount = rupiah(r.refund.as_ref().map_or(r.totals.total, |f| f.amount));
                        @if refunded {
                            @let at = r.refund.as_ref().and_then(|f| f.refunded_at).or(r.refunded_at).unwrap_or(r.server_now);
                            p { (fill(&fill(&fill(copy::RECEIPT_REFUND_DONE, "rupiah", &amount), "tanggal", &long_date(at, off)), "jam", &clock(at, off))) }
                        } @else {
                            p { (fill(copy::RECEIPT_REFUND_PENDING, "rupiah", &amount)) }
                        }
                    }
                }
            }
            p class="text-caption text-muted" { (copy::PAPERLESS) }
            a class="btn btn-ghost no-print" href=(format!("/pesanan/{}", r.public_token)) { (copy::SEE_ORDER_STATUS) }
        }
    };
    let badge = match &r.table_label {
        Some(label) => identifier_badge(IdentifierKind::Table, label),
        None => identifier_badge(IdentifierKind::Takeaway, "Bungkus"),
    };
    let chrome = CustomerChrome {
        header_extra: Some(badge),
        skip_label: None,
        hide_footer: false,
    };
    page(
        customer_page(&meta, &r.outlet, &chrome, body),
        Cache::NoStore,
        Index::Deny,
        device,
    )
}
