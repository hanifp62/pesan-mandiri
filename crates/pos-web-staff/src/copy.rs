//! Staff page copy of this crate (BUILD_SPEC 0.3, 10.2 S0 to S4; 03 S0.5, S2.5, S3.5, S4.5):
//! Bahasa Indonesia, no second-person pronoun, buttons in Title Case with lowercase short
//! words, messages in sentence case, "kode tagihan" (never "Kode Bayar"), no em or en dash.
//! Status labels, shared button labels and error messages come from `pos_ui::copy` and the
//! `pos_core::error` catalogue; the strings here are the page-specific ones.

/// S0 heading and `<title>` start.
pub const LOGIN_TITLE: &str = "Masuk Staf";
/// S0 product name when no single outlet is known yet.
pub const PRODUCT_NAME: &str = "Pesan Mandiri";
/// S0 "Kode staf" field (OA-07).
pub const STAFF_CODE: &str = "Kode staf";
/// S0 help under "Kode staf".
pub const STAFF_CODE_HELP: &str = "Kode staf diberikan pemilik, contoh KASIR.";
/// S0 outlet select (several active outlets, 4.7).
pub const OUTLET: &str = "Outlet";
/// S0 outlet select placeholder.
pub const OUTLET_PLACEHOLDER: &str = "Pilih outlet";
/// S0 reason shown while "Masuk" is disabled (03 AC-S0-02).
pub const LOGIN_SUBMIT_HINT: &str = "Isi kode staf dan PIN 6 angka untuk masuk.";
/// S0 demo box prefix (10.2 S0: "[Contoh Simulasi] Akun demo: PEMILIK 111111, ...").
pub const DEMO_ACCOUNTS: &str = "Akun demo:";
/// S0 lockout help (03 S0.5).
pub const LOCK_HELP: &str = "Lupa PIN? Minta pemilik mengatur ulang PIN di Pengaturan.";

/// Kasir tablist name.
pub const KASIR_MODES: &str = "Mode kasir";
/// Kasir tab S2 (D-28).
pub const TAB_BILLS: &str = "Tagihan Tunai";
/// Kasir tab S3 (D-28).
pub const TAB_TAKEAWAY: &str = "Pesanan Bungkus";
/// S2 scanner-first input (10.2 S2).
pub const SCAN_LABEL: &str = "Pindai atau ketik kode tagihan";
/// S2 help under the scanner input (03 S2.5; announces the auto-open, WCAG 3.2.2).
pub const SCAN_HELP: &str = "Pindai QR di HP pembeli, atau ketik 6 karakter kode. Tagihan terbuka otomatis setelah 6 karakter.";
/// S2 lookup button.
pub const SCAN_BUTTON: &str = "Cari Tagihan";
/// S2 camera button (shown only where `BarcodeDetector` reads QR codes).
pub const CAMERA_BUTTON: &str = "Pindai dengan Kamera";
/// S2 hint when the camera cannot scan here (10.2 S2).
pub const CAMERA_HINT: &str = "Gunakan pemindai atau ketik kodenya.";
/// S2 pending list heading.
pub const BILLS_TITLE: &str = "Tagihan tunai";
/// S2 list order note.
pub const BILLS_ORDER: &str = "Terbaru di atas";
/// S2 empty list title.
pub const BILLS_EMPTY_TITLE: &str = "Belum ada tagihan tunai";
/// S2 empty list body.
pub const BILLS_EMPTY_BODY: &str =
    "Tagihan muncul di sini otomatis saat pembeli memilih bayar tunai di HP.";
/// S2 payment panel heading.
pub const PAY_TITLE: &str = "Pembayaran tunai";
/// S2 payment panel before a bill is open.
pub const PAY_IDLE: &str =
    "Pindai atau ketik kode tagihan dari HP pembeli. Bisa juga pilih dari daftar Tagihan tunai.";
/// S2 and S3 money field.
pub const AMOUNT_RECEIVED: &str = "Uang diterima";
/// S2 and S3 change tile label.
pub const CHANGE: &str = "Kembalian";
/// Alerts heading on Kasir (refund-needed payments, 06 SEC-23).
pub const REFUNDS_TITLE: &str = "Perlu Pengembalian Uang";
/// Alerts detail button (10.2 S2).
pub const ALERT_DETAIL: &str = "Lihat Detail";

