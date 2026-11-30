//! Customer copy of this crate (BUILD_SPEC 0.3, 10.1; 02 copy keys as corrected by 10.0; 06
//! C-xx). Error texts are never redefined here: pages render `AppError::message()` or
//! `ErrorCode::message` from pos-core (D-74), and shared labels come from `pos_ui::copy`.
//!
//! Rules every string follows (checked by `copy_follows_the_0_3_rules` below and by the 0.4
//! greps): no U+2014 or U+2013, ranges with "sampai", CTAs that name the outcome in Title Case
//! with lowercase short words, messages in sentence case, "kamu" used sparingly, and no claim
//! that no balance was deducted once a QR code was shown for the order (C-06).

// ---- landing (5.3 `/`) ------------------------------------------------------------------
pub(crate) const LANDING_TITLE: &str = "Pesan Mandiri";
pub(crate) const LANDING_LEAD: &str = "Pindai QR di meja untuk memesan.";
pub(crate) const LANDING_COUNTER: &str = "Pesan bungkus di konter";
pub(crate) const LANDING_EMPTY: &str =
    "Belum ada outlet yang menerima pesanan lewat HP. Silakan pesan langsung di kasir.";
pub(crate) const STAFF_LOGIN: &str = "Masuk Staf";

// ---- table QR recovery (C0) ---------------------------------------------------------------
pub(crate) const ORDER_TAKEAWAY_AT_COUNTER: &str = "Pesan Bungkus di Konter";
pub(crate) const RESCAN_TABLE: &str = "Pindai QR yang tertempel di mejamu dengan kamera HP.";
pub(crate) const ASK_STAFF: &str = "Masih ragu? Tanya petugas kasir.";
pub(crate) const OUTLETS_HEADING: &str = "Pesan bungkus di outlet ini";

// ---- menu (C1) ----------------------------------------------------------------------------
pub(crate) const MENU_PREFIX: &str = "Menu";
pub(crate) const SKIP_MENU: &str = "Lewati ke daftar menu";
pub(crate) const CHIPS_LABEL: &str = "Kategori menu";
pub(crate) const MENU_EMPTY_TITLE: &str = "Menu belum tersedia";
pub(crate) const MENU_EMPTY_BODY: &str =
    "Outlet belum menambahkan menu untuk dipesan lewat QR. Silakan pesan langsung di kasir.";
pub(crate) const RELOAD_MENU: &str = "Muat Ulang Menu";
pub(crate) const HELP_LINE: &str = "Butuh bantuan? Tanya petugas kasir.";
pub(crate) const VIEW_CART: &str = "Lihat Keranjang";
pub(crate) const PAUSED_UNTIL: &str = "Perkiraan dibuka lagi pukul {jam}.";
pub(crate) const PAUSED_BAR: &str = "Pemesanan lewat QR dijeda sementara";
/// 02 `c1.offline` (AC-C1-07): browsing and the cart keep working offline.
pub(crate) const C1_OFFLINE: &str = "Kamu sedang offline. Kamu masih bisa melihat menu dan mengisi keranjang. Pesanan bisa dikirim setelah internet tersambung lagi.";
pub(crate) const CLOSED_BAR_PREFIX: &str = "Pemesanan dibuka";
pub(crate) const OPENS_AGAIN: &str = "Buka lagi";
pub(crate) const TOMORROW: &str = "besok";
pub(crate) const AT: &str = "pukul";

// ---- item sheet (C2) ---------------------------------------------------------------------
pub(crate) const NO_OPTION: &str = "Tidak pakai";
pub(crate) const SOLD_SUFFIX: &str = "Habis";
pub(crate) const NOTE_LABEL: &str = "Catatan untuk dapur (opsional)";
pub(crate) const NOTE_PLACEHOLDER: &str = "Contoh: tanpa daun bawang";
pub(crate) const NOTE_HELP: &str = "Untuk alergi, sampaikan juga ke kasir.";
pub(crate) const NOTE_LABEL_SHORT: &str = "Catatan:";
pub(crate) const ADD_TO_CART: &str = "Tambah ke Keranjang";
pub(crate) const SHEET_SOLD_OUT: &str =
    "Menu ini baru saja habis. Belum ada yang ditambahkan ke keranjang.";
pub(crate) const SOLD_OUT_TODAY_CTA: &str = "Habis Hari Ini";

// ---- cart and checkout (C3) -----------------------------------------------------------------
pub(crate) const CART_TITLE: &str = "Keranjang";
pub(crate) const BACK_TO_MENU: &str = "Kembali ke menu";
pub(crate) const ORDER_FOR: &str = "Pesanan untuk";
pub(crate) const NOT_YOUR_TABLE: &str = "Bukan mejamu? Pindai QR di mejamu.";
pub(crate) const TAKEAWAY_ORDER: &str = "Pesanan bungkus";
pub(crate) const LINES_HEADING: &str = "Daftar pesanan";
pub(crate) const ADD_MORE: &str = "Tambah Menu Lain";
pub(crate) const EDIT: &str = "Ubah";
pub(crate) const MODE_LEGEND: &str = "Cara makan";
pub(crate) const DINE_IN_HELP: &str = "Ambil sendiri di konter saat nomormu dipanggil.";
pub(crate) const TAKEAWAY_HELP: &str =
    "Pesanan dikemas untuk dibawa. Ambil di konter saat nomormu dipanggil.";
