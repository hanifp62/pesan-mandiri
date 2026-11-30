//! The order document `/pesanan/{token}` (BUILD_SPEC 10.1 C4 to C7; 02 C4 to C7) and its two
//! images. One server render per state (`view::OrderView`); `assets/js/order.js` follows the
//! order stream: the paid transition and every tracking step happen in place (the audio
//! unlocked on this page survives them, 02 1.2), any other state change reloads the document.

use axum::extract::rejection::PathRejection;
use axum::extract::{Path, State};
use axum::http::{HeaderName, HeaderValue};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};
use pos_core::error::ErrorSurface;
use pos_core::http::{ClientIp, CustomerDevice, PresentedDevice};
use pos_core::services::ordering::{self, QrImageSource};
use pos_core::services::{ProbeToken, token_route_for_device};
use pos_core::{
    AlertKind, AppError, AppState, AttemptStatus, CancelledBy, ErrorCode, GatewayMode,
    OrderSnapshot, OrderStatus, PaymentMethod, RefundStatus, ServiceMode,
};
use pos_ui::PageMeta;
use pos_ui::components::{
    Audience, ButtonExtras, ButtonKind, ButtonSize, ButtonSpec, ChipKind, IdentifierKind,
    ProgressStep, SkeletonKind, StepState, banner, bill_code, button_with, connection_banner,
    countdown, demo_panel, dialog, identifier_badge, order_status_chip, progress_steps, qr_figure,
    queue_hero, skeleton, switch_plain,
};
use pos_ui::format::rupiah;
use pos_ui::icons::{Icon, IconSize, IconWeight, icon_with};
use pos_ui::layout::{CustomerChrome, customer_page};

use super::{PageAssets, clock, order_details, theme_href_for};
use crate::copy::{self, fill};
use crate::http::{Cache, Index, noindex, page, segment, token_file};
use crate::view::OrderView;

/// `GET /pesanan/{token}`: the order as its token holder sees it (public status, 3.4.6).
/// `no-store`, `noindex` (header and meta, 06 SEC-05), 404 `ORDER_NOT_FOUND` under
/// `TokenProbe`.
pub(crate) async fn order_page(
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
        ordering::order_snapshot(&s, &token),
    )
    .await;
    match found {
        Ok(snapshot) => render(&s, &snapshot, &device).await,
        Err(e) => super::error_page(&s, e, Index::Deny, &device),
    }
}

/// `GET /pesanan/{token}/qris.png`: the active charge as a 1-bit PNG of at least 768 px with a
/// 4-module quiet zone (`pos_ui::qr::qr_png`), or the gateway PNG of the 7.1 fallback. 404
/// without an active charge.
pub(crate) async fn qris_png(
    State(s): State<AppState>,
    ClientIp(ip): ClientIp,
    PresentedDevice(dev): PresentedDevice,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    let token = segment(path);
    let source = token_route_for_device(
        &s,
        ip,
        dev.as_deref(),
        ProbeToken::Order(&token),
        ordering::qris_image(&s, &token),
    )
    .await;
    match source {
        Ok(QrImageSource::Payload(payload)) => match pos_ui::qr::qr_png(&payload, 768) {
            Some(png) => token_file("image/png", png),
            None => AppError::internal("qris payload does not fit a QR code").into_response(),
        },
        Ok(QrImageSource::Png(png)) => token_file("image/png", png),
        Err(e) => noindex(e.into_response()),
    }
}

/// `GET /pesanan/{token}/bill.svg`: the `PM-K7P-4Q2` bill QR (`qr_svg(payload, 320)`, D-12).
/// 404 unless the order is an unpaid customer cash bill.
pub(crate) async fn bill_svg(
    State(s): State<AppState>,
    ClientIp(ip): ClientIp,
    PresentedDevice(dev): PresentedDevice,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    let token = segment(path);
    let payload = token_route_for_device(
        &s,
        ip,
        dev.as_deref(),
        ProbeToken::Order(&token),
        ordering::bill_payload(&s, &token),
    )
    .await;
    match payload {
        Ok(payload) => match pos_ui::qr::qr_svg(&payload, 320) {
            Some(svg) => {
                let mut res = token_file("image/svg+xml", svg.into_string().into_bytes());
                res.headers_mut().insert(
                    HeaderName::from_static("content-security-policy"),
                    HeaderValue::from_static("default-src 'none'"),
                );
                res
            }
            None => AppError::internal("bill payload does not fit a QR code").into_response(),
        },
        Err(e) => noindex(e.into_response()),
    }
}

/// Demo controls are rendered only where the demo settlement routes exist (06 SEC-25, 7.7).
fn demo_controls(s: &AppState, snapshot: &OrderSnapshot) -> bool {
    s.config.demo_payments_enabled() && snapshot.outlet.gateway_mode == GatewayMode::Simulator
}

/// `"{status}: {kode} · {outlet}"`, `"Bayar QRIS · {outlet}"` and so on (02 2.5).
fn page_title(view: OrderView, s: &OrderSnapshot) -> String {
    let outlet = &s.outlet.display_name;
    let code = s.queue_code.as_deref().unwrap_or_default();
    match view {
        OrderView::QrisCreating | OrderView::QrisPending | OrderView::QrisExpiring => {
            format!("Bayar QRIS \u{b7} {outlet}")
        }
        OrderView::QrisError => format!("{} \u{b7} {outlet}", copy::QRIS_FAILED_TITLE),
        OrderView::CashPending => format!("Kode tagihan \u{b7} {outlet}"),
        OrderView::TrackingQueued
        | OrderView::TrackingPreparing
        | OrderView::TrackingReady
        | OrderView::TrackingCompleted => {
            let label = pos_ui::copy::order_status_label(s.status, Audience::Customer);
            format!("{label}: {code} \u{b7} {outlet}")
        }
        OrderView::FinalPaymentFailed => {
            format!("{} \u{b7} {outlet}", copy::PAYMENT_FAILED_H1)
        }
        OrderView::FinalQrisExpired => format!("{} \u{b7} {outlet}", copy::QRIS_EXPIRED_H1),
        OrderView::FinalCashExpired => format!("{} \u{b7} {outlet}", copy::CASH_EXPIRED_H1),
        OrderView::FinalCancelled => format!("{} \u{b7} {outlet}", copy::CANCELLED_H1),
        OrderView::FinalVoided => format!("{} \u{b7} {outlet}", copy::VOIDED_H1),
        OrderView::FinalLatePayment => format!("{} \u{b7} {outlet}", copy::LATE_H1),
        OrderView::FinalReplaced => format!("{} \u{b7} {outlet}", copy::REPLACED_H1),
        OrderView::FinalUnknown => format!("{} \u{b7} {outlet}", copy::UNKNOWN_H1),
    }
}

