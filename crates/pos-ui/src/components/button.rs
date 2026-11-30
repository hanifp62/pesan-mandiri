//! Buttons (DESIGN 7.1): Primary, Secondary, Danger, Success, Info, Ghost, Danger-ghost at
//! 48 px (Large) or 44 px (Standard). Labels name the outcome ("Bayar Rp19.000 dengan QRIS").
//! A busy button keeps its width, shows a spinner plus the busy label (`Membuat QRIS...`) and
//! locks against double taps (`ui.js setBusy`).

use maud::{Markup, html};

use crate::icons::{Icon, IconSize, IconWeight, icon_with};

/// Visual kind of a button. One filled Primary per view (Von Restorff).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ButtonKind {
    /// Filled action color (navy on staff surfaces, the tenant color on the storefront).
    Primary,
    /// Outline on the surface color (default).
    #[default]
    Secondary,
    /// Filled danger red (destructive, money-reversing actions).
    Danger,
    /// Filled success green ("Tandai Siap" on the kitchen board).
    Success,
    /// Filled info blue ("Mulai Siapkan" on the kitchen board).
    Info,
    /// Text only in the action color (tertiary actions).
    Ghost,
    /// Text only in danger red ("Batalkan Pesanan").
    DangerGhost,
}

impl ButtonKind {
    fn class(self) -> &'static str {
        match self {
            Self::Primary => "btn-primary",
            Self::Secondary => "btn-secondary",
            Self::Danger => "btn-danger",
            Self::Success => "btn-success",
            Self::Info => "btn-info",
            Self::Ghost => "btn-ghost",
            Self::DangerGhost => "btn-danger-ghost",
        }
    }
}

/// Height class: 48 px for primary CTAs, bump buttons and quick cash; 44 px otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ButtonSize {
    /// 48 px.
    Large,
    /// 44 px (default).
    #[default]
    Standard,
}

/// What the button does without JavaScript.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonAction<'a> {
    /// `<button type="submit">` (form posts work without JS).
    Submit,
    /// `<button type="button">` for script behavior (default).
    #[default]
    Button,
    /// An `<a href>` styled as a button.
    Link(&'a str),
}

/// The `data-*` names a [`ButtonSpec`] may carry, without the `data-` prefix. maud needs literal
/// attribute names, so the list is fixed; a name outside it is a programming error: it panics in
/// debug builds and tests (`debug_assert!`) and is dropped in release builds. `on*` handlers are
/// never possible (only `data-*` names render).
pub const DATA_ATTRIBUTES: [&str; 30] = [
    "action",
    "target",
    "id",
    "value",
    "intent",
    "dialog-open",
    "dialog-close",
    "order-id",
    "item-id",
    "code",
    "method",
    "amount",
    "status",
    "version",
    "transition-id",
    "table-id",
    "category-id",
    "group-id",
    "option-id",
    "line-id",
    "staff-id",
    "payment-id",
    "qty",
    "minutes",
    "kind",
    "tab",
    "pref",
    "direction",
    "shortcut",
    "url",
];

/// Everything a button renders from (BUILD_SPEC 9.3, exactly these fields). Build it as a
/// literal, with `..ButtonSpec::default()`, or with [`ButtonSpec::new`] and the builders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ButtonSpec<'a> {
    /// Visible label; also the accessible name unless [`ButtonExtras::aria_label`] is set
    /// (which must then start with the visible label, WCAG 2.5.3).
    pub label: &'a str,
    /// Visual kind.
    pub kind: ButtonKind,
    /// 48 or 44 px.
    pub size: ButtonSize,
    /// Leading icon (decorative).
    pub icon: Option<Icon>,
    /// Submit, script button or link.
    pub action: ButtonAction<'a>,
    /// `id` attribute.
    pub id: Option<&'a str>,
    /// Form field name (submit buttons).
    pub name: Option<&'a str>,
    /// Form field value (submit buttons).
    pub value: Option<&'a str>,
    /// `data-*` attributes for scripts, by name without the `data-` prefix (see
    /// [`DATA_ATTRIBUTES`]).
    pub data: &'a [(&'a str, &'a str)],
    /// Native `disabled` (links get `aria-disabled="true"`); pair it with a visible reason
    /// linked through `described_by` (03 2.5).
    pub disabled: bool,
    /// Label shown while busy, for example "Mengonfirmasi..." (DESIGN 7.1).
    pub busy_label: Option<&'a str>,
    /// `aria-describedby` (the reason a button is disabled, or a hint).
    pub described_by: Option<&'a str>,
}

/// Presentation extras outside the 9.3 [`ButtonSpec`] fields, for [`button_with`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ButtonExtras<'a> {
    /// Full width.
    pub block: bool,
    /// Accessible name when the visible label needs context ("Tambah Mie Goreng").
    pub aria_label: Option<&'a str>,
}

impl ButtonExtras<'static> {
    /// Full width, nothing else.
    pub const BLOCK: Self = ButtonExtras {
        block: true,
        aria_label: None,
    };
}

