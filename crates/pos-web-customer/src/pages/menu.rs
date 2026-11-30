//! The menu document (BUILD_SPEC 10.1 C0 to C3; 02 C0 to C3): `/q/{table_token}` with the
//! table badge at first paint, `/o/{slug}` (takeaway only, the `meja` query is ignored, D-66),
//! the 410 page of a replaced or inactive table QR (counter link only, no table picker) and the
//! 404 page of an unknown QR. The whole menu, one item sheet per item and the checkout view are
//! server-rendered; `assets/js/menu.js` adds the cart, the quote and the live menu stream.

use axum::extract::rejection::PathRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use maud::{Markup, html};
use pos_core::error::ErrorSurface;
use pos_core::http::{ClientIp, CustomerDevice};
use pos_core::services::{ProbeToken, menu_query, token_route};
use pos_core::{
    AppError, AppState, ContextKind, ErrorCode, MenuItemPublic, MenuSnapshot, OptionGroupPublic,
    OutletBrief,
};
use pos_ui::PageMeta;
use pos_ui::components::{
    ButtonExtras, ButtonKind, ButtonSize, ButtonSpec, CardMode, CardOptions, ChipKind, FieldExtras,
    FieldKind, FieldSpec, IdentifierKind, banner, bottom_sheet, button_with, cart_stepper,
    connection_banner, empty_state, identifier_badge, link_button, menu_item_card_with,
    noscript_note, radio_card, status_chip, stepper, text_field_with,
};
use pos_ui::format::rupiah;
use pos_ui::icons::{Icon, IconSize, IconWeight, icon_with};
use pos_ui::layout::{CustomerChrome, customer_page};

use super::{PageAssets, clock, theme_href};
use crate::copy;
use crate::http::{Cache, Index, page, page_with_status, segment};

/// `GET /q/{table_token}`: the menu with table context (C0, C1). 410 for a replaced token or an
/// inactive table (C-05, `TABLE_INACTIVE`), 404 for an unknown token; all under `TokenProbe`.
pub(crate) async fn table_menu(
    State(s): State<AppState>,
    ClientIp(ip): ClientIp,
    device: CustomerDevice,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    let token = segment(path);
    let found = token_route(
        &s,
        ip,
        ProbeToken::Table(&token),
        menu_query::menu_for_table(&s, &token),
    )
    .await;
    match found {
        Ok(snapshot) => render(&s, &snapshot, Cache::NoStore, Index::Deny, &device),
        Err(e) => match e.error_code() {
            ErrorCode::TableQrRevoked | ErrorCode::TableInactive => {
                let outlet = token_route(
                    &s,
                    ip,
                    ProbeToken::Table(&token),
                    menu_query::revoked_table_outlet(&s, &token),
                )
                .await;
                match outlet {
                    Ok(outlet) => replaced_table_page(&s, &outlet, &e, &device).await,
                    Err(_) => super::error_page(&s, e, Index::Deny, &device),
                }
            }
            ErrorCode::TableQrInvalid => not_found_page(&s, e, Index::Deny, &device).await,
            _ => super::error_page(&s, e, Index::Deny, &device),
        },
    }
}

/// `GET /o/{slug}`: the counter entry, always takeaway (06 SEC-11). Any query string, `meja`
/// included, is ignored (D-66). 404 `OUTLET_NOT_FOUND` with the outlet list (as an unknown
/// table QR).
pub(crate) async fn counter_menu(
    State(s): State<AppState>,
    device: CustomerDevice,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    let slug = segment(path);
    match menu_query::menu_for_outlet(&s, &slug).await {
        Ok(snapshot) => render(&s, &snapshot, Cache::NoCache, Index::Allow, &device),
        Err(e) if e.error_code() == ErrorCode::OutletNotFound => {
            not_found_page(&s, e, Index::Allow, &device).await
        }
        Err(e) => super::error_page(&s, e, Index::Allow, &device),
    }
}

