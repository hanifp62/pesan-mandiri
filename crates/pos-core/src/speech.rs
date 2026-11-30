//! Indonesian number words and the TV call sentences (11.4).
//!
//! The proven 05 3.16 number words (`number_to_words_id`) under the 04 section 6 announcement
//! templates the TV speaks (`letter_name_spoken`, `spoken_code`, `ready_announcement`,
//! `batch_announcement`); the TV payload uses these templates (see `api::TvSpeech`). They
//! replace 05's `queue_call_text` and its letter table (4.1), whose sentence addressed the
//! customer, while TV copy is pronoun-free (0.3).

const UNITS: [&str; 12] = [
    "nol", "satu", "dua", "tiga", "empat", "lima", "enam", "tujuh", "delapan", "sembilan",
    "sepuluh", "sebelas",
];

const SCALES: [(u64, &str); 4] = [
    (1_000_000_000_000, "triliun"),
    (1_000_000_000, "miliar"),
    (1_000_000, "juta"),
    (1_000, "ribu"),
];

fn below_thousand(n: u64, out: &mut Vec<String>) {
    let unit = |i: u64| {
        UNITS
            .get(usize::try_from(i).unwrap_or(0))
            .copied()
            .unwrap_or("nol")
    };
    match n {
        0 => {}
        1..=11 => out.push(unit(n).to_owned()),
        12..=19 => out.push(format!("{} belas", unit(n - 10))),
        20..=99 => {
            out.push(format!("{} puluh", unit(n / 10)));
            below_thousand(n % 10, out);
        }
        100..=199 => {
            out.push("seratus".to_owned());
            below_thousand(n - 100, out);
        }
        _ => {
            out.push(format!("{} ratus", unit(n / 100)));
            below_thousand(n % 100, out);
        }
    }
}

/// `23` -> `dua puluh tiga`, `1100` -> `seribu seratus`, `0` -> `nol`.
pub fn number_to_words_id(n: u64) -> String {
    if n == 0 {
        return "nol".to_owned();
    }
    let mut out = Vec::new();
    let mut rest = n;
    for (scale, name) in SCALES {
        let q = rest / scale;
        if q > 0 {
            if scale == 1_000 && q == 1 {
                out.push("seribu".to_owned());
            } else {
                out.push(number_to_words_id(q));
                out.push(name.to_owned());
            }
            rest %= scale;
        }
    }
    below_thousand(rest, &mut out);
    out.join(" ")
}

/// Largest queue number that is spoken (04 6.2); above it the TV plays the chime only.
pub const MAX_SPOKEN: u32 = 9_999;

/// Why no spoken announcement can be built.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SpeechError {
    /// Number above [`MAX_SPOKEN`].
    #[error("number {0} is out of the spoken range")]
    OutOfRange(u32),
    /// Prefix is not a letter A to Z.
    #[error("prefix {0:?} is not a letter")]
    BadPrefix(char),
}

/// PUEBI letter names as the TV speaks them (04 6.2): `A` -> "A", `Q` -> "Ki".
pub fn letter_name_spoken(c: char) -> Option<&'static str> {
    Some(match c.to_ascii_uppercase() {
        'A' => "A",
        'B' => "Be",
        'C' => "Ce",
        'D' => "De",
        'E' => "E",
        'F' => "Ef",
        'G' => "Ge",
        'H' => "Ha",
        'I' => "I",
        'J' => "Je",
        'K' => "Ka",
        'L' => "El",
        'M' => "Em",
        'N' => "En",
        'O' => "O",
        'P' => "Pe",
        'Q' => "Ki",
        'R' => "Er",
        'S' => "Es",
        'T' => "Te",
        'U' => "U",
        'V' => "Ve",
        'W' => "We",
        'X' => "Eks",
        'Y' => "Ye",
        'Z' => "Zet",
        _ => return None,
    })
}

/// `('A', 23)` -> `"A dua puluh tiga"`, `('Q', 24)` -> `"Ki dua puluh empat"` (no comma after
/// the letter, 04 6.1).
pub fn spoken_code(prefix: char, number: u32) -> Result<String, SpeechError> {
    let letter = letter_name_spoken(prefix).ok_or(SpeechError::BadPrefix(prefix))?;
    if number > MAX_SPOKEN {
        return Err(SpeechError::OutOfRange(number));
    }
    Ok(format!(
        "{letter} {}",
        number_to_words_id(u64::from(number))
    ))
}

/// The three sentences of one ready call (04 6.1), built on the server.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ReadyAnnouncement {
    /// Always `"id-ID"`.
    pub lang: &'static str,
    /// `A-023`.
    pub display_code: String,
    /// `A dua puluh tiga`.
    pub spoken_code: String,
    /// `Nomor antrean A dua puluh tiga, pesanan siap diambil.`
    pub primary: String,
    /// `Sekali lagi, nomor antrean A dua puluh tiga, pesanan siap diambil.`
    pub repeat: String,
    /// `Panggilan ulang. Nomor antrean A dua puluh tiga, pesanan siap diambil.`
    pub recall: String,
}

/// Builds the call sentences for `prefix` and `number` (04 6.2).
pub fn ready_announcement(prefix: char, number: u32) -> Result<ReadyAnnouncement, SpeechError> {
    let spoken = spoken_code(prefix, number)?;
    Ok(ReadyAnnouncement {
        lang: "id-ID",
        display_code: format!("{}-{number:03}", prefix.to_ascii_uppercase()),
        primary: format!("Nomor antrean {spoken}, pesanan siap diambil."),
        repeat: format!("Sekali lagi, nomor antrean {spoken}, pesanan siap diambil."),
        recall: format!("Panggilan ulang. Nomor antrean {spoken}, pesanan siap diambil."),
        spoken_code: spoken,
    })
}

