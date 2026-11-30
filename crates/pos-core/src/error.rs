//! Stable error codes, the Bahasa Indonesia messages and the JSON error body for `/api` routes
//! (BUILD_SPEC 5.8). Every message of the 5.8 catalogue lives only here (D-74):
//! [`ErrorCode::message`] picks the text for an [`ErrorSurface`], [`render_message`] fills the
//! `{x}` placeholders from `details`, and `pos_ui::copy` re-exports these instead of redefining
//! them. HTML pages render the same error with `pos_ui::components::error_state`.
//!
//! Body of every `/api` error (`Content-Type: application/json`, `Cache-Control: no-store`):
//!
//! ```json
//! { "error": { "code": "ITEM_SOLD_OUT", "message": "...", "retryable": false,
//!              "details": { "quote": {} }, "fields": [] } }
//! ```

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use crate::payments::GatewayError;

/// Which audience an error message is written for (5.8, D-74). Only TOTAL_CHANGED and
/// ORDER_ALREADY_PAID have a staff (cashier) variant; every other code has one text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ErrorSurface {
    /// Customer pages and the customer API (default).
    #[default]
    Customer,
    /// Staff screens: selected with [`AppError::for_staff`] where the error is created.
    Staff,
}

/// The void form of STEP_UP_REQUIRED (5.8 C-22), selected with `details.form = "void"`.
const STEP_UP_VOID: &str = "Membatalkan pesanan yang sudah lunas butuh PIN pemilik. Pesanan belum dibatalkan. Minta pemilik memasukkan PIN.";
/// The staff ORDER_ALREADY_PAID text when no bill code is stored (counter orders, a bill closed
/// by a QRIS settlement, 7.3 step 3): "Tagihan ini sudah lunas ...".
const ALREADY_PAID_NO_CODE: &str = "Tagihan ini sudah lunas lewat {metode} pukul {jam}. Jangan terima uang lagi. Nomor antreannya {queue_code}.";

/// Every error code of the API, in the order of the BUILD_SPEC 5.8 catalogue. Serialized as
/// `SCREAMING_SNAKE_CASE` (`ITEM_SOLD_OUT`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    /// 400: the body or a header could not be parsed (never the serde text, 06 SEC-75).
    InvalidRequest,
    /// 422: field errors in `fields`.
    ValidationFailed,
    /// 404: unknown route or record (also an unknown table id, A-7).
    NotFound,
    /// 429: token bucket empty; `Retry-After` and `details.retry_after_s`.
    RateLimited,
    /// 413: body over the route limit.
    PayloadTooLarge,
    /// 415: wrong `Content-Type`.
    UnsupportedMediaType,
    /// 503: database or capacity pressure (also the global SSE cap); retry.
    ServiceBusy,
    /// 500: unexpected; logged with the source error.
    Internal,
    /// 404: unknown outlet slug.
    OutletNotFound,
    /// 404: unknown table QR token.
    TableQrInvalid,
    /// 410: table QR regenerated (C-05).
    TableQrRevoked,
    /// 410: the current token of a deactivated table.
    TableInactive,
    /// 409: outside opening hours.
    OutletClosed,
    /// 409: ordering paused by staff.
    OrderingPaused,
    /// 422: no lines.
    CartEmpty,
    /// 422: too many lines or portions (3.8 limits).
    CartTooLarge,
    /// 422: option group min/max or membership violated.
    OptionSelectionInvalid,
    /// 422: total above `outlets.max_order_total` or an overflow (`details.max`).
    OrderTotalTooLarge,
    /// 409: an item is sold out (`details.quote`, `details["Nama menu"]` when one item, C-02).
    ItemSoldOut,
    /// 409: `expected_total` differs (`details.quote`; staff surface `details.kode`, C-01, C-13).
    TotalChanged,
    /// 404: unknown order token or no active charge.
    OrderNotFound,
    /// 409: another device changed the status (`details.current`, `queue_code`, `status`; C-30).
    OrderStatusConflict,
    /// 409: the order can no longer be paid.
    OrderNotPayable,
    /// 409: already paid (staff: `details.kode`, `metode`, `jam`, `queue_code`; C-11).
    OrderAlreadyPaid,
    /// 409: the order can no longer be cancelled.
    OrderNotCancellable,
    /// 409: the order is still active.
    ReorderNotAllowed,
    /// 422: the transition is not in the state machine.
    TransitionNotAllowed,
    /// 409: more than 5 s since the step.
    UndoWindowPassed,
    /// 409: more than 30 min in the current status.
    ReturnWindowPassed,
    /// 429: Panggil Ulang within 15 s (`details.retry_after_s`, D-22).
    AnnounceTooSoon,
    /// 503: QRIS off, not configured or not supported by the gateway mode (7.1).
    QrisUnavailable,
    /// 503: gateway timeout or outage (C-07).
    GatewayUnavailable,
    /// 502: gateway refused the charge.
    GatewayRejected,
    /// 409: a QRIS charge is in flight or being settled.
    PaymentInProgress,
    /// 429: payment check within 5 s (`details.retry_after_s`, C-08).
    PaymentCheckTooSoon,
    /// 409: a bill extension is not allowed now.
    ExtendNotAllowed,
    /// 422: not a bill code (`details.kind`, plus `table_label` or `queue_code`).
    BillCodeInvalid,
    /// 404: no bill with that code.
    BillNotFound,
    /// 410: the bill expired (`details.kode`, `jam`; C-12).
    BillExpired,
    /// 410: the bill was cancelled (`details.at`).
    BillCancelled,
    /// 422: money received is less than the total (`details.selisih`, C-14).
    CashInsufficient,
    /// 409: sold-out items need acknowledgement (`details.items`).
    UnavailableItemsNotAcknowledged,
    /// 400: `Idempotency-Key` missing (06 SEC-13 expects 400).
    IdempotencyKeyRequired,
    /// 422: key reused with a different body in the same scope.
    IdempotencyKeyReused,
    /// 409: the first request with this key is still running (`Retry-After: 1`).
    IdempotencyInProgress,
    /// 401: no valid staff session.
    Unauthenticated,
    /// 401: idle lock after 15 minutes (C-18, 06 SEC-40).
    SessionLocked,
    /// 401: past the absolute 12 h lifetime (C-19).
    SessionExpired,
    /// 423: unknown-device ceiling reached (06 SEC-39).
    UnknownDeviceBlocked,
    /// 429: order spam bucket (`details.menit`, C-03).
    OrderRateLimited,
    /// 429: too many unpaid orders from this device or IP (06 SEC-14).
    TooManyUnpaidOrders,
    /// 429: too many unpaid orders on this table (`details.table_label`, `k`; C-04).
    TableUnpaidLimit,
    /// 421: unexpected `Host` (06 SEC-51).
    HostNotAllowed,
    /// 403: role may not do this (C-20). pos-core sets `details.permission` to the 06 2.6 name
    /// (`auth::permission`); `pos_ui::copy::action_label(permission)` is the only source of the
    /// `{aksi}` phrase (filled from `details.aksi` by [`render_message`], else the default).
    Forbidden,
    /// 403: cross-origin request or missing or wrong CSRF token (C-21).
    CsrfRejected,
    /// 403: owner PIN absent (`details.Aksi`, or `details.form = "void"`; C-22).
    StepUpRequired,
    /// 403: owner step-up PIN wrong or approver not an active owner.
    ApproverInvalid,
    /// 401: unknown staff code, outlet or wrong PIN.
    LoginFailed,
    /// 401: wrong PIN (`details.attempts_left`, `staff_code`; C-15).
    PinInvalid,
    /// 423: locked on this device (`details.staff_code`, `jam`; C-16).
    StaffLocked,
    /// 429: login bucket per client IP (`details.menit`, C-17).
    LoginRateLimited,
    /// 422: PIN rejected by the weak-PIN rules.
    PinTooWeak,
    /// 409: name already used.
    NameTaken,
    /// 409: staff code already used.
    StaffCodeTaken,
    /// 409: table number already used.
    TableNumberTaken,
    /// 409: category still has items.
    CategoryNotEmpty,
    /// 409: would remove the last active owner.
    LastOwner,
    /// 409: own role or own active flag.
    SelfChangeNotAllowed,
    /// 409: saved by another session first (replaces 05 SETTINGS_CONFLICT).
    EditConflict,
    /// 409: nothing to refund or already refunded.
    RefundNotNeeded,
    /// 415: not a JPEG, PNG or WebP photo (C-23).
    UploadRejected,
    /// 413: photo over 3 MB or 4096 x 4096 px (C-24).
    UploadTooLarge,
    /// 422: not a valid `YYYY-MM-DD` report date.
    ReportDateInvalid,
}

