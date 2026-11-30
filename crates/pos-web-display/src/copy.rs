//! Queue TV copy (BUILD_SPEC 0.3, 10.3, 11.5; research 04 3.7 to 4.5 and 5.7, as corrected in
//! the work-package report). Bahasa Indonesia, pronoun-free (the TV speaks to everybody in the
//! room), messages in sentence case, buttons in Title Case with lowercase short words, no em or
//! en dash. Shared strings come from `pos_ui::copy`; this module holds the TV-only ones.
//!
//! [`SCRIPT_COPY`] is rendered into the page as `<template id="tv-copy">`, so `tv.js` reads every
//! sentence from here and carries no copy of its own. Placeholders: `{n}` (a count), `{jam}`
//! (outlet time `HH.MM`), `{kode}` (a queue code).

/// Page title prefix (`"Layar Antrean · {outlet}"`).
pub(crate) const PAGE_TITLE: &str = "Layar Antrean";
/// Left column (04 3.2): paid orders in the kitchen.
pub(crate) const PREPARING: &str = "Sedang Disiapkan";
/// Right column (04 3.2): numbers that were called.
pub(crate) const READY: &str = "Siap Diambil";
/// Column count (`"23 pesanan"`, 04 3.7).
pub(crate) const COUNT: &str = "{n} pesanan";
/// Overflow tile (04 3.7).
pub(crate) const MORE: &str = "+{n} lainnya";
/// Live call card label (04 3.7).
pub(crate) const CALL_LIVE: &str = "Dipanggil sekarang";
/// Stale call card label (04 3.7, 3.10).
pub(crate) const CALL_LAST: &str = "Panggilan terakhir";
/// Idle card, nothing ready (04 3.7 `idle_empty`).
pub(crate) const IDLE_EMPTY: &str =
    "Belum ada panggilan. Nomor yang siap diambil muncul di sini dan diumumkan.";
/// Idle card after the live number left (04 3.7 `idle_after`).
pub(crate) const IDLE_AFTER: &str =
    "Panggilan berikutnya muncul di sini. Nomor di bawah sudah dipanggil dan menunggu diambil.";
/// Empty left column (04 3.10).
pub(crate) const PREPARING_EMPTY: &str =
    "Belum ada pesanan yang sedang disiapkan. Pesanan yang sudah dibayar muncul di sini.";

/// Guidance strip (BUILD_SPEC 10.3, with "nomormu" made pronoun-free for 0.3): bold lead, rest.
pub(crate) const GUIDE: [(&str, &str); 3] = [
    ("Pindai QR di meja", " untuk pesan"),
    ("Bayar tunai?", " Tunjukkan kode tagihan ke kasir"),
    ("Ambil pesanan", " saat nomor antrean dipanggil"),
];

/// Header sound state, a status beside [`SOUND_SETTINGS`]: running with an Indonesian voice
/// (04 3.8).
pub(crate) const SOUND_ACTIVE: &str = "Suara aktif";
/// Header sound state: the browser still blocks audio (04 3.8, 4.2).
pub(crate) const SOUND_LOCKED: &str = "Suara belum aktif";
/// Header sound state: muted on this screen (04 3.8, 5.7).
pub(crate) const SOUND_MUTED: &str = "Suara mati";
/// Header sound state: chime without speech (04 3.8, 6.4).
pub(crate) const SOUND_CHIME_ONLY: &str = "Hanya bunyi";
/// Header button that opens the sound panel (04 3.8, 4.2). 04 3.8 put the sound state on this
/// button as its label, which breaks 0.3 (a button names its outcome in Title Case) and reads
/// as an action ("Suara mati" sounds like "turn the sound off"): fixed under 10.0 and 0.1 item 3
/// (HCI-F03), the state stays visible as a status beside the button.
pub(crate) const SOUND_SETTINGS: &str = "Atur Suara";

/// Unlock bar lead (04 4.2 state name).
pub(crate) const UNLOCK_LEAD: &str = "Suara belum aktif.";
/// Unlock bar text (BUILD_SPEC 10.3 D2 plus the remote of 04 4.2).
pub(crate) const UNLOCK_TEXT: &str =
    "Ketuk layar untuk mengaktifkan suara, atau tekan OK di remote.";
/// Unlock bar primary button (BUILD_SPEC 10.3 D2).
pub(crate) const UNLOCK_BUTTON: &str = "Aktifkan Suara";
/// Unlock bar secondary button (BUILD_SPEC 10.3 D2).
pub(crate) const SILENT_BUTTON: &str = "Lanjut Tanpa Suara";

/// Full screen button (04 4.3).
pub(crate) const FULLSCREEN: &str = "Layar Penuh";
/// Full screen button while full screen (04 4.3).
pub(crate) const FULLSCREEN_EXIT: &str = "Keluar dari Layar Penuh";

