//! Shared Bahasa Indonesia copy (DESIGN 9, BUILD_SPEC 9.7): status labels of 3.3, shell,
//! session and device-preference strings, page error titles, the flash messages of the no-JS
//! admin forms ([`flash`](mod@flash), 5.1) and the labels used on more than one surface.
//!
//! Rules every string here follows (tested in this module): no em dash or en dash; buttons in
//! Title Case with short function words in lowercase; messages in sentence case; errors say what
//! happened, then the money or order status, then the next step; staff copy uses no
//! second-person pronoun (03 0.3); customer copy uses "kamu" sparingly (02 0.2). Error *messages*
//! themselves live only in `pos_core::error` (5.8, D-74: `ErrorCode::message(ErrorSurface)` and
//! [`render_message`], re-exported here with [`ErrorSurface`]); this module adds the page titles
//! and action labels around them and never redefines a message.

use pos_core::{
    AppError, CancelReason, Channel, ErrorCode, OrderStatus, PaymentMethod, PaymentStatus, Role,
    ServiceMode,
};

use crate::Surface;

/// The two wordings of the 5.8 catalogue (`Customer`, `Staff`) and the function that renders a
/// code's message for one of them, filling `{x}` from `details` or falling back to the
/// placeholder-free text (re-exported from `pos_core::error`, the only owner of the strings,
/// D-74). `Surface::Staff` reads the staff wording; customer and TV pages the customer one.
pub use pos_core::error::{ErrorSurface, render_message};

/// Who reads a status label: customers see "Menunggu Dapur", staff see "Antre" (BUILD_SPEC 3.3
/// draft label table, 02 2.3, 03 2.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Audience {
    /// The buyer's phone (customer PWA).
    Customer,
    /// Cashier, kitchen and admin screens.
    Staff,
}

/// Order status label for an audience.
pub fn order_status_label(status: OrderStatus, audience: Audience) -> &'static str {
    match (status, audience) {
        (OrderStatus::PendingPayment, _) => "Menunggu Bayar",
        (OrderStatus::Queued, Audience::Customer) => "Menunggu Dapur",
        (OrderStatus::Queued, Audience::Staff) => "Antre",
        (OrderStatus::Preparing, _) => "Disiapkan",
        (OrderStatus::Ready, _) => "Siap Diambil",
        (OrderStatus::Completed, _) => "Selesai",
        (OrderStatus::Cancelled, _) => "Dibatalkan",
        (OrderStatus::Voided, Audience::Customer) => "Dibatalkan Outlet",
        (OrderStatus::Voided, Audience::Staff) => "Void",
    }
}

/// Staff label of an order status that also knows why a cancelled order was cancelled (3.3:
/// "Dibatalkan", or "Kedaluwarsa" when the deadline passed); every other status reads as
/// [`order_status_label`] for [`Audience::Staff`]. The match lists every status and reason
/// (3.3: no wildcard arm on a business enum), so a new variant has to be placed here.
pub fn staff_order_status_label(
    status: OrderStatus,
    cancel_reason: Option<CancelReason>,
) -> &'static str {
    match (status, cancel_reason) {
        (OrderStatus::Cancelled, Some(CancelReason::Expired)) => EXPIRED,
        (OrderStatus::Cancelled, None | Some(CancelReason::Customer | CancelReason::Cashier))
        | (
            OrderStatus::PendingPayment
            | OrderStatus::Queued
            | OrderStatus::Preparing
            | OrderStatus::Ready
            | OrderStatus::Completed
            | OrderStatus::Voided,
            None | Some(CancelReason::Customer | CancelReason::Cashier | CancelReason::Expired),
        ) => order_status_label(status, Audience::Staff),
    }
}

/// Staff label of a cancellation by the deadline (3.3).
pub const EXPIRED: &str = "Kedaluwarsa";

/// Payment status label (the same words for every audience).
pub fn payment_status_label(status: PaymentStatus) -> &'static str {
    match status {
        PaymentStatus::Unpaid => "Belum Dibayar",
        PaymentStatus::Pending => "Menunggu Bayar",
        PaymentStatus::Paid => "Lunas",
        PaymentStatus::Expired => "Kedaluwarsa",
        PaymentStatus::Failed => "Ditolak",
        PaymentStatus::Refunded => "Dikembalikan",
    }
}

/// Service mode label: customers read "Makan di sini", staff "Makan di tempat" (02 0.3, 03 2.9).
pub fn service_mode_label(mode: ServiceMode, audience: Audience) -> &'static str {
    match (mode, audience) {
        (ServiceMode::DineIn, Audience::Customer) => "Makan di sini",
        (ServiceMode::DineIn, Audience::Staff) => "Makan di tempat",
        (ServiceMode::Takeaway, _) => "Bungkus",
    }
}

/// Order channel label (staff only; customers never see channels).
pub fn channel_label(channel: Channel) -> &'static str {
    match channel {
        Channel::QrTable => "QR Meja",
        Channel::QrCounter => "QR Konter",
        Channel::Cashier => "Kasir",
    }
}

/// Payment method label.
pub fn payment_method_label(method: PaymentMethod) -> &'static str {
    match method {
        PaymentMethod::Qris => "QRIS",
        PaymentMethod::Cash => "Tunai",
    }
}

/// Role label (Pemilik, Manajer, Kasir, Dapur).
pub fn role_label(role: Role) -> &'static str {
    role.label_id()
}

/// Availability words of the Ada/Habis switch and chip (03 2.9).
pub const AVAILABLE: &str = "Ada";
/// Availability word for a sold-out item or option.
pub const SOLD_OUT: &str = "Habis";
/// Sold-out label on a customer menu card (DESIGN 7.3).
pub const SOLD_OUT_TODAY: &str = "Habis hari ini";

/// Skip link, the first focusable element of every page (WCAG 2.4.1).
pub const SKIP_TO_CONTENT: &str = "Lewati ke konten utama";
/// "Simulator gateway active" chip on every staff page (03 S1.3).
pub const MODE_SIMULATION: &str = "Mode Simulasi";
/// "QR ordering closed" chip (03 S1.3).
pub const QR_ORDERS_CLOSED: &str = "Pesanan QR Ditutup";
/// Connection chip: live.
pub const CONNECTED: &str = "Terhubung";
/// Connection chip: reconnecting.
pub const CONNECTING: &str = "Menyambung\u{2026}";
/// Connection chip: disconnected.
pub const DISCONNECTED: &str = "Terputus";
/// Connection banner before the last update time is known (06 C-25 without the time).
pub const RECONNECTING_BANNER: &str =
    "Menyambungkan ulang. Data di layar mungkin belum yang terbaru.";
