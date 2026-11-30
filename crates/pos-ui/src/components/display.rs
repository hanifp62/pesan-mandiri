//! Time and progress displays: countdown, progress steps, QR figure and the data table frame.

use maud::{Markup, html};

use crate::format::mmss;
use crate::icons::{Icon, IconSize, IconWeight, icon_with};

/// A payment countdown (`mm:ss`, tabular) for a deadline (BUILD_SPEC 9.3): label, warning state
/// from 2 minutes, expired state at 0. `ui.js` ticks it once per second against the server
/// clock, never reading the device clock alone; the digits are `aria-hidden` and screen readers
/// get one sentence at 5, 2 and 1 minutes (02 C4) through `#sr-status`.
pub fn countdown(id: &str, expires_at: i64, server_now: i64, label: &str) -> Markup {
    let remaining = expires_at.saturating_sub(server_now);
    let class = if remaining <= 0 {
        "countdown is-expired"
    } else if remaining <= 120_000 {
        "countdown is-warning"
    } else {
        "countdown"
    };
    let minutes = remaining.max(0).div_euclid(60_000);
    let spoken = if remaining <= 0 {
        "Waktu sudah habis.".to_owned()
    } else if minutes == 0 {
        "Sisa waktu kurang dari 1 menit.".to_owned()
    } else {
        format!("Sisa waktu sekitar {minutes} menit.")
    };
    html! {
        p class=(class) id=(id) data-countdown data-expires-at=(expires_at) data-server-now=(server_now) {
            (icon_with(Icon::Timer, IconWeight::Regular, IconSize::Sm, None))
            span class="countdown-label" { (label) }
            span class="countdown-value num" aria-hidden="true" data-countdown-value { (mmss(remaining)) }
            span class="sr-only" data-countdown-spoken { (spoken) }
        }
    }
}

/// An inline SVG QR code (`qr::qr_svg`, used for bill codes) on pure white; the figure is an
/// image named by `label`, which also shows as its caption.
pub fn qr_svg_figure(svg: Markup, label: &str) -> Markup {
    html! {
        figure class="qr-figure" role="img" aria-label=(label) {
            div class="qr-figure-code" { (svg) }
            figcaption aria-hidden="true" { (label) }
        }
    }
}

/// A same-origin QR image (`/pesanan/{token}/qris.png`, at least 768 px, D-34) on pure white,
/// with alt text and an optional caption (BUILD_SPEC 9.3). A real image lets phones "save
/// image" on long-press (02 C4). The image is 256 CSS px (10.1 C4) while the figure's container
/// is at least 258 px wide: the white padding shrinks from 12 px to 0 between 282 and 258 px, and
/// below 258 px the image shrinks instead of scrolling the page. At 320 px the customer column is
/// 288 px, so a wrapper around the figure may add at most 15 px of padding plus border per side.
pub fn qr_figure(src: &str, alt: &str, caption: Option<&str>) -> Markup {
    html! {
        figure class="qr-figure qr-figure-image" {
            div class="qr-figure-code" { img src=(src) alt=(alt) width="256" height="256" decoding="async"; }
            @if let Some(text) = caption { figcaption { (text) } }
        }
    }
}

/// State of one progress step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StepState {
    /// Finished (check mark, success color).
    Done,
    /// Where the order is now (`aria-current="step"`).
    Current,
    /// Not reached yet.
    Upcoming,
}

/// One step of [`progress_steps`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProgressStep<'a> {
    /// "Lunas", "Disiapkan", "Siap Diambil", "Selesai".
    pub label: &'a str,
    /// Clock time `HH.MM` when the step happened.
    pub time: Option<&'a str>,
    /// State.
    pub state: StepState,
}

