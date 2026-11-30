//! Whole-rupiah money helpers (BUILD_SPEC 3.6): formatting, rates and their labels, and the
//! admin price and percent parsers (server and JS identical, 03 S5.7).

/// `19000` -> `Rp19.000`, `-5000` -> `-Rp5.000`.
pub fn format_rupiah(amount: i64) -> String {
    let digits = amount.unsigned_abs().to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(ch);
    }
    if amount < 0 {
        format!("-Rp{grouped}")
    } else {
        format!("Rp{grouped}")
    }
}

/// Applies a basis-point rate with half-up rounding to whole rupiah. `None` on overflow.
pub fn apply_rate_bp(base: i64, rate_bp: i64) -> Option<i64> {
    base.checked_mul(rate_bp)?
        .checked_add(5_000)?
        .checked_div(10_000)
}

/// `1000` -> `10%`, `250` -> `2,5%`, `1025` -> `10,25%` (Indonesian decimal comma, 3.6).
pub fn rate_label_percent(rate_bp: i64) -> String {
    let sign = if rate_bp < 0 { "-" } else { "" };
    let bp = rate_bp.unsigned_abs();
    let (whole, frac) = (bp / 100, bp % 100);
    if frac == 0 {
        format!("{sign}{whole}%")
    } else if frac.is_multiple_of(10) {
        format!("{sign}{whole},{}%", frac / 10)
    } else {
        format!("{sign}{whole},{frac:02}%")
    }
}

/// Tax line label (3.6, `RateLine.label`): `tax_label(1000) == "Pajak (10%)"`. The row exists
/// only when the rate is above 0.
pub fn tax_label(rate_bp: i64) -> String {
    format!("Pajak ({})", rate_label_percent(rate_bp))
}

/// Service charge line label: `service_label(500) == "Biaya layanan (5%)"`.
pub fn service_label(rate_bp: i64) -> String {
    format!("Biaya layanan ({})", rate_label_percent(rate_bp))
}

/// Why an admin price or percent field was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PriceParseError {
    /// Nothing to parse.
    #[error("empty")]
    Empty,
    /// Not a number in a supported notation (letters, a decimal comma without `rb`, ...).
    #[error("not a number")]
    Invalid,
    /// Outside 0 to Rp10.000.000 (prices) or 0 to 25% (rates).
    #[error("out of range")]
    OutOfRange,
}

/// Highest admin price (DDL `menu_items.price`).
pub const MAX_PRICE_INPUT: i64 = 10_000_000;

/// Admin price fields (3.6, 03 S5.7): removes `Rp`, spaces and dots; a comma followed by exactly
/// three digits is a thousands separator and any other comma is a decimal (refused); a suffix
/// `rb`, `ribu` or `k` (any case) multiplies by 1.000 and then allows one decimal comma
/// (`15,5rb` is 15.500). Result 0 to 10.000.000.
pub fn parse_rupiah_input(raw: &str) -> Result<i64, PriceParseError> {
    let lower = raw.trim().to_lowercase();
    let without_rp = lower.strip_prefix("rp").unwrap_or(&lower);
    let compact: String = without_rp
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '.')
        .collect();
    if compact.is_empty() {
        return Err(PriceParseError::Empty);
    }
    let (body, thousands) = if let Some(b) = compact.strip_suffix("ribu") {
        (b, true)
    } else if let Some(b) = compact.strip_suffix("rb") {
        (b, true)
    } else if let Some(b) = compact.strip_suffix('k') {
        (b, true)
    } else {
        (compact.as_str(), false)
    };
    let value = if thousands {
        // whole part and at most one decimal comma with 1 to 3 digits (whole rupiah result)
        let (whole, frac) = match body.split_once(',') {
            Some((w, f)) => (w, f),
            None => (body, ""),
        };
        if whole.is_empty()
            || !whole.bytes().all(|b| b.is_ascii_digit())
            || frac.len() > 3
            || !frac.bytes().all(|b| b.is_ascii_digit())
            || (body.contains(',') && frac.is_empty())
        {
            return Err(PriceParseError::Invalid);
        }
        let whole: i64 = digits(whole)?;
        let frac_value: i64 = if frac.is_empty() {
            0
        } else {
            let scale = 10_i64.pow(u32::try_from(3 - frac.len()).unwrap_or(0));
            digits(frac)?
                .checked_mul(scale)
                .ok_or(PriceParseError::OutOfRange)?
        };
        whole
            .checked_mul(1_000)
            .and_then(|v| v.checked_add(frac_value))
            .ok_or(PriceParseError::OutOfRange)?
    } else {
        // every comma must be a thousands separator: followed by exactly three digits
        let mut groups = body.split(',');
        let first = groups.next().unwrap_or("");
        if first.is_empty() || !first.bytes().all(|b| b.is_ascii_digit()) {
            return Err(PriceParseError::Invalid);
        }
        let mut all = first.to_owned();
        for g in groups {
            if g.len() != 3 || !g.bytes().all(|b| b.is_ascii_digit()) {
                return Err(PriceParseError::Invalid);
            }
            all.push_str(g);
        }
        digits(&all)?
    };
    if (0..=MAX_PRICE_INPUT).contains(&value) {
        Ok(value)
    } else {
        Err(PriceParseError::OutOfRange)
    }
}

fn digits(s: &str) -> Result<i64, PriceParseError> {
    if s.len() > 12 {
        return Err(PriceParseError::OutOfRange);
    }
    s.parse::<i64>().map_err(|_| PriceParseError::Invalid)
}