/// The 410 page (D-66): the outlet's name, the catalogue text (C-05 or `TABLE_INACTIVE`), the
/// instruction to scan the QR on the table, and only "Pesan Bungkus di Konter".
async fn replaced_table_page(
    s: &AppState,
    outlet: &OutletBrief,
    err: &AppError,
    device: &CustomerDevice,
) -> Response {
    let message = err.message();
    let (title, rest) = pos_ui::copy::split_message(&message);
    let title = title.trim_end_matches('.');
    let counter = format!("/o/{}", outlet.slug);
    let page_title = format!("{title} \u{b7} {}", outlet.display_name);
    let assets = PageAssets::new(s, None);
    let theme = super::theme_href_for(s, &outlet.slug).await;
    let mut meta = PageMeta::new(&page_title)
        .with_styles(&assets.styles)
        .with_robots("noindex");
    meta.theme_css_url = theme;
    let body = html! {
        section class="page-pad recovery stack" data-recovery=(err.error_code().as_str()) {
            div class="recovery-icon" { (icon_with(Icon::QrCode, IconWeight::Regular, IconSize::Lg, None)) }
            h1 class="text-heading-lg" { (title) }
            p { (rest) }
            p { (copy::RESCAN_TABLE) }
            (link_button(copy::ORDER_TAKEAWAY_AT_COUNTER, &counter, ButtonKind::Primary, ButtonSize::Large))
            p class="text-muted" { (copy::ASK_STAFF) }
        }
    };
    let markup = customer_page(&meta, outlet, &CustomerChrome::default(), body);
    page_with_status(StatusCode::GONE, markup, Index::Deny, device)
}

/// The 404 page of an unknown table QR (10.1 C0) or outlet slug: the catalogue text as the
/// `<h1>` and the landing's outlet list (it grants nothing the printed counter QR does not,
/// BS-06). The table variant is a token page (`noindex`).
async fn not_found_page(
    s: &AppState,
    err: AppError,
    index: Index,
    device: &CustomerDevice,
) -> Response {
    let outlets = menu_query::landing(s).await.unwrap_or_default();
    let list = (!outlets.is_empty()).then(|| {
        html! {
            section class="stack stack-sm" aria-labelledby="outlets-title" {
                h2 class="text-heading-md" id="outlets-title" { (copy::OUTLETS_HEADING) }
                ul class="list-plain outlet-list stack stack-sm" {
                    @for o in &outlets {
                        li { a class="outlet-link cluster" href=(format!("/o/{}", o.slug)) { (o.display_name) } }
                    }
                }
            }
        }
    });
    super::recovery_page(s, err, index, device, list)
}

/// When the outlet opens again, in words: "pukul 10.00 WIB", "besok pukul 10.00 WIB" or
/// "Senin pukul 10.00 WIB" (02 c0.closed.next_*).
pub(crate) fn opens_at(next_open_at: i64, now: i64, utc_offset_minutes: i32) -> String {
    let zone = pos_core::time::zone_suffix(utc_offset_minutes);
    let time = clock(next_open_at, utc_offset_minutes);
    let date = |ms: i64| pos_core::time::business_date(ms, utc_offset_minutes).unwrap_or_default();
    let day = if date(next_open_at) == date(now) {
        String::new()
    } else if date(next_open_at) == date(now + 86_400_000) {
        format!("{} ", copy::TOMORROW)
    } else {
        let long =
            pos_core::time::long_date_id(next_open_at, utc_offset_minutes).unwrap_or_default();
        long.split(',')
            .next()
            .map(|d| format!("{d} "))
            .unwrap_or_default()
    };
    format!("{day}{} {time} {zone}", copy::AT)
}

