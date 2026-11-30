//! Small markup pieces shared by the admin pages (on top of `pos_ui::components`): hidden form
//! fields, submit buttons, cards, thumbnails, status chips and the date and money texts.

use maud::{Markup, html};
use pos_ui::components::{
    ButtonKind, ButtonSize, ButtonSpec, ChipKind, button, monogram, status_chip,
};
use pos_ui::icons::{Icon, IconSize, IconWeight, icon_with};

/// `<input type="hidden">`.
pub(crate) fn hidden(name: &str, value: &str) -> Markup {
    html! { input type="hidden" name=(name) value=(value); }
}

/// The `intent` of a page form.
pub(crate) fn intent(value: &str) -> Markup {
    hidden("intent", value)
}

/// A submit button.
pub(crate) fn submit(label: &str, kind: ButtonKind) -> Markup {
    button(&ButtonSpec::new(label).kind(kind).submit())
}

/// A submit button with a busy label (DESIGN 7.1: spinner and progressive label, set by JS).
pub(crate) fn submit_busy(label: &str, kind: ButtonKind, busy: &str) -> Markup {
    button(&ButtonSpec::new(label).kind(kind).submit().busy_label(busy))
}

/// The one filled primary of a view (48 px).
pub(crate) fn primary(label: &str, busy: &str) -> Markup {
    button(
        &ButtonSpec::new(label)
            .kind(ButtonKind::Primary)
            .size(ButtonSize::Large)
            .submit()
            .busy_label(busy),
    )
}

/// An icon-only submit button with an accessible name (44 x 44).
pub(crate) fn icon_submit(icon: Icon, label: &str, kind: ButtonKind, data: &str) -> Markup {
    let class = match kind {
        ButtonKind::DangerGhost => "btn btn-icon btn-danger-ghost",
        ButtonKind::Ghost => "btn btn-icon btn-ghost",
        ButtonKind::Primary
        | ButtonKind::Secondary
        | ButtonKind::Danger
        | ButtonKind::Success
        | ButtonKind::Info => "btn btn-icon btn-secondary",
    };
    html! {
        button class=(class) type="submit" aria-label=(label) title=(label) data-action=(data) {
            (icon_with(icon, IconWeight::Regular, IconSize::Md, None))
        }
    }
}

/// A card section (common region, 03 S8.3) with an `h2`. The heading goes through
/// `pos_ui::format::code_keep`, so a queue code in it (the no-JS void card's "Batalkan pesanan
/// A-002 (Rp21.000)?") never breaks at its hyphen (BUILD_SPEC 0.3, L-02).
pub(crate) fn card(id: &str, heading: &str, body: Markup) -> Markup {
    let title_id = format!("{id}-title");
    html! {
        section class="adm-card" id=(id) aria-labelledby=(title_id) {
            h2 class="adm-card-title" id=(title_id) tabindex="-1" { (pos_ui::format::code_keep(heading)) }
            (body)
        }
    }
}

/// The item thumbnail: the 288 px rendition, or the initials tile (DESIGN 7.3).
pub(crate) fn thumb(url: Option<&str>, name: &str, size: u32) -> Markup {
    html! {
        @if let Some(src) = url {
            img class="adm-thumb" src=(src) alt="" width=(size) height=(size) loading="lazy" decoding="async";
        } @else {
            span class="adm-thumb-mono" { (monogram(name)) }
        }
    }
}

/// "Aktif" or "Nonaktif" (icon and text, never color alone).
pub(crate) fn active_chip(active: bool) -> Markup {
    if active {
        status_chip(ChipKind::Success, Icon::CheckCircle, crate::copy::ACTIVE)
    } else {
        status_chip(ChipKind::Neutral, Icon::Prohibit, crate::copy::INACTIVE)
    }
}

/// `HH.MM` in outlet time.
pub(crate) fn hhmm(ms: i64, offset: i32) -> String {
    pos_ui::format::hhmm(ms, offset)
}

/// `Jumat, 27 November 2026` in outlet time.
pub(crate) fn long_date(ms: i64, offset: i32) -> String {
    pos_ui::format::long_date(ms, offset)
}

/// `Rp15.000`.
pub(crate) fn rupiah(n: i64) -> String {
    pos_ui::format::rupiah(n)
}
