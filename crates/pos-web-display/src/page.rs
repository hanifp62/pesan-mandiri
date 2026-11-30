//! The queue TV page (BUILD_SPEC 10.3 D1 to D6; research 04 3.1 to 4.5): one 16:9 stage
//! rendered from the `TvSnapshot`, so the first paint already shows the real queue (no loading
//! skeleton, 04 3.10), plus the controls and templates `tv.js` needs to keep it live. Only
//! allowlisted TV data (6.4) is rendered: queue codes, counts, the service mode on the live
//! card, outlet name and logo, the clock. No name, item, amount, table or method.

use axum::http::{HeaderName, HeaderValue, header};
use axum::response::Response;
use maud::{Markup, html};
use pos_core::api::{TvCall, TvEntry, TvSettings, TvSnapshot};
use pos_core::{ReduceMotion, ServiceMode, TvTheme};
use pos_ui::Theme;
use pos_ui::assets::asset_url;
use pos_ui::components::{
    Audience, ButtonKind, ButtonSize, ButtonSpec, button, monogram_text, noscript_note,
    switch_plain,
};
use pos_ui::copy as ui_copy;
use pos_ui::format::hhmm;
use pos_ui::icons::{Icon, icon};
use pos_ui::layout::{PageMeta, PermissionsSet, display_shell, page_response};

use crate::copy;

/// Slots of "Sedang Disiapkan" (04 3.7: 2 columns x 5 rows).
pub(crate) const PREPARING_CAPACITY: usize = 10;
/// The oldest numbers kept when the left column overflows (04 3.7).
pub(crate) const PREPARING_HEAD: usize = 8;
/// Slots of the "Siap Diambil" list below the card (04 3.7: 3 x 3).
pub(crate) const READY_CAPACITY: usize = 9;
/// The right list keeps no head: "+N lainnya" first, then the newest (04 3.7).
pub(crate) const READY_HEAD: usize = 0;

/// Icons of the guidance strip items (04 3.6: `QrCode`, `Receipt`; the third names the call).
const GUIDE_ICONS: [Icon; 3] = [Icon::QrCode, Icon::Receipt, Icon::BellRinging];

/// One cell of a TV list: a number or the "+N lainnya" tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Slot<'a> {
    /// A queue number.
    Code(&'a TvEntry),
    /// The overflow tile with the count of hidden numbers.
    More(usize),
}

/// 04 3.7 `truncate`: a FIFO list cut to `capacity` slots that keeps the `head` oldest, one
/// "+N lainnya" tile and the newest tail. Positions of shown numbers never change on append.
pub(crate) fn truncate<'a>(list: &[&'a TvEntry], capacity: usize, head: usize) -> Vec<Slot<'a>> {
    if list.len() <= capacity {
        return list.iter().map(|e| Slot::Code(e)).collect();
    }
    let head = head.min(capacity.saturating_sub(1));
    let tail = capacity.saturating_sub(head + 1);
    let hidden = list.len() - head - tail;
    let mut out: Vec<Slot<'a>> = list.iter().take(head).map(|e| Slot::Code(e)).collect();
    out.push(Slot::More(hidden));
    out.extend(list.iter().skip(list.len() - tail).map(|e| Slot::Code(e)));
    out
}

/// What the call card shows (04 3.7 call card state machine; `stale` is client-side only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Card<'a> {
    /// The amber live call, with the number's service mode when the number is listed.
    Live(&'a TvCall, Option<ServiceMode>),
    /// The live number left while other ready numbers remain (never promoted, 04 3.7).
    IdleAfter,
    /// Nothing is ready.
    IdleEmpty,
}

/// The snapshot in display order (04 3.7: FIFO by `at_ms`, ties by number).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Board<'a> {
    /// Public status queued or preparing, oldest paid first.
    pub(crate) preparing: Vec<&'a TvEntry>,
    /// Ready within the TTL, oldest ready first (the live number included).
    pub(crate) ready: Vec<&'a TvEntry>,
    /// The latest announced call when its number is still ready.
    pub(crate) live: Option<&'a TvCall>,
}