/// Sound panel heading (04 4.2).
pub(crate) const PANEL_TITLE: &str = "Suara layar ini";
/// Sound panel: volume (04 4.2, 5.4; BUILD_SPEC 11.8).
pub(crate) const VOLUME: &str = "Volume layar ini";
/// Sound panel: voice picker (04 4.2, 6.4).
pub(crate) const VOICE: &str = "Suara pengumuman";
/// Voice picker option that keeps the chime only (04 6.4 rule 5).
pub(crate) const VOICE_OFF: &str = "Mati, hanya bunyi";
/// No Indonesian voice on this device (BUILD_SPEC 11.5): the sound panel keeps what happened and
/// the step that fixes it (the 6 s toast says it in full; the header shows "Hanya bunyi"). Short
/// enough for the panel's one row at 960 x 540.
pub(crate) const NO_VOICE: &str =
    "Suara bahasa Indonesia tidak tersedia. Pasang di pengaturan perangkat.";
/// Sound panel: sound test (04 4.2).
pub(crate) const TEST_BUTTON: &str = "Putar Tes Suara";
/// Mute toggle, sound on (04 5.7; BUILD_SPEC 11.8).
pub(crate) const MUTE: &str = "Matikan Suara";
/// Mute toggle, sound off (04 5.7; BUILD_SPEC 11.8).
pub(crate) const UNMUTE: &str = "Nyalakan Suara";
/// Setup check (04 4.3).
pub(crate) const CORNERS_BUTTON: &str = "Cek Sudut Layar";
/// Setup check overlay (04 4.3).
pub(crate) const CORNERS_TEXT: &str = "Keempat sudut harus terlihat. Jika terpotong, nyalakan mode Pas Layar di TV atau atur Margin aman layar.";

/// Reconnect banner, first line (04 3.10).
pub(crate) const BANNER_TITLE: &str =
    "Koneksi layar terputus. Pesanan yang sudah dibayar tetap tercatat.";
/// Reconnect banner, second line (04 3.10).
pub(crate) const BANNER_BODY: &str =
    "Menyambungkan ulang otomatis setiap 5 detik. Pembaruan terakhir pukul {jam}.";
/// Offline panel title (04 3.10).
pub(crate) const OFFLINE_TITLE: &str = "Layar antrean terputus sejak pukul {jam}";
/// Offline panel text (04 3.10).
pub(crate) const OFFLINE_BODY: &str = "Pesanan yang sudah dibayar tetap tercatat. Cek status pesanan di HP atau tanyakan ke kasir. Layar mencoba menyambung lagi setiap 5 detik.";
/// The page without JavaScript (the queue stays as rendered).
pub(crate) const NOSCRIPT: &str = "Layar antrean butuh JavaScript agar nomor diperbarui otomatis. Aktifkan JavaScript di peramban layar ini, lalu muat ulang halaman.";

/// Toast after the unlock (04 4.2).
pub(crate) const TOAST_UNLOCKED: &str =
    "Suara aktif. Atur volume TV bila pengumuman terlalu pelan atau terlalu keras.";
/// Toast after the unlock without an Indonesian voice (BUILD_SPEC 11.5 plus 04 4.2).
pub(crate) const TOAST_NO_VOICE: &str = "Suara bahasa Indonesia tidak tersedia di perangkat ini. Panggilan tetap berbunyi dan tampil di layar. Pasang suara bahasa Indonesia di pengaturan perangkat untuk pengumuman suara.";
/// Toast when the screen wake lock is not held 10 s after the unlock (04 4.5).
pub(crate) const TOAST_WAKE_LOCK: &str = "Layar bisa meredup sendiri karena kunci layar tidak tersedia. Pakai alamat HTTPS atau matikan mode tidur di pengaturan perangkat.";
/// Toast for "Tes Suara di TV" while this screen cannot play sound (D-45).
pub(crate) const TOAST_TEST_LOCKED: &str = "Tes suara dari kasir diterima, tetapi suara layar ini belum aktif. Tekan OK di remote atau klik layar sekali.";
/// Toast for "Tes Suara di TV" while this screen is muted (D-45) and the single-key shortcuts
/// are on, so M works.
pub(crate) const TOAST_TEST_MUTED: &str = "Tes suara dari kasir diterima, tetapi suara layar ini sedang mati. Tekan M atau buka panel suara untuk menyalakannya.";
/// The same toast while the sound panel switch has turned the single-key shortcuts off: M does
/// nothing then, so the next step names the panel alone (0.3, R2-DSP-02).
pub(crate) const TOAST_TEST_MUTED_NO_KEYS: &str = "Tes suara dari kasir diterima, tetapi suara layar ini sedang mati. Buka panel suara untuk menyalakannya.";