/// Toast after a reconnect (03 S1.5).
pub const RECONNECTED: &str = "Tersambung lagi. Data sudah diperbarui.";
/// Demo label (DESIGN 9).
pub const DEMO_LABEL: &str = "[Contoh Simulasi]";
/// Demo banner body (06 C-26, after the label).
pub const DEMO_BANNER: &str = "Mode demo aktif: pembayaran tidak sungguhan dan data bisa dihapus.";
/// Accessible name of the demo banner's region landmark, so the banner sits inside a landmark
/// wherever a shell renders it (BUILD_SPEC 13.4 axe baseline; pos-web-customer UX-19).
pub const DEMO_REGION_LABEL: &str = "Mode demo";
/// Accessible name of `#toast-region` while it holds a toast: `toast.js` reads it from the
/// region's `data-label` and sets it with `role="region"` (axe `region`, BUILD_SPEC 13.4;
/// pos-web-customer request L-03).
pub const TOAST_REGION_LABEL: &str = "Pemberitahuan";

/// Idle-lock overlay title (06 C-18).
pub const LOCK_TITLE: &str = "Layar dikunci";
/// Idle-lock overlay body: the 5.8 SESSION_LOCKED message (06 C-18), read from pos-core, the only
/// owner of the catalogue strings (D-74).
pub fn lock_body() -> &'static str {
    ErrorCode::SessionLocked.message(ErrorSurface::Staff)
}
/// Idle-lock unlock button (06 C-18).
pub const LOCK_UNLOCK: &str = "Buka dengan PIN";
/// Switch user from the lock overlay (03 S1.5; Title Case of 0.3: "sebagai" is not one of the
/// lowercase short words). Ends the locked session like "Keluar" (POST /staff/logout).
pub const LOCK_SWITCH_USER: &str = "Masuk Sebagai Staf Lain";
/// PIN field of the lock overlay: wrong length (no request is sent).
pub const LOCK_PIN_FORMAT: &str =
    "PIN terdiri dari 6 angka. Layar masih terkunci. Periksa PIN lalu coba lagi.";
/// Busy label of the unlock button.
pub const LOCK_BUSY: &str = "Memeriksa PIN\u{2026}";
/// Announced after a good PIN (03 S1.5).
pub const UNLOCKED: &str = "Layar terbuka. Lanjutkan pekerjaan.";
/// Title of the session-ended dialog (06 C-19).
pub const SESSION_ENDED_TITLE: &str = "Sesi berakhir";
/// Session ended after 12 hours: the 5.8 SESSION_EXPIRED message (06 C-19), from pos-core
/// (D-74). Shown only for SESSION_EXPIRED and the stream's `session.ended` reason `expired`.
pub fn session_expired_body() -> &'static str {
    ErrorCode::SessionExpired.message(ErrorSurface::Staff)
}
/// No live session (revoked, deactivated, logged out elsewhere): the 5.8 UNAUTHENTICATED message
/// from pos-core (D-74), shown when a request answers 401 UNAUTHENTICATED.
pub fn session_unauthenticated_body() -> &'static str {
    ErrorCode::Unauthenticated.message(ErrorSurface::Staff)
}
/// The staff stream's `session.ended` reason `revoked` (6.4): the session is no longer live
/// ("Keluarkan Semua Perangkat", a PIN change, a deactivated account, a changed role, a logout on
/// another device), so the text names no one (deviation D23 in `docs/impl/ui-contract.md`).
pub const SESSION_REVOKED_BODY: &str = "Sesi di perangkat ini sudah dikeluarkan. Semua transaksi yang sudah dikonfirmasi tetap tersimpan. Masuk lagi untuk lanjut.";
/// Button of the session-ended dialog (06 C-19).
pub const LOGIN_AGAIN: &str = "Masuk Lagi";

/// User menu: theme switch (03 S1.5).
pub const DARK_MODE: &str = "Mode Gelap";
/// User menu: shortcuts dialog (03 2.7).
pub const SHORTCUTS: &str = "Pintasan Keyboard";
/// Shortcuts dialog: single-key shortcut switch (03 2.7, WCAG 2.1.4).
pub const SINGLE_KEY_SHORTCUTS: &str = "Pintasan satu tombol";
/// User menu: log out (also offered by the lock overlay, 10.2 S1).
pub const LOGOUT: &str = "Keluar";
/// User menu: change the own PIN (10.2 S1, 5.4 `POST /api/staff/me/pin`).
pub const CHANGE_PIN: &str = "Ganti PIN";
/// Ganti PIN: current PIN field.
pub const PIN_CURRENT: &str = "PIN sekarang";
/// Ganti PIN: new PIN field.
pub const PIN_NEW: &str = "PIN baru";
/// Ganti PIN: repeat field.
pub const PIN_AGAIN: &str = "Ulangi PIN baru";
/// Ganti PIN: help under the new PIN (3.8 rule).
pub const PIN_NEW_HELP: &str = "6 angka. Hindari angka sama semua atau berurutan seperti 123456.";
/// Ganti PIN: submit.
pub const PIN_SAVE: &str = "Simpan PIN Baru";
/// Ganti PIN: busy label.
pub const PIN_SAVE_BUSY: &str = "Menyimpan PIN\u{2026}";
/// Ganti PIN: a field without 6 digits (3.8 copy; no request is sent).
pub const PIN_FORMAT: &str = "PIN harus 6 angka.";
/// Ganti PIN: the two new PINs differ (no request is sent).
pub const PIN_MISMATCH: &str =
    "Ulangan PIN baru tidak sama. PIN belum diganti. Ketik PIN baru yang sama di kedua kolom.";
/// Ganti PIN: success toast (204 revokes the account's other sessions, 5.4).
pub const PIN_CHANGED: &str =
    "PIN sudah diganti. Sesi akun ini di perangkat lain sudah dikeluarkan.";
/// User menu: device preferences dialog (10.2 S1, 8.F `pm_staff_prefs`).
pub const DEVICE_PREFS: &str = "Preferensi Perangkat";
/// Device preferences: scope note (03 S8 "Perangkat ini").
pub const DEVICE_PREFS_NOTE: &str = "Pengaturan di bagian ini hanya berlaku di perangkat ini.";
/// Device preferences: receipt paper width (8.F `paper_width`).
pub const PAPER_WIDTH: &str = "Lebar kertas struk";
/// Paper width option.
pub const PAPER_58: &str = "58 mm";
/// Paper width option.
pub const PAPER_80: &str = "80 mm";
/// Paper width option: no preference, the fluid print width (9.2).
pub const PAPER_AUTO: &str = "Ikuti printer";
/// Device preferences: kitchen ticket sound (11.7 `ticket_sound`).
pub const TICKET_SOUND: &str = "Bunyi tiket";
/// Device preferences: help of the ticket sound.
pub const TICKET_SOUND_HELP: &str = "Bunyi saat tiket baru masuk di Antrean.";
/// Kitchen board chip while the ticket sound is off (11.7).
pub const TICKET_SOUND_OFF: &str = "Bunyi tiket mati";
/// Device preferences: ticket volume in 5 steps (11.7 `ticket_volume`).
pub const TICKET_VOLUME: &str = "Volume bunyi tiket";
/// Device preferences: plays the ticket sound at the chosen volume.
pub const TEST_TICKET_SOUND: &str = "Tes Bunyi Tiket";
/// Device preferences: help of the single-key switch (03 S8).
pub const SINGLE_KEY_SHORTCUTS_HELP: &str = "Contoh: P untuk Panggil Ulang dan R untuk Kembalikan di Antrean. Matikan jika sering tertekan tanpa sengaja.";
/// Toast after a device preference changed (03 S8).
pub const PREFS_SAVED: &str = "Disimpan untuk perangkat ini.";
/// Toast when the test sound cannot play.
pub const SOUND_UNSUPPORTED: &str =
    "Peramban ini tidak bisa memutar bunyi. Tiket baru tetap tampil di layar.";
