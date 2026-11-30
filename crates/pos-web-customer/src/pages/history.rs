//! `/riwayat` (BUILD_SPEC 10.1 C8; 02 C8 with the 10.0 correction): a shell that
//! `assets/js/history.js` fills from `pm_history` (`{t, n, total, at}` only, 9.5) and, online,
//! from `POST /api/orders/status`. Not precached by the service worker (D-37).

use axum::extract::State;
use axum::response::Response;
use maud::{Markup, html};
use pos_core::http::CustomerDevice;
use pos_core::{AppState, OrderStatus};
use pos_ui::PageMeta;
use pos_ui::components::{
    Audience, ChipKind, dialog, empty_state, noscript_note, order_status_chip, status_chip,
};
use pos_ui::icons::{Icon, IconSize, IconWeight, icon_with};
use pos_ui::layout::bare_shell;

use super::PageAssets;
use crate::copy;
use crate::http::{Cache, Index, page};

/// The chip templates `history.js` clones per status (3.3 customer labels), plus "Tidak
/// ditemukan" for a token the server no longer knows.
pub(crate) fn status_templates() -> Markup {
    let statuses = [
        (OrderStatus::PendingPayment, "pending_payment"),
        (OrderStatus::Queued, "queued"),
        (OrderStatus::Preparing, "preparing"),
        (OrderStatus::Ready, "ready"),
        (OrderStatus::Completed, "completed"),
        (OrderStatus::Cancelled, "cancelled"),
        (OrderStatus::Voided, "voided"),
    ];
    html! {
        @for (status, name) in statuses {
            template id=(format!("tpl-chip-{name}")) { (order_status_chip(status, Audience::Customer)) }
        }
        template id="tpl-chip-missing" { (status_chip(ChipKind::Neutral, Icon::Question, "Tidak ditemukan")) }
    }
}

/// `GET /riwayat` (5.3): `no-cache`.
pub(crate) async fn history_page(State(s): State<AppState>, device: CustomerDevice) -> Response {
    let title = format!("{} \u{b7} Pesan Mandiri", copy::HISTORY_H1);
    let assets = PageAssets::new(&s, Some("history.js"));
    let data = serde_json::json!({ "copy": {
        "as_of": "per {jam}",
        "refreshing": "Memperbarui status...",
        "error": "Status terbaru gagal dimuat. Yang tampil adalah data yang tersimpan di HP ini.",
        "offline": "Kamu sedang offline. Status terbaru tampil saat internet tersambung lagi.",
        "no_storage": "Riwayat tidak bisa disimpan di browser ini, misalnya karena mode penyamaran. Simpan tautan halaman pesanan jika ingin membukanya lagi.",
        "cleared": "Riwayat pesanan di HP ini sudah dihapus. Pesanan dan struk di outlet tetap tersimpan.",
        "remove": "Hapus dari Riwayat",
        "remove_label": "Hapus dari Riwayat: {outlet}, {rupiah}",
        "changed": "{kode} sekarang {status}.",
        "waiting": "Menunggu pembayaran",
        "replaced": "Diganti pesanan baru",
        "today": copy::TODAY_AT,
        "yesterday": copy::YESTERDAY_AT,
    }});
    let meta = PageMeta::new(&title)
        .with_styles(&assets.styles)
        .with_scripts(&assets.scripts)
        .with_data("pm-history", &data);
    let body = html! {
        (super::demo_notice(&s))
        div class="history stack" data-history {
            div class="page-head cluster" {
                a class="btn btn-ghost btn-icon" href="/" data-action="back" aria-label=(copy::GO_BACK) {
                    (icon_with(Icon::ArrowLeft, IconWeight::Regular, IconSize::Md, None))
                }
                h1 class="text-heading-lg" { (copy::HISTORY_H1) }
            }
            p class="text-caption text-muted device-note cluster" {
                (icon_with(Icon::Lock, IconWeight::Regular, IconSize::Xs, None))
                span { (copy::DEVICE_NOTE) }
            }
            (noscript_note(pos_ui::copy::NOSCRIPT_CUSTOMER))
            div data-history-msg aria-live="polite" {}
            section class="stack stack-sm" aria-labelledby="h-active" data-list="active" hidden {
                h2 class="text-heading-md" id="h-active" { (copy::SECTION_ACTIVE) }
                ul class="history-list list-plain stack stack-lg" {}
            }
            section class="stack stack-sm" aria-labelledby="h-past" data-list="past" hidden {
                h2 class="text-heading-md" id="h-past" { (copy::SECTION_PAST) }
                ul class="history-list list-plain stack stack-lg" {}
            }
            div data-history-empty hidden {
                (empty_state(Icon::Receipt, copy::HISTORY_EMPTY_TITLE, copy::HISTORY_EMPTY_BODY, None))
            }
            button class="btn btn-secondary btn-block" type="button" data-action="refresh" hidden {
                span class="spinner" aria-hidden="true" {}
                span class="btn-label" { (copy::REFRESH_STATUS) }
            }
            button class="btn btn-danger-ghost btn-block clear-history" type="button" data-dialog-open="dlg-clear" hidden {
                (copy::CLEAR_HISTORY)
            }
        }
        (dialog("dlg-clear", copy::CLEAR_TITLE, html! { p { (copy::CLEAR_BODY) } }, html! {
            button class="btn btn-secondary" type="button" data-dialog-close autofocus { (copy::KEEP) }
            button class="btn btn-danger" type="button" data-action="clear" { (copy::CLEAR_CONFIRM) }
        }))
        template id="tpl-entry" {
            li class="history-item stack stack-sm" {
                a class="history-entry" data-entry {
                    span class="history-top cluster cluster-between" {
                        span class="history-code num" data-code {}
                        span data-chip {}
                    }
                    span class="history-outlet" data-outlet {}
                    span class="history-meta text-caption text-muted" {
                        span class="num" data-total {} " \u{b7} " span data-time {}
                    }
                }
                button class="btn btn-ghost" type="button" data-action="remove" hidden {}
            }
        }
        (status_templates())
    };
    page(
        bare_shell(&meta, body),
        Cache::NoCache,
        Index::Allow,
        &device,
    )
}