/// The strings `order.js` composes at runtime (kept here, next to the rest of the copy).
fn script_copy(s: &OrderSnapshot) -> serde_json::Value {
    serde_json::json!({
        "paid_status": "Pembayaran diterima. Nomor antreanmu {kode}.",
        "ready_alert": "Pesanan {kode} siap diambil.",
        "not_yet": "Belum ada pembayaran masuk. Diperiksa pukul {jam}.",
        "dont_pay_twice": "Sudah bayar? Tunggu sebentar, jangan bayar lagi. Status diperbarui otomatis.",
        "expiring": copy::CHECKING_LAST,
        "already_paid_qris": "Pembayaran QRIS sudah diterima. Tidak perlu bayar tunai.",
        "already_paid_cash": "Kasir sudah menerima pembayaran tunai. Tidak perlu bayar QRIS.",
        "name_forgotten": "Nama panggilan dihapus dari pesanan ini. Pesanan dan pembayaran tidak berubah.",
        "sound_enable": copy::SOUND_ENABLE,
        "sound_enable_plain": "Aktifkan Bunyi",
        "sound_on": "Bunyi aktif. Pastikan volume HP menyala.",
        "sound_test": copy::SOUND_TEST,
        "sound_locked": "Bunyi belum aktif. Ketuk di mana saja di halaman ini untuk menyalakannya.",
        "sound_unsupported": "Bunyi tidak bisa diputar di browser ini. Pantau layar antrean dan halaman ini.",
        "notif_on": "Notifikasi aktif.",
        "notif_denied": "Notifikasi diblokir. Izinkan lewat pengaturan browser jika ingin memakainya.",
        "notif_title": copy::READY_TITLE,
        "notif_body": "Ambil di konter pengambilan.",
        "extended": "Waktu ditambah. Kode berlaku sampai pukul {jam}.",
        "save_downloaded": "Gambar QR tersimpan di folder Unduhan. Pilih gambar ini dari galeri atau file di aplikasi pembayaranmu.",
        "save_error": "Gambar QR gagal disimpan. Tekan lama gambar QR, atau bayar dari HP lain.",
        "confirm_total": "Pesan dengan Total {rupiah}",
        "back_to_cart": "Kembali ke Keranjang",
        // 02 c7.retry_error, made honest for a lost answer (pos-ui api.js NETWORK_ERROR and
        // TIMEOUT): the new order may already exist, and the same button replays its key.
        "retry_error": "Pesanan baru belum terkonfirmasi karena koneksi bermasalah. Belum ada pembayaran. Coba lagi dengan tombol yang sama, pesanan tidak akan dobel.",
        // C-05 offers takeaway when the table takes no more orders (order.js `tableGone`).
        "takeaway": copy::ORDER_TAKEAWAY_AT_COUNTER,
        // The reload guard held a stream-driven reload (order.js): the page is behind.
        "stale": "Status pesanan sudah berubah. Muat ulang halaman untuk melihat status terbaru.",
        "reload": pos_ui::copy::RELOAD_PAGE,
        "qris_down": copy::QRIS_DOWN_AFTER_QR,
        "title_track": format!("{{status}}: {{kode}} \u{b7} {}", s.outlet.display_name),
        "h_queued": copy::H1_QUEUED,
        "h_preparing": copy::H1_PREPARING,
        "h_ready": copy::H1_READY,
        "h_completed": copy::H1_COMPLETED,
        "ahead": copy::AHEAD,
        "ahead_zero": copy::AHEAD_ZERO,
        "ready_title": copy::READY_TITLE,
        "paid_qris": copy::PAID_QRIS,
        "paid_cash": copy::PAID_CASH,
        "redundancy": copy::REDUNDANCY,
        "sr_preparing": "Pesanan {kode} sedang disiapkan.",
    })
}

/// The tracking headline of a status (02 C6 table).
fn headline(status: OrderStatus) -> &'static str {
    match status {
        OrderStatus::Preparing => copy::H1_PREPARING,
        OrderStatus::Ready => copy::H1_READY,
        OrderStatus::Completed => copy::H1_COMPLETED,
        OrderStatus::PendingPayment
        | OrderStatus::Queued
        | OrderStatus::Cancelled
        | OrderStatus::Voided => copy::H1_QUEUED,
    }
}

/// The four steps (Lunas, Disiapkan, Siap Diambil, Selesai) with their times (10.1 C6).
fn steps(s: &OrderSnapshot, status: OrderStatus) -> Markup {
    let off = s.outlet.utc_offset_minutes;
    let time = |t: Option<i64>| t.map(|ms| clock(ms, off));
    let paid = time(s.paid_at);
    let preparing = time(s.preparing_at);
    let ready = time(s.ready_at);
    let done = time(s.completed_at);
    let rank = match status {
        OrderStatus::Preparing => 1,
        OrderStatus::Ready => 2,
        OrderStatus::Completed => 4,
        OrderStatus::PendingPayment
        | OrderStatus::Queued
        | OrderStatus::Cancelled
        | OrderStatus::Voided => 0,
    };
    let state = |i: usize| {
        if i == 0 || i < rank {
            StepState::Done
        } else if i == rank {
            StepState::Current
        } else {
            StepState::Upcoming
        }
    };
    let list = [
        ProgressStep {
            label: copy::STEP_PAID,
            time: paid.as_deref(),
            state: if s.paid_at.is_some() {
                StepState::Done
            } else {
                StepState::Upcoming
            },
        },
        ProgressStep {
            label: copy::STEP_PREPARING,
            time: preparing.as_deref(),
            state: state(1),
        },
        ProgressStep {
            label: copy::STEP_READY,
            time: ready.as_deref(),
            state: state(2),
        },
        ProgressStep {
            label: copy::STEP_DONE,
            time: done.as_deref(),
            state: state(3),
        },
    ];
    progress_steps(&list)
}