/// Admin tax and service rate fields (3.6): `10`, `2,5`, `2.5`, `10,25` (an optional trailing
/// `%`), at most 2 decimals, 0 to 25 percent; returns basis points (`2,5` is 250).
pub fn parse_percent_bp(raw: &str) -> Result<i64, PriceParseError> {
    let trimmed = raw.trim();
    let trimmed = trimmed.strip_suffix('%').unwrap_or(trimmed).trim();
    if trimmed.is_empty() {
        return Err(PriceParseError::Empty);
    }
    let normalized = trimmed.replace(',', ".");
    let (whole, frac) = match normalized.split_once('.') {
        Some((w, f)) => (w, f),
        None => (normalized.as_str(), ""),
    };
    if whole.is_empty()
        || whole.len() > 2
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || frac.len() > 2
        || !frac.bytes().all(|b| b.is_ascii_digit())
        || (normalized.contains('.') && frac.is_empty())
    {
        return Err(PriceParseError::Invalid);
    }
    let whole = digits(whole)?;
    let frac_bp = if frac.is_empty() {
        0
    } else if frac.len() == 1 {
        digits(frac)? * 10
    } else {
        digits(frac)?
    };
    let bp = whole * 100 + frac_bp;
    if (0..=2_500).contains(&bp) {
        Ok(bp)
    } else {
        Err(PriceParseError::OutOfRange)
    }
}

/// Sum with overflow detection (06 SEC-09): `None` instead of wrapping.
pub fn checked_sum(values: impl IntoIterator<Item = i64>) -> Option<i64> {
    values.into_iter().try_fold(0_i64, i64::checked_add)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rupiah() {
        assert_eq!(format_rupiah(0), "Rp0");
        assert_eq!(format_rupiah(500), "Rp500");
        assert_eq!(format_rupiah(19_000), "Rp19.000");
        assert_eq!(format_rupiah(1_234_567), "Rp1.234.567");
        assert_eq!(format_rupiah(-5_000), "-Rp5.000");
    }

    #[test]
    fn rates() {
        // 3.6 vectors
        assert_eq!(apply_rate_bp(12_345, 1_000), Some(1_235));
        assert_eq!(apply_rate_bp(50_000, 1_000), Some(5_000));
        assert_eq!(apply_rate_bp(50_000, 250), Some(1_250));
        assert_eq!(apply_rate_bp(19_000, 1_000), Some(1_900));
        assert_eq!(apply_rate_bp(10_000, 0), Some(0));
        assert_eq!(format_rupiah(15_000), "Rp15.000");
        assert_eq!(format_rupiah(1_250_000), "Rp1.250.000");
    }

    #[test]
    fn rate_labels_and_overflow() {
        assert_eq!(rate_label_percent(1_000), "10%");
        assert_eq!(rate_label_percent(250), "2,5%");
        assert_eq!(rate_label_percent(1_025), "10,25%");
        assert_eq!(tax_label(1_000), "Pajak (10%)");
        assert_eq!(service_label(500), "Biaya layanan (5%)");
        assert_eq!(tax_label(205), "Pajak (2,05%)");
        assert_eq!(rate_label_percent(0), "0%");
        assert_eq!(apply_rate_bp(i64::MAX, 1_000), None);
        assert_eq!(apply_rate_bp(5, 1_000), Some(1), "half-up: 0.5 rounds to 1");
        assert_eq!(apply_rate_bp(4, 1_000), Some(0));
        assert_eq!(checked_sum([1, 2, 3]), Some(6));
        assert_eq!(checked_sum([i64::MAX, 1]), None);
    }

    #[test]
    fn price_input_vectors() {
        for ok in [
            "15000",
            "15.000",
            "Rp 15.000",
            "15rb",
            "15 ribu",
            "15k",
            "15,000",
            "RP15.000",
            "15RB",
        ] {
            assert_eq!(parse_rupiah_input(ok), Ok(15_000), "{ok}");
        }
        assert_eq!(parse_rupiah_input("15,5rb"), Ok(15_500));
        assert_eq!(parse_rupiah_input("0"), Ok(0));
        assert_eq!(parse_rupiah_input("10.000.000"), Ok(10_000_000));
        assert_eq!(parse_rupiah_input("1,250,000"), Ok(1_250_000));
        for bad in [
            "15,5", "1,25", "abc", "", "  ", "10000001", "-5000", "15,5,5rb", "rb",
        ] {
            assert!(parse_rupiah_input(bad).is_err(), "{bad}");
        }
        assert_eq!(parse_rupiah_input(""), Err(PriceParseError::Empty));
        assert_eq!(
            parse_rupiah_input("10000001"),
            Err(PriceParseError::OutOfRange)
        );
    }

    #[test]
    fn percent_input_vectors() {
        assert_eq!(parse_percent_bp("2,5"), Ok(250));
        assert_eq!(parse_percent_bp("2.5"), Ok(250));
        assert_eq!(parse_percent_bp("10"), Ok(1_000));
        assert_eq!(parse_percent_bp("10,25"), Ok(1_025));
        assert_eq!(parse_percent_bp("25"), Ok(2_500));
        assert_eq!(parse_percent_bp("0"), Ok(0));
        assert_eq!(parse_percent_bp("5%"), Ok(500));
        for bad in ["30", "2,555", "", "abc", "2,", "-1", "25,01"] {
            assert!(parse_percent_bp(bad).is_err(), "{bad}");
        }
    }
}
