//! Tokens and human codes. All randomness comes from the OS RNG (`SysRng`) and is fallible.

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use rand::TryRng;
use rand::rngs::SysRng;

/// Bill code symbols: 2 to 9 and A to Z without I, L, O (31 symbols, no look-alikes).
pub const BILL_ALPHABET: &[u8; 31] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";

/// Token or code failures.
#[derive(Debug, thiserror::Error)]
pub enum CodeError {
    /// The OS random number generator failed.
    #[error("os random number generator failed")]
    Rng,
    /// Input is not a bill code.
    #[error("bill code must be 6 characters from 2-9 and A-Z without I, L, O")]
    InvalidBillCode,
}

fn os_bytes<const N: usize>() -> Result<[u8; N], CodeError> {
    let mut buf = [0_u8; N];
    SysRng
        .try_fill_bytes(&mut buf)
        .map_err(|_| CodeError::Rng)?;
    Ok(buf)
}

/// 128-bit order capability token, 22 base64url chars.
pub fn public_token() -> Result<String, CodeError> {
    Ok(URL_SAFE_NO_PAD.encode(os_bytes::<16>()?))
}

/// 96-bit table QR token, 16 base64url chars.
pub fn table_token() -> Result<String, CodeError> {
    Ok(URL_SAFE_NO_PAD.encode(os_bytes::<12>()?))
}

/// 256-bit secret (session token, csrf token), 43 base64url chars.
pub fn secret_token() -> Result<String, CodeError> {
    Ok(URL_SAFE_NO_PAD.encode(os_bytes::<32>()?))
}

/// 6 symbols from a 31-symbol alphabet, unbiased by rejection sampling (bytes >= 248 dropped).
pub fn bill_code() -> Result<String, CodeError> {
    let mut out = String::with_capacity(6);
    while out.len() < 6 {
        for b in os_bytes::<16>()? {
            if b < 248 && out.len() < 6 {
                out.push(char::from(BILL_ALPHABET[usize::from(b % 31)]));
            }
        }
    }
    Ok(out)
}

/// `ABC123` -> `ABC-123` for display.
pub fn display_bill_code(code: &str) -> String {
    match (code.get(..3), code.get(3..)) {
        (Some(a), Some(b)) => format!("{a}-{b}"),
        _ => code.to_owned(),
    }
}

/// Bill QR payload prefix: makes a scan recognizable even when it lands in a numeric field
/// (03 S2) while the rest stays the displayed code (02 C5).
pub const BILL_QR_PREFIX: &str = "PM-";

/// `K7P4Q2` -> `PM-K7P-4Q2`, the exact string encoded in the bill QR.
pub fn bill_qr_payload(code: &str) -> String {
    format!("{BILL_QR_PREFIX}{}", display_bill_code(code))
}

/// Accepts typed or scanned input: "pm-k7p-4q2", "PMK7P4Q2", "k7p 4q2", "K7P-4Q2" -> "K7P4Q2".
/// A code that itself starts with "PM" (for example "PM2345") stays intact unless the input is 8 chars long.
pub fn normalize_bill_code(input: &str) -> Result<String, CodeError> {
    let upper = input.trim().to_ascii_uppercase();
    let compact: String = upper
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    let body =
        if upper.starts_with(BILL_QR_PREFIX) || (compact.len() == 8 && compact.starts_with("PM")) {
            compact.get(2..).unwrap_or("")
        } else {
            compact.as_str()
        };
    if body.len() == 6 && body.bytes().all(|b| BILL_ALPHABET.contains(&b)) {
        Ok(body.to_owned())
    } else {
        Err(CodeError::InvalidBillCode)
    }
}

/// What the cashier scanned (03 S2.5 outcomes). Tokens are returned so the service can name the table
/// or queue code inside the session's outlet; they are never logged.
#[derive(Debug, PartialEq, Eq)]
pub enum ScanKind {
    /// A bill code (canonical form).
    Bill(String),
    /// A table QR URL (`/q/{token}`).
    TableQr {
        /// The path segment after `/q/`.
        token: String,
    },
    /// A receipt QR URL (`/r/{token}`).
    ReceiptQr {
        /// The path segment after `/r/`.
        token: String,
    },
    /// An order page URL (`/pesanan/{token}`).
    OrderPageQr {
        /// The path segment after `/pesanan/`.
        token: String,
    },
    /// Anything else (for example a product barcode).
    Unknown,
}