fn ahead_text(count: Option<i64>) -> Option<String> {
    count.map(|n| {
        if n <= 0 {
            copy::AHEAD_ZERO.to_owned()
        } else {
            fill(copy::AHEAD, "n", &n.to_string())
        }
    })
}

/// The late or double payment banner (C-09) with its proof of payment.
fn late_payment(s: &OrderSnapshot) -> Markup {
    let Some(late) = &s.late_payment else {
        return html! {};
    };
    let text = match (late.kind, late.status) {
        (AlertKind::LatePayment, RefundStatus::Pending) => copy::LATE_PENDING,
        (AlertKind::LatePayment, RefundStatus::Refunded) => copy::LATE_REFUNDED,
        (AlertKind::DoublePayment, RefundStatus::Pending) => copy::DOUBLE_PENDING,
        (AlertKind::DoublePayment, RefundStatus::Refunded) => copy::DOUBLE_REFUNDED,
    };
    let (title, rest) = pos_ui::copy::split_message(text);
    let status = match late.status {
        RefundStatus::Pending => copy::REFUND_WAITING,
        RefundStatus::Refunded => copy::REFUND_DONE,
    };
    html! {
        div class="banner banner-warning late-banner" data-late {
            (icon_with(Icon::WarningCircle, IconWeight::Regular, IconSize::Md, None))
            p class="banner-title" { (title) }
            div class="banner-body" {
                p { (rest) }
                details class="proof" {
                    summary { (copy::SHOW_PROOF) }
                    dl class="proof-list" {
                        div class="cluster cluster-between" { dt { (copy::PROOF_AMOUNT) } dd class="num" { (rupiah(late.amount)) } }
                        div class="cluster cluster-between" { dt { (copy::PROOF_TIME) } dd class="num" { (clock(late.paid_at, s.outlet.utc_offset_minutes)) } }
                        @if let Some(r) = &late.payment_ref {
                            div class="cluster cluster-between" { dt { (copy::PROOF_REF) } dd class="code" { (r) } }
                        }
                        div class="cluster cluster-between" { dt { (copy::PROOF_STATUS) } dd { (status) } }
                    }
                }
            }
        }
    }
}

/// The offline banner of C4 and C5 (02 `c4.offline`, `c5.offline`): `customer.css` shows it
/// while the browser is offline (`.is-offline`, set by `order.js`) or while the order stream
/// reconnects (the pos-ui connection banner is visible); otherwise it stays out of the page.
fn offline_banner(text: &str) -> Markup {
    let (title, rest) = pos_ui::copy::split_message(text);
    html! {
        div class="when-offline when-down" {
            (banner(ChipKind::Warning, Icon::WifiSlash, title, Some(rest), None))
        }
    }
}

/// A confirm dialog whose safe choice comes first and takes the initial focus (02 C4, C5).
fn confirm(
    id: &str,
    title: &str,
    body: &str,
    keep: &str,
    go: &str,
    action: &str,
    danger: bool,
) -> Markup {
    let go_class = if danger {
        "btn btn-danger"
    } else {
        "btn btn-primary"
    };
    dialog(
        id,
        title,
        html! { p { (body) } },
        html! {
            button class="btn btn-secondary" type="button" data-dialog-close autofocus { (keep) }
            button class=(go_class) type="button" data-action=(action) {
                span class="spinner" aria-hidden="true" {}
                span class="btn-label" { (go) }
            }
        },
    )
}