/// Announced when the staff connection drops (03 S1.8).
pub const CONNECTION_LOST: &str = "Koneksi terputus. Menyambungkan ulang otomatis.";
/// Phone navigation overflow (03 S1.2).
pub const MORE: &str = "Lainnya";
/// Accessible name of the staff navigation landmark (03 S1.8).
pub const STAFF_NAV_LABEL: &str = "Navigasi staf";

/// Generic close label (dialogs, toasts).
pub const CLOSE: &str = "Tutup";
/// Generic retry label.
pub const RETRY: &str = "Coba Lagi";
/// Reload the current page (no-JS friendly link to the same URL).
pub const RELOAD_PAGE: &str = "Muat Ulang Halaman";
/// Short reload label of staff pages and the S5 `EDIT_CONFLICT` recovery (03 S1.5).
pub const RELOAD: &str = "Muat Ulang";
/// Receipt link (C6 once paid, S2 success panel and `ORDER_ALREADY_PAID`).
pub const VIEW_RECEIPT: &str = "Lihat Struk";
/// Cancel an order (C4, C5 confirm dialogs; S7 void dialog trigger).
pub const CANCEL_ORDER: &str = "Batalkan Pesanan";
/// New QRIS after expiry or failure (C7, S3).
pub const NEW_QRIS: &str = "Buat QRIS Baru";
/// Customer: open the local order history.
pub const MY_ORDERS: &str = "Lihat Pesanan Saya";
/// Customer: the cash exit that every digital failure keeps open (DESIGN 10).
pub const PAY_AT_CASHIER: &str = "Bayar di Kasir";
/// Customer: help line under every customer error.
pub const ASK_CASHIER: &str =
    "Butuh bantuan? Tanyakan ke kasir, pesanan juga bisa dibuat langsung di kasir.";
/// Staff: back to the role home (`/staff`).
pub const STAFF_HOME: &str = "Kembali ke Halaman Utama";
/// TV: reload the display.
pub const RELOAD_DISPLAY: &str = "Muat Ulang Layar";
/// TV: what keeps working while the display shows an error (04 3.10).
pub const DISPLAY_ERROR_NOTE: &str =
    "Pesanan yang sudah dibayar tetap tercatat. Layar mencoba memuat ulang otomatis.";
/// Undo label (03 2.9: "Urungkan" undoes, "Batalkan" cancels money).
pub const UNDO: &str = "Urungkan";
/// Default countdown label.
pub const TIME_LEFT: &str = "Sisa waktu";
/// Stepper: decrease.
pub const STEP_DOWN: &str = "Kurangi jumlah";
/// Stepper: increase.
pub const STEP_UP: &str = "Tambah jumlah";
/// Stepper: the value's accessible name when no label is given.
pub const QUANTITY: &str = "Jumlah";
/// Stepper in the cart at quantity 1 (02 2.3).
pub const REMOVE: &str = "Hapus";
/// PIN field label (03 S0.5).
pub const PIN_LABEL: &str = "PIN 6 angka";
/// PIN pad: delete one digit.
pub const PIN_DELETE: &str = "Hapus";
/// PIN pad: submit.
pub const PIN_SUBMIT: &str = "Masuk";
/// Password reveal toggle: show.
pub const REVEAL: &str = "Tampilkan";
/// Password reveal toggle: hide.
pub const CONCEAL: &str = "Sembunyikan";
/// Menu card add button (DESIGN 7.3).
pub const ADD: &str = "Tambah";
/// Menu card: item has option groups (02 2.3).
pub const HAS_OPTIONS: &str = "Ada pilihan";
/// Admin menu row: edit link.
pub const EDIT: &str = "Ubah";
/// Photo picker button (S5, `FieldKind::File`): the visible label of the native file input, so
/// no browser-language "Choose File" appears (DESIGN 7.7).
pub const CHOOSE_PHOTO: &str = "Pilih Foto";
/// Photo picker status before a file is chosen (shown once `ops.js` runs; it then shows the
/// chosen file name).
pub const NO_PHOTO_CHOSEN: &str = "Belum ada foto dipilih.";

/// Customer no-JS note (02 2.5).
pub const NOSCRIPT_CUSTOMER: &str =
    "Aktifkan JavaScript untuk memesan dari HP. Kamu juga bisa pesan langsung di kasir.";
/// Cashier no-JS note (03 2.5).
pub const NOSCRIPT_KASIR: &str = "Halaman Kasir butuh JavaScript untuk memindai kode dan menghitung kembalian. Aktifkan JavaScript di peramban ini, lalu muat ulang halaman.";
/// Kitchen no-JS note (03 2.5).
pub const NOSCRIPT_ANTREAN: &str = "Antrean Dapur butuh JavaScript untuk menerima pesanan baru secara langsung. Aktifkan JavaScript di peramban ini, lalu muat ulang halaman.";

/// Totals block: subtotal row.
pub const SUBTOTAL: &str = "Subtotal";
/// Totals block: the honest-total line (brief 8, DESIGN 10).
pub const QRIS_FEE: &str = "Biaya tambahan QRIS";
/// Totals block: grand total row.
pub const TOTAL: &str = "Total";

/// Kitchen ticket: start preparing (03 S4.5).
pub const KITCHEN_START: &str = "Mulai Siapkan";
/// Kitchen ticket: mark ready.
pub const KITCHEN_READY: &str = "Tandai Siap";
/// Kitchen ticket: mark collected.
pub const KITCHEN_COLLECTED: &str = "Tandai Diambil";
/// Kitchen ticket: call a ready number again.
pub const KITCHEN_RECALL: &str = "Panggil Ulang";
/// Kitchen ticket: step back within 30 minutes.
pub const KITCHEN_RETURN: &str = "Kembalikan";
/// Kitchen ticket: "new" chip for 60 s.
pub const KITCHEN_NEW: &str = "Baru";
/// Kitchen ticket note label (DESIGN 7.5).
pub const KITCHEN_NOTE: &str = "CATATAN KHUSUS:";
/// Kitchen ticket void band (03 S4.5).
pub const KITCHEN_VOID: &str = "BATAL / VOID: STOP MASAK";
/// Kitchen ticket: remove a voided ticket from this screen.
pub const KITCHEN_VOID_DISMISS: &str = "Hapus dari Layar";