/// Spoken once after the unlock (04 6.1 TV constant).
pub(crate) const UNLOCK_SENTENCE: &str = "Suara pengumuman aktif.";
/// The sound test sentence (04 6.1; BUILD_SPEC 11.4). Queue number 0 is never issued.
pub(crate) const TEST_SENTENCE: &str =
    "Tes suara pengumuman. Nomor antrean A nol, pesanan siap diambil.";
/// Screen reader status on each call (04 9, SC 4.1.3).
pub(crate) const CALL_SR: &str = "Nomor {kode} siap diambil.";

/// `(key, text)` for `tv.js`, rendered as `<template id="tv-copy">` (no copy in the script).
pub(crate) const SCRIPT_COPY: [(&str, &str); 36] = [
    ("count", COUNT),
    ("more", MORE),
    ("call_live", CALL_LIVE),
    ("call_last", CALL_LAST),
    ("idle_empty", IDLE_EMPTY),
    ("idle_after", IDLE_AFTER),
    ("sound_active", SOUND_ACTIVE),
    ("sound_locked", SOUND_LOCKED),
    ("sound_muted", SOUND_MUTED),
    ("sound_chime_only", SOUND_CHIME_ONLY),
    ("fullscreen", FULLSCREEN),
    ("fullscreen_exit", FULLSCREEN_EXIT),
    ("mute", MUTE),
    ("unmute", UNMUTE),
    ("voice_off", VOICE_OFF),
    ("no_voice", NO_VOICE),
    ("banner_body", BANNER_BODY),
    ("offline_title", OFFLINE_TITLE),
    ("offline_body", OFFLINE_BODY),
    ("error_title", pos_ui::copy::TV_UNKNOWN_TITLE),
    ("error_body", pos_ui::copy::TV_UNKNOWN_BODY),
    ("toast_unlocked", TOAST_UNLOCKED),
    ("toast_no_voice", TOAST_NO_VOICE),
    ("toast_wake_lock", TOAST_WAKE_LOCK),
    ("toast_test_locked", TOAST_TEST_LOCKED),
    ("toast_test_muted", TOAST_TEST_MUTED),
    ("toast_test_muted_no_keys", TOAST_TEST_MUTED_NO_KEYS),
    ("unlock_sentence", UNLOCK_SENTENCE),
    ("test_sentence", TEST_SENTENCE),
    ("call_sr", CALL_SR),
    // the last item of a list of numbers in one status message ("A-001, A-002, dan A-003")
    ("list_and", "dan"),
    ("mode_dine_in", "Makan di sini"),
    ("mode_takeaway", "Bungkus"),
    ("volume_option", "{n}%"),
    ("connected", pos_ui::copy::CONNECTED),
    ("demo", pos_ui::copy::DEMO_LABEL),
];