impl<'a> ButtonSpec<'a> {
    /// A Secondary, 44 px, `type="button"` button.
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            ..Self::default()
        }
    }

    /// Sets the kind.
    pub fn kind(mut self, kind: ButtonKind) -> Self {
        self.kind = kind;
        self
    }

    /// Sets the size.
    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    /// Adds a leading icon.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Makes it a submit button.
    pub fn submit(mut self) -> Self {
        self.action = ButtonAction::Submit;
        self
    }

    /// Makes it a link.
    pub fn link(mut self, href: &'a str) -> Self {
        self.action = ButtonAction::Link(href);
        self
    }

    /// Sets the id.
    pub fn id(mut self, id: &'a str) -> Self {
        self.id = Some(id);
        self
    }

    /// Sets the submitted name and value.
    pub fn name_value(mut self, name: &'a str, value: &'a str) -> Self {
        self.name = Some(name);
        self.value = Some(value);
        self
    }

    /// Sets the `data-*` attributes.
    pub fn data(mut self, data: &'a [(&'a str, &'a str)]) -> Self {
        self.data = data;
        self
    }

    /// Disables the button.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Sets the busy label.
    pub fn busy_label(mut self, label: &'a str) -> Self {
        self.busy_label = Some(label);
        self
    }

    /// Sets `aria-describedby`.
    pub fn described_by(mut self, id: &'a str) -> Self {
        self.described_by = Some(id);
        self
    }

    /// The value of an allowlisted `data-*` name.
    fn data_value(&self, name: &str) -> Option<&'a str> {
        self.data.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
    }

    /// Panics in debug builds when `data` carries a name outside [`DATA_ATTRIBUTES`].
    fn check_data(&self) {
        for (name, _) in self.data {
            debug_assert!(
                DATA_ATTRIBUTES.contains(name),
                "ButtonSpec.data: data-{name} is not in DATA_ATTRIBUTES"
            );
        }
    }

    fn class(&self, extras: &ButtonExtras<'_>) -> String {
        let mut class = format!("btn {}", self.kind.class());
        if self.size == ButtonSize::Large {
            class.push_str(" btn-lg");
        }
        if extras.block {
            class.push_str(" btn-block");
        }
        class
    }
}

fn content(spec: &ButtonSpec<'_>) -> Markup {
    html! {
        @if let Some(i) = spec.icon {
            span class="btn-icon-slot" { (icon_with(i, IconWeight::Regular, IconSize::Sm, None)) }
        }
        @if spec.busy_label.is_some() {
            span class="spinner" aria-hidden="true" {}
        }
        span class="btn-label" { (spec.label) }
        @if let Some(busy) = spec.busy_label {
            span class="btn-label-busy" aria-hidden="true" { (busy) }
        }
    }
}

/// Renders a button (or a link styled as one) from a [`ButtonSpec`] (BUILD_SPEC 9.3).
pub fn button(spec: &ButtonSpec<'_>) -> Markup {
    button_with(spec, &ButtonExtras::default())
}

/// [`button`] with presentation extras (full width, a contextual accessible name).
pub fn button_with(spec: &ButtonSpec<'_>, extras: &ButtonExtras<'_>) -> Markup {
    spec.check_data();
    let d = |n: &str| spec.data_value(n);
    match spec.action {
        ButtonAction::Link(href) => html! {
            a class=(spec.class(extras)) href=[(!spec.disabled).then_some(href)] id=[spec.id]
                aria-disabled=[spec.disabled.then_some("true")]
                aria-label=[extras.aria_label] aria-describedby=[spec.described_by]
                data-action=[d("action")] data-target=[d("target")] data-id=[d("id")]
                data-value=[d("value")] data-intent=[d("intent")] data-dialog-open=[d("dialog-open")]
                data-dialog-close=[d("dialog-close")] data-order-id=[d("order-id")]
                data-item-id=[d("item-id")] data-code=[d("code")] data-method=[d("method")]
                data-amount=[d("amount")] data-status=[d("status")] data-version=[d("version")]
                data-transition-id=[d("transition-id")] data-table-id=[d("table-id")]
                data-category-id=[d("category-id")] data-group-id=[d("group-id")]
                data-option-id=[d("option-id")] data-line-id=[d("line-id")]
                data-staff-id=[d("staff-id")] data-payment-id=[d("payment-id")] data-qty=[d("qty")]
                data-minutes=[d("minutes")] data-kind=[d("kind")] data-tab=[d("tab")]
                data-pref=[d("pref")] data-direction=[d("direction")] data-shortcut=[d("shortcut")]
                data-url=[d("url")] data-busy-label=[spec.busy_label] {
                (content(spec))
            }
        },
        ButtonAction::Submit | ButtonAction::Button => {
            let kind = if spec.action == ButtonAction::Submit {
                "submit"
            } else {
                "button"
            };
            html! {
                button class=(spec.class(extras)) type=(kind) id=[spec.id] name=[spec.name] value=[spec.value]
                    disabled[spec.disabled] aria-label=[extras.aria_label]
                    aria-describedby=[spec.described_by]
                    data-action=[d("action")] data-target=[d("target")] data-id=[d("id")]
                    data-value=[d("value")] data-intent=[d("intent")]
                    data-dialog-open=[d("dialog-open")] data-dialog-close=[d("dialog-close")]
                    data-order-id=[d("order-id")] data-item-id=[d("item-id")] data-code=[d("code")]
                    data-method=[d("method")] data-amount=[d("amount")] data-status=[d("status")]
                    data-version=[d("version")] data-transition-id=[d("transition-id")]
                    data-table-id=[d("table-id")] data-category-id=[d("category-id")]
                    data-group-id=[d("group-id")] data-option-id=[d("option-id")]
                    data-line-id=[d("line-id")] data-staff-id=[d("staff-id")]
                    data-payment-id=[d("payment-id")] data-qty=[d("qty")] data-minutes=[d("minutes")]
                    data-kind=[d("kind")] data-tab=[d("tab")] data-pref=[d("pref")]
                    data-direction=[d("direction")] data-shortcut=[d("shortcut")] data-url=[d("url")]
                    data-busy-label=[spec.busy_label] {
                    (content(spec))
                }
            }
        }
    }
}