impl<'a> Board<'a> {
    /// Sorts the snapshot (the API sends `ready` newest first; the TV shows FIFO).
    pub(crate) fn new(snap: &'a TvSnapshot) -> Self {
        let mut preparing: Vec<&TvEntry> = snap.preparing.iter().collect();
        preparing.sort_by_key(|e| (e.at_ms, e.no));
        let mut ready: Vec<&TvEntry> = snap.ready.iter().collect();
        ready.sort_by_key(|e| (e.at_ms, e.no));
        let live = snap
            .call
            .as_ref()
            .filter(|c| ready.iter().any(|e| e.code == c.code));
        Self {
            preparing,
            ready,
            live,
        }
    }

    /// The ready numbers below the card: every ready number except the live one.
    pub(crate) fn ready_list(&self) -> Vec<&'a TvEntry> {
        self.ready
            .iter()
            .copied()
            .filter(|e| self.live.is_none_or(|c| c.code != e.code))
            .collect()
    }

    /// The call card state.
    pub(crate) fn card(&self) -> Card<'a> {
        match self.live {
            Some(call) => Card::Live(
                call,
                self.ready
                    .iter()
                    .find(|e| e.code == call.code)
                    .map(|e| e.mode),
            ),
            None if self.ready.is_empty() => Card::IdleEmpty,
            None => Card::IdleAfter,
        }
    }
}

/// `"{n} pesanan"`.
pub(crate) fn count_text(n: usize) -> String {
    copy::COUNT.replace("{n}", &n.to_string())
}

/// `"+{n} lainnya"`.
pub(crate) fn more_text(n: usize) -> String {
    copy::MORE.replace("{n}", &n.to_string())
}

/// Codes with four or more digits render at 84% (04 3.5: `Q-1024` must fit the cell).
fn is_long(code: &str) -> bool {
    code.split_once('-')
        .is_some_and(|(_, digits)| digits.chars().count() > 3)
}

fn theme(t: TvTheme) -> Theme {
    match t {
        TvTheme::Dark => Theme::Dark,
        TvTheme::Light => Theme::Light,
    }
}

/// Body classes from the TV settings: the overscan margin (04 3.1) and "Kurangi gerak" (04 7).
pub(crate) fn body_classes(settings: &TvSettings) -> String {
    let mut classes = vec!["tv-body"];
    match settings.safe_margin_permille {
        m if m >= 50 => classes.push("tv-safe-50"),
        m if m >= 25 => classes.push("tv-safe-25"),
        _ => {}
    }
    match settings.reduce_motion {
        ReduceMotion::On => classes.push("reduce-motion"),
        ReduceMotion::Auto | ReduceMotion::Off => {}
    }
    classes.join(" ")
}

/// The JSON island value of `value`. A value that does not serialize is logged and sent as
/// `null`: the stage is already rendered on the server, and `tv.js` then loads the snapshot on
/// the first stream `hello` (pos-ui `sse.js` refetches when `initial` is missing).
pub(crate) fn island<T: serde::Serialize>(value: &T) -> serde_json::Value {
    serde_json::to_value(value).unwrap_or_else(|e| {
        tracing::error!(event = "tv_data_unserializable", error = %e, "tv data island did not serialize");
        serde_json::Value::Null
    })
}

/// The full page response: `no-store`, `noindex` and the TV `Permissions-Policy` (5.6, 8.G).
pub(crate) fn render(asset_version: &str, slug: &str, snap: &TvSnapshot) -> Response {
    let styles = [asset_url(asset_version, crate::SURFACE, "tv.css")];
    let scripts = [asset_url(asset_version, crate::SURFACE, "js/tv.js")];
    let data = island(snap);
    let title = format!("{} \u{b7} {}", copy::PAGE_TITLE, snap.outlet.name);
    let body_class = body_classes(&snap.settings);
    let meta = PageMeta::new(&title)
        .with_theme(theme(snap.settings.theme))
        .with_styles(&styles)
        .with_scripts(&scripts)
        .with_data("tv-data", &data)
        .with_body_class(&body_class)
        .with_permissions(PermissionsSet::Tv);
    let html = display_shell(&meta, stage(slug, snap));
    let mut res = page_response(html, PermissionsSet::Tv);
    let headers = res.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        HeaderName::from_static("x-robots-tag"),
        HeaderValue::from_static("noindex, nofollow"),
    );
    res
}

