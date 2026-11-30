//! Form controls (DESIGN 7.7): a visible label above every field (placeholders never replace
//! it), help and error text tied with `aria-describedby`, `aria-invalid` on error, 16 px inputs
//! (no iOS zoom), paste never blocked; selects, date and file inputs with the same wiring;
//! steppers, switches, radio cards and the PIN pad.

use maud::{Markup, html};

use crate::copy;
use crate::icons::{Icon, IconSize, IconWeight, icon_with};

/// The input type of a [`FieldSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FieldKind {
    /// Single-line text (default).
    #[default]
    Text,
    /// Whole number (`inputmode="numeric"`).
    Number,
    /// Password with a show or hide toggle.
    Password,
    /// Search (`type="search"`, `enterkeyhint="search"`).
    Search,
    /// Multi-line text with a character counter when `maxlength` is set.
    TextArea {
        /// Visible rows.
        rows: u8,
    },
    /// Rupiah amount with an "Rp" prefix, numeric keyboard and tabular figures.
    Money,
    /// 6-digit PIN: password field, numeric keyboard, show or hide toggle (03 S0).
    Pin,
    /// Calendar date `YYYY-MM-DD` (`type="date"`; S7 report date; bounds in [`FieldExtras`]).
    Date,
    /// Photo picker (`type="file"`; the S5 menu photo is the only upload, 5.9; `accept` in
    /// [`FieldExtras`]). The native input stays focusable but is drawn by its "Pilih Foto" label,
    /// and `ops.js` writes the chosen file name, so the visible text is Indonesian whatever the
    /// browser language. A file input never renders a value.
    File,
}

/// Attributes outside the 9.3 [`FieldSpec`] fields, for [`text_field_with`] (additive, so
/// `FieldSpec` keeps exactly the 9.3 fields).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FieldExtras<'a> {
    /// `autocapitalize`, for example `"characters"` for "Kode staf" (10.2 S0).
    pub autocapitalize: Option<&'a str>,
    /// `autofocus` (S2 scanner input; use once per page).
    pub autofocus: bool,
    /// `enterkeyhint` (`"search"`, `"done"`, `"next"`, `"go"`, `"send"`); a
    /// [`FieldKind::Search`] field defaults to `"search"`.
    pub enterkeyhint: Option<&'a str>,
    /// `accept` of a [`FieldKind::File`] input, for example `"image/jpeg,image/png,image/webp"`.
    pub accept: Option<&'a str>,
    /// `min` (a date `YYYY-MM-DD` or a number).
    pub min: Option<&'a str>,
    /// `max` (a date `YYYY-MM-DD` or a number).
    pub max: Option<&'a str>,
    /// `readonly`.
    pub readonly: bool,
    /// `disabled`.
    pub disabled: bool,
    /// `aria-invalid="true"` without an error of the field's own: the error is shown elsewhere,
    /// for example the login form's banner re-rendered by the no-JavaScript fallback (DESIGN
    /// 7.7; pos-web-staff UX-16). The field gets the error border like a field error.
    pub invalid: bool,
    /// The id of a message outside the field that describes it (that banner). It joins the
    /// control's `aria-describedby` after the field's own error and before its help.
    pub described_by: Option<&'a str>,
}

/// Everything a [`text_field`] renders from. Build with struct update syntax:
/// `FieldSpec { id: "nick", name: "nickname", label: "Nama panggilan (opsional)", ..FieldSpec::default() }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FieldSpec<'a> {
    /// `id` of the control (help is `{id}-help`, error `{id}-error`).
    pub id: &'a str,
    /// Form field name.
    pub name: &'a str,
    /// Visible label.
    pub label: &'a str,
    /// Current value (kept after a validation error, never cleared).
    pub value: Option<&'a str>,
    /// Input type.
    pub kind: FieldKind,
    /// Helper text below the field.
    pub help: Option<&'a str>,
    /// Error text: what is wrong and how to fix it (DESIGN 7.7).
    pub error: Option<&'a str>,
    /// `required` and `aria-required`.
    pub required: bool,
    /// `maxlength` (text areas also show "n/max").
    pub maxlength: Option<u32>,
    /// `inputmode` override.
    pub inputmode: Option<&'a str>,
    /// `autocomplete` token.
    pub autocomplete: Option<&'a str>,
    /// Example format only, never the label.
    pub placeholder: Option<&'a str>,
}