/// The offline banner (02 `c1.offline`; `customer.css` shows it under `.is-offline`, which
/// `menu.js` sets from the `online` and `offline` events) and the two read-only banners
/// (closed, paused); the inactive one is `hidden` so a live `outlet` event only toggles them
/// (02 C0 states).
fn state_banners(snapshot: &MenuSnapshot) -> Markup {
    let o = &snapshot.outlet;
    let closed = ErrorCode::OutletClosed.message(ErrorSurface::Customer);
    let paused = ErrorCode::OrderingPaused.message(ErrorSurface::Customer);
    let (closed_title, closed_rest) = pos_ui::copy::split_message(closed);
    let (paused_title, paused_rest) = pos_ui::copy::split_message(paused);
    let open_text = o
        .next_open_at
        .map(|at| {
            format!(
                "{} {}.",
                copy::OPENS_AGAIN,
                opens_at(at, snapshot.server_now, o.brief.utc_offset_minutes)
            )
        })
        .unwrap_or_default();
    let until_text = o
        .paused_until
        .map(|at| {
            copy::fill(
                copy::PAUSED_UNTIL,
                "jam",
                &clock(at, o.brief.utc_offset_minutes),
            )
        })
        .unwrap_or_default();
    let (offline_title, offline_rest) = pos_ui::copy::split_message(copy::C1_OFFLINE);
    html! {
        div class="when-offline" data-banner="offline" {
            (banner(ChipKind::Warning, Icon::WifiSlash, offline_title, Some(offline_rest), None))
        }
        div class="banner banner-warning" data-banner="closed" hidden[o.is_open] {
            (icon_with(Icon::Clock, IconWeight::Regular, IconSize::Md, None))
            p class="banner-title" { (closed_title) }
            div class="banner-body" { p { (closed_rest) " " span data-when { (open_text) } } }
        }
        div class="banner banner-warning" data-banner="paused" hidden[!o.ordering_paused || !o.is_open] {
            (icon_with(Icon::Clock, IconWeight::Regular, IconSize::Md, None))
            p class="banner-title" { (paused_title) }
            div class="banner-body" { p { (paused_rest) " " span data-until { (until_text) } } }
        }
    }
}

/// "Pilih 1", "Pilih sampai 2" or "Pilih 1 sampai 3" (10.1 C2 legend).
fn requirement(g: &OptionGroupPublic) -> String {
    if g.min_select == g.max_select {
        format!("Pilih {}", g.min_select)
    } else if g.min_select == 0 {
        format!("Pilih sampai {}", g.max_select)
    } else {
        format!("Pilih {} sampai {}", g.min_select, g.max_select)
    }
}

/// One option group as a radio (max 1) or checkbox (max above 1) fieldset (10.1 C2). Required
/// groups have no preselected option unless the menu marks a default (D-26: Level pedas has
/// none); an optional single choice starts on "Tidak pakai"; sold-out options are disabled.
fn group_fieldset(item_id: &str, g: &OptionGroupPublic) -> Markup {
    let multi = g.max_select > 1;
    let kind = if multi { "checkbox" } else { "radio" };
    let name = format!("o-{item_id}-{}", g.id.as_str());
    let error_id = format!("err-{item_id}-{}", g.id.as_str());
    html! {
        fieldset class="fieldset opt-group stack stack-sm" data-group=(g.id.as_str()) data-min=(g.min_select)
            data-max=(g.max_select) data-label=(g.name) aria-describedby=(error_id) {
            legend { (g.name) span class="opt-req" { " \u{b7} " (requirement(g)) } }
            @if !multi && g.min_select == 0 {
                label class="opt" {
                    input type="radio" name=(name) value="" checked;
                    span class="opt-name" { (copy::NO_OPTION) }
                }
            }
            @for o in &g.options {
                label class="opt" {
                    input type=(kind) name=(name) value=(o.id.as_str()) data-delta=(o.price_delta)
                        data-label=(o.name) data-sold=[(!o.available).then_some("1")]
                        checked[o.is_default && o.available] disabled[!o.available];
                    span class="opt-name" {
                        (o.name)
                        @if !o.available { " \u{b7} " (copy::SOLD_SUFFIX) }
                    }
                    @if o.price_delta > 0 {
                        span class="opt-price num" aria-hidden="true" { "+" (rupiah(o.price_delta)) }
                        span class="sr-only" { ", tambah " (rupiah(o.price_delta)) }
                    }
                }
            }
            p class="field-error" id=(error_id) data-group-error hidden {}
        }
    }
}

