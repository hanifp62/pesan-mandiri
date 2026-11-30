//! The DESIGN.md color tokens as data (front matter `colors:`), used by the styleguide swatches
//! and by the tests that keep `assets/tokens.css` equal to DESIGN.md and every text pair at
//! WCAG AA.

/// Every color of DESIGN.md's front matter: `(token, hex)` in document order. `tokens.css`
/// declares each one as `--pm-<token>`.
pub const DESIGN_COLORS: [(&str, &str); 39] = [
    ("platform-primary", "#26345E"),
    ("platform-secondary", "#667085"),
    ("platform-bg", "#F5F7FA"),
    ("platform-surface", "#FFFFFF"),
    ("platform-ink", "#101828"),
    ("platform-muted", "#475467"),
    ("platform-border-subtle", "#E4E7EC"),
    ("platform-border-control", "#8892A2"),
    ("platform-dark-bg", "#0F172A"),
    ("platform-dark-surface", "#1E293B"),
    ("platform-dark-ink", "#F8FAFC"),
    ("platform-dark-muted", "#CBD5E1"),
    ("platform-dark-border-control", "#64748B"),
    ("platform-dark-focus", "#60A5FA"),
    ("store-default-bg", "#FFF8F0"),
    ("store-default-canvas", "#FAF7F4"),
    ("store-default-surface", "#FFFFFF"),
    ("store-default-ink", "#2C1A12"),
    ("store-default-ink-deep", "#1C100B"),
    ("store-default-muted", "#6B5449"),
    ("store-default-border-subtle", "#E8D8C8"),
    ("store-default-border-control", "#8B7D72"),
    ("store-default-action", "#C2410C"),
    ("store-default-accent-soft", "#FDE68A"),
    ("semantic-success", "#16845B"),
    ("semantic-success-dark", "#047857"),
    ("semantic-success-bg", "#ECFDF3"),
    ("semantic-success-ink", "#065F46"),
    ("semantic-warning-bg", "#FEF3C7"),
    ("semantic-warning-ink", "#78350F"),
    ("semantic-warning-strong", "#B45309"),
    ("semantic-warning-tv", "#FBBF24"),
    ("semantic-danger", "#C83D4A"),
    ("semantic-danger-strong", "#B91C1C"),
    ("semantic-danger-bg", "#FEF2F2"),
    ("semantic-danger-ink", "#991B1B"),
    ("semantic-info", "#1D4ED8"),
    ("semantic-info-bg", "#EFF6FF"),
    ("semantic-info-ink", "#1E3A8A"),
];

/// Measured proposals of 03 2.1 and 04 3.6 added to the palette (dark roles and charts).
pub const PROPOSED_COLORS: [(&str, &str); 11] = [
    ("platform-dark-surface-raised", "#334155"),
    ("platform-dark-border-control-raised", "#94A3B8"),
    ("platform-dark-primary", "#C7D2FE"),
    ("semantic-success-bright", "#34D399"),
    ("semantic-danger-bright", "#F87171"),
    ("chart-series-1", "#257DE0"),
    ("chart-series-1-dark", "#338CED"),
    ("chart-cash", "#E76624"),
    ("chart-cash-dark", "#F47230"),
    ("chart-qris", "#6A4CE2"),
    ("chart-qris-dark", "#9887EF"),
];