/// Every TV sentence and label, for the copy tests.
#[cfg(test)]
pub(crate) fn all() -> Vec<&'static str> {
    let mut v = vec![
        PAGE_TITLE,
        PREPARING,
        READY,
        UNLOCK_LEAD,
        UNLOCK_TEXT,
        UNLOCK_BUTTON,
        SILENT_BUTTON,
        SOUND_SETTINGS,
        PANEL_TITLE,
        VOLUME,
        VOICE,
        TEST_BUTTON,
        CORNERS_BUTTON,
        CORNERS_TEXT,
        BANNER_TITLE,
        PREPARING_EMPTY,
        NOSCRIPT,
    ];
    v.extend(GUIDE.iter().flat_map(|(a, b)| [*a, *b]));
    v.extend(SCRIPT_COPY.iter().map(|(_, text)| *text));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Words that address the reader (0.3: TV copy is pronoun-free).
    const PRONOUNS: [&str; 5] = ["kamu", "anda", "kalian", "engkau", "dirimu"];

    #[test]
    fn tv_copy_follows_0_3() {
        for text in all() {
            assert!(
                !text.contains('\u{2014}') && !text.contains('\u{2013}'),
                "no em or en dash: {text}"
            );
            for word in text
                .to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
            {
                assert!(!PRONOUNS.contains(&word), "TV copy is pronoun-free: {text}");
                assert!(
                    !(word.len() > 4 && word.ends_with("mu")),
                    "no possessive -mu on the TV ({word}): {text}"
                );
            }
            for banned in ["OK ", "Submit", "Proses", "Lanjut Saja", "Klik di Sini"] {
                assert!(!text.starts_with(banned), "a CTA names its outcome: {text}");
            }
            assert!(
                !text.contains("Kode Bayar") && !text.contains("kode bayar"),
                "the cash code is 'kode tagihan' (D-53): {text}"
            );
            assert!(!text.contains("  "), "single spaces: {text}");
        }
    }

    #[test]
    fn buttons_are_title_case_with_lowercase_short_words() {
        const SHORT: [&str; 8] = ["di", "ke", "dari", "dan", "dengan", "atau", "untuk", "yang"];
        for label in [
            UNLOCK_BUTTON,
            SILENT_BUTTON,
            SOUND_SETTINGS,
            TEST_BUTTON,
            MUTE,
            UNMUTE,
            CORNERS_BUTTON,
            FULLSCREEN,
            FULLSCREEN_EXIT,
        ] {
            for word in label.split(' ') {
                let first = word.chars().next().unwrap_or('x');
                if SHORT.contains(&word) {
                    assert!(first.is_lowercase(), "{label}: {word}");
                } else {
                    assert!(first.is_uppercase(), "{label}: {word}");
                }
            }
        }
    }

    #[test]
    fn script_copy_keys_are_unique_and_placeholders_known() {
        let mut keys: Vec<&str> = SCRIPT_COPY.iter().map(|(k, _)| *k).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), SCRIPT_COPY.len(), "unique keys");
        for (key, text) in SCRIPT_COPY {
            let mut rest = text;
            while let Some(start) = rest.find('{') {
                let end = rest[start..].find('}').map_or(rest.len(), |e| start + e);
                let name = &rest[start + 1..end];
                assert!(
                    ["n", "jam", "kode"].contains(&name),
                    "{key}: unknown placeholder {{{name}}}"
                );
                rest = &rest[end..];
            }
        }
        assert_eq!(
            SCRIPT_COPY
                .iter()
                .find(|(k, _)| *k == "mode_dine_in")
                .map(|(_, t)| *t),
            Some(pos_ui::copy::service_mode_label(
                pos_core::ServiceMode::DineIn,
                pos_ui::copy::Audience::Customer
            )),
            "TV and customer share the label (D-52)"
        );
    }

    /// The copy keys `tv.js` and `tv-model.js` read from the template: `T.key`, `t("key"` and
    /// the `"toast_…"`, `"sound_…"` and `"idle_…"` literals the scripts look up as `T[key]`.
    fn keys_named_by_scripts() -> Vec<String> {
        let ident = |s: &str| -> String {
            s.chars()
                .take_while(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_')
                .collect()
        };
        // `T.` or `t("` that starts a token, not the end of `setText("` or `M.T.`
        let token_starts = |src: &str, at: usize| {
            src[..at]
                .chars()
                .next_back()
                .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_' || c == '$' || c == '.'))
        };
        let mut keys = Vec::new();
        for src in [
            include_str!("../assets/js/tv.js"),
            include_str!("../assets/js/tv-model.js"),
        ] {
            for pat in ["T.", "t(\""] {
                for (at, _) in src.match_indices(pat) {
                    if token_starts(src, at) {
                        keys.push(ident(&src[at + pat.len()..]));
                    }
                }
            }
            for prefix in ["\"toast_", "\"sound_", "\"idle_"] {
                for (at, _) in src.match_indices(prefix) {
                    keys.push(ident(&src[at + 1..]));
                }
            }
        }
        keys.retain(|k| !k.is_empty());
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    /// A key the scripts read but the template lacks gives `undefined`, and an empty toast is
    /// never shown: the step it names would silently vanish (R2-DSP-02).
    #[test]
    fn every_key_the_scripts_read_is_in_the_template() {
        let known: Vec<&str> = SCRIPT_COPY.iter().map(|(k, _)| *k).collect();
        let named = keys_named_by_scripts();
        for expected in [
            "toast_test_muted",
            "toast_test_muted_no_keys",
            "call_sr",
            "sound_active",
        ] {
            assert!(
                named.iter().any(|k| k == expected),
                "the scan finds {expected}: {named:?}"
            );
        }
        for key in &named {
            assert!(
                known.contains(&key.as_str()),
                "tv.js or tv-model.js reads {key}, which SCRIPT_COPY lacks"
            );
        }
    }

    /// The muted toast names M only in its keyed variant; the other one points to the panel
    /// alone, because the switch has turned M off (R2-DSP-02).
    #[test]
    fn the_muted_test_toast_names_a_key_only_while_keys_work() {
        assert!(TOAST_TEST_MUTED.contains("Tekan M"));
        assert!(TOAST_TEST_MUTED_NO_KEYS.contains("Buka panel suara"));
        for word in TOAST_TEST_MUTED_NO_KEYS.split(|c: char| !c.is_alphanumeric()) {
            assert!(
                !["M", "F", "S", "Tekan"].contains(&word),
                "no single-key step while the shortcuts are off: {TOAST_TEST_MUTED_NO_KEYS}"
            );
        }
        assert_eq!(
            TOAST_TEST_MUTED.split_once(". ").map(|(lead, _)| lead),
            TOAST_TEST_MUTED_NO_KEYS
                .split_once(". ")
                .map(|(lead, _)| lead),
            "both say the same thing first: what happened and the sound state"
        );
    }
}
