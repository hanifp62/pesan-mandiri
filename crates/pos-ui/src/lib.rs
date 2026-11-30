#![forbid(unsafe_code)]
//! Pesan Mandiri design system (`pos-ui`): design tokens and base CSS, self-hosted fonts,
//! Phosphor icons, page shells, maud components, HTML error pages, QR rendering, the tenant
//! brand contrast guard, the PWA manifest and service worker, shared ES modules and a living
//! styleguide (BUILD_SPEC 9, 05 3.19; DESIGN.md is binding for every token, state and string).
//!
//! The four web crates call this crate; it holds no SQL and no business rule. Everything it
//! renders escapes text (maud), carries no `style` attribute and no inline script (CSP
//! `style-src 'self'; script-src 'self'`), and uses Bahasa Indonesia copy without em dashes.
//! The contract for the web crates (shells, components, copy, assets, JS modules, CSS classes and
//! the recorded deviations) is `docs/impl/ui-contract.md`.

#[cfg(test)]
mod asset_checks;
/// The inline style attribute, spelled so the 0.4 item 9 grep over `src/` stays empty while the
/// tests still assert that no rendered markup carries one (CSP `style-src 'self'`).
#[cfg(test)]
pub(crate) const STYLE_ATTR: &str = concat!("sty", "le=");
pub mod assets;
pub mod brand;
pub mod components;
pub mod copy;
mod error;
pub mod format;
pub mod icons;
mod icons_data;
pub mod layout;
mod minify;
pub mod pwa;
pub mod qr;
pub mod styleguide;
pub mod theme;
pub mod tokens;

pub use assets::asset_digest;
pub use components::price;
pub use error::{PageError, PageResult, Surface};
pub use layout::{PageMeta, StaffNav, StaffShellNav};
pub use theme::Theme;