/// C4: the QRIS charge (pending, creating, deadline reached, failed).
fn qris_view(s: &OrderSnapshot, view: OrderView, demo: bool) -> Markup {
    let total = rupiah(s.totals.total);
    let token = &s.public_token;
    let png = format!("/pesanan/{token}/qris.png");
    let file = format!("qris-{}-{}.png", s.outlet.slug, s.totals.total);
    let merchant = s
        .qris
        .as_ref()
        .and_then(|q| q.merchant_name.clone())
        .map(|m| m.to_uppercase());
    let alt = if demo {
        copy::DEMO_QR_ALT.to_owned()
    } else {
        fill(
            &fill(copy::QR_ALT, "rupiah", &total),
            "payee",
            merchant.as_deref().unwrap_or(&s.outlet.display_name),
        )
    };
    // C-07 (or the GATEWAY_REJECTED text): both say no balance was taken, which is honest
    // because this view exists only while no QR of the order was ever shown (view::OrderView).
    let failure = s
        .payment_error
        .as_ref()
        .map_or(ErrorCode::GatewayUnavailable, |e| e.code)
        .message(ErrorSurface::Customer);
    let heading = if view == OrderView::QrisError {
        copy::QRIS_FAILED_TITLE
    } else {
        copy::QRIS_H1
    };
    html! {
        section class="view stack" data-view="qris" aria-labelledby="qris-title" {
            h1 class="text-heading-lg" id="qris-title" tabindex="-1" { (heading) }
            @match view {
                OrderView::QrisError => {
                    div class="state state-error" role="alert" data-error-code=[s.payment_error.as_ref().map(|e| e.code.as_str())] {
                        div class="state-icon" { (icon_with(Icon::WarningCircle, IconWeight::Regular, IconSize::Lg, None)) }
                        p class="state-body" { (failure) }
                        div class="state-actions" {
                            button class="btn btn-primary btn-lg btn-block" type="button" data-action="to-cash" {
                                span class="spinner" aria-hidden="true" {}
                                span class="btn-label" { (pos_ui::copy::PAY_AT_CASHIER) }
                            }
                            // A rejected charge (not retryable, GATEWAY_REJECTED) would fail again.
                            @if s.qris_available && s.payment_error.as_ref().is_none_or(|e| e.retryable) {
                                button class="btn btn-secondary btn-lg btn-block" type="button" data-action="retry-qris" {
                                    span class="spinner" aria-hidden="true" {}
                                    span class="btn-label" { (copy::RETRY_QRIS) }
                                }
                            }
                        }
                    }
                }
                OrderView::QrisCreating => {
                    (skeleton(SkeletonKind::OrderCard, copy::CREATING_QRIS))
                    p class="text-muted" data-creating-slow hidden { (copy::CREATING_SLOW) }
                }
                _ => {
                    div class="pay-amount" {
                        p class="pay-amount-value num" { (total) }
                        p class="text-caption text-muted" { (copy::AMOUNT_NOTE) }
                    }
                    @if let Some(q) = &s.qris {
                        (countdown("qris-countdown", q.expires_at, s.server_now, copy::PAY_WITHIN))
                    }
                    p class="text-caption time-warning" { (copy::TIME_WARNING) }
                    div class="stack" data-qr-block hidden[view == OrderView::QrisExpiring] {
                        (qr_figure(&png, &alt, None))
                        @if let Some(m) = &merchant {
                            div class="payee" {
                                p class="text-caption text-muted" { (copy::PAYEE_LABEL) }
                                p class="payee-name" { (m) }
                                p class="text-caption" {
                                    (fill(&fill(copy::MERCHANT_CHECK, "merchant", m), "rupiah", &total))
                                }
                            }
                        }
                        a class="btn btn-primary btn-lg btn-block" href=(png) download=(file) data-action="save-qr" {
                            (icon_with(Icon::DownloadSimple, IconWeight::Regular, IconSize::Sm, None))
                            span class="btn-label" { (copy::SAVE_QR) }
                        }
                        p class="text-caption text-muted" { (copy::LONG_PRESS) }
                        section class="stack stack-sm" aria-labelledby="qris-steps-title" {
                            h2 class="text-heading-md" id="qris-steps-title" { (copy::QRIS_STEPS_TITLE) }
                            ol class="how-to" { @for step in copy::QRIS_STEPS { li { (step) } } }
                            p class="text-caption text-muted" { (copy::OTHER_PHONE) }
                        }
                    }
                    p class="pay-status" role="status" data-pay-status {
                        @if view == OrderView::QrisExpiring { (copy::CHECKING_LAST) } @else { (copy::WAITING) }
                    }
                    (offline_banner(copy::C4_OFFLINE))
                    p class="text-caption" data-pay-note hidden {}
                    // Offline, `order.js` disables the check and makes this visible reason its
                    // description (AC-C4-09); online the reason is display none and the button
                    // has no description, so a working button is never described as blocked.
                    button class="btn btn-secondary btn-lg btn-block" type="button" data-action="check" {
                        span class="spinner" aria-hidden="true" {}
                        span class="btn-label" { (copy::CHECK_STATUS) }
                    }
                    p class="text-caption when-offline when-down" id="check-why" { (copy::C4_CHECK_DISABLED) }
                }
            }
            div data-action-msg {}
            (order_details(s, copy::ORDER_DETAILS, true))
            div class="exit-actions stack stack-sm" {
                @if view != OrderView::QrisError {
                    button class="btn btn-ghost btn-block" type="button" data-dialog-open="dlg-to-cash" { (pos_ui::copy::PAY_AT_CASHIER) }
                }
                button class="btn btn-danger-ghost btn-block" type="button" data-dialog-open="dlg-cancel" { (pos_ui::copy::CANCEL_ORDER) }
            }
            @if demo && view != OrderView::QrisError {
                (demo_panel(html! {
                    p class="text-caption" { (copy::DEMO_BODY) }
                    div class="btn-row" {
                        button class="btn btn-secondary" type="button" data-action="demo-settle" {
                            span class="spinner" aria-hidden="true" {}
                            span class="btn-label" { (copy::DEMO_SETTLE) }
                        }
                        button class="btn btn-secondary" type="button" data-action="demo-fail" {
                            span class="spinner" aria-hidden="true" {}
                            span class="btn-label" { (copy::DEMO_FAIL) }
                        }
                    }
                }))
            }
        }
        (confirm("dlg-to-cash", copy::TO_CASH_TITLE, copy::TO_CASH_BODY, copy::KEEP_QRIS, copy::SWITCH_TO_CASH, "to-cash", false))
        (confirm("dlg-cancel", copy::CANCEL_TITLE, copy::CANCEL_BODY_QRIS, copy::GO_BACK, pos_ui::copy::CANCEL_ORDER, "cancel", true))
    }
}

