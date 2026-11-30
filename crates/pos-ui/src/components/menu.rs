//! MenuItemCard (DESIGN 7.3) in three modes, and the monogram fallback for items and outlets
//! without a photo or logo.

use maud::{Markup, html};
use pos_core::MenuItemPublic;

use crate::components::{ChipKind, price, status_chip};
use crate::copy;
use crate::icons::{Icon, IconSize, IconWeight, icon_with};

/// Where a menu item card is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CardMode {
    /// Customer menu (02 C1): text left, 96 px photo right, "Tambah" bottom right.
    #[default]
    Customer,
    /// Cashier takeaway catalog (03 S3): a whole-tile button, fast to tap.
    StaffPicker,
    /// Admin menu list (03 S5): thumbnail, name, price, availability and an edit link.
    Admin,
}

/// Options of a card beyond its mode (additive to 9.3 [`menu_item_card`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CardOptions {
    /// No add control at all: the outlet is closed or ordering is paused (10.1 C1, codes
    /// `OUTLET_CLOSED` and `ORDERING_PAUSED`); the menu stays readable.
    pub read_only: bool,
    /// `loading="eager"` for the photo: the first 4 cards of the menu (02 4.1, the LCP
    /// candidates); every other card loads its photo lazily.
    pub eager: bool,
}

/// Initials of up to two words, uppercase (`"mie goreng pedas"` -> `"MG"`); `"?"` when empty.
pub fn monogram_text(name: &str) -> String {
    let letters: String = name
        .split_whitespace()
        .filter_map(|w| w.chars().find(|c| c.is_alphanumeric()))
        .take(2)
        .flat_map(char::to_uppercase)
        .collect();
    if letters.is_empty() {
        "?".to_owned()
    } else {
        letters
    }
}

/// A decorative initials tile on the soft accent (DESIGN 7.3 fallback illustration); hidden
/// from screen readers because the name is always shown as text next to it.
pub fn monogram(name: &str) -> Markup {
    html! { span class="monogram" aria-hidden="true" { (monogram_text(name)) } }
}

fn photo(item: &MenuItemPublic, size: u32, eager: bool) -> Markup {
    let src = item.thumb_url.as_deref().or(item.photo_url.as_deref());
    let loading = if eager { "eager" } else { "lazy" };
    html! {
        @if let Some(src) = src {
            img src=(src) alt="" width=(size) height=(size) loading=(loading) decoding="async";
        } @else {
            (monogram(&item.name))
        }
    }
}

fn meta_line(item: &MenuItemPublic) -> Option<String> {
    let mut parts = Vec::new();
    if !item.option_groups.is_empty() {
        parts.push(copy::HAS_OPTIONS.to_owned());
    }
    if let Some(m) = item.prep_minutes.filter(|m| *m > 0) {
        parts.push(format!("Sekitar {m} menit"));
    }
    (!parts.is_empty()).then(|| parts.join(" \u{b7} "))
}

/// A menu item card (05 3.19, 10.1 C1). Sold out: photo at 0.45 opacity, the "Habis hari ini"
/// chip, and the add button kept in place with native `disabled` and `aria-describedby` on the
/// chip (never hidden, so the layout does not jump when an item sells out).
pub fn menu_item_card(item: &MenuItemPublic, mode: CardMode) -> Markup {
    menu_item_card_with(item, mode, &CardOptions::default())
}