/// The item sheet (10.1 C2; 02 C2): photo when there is one, price, description, option groups,
/// quantity 1 to 20, the kitchen note (120 chars with its counter) and the CTA, disabled until
/// every group is valid with the missing group named under it.
fn item_sheet(item: &MenuItemPublic, read_only: bool) -> Markup {
    let id = item.id.as_str();
    let sheet_id = format!("sheet-{id}");
    let hint_id = format!("hint-{id}");
    let note_id = format!("note-{id}");
    let cta = format!("{} \u{b7} {}", copy::ADD_TO_CART, rupiah(item.price));
    let blocked = read_only || !item.available;
    let label = if item.available {
        cta.as_str()
    } else {
        copy::SOLD_OUT_TODAY_CTA
    };
    let body = html! {
        div class="sheet-item stack" data-sheet-item=(id) data-price=(item.price) data-name=(item.name) {
            @if let Some(src) = &item.photo_url {
                img class="sheet-photo" src=(src) alt="" width="720" height="540" loading="lazy" decoding="async";
            }
            p class="sheet-price" { (pos_ui::price(item.price)) }
            @if let Some(desc) = &item.description { p class="text-muted" { (desc) } }
            @if !item.available {
                div class="banner banner-danger" role="alert" {
                    (icon_with(Icon::Prohibit, IconWeight::Regular, IconSize::Md, None))
                    p class="banner-title" { (copy::SHEET_SOLD_OUT) }
                }
            }
            @for g in &item.option_groups { (group_fieldset(id, g)) }
            (stepper(&format!("qty-{id}"), pos_ui::copy::QUANTITY, 1, 1, 20))
            (text_field_with(&FieldSpec {
                id: &note_id,
                name: "note",
                label: copy::NOTE_LABEL,
                kind: FieldKind::TextArea { rows: 2 },
                help: Some(copy::NOTE_HELP),
                maxlength: Some(120),
                placeholder: Some(copy::NOTE_PLACEHOLDER),
                ..FieldSpec::default()
            }, &FieldExtras { enterkeyhint: Some("done"), ..FieldExtras::default() }))
        }
    };
    let data = [("action", "sheet-add"), ("item-id", id)];
    let footer = html! {
        p class="sheet-hint text-caption" id=(hint_id) data-sheet-hint {}
        (button_with(
            &ButtonSpec::new(label)
                .kind(ButtonKind::Primary)
                .size(ButtonSize::Large)
                .data(&data)
                .disabled(blocked)
                .described_by(&hint_id),
            &ButtonExtras::BLOCK,
        ))
    };
    bottom_sheet(&sheet_id, &item.name, body, footer)
}