/// C5: the cash bill code and its QR on one white panel, the amount, the deadline with the
/// extension, the D-09 line after a gateway-down switch, and the exits.
fn cash_view(s: &OrderSnapshot) -> Markup {
    let Some(bill) = &s.bill else {
        return html! {};
    };
    let total = rupiah(s.totals.total);
    let off = s.outlet.utc_offset_minutes;
    let svg = format!("/pesanan/{}/bill.svg", s.public_token);
    // D-09: while the disabled QRIS may still settle, the page says "Jangan bayar QRIS lagi",
    // so it offers no way back to QRIS (7.4 step 4).
    let to_qris = s.switchable_to == Some(PaymentMethod::Qris) && !s.qris_disabled_notice;
    html! {
        section class="view stack" data-view="cash" aria-labelledby="cash-title" {
            h1 class="text-heading-lg" id="cash-title" tabindex="-1" { (copy::CASH_H1) }
            @if s.qris_disabled_notice {
                (banner(ChipKind::Warning, Icon::Prohibit, copy::QRIS_DISABLED_NOTICE, None, None))
            }
            div class="bill-panel" {
                img class="bill-qr" src=(svg) alt=(fill(copy::BILL_QR_ALT, "kode", &bill.display_code)) width="224" height="224";
                (bill_code(&bill.display_code))
            }
            p class="pay-row cluster cluster-between" { span { (copy::PAY_CASH) } (pos_ui::price(s.totals.total)) }
            p class="deadline cluster" data-deadline {
                (icon_with(Icon::Clock, IconWeight::Regular, IconSize::Sm, None))
                span data-deadline-text { (fill(copy::VALID_UNTIL, "jam", &clock(bill.expires_at, off))) }
            }
            (countdown("bill-countdown", bill.expires_at, s.server_now, pos_ui::copy::TIME_LEFT))
            @if bill.extensions_left > 0 {
                button class="btn btn-secondary btn-lg btn-block" type="button" data-action="extend"
                    disabled[!bill.can_extend] aria-describedby="extend-help" {
                    span class="spinner" aria-hidden="true" {}
                    span class="btn-label" { (copy::EXTEND) }
                }
                p class="text-caption text-muted" id="extend-help" { (copy::EXTEND_HELP) }
            } @else {
                p class="text-caption" { (copy::EXTEND_LAST) }
            }
            ol class="how-to" {
                li { (copy::CASH_STEP_1) }
                li { (fill(copy::CASH_STEP_2, "kode", &bill.display_code)) }
                li { (fill(copy::CASH_STEP_3, "rupiah", &total)) }
            }
            p { (copy::CASH_AFTER) }
            p class="text-caption" data-wake hidden {
                span { (copy::WAKE_ON) } " "
                button class="btn btn-ghost" type="button" data-action="wake-off" { (copy::WAKE_OFF_ACTION) }
            }
            p class="text-caption text-muted" { (copy::BRIGHTNESS) }
            (offline_banner(copy::C5_OFFLINE))
            p class="text-caption when-offline when-down" { (copy::SCREENSHOT_TIP) }
            div data-action-msg {}
            (order_details(s, copy::ORDER_DETAILS, true))
            div class="exit-actions stack stack-sm" {
                @if to_qris {
                    button class="btn btn-secondary btn-block" type="button" data-dialog-open="dlg-to-qris" { (copy::TO_QRIS) }
                }
                button class="btn btn-danger-ghost btn-block" type="button" data-dialog-open="dlg-cancel" { (pos_ui::copy::CANCEL_ORDER) }
            }
        }
        @if to_qris {
            (confirm("dlg-to-qris", copy::TO_QRIS_TITLE, copy::TO_QRIS_BODY, copy::KEEP_CASH, copy::SWITCH_TO_QRIS, "to-qris", false))
        }
        (confirm("dlg-cancel", copy::CANCEL_TITLE, copy::CANCEL_BODY_CASH, copy::GO_BACK, pos_ui::copy::CANCEL_ORDER, "cancel", true))
    }
}

/// C6: tracking. Rendered (hidden) on unpaid pages too, so `order.js` can reveal it in place
/// when the payment arrives.
fn track_view(s: &OrderSnapshot, view: OrderView) -> Markup {
    let status = if view.is_tracking() {
        s.status
    } else {
        OrderStatus::Queued
    };
    let code = s.queue_code.clone().unwrap_or_default();
    let ready = status == OrderStatus::Ready;
    let completed = status == OrderStatus::Completed;
    let context = match (s.service_mode, &s.table_label) {
        (ServiceMode::DineIn, Some(label)) => format!("Makan di sini, {label}"),
        (ServiceMode::DineIn, None) => "Makan di sini".to_owned(),
        (ServiceMode::Takeaway, _) => copy::CTX_TAKEAWAY.to_owned(),
    };
    let pickup = if s.outlet.pickup_instruction.trim().is_empty() {
        fill(copy::PICKUP_DEFAULT, "kode", &code)
    } else {
        s.outlet.pickup_instruction.clone()
    };
    let receipt = format!("/r/{}", s.public_token);
    let ahead = ahead_text(s.ahead_count)
        .filter(|_| matches!(status, OrderStatus::Queued | OrderStatus::Preparing));
    html! {
        section class="view stack" data-view="track" aria-labelledby="track-title" hidden[!view.is_tracking()] {
            div class="banner banner-success" data-paid-banner hidden {
                (icon_with(Icon::CheckCircle, IconWeight::Regular, IconSize::Md, None))
                p class="banner-title" data-paid-text {}
            }
            div class="banner banner-success ready-banner" data-ready-banner hidden[!ready] {
                (icon_with(Icon::BellRinging, IconWeight::Regular, IconSize::Md, None))
                p class="banner-title" data-ready-title { (fill(copy::READY_TITLE, "kode", &code)) }
                div class="banner-body" { p { (copy::READY_BODY) } }
                div class="banner-action" {
                    button class="btn btn-secondary" type="button" data-action="stop-sound" hidden { (copy::STOP_SOUND) }
                }
            }
            p class="track-chip" data-chip { (order_status_chip(status, Audience::Customer)) }
            h1 class="text-heading-lg" id="track-title" tabindex="-1" data-track-title { (headline(status)) }
            div class="hero-wrap" {
                (queue_hero(&code, ready))
                p class="hero-context" { (context) }
                @if let Some(name) = &s.nickname {
                    p class="text-caption text-muted" data-nick { (fill(copy::ON_BEHALF, "nama", name)) }
                }
            }
            p data-ahead hidden[ahead.is_none()] { (ahead.unwrap_or_default()) }
            div data-steps-wrap { (steps(s, status)) }
            // The pickup line and the call settings only matter until the order is collected.
            div class="stack" data-notify hidden[completed] {
                p data-pickup { (pickup) }
                section class="notify-panel stack stack-sm" aria-labelledby="notify-title" {
                    h2 class="text-heading-md" id="notify-title" { (copy::NOTIFY_TITLE) }
                    button class="btn btn-secondary btn-block" type="button" data-action="sound" { (copy::SOUND_ENABLE) }
                    p class="text-caption" data-sound-state role="status" {}
                    div class="notif-row cluster cluster-between" data-notif-row hidden {
                        span { (copy::NOTIF_LABEL) }
                        button class="btn btn-ghost" type="button" data-action="notif" { (copy::NOTIF_ENABLE) }
                    }
                    (switch_plain("wake", copy::WAKE_LABEL, false))
                    p class="text-caption text-muted" { (copy::WAKE_HELP) }
                    p class="text-caption text-muted" data-redundancy { (fill(copy::REDUNDANCY, "kode", &code)) }
                }
            }
            div class="stack stack-sm completed-block" data-completed hidden[!completed] {
                p class="text-heading-md" { (copy::ENJOY) }
                (block_link(copy::ORDER_AGAIN, &s.menu_url, ButtonKind::Primary))
            }
            div data-action-msg {}
            (order_details(s, copy::DETAILS_PAID, true))
            a class="btn btn-secondary btn-lg btn-block" href=(receipt) data-receipt hidden[s.receipt_url.is_none()] {
                (pos_ui::copy::VIEW_RECEIPT)
            }
            @if s.can_forget_name {
                button class="btn btn-danger-ghost btn-block" type="button" data-dialog-open="dlg-forget" data-forget { (copy::FORGET_NAME) }
            }
        }
        @if s.can_forget_name {
            (confirm("dlg-forget", copy::FORGET_TITLE, copy::FORGET_BODY, copy::GO_BACK, copy::FORGET_CONFIRM, "forget", true))
        }
        template id="tpl-chip-queued" { (order_status_chip(OrderStatus::Queued, Audience::Customer)) }
        template id="tpl-chip-preparing" { (order_status_chip(OrderStatus::Preparing, Audience::Customer)) }
        template id="tpl-chip-ready" { (order_status_chip(OrderStatus::Ready, Audience::Customer)) }
        template id="tpl-chip-completed" { (order_status_chip(OrderStatus::Completed, Audience::Customer)) }
        template id="tpl-check" { (icon_with(Icon::Check, IconWeight::Bold, IconSize::Xs, None)) }
    }
}