pub(crate) const NICK_LABEL: &str = "Nama panggilan (opsional)";
pub(crate) const NICK_PLACEHOLDER: &str = "Contoh: Rina";
pub(crate) const NICK_HELP: &str = "Dipakai untuk menandai pesananmu, tidak tampil di layar antrean, dan dihapus otomatis setelah 30 hari.";
pub(crate) const READ_PRIVACY: &str = "Baca Pemberitahuan Privasi";
pub(crate) const PAY_LEGEND: &str = "Cara bayar";
pub(crate) const QRIS_TITLE: &str = "QRIS";
pub(crate) const QRIS_BODY: &str = "Bayar sekarang dari e-wallet atau m-banking, tanpa biaya tambahan. Lunas terdeteksi otomatis dan pesanan langsung masuk dapur.";
pub(crate) const CASH_TITLE: &str = "Tunai di kasir";
pub(crate) const CASH_BODY: &str = "Kamu dapat kode tagihan. Tunjukkan ke kasir lalu bayar tunai. Pesanan masuk dapur setelah kasir menerima uang.";
pub(crate) const PAY_ERROR: &str = "Pilih QRIS atau Tunai di kasir.";
pub(crate) const TOTALS_HEADING: &str = "Rincian pembayaran";
pub(crate) const COUNTING: &str = "Menghitung Total...";
pub(crate) const CART_EMPTY_TITLE: &str = "Keranjang masih kosong";
pub(crate) const CART_EMPTY_BODY: &str = "Pilih menu dulu, lalu tekan Tambah.";
pub(crate) const SEE_MENU: &str = "Lihat Menu";
pub(crate) const PENDING_TITLE: &str = "Pesanan ini sudah dibuat dan menunggu pembayaran.";
pub(crate) const PENDING_BODY: &str = "Lanjutkan pembayaran agar pesanan masuk dapur.";
pub(crate) const CONTINUE_PAYMENT: &str = "Lanjutkan Pembayaran";

// ---- order document: QRIS (C4) ----------------------------------------------------------------
pub(crate) const QRIS_H1: &str = "Bayar dengan QRIS";
pub(crate) const AMOUNT_NOTE: &str = "Sudah termasuk semua biaya. Biaya tambahan QRIS Rp0.";
pub(crate) const PAY_WITHIN: &str = "Bayar dalam";
pub(crate) const QR_ALT: &str = "Kode QR QRIS untuk membayar {rupiah} ke {payee}";
pub(crate) const DEMO_QR_ALT: &str = "Kode QR contoh simulasi, tidak bisa dibayar";
pub(crate) const PAYEE_LABEL: &str = "Nama penerima di aplikasimu:";
pub(crate) const MERCHANT_CHECK: &str =
    "Pastikan nama merchant di aplikasi pembayaranmu: {merchant}. Total yang dibayar: {rupiah}.";
pub(crate) const SAVE_QR: &str = "Simpan Gambar QR";
pub(crate) const LONG_PRESS: &str = "Atau tekan lama gambar QR untuk menyimpannya.";
pub(crate) const QRIS_STEPS_TITLE: &str = "Cara bayar dari HP ini";
pub(crate) const QRIS_STEPS: [&str; 3] = [
    "Ketuk Simpan Gambar QR.",
    "Buka e-wallet atau m-banking, pilih Bayar atau Scan, lalu pilih gambar QR dari galeri.",
    "Kembali ke halaman ini. Pembayaran terdeteksi otomatis.",
];
pub(crate) const OTHER_PHONE: &str = "Bayar dari HP lain? Pindai QR di atas.";
pub(crate) const WAITING: &str = "Menunggu pembayaran. Dicek otomatis.";
pub(crate) const CHECK_STATUS: &str = "Cek Status Pembayaran";
pub(crate) const TIME_WARNING: &str = "Waktu hampir habis. Kalau belum sempat bayar, kamu bisa membuat QRIS baru setelah waktu habis tanpa memilih menu lagi.";
pub(crate) const CHECKING_LAST: &str = "Memeriksa pembayaran terakhir...";
pub(crate) const CREATING_QRIS: &str = "Membuat QRIS...";
pub(crate) const CREATING_SLOW: &str =
    "Masih menghubungi layanan pembayaran. Kamu juga bisa bayar tunai di kasir.";
/// C4 `qris-error`: the charge failed before any QR existed (`QrisView.qr_shown == false`,
/// 7.2 step 4). The heading of the page; its body is the catalogue text of the payment error
/// (C-07 for GATEWAY_UNAVAILABLE), whose "belum ada saldo terpotong" is honest only here.
pub(crate) const QRIS_FAILED_TITLE: &str = "Pembayaran QRIS belum berhasil";
pub(crate) const RETRY_QRIS: &str = "Coba Buat QRIS Lagi";
/// C7 `final-payment-failed` (02 C7): the charge failed after its QR was shown, so the text
/// claims nothing about the balance (10.0 honesty rule, C-06) and the small print covers a
/// deducted one.
pub(crate) const PAYMENT_FAILED_H1: &str = "Pembayaran gagal";
pub(crate) const PAYMENT_FAILED_BODY: &str = "Pembayaran QRIS ditolak oleh penyedia pembayaran. Pesanan belum masuk ke dapur dan tidak ada pembayaran yang tercatat. Coba bayar lagi atau bayar tunai di kasir.";
pub(crate) const PAYMENT_FAILED_SMALL: &str =
    "Saldo terpotong padahal gagal? Tunjukkan bukti transaksi dari aplikasimu ke kasir.";