fn described_by(
    spec: &FieldSpec<'_>,
    extra: Option<&str>,
    help_id: &str,
    error_id: &str,
    counter_id: &str,
) -> Option<String> {
    let mut ids = Vec::new();
    if spec.error.is_some() {
        ids.push(error_id);
    }
    if let Some(id) = extra.filter(|id| !id.trim().is_empty()) {
        ids.push(id.trim());
    }
    if spec.help.is_some() {
        ids.push(help_id);
    }
    if spec.maxlength.is_some() && matches!(spec.kind, FieldKind::TextArea { .. }) {
        ids.push(counter_id);
    }
    (!ids.is_empty()).then(|| ids.join(" "))
}

/// A labelled field with help, inline error and (for text areas) a live character counter.
pub fn text_field(spec: &FieldSpec<'_>) -> Markup {
    text_field_with(spec, &FieldExtras::default())
}

/// [`text_field`] with the extra attributes of [`FieldExtras`] (autocapitalize, autofocus,
/// enterkeyhint, accept, min, max, readonly, disabled, and `invalid` / `described_by` for an
/// error shown outside the field).
pub fn text_field_with(spec: &FieldSpec<'_>, extras: &FieldExtras<'_>) -> Markup {
    let help_id = format!("{}-help", spec.id);
    let error_id = format!("{}-error", spec.id);
    let counter_id = format!("{}-count", spec.id);
    let described = described_by(spec, extras.described_by, &help_id, &error_id, &counter_id);
    let invalid = (spec.error.is_some() || extras.invalid).then_some("true");
    let required = spec.required.then_some("true");
    let (input_type, inputmode, extra_class) = match spec.kind {
        FieldKind::Text | FieldKind::TextArea { .. } => ("text", spec.inputmode, ""),
        FieldKind::Number => ("text", Some(spec.inputmode.unwrap_or("numeric")), " num"),
        FieldKind::Password => ("password", spec.inputmode, ""),
        FieldKind::Search => ("search", spec.inputmode, ""),
        FieldKind::Money => (
            "text",
            Some(spec.inputmode.unwrap_or("numeric")),
            " input-money",
        ),
        FieldKind::Pin => (
            "password",
            Some(spec.inputmode.unwrap_or("numeric")),
            " pin-input",
        ),
        FieldKind::Date => ("date", spec.inputmode, ""),
        FieldKind::File => ("file", None, " input-file"),
    };
    let enterkeyhint = extras
        .enterkeyhint
        .or((spec.kind == FieldKind::Search).then_some("search"));
    let is_file = spec.kind == FieldKind::File;
    let value = spec.value.filter(|_| !is_file);
    let class = format!("input{extra_class}");
    // A file input is named by its field label and the visible "Pilih Foto" label (WCAG 2.5.3);
    // its chosen-name line joins `aria-describedby` only once ops.js shows it.
    let label_id = format!("{}-label", spec.id);
    let choose_id = format!("{}-choose", spec.id);
    let file_name_id = format!("{}-file", spec.id);
    let labelled_by = is_file.then(|| format!("{label_id} {choose_id}"));
    let reveal = matches!(spec.kind, FieldKind::Password | FieldKind::Pin);
    let is_pin = spec.kind == FieldKind::Pin;
    let pin_digits = spec.maxlength.unwrap_or(6);
    let control = match spec.kind {
        FieldKind::TextArea { rows } => html! {
            textarea class="textarea" id=(spec.id) name=(spec.name) rows=(rows)
                maxlength=[spec.maxlength] required[spec.required] aria-required=[required]
                aria-invalid=[invalid] aria-describedby=[described.as_deref()]
                placeholder=[spec.placeholder] autocomplete=[spec.autocomplete]
                autocapitalize=[extras.autocapitalize] autofocus[extras.autofocus]
                enterkeyhint=[enterkeyhint] readonly[extras.readonly] disabled[extras.disabled]
                data-counter=[spec.maxlength.map(|_| counter_id.as_str())] {
                (spec.value.unwrap_or_default())
            }
        },
        _ => html! {
            // A PIN keeps its limit in `data-maxdigits`, not `maxlength`: the browser truncates a
            // pasted "12 34 56" at six characters before ui.js can drop the spaces.
            input class=(class) id=(spec.id) name=(spec.name) type=(input_type)
                value=[value] maxlength=[spec.maxlength.filter(|_| !is_pin)]
                data-maxdigits=[is_pin.then_some(pin_digits)] required[spec.required]
                aria-required=[required] aria-invalid=[invalid]
                aria-describedby=[described.as_deref()] inputmode=[inputmode]
                autocomplete=[spec.autocomplete] placeholder=[spec.placeholder]
                enterkeyhint=[enterkeyhint] autocapitalize=[extras.autocapitalize]
                autofocus[extras.autofocus] accept=[extras.accept] min=[extras.min]
                max=[extras.max] readonly[extras.readonly] disabled[extras.disabled]
                pattern=[is_pin.then(|| format!("[0-9]{{{pin_digits}}}"))]
                spellcheck=[reveal.then_some("false")]
                aria-labelledby=[labelled_by.as_deref()]
                data-file-input=[is_file.then_some(file_name_id.as_str())];
        },
    };
    html! {
        div class="field" data-field=(spec.name) {
            label class="field-label" for=(spec.id) id=[is_file.then_some(label_id.as_str())] { (spec.label) }
            @if spec.kind == FieldKind::Money {
                div class="input-affix" {
                    span class="input-affix-text" aria-hidden="true" { "Rp" }
                    (control)
                }
            } @else if reveal {
                div class="input-affix" {
                    (control)
                    button class="btn btn-ghost" type="button" data-reveal=(spec.id)
                        aria-controls=(spec.id) {
                        span data-reveal-show { (icon_with(Icon::Eye, IconWeight::Regular, IconSize::Sm, None)) (copy::REVEAL) }
                        span data-reveal-hide hidden { (icon_with(Icon::EyeSlash, IconWeight::Regular, IconSize::Sm, None)) (copy::CONCEAL) }
                    }
                }
            } @else if is_file {
                div class="file-picker" {
                    (control)
                    label class="btn btn-secondary file-button" for=(spec.id) id=(choose_id) {
                        (icon_with(Icon::Image, IconWeight::Regular, IconSize::Sm, None))
                        (copy::CHOOSE_PHOTO)
                    }
                    // Hidden until ops.js runs: without JavaScript no line claims "no photo".
                    span class="file-name" id=(file_name_id) data-file-name hidden aria-live="polite" {
                        (copy::NO_PHOTO_CHOSEN)
                    }
                }
            } @else {
                (control)
            }
            @if let Some(error) = spec.error {
                p class="field-error" id=(error_id) {
                    (icon_with(Icon::WarningCircle, IconWeight::Regular, IconSize::Sm, None))
                    span { (error) }
                }
            }
            @if let Some(help) = spec.help {
                p class="field-help" id=(help_id) { (help) }
            }
            @if let (Some(max), FieldKind::TextArea { .. }) = (spec.maxlength, spec.kind) {
                p class="field-counter" id=(counter_id) aria-live="polite" {
                    (spec.value.map_or(0, |v| v.chars().count())) "/" (max)
                }
            }
        }
    }
}

