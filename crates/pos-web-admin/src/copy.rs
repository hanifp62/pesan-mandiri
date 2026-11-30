//! Admin copy (BUILD_SPEC 0.3 and 10.0; 03 S5.5, S6.5, S7.5, S8.5). Strings shared with other
//! surfaces come from `pos_ui::copy`, error texts from the pos-core catalogue (5.8); this module
//! holds only the admin pages' own words. Staff register: no second-person pronoun, buttons in
//! Title Case with lowercase short words, messages in sentence case, ranges with "sampai", no
//! em or en dash.

// ---------------------------------------------------------------- shared admin words
/// Fills `{key}` placeholders of a template (the same templates go to the page scripts).
pub(crate) fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = template.to_owned();
    for (k, v) in values {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}
/// Busy label of save buttons.
pub(crate) const SAVING: &str = "Menyimpan\u{2026}";
/// "Batal" (dismiss a dialog or an editor without saving).
pub(crate) const CANCEL: &str = "Batal";
/// Heading of the error summary of a failed form.
pub(crate) fn error_summary_heading(count: usize, what: &str) -> String {
    format!("Ada {count} isian yang perlu diperbaiki sebelum {what} disimpan:")
}
/// Label of the owner PIN field (step-up, 06 SEC-42).
pub(crate) const OWNER_PIN: &str = "PIN pemilik";
/// Help of the owner PIN field on owner sections.
pub(crate) const OWNER_PIN_HELP: &str = "Wajib bila nilai di bagian ini diubah.";
/// Field error when a step-up PIN of a Pengaturan section is missing (C-22 lives in the
/// banner); the void has its own sentence, [`void_pin_needed`].
pub(crate) const OWNER_PIN_NEEDED: &str = "Masukkan PIN pemilik untuk menyimpan perubahan ini.";
/// C-22 of a void (5.8 STEP_UP_REQUIRED with `details.form = "void"`): the sentence pos-core
/// answers a void without the owner PIN. The S7 dialog's own check and the no-JS void form put
/// it under the empty PIN (10.2 S7 "C-22 when the PIN is missing"), so the field says that the
/// order was not voided and who enters the PIN, as the server's answer does.
pub(crate) fn void_pin_needed() -> String {
    pos_ui::copy::render_message(
        pos_core::ErrorCode::StepUpRequired,
        pos_ui::copy::ErrorSurface::Staff,
        Some(&serde_json::json!({ "form": "void" })),
    )
}
/// Field error under the PIN after APPROVER_INVALID.
pub(crate) const OWNER_PIN_WRONG: &str = "PIN pemilik tidak cocok. Periksa lalu coba lagi.";
/// Field text under the PIN after STAFF_LOCKED: the PIN was not checked, whatever was typed
/// (the banner above carries the full catalogue text).
pub(crate) const PIN_LOCKED_UNTIL: &str =
    "PIN pemilik dikunci sampai pukul {jam}. PIN belum diperiksa.";
/// [`PIN_LOCKED_UNTIL`] without a time.
pub(crate) const PIN_LOCKED: &str = "PIN pemilik dikunci sementara. PIN belum diperiksa.";
/// `true` for an APPROVER_INVALID about the approving owner, not the PIN: pos-core adds
/// `details.field = "approver_staff_id"` when the named owner is not an active owner of the
/// outlet, and checks no PIN then (`auth::verify_step_up`, 3.4.1).
pub(crate) fn names_the_approver(error: &pos_core::AppError) -> bool {
    error.error_code() == pos_core::ErrorCode::ApproverInvalid
        && error.details().is_some_and(|d| {
            d.get("field").and_then(serde_json::Value::as_str) == Some("approver_staff_id")
        })
}
/// The text under an owner PIN field for a step-up failure: [`OWNER_PIN_NEEDED`] when the PIN
/// is missing (a Pengaturan section, with C-22 in the banner; the void form uses
/// [`void_pin_needed`] instead), the mismatch for APPROVER_INVALID, the lock time for
/// STAFF_LOCKED (from `details.jam`); `None` for any other code and for an APPROVER_INVALID that
/// [`names_the_approver`] (the PIN was not checked).
pub(crate) fn pin_field_message(
    code: pos_core::ErrorCode,
    error: Option<&pos_core::AppError>,
) -> Option<String> {
    use pos_core::ErrorCode;
    match code {
        ErrorCode::StepUpRequired => Some(OWNER_PIN_NEEDED.to_owned()),
        ErrorCode::ApproverInvalid if error.is_some_and(names_the_approver) => None,
        ErrorCode::ApproverInvalid => Some(OWNER_PIN_WRONG.to_owned()),
        ErrorCode::StaffLocked => {
            let jam = error.and_then(pos_core::AppError::details).and_then(|d| {
                d.get("jam")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
            });
            Some(match jam {
                Some(jam) => fill(PIN_LOCKED_UNTIL, &[("jam", &jam)]),
                None => PIN_LOCKED.to_owned(),
            })
        }
        _ => None,
    }
}
/// Number field error.
pub(crate) const WHOLE_NUMBER: &str = "Isi dengan angka bulat.";

// ---------------------------------------------------------------- S5 menu list
/// "{n} menu · {m} Habis".
pub(crate) fn menu_summary(total: usize, sold_out: usize) -> String {
    format!("{total} menu \u{b7} {sold_out} Habis")
}
/// Primary action of the menu list.
pub(crate) const ADD_MENU: &str = "Tambah Menu";
/// Link to the option groups page.
pub(crate) const MANAGE_OPTIONS: &str = "Kelola Grup Pilihan";
/// Category pane heading.
pub(crate) const CATEGORIES: &str = "Kategori";
/// The "every item" link of the category pane; `menu-admin.js` refills it after an archive.
pub(crate) const ALL_COUNT: &str = "Semua ({n})";
/// [`ALL_COUNT`].
pub(crate) fn all_count(n: usize) -> String {
    fill(ALL_COUNT, &[("n", &n.to_string())])
}
/// Filter pill: every item.
pub(crate) const FILTER_ALL: &str = "Semua";
/// Category name field.
pub(crate) const CATEGORY_NAME: &str = "Nama kategori";
/// Help of the category name field.
pub(crate) const CATEGORY_NAME_HELP: &str = "Contoh: Makanan, Camilan, atau Minuman.";
/// Create a category.
pub(crate) const ADD_CATEGORY: &str = "Tambah Kategori";
/// Rename a category (disclosure).
pub(crate) const RENAME: &str = "Ubah Nama";
/// Save a category name.
pub(crate) const SAVE_CATEGORY: &str = "Simpan Nama Kategori";
/// Archive a category.
pub(crate) const ARCHIVE_CATEGORY: &str = "Arsipkan Kategori";
/// Accessible names of the reorder buttons.
pub(crate) fn move_up(name: &str) -> String {
    format!("Naikkan kategori {name}")
}
/// Accessible names of the reorder buttons.
pub(crate) fn move_down(name: &str) -> String {
    format!("Turunkan kategori {name}")
}
/// Search field label.
pub(crate) const SEARCH_MENU: &str = "Cari menu";
/// Search submit (no-JS).
pub(crate) const SEARCH_SUBMIT: &str = "Cari Menu";
/// Clears the search.
pub(crate) const CLEAR_SEARCH: &str = "Hapus Pencarian";
/// Filter group label.
pub(crate) const FILTER_LABEL: &str = "Saring menurut ketersediaan";
/// Empty outlet (DESIGN 7.8).
pub(crate) const EMPTY_MENU_TITLE: &str = "Belum ada menu di outlet ini";
/// Empty outlet body.
pub(crate) const EMPTY_MENU_BODY: &str = "Tambah menu pertama agar pembeli bisa memesan lewat QR.";
/// Empty outlet without any category.
pub(crate) const EMPTY_CATEGORIES_BODY: &str =
    "Buat kategori dulu, contoh Makanan atau Minuman, lalu tambah menu ke dalamnya.";
/// Empty category.
pub(crate) fn empty_category(name: &str) -> String {
    format!("Belum ada menu di kategori {name}.")
}
/// Action of an empty category.
pub(crate) fn add_menu_to(name: &str) -> String {
    format!("Tambah Menu ke {name}")
}
/// No search result.
pub(crate) fn no_result(query: &str) -> String {
    format!("Tidak ada menu yang cocok dengan \u{201c}{query}\u{201d}.")
}
/// Habis filter with nothing sold out.
pub(crate) const NO_SOLD_OUT: &str = "Tidak ada menu yang Habis. Semua menu sedang Ada.";
/// "{n} grup pilihan".
pub(crate) fn group_count(n: usize) -> String {
    format!("{n} grup pilihan")
}
/// Caption when an item has no option group.
pub(crate) const NO_GROUPS: &str = "Tanpa grup pilihan";
/// Accessible name of the inline price editor's summary (03 S5.8).
pub(crate) fn price_button(item: &str, amount: &str) -> String {
    format!("Ubah harga {item}, sekarang {amount}")
}
/// Inline price field.
pub(crate) const NEW_PRICE: &str = "Harga baru";
/// Saves the inline price.
pub(crate) const SAVE_PRICE: &str = "Simpan Harga";
/// Interpretation line (BUILD_SPEC 10.2 S5).
pub(crate) fn price_read_as(amount: &str) -> String {
    format!("Dibaca sebagai {amount}")
}
/// Price field help.
pub(crate) const PRICE_HELP: &str = "Contoh: 15000, 15.000, atau 15rb.";
/// The toast after an inline price save with JS (03 S5.5 "saved", binding by 10.0); the no-JS
/// save answers with the `price-saved` flash of `pos_ui::copy::flash`.
pub(crate) const PRICE_SAVED_NOTE: &str = "Harga disimpan. Berlaku untuk pesanan berikutnya; tagihan yang sudah dibuat tetap memakai harga lama.";
/// Price errors (03 S5.5) for `parse_rupiah_input` failures.
pub(crate) const PRICE_EMPTY: &str = "Isi harga dalam rupiah, contoh 15000.";
/// Price errors (03 S5.5): any input that is not a rupiah amount, a decimal comma included.
pub(crate) const PRICE_INVALID: &str = "Tulis harga tanpa koma desimal, contoh 15500.";
/// Price errors.
pub(crate) const PRICE_RANGE: &str = "Harga maksimal Rp10.000.000.";
/// No category chosen (03 S5.5).
pub(crate) const CHOOSE_CATEGORY_ERROR: &str = "Pilih kategori menu.";
/// An unknown option group id in the form.
pub(crate) const GROUPS_INVALID: &str =
    "Pilih grup pilihan dari daftar. Muat ulang halaman bila daftarnya berubah.";