/// The stage markup (ids and classes are the contract with `tv.js` and `tv.css`).
pub(crate) fn stage(slug: &str, snap: &TvSnapshot) -> Markup {
    let board = Board::new(snap);
    let prep = truncate(&board.preparing, PREPARING_CAPACITY, PREPARING_HEAD);
    let ready = truncate(&board.ready_list(), READY_CAPACITY, READY_HEAD);
    html! {
        div class="tv-stage" id="tv-stage" data-slug=(slug) data-conn="healthy" {
            header class="tv-header" id="tv-header" { (header_row(snap)) }
            div class="tv-banner" id="tv-banner" role="status" hidden {
                (icon(Icon::WifiSlash, None))
                div class="tv-banner-text" {
                    p class="tv-banner-title" { (copy::BANNER_TITLE) }
                    p class="tv-banner-body" id="tv-banner-body" {}
                }
            }
            main class="tv-main" id="main" {
                section class="tv-col tv-prep" id="tv-prep" aria-labelledby="tv-prep-title" {
                    div class="tv-col-head" {
                        h2 class="tv-col-title" id="tv-prep-title" {
                            (icon(Icon::CookingPot, None)) span { (copy::PREPARING) }
                        }
                        p class="tv-count" id="tv-prep-count" { (count_text(board.preparing.len())) }
                    }
                    ol class="tv-list tv-list-prep" id="tv-prep-list" {
                        @for slot in &prep { (slot_item(*slot, "tv-code-prep")) }
                    }
                    p class="tv-empty" id="tv-prep-empty" hidden[!board.preparing.is_empty()] {
                        (copy::PREPARING_EMPTY)
                    }
                }
                section class="tv-col tv-ready" id="tv-ready" aria-labelledby="tv-ready-title" {
                    div class="tv-col-head" {
                        h2 class="tv-col-title" id="tv-ready-title" {
                            (icon(Icon::BellRinging, None)) span { (copy::READY) }
                        }
                        p class="tv-count" id="tv-ready-count" { (count_text(board.ready.len())) }
                    }
                    (call_card(board.card()))
                    ol class="tv-list tv-list-ready" id="tv-ready-list" {
                        @for slot in &ready { (slot_item(*slot, "tv-code-ready")) }
                    }
                }
                div class="tv-notice" id="tv-notice" hidden {
                    h2 class="tv-notice-title" id="tv-notice-title" {}
                    p class="tv-notice-body" id="tv-notice-body" {}
                }
            }
            div class="tv-bottom" id="tv-bottom" {
                ul class="tv-guide" id="tv-guide" {
                    @for ((lead, rest), glyph) in copy::GUIDE.iter().zip(GUIDE_ICONS) {
                        li {
                            (icon(glyph, None))
                            span { strong { (lead) } (rest) }
                        }
                    }
                }
                (unlock_bar())
                (sound_panel())
                div class="tv-toast" id="tv-toast" role="status" hidden {}
                (noscript_note(copy::NOSCRIPT))
            }
            div class="tv-corners" id="tv-corners" hidden {
                span class="tv-corner tv-corner-tl" {}
                span class="tv-corner tv-corner-tr" {}
                span class="tv-corner tv-corner-bl" {}
                span class="tv-corner tv-corner-br" {}
                p class="tv-corners-text" { (copy::CORNERS_TEXT) }
            }
        }
        template id="tv-copy" {
            @for (key, text) in copy::SCRIPT_COPY { span data-k=(key) { (text) } }
        }
        template id="tv-icons" {
            @for i in [Icon::ForkKnife, Icon::Bag, Icon::SpeakerHigh, Icon::SpeakerSlash,
                Icon::ArrowsOut, Icon::ArrowsIn] {
                (icon(i, None))
            }
        }
    }
}

