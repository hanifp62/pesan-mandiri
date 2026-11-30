//! Text normalization and field rules for user-entered text (BUILD_SPEC 3.8; 06 SEC-55,
//! SEC-08; proven as P3).
//!
//! [`normalize_line`]: Unicode NFC (`unicode-normalization`), drop every char with
//! `char::is_control()` (Cc) or general category `Format` (Cf, `unicode-properties`: bidi
//! overrides U+202A to U+202E, isolates U+2066 to U+2069, zero-width U+200B to U+200F, U+FEFF,
//! the soft hyphen), collapse runs of whitespace to one space, trim. An optional field that is
//! empty after normalization is stored as NULL.
//!
//! The field limits and their exact error copy are the [`FieldRule`] constants below (the 3.8
//! table); services validate with [`FieldRule::required`] and [`FieldRule::optional`].

use unicode_normalization::UnicodeNormalization;
use unicode_properties::{GeneralCategory, GeneralCategoryGroup, UnicodeGeneralCategory};

use crate::error::AppError;

/// `true` for Unicode general category Cf (format) characters.
pub fn is_format_char(c: char) -> bool {
    c.general_category() == GeneralCategory::Format
}

/// NFC, then drops Cc and Cf characters, collapses whitespace runs (line breaks are control
/// characters and Unicode spaces count as whitespace) to one ASCII space and trims.
pub fn normalize_line(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut pending_space = false;
    for c in raw.nfc() {
        if c.is_whitespace() {
            pending_space = !out.is_empty();
            continue;
        }
        if c.is_control() || is_format_char(c) {
            continue;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        out.push(c);
    }
    out
}

/// Number of Unicode scalar values after NFC (the unit of every length rule).
pub fn char_len(s: &str) -> usize {
    s.chars().count()
}

/// A nickname character: general category group Letter, Mark or Number, or one of space `.`
/// `,` `'` `-` (3.8).
pub fn is_nickname_char(c: char) -> bool {
    matches!(
        c.general_category_group(),
        GeneralCategoryGroup::Letter | GeneralCategoryGroup::Mark | GeneralCategoryGroup::Number
    ) || matches!(c, ' ' | '.' | ',' | '\'' | '-')
}

/// One row of the 3.8 field limits table: the length rule after [`normalize_line`] and the
/// exact field message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldRule {
    /// Minimum characters (0 for optional text that may be empty).
    pub min: usize,
    /// Maximum characters.
    pub max: usize,
    /// Field message when the value is empty (required fields) or shorter than `min`.
    pub empty_msg: &'static str,
    /// Field message when the value is longer than `max`.
    pub long_msg: &'static str,
}

impl FieldRule {
    /// Required text: normalized, `min..=max` characters (at least 1). `Err` is a
    /// VALIDATION_FAILED field error (`required`, `too_short` or `too_long`).
    pub fn required(&self, field: &str, raw: &str) -> Result<String, AppError> {
        let v = normalize_line(raw);
        if v.is_empty() {
            return Err(AppError::field(field, "required", self.empty_msg));
        }
        let len = char_len(&v);
        if len < self.min {
            return Err(AppError::field(field, "too_short", self.empty_msg));
        }
        if len > self.max {
            return Err(AppError::field(field, "too_long", self.long_msg));
        }
        Ok(v)
    }

    /// Optional text: normalized; empty becomes `None`; otherwise `min..=max` characters.
    pub fn optional(&self, field: &str, raw: Option<&str>) -> Result<Option<String>, AppError> {
        let Some(raw) = raw else { return Ok(None) };
        let v = normalize_line(raw);
        if v.is_empty() {
            return Ok(None);
        }
        let len = char_len(&v);
        if len < self.min {
            return Err(AppError::field(field, "too_short", self.empty_msg));
        }
        if len > self.max {
            return Err(AppError::field(field, "too_long", self.long_msg));
        }
        Ok(Some(v))
    }
}