/// The path segment after `marker`, up to `?`, `#` or `/` (case kept: tokens are base64url).
fn segment_after<'a>(input: &'a str, marker: &str) -> Option<&'a str> {
    let lower = input.to_ascii_lowercase();
    let at = lower.find(marker)? + marker.len();
    let rest = input.get(at..)?;
    let end = rest.find(['?', '#', '/']).unwrap_or(rest.len());
    rest.get(..end)
}

/// Classifies cashier scanner input in the order `/q/{t}`, `/r/{t}`, `/pesanan/{t}`, else
/// [`normalize_bill_code`] (`BILL_CODE_INVALID` reports the kind in `details.kind`).
pub fn classify_scan(input: &str) -> ScanKind {
    let input = input.trim();
    if let Some(t) = segment_after(input, "/q/") {
        return ScanKind::TableQr {
            token: t.to_owned(),
        };
    }
    if let Some(t) = segment_after(input, "/r/") {
        return ScanKind::ReceiptQr {
            token: t.to_owned(),
        };
    }
    if let Some(t) = segment_after(input, "/pesanan/") {
        return ScanKind::OrderPageQr {
            token: t.to_owned(),
        };
    }
    match normalize_bill_code(input) {
        Ok(code) => ScanKind::Bill(code),
        Err(_) => ScanKind::Unknown,
    }
}

/// `('A', 23)` -> `A-023`; numbers above 999 widen naturally (`A-1000`).
pub fn queue_code(prefix: char, queue_no: i64) -> String {
    format!("{prefix}-{queue_no:03}")
}

/// New row id: lowercase hyphenated uuid v4 (36 chars).
pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// 128-bit customer device token for the `pm_dev` cookie (06 SEC-01, SEC-15), 22 base64url chars.
pub fn device_token() -> Result<String, CodeError> {
    Ok(URL_SAFE_NO_PAD.encode(os_bytes::<16>()?))
}

/// RFC 4648 base32 alphabet of [`gateway_ref`] (3.5).
pub const GATEWAY_REF_ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// "PM-" + 12 base32 symbols from 60 random bits (06 SEC-20): the Midtrans `order_id` of one
/// charge attempt, stored in `payments.provider_ref` (retry on a unique violation); never the
/// public token or an internal id.
pub fn gateway_ref() -> Result<String, CodeError> {
    let mut v = u64::from_le_bytes(os_bytes::<8>()?);
    let mut out = String::with_capacity(15);
    out.push_str("PM-");
    for _ in 0..12 {
        let i = usize::try_from(v & 31).unwrap_or(0);
        out.push(char::from(GATEWAY_REF_ALPHABET[i]));
        v >>= 5;
    }
    Ok(out)
}

/// A fresh `POS_PIN_PEPPER` for `pesan-mandiri init` (2.11): 32 OS-random bytes, standard base64
/// with padding (44 chars). Printed once by the CLI, never logged.
pub fn new_pepper() -> Result<String, CodeError> {
    Ok(STANDARD.encode(os_bytes::<32>()?))
}

/// A generated owner PIN for `init --generate-pin`: 6 digits drawn by rejection sampling (bytes
/// at or above 250 dropped, so every digit is uniform) until `auth::validate_new_pin` accepts
/// them (3.8).
pub fn new_pin() -> Result<String, CodeError> {
    loop {
        let mut pin = String::with_capacity(6);
        while pin.len() < 6 {
            for b in os_bytes::<16>()? {
                if b < 250 && pin.len() < 6 {
                    pin.push(char::from(b'0' + b % 10));
                }
            }
        }
        if crate::auth::check_pin_rules(&pin).is_ok() {
            return Ok(pin);
        }
    }
}

/// `true` for a well-formed public order token (22 base64url chars); checked before any query.
pub fn is_public_token(s: &str) -> bool {
    s.len() == 22 && s.bytes().all(is_base64url)
}