/// The checkout view (10.1 C3; 02 C3): lines (filled from the local cart), service mode, the
/// optional nickname (absent when the outlet does not collect it, 06 SEC-84), payment method,
/// honest totals and the pay CTA, in that decision order (serial position: the total sits right
/// above the CTA). The `#keranjang` fragment names its focusable heading, so a page opened at
/// `#keranjang` (the C7 restore paths) gets the browser's own fragment focus on that heading
/// rather than on a section that cannot take focus, which leaves it on the body (02 2.5).
fn checkout(snapshot: &MenuSnapshot) -> Markup {
    let o = &snapshot.outlet;
    let table = snapshot
        .context
        .as_ref()
        .filter(|c| c.kind == ContextKind::Table)
        .and_then(|c| c.table_label.clone());
    let dine_help = if o.brief.pickup_instruction.trim().is_empty() {
        copy::DINE_IN_HELP.to_owned()
    } else {
        o.brief.pickup_instruction.clone()
    };
    html! {
        section class="checkout page-pad stack" aria-labelledby="keranjang" hidden data-checkout {
            div class="checkout-head cluster" {
                a class="btn btn-ghost btn-icon" href="#menu" data-action="close-cart" aria-label=(copy::BACK_TO_MENU) {
                    (icon_with(Icon::ArrowLeft, IconWeight::Regular, IconSize::Md, None))
                }
                h1 class="text-heading-lg" id="keranjang" tabindex="-1" { (copy::CART_TITLE) }
            }
            @if let Some(label) = &table {
                p class="checkout-context" { (copy::ORDER_FOR) " " (label) ", " (o.brief.display_name) }
                p class="text-caption text-muted" { (copy::NOT_YOUR_TABLE) }
            } @else {
                p class="checkout-context" { (copy::TAKEAWAY_ORDER) ", " (o.brief.display_name) }
            }
            div data-checkout-msg tabindex="-1" {}
            // A pending order (02 C3, AC-C3-06): the banner explains, and the pay bar's button
            // "Lanjutkan Pembayaran" is the view's one primary action.
            div class="banner banner-info" data-pending hidden {
                (icon_with(Icon::Clock, IconWeight::Regular, IconSize::Md, None))
                p class="banner-title" { (copy::PENDING_TITLE) }
                div class="banner-body" { p { (copy::PENDING_BODY) } }
            }
            div data-cart-empty hidden {
                (empty_state(Icon::ShoppingCartSimple, copy::CART_EMPTY_TITLE, copy::CART_EMPTY_BODY,
                    Some(html! { a class="btn btn-secondary" href="#menu" data-action="close-cart" { (copy::SEE_MENU) } })))
            }
            form class="stack checkout-form" data-checkout-form novalidate {
                // menu.js disables this fieldset while an order waits for payment: the lines and
                // choices stay readable but locked, and the pay bar after it stays live.
                fieldset class="fieldset stack" role="none" data-lock {
                    h2 class="sr-only" { (copy::LINES_HEADING) }
                    ul class="cart-lines list-plain stack stack-sm" data-cart-lines {}
                    a class="btn btn-ghost" href="#menu" data-action="close-cart" {
                        (icon_with(Icon::Plus, IconWeight::Bold, IconSize::Sm, None))
                        span { (copy::ADD_MORE) }
                    }
                    fieldset class="fieldset" data-mode {
                        legend { (copy::MODE_LEGEND) }
                        @if table.is_some() {
                            div class="choice-row" {
                                (radio_card("service_mode", "dine_in", "Makan di sini", Some(&dine_help), Icon::ForkKnife, true))
                                (radio_card("service_mode", "takeaway", "Bungkus", Some(copy::TAKEAWAY_HELP), Icon::Bag, false))
                            }
                        } @else {
                            p class="fixed-mode cluster" {
                                (identifier_badge(IdentifierKind::Takeaway, "Bungkus"))
                                span class="text-muted" { (copy::TAKEAWAY_HELP) }
                            }
                        }
                    }
                    @if o.collect_nickname {
                        div class="stack-sm" data-nickname {
                            (text_field_with(&FieldSpec {
                                id: "nickname",
                                name: "nickname",
                                label: copy::NICK_LABEL,
                                help: Some(copy::NICK_HELP),
                                maxlength: Some(20),
                                autocomplete: Some("nickname"),
                                placeholder: Some(copy::NICK_PLACEHOLDER),
                                ..FieldSpec::default()
                            }, &FieldExtras { autocapitalize: Some("words"), enterkeyhint: Some("done"), ..FieldExtras::default() }))
                            // A ghost link: a 44 px target like every secondary control (DESIGN 4.2),
                            // so the sticky pay bar never leaves it a sliver (WCAG 2.5.8).
                            a class="btn btn-ghost" href=(o.brief.privacy_url) { (copy::READ_PRIVACY) }
                        }
                    }
                    fieldset class="fieldset" data-pay aria-describedby="pay-error" {
                        legend { (copy::PAY_LEGEND) }
                        @if o.qris_available {
                            (radio_card("payment_method", "qris", copy::QRIS_TITLE, Some(copy::QRIS_BODY), Icon::QrCode, false))
                        }
                        (radio_card("payment_method", "cash", copy::CASH_TITLE, Some(copy::CASH_BODY), Icon::Money, false))
                        p class="field-error" id="pay-error" data-pay-error hidden { (copy::PAY_ERROR) }
                    }
                    section class="stack stack-sm" aria-labelledby="totals-title" {
                        h2 class="text-heading-md" id="totals-title" { (copy::TOTALS_HEADING) }
                        div data-totals-slot aria-live="off" {}
                    }
                }
                div class="checkout-bar" {
                    p class="text-caption checkout-wait" data-wait aria-live="polite" {}
                    button class="btn btn-primary btn-lg btn-block" type="submit" data-action="submit-order" disabled {
                        span class="spinner" aria-hidden="true" {}
                        span class="btn-label" { (copy::COUNTING) }
                    }
                }
            }
        }
    }
}