/// A category that still holds items (03 S5.5 "Category delete blocked").
pub(crate) fn category_not_empty(name: &str, n: i64) -> String {
    format!(
        "Kategori {name} masih berisi {n} menu. Pindahkan atau arsipkan menunya dulu, lalu arsipkan kategori."
    )
}
/// Saves the availability (no-JS fallback of the switch).
pub(crate) const SAVE_AVAILABILITY: &str = "Simpan Ketersediaan";
/// Archive an item.
pub(crate) const ARCHIVE_MENU: &str = "Arsipkan Menu";
/// Restore an archived item.
pub(crate) const RESTORE_MENU: &str = "Pulihkan Menu";
/// Accessible name of a row's archive button.
pub(crate) fn archive_item(name: &str) -> String {
    format!("Arsipkan {name}")
}
/// Accessible name of a row's edit link.
pub(crate) fn edit_item(name: &str) -> String {
    format!("Ubah {name}")
}
/// Archived section heading.
pub(crate) fn archived_heading(n: usize) -> String {
    format!("Menu diarsipkan ({n})")
}
/// Every item is archived (S5): the list is empty, the archive is not.
pub(crate) const ALL_ARCHIVED_TITLE: &str = "Semua menu ada di arsip";
/// [`ALL_ARCHIVED_TITLE`] body.
pub(crate) fn all_archived_body(n: usize) -> String {
    format!(
        "{n} menu diarsipkan dan tidak tampil di menu pembeli. Pulihkan dari daftar Menu diarsipkan, atau tambah menu baru."
    )
}
/// Opens the archive list.
pub(crate) const SHOW_ARCHIVED: &str = "Lihat Menu Diarsipkan";
/// Archived section note.
pub(crate) const ARCHIVED_NOTE: &str = "Menu yang diarsipkan tidak tampil di menu pembeli dan kasir. Riwayat penjualan tetap tersimpan.";
/// Table caption of the item list.
pub(crate) const ITEMS_CAPTION: &str = "Daftar menu";

// ---------------------------------------------------------------- S5 item form
/// Back link.
pub(crate) const BACK_TO_MENU: &str = "Kembali ke Menu";
/// Edit page heading.
pub(crate) fn edit_heading(name: &str) -> String {
    format!("Ubah Menu: {name}")
}
/// Field labels.
pub(crate) const ITEM_NAME: &str = "Nama menu";
/// Field labels.
pub(crate) const ITEM_CATEGORY: &str = "Kategori";
/// Field labels.
pub(crate) const ITEM_PRICE: &str = "Harga";
/// Field labels.
pub(crate) const ITEM_DESCRIPTION: &str = "Deskripsi singkat (opsional)";
/// Field labels.
pub(crate) const ITEM_PREP: &str = "Waktu siap dalam menit (opsional)";
/// Field labels.
pub(crate) const ITEM_GROUPS: &str = "Pilihan untuk pembeli";
/// Helpers.
pub(crate) const ITEM_NAME_HELP: &str = "Nama yang dilihat pembeli, contoh: Mie Goreng Pedas.";
/// Helpers.
pub(crate) const ITEM_PREP_HELP: &str = "Perkiraan dari lunas sampai siap, 1 sampai 120 menit.";
/// Helpers.
pub(crate) const ITEM_GROUPS_HELP: &str = "Contoh: level pedas, ukuran, atau tambahan topping.";
/// Category select placeholder.
pub(crate) const CHOOSE_CATEGORY: &str = "Pilih kategori";
/// Select a category first (no category exists yet).
pub(crate) const NEED_CATEGORY: &str =
    "Belum ada kategori. Tambah kategori di halaman Menu sebelum menambah menu.";
/// Save buttons.
pub(crate) const SAVE_NEW_ITEM: &str = "Simpan Menu";
/// Save buttons.
pub(crate) const SAVE_CHANGES: &str = "Simpan Perubahan";
/// Error summary object.
pub(crate) const THE_MENU: &str = "menu";
/// Photo section.
pub(crate) const PHOTO_HEADING: &str = "Foto (opsional)";
/// Photo field label.
pub(crate) const PHOTO_LABEL: &str = "Foto menu";
/// Photo help.
pub(crate) const PHOTO_HELP: &str =
    "JPG, PNG, atau WebP, paling besar 3 MB. Foto dipotong persegi untuk kartu menu.";
/// Upload button.
pub(crate) const UPLOAD_PHOTO: &str = "Unggah Foto";
/// Busy label of the upload.
pub(crate) const UPLOADING: &str = "Mengunggah foto\u{2026}";
/// Remove the photo.
pub(crate) const REMOVE_PHOTO: &str = "Hapus Foto";
/// No photo yet.
pub(crate) const NO_PHOTO: &str = "Belum ada foto. Kartu menu memakai inisial nama.";
/// Create page without JavaScript: the photo comes after the first save.
pub(crate) const PHOTO_AFTER_SAVE: &str =
    "Foto bisa ditambahkan setelah menu tersimpan, di halaman Ubah Menu.";
/// The photo of a new item failed after the item was saved (fixed copy, `?foto=gagal`).
pub(crate) const PHOTO_FAILED_AFTER_CREATE: &str = "Foto belum terunggah. Menu sudah tersimpan tanpa foto. Pilih foto lagi di bagian Foto, lalu tekan Unggah Foto.";
/// Preview heading.
pub(crate) const PREVIEW: &str = "Pratinjau di HP pembeli";
/// Archive dialog.
pub(crate) fn archive_title(name: &str) -> String {
    format!("Arsipkan {name}?")
}
/// Archive dialog body (03 S5.5, archive wording of BUILD_SPEC S5).
pub(crate) const ARCHIVE_BODY: &str = "Menu ini hilang dari daftar pembeli dan kasir. Laporan dan riwayat penjualan tetap menyimpan nama dan harganya. Tagihan yang sudah dibuat dan memuat menu ini tetap bisa dibayar. Jika hanya habis untuk hari ini, cukup tandai Habis.";
/// Archive dialog alternative.
pub(crate) const MARK_SOLD_OUT_ONLY: &str = "Tandai Habis Saja";
/// Banner on an archived item.
pub(crate) const ARCHIVED_TITLE: &str = "Menu ini diarsipkan";
/// Banner body on an archived item.
pub(crate) const ARCHIVED_BODY: &str =
    "Pembeli dan kasir tidak melihat menu ini. Pulihkan untuk menampilkannya lagi.";

// ---------------------------------------------------------------- S5 option groups
/// Page heading.
pub(crate) const OPTIONS_HEADING: &str = "Grup Pilihan";
/// Intro line.
pub(crate) const OPTIONS_INTRO: &str = "Grup pilihan dipasang ke menu dari halaman Ubah Menu, contoh level pedas atau tambahan topping.";
/// New group form heading and action.
pub(crate) const ADD_GROUP: &str = "Tambah Grup Pilihan";
/// Edit link of a group.
pub(crate) const EDIT_GROUP: &str = "Ubah Grup";
/// Archive a group.
pub(crate) const ARCHIVE_GROUP: &str = "Arsipkan Grup";
/// Save a group.
pub(crate) const SAVE_GROUP: &str = "Simpan Grup";
/// Edit form heading.
pub(crate) fn edit_group_heading(name: &str) -> String {
    format!("Ubah Grup: {name}")
}
/// Field labels.
pub(crate) const GROUP_NAME: &str = "Nama grup";
/// Field labels.
pub(crate) const GROUP_NAME_HELP: &str = "Contoh: Level pedas";
/// Field labels.
pub(crate) const GROUP_MIN: &str = "Minimal pilihan";
/// Field labels.
pub(crate) const GROUP_MIN_HELP: &str = "0 berarti pembeli boleh tidak memilih.";
/// Field labels.
pub(crate) const GROUP_MAX: &str = "Maksimal pilihan";
/// Field labels.
pub(crate) const GROUP_MAX_HELP: &str = "1 sampai 10, tidak lebih dari jumlah pilihan.";
/// Options fieldset legend.
pub(crate) const OPTIONS_LEGEND: &str = "Pilihan";
/// Option name label.
pub(crate) fn option_name(n: usize) -> String {
    format!("Nama pilihan {n}")
}
/// Option price label.
pub(crate) fn option_price(n: usize) -> String {
    format!("Tambahan harga pilihan {n}")
}
/// Label of the template option row (`menu-admin.js` adds the number).
pub(crate) fn option_name_tpl() -> String {
    "Nama pilihan".to_owned()
}
/// Label of the template option row.
pub(crate) fn option_price_tpl() -> String {
    "Tambahan harga".to_owned()
}
/// "dipakai {n} menu".
pub(crate) fn used_by(n: i64) -> String {
    format!("dipakai {n} menu")
}
/// Option default flag.
pub(crate) const OPTION_DEFAULT: &str = "Terpilih otomatis";
/// Options help.
pub(crate) const OPTIONS_HELP: &str = "Kosongkan nama untuk menghapus baris pilihan. Pilihan wajib seperti level pedas sebaiknya tanpa pilihan terpilih otomatis.";
/// Adds an option row (JS).
pub(crate) const ADD_OPTION: &str = "Tambah Pilihan";
/// Usage warning.
pub(crate) fn group_usage(n: i64) -> String {
    format!("Grup ini dipakai {n} menu. Perubahan berlaku untuk semuanya.")
}
/// Error summary object.
pub(crate) const THE_GROUP: &str = "grup";
/// Empty state.
pub(crate) const NO_GROUPS_TITLE: &str = "Belum ada grup pilihan";
/// Empty state body.
pub(crate) const NO_GROUPS_BODY: &str =
    "Buat grup seperti Level pedas atau Tambahan, lalu pasang ke menu dari halaman Ubah Menu.";
/// Rule templates of an option group (03 S5 "Aturan pilihan"; `admin-lib.js` uses the same).
pub(crate) const RULE_OPTIONAL_ONE: &str = "Opsional, pilih 1";
/// Rule templates.
pub(crate) const RULE_OPTIONAL_UP_TO: &str = "Opsional, boleh sampai {max}";
/// Rule templates.
pub(crate) const RULE_REQUIRED_N: &str = "Wajib, pilih {n}";
/// Rule templates.
pub(crate) const RULE_REQUIRED_RANGE: &str = "Wajib, pilih {min} sampai {max}";
/// Plain-language rule of a group.
pub(crate) fn rule(min: i64, max: i64) -> String {
    match (min, max) {
        (0, 1) => RULE_OPTIONAL_ONE.to_owned(),
        (0, m) => fill(RULE_OPTIONAL_UP_TO, &[("max", &m.to_string())]),
        (n, m) if n == m => fill(RULE_REQUIRED_N, &[("n", &n.to_string())]),
        (n, m) => fill(
            RULE_REQUIRED_RANGE,
            &[("min", &n.to_string()), ("max", &m.to_string())],
        ),
    }
}
/// "{group} · {rule} · {n} pilihan".
pub(crate) fn group_summary(rule: &str, options: usize) -> String {
    format!("{rule} \u{b7} {options} pilihan")
}

