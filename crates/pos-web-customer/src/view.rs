//! The order document's view (02 1.3 as corrected by BUILD_SPEC 10.1): a pure function of the
//! public `OrderSnapshot`. Its string is the root's `data-order-state`; `assets/js/order-state.js`
//! computes the same value in the browser, and both are checked against
//! `tests/order-states.json` (02 AC-C7-01, 5.2 poka-yoke 22).

use pos_core::{AttemptStatus, CancelledBy, OrderSnapshot, OrderStatus, PaymentMethod};

/// What the order document shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum OrderView {
    /// C4: no charge yet (`creating` or none).
    QrisCreating,
    /// C4: a live QRIS charge.
    QrisPending,
    /// C4: the deadline passed or the charge left `pending`; the sweeper decides ("Memeriksa
    /// pembayaran terakhir...", 10.1 C4).
    QrisExpiring,
    /// C4: the charge failed before any QR was shown (7.2 step 4, `QrisView.qr_shown` false):
    /// C-07; the order is still payable.
    QrisError,
    /// C5: an unpaid customer cash bill.
    CashPending,
    /// C6: paid, waiting for the kitchen.
    TrackingQueued,
    /// C6: the kitchen is preparing it.
    TrackingPreparing,
    /// C6: ready for pickup (peak 2).
    TrackingReady,
    /// C6: collected (the end).
    TrackingCompleted,
    /// C7: the charge failed after its QR was shown (02 C7 `final-payment-failed`; no claim
    /// about the balance, 10.0 honesty rule); retry or cash on the same order.
    FinalPaymentFailed,
    /// C7: the QRIS deadline passed (C-06).
    FinalQrisExpired,
    /// C7: the cash bill expired.
    FinalCashExpired,
    /// C7: cancelled by the customer or the cashier before payment.
    FinalCancelled,
    /// C7: voided by the outlet after payment.
    FinalVoided,
    /// C7: cancelled, then a QRIS payment arrived (C-09).
    FinalLatePayment,
    /// C7: replaced by "Buat Ulang Tagihan" or a reorder (`replaced_by`).
    FinalReplaced,
    /// C7: any other combination (fixed-value poka-yoke).
    FinalUnknown,
}

impl OrderView {
    /// The view of a snapshot.
    pub(crate) fn of(s: &OrderSnapshot) -> Self {
        match s.status {
            OrderStatus::PendingPayment => match s.payment_method {
                PaymentMethod::Cash if s.bill.is_some() => Self::CashPending,
                PaymentMethod::Cash => Self::FinalUnknown,
                PaymentMethod::Qris if s.payment_error.is_some() => Self::failed(s),
                PaymentMethod::Qris => match &s.qris {
                    None => Self::QrisCreating,
                    Some(q) => match q.status {
                        AttemptStatus::Creating => Self::QrisCreating,
                        AttemptStatus::Failed => Self::failed(s),
                        AttemptStatus::Pending if q.expires_at > s.server_now => Self::QrisPending,
                        AttemptStatus::Pending
                        | AttemptStatus::Paid
                        | AttemptStatus::Expired
                        | AttemptStatus::Cancelled
                        | AttemptStatus::Refunded
                        | AttemptStatus::PaidUnapplied => Self::QrisExpiring,
                    },
                },
            },
            OrderStatus::Queued => Self::TrackingQueued,
            OrderStatus::Preparing => Self::TrackingPreparing,
            OrderStatus::Ready => Self::TrackingReady,
            OrderStatus::Completed => Self::TrackingCompleted,
            OrderStatus::Voided => Self::FinalVoided,
            OrderStatus::Cancelled => {
                if s.late_payment.is_some() {
                    Self::FinalLatePayment
                } else if s.replaced_by.is_some() {
                    Self::FinalReplaced
                } else {
                    match (s.cancelled_by, s.payment_method) {
                        (Some(CancelledBy::System), PaymentMethod::Qris) => Self::FinalQrisExpired,
                        (Some(CancelledBy::System), PaymentMethod::Cash) => Self::FinalCashExpired,
                        (Some(CancelledBy::Customer | CancelledBy::Cashier), _) => {
                            Self::FinalCancelled
                        }
                        (None, _) => Self::FinalUnknown,
                    }
                }
            }
        }
    }

    /// A failed charge: C4 `qris-error` (C-07) while no QR of the order was ever shown, C7
    /// `final-payment-failed` once one was (BUILD_SPEC 10.0 and 7.2 step 4 over 02 1.3, which
    /// maps every failed payment to C7; a snapshot without the key reads as shown).
    fn failed(s: &OrderSnapshot) -> Self {
        if s.qris.as_ref().is_some_and(|q| q.qr_shown) {
            Self::FinalPaymentFailed
        } else {
            Self::QrisError
        }
    }