/// `nickname`: 1..20 chars of [`is_nickname_char`].
pub const NICKNAME: FieldRule = FieldRule {
    min: 1,
    max: 20,
    empty_msg: NICKNAME_MSG,
    long_msg: NICKNAME_MSG,
};
const NICKNAME_MSG: &str = "Nama panggilan maksimal 20 karakter, berisi huruf, angka, spasi, titik, koma, tanda kutip, atau tanda hubung.";
/// Line `note`: 1..120 chars, single line (optional; empty is NULL).
pub const LINE_NOTE: FieldRule = FieldRule {
    min: 1,
    max: 120,
    empty_msg: "Catatan maksimal 120 karakter.",
    long_msg: "Catatan maksimal 120 karakter.",
};
/// Bill cancel reason (staff): 0..140 (optional).
pub const BILL_CANCEL_REASON: FieldRule = FieldRule {
    min: 0,
    max: 140,
    empty_msg: "Alasan maksimal 140 karakter.",
    long_msg: "Alasan maksimal 140 karakter.",
};
/// Void reason: 3..200.
pub const VOID_REASON: FieldRule = FieldRule {
    min: 3,
    max: 200,
    empty_msg: "Tulis alasan pembatalan, minimal 3 karakter.",
    long_msg: "Tulis alasan pembatalan, minimal 3 karakter.",
};
/// Menu item name: 1..60.
pub const MENU_ITEM_NAME: FieldRule = FieldRule {
    min: 1,
    max: 60,
    empty_msg: "Isi nama menu, contoh: Mie Goreng Pedas.",
    long_msg: "Nama menu maksimal 60 karakter.",
};
/// Item description: 0..140 (optional).
pub const ITEM_DESCRIPTION: FieldRule = FieldRule {
    min: 0,
    max: 140,
    empty_msg: "Deskripsi maksimal 140 karakter.",
    long_msg: "Deskripsi maksimal 140 karakter.",
};
/// Category name: 1..30.
pub const CATEGORY_NAME: FieldRule = FieldRule {
    min: 1,
    max: 30,
    empty_msg: "Isi nama kategori.",
    long_msg: "Nama kategori maksimal 30 karakter.",
};
/// Option group name: 1..30 (one 3.8 row with the option name).
pub const OPTION_GROUP_NAME: FieldRule = FieldRule {
    min: 1,
    max: 30,
    empty_msg: "Isi nama grup.",
    long_msg: "Nama pilihan maksimal 30 karakter.",
};
/// Option name: 1..30 (one 3.8 row with the option group name).
pub const OPTION_NAME: FieldRule = OPTION_GROUP_NAME;
/// Table label: 1..20.
pub const TABLE_LABEL: FieldRule = FieldRule {
    min: 1,
    max: 20,
    empty_msg: "Isi nama meja.",
    long_msg: "Nama meja maksimal 20 karakter.",
};
/// Staff display name: 1..40.
pub const STAFF_DISPLAY_NAME: FieldRule = FieldRule {
    min: 1,
    max: 40,
    empty_msg: "Isi nama staf.",
    long_msg: "Nama staf maksimal 40 karakter.",
};
/// Outlet name: 1..60.
pub const OUTLET_NAME: FieldRule = FieldRule {
    min: 1,
    max: 60,
    empty_msg: "Isi nama outlet.",
    long_msg: "Nama outlet maksimal 60 karakter.",
};
/// Outlet address: 0..200 (optional).
pub const OUTLET_ADDRESS: FieldRule = FieldRule {
    min: 0,
    max: 200,
    empty_msg: "Alamat maksimal 200 karakter.",
    long_msg: "Alamat maksimal 200 karakter.",
};
/// Pickup instruction: 1..160.
pub const PICKUP_INSTRUCTION: FieldRule = FieldRule {
    min: 1,
    max: 160,
    empty_msg: "Isi instruksi pengambilan.",
    long_msg: "Instruksi pengambilan maksimal 160 karakter.",
};
/// QRIS merchant name: 1..60 (optional; required before QRIS can be offered, 7.1).
pub const QRIS_MERCHANT_NAME: FieldRule = FieldRule {
    min: 1,
    max: 60,
    empty_msg: "Isi nama merchant QRIS.",
    long_msg: "Nama merchant QRIS maksimal 60 karakter.",
};
/// Privacy contact: 3..120 (optional).
pub const PRIVACY_CONTACT: FieldRule = FieldRule {
    min: 3,
    max: 120,
    empty_msg: "Kontak privasi minimal 3 karakter.",
    long_msg: "Kontak privasi maksimal 120 karakter.",
};