/// A recovery button of C7 (`data-action` handled by `order.js`).
/// A full-width 48 px link, so every recovery action on a page lines up (one column of
/// equal targets, like [`action_button`]).
fn block_link(label: &str, href: &str, kind: ButtonKind) -> Markup {
    let spec = ButtonSpec::new(label)
        .kind(kind)
        .size(ButtonSize::Large)
        .link(href);
    button_with(&spec, &ButtonExtras::BLOCK)
}

fn action_button(label: &str, action: &str, method: Option<&str>, kind: &str) -> Markup {
    html! {
        button class=(format!("btn {kind} btn-lg btn-block")) type="button" data-action=(action) data-method=[method] {
            span class="spinner" aria-hidden="true" {}
            span class="btn-label" { (label) }
        }
    }
}

/// C7: every terminal state names what happened to the money and offers a one-tap recovery
/// that never asks for the items again (02 C7, AC-C7-01 to 03).
fn final_view(s: &OrderSnapshot, view: OrderView) -> Markup {
    let total = rupiah(s.totals.total);
    let code = s.queue_code.clone().unwrap_or_default();
    let qris = s.payment_method == PaymentMethod::Qris;
    let (icon, title): (Icon, &str) = match view {
        OrderView::FinalPaymentFailed => (Icon::WarningCircle, copy::PAYMENT_FAILED_H1),
        OrderView::FinalQrisExpired => (Icon::Clock, copy::QRIS_EXPIRED_H1),
        OrderView::FinalCashExpired => (Icon::Clock, copy::CASH_EXPIRED_H1),
        OrderView::FinalCancelled => (Icon::XCircle, copy::CANCELLED_H1),
        OrderView::FinalVoided => (Icon::WarningOctagon, copy::VOIDED_H1),
        OrderView::FinalLatePayment => (Icon::WarningCircle, copy::LATE_H1),
        OrderView::FinalReplaced => (Icon::ArrowsClockwise, copy::REPLACED_H1),
        _ => (Icon::Question, copy::UNKNOWN_H1),
    };
    let body: Vec<String> = match view {
        OrderView::FinalPaymentFailed => vec![copy::PAYMENT_FAILED_BODY.to_owned()],
        OrderView::FinalQrisExpired => vec![copy::QRIS_EXPIRED_BODY.to_owned()],
        OrderView::FinalCashExpired => vec![copy::CASH_EXPIRED_BODY.to_owned()],
        OrderView::FinalCancelled => vec![match (s.cancelled_by, qris) {
            (Some(CancelledBy::Cashier), true) => {
                format!("{} {}", copy::CANCELLED_BY_CASHIER, copy::BALANCE_CHECK)
            }
            (Some(CancelledBy::Cashier), false) => copy::CANCELLED_BY_CASHIER.to_owned(),
            (_, true) => copy::CANCELLED_BY_YOU_QRIS.to_owned(),
            (_, false) => copy::CANCELLED_BY_YOU_CASH.to_owned(),
        }],
        OrderView::FinalVoided => {
            let mut v = vec![fill(copy::VOIDED_BODY, "kode", &code)];
            if let Some(reason) = &s.void_reason {
                v.push(fill(copy::VOID_REASON, "alasan", reason));
            }
            match &s.refund {
                Some(r) if r.status == RefundStatus::Refunded => {
                    let at = r.refunded_at.or(s.refunded_at).unwrap_or(s.server_now);
                    v.push(fill(
                        copy::REFUNDED_AT,
                        "jam",
                        &clock(at, s.outlet.utc_offset_minutes),
                    ));
                }
                Some(r) => v.push(fill(copy::REFUND_PENDING, "rupiah", &rupiah(r.amount))),
                None => v.push(fill(copy::REFUND_PENDING, "rupiah", &total)),
            }
            v
        }
        OrderView::FinalReplaced if !qris => vec![
            copy::REPLACED_CASH.to_owned(),
            copy::REPLACED_CASH_BODY.to_owned(),
        ],
        OrderView::FinalReplaced => vec![copy::REPLACED_QRIS.to_owned()],
        OrderView::FinalLatePayment => vec![],
        _ => vec![copy::UNKNOWN_BODY.to_owned()],
    };
    let replaced = s.replaced_by.as_ref().map(|t| format!("/pesanan/{t}"));
    html! {
        section class="view stack final-view" data-view="final" aria-labelledby="final-title" {
            div class="state-icon final-icon" { (icon_with(icon, IconWeight::Regular, IconSize::Lg, None)) }
            h1 class="text-heading-lg" id="final-title" tabindex="-1" { (title) }
            @for p in &body { p { (p) } }
            @if view == OrderView::FinalPaymentFailed {
                p class="text-caption text-muted" { (copy::PAYMENT_FAILED_SMALL) }
            }
            @if view == OrderView::FinalLatePayment { (late_payment(s)) }
            div class="stack stack-sm final-actions" {
                @match view {
                    OrderView::FinalPaymentFailed => {
                        @if s.qris_available {
                            (action_button(copy::RETRY_PAYMENT, "retry-qris", None, "btn-primary"))
                            (action_button(copy::CASH_AT_CASHIER, "to-cash", None, "btn-secondary"))
                        } @else {
                            (action_button(copy::CASH_AT_CASHIER, "to-cash", None, "btn-primary"))
                        }
                    }
                    OrderView::FinalQrisExpired => {
                        @if s.qris_available {
                            (action_button(copy::NEW_QRIS, "reorder", Some("qris"), "btn-primary"))
                            (action_button(pos_ui::copy::PAY_AT_CASHIER, "reorder", Some("cash"), "btn-secondary"))
                        } @else {
                            (action_button(pos_ui::copy::PAY_AT_CASHIER, "reorder", Some("cash"), "btn-primary"))
                        }
                        (action_button(copy::EDIT_ORDER, "restore", None, "btn-ghost"))
                    }
                    OrderView::FinalCashExpired => {
                        (action_button(copy::NEW_BILL, "reorder", Some("cash"), "btn-primary"))
                        @if s.qris_available {
                            (action_button(copy::TO_QRIS, "reorder", Some("qris"), "btn-secondary"))
                        }
                        (action_button(copy::EDIT_ORDER, "restore", None, "btn-ghost"))
                    }
                    OrderView::FinalCancelled | OrderView::FinalLatePayment => {
                        (action_button(copy::ORDER_THESE_AGAIN, "restore", None, "btn-primary"))
                        (block_link(copy::SEE_MENU, &s.menu_url, ButtonKind::Secondary))
                    }
                    OrderView::FinalVoided => {
                        @if let Some(r) = &s.receipt_url {
                            (block_link(pos_ui::copy::VIEW_RECEIPT, r, ButtonKind::Primary))
                        }
                        (block_link(copy::SEE_MENU, &s.menu_url, ButtonKind::Secondary))
                    }
                    OrderView::FinalReplaced => {
                        @if let Some(href) = &replaced {
                            (block_link(copy::SEE_NEW_ORDER, href, ButtonKind::Primary))
                        }
                    }
                    _ => {
                        (block_link(pos_ui::copy::RELOAD_PAGE, "", ButtonKind::Primary))
                    }
                }
            }
            div data-action-msg tabindex="-1" {}
            (order_details(s, copy::ORDERED_ITEMS, true))
        }
    }
}