// ---------------------------------------------------------------- S6 tables
/// "{n} meja aktif · {m} nonaktif".
pub(crate) fn tables_summary(active: usize, inactive: usize) -> String {
    format!("{active} meja aktif \u{b7} {inactive} nonaktif")
}
/// Actions.
pub(crate) const ADD_TABLE: &str = "Tambah Meja";
/// Actions.
pub(crate) const ADD_TABLES: &str = "Tambah Beberapa Meja";
/// "Cetak Kartu QR ({n})".
pub(crate) fn print_cards(n: usize) -> String {
    format!("Cetak Kartu QR ({n})")
}
/// Counter card.
pub(crate) const COUNTER_QR: &str = "QR Konter";
/// Counter card body.
pub(crate) const COUNTER_QR_BODY: &str = "Untuk pesanan bungkus di konter. Tidak terikat meja.";
/// Counter card action.
pub(crate) const PRINT_COUNTER: &str = "Cetak Kartu Konter";
/// Table list caption.
pub(crate) const TABLES_CAPTION: &str = "Daftar meja";
/// Checkbox name.
pub(crate) fn pick_table(label: &str) -> String {
    format!("Pilih {label} untuk dicetak")
}
/// Status chips.
pub(crate) const ACTIVE: &str = "Aktif";
/// Status chips.
pub(crate) const INACTIVE: &str = "Nonaktif";
/// Row actions.
pub(crate) const DEACTIVATE: &str = "Nonaktifkan";
/// Row actions.
pub(crate) const ACTIVATE: &str = "Aktifkan";
/// Row actions.
pub(crate) const DOWNLOAD_QR: &str = "Unduh QR";
/// Row actions.
pub(crate) const REPLACE_QR: &str = "Ganti QR";
/// Add form.
pub(crate) const TABLE_NUMBER: &str = "Nomor meja";
/// Add form.
pub(crate) const TABLE_NUMBER_HELP: &str =
    "1 sampai 999. Nomor tidak bisa diubah setelah disimpan.";
/// A blank number.
pub(crate) const TABLE_NUMBER_NEEDED: &str = "Isi nomor meja, 1 sampai 999.";
/// Checkbox column header.
pub(crate) const PICK: &str = "Pilih";
/// Number column header.
pub(crate) const NUMBER: &str = "Nomor";
/// A bulk range that overlaps existing tables (no-JS confirmation step).
pub(crate) const RANGE_TAKEN: &str =
    "Ubah rentang nomor agar tidak memakai nomor yang sudah ada. Belum ada meja yang ditambah.";
/// Add form.
pub(crate) const TABLE_LABEL_OPT: &str = "Nama meja (opsional)";
/// Add form.
pub(crate) const TABLE_LABEL_HELP: &str =
    "Kosongkan untuk memakai Meja dan nomornya. Contoh: Teras 2, Lesehan A.";
/// Add form.
pub(crate) const SAVE_TABLE: &str = "Simpan Meja";
/// Rename.
pub(crate) const TABLE_LABEL: &str = "Nama meja";
/// Rename.
pub(crate) const SAVE_NAME: &str = "Simpan Nama";
/// Rename note.
pub(crate) const RENAME_NOTE: &str =
    "Kartu QR lama tetap berlaku. Cetak ulang kartu agar nama barunya ikut tercetak.";
/// Bulk add.
pub(crate) const FROM_NUMBER: &str = "Nomor awal";
/// Bulk add.
pub(crate) const TO_NUMBER: &str = "Nomor akhir";
/// Bulk add help.
pub(crate) const BULK_HELP: &str =
    "Paling banyak 50 meja sekali tambah. Nama tiap meja: Meja dan nomornya.";
/// Bulk preview.
pub(crate) fn bulk_preview(n: i64, from: i64, to: i64) -> String {
    format!("Akan menambah {n} meja: Meja {from} sampai Meja {to}.")
}
/// Bulk confirm.
pub(crate) fn add_n_tables(n: i64) -> String {
    format!("Tambah {n} Meja")
}
/// Bulk check (no-JS first step).
pub(crate) const CHECK_RANGE: &str = "Periksa Rentang Meja";
/// Bulk errors.
pub(crate) const RANGE_ORDER: &str = "Nomor akhir tidak boleh lebih kecil dari nomor awal.";
/// Bulk errors.
pub(crate) const RANGE_MAX: &str = "Maksimal 50 meja sekali tambah.";
/// Taken numbers line of a 409.
pub(crate) fn taken_numbers(list: &str) -> String {
    format!("Nomor yang sudah dipakai: {list}.")
}
/// The row flash after "Ganti QR" (03 S6.5 Regenerated).
pub(crate) fn regenerated(label: &str) -> String {
    format!("QR baru untuk {label} sudah aktif. Kartu lama tidak berlaku lagi.")
}
/// Regenerate dialog.
pub(crate) fn replace_title(label: &str) -> String {
    format!("Ganti QR {label}?")
}
/// Regenerate dialog body (BUILD_SPEC S6 confirm and 03 S6.5).
pub(crate) fn replace_body(label: &str) -> String {
    format!(
        "QR lama {label} langsung tidak berlaku. Cetak dan tempel QR baru. Pembeli yang memindai kartu lama melihat pesan bahwa QR tidak berlaku. Pesanan yang sudah dibuat tidak terpengaruh."
    )
}
/// Regenerate acknowledgement.
pub(crate) fn replace_ack(label: &str) -> String {
    format!("Saya akan mengganti kartu QR di {label}.")
}
/// Regenerate action.
pub(crate) fn replace_action(label: &str) -> String {
    format!("Ganti QR {label}")
}
/// The acknowledgement was not ticked (no-JS post).
pub(crate) const REPLACE_ACK_NEEDED: &str =
    "Centang pernyataan penggantian kartu dulu. QR lama masih berlaku.";
/// Print one card after a regeneration.
pub(crate) fn print_card_of(label: &str) -> String {
    format!("Cetak Kartu {label}")
}
/// Empty state.
pub(crate) const NO_TABLES_TITLE: &str = "Belum ada meja";
/// Empty state body.
pub(crate) const NO_TABLES_BODY: &str = "Tambah meja agar setiap meja punya QR untuk memesan. QR Konter untuk pesanan bungkus sudah bisa dicetak sekarang.";
/// Disabled print reason.
pub(crate) const PICK_AT_LEAST_ONE: &str = "Pilih minimal 1 meja untuk dicetak.";
/// Select all.
pub(crate) const PICK_ALL: &str = "Pilih semua meja aktif";
/// "QR dibuat".
pub(crate) const QR_ISSUED: &str = "QR dibuat";

// ---------------------------------------------------------------- S6 print
/// Print page heading.
pub(crate) const PRINT_HEADING: &str = "Cetak Kartu QR";
/// "{n} kartu · kertas A4".
pub(crate) fn print_count(n: usize) -> String {
    format!("{n} kartu \u{b7} kertas A4")
}
/// Cards per page.
pub(crate) const PER_PAGE: &str = "Kartu per halaman";
/// Apply the per-page choice (no-JS).
pub(crate) const APPLY_LAYOUT: &str = "Terapkan Tata Letak";
/// Print button.
pub(crate) const PRINT: &str = "Cetak";
/// Back link.
pub(crate) const BACK_TO_TABLES: &str = "Kembali ke Meja & QR";
/// Scale reminder.
pub(crate) const PRINT_SCALE: &str = "Gunakan skala 100% di dialog cetak agar ukuran QR tepat.";
/// Card headline (table).
pub(crate) const CARD_TABLE_HEADLINE: &str = "Pesan dari meja ini";
/// Card headline (counter).
pub(crate) const CARD_COUNTER_HEADLINE: &str = "Pesan untuk dibawa pulang";
/// Card steps (customer-facing copy of 03 S6.5, 01 7.6).
pub(crate) const CARD_STEPS: [&str; 3] = [
    "Pindai kode QR dengan kamera HP.",
    "Pilih menu, lalu bayar pakai QRIS atau tunai di kasir.",
    "Ambil pesanan saat nomor antreanmu muncul di layar.",
];
/// C-33 (BUILD_SPEC S6).
pub(crate) fn card_official(host: &str) -> String {
    format!("Pindai untuk pesan. Alamat resmi: {host}. Bayar QRIS hanya dari halaman ini.")
}
/// Tamper note (03 S6.5).
pub(crate) const CARD_TAMPER: &str = "Kode ini hanya untuk memesan, bukan untuk membayar. Jika stiker terlihat ditempel ulang, beri tahu kasir.";
/// QR alt text.
pub(crate) fn card_qr_alt(label: &str) -> String {
    format!("QR untuk memesan dari {label}")
}
/// QR alt text of the counter card.
pub(crate) const COUNTER_QR_ALT: &str = "QR untuk memesan bungkus di konter";
/// Nothing selected to print.
pub(crate) const NOTHING_TO_PRINT: &str = "Belum ada kartu untuk dicetak";
/// Nothing selected body.
pub(crate) const NOTHING_TO_PRINT_BODY: &str =
    "Pilih minimal 1 meja aktif di halaman Meja & QR, lalu tekan Cetak Kartu QR.";

// ---------------------------------------------------------------- S7 report
/// Date field.
pub(crate) const DATE: &str = "Tanggal";
/// Date navigation.
pub(crate) const PREV_DAY: &str = "Hari Sebelumnya";
/// Date navigation.
pub(crate) const NEXT_DAY: &str = "Hari Berikutnya";
/// Date navigation.
pub(crate) const TODAY: &str = "Hari Ini";
/// Date navigation.
pub(crate) const YESTERDAY: &str = "Kemarin";
/// Apply the date (no-JS).
pub(crate) const SHOW_REPORT: &str = "Tampilkan Laporan";
/// CSV download.
pub(crate) const DOWNLOAD_CSV: &str = "Unduh CSV";
/// "Diperbarui otomatis, terakhir {time}".
pub(crate) fn live_as_of(time: &str) -> String {
    format!("Diperbarui otomatis, terakhir {time}")
}
/// "Data per {time}".
pub(crate) fn data_as_of(time: &str) -> String {
    format!("Data per {time}")
}
/// Simulator line (03 S7.5).
pub(crate) const SIMULATED: &str =
    "[Contoh Simulasi] Semua pembayaran di laporan ini adalah simulasi, bukan uang sungguhan.";
