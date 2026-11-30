//! The tabular price lockup and the honest totals block.

use maud::{Markup, html};
use pos_core::Totals;

use crate::copy;
use crate::format::rupiah;

/// `<span class="price num">Rp15.000</span>` (tabular figures, never wraps).
pub fn price(amount: i64) -> Markup {
    html! { span class="price num" data-amount=(amount) { (rupiah(amount)) } }
}

/// Subtotal, tax and service lines when their rate is above 0, the explicit
/// "Biaya tambahan QRIS Rp0" line (brief 8; the buyer surcharge is always zero) and the total.
/// `<dl>` keeps each label tied to its amount for screen readers.
pub fn totals_block(t: &Totals) -> Markup {
    html! {
        dl class="totals" data-totals {
            div class="totals-row" {
                dt { (copy::SUBTOTAL) " (" (t.item_count) " item)" }
                dd { (rupiah(t.subtotal)) }
            }
            @if let Some(tax) = &t.tax {
                div class="totals-row" { dt { (tax.label) } dd { (rupiah(tax.amount)) } }
            }
            @if let Some(service) = &t.service {
                div class="totals-row" { dt { (service.label) } dd { (rupiah(service.amount)) } }
            }
            div class="totals-row is-fee" {
                dt { (copy::QRIS_FEE) }
                dd { (rupiah(t.qris_fee.max(0))) }
            }
            div class="totals-row is-total" {
                dt { (copy::TOTAL) }
                dd data-total=(t.total) { (rupiah(t.total)) }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pos_core::RateLine;

    #[test]
    fn honest_totals() {
        let t = Totals {
            subtotal: 46_000,
            tax: Some(RateLine {
                label: "Pajak (10%)".into(),
                rate_bp: 1000,
                amount: 4_600,
            }),
            service: None,
            qris_fee: 0,
            total: 50_600,
            item_count: 3,
        };
        let html = totals_block(&t).into_string();
        assert!(html.contains("Subtotal (3 item)") && html.contains("Rp46.000"));
        assert!(html.contains("Pajak (10%)") && html.contains("Rp4.600"));
        assert!(html.contains("Biaya tambahan QRIS") && html.contains("Rp0"));
        assert!(html.contains("Rp50.600"));
        assert!(!html.contains("Layanan"), "no service row at 0%");
        assert_eq!(
            price(15_000).into_string(),
            r#"<span class="price num" data-amount="15000">Rp15.000</span>"#
        );
    }
}