/// One `<option>` of a [`SelectSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SelectOption<'a> {
    /// Submitted value.
    pub value: &'a str,
    /// Visible text.
    pub label: &'a str,
    /// Not choosable.
    pub disabled: bool,
}

/// Everything a [`select_field`] renders from (DESIGN 7.7 wiring, like [`FieldSpec`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SelectSpec<'a> {
    /// `id` of the select (help is `{id}-help`, error `{id}-error`).
    pub id: &'a str,
    /// Form field name, for example `outlet_slug` (S0) or the owner of a void (S7).
    pub name: &'a str,
    /// Visible label.
    pub label: &'a str,
    /// The options, in display order.
    pub options: &'a [SelectOption<'a>],
    /// Value of the selected option.
    pub selected: Option<&'a str>,
    /// First option with an empty value, shown while nothing is chosen ("Pilih outlet");
    /// disabled when the field is required.
    pub placeholder: Option<&'a str>,
    /// Helper text below the field.
    pub help: Option<&'a str>,
    /// Error text (what is wrong and how to fix it).
    pub error: Option<&'a str>,
    /// `required` and `aria-required`.
    pub required: bool,
    /// `disabled`.
    pub disabled: bool,
    /// `autofocus`.
    pub autofocus: bool,
}

/// A labelled `<select>` with help and inline error tied through `aria-describedby`.
pub fn select_field(spec: &SelectSpec<'_>) -> Markup {
    let help_id = format!("{}-help", spec.id);
    let error_id = format!("{}-error", spec.id);
    let described: Vec<&str> = [
        spec.error.map(|_| error_id.as_str()),
        spec.help.map(|_| help_id.as_str()),
    ]
    .into_iter()
    .flatten()
    .collect();
    html! {
        div class="field" data-field=(spec.name) {
            label class="field-label" for=(spec.id) { (spec.label) }
            select class="select" id=(spec.id) name=(spec.name) required[spec.required]
                aria-required=[spec.required.then_some("true")]
                aria-invalid=[spec.error.is_some().then_some("true")]
                aria-describedby=[(!described.is_empty()).then(|| described.join(" "))]
                disabled[spec.disabled] autofocus[spec.autofocus] {
                @if let Some(text) = spec.placeholder {
                    option value="" disabled[spec.required] selected[spec.selected.is_none()] { (text) }
                }
                @for option in spec.options {
                    option value=(option.value) selected[spec.selected == Some(option.value)]
                        disabled[option.disabled] { (option.label) }
                }
            }
            @if let Some(error) = spec.error {
                p class="field-error" id=(error_id) {
                    (icon_with(Icon::WarningCircle, IconWeight::Regular, IconSize::Sm, None))
                    span { (error) }
                }
            }
            @if let Some(help) = spec.help {
                p class="field-help" id=(help_id) { (help) }
            }
        }
    }
}