/// A link styled as a button (05 3.19 `link_button`).
pub fn link_button(label: &str, href: &str, kind: ButtonKind, size: ButtonSize) -> Markup {
    button(&ButtonSpec::new(label).kind(kind).size(size).link(href))
}

/// A 44 x 44 icon-only button; `label` is its accessible name and tooltip (03 2.3 IconButton).
pub fn icon_button(icon: Icon, label: &str, kind: ButtonKind) -> Markup {
    html! {
        button class=(format!("btn btn-icon {}", kind.class())) type="button" aria-label=(label) title=(label) {
            (icon_with(icon, IconWeight::Regular, IconSize::Md, None))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_submit_with_busy_label() {
        let html = button(
            &ButtonSpec::new("Konfirmasi Tunai")
                .kind(ButtonKind::Primary)
                .size(ButtonSize::Large)
                .submit()
                .busy_label("Mengonfirmasi\u{2026}")
                .data(&[
                    ("action", "confirm-cash"),
                    ("order-id", "o-1"),
                    ("version", "3"),
                ]),
        )
        .into_string();
        assert!(html.starts_with(r#"<button class="btn btn-primary btn-lg" type="submit""#));
        assert!(html.contains(r#"data-action="confirm-cash""#));
        assert!(html.contains(r#"data-order-id="o-1""#) && html.contains(r#"data-version="3""#));
        assert!(
            !html.contains(" on"),
            "no event handler attribute can render"
        );
        assert!(html.contains(r#"<span class="btn-label">Konfirmasi Tunai</span>"#));
        assert!(html.contains("btn-label-busy"));
        assert!(html.contains(r#"class="spinner" aria-hidden="true""#));
        assert!(!html.contains(crate::STYLE_ATTR));
    }

    #[test]
    fn disabled_link_has_no_href() {
        let html =
            button(&ButtonSpec::new("Lihat Struk").link("/r/abc").disabled(true)).into_string();
        assert!(html.starts_with("<a "));
        assert!(!html.contains("href="));
        assert!(html.contains(r#"aria-disabled="true""#));
        let ok = link_button(
            "Lihat Struk",
            "/r/abc",
            ButtonKind::Ghost,
            ButtonSize::Standard,
        )
        .into_string();
        assert!(ok.contains(r#"href="/r/abc""#) && ok.contains("btn-ghost"));
    }

    /// Every allowlisted name renders on both elements; the list has no duplicate.
    #[test]
    fn every_allowlisted_data_name_renders() {
        let data: Vec<(&str, &str)> = DATA_ATTRIBUTES.iter().map(|n| (*n, "x")).collect();
        for spec in [
            ButtonSpec::new("Simpan").data(&data),
            ButtonSpec::new("Buka").link("/staff").data(&data),
        ] {
            let html = button(&spec).into_string();
            for name in DATA_ATTRIBUTES {
                assert!(
                    html.contains(&format!(r#" data-{name}="x""#)),
                    "data-{name}"
                );
            }
        }
        let mut names = DATA_ATTRIBUTES.to_vec();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), DATA_ATTRIBUTES.len());
    }

    /// A name outside the allowlist fails loudly instead of disappearing (debug builds).
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "not in DATA_ATTRIBUTES")]
    fn unknown_data_names_fail_loudly() {
        let _ = button(&ButtonSpec::new("Simpan").data(&[("onclick", "alert(1)")]));
    }

    #[test]
    fn icon_button_is_named() {
        let html = icon_button(Icon::X, "Tutup", ButtonKind::Ghost).into_string();
        assert!(html.contains(r#"aria-label="Tutup""#));
        assert!(
            html.contains(r#"aria-hidden="true""#),
            "glyph is decorative"
        );
    }
}