/// S3 search field.
pub const SEARCH_MENU: &str = "Cari menu";
/// S3 search placeholder (an example, never the label).
pub const SEARCH_PLACEHOLDER: &str = "contoh: mie, es teh";
/// S3 search clear button name.
pub const SEARCH_CLEAR: &str = "Hapus Pencarian";
/// S3 category group name.
pub const CATEGORIES: &str = "Kategori";
/// S3 "all categories" chip.
pub const ALL_CATEGORIES: &str = "Semua";
/// S3 grid region name.
pub const MENU_LIST: &str = "Daftar menu";
/// S3 cart heading.
pub const CART_TITLE: &str = "Pesanan bungkus";
/// S3 clear cart button.
pub const CART_CLEAR: &str = "Kosongkan";
/// S3 empty cart.
pub const CART_EMPTY: &str = "Keranjang masih kosong. Pilih menu untuk mulai pesanan bungkus.";
/// S3 nickname field (10.2 S3).
pub const NICKNAME: &str = "Nama panggilan (opsional)";
/// S3 nickname help (03 S3.5).
pub const NICKNAME_HELP: &str =
    "Untuk memanggil pembeli saat pesanan siap. Tidak tampil di layar TV.";
/// S3 payment method group.
pub const PAY_METHOD: &str = "Cara bayar";
/// S3 menu without sellable items.
pub const MENU_EMPTY: &str =
    "Belum ada menu yang bisa dijual. Minta pemilik menambah menu di halaman Menu.";

/// S4 board region name.
pub const BOARD: &str = "Papan antrean dapur";
/// S4 column tabs on narrow screens.
pub const BOARD_TABS: &str = "Kolom antrean";
/// S4 sound gate bar (10.2 S4).
pub const SOUND_GATE: &str = "Bunyi tiket belum aktif. Ketuk layar sekali.";
/// S4 sound gate button.
pub const SOUND_ENABLE: &str = "Aktifkan Bunyi Tiket";
/// S4 availability drawer button and title (10.2 S4).
pub const AVAILABILITY: &str = "Atur Ketersediaan";
/// S4 availability drawer: sold-out group heading (label "Habis hari ini", 10.2 S4).
pub const AVAILABILITY_SOLD_OUT: &str = "Habis hari ini";
/// S4 recently completed drawer (30 min).
pub const RECENT: &str = "Baru Selesai";
/// S4 recently completed drawer help.
pub const RECENT_HELP: &str = "Pesanan yang ditandai diambil dalam 30 menit terakhir.";
/// S4 recently completed drawer empty.
pub const RECENT_EMPTY: &str = "Belum ada pesanan yang selesai dalam 30 menit terakhir.";
/// S4 empty "Antre" column.
pub const EMPTY_QUEUED: &str =
    "Belum ada pesanan masuk. Pesanan baru yang lunas akan muncul otomatis di sini.";
/// S4 empty "Disiapkan" column.
pub const EMPTY_PREPARING: &str =
    "Belum ada pesanan yang sedang disiapkan. Tekan Mulai Siapkan di kolom Antre untuk mulai.";
/// S4 empty "Siap Diambil" column.
pub const EMPTY_READY: &str = "Belum ada pesanan yang menunggu diambil.";
/// S4 new-day reminder action that hides it on this page view.
pub const LATER: &str = "Nanti Saja";
/// S4 wake lock indicator.
pub const SCREEN_AWAKE: &str = "Layar tetap menyala";
/// S4 wake lock unsupported note (03 S4.5).
pub const WAKE_UNSUPPORTED: &str =
    "Layar perangkat ini bisa mati sendiri. Atur agar layar tetap menyala di pengaturan tablet.";
/// S4 wake lock note dismiss.
pub const UNDERSTOOD: &str = "Mengerti";

/// The one refund banner of several late or double QRIS payments (10.2 S2; one payment shows
/// its own line): "{n} pembayaran QRIS terlambat atau ganda. Uang pembeli perlu dikembalikan."
pub fn alerts_summary(n: usize) -> String {
    format!("{n} pembayaran QRIS terlambat atau ganda. Uang pembeli perlu dikembalikan.")
}

/// The column button's note of voided tickets in that column (S4 narrow layout): "1 batal".
pub fn tab_voided(n: usize) -> String {
    format!("{n} batal")
}

