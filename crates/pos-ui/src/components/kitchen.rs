//! KDSTicketCard (DESIGN 7.5, 03 S4.3, BUILD_SPEC 10.2 S4): queue code, context, age timer with
//! SLA bands (icon + text, never color alone), lines with bold options and highlighted notes,
//! one full-width primary action per status, "Kembalikan ke {status}" naming the status a return
//! goes back to, and the void band "BATAL / VOID: STOP MASAK" with the time and the reason.
//!
//! Renders the 5.2 [`KitchenTicket`] (the board snapshot, `TransitionResult.ticket` and the staff
//! stream's kitchen payloads): it has no money field and no public token (06 SEC-58), and its
//! `nickname` is already filtered by the server (`outlets.kitchen_show_nickname`, D-31), so the
//! ticket shows it whenever it is present.

use maud::{Markup, html};
use pos_core::{KitchenTicket, OrderStatus, ServiceMode, SlaThresholds};

use crate::components::{ChipKind, status_chip};
use crate::copy::{self, Audience};
use crate::format::{hhmm, mmss};
use crate::icons::{Icon, IconSize, IconWeight, icon_with};

/// Options of a kitchen ticket beyond the ticket itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KitchenTicketOptions {
    /// Arrived within the last 60 s: "Baru" chip and the 250 ms entrance highlight.
    pub is_new: bool,
    /// Outlet offset for "Siap sejak {HH.MM}" and the void time.
    pub utc_offset_minutes: i32,
}

impl Default for KitchenTicketOptions {
    fn default() -> Self {
        Self {
            is_new: false,
            utc_offset_minutes: 420,
        }
    }
}

/// A kitchen ticket with default options (BUILD_SPEC 9.3 signature).
pub fn kitchen_ticket(t: &KitchenTicket, server_now: i64, sla: &SlaThresholds) -> Markup {
    kitchen_ticket_with(t, server_now, sla, &KitchenTicketOptions::default())
}

fn sla_class(t: &KitchenTicket, server_now: i64, sla: &SlaThresholds) -> &'static str {
    if !matches!(t.status, OrderStatus::Queued | OrderStatus::Preparing) {
        return "";
    }
    let age = server_now.saturating_sub(t.paid_at);
    if age >= sla.critical_minutes.saturating_mul(60_000) {
        " sla-crit"
    } else if age >= sla.warn_minutes.saturating_mul(60_000) {
        " sla-warn"
    } else {
        ""
    }
}

/// The void band's sentence (03 S4 copy without the staff name, which the 5.2 ticket does not
/// carry): "Pesanan A-024 dibatalkan pukul 13.05. Alasan: Salah input menu."
fn void_note(t: &KitchenTicket, code: &str, utc_offset_minutes: i32) -> String {
    let mut text = format!("Pesanan {code} dibatalkan");
    if let Some(at) = t.voided_at {
        text.push_str(" pukul ");
        text.push_str(&hhmm(at, utc_offset_minutes));
    }
    text.push('.');
    if let Some(reason) = t
        .void_reason
        .as_deref()
        .map(|r| r.trim().trim_end_matches('.'))
        .filter(|r| !r.is_empty())
    {
        text.push_str(" Alasan: ");
        text.push_str(reason);
        text.push('.');
    }
    text
}

/// [`kitchen_ticket`] with explicit options.
pub fn kitchen_ticket_with(
    t: &KitchenTicket,
    server_now: i64,
    sla: &SlaThresholds,
    opts: &KitchenTicketOptions,
) -> Markup {
    render(t, server_now, sla, opts, false)
}

/// [`kitchen_ticket_with`] in the BUILD_SPEC 10.2 S4 layout: the ticket's one primary action
/// full width, and its other actions in an overflow menu, `details class="ticket-more"`: a
/// 44 px secondary "Lainnya" button (`aria-label` "Lainnya, {kode}") that opens "Panggil Ulang"
/// (`data-action="recall"`, ready tickets) and "Kembalikan ke {status}" (`data-action="return"`,
/// `data-to`), 44 px block buttons with the same data attributes and `aria-label`s as in
/// [`kitchen_ticket_with`]. Escape closes the menu and returns focus to "Lainnya", and a click
/// outside closes it (`staff-shell.js`). A queued ticket has nothing to put there; a completed
/// one ("Baru Selesai") and a voided one keep their only action visible.
pub fn kitchen_ticket_overflow(
    t: &KitchenTicket,
    server_now: i64,
    sla: &SlaThresholds,
    opts: &KitchenTicketOptions,
) -> Markup {
    render(t, server_now, sla, opts, true)
}

