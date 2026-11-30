//! System status and the four data states of DESIGN 7.8 (empty, loading, error, offline or
//! reconnecting), plus banners, live regions, toasts and the demo labels (DESIGN 9).

use maud::{Markup, html};
use pos_core::{AppError, ErrorCode};

use crate::Surface;
use crate::components::ChipKind;
use crate::copy;
use crate::format::code_keep;
use crate::icons::{Icon, IconSize, IconWeight, icon_with};

/// A full-width message block: icon + title + optional body + optional action (DESIGN 7.8).
/// Danger banners use `role="alert"`; the others are plain content (announce changes through
/// the live regions instead). Title and body go through [`code_keep`], so a queue code or a
/// bill code in them never breaks at its hyphen (BUILD_SPEC 0.3).
pub fn banner(
    kind: ChipKind,
    icon: Icon,
    title: &str,
    body: Option<&str>,
    action: Option<Markup>,
) -> Markup {
    let role = (kind == ChipKind::Danger).then_some("alert");
    html! {
        div class=(kind.banner_class()) role=[role] {
            (icon_with(icon, IconWeight::Regular, IconSize::Md, None))
            p class="banner-title" { (code_keep(title)) }
            @if let Some(text) = body {
                div class="banner-body" { p { (code_keep(text)) } }
            }
            @if let Some(a) = action {
                div class="banner-action" { (a) }
            }
        }
    }
}

/// Empty state (BUILD_SPEC 9.3, DESIGN 7.8): why the list is empty and one real action.
pub fn empty_state(icon: Icon, title: &str, body: &str, action: Option<Markup>) -> Markup {
    html! {
        section class="state state-empty" {
            div class="state-icon" { (icon_with(icon, IconWeight::Regular, IconSize::Lg, None)) }
            h2 class="state-title" { (title) }
            p class="state-body" { (body) }
            @if let Some(a) = action { div class="state-actions" { (a) } }
        }
    }
}

/// Error state (BUILD_SPEC 9.3): the code's catalogue message from pos-core in the surface's
/// wording (`code.message(surface.into())`, D-74: `Surface::Staff` reads the cashier variant of
/// TOTAL_CHANGED and ORDER_ALREADY_PAID; a text with placeholders falls back to its
/// placeholder-free variant because a bare code has no details), its first sentence as the
/// heading and the rest (money or order status, next step) as the body, plus a recovery action.
/// For an error a service returned, use [`error_state_for`]: the 9.3 signature carries no
/// details, so only that one fills `{x}` (5.8; deviation D22 in `docs/impl/ui-contract.md`).
pub fn error_state(code: ErrorCode, surface: Surface, action: Option<Markup>) -> Markup {
    let title = copy::page_error_title(code, surface);
    let full = copy::error_message(code, surface);
    let body = if surface == Surface::Display
        && matches!(code, ErrorCode::OutletNotFound | ErrorCode::NotFound)
    {
        copy::TV_UNKNOWN_BODY
    } else {
        copy::split_message(&full).1
    };
    error_message(&title, body, Some(code), action)
}

/// Inline error state of an error a service or extractor returned (5.8, D-74): the error's own
/// message (`AppError::message()`: the wording it was created with, for example `for_staff` in
/// the cashier and counter services, with `{x}` filled from its details), first sentence as the
/// heading and the rest as the body, plus a recovery action; the same text `PageError` and the
/// JSON error body carry. `surface` only selects the TV's unknown-address copy (04 3.10), never
/// the wording.
pub fn error_state_for(err: &AppError, surface: Surface, action: Option<Markup>) -> Markup {
    let (title, body) = copy::error_texts(err, surface);
    error_message(&title, &body, Some(err.error_code()), action)
}

/// Error block with a heading and an already-rendered body, for a text the page already has.
/// The heading is an `h2`, because the block sits inside a page with its own `h1`. An empty
/// body renders no paragraph.
pub fn error_message(
    title: &str,
    message: &str,
    code: Option<ErrorCode>,
    action: Option<Markup>,
) -> Markup {
    error_block(
        html! { h2 class="state-title" { (title) } },
        message,
        code,
        action,
    )
}