    /// The `data-order-state` value (02 1.3 names plus `qris-expiring`, `final-late-payment`
    /// and `final-replaced`).
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::QrisCreating => "qris-creating",
            Self::QrisPending => "qris-pending",
            Self::QrisExpiring => "qris-expiring",
            Self::QrisError => "qris-error",
            Self::CashPending => "cash-pending",
            Self::TrackingQueued => "tracking-queued",
            Self::TrackingPreparing => "tracking-preparing",
            Self::TrackingReady => "tracking-ready",
            Self::TrackingCompleted => "tracking-completed",
            Self::FinalPaymentFailed => "final-payment-failed",
            Self::FinalQrisExpired => "final-qris-expired",
            Self::FinalCashExpired => "final-cash-expired",
            Self::FinalCancelled => "final-cancelled",
            Self::FinalVoided => "final-voided",
            Self::FinalLatePayment => "final-late-payment",
            Self::FinalReplaced => "final-replaced",
            Self::FinalUnknown => "final-unknown",
        }
    }

    /// The order still waits for a QRIS payment on this page (C4 family).
    pub(crate) fn is_qris(self) -> bool {
        matches!(
            self,
            Self::QrisCreating | Self::QrisPending | Self::QrisExpiring | Self::QrisError
        )
    }

    /// Paid and tracked (C6 family).
    pub(crate) fn is_tracking(self) -> bool {
        matches!(
            self,
            Self::TrackingQueued
                | Self::TrackingPreparing
                | Self::TrackingReady
                | Self::TrackingCompleted
        )
    }

    /// The live states keep the C6 section in the page (hidden while unpaid) so the paid
    /// transition happens in place and the audio unlocked on this page survives it (02 1.2).
    pub(crate) fn has_tracking_section(self) -> bool {
        self.is_qris() || self == Self::CashPending || self.is_tracking()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_state_has_a_distinct_name() {
        let all = [
            OrderView::QrisCreating,
            OrderView::QrisPending,
            OrderView::QrisExpiring,
            OrderView::QrisError,
            OrderView::CashPending,
            OrderView::TrackingQueued,
            OrderView::TrackingPreparing,
            OrderView::TrackingReady,
            OrderView::TrackingCompleted,
            OrderView::FinalPaymentFailed,
            OrderView::FinalQrisExpired,
            OrderView::FinalCashExpired,
            OrderView::FinalCancelled,
            OrderView::FinalVoided,
            OrderView::FinalLatePayment,
            OrderView::FinalReplaced,
            OrderView::FinalUnknown,
        ];
        let names: std::collections::BTreeSet<&str> = all.iter().map(|v| v.as_str()).collect();
        assert_eq!(names.len(), all.len());
        assert!(all.iter().filter(|v| v.is_tracking()).count() == 4);
        assert!(all.iter().filter(|v| v.is_qris()).count() == 4);
        assert!(OrderView::CashPending.has_tracking_section());
        assert!(!OrderView::FinalVoided.has_tracking_section());
        assert!(!OrderView::FinalPaymentFailed.has_tracking_section());
    }

    /// The shared vectors (also run by `tests-js/order-state.test.mjs`) over a real snapshot.
    #[tokio::test]
    async fn shared_vectors_match_the_browser_twin() {
        let app = pos_core::testing::TestApp::new().await;
        let paid = app.place_paid_order(PaymentMethod::Qris).await;
        let real = serde_json::to_value(&paid.order).unwrap();
        let vectors: serde_json::Value =
            serde_json::from_str(include_str!("../tests/order-states.json")).unwrap();
        let cases = vectors["cases"].as_array().unwrap();
        assert!(cases.len() >= 20, "every view has a vector");
        let mut seen = std::collections::BTreeSet::new();
        for case in cases {
            let mut snap = real.clone();
            for layer in [&vectors["base"], &case["patch"]] {
                for (k, v) in layer.as_object().unwrap() {
                    snap[k] = v.clone();
                }
            }
            let parsed: OrderSnapshot =
                serde_json::from_value(snap).unwrap_or_else(|e| panic!("{}: {e}", case["name"]));
            let got = OrderView::of(&parsed).as_str();
            assert_eq!(got, case["state"].as_str().unwrap(), "{}", case["name"]);
            seen.insert(got);
        }
        assert_eq!(seen.len(), 17, "the vectors reach all 17 views");
    }
}