impl ErrorCode {
    /// Every code, in catalogue order (5.8).
    pub const ALL: [ErrorCode; 73] = [
        Self::InvalidRequest,
        Self::ValidationFailed,
        Self::NotFound,
        Self::RateLimited,
        Self::PayloadTooLarge,
        Self::UnsupportedMediaType,
        Self::ServiceBusy,
        Self::Internal,
        Self::OutletNotFound,
        Self::TableQrInvalid,
        Self::TableQrRevoked,
        Self::TableInactive,
        Self::OutletClosed,
        Self::OrderingPaused,
        Self::CartEmpty,
        Self::CartTooLarge,
        Self::OptionSelectionInvalid,
        Self::OrderTotalTooLarge,
        Self::ItemSoldOut,
        Self::TotalChanged,
        Self::OrderNotFound,
        Self::OrderStatusConflict,
        Self::OrderNotPayable,
        Self::OrderAlreadyPaid,
        Self::OrderNotCancellable,
        Self::ReorderNotAllowed,
        Self::TransitionNotAllowed,
        Self::UndoWindowPassed,
        Self::ReturnWindowPassed,
        Self::AnnounceTooSoon,
        Self::QrisUnavailable,
        Self::GatewayUnavailable,
        Self::GatewayRejected,
        Self::PaymentInProgress,
        Self::PaymentCheckTooSoon,
        Self::ExtendNotAllowed,
        Self::BillCodeInvalid,
        Self::BillNotFound,
        Self::BillExpired,
        Self::BillCancelled,
        Self::CashInsufficient,
        Self::UnavailableItemsNotAcknowledged,
        Self::IdempotencyKeyRequired,
        Self::IdempotencyKeyReused,
        Self::IdempotencyInProgress,
        Self::Unauthenticated,
        Self::SessionLocked,
        Self::SessionExpired,
        Self::UnknownDeviceBlocked,
        Self::OrderRateLimited,
        Self::TooManyUnpaidOrders,
        Self::TableUnpaidLimit,
        Self::HostNotAllowed,
        Self::Forbidden,
        Self::CsrfRejected,
        Self::StepUpRequired,
        Self::ApproverInvalid,
        Self::LoginFailed,
        Self::PinInvalid,
        Self::StaffLocked,
        Self::LoginRateLimited,
        Self::PinTooWeak,
        Self::NameTaken,
        Self::StaffCodeTaken,
        Self::TableNumberTaken,
        Self::CategoryNotEmpty,
        Self::LastOwner,
        Self::SelfChangeNotAllowed,
        Self::EditConflict,
        Self::RefundNotNeeded,
        Self::UploadRejected,
        Self::UploadTooLarge,
        Self::ReportDateInvalid,
    ];

