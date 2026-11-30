//! Level-2 overlays (DESIGN 5): native `<dialog>` opened with `showModal()` by `ui.js`
//! (`data-dialog-open="<id>"`), closed by `data-dialog-close` or Escape; focus returns to the
//! opener. The native modal dialog traps focus and makes the page inert. A [`locked_dialog`]
//! (idle lock, ended session) has no close button and carries `data-locked`, which `ui.js`
//! honors for Escape and for any `data-dialog-close` control: only script closes it.
//!
//! The body of every overlay scrolls inside it; a body without any control or link is rendered
//! with `tabindex="0"`, so a long read-only body (the cashier's QRIS dialog at 360 x 800) can be
//! scrolled from the keyboard (WCAG 2.1.1, axe `scrollable-region-focusable`). A body with a
//! control keeps the tab order of its controls.

use maud::{Markup, html};

use crate::copy;
use crate::icons::{Icon, IconSize, IconWeight, icon_with};

/// Markup that starts a keyboard-focusable element; maud escapes text, so a match is markup.
const FOCUSABLE_MARKUP: [&str; 7] = [
    "<a ",
    "<button",
    "<select",
    "<textarea",
    "<summary",
    "tabindex=\"0\"",
    "contenteditable",
];

/// `Some("0")` when `body` holds nothing a keyboard can reach (no control, link or
/// `tabindex="0"`; an `<input type="hidden">` does not count), so the body itself takes a tab
/// stop and the arrow keys scroll it.
fn body_tabindex(body: &Markup) -> Option<&'static str> {
    let html = body.0.as_str();
    let inputs = html.matches("<input").count();
    let hidden_inputs = html.matches(r#"<input type="hidden""#).count();
    let reachable = inputs > hidden_inputs || FOCUSABLE_MARKUP.iter().any(|m| html.contains(m));
    (!reachable).then_some("0")
}

fn close_button() -> Markup {
    html! {
        button class="btn btn-ghost btn-icon" type="button" data-dialog-close aria-label=(copy::CLOSE) title=(copy::CLOSE) {
            (icon_with(Icon::X, IconWeight::Regular, IconSize::Md, None))
        }
    }
}

/// A modal dialog: title (its `aria-labelledby`), body, actions (05 3.19). For destructive
/// dialogs put the safest action first so it receives initial focus (`autofocus`).
pub fn dialog(id: &str, title: &str, body: Markup, actions: Markup) -> Markup {
    let title_id = format!("{id}-title");
    html! {
        dialog id=(id) class="dialog" aria-labelledby=(title_id) {
            div class="dialog-header" {
                h2 class="dialog-title" id=(title_id) { (title) }
                (close_button())
            }
            div class="dialog-body" tabindex=[body_tabindex(&body)] { (body) }
            div class="dialog-actions" { (actions) }
        }
    }
}

/// A modal dialog the user cannot dismiss (10.2 S1 idle lock, 06 C-19 ended session): no close
/// button, `data-locked`, focus stays inside until the page's script closes it (unlock) or the
/// actions leave the page (logout, login).
pub fn locked_dialog(id: &str, title: &str, body: Markup, actions: Markup) -> Markup {
    let title_id = format!("{id}-title");
    html! {
        dialog id=(id) class="dialog" aria-labelledby=(title_id) data-locked {
            div class="dialog-header" {
                h2 class="dialog-title" id=(title_id) { (title) }
            }
            div class="dialog-body" tabindex=[body_tabindex(&body)] { (body) }
            div class="dialog-actions" { (actions) }
        }
    }
}

/// A bottom sheet on phones that becomes a centered modal from 640 px (02 2.3 BottomSheet):
/// internal scroll, sticky footer, decorative drag handle, 44 px close button.
pub fn bottom_sheet(id: &str, title: &str, body: Markup, footer: Markup) -> Markup {
    let title_id = format!("{id}-title");
    html! {
        dialog id=(id) class="sheet" aria-labelledby=(title_id) {
            div class="sheet-handle" aria-hidden="true" {}
            div class="dialog-header" {
                h2 class="dialog-title" id=(title_id) { (title) }
                (close_button())
            }
            div class="sheet-body" tabindex=[body_tabindex(&body)] { (body) }
            div class="sheet-footer" { (footer) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialogs_are_labelled_and_closable() {
        let d = dialog(
            "void",
            "Batalkan pesanan?",
            html! { p { "x" } },
            html! { button { "Tetap" } },
        )
        .into_string();
        assert!(d.starts_with(r#"<dialog id="void" class="dialog" aria-labelledby="void-title">"#));
        assert!(d.contains(r#"<h2 class="dialog-title" id="void-title">"#));
        assert!(d.contains(r#"data-dialog-close aria-label="Tutup""#));
        let locked = locked_dialog("pm-lock", "Layar dikunci", html! {}, html! {}).into_string();
        assert!(locked.contains("data-locked") && !locked.contains("data-dialog-close"));
        let s = bottom_sheet("item", "Mie Goreng", html! {}, html! {}).into_string();
        assert!(s.contains(r#"class="sheet""#) && s.contains("sheet-footer"));
        assert!(s.contains(r#"class="sheet-handle" aria-hidden="true""#));
    }

    /// WCAG 2.1.1, axe `scrollable-region-focusable` (pos-web-staff request): a body that holds
    /// only text is a tab stop in every overlay; a body with a control, a link or a
    /// `tabindex="0"` element keeps its own tab order; hidden inputs do not count.
    #[test]
    fn read_only_bodies_are_keyboard_scrollable() {
        let text = || html! { p { "Pindai kode QRIS ini dari HP pelanggan." } };
        let focusable = r#"class="dialog-body" tabindex="0""#;
        assert!(
            dialog("d", "QRIS", text(), html! {})
                .into_string()
                .contains(focusable)
        );
        assert!(
            locked_dialog("l", "Sesi", text(), html! {})
                .into_string()
                .contains(focusable)
        );
        let sheet = bottom_sheet("s", "Detail", text(), html! {}).into_string();
        assert!(
            sheet.contains(r#"class="sheet-body" tabindex="0""#),
            "{sheet}"
        );
        let hidden = html! { form { input type="hidden" name="_csrf" value="t"; p { "Yakin?" } } };
        assert!(
            dialog("h", "Keluar", hidden, html! {})
                .into_string()
                .contains(focusable)
        );
        for body in [
            html! { button type="button" { "Coba Lagi" } },
            html! { a href="/staff" { "Kembali" } },
            html! { label { input type="checkbox" name="x"; "Ingat" } },
            html! { textarea name="note" {} },
            html! { div tabindex="0" { "Ringkasan" } },
        ] {
            let d = dialog("c", "Ubah", body, html! {}).into_string();
            assert!(d.contains(r#"<div class="dialog-body">"#), "{d}");
        }
        assert!(
            !dialog("e", "Teks", html! { p { "<button>" } }, html! {})
                .into_string()
                .contains(r#"<div class="dialog-body">"#),
            "escaped text is not markup"
        );
    }
}
