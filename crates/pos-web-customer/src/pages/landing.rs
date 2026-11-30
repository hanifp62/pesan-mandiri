//! `GET /` (BUILD_SPEC 5.3): the active outlets with links to their counter menus, the line
//! "Pindai QR di meja untuk memesan." and "Masuk Staf". Demo outlets carry `[Contoh Simulasi]`.

use axum::extract::State;
use axum::response::Response;
use maud::html;
use pos_core::AppState;
use pos_core::http::CustomerDevice;
use pos_core::services::menu_query;
use pos_ui::PageMeta;
use pos_ui::icons::{Icon, IconSize, IconWeight, icon_with};
use pos_ui::layout::{bare_shell, logo_mark};

use super::PageAssets;
use crate::copy;
use crate::http::{Cache, Index, page};

/// `GET /`: `no-cache` (5.3).
pub(crate) async fn landing(State(s): State<AppState>, device: CustomerDevice) -> Response {
    let outlets = match menu_query::landing(&s).await {
        Ok(o) => o,
        Err(e) => return super::error_page(&s, e, Index::Allow, &device),
    };
    let assets = PageAssets::new(&s, None);
    let mut meta = PageMeta::new(copy::LANDING_TITLE).with_styles(&assets.styles);
    meta.description = Some(copy::LANDING_LEAD);
    let body = html! {
        (super::demo_notice(&s))
        div class="bare-card stack stack-lg landing" {
            (logo_mark(Some("Pesan Mandiri")))
            h1 class="text-display" { (copy::LANDING_TITLE) }
            p class="landing-lead" {
                (icon_with(Icon::QrCode, IconWeight::Regular, IconSize::Md, None))
                span { (copy::LANDING_LEAD) }
            }
            @if outlets.is_empty() {
                p { (copy::LANDING_EMPTY) }
            } @else {
                section class="stack stack-sm" aria-labelledby="landing-outlets" {
                    h2 class="text-heading-md" id="landing-outlets" { (copy::LANDING_COUNTER) }
                    ul class="list-plain outlet-list stack stack-sm" {
                        @for o in &outlets {
                            li {
                                a class="outlet-link cluster" href=(format!("/o/{}", o.slug)) {
                                    (icon_with(Icon::Storefront, IconWeight::Regular, IconSize::Sm, None))
                                    span { (o.display_name) }
                                    @if o.is_demo { span class="demo-label" { (pos_ui::copy::DEMO_LABEL) } }
                                }
                            }
                        }
                    }
                }
            }
            // A ghost button link: a 44 px target like every other control (10.0, DESIGN 4.2),
            // not a 20 px line of text (F-A11Y-04).
            p { a class="btn btn-ghost" href="/staff/login" { (copy::STAFF_LOGIN) } }
        }
    };
    page(
        bare_shell(&meta, body),
        Cache::NoCache,
        Index::Allow,
        &device,
    )
}