    /// The stable wire name, for example `"ITEM_SOLD_OUT"`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidRequest => "INVALID_REQUEST",
            Self::ValidationFailed => "VALIDATION_FAILED",
            Self::NotFound => "NOT_FOUND",
            Self::RateLimited => "RATE_LIMITED",
            Self::PayloadTooLarge => "PAYLOAD_TOO_LARGE",
            Self::UnsupportedMediaType => "UNSUPPORTED_MEDIA_TYPE",
            Self::ServiceBusy => "SERVICE_BUSY",
            Self::Internal => "INTERNAL",
            Self::OutletNotFound => "OUTLET_NOT_FOUND",
            Self::TableQrInvalid => "TABLE_QR_INVALID",
            Self::TableQrRevoked => "TABLE_QR_REVOKED",
            Self::TableInactive => "TABLE_INACTIVE",
            Self::OutletClosed => "OUTLET_CLOSED",
            Self::OrderingPaused => "ORDERING_PAUSED",
            Self::CartEmpty => "CART_EMPTY",
            Self::CartTooLarge => "CART_TOO_LARGE",
            Self::OptionSelectionInvalid => "OPTION_SELECTION_INVALID",
            Self::OrderTotalTooLarge => "ORDER_TOTAL_TOO_LARGE",
            Self::ItemSoldOut => "ITEM_SOLD_OUT",
            Self::TotalChanged => "TOTAL_CHANGED",
            Self::OrderNotFound => "ORDER_NOT_FOUND",
            Self::OrderStatusConflict => "ORDER_STATUS_CONFLICT",
            Self::OrderNotPayable => "ORDER_NOT_PAYABLE",
            Self::OrderAlreadyPaid => "ORDER_ALREADY_PAID",
            Self::OrderNotCancellable => "ORDER_NOT_CANCELLABLE",
            Self::ReorderNotAllowed => "REORDER_NOT_ALLOWED",
            Self::TransitionNotAllowed => "TRANSITION_NOT_ALLOWED",
            Self::UndoWindowPassed => "UNDO_WINDOW_PASSED",
            Self::ReturnWindowPassed => "RETURN_WINDOW_PASSED",
            Self::AnnounceTooSoon => "ANNOUNCE_TOO_SOON",
            Self::QrisUnavailable => "QRIS_UNAVAILABLE",
            Self::GatewayUnavailable => "GATEWAY_UNAVAILABLE",
            Self::GatewayRejected => "GATEWAY_REJECTED",
            Self::PaymentInProgress => "PAYMENT_IN_PROGRESS",
            Self::PaymentCheckTooSoon => "PAYMENT_CHECK_TOO_SOON",
            Self::ExtendNotAllowed => "EXTEND_NOT_ALLOWED",
            Self::BillCodeInvalid => "BILL_CODE_INVALID",
            Self::BillNotFound => "BILL_NOT_FOUND",
            Self::BillExpired => "BILL_EXPIRED",
            Self::BillCancelled => "BILL_CANCELLED",
            Self::CashInsufficient => "CASH_INSUFFICIENT",
            Self::UnavailableItemsNotAcknowledged => "UNAVAILABLE_ITEMS_NOT_ACKNOWLEDGED",
            Self::IdempotencyKeyRequired => "IDEMPOTENCY_KEY_REQUIRED",
            Self::IdempotencyKeyReused => "IDEMPOTENCY_KEY_REUSED",
            Self::IdempotencyInProgress => "IDEMPOTENCY_IN_PROGRESS",
            Self::Unauthenticated => "UNAUTHENTICATED",
            Self::SessionLocked => "SESSION_LOCKED",
            Self::SessionExpired => "SESSION_EXPIRED",
            Self::UnknownDeviceBlocked => "UNKNOWN_DEVICE_BLOCKED",
            Self::OrderRateLimited => "ORDER_RATE_LIMITED",
            Self::TooManyUnpaidOrders => "TOO_MANY_UNPAID_ORDERS",
            Self::TableUnpaidLimit => "TABLE_UNPAID_LIMIT",
            Self::HostNotAllowed => "HOST_NOT_ALLOWED",
            Self::Forbidden => "FORBIDDEN",
            Self::CsrfRejected => "CSRF_REJECTED",
            Self::StepUpRequired => "STEP_UP_REQUIRED",
            Self::ApproverInvalid => "APPROVER_INVALID",
            Self::LoginFailed => "LOGIN_FAILED",
            Self::PinInvalid => "PIN_INVALID",
            Self::StaffLocked => "STAFF_LOCKED",
            Self::LoginRateLimited => "LOGIN_RATE_LIMITED",
            Self::PinTooWeak => "PIN_TOO_WEAK",
            Self::NameTaken => "NAME_TAKEN",
            Self::StaffCodeTaken => "STAFF_CODE_TAKEN",
            Self::TableNumberTaken => "TABLE_NUMBER_TAKEN",
            Self::CategoryNotEmpty => "CATEGORY_NOT_EMPTY",
            Self::LastOwner => "LAST_OWNER",
            Self::SelfChangeNotAllowed => "SELF_CHANGE_NOT_ALLOWED",
            Self::EditConflict => "EDIT_CONFLICT",
            Self::RefundNotNeeded => "REFUND_NOT_NEEDED",
            Self::UploadRejected => "UPLOAD_REJECTED",
            Self::UploadTooLarge => "UPLOAD_TOO_LARGE",
            Self::ReportDateInvalid => "REPORT_DATE_INVALID",
        }
    }

    /// HTTP status of the code (5.8).
    pub fn status(self) -> StatusCode {
        match self {
            Self::InvalidRequest | Self::IdempotencyKeyRequired => StatusCode::BAD_REQUEST,
            Self::Unauthenticated
            | Self::SessionLocked
            | Self::SessionExpired
            | Self::LoginFailed
            | Self::PinInvalid => StatusCode::UNAUTHORIZED,
            Self::Forbidden | Self::CsrfRejected | Self::StepUpRequired | Self::ApproverInvalid => {
                StatusCode::FORBIDDEN
            }
            Self::NotFound
            | Self::OutletNotFound
            | Self::TableQrInvalid
            | Self::OrderNotFound
            | Self::BillNotFound => StatusCode::NOT_FOUND,
            Self::OutletClosed
            | Self::OrderingPaused
            | Self::ItemSoldOut
            | Self::TotalChanged
            | Self::OrderStatusConflict
            | Self::OrderNotPayable
            | Self::OrderAlreadyPaid
            | Self::OrderNotCancellable
            | Self::ReorderNotAllowed
            | Self::UndoWindowPassed
            | Self::ReturnWindowPassed
            | Self::PaymentInProgress
            | Self::ExtendNotAllowed
            | Self::UnavailableItemsNotAcknowledged
            | Self::IdempotencyInProgress
            | Self::NameTaken
            | Self::StaffCodeTaken
            | Self::TableNumberTaken
            | Self::CategoryNotEmpty
            | Self::LastOwner
            | Self::SelfChangeNotAllowed
            | Self::EditConflict
            | Self::RefundNotNeeded => StatusCode::CONFLICT,
            Self::TableQrRevoked
            | Self::TableInactive
            | Self::BillExpired
            | Self::BillCancelled => StatusCode::GONE,
            Self::PayloadTooLarge | Self::UploadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::UnsupportedMediaType | Self::UploadRejected => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::HostNotAllowed => StatusCode::MISDIRECTED_REQUEST,
            Self::ValidationFailed
            | Self::CartEmpty
            | Self::CartTooLarge
            | Self::OptionSelectionInvalid
            | Self::OrderTotalTooLarge
            | Self::TransitionNotAllowed
            | Self::BillCodeInvalid
            | Self::CashInsufficient
            | Self::IdempotencyKeyReused
            | Self::PinTooWeak
            | Self::ReportDateInvalid => StatusCode::UNPROCESSABLE_ENTITY,
            Self::UnknownDeviceBlocked | Self::StaffLocked => StatusCode::LOCKED,
            Self::RateLimited
            | Self::AnnounceTooSoon
            | Self::PaymentCheckTooSoon
            | Self::OrderRateLimited
            | Self::TooManyUnpaidOrders
            | Self::TableUnpaidLimit
            | Self::LoginRateLimited => StatusCode::TOO_MANY_REQUESTS,
            Self::Internal => StatusCode::INTERNAL_SERVER_ERROR,
            Self::GatewayRejected => StatusCode::BAD_GATEWAY,
            Self::ServiceBusy | Self::QrisUnavailable | Self::GatewayUnavailable => {
                StatusCode::SERVICE_UNAVAILABLE
            }
        }
    }

    /// The binding 5.8 text for `surface` (D-74: the only owner of these strings). `{x}`
    /// placeholders are filled from `details` by [`render_message`]. Only TOTAL_CHANGED and
    /// ORDER_ALREADY_PAID differ between the customer and the staff surface.
    pub fn message(self, surface: ErrorSurface) -> &'static str {
        match (self, surface) {
            (Self::TotalChanged, ErrorSurface::Staff) => {
                "Total tagihan {kode} tidak sama dengan yang tampil di layar. Belum ada uang yang dicatat. Muat ulang tagihan lalu cek totalnya."
            }
            (Self::OrderAlreadyPaid, ErrorSurface::Staff) => {
                "Tagihan {kode} sudah lunas lewat {metode} pukul {jam}. Jangan terima uang lagi. Nomor antreannya {queue_code}."
            }
            (Self::InvalidRequest, _) => {
                "Permintaan tidak bisa dibaca. Tidak ada perubahan. Muat ulang halaman lalu coba lagi."
            }
            (Self::ValidationFailed, _) => {
                "Ada data yang belum sesuai. Belum ada yang tersimpan. Periksa kolom yang ditandai, lalu coba lagi."
            }
            (Self::NotFound, _) => {
                "Halaman atau data tidak ditemukan. Tidak ada perubahan. Periksa alamatnya atau kembali ke halaman sebelumnya."
            }
            (Self::RateLimited, _) => {
                "Terlalu banyak percobaan dalam waktu singkat. Tidak ada perubahan. Coba lagi dalam {retry_after_s} detik."
            }
            (Self::PayloadTooLarge, _) => {
                "Data yang dikirim terlalu besar. Belum ada yang tersimpan. Perkecil isinya lalu kirim ulang."
            }
            (Self::UnsupportedMediaType, _) => {
                "Format data tidak didukung. Belum ada yang tersimpan. Muat ulang halaman lalu coba lagi."
            }
            (Self::ServiceBusy, _) => {
                "Server sedang sibuk. Data belum berubah. Coba lagi beberapa detik lagi."
            }
            (Self::Internal, _) => {
                "Terjadi gangguan di server. Data belum berubah. Coba lagi, atau minta bantuan kasir."
            }
            (Self::OutletNotFound, _) => {
                "Outlet tidak ditemukan. Belum ada pesanan yang dibuat. Pindai ulang QR di meja atau konter."
            }
            (Self::TableQrInvalid, _) => {
                "QR meja ini tidak dikenali. Belum ada pesanan yang dibuat. Pindai QR di meja lagi atau minta bantuan kasir."
            }
            (Self::TableQrRevoked, _) => {
                "QR meja ini sudah diganti dan tidak bisa dipakai lagi. Belum ada pesanan yang dibuat. Pindai QR terbaru di meja, atau pesan untuk dibawa pulang."
            }
            (Self::TableInactive, _) => {
                "Meja ini sedang tidak dipakai. Belum ada pesanan yang dibuat. Pindai QR di meja lain, atau pesan untuk dibawa pulang."
            }
            (Self::OutletClosed, _) => {
                "Outlet sedang tutup. Belum ada pesanan yang dibuat. Silakan pesan lagi saat outlet buka."
            }
            (Self::OrderingPaused, _) => {
                "Outlet sedang berhenti menerima pesanan sementara. Belum ada pesanan yang dibuat. Coba lagi sebentar lagi atau pesan langsung di kasir."
            }
            (Self::CartEmpty, _) => {
                "Keranjang masih kosong. Belum ada pesanan yang dibuat. Pilih menu terlebih dahulu."
            }
            (Self::CartTooLarge, _) => {
                "Isi keranjang melebihi batas. Belum ada pesanan yang dibuat. Kurangi jumlah menu lalu coba lagi."
            }
            (Self::OptionSelectionInvalid, _) => {
                "Ada pilihan menu yang belum lengkap. Pesanan belum dibuat. Lengkapi pilihan yang ditandai."
            }
            (Self::OrderTotalTooLarge, _) => {
                "Total pesanan melebihi batas Rp{max} per pesanan. Belum ada pesanan yang dibuat. Kurangi jumlah menu atau pesan langsung di kasir."
            }
            (Self::ItemSoldOut, _) => {
                "{Nama menu} baru saja habis. Pesanan belum dibuat dan belum ada pembayaran. Hapus menu itu atau pilih pengganti."
            }
            (Self::TotalChanged, _) => {
                "Harga beberapa menu berubah sejak menu dibuka. Pesanan belum dibuat dan belum ada pembayaran. Cek total baru sebelum memesan."
            }
            (Self::OrderNotFound, _) => {
                "Pesanan tidak ditemukan. Status pembayarannya tidak bisa ditampilkan di sini. Periksa tautan pesanan, atau tanya kasir sambil menunjukkan bukti bayar."
            }
            (Self::OrderStatusConflict, _) => {
                "Pesanan {queue_code} sudah diubah dari perangkat lain menjadi {status}. Tidak ada perubahan baru. Layar sudah diperbarui."
            }
            (Self::OrderNotPayable, _) => {
                "Pesanan ini sudah tidak bisa dibayar. Pembayaran baru untuk pesanan ini tidak diterima. Buat pesanan baru dari menu, atau tanya kasir bila saldomu sempat terpotong."
            }
            (Self::OrderAlreadyPaid, _) => {
                "Pesanan ini sudah lunas. Jangan bayar lagi. Lihat status pesanan untuk nomor antreanmu."
            }
            (Self::OrderNotCancellable, _) => {
                "Pesanan ini sudah tidak bisa dibatalkan. Status pembayaran tidak berubah. Tanyakan ke kasir bila perlu bantuan."
            }
            (Self::ReorderNotAllowed, _) => {
                "Pesanan ini masih aktif. Tidak ada pesanan baru yang dibuat. Lanjutkan pembayaran pesanan ini."
            }
            (Self::TransitionNotAllowed, _) => {
                "Langkah ini tidak tersedia untuk status pesanan sekarang. Tidak ada perubahan. Pilih tombol yang tampil di tiket."
            }
            (Self::UndoWindowPassed, _) => {
                "Waktu untuk mengurungkan sudah lewat. Status pesanan tetap. Gunakan Kembalikan bila perlu."
            }
            (Self::ReturnWindowPassed, _) => {
                "Pesanan ini sudah lebih dari 30 menit di status sekarang. Status pesanan tetap. Minta pemilik bila perlu koreksi."
            }
            (Self::AnnounceTooSoon, _) => {
                "Nomor ini baru saja dipanggil. Panggilan tetap tampil di layar antrean. Panggil ulang lagi dalam {retry_after_s} detik."
            }
            (Self::QrisUnavailable, _) => {
                "Pembayaran QRIS sedang tidak tersedia di outlet ini. Belum ada saldo terpotong. Pilih bayar tunai di kasir."
            }
            (Self::GatewayUnavailable, _) => {
                "QRIS belum bisa dibuat karena layanan pembayaran sedang gangguan. Pesanan tersimpan dan belum ada saldo terpotong. Bayar tunai di kasir dengan kode tagihan."
            }
            (Self::GatewayRejected, _) => {
                "QRIS tidak bisa dibuat untuk pesanan ini. Tidak ada saldo terpotong. Bayar tunai di kasir."
            }
            (Self::PaymentInProgress, _) => {
                "Pembayaran QRIS pesanan ini sedang diproses. Jangan bayar dua kali. Tunggu sebentar sampai status terdeteksi."
            }
            (Self::PaymentCheckTooSoon, _) => {
                "Status pembayaran baru saja dicek. Pembayaranmu tetap dipantau otomatis. Cek lagi dalam {retry_after_s} detik."
            }
            (Self::ExtendNotAllowed, _) => {
                "Waktu kode tagihan belum bisa ditambah. Kode masih berlaku. Tambah waktu saat sisa 5 menit atau kurang."
            }
            (Self::BillCodeInvalid, _) => {
                "Kode tagihan terdiri dari 6 huruf atau angka 2 sampai 9. Belum ada uang diterima. Ketik ulang atau pindai lagi."
            }
            (Self::BillNotFound, _) => {
                "Kode tagihan tidak ditemukan. Belum ada uang diterima. Periksa kode di HP pembeli atau pindai ulang."
            }
            (Self::BillExpired, _) => {
                "Tagihan {kode} kedaluwarsa pukul {jam}. Belum ada uang yang dicatat dan pesanan belum masuk dapur. Buat ulang tagihan dengan harga dan stok terbaru."
            }
            (Self::BillCancelled, _) => {
                "Tagihan ini sudah dibatalkan. Belum ada uang diterima. Minta pembeli membuat pesanan baru dari HP."
            }
            (Self::CashInsufficient, _) => {
                "Uang diterima kurang Rp{selisih} dari total. Tagihan belum dicatat lunas. Masukkan jumlah uang yang benar."
            }
            (Self::UnavailableItemsNotAcknowledged, _) => {
                "Ada menu di tagihan ini yang sudah habis. Belum ada uang dicatat. Beri tahu pembeli, centang konfirmasi, lalu lanjutkan."
            }
            (Self::IdempotencyKeyRequired, _) => {
                "Permintaan tidak lengkap. Tidak ada perubahan. Muat ulang halaman lalu coba lagi."
            }
            (Self::IdempotencyKeyReused, _) => {
                "Permintaan ini berbeda dari percobaan sebelumnya. Tidak ada transaksi ganda. Muat ulang halaman lalu coba lagi."
            }
            (Self::IdempotencyInProgress, _) => {
                "Permintaan sebelumnya masih diproses. Tidak ada transaksi ganda. Tunggu sebentar."
            }
            (Self::Unauthenticated, _) => {
                "Sesi tidak ditemukan. Data yang sudah dikonfirmasi tetap tersimpan. Masuk lagi dengan kode staf dan PIN."
            }
            (Self::SessionLocked, _) => {
                "Layar dikunci karena tidak ada aktivitas selama 15 menit. Keranjang dan tagihan yang sedang dibuka tetap tersimpan. Masukkan PIN untuk lanjut."
            }
            (Self::SessionExpired, _) => {
                "Sesi kerja berakhir setelah 12 jam. Semua transaksi yang sudah dikonfirmasi tetap tersimpan. Masuk lagi untuk lanjut."
            }
            (Self::UnknownDeviceBlocked, _) => {
                "Terlalu banyak PIN salah dari perangkat yang belum dikenal. Akun belum bisa dibuka dari perangkat ini. Masuk dari perangkat kasir biasa atau minta pemilik membuka kunci."
            }
            (Self::OrderRateLimited, _) => {
                "Terlalu banyak pesanan dari HP ini dalam 10 menit terakhir. Belum ada pesanan baru yang dibuat. Tunggu {menit} menit, atau pesan langsung di kasir."
            }
            (Self::TooManyUnpaidOrders, _) => {
                "Masih ada pesanan yang belum dibayar dari HP ini. Belum ada pesanan baru. Bayar atau batalkan pesanan sebelumnya dulu."
            }
            (Self::TableUnpaidLimit, _) => {
                "{table_label} sudah punya {k} pesanan yang belum dibayar. Pesanan baru belum dibuat. Bayar pesananmu yang belum lunas atau minta bantuan kasir."
            }
            (Self::HostNotAllowed, _) => {
                "Alamat server tidak dikenali. Tidak ada perubahan. Buka alamat resmi outlet ini."
            }
            (Self::Forbidden, _) => {
                "Akun ini tidak punya izin untuk {aksi}. Tidak ada data yang berubah. Minta pemilik atau manajer melakukannya."
            }
            (Self::CsrfRejected, _) => {
                "Permintaan ditolak karena tidak dikirim dari halaman Pesan Mandiri. Tidak ada data yang berubah. Muat ulang halaman lalu coba lagi."
            }
            (Self::StepUpRequired, _) => {
                "{Aksi} butuh PIN pemilik. Perubahan belum dilakukan. Minta pemilik memasukkan PIN."
            }
            (Self::ApproverInvalid, _) => {
                "PIN pemilik tidak cocok. Perubahan belum dilakukan. Minta pemilik memasukkan PIN-nya."
            }
            (Self::LoginFailed, _) => {
                "Kode staf atau PIN salah. Periksa lagi, atau tanyakan kode staf ke pemilik."
            }
            (Self::PinInvalid, _) => {
                "PIN salah. Belum masuk ke akun. Sisa {attempts_left} percobaan sebelum kode {staff_code} dikunci 5 menit di perangkat ini."
            }
            (Self::StaffLocked, _) => {
                "Kode {staff_code} dikunci 5 menit karena PIN salah 3 kali. Tidak ada data yang berubah. Coba lagi pukul {jam} atau minta pemilik membuka kunci."
            }
            (Self::LoginRateLimited, _) => {
                "Terlalu banyak percobaan masuk dari perangkat ini. Tidak ada akun yang berubah. Coba lagi dalam {menit} menit."
            }
            (Self::PinTooWeak, _) => {
                "PIN terlalu mudah ditebak. PIN belum disimpan. Hindari angka yang sama semua atau berurutan."
            }
            (Self::NameTaken, _) => {
                "Nama ini sudah dipakai. Data belum disimpan. Gunakan nama lain."
            }
            (Self::StaffCodeTaken, _) => {
                "Kode staf ini sudah dipakai. Data belum disimpan. Gunakan kode lain."
            }
            (Self::TableNumberTaken, _) => {
                "Nomor meja ini sudah ada. Data belum disimpan. Gunakan nomor lain."
            }
            (Self::CategoryNotEmpty, _) => {
                "Kategori masih berisi menu. Kategori belum dihapus. Pindahkan atau arsipkan menunya dulu."
            }
            (Self::LastOwner, _) => {
                "Akun ini satu-satunya pemilik aktif. Perubahan belum disimpan. Tambahkan pemilik lain dulu."
            }
            (Self::SelfChangeNotAllowed, _) => {
                "Peran atau status akun ini tidak bisa diubah dari akun ini sendiri. Data belum disimpan. Minta pemilik mengubahnya dari akun lain."
            }
            (Self::EditConflict, _) => {
                "Data ini sudah diubah di perangkat lain. Perubahan belum disimpan. Muat ulang lalu ulangi perubahan."
            }
            (Self::RefundNotNeeded, _) => {
                "Pembayaran ini tidak perlu dikembalikan atau sudah ditandai dikembalikan. Tidak ada perubahan. Muat ulang daftar pengembalian."
            }
            (Self::UploadRejected, _) => {
                "File ini bukan foto JPG, PNG, atau WebP. Foto menu belum berubah. Pilih foto lain."
            }
            (Self::UploadTooLarge, _) => {
                "Foto terlalu besar (maksimal 3 MB dan 4096 x 4096 piksel). Foto menu belum berubah. Pilih foto yang lebih kecil."
            }
            (Self::ReportDateInvalid, _) => {
                "Tanggal laporan tidak valid. Tidak ada data yang diubah. Pilih tanggal dari kalender."
            }
        }
    }

    /// The placeholder-free variant used when `details` cannot fill every `{x}` (the 5.8
    /// fallbacks: "Ada menu yang baru saja habis.", "Total tagihan ini ...", "Tagihan ini
    /// sudah lunas ...", the FORBIDDEN default "melakukan aksi ini"). Equals [`Self::message`]
    /// for codes without placeholders.
    pub fn fallback_message(self, surface: ErrorSurface) -> &'static str {
        match (self, surface) {
            (Self::TotalChanged, ErrorSurface::Staff) => {
                "Total tagihan ini tidak sama dengan yang tampil di layar. Belum ada uang yang dicatat. Muat ulang tagihan lalu cek totalnya."
            }
            (Self::OrderAlreadyPaid, ErrorSurface::Staff) => {
                "Tagihan ini sudah lunas. Jangan terima uang lagi. Lihat nomor antrean pesanan ini di layar."
            }
            (Self::RateLimited, _) => {
                "Terlalu banyak percobaan dalam waktu singkat. Tidak ada perubahan. Coba lagi sebentar lagi."
            }
            (Self::OrderTotalTooLarge, _) => {
                "Total pesanan melebihi batas per pesanan. Belum ada pesanan yang dibuat. Kurangi jumlah menu atau pesan langsung di kasir."
            }
            (Self::ItemSoldOut, _) => {
                "Ada menu yang baru saja habis. Pesanan belum dibuat dan belum ada pembayaran. Hapus menu itu atau pilih pengganti."
            }
            (Self::OrderStatusConflict, _) => {
                "Pesanan ini sudah diubah dari perangkat lain. Tidak ada perubahan baru. Layar sudah diperbarui."
            }
            (Self::AnnounceTooSoon, _) => {
                "Nomor ini baru saja dipanggil. Panggilan tetap tampil di layar antrean. Panggil ulang lagi sebentar lagi."
            }
            (Self::PaymentCheckTooSoon, _) => {
                "Status pembayaran baru saja dicek. Pembayaranmu tetap dipantau otomatis. Cek lagi sebentar lagi."
            }
            (Self::BillExpired, _) => {
                "Tagihan ini sudah kedaluwarsa. Belum ada uang yang dicatat dan pesanan belum masuk dapur. Buat ulang tagihan dengan harga dan stok terbaru."
            }
            (Self::CashInsufficient, _) => {
                "Uang diterima kurang dari total. Tagihan belum dicatat lunas. Masukkan jumlah uang yang benar."
            }
            (Self::OrderRateLimited, _) => {
                "Terlalu banyak pesanan dari HP ini dalam 10 menit terakhir. Belum ada pesanan baru yang dibuat. Tunggu beberapa menit, atau pesan langsung di kasir."
            }
            (Self::TableUnpaidLimit, _) => {
                "Meja ini sudah punya pesanan yang belum dibayar. Pesanan baru belum dibuat. Bayar pesananmu yang belum lunas atau minta bantuan kasir."
            }
            (Self::Forbidden, _) => {
                "Akun ini tidak punya izin untuk melakukan aksi ini. Tidak ada data yang berubah. Minta pemilik atau manajer melakukannya."
            }
            (Self::StepUpRequired, _) => {
                "Aksi ini butuh PIN pemilik. Perubahan belum dilakukan. Minta pemilik memasukkan PIN."
            }
            (Self::PinInvalid, _) => {
                "PIN salah. Belum masuk ke akun. Periksa PIN lalu coba lagi sebelum kode dikunci 5 menit."
            }
            (Self::StaffLocked, _) => {
                "Kode staf ini dikunci 5 menit karena PIN salah 3 kali. Tidak ada data yang berubah. Coba lagi 5 menit lagi atau minta pemilik membuka kunci."
            }
            (Self::LoginRateLimited, _) => {
                "Terlalu banyak percobaan masuk dari perangkat ini. Tidak ada akun yang berubah. Coba lagi beberapa menit lagi."
            }
            (
                Self::InvalidRequest
                | Self::ValidationFailed
                | Self::NotFound
                | Self::PayloadTooLarge
                | Self::UnsupportedMediaType
                | Self::ServiceBusy
                | Self::Internal
                | Self::OutletNotFound
                | Self::TableQrInvalid
                | Self::TableQrRevoked
                | Self::TableInactive
                | Self::OutletClosed
                | Self::OrderingPaused
                | Self::CartEmpty
                | Self::CartTooLarge
                | Self::OptionSelectionInvalid
                | Self::TotalChanged
                | Self::OrderNotFound
                | Self::OrderNotPayable
                | Self::OrderAlreadyPaid
                | Self::OrderNotCancellable
                | Self::ReorderNotAllowed
                | Self::TransitionNotAllowed
                | Self::UndoWindowPassed
                | Self::ReturnWindowPassed
                | Self::QrisUnavailable
                | Self::GatewayUnavailable
                | Self::GatewayRejected
                | Self::PaymentInProgress
                | Self::ExtendNotAllowed
                | Self::BillCodeInvalid
                | Self::BillNotFound
                | Self::BillCancelled
                | Self::UnavailableItemsNotAcknowledged
                | Self::IdempotencyKeyRequired
                | Self::IdempotencyKeyReused
                | Self::IdempotencyInProgress
                | Self::Unauthenticated
                | Self::SessionLocked
                | Self::SessionExpired
                | Self::UnknownDeviceBlocked
                | Self::TooManyUnpaidOrders
                | Self::HostNotAllowed
                | Self::CsrfRejected
                | Self::ApproverInvalid
                | Self::LoginFailed
                | Self::PinTooWeak
                | Self::NameTaken
                | Self::StaffCodeTaken
                | Self::TableNumberTaken
                | Self::CategoryNotEmpty
                | Self::LastOwner
                | Self::SelfChangeNotAllowed
                | Self::EditConflict
                | Self::RefundNotNeeded
                | Self::UploadRejected
                | Self::UploadTooLarge
                | Self::ReportDateInvalid,
                _,
            ) => self.message(surface),
        }
    }
}

