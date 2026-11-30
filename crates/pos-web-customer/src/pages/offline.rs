//! `/offline` (02 4.4 with the BUILD_SPEC 10.0 correction): precached by the service worker and
//! served for failed navigations. It carries no order data; `assets/js/offline.js` lists up to
//! three local history entries (outlet name, total, time) with the status note.

use axum::extract::State;
use axum::response::Response;
use maud::html;
use pos_core::AppState;
use pos_core::http::CustomerDevice;
use pos_ui::PageMeta;
use pos_ui::icons::{Icon, IconSize, IconWeight, icon_with};
use pos_ui::layout::{bare_shell, logo_mark};

use super::PageAssets;
use crate::copy;
use crate::http::{Cache, Index, page};

/// `GET /offline` (5.3): `no-cache`, so the worker's install fetch revalidates it.
pub(crate) async fn offline_page(State(s): State<AppState>, device: CustomerDevice) -> Response {
    let title = "Offline \u{b7} Pesan Mandiri";
    let assets = PageAssets::new(&s, Some("offline.js"));
    let data = serde_json::json!({ "copy": {
        "today": copy::TODAY_AT,
        "yesterday": copy::YESTERDAY_AT,
    }});
    let meta = PageMeta::new(title)
        .with_styles(&assets.styles)
        .with_scripts(&assets.scripts)
        .with_data("pm-offline", &data);
    let body = html! {
        (super::demo_notice(&s))
        div class="bare-card stack" data-offline {
            (logo_mark(Some("Pesan Mandiri")))
            div class="state-icon" { (icon_with(Icon::WifiSlash, IconWeight::Regular, IconSize::Lg, None)) }
            h1 class="text-heading-lg" { (copy::OFFLINE_H1) }
            p { (copy::OFFLINE_BODY) }
            section class="stack stack-sm" aria-labelledby="offline-list-title" data-offline-list hidden {
                h2 class="text-heading-md" id="offline-list-title" { (copy::OFFLINE_LIST) }
                ul class="history-list list-plain stack stack-sm" {}
                p class="text-caption text-muted" { (copy::OFFLINE_STATUS_NOTE) }
            }
            p class="text-caption" { (copy::OFFLINE_PAID_NOTE) }
            button class="btn btn-primary btn-lg btn-block" type="button" data-action="reload" { (pos_ui::copy::RELOAD_PAGE) }
            p class="text-caption text-muted" { (copy::OFFLINE_CASHIER) }
        }
        template id="tpl-offline-entry" {
            li class="history-entry" {
                span class="history-outlet" data-outlet {}
                span class="history-meta text-caption text-muted" {
                    span class="num" data-total {} " \u{b7} " span data-time {}
                }
            }
        }
    };
    page(
        bare_shell(&meta, body),
        Cache::NoCache,
        Index::Allow,
        &device,
    )
}
