//! The privacy notice `/privasi?outlet={slug}` (BUILD_SPEC 10.1 C10, 8.E; 06 SEC-81, SEC-87):
//! the seven sections with the exact copy, values from the outlet settings
//! (`services::privacy::privacy_page`) and `POS_DATA_LOCATION`.

use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::response::Response;
use maud::html;
use pos_core::AppState;
use pos_core::http::CustomerDevice;
use pos_core::services::{menu_query, privacy};
use pos_ui::PageMeta;
use pos_ui::layout::{CustomerChrome, bare_shell, customer_page};
use serde::Deserialize;

use super::PageAssets;
use crate::copy::{self, fill};
use crate::http::{Cache, Index, page};

/// `?outlet={slug}` (any other parameter is ignored).
#[derive(Debug, Deserialize)]
pub(crate) struct PrivacyQuery {
    outlet: Option<String>,
}

/// `GET /privasi` (5.3). `no-store`: 5.1 lists the privacy page with the private pages; the
/// stricter of 5.1 and the 5.3 row (`no-cache`) is used (WP report deviation).
pub(crate) async fn privacy_page(
    State(s): State<AppState>,
    device: CustomerDevice,
    query: Result<Query<PrivacyQuery>, QueryRejection>,
) -> Response {
    let slug = query
        .ok()
        .and_then(|Query(q)| q.outlet)
        .filter(|v| pos_core::config::is_valid_slug(v));
    let data = match privacy::privacy_page(&s, slug.as_deref()).await {
        Ok(data) => data,
        Err(e) => return super::error_page(&s, e, Index::Allow, &device),
    };
    let outlet = match (&slug, &data.outlet_name) {
        (Some(slug), Some(_)) => menu_query::landing(&s)
            .await
            .unwrap_or_default()
            .into_iter()
            .find(|o| &o.slug == slug),
        _ => None,
    };
    let name = data
        .outlet_name
        .as_deref()
        .unwrap_or(copy::PRIVACY_ANY_OUTLET);
    let contact = data
        .privacy_contact
        .as_deref()
        .unwrap_or(copy::PRIVACY_ANY_CONTACT);
    let sections = [
        (
            copy::PRIVACY_WHO_H,
            fill(copy::PRIVACY_WHO, "nama outlet", name),
        ),
        (copy::PRIVACY_DATA_H, copy::PRIVACY_DATA.to_owned()),
        (copy::PRIVACY_WHY_H, copy::PRIVACY_WHY.to_owned()),
        (copy::PRIVACY_NEVER_H, copy::PRIVACY_NEVER.to_owned()),
        (copy::PRIVACY_HOW_LONG_H, copy::PRIVACY_HOW_LONG.to_owned()),
        (
            copy::PRIVACY_WHERE_H,
            fill(copy::PRIVACY_WHERE, "lokasi", &data.data_location),
        ),
        (
            copy::PRIVACY_RIGHTS_H,
            fill(copy::PRIVACY_RIGHTS, "kontak", contact),
        ),
    ];
    let title = match &data.outlet_name {
        Some(n) => format!("{} \u{b7} {n}", copy::PRIVACY_TITLE),
        None => format!("{} \u{b7} Pesan Mandiri", copy::PRIVACY_TITLE),
    };
    let assets = PageAssets::new(&s, None);
    let meta = PageMeta::new(&title).with_styles(&assets.styles);
    let body = html! {
        @if outlet.is_none() { (super::demo_notice(&s)) }
        article class=(if outlet.is_some() { "privacy page-pad stack" } else { "privacy stack" })
            aria-labelledby="privacy-title" data-privacy {
            h1 class="text-heading-lg" id="privacy-title" { (copy::PRIVACY_TITLE) }
            @for (i, (heading, text)) in sections.iter().enumerate() {
                section class="stack stack-sm" aria-labelledby=(format!("privacy-{i}")) {
                    h2 class="text-heading-md" id=(format!("privacy-{i}")) { (heading) }
                    p { (text) }
                }
            }
            @if data.is_demo { p class="demo-label" { (pos_ui::copy::DEMO_LABEL) } }
        }
    };
    let markup = match &outlet {
        Some(o) => customer_page(&meta, o, &CustomerChrome::default(), body),
        None => bare_shell(&meta, body),
    };
    page(markup, Cache::NoStore, Index::Allow, &device)
}