/// [`menu_item_card`] with [`CardOptions`]: a read-only customer card (closed or paused outlet:
/// no add control) and eager photo loading for the first cards.
pub fn menu_item_card_with(item: &MenuItemPublic, mode: CardMode, opts: &CardOptions) -> Markup {
    let item_id = item.id.as_str();
    let sold_out = !item.available;
    match mode {
        CardMode::Customer => {
            let add_label = format!("{} {}", copy::ADD, item.name);
            let chip_id = format!("{item_id}-soldout");
            html! {
                article class=(if sold_out { "item-card is-soldout" } else { "item-card" })
                    data-item-id=(item_id) data-available=(item.available) {
                    div class="item-card-body" {
                        h3 class="item-card-name" {
                            button class="item-card-open" type="button" data-action="open-item" data-item-id=(item_id) {
                                (item.name)
                            }
                        }
                        @if let Some(desc) = &item.description {
                            p class="item-card-desc" { (desc) }
                        }
                        @if let Some(meta) = meta_line(item) {
                            p class="item-card-meta" { (meta) }
                        }
                    }
                    div class="item-card-media" { (photo(item, 96, opts.eager)) }
                    div class="item-card-foot" {
                        (price(item.price))
                        @if sold_out {
                            span id=(chip_id) { (status_chip(ChipKind::Danger, Icon::Prohibit, copy::SOLD_OUT_TODAY)) }
                        }
                        @if !opts.read_only {
                            button class="btn btn-secondary item-card-add" type="button" data-action="add-item"
                                data-item-id=(item_id) aria-label=(add_label) disabled[sold_out]
                                aria-describedby=[sold_out.then_some(chip_id.as_str())] {
                                (icon_with(Icon::Plus, IconWeight::Bold, IconSize::Sm, None))
                                span { (copy::ADD) }
                            }
                        }
                    }
                }
            }
        }
        CardMode::StaffPicker => html! {
            button class="item-tile" type="button" data-action="pick-item" data-item-id=(item_id)
                disabled[sold_out] aria-describedby=[sold_out.then(|| format!("{item_id}-soldout"))] {
                span class="item-tile-name" { (item.name) }
                span class="cluster cluster-between" {
                    (price(item.price))
                    @if sold_out {
                        span id=(format!("{item_id}-soldout")) {
                            (status_chip(ChipKind::Danger, Icon::Prohibit, copy::SOLD_OUT))
                        }
                    } @else if !item.option_groups.is_empty() {
                        span class="text-caption text-muted" { (copy::HAS_OPTIONS) }
                    }
                }
            }
        },
        CardMode::Admin => {
            let edit_href = format!("/staff/menu/{item_id}");
            let edit_label = format!("{} {}", copy::EDIT, item.name);
            html! {
                div class="item-row" data-item-id=(item_id) {
                    (photo(item, 44, opts.eager))
                    div {
                        p class="item-row-name" { (item.name) }
                        (price(item.price))
                    }
                    div class="item-row-side" {
                        (crate::components::availability_chip(item.available))
                        a class="btn btn-ghost" href=(edit_href) aria-label=(edit_label) {
                            (icon_with(Icon::PencilSimple, IconWeight::Regular, IconSize::Sm, None))
                            span { (copy::EDIT) }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pos_core::{MenuItemId, OptionGroupId, OptionGroupPublic};

    fn item(available: bool, photo: bool) -> MenuItemPublic {
        MenuItemPublic {
            id: MenuItemId("it-1".into()),
            name: "Mie Goreng Pedas".into(),
            description: Some("Mie goreng dengan sayur dan telur.".into()),
            price: 15_000,
            photo_url: None,
            thumb_url: photo.then(|| "/uploads/0b3c5a1e-7f00-4c5c-9e3e-1c2d3e4f5a6b.jpg".into()),
            prep_minutes: Some(10),
            available,
            option_groups: vec![OptionGroupPublic {
                id: OptionGroupId("g-1".into()),
                name: "Level pedas".into(),
                min_select: 1,
                max_select: 1,
                options: vec![],
            }],
        }
    }

    #[test]
    fn customer_card_add_and_sold_out() {
        let html = menu_item_card(&item(true, false), CardMode::Customer).into_string();
        assert!(
            html.contains(r#"aria-label="Tambah Mie Goreng Pedas""#),
            "label in name"
        );
        assert!(html.contains("Rp15.000") && html.contains("Ada pilihan"));
        assert!(html.contains(r#"class="monogram" aria-hidden="true">MG<"#));
        let sold = menu_item_card(&item(false, true), CardMode::Customer).into_string();
        assert!(sold.contains("is-soldout") && sold.contains("Habis hari ini"));
        // 10.1 C1: the add button stays, natively disabled and described by the chip.
        assert!(sold.contains(r#"<span id="it-1-soldout">"#));
        assert!(sold.contains(r#"data-action="add-item""#));
        assert!(sold.contains(r#" disabled aria-describedby="it-1-soldout""#));
        assert!(sold.contains(r#"alt="""#) && sold.contains(r#"loading="lazy""#));
        assert!(!sold.contains(crate::STYLE_ATTR));
        assert!(
            !html.contains(" disabled"),
            "an available item is not disabled"
        );
    }

    #[test]
    fn read_only_and_eager_cards() {
        let closed = menu_item_card_with(
            &item(true, true),
            CardMode::Customer,
            &CardOptions {
                read_only: true,
                eager: true,
            },
        )
        .into_string();
        assert!(
            !closed.contains("add-item"),
            "closed or paused: no add control"
        );
        assert!(closed.contains("Rp15.000") && closed.contains(r#"loading="eager""#));
        let sold_closed = menu_item_card_with(
            &item(false, false),
            CardMode::Customer,
            &CardOptions {
                read_only: true,
                eager: false,
            },
        )
        .into_string();
        assert!(
            sold_closed.contains("Habis hari ini") && !sold_closed.contains("<button class=\"btn")
        );
    }

    #[test]
    fn staff_and_admin_modes() {
        let tile = menu_item_card(&item(false, false), CardMode::StaffPicker).into_string();
        assert!(tile.starts_with("<button") && tile.contains("disabled"));
        assert!(tile.contains(r#"aria-describedby="it-1-soldout""#));
        let row = menu_item_card(&item(true, false), CardMode::Admin).into_string();
        assert!(
            row.contains(r#"href="/staff/menu/it-1""#)
                && row.contains(r#"data-status="available""#)
        );
        assert_eq!(monogram_text("  warung   contoh sentosa "), "WC");
        assert_eq!(monogram_text(""), "?");
    }
}