impl ErrorCode {
    /// True for SERVICE_BUSY, GATEWAY_UNAVAILABLE, IDEMPOTENCY_IN_PROGRESS, RATE_LIMITED, every
    /// other 429 code and INTERNAL (5.8).
    pub fn retryable(self) -> bool {
        matches!(
            self,
            Self::ServiceBusy
                | Self::GatewayUnavailable
                | Self::IdempotencyInProgress
                | Self::Internal
        ) || self.status() == StatusCode::TOO_MANY_REQUESTS
    }
}

impl std::fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The message of `code` for `surface` with `{x}` filled from `details` (strings and
/// numbers); the placeholder-free [`ErrorCode::fallback_message`] when a value is missing.
/// `IntoResponse for AppError` and `pos_ui::components::error_state` both render with this.
pub fn render_message(
    code: ErrorCode,
    surface: ErrorSurface,
    details: Option<&serde_json::Value>,
) -> String {
    if code == ErrorCode::StepUpRequired
        && details
            .and_then(|d| d.get("form"))
            .and_then(serde_json::Value::as_str)
            == Some("void")
    {
        return STEP_UP_VOID.to_owned();
    }
    if let Some(text) = fill_placeholders(code.message(surface), details) {
        return text;
    }
    if code == ErrorCode::OrderAlreadyPaid
        && surface == ErrorSurface::Staff
        && let Some(text) = fill_placeholders(ALREADY_PAID_NO_CODE, details)
    {
        return text;
    }
    code.fallback_message(surface).to_owned()
}

/// One invalid field. `message` is Bahasa Indonesia and names the fix (the 3.8 field copy,
/// `text::FieldRule`), for example "Nama meja maksimal 20 karakter.".
#[derive(Debug, Clone, Serialize)]
pub struct FieldError {
    /// JSON path of the field, for example `lines[0].option_ids`.
    pub field: String,
    /// Stable machine code, for example `required`, `too_long`, `invalid`.
    pub code: &'static str,
    /// What to fix, in Bahasa Indonesia.
    pub message: String,
}

impl FieldError {
    /// Builds a field error.
    pub fn new(field: impl Into<String>, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            code,
            message: message.into(),
        }
    }
}