/// The `{n} menu masih Habis sejak kemarin. Periksa lagi?` reminder (10.2 S4).
pub fn habis_reminder(n: usize) -> String {
    format!("{n} menu masih Habis sejak kemarin. Periksa lagi?")
}

/// "Atur Ketersediaan (2 Habis)" (03 S4.3).
pub fn availability_button(sold_out: usize) -> String {
    if sold_out == 0 {
        AVAILABILITY.to_owned()
    } else {
        format!("{AVAILABILITY} ({sold_out} Habis)")
    }
}

/// The demo box line of S0 (10.2 S0).
pub fn demo_accounts_line(accounts: &[pos_core::DemoAccount]) -> String {
    let list: Vec<String> = accounts
        .iter()
        .map(|a| format!("{} {}", a.staff_code, a.pin))
        .collect();
    format!("{DEMO_ACCOUNTS} {}", list.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUTTONS: [&str; 14] = [
        SEARCH_CLEAR,
        SCAN_BUTTON,
        CAMERA_BUTTON,
        ALERT_DETAIL,
        CART_CLEAR,
        SOUND_ENABLE,
        AVAILABILITY,
        RECENT,
        LATER,
        UNDERSTOOD,
        TAB_BILLS,
        TAB_TAKEAWAY,
        ALL_CATEGORIES,
        REFUNDS_TITLE,
    ];
    const SHORT_WORDS: [&str; 8] = ["di", "ke", "dari", "dan", "dengan", "atau", "untuk", "yang"];

    #[test]
    fn buttons_are_title_case_with_lowercase_short_words() {
        for label in BUTTONS {
            for (i, word) in label.split_whitespace().enumerate() {
                let first = word.chars().next().unwrap_or(' ');
                if i > 0 && SHORT_WORDS.contains(&word) {
                    continue;
                }
                assert!(first.is_uppercase(), "{label}: {word}");
            }
        }
    }

    #[test]
    fn copy_follows_0_3() {
        let all = [
            LOGIN_TITLE,
            STAFF_CODE,
            STAFF_CODE_HELP,
            LOGIN_SUBMIT_HINT,
            LOCK_HELP,
            SCAN_LABEL,
            SCAN_HELP,
            CAMERA_HINT,
            BILLS_EMPTY_BODY,
            PAY_IDLE,
            CART_EMPTY,
            NICKNAME_HELP,
            MENU_EMPTY,
            SOUND_GATE,
            RECENT_HELP,
            RECENT_EMPTY,
            EMPTY_QUEUED,
            EMPTY_PREPARING,
            EMPTY_READY,
            WAKE_UNSUPPORTED,
        ];
        let banned_ctas = [
            "OK",
            "Submit",
            "Proses",
            "Lanjut Saja",
            "Mulai Sekarang",
            "Klik di Sini",
        ];
        let pronouns = [" kamu", " anda", " Anda", " Kamu"];
        for text in all.iter().chain(BUTTONS.iter()) {
            assert!(
                !text.contains('\u{2014}') && !text.contains('\u{2013}'),
                "{text}"
            );
            assert!(
                !text.contains("Kode Bayar") && !text.contains("kode bayar"),
                "{text}"
            );
            for p in pronouns {
                assert!(
                    !text.contains(p),
                    "staff copy has no second-person pronoun: {text}"
                );
            }
            for cta in banned_ctas {
                assert_ne!(*text, cta);
            }
        }
        assert_eq!(
            habis_reminder(2),
            "2 menu masih Habis sejak kemarin. Periksa lagi?"
        );
        assert_eq!(availability_button(0), "Atur Ketersediaan");
        assert_eq!(availability_button(3), "Atur Ketersediaan (3 Habis)");
        assert_eq!(
            alerts_summary(3),
            "3 pembayaran QRIS terlambat atau ganda. Uang pembeli perlu dikembalikan."
        );
        assert_eq!(tab_voided(1), "1 batal");
        let line = demo_accounts_line(&[
            pos_core::DemoAccount {
                role_label: "Pemilik".into(),
                staff_code: "PEMILIK".into(),
                pin: "111111".into(),
            },
            pos_core::DemoAccount {
                role_label: "Kasir".into(),
                staff_code: "KASIR".into(),
                pin: "222222".into(),
            },
        ]);
        assert_eq!(line, "Akun demo: PEMILIK 111111, KASIR 222222");
    }
}