/// `true` for a well-formed table QR token (16 base64url chars).
pub fn is_table_token(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(is_base64url)
}

fn is_base64url(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_lengths() {
        assert_eq!(public_token().unwrap().len(), 22);
        assert_eq!(table_token().unwrap().len(), 16);
        assert_eq!(secret_token().unwrap().len(), 43);
    }

    #[test]
    fn bill_codes_use_alphabet() {
        for _ in 0..500 {
            let c = bill_code().unwrap();
            assert_eq!(c.len(), 6);
            assert!(c.bytes().all(|b| BILL_ALPHABET.contains(&b)));
        }
    }

    #[test]
    fn normalize_and_display() {
        // 3.5 binding vectors
        assert_eq!(normalize_bill_code(" abc-23d ").unwrap(), "ABC23D");
        for v in ["pm-k7p-4q2", "PMK7P4Q2", "K7P 4Q2", "K7P-4Q2"] {
            assert_eq!(normalize_bill_code(v).unwrap(), "K7P4Q2", "{v}");
        }
        assert_eq!(normalize_bill_code("PM-PM2-345").unwrap(), "PM2345");
        assert_eq!(normalize_bill_code("PM2345").unwrap(), "PM2345");
        assert!(normalize_bill_code("ABC10O").is_err());
        assert!(normalize_bill_code("").is_err());
        assert_eq!(display_bill_code("ABC23D"), "ABC-23D");
        assert_eq!(bill_qr_payload("K7P4Q2"), "PM-K7P-4Q2");
        assert_eq!(queue_code('A', 23), "A-023");
        assert_eq!(queue_code('Q', 1024), "Q-1024");
    }

    #[test]
    fn gateway_ids_and_token_shapes() {
        // `^PM-[A-Z2-7]{12}$` for 1,000 draws (3.5)
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..1_000 {
            let id = gateway_ref().unwrap();
            assert_eq!(id.len(), 15);
            assert!(id.starts_with("PM-"));
            assert!(
                id[3..]
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || (b'2'..=b'7').contains(&b)),
                "{id}"
            );
            assert!(id[3..].bytes().all(|b| GATEWAY_REF_ALPHABET.contains(&b)));
            seen.insert(id);
        }
        assert!(seen.len() > 990, "60 random bits per draw");
        assert_eq!(device_token().unwrap().len(), 22);
        assert!(is_public_token(&public_token().unwrap()));
        assert!(is_table_token(&table_token().unwrap()));
        assert!(!is_public_token("A-023"));
        assert!(!is_table_token("../../etc/passwd"));
    }

    #[test]
    fn classifies_scans() {
        assert_eq!(classify_scan("PM-K7P-4Q2"), ScanKind::Bill("K7P4Q2".into()));
        assert_eq!(
            classify_scan("https://x/q/AbC123xyz_-0QwE"),
            ScanKind::TableQr {
                token: "AbC123xyz_-0QwE".into()
            }
        );
        assert_eq!(
            classify_scan("https://pos.example/r/abc?x=1"),
            ScanKind::ReceiptQr {
                token: "abc".into()
            }
        );
        assert_eq!(
            classify_scan("https://pos.example/pesanan/Tok_en-22chars0000000#top"),
            ScanKind::OrderPageQr {
                token: "Tok_en-22chars0000000".into()
            }
        );
        assert_eq!(classify_scan("9780201633610"), ScanKind::Unknown);
        assert_eq!(classify_scan("8991234567890"), ScanKind::Unknown);
    }

    #[test]
    fn peppers_and_generated_pins() {
        let pepper = new_pepper().unwrap();
        assert_eq!(pepper.len(), 44);
        assert!(pepper.ends_with('='));
        assert_eq!(STANDARD.decode(&pepper).unwrap().len(), 32);
        assert_ne!(new_pepper().unwrap(), pepper);
        for _ in 0..200 {
            let pin = new_pin().unwrap();
            assert_eq!(pin.len(), 6);
            assert!(crate::auth::validate_new_pin(&pin).is_ok(), "{pin}");
        }
    }
}