/// Tiles.
pub(crate) const OMZET: &str = "Total omzet";
/// Tiles.
pub(crate) fn omzet_note(n: i64) -> String {
    format!("Dari {n} pesanan lunas. Void sudah dikurangkan.")
}
/// Tiles.
pub(crate) const PAID_ORDERS: &str = "Pesanan lunas";
/// Tiles.
pub(crate) const AVG_ORDER: &str = "Rata-rata per pesanan";
/// Tiles.
pub(crate) const NOT_YET: &str = "Belum ada";
/// Tiles.
pub(crate) const ITEMS_SOLD: &str = "Item terjual";
/// "{n} porsi".
pub(crate) const PORTIONS: &str = "{n} porsi";
/// Tiles.
pub(crate) fn portions(n: i64) -> String {
    fill(PORTIONS, &[("n", &n.to_string())])
}
/// Items tile caption: the best seller of the day.
pub(crate) const BEST_SELLER: &str = "Terlaris: {name}, {n} porsi";
/// [`BEST_SELLER`].
pub(crate) fn best_seller(name: &str, n: i64) -> String {
    fill(BEST_SELLER, &[("name", name), ("n", &n.to_string())])
}
/// The channel line under "Pesanan lunas" (`{a}` QR Meja, `{b}` QR Konter, `{c}` Kasir).
pub(crate) fn channels_template() -> String {
    use pos_core::Channel;
    format!(
        "{} {{a}} \u{b7} {} {{b}} \u{b7} {} {{c}}",
        pos_ui::copy::channel_label(Channel::QrTable),
        pos_ui::copy::channel_label(Channel::QrCounter),
        pos_ui::copy::channel_label(Channel::Cashier)
    )
}
/// The service-mode line of the method card (`{a}` dine in, `{b}` takeaway).
pub(crate) fn modes_template() -> String {
    use pos_core::ServiceMode;
    use pos_ui::components::Audience;
    format!(
        "{} {{a}} \u{b7} {} {{b}}",
        pos_ui::copy::service_mode_label(ServiceMode::DineIn, Audience::Staff),
        pos_ui::copy::service_mode_label(ServiceMode::Takeaway, Audience::Staff)
    )
}
/// Method split.
pub(crate) const METHOD_SPLIT: &str = "Tunai dan QRIS";
/// "{amount} · {p}% · {n} pesanan".
pub(crate) fn method_line(amount: &str, pct: &str, n: i64) -> String {
    format!("{amount} \u{b7} {pct} \u{b7} {n} pesanan")
}
/// Cancellations tile.
pub(crate) const CANCELLED: &str = "Dibatalkan dan kedaluwarsa";
/// "{n} dibatalkan · {m} kedaluwarsa".
pub(crate) const CANCELLED_LINE: &str = "{n} dibatalkan \u{b7} {m} kedaluwarsa";
/// [`CANCELLED_LINE`].
pub(crate) fn cancelled_line(cancelled: i64, expired: i64) -> String {
    fill(
        CANCELLED_LINE,
        &[("n", &cancelled.to_string()), ("m", &expired.to_string())],
    )
}
/// Cancellation split.
pub(crate) const CANCELLED_BY: &str = "Oleh pembeli {n} \u{b7} oleh kasir {m}";
/// [`CANCELLED_BY`].
pub(crate) fn cancelled_by(customer: i64, cashier: i64) -> String {
    fill(
        CANCELLED_BY,
        &[("n", &customer.to_string()), ("m", &cashier.to_string())],
    )
}
/// Cancellations are not revenue.
pub(crate) const NOT_IN_OMZET: &str = "Tidak dihitung dalam omzet.";
/// Void line.
pub(crate) const VOID_LINE: &str = "{n} void ({amount}) sudah dikurangkan dari omzet.";
/// [`VOID_LINE`].
pub(crate) fn void_line(n: i64, amount: &str) -> String {
    fill(VOID_LINE, &[("n", &n.to_string()), ("amount", amount)])
}
/// Hourly chart title.
pub(crate) const HOURLY: &str = "Pesanan lunas per jam";
/// Peak sentence.
pub(crate) fn peak(hour: u8, n: i64) -> String {
    format!("Jam tersibuk {hour:02}.00 sampai {hour:02}.59 dengan {n} pesanan lunas.")
}
/// Accessible name of the Tunai and QRIS bar.
pub(crate) const SPLIT_LABEL: &str = "Tunai {cash} persen, QRIS {qris} persen";
/// An hour of the chart and its twin table ("08.00 sampai 08.59").
pub(crate) const HOUR_RANGE: &str = "{h}.00 sampai {h}.59";
/// [`HOUR_RANGE`] of `hour`.
pub(crate) fn hour_range(hour: u8) -> String {
    fill(HOUR_RANGE, &[("h", &format!("{hour:02}"))])
}
/// Table twin toggle.
pub(crate) const SHOW_TABLE: &str = "Tampilkan Sebagai Tabel";
/// Table twin headers.
pub(crate) const HOUR: &str = "Jam";
/// Table twin headers.
pub(crate) const REVENUE: &str = "Omzet";
/// Top items.
pub(crate) const TOP_ITEMS: &str = "Menu terlaris";
/// Ranked list before the first sale of the day.
pub(crate) const NO_TOP_ITEMS: &str = "Belum ada menu yang terjual pada tanggal ini.";
/// Opens the rest of the ranked list.
pub(crate) const SHOW_TOP_10: &str = "Tampilkan 10 Teratas";
/// Cash per cashier (06 SEC-34).
pub(crate) const CASH_BY_STAFF: &str = "Tunai per kasir";
/// Cash per cashier headers.
pub(crate) const CASHIER: &str = "Kasir";
/// Cash per cashier headers.
pub(crate) const CONFIRMATIONS: &str = "Konfirmasi";
/// Cash per cashier headers.
pub(crate) const AMOUNT: &str = "Jumlah";
/// No cash today.
pub(crate) const NO_CASH: &str = "Belum ada pembayaran tunai pada tanggal ini.";
/// Why "Tunai per kasir" (every confirmation, 06 SEC-34) is above the Tunai figure (voids
/// left out): the difference of the two figures and of their counts.
pub(crate) const CASH_VOID_NOTE: &str = "Selisih {amount} dengan angka Tunai berasal dari {n} pesanan tunai yang dibatalkan (void). Uangnya sudah dikembalikan ke pembeli.";
/// [`CASH_VOID_NOTE`].
pub(crate) fn cash_void_note(n: i64, amount: &str) -> String {
    fill(CASH_VOID_NOTE, &[("n", &n.to_string()), ("amount", amount)])
}
/// Prep times.
pub(crate) const PREP: &str = "Waktu siapkan";
/// Prep line.
pub(crate) const PREP_LINE: &str =
    "Median {median}, 90% pesanan siap dalam {p90}, dari {n} pesanan.";
/// [`PREP_LINE`].
pub(crate) fn prep_line(median: &str, p90: &str, n: i64) -> String {
    fill(
        PREP_LINE,
        &[("median", median), ("p90", p90), ("n", &n.to_string())],
    )
}
/// No prep data.
pub(crate) const NO_PREP: &str = "Belum ada pesanan yang selesai disiapkan.";
/// Durations: seconds only, whole minutes, minutes and seconds.
pub(crate) const DURATIONS: [&str; 3] = ["{s} dtk", "{m} mnt", "{m} mnt {s} dtk"];
/// "12 mnt", "12 mnt 30 dtk" or "45 dtk".
pub(crate) fn duration(secs: i64) -> String {
    let secs = secs.max(0);
    let (m, s) = (secs / 60, secs % 60);
    let template = match (m, s) {
        (0, _) => DURATIONS[0],
        (_, 0) => DURATIONS[1],
        _ => DURATIONS[2],
    };
    fill(template, &[("m", &m.to_string()), ("s", &s.to_string())])
}
/// Orders of the day.
pub(crate) const ORDERS_TODAY: &str = "Pesanan hari ini";
/// Orders of another day.
pub(crate) const ORDERS_OF_DAY: &str = "Pesanan pada tanggal ini";
/// Orders table headers.
pub(crate) const PAID_AT: &str = "Jam lunas";
/// Orders table headers.
pub(crate) const QUEUE_NO: &str = "Nomor";
/// Orders table headers.
pub(crate) const ORDER_SOURCE: &str = "Kanal dan layanan";
/// An empty table cell for screen readers.
pub(crate) const NONE: &str = "Tidak ada";
/// Orders table headers.
pub(crate) const METHOD: &str = "Metode";
/// Orders table headers.
pub(crate) const ITEMS: &str = "Item";
/// Orders table headers.
pub(crate) const TOTAL: &str = "Total";
/// Orders table headers.
pub(crate) const STATUS: &str = "Status";
/// Orders table headers.
pub(crate) const ACTION: &str = "Aksi";
/// No orders.
pub(crate) const NO_ORDERS: &str = "Belum ada pesanan lunas pada tanggal ini.";
/// Void action of a row (S7).
pub(crate) const VOID_ORDER: &str = "Batalkan Pesanan";
/// Title of the void dialog.
pub(crate) const VOID_DIALOG_TITLE: &str = "Batalkan Pesanan";
/// Accessible name of a row's void action.
pub(crate) fn void_order_of(code: &str) -> String {
    format!("Batalkan Pesanan {code}")
}
/// Void dialog title.
pub(crate) fn void_title(code: &str, total: &str) -> String {
    format!("Batalkan pesanan {code} ({total})?")
}
/// The void dialog's line under its title ("Batalkan Pesanan A-002").
pub(crate) const VOID_TOTAL: &str = "Total pesanan {total}, dibayar {method}.";
/// Void dialog body.
pub(crate) const VOID_BODY: &str = "Pesanan yang sudah lunas dibatalkan dan dapur langsung menghentikan pesanan ini. Layar antrean menghapus nomornya. Uang pembeli perlu dikembalikan.";
/// Void reason.
pub(crate) const VOID_REASON: &str = "Alasan pembatalan";
/// Void reason help.
pub(crate) const VOID_REASON_HELP: &str =
    "3 sampai 200 karakter, contoh: pembeli salah memilih menu.";
/// Refund method legend.
pub(crate) const REFUND_HOW: &str = "Cara mengembalikan uang";
/// Refund method: cash now.
pub(crate) const REFUND_CASH: &str = "Uang tunai dikembalikan sekarang";
/// Refund method: Midtrans dashboard (QRIS only).
pub(crate) const REFUND_DASHBOARD: &str = "Dikembalikan lewat dashboard Midtrans";
/// Refund method help for QRIS.
pub(crate) const REFUND_DASHBOARD_HELP: &str =
    "Pembayaran masuk ke daftar Perlu Pengembalian Uang sampai ditandai selesai.";
/// Approver select.
pub(crate) const APPROVER: &str = "Pemilik yang menyetujui";
/// Approver shown as text (single owner).
pub(crate) fn approver_single(name: &str) -> String {
    format!("Disetujui oleh pemilik: {name}")
}
/// No owner can approve.
pub(crate) const NO_APPROVER: &str =
    "Belum ada pemilik aktif yang bisa menyetujui. Pesanan belum bisa dibatalkan.";