pub(crate) const RETRY_PAYMENT: &str = "Coba Bayar Lagi";
pub(crate) const CASH_AT_CASHIER: &str = "Bayar Tunai di Kasir";
/// A failed QRIS action (QRIS_UNAVAILABLE, GATEWAY_UNAVAILABLE, GATEWAY_REJECTED) on an order
/// whose QR may have been shown: the catalogue text says "belum ada saldo terpotong", which
/// 10.0 forbids for that order, so `order.js` shows this C-06 wording instead.
pub(crate) const QRIS_DOWN_AFTER_QR: &str = "QRIS belum bisa dibuat. Pesanan belum masuk dapur. Kalau saldomu sempat terpotong, tunjukkan halaman ini ke kasir agar dicek. Bayar tunai di kasir.";
/// 02 `c4.offline` and `c4.check_disabled` (AC-C4-09): the QR stays, the manual check waits.
pub(crate) const C4_OFFLINE: &str = "Koneksi terputus. Jika kamu sudah membayar, status akan diperbarui otomatis saat internet tersambung lagi. Jangan bayar dua kali.";
pub(crate) const C4_CHECK_DISABLED: &str = "Cek status butuh internet.";
pub(crate) const ORDER_DETAILS: &str = "Lihat rincian pesanan ({n} item)";
pub(crate) const TO_CASH_TITLE: &str = "Ganti ke bayar tunai?";
pub(crate) const TO_CASH_BODY: &str = "QRIS ini akan dibatalkan dan kamu mendapat kode tagihan untuk ditunjukkan ke kasir. Sudah terlanjur bayar QRIS? Jangan ganti, tunggu pembayaran terdeteksi.";
pub(crate) const KEEP_QRIS: &str = "Tetap Bayar QRIS";
pub(crate) const SWITCH_TO_CASH: &str = "Ganti ke Tunai";
pub(crate) const CANCEL_TITLE: &str = "Batalkan pesanan ini?";
pub(crate) const CANCEL_BODY_QRIS: &str = "Pesanan belum masuk dapur. Isi pesanan tetap bisa dipesan lagi dari halaman ini. Sudah terlanjur bayar? Jangan batalkan, tunggu pembayaran terdeteksi.";
pub(crate) const CANCEL_BODY_CASH: &str = "Pesanan belum dibayar dan belum masuk dapur. Isi pesanan tetap bisa dipesan lagi dari halaman ini.";
pub(crate) const GO_BACK: &str = "Kembali";
pub(crate) const DEMO_BODY: &str =
    "Mode demo. QR ini tidak bisa dibayar dengan e-wallet sungguhan.";
pub(crate) const DEMO_SETTLE: &str = "Simulasikan Bayar Berhasil";
pub(crate) const DEMO_FAIL: &str = "Simulasikan Gagal";

// ---- order document: cash bill (C5) -------------------------------------------------------
pub(crate) const CASH_H1: &str = "Tunjukkan kode ini ke kasir";
pub(crate) const BILL_QR_ALT: &str = "Kode QR tagihan {kode}";
pub(crate) const PAY_CASH: &str = "Bayar tunai";
pub(crate) const VALID_UNTIL: &str = "Berlaku sampai pukul {jam}";
pub(crate) const EXTEND: &str = "Tambah Waktu 15 Menit";
pub(crate) const EXTEND_HELP: &str = "Waktu bisa ditambah saat sisa 5 menit atau kurang.";
pub(crate) const EXTEND_LAST: &str =
    "Waktu kode tagihan tidak bisa ditambah lagi. Segera ke kasir.";
pub(crate) const QRIS_DISABLED_NOTICE: &str =
    "QRIS sebelumnya sudah dinonaktifkan. Jangan bayar QRIS lagi untuk pesanan ini.";
pub(crate) const CASH_STEP_1: &str = "Datang ke kasir.";
pub(crate) const CASH_STEP_2: &str = "Tunjukkan kode ini untuk dipindai, atau sebutkan {kode}.";
pub(crate) const CASH_STEP_3: &str = "Bayar {rupiah} tunai.";
pub(crate) const CASH_AFTER: &str =
    "Pesanan masuk dapur setelah kasir menerima uang. Halaman ini berganti otomatis.";
pub(crate) const BRIGHTNESS: &str = "Kode sulit dipindai? Naikkan kecerahan layar.";
/// 02 `c5.screenshot_tip`, shown while offline or reconnecting only, with `c5.offline`.
pub(crate) const SCREENSHOT_TIP: &str =
    "Sinyal lemah? Screenshot halaman ini. Kasir tetap bisa memindai kodenya.";
pub(crate) const C5_OFFLINE: &str = "Koneksi terputus. Kode tagihan tetap bisa ditunjukkan ke kasir. Halaman berganti otomatis setelah internet tersambung lagi.";
pub(crate) const WAKE_ON: &str = "Layar dibuat tetap menyala.";
pub(crate) const WAKE_OFF_ACTION: &str = "Matikan";
pub(crate) const TO_QRIS: &str = "Bayar dengan QRIS";
pub(crate) const TO_QRIS_TITLE: &str = "Ganti ke QRIS?";
pub(crate) const TO_QRIS_BODY: &str = "Kode tagihan tunai akan dibatalkan. Setelah ini, jangan bayar tunai di kasir untuk pesanan ini.";
pub(crate) const KEEP_CASH: &str = "Tetap Bayar Tunai";
pub(crate) const SWITCH_TO_QRIS: &str = "Ganti ke QRIS";

