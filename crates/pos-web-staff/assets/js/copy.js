// Staff page copy used by the page modules (BUILD_SPEC 0.3, 10.2 S0 to S4; 03 S0.5, S2.5, S3.5,
// S4.5 as corrected by 10.0): Bahasa Indonesia, no second-person pronoun, buttons in Title Case,
// messages in sentence case, errors as [what happened] + [money or order status] + [next step],
// "kode tagihan" on every surface. Status labels and catalogue messages come from the page's
// data island (pos_ui::copy and pos_core::error); only page-specific strings live here.
// Honesty rule C-06: once a QRIS code was shown, no string claims that no balance was deducted.

export const COPY = Object.freeze({
  // S2 scanner and lookup outcomes
  lookalike: "Kode tagihan tidak memakai huruf O, I, L atau angka 0 dan 1. Cek lagi kode di HP pembeli.",
  tooShort: "Kode tagihan terdiri dari 6 karakter, contoh K7P-4Q2. Baru terisi {n}.",
  searching: "Mencari tagihan {code}…",
  searchingLong: "Masih mencari tagihan {code}…",
  searchingSlow: "Server lambat menjawab. Belum ada uang yang diterima. Tunggu sebentar atau pindai ulang kodenya.",
  lookupTimeout: "Server belum menjawab pencarian tagihan. Belum ada uang yang diterima. Coba lagi.",
  lookupNetwork: "Gagal mencari tagihan karena koneksi terputus. Belum ada uang yang diterima. Coba lagi setelah tersambung.",
  tableQr: "Ini QR {label}, bukan kode tagihan.",
  tableQrNamed: "Ini QR meja {label}, bukan kode tagihan.",
  tableQrPlain: "Ini QR meja, bukan kode tagihan.",
  tableQrNext: "Belum ada uang diterima. Minta pembeli membuka halaman tagihan tunai di HP-nya.",
  receiptQr: "Ini QR struk pesanan {code}.",
  receiptQrPlain: "Ini QR struk pesanan, bukan kode tagihan.",
  receiptQrNext: "Struk hanya ada untuk pesanan yang sudah dibayar, jadi tidak ada uang yang perlu diterima. Pindai kode tagihan di HP pembeli bila ada tagihan lain.",
  orderQr: "Ini QR halaman pesanan {code}.",
  orderQrPlain: "Ini QR halaman pesanan, bukan kode tagihan.",
  orderQrNext: "Belum ada uang diterima. Minta pembeli menunjukkan kode tagihan di halaman pesanannya.",
  // S2 bill panel
  billOpened: "Tagihan {code} dibuka. Total {amount}.",
  billSwitched: "Tagihan {code} ditutup tanpa pembayaran. Tagihan tetap ada di daftar.",
  made: "Dibuat {time}",
  left: "Sisa {n} mnt",
  leftSpoken: "sisa {n} menit",
  nickname: "a.n. {name}",
  items: "{n} item",
  habisItem: "{item} sedang ditandai Habis. Tanyakan ke dapur sebelum menerima uang, atau batalkan tagihan.",
  habisAck: "Dapur sudah memastikan menu ini tersedia",
  note: "Catatan: {note}",
  subtotalItems: "Subtotal ({n} item)",
  closeBill: "Tutup",
  cancelBill: "Batalkan Tagihan",
  cancelTitle: "Batalkan tagihan {code}?",
  cancelled: "Tagihan {code} dibatalkan.",
  // S2 payment panel
  confirmLabel: "Konfirmasi Tunai · {amount}",
  confirmEnterAmount: "Masukkan uang yang diterima.",
  confirmShort: "Uang diterima kurang {amount}.",
  confirmAck: "Centang konfirmasi dapur dulu.",
  confirmOffline: "Konfirmasi tunai butuh koneksi ke server.",
  confirmUnknown: "Koneksi terputus saat konfirmasi. Status pembayaran belum pasti. Simpan uang pembeli dan jangan berikan kembalian dulu, lalu tekan Cek Status Pembayaran.",
  confirmUnknownReason: "Status pembayaran belum pasti. Jumlah uang dikunci sampai statusnya jelas.",
  holdChange: "Tahan kembalian sampai status pembayaran pasti.",
  confirmServer: "Konfirmasi gagal karena gangguan di server. Pembayaran belum tercatat dan pesanan belum masuk ke dapur. Coba lagi sebentar lagi.",
  checkPayment: "Cek Status Pembayaran",
  reloadBill: "Muat Ulang Tagihan",
  change: "Kembalian",
  changeNone: "-",
  changeGive: "Berikan ke pembeli.",
  changeExact: "Uang pas, tanpa kembalian.",
  changeShortTitle: "Kurang {amount}",
  changeShort: "Uang diterima belum cukup.",
  changeCaution: "Periksa lagi: kembalian {amount}.",
  tileExact: "Uang Pas",
  quickTiles: "Uang diterima cepat",
  // S2 events on the open bill
  paidElsewhere: "Tagihan {code} baru saja dilunasi di perangkat lain oleh {name} pukul {time}. Jangan terima uang lagi. Nomor antreannya {queue}.",
  paidByQris: "Tagihan {code} baru saja lunas lewat QRIS pukul {time}. Jangan terima uang lagi.",
  // a cash confirmation whose cashier `cash_bill.closed` cannot name (by_name null)
  paidElsewhereCash: "Tagihan {code} baru saja dilunasi tunai di perangkat lain pukul {time}. Jangan terima uang lagi.",
  cancelledByBuyer: "Pembeli membatalkan tagihan {code} pukul {time}. Pembayaran tidak tercatat, kembalikan uang pembeli jika sudah diterima.",
  cancelledByStaff: "Tagihan {code} dibatalkan oleh {name} pukul {time}. Pembayaran tidak tercatat, kembalikan uang pembeli jika sudah diterima.",
  switchedToQris: "Pembeli mengganti pembayaran tagihan {code} ke QRIS pukul {time}. Jangan terima uang tunai untuk tagihan ini.",
  replacedInfo: "Tagihan ini sudah dibuat ulang menjadi {code}. Belum ada uang yang dicatat untuk tagihan lama.",
  openReplacement: "Buka Tagihan {code}",
  recreate: "Buat Ulang Tagihan",
  recreatedSame: "Tagihan baru {code} sudah dibuat dengan total yang sama. Terima uang seperti biasa.",
  recreatedChanged: "Total berubah dari {old} menjadi {new} karena harga terbaru. Sampaikan total baru ke pembeli sebelum menerima uang.",
  // success panel
  successTitle: "Lunas. Pesanan masuk ke dapur.",
  queueCaption: "Nomor antrean",
  sayQueue: "Sebutkan nomor antrean {code} ke pembeli.",
  phoneShows: "HP pembeli sudah menampilkan nomor ini.",
  calledOnTv: "Nomor ini juga dipanggil di layar antrean.",
  trackHint: "Lacak pesanan dan simpan struk: pindai dengan kamera HP.",
  summaryTotal: "Total {amount}",
  summaryReceived: "Diterima {amount}",
  successSpoken: "Lunas. Nomor antrean {code}. Kembalian {amount}.",
  successSpokenNoChange: "Lunas. Nomor antrean {code}.",
  nextBill: "Tagihan Berikutnya",
  newOrder: "Pesanan Baru",
  print: "Cetak Struk",
  qrReceipt: "Struk digital",
  qrTracking: "Lacak pesanan",
  qrReceiptAlt: "QR struk digital pesanan {code}",
  qrTrackingAlt: "QR halaman lacak pesanan {code}",
  receiptTitle: "Struk Pembayaran",
  receiptMethod: "Dibayar {method}",
  // pending list
  newBill: "Tagihan tunai baru: {place}, {amount}.",
  newBills: "{n} tagihan tunai baru.",
  fresh: "Data terakhir {time}",
  // alerts
  alertLate: "Pembayaran QRIS terlambat {amount} untuk {target}. Uang pembeli perlu dikembalikan.",
  alertDouble: "Pembayaran QRIS ganda {amount} untuk {target}. Uang pembeli perlu dikembalikan.",
  alertsMany: "{n} pembayaran QRIS terlambat atau ganda. Uang pembeli perlu dikembalikan.",
  alertTarget: "pesanan {code}",
  alertTargetPlain: "pesanan ini",
  alertKindLate: "Pembayaran terlambat",
  alertKindDouble: "Pembayaran ganda",
  alertAt: "Masuk pukul {time}",
  alertRef: "Ref. {ref}",
  alertDetail: "Lihat Detail",
  // camera
  cameraDenied: "Akses kamera ditolak. Izinkan kamera di pengaturan peramban, atau pakai pemindai atau ketik kode tagihan.",
  cameraMissing: "Kamera tidak ditemukan di perangkat ini. Pakai pemindai atau ketik kode tagihan.",
  // logout guard
  guardBill: "Tagihan {code} sedang dibuka dan uangnya belum dikonfirmasi. Jika keluar, tagihan tetap menunggu di daftar dan jumlah uang yang diketik tidak disimpan.",
  guardCart: "Pesanan bungkus berisi {n} item dan belum dibayar. Jika keluar, isi pesanan bungkus tidak disimpan.",
  // shortcuts dialog lines
  shortcutF2: "membuka kolom kode tagihan.",
  shortcutEsc: "menutup tagihan yang sedang dibuka.",
  shortcutSlash: "mencari menu di Pesanan Bungkus (pintasan satu tombol).",

  // S3 Pesanan Bungkus
  added: "{item} ditambahkan. {n} item, total {amount}.",
  lineRemoved: "{item} dihapus dari pesanan.",
  cartCleared: "Keranjang dikosongkan.",
  ruleRequired: "Wajib, pilih {n}",
  ruleRange: "Wajib, pilih {min} sampai {max}",
  ruleOptionalOne: "Opsional, pilih 1",
  ruleOptionalMax: "Opsional, maks. {n}",
  pickFirst: "Pilih {group} dulu.",
  maxReached: "Maksimal {n} {group}.",
  addLabel: "Tambah ke Pesanan · {amount}",
  quantity: "Jumlah",
  cartSoldOut: "{item} baru saja habis. Hapus dari pesanan untuk melanjutkan.",
  removeLine: "Hapus dari Pesanan",
  priceChanged: "Harga {item} berubah dari {old} menjadi {new}. Total baru {amount}. Belum ada uang yang diterima.",
  totalChanged: "Harga menu berubah. Total baru {amount}. Belum ada uang yang diterima.",
  useNewPrice: "Pakai Harga Baru",
  useNewPriceFirst: "Tekan Pakai Harga Baru untuk melanjutkan.",
  taxChanged: "Tarif pajak atau biaya layanan berubah. Total sudah diperbarui.",
  payCash: "Buat Pesanan dan Terima Tunai · {amount}",
  payQris: "Tampilkan QRIS · {amount}",
  reasonEmpty: "Tambahkan menu dulu.",
  reasonSoldOut: "Hapus menu yang habis untuk melanjutkan.",
  reasonOffline: "Pesanan bungkus butuh koneksi ke server untuk dibuat.",
  createUnknownCash: "Koneksi terputus saat membuat pesanan. Belum pasti apakah pesanan dan uangnya sudah tercatat. Simpan uang pembeli dan jangan berikan kembalian dulu, lalu tekan Cek Status Pesanan.",
  createUnknownQris: "Koneksi terputus saat membuat QRIS. Belum pasti apakah pesanannya sudah dibuat. Tekan Cek Status Pesanan; pesanan tidak akan dibuat dua kali.",
  checkOrder: "Cek Status Pesanan",
  createReused: "Pesanan dengan isi yang sama sudah tercatat lewat percobaan sebelumnya yang jawabannya tidak sampai. Periksa Antrean Dapur dulu. Bila memang pesanan lain, tekan Tetap Buat Pesanan Baru.",
  createAnyway: "Tetap Buat Pesanan Baru",
  cartLocked: "Isi pesanan dan jumlah uang dikunci sampai status pesanan jelas.",
  // an unsafe request whose answer was lost: the server may have acted (0.3 error pattern)
  cashUnknown: "Koneksi terputus saat konfirmasi tunai. Status pembayaran belum pasti. Simpan uang pembeli dan jangan berikan kembalian dulu, lalu tekan Konfirmasi Tunai lagi; pembayaran tidak tercatat dua kali.",
  searchEmpty: "Tidak ada menu yang cocok dengan \"{q}\". Cek ejaan atau pilih kategori Semua.",
  qrisLead: "Hadapkan layar ini ke pembeli.",
  qrisPayee: "Penerima: {name}",
  qrisValid: "Berlaku",
  qrisWaiting: "Menunggu pembayaran. Status diperbarui otomatis.",
  qrisChecking: "Memeriksa status pembayaran…",
  qrisAlt: "Kode QRIS untuk membayar {amount} ke {name}",
  qrisCheck: "Cek Status",
  qrisCash: "Terima Tunai Saja",
  qrisCancel: "Batalkan",
  qrisSimulate: "Simulasikan Lunas",
  backToQris: "Kembali ke QRIS",
  qrisTitle: "Pembayaran QRIS",
  qrisCashTitle: "Pembayaran tunai",
  qrisCashNote: "Terima tunai hanya bila pembeli belum membayar QRIS ini. Bila QRIS ternyata lunas juga, pembayarannya muncul di Perlu Pengembalian Uang untuk dikembalikan.",
  backToCart: "Kembali ke Pesanan",
  qrisStillWaiting: "Pembayaran belum masuk. Pesanan belum masuk ke dapur. Jika saldo pembeli sudah terpotong, jangan bayar ulang: tunggu sebentar lalu cek status lagi.",
  qrisExpired: "Waktu bayar QRIS habis. Pesanan belum masuk dapur. Bila saldo pembeli sempat terpotong, pembayarannya akan muncul sebagai peringatan di layar Kasir.",
  qrisFailed: "Gagal membuat QRIS karena layanan pembayaran tidak merespons. Belum ada saldo terpotong dan pesanan belum masuk ke dapur. Coba lagi atau terima tunai.",
  qrisDenied: "Pembayaran QRIS gagal di layanan pembayaran. Pesanan belum masuk dapur. Bila saldo pembeli sempat terpotong, pembayarannya akan muncul sebagai peringatan di layar Kasir. Terima tunai atau batalkan pesanan.",
  qrisPaidDuring: "Pembayaran QRIS baru saja masuk. Pesanan tidak dibatalkan dan sudah masuk ke dapur.",
  qrisCancelled: "Pesanan bungkus dibatalkan. QRIS tadi tidak berlaku lagi.",
  newQris: "Buat QRIS Baru",
  acceptCash: "Terima Tunai",

  // S4 Antrean Dapur
  moved: "{code} dipindah ke {column}.",
  movedSpoken: "{code} dipindah ke {column}. Tekan Ctrl+Z untuk mengurungkan dalam 5 detik.",
  undone: "{code} dikembalikan ke {column}.",
  returned: "{code} dikembalikan ke {column}. Layar TV ikut diperbarui.",
  recalled: "{code} dipanggil ulang di layar TV.",
  recalledAt: "Dipanggil ulang {time}",
  recallWait: "Dipanggil ulang {time} · bisa lagi dalam {s} detik",
  bumpUnknown: "Koneksi terputus saat memindahkan {code}. Status pesanan belum pasti, jadi papan dicocokkan lagi dengan server. Periksa tiketnya sebelum menekan lagi.",
  // the undo button is gone after the call: the board is checked again instead of "the same button"
  undoUnknown: "Koneksi terputus saat mengurungkan {code}. Status pesanan belum pasti, jadi papan dicocokkan lagi dengan server. Periksa tiketnya sebelum menekan lagi.",
  undoTooLate: "Waktu urungkan sudah lewat. Pakai Kembalikan untuk memindahkan {code} ke kolom sebelumnya.",
  newTicket: "Pesanan baru {code}, {place}, {n} item.",
  newTickets: "{n} pesanan baru: {codes}.",
  crossedCritical: "{code} sudah lewat {n} menit.",
  soundOn: "Bunyi tiket aktif. Bunyi tes sudah diputar.",
  markedHabis: "{item} ditandai Habis. Pembeli dan kasir tidak bisa memesannya sampai ditandai Ada.",
  markedAda: "{item} ditandai Ada dan bisa dipesan lagi.",
  availabilityUnknown: "Koneksi terputus saat mengubah {item}. Statusnya belum pasti, jadi daftar dicocokkan lagi dengan server.",
  voidSpoken: "Pesanan {code} dibatalkan. Hentikan memasak pesanan ini.",
  titleHidden: "({n}) Antrean Dapur · {outlet}",
  readySince: "Siap sejak {time}",
  lateBy: "Lewat {n} mnt",
  voidNote: "Pesanan {code} dibatalkan",
  voidAt: " pukul {time}",
  voidReason: " Alasan: {reason}.",
  columnCount: ", {n} pesanan",
  columnCountVoid: ", {n} pesanan, {v} batal",
  moreBelow: "{n} Tiket Lagi di Bawah",
  // the pill of a column whose hidden part holds a voided ticket (R2-03); both pills are
  // buttons, so Title Case with "di" lowercase (0.3, HCI-F05)
  moreBelowVoid: "{n} Tiket Lagi di Bawah, {v} Batal",
  // the board note while a voided ticket is out of sight; its button brings the ticket in view
  voidShow: "Lihat Tiket {code}",
  tabVoid: "{n} batal",
  boardOffline: "Tombol status tertahan sampai tersambung lagi. Tiket tetap bisa dibaca.",
  shortcutP: "memanggil ulang tiket Siap Diambil yang dipilih.",
  shortcutR: "mengembalikan tiket yang dipilih ke kolom sebelumnya.",
  shortcutZ: "mengurungkan langkah terakhir dalam 5 detik.",
  shortcutArrows: "berpindah antar tiket; kiri dan kanan berpindah kolom.",

  // S1 rail badges (the same words as the server-rendered pos-ui shell)
  railKasir: "Kasir, {n} tagihan tunai menunggu",
  railAntrean: "Antrean, {n} pesanan antre",
  // S0 Masuk Staf
  loginNetwork: "Server tidak menjawab, jadi belum pasti apakah percobaan masuk ini tercatat. Periksa Wi-Fi atau kabel jaringan perangkat ini, lalu coba lagi.",
  loginBusy: "Memeriksa…",
  lockHelp: "Lupa PIN? Minta pemilik mengatur ulang PIN di Pengaturan.",
  lockCountdown: "Bisa dicoba lagi dalam {mmss}.",
  unlockedAgain: "Kode {code} sudah bisa dicoba lagi.",
});