/// Field error under the approver select when a manager's void names none of several owners:
/// the dialog's check of its required select, and the sentence pos-core answers for it (422
/// VALIDATION_FAILED on `approver_staff_id`, `required`), so both read the same.
pub(crate) const APPROVER_NEEDED: &str = "Pilih pemilik yang menyetujui pembatalan ini.";
/// Field error under the approver when the chosen owner is no longer an active owner (an
/// APPROVER_INVALID that [`names_the_approver`]; the catalogue text of that code is about a
/// wrong PIN, which was not checked).
pub(crate) const APPROVER_GONE: &str = "Pemilik yang dipilih sudah tidak aktif. Pesanan belum dibatalkan. Periksa pemilik yang menyetujui, lalu coba lagi.";
/// Void confirm.
pub(crate) const VOID_CONFIRM: &str = "Batalkan Pesanan Ini";
/// Void busy.
pub(crate) const VOIDING: &str = "Membatalkan\u{2026}";
/// Keep the order.
pub(crate) const KEEP_ORDER: &str = "Tutup Tanpa Membatalkan";
/// Refunds list.
pub(crate) const REFUNDS: &str = "Perlu Pengembalian Uang";
/// Refunds empty.
pub(crate) const NO_REFUNDS: &str =
    "Tidak ada uang pembeli yang perlu dikembalikan dalam 7 hari terakhir.";
/// Refund reasons.
pub(crate) const REASON_VOIDED: &str = "Pesanan dibatalkan";
/// Refund reasons.
pub(crate) const REASON_LATE: &str = "Pembayaran QRIS terlambat";
/// Refund reasons.
pub(crate) const REASON_DOUBLE: &str = "Pembayaran ganda";
/// Refund statuses.
pub(crate) const REFUND_PENDING: &str = "Belum dikembalikan";
/// Refund statuses.
pub(crate) fn refund_done(time: &str, by: &str) -> String {
    format!("Dikembalikan pukul {time} oleh {by}")
}
/// Owner marks a refund.
pub(crate) const MARK_REFUNDED: &str = "Tandai Sudah Dikembalikan";
/// Marked method choices.
pub(crate) const MARKED_CASH: &str = "Uang tunai dikembalikan";
/// Marked method choices.
pub(crate) const MARKED_DASHBOARD: &str = "Lewat dashboard Midtrans";
/// Refund method legend in the list.
pub(crate) const MARKED_HOW: &str = "Cara uang dikembalikan";
/// Only the owner marks refunds.
pub(crate) const OWNER_MARKS: &str = "Hanya pemilik yang bisa menandai pengembalian uang.";
/// "Ref. {ref}".
pub(crate) fn payment_ref(r: &str) -> String {
    format!("Ref. {r}")
}
/// SDG card.
pub(crate) const SDG: &str = "Dampak SDG";
/// SDG chip.
pub(crate) const ESTIMATE: &str = "Perkiraan";
/// SDG rows.
pub(crate) const SDG_SELF_ORDER: &str = "Pesanan lewat QR mandiri";
/// SDG rows.
pub(crate) const SDG_OF: &str = "{n} dari {m} pesanan lunas";
/// [`SDG_OF`].
pub(crate) fn sdg_of(n: i64, m: i64) -> String {
    fill(SDG_OF, &[("n", &n.to_string()), ("m", &m.to_string())])
}
/// SDG rows.
pub(crate) const SDG_SLIPS: &str = "Nota dapur tidak dicetak";
/// SDG rows.
pub(crate) const SHEETS: &str = "{n} lembar";
/// [`SHEETS`].
pub(crate) fn sheets(n: i64) -> String {
    fill(SHEETS, &[("n", &n.to_string())])
}
/// SDG rows.
pub(crate) const SDG_SLIPS_NOTE: &str = "Perkiraan 1 lembar per pesanan lunas lewat QR mandiri.";
/// SDG rows.
pub(crate) const SDG_GRAMS: &str = "Perkiraan berat kertas";
/// SDG rows.
pub(crate) const GRAMS: &str = "{g} gram";
/// [`GRAMS`].
pub(crate) fn grams(g: i64) -> String {
    fill(GRAMS, &[("g", &g.to_string())])
}
/// SDG rows.
pub(crate) const SDG_PREP: &str = "Median waktu siapkan";
/// Disclosure of the written definitions (03 S7.5 "Cara Hitung").
pub(crate) const HOW_COUNTED: &str = "Cara Hitung";
/// The definitions of the tiles and breakdowns, worded after the pos-core formulas.
pub(crate) const HOW_COUNTED_TERMS: [(&str, &str); 6] = [
    (
        OMZET,
        "Jumlah yang dibayar pembeli untuk pesanan yang lunas pada tanggal operasional ini (menurut jam lunas, zona waktu outlet), tanpa pesanan void.",
    ),
    (
        PAID_ORDERS,
        "Pesanan yang lunas pada tanggal ini, tanpa pesanan void. Angka per kanal (QR Meja, QR Konter, Kasir) dihitung dengan cara yang sama.",
    ),
    (
        AVG_ORDER,
        "Total omzet dibagi jumlah pesanan lunas, dibulatkan ke rupiah terdekat.",
    ),
    (
        ITEMS_SOLD,
        "Jumlah porsi dari pesanan lunas, tanpa pesanan void.",
    ),
    (
        CASH_BY_STAFF,
        "Semua pembayaran tunai yang dikonfirmasi setiap kasir, termasuk pesanan yang kemudian dibatalkan (void), untuk dicocokkan dengan uang di laci.",
    ),
    (
        CANCELLED,
        "Pesanan belum dibayar yang dibatalkan atau melewati batas waktu, dihitung dari tanggal pesanan dibuat. Tidak dihitung dalam omzet.",
    ),
];
/// The definitions of the SDG card rows.
pub(crate) const HOW_COUNTED_SDG: [(&str, &str); 4] = [
    (
        SDG_SELF_ORDER,
        "Pesanan lunas dari QR Meja dan QR Konter dibagi semua pesanan lunas, tanpa pesanan void.",
    ),
    (
        SDG_SLIPS,
        "Setiap pesanan lunas lewat QR mandiri tampil di Antrean Dapur tanpa kertas; dihitung 1 lembar per pesanan.",
    ),
    (
        SDG_GRAMS,
        "Jumlah lembar dikali berat 100 lembar kertas yang diisi di Pengaturan, dibagi 100.",
    ),
    (
        SDG_PREP,
        "Nilai tengah waktu dari lunas sampai Siap Diambil.",
    ),
];
/// A list the live refresh does not rebuild, once the stream reports a change.
pub(crate) const STALE_LIST: &str = "Ada perubahan sejak {time}. Daftar ini belum memuatnya.";
/// Empty past day.
pub(crate) fn empty_day(date: &str) -> String {
    format!("Tidak ada penjualan lunas pada {date}.")
}
/// Empty today.
pub(crate) const EMPTY_TODAY: &str = "Belum ada penjualan lunas hari ini. Angka di halaman ini bertambah otomatis setiap ada pesanan lunas.";
/// Future date (BUILD_SPEC S7 and 03 S7.5).
pub(crate) const FUTURE_TITLE: &str = "Belum ada data untuk tanggal ini";
/// Future date body (`date` in the 0.3 long format, "Minggu, 10 Januari 2027").
pub(crate) fn future_body(date: &str) -> String {
    format!("Tanggal {date} belum terjadi. Pilih hari ini atau tanggal sebelumnya.")
}
/// Back to today.
pub(crate) const BACK_TO_TODAY: &str = "Kembali ke Hari Ini";

// ---------------------------------------------------------------- S8 settings
/// In-page navigation.
pub(crate) const ON_THIS_PAGE: &str = "Di halaman ini";
/// Sections.
pub(crate) const SEC_OPERATIONAL: &str = "Operasional";
/// Sections.
pub(crate) const SEC_PAYMENT: &str = "Pembayaran";
/// Sections.
pub(crate) const SEC_TAX: &str = "Pajak dan biaya layanan";
/// Sections.
pub(crate) const SEC_OUTLET: &str = "Outlet";
/// Sections.
pub(crate) const SEC_DISPLAY: &str = "Layar antrean";
/// Sections.
pub(crate) const SEC_KITCHEN: &str = "Dapur";
/// Sections.
pub(crate) const SEC_REPORT: &str = "Laporan";
/// Sections.
pub(crate) const SEC_STAFF: &str = "Staf";
/// Sections.
pub(crate) const SEC_SECURITY: &str = "Keamanan";
/// Sections.
pub(crate) const SEC_DEVICE: &str = "Perangkat ini";
/// Dirty indicator.
pub(crate) const UNSAVED: &str = "Belum disimpan";
/// Pristine reason of a disabled save button (JS).
pub(crate) const NO_CHANGES: &str = "Belum ada perubahan.";
/// Ordering state lines.
pub(crate) const ORDERING_OPEN: &str = "Saat ini menerima pesanan dari QR.";
/// Ordering state lines.
pub(crate) const ORDERING_PAUSED: &str = "Pesanan QR sedang dijeda. Pembeli bisa melihat menu tetapi tidak bisa memesan. Kasir tetap bisa membuat pesanan bungkus.";
/// Ordering state lines.
pub(crate) fn paused_until(time: &str) -> String {
    format!("Pesanan QR dijeda sampai pukul {time}. Kasir tetap bisa membuat pesanan bungkus.")
}
/// Chip of open QR ordering.
pub(crate) const ORDERING_ACTIVE: &str = "Pesanan QR Aktif";
/// Outside opening hours.
pub(crate) fn closed_until(day: &str, time: &str) -> String {
    format!("Di luar jam buka. Pesanan QR dibuka lagi {day} pukul {time}.")
}
/// Outside opening hours without a next opening.
pub(crate) const CLOSED: &str = "Di luar jam buka. Pesanan QR belum menerima pesanan.";
/// Opening hours switch.
pub(crate) const LIMIT_HOURS: &str = "Batasi jam buka";
/// Busy label of the TV test.
pub(crate) const SENDING: &str = "Mengirim\u{2026}";
/// Owner PIN help of "Keluarkan Semua Perangkat".
pub(crate) const REVOKE_PIN_HELP: &str =
    "Masukkan PIN pemilik untuk mengeluarkan semua perangkat lain.";