/// `[-] n [+]` with 44 x 44 buttons and a real number input whose accessible name is `label`
/// ("Jumlah Es Teh Manis"; BUILD_SPEC 9.3). `ui.js` wires the buttons and clamps to `min..=max`.
pub fn stepper(name: &str, label: &str, value: i64, min: i64, max: i64) -> Markup {
    stepper_inner(name, label, value, min, max, false)
}

/// Cart stepper (02 2.3): at the minimum the minus becomes "Hapus" with a trash icon, and the
/// script raises `pm:stepper-remove` instead of going below the minimum.
pub fn cart_stepper(name: &str, label: &str, value: i64, max: i64) -> Markup {
    stepper_inner(name, label, value, 1, max, true)
}

fn stepper_inner(
    name: &str,
    label: &str,
    value: i64,
    min: i64,
    max: i64,
    remove_at_min: bool,
) -> Markup {
    let value = value.clamp(min, max.max(min));
    let at_min = value <= min;
    let at_max = value >= max;
    let id = format!("{name}-qty");
    let with_label = |verb: &str| {
        if label == copy::QUANTITY {
            verb.to_owned()
        } else {
            format!("{verb} {label}")
        }
    };
    let down_label = if remove_at_min && at_min {
        with_label(copy::REMOVE)
    } else {
        with_label(copy::STEP_DOWN)
    };
    html! {
        div class="stepper" data-stepper data-remove-at-min[remove_at_min] {
            button class="btn btn-secondary stepper-btn" type="button" data-step="-1"
                aria-label=(down_label) aria-controls=(id)
                disabled[at_min && !remove_at_min] {
                @if remove_at_min {
                    span data-step-icon="minus" hidden[at_min] { (icon_with(Icon::Minus, IconWeight::Bold, IconSize::Sm, None)) }
                    span data-step-icon="remove" hidden[!at_min] { (icon_with(Icon::Trash, IconWeight::Regular, IconSize::Sm, None)) }
                } @else {
                    (icon_with(Icon::Minus, IconWeight::Bold, IconSize::Sm, None))
                }
            }
            input class="stepper-value" id=(id) name=(name) type="number" inputmode="numeric"
                value=(value) min=(min) max=(max) step="1" aria-label=(label);
            button class="btn btn-secondary stepper-btn" type="button" data-step="1"
                aria-label=(with_label(copy::STEP_UP)) aria-controls=(id) disabled[at_max] {
                (icon_with(Icon::Plus, IconWeight::Bold, IconSize::Sm, None))
            }
        }
    }
}