/// Staff code field message (3.8).
pub const STAFF_CODE_MSG: &str = "Kode staf hanya boleh huruf dan angka, 3 sampai 12 karakter.";
/// Brand color field message (3.8).
pub const BRAND_COLOR_MSG: &str = "Warna harus format heksadesimal, contoh #C2410C.";
/// Photo form field message: no file, a misnamed part or more than one file (5.5, 5.9).
pub const PHOTO_FIELD_MSG: &str = "Pilih satu foto JPG, PNG atau WebP. Foto belum disimpan.";
/// PIN format field message (3.8).
pub const PIN_FORMAT_MSG: &str = "PIN harus 6 angka.";
/// Weak PIN field message (3.8; the error itself is PIN_TOO_WEAK with its 5.8 text).
pub const PIN_WEAK_MSG: &str =
    "PIN terlalu mudah ditebak. Hindari angka sama semua atau berurutan seperti 123456.";

/// Required text: normalized, 1 to `max` characters. `Err` is a VALIDATION_FAILED field
/// error with `empty_msg` or `long_msg`.
pub fn required(
    field: &str,
    raw: &str,
    max: usize,
    empty_msg: &'static str,
    long_msg: &'static str,
) -> Result<String, AppError> {
    FieldRule {
        min: 1,
        max,
        empty_msg,
        long_msg,
    }
    .required(field, raw)
}

/// Optional text: normalized; empty becomes `None`; longer than `max` is a field error.
pub fn optional(
    field: &str,
    raw: Option<&str>,
    max: usize,
    long_msg: &'static str,
) -> Result<Option<String>, AppError> {
    FieldRule {
        min: 0,
        max,
        empty_msg: long_msg,
        long_msg,
    }
    .optional(field, raw)
}

/// The customer nickname rule (3.8): optional, 1 to 20 characters of [`is_nickname_char`]
/// after normalization.
pub fn nickname(raw: Option<&str>) -> Result<Option<String>, AppError> {
    let v = NICKNAME.optional("nickname", raw)?;
    match v {
        Some(name) if !name.chars().all(is_nickname_char) => {
            Err(AppError::field("nickname", "invalid", NICKNAME_MSG))
        }
        other => Ok(other),
    }
}

/// "Kode staf": trimmed, uppercased, 3 to 12 of `A-Z0-9`. `None` when the shape is wrong.
pub fn staff_code(raw: &str) -> Option<String> {
    let code = raw.trim().to_ascii_uppercase();
    let ok = (3..=12).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_alphanumeric());
    ok.then_some(code)
}

/// Brand color `#RRGGBB`, stored uppercase (06 SEC-55).
pub fn brand_color(raw: &str) -> Option<String> {
    let v = raw.trim();
    let ok = v.len() == 7 && v.starts_with('#') && v.bytes().skip(1).all(|b| b.is_ascii_hexdigit());
    ok.then(|| v.to_ascii_uppercase())
}

/// One CSV cell (06 SEC-65): quoted, inner quotes doubled; text starting with `=`, `+`, `-`,
/// `@`, tab or carriage return gets a leading `'`.
pub fn csv_text(value: &str) -> String {
    let guarded = match value.chars().next() {
        Some('=' | '+' | '-' | '@' | '\t' | '\r') => format!("'{value}"),
        _ => value.to_owned(),
    };
    format!("\"{}\"", guarded.replace('"', "\"\""))
}