/// No role chosen.
pub(crate) const ROLE_NEEDED: &str = "Pilih peran staf.";
/// Pause actions.
pub(crate) fn pause_for(minutes: i64) -> String {
    format!("Jeda {minutes} Menit")
}
/// Pause actions.
pub(crate) const PAUSE_OPEN_ENDED: &str = "Jeda Sampai Dibuka Lagi";
/// Pause actions.
pub(crate) const RESUME: &str = "Buka Pesanan QR Lagi";
/// Opening hours.
pub(crate) const HOURS: &str = "Jam buka";
/// Opening hours help.
pub(crate) const HOURS_HELP: &str = "Tanpa jam buka, pesanan QR diterima sepanjang hari. Buka sampai lewat tengah malam belum didukung.";
/// Weekday names, 1 = Senin.
pub(crate) const WEEKDAYS: [&str; 7] = [
    "Senin", "Selasa", "Rabu", "Kamis", "Jumat", "Sabtu", "Minggu",
];
/// Hours row labels.
pub(crate) fn open_on(day: &str) -> String {
    format!("Buka hari {day}")
}
/// Hours row labels.
pub(crate) fn opens_at(day: &str) -> String {
    format!("Jam buka {day}")
}
/// Hours row labels.
pub(crate) fn closes_at(day: &str) -> String {
    format!("Jam tutup {day}")
}
/// Copy Monday to every day (JS).
pub(crate) const COPY_MONDAY: &str = "Salin Senin ke Semua Hari";
/// "Batasi jam buka" on without any open day (3.7: no rows would mean always open).
pub(crate) const HOURS_NONE: &str = "Belum ada hari buka yang dipilih. Jam buka belum disimpan. Pilih minimal satu hari, atau matikan Batasi jam buka.";
/// Hours error.
pub(crate) const HOURS_ERROR: &str =
    "Jam tutup harus setelah jam buka. Buka sampai lewat tengah malam belum didukung.";
/// Save buttons.
pub(crate) const SAVE_OPERATIONAL: &str = "Simpan Operasional";
/// Payment.
pub(crate) const PAYMENT_MODE: &str = "Mode pembayaran";
/// Payment: simulator.
pub(crate) const SIMULATOR_MODE: &str = "Mode simulasi";
/// Payment: simulator explanation.
pub(crate) const SIMULATOR_NOTE: &str = "QRIS di outlet ini tidak sungguhan dan tidak ada uang yang berpindah. Pakai hanya untuk latihan dan demo.";
/// Payment: Midtrans connected.
pub(crate) fn connected_key(hint: &str) -> String {
    format!("Terhubung \u{b7} ****{hint}")
}
/// Payment: Midtrans explanation.
pub(crate) const MIDTRANS_NOTE: &str = "Pembayaran QRIS dikonfirmasi otomatis lewat notifikasi Midtrans yang diverifikasi server. Kunci rahasia tersimpan di server dan tidak ditampilkan di sini.";
/// Payment: configuration note.
pub(crate) const GATEWAY_CONFIG_NOTE: &str =
    "Diatur oleh pengelola sistem lewat konfigurasi server.";
/// Payment fields.
pub(crate) const QRIS_ENABLED: &str = "Terima pembayaran QRIS";
/// Payment fields.
pub(crate) const MERCHANT_NAME: &str = "Nama merchant QRIS";
/// Payment fields.
pub(crate) const MERCHANT_HELP: &str =
    "Nama yang tampil di aplikasi pembayaran pembeli, 1 sampai 60 karakter.";
/// Payment fields.
pub(crate) const QRIS_EXPIRY: &str = "Batas waktu QRIS (menit)";
/// Payment fields.
pub(crate) const QRIS_EXPIRY_HELP: &str = "5 sampai 30 menit. Bawaan 15 menit.";
/// Payment fields.
pub(crate) const CASH_EXPIRY: &str = "Batas waktu tagihan tunai (menit)";
/// Payment fields.
pub(crate) const CASH_EXPIRY_HELP: &str = "10 sampai 120 menit. Bawaan 30 menit. Tagihan yang dibuka kasir diperpanjang otomatis minimal 5 menit.";
/// Save buttons.
pub(crate) const SAVE_PAYMENT: &str = "Simpan Pembayaran";
/// Tax fields.
pub(crate) const TAX_RATE: &str = "Pajak (%)";
/// Tax fields.
pub(crate) const SERVICE_RATE: &str = "Biaya layanan (%)";
/// Tax help.
pub(crate) const RATE_HELP: &str = "Bawaan 0%. Boleh memakai koma, contoh 10 atau 2,5.";
/// Worked example.
pub(crate) fn rate_example(total: &str) -> String {
    format!("Contoh: pesanan Rp50.000 menjadi {total}.")
}
/// Tax warning (03 S8.5).
pub(crate) const TAX_WARNING: &str = "Pajak dan biaya layanan menambah total yang dibayar pembeli. Aktifkan hanya jika outlet wajib memungut pajak daerah atau memang menerapkan biaya layanan, dan pastikan tarifnya sesuai ketentuan daerah. Jika ragu, tanyakan ke akuntan.";
/// Tax effect.
pub(crate) const TAX_EFFECT: &str =
    "Berlaku untuk pesanan baru. Tagihan yang sudah dibuat tidak berubah.";
/// Tax confirmation dialog (03 S8.5, from 0 to above 0).
pub(crate) const TAX_CONFIRM_TITLE: &str = "Aktifkan pajak dan biaya layanan?";
/// Tax confirmation dialog body.
pub(crate) const TAX_CONFIRM_BODY: &str = "Mulai pesanan berikutnya, total pembeli bertambah. Contoh: Rp50.000 menjadi {total}. Baris pajak dan biaya layanan tampil di HP pembeli, kasir, dan struk.";
/// Tax confirmation action; the page script writes the two rates in.
pub(crate) const TAX_CONFIRM_ACTION: &str = "Aktifkan Tarif Ini";
/// Tax confirmation action with the rates ("Aktifkan 10% dan 0%").
pub(crate) const TAX_CONFIRM_RATES: &str = "Aktifkan {p} dan {s}";
/// The no-JS form's confirmation checkbox.
pub(crate) const TAX_CONFIRM_LABEL: &str = "Mulai memungut tarif ini pada pesanan berikutnya. Total pembeli bertambah dan barisnya tampil di HP pembeli, kasir, dan struk.";
/// The rates were raised from 0 without the confirmation.
pub(crate) const TAX_CONFIRM_NEEDED: &str = "Tarif baru belum dikonfirmasi. Tarif belum disimpan. Centang persetujuan di atas PIN pemilik, lalu simpan lagi.";
/// Rate errors.
pub(crate) const RATE_ERROR: &str =
    "Isi angka 0 sampai 25, paling banyak 2 angka di belakang koma.";
/// Save buttons.
pub(crate) const SAVE_TAX: &str = "Simpan Pajak dan Biaya";
/// Outlet fields.
pub(crate) const OUTLET_NAME: &str = "Nama outlet";
/// Outlet fields.
pub(crate) const OUTLET_NAME_NOTE: &str = "Nama baru tampil di HP pembeli, struk, dan layar TV. Kartu QR yang sudah dicetak tidak ikut berubah.";
/// Outlet fields.
pub(crate) const ADDRESS: &str = "Alamat (opsional)";
/// Outlet fields.
pub(crate) const ADDRESS_HELP: &str = "Tampil di struk dan kartu QR, paling banyak 200 karakter.";
/// Outlet fields.
pub(crate) const PICKUP: &str = "Petunjuk pengambilan pesanan";
/// Outlet fields.
pub(crate) const PICKUP_HELP: &str =
    "Tampil di HP pembeli saat pesanan siap, paling banyak 160 karakter.";
/// Outlet fields.
pub(crate) const PRIVACY_CONTACT: &str = "Kontak privasi";
/// Outlet fields.
pub(crate) const PRIVACY_CONTACT_HELP: &str =
    "Tampil di Pemberitahuan Privasi untuk pertanyaan data pembeli, 3 sampai 120 karakter.";
/// Outlet fields.
pub(crate) const MAX_TOTAL: &str = "Batas total per pesanan";
/// Outlet fields.
pub(crate) const MAX_TOTAL_HELP: &str =
    "Pesanan di atas batas ini ditolak sebelum dibuat. Mengubah batas butuh PIN pemilik.";
/// Outlet fields.
pub(crate) const COLLECT_NICKNAME: &str =
    "Minta nama panggilan saat memesan (opsional bagi pembeli)";
/// SEC-84 note.
pub(crate) const COLLECT_NICKNAME_NOTE: &str = "Jika mati, kolom nama panggilan tidak tampil dan nama yang terkirim dibuang. Nama panggilan tidak pernah tampil di layar antrean.";
/// Outlet PIN help.
pub(crate) const OUTLET_PIN_HELP: &str = "Wajib hanya bila batas total per pesanan diubah.";
/// Save buttons.
pub(crate) const SAVE_OUTLET: &str = "Simpan Outlet";
/// TV fields.
pub(crate) const TV_VOICE: &str = "Panggilan suara di layar TV";
/// TV fields.
pub(crate) const TV_VOICE_HELP: &str = "Jika aktif, TV membunyikan bel dan menyebut nomor antrean. Jika mati, TV hanya membunyikan bel.";
/// TV fields.
pub(crate) const TV_CHIME: &str = "Bunyi saat pesanan baru lunas";
/// TV fields.
pub(crate) const TV_ADAPTIVE: &str = "Volume menyesuaikan jam ramai";
/// TV fields.
pub(crate) const TV_THEME: &str = "Tema layar";
/// TV theme options.
pub(crate) const THEME_DARK: &str = "Gelap";
/// TV theme options.
pub(crate) const THEME_LIGHT: &str = "Terang";
/// TV fields. The name the TV corner check cites ("atur Margin aman layar", 04 3.1, 4.3).
pub(crate) const TV_MARGIN: &str = "Margin aman layar";
/// TV fields.
pub(crate) const TV_MARGIN_HELP: &str = "Pakai bila tepi gambar TV terpotong.";
/// TV fields.
pub(crate) const TV_MOTION: &str = "Gerakan di layar";
/// TV motion options.
pub(crate) const MOTION_AUTO: &str = "Ikuti pengaturan TV";
/// TV motion options.
pub(crate) const MOTION_ON: &str = "Kurangi gerakan";
/// TV motion options.
pub(crate) const MOTION_OFF: &str = "Gerakan normal";
/// TV fields.
pub(crate) const TV_TTL: &str = "Lama nomor siap tampil (menit)";
/// TV fields.
pub(crate) const TV_TTL_HELP: &str =
    "5 sampai 60 menit. Pesanan tetap Siap Diambil di dapur setelah nomornya hilang dari TV.";