/// The "Lainnya" overflow menu of a ticket foot (10.2 S4).
fn ticket_more(code: &str, items: Markup) -> Markup {
    html! {
        details class="ticket-more" {
            summary class="btn btn-secondary" aria-label=(format!("{}, {code}", copy::MORE)) {
                (copy::MORE)
                (icon_with(Icon::CaretDown, IconWeight::Regular, IconSize::Xs, None))
            }
            div class="ticket-more-panel" { (items) }
        }
    }
}

fn render(
    t: &KitchenTicket,
    server_now: i64,
    sla: &SlaThresholds,
    opts: &KitchenTicketOptions,
    overflow: bool,
) -> Markup {
    let id = t.order_id.as_str();
    let code = if t.queue_code.is_empty() {
        "-"
    } else {
        t.queue_code.as_str()
    };
    let code_id = format!("t-{id}-code");
    let voided = t.status == OrderStatus::Voided;
    let mut class = format!("ticket{}", sla_class(t, server_now, sla));
    if opts.is_new {
        class.push_str(" is-new");
    }
    if voided {
        class.push_str(" is-void");
    }
    let context = match (t.service_mode, t.table_label.as_deref()) {
        (ServiceMode::DineIn, Some(table)) => {
            format!(
                "{} \u{b7} {table}",
                copy::service_mode_label(ServiceMode::DineIn, Audience::Staff)
            )
        }
        (mode, _) => copy::service_mode_label(mode, Audience::Staff).to_owned(),
    };
    let timer_since = match t.status {
        OrderStatus::Queued | OrderStatus::Preparing => Some(t.paid_at),
        OrderStatus::PendingPayment
        | OrderStatus::Ready
        | OrderStatus::Completed
        | OrderStatus::Cancelled
        | OrderStatus::Voided => None,
    };
    let ready_since = (t.status == OrderStatus::Ready)
        .then_some(t.ready_at)
        .flatten()
        .map(|ms| format!("Siap sejak {}", hhmm(ms, opts.utc_offset_minutes)));
    let action_name = |label: &str| format!("{label}, {code}, {context}");
    // "Kembalikan ke Antre", "Kembalikan ke Disiapkan", "Kembalikan ke Siap Diambil" (10.2 S4).
    let return_label = |to: OrderStatus| {
        format!(
            "{} ke {}",
            copy::KITCHEN_RETURN,
            copy::order_status_label(to, Audience::Staff)
        )
    };
    html! {
        article class=(class) data-order-id=(id) data-status=(t.status.as_str())
            data-version=(t.version) aria-labelledby=(code_id)
            data-sla-warn-ms=(sla.warn_minutes.saturating_mul(60_000))
            data-sla-crit-ms=(sla.critical_minutes.saturating_mul(60_000)) {
            header class="ticket-head" {
                div class="ticket-top" {
                    h3 class="ticket-code" id=(code_id) { (code) }
                    @if let Some(since) = timer_since {
                        time class="ticket-timer num" data-elapsed-since=(since) {
                            (mmss(server_now.saturating_sub(since)))
                        }
                    } @else if let Some(text) = &ready_since {
                        p class="ticket-timer" { (text) }
                    }
                }
                p class="ticket-context" {
                    @if timer_since.is_some() {
                        span class="ticket-sla ticket-sla-warn" {
                            (icon_with(Icon::Timer, IconWeight::Regular, IconSize::Sm, None))
                            "Lewat " (sla.warn_minutes) " mnt"
                        }
                        span class="ticket-sla ticket-sla-crit" {
                            (icon_with(Icon::WarningOctagon, IconWeight::Fill, IconSize::Sm, None))
                            "Lewat " (sla.critical_minutes) " mnt"
                        }
                    }
                    @if t.service_mode == ServiceMode::Takeaway {
                        (status_chip(ChipKind::Neutral, Icon::Bag, &context))
                    } @else {
                        span class="idb" { span class="idb-part" { (icon_with(Icon::ForkKnife, IconWeight::Regular, IconSize::Xs, None)) (context) } }
                    }
                    @if opts.is_new { (status_chip(ChipKind::Info, Icon::BellRinging, copy::KITCHEN_NEW)) }
                    @if let Some(nick) = &t.nickname { span { "a.n. " (nick) } }
                }
            }
            @if voided {
                div class="ticket-void" role="alert" {
                    p class="ticket-void-title" { (copy::KITCHEN_VOID) }
                    p class="ticket-void-note" { (void_note(t, code, opts.utc_offset_minutes)) }
                }
            }
            div class="ticket-body" {
                ul class="ticket-lines" role="list" {
                    @for line in &t.items {
                        li {
                            p class="ticket-line-name" { (line.qty) "x " (line.name) }
                            @if !line.option_labels.is_empty() {
                                p class="ticket-line-options" { (line.option_labels.join(", ")) }
                            }
                            @if let Some(note) = &line.note {
                                p class="ticket-note" {
                                    span class="ticket-note-label" { (copy::KITCHEN_NOTE) } " " (note)
                                }
                            }
                        }
                    }
                }
            }
            div class="ticket-foot" {
                @match t.status {
                    OrderStatus::Queued => {
                        button class="btn btn-info btn-lg btn-block" type="button" data-action="transition"
                            data-expected="queued" data-to="preparing" data-order-id=(id)
                            aria-label=(action_name(copy::KITCHEN_START)) {
                            (copy::KITCHEN_START)
                        }
                    }
                    OrderStatus::Preparing => {
                        button class="btn btn-success btn-lg btn-block" type="button" data-action="transition"
                            data-expected="preparing" data-to="ready" data-order-id=(id)
                            aria-label=(action_name(copy::KITCHEN_READY)) {
                            (icon_with(Icon::Check, IconWeight::Bold, IconSize::Sm, None)) (copy::KITCHEN_READY)
                        }
                        @let back = return_label(OrderStatus::Queued);
                        @if overflow {
                            (ticket_more(code, html! {
                                button class="btn btn-secondary btn-block" type="button" data-action="return"
                                    data-to="queued" data-order-id=(id) aria-label=(action_name(&back)) {
                                    (icon_with(Icon::ArrowCounterClockwise, IconWeight::Regular, IconSize::Sm, None))
                                    (back)
                                }
                            }))
                        } @else {
                            button class="btn btn-ghost btn-block" type="button" data-action="return"
                                data-to="queued" data-order-id=(id) aria-label=(action_name(&back)) {
                                (icon_with(Icon::ArrowCounterClockwise, IconWeight::Regular, IconSize::Sm, None))
                                (back)
                            }
                        }
                    }
                    OrderStatus::Ready => {
                        button class="btn btn-primary btn-lg btn-block" type="button" data-action="transition"
                            data-expected="ready" data-to="completed" data-order-id=(id)
                            aria-label=(action_name(copy::KITCHEN_COLLECTED)) {
                            (copy::KITCHEN_COLLECTED)
                        }
                        @let back = return_label(OrderStatus::Preparing);
                        @if overflow {
                            (ticket_more(code, html! {
                                button class="btn btn-secondary btn-block" type="button" data-action="recall"
                                    data-order-id=(id) aria-label=(action_name(copy::KITCHEN_RECALL)) {
                                    (icon_with(Icon::SpeakerHigh, IconWeight::Regular, IconSize::Sm, None)) (copy::KITCHEN_RECALL)
                                }
                                button class="btn btn-secondary btn-block" type="button" data-action="return"
                                    data-to="preparing" data-order-id=(id) aria-label=(action_name(&back)) {
                                    (icon_with(Icon::ArrowCounterClockwise, IconWeight::Regular, IconSize::Sm, None))
                                    (back)
                                }
                            }))
                        } @else {
                            div class="btn-row" {
                                button class="btn btn-secondary" type="button" data-action="recall" data-order-id=(id)
                                    aria-label=(action_name(copy::KITCHEN_RECALL)) {
                                    (icon_with(Icon::SpeakerHigh, IconWeight::Regular, IconSize::Sm, None)) (copy::KITCHEN_RECALL)
                                }
                                button class="btn btn-ghost" type="button" data-action="return" data-to="preparing"
                                    data-order-id=(id) aria-label=(action_name(&back)) {
                                    (back)
                                }
                            }
                        }
                    }
                    OrderStatus::Completed => {
                        @let back = return_label(OrderStatus::Ready);
                        button class="btn btn-secondary btn-block" type="button" data-action="return"
                            data-to="ready" data-order-id=(id) aria-label=(action_name(&back)) {
                            (icon_with(Icon::ArrowCounterClockwise, IconWeight::Regular, IconSize::Sm, None))
                            (back)
                        }
                    }
                    OrderStatus::Voided => {
                        button class="btn btn-secondary btn-block" type="button" data-action="dismiss-void" data-order-id=(id) {
                            (copy::KITCHEN_VOID_DISMISS)
                        }
                    }
                    OrderStatus::PendingPayment | OrderStatus::Cancelled => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pos_core::{Channel, KitchenLine, OrderId};

    fn ticket(status: OrderStatus, paid_at: i64) -> KitchenTicket {
        KitchenTicket {
            order_id: OrderId("8d6f0f2e-2b51-4c79-9a8f-0d3e1b2c3d4e".into()),
            version: 3,
            queue_code: "A-023".into(),
            status,
            service_mode: ServiceMode::DineIn,
            channel: Channel::QrTable,
            table_label: Some("Meja 5".into()),
            nickname: None,
            items: vec![KitchenLine {
                name: "Mie Goreng Pedas".into(),
                qty: 2,
                option_labels: vec!["Level 3".into(), "Telur mata sapi".into()],
                note: Some("Tanpa sayur".into()),
            }],
            item_count: 2,
            paid_at,
            preparing_at: None,
            ready_at: Some(paid_at + 600_000),
            completed_at: None,
            last_called_at: None,
            voided_at: None,
            void_reason: None,
            last_transition: None,
        }
    }

    const SLA: SlaThresholds = SlaThresholds {
        warn_minutes: 8,
        critical_minutes: 12,
    };

    #[test]
    fn ticket_shows_no_money_and_the_nickname_only_when_the_server_sends_it() {
        let html = kitchen_ticket(&ticket(OrderStatus::Queued, 0), 60_000, &SLA).into_string();
        assert!(!html.contains("Rp"), "no money on the kitchen board");
        assert!(
            !html.contains("a.n."),
            "no nickname field, no nickname line"
        );
        assert!(html.contains("2x Mie Goreng Pedas") && html.contains("Level 3, Telur mata sapi"));
        assert!(html.contains("CATATAN KHUSUS:") && html.contains("Tanpa sayur"));
        assert!(html.contains(r#"aria-label="Mulai Siapkan, A-023, Makan di tempat · Meja 5""#));
        assert!(html.contains(">01:00<"));
        assert!(!html.contains(crate::STYLE_ATTR));
        // `nickname` is present only when the outlet shows it on kitchen tickets (D-31).
        let named = KitchenTicket {
            nickname: Some("Budi".into()),
            ..ticket(OrderStatus::Queued, 0)
        };
        let named = kitchen_ticket_with(
            &named,
            0,
            &SLA,
            &KitchenTicketOptions {
                is_new: true,
                ..KitchenTicketOptions::default()
            },
        )
        .into_string();
        assert!(named.contains("a.n. Budi") && named.contains("is-new") && named.contains("Baru"));
    }

    #[test]
    fn sla_bands_and_actions_per_status() {
        let warn =
            kitchen_ticket(&ticket(OrderStatus::Preparing, 0), 9 * 60_000, &SLA).into_string();
        assert!(warn.contains("ticket sla-warn") && warn.contains("Tandai Siap"));
        let crit = kitchen_ticket(&ticket(OrderStatus::Queued, 0), 13 * 60_000, &SLA).into_string();
        assert!(crit.contains("ticket sla-crit") && crit.contains("Lewat 12 mnt"));
        let ready = kitchen_ticket(&ticket(OrderStatus::Ready, 0), 99 * 60_000, &SLA).into_string();
        assert!(!ready.contains("ticket sla-"), "no SLA band once ready");
        assert!(
            ready.contains("Siap sejak")
                && ready.contains("Panggil Ulang")
                && ready.contains("Tandai Diambil")
        );
        // Every return names its target status (10.2 S4).
        assert!(ready.contains(">Kembalikan ke Disiapkan<"));
        assert!(
            ready.contains(
                r#"aria-label="Kembalikan ke Disiapkan, A-023, Makan di tempat · Meja 5""#
            )
        );
        assert!(warn.contains("Kembalikan ke Antre"));
        let done = kitchen_ticket(&ticket(OrderStatus::Completed, 0), 0, &SLA).into_string();
        assert!(done.contains("Kembalikan ke Siap Diambil"));
        for html in [&warn, &ready, &done] {
            assert!(
                !html.contains(">Kembalikan<"),
                "no return without its target"
            );
        }
    }

    /// 10.2 S4 (pos-web-staff STAFF-V-06): one primary action per ticket, "Panggil Ulang" and
    /// "Kembalikan ke {status}" in the "Lainnya" overflow menu with the same data attributes and
    /// names as the default layout, which itself is unchanged.
    #[test]
    fn the_overflow_layout_keeps_one_primary_action_and_moves_the_rest_into_lainnya() {
        let opts = KitchenTicketOptions::default();
        let foot = |html: &str| html[html.find("ticket-foot").unwrap()..].to_owned();
        let ready =
            kitchen_ticket_overflow(&ticket(OrderStatus::Ready, 0), 0, &SLA, &opts).into_string();
        let more = &ready[ready.find(r#"<details class="ticket-more">"#).unwrap()..];
        let more = &more[..more.find("</details>").unwrap()];
        assert!(
            more.contains(
                r#"<summary class="btn btn-secondary" aria-label="Lainnya, A-023">Lainnya"#
            )
        );
        let recall = r#"<button class="btn btn-secondary btn-block" type="button" data-action="recall" data-order-id="8d6f0f2e-2b51-4c79-9a8f-0d3e1b2c3d4e" aria-label="Panggil Ulang, A-023, Makan di tempat · Meja 5">"#;
        let back = r#"<button class="btn btn-secondary btn-block" type="button" data-action="return" data-to="preparing" data-order-id="8d6f0f2e-2b51-4c79-9a8f-0d3e1b2c3d4e" aria-label="Kembalikan ke Disiapkan, A-023, Makan di tempat · Meja 5">"#;
        assert!(more.contains(recall) && more.contains(back), "{more}");
        // Outside the menu the foot holds only the one full-width primary action.
        let outside = foot(&ready).replace(more, "");
        assert_eq!(outside.matches("<button").count(), 1, "{outside}");
        assert!(outside.contains(r#"class="btn btn-primary btn-lg btn-block""#));
        assert!(outside.contains(r#"data-to="completed""#));
        let preparing = kitchen_ticket_overflow(&ticket(OrderStatus::Preparing, 0), 0, &SLA, &opts)
            .into_string();
        let more = &preparing[preparing.find(r#"<details class="ticket-more">"#).unwrap()..];
        assert!(more.contains(r#"data-action="return" data-to="queued""#));
        assert!(
            !preparing.contains(r#"data-action="recall""#),
            "recall is for ready tickets"
        );
        // Nothing to hide on a queued, completed or voided ticket: no menu.
        for status in [
            OrderStatus::Queued,
            OrderStatus::Completed,
            OrderStatus::Voided,
        ] {
            let html = kitchen_ticket_overflow(&ticket(status, 0), 0, &SLA, &opts).into_string();
            assert!(!html.contains("ticket-more"), "{status:?}");
            assert_eq!(
                html,
                kitchen_ticket_with(&ticket(status, 0), 0, &SLA, &opts).into_string(),
                "{status:?}: the same ticket as the default layout"
            );
        }
        // The default layout keeps its visible secondary actions and no menu.
        let plain =
            kitchen_ticket_with(&ticket(OrderStatus::Ready, 0), 0, &SLA, &opts).into_string();
        assert!(!plain.contains("ticket-more") && plain.contains(r#"<div class="btn-row">"#));
    }

    #[test]
    fn a_voided_ticket_says_stop_with_the_time_and_the_reason() {
        // 1_795_759_500_000 ms is 13.05 WIB (test-vectors.json hhmm).
        let voided = KitchenTicket {
            voided_at: Some(1_795_759_500_000),
            void_reason: Some("Salah input menu".into()),
            ..ticket(OrderStatus::Voided, 0)
        };
        let html = kitchen_ticket(&voided, 0, &SLA).into_string();
        assert!(html.contains("BATAL / VOID: STOP MASAK") && html.contains("Hapus dari Layar"));
        assert!(
            html.contains("Pesanan A-023 dibatalkan pukul 13.05. Alasan: Salah input menu."),
            "{html}"
        );
        assert!(!html.contains("data-action=\"transition\""));
        assert!(html.contains("ticket is-void") && html.contains(r#"role="alert""#));
        // A reason that already ends with a period gets no second one; no reason, no "Alasan".
        let dotted = KitchenTicket {
            void_reason: Some("Pelanggan batal.".into()),
            voided_at: None,
            ..voided.clone()
        };
        let dotted = kitchen_ticket(&dotted, 0, &SLA).into_string();
        assert!(dotted.contains("Pesanan A-023 dibatalkan. Alasan: Pelanggan batal.<"));
        let bare = KitchenTicket {
            void_reason: None,
            ..voided
        };
        let bare = kitchen_ticket(&bare, 0, &SLA).into_string();
        assert!(bare.contains("dibatalkan pukul 13.05.<") && !bare.contains("Alasan"));
    }
}