/// Templates the page module clones (no HTML strings in JavaScript, 06 SEC-53): a cart line
/// with its stepper, and the "Habis hari ini" chip of a card that sells out live.
fn templates(qris: bool) -> Markup {
    html! {
        template id="tpl-totals" {
            dl class="totals" {
                @for i in 0..3 { div class="totals-row" data-row=(i) { dt {} dd {} } }
                @if qris {
                    div class="totals-row is-fee" { dt { (pos_ui::copy::QRIS_FEE) } dd { (rupiah(0)) } }
                }
                div class="totals-row is-total" {
                    dt { (pos_ui::copy::TOTAL) " " span class="chip chip-warning" data-estimate { (copy::ESTIMATE) } }
                    dd data-total {}
                }
            }
        }
        template id="tpl-line" {
            li class="cart-line" data-line {
                div class="cart-line-main" {
                    p class="cart-line-name" data-name {}
                    p class="text-caption text-muted" data-opts {}
                    p class="text-caption text-muted" data-note {}
                    p class="text-caption cart-line-alert" data-alert hidden {}
                }
                span class="price num" data-line-total {}
                div class="cart-line-actions" {
                    button class="btn btn-ghost" type="button" data-action="edit-line" { (copy::EDIT) }
                    (cart_stepper("line", pos_ui::copy::QUANTITY, 1, 20))
                }
            }
        }
        template id="tpl-soldout" {
            (status_chip(ChipKind::Danger, Icon::Prohibit, pos_ui::copy::SOLD_OUT_TODAY))
        }
    }
}

/// The strings `menu.js` composes at runtime (kept here with the rest of the copy, 0.3), in
/// two halves so `json!` stays within the default macro recursion limit.
fn script_copy(snapshot: &MenuSnapshot) -> serde_json::Value {
    let mut copy = menu_copy(snapshot);
    if let (Some(all), serde_json::Value::Object(rest)) = (copy.as_object_mut(), checkout_copy()) {
        all.extend(rest);
    }
    copy
}

/// The C1 and C2 half of [`script_copy`].
fn menu_copy(snapshot: &MenuSnapshot) -> serde_json::Value {
    serde_json::json!({
        "zone": pos_core::time::zone_suffix(snapshot.outlet.brief.utc_offset_minutes),
        "cart_title": copy::CART_TITLE,
        "sold_msg": ErrorCode::ItemSoldOut.message(ErrorSurface::Customer).replace("{Nama menu}", "{menu}"),
        "sold_msg_any": ErrorCode::ItemSoldOut.fallback_message(ErrorSurface::Customer),
        "tomorrow": copy::TOMORROW,
        "at": copy::AT,
        "opens": format!("{} {{when}}.", copy::OPENS_AGAIN),
        "until": copy::PAUSED_UNTIL,
        "bar_closed": format!("{} {{when}}", copy::CLOSED_BAR_PREFIX),
        "bar_paused": copy::PAUSED_BAR,
        "closed_info": copy::CLOSED_INFO,
        "offline": copy::C1_OFFLINE,
        "added": "{menu} ditambahkan ke keranjang.",
        "sr_cart": "{n} item di keranjang, total {rupiah}.",
        "in_cart": "{n} di keranjang",
        "summary": "{n} item \u{b7} {rupiah}",
        "removed": "{menu} dihapus dari keranjang.",
        "undo": pos_ui::copy::UNDO,
        "sold_now": "{menu} baru saja habis.",
        "max_qty": "Maksimal 20 porsi per menu. Untuk pesanan lebih banyak, pesan di kasir.",
        "max_total": "Maksimal 50 porsi dalam satu pesanan. Kurangi jumlah atau pesan sisanya di kasir.",
        "max_lines": "Keranjang sudah berisi 30 menu berbeda. Ubah jumlah menu yang sudah ada, atau pesan sisanya di kasir.",
        "cart_moved": "Keranjang sekarang untuk {meja}.",
        "paused_started": "Pemesanan lewat QR baru saja dijeda. Keranjangmu tetap tersimpan.",
        "paused_resumed": "Pemesanan lewat QR sudah dibuka lagi.",
        "sold_suffix": copy::SOLD_SUFFIX,
        "step_up": "Tambah jumlah {menu}",
        "no_storage": "Keranjang tidak bisa disimpan di browser ini. Jangan muat ulang halaman sebelum membayar.",
    })
}

