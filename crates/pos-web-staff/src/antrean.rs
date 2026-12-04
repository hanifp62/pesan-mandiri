//! S4 Antrean Dapur (BUILD_SPEC 10.2 S4, 11.7; 03 S4): three columns "Antre", "Disiapkan",
//! "Siap Diambil" (column buttons on narrow screens), tickets from `pos_ui::components::
//! kitchen_ticket_overflow` (one primary action per ticket, "Panggil Ulang" and "Kembalikan" in
//! its "Lainnya" menu, 10.2 S4; no money anywhere, 06 SEC-58), a voided ticket with "BATAL /
//! VOID: STOP MASAK" staying in the column and place it had (03 S4.4), the "Atur Ketersediaan"
//! and "Baru Selesai" dialogs, the new-day Habis reminder,
//! the sound gate and the wake lock state. Light by default (consistent across all staff
//! surfaces, synced via `pm_theme_kasir`, `pm_theme_antrean`, and `pm_theme_admin`).
//! `antrean.js` adds the one-tap transitions with the 5 s undo, Kembalikan, Panggil Ulang, the
//! live stream and the ticket sound.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use maud::{Markup, html};
use pos_core::api::{AvailabilityItem, BoardSnapshot, KitchenTicket};
use pos_core::auth::KitchenOps;
use pos_core::{AppState, OrderStatus};
use pos_ui::components::{
    ButtonKind, ButtonSpec, ChipKind, FieldKind, FieldSpec, KitchenTicketOptions,
    availability_switch, banner, button, dialog, kitchen_ticket_overflow, noscript_note,
    status_chip, text_field,
};
use pos_ui::copy as ui_copy;
use pos_ui::icons::{Icon, IconSize, IconWeight};
use pos_ui::layout::{PageMeta, PermissionsSet, StaffNav, StaffShellNav, staff_shell};
use pos_ui::theme::theme_from_headers;
use serde_json::json;

use crate::common::{PageRole, icon_templates, labels, staff_asset, staff_error_page, staff_page};
use crate::copy;

/// Icons `antrean.js` clones into live tickets, with the exact weights and sizes
/// `kitchen_ticket_overflow` uses.
const ICONS: [(&str, Icon, IconWeight, IconSize); 15] = [
    ("timer-sm", Icon::Timer, IconWeight::Regular, IconSize::Sm),
    (
        "warning-octagon",
        Icon::WarningOctagon,
        IconWeight::Fill,
        IconSize::Sm,
    ),
    ("bag", Icon::Bag, IconWeight::Regular, IconSize::Xs),
    (
        "fork-knife",
        Icon::ForkKnife,
        IconWeight::Regular,
        IconSize::Xs,
    ),
    (
        "bell-ringing",
        Icon::BellRinging,
        IconWeight::Regular,
        IconSize::Xs,
    ),
    ("check-bold", Icon::Check, IconWeight::Bold, IconSize::Sm),
    (
        "arrow-ccw",
        Icon::ArrowCounterClockwise,
        IconWeight::Regular,
        IconSize::Sm,
    ),
    (
        "speaker-high",
        Icon::SpeakerHigh,
        IconWeight::Regular,
        IconSize::Sm,
    ),
    (
        "speaker-slash",
        Icon::SpeakerSlash,
        IconWeight::Regular,
        IconSize::Xs,
    ),
    (
        "warning-circle",
        Icon::WarningCircle,
        IconWeight::Regular,
        IconSize::Md,
    ),
    (
        "check-circle",
        Icon::CheckCircle,
        IconWeight::Regular,
        IconSize::Md,
    ),
    (
        "prohibit",
        Icon::Prohibit,
        IconWeight::Regular,
        IconSize::Xs,
    ),
    ("check", Icon::Check, IconWeight::Regular, IconSize::Xs),
    ("info", Icon::Info, IconWeight::Regular, IconSize::Md),
    // the "Lainnya" summary of a ticket's overflow menu (10.2 S4)
    (
        "caret-down",
        Icon::CaretDown,
        IconWeight::Regular,
        IconSize::Xs,
    ),
];