/// [`error_message`] for an error page whose only heading is this block: the same markup
/// (`section.state.state-error[role=alert][data-error-code]`, `.state-icon`, `.state-body`,
/// `.state-actions`) with the title as `h1 class="state-title"`, so the page has exactly one
/// `h1` (BUILD_SPEC 10.0). `PageError` renders every bare error page through it (customer,
/// staff and display; pos-web-display UX-DISP-09). The class is unchanged, so the CSS sizes it
/// as before (on the TV in `fu`).
pub fn error_page_message(
    title: &str,
    message: &str,
    code: Option<ErrorCode>,
    action: Option<Markup>,
) -> Markup {
    error_block(
        html! { h1 class="state-title" { (title) } },
        message,
        code,
        action,
    )
}

fn error_block(
    heading: Markup,
    message: &str,
    code: Option<ErrorCode>,
    action: Option<Markup>,
) -> Markup {
    html! {
        section class="state state-error" role="alert" data-error-code=[code.map(ErrorCode::as_str)] {
            div class="state-icon" { (icon_with(Icon::WarningCircle, IconWeight::Regular, IconSize::Lg, None)) }
            (heading)
            @if !message.is_empty() { p class="state-body" { (message) } }
            @if let Some(a) = action { div class="state-actions" { (a) } }
        }
    }
}

/// Shape of a loading skeleton (matches the real component it stands in for).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SkeletonKind {
    /// Customer menu cards.
    MenuList,
    /// The order tracking card.
    OrderCard,
    /// Cashier's pending cash bills.
    BillList,
    /// Kitchen board tickets.
    Board,
    /// Report tiles and chart.
    Report,
    /// A data table.
    Table,
}

/// Loading skeleton with its default status sentence (05 3.19 `loading_skeleton(kind)`).
pub fn loading_skeleton(kind: SkeletonKind) -> Markup {
    skeleton(kind, copy::loading_text(kind))
}

/// Static skeleton shapes (`aria-hidden`) plus one `role="status"` sentence. No shimmer: the
/// motion dial is 1 to 2 and nothing loops (DESIGN 7.9); show it only for JS-loaded regions
/// after 150 ms and keep it at least 400 ms (02 2.6).
pub fn skeleton(kind: SkeletonKind, status_text: &str) -> Markup {
    let shapes = match kind {
        SkeletonKind::MenuList | SkeletonKind::BillList => html! {
            @for _ in 0..3 {
                div class="skel-card" {
                    div class="skel-stack" {
                        div class="skel skel-title" {}
                        div class="skel skel-line" {}
                        div class="skel skel-line is-short" {}
                    }
                    @if kind == SkeletonKind::MenuList { div class="skel skel-thumb" {} }
                }
            }
        },
        SkeletonKind::OrderCard => html! {
            div class="skel-card" {
                div class="skel-stack" {
                    div class="skel skel-title" {}
                    div class="skel skel-line" {}
                    div class="skel skel-line is-mid" {}
                    div class="skel skel-line is-short" {}
                }
            }
        },
        SkeletonKind::Board => html! {
            div class="skel-board" {
                @for _ in 0..3 { div class="skel skel-ticket" {} }
            }
        },
        SkeletonKind::Report | SkeletonKind::Table => html! {
            div class="skel skel-title" {}
            @for _ in 0..5 { div class="skel skel-line" {} }
            div class="skel skel-line is-mid" {}
        },
    };
    html! {
        div class="skeleton" data-skeleton aria-busy="true" {
            div aria-hidden="true" class="skeleton" { (shapes) }
            p class="sr-only" role="status" { (status_text) }
        }
    }
}

/// The two live regions of every document, empty at load (02 2.5): `#sr-status` (polite) and
/// `#sr-alert` (assertive; ready calls and blocking errors only). Filled by `dom.js announce`.
pub fn live_regions() -> Markup {
    html! {
        div id="sr-status" class="sr-only" role="status" aria-live="polite" aria-atomic="true" {}
        div id="sr-alert" class="sr-only" role="alert" aria-live="assertive" aria-atomic="true" {}
    }
}