/** Fills {name} placeholders (values are text; a missing value leaves the name out). */
export function fmt(template, values = {}) {
  return String(template).replace(/\{([a-z]+)\}/g, (_, k) => (values[k] === undefined || values[k] === null ? "" : String(values[k])));
}

/**
 * C-06 (BUILD_SPEC 10.0 honesty rule) for a QRIS that did not go through: the text may say that
 * no balance was deducted only while no QR of the order was ever shown, that is the server's
 * `QrisView.qr_shown` is false (a view without the key counts as shown) and this screen drew
 * none; otherwise the cashier text says where a deducted balance will appear.
 */
export function qrisFailedText(view, shownHere) {
  const shown = Boolean(shownHere) || Boolean(view && view.qr_shown !== false);
  return shown ? COPY.qrisDenied : COPY.qrisFailed;
}

/**
 * The moment the {jam} of a looked-up bill's message names (BUILD_SPEC 5.8): C-11 the payment;
 * C-12 the deadline, the minute the customer's C5 showed as "Berlaku sampai pukul {jam}" and the
 * one pos-core's own BILL_EXPIRED answer names (`payment_expires_at`, then `cancelled_at`). The
 * sweeper closes an expired bill up to a run later, often in the next minute, so `cancelled_at`
 * is only the fallback (RB-02). Null when the bill has no such moment.
 */