/// `GET /staff/antrean` (KitchenOps; S4).
pub(crate) async fn antrean_page(
    State(s): State<AppState>,
    who: PageRole<KitchenOps>,
    headers: HeaderMap,
) -> Response {
    let loaded = async {
        let staff = pos_core::services::auth::me(&s, &who).await?;
        let summary = pos_core::services::cashier::staff_summary(&s, &who).await?;
        let board = pos_core::services::kitchen::board(&s, &who).await?;
        Ok::<_, pos_core::AppError>((staff, summary, board))
    }
    .await;
    let (staff, summary, board) = match loaded {
        Ok(v) => v,
        Err(e) => return staff_error_page(e),
    };
    let theme = theme_from_headers(
        &headers,
        StaffNav::Antrean.theme_cookie(),
        StaffNav::Antrean.default_theme(),
    );
    let offset = staff.outlet.utc_offset_minutes;
    let data = json!({
        "server_now": board.server_now,
        "utc_offset": offset,
        "role": who.role,
        // the undo of this account's own step survives a reload (03 S4.9 `pending_undo`)
        "staff_name": staff.display_name,
        "outlet_name": staff.outlet.display_name,
        "board": board,
        "labels": labels(),
    });
    let title = format!("Antrean Dapur \u{b7} {}", staff.outlet.display_name);
    let styles = [staff_asset(&s, "staff.css")];
    let scripts = [staff_asset(&s, "js/antrean.js")];
    let meta = PageMeta::new(&title)
        .with_styles(&styles)
        .with_scripts(&scripts)
        .with_csrf(&who.csrf_token)
        .with_data("antrean-data", &data)
        .with_theme(theme)
        .with_body_class("kb-body")
        .with_permissions(PermissionsSet::Default);
    let nav = StaffShellNav::new(StaffNav::Antrean).with_summary(&summary);
    let body = page_body(&board, offset);
    staff_page(
        staff_shell(&meta, &staff, nav, body),
        PermissionsSet::Default,
    )
}

fn ticket(t: &KitchenTicket, board: &BoardSnapshot, offset: i32) -> Markup {
    let opts = KitchenTicketOptions {
        is_new: matches!(t.status, OrderStatus::Queued)
            && board.server_now.saturating_sub(t.paid_at) < 60_000,
        utc_offset_minutes: offset,
    };
    kitchen_ticket_overflow(t, board.server_now, &board.sla, &opts)
}

/// The column a voided ticket stays in (03 S4.4: the danger band on the ticket, which stays
/// until "Hapus dari Layar"): the status the void event left (`last_transition.from`), so the
/// band appears where the cook last saw the ticket; a collected order shows in Siap Diambil.
/// Without that event the step timestamps decide. `antrean.js` `voidColumn` is the same rule.
fn void_column(t: &KitchenTicket) -> &'static str {
    let from = t
        .last_transition
        .as_ref()
        .filter(|lt| lt.to == OrderStatus::Voided)
        .map(|lt| lt.from);
    match from {
        Some(OrderStatus::Queued) => "queued",
        Some(OrderStatus::Preparing) => "preparing",
        Some(OrderStatus::Ready | OrderStatus::Completed) => "ready",
        _ if t.ready_at.is_some() || t.completed_at.is_some() => "ready",
        _ if t.preparing_at.is_some() => "preparing",
        _ => "queued",
    }
}

/// One board column: heading with its count (voided tickets are not counted), its tickets with
/// the voided ones in their place (oldest paid first, so a void never pushes the most urgent
/// ticket down), the column-specific empty copy.
fn column(
    key: &str,
    label: &str,
    empty: &str,
    tickets: &[KitchenTicket],
    board: &BoardSnapshot,
    offset: i32,
) -> Markup {
    let title_id = format!("kb-col-{key}-title");
    let mut shown: Vec<&KitchenTicket> = board
        .voided
        .iter()
        .filter(|t| void_column(t) == key)
        .chain(tickets)
        .collect();
    shown.sort_by_key(|t| t.paid_at);
    let voided = shown.len() - tickets.len();
    html! {
        section class="kb-col" id=(format!("kb-col-{key}")) data-col=(key) aria-labelledby=(title_id) {
            h2 class="kb-col-title" id=(title_id) {
                span { (label) }
                span class="count-badge kb-count" aria-hidden="true" data-col-count=(key) { (tickets.len()) }
                // a void may sit below the visible part of a scrolled column (R2-03)
                span class="kb-col-void" aria-hidden="true" data-col-void=(key) hidden[voided == 0] {
                    (status_chip(ChipKind::Danger, Icon::WarningOctagon, &copy::tab_voided(voided)))
                }
                span class="sr-only" data-col-sr=(key) {
                    ", " (tickets.len()) " pesanan"
                    @if voided > 0 { ", " (copy::tab_voided(voided)) }
                }
            }
            div class="kb-list" data-list=(key) {
                @for t in &shown { (ticket(t, board, offset)) }
            }
            p class="kb-empty text-muted" data-empty=(key) hidden[!shown.is_empty()] { (empty) }
        }
    }
}