/// A switch whose visible state word changes, for example "Ada" and "Habis" (BUILD_SPEC 9.3,
/// 03 2.3): native checkbox with `role="switch"`, so it works without JavaScript and screen
/// readers hear on or off; the knob moves and the state word changes (never color alone).
pub fn toggle_switch(
    name: &str,
    label: &str,
    checked: bool,
    on_text: &str,
    off_text: &str,
) -> Markup {
    switch_inner(name, label, checked, Some((on_text, off_text)))
}

/// A switch without state words, for a setting whose label already says what it does.
pub fn switch_plain(name: &str, label: &str, checked: bool) -> Markup {
    switch_inner(name, label, checked, None)
}

/// The Ada / Habis switch of a menu item or option (kitchen drawer, admin menu).
pub fn availability_switch(name: &str, item_name: &str, available: bool) -> Markup {
    toggle_switch(name, item_name, available, copy::AVAILABLE, copy::SOLD_OUT)
}

fn switch_inner(name: &str, label: &str, checked: bool, words: Option<(&str, &str)>) -> Markup {
    let id = format!("{name}-switch");
    html! {
        label class=(if words.is_some() { "switch switch-row" } else { "switch" }) for=(id) {
            input class="switch-input" id=(id) type="checkbox" role="switch" name=(name) value="1" checked[checked];
            span class="switch-text" {
                span class="switch-label" { (label) }
                @if let Some((on, off)) = words {
                    span class="switch-state switch-state-on" aria-hidden="true" { (on) }
                    span class="switch-state switch-state-off" aria-hidden="true" { (off) }
                }
            }
        }
    }
}

/// A radio option as a whole-card label (payment method, service mode; 02 2.3). Selected =
/// 2 px action border, a filled radio and a check icon, never color alone.
pub fn radio_card(
    name: &str,
    value: &str,
    title: &str,
    body: Option<&str>,
    icon: Icon,
    checked: bool,
) -> Markup {
    let id = format!("{name}-{value}");
    html! {
        label class="radio-card" for=(id) {
            input class="radio-card-input" id=(id) type="radio" name=(name) value=(value) checked[checked];
            span class="radio-card-icon" { (icon_with(icon, IconWeight::Regular, IconSize::Md, None)) }
            span class="radio-card-text" {
                span class="radio-card-title" { (title) }
                @if let Some(text) = body { span class="radio-card-body" { (text) } }
            }
            span class="radio-card-check" aria-hidden="true" { (icon_with(Icon::CheckCircle, IconWeight::Fill, IconSize::Md, None)) }
        }
    }
}