// ---- order document: tracking (C6) ----------------------------------------------------------
pub(crate) const SKIP_ORDER: &str = "Lewati ke status pesanan";
pub(crate) const PAID_QRIS: &str = "Pembayaran berhasil. Pesananmu masuk antrean dapur.";
pub(crate) const PAID_CASH: &str = "Pembayaran tunai diterima. Pesananmu masuk antrean dapur.";
pub(crate) const H1_QUEUED: &str = "Menunggu giliran dapur";
pub(crate) const H1_PREPARING: &str = "Pesanan sedang disiapkan";
pub(crate) const H1_READY: &str = "Pesanan siap diambil";
pub(crate) const H1_COMPLETED: &str = "Pesanan selesai";
pub(crate) const CTX_TAKEAWAY: &str = "Bungkus, ambil di konter";
pub(crate) const ON_BEHALF: &str = "Atas nama {nama}";
pub(crate) const AHEAD: &str = "Ada {n} pesanan sebelum kamu.";
pub(crate) const AHEAD_ZERO: &str = "Pesananmu berikutnya yang disiapkan.";
pub(crate) const STEP_PAID: &str = "Lunas";
pub(crate) const STEP_PREPARING: &str = "Disiapkan";
pub(crate) const STEP_READY: &str = "Siap Diambil";
pub(crate) const STEP_DONE: &str = "Selesai";
pub(crate) const PICKUP_DEFAULT: &str =
    "Saat {kode} tampil di layar antrean, ambil pesanan di konter pengambilan.";
pub(crate) const READY_TITLE: &str = "{kode} siap diambil";
pub(crate) const READY_BODY: &str =
    "Ambil di konter pengambilan sekarang. Tunjukkan nomor ini ke petugas.";
pub(crate) const STOP_SOUND: &str = "Matikan Bunyi";
pub(crate) const NOTIFY_TITLE: &str = "Biar tidak ketinggalan panggilan";
pub(crate) const SOUND_ENABLE: &str = "Aktifkan Bunyi dan Getar";
pub(crate) const SOUND_TEST: &str = "Tes Bunyi";
pub(crate) const NOTIF_LABEL: &str = "Notifikasi di HP";
pub(crate) const NOTIF_ENABLE: &str = "Aktifkan Notifikasi";
pub(crate) const WAKE_LABEL: &str = "Biarkan layar menyala";
pub(crate) const WAKE_HELP: &str = "Membantu bunyi tetap terdengar. Baterai lebih cepat berkurang.";
pub(crate) const REDUNDANCY: &str = "Nomor {kode} juga dipanggil di layar antrean.";
pub(crate) const FORGET_NAME: &str = "Hapus Nama dari Pesanan Ini";
pub(crate) const FORGET_TITLE: &str = "Hapus nama dari pesanan ini?";
pub(crate) const FORGET_BODY: &str = "Nama panggilan dihapus dari pesanan ini dan dari layar kasir. Pesanan dan pembayaran tidak berubah.";
pub(crate) const FORGET_CONFIRM: &str = "Hapus Nama";
pub(crate) const ORDER_AGAIN: &str = "Pesan Lagi";
pub(crate) const ENJOY: &str = "Selamat menikmati!";
pub(crate) const DETAILS_PAID: &str = "Rincian pesanan ({n} item)";
pub(crate) const LATE_PENDING: &str = "Pembayaran QRIS masuk setelah pesanan dibatalkan. Uangmu tercatat dan akan dikembalikan. Tunjukkan halaman ini ke kasir.";
pub(crate) const LATE_REFUNDED: &str = "Pembayaran QRIS masuk setelah pesanan dibatalkan. Uangmu sudah dikembalikan. Simpan halaman ini sebagai bukti.";
pub(crate) const DOUBLE_PENDING: &str = "Pembayaran QRIS masuk lagi setelah pesanan ini lunas. Uangmu tercatat dan akan dikembalikan. Tunjukkan halaman ini ke kasir.";
pub(crate) const DOUBLE_REFUNDED: &str = "Pembayaran QRIS masuk lagi setelah pesanan ini lunas. Uangmu sudah dikembalikan. Simpan halaman ini sebagai bukti.";
pub(crate) const SHOW_PROOF: &str = "Tampilkan Bukti Bayar";
pub(crate) const PROOF_AMOUNT: &str = "Jumlah";
pub(crate) const PROOF_TIME: &str = "Waktu masuk";
pub(crate) const PROOF_REF: &str = "Ref. pembayaran";
pub(crate) const PROOF_STATUS: &str = "Status";
pub(crate) const REFUND_WAITING: &str = "Menunggu dikembalikan";
pub(crate) const REFUND_DONE: &str = "Sudah dikembalikan";

// ---- order document: final states (C7) ------------------------------------------------------
pub(crate) const QRIS_EXPIRED_H1: &str = "Waktu pembayaran habis";
/// C-06, exact (10.0 correction; 06 SEC-23).
pub(crate) const QRIS_EXPIRED_BODY: &str = "Waktu bayar QRIS habis. Pesanan belum masuk dapur. Kalau saldomu sempat terpotong, tunjukkan halaman ini ke kasir agar dicek.";
pub(crate) const NEW_QRIS: &str = "Buat QRIS Baru";
pub(crate) const EDIT_ORDER: &str = "Ubah Pesanan";
pub(crate) const CASH_EXPIRED_H1: &str = "Kode tagihan kedaluwarsa";
pub(crate) const CASH_EXPIRED_BODY: &str = "Kode tagihan sudah tidak berlaku. Pesanan belum masuk dapur dan belum ada pembayaran yang tercatat. Buat kode baru tanpa memilih menu lagi.";
pub(crate) const NEW_BILL: &str = "Buat Kode Tagihan Baru";
pub(crate) const CANCELLED_H1: &str = "Pesanan dibatalkan";
pub(crate) const CANCELLED_BY_YOU_QRIS: &str = "Kamu membatalkan pesanan ini sebelum pembayaran tercatat. Kalau saldomu sempat terpotong, tunjukkan halaman ini ke kasir agar dicek.";
pub(crate) const CANCELLED_BY_YOU_CASH: &str = "Kamu membatalkan pesanan ini sebelum dibayar. Tidak ada pembayaran yang tercatat untuk pesanan ini.";
pub(crate) const CANCELLED_BY_CASHIER: &str = "Kasir membatalkan pesanan ini sebelum pembayaran tercatat. Tanyakan ke kasir jika ada yang keliru.";
pub(crate) const BALANCE_CHECK: &str =
    "Kalau saldomu sempat terpotong, tunjukkan halaman ini ke kasir agar dicek.";