/// The sheet and C3 half of [`script_copy`].
fn checkout_copy() -> serde_json::Value {
    serde_json::json!({
        "hint_one": "Pilih {n} opsi {grup}.",
        "hint_min": "Pilih minimal {n} opsi {grup}.",
        "add": copy::ADD_TO_CART,
        "save": "Simpan Perubahan",
        "sold_cta": copy::SOLD_OUT_TODAY_CTA,
        "closed_cta": "Pemesanan Sedang Ditutup",
        "max_reached": "Maksimal {n} pilihan untuk {grup}.",
        "cta_qris": "Buat QRIS \u{b7} {rupiah}",
        "cta_cash": "Dapatkan Kode Tagihan \u{b7} {rupiah}",
        "cta_choose": "Pilih Cara Bayar",
        "cta_counting": copy::COUNTING,
        "cta_requote": "Hitung Ulang Total",
        "cta_offline": "Sambungkan Internet untuk Membayar",
        "cta_fix": "Selesaikan Menu yang Habis",
        "cta_resume": copy::CONTINUE_PAYMENT,
        "busy_qris": copy::CREATING_QRIS,
        "busy_cash": "Membuat Kode Tagihan...",
        "wait_qris": "Menghubungi layanan pembayaran...",
        "wait_cash": "Menyimpan pesanan...",
        "wait_long": "Masih memproses. Jangan tutup halaman ini.",
        "quote_slow": "Memeriksa harga dan stok terbaru...",
        "note_line": "Catatan: {catatan}",
        "quote_error": "Total belum bisa dihitung karena koneksi bermasalah. Angka di bawah masih perkiraan.",
        "price_line": "Harga diperbarui: {menu} sekarang {baru} (sebelumnya {lama}). Total sudah disesuaikan.",
        "line_gone": "{menu} sudah tidak tersedia. Hapus menu ini untuk lanjut membayar.",
        "option_gone": "Pilihan untuk {menu} habis. Ubah pilihan atau hapus menu ini.",
        "confirm_total": "Pesan dengan Total {rupiah}",
        "back_to_cart": "Kembali ke Keranjang",
        "remove_item": "Hapus {menu}",
        "substitute": "Ganti dengan {menu}, {rupiah}",
        "other_menu": "Lihat Menu Lain",
        "my_orders": pos_ui::copy::MY_ORDERS,
        "cash_instead": "Bayar Tunai di Kasir",
        "send_again": "Kirim Ulang Pesanan",
        "total_now": "Total sekarang {rupiah}.",
        "subtotal": "Subtotal ({n} item)",
    })
}