/// `"A-023"` -> its announcement; `None` for malformed codes or numbers out of range.
pub fn announcement_for_queue_code(queue_code: &str) -> Option<ReadyAnnouncement> {
    let (prefix, digits) = queue_code.split_once('-')?;
    let mut chars = prefix.chars();
    let letter = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    let number: u32 = digits.parse().ok()?;
    ready_announcement(letter, number).ok()
}

/// Joins up to three spoken codes into one sentence (04 6.1); the TV mirrors this in JS.
pub fn batch_announcement(spoken_codes: &[&str]) -> Option<String> {
    let list = match spoken_codes {
        [] => return None,
        [a] => (*a).to_owned(),
        [a, b] => format!("{a} dan {b}"),
        [a, b, c, ..] => format!("{a}, {b}, dan {c}"),
    };
    Some(format!("Nomor antrean {list}, pesanan siap diambil."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        let cases = [
            (0, "nol"),
            (1, "satu"),
            (10, "sepuluh"),
            (11, "sebelas"),
            (12, "dua belas"),
            (19, "sembilan belas"),
            (20, "dua puluh"),
            (21, "dua puluh satu"),
            (99, "sembilan puluh sembilan"),
            (100, "seratus"),
            (101, "seratus satu"),
            (111, "seratus sebelas"),
            (115, "seratus lima belas"),
            (200, "dua ratus"),
            (999, "sembilan ratus sembilan puluh sembilan"),
            (1000, "seribu"),
            (1001, "seribu satu"),
            (1100, "seribu seratus"),
            (2000, "dua ribu"),
            (11_000, "sebelas ribu"),
            (100_000, "seratus ribu"),
            (101_000, "seratus satu ribu"),
            (1_000_000, "satu juta"),
            (2_500_000, "dua juta lima ratus ribu"),
            (1_000_000_000, "satu miliar"),
        ];
        for (n, expected) in cases {
            assert_eq!(number_to_words_id(n), expected, "n = {n}");
        }
    }

    #[test]
    fn every_letter_is_spoken_and_tv_sentences_are_pronoun_free() {
        for c in 'A'..='Z' {
            let name = letter_name_spoken(c).unwrap_or_else(|| panic!("{c} has no name"));
            assert_eq!(letter_name_spoken(c.to_ascii_lowercase()), Some(name));
        }
        assert_eq!(letter_name_spoken('1'), None);
        let a = ready_announcement('Q', 24).unwrap();
        for sentence in [&a.primary, &a.repeat, &a.recall] {
            for word in sentence.split(|c: char| !c.is_alphabetic()) {
                assert!(
                    !matches!(
                        word.to_lowercase().as_str(),
                        "anda" | "kamu" | "kalian" | "mu"
                    ),
                    "0.3: TV copy is pronoun-free: {sentence}"
                );
            }
        }
    }

    #[test]
    fn announcement_vectors_of_04() {
        let cases = [
            ('A', 1, "A-001", "A satu"),
            ('A', 23, "A-023", "A dua puluh tiga"),
            ('Q', 24, "Q-024", "Ki dua puluh empat"),
            ('Q', 111, "Q-111", "Ki seratus sebelas"),
            (
                'A',
                999,
                "A-999",
                "A sembilan ratus sembilan puluh sembilan",
            ),
            ('Q', 1024, "Q-1024", "Ki seribu dua puluh empat"),
        ];
        for (prefix, n, display, spoken) in cases {
            let a = ready_announcement(prefix, n).unwrap();
            assert_eq!(a.display_code, display);
            assert_eq!(a.spoken_code, spoken);
            assert_eq!(
                a.primary,
                format!("Nomor antrean {spoken}, pesanan siap diambil.")
            );
            assert_eq!(a.lang, "id-ID");
        }
        assert_eq!(spoken_code('7', 1), Err(SpeechError::BadPrefix('7')));
        assert_eq!(
            spoken_code('A', 10_000),
            Err(SpeechError::OutOfRange(10_000))
        );
        assert_eq!(
            announcement_for_queue_code("Q-024").unwrap().recall,
            "Panggilan ulang. Nomor antrean Ki dua puluh empat, pesanan siap diambil."
        );
        assert!(announcement_for_queue_code("AB-1").is_none());
        assert_eq!(
            batch_announcement(&["A dua puluh tiga", "Ki dua puluh empat"]).unwrap(),
            "Nomor antrean A dua puluh tiga dan Ki dua puluh empat, pesanan siap diambil."
        );
        assert_eq!(
            batch_announcement(&["A dua puluh tiga", "A dua puluh empat", "Ki dua puluh lima"])
                .unwrap(),
            "Nomor antrean A dua puluh tiga, A dua puluh empat, dan Ki dua puluh lima, pesanan siap diambil."
        );
        assert_eq!(batch_announcement(&[]), None);
    }

    #[test]
    fn spoken_range_has_no_ungrammatical_forms() {
        for n in 0..=MAX_SPOKEN {
            let words = number_to_words_id(u64::from(n));
            for bad in ["satu puluh", "satu ratus", "satu ribu", "satu belas"] {
                assert!(!words.contains(bad), "{n}: {words}");
            }
            if n > 0 {
                assert!(!words.split(' ').any(|w| w == "nol"), "{n}: {words}");
            }
        }
    }
}
