//! Light and dark themes (DESIGN 2.1, 03 2.1).
//!
//! The server renders `<html data-theme="light|dark">` so the first paint already has the right
//! theme and no inline script is needed (strict CSP). Customer pages are light only (02 2.1);
//! all staff and admin pages (Kasir, Antrean Dapur, Menu, Meja, Laporan, Pengaturan) default to
//! light so navigating between staff surfaces never jumps unexpectedly into dark mode. The TV
//! display defaults to dark for high contrast on a wall screen. A staff device may toggle dark
//! mode from the account menu, written to the shared staff cookie (`pm_theme_staff`) and synced
//! to the per-area cookies (`pm_theme_kasir`, `pm_theme_antrean`, `pm_theme_admin`) by
//! `staff-shell.js`.

use axum::http::HeaderMap;

/// The color theme a page is rendered in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Theme {
    /// Light operational or storefront surfaces (default).
    #[default]
    Light,
    /// Dark operational surfaces: kitchen board, TV, or a staff device that chose it.
    Dark,
}

impl Theme {
    /// The `data-theme` attribute value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// Parses a cookie value (`light` or `dark`); anything else is `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }

    /// The other theme (what the staff theme toggle switches to).
    pub fn toggled(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }
}

/// Resolves the theme from a device cookie value, falling back to the surface default.
///
/// `theme_for(Some("dark"), Theme::Light)` is [`Theme::Dark`]; a missing or unknown value
/// keeps `default`.
pub fn theme_for(surface_cookie: Option<&str>, default: Theme) -> Theme {
    surface_cookie.and_then(Theme::parse).unwrap_or(default)
}

/// Reads the theme cookie `cookie_name` from request headers, falling back to the shared
/// `pm_theme_staff` cookie and finally to `default` (see [`theme_for`]).
pub fn theme_from_headers(headers: &HeaderMap, cookie_name: &str, default: Theme) -> Theme {
    let raw = pos_core::auth::read_cookie(headers, cookie_name)
        .filter(|v| Theme::parse(v).is_some())
        .or_else(|| pos_core::auth::read_cookie(headers, COOKIE_STAFF));
    theme_for(raw, default)
}

/// Shared theme cookie across all staff and admin areas.
pub const COOKIE_STAFF: &str = "pm_theme_staff";
/// Theme cookie of the cashier pages (`/staff/kasir`).
pub const COOKIE_KASIR: &str = "pm_theme_kasir";
/// Theme cookie of the kitchen board (`/staff/antrean`).
pub const COOKIE_ANTREAN: &str = "pm_theme_antrean";
/// Theme cookie of the admin pages (menu, tables, report, settings).
pub const COOKIE_ADMIN: &str = "pm_theme_admin";

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderValue, header};

    #[test]
    fn cookie_overrides_default_only_with_a_known_value() {
        assert_eq!(theme_for(Some("dark"), Theme::Light), Theme::Dark);
        assert_eq!(theme_for(Some("light"), Theme::Dark), Theme::Light);
        assert_eq!(theme_for(Some("blue"), Theme::Dark), Theme::Dark);
        assert_eq!(theme_for(None, Theme::Light), Theme::Light);
        assert_eq!(Theme::Light.toggled(), Theme::Dark);
        assert_eq!(Theme::default().as_str(), "light");
    }

    #[test]
    fn reads_the_cookie_header() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            HeaderValue::from_static("a=1; pm_theme_antrean=light; b=2"),
        );
        assert_eq!(
            theme_from_headers(&headers, COOKIE_ANTREAN, Theme::Dark),
            Theme::Light
        );
        assert_eq!(
            theme_from_headers(&headers, COOKIE_KASIR, Theme::Light),
            Theme::Light
        );
        let mut shared = HeaderMap::new();
        shared.insert(
            header::COOKIE,
            HeaderValue::from_static("pm_theme_staff=dark"),
        );
        assert_eq!(
            theme_from_headers(&shared, COOKIE_ANTREAN, Theme::Light),
            Theme::Dark
        );
        assert_eq!(
            theme_from_headers(&shared, COOKIE_ADMIN, Theme::Light),
            Theme::Dark
        );
    }
}
