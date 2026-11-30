//! Display formats shared by every surface (BUILD_SPEC 0.3 and 9.7, 02 0.2, 03 0.3): `rupiah`,
//! `percent_label`, `hhmm`, `long_date`, `display_bill_code` and the admin input parsers come
//! from pos-core (3.5 to 3.7), so every crate formats and parses exactly as the server does;
//! `mmss`, `spell_code` and `code_keep` are pos-ui display helpers.
//!
//! Money `Rp15.000` (no space, dot thousands, no decimals), clock `13.05` (Indonesian dot),
//! durations `14:32` (colon, tabular), dates `Jumat, 27 November 2026`. The JavaScript twin is
//! `assets/js/format.js`; both are tested against `assets/js/test-vectors.json`.

use maud::{Markup, html};

/// `19000` -> `Rp19.000`; `-5000` -> `-Rp5.000` (re-exported from `pos_core::money`).
pub use pos_core::money::format_rupiah as rupiah;

/// Rate label from basis points (3.6): `1000` -> `10%`, `250` -> `2,5%`, `1025` -> `10,25%`
/// (re-exported from `pos_core::money::rate_label_percent`; `format.js percentLabel` follows the
/// same vectors).
pub use pos_core::money::rate_label_percent as percent_label;

/// Admin price and rate fields (3.6, 03 S5.7), re-exported from `pos_core::money` so the form
/// preview ("Dibaca sebagai ...") and the server read a typed value identically:
/// `parse_rupiah_input("15,5rb") == Ok(15_500)`, `parse_percent_bp("2,5") == Ok(250)`; a refused
/// value is a [`PriceParseError`]. `format.js parseRupiahInput` and `parsePercentInput` follow the
/// same rules and the same `test-vectors.json`.
pub use pos_core::money::{PriceParseError, parse_percent_bp, parse_rupiah_input};

/// Outlet-local clock time `HH.MM` for a Unix millisecond timestamp; `--.--` when the value is
/// out of range (never panics, never shows a wrong time).
pub fn hhmm(ms: i64, utc_offset_minutes: i32) -> String {
    pos_core::time::local_hhmm(ms, utc_offset_minutes).unwrap_or_else(|_| "--.--".to_owned())
}

/// Long Indonesian date, for example `Jumat, 27 November 2026`; empty when out of range.
pub fn long_date(ms: i64, utc_offset_minutes: i32) -> String {
    pos_core::time::long_date_id(ms, utc_offset_minutes).unwrap_or_default()
}

/// Remaining or elapsed time as `mm:ss` (`14:32`); minutes keep growing past 59 (`75:00`).
/// Negative input is shown as `00:00`.
pub fn mmss(ms: i64) -> String {
    let total = ms.max(0) / 1000;
    format!("{:02}:{:02}", total / 60, total % 60)
}

/// A code spelled out for screen readers: `K7P-4Q2` -> `K 7 P 4 Q 2` (02 C5 `c5.code_aria`).
pub fn spell_code(code: &str) -> String {
    let mut out = String::with_capacity(code.len() * 2);
    for ch in code.chars().filter(char::is_ascii_alphanumeric) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push(ch.to_ascii_uppercase());
    }
    out
}

/// Display form of a 6-character bill code: `K7P4Q2` -> `K7P-4Q2` (re-exported).
pub use pos_core::codes::display_bill_code;

/// `text` as escaped markup in which every queue code (`A-023`, `Q-1024`) and every displayed
/// bill code (`TSA-WVY`, `K7P-4Q2`) sits in `<span class="code-keep">`, which `base.css` keeps on
/// one line, so a code read aloud never breaks at its hyphen (BUILD_SPEC 0.3, DESIGN 7.8). The
/// rest of the text stays plain; nothing in `text` is ever read as markup.
///
/// A code is a match of `\b([A-Z]-\d{2,4}|[A-Z0-9]{3}-[A-Z0-9]{3})\b`, leftmost first, with
/// JavaScript's word boundary (ASCII letters, digits and `_` are word characters): exactly the
/// split `toast.js` makes of a toast, checked against the shared `code_keep` vectors of
/// `assets/js/test-vectors.json`. `components::banner` renders its title and body through it.
pub fn code_keep(text: &str) -> Markup {
    let mut runs: Vec<(&str, bool)> = Vec::new();
    let mut last = 0;
    for (start, end) in code_ranges(text) {
        if start > last {
            runs.push((&text[last..start], false));
        }
        runs.push((&text[start..end], true));
        last = end;
    }
    if last < text.len() {
        runs.push((&text[last..], false));
    }
    html! {
        @for (run, is_code) in runs {
            @if is_code { span class="code-keep" { (run) } } @else { (run) }
        }
    }
}