pub(crate) const ORDER_THESE_AGAIN: &str = "Pesan Ulang Menu Ini";
pub(crate) const VOIDED_H1: &str = "Pesanan dibatalkan outlet";
pub(crate) const VOIDED_BODY: &str = "Maaf, outlet membatalkan pesanan {kode} setelah dibayar.";
pub(crate) const VOID_REASON: &str = "Alasan: {alasan}.";
pub(crate) const REFUND_PENDING: &str =
    "Uangmu sedang dikembalikan. Tunjukkan halaman ini ke kasir untuk pengembalian uang {rupiah}.";
pub(crate) const REFUNDED_AT: &str = "Uang sudah dikembalikan pukul {jam}.";
pub(crate) const LATE_H1: &str = "Pembayaran masuk setelah pesanan dibatalkan";
pub(crate) const REPLACED_H1: &str = "Pesanan ini sudah diganti";
/// 10.1 C5: the cashier's "Buat Ulang Tagihan" replaced an expired cash bill.
pub(crate) const REPLACED_CASH: &str = "Kasir membuat tagihan baru untuk pesananmu.";
pub(crate) const REPLACED_CASH_BODY: &str =
    "Tagihan lama ini tidak berlaku lagi. Bayar dengan kode di tagihan baru.";
pub(crate) const REPLACED_QRIS: &str =
    "Pesanan ini sudah diganti dengan pesanan baru. Pesanan lama ini tidak bisa dibayar lagi.";
pub(crate) const SEE_NEW_ORDER: &str = "Lihat Pesanan Baru";
pub(crate) const UNKNOWN_H1: &str = "Status pesanan tidak dikenali";
pub(crate) const ORDERED_ITEMS: &str = "Lihat menu yang dipesan ({n} item)";
pub(crate) const CLOSED_INFO: &str = "Pemesanan lewat QR sedang ditutup";
pub(crate) const UNKNOWN_BODY: &str = "Halaman ini belum bisa menampilkan status pesananmu. Tunjukkan halaman ini ke kasir untuk dicek.";

// ---- receipt (C9) ------------------------------------------------------------------------------
pub(crate) const RECEIPT_H1: &str = "Struk digital";
pub(crate) const SAVE_PDF: &str = "Simpan sebagai PDF";
pub(crate) const SHARE: &str = "Bagikan";
pub(crate) const ROW_QUEUE: &str = "Nomor antrean";
pub(crate) const ROW_DATE: &str = "Tanggal";
pub(crate) const ROW_TABLE: &str = "Meja";
pub(crate) const ROW_MODE: &str = "Cara makan";
pub(crate) const LINES_CAPTION: &str = "Daftar menu yang dibayar";
pub(crate) const COL_QTY: &str = "Jumlah";
pub(crate) const COL_ITEM: &str = "Menu";
pub(crate) const COL_PRICE: &str = "Harga";
pub(crate) const PAID_WITH_QRIS: &str = "Dibayar dengan QRIS";
pub(crate) const PAID_IN_CASH: &str = "Dibayar tunai";
pub(crate) const CASH_RECEIVED: &str = "Uang diterima";
pub(crate) const CHANGE: &str = "Kembalian";
pub(crate) const PAYMENT_REF: &str = "Ref.";
pub(crate) const RECEIPT_VOIDED: &str = "Dibatalkan oleh outlet setelah dibayar.";
pub(crate) const RECEIPT_REFUND_PENDING: &str =
    "Pengembalian uang {rupiah}: tunjukkan struk ini ke kasir.";
pub(crate) const RECEIPT_REFUND_DONE: &str =
    "Uang {rupiah} sudah dikembalikan pada {tanggal} pukul {jam}.";
pub(crate) const PAPERLESS: &str = "Struk ini tidak dicetak untuk mengurangi sampah kertas.";
pub(crate) const SEE_ORDER_STATUS: &str = "Lihat Status Pesanan";