/// Container for `toast.js` (one toast at a time). The region itself is not a live region:
/// `toast.js` speaks each toast once through `#sr-status` (the page's polite `role="status"`
/// region), because a live toast region would re-read the "Urungkan (5)" countdown every second
/// (recorded deviation from 9.7, docs/impl/ui-contract.md). It renders without a role: while it
/// holds a toast, `toast.js` makes it a region landmark named by `data-label`
/// ([`copy::TOAST_REGION_LABEL`]) and removes both again once it is empty, so the toast sits in
/// a landmark (axe `region`, BUILD_SPEC 13.4) and no page carries an empty one.
pub fn toast_region() -> Markup {
    html! {
        div id="toast-region" class="toast-region" data-toast-region
            data-label=(copy::TOAST_REGION_LABEL) {}
    }
}

/// The flash message of a no-JS admin form after its `303 ?ok=<flash-key>` redirect (5.1):
/// a success banner with `role="status"` carrying the fixed text of [`copy::flash()`]. An unknown or
/// missing key renders nothing, so text from the query string never reaches the page.
pub fn flash_banner(key: Option<&str>) -> Markup {
    let Some(message) = key.and_then(copy::flash) else {
        return html! {};
    };
    html! {
        div class="banner banner-success" role="status" data-flash {
            (icon_with(Icon::CheckCircle, IconWeight::Regular, IconSize::Md, None))
            p class="banner-title" { (message) }
        }
    }
}

/// Reconnect banner (06 C-25), hidden until `sse.js` shows it after 2 s (customer) or 3 s
/// (staff) without a connection; in normal flow so it never covers content (03 2.3).
pub fn connection_banner() -> Markup {
    html! {
        div class="banner banner-warning banner-flush conn-banner" data-connection-banner hidden {
            (icon_with(Icon::WifiSlash, IconWeight::Regular, IconSize::Md, None))
            p class="banner-title" data-connection-text { (copy::RECONNECTING_BANNER) }
        }
    }
}

/// Demo banner (06 C-26): shown on every page of a demo outlet. It is its own labelled region
/// landmark ("Mode demo"), so it sits inside a landmark wherever a shell places it: above the
/// customer and staff shell headers as well as inside a bare page's `<main>` (axe `region`,
/// BUILD_SPEC 13.4; pos-web-customer UX-19).
pub fn demo_banner() -> Markup {
    html! {
        div class="demo-banner" role="region" aria-label=(copy::DEMO_REGION_LABEL) data-demo-banner {
            span class="demo-label" { (copy::DEMO_LABEL) }
            span { (copy::DEMO_BANNER) }
        }
    }
}

/// Dashed panel labelled "[Contoh Simulasi]" around simulator-only controls (02 2.3 DemoPanel).
pub fn demo_panel(body: Markup) -> Markup {
    html! {
        section class="demo-panel" aria-label=(copy::DEMO_LABEL) data-demo-panel {
            p class="demo-label" { (copy::DEMO_LABEL) }
            (body)
        }
    }
}