/// The 3 x 4 PIN pad of 03 S0 (64 px keys, phone layout, never shuffled) typing into `#pin`
/// (05 3.19 `pin_pad()`). The keys are a convenience: the field also takes a hardware keyboard,
/// paste and password managers (WCAG 3.3.8).
pub fn pin_pad() -> Markup {
    pin_pad_for("pin", copy::PIN_SUBMIT)
}

/// The PIN pad for a given input id and submit label ("Masuk", "Buka dengan PIN").
pub fn pin_pad_for(input_id: &str, submit_label: &str) -> Markup {
    html! {
        div class="pinpad" data-pinpad=(input_id) role="group" aria-label="Papan angka PIN" {
            @for digit in ["1", "2", "3", "4", "5", "6", "7", "8", "9"] {
                button class="btn btn-secondary pinpad-key" type="button" data-key=(digit) { (digit) }
            }
            button class="btn btn-secondary pinpad-key is-action" type="button" data-key="back"
                aria-label=(format!("{} satu angka", copy::PIN_DELETE)) {
                (icon_with(Icon::Backspace, IconWeight::Regular, IconSize::Md, None))
            }
            button class="btn btn-secondary pinpad-key" type="button" data-key="0" { "0" }
            button class="btn btn-primary pinpad-key is-action" type="submit" data-pin-submit { (submit_label) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_links_label_help_and_error() {
        let html = text_field(&FieldSpec {
            id: "nick",
            name: "nickname",
            label: "Nama panggilan (opsional)",
            help: Some("Tidak tampil di layar antrean."),
            error: Some("Nama terlalu panjang. Pakai paling banyak 20 huruf."),
            maxlength: Some(20),
            autocomplete: Some("nickname"),
            ..FieldSpec::default()
        })
        .into_string();
        assert!(html.contains(
            r#"<label class="field-label" for="nick">Nama panggilan (opsional)</label>"#
        ));
        assert!(html.contains(r#"aria-invalid="true""#));
        assert!(html.contains(r#"aria-describedby="nick-error nick-help""#));
        assert!(html.contains(r#"id="nick-error""#) && html.contains(r#"id="nick-help""#));
        assert!(!html.contains(crate::STYLE_ATTR));
    }

    /// pos-web-staff UX-16 (DESIGN 7.7): the no-JavaScript login re-render ties its form-level
    /// banner (`#lg-error`) to the PIN and code fields, the way `login.js` does when it runs.
    #[test]
    fn an_error_outside_the_field_marks_it_invalid_and_describes_it() {
        let banner = FieldExtras {
            invalid: true,
            described_by: Some("lg-error"),
            ..FieldExtras::default()
        };
        let pin = text_field_with(
            &FieldSpec {
                id: "lg-pin",
                name: "pin",
                label: "PIN",
                kind: FieldKind::Pin,
                help: Some("6 angka."),
                ..FieldSpec::default()
            },
            &banner,
        )
        .into_string();
        assert!(pin.contains(r#"aria-invalid="true""#), "{pin}");
        assert!(
            pin.contains(r#"aria-describedby="lg-error lg-pin-help""#),
            "{pin}"
        );
        // With an error of its own, that error is read first, then the banner, then the help.
        let both = text_field_with(
            &FieldSpec {
                id: "lg-code",
                name: "staff_code",
                label: "Kode staf",
                error: Some("Kode staf belum diisi. Ketik kode staf."),
                help: Some("Kode dari pemilik outlet."),
                ..FieldSpec::default()
            },
            &banner,
        )
        .into_string();
        assert!(both.contains(r#"aria-describedby="lg-code-error lg-error lg-code-help""#));
        assert_eq!(both.matches(r#"aria-invalid="true""#).count(), 1);
        // The defaults render neither attribute, and a blank id is not linked.
        let plain = text_field_with(
            &FieldSpec {
                id: "lg-x",
                name: "x",
                label: "X",
                ..FieldSpec::default()
            },
            &FieldExtras {
                described_by: Some("  "),
                ..FieldExtras::default()
            },
        )
        .into_string();
        assert!(!plain.contains("aria-invalid") && !plain.contains("aria-describedby"));
    }

    #[test]
    fn money_pin_and_textarea_variants() {
        let money = text_field(&FieldSpec {
            id: "cash",
            name: "amount",
            label: "Uang diterima",
            kind: FieldKind::Money,
            ..FieldSpec::default()
        })
        .into_string();
        assert!(money.contains(r#"inputmode="numeric""#) && money.contains(">Rp<"));
        let pin = text_field(&FieldSpec {
            id: "pin",
            name: "pin",
            label: "PIN 6 angka",
            kind: FieldKind::Pin,
            maxlength: Some(6),
            ..FieldSpec::default()
        })
        .into_string();
        assert!(pin.contains(r#"type="password""#) && pin.contains(r#"data-reveal="pin""#));
        assert!(pin.contains(r#"pattern="[0-9]{6}""#) && pin.contains(r#"data-maxdigits="6""#));
        assert!(
            !pin.contains("maxlength="),
            "a pasted, spaced PIN must reach the cleaner whole"
        );
        let note = text_field(&FieldSpec {
            id: "note",
            name: "note",
            label: "Catatan untuk dapur",
            kind: FieldKind::TextArea { rows: 3 },
            maxlength: Some(120),
            value: Some("pedas"),
            ..FieldSpec::default()
        })
        .into_string();
        assert!(note.contains("<textarea") && note.contains(">5/120<"));
        assert!(note.contains(r#"aria-describedby="note-count""#));
    }

    #[test]
    fn stepper_bounds_and_cart_remove() {
        let s = stepper("qty", copy::QUANTITY, 1, 1, 20).into_string();
        assert!(
            s.contains(r#"aria-label="Kurangi jumlah""#)
                && s.contains(r#"aria-label="Tambah jumlah""#)
        );
        assert!(s.contains(r#"data-step="-1""#) && s.contains("disabled"));
        let c = cart_stepper("line-1", "Es Teh Manis", 1, 20).into_string();
        assert!(c.contains("Hapus Es Teh Manis"));
        assert!(c.contains("data-remove-at-min"));
        let sw = availability_switch("item-7", "Mie Goreng", false).into_string();
        assert!(sw.contains(r#"role="switch""#) && sw.contains("Habis") && sw.contains("Ada"));
        assert!(!sw.contains("checked"));
        let rc = radio_card(
            "pay",
            "qris",
            "QRIS",
            Some("Bayar dari HP ini"),
            Icon::QrCode,
            true,
        )
        .into_string();
        assert!(rc.contains(r#"type="radio""#) && rc.contains("checked"));
        let pad = pin_pad().into_string();
        assert_eq!(pad.matches("pinpad-key").count(), 12);
        assert!(pad.contains(r#"data-pinpad="pin""#) && pad.contains(r#"type="submit""#));
    }

    #[test]
    fn extras_select_date_and_file_keep_the_label_and_error_wiring() {
        let code = text_field_with(
            &FieldSpec {
                id: "code",
                name: "staff_code",
                label: "Kode staf",
                autocomplete: Some("username"),
                ..FieldSpec::default()
            },
            &FieldExtras {
                autocapitalize: Some("characters"),
                autofocus: true,
                enterkeyhint: Some("next"),
                ..FieldExtras::default()
            },
        )
        .into_string();
        assert!(code.contains(r#"autocapitalize="characters""#) && code.contains(" autofocus"));
        assert!(code.contains(r#"enterkeyhint="next""#));
        let scan = text_field_with(
            &FieldSpec {
                id: "scan",
                name: "code",
                label: "Pindai atau ketik kode tagihan",
                inputmode: Some("text"),
                ..FieldSpec::default()
            },
            &FieldExtras {
                autofocus: true,
                enterkeyhint: Some("search"),
                ..FieldExtras::default()
            },
        )
        .into_string();
        assert!(scan.contains(r#"inputmode="text""#) && scan.contains(r#"enterkeyhint="search""#));
        let date = text_field_with(
            &FieldSpec {
                id: "tanggal",
                name: "tanggal",
                label: "Tanggal laporan",
                kind: FieldKind::Date,
                value: Some("2026-11-27"),
                ..FieldSpec::default()
            },
            &FieldExtras {
                max: Some("2026-11-27"),
                ..FieldExtras::default()
            },
        )
        .into_string();
        assert!(date.contains(r#"type="date""#) && date.contains(r#"max="2026-11-27""#));
        let file = text_field_with(
            &FieldSpec {
                id: "foto",
                name: "photo",
                label: "Foto menu",
                kind: FieldKind::File,
                value: Some("ignored"),
                error: Some("Foto lebih dari 3 MB."),
                ..FieldSpec::default()
            },
            &FieldExtras {
                accept: Some("image/jpeg,image/png,image/webp"),
                ..FieldExtras::default()
            },
        )
        .into_string();
        assert!(file.contains(r#"type="file""#) && file.contains("input-file"));
        assert!(file.contains(r#"accept="image/jpeg,image/png,image/webp""#));
        assert!(
            !file.contains("ignored"),
            "a file input never renders a value"
        );
        assert!(
            file.contains(r#"aria-invalid="true""#)
                && file.contains(r#"aria-describedby="foto-error""#)
        );
        // UI-FILE: Indonesian visible text instead of the browser's own button and status.
        assert!(file.contains(
            r#"<label class="field-label" for="foto" id="foto-label">Foto menu</label>"#
        ));
        assert!(file.contains(r#"aria-labelledby="foto-label foto-choose""#));
        assert!(file.contains(
            r#"<label class="btn btn-secondary file-button" for="foto" id="foto-choose">"#
        ));
        assert!(file.contains(">Pilih Foto</label>"));
        assert!(file.contains(r#"data-file-input="foto-file""#));
        assert!(
            file.contains(r#"<span class="file-name" id="foto-file" data-file-name hidden aria-live="polite">Belum ada foto dipilih.</span>"#),
            "the status line stays hidden until ops.js fills it"
        );
        let text = text_field(&FieldSpec {
            id: "nama",
            name: "name",
            label: "Nama menu",
            ..FieldSpec::default()
        })
        .into_string();
        assert!(
            !text.contains("aria-labelledby") && !text.contains("file-"),
            "only file inputs get the picker"
        );
        let options = [
            SelectOption {
                value: "demo",
                label: "Warung Contoh",
                disabled: false,
            },
            SelectOption {
                value: "uji-b",
                label: "Warung Uji",
                disabled: false,
            },
        ];
        let select = select_field(&SelectSpec {
            id: "outlet",
            name: "outlet_slug",
            label: "Outlet",
            options: &options,
            placeholder: Some("Pilih outlet"),
            error: Some("Pilih outlet."),
            help: Some("Outlet tempat bekerja hari ini."),
            required: true,
            ..SelectSpec::default()
        })
        .into_string();
        assert!(select.contains(r#"<label class="field-label" for="outlet">Outlet</label>"#));
        assert!(select.contains(r#"name="outlet_slug""#) && select.contains(" required"));
        assert!(select.contains(r#"aria-describedby="outlet-error outlet-help""#));
        assert!(select.contains(r#"<option value="" disabled selected>Pilih outlet</option>"#));
        let chosen = select_field(&SelectSpec {
            id: "outlet",
            name: "outlet_slug",
            label: "Outlet",
            options: &options,
            selected: Some("uji-b"),
            ..SelectSpec::default()
        })
        .into_string();
        assert!(chosen.contains(r#"<option value="uji-b" selected>Warung Uji</option>"#));
        assert!(!chosen.contains("aria-describedby"));
    }
}
