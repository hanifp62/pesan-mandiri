//! Status chips (DESIGN 7.2): always an icon plus a short text label, never a bare color dot,
//! never pulsing.

use maud::{Markup, html};
use pos_core::{CancelReason, OrderStatus, PaymentStatus};

use crate::copy::{self, Audience};
use crate::icons::{Icon, IconSize, IconWeight, icon_with};

/// Color family of a chip (and of a banner).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ChipKind {
    /// Surface with a subtle border.
    #[default]
    Neutral,
    /// Blue: in progress, information.
    Info,
    /// Green: paid, ready, available, online.
    Success,
    /// Amber: pending, SLA warning, offline.
    Warning,
    /// Red: cancelled, void, failed, expired, sold out.
    Danger,
}

impl ChipKind {
    pub(crate) fn chip_class(self) -> &'static str {
        match self {
            Self::Neutral => "chip",
            Self::Info => "chip chip-info",
            Self::Success => "chip chip-success",
            Self::Warning => "chip chip-warning",
            Self::Danger => "chip chip-danger",
        }
    }

    pub(crate) fn banner_class(self) -> &'static str {
        match self {
            Self::Neutral => "banner",
            Self::Info => "banner banner-info",
            Self::Success => "banner banner-success",
            Self::Warning => "banner banner-warning",
            Self::Danger => "banner banner-danger",
        }
    }
}

/// "Ada" or "Habis" (menu items and options).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Availability {
    /// Available ("Ada").
    Available,
    /// Sold out ("Habis").
    SoldOut,
}

impl From<bool> for Availability {
    fn from(available: bool) -> Self {
        if available {
            Self::Available
        } else {
            Self::SoldOut
        }
    }
}

/// What [`status_chip`] shows: an order status for an audience, a payment status or an
/// availability (05 3.19 `status_chip(OrderStatus | PaymentStatus | Availability)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StatusValue {
    /// Order status with its audience label.
    Order(OrderStatus, Audience),
    /// Payment status.
    Payment(PaymentStatus),
    /// Ada / Habis.
    Availability(Availability),
}

impl From<OrderStatus> for StatusValue {
    /// Customer labels (`queued` reads "Menunggu Dapur"); use [`order_status_chip`] for staff.
    fn from(status: OrderStatus) -> Self {
        Self::Order(status, Audience::Customer)
    }
}

impl From<(OrderStatus, Audience)> for StatusValue {
    fn from((status, audience): (OrderStatus, Audience)) -> Self {
        Self::Order(status, audience)
    }
}

impl From<PaymentStatus> for StatusValue {
    fn from(status: PaymentStatus) -> Self {
        Self::Payment(status)
    }
}

impl From<Availability> for StatusValue {
    fn from(a: Availability) -> Self {
        Self::Availability(a)
    }
}

impl StatusValue {
    /// Kind, icon and label of the chip.
    pub fn parts(self) -> (ChipKind, Icon, &'static str) {
        match self {
            Self::Order(status, audience) => {
                let label = copy::order_status_label(status, audience);
                match status {
                    OrderStatus::PendingPayment => (ChipKind::Warning, Icon::Clock, label),
                    OrderStatus::Queued => (ChipKind::Info, Icon::HourglassMedium, label),
                    OrderStatus::Preparing => (ChipKind::Info, Icon::CookingPot, label),
                    OrderStatus::Ready => (ChipKind::Success, Icon::BellRinging, label),
                    OrderStatus::Completed => (ChipKind::Neutral, Icon::CheckCircle, label),
                    OrderStatus::Cancelled => (ChipKind::Danger, Icon::XCircle, label),
                    OrderStatus::Voided => (ChipKind::Danger, Icon::Prohibit, label),
                }
            }
            Self::Payment(status) => {
                let label = copy::payment_status_label(status);
                match status {
                    PaymentStatus::Unpaid => (ChipKind::Neutral, Icon::Wallet, label),
                    PaymentStatus::Pending => (ChipKind::Warning, Icon::Clock, label),
                    PaymentStatus::Paid => (ChipKind::Success, Icon::CheckCircle, label),
                    PaymentStatus::Expired => (ChipKind::Danger, Icon::Timer, label),
                    PaymentStatus::Failed => (ChipKind::Danger, Icon::WarningCircle, label),
                    PaymentStatus::Refunded => (ChipKind::Info, Icon::ArrowCounterClockwise, label),
                }
            }
            Self::Availability(Availability::Available) => {
                (ChipKind::Success, Icon::Check, copy::AVAILABLE)
            }
            Self::Availability(Availability::SoldOut) => {
                (ChipKind::Danger, Icon::Prohibit, copy::SOLD_OUT)
            }
        }
    }
}