fn page_body(board: &BoardSnapshot, offset: i32) -> Markup {
    let sold_out: Vec<&AvailabilityItem> =
        board.availability.iter().filter(|i| !i.available).collect();
    let stale = board.habis_since_previous_day.len();
    let label = |s: OrderStatus| ui_copy::order_status_label(s, ui_copy::Audience::Staff);
    html! {
        (noscript_note(ui_copy::NOSCRIPT_ANTREAN))
        div class="kb" data-antrean data-active-col="queued" {
            div class="kb-bar" {
                div class="kb-gate" data-sound-gate {
                    (banner(ChipKind::Info, Icon::SpeakerSlash, copy::SOUND_GATE, None,
                        Some(button(&ButtonSpec::new(copy::SOUND_ENABLE).icon(Icon::SpeakerHigh).data(&[("action", "enable-sound")])))))
                }
                div class="kb-status" {
                    span data-sound-off hidden { (status_chip(ChipKind::Warning, Icon::SpeakerSlash, ui_copy::TICKET_SOUND_OFF)) }
                    span data-awake hidden { (status_chip(ChipKind::Neutral, Icon::Check, copy::SCREEN_AWAKE)) }
                }
                div class="kb-tools" {
                    (button(&ButtonSpec::new(&copy::availability_button(sold_out.len())).icon(Icon::SlidersHorizontal)
                        .id("kb-availability-open").data(&[("dialog-open", "kb-availability")])))
                    (button(&ButtonSpec::new(copy::RECENT).icon(Icon::ArrowCounterClockwise)
                        .id("kb-recent-open").data(&[("dialog-open", "kb-recent")])))
                }
            }
            div class="kb-notes" {
                div data-habis-reminder hidden[stale == 0] {
                    (banner(ChipKind::Warning, Icon::Warning, &copy::habis_reminder(stale), None, Some(html! {
                        div class="btn-row" {
                            (button(&ButtonSpec::new(copy::AVAILABILITY).data(&[("dialog-open", "kb-availability")])))
                            (button(&ButtonSpec::new(copy::LATER).kind(ButtonKind::Ghost).data(&[("action", "dismiss-reminder")])))
                        }
                    })))
                }
                div data-wake-note hidden {
                    (banner(ChipKind::Info, Icon::Info, copy::WAKE_UNSUPPORTED, None,
                        Some(button(&ButtonSpec::new(copy::UNDERSTOOD).kind(ButtonKind::Ghost).data(&[("action", "dismiss-wake")])))))
                }
            }
            div class="kb-board" role="region" aria-label=(copy::BOARD) data-board {
                div class="kb-tabs" role="group" aria-label=(copy::BOARD_TABS) {
                    @for (key, status, list) in [("queued", OrderStatus::Queued, &board.queued), ("preparing", OrderStatus::Preparing, &board.preparing), ("ready", OrderStatus::Ready, &board.ready)] {
                        @let voided = board.voided.iter().filter(|t| void_column(t) == key).count();
                        button class="kb-tab" type="button" aria-pressed=(if key == "queued" { "true" } else { "false" }) data-show-col=(key) {
                            span { (label(status)) }
                            span class="count-badge" data-tab-count=(key) { (list.len()) }
                            span class="kb-tab-void" data-tab-void=(key) hidden[voided == 0] { (copy::tab_voided(voided)) }
                        }
                    }
                }
                div class="kb-cols" {
                    (column("queued", label(OrderStatus::Queued), copy::EMPTY_QUEUED, &board.queued, board, offset))
                    (column("preparing", label(OrderStatus::Preparing), copy::EMPTY_PREPARING, &board.preparing, board, offset))
                    (column("ready", label(OrderStatus::Ready), copy::EMPTY_READY, &board.ready, board, offset))
                }
            }
        }
        (availability_dialog(board, &sold_out))
        (recent_dialog(board, offset))
        (icon_templates(&ICONS))
    }
}