/// Default status sentence of each skeleton (DESIGN 7.8: `role="status"` text).
pub fn loading_text(kind: crate::components::SkeletonKind) -> &'static str {
    use crate::components::SkeletonKind;
    match kind {
        SkeletonKind::MenuList => "Memuat menu outlet\u{2026}",
        SkeletonKind::OrderCard => "Memuat status pesanan\u{2026}",
        SkeletonKind::BillList => "Memuat daftar tagihan tunai\u{2026}",
        SkeletonKind::Board => "Memuat antrean\u{2026}",
        SkeletonKind::Report => "Memuat laporan\u{2026}",
        SkeletonKind::Table => "Memuat data\u{2026}",
    }
}

/// `{aksi}` of the 403 `FORBIDDEN` message (BUILD_SPEC 5.8, 06 C-20) for a 06 2.6 permission
/// name, for example `action_label("menu.edit")` -> `"mengubah menu dan harga"`; unknown names
/// get the default "melakukan aksi ini". Staff register: no pronoun.
pub fn action_label(permission: &str) -> &'static str {
    match permission {
        "cash.confirm" => "mengonfirmasi pembayaran tunai",
        "order.counter.create" => "membuat pesanan di konter",
        "order.unpaid.cancel" => "membatalkan pesanan yang belum dibayar",
        "kitchen.transition" => "mengubah status pesanan di dapur",
        "menu.availability" => "mengubah status Ada atau Habis",
        "menu.edit" => "mengubah menu dan harga",
        "tables.manage" => "mengelola meja dan QR",
        "report.view" => "melihat laporan",
        "report.export" => "mengunduh laporan",
        "staff.manage" => "mengelola akun staf",
        "settings.manage" => "mengubah pengaturan outlet",
        "order.void" => "membatalkan pesanan yang sudah lunas",
        "audit.view" => "melihat catatan audit",
        "sessions.revoke_all" => "mengeluarkan semua perangkat",
        _ => ACTION_DEFAULT,
    }
}

/// Default `{aksi}` of the 403 message (BUILD_SPEC 5.8).
pub const ACTION_DEFAULT: &str = "melakukan aksi ini";

/// The 06 2.6 permission names [`action_label`] has a phrase for.
const ACTION_PERMISSIONS: [&str; 14] = [
    "cash.confirm",
    "order.counter.create",
    "order.unpaid.cancel",
    "kitchen.transition",
    "menu.availability",
    "menu.edit",
    "tables.manage",
    "report.view",
    "report.export",
    "staff.manage",
    "settings.manage",
    "order.void",
    "audit.view",
    "sessions.revoke_all",
];

/// `{aksi}` of a 403 `FORBIDDEN` error from its details (BUILD_SPEC 5.8, 06 C-20): the
/// [`action_label`] of `details.permission`, the 06 2.6 permission name pos-core puts there, so
/// `action_label` is the only source of the phrase (NEW-U2-02). Without a permission, an
/// `aksi` detail is kept only when it is one of `action_label`'s own phrases (pages that pass
/// `action_label(key)` themselves); any other text, an unknown permission or no details give
/// [`ACTION_DEFAULT`].
pub fn forbidden_action(details: Option<&serde_json::Value>) -> &'static str {
    let field = |key: &str| {
        details
            .and_then(|d| d.get(key))
            .and_then(serde_json::Value::as_str)
    };
    if let Some(permission) = field("permission") {
        return action_label(permission);
    }
    field("aksi")
        .and_then(|aksi| {
            ACTION_PERMISSIONS
                .iter()
                .map(|p| action_label(p))
                .find(|label| *label == aksi)
        })
        .unwrap_or(ACTION_DEFAULT)
}

/// The text pos-ui renders for an error a service or an extractor returned (D-74): the error's
/// own message (`AppError::message()`: its wording and its details), except that the `{aksi}`
/// of `FORBIDDEN` comes from [`forbidden_action`], so a 403 names the action through
/// [`action_label`] whatever literal the details carry. [`crate::PageError`] and
/// [`crate::components::error_state_for`] render through it; a page that shows an error in its
/// own banner uses it instead of `AppError::message()`.
pub fn app_error_message(err: &AppError) -> String {
    if err.error_code() != ErrorCode::Forbidden {
        return err.message();
    }
    let aksi = forbidden_action(err.details().as_ref());
    render_message(
        ErrorCode::Forbidden,
        err.surface(),
        Some(&serde_json::json!({ "aksi": aksi })),
    )
}

/// The fixed message of a flash key of the no-JS admin forms (5.1: "303 with
/// `?ok=<flash-key>`"); `None` for an unknown key, so query text is never echoed. Keys and
/// texts are in [`flash::ALL`].
pub fn flash(key: &str) -> Option<&'static str> {
    flash::message(key)
}

