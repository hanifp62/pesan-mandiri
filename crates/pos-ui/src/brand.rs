//! Tenant brand color with the DESIGN 2.3 contrast guard.
//!
//! A tenant may change one storefront action color. Saving it never breaks accessibility: the
//! text on the button is whichever of white or ink reaches 4.5:1 (darkening the button itself
//! when neither does), and the shade used as text, links and focus ring on light surfaces is
//! darkened until it reaches 4.5:1 on both the canvas `#FAF7F4` and white. Only validated hex
//! values ever reach CSS (06 SEC-55), so `theme_css` cannot inject anything.

/// The storefront preset action color ("Warm Culinary", DESIGN 1.2).
pub const DEFAULT_ACTION: &str = "#C2410C";
/// Minimum contrast for text (WCAG 2.2 SC 1.4.3).
pub const TEXT_MIN: f64 = 4.5;

const WHITE: Rgb = Rgb(0xFF, 0xFF, 0xFF);
const INK: Rgb = Rgb(0x10, 0x18, 0x28); // platform-ink #101828
const CANVAS: Rgb = Rgb(0xFA, 0xF7, 0xF4); // store-default-canvas #FAF7F4
const HEADER: Rgb = Rgb(0xFF, 0xF8, 0xF0); // store-default-bg #FFF8F0

/// The three storefront action roles derived from a tenant color.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrandTokens {
    /// Filled button background (`--color-store-action`): the tenant color, or a darker shade
    /// when neither white nor ink text could reach 4.5:1 on it.
    pub action: String,
    /// Text and icon color on `action` (`--color-store-on-action`): `#FFFFFF` or `#101828`.
    pub action_text: String,
    /// The tenant color as text, link and focus ring on light surfaces
    /// (`--color-store-action-text`), darkened until it reaches 4.5:1 on the canvas and white.
    pub action_strong: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rgb(u8, u8, u8);

impl Rgb {
    fn parse(hex: &str) -> Option<Self> {
        let h = hex.strip_prefix('#')?;
        if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
        Some(Self(byte(0)?, byte(2)?, byte(4)?))
    }

    fn hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.0, self.1, self.2)
    }

    /// WCAG 2.x relative luminance.
    fn luminance(self) -> f64 {
        let lin = |c: u8| {
            let c = f64::from(c) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(self.0) + 0.7152 * lin(self.1) + 0.0722 * lin(self.2)
    }

    /// Mixes toward black by `t` in 0..=1 (sRGB channel scaling keeps the hue).
    fn darken(self, t: f64) -> Self {
        let f = |c: u8| {
            let v = (f64::from(c) * (1.0 - t)).round().clamp(0.0, 255.0);
            // value is clamped to 0..=255 above, so the conversion cannot fail
            u8::try_from(v as i64).unwrap_or(0)
        };
        Self(f(self.0), f(self.1), f(self.2))
    }
}