/// Vertical `<ol>` of steps with times (02 C6; vertical so four labels never wrap at 320 px).
/// Zeigarnik and goal gradient: every step shows, done ones keep their time.
pub fn progress_steps(steps: &[ProgressStep<'_>]) -> Markup {
    html! {
        ol class="steps" data-steps {
            @for step in steps {
                @let class = match step.state {
                    StepState::Done => "step is-done",
                    StepState::Current => "step is-current",
                    StepState::Upcoming => "step is-upcoming",
                };
                li class=(class) aria-current=[(step.state == StepState::Current).then_some("step")] {
                    span class="step-marker" aria-hidden="true" {
                        @if step.state == StepState::Done {
                            (icon_with(Icon::Check, IconWeight::Bold, IconSize::Xs, None))
                        }
                    }
                    span class="step-label" {
                        (step.label)
                        @if step.state == StepState::Done { span class="sr-only" { ", selesai" } }
                    }
                    @if let Some(t) = step.time { time class="step-time" { (t) } }
                }
            }
        }
    }
}

/// A scrollable, keyboard-focusable frame around a `<table class="table">` (03 2.3 DataTable;
/// WCAG 2.1.1 for the horizontal scroll at narrow widths). `head` holds the `<tr>` of `<th
/// scope="col">` cells; numeric cells use `class="num"`.
pub fn table_frame(caption: &str, head: Markup, body: Markup) -> Markup {
    html! {
        div class="table-wrap" role="region" aria-label=(caption) tabindex="0" {
            table class="table" {
                caption { (caption) }
                thead { (head) }
                tbody { (body) }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::copy;

    #[test]
    fn countdown_states() {
        let normal = countdown(
            "countdown",
            1_000_000 + 14 * 60_000 + 32_000,
            1_000_000,
            copy::TIME_LEFT,
        )
        .into_string();
        assert!(normal.contains(">14:32<") && normal.contains(r#"class="countdown""#));
        assert!(normal.contains(r#"aria-hidden="true" data-countdown-value"#));
        assert!(normal.contains("Sisa waktu sekitar 14 menit."));
        let warn = countdown("countdown", 1_050_000, 1_000_000, copy::TIME_LEFT).into_string();
        assert!(warn.contains("is-warning") && warn.contains("kurang dari 1 menit"));
        let done = countdown("countdown", 1_000_000, 1_000_000, copy::TIME_LEFT).into_string();
        assert!(done.contains("is-expired") && done.contains(">00:00<"));
    }

    #[test]
    fn steps_and_figures() {
        let s = progress_steps(&[
            ProgressStep {
                label: "Lunas",
                time: Some("12.41"),
                state: StepState::Done,
            },
            ProgressStep {
                label: "Disiapkan",
                time: None,
                state: StepState::Current,
            },
            ProgressStep {
                label: "Siap Diambil",
                time: None,
                state: StepState::Upcoming,
            },
        ])
        .into_string();
        assert!(s.starts_with("<ol class=\"steps\""));
        assert_eq!(s.matches(r#"aria-current="step""#).count(), 1);
        assert!(s.contains(">12.41<"));
        let q = qr_svg_figure(html! { svg {} }, "QR kode tagihan K7P-4Q2").into_string();
        assert!(q.contains(r#"role="img" aria-label="QR kode tagihan K7P-4Q2""#));
        let img = qr_figure(
            "/pesanan/x/qris.png",
            "Kode QRIS untuk membayar Rp19.000",
            None,
        )
        .into_string();
        assert!(img.contains(r#"alt="Kode QRIS untuk membayar Rp19.000""#));
        // Only the QRIS image gets the padding that gives way before the 256 px code (10.1 C4).
        assert!(img.starts_with(r#"<figure class="qr-figure qr-figure-image">"#));
        assert!(img.contains(r#"width="256" height="256""#));
        assert!(!q.contains("qr-figure-image"));
        let t = table_frame(
            "Penjualan per jam",
            html! { tr { th scope="col" { "Jam" } } },
            html! {},
        )
        .into_string();
        assert!(t.contains(r#"role="region" aria-label="Penjualan per jam" tabindex="0""#));
        assert!(t.contains("<caption>Penjualan per jam</caption>"));
    }
}