/// The order document for one snapshot.
async fn render(s: &AppState, snapshot: &OrderSnapshot, device: &CustomerDevice) -> Response {
    let view = OrderView::of(snapshot);
    let data = serde_json::json!({ "order": snapshot, "copy": script_copy(snapshot) });
    let title = page_title(view, snapshot);
    let assets = PageAssets::new(s, Some("order.js"));
    let mut meta = PageMeta::new(&title)
        .with_styles(&assets.styles)
        .with_scripts(&assets.scripts)
        .with_data("pm-order", &data)
        .with_robots("noindex");
    meta.theme_css_url = theme_href_for(s, &snapshot.outlet.slug).await;
    let demo = demo_controls(s, snapshot);
    let badge = match &snapshot.table_label {
        Some(label) => identifier_badge(IdentifierKind::Table, label),
        None => identifier_badge(IdentifierKind::Takeaway, "Bungkus"),
    };
    let live_qris = snapshot
        .qris
        .as_ref()
        .is_some_and(|q| q.status == AttemptStatus::Pending);
    let body = html! {
        (connection_banner())
        div class="order-doc page-pad stack" data-order-doc data-order-state=(view.as_str())
            data-token=(snapshot.public_token) data-live-qris=(live_qris) {
            @if view.is_tracking() { (late_payment(snapshot)) }
            @if view.is_qris() { (qris_view(snapshot, view, demo)) }
            @if view == OrderView::CashPending { (cash_view(snapshot)) }
            @if view.has_tracking_section() { (track_view(snapshot, view)) }
            @if !view.has_tracking_section() { (final_view(snapshot, view)) }
        }
    };
    let chrome = CustomerChrome {
        header_extra: Some(badge),
        skip_label: Some(copy::SKIP_ORDER),
        hide_footer: false,
    };
    page(
        customer_page(&meta, &snapshot.outlet, &chrome, body),
        Cache::NoStore,
        Index::Deny,
        device,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use pos_core::services::ordering::CustomerCtx;

    fn device() -> CustomerDevice {
        CustomerDevice {
            ctx: CustomerCtx {
                client_ip: std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
                device_hash: None,
            },
            set_cookie: None,
        }
    }

    async fn html_of(s: &AppState, snap: &OrderSnapshot) -> String {
        pos_core::testing::read_text(render(s, snap, &device()).await).await
    }

    /// 12.4 "form of the order document per status": every view of the shared vectors rendered
    /// from a real snapshot, plus the D-09 notice and a replaced bill.
    #[tokio::test]
    async fn every_snapshot_fixture_renders_its_view() {
        let app = pos_core::testing::TestApp::new().await;
        let paid = app.place_paid_order(PaymentMethod::Cash).await;
        let real = serde_json::to_value(&paid.order).unwrap();
        let vectors: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/order-states.json")).unwrap();
        for case in vectors["cases"].as_array().unwrap() {
            let mut v = real.clone();
            for layer in [&vectors["base"], &case["patch"]] {
                for (k, val) in layer.as_object().unwrap() {
                    v[k] = val.clone();
                }
            }
            let snap: OrderSnapshot = serde_json::from_value(v).unwrap();
            let html = html_of(&app.state, &snap).await;
            let want = case["state"].as_str().unwrap();
            assert!(
                html.contains(&format!("data-order-state=\"{want}\"")),
                "{}: {want}",
                case["name"]
            );
            assert!(!html.contains('\u{2014}') && !html.contains('\u{2013}'));
            assert!(!html.contains("tidak ada saldo terpotong"), "C-06");
            let tracked = OrderView::of(&snap).has_tracking_section();
            assert_eq!(
                html.contains("data-view=\"track\""),
                tracked,
                "{}",
                case["name"]
            );
        }

        let mut notice = paid.order.clone();
        notice.status = OrderStatus::PendingPayment;
        notice.payment_method = PaymentMethod::Cash;
        notice.qris = None;
        notice.bill = Some(pos_core::BillView {
            code: "K7P4Q2".into(),
            display_code: "K7P-4Q2".into(),
            qr_payload: "PM-K7P-4Q2".into(),
            expires_at: notice.server_now + 20 * 60_000,
            extensions_left: 2,
            can_extend: false,
        });
        notice.qris_disabled_notice = true;
        let html = html_of(&app.state, &notice).await;
        assert!(
            html.contains(copy::QRIS_DISABLED_NOTICE),
            "D-09 line after a switch"
        );
        assert!(html.contains("K7P-4Q2"));
        notice.qris_disabled_notice = false;
        assert!(
            !html_of(&app.state, &notice)
                .await
                .contains(copy::QRIS_DISABLED_NOTICE)
        );

        let mut replaced = paid.order.clone();
        replaced.status = OrderStatus::Cancelled;
        replaced.payment_method = PaymentMethod::Cash;
        replaced.cancelled_by = Some(CancelledBy::Cashier);
        replaced.replaced_by = Some("BBBBBBBBBBBBBBBBBBBBBB".into());
        let html = html_of(&app.state, &replaced).await;
        assert!(html.contains("data-order-state=\"final-replaced\""));
        assert!(html.contains("href=\"/pesanan/BBBBBBBBBBBBBBBBBBBBBB\""));
        assert!(html.contains(copy::REPLACED_CASH));
    }

    /// 10.0 honesty rule (06 SEC-23, C-06, C-07): C-07 says "belum ada saldo terpotong" only
    /// while no QR of the order was ever shown; after one was, the page is C7 with the small
    /// print. Each state has its own title and heading (02 2.5).
    #[tokio::test]
    async fn failed_charges_follow_the_honesty_rule() {
        let app = pos_core::testing::TestApp::new().await;
        let paid = app.place_paid_order(PaymentMethod::Qris).await;
        let mut failed = paid.order.clone();
        failed.status = OrderStatus::PendingPayment;
        failed.payment_method = PaymentMethod::Qris;
        failed.payment_error = Some(pos_core::PaymentErrorView {
            code: ErrorCode::GatewayUnavailable,
            retryable: true,
        });
        let attempt = failed.qris.as_mut().expect("a QRIS order has its attempt");
        attempt.status = AttemptStatus::Failed;
        attempt.qr_shown = false;
        let html = html_of(&app.state, &failed).await;
        assert!(html.contains("data-order-state=\"qris-error\""));
        assert!(html.contains(ErrorCode::GatewayUnavailable.message(ErrorSurface::Customer)));
        assert!(html.contains(&format!("<title>{} \u{b7} ", copy::QRIS_FAILED_TITLE)));
        assert!(html.contains(&format!("tabindex=\"-1\">{}</h1>", copy::QRIS_FAILED_TITLE)));
        assert!(
            !html.contains(copy::QRIS_H1),
            "not the heading of a live charge"
        );
        assert!(html.contains("data-action=\"to-cash\""));
        assert!(
            html.contains("data-action=\"retry-qris\""),
            "a retryable failure"
        );
        failed.payment_error = Some(pos_core::PaymentErrorView {
            code: ErrorCode::GatewayRejected,
            retryable: false,
        });
        let html = html_of(&app.state, &failed).await;
        assert!(html.contains(ErrorCode::GatewayRejected.message(ErrorSurface::Customer)));
        assert!(
            !html.contains("data-action=\"retry-qris\""),
            "a rejection would repeat"
        );
        assert!(html.contains("data-action=\"to-cash\""));
        failed.payment_error = Some(pos_core::PaymentErrorView {
            code: ErrorCode::GatewayUnavailable,
            retryable: true,
        });

        failed.qris.as_mut().unwrap().qr_shown = true;
        let html = html_of(&app.state, &failed).await;
        assert!(html.contains("data-order-state=\"final-payment-failed\""));
        assert!(
            !html.contains("saldo terpotong. "),
            "no claim about the balance"
        );
        assert!(!html.contains("belum ada saldo terpotong"));
        assert!(html.contains(copy::PAYMENT_FAILED_SMALL));
        assert!(html.contains(&format!("<title>{} \u{b7} ", copy::PAYMENT_FAILED_H1)));
        assert!(html.contains("data-action=\"retry-qris\""));
        failed.qris_available = false;
        let html = html_of(&app.state, &failed).await;
        assert!(
            !html.contains("data-action=\"retry-qris\""),
            "no QRIS retry without QRIS"
        );
        assert!(
            html.contains("data-action=\"to-cash\""),
            "the cash exit stays"
        );
    }

    /// D-09 (7.4 step 4): while the disabled QRIS may still settle, the cash bill says "Jangan
    /// bayar QRIS lagi" and offers no switch back to QRIS; token pages carry meta robots.
    #[tokio::test]
    async fn cash_bill_hides_the_qris_switch_while_the_notice_shows() {
        let app = pos_core::testing::TestApp::new().await;
        let paid = app.place_paid_order(PaymentMethod::Cash).await;
        let mut bill = paid.order.clone();
        bill.status = OrderStatus::PendingPayment;
        bill.payment_method = PaymentMethod::Cash;
        bill.qris = None;
        bill.switchable_to = Some(PaymentMethod::Qris);
        bill.bill = Some(pos_core::BillView {
            code: "K7P4Q2".into(),
            display_code: "K7P-4Q2".into(),
            qr_payload: "PM-K7P-4Q2".into(),
            expires_at: bill.server_now + 20 * 60_000,
            extensions_left: 2,
            can_extend: false,
        });
        bill.qris_disabled_notice = false;
        let html = html_of(&app.state, &bill).await;
        assert!(html.contains("data-dialog-open=\"dlg-to-qris\""));
        assert!(html.contains("id=\"dlg-to-qris\""));
        assert!(html.contains("<meta name=\"robots\" content=\"noindex\">"));
        bill.qris_disabled_notice = true;
        let html = html_of(&app.state, &bill).await;
        assert!(html.contains(copy::QRIS_DISABLED_NOTICE));
        assert!(!html.contains("dlg-to-qris"), "no way back to QRIS");
    }
}