fn ratio(a: Rgb, b: Rgb) -> f64 {
    let (la, lb) = (a.luminance(), b.luminance());
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// WCAG 2.x contrast ratio between two `#RRGGBB` colors (1.0 to 21.0); `None` when either value
/// is not a 6-digit hex color.
///
/// `contrast_ratio("#FFFFFF", "#C2410C")` is about 5.18 (DESIGN 1.2).
pub fn contrast_ratio(a: &str, b: &str) -> Option<f64> {
    Some(ratio(Rgb::parse(a)?, Rgb::parse(b)?))
}

/// `true` when `hex` is exactly `#` plus 6 hex digits (06 SEC-55).
pub fn is_valid_hex(hex: &str) -> bool {
    Rgb::parse(hex).is_some()
}

/// Darkens `c` in 1% steps until `ok` holds; falls back to near black.
fn darken_until(c: Rgb, ok: impl Fn(Rgb) -> bool) -> Rgb {
    (0..=100)
        .map(|step| c.darken(f64::from(step) / 100.0))
        .find(|candidate| ok(*candidate))
        .unwrap_or(Rgb(0, 0, 0))
}

/// Derives the storefront action roles from a tenant color (DESIGN 2.3 guard). An invalid
/// value falls back to [`DEFAULT_ACTION`].
pub fn brand_tokens(hex: &str) -> BrandTokens {
    let base = Rgb::parse(hex)
        .or_else(|| Rgb::parse(DEFAULT_ACTION))
        .unwrap_or(Rgb(0xC2, 0x41, 0x0C));
    // Text on the button: prefer white (the DESIGN convention), then ink; otherwise darken the
    // button until white text passes.
    let (action, on_action) = if ratio(WHITE, base) >= TEXT_MIN {
        (base, WHITE)
    } else if ratio(INK, base) >= TEXT_MIN {
        (base, INK)
    } else {
        (darken_until(base, |c| ratio(WHITE, c) >= TEXT_MIN), WHITE)
    };
    let strong = darken_until(base, |c| {
        ratio(c, CANVAS) >= TEXT_MIN && ratio(c, WHITE) >= TEXT_MIN && ratio(c, HEADER) >= TEXT_MIN
    });
    BrandTokens {
        action: action.hex(),
        action_text: on_action.hex(),
        action_strong: strong.hex(),
    }
}

/// The per-outlet stylesheet served at `/api/outlets/{slug}/theme.css`: it only overrides the
/// three storefront action roles inside `.surface-customer`.
pub fn theme_css(t: &BrandTokens) -> String {
    let safe = |v: &str| {
        if is_valid_hex(v) {
            v.to_owned()
        } else {
            DEFAULT_ACTION.to_owned()
        }
    };
    let on_action = if is_valid_hex(&t.action_text) {
        t.action_text.clone()
    } else {
        WHITE.hex()
    };
    format!(
        ".surface-customer{{--color-store-action:{};--color-store-on-action:{};--color-store-action-text:{};}}\n",
        safe(&t.action),
        on_action,
        safe(&t.action_strong)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(a: &str, b: &str) -> f64 {
        (contrast_ratio(a, b).unwrap() * 100.0).round() / 100.0
    }

    #[test]
    fn design_md_ratios_are_reproduced() {
        // DESIGN 1.1, 1.2, 1.3, 2.2 measured pairs.
        assert_eq!(r("#FFFFFF", "#C2410C"), 5.18);
        assert_eq!(r("#FFFFFF", "#26345E"), 12.1);
        assert_eq!(r("#101828", "#F5F7FA"), 16.54);
        assert_eq!(r("#101828", "#FFFFFF"), 17.75);
        assert_eq!(r("#475467", "#FFFFFF"), 7.69);
        assert_eq!(r("#2C1A12", "#FFF8F0"), 15.78);
        assert_eq!(r("#0F172A", "#FBBF24"), 10.69);
        assert_eq!(r("#F8FAFC", "#0F172A"), 17.06);
        assert_eq!(r("#FFFFFF", "#047857"), 5.48);
        assert_eq!(r("#065F46", "#ECFDF3"), 7.29);
        assert_eq!(r("#78350F", "#FEF3C7"), 8.15);
        assert_eq!(r("#991B1B", "#FEF2F2"), 7.6);
        assert_eq!(r("#1E3A8A", "#EFF6FF"), 9.52);
        assert_eq!(r("#60A5FA", "#1E293B"), 5.75);
        assert!(contrast_ratio("#FFF", "#000").is_none());
        assert!(contrast_ratio("C2410C", "#000000").is_none());
    }

    #[test]
    fn default_brand_keeps_the_preset() {
        let t = brand_tokens(DEFAULT_ACTION);
        assert_eq!(t.action, "#C2410C");
        assert_eq!(t.action_text, "#FFFFFF");
        assert_eq!(t.action_strong, "#C2410C");
    }

    #[test]
    fn too_light_brand_gets_dark_text_and_a_darker_link_shade() {
        let t = brand_tokens("#FDE68A");
        assert_eq!(t.action, "#FDE68A");
        assert_eq!(t.action_text, "#101828");
        assert!(contrast_ratio(&t.action_text, &t.action).unwrap() >= TEXT_MIN);
        assert!(contrast_ratio(&t.action_strong, "#FAF7F4").unwrap() >= TEXT_MIN);
        assert!(contrast_ratio(&t.action_strong, "#FFFFFF").unwrap() >= TEXT_MIN);
        assert_ne!(t.action_strong, "#FDE68A");
    }

    #[test]
    fn mid_tone_brand_is_darkened_until_white_text_passes() {
        // #808080: white 3.95:1, ink 4.41:1, so neither text color passes on the raw tone.
        let t = brand_tokens("#808080");
        assert_ne!(t.action, "#808080");
        assert_eq!(t.action_text, "#FFFFFF");
        assert!(contrast_ratio(&t.action_text, &t.action).unwrap() >= TEXT_MIN);
        let slate = brand_tokens("#7A8A99");
        assert_eq!(
            slate.action, "#7A8A99",
            "ink text passes, keep the tenant color"
        );
        assert_eq!(slate.action_text, "#101828");
        let invalid = brand_tokens("red; } body { display: none");
        assert_eq!(invalid, brand_tokens(DEFAULT_ACTION));
    }

    #[test]
    fn theme_css_only_sets_the_three_roles() {
        let css = theme_css(&brand_tokens("#1D4ED8"));
        assert!(css.starts_with(".surface-customer{--color-store-action:#1D4ED8;"));
        assert!(css.contains("--color-store-on-action:#FFFFFF;"));
        assert_eq!(css.matches("--").count(), 3);
        let hostile = BrandTokens {
            action: "#000;}html{".into(),
            action_text: "x".into(),
            action_strong: "#123456".into(),
        };
        let css = theme_css(&hostile);
        assert!(!css.contains("html"));
        assert!(css.contains("#C2410C") && css.contains("#123456"));
    }
}