/// Save buttons.
pub(crate) const SAVE_DISPLAY: &str = "Simpan Layar Antrean";
/// TV test.
pub(crate) const TV_TEST: &str = "Tes Suara di TV";
/// TV address.
pub(crate) const TV_URL: &str = "Alamat layar TV";
/// Copy the TV address (JS).
pub(crate) const COPY_LINK: &str = "Salin Tautan";
/// Kitchen fields.
pub(crate) const WARN_MINUTES: &str = "Tiket ditandai lama setelah (menit)";
/// Kitchen fields.
pub(crate) const CRIT_MINUTES: &str = "Tiket ditandai terlambat setelah (menit)";
/// Kitchen fields.
pub(crate) const SLA_HELP: &str = "Batas terlambat harus lebih besar dari batas lama.";
/// Kitchen fields.
pub(crate) const KITCHEN_NICKNAME: &str = "Tampilkan nama panggilan di tiket dapur";
/// Kitchen fields.
pub(crate) const KITCHEN_NICKNAME_HELP: &str =
    "Bawaan mati. Nama panggilan tidak pernah tampil di layar antrean.";
/// Save buttons.
pub(crate) const SAVE_KITCHEN: &str = "Simpan Dapur";
/// Report fields.
pub(crate) const SDG_SWITCH: &str = "Kartu dampak SDG di Laporan Harian";
/// Report fields.
pub(crate) const SDG_SWITCH_HELP: &str = "Menampilkan rasio pesan mandiri, perkiraan kertas yang tidak dicetak, dan waktu siapkan. Semua dihitung dari data nyata.";
/// Report fields.
pub(crate) const SDG_GRAMS_FIELD: &str = "Berat 100 lembar nota (gram, opsional)";
/// Report fields.
pub(crate) const SDG_GRAMS_HELP: &str = "Timbang 100 lembar nota yang biasa dipakai. Kosongkan jika belum ditimbang; berat kertas tidak ditampilkan.";
/// Save buttons.
pub(crate) const SAVE_REPORT: &str = "Simpan Laporan";
/// Staff.
pub(crate) const ADD_STAFF: &str = "Tambah Staf";
/// Staff list headers.
pub(crate) const STAFF_NAME: &str = "Nama";
/// Staff list headers.
pub(crate) const STAFF_ROLE: &str = "Peran";
/// Staff list headers.
pub(crate) const STAFF_CODE: &str = "Kode staf";
/// Staff code help.
pub(crate) const STAFF_CODE_HELP: &str = "3 sampai 12 huruf atau angka. Dipakai untuk masuk.";
/// Staff name help.
pub(crate) const STAFF_NAME_HELP: &str = "Nama yang tampil di menu akun dan riwayat pesanan.";
/// Staff status.
pub(crate) fn locked_until(time: &str) -> String {
    format!("Terkunci sampai {time}")
}
/// Staff actions.
pub(crate) const RESET_PIN: &str = "Atur Ulang PIN";
/// Staff actions.
pub(crate) const UNLOCK: &str = "Buka Kunci";
/// Staff actions.
pub(crate) const EDIT_STAFF: &str = "Ubah Data Staf";
/// Staff actions.
pub(crate) const SAVE_STAFF: &str = "Simpan Staf";
/// Staff actions.
pub(crate) const SAVE_STAFF_CHANGES: &str = "Simpan Data Staf";
/// Staff fields.
pub(crate) const INITIAL_PIN: &str = "PIN awal (6 angka)";
/// Staff fields.
pub(crate) const REPEAT_PIN: &str = "Ulangi PIN";
/// Staff fields.
pub(crate) const NEW_PIN: &str = "PIN baru (6 angka)";
/// Staff fields.
pub(crate) const REPEAT_NEW_PIN: &str = "Ulangi PIN baru";
/// PIN help.
pub(crate) const PIN_HELP: &str = "Hindari angka sama semua atau berurutan seperti 123456.";
/// Repeat mismatch.
pub(crate) const PIN_MISMATCH: &str =
    "Kedua PIN tidak sama. PIN belum disimpan. Ketik PIN yang sama di kedua kolom.";
/// An owner row: no web reset (06 SEC-42).
pub(crate) const OWNER_PIN_CLI: &str = "PIN pemilik hanya bisa diatur ulang lewat perintah server: pesan-mandiri staff reset-pin --owner.";
/// The signed-in owner's own row.
pub(crate) const OWNER_PIN_OWN: &str = "Ganti PIN akun ini lewat Ganti PIN di menu akun. PIN pemilik yang lupa diatur ulang lewat perintah server.";
/// Reset note.
pub(crate) const RESET_NOTE: &str =
    "Kunci karena PIN salah ikut dibuka dan sesi staf ini yang sedang aktif diakhiri.";
/// Save the new PIN.
pub(crate) const SAVE_NEW_PIN: &str = "Simpan PIN Baru";
/// Role grants note.
pub(crate) const GRANT_NOTE: &str = "Memberi peran Pemilik atau Manajer butuh PIN pemilik.";
/// Role descriptions (03 S8.5).
pub(crate) const ROLE_HELP: &str =
    "Pemilik dan Manajer: semua halaman. Kasir: Kasir dan Antrean. Dapur: Antrean saja.";
/// Manager scope note.
pub(crate) const MANAGER_STAFF_NOTE: &str =
    "Manajer hanya melihat dan mengubah akun Kasir dan Dapur.";
/// Self row note.
pub(crate) const THIS_ACCOUNT: &str = "Akun ini";
/// Staff empty.
pub(crate) const NO_STAFF: &str = "Belum ada akun staf lain.";
/// Security.
pub(crate) const REVOKE_ALL: &str = "Keluarkan Semua Perangkat";
/// Security body.
pub(crate) const REVOKE_ALL_BODY: &str = "Semua perangkat staf lain langsung keluar dan harus masuk lagi dengan kode staf dan PIN. Pesanan dan pembayaran yang sudah dikonfirmasi tetap tersimpan. Perangkat ini tetap masuk.";
/// Device section note.
pub(crate) const DEVICE_THEME_NOTE: &str =
    "Tema halaman admin diatur dengan Mode Gelap di menu akun.";
/// Paper width radios label.
pub(crate) const PAPER: &str = "Lebar kertas struk";

// ---------------------------------------------------------------- page script copy (data island)
/// S5 price cautions (03 S5.5).
pub(crate) const CAUTION_HIGH: &str = "Harga baru {k} kali lipat harga lama ({old} menjadi {new}). Pastikan tidak ada angka nol berlebih.";
/// S5 price cautions.
pub(crate) const CAUTION_LOW: &str =
    "Harga baru jauh lebih murah dari harga lama ({old} menjadi {new}). Pastikan angkanya benar.";
/// S5 price cautions.
pub(crate) const CAUTION_ZERO: &str = "Harga Rp0 berarti gratis. Pastikan menu ini memang gratis.";
/// Archive toast (BUILD_SPEC 10.2 S5: "Menu diarsipkan. Urungkan").
pub(crate) const ARCHIVED_TOAST: &str = "Menu diarsipkan.";
/// Photo checks before an upload.
pub(crate) const PHOTO_PICK: &str = "Pilih foto JPG, PNG, atau WebP dulu. Foto menu belum berubah.";
/// Photo checks before an upload.
pub(crate) const PHOTO_TYPE: &str =
    "Format foto belum didukung. Foto menu belum berubah. Pakai JPG, PNG, atau WebP.";
/// A photo over 3 MB that the device cannot downscale (checked when it is chosen).
pub(crate) const PHOTO_BIG: &str =
    "Foto lebih dari 3 MB. Foto menu belum berubah. Pilih foto yang lebih kecil.";
/// Photo upload without a connection (03 S5.5).
pub(crate) const PHOTO_NETWORK: &str =
    "Foto gagal diunggah karena koneksi terputus. Foto menu belum berubah. Coba unggah lagi.";
/// Upload progress.
pub(crate) const UPLOAD_PROGRESS: &str = "Mengunggah foto\u{2026} {p}%";
/// Group checks (03 S5.5; the first is BUILD_SPEC 10.2 S5, which pos-core answers too:
/// `max_select`, `min_over_max`).
pub(crate) const MIN_OVER_MAX: &str = "Minimal pilihan tidak boleh lebih dari maksimal.";
/// Group checks.
pub(crate) const NEED_OPTION: &str = "Tambah minimal 1 pilihan.";
/// Group checks.
pub(crate) const MAX_OVER_COUNT: &str = "Maksimal tidak boleh lebih dari jumlah pilihan ({n}).";
/// Group checks.
pub(crate) const DUPLICATE_OPTION: &str = "Nama pilihan {name} dipakai dua kali.";
/// Group checks.
pub(crate) const SINGLE_REQUIRED: &str =
    "Grup wajib dengan 1 pilihan akan selalu terpilih. Tambah pilihan lain atau jadikan opsional.";
/// Regenerate without a connection (03 S6.5).
pub(crate) const REPLACE_NETWORK: &str = "Gagal membuat QR baru karena koneksi terputus. QR lama {label} masih berlaku. Coba lagi setelah tersambung.";
/// Chart: bar names, tooltip, axis and toggle (03 S7.5, S7.8).
pub(crate) const BAR_NAME: &str = "Jam {h}.00 sampai {h}.59, {n} pesanan lunas, {amount}";
/// Chart tooltip.
pub(crate) const BAR_TIP: &str = "{n} pesanan lunas \u{b7} {amount} \u{b7} {h}.00 sampai {h}.59";
/// Chart axis.
pub(crate) const AXIS_ORDERS: &str = "Pesanan";
/// Chart group name.
pub(crate) const CHART_LABEL: &str =
    "Pesanan lunas per jam. Tekan panah kiri atau kanan untuk membaca setiap jam.";