fn availability_dialog(board: &BoardSnapshot, sold_out: &[&AvailabilityItem]) -> Markup {
    let search = FieldSpec {
        id: "kb-av-search",
        name: "q",
        label: copy::SEARCH_MENU,
        kind: FieldKind::Search,
        autocomplete: Some("off"),
        maxlength: Some(60),
        ..FieldSpec::default()
    };
    let mut categories: Vec<&str> = Vec::new();
    for item in &board.availability {
        if !categories.contains(&item.category_name.as_str()) {
            categories.push(item.category_name.as_str());
        }
    }
    let names: Vec<&str> = sold_out.iter().map(|i| i.name.as_str()).collect();
    html! {
        (dialog("kb-availability", copy::AVAILABILITY, html! {
            div class="stack kb-av" data-availability {
                (text_field(&search))
                p class="kb-av-soldout" data-av-soldout {
                    strong { (copy::AVAILABILITY_SOLD_OUT) " (" span data-av-count { (sold_out.len()) } ")" }
                    span data-av-names { @if !names.is_empty() { ": " (names.join(", ")) } }
                }
                @for cat in &categories {
                    section class="kb-av-cat" data-av-cat {
                        h3 class="text-ui-label text-muted" { (cat) }
                        ul class="list-plain kb-av-list" role="list" {
                            @for item in board.availability.iter().filter(|i| i.category_name == *cat) {
                                li class="kb-av-item" data-av-item=(item.item_id.as_str()) data-name=(item.name.to_lowercase()) {
                                    (availability_switch(&format!("av-{}", item.item_id), &item.name, item.available))
                                    @if !item.options.is_empty() {
                                        ul class="list-plain kb-av-options" role="list" {
                                            @for o in &item.options {
                                                // an option group shared by several items shows its options under each of
                                                // them: the id names the item as well, so every label names its own switch
                                                // (WCAG 1.3.1, 4.1.2); antrean.js finds the option by `data-av-option`
                                                li data-av-option=(o.option_id.as_str()) {
                                                    (availability_switch(&format!("avo-{}-{}", item.item_id, o.option_id), &format!("{}: {}", o.group_name, o.name), o.available))
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                p class="text-muted" data-av-empty hidden { "Tidak ada menu yang cocok. Cek ejaan atau hapus pencarian." }
            }
        }, html! {
            (button(&ButtonSpec::new(ui_copy::CLOSE).data(&[("dialog-close", "")])))
        }))
    }
}

fn recent_dialog(board: &BoardSnapshot, offset: i32) -> Markup {
    html! {
        (dialog("kb-recent", copy::RECENT, html! {
            div class="stack" {
                p class="text-muted" { (copy::RECENT_HELP) }
                div class="stack kb-recent-list" data-list="completed" {
                    @for t in &board.recently_completed { (ticket(t, board, offset)) }
                }
                p class="text-muted" data-empty="completed" hidden[!board.recently_completed.is_empty()] { (copy::RECENT_EMPTY) }
            }
        }, html! {
            (button(&ButtonSpec::new(ui_copy::CLOSE).data(&[("dialog-close", "")])))
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pos_core::api::{AvailabilityOption, SlaThresholds, TransitionView};
    use pos_core::{
        Channel, KitchenLine, MenuItemId, OptionId, OrderId, ServiceMode, TransitionKind,
    };

    fn ticket(id: &str, status: OrderStatus) -> KitchenTicket {
        KitchenTicket {
            order_id: OrderId(id.into()),
            version: 1,
            queue_code: format!("Q-{id}"),
            status,
            service_mode: ServiceMode::Takeaway,
            channel: Channel::Cashier,
            table_label: None,
            nickname: None,
            items: vec![KitchenLine {
                name: "Mie Goreng Contoh".into(),
                qty: 1,
                option_labels: Vec::new(),
                note: None,
            }],
            item_count: 1,
            paid_at: 0,
            preparing_at: None,
            ready_at: None,
            completed_at: None,
            last_called_at: None,
            voided_at: None,
            void_reason: None,
            last_transition: None,
        }
    }

    fn voided_from(id: &str, from: OrderStatus, paid_at: i64) -> KitchenTicket {
        KitchenTicket {
            paid_at,
            voided_at: Some(60_000),
            last_transition: Some(TransitionView {
                transition_id: 9,
                from,
                to: OrderStatus::Voided,
                kind: TransitionKind::Voided,
                at: 60_000,
                by_name: Some("Pemilik Contoh".into()),
                undo_until: None,
            }),
            ..ticket(id, OrderStatus::Voided)
        }
    }

    fn board(voided: Vec<KitchenTicket>) -> BoardSnapshot {
        BoardSnapshot {
            seq: 0,
            boot_id: "b".into(),
            server_now: 120_000,
            business_date: "2026-11-28".into(),
            sla: SlaThresholds {
                warn_minutes: 8,
                critical_minutes: 12,
            },
            queued: vec![ticket("001", OrderStatus::Queued)],
            preparing: Vec::new(),
            ready: Vec::new(),
            recently_completed: Vec::new(),
            voided,
            availability: Vec::new(),
            habis_since_previous_day: Vec::new(),
        }
    }

    #[test]
    fn a_voided_ticket_stays_in_the_column_it_was_in() {
        assert_eq!(
            void_column(&voided_from("a", OrderStatus::Queued, 0)),
            "queued"
        );
        assert_eq!(
            void_column(&voided_from("b", OrderStatus::Preparing, 0)),
            "preparing"
        );
        assert_eq!(
            void_column(&voided_from("c", OrderStatus::Ready, 0)),
            "ready"
        );
        assert_eq!(
            void_column(&voided_from("d", OrderStatus::Completed, 0)),
            "ready"
        );
        // without the void event the step times decide
        let mut cooked = ticket("e", OrderStatus::Voided);
        cooked.preparing_at = Some(30_000);
        assert_eq!(void_column(&cooked), "preparing");
        assert_eq!(void_column(&ticket("f", OrderStatus::Voided)), "queued");
    }

    #[test]
    fn voided_tickets_keep_their_place_and_leave_the_counts_alone() {
        // UX-08: no "Dibatalkan" block above the board pushes the columns below the fold; a
        // void stays where its ticket was (oldest paid first), so the older Q-001 stays on top
        let b = board(vec![
            voided_from("v1", OrderStatus::Preparing, 10_000),
            voided_from("v2", OrderStatus::Queued, 30_000),
        ]);
        let html = page_body(&b, 420).into_string();
        assert!(!html.contains("kb-voided"), "{html}");
        let queued = html.find("data-list=\"queued\"").expect("queued list");
        let preparing = html
            .find("data-list=\"preparing\"")
            .expect("preparing list");
        let v2 = html.find("Q-v2").expect("void in Antre");
        let first_queued = html.find("Q-001").expect("queued ticket");
        assert!(
            queued < first_queued && first_queued < v2 && v2 < preparing,
            "{html}"
        );
        let v1 = html.find("Q-v1").expect("void in Disiapkan");
        assert!(v1 > preparing, "{html}");
        // counts are active tickets only; the void shows as a note on the column button
        assert!(html.contains(r#"data-col-count="queued">1<"#), "{html}");
        assert!(html.contains(r#"data-col-count="preparing">0<"#), "{html}");
        assert!(
            html.contains(r#"data-tab-void="preparing">1 batal<"#),
            "{html}"
        );
        assert!(html.contains(r#"data-tab-void="ready" hidden"#), "{html}");
        // the Disiapkan column holds only the void, so its empty text is hidden
        assert!(html.contains(r#"data-empty="preparing" hidden"#), "{html}");
        assert!(html.contains("BATAL"), "{html}");
    }

    /// The `<article>` of one ticket in the rendered board.
    fn article<'h>(html: &'h str, id: &str) -> &'h str {
        let start = html
            .find(&format!(r#"data-order-id="{id}""#))
            .and_then(|at| html[..at].rfind("<article"))
            .expect("ticket article");
        let end = start + html[start..].find("</article>").expect("article end");
        &html[start..end]
    }

    #[test]
    fn tickets_show_one_primary_action_and_the_rest_under_lainnya() {
        // STAFF-V-06 (10.2 S4): "Panggil Ulang" and "Kembalikan" live in the overflow menu
        let mut b = board(Vec::new());
        b.preparing = vec![ticket("p1", OrderStatus::Preparing)];
        b.ready = vec![KitchenTicket {
            ready_at: Some(60_000),
            ..ticket("r1", OrderStatus::Ready)
        }];
        let html = page_body(&b, 420).into_string();

        let queued = article(&html, "001");
        assert!(
            !queued.contains("ticket-more"),
            "nothing to put away: {queued}"
        );
        assert!(queued.contains(r#"data-to="preparing""#), "{queued}");

        let preparing = article(&html, "p1");
        let menu = &preparing[preparing
            .find(r#"<details class="ticket-more">"#)
            .expect("menu")..];
        assert!(menu.contains(r#"aria-label="Lainnya, Q-p1""#), "{menu}");
        assert!(
            menu.contains(r#"data-action="return" data-to="queued""#),
            "{menu}"
        );
        assert!(menu.contains("Kembalikan ke Antre"), "{menu}");
        let primary = &preparing[..preparing.find("<details").unwrap_or(preparing.len())];
        assert!(
            primary.contains(r#"data-to="ready""#),
            "primary stays outside: {primary}"
        );

        let ready = article(&html, "r1");
        assert!(
            !ready.contains(r#"class="btn-row""#),
            "no inline second row: {ready}"
        );
        let menu = &ready[ready
            .find(r#"<details class="ticket-more">"#)
            .expect("menu")..];
        assert!(menu.contains(r#"data-action="recall""#), "{menu}");
        assert!(
            menu.contains(r#"data-action="return" data-to="preparing""#),
            "{menu}"
        );
        assert!(menu.contains("Kembalikan ke Disiapkan"), "{menu}");
        assert!(
            menu.matches(r#"class="btn btn-secondary btn-block""#)
                .count()
                == 2,
            "44 px block items: {menu}"
        );

        // antrean.js clones the summary's caret for streamed tickets
        assert!(
            html.contains(r#"<template id="i-caret-down">"#),
            "caret template"
        );
    }

    /// Every value of `attr="..."` in the rendered markup.
    fn attr_values<'h>(html: &'h str, attr: &str) -> Vec<&'h str> {
        let open = format!(" {attr}=\"");
        html.match_indices(&open)
            .map(|(at, m)| {
                let rest = &html[at + m.len()..];
                &rest[..rest.find('"').expect("closing quote")]
            })
            .collect()
    }

    #[test]
    fn every_availability_switch_keeps_an_id_and_a_label_of_its_own() {
        // F-A11Y-01: "Level pedas" belongs to two items, so its option shows under both; one id
        // per option made the second label name the first switch and left the second one nameless
        let level = AvailabilityOption {
            option_id: OptionId("opt-level-0".into()),
            group_name: "Level pedas".into(),
            name: "Level 0".into(),
            available: true,
        };
        let item = |id: &str, name: &str, options: Vec<AvailabilityOption>| AvailabilityItem {
            item_id: MenuItemId(id.into()),
            name: name.into(),
            category_name: "Makanan".into(),
            available: true,
            changed_at: 0,
            options,
        };
        let mut b = board(Vec::new());
        b.availability = vec![
            item("mi-goreng", "Mie Goreng Contoh", vec![level.clone()]),
            item("mi-kuah", "Mie Kuah Contoh", vec![level.clone()]),
            item("es-teh", "Es Teh Contoh", Vec::new()),
        ];
        let html = page_body(&b, 420).into_string();

        assert_eq!(
            html.matches(r#"data-av-option="opt-level-0""#).count(),
            2,
            "{html}"
        );
        let ids = attr_values(&html, "id");
        let mut seen = std::collections::HashSet::new();
        for id in &ids {
            assert!(seen.insert(*id), "duplicate id {id}");
        }
        let labels = attr_values(&html, "for");
        assert_eq!(
            labels.iter().filter(|l| l.starts_with("av")).count(),
            5,
            "one label per switch, three items and two option copies: {labels:?}"
        );
        for target in labels {
            assert_eq!(
                ids.iter().filter(|id| **id == target).count(),
                1,
                "label for={target}"
            );
        }
        for id in [
            "avo-mi-goreng-opt-level-0-switch",
            "avo-mi-kuah-opt-level-0-switch",
        ] {
            assert!(
                html.contains(&format!(r#"for="{id}""#)) && html.contains(&format!(r#"id="{id}""#)),
                "{id}: {html}"
            );
        }
    }

    #[test]
    fn a_column_title_names_its_voids_on_the_wide_board() {
        // R2-03: a void below the visible part of a scrolled column still shows in the title
        let b = board(vec![voided_from("v1", OrderStatus::Queued, 30_000)]);
        let html = page_body(&b, 420).into_string();
        let title = |key: &str| {
            let start = html
                .find(&format!(r#"id="kb-col-{key}-title""#))
                .expect("column title");
            let end = start + html[start..].find("</h2>").expect("title end");
            html[start..end].to_owned()
        };
        let queued = title("queued");
        assert!(queued.contains(r#"data-col-void="queued""#), "{queued}");
        assert!(
            !queued.contains(r#"data-col-void="queued" hidden"#),
            "{queued}"
        );
        assert!(queued.contains("chip-danger"), "{queued}");
        assert!(queued.contains("1 batal"), "{queued}");
        assert!(queued.contains(", 1 pesanan, 1 batal"), "{queued}");
        let ready = title("ready");
        assert!(ready.contains(r#"data-col-void="ready" hidden"#), "{ready}");
        assert!(ready.contains(", 0 pesanan<"), "{ready}");
    }
}