/// Looks a token up in [`DESIGN_COLORS`] or [`PROPOSED_COLORS`].
pub fn color(token: &str) -> Option<&'static str> {
    DESIGN_COLORS
        .iter()
        .chain(PROPOSED_COLORS.iter())
        .find(|(t, _)| *t == token)
        .map(|(_, hex)| *hex)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brand::contrast_ratio;

    const TOKENS_CSS: &str = include_str!("../assets/css/tokens.css");

    fn css_value(name: &str) -> Option<String> {
        let needle = format!("--{name}:");
        let start = TOKENS_CSS.find(&needle)? + needle.len();
        let end = start + TOKENS_CSS[start..].find(';')?;
        Some(TOKENS_CSS[start..end].trim().to_owned())
    }

    const OPS_CSS: &str = include_str!("../assets/css/ops.css");
    const OPS_BEGIN: &str =
        "/* ==== BUILD_SPEC 9.1, staff and TV tiers (verbatim; moved out of tokens.css) ==== */\n";
    const OPS_END: &str = "\n/* ==== end of the 9.1 staff and TV tiers ==== */";

    /// The 9.1 block split at its own tier boundaries: (light tiers and storefront tier 3, staff
    /// and TV tiers). `block` is the 9.1 css block of BUILD_SPEC or the reassembled files.
    fn split_9_1(block: &str) -> (String, String) {
        let find = |needle: &str| {
            block
                .find(needle)
                .unwrap_or_else(|| panic!("9.1 boundary {needle:?}"))
        };
        let b = find("/* Tier 2: roles, dark");
        let c = find("[data-theme=\"light\"] { color-scheme: light; }");
        let d = find("\n/* Tier 3: surface context");
        let e = find(".surface-staff,\n.surface-display {");
        let f = find("/* 04 3.6 light-TV fixes");
        assert!(b < c && c < d && d < e && e < f);
        let everyone = format!("{}{}{}", &block[..b], &block[c..d], &block[d..e]);
        let staff_tv = format!("{}{}{}", &block[b..c], &block[e..f], &block[f..]);
        (everyone, staff_tv)
    }

    /// BUILD_SPEC 9.1 says "verbatim". tokens.css holds the 9.1 block byte for byte except its
    /// staff and TV tiers, which open ops.css byte for byte (13.4: customer pages never download
    /// them); together they are exactly the 9.1 block, in its order.
    #[test]
    fn tokens_and_ops_reassemble_build_spec_9_1_verbatim() {
        let marker = "\n/* ======";
        let ours = TOKENS_CSS[..TOKENS_CSS.find(marker).unwrap()].trim_end_matches('\n');
        let begin = OPS_CSS.find(OPS_BEGIN).unwrap() + OPS_BEGIN.len();
        let moved = &OPS_CSS[begin..OPS_CSS.find(OPS_END).unwrap()];
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/BUILD_SPEC.md");
        if let Ok(doc) = std::fs::read_to_string(path) {
            let section = &doc[doc.find("### 9.1 ").unwrap()..];
            let start = section.find("```css\n").unwrap() + "```css\n".len();
            let block = &section[start..start + section[start..].find("```").unwrap()];
            let (everyone, staff_tv) = split_9_1(block.trim_end_matches('\n'));
            assert_eq!(
                ours,
                everyone.trim_end_matches('\n'),
                "tokens.css drifted from 9.1"
            );
            assert_eq!(
                moved,
                staff_tv.trim_end_matches('\n'),
                "ops.css drifted from 9.1"
            );
        }
        assert!(ours.starts_with("/* Pesan Mandiri tokens. Tier 1: raw values"));
        assert!(moved.starts_with("/* Tier 2: roles, dark") && moved.contains(".surface-staff,"));
        assert!(!ours.contains("[data-theme=\"dark\"]") && !ours.contains(".surface-display"));
        // The additions never give a 9.1 name a new global value.
        let additions = &TOKENS_CSS[TOKENS_CSS.find(marker).unwrap()..];
        for line in additions
            .lines()
            .map(str::trim)
            .filter(|l| l.starts_with("--"))
        {
            let name = &line[..line.find(':').unwrap() + 1];
            assert!(
                !ours.contains(&format!("{name} ")) && !ours.contains(&format!("{name}\n")),
                "additions redefine {name}"
            );
        }
    }

    #[test]
    fn tokens_css_declares_every_design_color() {
        for (token, hex) in DESIGN_COLORS.iter().chain(PROPOSED_COLORS.iter()) {
            assert_eq!(
                css_value(&format!("pm-{token}")).as_deref(),
                Some(*hex),
                "{token}"
            );
        }
    }

    #[test]
    fn table_equals_design_md_front_matter() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/DESIGN.md");
        let Ok(doc) = std::fs::read_to_string(path) else {
            // The crate can be built outside the repository; the table above is the copy.
            assert_eq!(DESIGN_COLORS.len(), 39);
            return;
        };
        let front = doc.split("---").nth(1).unwrap();
        let colors = front.split("typography:").next().unwrap();
        let parsed: Vec<(String, String)> = colors
            .lines()
            .filter_map(|l| {
                let (k, v) = l.trim().split_once(':')?;
                let v = v.trim().trim_matches('"');
                v.starts_with('#')
                    .then(|| (k.trim().to_owned(), v.to_owned()))
            })
            .collect();
        assert_eq!(parsed.len(), DESIGN_COLORS.len(), "DESIGN.md color count");
        for ((pk, pv), (tk, tv)) in parsed.iter().zip(DESIGN_COLORS.iter()) {
            assert_eq!((pk.as_str(), pv.as_str()), (*tk, *tv));
        }
    }

    #[test]
    fn type_spacing_radius_and_motion_follow_design_md() {
        let rem_px = |name: &str| {
            let v = css_value(name).unwrap();
            if let Some(px) = v.strip_suffix("px") {
                return px.parse::<i64>().unwrap();
            }
            let rem: f64 = v.trim_end_matches("rem").parse().unwrap();
            (rem * 16.0).round() as i64
        };
        for (name, px) in [
            ("fs-display", 28),
            ("fs-heading-lg", 22),
            ("fs-heading-md", 18),
            ("fs-body", 16),
            ("fs-ui-label", 14),
            ("fs-caption", 13),
            ("fs-tv-queue-number", 72),
        ] {
            assert_eq!(rem_px(name), px, "{name}");
        }
        for (name, value) in [
            ("lh-display", "1.2"),
            ("fw-display", "700"),
            ("ls-display", "-0.02em"),
            ("lh-heading-lg", "1.25"),
            ("ls-heading-lg", "-0.015em"),
            ("lh-heading-md", "1.3"),
            ("ls-heading-md", "-0.01em"),
            ("lh-body", "1.5"),
            ("fw-body", "400"),
            ("fw-ui-label", "600"),
            ("fw-caption", "500"),
            ("lh-tv-queue-number", "1.05"),
            ("fw-tv-queue-number", "800"),
            ("space-2xs", "2px"),
            ("space-xs", "4px"),
            ("space-sm", "8px"),
            ("space-md", "12px"),
            ("space-lg", "16px"),
            ("space-xl", "24px"),
            ("space-2xl", "32px"),
            ("space-3xl", "48px"),
            ("radius-sm", "6px"),
            ("radius-md", "8px"),
            ("radius-lg", "12px"),
            ("radius-xl", "16px"),
            ("radius-pill", "9999px"),
            ("ease-standard", "cubic-bezier(0.2, 0.8, 0.2, 1)"),
            ("motion-fast", "150ms"),
            ("motion-slow", "220ms"),
            ("motion-highlight", "250ms"),
            ("shadow-1", "0 -2px 10px rgba(16, 24, 40, 0.08)"),
            ("shadow-2", "0 12px 32px rgba(16, 24, 40, 0.18)"),
            ("scrim", "rgba(16, 24, 40, 0.56)"),
            ("target-primary", "48px"),
            ("target-min", "44px"),
        ] {
            assert_eq!(css_value(name).as_deref(), Some(value), "{name}");
        }
        assert!(TOKENS_CSS.contains("\"DM Sans\"") && TOKENS_CSS.contains("\"Inter\""));
    }

    /// Text pairs (>= 4.5:1) and non-text pairs (>= 3:1) the components use, per theme.
    #[test]
    fn main_pairs_meet_wcag_aa() {
        let c = |t: &str| color(t).unwrap();
        let text_pairs = [
            // light operational
            ("platform-ink", "platform-bg"),
            ("platform-ink", "platform-surface"),
            ("platform-muted", "platform-surface"),
            ("platform-muted", "platform-bg"),
            ("platform-secondary", "platform-surface"),
            ("platform-secondary", "platform-bg"),
            ("platform-surface", "platform-primary"),
            ("semantic-success-ink", "semantic-success-bg"),
            ("semantic-warning-ink", "semantic-warning-bg"),
            ("semantic-danger-ink", "semantic-danger-bg"),
            ("semantic-info-ink", "semantic-info-bg"),
            ("semantic-danger-ink", "platform-surface"),
            ("semantic-warning-strong", "platform-surface"),
            ("platform-surface", "semantic-success"),
            ("platform-surface", "semantic-danger"),
            ("platform-surface", "semantic-danger-strong"),
            ("platform-surface", "semantic-info"),
            // storefront
            ("store-default-ink", "store-default-bg"),
            ("store-default-ink", "store-default-canvas"),
            ("store-default-ink", "store-default-surface"),
            ("store-default-muted", "store-default-canvas"),
            ("store-default-muted", "store-default-surface"),
            ("store-default-surface", "store-default-action"),
            ("store-default-action", "store-default-surface"),
            ("store-default-action", "store-default-canvas"),
            ("store-default-action", "store-default-bg"),
            ("store-default-ink", "store-default-accent-soft"),
            ("semantic-danger-ink", "store-default-canvas"),
            ("semantic-success-ink", "store-default-surface"),
            // 9.1 light --color-semantic-danger-text is the danger red itself
            ("semantic-danger", "platform-surface"),
            ("semantic-danger", "platform-bg"),
            ("semantic-danger", "semantic-danger-bg"),
            ("semantic-danger", "store-default-canvas"),
            ("semantic-danger", "store-default-bg"),
            // dark operational and TV
            ("platform-dark-ink", "platform-dark-bg"),
            ("platform-dark-ink", "platform-dark-surface"),
            ("platform-dark-ink", "platform-dark-surface-raised"),
            ("platform-dark-muted", "platform-dark-surface"),
            ("platform-dark-muted", "platform-dark-bg"),
            ("platform-ink", "platform-dark-primary"),
            ("platform-dark-primary", "platform-dark-surface"),
            ("platform-dark-bg", "semantic-success-bright"),
            ("platform-dark-bg", "semantic-warning-tv"),
            ("platform-dark-bg", "platform-dark-focus"),
            ("platform-surface", "semantic-success-dark"),
            ("semantic-success-bright", "platform-dark-surface"),
            ("semantic-warning-tv", "platform-dark-surface"),
            ("semantic-danger-bright", "platform-dark-surface"),
            ("platform-dark-bg", "platform-dark-ink"),
        ];
        for (fg, bg) in text_pairs {
            let r = contrast_ratio(c(fg), c(bg)).unwrap();
            assert!(r >= 4.5, "{fg} on {bg}: {r:.2}");
        }
        let non_text = [
            ("platform-border-control", "platform-surface"),
            ("platform-primary", "platform-bg"),
            ("store-default-border-control", "store-default-surface"),
            ("store-default-border-control", "store-default-canvas"),
            ("store-default-action", "store-default-canvas"),
            ("platform-dark-border-control", "platform-dark-surface"),
            ("platform-dark-border-control", "platform-dark-bg"),
            (
                "platform-dark-border-control-raised",
                "platform-dark-surface-raised",
            ),
            ("platform-dark-focus", "platform-dark-surface"),
            ("semantic-warning-tv", "platform-dark-bg"),
            ("semantic-success-bright", "platform-dark-bg"),
            ("semantic-success", "platform-surface"),
            ("semantic-warning-strong", "platform-bg"),
            ("platform-secondary", "platform-bg"),
            ("chart-series-1", "platform-surface"),
            ("chart-cash", "platform-surface"),
            ("chart-qris", "platform-surface"),
            ("chart-series-1-dark", "platform-dark-surface"),
            ("chart-cash-dark", "platform-dark-surface"),
            ("chart-qris-dark", "platform-dark-surface"),
        ];
        for (fg, bg) in non_text {
            let r = contrast_ratio(c(fg), c(bg)).unwrap();
            assert!(r >= 3.0, "{fg} against {bg}: {r:.2}");
        }
    }
}