/// A numeric CSV cell: quoted plain integer, never prefixed (negative amounts stay numbers).
pub fn csv_number(value: i64) -> String {
    format!("\"{value}\"")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorCode;

    #[test]
    fn p3_vectors() {
        // 0.5 P3: bidi override and zero-width space removed, decomposed e + acute composed
        assert_eq!(normalize_line("Bu\u{202e}di\u{200b}"), "Budi");
        let composed = normalize_line("Rene\u{301}");
        assert_eq!(composed, "Ren\u{e9}");
        assert_eq!(char_len(&composed), 4);
        assert_eq!(
            nickname(Some("Rene\u{301}")).unwrap().as_deref(),
            Some("René")
        );
        assert_eq!(
            nickname(Some("<b>x</b>")).unwrap_err().error_code(),
            ErrorCode::ValidationFailed
        );
    }

    #[test]
    fn strips_controls_bidi_and_zero_width() {
        assert_eq!(normalize_line("  Bu\u{202e}di\u{200b}  "), "Budi");
        assert_eq!(normalize_line("a\r\n\tb   c"), "a b c");
        assert_eq!(normalize_line("\u{feff}\u{00ad}x\u{2066}y\u{2069}"), "xy");
        assert_eq!(normalize_line("\u{202a}a\u{202c}\u{200f}b\u{2069}"), "ab");
        assert_eq!(normalize_line("\u{0007}"), "");
        assert_eq!(normalize_line("Nasi\u{00a0}Goreng"), "Nasi Goreng");
        assert_eq!(char_len("Ñandú"), 5);
        assert!(is_format_char('\u{200b}') && is_format_char('\u{feff}'));
        assert!(!is_format_char('a'));
    }

    #[test]
    fn nickname_rules() {
        assert_eq!(nickname(None).unwrap(), None);
        assert_eq!(nickname(Some("   ")).unwrap(), None);
        assert_eq!(
            nickname(Some(" Bu\u{202e}di ")).unwrap().as_deref(),
            Some("Budi")
        );
        assert_eq!(
            nickname(Some("O'Neil, Jr.")).unwrap().as_deref(),
            Some("O'Neil, Jr.")
        );
        assert_eq!(nickname(Some("José")).unwrap().as_deref(), Some("José"));
        // marks and numbers of other scripts are letters, marks or numbers too
        assert!(nickname(Some("\u{0905}\u{093f}\u{0967}")).is_ok());
        for bad in ["<b>x</b>", "a;b", "x@y", "\"q\"", "a\u{1f600}"] {
            assert_eq!(
                nickname(Some(bad)).unwrap_err().error_code(),
                ErrorCode::ValidationFailed,
                "{bad}"
            );
        }
        assert!(nickname(Some(&"a".repeat(21))).is_err());
        assert!(nickname(Some(&"a".repeat(20))).is_ok());
        let AppError::Validation(fields) = nickname(Some(&"a".repeat(21))).unwrap_err() else {
            panic!("field error expected");
        };
        assert_eq!(fields[0].message, NICKNAME_MSG);
    }

    #[test]
    fn field_rules_follow_the_3_8_table() {
        let cases: [(FieldRule, usize, usize, &str, &str); 9] = [
            (
                VOID_REASON,
                3,
                200,
                "Tulis alasan pembatalan, minimal 3 karakter.",
                "Tulis alasan pembatalan, minimal 3 karakter.",
            ),
            (
                MENU_ITEM_NAME,
                1,
                60,
                "Isi nama menu, contoh: Mie Goreng Pedas.",
                "Nama menu maksimal 60 karakter.",
            ),
            (
                CATEGORY_NAME,
                1,
                30,
                "Isi nama kategori.",
                "Nama kategori maksimal 30 karakter.",
            ),
            (
                OPTION_GROUP_NAME,
                1,
                30,
                "Isi nama grup.",
                "Nama pilihan maksimal 30 karakter.",
            ),
            (
                OPTION_NAME,
                1,
                30,
                "Isi nama grup.",
                "Nama pilihan maksimal 30 karakter.",
            ),
            (
                TABLE_LABEL,
                1,
                20,
                "Isi nama meja.",
                "Nama meja maksimal 20 karakter.",
            ),
            (
                STAFF_DISPLAY_NAME,
                1,
                40,
                "Isi nama staf.",
                "Nama staf maksimal 40 karakter.",
            ),
            (
                OUTLET_NAME,
                1,
                60,
                "Isi nama outlet.",
                "Nama outlet maksimal 60 karakter.",
            ),
            (
                PRIVACY_CONTACT,
                3,
                120,
                "Kontak privasi minimal 3 karakter.",
                "Kontak privasi maksimal 120 karakter.",
            ),
        ];
        for (rule, min, max, empty, long) in cases {
            assert_eq!((rule.min, rule.max), (min, max));
            assert_eq!((rule.empty_msg, rule.long_msg), (empty, long));
            assert!(rule.required("f", &"a".repeat(max)).is_ok());
            assert!(rule.required("f", &"a".repeat(max + 1)).is_err());
            if min > 1 {
                assert!(rule.required("f", &"a".repeat(min - 1)).is_err());
            }
        }
        assert_eq!(
            (ITEM_DESCRIPTION.max, ITEM_DESCRIPTION.long_msg),
            (140, "Deskripsi maksimal 140 karakter.")
        );
        assert_eq!(ITEM_DESCRIPTION.optional("d", Some(" ")).unwrap(), None);
        assert_eq!(
            (LINE_NOTE.max, LINE_NOTE.long_msg),
            (120, "Catatan maksimal 120 karakter.")
        );
        assert_eq!(
            (BILL_CANCEL_REASON.max, BILL_CANCEL_REASON.long_msg),
            (140, "Alasan maksimal 140 karakter.")
        );
        assert_eq!(
            (
                OUTLET_ADDRESS.max,
                PICKUP_INSTRUCTION.max,
                QRIS_MERCHANT_NAME.max
            ),
            (200, 160, 60)
        );
        assert_eq!(PIN_FORMAT_MSG, "PIN harus 6 angka.");
        for msg in [
            STAFF_CODE_MSG,
            BRAND_COLOR_MSG,
            PIN_FORMAT_MSG,
            PIN_WEAK_MSG,
        ] {
            assert!(msg.ends_with('.') && !msg.contains('\u{2014}') && !msg.contains('\u{2013}'));
        }
    }

    #[test]
    fn required_optional_and_codes() {
        assert!(required("name", " ", 10, "Isi nama.", "Terlalu panjang.").is_err());
        assert_eq!(
            required("name", " Teh  ", 10, "e", "l").unwrap(),
            "Teh".to_owned()
        );
        assert!(required("name", "abcdefghijk", 10, "e", "l").is_err());
        assert_eq!(optional("d", Some(""), 5, "l").unwrap(), None);
        assert!(optional("d", Some("abcdef"), 5, "l").is_err());
        assert_eq!(staff_code(" kasir2 ").as_deref(), Some("KASIR2"));
        assert_eq!(staff_code("ab"), None);
        assert_eq!(staff_code("KASIR-1"), None);
        assert_eq!(brand_color("#c2410c").as_deref(), Some("#C2410C"));
        assert_eq!(brand_color("red;background:url(x)"), None);
        assert_eq!(brand_color("#12345"), None);
    }

    #[test]
    fn csv_cells_are_formula_safe() {
        // 8.C vector: `=SUM(1)` becomes `'=SUM(1)`; 5.10 also guards tab and carriage return
        assert_eq!(csv_text("=SUM(1)"), "\"'=SUM(1)\"");
        assert_eq!(csv_text("\tSUM(1)"), "\"'\tSUM(1)\"");
        assert_eq!(csv_text("\r=1+1"), "\"'\r=1+1\"");
        assert_eq!(
            csv_text("a\tb"),
            "\"a\tb\"",
            "only a leading tab is guarded"
        );
        assert_eq!(csv_text("=HYPERLINK(\"x\")"), "\"'=HYPERLINK(\"\"x\"\")\"");
        assert_eq!(csv_text("+1"), "\"'+1\"");
        assert_eq!(csv_text("-x"), "\"'-x\"");
        assert_eq!(csv_text("@x"), "\"'@x\"");
        assert_eq!(csv_text("Mie"), "\"Mie\"");
        assert_eq!(csv_number(-5000), "\"-5000\"");
    }
}