// ---- history (C8) ------------------------------------------------------------------------------
pub(crate) const HISTORY_H1: &str = "Riwayat pesanan";
pub(crate) const DEVICE_NOTE: &str = "Tersimpan di HP ini saja.";
pub(crate) const SECTION_ACTIVE: &str = "Sedang berjalan";
pub(crate) const SECTION_PAST: &str = "Sebelumnya";
pub(crate) const REFRESH_STATUS: &str = "Perbarui Status";
pub(crate) const HISTORY_EMPTY_TITLE: &str = "Belum ada riwayat pesanan";
pub(crate) const HISTORY_EMPTY_BODY: &str = "Pesanan yang kamu buat dari HP ini akan muncul di sini. Untuk mulai memesan, pindai QR di meja.";
pub(crate) const CLEAR_HISTORY: &str = "Hapus Riwayat di HP Ini";
pub(crate) const CLEAR_TITLE: &str = "Hapus riwayat di HP ini?";
pub(crate) const CLEAR_BODY: &str = "Pesanan tetap tercatat di outlet. Kamu tidak bisa membuka halaman pesanan ini lagi dari riwayat. Nama panggilan yang tersimpan di HP ini juga dihapus.";
pub(crate) const CLEAR_CONFIRM: &str = "Hapus Riwayat";
pub(crate) const KEEP: &str = "Batal";
pub(crate) const ESTIMATE: &str = "Perkiraan";
pub(crate) const TODAY_AT: &str = "Hari ini {jam}";
pub(crate) const YESTERDAY_AT: &str = "Kemarin {jam}";
pub(crate) const LINK_COPIED: &str = "Tautan struk disalin.";
pub(crate) const LINK_COPY_FAILED: &str =
    "Tautan struk belum tersalin. Salin alamat halaman ini dari kolom alamat browser.";

// ---- offline (02 4.4 with the 10.0 correction) ---------------------------------------------------
pub(crate) const OFFLINE_H1: &str = "Kamu sedang offline";
pub(crate) const OFFLINE_BODY: &str =
    "Halaman ini butuh internet. Pesanan baru belum bisa dikirim tanpa internet.";
pub(crate) const OFFLINE_LIST: &str = "Pesanan terakhir di HP ini";
pub(crate) const OFFLINE_STATUS_NOTE: &str = "Status terbaru tampil saat internet tersambung lagi.";
pub(crate) const OFFLINE_PAID_NOTE: &str = "Jika sudah membayar, status diperbarui otomatis saat internet tersambung lagi. Jangan bayar dua kali.";
pub(crate) const OFFLINE_CASHIER: &str = "Butuh cepat? Pesan langsung di kasir.";

// ---- privacy (10.1 C10, exact) -------------------------------------------------------------------
pub(crate) const PRIVACY_TITLE: &str = "Pemberitahuan Privasi";
pub(crate) const PRIVACY_WHO_H: &str = "Siapa yang bertanggung jawab";
pub(crate) const PRIVACY_WHO: &str = "Data pesananmu dikelola oleh {nama outlet} sebagai pengendali data. Server ini dijalankan untuk {nama outlet} sebagai prosesor data. Pembayaran QRIS diproses oleh Midtrans sebagai penyedia jasa pembayaran terpisah. Midtrans hanya menerima nomor referensi pembayaran dan jumlah yang dibayar.";
pub(crate) const PRIVACY_ANY_OUTLET: &str = "outlet tempat kamu memesan";
pub(crate) const PRIVACY_DATA_H: &str = "Data yang kami simpan";
pub(crate) const PRIVACY_DATA: &str = "Isi pesanan, nama panggilan bila kamu mengisinya, catatan untuk dapur, status pembayaran, dan kode acak di browser untuk mencegah pesanan palsu. Kami tidak meminta akun, nomor HP, email, atau lokasi, dan tidak memakai pelacak atau skrip pihak ketiga.";
pub(crate) const PRIVACY_WHY_H: &str = "Untuk apa";
pub(crate) const PRIVACY_WHY: &str = "Untuk membuat dan menyiapkan pesananmu, memanggil nomor antrean, dan menyusun laporan penjualan outlet.";
pub(crate) const PRIVACY_NEVER_H: &str = "Yang tidak pernah tampil";
pub(crate) const PRIVACY_NEVER: &str =
    "Nama panggilan dan catatan tidak tampil di layar antrean dan tidak masuk laporan penjualan.";
pub(crate) const PRIVACY_HOW_LONG_H: &str = "Berapa lama";
pub(crate) const PRIVACY_HOW_LONG: &str = "Nama panggilan, catatan, dan kode browser dihapus otomatis 30 hari setelah tanggal pesanan. Total penjualan tetap disimpan untuk pembukuan outlet.";
pub(crate) const PRIVACY_WHERE_H: &str = "Di mana disimpan";
pub(crate) const PRIVACY_WHERE: &str = "Data disimpan di server yang berlokasi di {lokasi}.";
pub(crate) const PRIVACY_RIGHTS_H: &str = "Hak kamu";
pub(crate) const PRIVACY_RIGHTS: &str = "Kamu bisa menghapus nama dari pesanan lewat tombol Hapus Nama dari Pesanan Ini di halaman pesanan. Untuk pertanyaan atau permintaan lain, hubungi {kontak}.";
pub(crate) const PRIVACY_ANY_CONTACT: &str = "kasir outlet";