/// Flash keys of the S5 to S8 redirect-after-post forms (BUILD_SPEC 5.1) and their fixed copy:
/// what happened, then what it changes (staff register, no pronoun).
pub mod flash {
    /// S5: new menu item.
    pub const MENU_CREATED: &str = "menu-created";
    /// S5: item edited.
    pub const MENU_SAVED: &str = "menu-saved";
    /// S5: inline price edit ("Simpan Harga").
    pub const PRICE_SAVED: &str = "price-saved";
    /// S5: Ada / Habis toggle.
    pub const AVAILABILITY_SAVED: &str = "availability-saved";
    /// S5: archive.
    pub const MENU_ARCHIVED: &str = "menu-archived";
    /// S5: restore from the archive.
    pub const MENU_RESTORED: &str = "menu-restored";
    /// S5: photo uploaded (`POST /staff/menu/{id}/foto`).
    pub const PHOTO_SAVED: &str = "photo-saved";
    /// S5: photo removed.
    pub const PHOTO_REMOVED: &str = "photo-removed";
    /// S5: category created or renamed.
    pub const CATEGORY_SAVED: &str = "category-saved";
    /// S5: category archived.
    pub const CATEGORY_ARCHIVED: &str = "category-archived";
    /// S5: categories or items reordered ("Naikkan" / "Turunkan").
    pub const SORT_SAVED: &str = "sort-saved";
    /// S5: option group saved.
    pub const OPTIONS_SAVED: &str = "options-saved";
    /// S5: option group archived.
    pub const OPTIONS_ARCHIVED: &str = "options-archived";
    /// S6: one table added.
    pub const TABLE_CREATED: &str = "table-created";
    /// S6: "Tambah Beberapa Meja".
    pub const TABLES_CREATED: &str = "tables-created";
    /// S6: label or active state changed.
    pub const TABLE_SAVED: &str = "table-saved";
    /// S6: "Ganti QR".
    pub const QR_REGENERATED: &str = "qr-regenerated";
    /// S7: paid order voided.
    pub const ORDER_VOIDED: &str = "order-voided";
    /// S7: "Tandai Sudah Dikembalikan".
    pub const REFUND_MARKED: &str = "refund-marked";
    /// S8: Operasional section.
    pub const OPERATIONAL_SAVED: &str = "operational-saved";
    /// S8: ordering paused.
    pub const ORDERING_PAUSED: &str = "ordering-paused";
    /// S8: ordering resumed.
    pub const ORDERING_RESUMED: &str = "ordering-resumed";
    /// S8: Pembayaran section.
    pub const PAYMENT_SAVED: &str = "payment-saved";
    /// S8: Pajak dan Biaya Layanan section.
    pub const TAX_SAVED: &str = "tax-saved";
    /// S8: Outlet section.
    pub const OUTLET_SAVED: &str = "outlet-saved";
    /// S8: Layar Antrean section.
    pub const DISPLAY_SAVED: &str = "display-saved";
    /// S8: "Tes Suara di TV" reached at least one screen.
    pub const VOICE_TEST_SENT: &str = "voice-test-sent";
    /// S8: "Tes Suara di TV" found no screen (10.2 S8 copy).
    pub const VOICE_TEST_NO_DISPLAY: &str = "voice-test-no-display";
    /// S8: Dapur section.
    pub const KITCHEN_SAVED: &str = "kitchen-saved";
    /// S8: Laporan section.
    pub const REPORT_SETTINGS_SAVED: &str = "report-settings-saved";
    /// S8: staff account added.
    pub const STAFF_CREATED: &str = "staff-created";
    /// S8: staff account edited or deactivated.
    pub const STAFF_SAVED: &str = "staff-saved";
    /// S8: a staff PIN reset by the owner or manager.
    pub const STAFF_PIN_RESET: &str = "staff-pin-reset";
    /// S8: a locked staff code unlocked.
    pub const STAFF_UNLOCKED: &str = "staff-unlocked";
    /// S8: "Keluarkan Semua Perangkat".
    pub const SESSIONS_REVOKED: &str = "sessions-revoked";

    /// Every flash key with its fixed message.
    pub const ALL: [(&str, &str); 35] = [
        (MENU_CREATED, "Menu baru tersimpan."),
        (MENU_SAVED, "Perubahan menu tersimpan."),
        (
            PRICE_SAVED,
            "Harga disimpan. Berlaku untuk pesanan berikutnya; tagihan yang sudah dibuat tetap memakai harga lama.",
        ),
        (AVAILABILITY_SAVED, "Ketersediaan menu tersimpan."),
        (
            MENU_ARCHIVED,
            "Menu diarsipkan dan tidak tampil lagi di menu pembeli.",
        ),
        (MENU_RESTORED, "Menu dipulihkan dari arsip."),
        (PHOTO_SAVED, "Foto menu tersimpan."),
        (
            PHOTO_REMOVED,
            "Foto menu dihapus. Menu memakai inisial nama sebagai gambar.",
        ),
        (CATEGORY_SAVED, "Kategori tersimpan."),
        (CATEGORY_ARCHIVED, "Kategori diarsipkan."),
        (SORT_SAVED, "Urutan tersimpan."),
        (OPTIONS_SAVED, "Grup pilihan tersimpan."),
        (OPTIONS_ARCHIVED, "Grup pilihan diarsipkan."),
        (
            TABLE_CREATED,
            "Meja baru tersimpan. Cetak QR meja sebelum dipakai.",
        ),
        (
            TABLES_CREATED,
            "Meja baru tersimpan. Cetak QR setiap meja sebelum dipakai.",
        ),
        (TABLE_SAVED, "Perubahan meja tersimpan."),
        (
            QR_REGENERATED,
            "QR baru dibuat. QR lama langsung tidak berlaku. Cetak dan tempel QR baru.",
        ),
        (
            ORDER_VOIDED,
            "Pesanan dibatalkan. Dapur dan layar antrean sudah diperbarui.",
        ),
        (REFUND_MARKED, "Pengembalian uang ditandai selesai."),
        (OPERATIONAL_SAVED, "Pengaturan operasional tersimpan."),
        (
            ORDERING_PAUSED,
            "Pesanan QR dijeda. Pembeli belum bisa memesan dari menu sampai dibuka lagi.",
        ),
        (ORDERING_RESUMED, "Pesanan QR dibuka lagi."),
        (PAYMENT_SAVED, "Pengaturan pembayaran tersimpan."),
        (
            TAX_SAVED,
            "Pajak dan biaya layanan tersimpan. Pesanan berikutnya memakai tarif ini.",
        ),
        (OUTLET_SAVED, "Data outlet tersimpan."),
        (DISPLAY_SAVED, "Pengaturan layar antrean tersimpan."),
        (
            VOICE_TEST_SENT,
            "Tes suara terkirim ke layar antrean yang terhubung.",
        ),
        (
            VOICE_TEST_NO_DISPLAY,
            "Tidak ada layar antrean yang terhubung.",
        ),
        (KITCHEN_SAVED, "Pengaturan dapur tersimpan."),
        (REPORT_SETTINGS_SAVED, "Pengaturan laporan tersimpan."),
        (STAFF_CREATED, "Akun staf baru tersimpan."),
        (STAFF_SAVED, "Perubahan akun staf tersimpan."),
        (STAFF_PIN_RESET, "PIN staf sudah diatur ulang."),
        (STAFF_UNLOCKED, "Kunci akun staf sudah dibuka."),
        (SESSIONS_REVOKED, "Semua perangkat lain sudah dikeluarkan."),
    ];

    /// The fixed message of `key`, or `None` (an unknown key renders nothing).
    pub fn message(key: &str) -> Option<&'static str> {
        ALL.iter().find(|(k, _)| *k == key).map(|(_, m)| *m)
    }
}

/// The catalogue message of a code without details on a surface (BUILD_SPEC 5.8, D-74):
/// `render_message(code, surface.into(), None)`, so staff pages read the cashier wording of
/// TOTAL_CHANGED and ORDER_ALREADY_PAID and a text with placeholders falls back to its
/// placeholder-free variant ("Tagihan ini ..."). Error strings live only in `pos_core::error`;
/// pos-ui never redefines one. A page that holds the `AppError` itself renders
/// `AppError::message()` instead (its own surface and details), as [`crate::PageError`] does.
pub fn error_message(code: ErrorCode, surface: Surface) -> String {
    render_message(code, surface.into(), None)
}