/// Byte ranges of the codes [`code_keep`] wraps. Every code is ASCII, so each range starts and
/// ends on a character boundary of `text`.
fn code_ranges(text: &str) -> Vec<(usize, usize)> {
    let b = text.as_bytes();
    let word = |i: usize| {
        b.get(i)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
    };
    let code_char = |i: usize| {
        b.get(i)
            .is_some_and(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let mut end = None;
        if i == 0 || !word(i - 1) {
            if b[i].is_ascii_uppercase() && b.get(i + 1) == Some(&b'-') {
                // queue code: a letter, the hyphen, then 2 to 4 digits (the longest that ends
                // on a word boundary, as the regex backtracks)
                let digits = b[i + 2..]
                    .iter()
                    .take(4)
                    .take_while(|c| c.is_ascii_digit())
                    .count();
                end = (2..=digits).rev().map(|n| i + 2 + n).find(|&e| !word(e));
            } else if (i..i + 3).all(code_char)
                && b.get(i + 3) == Some(&b'-')
                && (i + 4..i + 7).all(code_char)
                && !word(i + 7)
            {
                // displayed bill code: three letters or digits, the hyphen, three more
                end = Some(i + 7);
            }
        }
        match end {
            Some(e) => {
                out.push((i, e));
                i = e;
            }
            None => i += 1,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_and_rates_follow_the_shared_vectors() {
        let vectors: serde_json::Value =
            serde_json::from_str(include_str!("../assets/js/test-vectors.json")).unwrap();
        for case in vectors["rupiah"].as_array().unwrap() {
            let n = case[0].as_i64().unwrap();
            assert_eq!(rupiah(n), case[1].as_str().unwrap(), "rupiah({n})");
        }
        for case in vectors["percent"].as_array().unwrap() {
            let bp = case[0].as_i64().unwrap();
            assert_eq!(
                percent_label(bp),
                case[1].as_str().unwrap(),
                "percent({bp})"
            );
        }
        for case in vectors["mmss"].as_array().unwrap() {
            let ms = case[0].as_i64().unwrap();
            assert_eq!(mmss(ms), case[1].as_str().unwrap(), "mmss({ms})");
        }
        for case in vectors["hhmm"].as_array().unwrap() {
            let ms = case[0].as_i64().unwrap();
            let offset = i32::try_from(case[1].as_i64().unwrap()).unwrap();
            assert_eq!(hhmm(ms, offset), case[2].as_str().unwrap(), "hhmm({ms})");
        }
        for case in vectors["parse_rupiah"].as_array().unwrap() {
            let input = case[0].as_str().unwrap();
            assert_eq!(
                parse_rupiah_input(input).ok(),
                case[1].as_i64(),
                "parse({input:?})"
            );
        }
        for case in vectors["parse_percent"].as_array().unwrap() {
            let input = case[0].as_str().unwrap();
            assert_eq!(
                parse_percent_bp(input).ok(),
                case[1].as_i64(),
                "percent({input:?})"
            );
        }
        for case in vectors["spell_code"].as_array().unwrap() {
            let input = case[0].as_str().unwrap();
            assert_eq!(spell_code(input), case[1].as_str().unwrap());
        }
    }

    #[test]
    fn parsers_say_why_a_value_is_refused() {
        assert_eq!(parse_rupiah_input(""), Err(PriceParseError::Empty));
        assert_eq!(parse_rupiah_input("abc"), Err(PriceParseError::Invalid));
        assert_eq!(parse_rupiah_input("15,5"), Err(PriceParseError::Invalid));
        assert_eq!(
            parse_rupiah_input("10000001"),
            Err(PriceParseError::OutOfRange)
        );
        assert_eq!(parse_percent_bp("30"), Err(PriceParseError::OutOfRange));
        assert_eq!(parse_percent_bp("2,555"), Err(PriceParseError::Invalid));
        assert_eq!(percent_label(1025), "10,25%");
    }

    /// The shared `code_keep` vectors (the runs `toast.js` builds, tests-js/toast.test.mjs).
    #[test]
    fn codes_keep_their_hyphen_like_toast_js() {
        let vectors: serde_json::Value =
            serde_json::from_str(include_str!("../assets/js/test-vectors.json")).unwrap();
        let cases = vectors["code_keep"].as_array().unwrap();
        assert!(cases.len() >= 10);
        for case in cases {
            let text = case[0].as_str().unwrap();
            let mut expected = String::new();
            for run in case[1].as_array().unwrap() {
                match run {
                    serde_json::Value::String(plain) => {
                        expected.push_str(&html! { (plain) }.into_string())
                    }
                    code => expected.push_str(
                        &html! { span class="code-keep" { (code[0].as_str().unwrap()) } }
                            .into_string(),
                    ),
                }
            }
            assert_eq!(
                code_keep(text).into_string(),
                expected,
                "code_keep({text:?})"
            );
        }
    }

    #[test]
    fn code_keep_escapes_everything_else() {
        assert_eq!(
            code_keep(r#"<b>A-023</b> & "TSA-WVY""#).into_string(),
            r#"&lt;b&gt;<span class="code-keep">A-023</span>&lt;/b&gt; &amp; &quot;<span class="code-keep">TSA-WVY</span>&quot;"#
        );
        assert_eq!(code_keep("Tanpa kode.").into_string(), "Tanpa kode.");
    }

    #[test]
    fn codes_are_spelled_for_screen_readers() {
        assert_eq!(spell_code("K7P-4Q2"), "K 7 P 4 Q 2");
        assert_eq!(spell_code("a-023"), "A 0 2 3");
        assert_eq!(display_bill_code("K7P4Q2"), "K7P-4Q2");
        assert_eq!(long_date(1_795_714_200_000, 420), "Jumat, 27 November 2026");
        assert_eq!(hhmm(i64::MAX, 420), "--.--");
    }
}