/// A status chip (BUILD_SPEC 9.3): icon plus text, never color alone, never pulsing.
pub fn status_chip(kind: ChipKind, icon: Icon, label: &str) -> Markup {
    html! {
        span class=(kind.chip_class()) {
            (icon_with(icon, IconWeight::Regular, IconSize::Xs, None))
            span { (label) }
        }
    }
}

/// The chip of an order status, payment status or availability with its 3.3 label and a
/// `data-status` key (05 3.19 `status_chip(OrderStatus | PaymentStatus | Availability)`).
pub fn status_value_chip(status: impl Into<StatusValue>) -> Markup {
    let value = status.into();
    let (kind, icon, label) = value.parts();
    let key = match value {
        StatusValue::Order(s, _) => s.as_str(),
        StatusValue::Payment(s) => s.as_str(),
        StatusValue::Availability(Availability::Available) => "available",
        StatusValue::Availability(Availability::SoldOut) => "sold_out",
    };
    html! {
        span class=(kind.chip_class()) data-status=(key) {
            (icon_with(icon, IconWeight::Regular, IconSize::Xs, None))
            span { (label) }
        }
    }
}

/// Order status chip with the label of an audience (BUILD_SPEC 9.3, labels of 3.3).
pub fn order_status_chip(status: OrderStatus, audience: Audience) -> Markup {
    status_value_chip((status, audience))
}

/// Staff order status chip that tells an expired cancellation apart: "Kedaluwarsa" with the
/// timer icon when `cancel_reason` is [`CancelReason::Expired`], else [`order_status_chip`] with
/// the staff labels of 3.3.
pub fn staff_order_status_chip(status: OrderStatus, cancel_reason: Option<CancelReason>) -> Markup {
    if status == OrderStatus::Cancelled && cancel_reason == Some(CancelReason::Expired) {
        return html! {
            span class=(ChipKind::Danger.chip_class()) data-status=(status.as_str()) data-reason="expired" {
                (icon_with(Icon::Timer, IconWeight::Regular, IconSize::Xs, None))
                span { (copy::staff_order_status_label(status, cancel_reason)) }
            }
        };
    }
    order_status_chip(status, Audience::Staff)
}

/// Payment status chip.
pub fn payment_status_chip(status: PaymentStatus) -> Markup {
    status_value_chip(status)
}

/// "Ada" / "Habis" chip.
pub fn availability_chip(available: bool) -> Markup {
    status_value_chip(Availability::from(available))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_status_has_icon_and_text() {
        for s in OrderStatus::ALL {
            for a in [Audience::Customer, Audience::Staff] {
                let html = order_status_chip(*s, a).into_string();
                assert!(html.contains("<svg"), "{s:?}");
                assert!(html.contains(copy::order_status_label(*s, a)));
                assert!(!html.contains(crate::STYLE_ATTR));
            }
        }
        for s in PaymentStatus::ALL {
            let html = payment_status_chip(*s).into_string();
            assert!(html.contains(copy::payment_status_label(*s)));
        }
        let ready = status_value_chip(OrderStatus::Ready).into_string();
        assert!(ready.contains("chip-success") && ready.contains("Siap Diambil"));
        assert!(
            status_value_chip(OrderStatus::Queued)
                .into_string()
                .contains("Menunggu Dapur")
        );
        assert!(availability_chip(false).into_string().contains("Habis"));
        let expired = staff_order_status_chip(OrderStatus::Cancelled, Some(CancelReason::Expired))
            .into_string();
        assert!(expired.contains("Kedaluwarsa") && expired.contains("<svg"));
        let cancelled =
            staff_order_status_chip(OrderStatus::Cancelled, Some(CancelReason::Cashier))
                .into_string();
        assert!(cancelled.contains("Dibatalkan") && !cancelled.contains("Kedaluwarsa"));
        assert!(
            status_chip(ChipKind::Warning, Icon::Flask, "Mode Simulasi")
                .into_string()
                .contains("chip-warning")
        );
    }
}