/// Heading and body of an error page or inline state for a service error (D-74): the error's own
/// message ([`app_error_message`]: its wording and its details, `{aksi}` of FORBIDDEN from
/// [`action_label`]) split by [`split_message`], the heading without its final period; the
/// 04 3.10 TV copy for an unknown TV address. `surface` changes no wording.
pub(crate) fn error_texts(err: &AppError, surface: Surface) -> (String, String) {
    if surface == Surface::Display
        && matches!(
            err.error_code(),
            ErrorCode::OutletNotFound | ErrorCode::NotFound
        )
    {
        return (TV_UNKNOWN_TITLE.to_owned(), TV_UNKNOWN_BODY.to_owned());
    }
    let full = app_error_message(err);
    let (first, rest) = split_message(&full);
    (first.trim_end_matches('.').to_owned(), rest.to_owned())
}

/// Splits a catalogue message into its first sentence and the rest ("[apa yang terjadi]." and
/// "[status uang/pesanan]. [langkah berikutnya].").
pub fn split_message(message: &str) -> (&str, &str) {
    match message.find(". ") {
        Some(i) => (&message[..=i], message[i + 2..].trim_start()),
        None => (message, ""),
    }
}

/// 04 3.10 error state of an unknown TV address: heading.
pub const TV_UNKNOWN_TITLE: &str = "Alamat layar antrean tidak dikenali";
/// 04 3.10 error state of an unknown TV address: body.
pub const TV_UNKNOWN_BODY: &str = "Pesanan tetap berjalan di kasir dan dapur. Salin ulang alamat layar dari menu Pengaturan outlet.";

