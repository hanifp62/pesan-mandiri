//! Shared maud components (BUILD_SPEC 9.3, 05 3.19; DESIGN 7). Every function returns `maud::Markup`, escapes
//! all text, renders no `style` attribute and no inline script, pairs every status color with
//! an icon and text, and keeps touch targets at 48 px (primary) or 44 px (others).
//!
//! Behavior is progressive: controls work as plain HTML (links, form posts, native
//! `<dialog>`, checkbox switches, number inputs) and `ui.js` adds the rest through `data-*`
//! hooks (`data-dialog-open`, `data-dialog-close`, `data-stepper`, `data-countdown`,
//! `data-counter`); on staff pages `ops.js` adds `data-pinpad`, `data-reveal` and
//! `data-elapsed-since`.

mod button;
mod chip;
mod display;
mod feedback;
mod form;
mod identifier;
mod kitchen;
mod menu;
mod money;
mod overlay;

pub use button::{
    ButtonAction, ButtonExtras, ButtonKind, ButtonSize, ButtonSpec, DATA_ATTRIBUTES, button,
    button_with, icon_button, link_button,
};
pub use chip::{
    Availability, ChipKind, StatusValue, availability_chip, order_status_chip, payment_status_chip,
    staff_order_status_chip, status_chip, status_value_chip,
};
pub use display::{
    ProgressStep, StepState, countdown, progress_steps, qr_figure, qr_svg_figure, table_frame,
};
pub use feedback::{
    SkeletonKind, banner, connection_banner, demo_banner, demo_panel, empty_state, error_message,
    error_page_message, error_state, error_state_for, flash_banner, live_regions, loading_skeleton,
    noscript_note, skeleton, toast_region,
};
pub use form::{
    FieldExtras, FieldKind, FieldSpec, SelectOption, SelectSpec, availability_switch, cart_stepper,
    pin_pad, pin_pad_for, radio_card, select_field, stepper, switch_plain, text_field,
    text_field_with, toggle_switch,
};
pub use identifier::{IdentifierKind, bill_code, identifier_badge, order_identifiers, queue_hero};
pub use kitchen::{
    KitchenTicketOptions, kitchen_ticket, kitchen_ticket_overflow, kitchen_ticket_with,
};
pub use menu::{
    CardMode, CardOptions, menu_item_card, menu_item_card_with, monogram, monogram_text,
};
pub use money::{price, totals_block};
pub use overlay::{bottom_sheet, dialog, locked_dialog};

/// Which label column of BUILD_SPEC 3.3 a status chip uses (customer or staff wording).
pub use crate::copy::Audience;