/// The menu document: header badge ("Meja 5" or "Bungkus") at first paint, the read-only
/// banners, category chips, sections, the cart bar, the checkout view and the item sheets,
/// plus the menu snapshot as the `pm-menu` data island (5.1).
fn render(
    s: &AppState,
    snapshot: &MenuSnapshot,
    cache: Cache,
    index: Index,
    device: &CustomerDevice,
) -> Response {
    let data = match serde_json::to_value(snapshot) {
        Ok(menu) => serde_json::json!({ "menu": menu, "copy": script_copy(snapshot) }),
        Err(e) => {
            tracing::error!(event = "menu_snapshot_unserializable", error = %e, "menu snapshot did not serialize");
            return super::error_page(s, AppError::internal("menu snapshot"), index, device);
        }
    };
    let o = &snapshot.outlet;
    let read_only = !o.is_open || o.ordering_paused;
    let badge = match snapshot.context.as_ref() {
        Some(c) if c.kind == ContextKind::Table => identifier_badge(
            IdentifierKind::Table,
            c.table_label.as_deref().unwrap_or_default(),
        ),
        Some(_) | None => identifier_badge(IdentifierKind::Takeaway, "Bungkus"),
    };
    let title = format!("{} \u{b7} {}", copy::MENU_PREFIX, o.brief.display_name);
    let assets = PageAssets::new(s, Some("menu.js"));
    let mut meta = PageMeta::new(&title)
        .with_styles(&assets.styles)
        .with_scripts(&assets.scripts)
        .with_data("pm-menu", &data);
    if index == Index::Deny {
        meta = meta.with_robots("noindex");
    }
    meta.theme_css_url = theme_href(&o.brief.slug, &o.brand_action);
    let categories: Vec<_> = snapshot
        .categories
        .iter()
        .filter(|c| !c.items.is_empty())
        .collect();
    let bar_text = if !o.is_open {
        o.next_open_at.map_or_else(
            || copy::CLOSED_INFO.to_owned(),
            |at| {
                format!(
                    "{} {}",
                    copy::CLOSED_BAR_PREFIX,
                    opens_at(at, snapshot.server_now, o.brief.utc_offset_minutes)
                )
            },
        )
    } else {
        copy::PAUSED_BAR.to_owned()
    };
    let mut eager = 0usize;
    let body = html! {
        (connection_banner())
        div class="menu-doc" data-menu-doc data-read-only=(read_only) {
            div class="page-pad stack-sm menu-banners" { (state_banners(snapshot)) }
            (noscript_note(pos_ui::copy::NOSCRIPT_CUSTOMER))
            div id="menu" data-view="menu" {
                h1 class="sr-only" { (copy::MENU_PREFIX) " " (o.brief.display_name) }
                @if !categories.is_empty() {
                    nav class="cat-nav" aria-label=(copy::CHIPS_LABEL) data-cat-nav {
                        // The first chip is current at first paint; menu.js moves it (10.1 C1).
                        @for (i, c) in categories.iter().enumerate() {
                            a class="cat-chip" href=(format!("#cat-{}", c.id.as_str())) data-cat=(c.id.as_str())
                                data-action="cat" aria-current=[(i == 0).then_some("true")] { (c.name) }
                        }
                    }
                }
                div class="page-pad menu-sections" {
                    @if categories.is_empty() {
                        (empty_state(Icon::BowlFood, copy::MENU_EMPTY_TITLE, copy::MENU_EMPTY_BODY,
                            Some(link_button(copy::RELOAD_MENU, "", ButtonKind::Secondary, ButtonSize::Standard))))
                    }
                    @for c in &categories {
                        section class="menu-section" id=(format!("cat-{}", c.id.as_str()))
                            aria-labelledby=(format!("cat-{}-h", c.id.as_str())) data-section {
                            h2 class="menu-section-title" id=(format!("cat-{}-h", c.id.as_str())) tabindex="-1" { (c.name) }
                            div class="item-list item-list-grid" {
                                @for item in &c.items {
                                    @let first = { eager += 1; eager <= 4 };
                                    div class="menu-cell" data-cell=(item.id.as_str()) {
                                        (menu_item_card_with(item, CardMode::Customer, &CardOptions { read_only, eager: first }))
                                    }
                                }
                            }
                        }
                    }
                    p class="menu-help text-caption text-muted" { (copy::HELP_LINE) }
                }
            }
            (checkout(snapshot))
            div class="cart-bar" data-cart-bar hidden[!read_only] {
                @if !read_only {
                    a class="btn btn-primary btn-lg btn-block cart-bar-btn" href="#keranjang" data-action="open-cart" {
                        span class="num" data-cart-summary {}
                        span { (copy::VIEW_CART) }
                    }
                }
                p class="cart-bar-info" data-bar-info hidden[!read_only] {
                    @if read_only { (bar_text) }
                }
            }
            @for c in &categories {
                @for item in &c.items { (item_sheet(item, read_only)) }
            }
            (templates(o.qris_available))
        }
    };
    let chrome = CustomerChrome {
        header_extra: Some(badge),
        skip_label: Some(copy::SKIP_MENU),
        hide_footer: false,
    };
    page(
        customer_page(&meta, &o.brief, &chrome, body),
        cache,
        index,
        device,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_time_reads_today_tomorrow_or_the_weekday() {
        // 2026-11-27 10:00 WIB (Jumat).
        let now = 1_795_748_400_000;
        assert_eq!(opens_at(now + 2 * 3_600_000, now, 420), "pukul 12.00 WIB");
        assert_eq!(
            opens_at(now + 24 * 3_600_000, now, 420),
            "besok pukul 10.00 WIB"
        );
        assert_eq!(
            opens_at(now + 72 * 3_600_000, now, 420),
            "Senin pukul 10.00 WIB"
        );
    }

    #[test]
    fn legends_name_the_rule() {
        let g = |min, max| OptionGroupPublic {
            id: pos_core::OptionGroupId("g".into()),
            name: "Level pedas".into(),
            min_select: min,
            max_select: max,
            options: vec![],
        };
        assert_eq!(requirement(&g(1, 1)), "Pilih 1");
        assert_eq!(requirement(&g(0, 2)), "Pilih sampai 2");
        assert_eq!(requirement(&g(1, 3)), "Pilih 1 sampai 3");
    }
}