/// Table twin toggle.
pub(crate) const HIDE_TABLE: &str = "Sembunyikan Tabel";
/// Link copied.
pub(crate) const LINK_COPIED: &str = "Tautan disalin.";
/// TV test result with the count.
pub(crate) const TV_SENT: &str = "Terkirim ke {n} layar antrean.";
/// Offline banner of the admin pages (03 2.5, "Offline banner (admin)").
pub(crate) const OFFLINE_BANNER: &str = "Koneksi terputus sejak {time}. Perubahan belum bisa disimpan; isian di layar tidak hilang. Menyambung ulang otomatis\u{2026}";
/// A form sent while offline: held back on the page.
pub(crate) const OFFLINE_BLOCKED: &str = "Koneksi terputus, jadi perubahan ini belum disimpan. Isian di layar tidak hilang. Simpan lagi setelah tersambung.";
/// The copy of `admin-page.js`, shared by every admin page.
fn js_page() -> serde_json::Value {
    serde_json::json!({
        "offline_banner": OFFLINE_BANNER,
        "offline_blocked": OFFLINE_BLOCKED,
    })
}
/// `copy` with the shared page copy under `"page"`.
fn with_page(mut copy: serde_json::Value) -> serde_json::Value {
    if let Some(map) = copy.as_object_mut() {
        map.insert("page".to_owned(), js_page());
    }
    copy
}
/// A page script's copy for `menu-admin.js`.
pub(crate) fn js_menu() -> serde_json::Value {
    let mut copy = with_page(js_menu_list());
    let more = serde_json::json!({
        "archived_row": "{name} diarsipkan dan tidak tampil lagi di menu pembeli.",
        "availability_busy": SAVING,
        // only what the page knows: the request may already be applied on the server
        "availability_slow": "Masih menyimpan. Koneksi lambat, perubahan Ada atau Habis belum dipastikan.",
        "availability_unsure": "Status Ada atau Habis belum pasti karena server belum menjawab. Periksa status sebelum mengubahnya lagi.",
        "availability_check": "Periksa Status",
        "availability_checked": "Status Ada atau Habis sudah diperiksa ulang.",
        "name_empty": pos_core::text::MENU_ITEM_NAME.empty_msg,
        "name_long": pos_core::text::MENU_ITEM_NAME.long_msg,
        "name_max": pos_core::text::MENU_ITEM_NAME.max,
        "category_empty": CHOOSE_CATEGORY_ERROR,
        "photo_big": PHOTO_BIG,
    });
    if let (Some(map), serde_json::Value::Object(extra)) = (copy.as_object_mut(), more) {
        map.extend(extra);
    }
    copy
}
/// The first half of [`js_menu`] (one `json!` literal has a recursion limit).
fn js_menu_list() -> serde_json::Value {
    use pos_ui::copy::flash;
    serde_json::json!({
        "read_as": "Dibaca sebagai {amount}",
        "price_empty": PRICE_EMPTY,
        "price_invalid": PRICE_INVALID,
        "price_range": PRICE_RANGE,
        "caution_high": CAUTION_HIGH,
        "caution_low": CAUTION_LOW,
        "caution_zero": CAUTION_ZERO,
        "price_saved": PRICE_SAVED_NOTE,
        "price_button": "Ubah harga {item}, sekarang {amount}",
        "availability_saved": flash::message(flash::AVAILABILITY_SAVED),
        "archived": ARCHIVED_TOAST,
        "undo": pos_ui::copy::UNDO,
        "restored": flash::message(flash::MENU_RESTORED),
        "sort_saved": flash::message(flash::SORT_SAVED),
        "no_result": "Tidak ada menu yang cocok dengan \u{201c}{query}\u{201d}.",
        "summary": "{n} menu \u{b7} {m} Habis",
        "all_count": ALL_COUNT,
        "reload": pos_ui::copy::RELOAD,
        "photo_pick": PHOTO_PICK,
        "photo_type": PHOTO_TYPE,
        "photo_network": PHOTO_NETWORK,
        "uploading": UPLOAD_PROGRESS,
        "rule_optional_one": RULE_OPTIONAL_ONE,
        "rule_optional_up_to": RULE_OPTIONAL_UP_TO,
        "rule_required_n": RULE_REQUIRED_N,
        "rule_required_range": RULE_REQUIRED_RANGE,
        "min_over_max": MIN_OVER_MAX,
        "need_option": NEED_OPTION,
        "max_over_count": MAX_OVER_COUNT,
        "duplicate": DUPLICATE_OPTION,
        "single_required": SINGLE_REQUIRED,
        "option_name": "Nama pilihan {n}",
        "option_price": "Tambahan harga pilihan {n}",
        "remove": pos_ui::copy::REMOVE,
    })
}
/// A page script's copy for `tables.js`.
pub(crate) fn js_tables() -> serde_json::Value {
    with_page(serde_json::json!({
        "print_cards": "Cetak Kartu QR ({n})",
        "bulk_preview": "Akan menambah {n} meja: Meja {from} sampai Meja {to}.",
        "add_n": "Tambah {n} Meja",
        "check_range": CHECK_RANGE,
        "taken": "Nomor yang sudah dipakai: {list}.",
        "range_taken": "Ubah rentang nomor agar tidak memakai nomor yang sudah ada.",
        "range_order": RANGE_ORDER,
        "range_max": RANGE_MAX,
        "deactivated": "{label} dinonaktifkan. QR di {label} tidak bisa dipakai memesan sampai diaktifkan lagi. Pesanan yang sudah dibayar tetap diproses.",
        "activated": "{label} aktif lagi. QR lamanya bisa dipakai memesan.",
        "activate": ACTIVATE,
        "deactivate": DEACTIVATE,
        "undo": pos_ui::copy::UNDO,
        "replace_network": REPLACE_NETWORK,
    }))
}
/// A page script's copy for `report.js`: the same templates the server renders with.
pub(crate) fn js_report() -> serde_json::Value {
    with_page(serde_json::json!({
        "bar_name": BAR_NAME,
        "bar_tip": BAR_TIP,
        "axis_hour": HOUR,
        "axis_orders": AXIS_ORDERS,
        "chart_label": CHART_LABEL,
        "show_table": SHOW_TABLE,
        "hide_table": HIDE_TABLE,
        "hour_range": HOUR_RANGE,
        "live_as_of": "Diperbarui otomatis, terakhir {time}",
        "omzet_note": "Dari {n} pesanan lunas. Void sudah dikurangkan.",
        "method_line": "{amount} \u{b7} {pct} \u{b7} {n} pesanan",
        "split_label": SPLIT_LABEL,
        "channels": channels_template(),
        "modes": modes_template(),
        "best_seller": BEST_SELLER,
        "portions": PORTIONS,
        "cancelled_line": CANCELLED_LINE,
        "cancelled_by": CANCELLED_BY,
        "void_line": VOID_LINE,
        "cash_void": CASH_VOID_NOTE,
        "prep_line": PREP_LINE,
        "no_prep": NO_PREP,
        "durations": DURATIONS,
        "sdg_of": SDG_OF,
        "sheets": SHEETS,
        "grams": GRAMS,
        "not_yet": NOT_YET,
        "peak": "Jam tersibuk {h}.00 sampai {h}.59 dengan {n} pesanan lunas.",
        "stale": STALE_LIST,
        "void_total": VOID_TOTAL,
        "approver_needed": APPROVER_NEEDED,
        "approver_gone": APPROVER_GONE,
        "pin_needed": void_pin_needed(),
        "voided": pos_ui::copy::flash::message(pos_ui::copy::flash::ORDER_VOIDED),
    }))
}
/// A page script's copy for `settings.js`.
pub(crate) fn js_settings() -> serde_json::Value {
    with_page(serde_json::json!({
        "rate_example": "Contoh: pesanan Rp50.000 menjadi {total}.",
        "rate_error": RATE_ERROR,
        "link_copied": LINK_COPIED,
        "tv_sent": TV_SENT,
        "tv_none": pos_ui::copy::flash::message(pos_ui::copy::flash::VOICE_TEST_NO_DISPLAY),
        "pin_mismatch": PIN_MISMATCH,
        "no_changes": NO_CHANGES,
        "tax_confirm_body": TAX_CONFIRM_BODY,
        "tax_confirm_rates": TAX_CONFIRM_RATES,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_lines_claim_only_what_the_page_knows() {
        let menu = js_menu();
        let slow = menu["availability_slow"].as_str().unwrap_or_default();
        // while the request is still out, the change may already be applied on the server
        assert!(slow.contains("belum dipastikan"), "{slow}");
        assert!(!slow.contains("di server"), "{slow}");
        let unsure = menu["availability_unsure"].as_str().unwrap_or_default();
        assert!(unsure.contains("belum pasti"), "{unsure}");
    }

    #[test]
    fn the_category_pane_count_has_one_template() {
        assert_eq!(all_count(12), "Semua (12)");
        assert_eq!(
            js_menu()["all_count"],
            ALL_COUNT,
            "the page script refills the same text"
        );
    }

    #[test]
    fn the_void_dialog_names_the_approver_problems() {
        let report = js_report();
        assert_eq!(report["approver_needed"], APPROVER_NEEDED);
        assert_eq!(report["approver_gone"], APPROVER_GONE);
        for text in [APPROVER_NEEDED, APPROVER_GONE] {
            assert!(
                !text.contains("tidak cocok"),
                "a PIN that was not checked is never called wrong"
            );
        }
    }

    /// RB-03 (10.2 S7 "C-22 when the PIN is missing"; 5.8 STEP_UP_REQUIRED, void form): the
    /// dialog's own check of an empty PIN says what pos-core answers a void without the PIN,
    /// that the order was not voided and who enters the PIN, never the settings sentence about
    /// saving a change.
    #[test]
    fn an_empty_void_pin_reads_c22() {
        let c22 = "Membatalkan pesanan yang sudah lunas butuh PIN pemilik. Pesanan belum dibatalkan. Minta pemilik memasukkan PIN.";
        assert_eq!(
            js_report()["pin_needed"],
            c22,
            "report.js shows it under the PIN"
        );
        let answer = pos_core::AppError::coded(pos_core::ErrorCode::StepUpRequired)
            .with_details(serde_json::json!({ "form": "void" }))
            .for_staff();
        assert_eq!(
            answer.message(),
            c22,
            "the server's answer to the same void"
        );
        assert!(!c22.contains("menyimpan perubahan"));
    }

    /// EXB-02 (10.0: research copy keys that BUILD_SPEC does not change are binding): the inline
    /// price editor speaks 03 S5.5, its saved toast and its price errors.
    #[test]
    fn inline_price_copy_follows_03_s5_5() {
        let menu = js_menu();
        assert_eq!(
            menu["price_saved"],
            "Harga disimpan. Berlaku untuk pesanan berikutnya; tagihan yang sudah dibuat tetap memakai harga lama."
        );
        assert_eq!(
            menu["price_invalid"],
            "Tulis harga tanpa koma desimal, contoh 15500."
        );
        assert_eq!(menu["price_empty"], "Isi harga dalam rupiah, contoh 15000.");
        assert_eq!(menu["price_range"], "Harga maksimal Rp10.000.000.");
    }

    #[test]
    fn an_inactive_approver_is_not_a_wrong_pin() {
        use pos_core::{AppError, ErrorCode};
        let gone = AppError::coded(ErrorCode::ApproverInvalid)
            .with_details(serde_json::json!({ "field": "approver_staff_id" }));
        assert!(names_the_approver(&gone));
        assert_eq!(
            pin_field_message(ErrorCode::ApproverInvalid, Some(&gone)),
            None,
            "the PIN was not checked: the PIN field stays clean"
        );
        let wrong = AppError::coded(ErrorCode::ApproverInvalid)
            .with_details(serde_json::json!({ "attempts_left": 2, "staff_code": "PEMILIK" }));
        assert!(!names_the_approver(&wrong));
        assert_eq!(
            pin_field_message(ErrorCode::ApproverInvalid, Some(&wrong)).as_deref(),
            Some(OWNER_PIN_WRONG)
        );
        assert!(!names_the_approver(&AppError::coded(
            ErrorCode::StepUpRequired
        )));
        assert_eq!(
            pin_field_message(ErrorCode::StepUpRequired, None).as_deref(),
            Some(OWNER_PIN_NEEDED)
        );
    }
}