/// Heading of an error page or state: the first sentence of the code's catalogue message on that
/// surface without its final period (D-74), or the 04 3.10 TV copy for an unknown TV address.
pub fn page_error_title(code: ErrorCode, surface: Surface) -> String {
    if surface == Surface::Display
        && matches!(code, ErrorCode::OutletNotFound | ErrorCode::NotFound)
    {
        return TV_UNKNOWN_TITLE.to_owned();
    }
    let message = error_message(code, surface);
    split_message(&message).0.trim_end_matches('.').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every shared string, for the copy-rule checks.
    fn all_strings() -> Vec<&'static str> {
        let mut v = vec![
            DEMO_REGION_LABEL,
            TOAST_REGION_LABEL,
            CHOOSE_PHOTO,
            NO_PHOTO_CHOSEN,
            AVAILABLE,
            SOLD_OUT,
            SOLD_OUT_TODAY,
            SKIP_TO_CONTENT,
            MODE_SIMULATION,
            QR_ORDERS_CLOSED,
            CONNECTED,
            CONNECTING,
            DISCONNECTED,
            RECONNECTING_BANNER,
            RECONNECTED,
            DEMO_LABEL,
            DEMO_BANNER,
            LOCK_TITLE,
            lock_body(),
            LOCK_UNLOCK,
            LOCK_SWITCH_USER,
            session_expired_body(),
            session_unauthenticated_body(),
            SESSION_REVOKED_BODY,
            LOGIN_AGAIN,
            DARK_MODE,
            SHORTCUTS,
            SINGLE_KEY_SHORTCUTS,
            LOGOUT,
            MORE,
            STAFF_NAV_LABEL,
            CLOSE,
            RETRY,
            RELOAD_PAGE,
            MY_ORDERS,
            PAY_AT_CASHIER,
            ASK_CASHIER,
            STAFF_HOME,
            RELOAD_DISPLAY,
            DISPLAY_ERROR_NOTE,
            UNDO,
            TIME_LEFT,
            STEP_DOWN,
            STEP_UP,
            QUANTITY,
            REMOVE,
            PIN_LABEL,
            PIN_DELETE,
            PIN_SUBMIT,
            REVEAL,
            CONCEAL,
            ADD,
            HAS_OPTIONS,
            EDIT,
            NOSCRIPT_CUSTOMER,
            NOSCRIPT_KASIR,
            NOSCRIPT_ANTREAN,
            SUBTOTAL,
            QRIS_FEE,
            TOTAL,
            KITCHEN_START,
            KITCHEN_READY,
            KITCHEN_COLLECTED,
            KITCHEN_RECALL,
            KITCHEN_RETURN,
            KITCHEN_NEW,
            KITCHEN_NOTE,
            KITCHEN_VOID,
            KITCHEN_VOID_DISMISS,
            EXPIRED,
            LOCK_PIN_FORMAT,
            LOCK_BUSY,
            UNLOCKED,
            SESSION_ENDED_TITLE,
            CHANGE_PIN,
            PIN_CURRENT,
            PIN_NEW,
            PIN_AGAIN,
            PIN_NEW_HELP,
            PIN_SAVE,
            PIN_SAVE_BUSY,
            PIN_FORMAT,
            PIN_MISMATCH,
            PIN_CHANGED,
            DEVICE_PREFS,
            DEVICE_PREFS_NOTE,
            PAPER_WIDTH,
            PAPER_58,
            PAPER_80,
            PAPER_AUTO,
            TICKET_SOUND,
            TICKET_SOUND_HELP,
            TICKET_SOUND_OFF,
            TICKET_VOLUME,
            TEST_TICKET_SOUND,
            SINGLE_KEY_SHORTCUTS_HELP,
            PREFS_SAVED,
            SOUND_UNSUPPORTED,
            CONNECTION_LOST,
            RELOAD,
            VIEW_RECEIPT,
            CANCEL_ORDER,
            NEW_QRIS,
        ];
        v.extend(flash::ALL.iter().map(|(_, m)| *m));
        for s in OrderStatus::ALL {
            v.push(order_status_label(*s, Audience::Customer));
            v.push(order_status_label(*s, Audience::Staff));
        }
        for s in PaymentStatus::ALL {
            v.push(payment_status_label(*s));
        }
        v.push(TV_UNKNOWN_TITLE);
        v.push(TV_UNKNOWN_BODY);
        for p in [
            "cash.confirm",
            "order.counter.create",
            "order.unpaid.cancel",
            "kitchen.transition",
            "menu.availability",
            "menu.edit",
            "tables.manage",
            "report.view",
            "report.export",
            "staff.manage",
            "settings.manage",
            "order.void",
            "audit.view",
            "sessions.revoke_all",
        ] {
            let label = action_label(p);
            assert_ne!(label, ACTION_DEFAULT, "{p} has its own phrase");
            v.push(label);
        }
        assert_eq!(action_label("unknown.permission"), "melakukan aksi ini");
        v
    }

    #[test]
    fn no_dashes_and_no_banned_ctas() {
        let titles: Vec<String> = ErrorCode::ALL
            .iter()
            .flat_map(|code| {
                [Surface::Customer, Surface::Staff, Surface::Display]
                    .map(|s| page_error_title(*code, s))
            })
            .collect();
        for t in &titles {
            assert!(!t.is_empty() && !t.ends_with('.'), "heading {t:?}");
            assert!(!t.contains('{'), "unfilled placeholder in {t:?}");
        }
        for s in all_strings()
            .into_iter()
            .chain(titles.iter().map(String::as_str))
        {
            assert!(!s.contains('\u{2014}'), "em dash in {s:?}");
            assert!(!s.contains('\u{2013}'), "en dash in {s:?}");
            for banned in ["Lanjut Saja", "Mulai Sekarang", "Klik di Sini", "Submit"] {
                assert!(!s.contains(banned), "banned CTA in {s:?}");
            }
            assert_eq!(s.trim(), s, "stray whitespace in {s:?}");
        }
    }

    #[test]
    fn error_copy_is_the_pos_core_text_in_the_surface_wording() {
        use pos_core::AppError;
        for code in ErrorCode::ALL {
            assert_eq!(
                error_message(code, Surface::Customer),
                AppError::coded(code).message()
            );
            assert_eq!(
                error_message(code, Surface::Staff),
                AppError::coded(code).for_staff().message()
            );
            assert_eq!(
                error_message(code, Surface::Display),
                error_message(code, Surface::Customer),
                "TV pages read the customer wording"
            );
            assert_eq!(
                ErrorSurface::from(Surface::Staff),
                ErrorSurface::Staff,
                "Surface::Staff maps to the staff wording (9.3)"
            );
        }
        // Only TOTAL_CHANGED and ORDER_ALREADY_PAID have a cashier variant (5.8).
        let differing: Vec<ErrorCode> = ErrorCode::ALL
            .into_iter()
            .filter(|c| error_message(*c, Surface::Staff) != error_message(*c, Surface::Customer))
            .collect();
        assert_eq!(differing.len(), 2, "{differing:?}");
        assert!(
            differing.contains(&ErrorCode::TotalChanged)
                && differing.contains(&ErrorCode::OrderAlreadyPaid)
        );
        // Without details the placeholder-free variant is used ("Tagihan ini", BS-17).
        let paid = error_message(ErrorCode::OrderAlreadyPaid, Surface::Staff);
        assert!(paid.starts_with("Tagihan ini sudah lunas") && !paid.contains('{'));
        assert!(
            error_message(ErrorCode::TotalChanged, Surface::Staff).starts_with("Total tagihan ini")
        );
        assert_eq!(
            page_error_title(ErrorCode::TotalChanged, Surface::Staff),
            "Total tagihan ini tidak sama dengan yang tampil di layar"
        );
    }

    #[test]
    fn staff_copy_has_no_second_person_pronoun() {
        let staff = [
            lock_body(),
            session_expired_body(),
            session_unauthenticated_body(),
            SESSION_REVOKED_BODY,
            NOSCRIPT_KASIR,
            NOSCRIPT_ANTREAN,
            MODE_SIMULATION,
            QR_ORDERS_CLOSED,
            LOCK_PIN_FORMAT,
            UNLOCKED,
            PIN_NEW_HELP,
            PIN_FORMAT,
            PIN_MISMATCH,
            PIN_CHANGED,
            DEVICE_PREFS_NOTE,
            TICKET_SOUND_HELP,
            SINGLE_KEY_SHORTCUTS_HELP,
            PREFS_SAVED,
            SOUND_UNSUPPORTED,
            CONNECTION_LOST,
            CHOOSE_PHOTO,
            NO_PHOTO_CHOSEN,
        ]
        .into_iter()
        .chain(flash::ALL.iter().map(|(_, m)| *m));
        for s in staff {
            let lower = s.to_lowercase();
            for word in lower.split(|c: char| !c.is_alphanumeric()) {
                assert!(
                    !matches!(word, "kamu" | "anda" | "akunmu" | "kau"),
                    "pronoun in {s:?}"
                );
            }
        }
    }

    /// 0.3: buttons in Title Case with the short function words in lowercase.
    #[test]
    fn button_labels_are_title_case() {
        const LOWER: [&str; 8] = ["di", "ke", "dari", "dan", "dengan", "atau", "untuk", "yang"];
        for label in [
            LOCK_UNLOCK,
            LOCK_SWITCH_USER,
            LOGIN_AGAIN,
            DARK_MODE,
            SHORTCUTS,
            LOGOUT,
            CHANGE_PIN,
            DEVICE_PREFS,
            PIN_SAVE,
            TEST_TICKET_SOUND,
            CLOSE,
            RETRY,
            RELOAD_PAGE,
            RELOAD,
            MY_ORDERS,
            PAY_AT_CASHIER,
            STAFF_HOME,
            RELOAD_DISPLAY,
            UNDO,
            ADD,
            EDIT,
            REMOVE,
            REVEAL,
            CONCEAL,
            PIN_SUBMIT,
            KITCHEN_START,
            KITCHEN_READY,
            KITCHEN_COLLECTED,
            KITCHEN_RECALL,
            KITCHEN_RETURN,
            KITCHEN_VOID_DISMISS,
            VIEW_RECEIPT,
            CANCEL_ORDER,
            NEW_QRIS,
            CHOOSE_PHOTO,
        ] {
            for (i, word) in label.split(' ').enumerate() {
                let lower = LOWER.contains(&word);
                let capital = word.chars().next().is_some_and(char::is_uppercase);
                assert!(
                    (i > 0 && lower) || (capital && !lower),
                    "{label:?}: {word:?} breaks Title Case"
                );
            }
        }
        assert_eq!(LOCK_SWITCH_USER, "Masuk Sebagai Staf Lain");
    }

    #[test]
    fn flash_keys_map_to_fixed_copy_and_unknown_keys_to_nothing() {
        let mut keys: Vec<&str> = flash::ALL.iter().map(|(k, _)| *k).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), flash::ALL.len(), "keys are unique");
        for (key, message) in flash::ALL {
            assert_eq!(flash(key), Some(message));
            assert!(
                key.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'),
                "{key}: URL-safe key"
            );
            assert!(message.ends_with('.'), "{message:?}: sentence");
            assert!(
                message.chars().next().is_some_and(char::is_uppercase),
                "{message:?}: sentence case"
            );
        }
        assert_eq!(flash(flash::PRICE_SAVED), flash::message("price-saved"));
        for unknown in ["", "menu", "<script>", "price-saved ", "PRICE-SAVED"] {
            assert_eq!(flash(unknown), None, "{unknown:?} is never echoed");
        }
    }

    /// 03 2.9 glossary (R2-08): the customer is "pembeli"; "pelanggan" and "konsumen" are on its
    /// do-not-use list, so no shared string says them (the no-JS archive flash said "menu
    /// pelanggan" while the admin's inline undo says "menu pembeli").
    #[test]
    fn shared_copy_names_the_customer_pembeli() {
        for s in all_strings() {
            let lower = s.to_lowercase();
            for banned in ["pelanggan", "konsumen"] {
                assert!(!lower.contains(banned), "{s:?} says {banned}");
            }
        }
        assert_eq!(
            flash(flash::MENU_ARCHIVED),
            Some("Menu diarsipkan dan tidak tampil lagi di menu pembeli.")
        );
    }

    /// UI-04 (5.8, D-74): the lock and session texts are pos-core's catalogue messages, not
    /// copies; the revoked sentence (no catalogue code) names no one and promises no PIN unlock.
    #[test]
    fn session_texts_are_the_pos_core_messages() {
        for (text, code) in [
            (lock_body(), ErrorCode::SessionLocked),
            (session_expired_body(), ErrorCode::SessionExpired),
            (session_unauthenticated_body(), ErrorCode::Unauthenticated),
        ] {
            assert_eq!(text, code.message(ErrorSurface::Staff), "{code}");
            assert_eq!(
                text,
                render_message(code, ErrorSurface::Staff, None),
                "{code}"
            );
            assert_eq!(
                text,
                AppError::coded(code).message(),
                "{code}: what the API sends"
            );
            assert!(!text.contains('{'), "{code}: no placeholder");
        }
        assert!(session_expired_body().contains("12 jam"));
        for other in [session_unauthenticated_body(), SESSION_REVOKED_BODY] {
            assert!(
                !other.contains("12 jam"),
                "only an expired session names 12 hours"
            );
            assert!(
                !other.contains("PIN untuk lanjut"),
                "no unlock for a session that is gone"
            );
        }
        assert!(
            !SESSION_REVOKED_BODY.contains("pemilik"),
            "revocation has several causes"
        );
        let (title, body) = split_message(SESSION_REVOKED_BODY);
        assert!(title.ends_with('.') && body.ends_with("Masuk lagi untuk lanjut."));
    }

    /// 3.3: every (status, reason) pair, so the exhaustive match keeps its labels.
    #[test]
    fn staff_label_covers_every_status_and_reason() {
        let reasons = [
            None,
            Some(CancelReason::Customer),
            Some(CancelReason::Cashier),
            Some(CancelReason::Expired),
        ];
        for status in OrderStatus::ALL {
            for reason in reasons {
                let expected =
                    if *status == OrderStatus::Cancelled && reason == Some(CancelReason::Expired) {
                        EXPIRED
                    } else {
                        order_status_label(*status, Audience::Staff)
                    };
                assert_eq!(
                    staff_order_status_label(*status, reason),
                    expected,
                    "{status:?} {reason:?}"
                );
            }
        }
    }

    #[test]
    fn staff_label_knows_an_expired_cancellation() {
        assert_eq!(
            staff_order_status_label(OrderStatus::Cancelled, Some(CancelReason::Expired)),
            "Kedaluwarsa"
        );
        for reason in [
            None,
            Some(CancelReason::Customer),
            Some(CancelReason::Cashier),
        ] {
            assert_eq!(
                staff_order_status_label(OrderStatus::Cancelled, reason),
                "Dibatalkan"
            );
        }
        assert_eq!(
            staff_order_status_label(OrderStatus::Queued, Some(CancelReason::Expired)),
            "Antre"
        );
    }

    #[test]
    fn labels_follow_the_audience_table() {
        assert_eq!(
            order_status_label(OrderStatus::Queued, Audience::Customer),
            "Menunggu Dapur"
        );
        assert_eq!(
            order_status_label(OrderStatus::Queued, Audience::Staff),
            "Antre"
        );
        assert_eq!(
            order_status_label(OrderStatus::Voided, Audience::Customer),
            "Dibatalkan Outlet"
        );
        assert_eq!(payment_status_label(PaymentStatus::Paid), "Lunas");
        assert_eq!(
            service_mode_label(ServiceMode::DineIn, Audience::Customer),
            "Makan di sini"
        );
        assert_eq!(
            service_mode_label(ServiceMode::DineIn, Audience::Staff),
            "Makan di tempat"
        );
        assert_eq!(channel_label(Channel::QrTable), "QR Meja");
        assert_eq!(payment_method_label(PaymentMethod::Cash), "Tunai");
        assert_eq!(role_label(Role::Owner), "Pemilik");
        assert_eq!(
            page_error_title(ErrorCode::OutletNotFound, Surface::Display),
            "Alamat layar antrean tidak dikenali"
        );
    }

    /// NEW-U2-02 (5.8 C-20, D-74): `{aksi}` of FORBIDDEN comes only from `action_label`, through
    /// the `permission` detail pos-core sets; a literal phrase in `aksi` gives way to the default
    /// unless it is `action_label`'s own; every other code keeps `AppError::message()`.
    #[test]
    fn forbidden_action_comes_only_from_action_label() {
        use serde_json::json;
        let of = |v: serde_json::Value| forbidden_action(Some(&v));
        assert_eq!(
            of(json!({ "permission": "menu.edit" })),
            "mengubah menu dan harga"
        );
        assert_eq!(
            of(json!({ "permission": "order.void", "aksi": "membatalkan pesanan lunas" })),
            "membatalkan pesanan yang sudah lunas",
            "the permission wins over a literal"
        );
        assert_eq!(
            of(json!({ "aksi": action_label("report.view") })),
            "melihat laporan"
        );
        for details in [
            json!({ "aksi": "membatalkan pesanan lunas" }),
            json!({ "aksi": "menandai uang sudah dikembalikan" }),
            json!({ "permission": "pos.unknown" }),
            json!({ "permission": 7 }),
            json!({}),
        ] {
            assert_eq!(of(details.clone()), ACTION_DEFAULT, "{details}");
        }
        assert_eq!(forbidden_action(None), ACTION_DEFAULT);
        let labels: std::collections::BTreeSet<_> =
            ACTION_PERMISSIONS.iter().map(|p| action_label(p)).collect();
        assert_eq!(labels.len(), ACTION_PERMISSIONS.len(), "one phrase each");
        assert!(!labels.contains(ACTION_DEFAULT));

        let err = AppError::coded(ErrorCode::Forbidden)
            .with_details(json!({ "permission": "tables.manage", "aksi": "mengelola meja" }))
            .for_staff();
        assert_eq!(
            app_error_message(&err),
            "Akun ini tidak punya izin untuk mengelola meja dan QR. Tidak ada data yang berubah. Minta pemilik atau manajer melakukannya."
        );
        assert_eq!(
            app_error_message(&AppError::coded(ErrorCode::Forbidden)),
            AppError::coded(ErrorCode::Forbidden).message(),
            "no details: the catalogue default"
        );
        let paid = AppError::coded(ErrorCode::OrderAlreadyPaid)
            .with_details(json!({ "kode": "K7P-4Q2", "metode": "QRIS", "jam": "13.05", "queue_code": "A-023" }))
            .for_staff();
        assert_eq!(app_error_message(&paid), paid.message());
    }
}
