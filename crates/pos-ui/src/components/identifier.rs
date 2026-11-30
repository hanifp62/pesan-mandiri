//! IdentifierBadge (DESIGN 7.4): the high-contrast block that carries the queue number, table
//! or bill code across printed QR cards, the phone header, kitchen tickets and the TV.

use maud::{Markup, html};
use pos_core::ServiceMode;

use crate::copy::{self, Audience};
use crate::format::spell_code;
use crate::icons::{Icon, IconSize, IconWeight, icon_with};

/// The single identifier a badge shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IdentifierKind {
    /// "Meja 5" (table context, phone header at first paint).
    Table,
    /// "Bungkus" (takeaway context).
    Takeaway,
    /// "A-023"; `ready` switches to the success color (02 C6 peak).
    Queue {
        /// The order is ready for pickup.
        ready: bool,
    },
    /// "K7P-4Q2" cash bill code (Inter 600, tabular, 32 px).
    Bill,
}

/// One identifier (BUILD_SPEC 9.3 draft `order_identifiers(kind, text)`).
pub fn identifier_badge(kind: IdentifierKind, text: &str) -> Markup {
    match kind {
        IdentifierKind::Table => html! {
            span class="idb" data-identifier="table" {
                span class="idb-part" { (icon_with(Icon::ForkKnife, IconWeight::Regular, IconSize::Xs, None)) (text) }
            }
        },
        IdentifierKind::Takeaway => html! {
            span class="idb" data-identifier="takeaway" {
                span class="idb-part" { (icon_with(Icon::Bag, IconWeight::Regular, IconSize::Xs, None)) (text) }
            }
        },
        IdentifierKind::Queue { ready } => html! {
            span class=(if ready { "idb is-ready" } else { "idb" }) data-identifier="queue" {
                span class="idb-part idb-code" { (text) }
            }
        },
        IdentifierKind::Bill => bill_code(text),
    }
}

/// The combined order badge of 05 3.19: queue code (when paid) plus the location context, "Meja 5" for
/// a table or "Bungkus" for takeaway, or "Makan di sini" for a counter dine-in without a table
/// (DESIGN 7.4: no empty "Pager" label, ever).
pub fn order_identifiers(
    queue_code: Option<&str>,
    table_label: Option<&str>,
    service_mode: ServiceMode,
) -> Markup {
    let (context_icon, context) = match (service_mode, table_label) {
        (ServiceMode::Takeaway, _) => (
            Icon::Bag,
            copy::service_mode_label(service_mode, Audience::Customer),
        ),
        (ServiceMode::DineIn, Some(label)) => (Icon::ForkKnife, label),
        (ServiceMode::DineIn, None) => (
            Icon::ForkKnife,
            copy::service_mode_label(service_mode, Audience::Customer),
        ),
    };
    html! {
        span class="idb" data-identifier="order" {
            @if let Some(code) = queue_code {
                span class="idb-part idb-code" { (code) }
            }
            span class="idb-part" { (icon_with(context_icon, IconWeight::Regular, IconSize::Xs, None)) (context) }
        }
    }
}

/// The hero queue number of the tracking page (02 C6): caption "Nomor antrean", the code at
/// `clamp(2.5rem, 18vw, 4.5rem)` so it reflows at 200% zoom, success color when ready.
pub fn queue_hero(code: &str, ready: bool) -> Markup {
    html! {
        p class=(if ready { "idb-hero is-ready" } else { "idb-hero" }) data-queue-hero {
            span class="idb-hero-caption" { "Nomor antrean" }
            span class="idb-hero-code" { (code) }
        }
    }
}

/// The cash bill code, selectable, spelled out for screen readers ("Kode tagihan K 7 P 4 Q 2",
/// 02 C5 `c5.code_aria`). Accepts `K7P4Q2` or `K7P-4Q2`.
pub fn bill_code(code: &str) -> Markup {
    let display = if code.len() == 6 && !code.contains('-') {
        crate::format::display_bill_code(code)
    } else {
        code.to_owned()
    };
    let spoken = format!("Kode tagihan {}", spell_code(&display));
    html! {
        span class="bill-code" data-identifier="bill" {
            span aria-hidden="true" { (display) }
            span class="sr-only" { (spoken) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combined_badge_never_shows_an_empty_context() {
        let t = order_identifiers(Some("A-023"), Some("Meja 5"), ServiceMode::DineIn).into_string();
        assert!(t.contains("A-023") && t.contains("Meja 5"));
        let k =
            order_identifiers(Some("Q-024"), Some("Meja 5"), ServiceMode::Takeaway).into_string();
        assert!(k.contains("Bungkus") && !k.contains("Meja 5"));
        let c = order_identifiers(None, None, ServiceMode::DineIn).into_string();
        assert!(c.contains("Makan di sini") && !c.contains("idb-code"));
        assert!(!c.to_lowercase().contains("pager"));
    }

    #[test]
    fn bill_code_is_spelled_for_screen_readers() {
        let b = bill_code("K7P4Q2").into_string();
        assert!(b.contains(r#"<span aria-hidden="true">K7P-4Q2</span>"#));
        assert!(b.contains(r#"<span class="sr-only">Kode tagihan K 7 P 4 Q 2</span>"#));
        let hero = queue_hero("A-023", true).into_string();
        assert!(hero.contains("is-ready") && hero.contains("Nomor antrean"));
        assert!(
            identifier_badge(IdentifierKind::Queue { ready: false }, "A-001")
                .into_string()
                .contains("A-001")
        );
    }
}