fn header_row(snap: &TvSnapshot) -> Markup {
    let outlet = &snap.outlet;
    html! {
        div class="tv-brand" {
            span class="tv-logo-slot" id="tv-logo" {
                @match &outlet.logo_url {
                    Some(src) => img class="tv-logo" src=(src) alt=(outlet.name);
                    None => span class="tv-monogram" aria-hidden="true" { (monogram_text(&outlet.name)) },
                }
            }
            h1 class="tv-outlet" id="tv-outlet" { (outlet.name) }
            span class="tv-demo" id="tv-demo" hidden[!outlet.demo] { (ui_copy::DEMO_LABEL) }
        }
        div class="tv-status" {
            p class="tv-conn" id="tv-conn" {
                span class="tv-dot" aria-hidden="true" {}
                span { (ui_copy::CONNECTED) }
            }
            // 04 3.8 sound state as a status beside its button, never as the button's label
            // (0.3 Title Case buttons that name the outcome; HCI-F03)
            p class="tv-sound-state" id="tv-sound-state" {
                span class="tv-sound-icon" id="tv-sound-icon" { (icon(Icon::SpeakerSlash, None)) }
                span id="tv-sound-label" { (copy::SOUND_LOCKED) }
            }
            button type="button" class="tv-sound" id="tv-sound" aria-expanded="false"
                aria-controls="tv-panel" aria-describedby="tv-sound-state"
                aria-keyshortcuts="S" { (copy::SOUND_SETTINGS) }
            button type="button" class="tv-fs" id="tv-fs" aria-label=(copy::FULLSCREEN)
                aria-keyshortcuts="F" {
                (icon(Icon::ArrowsOut, None))
            }
            p class="tv-clock" id="tv-clock" { (hhmm(snap.server_time_ms, snap.utc_offset_minutes)) }
        }
    }
}

fn slot_item(slot: Slot<'_>, kind: &str) -> Markup {
    match slot {
        Slot::Code(e) => {
            let class = if is_long(&e.code) {
                format!("tv-code {kind} is-long")
            } else {
                format!("tv-code {kind}")
            };
            html! { li class=(class) data-key=(e.code) { (e.code) } }
        }
        Slot::More(n) => html! { li class="tv-more" data-key="more" { (more_text(n)) } },
    }
}

fn mode_label(mode: ServiceMode) -> (Icon, &'static str) {
    let icon = match mode {
        ServiceMode::DineIn => Icon::ForkKnife,
        ServiceMode::Takeaway => Icon::Bag,
    };
    (icon, ui_copy::service_mode_label(mode, Audience::Customer))
}

fn call_card(card: Card<'_>) -> Markup {
    let (state, code, mode) = match card {
        Card::Live(call, mode) => ("live", Some(call.code.as_str()), mode),
        Card::IdleAfter => ("idle_after", None, None),
        Card::IdleEmpty => ("idle_empty", None, None),
    };
    let idle = match card {
        Card::IdleAfter => copy::IDLE_AFTER,
        Card::IdleEmpty | Card::Live(..) => copy::IDLE_EMPTY,
    };
    html! {
        div class="tv-call" id="tv-call" data-call=(state) {
            p.tv-call-code.is-long[code.is_some_and(is_long)] id="tv-call-code"
                hidden[code.is_none()] { (code.unwrap_or("")) }
            div class="tv-call-side" id="tv-call-side" hidden[code.is_none()] {
                p class="tv-call-label" id="tv-call-label" { (copy::CALL_LIVE) }
                p class="tv-call-mode" id="tv-call-mode" hidden[mode.is_none()] {
                    @if let Some(m) = mode {
                        @let (i, label) = mode_label(m);
                        (icon(i, None)) span { (label) }
                    }
                }
            }
            p class="tv-call-idle" id="tv-call-idle" hidden[code.is_some()] { (idle) }
        }
    }
}