export function billJamAt(bill) {
  if (!bill) return null;
  if (bill.paid_at) return bill.paid_at;
  if (bill.status === "cancelled" && bill.cancel_reason === "expired") return bill.expires_at || bill.cancelled_at || null;
  return bill.cancelled_at || null;
}

const CODE_RE = /\b(?:[A-Z]-\d{2,4}|[A-Z0-9]{3}-[A-Z0-9]{3})\b/g;

/**
 * Splits a message into text and code parts ("Q-015", "K7P-4Q2"), so a page can keep each code
 * on one line (a line never breaks inside the identifier the cashier reads out, 0.3 formats).
 */
export function splitCodes(text) {
  const s = String(text ?? "");
  const out = [];
  let last = 0;
  for (const m of s.matchAll(CODE_RE)) {
    if (m.index > last) out.push({ text: s.slice(last, m.index), code: false });
    out.push({ text: m[0], code: true });
    last = m.index + m[0].length;
  }
  if (last < s.length) out.push({ text: s.slice(last), code: false });
  return out;
}

/**
 * True when the answer never arrived (NETWORK_ERROR, TIMEOUT): the server may have acted, so the
 * page checks again. pos-ui api.js words such a failed write as uncertain itself ("Status
 * permintaan ini belum pasti", STAFF-V-05), so its `message` is shown as it is.
 */
export function isLostAnswer(e) {
  return Boolean(e && (e.code === "NETWORK_ERROR" || e.code === "TIMEOUT"));
}