/// A `<noscript>` note for pages that need JavaScript (02 2.5, 03 2.5).
pub fn noscript_note(text: &str) -> Markup {
    html! {
        noscript {
            div class="banner banner-warning noscript-note" {
                p class="banner-title" { (text) }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// HTTP-32 (5.8, D-74): an inline error state fills `{x}` from the error's details in the
    /// wording the error was created with.
    #[test]
    fn error_state_for_fills_the_details_in_the_errors_own_wording() {
        let paid = AppError::coded(ErrorCode::OrderAlreadyPaid)
            .with_details(serde_json::json!({
                "kode": "K7P-4Q2",
                "metode": "QRIS",
                "jam": "13.05",
                "queue_code": "A-023",
            }))
            .for_staff();
        let html = error_state_for(&paid, Surface::Staff, None).into_string();
        assert!(
            html.contains(
                r#"<h2 class="state-title">Tagihan K7P-4Q2 sudah lunas lewat QRIS pukul 13.05</h2>"#
            ),
            "{html}"
        );
        assert!(html.contains(
            r#"<p class="state-body">Jangan terima uang lagi. Nomor antreannya A-023.</p>"#
        ));
        assert!(
            html.contains(r#"data-error-code="ORDER_ALREADY_PAID""#)
                && html.contains(r#"role="alert""#)
        );
        assert!(!html.contains('{'), "every placeholder is filled");
        // The same text PageError renders and the API sends (one owner, D-74).
        let message = paid.message();
        let (first, rest) = copy::split_message(&message);
        assert!(html.contains(first.trim_end_matches('.')) && html.contains(rest));
        // The 9.3 error_state of the bare code can only show the placeholder-free variant.
        let bare = error_state(ErrorCode::OrderAlreadyPaid, Surface::Staff, None).into_string();
        assert!(bare.contains("Tagihan ini sudah lunas") && !bare.contains("K7P-4Q2"));
        // No bill code stored (counter order, 7.3 step 3): "Tagihan ini sudah lunas lewat ...".
        let counter = AppError::coded(ErrorCode::OrderAlreadyPaid)
            .with_details(
                serde_json::json!({"metode": "Tunai", "jam": "12.40", "queue_code": "Q-024"}),
            )
            .for_staff();
        let html = error_state_for(&counter, Surface::Staff, None).into_string();
        assert!(
            html.contains("Tagihan ini sudah lunas lewat Tunai pukul 12.40"),
            "{html}"
        );
        assert!(html.contains("Nomor antreannya Q-024."));
        // The surface never rewrites the wording: a customer error stays customer copy.
        let customer = AppError::coded(ErrorCode::OrderAlreadyPaid);
        let html = error_state_for(&customer, Surface::Staff, None).into_string();
        assert!(html.contains("Pesanan ini sudah lunas") && !html.contains("Tagihan"));
        // An action renders; the TV keeps its unknown-address copy (04 3.10).
        let action = html! { a href="/staff" { "Kembali" } };
        let html = error_state_for(&paid, Surface::Staff, Some(action)).into_string();
        assert!(html.contains(r#"<div class="state-actions"><a href="/staff">Kembali</a></div>"#));
        let tv = error_state_for(
            &AppError::coded(ErrorCode::OutletNotFound),
            Surface::Display,
            None,
        )
        .into_string();
        assert!(tv.contains(copy::TV_UNKNOWN_TITLE) && tv.contains(copy::TV_UNKNOWN_BODY));
    }

    /// NEW-U2-02 (5.8 C-20): an inline FORBIDDEN state names the action through
    /// `copy::action_label(details.permission)`, never through a literal in the details.
    #[test]
    fn forbidden_state_names_the_action_of_its_permission() {
        let err = AppError::coded(ErrorCode::Forbidden)
            .with_details(serde_json::json!({
                "permission": "order.void",
                "aksi": "membatalkan pesanan lunas",
            }))
            .for_staff();
        let html = error_state_for(&err, Surface::Staff, None).into_string();
        assert!(
            html.contains(
                r#"<h2 class="state-title">Akun ini tidak punya izin untuk membatalkan pesanan yang sudah lunas</h2>"#
            ),
            "{html}"
        );
        assert!(html.contains(
            r#"<p class="state-body">Tidak ada data yang berubah. Minta pemilik atau manajer melakukannya.</p>"#
        ));
        assert!(html.contains(r#"data-error-code="FORBIDDEN""#) && !html.contains("lunas</h2>x"));
        let unknown = AppError::coded(ErrorCode::Forbidden)
            .with_details(serde_json::json!({ "permission": "pos.unknown" }));
        let html = error_state_for(&unknown, Surface::Staff, None).into_string();
        assert!(
            html.contains("tidak punya izin untuk melakukan aksi ini</h2>"),
            "{html}"
        );
    }

    #[test]
    fn states_carry_their_semantics() {
        let e = empty_state(
            Icon::Receipt,
            "Belum ada pesanan masuk.",
            "Pesanan baru yang lunas akan muncul otomatis di sini.",
            None,
        )
        .into_string();
        assert!(e.contains("state-empty") && e.contains("<h2") && e.contains("<svg"));
        let err = error_state(ErrorCode::GatewayUnavailable, Surface::Customer, None).into_string();
        assert!(err.contains(r#"role="alert""#));
        assert!(err.contains(r#"data-error-code="GATEWAY_UNAVAILABLE""#));
        // Every word comes from the pos-core catalogue (D-74): heading plus body is the message.
        let full = copy::error_message(ErrorCode::GatewayUnavailable, Surface::Customer);
        let (first, rest) = copy::split_message(&full);
        assert!(err.contains(first.trim_end_matches('.')) && err.contains(rest));
        // Surface::Staff renders the cashier wording (9.3, 5.8 C-13), the customer page its own.
        let staff = error_state(ErrorCode::TotalChanged, Surface::Staff, None).into_string();
        let customer = error_state(ErrorCode::TotalChanged, Surface::Customer, None).into_string();
        let staff_text = copy::error_message(ErrorCode::TotalChanged, Surface::Staff);
        let customer_text = copy::error_message(ErrorCode::TotalChanged, Surface::Customer);
        assert_ne!(staff_text, customer_text);
        assert!(staff.contains(copy::split_message(&staff_text).1));
        assert!(customer.contains(copy::split_message(&customer_text).1));
        assert!(
            staff.contains("Total tagihan ini tidak sama") && !customer.contains("tagihan ini")
        );
        let rate = error_state(ErrorCode::RateLimited, Surface::Staff, None).into_string();
        assert!(!rate.contains('{'), "placeholders never leak");
        let tv = error_state(ErrorCode::OutletNotFound, Surface::Display, None).into_string();
        assert!(tv.contains(copy::TV_UNKNOWN_TITLE) && tv.contains(copy::TV_UNKNOWN_BODY));
        let sk = loading_skeleton(SkeletonKind::MenuList).into_string();
        assert!(sk.contains(r#"aria-busy="true""#) && sk.contains(r#"role="status""#));
        assert!(sk.contains("Memuat menu outlet"));
        let lr = live_regions().into_string();
        assert!(lr.contains(r#"id="sr-status""#) && lr.contains(r#"aria-live="assertive""#));
        let cb = connection_banner().into_string();
        assert!(cb.contains("hidden") && cb.contains("data-connection-banner"));
        assert!(demo_banner().into_string().contains("[Contoh Simulasi]"));
        let b = banner(ChipKind::Danger, Icon::Warning, "Gagal", Some("x"), None).into_string();
        assert!(b.contains(r#"role="alert""#));
        let info = banner(ChipKind::Info, Icon::Info, "Info", None, None).into_string();
        assert!(!info.contains("role="));
        // BUILD_SPEC 0.3 (L-02): a code in a banner title or body keeps its hyphen line; the
        // text around it stays escaped plain text
        let codes = banner(
            ChipKind::Warning,
            Icon::Warning,
            "Tagihan TSA-WVY ditutup.",
            Some("Nomor antrean A-023 & Q-024."),
            None,
        )
        .into_string();
        assert!(codes.contains(
            r#"<p class="banner-title">Tagihan <span class="code-keep">TSA-WVY</span> ditutup.</p>"#
        ));
        assert!(codes.contains(
            r#"<p>Nomor antrean <span class="code-keep">A-023</span> &amp; <span class="code-keep">Q-024</span>.</p>"#
        ));
        // L-03: the server renders the label only as data; toast.js adds the role and the name
        // while a toast shows, and the region is never a live region (9.7 deviation)
        let region = toast_region().into_string();
        assert!(region.contains(r#"id="toast-region""#));
        assert!(region.contains(r#"data-label="Pemberitahuan""#));
        assert!(!region.contains("role=") && !region.contains("aria-"));
        assert!(
            noscript_note("Aktifkan JavaScript")
                .into_string()
                .starts_with("<noscript>")
        );
        let flash = flash_banner(Some(copy::flash::PRICE_SAVED)).into_string();
        assert!(
            flash.contains(r#"role="status""#)
                && flash.contains("Harga disimpan. Berlaku untuk pesanan berikutnya;")
        );
        assert_eq!(flash_banner(Some("<b>x</b>")).into_string(), "");
        assert_eq!(flash_banner(None).into_string(), "");
    }
}