/// Every failure a service or extractor can return. Messages come only from the catalogue
/// (no free-text override, D-74); variable parts travel in `details`.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// A catalogue code with optional details and the surface its message is written for.
    #[error("{code:?}")]
    Coded {
        /// The code.
        code: ErrorCode,
        /// Values for the placeholders and extra data for the client, for example
        /// `{"quote": ...}`.
        details: Option<serde_json::Value>,
        /// Customer (default) or staff.
        surface: ErrorSurface,
    },
    /// Field errors (VALIDATION_FAILED).
    #[error("validation failed")]
    Validation(Vec<FieldError>),
    /// Token bucket empty (RATE_LIMITED, 429 with `Retry-After`).
    #[error("rate limited; retry after {retry_after_s} s")]
    RateLimited {
        /// Seconds until the next attempt can succeed.
        retry_after_s: u64,
    },
    /// Payment gateway failure (GATEWAY_UNAVAILABLE or GATEWAY_REJECTED).
    #[error("payment gateway: {0}")]
    Gateway(#[from] GatewayError),
    /// Database failure (SERVICE_BUSY when busy, otherwise INTERNAL).
    #[error("database: {0}")]
    Db(#[from] sqlx::Error),
    /// Unexpected condition (INTERNAL); the text is logged, never sent.
    #[error("internal: {0}")]
    Internal(String),
}

impl AppError {
    /// An error with the code's catalogue message (customer surface).
    pub fn coded(code: ErrorCode) -> Self {
        Self::Coded {
            code,
            details: None,
            surface: ErrorSurface::Customer,
        }
    }

    /// A 429 code other than RATE_LIMITED (ORDER_RATE_LIMITED, LOGIN_RATE_LIMITED,
    /// PAYMENT_CHECK_TOO_SOON, ANNOUNCE_TOO_SOON, ...): `details.retry_after_s` and
    /// `details.menit` (minutes, rounded up) fill the placeholders and the `Retry-After` header.
    pub fn too_many(code: ErrorCode, retry_after_s: u64) -> Self {
        let secs = retry_after_s.max(1);
        Self::coded(code).with_details(serde_json::json!({
            "retry_after_s": secs,
            "menit": secs.div_ceil(60),
        }))
    }

    /// An unexpected condition (INTERNAL); the text is logged, never sent.
    pub fn internal(message: impl Into<String>) -> Self {
        Self::Internal(message.into())
    }

    /// Attaches details, merging into existing details objects (only meaningful for `Coded`;
    /// other variants are returned unchanged).
    pub fn with_details(self, details: serde_json::Value) -> Self {
        match self {
            Self::Coded {
                code,
                details: old,
                surface,
            } => {
                let merged = match (old, details) {
                    (Some(serde_json::Value::Object(mut a)), serde_json::Value::Object(b)) => {
                        a.extend(b);
                        serde_json::Value::Object(a)
                    }
                    (_, new) => new,
                };
                Self::Coded {
                    code,
                    details: Some(merged),
                    surface,
                }
            }
            other => other,
        }
    }

    /// Selects the staff (cashier) variant of the message (5.8, D-74). Applied to every error
    /// returned by `cashier.rs` and `counter.rs` (except `create_counter_order`).
    pub fn for_staff(self) -> Self {
        match self {
            Self::Coded { code, details, .. } => Self::Coded {
                code,
                details,
                surface: ErrorSurface::Staff,
            },
            other => other,
        }
    }

    /// The surface the message is written for (`Customer` unless [`Self::for_staff`]).
    pub fn surface(&self) -> ErrorSurface {
        match self {
            Self::Coded { surface, .. } => *surface,
            Self::Validation(_)
            | Self::RateLimited { .. }
            | Self::Gateway(_)
            | Self::Db(_)
            | Self::Internal(_) => ErrorSurface::Customer,
        }
    }

    /// One field error.
    pub fn field(field: impl Into<String>, code: &'static str, message: impl Into<String>) -> Self {
        Self::Validation(vec![FieldError::new(field, code, message)])
    }

    /// Validation -> VALIDATION_FAILED; Db(PoolTimedOut or SQLITE_BUSY) -> SERVICE_BUSY;
    /// Db(_) and Internal -> INTERNAL; Gateway(Timeout | Unavailable) -> GATEWAY_UNAVAILABLE;
    /// other Gateway errors -> GATEWAY_REJECTED.
    pub fn error_code(&self) -> ErrorCode {
        match self {
            Self::Coded { code, .. } => *code,
            Self::Validation(_) => ErrorCode::ValidationFailed,
            Self::RateLimited { .. } => ErrorCode::RateLimited,
            Self::Gateway(GatewayError::Timeout | GatewayError::Unavailable(_)) => {
                ErrorCode::GatewayUnavailable
            }
            Self::Gateway(
                GatewayError::Rejected { .. }
                | GatewayError::Unauthorized
                | GatewayError::InvalidSignature
                | GatewayError::InvalidResponse(_)
                | GatewayError::NotConfigured,
            ) => ErrorCode::GatewayRejected,
            Self::Db(e) if is_busy(e) => ErrorCode::ServiceBusy,
            Self::Db(_) | Self::Internal(_) => ErrorCode::Internal,
        }
    }

    /// The details object, if any (RateLimited carries `retry_after_s`).
    pub fn details(&self) -> Option<serde_json::Value> {
        match self {
            Self::Coded { details, .. } => details.clone(),
            Self::RateLimited { retry_after_s } => {
                Some(serde_json::json!({ "retry_after_s": retry_after_s }))
            }
            Self::Validation(_) | Self::Gateway(_) | Self::Db(_) | Self::Internal(_) => None,
        }
    }

    /// The Indonesian message as rendered to clients ([`render_message`]).
    pub fn message(&self) -> String {
        render_message(self.error_code(), self.surface(), self.details().as_ref())
    }

    /// Seconds for the `Retry-After` header: every 429 and 503 carries one, as does
    /// IDEMPOTENCY_IN_PROGRESS (`Retry-After: 1`, 05 3.13).
    pub fn retry_after_s(&self) -> Option<u64> {
        match self {
            Self::RateLimited { retry_after_s } => Some((*retry_after_s).max(1)),
            _ => match self.error_code() {
                ErrorCode::IdempotencyInProgress | ErrorCode::ServiceBusy => Some(1),
                ErrorCode::GatewayUnavailable | ErrorCode::QrisUnavailable => Some(5),
                code if code.status() == StatusCode::TOO_MANY_REQUESTS => self
                    .details()
                    .and_then(|d| d.get("retry_after_s").and_then(serde_json::Value::as_u64))
                    .or(Some(60)),
                _ => None,
            },
        }
    }
}

/// `true` for pool timeouts and SQLITE_BUSY / SQLITE_LOCKED (including extended codes).
fn is_busy(e: &sqlx::Error) -> bool {
    match e {
        sqlx::Error::PoolTimedOut => true,
        sqlx::Error::Database(d) => d
            .code()
            .and_then(|c| c.parse::<i64>().ok())
            .is_some_and(|c| matches!(c & 0xFF, 5 | 6)),
        _ => false,
    }
}

/// Replaces `{key}` with `details[key]` (strings and numbers). `None` when a placeholder
/// remains unfilled.
fn fill_placeholders(template: &str, details: Option<&serde_json::Value>) -> Option<String> {
    if !template.contains('{') {
        return Some(template.to_owned());
    }
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after.find('}')?;
        let key = &after[..end];
        let value = details?.get(key)?;
        match value {
            serde_json::Value::String(s) => out.push_str(s),
            serde_json::Value::Number(n) => out.push_str(&n.to_string()),
            _ => return None,
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

#[derive(Serialize)]
struct ErrorBody<'a> {
    error: ErrorPayload<'a>,
}

#[derive(Serialize)]
struct ErrorPayload<'a> {
    code: ErrorCode,
    message: String,
    retryable: bool,
    details: Option<serde_json::Value>,
    fields: &'a [FieldError],
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let code = self.error_code();
        // 2.12: the events of a JSON route's server-side failures (pos-ui's `PageError` writes
        // the same names for pages, `page_failed` for its 5xx)
        match &self {
            Self::Internal(_) => {
                tracing::error!(
                    event = "request_failed",
                    error = %self,
                    code = code.as_str(),
                    "request failed"
                );
            }
            Self::Db(_) if code == ErrorCode::Internal => {
                tracing::error!(
                    event = "request_failed",
                    error = %self,
                    code = code.as_str(),
                    "request failed"
                );
            }
            Self::Db(_) => tracing::warn!(
                event = "database_busy",
                error = %self,
                code = code.as_str(),
                "database busy"
            ),
            Self::Gateway(_) => {
                tracing::warn!(
                    event = "payment_gateway_error",
                    error = %self,
                    code = code.as_str(),
                    "payment gateway error"
                );
            }
            Self::Coded { .. } | Self::Validation(_) | Self::RateLimited { .. } => {}
        }
        let no_fields: [FieldError; 0] = [];
        let fields: &[FieldError] = match &self {
            Self::Validation(fields) => fields,
            _ => &no_fields,
        };
        let body = ErrorBody {
            error: ErrorPayload {
                code,
                message: self.message(),
                retryable: code.retryable(),
                details: self.details(),
                fields,
            },
        };
        let mut res = (code.status(), Json(body)).into_response();
        let headers = res.headers_mut();
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        if let Some(secs) = self.retry_after_s()
            && let Ok(v) = HeaderValue::from_str(&secs.to_string())
        {
            headers.insert(header::RETRY_AFTER, v);
        }
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type SpecRow = (String, u16, Option<String>, Option<String>);

    /// One 5.8 row per code: `(code, status, customer text, cashier text)`; texts are `None`
    /// for "05" rows (their text is 05 7.8's). Returns `None` when the internal spec doc is absent.
    fn spec_rows() -> Option<Vec<SpecRow>> {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/BUILD_SPEC.md");
        let spec = std::fs::read_to_string(path).ok()?;
        let start = spec.find("### 5.8 Error catalogue").expect("5.8");
        let end = start + spec[start..].find("\n### 5.9").expect("5.9");
        let mut rows = Vec::new();
        // the catalogue is the first table of 5.8 (the 06 harness renames follow it)
        let table = spec[start..end]
            .lines()
            .skip_while(|l| !l.starts_with("| Code | HTTP | Message |"))
            .take_while(|l| l.starts_with('|'));
        for line in table.filter(|l| l.starts_with("| `")) {
            let cells: Vec<&str> = line.trim_matches('|').split(" | ").map(str::trim).collect();
            let codes: Vec<String> = cells[0]
                .split('`')
                .skip(1)
                .step_by(2)
                .map(str::to_owned)
                .collect();
            let statuses: Vec<u16> = cells[1]
                .split(", ")
                .map(|s| s.trim().parse().expect("status"))
                .collect();
            let text = cells[2];
            let (customer, cashier) = if text.starts_with("05") {
                (None, None)
            } else if let Some(rest) = text.strip_prefix("Customer: ") {
                let cut = rest.find(" Cashier").expect("cashier part");
                let cashier = rest[cut..]
                    .split_once(": ")
                    .map(|(_, c)| c.to_owned())
                    .expect("cashier text");
                (Some(rest[..cut].to_owned()), Some(cashier))
            } else {
                (Some(text.to_owned()), None)
            };
            for (i, code) in codes.iter().enumerate() {
                let status = if statuses.len() == 1 {
                    statuses[0]
                } else {
                    statuses[i]
                };
                rows.push((code.clone(), status, customer.clone(), cashier.clone()));
            }
        }
        Some(rows)
    }

    /// 05 7.8 default messages by code. Returns `None` when the internal architecture doc is absent.
    fn spec_05_messages() -> Option<std::collections::HashMap<String, String>> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../docs/research/05-architecture.md"
        );
        let doc = std::fs::read_to_string(path).ok()?;
        let start = doc.find("### 7.8 Error catalogue").expect("05 7.8");
        let end = start + doc[start..].find("\n## 8.").expect("05 section 8");
        Some(
            doc[start..end]
                .lines()
                .filter(|l| l.starts_with("| `"))
                .map(|l| {
                    let cells: Vec<&str> =
                        l.trim_matches('|').split(" | ").map(str::trim).collect();
                    (cells[0].trim_matches('`').to_owned(), cells[2].to_owned())
                })
                .collect(),
        )
    }

    /// The comparable core of a message: the trailing note in parentheses is dropped and every
    /// `{placeholder}` becomes `{}`.
    fn core_text(text: &str) -> String {
        let mut t = text.trim().trim_end_matches('.').to_owned();
        if t.ends_with(')')
            && let Some(i) = t.rfind(" (")
            && (t[i + 2..].starts_with("C-")
                || t[i + 2..].starts_with("replaces")
                || t[i + 2..].starts_with("05")
                || t[i + 2..].starts_with('`')
                || t[i + 2..].starts_with("when"))
        {
            t.truncate(i);
        }
        let mut out = String::new();
        let mut in_brace = false;
        for c in t.chars() {
            match c {
                '{' => {
                    in_brace = true;
                    out.push('{');
                }
                '}' => {
                    in_brace = false;
                    out.push('}');
                }
                _ if in_brace => {}
                _ => out.push(c),
            }
        }
        out.trim_end_matches('.').trim().to_owned()
    }

    #[test]
    fn catalogue_matches_the_build_spec_5_8_table() {
        let (Some(rows), Some(old)) = (spec_rows(), spec_05_messages()) else {
            assert_eq!(ErrorCode::ALL.len(), 73);
            return;
        };
        let mut problems = Vec::new();
        let names: Vec<&str> = ErrorCode::ALL.iter().map(|c| c.as_str()).collect();
        let spec_names: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(names, spec_names, "5.8: the variants in the table order");
        for (code, (name, status, customer, cashier)) in ErrorCode::ALL.iter().zip(&rows) {
            if code.status().as_u16() != *status {
                problems.push(format!(
                    "{name}: status {} != {status}",
                    code.status().as_u16()
                ));
            }
            let expected_customer = match customer {
                Some(t) => core_text(t),
                None => core_text(old.get(name).map(String::as_str).unwrap_or("")),
            };
            let got = core_text(code.message(ErrorSurface::Customer));
            if got != expected_customer {
                problems.push(format!(
                    "{name} customer:\n  code: {got}\n  spec: {expected_customer}"
                ));
            }
            if let Some(t) = cashier {
                let got = core_text(code.message(ErrorSurface::Staff));
                if got != core_text(t) {
                    problems.push(format!(
                        "{name} cashier:\n  code: {got}\n  spec: {}",
                        core_text(t)
                    ));
                }
            }
        }
        assert!(
            problems.is_empty(),
            "{} mismatches:\n{}",
            problems.len(),
            problems.join("\n")
        );
    }

    #[test]
    fn catalogue_is_complete_unique_and_clean() {
        let mut names: Vec<&str> = ErrorCode::ALL.iter().map(|c| c.as_str()).collect();
        assert_eq!(names.len(), 73);
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 73, "duplicate wire names");
        for code in ErrorCode::ALL {
            assert_eq!(
                serde_json::to_value(code).unwrap(),
                serde_json::Value::String(code.as_str().to_owned())
            );
            for surface in [ErrorSurface::Customer, ErrorSurface::Staff] {
                for msg in [code.message(surface), code.fallback_message(surface)] {
                    assert!(
                        !msg.contains('\u{2014}') && !msg.contains('\u{2013}'),
                        "{code}"
                    );
                    assert!(msg.ends_with('.'), "sentence: {code}");
                }
                assert!(
                    !code.fallback_message(surface).contains('{'),
                    "fallback is filled: {code}"
                );
            }
            assert!(code.status().is_client_error() || code.status().is_server_error());
        }
        // removed codes (A-7, D-70, 5.8) are gone
        for gone in [
            "TABLE_NOT_FOUND",
            "ORDER_VERSION_CONFLICT",
            "SETTINGS_CONFLICT",
        ] {
            assert!(!ErrorCode::ALL.iter().any(|c| c.as_str() == gone), "{gone}");
        }
        assert_eq!(ErrorCode::ALL[0], ErrorCode::InvalidRequest);
        assert_eq!(ErrorCode::ALL[72], ErrorCode::ReportDateInvalid);
    }

    #[test]
    fn only_two_codes_have_a_staff_variant() {
        let differ: Vec<ErrorCode> = ErrorCode::ALL
            .into_iter()
            .filter(|c| c.message(ErrorSurface::Customer) != c.message(ErrorSurface::Staff))
            .collect();
        assert_eq!(
            differ,
            [ErrorCode::TotalChanged, ErrorCode::OrderAlreadyPaid]
        );
    }

    #[test]
    fn retryable_is_the_5_8_rule() {
        let retryable: Vec<&str> = ErrorCode::ALL
            .into_iter()
            .filter(|c| c.retryable())
            .map(ErrorCode::as_str)
            .collect();
        assert_eq!(
            retryable,
            [
                "RATE_LIMITED",
                "SERVICE_BUSY",
                "INTERNAL",
                "ANNOUNCE_TOO_SOON",
                "GATEWAY_UNAVAILABLE",
                "PAYMENT_CHECK_TOO_SOON",
                "IDEMPOTENCY_IN_PROGRESS",
                "ORDER_RATE_LIMITED",
                "TOO_MANY_UNPAID_ORDERS",
                "TABLE_UNPAID_LIMIT",
                "LOGIN_RATE_LIMITED",
            ]
        );
    }

    #[test]
    fn mapping_of_variants() {
        assert_eq!(
            AppError::Validation(vec![]).error_code(),
            ErrorCode::ValidationFailed
        );
        assert_eq!(
            AppError::Db(sqlx::Error::PoolTimedOut).error_code(),
            ErrorCode::ServiceBusy
        );
        assert_eq!(
            AppError::Db(sqlx::Error::RowNotFound).error_code(),
            ErrorCode::Internal
        );
        assert_eq!(
            AppError::Gateway(GatewayError::Timeout).error_code(),
            ErrorCode::GatewayUnavailable
        );
        assert_eq!(
            AppError::Gateway(GatewayError::Unauthorized).error_code(),
            ErrorCode::GatewayRejected
        );
        assert_eq!(
            AppError::internal("invariant broken").error_code(),
            ErrorCode::Internal
        );
        assert_eq!(
            AppError::RateLimited { retry_after_s: 7 }.error_code(),
            ErrorCode::RateLimited
        );
        let staff = AppError::coded(ErrorCode::TotalChanged).for_staff();
        assert_eq!(staff.surface(), ErrorSurface::Staff);
        assert_eq!(
            AppError::coded(ErrorCode::TotalChanged).surface(),
            ErrorSurface::Customer
        );
    }

    #[test]
    fn placeholders_are_filled_or_fall_back() {
        let e = AppError::RateLimited { retry_after_s: 12 };
        assert!(
            e.message().ends_with("Coba lagi dalam 12 detik."),
            "{}",
            e.message()
        );
        let e = AppError::coded(ErrorCode::CashInsufficient)
            .for_staff()
            .with_details(serde_json::json!({"selisih": "5.000"}));
        assert_eq!(
            e.message(),
            "Uang diterima kurang Rp5.000 dari total. Tagihan belum dicatat lunas. Masukkan jumlah uang yang benar."
        );
        let e = AppError::coded(ErrorCode::StaffLocked)
            .with_details(serde_json::json!({"staff_code": "KASIR", "jam": "10.05"}));
        assert_eq!(
            e.message(),
            "Kode KASIR dikunci 5 menit karena PIN salah 3 kali. Tidak ada data yang berubah. Coba lagi pukul 10.05 atau minta pemilik membuka kunci."
        );
        let e = AppError::coded(ErrorCode::ItemSoldOut);
        assert_eq!(
            e.message(),
            "Ada menu yang baru saja habis. Pesanan belum dibuat dan belum ada pembayaran. Hapus menu itu atau pilih pengganti."
        );
        let e = AppError::coded(ErrorCode::ItemSoldOut)
            .with_details(serde_json::json!({"Nama menu": "Es Teh Manis"}));
        assert!(e.message().starts_with("Es Teh Manis baru saja habis."));
        // ORDER_ALREADY_PAID: customer text, staff with and without a bill code, fallback
        assert_eq!(
            AppError::coded(ErrorCode::OrderAlreadyPaid).message(),
            "Pesanan ini sudah lunas. Jangan bayar lagi. Lihat status pesanan untuk nomor antreanmu."
        );
        let paid = serde_json::json!({"kode": "K7P-4Q2", "metode": "Tunai", "jam": "11.54", "queue_code": "A-023"});
        assert_eq!(
            AppError::coded(ErrorCode::OrderAlreadyPaid)
                .for_staff()
                .with_details(paid)
                .message(),
            "Tagihan K7P-4Q2 sudah lunas lewat Tunai pukul 11.54. Jangan terima uang lagi. Nomor antreannya A-023."
        );
        let qris = serde_json::json!({"metode": "QRIS", "jam": "11.54", "queue_code": "A-023"});
        assert_eq!(
            AppError::coded(ErrorCode::OrderAlreadyPaid)
                .for_staff()
                .with_details(qris)
                .message(),
            "Tagihan ini sudah lunas lewat QRIS pukul 11.54. Jangan terima uang lagi. Nomor antreannya A-023."
        );
        assert!(
            AppError::coded(ErrorCode::OrderAlreadyPaid)
                .for_staff()
                .message()
                .starts_with("Tagihan ini sudah lunas.")
        );
        // TOTAL_CHANGED staff without a bill code: "Total tagihan ini ..."
        assert!(
            AppError::coded(ErrorCode::TotalChanged)
                .for_staff()
                .message()
                .starts_with("Total tagihan ini tidak sama")
        );
        // STEP_UP_REQUIRED: action label, void form, default
        let e = AppError::coded(ErrorCode::StepUpRequired)
            .with_details(serde_json::json!({"Aksi": "Mengubah tarif pajak"}));
        assert_eq!(
            e.message(),
            "Mengubah tarif pajak butuh PIN pemilik. Perubahan belum dilakukan. Minta pemilik memasukkan PIN."
        );
        let e = AppError::coded(ErrorCode::StepUpRequired)
            .with_details(serde_json::json!({"form": "void"}));
        assert_eq!(e.message(), STEP_UP_VOID);
        // FORBIDDEN default "melakukan aksi ini"
        assert_eq!(
            AppError::coded(ErrorCode::Forbidden).message(),
            "Akun ini tidak punya izin untuk melakukan aksi ini. Tidak ada data yang berubah. Minta pemilik atau manajer melakukannya."
        );
        // a 429 code carries retry_after_s and menit
        let e = AppError::too_many(ErrorCode::OrderRateLimited, 125);
        assert!(e.message().contains("Tunggu 3 menit"), "{}", e.message());
        assert_eq!(e.retry_after_s(), Some(125));
    }

    #[tokio::test]
    async fn json_body_shape_and_headers() {
        let res = AppError::RateLimited { retry_after_s: 30 }.into_response();
        assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(res.headers()[header::RETRY_AFTER], "30");
        assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 16)
            .await
            .unwrap();
        let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(v["error"]["code"], "RATE_LIMITED");
        assert_eq!(v["error"]["retryable"], true);
        assert_eq!(v["error"]["details"]["retry_after_s"], 30);
        assert_eq!(v["error"]["fields"], serde_json::json!([]));

        let res = AppError::field("lines[0].qty", "too_large", "Maksimal 20 porsi per menu.")
            .into_response();
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(res.headers().get(header::RETRY_AFTER).is_none());
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 16)
            .await
            .unwrap();
        let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(v["error"]["fields"][0]["field"], "lines[0].qty");
        assert_eq!(v["error"]["details"], serde_json::Value::Null);

        let res = AppError::Internal("secret path /etc/x".into()).into_response();
        assert_eq!(res.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 16)
            .await
            .unwrap();
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(
            !text.contains("/etc/x"),
            "internal text never reaches the client"
        );

        let res = AppError::coded(ErrorCode::IdempotencyInProgress).into_response();
        assert_eq!(res.headers()[header::RETRY_AFTER], "1");
        let res = AppError::too_many(ErrorCode::AnnounceTooSoon, 9).into_response();
        assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(res.headers()[header::RETRY_AFTER], "9");
    }
}