/// The unlock bar (04 4.2). While sound is locked a toast speaks inside it (`#tv-unlock-toast`
/// replaces the lead sentence), so its buttons and the focus stay in place.
fn unlock_bar() -> Markup {
    html! {
        div class="tv-island tv-unlock" id="tv-unlock" hidden {
            p class="tv-unlock-text" {
                span id="tv-unlock-lead" { strong { (copy::UNLOCK_LEAD) } " " (copy::UNLOCK_TEXT) }
                span id="tv-unlock-toast" hidden {}
            }
            div class="tv-actions" {
                (button(&ButtonSpec::new(copy::UNLOCK_BUTTON).kind(ButtonKind::Primary)
                    .size(ButtonSize::Large).icon(Icon::SpeakerHigh).id("tv-unlock-on")))
                (button(&ButtonSpec::new(copy::SILENT_BUTTON).kind(ButtonKind::Secondary)
                    .size(ButtonSize::Large).id("tv-silent")))
            }
        }
    }
}

fn sound_panel() -> Markup {
    html! {
        section class="tv-panel" id="tv-panel" aria-labelledby="tv-panel-title" hidden {
            h2 class="sr-only" id="tv-panel-title" { (copy::PANEL_TITLE) }
            div class="tv-field" {
                label for="tv-volume" { (copy::VOLUME) }
                select class="select" id="tv-volume" {
                    @for step in [20, 40, 60, 80, 100] {
                        option value=(step) selected[step == 80] { (step) "%" }
                    }
                }
            }
            div class="tv-field" id="tv-voice-field" {
                label for="tv-voice" { (copy::VOICE) }
                select class="select" id="tv-voice" aria-describedby="tv-voice-note" {
                    option value="" { (copy::VOICE_OFF) }
                }
            }
            p class="tv-voice-note" id="tv-voice-note" hidden { (copy::NO_VOICE) }
            // WCAG 2.1.4: M, F and S can be switched off (for this page load, 8.F)
            div class="tv-field tv-shortcuts" {
                (switch_plain("tv-shortcuts", ui_copy::SINGLE_KEY_SHORTCUTS, true))
            }
            div class="tv-actions" {
                (button(&ButtonSpec::new(copy::TEST_BUTTON).kind(ButtonKind::Primary)
                    .size(ButtonSize::Large).icon(Icon::Play).id("tv-test")))
                // the label names the action, so no aria-pressed (tv.js sets data-muted)
                button type="button" class="btn btn-lg" id="tv-mute" data-muted="false"
                    aria-keyshortcuts="M" {
                    span id="tv-mute-label" { (copy::MUTE) }
                }
                (button(&ButtonSpec::new(copy::CORNERS_BUTTON).size(ButtonSize::Large)
                    .id("tv-corners-on")))
                (button(&ButtonSpec::new(ui_copy::CLOSE).kind(ButtonKind::Ghost)
                    .size(ButtonSize::Large).icon(Icon::X).id("tv-panel-close")))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pos_core::CallKind;
    use pos_core::api::TvOutlet;

    fn entry(code: &str, at_ms: i64) -> TvEntry {
        let no = code
            .split_once('-')
            .and_then(|(_, n)| n.parse().ok())
            .unwrap_or(0);
        let mode = if code.starts_with('A') {
            ServiceMode::DineIn
        } else {
            ServiceMode::Takeaway
        };
        TvEntry {
            code: code.to_owned(),
            no,
            mode,
            at_ms,
        }
    }

    fn snapshot(preparing: Vec<TvEntry>, ready: Vec<TvEntry>, call: Option<TvCall>) -> TvSnapshot {
        TvSnapshot {
            v: 1,
            seq: 7,
            boot_id: "boot".into(),
            server_time_ms: 1_795_748_400_000,
            business_date: "2026-11-27".into(),
            utc_offset_minutes: 420,
            outlet: TvOutlet {
                name: "Kantin Demo".into(),
                logo_url: None,
                demo: true,
            },
            settings: TvSettings {
                voice: true,
                new_order_chime: true,
                adaptive_volume: true,
                ready_ttl_s: 900,
                theme: TvTheme::Dark,
                safe_margin_permille: 0,
                reduce_motion: ReduceMotion::Auto,
            },
            preparing,
            ready,
            call,
        }
    }

    fn codes(slots: &[Slot<'_>]) -> Vec<String> {
        slots
            .iter()
            .map(|s| match s {
                Slot::Code(e) => e.code.clone(),
                Slot::More(n) => more_text(*n),
            })
            .collect()
    }

    #[test]
    fn truncation_follows_04_3_7_and_ac_tv_03() {
        let prep: Vec<TvEntry> = (1..=23).map(|n| entry(&format!("A-{n:03}"), n)).collect();
        let refs: Vec<&TvEntry> = prep.iter().collect();
        let shown = codes(&truncate(&refs, PREPARING_CAPACITY, PREPARING_HEAD));
        assert_eq!(shown.len(), 10, "exactly the 10 slots");
        assert_eq!(
            &shown[..8],
            &(1..=8).map(|n| format!("A-{n:03}")).collect::<Vec<_>>()[..]
        );
        assert_eq!(shown[8], "+14 lainnya", "+{{n-9}} lainnya");
        assert_eq!(shown[9], "A-023", "the newest keeps the tail slot");
        let ten = codes(&truncate(&refs[..10], PREPARING_CAPACITY, PREPARING_HEAD));
        assert_eq!(ten.len(), 10);
        assert!(ten.iter().all(|c| !c.contains("lainnya")), "10 fit");
        let ready: Vec<TvEntry> = (1..=12).map(|n| entry(&format!("Q-{n:03}"), n)).collect();
        let refs: Vec<&TvEntry> = ready.iter().collect();
        let shown = codes(&truncate(&refs, READY_CAPACITY, READY_HEAD));
        assert_eq!(shown[0], "+4 lainnya", "+{{m-8}} lainnya first");
        assert_eq!(
            &shown[1..],
            &(5..=12).map(|n| format!("Q-{n:03}")).collect::<Vec<_>>()[..]
        );
        // appending keeps the shown positions of the head (stable FIFO)
        let refs10: Vec<&TvEntry> = prep.iter().take(11).collect();
        let refs11: Vec<&TvEntry> = prep.iter().take(12).collect();
        let a = codes(&truncate(&refs10, PREPARING_CAPACITY, PREPARING_HEAD));
        let b = codes(&truncate(&refs11, PREPARING_CAPACITY, PREPARING_HEAD));
        assert_eq!(&a[..8], &b[..8]);
    }

    #[test]
    fn board_sorts_fifo_and_keeps_the_live_number_out_of_the_list() {
        let call = TvCall::new("Q-002", 50, CallKind::First);
        let snap = snapshot(
            vec![entry("A-009", 30), entry("Q-004", 10), entry("A-003", 10)],
            vec![entry("Q-002", 50), entry("A-001", 40)],
            Some(call),
        );
        let board = Board::new(&snap);
        let prep: Vec<&str> = board.preparing.iter().map(|e| e.code.as_str()).collect();
        assert_eq!(prep, ["A-003", "Q-004", "A-009"], "paid_at, then number");
        let list: Vec<&str> = board.ready_list().iter().map(|e| e.code.as_str()).collect();
        assert_eq!(list, ["A-001"]);
        assert!(
            matches!(board.card(), Card::Live(c, Some(ServiceMode::Takeaway)) if c.code == "Q-002")
        );
        let html = stage("demo", &snap).into_string();
        assert!(html.contains(r#"data-call="live""#));
        assert!(html.contains(">Q-002</p>") && html.contains("Bungkus"));
        assert!(html.contains("2 pesanan") && html.contains("3 pesanan"));
        // a call whose number is no longer ready is not promoted (04 3.7)
        let stale = snapshot(
            vec![],
            vec![entry("A-001", 40)],
            Some(TvCall::new("Q-009", 1, CallKind::First)),
        );
        assert_eq!(Board::new(&stale).card(), Card::IdleAfter);
        let empty = snapshot(vec![], vec![], None);
        assert_eq!(Board::new(&empty).card(), Card::IdleEmpty);
        let html = stage("demo", &empty).into_string();
        assert!(html.contains(copy::IDLE_EMPTY) && html.contains(copy::PREPARING_EMPTY));
    }

    #[test]
    fn four_digit_codes_shrink_and_settings_become_classes() {
        assert!(is_long("Q-1024") && !is_long("A-023"));
        let snap = snapshot(vec![entry("A-1024", 1)], vec![], None);
        assert!(
            stage("demo", &snap)
                .into_string()
                .contains("tv-code tv-code-prep is-long")
        );
        let mut s = snap.settings;
        assert_eq!(body_classes(&s), "tv-body");
        s.safe_margin_permille = 25;
        s.reduce_motion = ReduceMotion::On;
        assert_eq!(body_classes(&s), "tv-body tv-safe-25 reduce-motion");
        s.safe_margin_permille = 50;
        assert!(body_classes(&s).contains("tv-safe-50"));
    }

    #[test]
    fn the_stage_carries_copy_and_controls() {
        let html = stage("demo", &snapshot(vec![], vec![], None)).into_string();
        for marker in [
            r#"id="tv-copy""#,
            r#"data-k="call_sr""#,
            r#"data-k="list_and""#,
            r#"id="tv-unlock-on""#,
            r#"id="tv-silent""#,
            r#"id="tv-mute" data-muted="false" aria-keyshortcuts="M""#,
            r#"id="tv-unlock-toast" hidden"#,
            r#"id="tv-shortcuts-switch" type="checkbox" role="switch""#,
            r#"aria-controls="tv-panel""#,
            r#"aria-label="Layar Penuh""#,
            copy::UNLOCK_BUTTON,
            copy::SILENT_BUTTON,
            copy::TEST_BUTTON,
            "Pindai QR di meja",
            "kode tagihan",
            "[Contoh Simulasi]",
            ">10.00</p>",
        ] {
            assert!(html.contains(marker), "missing {marker}");
        }
        // The absence of inline style attributes (CSP, 8.G) is asserted on the whole page in
        // tests/routes.rs, outside src/, so the 0.4 item 9 grep stays clean.
        assert!(
            !html.contains("<script"),
            "the stage has no script of its own"
        );
        assert!(
            !html.contains("aria-pressed"),
            "the mute button names its action, so it carries no pressed state (APG)"
        );
    }

    #[test]
    fn the_header_shows_the_sound_state_beside_a_button_that_names_its_outcome() {
        let html = header_row(&snapshot(vec![], vec![], None)).into_string();
        // HCI-F03 (0.3): the button says what it does, in Title Case, and nothing else
        let button = html
            .split_once(r#"id="tv-sound""#)
            .and_then(|(_, rest)| rest.split_once('>'))
            .and_then(|(_, rest)| rest.split_once("</button>"))
            .map(|(inner, _)| inner);
        assert_eq!(button, Some(copy::SOUND_SETTINGS), "{html}");
        assert!(html.contains(r#"aria-describedby="tv-sound-state""#));
        // the 04 3.8 state stays visible as a status (sentence case), outside every button
        let state = html
            .split_once(r#"<p class="tv-sound-state" id="tv-sound-state">"#)
            .and_then(|(_, rest)| rest.split_once("</p>"))
            .map(|(inner, _)| inner)
            .unwrap_or_default();
        assert!(
            state.contains(r#"id="tv-sound-icon""#),
            "icon plus text: {state}"
        );
        assert!(
            state.contains(&format!(
                r#"<span id="tv-sound-label">{}</span>"#,
                copy::SOUND_LOCKED
            )),
            "{state}"
        );
        for label in [
            copy::SOUND_ACTIVE,
            copy::SOUND_LOCKED,
            copy::SOUND_MUTED,
            copy::SOUND_CHIME_ONLY,
        ] {
            assert!(
                !button.unwrap_or_default().contains(label),
                "no state on the button: {label}"
            );
        }
        assert_eq!(
            html.matches("<h1").count(),
            1,
            "the outlet name is the view's h1"
        );
    }

    #[test]
    fn the_data_island_is_the_snapshot_or_null() {
        let snap = snapshot(vec![entry("A-001", 1)], vec![], None);
        let value = island(&snap);
        assert_eq!(value["preparing"][0]["code"], "A-001");
        assert_eq!(value["outlet"]["name"], "Kantin Demo");
        // a map with non-string keys cannot become JSON: logged, and tv.js refetches
        let unserializable = std::collections::BTreeMap::from([((1, 2), 3)]);
        assert_eq!(island(&unserializable), serde_json::Value::Null);
    }
}