/// Replaces `{key}` with `value` (copy templates of this module).
pub(crate) fn fill(template: &str, key: &str, value: &str) -> String {
    template.replace(&format!("{{{key}}}"), value)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every constant of this module, for the rule checks.
    fn all() -> Vec<&'static str> {
        let mut v = vec![
            LANDING_TITLE,
            LANDING_LEAD,
            LANDING_COUNTER,
            LANDING_EMPTY,
            STAFF_LOGIN,
            ORDER_TAKEAWAY_AT_COUNTER,
            RESCAN_TABLE,
            ASK_STAFF,
            OUTLETS_HEADING,
            MENU_PREFIX,
            SKIP_MENU,
            CHIPS_LABEL,
            MENU_EMPTY_TITLE,
            MENU_EMPTY_BODY,
            RELOAD_MENU,
            HELP_LINE,
            VIEW_CART,
            PAUSED_UNTIL,
            PAUSED_BAR,
            CLOSED_BAR_PREFIX,
            OPENS_AGAIN,
            NO_OPTION,
            SOLD_SUFFIX,
            NOTE_LABEL,
            NOTE_PLACEHOLDER,
            NOTE_HELP,
            ADD_TO_CART,
            SHEET_SOLD_OUT,
            SOLD_OUT_TODAY_CTA,
            CART_TITLE,
            BACK_TO_MENU,
            NOT_YOUR_TABLE,
            LINES_HEADING,
            ADD_MORE,
            EDIT,
            MODE_LEGEND,
            DINE_IN_HELP,
            TAKEAWAY_HELP,
            NICK_LABEL,
            NICK_HELP,
            READ_PRIVACY,
            PAY_LEGEND,
            QRIS_BODY,
            CASH_TITLE,
            CASH_BODY,
            PAY_ERROR,
            TOTALS_HEADING,
            COUNTING,
            CART_EMPTY_TITLE,
            CART_EMPTY_BODY,
            SEE_MENU,
            PENDING_TITLE,
            PENDING_BODY,
            CONTINUE_PAYMENT,
            QRIS_H1,
            AMOUNT_NOTE,
            PAY_WITHIN,
            QR_ALT,
            DEMO_QR_ALT,
            PAYEE_LABEL,
            MERCHANT_CHECK,
            SAVE_QR,
            LONG_PRESS,
            QRIS_STEPS_TITLE,
            OTHER_PHONE,
            WAITING,
            CHECK_STATUS,
            TIME_WARNING,
            CHECKING_LAST,
            CREATING_QRIS,
            CREATING_SLOW,
            QRIS_FAILED_TITLE,
            RETRY_QRIS,
            PAYMENT_FAILED_H1,
            PAYMENT_FAILED_BODY,
            PAYMENT_FAILED_SMALL,
            RETRY_PAYMENT,
            CASH_AT_CASHIER,
            QRIS_DOWN_AFTER_QR,
            C4_OFFLINE,
            C4_CHECK_DISABLED,
            C1_OFFLINE,
            ORDER_DETAILS,
            TO_CASH_TITLE,
            TO_CASH_BODY,
            KEEP_QRIS,
            SWITCH_TO_CASH,
            CANCEL_TITLE,
            CANCEL_BODY_QRIS,
            CANCEL_BODY_CASH,
            GO_BACK,
            DEMO_BODY,
            DEMO_SETTLE,
            DEMO_FAIL,
            CASH_H1,
            BILL_QR_ALT,
            PAY_CASH,
            VALID_UNTIL,
            EXTEND,
            EXTEND_HELP,
            EXTEND_LAST,
            QRIS_DISABLED_NOTICE,
            CASH_STEP_1,
            CASH_STEP_2,
            CASH_STEP_3,
            CASH_AFTER,
            BRIGHTNESS,
            SCREENSHOT_TIP,
            C5_OFFLINE,
            WAKE_ON,
            WAKE_OFF_ACTION,
            TO_QRIS,
            TO_QRIS_TITLE,
            TO_QRIS_BODY,
            KEEP_CASH,
            SWITCH_TO_QRIS,
            SKIP_ORDER,
            PAID_QRIS,
            PAID_CASH,
            H1_QUEUED,
            H1_PREPARING,
            H1_READY,
            H1_COMPLETED,
            CTX_TAKEAWAY,
            ON_BEHALF,
            AHEAD,
            AHEAD_ZERO,
            STEP_PAID,
            STEP_PREPARING,
            STEP_READY,
            STEP_DONE,
            PICKUP_DEFAULT,
            READY_TITLE,
            READY_BODY,
            STOP_SOUND,
            NOTIFY_TITLE,
            SOUND_ENABLE,
            SOUND_TEST,
            NOTIF_LABEL,
            NOTIF_ENABLE,
            WAKE_LABEL,
            WAKE_HELP,
            REDUNDANCY,
            FORGET_NAME,
            FORGET_TITLE,
            FORGET_BODY,
            FORGET_CONFIRM,
            ORDER_AGAIN,
            ENJOY,
            DETAILS_PAID,
            LATE_PENDING,
            LATE_REFUNDED,
            DOUBLE_PENDING,
            DOUBLE_REFUNDED,
            SHOW_PROOF,
            PROOF_AMOUNT,
            PROOF_TIME,
            PROOF_REF,
            PROOF_STATUS,
            REFUND_WAITING,
            REFUND_DONE,
            QRIS_EXPIRED_H1,
            QRIS_EXPIRED_BODY,
            NEW_QRIS,
            EDIT_ORDER,
            CASH_EXPIRED_H1,
            CASH_EXPIRED_BODY,
            NEW_BILL,
            CANCELLED_H1,
            CANCELLED_BY_YOU_QRIS,
            CANCELLED_BY_YOU_CASH,
            CANCELLED_BY_CASHIER,
            BALANCE_CHECK,
            ORDER_THESE_AGAIN,
            VOIDED_H1,
            VOIDED_BODY,
            VOID_REASON,
            REFUND_PENDING,
            REFUNDED_AT,
            LATE_H1,
            REPLACED_H1,
            REPLACED_CASH,
            REPLACED_CASH_BODY,
            REPLACED_QRIS,
            SEE_NEW_ORDER,
            UNKNOWN_H1,
            UNKNOWN_BODY,
            RECEIPT_H1,
            SAVE_PDF,
            SHARE,
            ROW_QUEUE,
            ROW_DATE,
            ROW_TABLE,
            ROW_MODE,
            LINES_CAPTION,
            COL_QTY,
            COL_ITEM,
            COL_PRICE,
            PAID_WITH_QRIS,
            PAID_IN_CASH,
            CASH_RECEIVED,
            CHANGE,
            PAYMENT_REF,
            RECEIPT_VOIDED,
            RECEIPT_REFUND_PENDING,
            RECEIPT_REFUND_DONE,
            PAPERLESS,
            SEE_ORDER_STATUS,
            HISTORY_H1,
            DEVICE_NOTE,
            SECTION_ACTIVE,
            SECTION_PAST,
            REFRESH_STATUS,
            HISTORY_EMPTY_TITLE,
            HISTORY_EMPTY_BODY,
            CLEAR_HISTORY,
            CLEAR_TITLE,
            CLEAR_BODY,
            CLEAR_CONFIRM,
            KEEP,
            OFFLINE_H1,
            OFFLINE_BODY,
            OFFLINE_LIST,
            OFFLINE_STATUS_NOTE,
            OFFLINE_PAID_NOTE,
            OFFLINE_CASHIER,
            PRIVACY_TITLE,
            PRIVACY_WHO_H,
            PRIVACY_WHO,
            PRIVACY_ANY_OUTLET,
            PRIVACY_DATA_H,
            PRIVACY_DATA,
            PRIVACY_WHY_H,
            PRIVACY_WHY,
            PRIVACY_NEVER_H,
            PRIVACY_NEVER,
            PRIVACY_HOW_LONG_H,
            PRIVACY_HOW_LONG,
            PRIVACY_WHERE_H,
            PRIVACY_WHERE,
            PRIVACY_RIGHTS_H,
            PRIVACY_RIGHTS,
            PRIVACY_ANY_CONTACT,
            NOTE_LABEL_SHORT,
            ORDERED_ITEMS,
            CLOSED_INFO,
            TOMORROW,
            AT,
            ORDER_FOR,
            TAKEAWAY_ORDER,
            NICK_PLACEHOLDER,
            QRIS_TITLE,
            TODAY_AT,
            YESTERDAY_AT,
            LINK_COPIED,
            LINK_COPY_FAILED,
            ESTIMATE,
        ];
        v.extend(QRIS_STEPS);
        v
    }

    /// Button labels: Title Case with lowercase short words (0.3).
    const BUTTONS: [&str; 43] = [
        STAFF_LOGIN,
        ORDER_TAKEAWAY_AT_COUNTER,
        RELOAD_MENU,
        VIEW_CART,
        ADD_TO_CART,
        SOLD_OUT_TODAY_CTA,
        ADD_MORE,
        EDIT,
        SEE_MENU,
        CONTINUE_PAYMENT,
        SAVE_QR,
        CHECK_STATUS,
        RETRY_QRIS,
        RETRY_PAYMENT,
        CASH_AT_CASHIER,
        KEEP_QRIS,
        SWITCH_TO_CASH,
        GO_BACK,
        DEMO_SETTLE,
        DEMO_FAIL,
        EXTEND,
        TO_QRIS,
        KEEP_CASH,
        SWITCH_TO_QRIS,
        STOP_SOUND,
        SOUND_ENABLE,
        SOUND_TEST,
        NOTIF_ENABLE,
        FORGET_NAME,
        FORGET_CONFIRM,
        ORDER_AGAIN,
        SHOW_PROOF,
        NEW_QRIS,
        EDIT_ORDER,
        NEW_BILL,
        ORDER_THESE_AGAIN,
        SEE_NEW_ORDER,
        SAVE_PDF,
        SHARE,
        SEE_ORDER_STATUS,
        REFRESH_STATUS,
        CLEAR_HISTORY,
        CLEAR_CONFIRM,
    ];

    #[test]
    fn copy_follows_the_0_3_rules() {
        for text in all() {
            assert!(
                !text.contains('\u{2014}') && !text.contains('\u{2013}'),
                "dash in {text:?}"
            );
            assert!(!text.contains("Kode Bayar"), "0.3: kode tagihan, {text:?}");
            for banned in ["OK", "Submit", "Proses"] {
                assert!(
                    !text
                        .split(|c: char| !c.is_alphanumeric())
                        .any(|w| w == banned),
                    "banned CTA {banned:?} in {text:?}"
                );
            }
            for banned in ["Lanjut Saja", "Mulai Sekarang", "Klik di Sini"] {
                assert!(!text.contains(banned), "banned CTA {banned:?} in {text:?}");
            }
            assert!(
                !text.contains("tidak ada saldo terpotong")
                    && !text.contains("belum ada saldo terpotong"),
                "C-06 honesty rule: {text:?}"
            );
        }
        // 0.3 lists the short function words; "sebagai" keeps the exact 10.1 C9 label
        // "Simpan sebagai PDF" (a preposition like "dengan").
        let small = [
            "di", "ke", "dari", "dan", "dengan", "atau", "untuk", "yang", "sebagai",
        ];
        for label in BUTTONS {
            for (i, word) in label.split(' ').enumerate() {
                if i > 0 && small.contains(&word) {
                    continue;
                }
                let first = word.chars().next().unwrap_or('A');
                assert!(
                    first.is_uppercase() || first.is_ascii_digit(),
                    "Title Case: {label:?}"
                );
            }
        }
    }

    #[test]
    fn fill_replaces_every_occurrence() {
        assert_eq!(
            fill(PRIVACY_WHO, "nama outlet", "Kantin Demo")
                .matches("Kantin Demo")
                .count(),
            2
        );
        assert_eq!(
            fill(VALID_UNTIL, "jam", "10.30"),
            "Berlaku sampai pukul 10.30"
        );
    }
}
