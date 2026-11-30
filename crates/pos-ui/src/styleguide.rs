//! The living styleguide: every token, component and state of pos-ui in the light storefront,
//! light staff, dark staff and TV themes, rendered with the real CSS and fonts. [`styleguide`]
//! loads everything a staff page loads (ops.css, ops.js, staff-shell.js);
//! [`styleguide_customer`] renders the storefront section with exactly what a customer page
//! loads (fonts, tokens, base, components), which proves the 9.2 split. `pos-server` mounts them
//! at `/_ui` and `/_ui/pelanggan` in demo mode only. All data on the page is example data
//! labelled "[Contoh Simulasi]" (DESIGN 9: no data that could pass for production).

use maud::{DOCTYPE, Markup, html};
use pos_core::{
    CancelReason, Channel, GatewayMode, KitchenLine, KitchenTicket, MenuItemId, MenuItemPublic,
    OptionGroupId, OptionGroupPublic, OrderId, OrderStatus, OutletBrief, OutletId, PaymentStatus,
    RateLine, ServiceMode, SlaThresholds, Totals,
};

use crate::Surface;
use crate::assets::{STYLEGUIDE_CSS, ui_url};
use crate::brand::contrast_ratio;
use crate::components::*;
use crate::copy::{self, Audience};
use crate::icons::{Icon, IconSize, IconWeight, icon, icon_with};
use crate::layout::{
    PageMeta, head, lock_dialog, logo_mark, pin_dialog, prefs_dialog, session_ended_dialog, tail,
};
use crate::qr::qr_svg;
use crate::tokens::{DESIGN_COLORS, PROPOSED_COLORS};

/// Example clock: 27 November 2026, 12.00 WIB.
const NOW: i64 = 1_795_755_600_000;
const MIN: i64 = 60_000;

/// The demo outlet of the styleguide (5.2 `OutletBrief`).
fn demo_outlet() -> OutletBrief {
    OutletBrief {
        id: OutletId("styleguide-outlet".into()),
        slug: "warung-contoh".into(),
        display_name: "Warung Contoh".into(),
        logo_url: None,
        is_demo: true,
        utc_offset_minutes: 420,
        gateway_mode: GatewayMode::Simulator,
        pickup_instruction: "Ambil pesanan di konter pengambilan saat nomor dipanggil.".into(),
        privacy_url: "/privasi?outlet=warung-contoh".into(),
    }
}

fn demo_item(
    id: &str,
    name: &str,
    desc: &str,
    price: i64,
    available: bool,
    options: bool,
) -> MenuItemPublic {
    MenuItemPublic {
        id: MenuItemId(id.into()),
        name: name.into(),
        description: Some(desc.into()),
        price,
        photo_url: None,
        thumb_url: None,
        prep_minutes: Some(10),
        available,
        option_groups: if options {
            vec![OptionGroupPublic {
                id: OptionGroupId(format!("{id}-g")),
                name: "Level pedas".into(),
                min_select: 1,
                max_select: 1,
                options: vec![],
            }]
        } else {
            vec![]
        },
    }
}

fn demo_items() -> [MenuItemPublic; 3] {
    [
        demo_item(
            "sg-1",
            "Mie Goreng Pedas",
            "Mie goreng dengan sayur, telur, dan bawang goreng.",
            15_000,
            true,
            true,
        ),
        demo_item(
            "sg-2",
            "Es Teh Manis",
            "Teh melati dingin, manisnya bisa diatur.",
            5_000,
            true,
            false,
        ),
        demo_item(
            "sg-3",
            "Nasi Ayam Bakar",
            "Ayam bakar bumbu kecap dengan sambal dan lalapan.",
            22_000,
            false,
            false,
        ),
    ]
}

fn demo_totals() -> Totals {
    Totals {
        subtotal: 46_000,
        tax: Some(RateLine {
            label: "Pajak (10%)".into(),
            rate_bp: 1000,
            amount: 4_600,
        }),
        service: None,
        qris_fee: 0,
        total: 50_600,
        item_count: 3,
    }
}

fn demo_ticket(
    code: &str,
    status: OrderStatus,
    paid_ago_min: i64,
    table: Option<&str>,
    note: Option<&str>,
) -> KitchenTicket {
    let paid_at = NOW - paid_ago_min * MIN;
    let voided = status == OrderStatus::Voided;
    KitchenTicket {
        order_id: OrderId(format!("sg-order-{code}")),
        version: 2,
        queue_code: code.into(),
        status,
        service_mode: if table.is_some() {
            ServiceMode::DineIn
        } else {
            ServiceMode::Takeaway
        },
        channel: Channel::QrTable,
        table_label: table.map(str::to_owned),
        nickname: None,
        items: vec![
            KitchenLine {
                name: "Mie Goreng Pedas".into(),
                qty: 2,
                option_labels: vec!["Level 3".into(), "Telur mata sapi".into()],
                note: note.map(str::to_owned),
            },
            KitchenLine {
                name: "Es Teh Manis".into(),
                qty: 1,
                option_labels: vec!["Sedikit es".into()],
                note: None,
            },
        ],
        item_count: 3,
        paid_at,
        preparing_at: None,
        ready_at: (status == OrderStatus::Ready).then_some(NOW - 2 * MIN),
        completed_at: None,
        last_called_at: None,
        voided_at: voided.then_some(NOW - MIN),
        void_reason: voided.then(|| "Pelanggan salah memilih menu".to_owned()),
        last_transition: None,
    }
}

fn ratio_label(fg: &str, bg: &str) -> String {
    contrast_ratio(fg, bg)
        .map(|r| format!("{r:.2}").replace('.', ","))
        .unwrap_or_default()
}

fn swatch(token: &str, hex: &str) -> Markup {
    html! {
        div class="sg-swatch" {
            svg class="sg-chip" viewBox="0 0 44 44" width="44" height="44" aria-hidden="true" focusable="false" {
                rect width="44" height="44" rx="6" fill=(hex) {}
            }
            div {
                p class="sg-swatch-name" { (token) }
                p class="sg-swatch-meta" {
                    (hex) " \u{b7} putih " (ratio_label("#FFFFFF", hex)) " \u{b7} tinta " (ratio_label("#101828", hex))
                }
            }
        }
    }
}

fn block(title: &str, note: Option<&str>, body: Markup) -> Markup {
    html! {
        div class="sg-block" {
            h3 { (title) }
            @if let Some(n) = note { p class="sg-note" { (n) } }
            (body)
        }
    }
}

fn cell(caption: &str, body: Markup) -> Markup {
    html! { div class="sg-cell" { p class="sg-cap" { (caption) } (body) } }
}

/// Buttons; the kitchen's filled Success and Info kinds only on staff sections (their CSS is in
/// ops.css, which customer pages never load).
fn buttons_specimen(staff: bool) -> Markup {
    html! {
        div class="sg-row" {
            (button(&ButtonSpec::new("Bayar Rp50.600 dengan QRIS").kind(ButtonKind::Primary).size(ButtonSize::Large).icon(Icon::QrCode)))
            (button(&ButtonSpec::new("Simpan Perubahan").kind(ButtonKind::Secondary)))
            @if staff {
                (button(&ButtonSpec::new("Tandai Siap").kind(ButtonKind::Success).size(ButtonSize::Large)))
                (button(&ButtonSpec::new("Mulai Siapkan").kind(ButtonKind::Info)))
            }
            (button(&ButtonSpec::new("Batalkan Tagihan").kind(ButtonKind::Danger)))
            (button(&ButtonSpec::new(copy::VIEW_RECEIPT).kind(ButtonKind::Ghost).icon(Icon::Receipt)))
            (button(&ButtonSpec::new(copy::CANCEL_ORDER).kind(ButtonKind::DangerGhost)))
        }
        div class="sg-row" {
            (button(&ButtonSpec::new("Konfirmasi Tunai").kind(ButtonKind::Primary).size(ButtonSize::Large).disabled(true).described_by("sg-why")))
            span class="sg-note" id="sg-why" { "Nonaktif sampai uang diterima minimal sama dengan total." }
        }
        div class="sg-row" {
            button class="btn btn-primary btn-lg" type="button" aria-busy="true" aria-disabled="true" {
                span class="spinner" aria-hidden="true" {}
                span class="btn-label" { "Buat QRIS" }
                span class="btn-label-busy" { "Membuat QRIS\u{2026}" }
            }
            (icon_button(Icon::X, copy::CLOSE, ButtonKind::Ghost))
            (icon_button(Icon::Printer, "Cetak Struk", ButtonKind::Secondary))
        }
    }
}

fn chips_specimen(audience: Audience) -> Markup {
    let staff = audience == Audience::Staff;
    html! {
        div class="sg-row" {
            @for s in OrderStatus::ALL { (order_status_chip(*s, audience)) }
            @if staff { (staff_order_status_chip(OrderStatus::Cancelled, Some(CancelReason::Expired))) }
        }
        div class="sg-row" {
            @for s in PaymentStatus::ALL { (payment_status_chip(*s)) }
            (availability_chip(true))
            (availability_chip(false))
            (status_chip(ChipKind::Warning, Icon::Flask, copy::MODE_SIMULATION))
            @if staff { span class="count-badge" { "4" } }
        }
    }
}

fn feedback_specimen(kind_note: &str) -> Markup {
    html! {
        div class="sg-grid sg-grid-wide" {
            (cell("Info", banner(ChipKind::Info, Icon::Info, "Harga baru saja berubah.", Some("Total sudah diperbarui. Periksa lagi sebelum membayar."), None)))
            (cell("Berhasil", banner(ChipKind::Success, Icon::CheckCircle, "Pembayaran diterima.", Some("Nomor antreanmu A-023."), None)))
            (cell("Peringatan", banner(ChipKind::Warning, Icon::Timer, "Sisa waktu bayar 2 menit.", None, None)))
            (cell("Bahaya", banner(ChipKind::Danger, Icon::WarningOctagon, "QRIS belum bisa dibuat.", Some("Layanan pembayaran sedang gangguan. Pesanan tersimpan. Bayar tunai di kasir dengan kode tagihan."),
                Some(button(&ButtonSpec::new(copy::PAY_AT_CASHIER).kind(ButtonKind::Secondary))))))
            (cell("Koneksi (C-25)", html! {
                div class="banner banner-warning banner-flush" {
                    (icon(Icon::WifiSlash, None))
                    p class="banner-title" { "Menyambungkan ulang. Data terakhir pukul 12.04." }
                }
            }))
            (cell("Toast", html! {
                div class="toast sg-static-toast" {
                    p class="toast-text" { "Es Teh Manis dihapus dari keranjang." }
                    button class="btn" type="button" { (copy::UNDO) }
                }
            }))
        }
        div class="sg-grid" {
            (cell("Kosong", empty_state(Icon::Receipt, "Belum ada pesanan masuk.", kind_note, None)))
            (cell("Gagal", error_state(pos_core::ErrorCode::GatewayUnavailable, Surface::Staff,
                Some(button(&ButtonSpec::new("Cek Status Ulang").kind(ButtonKind::Primary))))))
            (cell("Memuat", loading_skeleton(SkeletonKind::OrderCard)))
        }
    }
}

/// Form controls of the admin pages: flash banner after a no-JS form, select, date and file.
fn admin_fields_specimen(prefix: &str) -> Markup {
    let outlets = [
        SelectOption {
            value: "warung-contoh",
            label: "Warung Contoh",
            disabled: false,
        },
        SelectOption {
            value: "warung-uji",
            label: "Warung Uji",
            disabled: false,
        },
    ];
    let select_id = format!("{prefix}-outlet");
    let date_id = format!("{prefix}-date");
    let file_id = format!("{prefix}-photo");
    html! {
        div class="stack" {
            (flash_banner(Some(copy::flash::PRICE_SAVED)))
            div class="sg-grid" {
                (select_field(&SelectSpec { id: &select_id, name: "outlet_slug", label: "Outlet",
                    options: &outlets, placeholder: Some("Pilih outlet"), required: true,
                    help: Some("Muncul bila lebih dari satu outlet aktif."), ..SelectSpec::default() }))
                (text_field_with(&FieldSpec { id: &date_id, name: "tanggal", label: "Tanggal laporan",
                    kind: FieldKind::Date, value: Some("2026-11-27"), ..FieldSpec::default() },
                    &FieldExtras { max: Some("2026-11-27"), ..FieldExtras::default() }))
                (text_field_with(&FieldSpec { id: &file_id, name: "photo", label: "Foto menu",
                    kind: FieldKind::File, help: Some("JPEG, PNG, atau WebP, paling besar 3 MB."), ..FieldSpec::default() },
                    &FieldExtras { accept: Some("image/jpeg,image/png,image/webp"), ..FieldExtras::default() }))
            }
        }
    }
}

/// The shell's own dialogs: device preferences and PIN change open for real; the idle-lock and
/// session-ended overlays are locked dialogs (they would trap the page), so they show inline.
fn shell_dialogs_specimen() -> Markup {
    html! {
        div class="sg-row" {
            (button(&ButtonSpec::new(copy::DEVICE_PREFS).icon(Icon::SlidersHorizontal).data(&[("dialog-open", "pm-prefs")])))
            (button(&ButtonSpec::new(copy::CHANGE_PIN).icon(Icon::LockKey).data(&[("dialog-open", "pm-pin")])))
        }
        (prefs_dialog())
        (pin_dialog())
        div class="sg-grid sg-grid-wide" {
            (cell("Kunci layar (pratinjau, dialog terkunci)", html! { div class="sg-dialog-preview" { (lock_dialog(None)) } }))
            (cell("Sesi berakhir (pratinjau, dialog terkunci)", html! { div class="sg-dialog-preview" { (session_ended_dialog()) } }))
        }
    }
}

fn dialog_specimen(prefix: &str) -> Markup {
    let dialog_id = format!("{prefix}-dialog");
    let open_data = [("dialog-open", dialog_id.as_str())];
    html! {
        div class="sg-grid sg-grid-wide" {
            (cell("Dialog (pratinjau statis)", html! {
                div class="dialog sg-static-dialog" role="group" aria-label="Contoh dialog" {
                    div class="dialog-header" {
                        p class="dialog-title" { "Batalkan tagihan K7P-4Q2?" }
                        (icon_button(Icon::X, copy::CLOSE, ButtonKind::Ghost))
                    }
                    div class="dialog-body" { p { "Tagihan dibatalkan dan pesanan tidak masuk dapur. Belum ada uang yang dicatat." } }
                    div class="dialog-actions" {
                        (button(&ButtonSpec::new("Tetap Simpan Tagihan").kind(ButtonKind::Secondary)))
                        (button(&ButtonSpec::new("Batalkan Tagihan").kind(ButtonKind::Danger)))
                    }
                }
            }))
            (cell("Dialog asli", html! {
                (button(&ButtonSpec::new("Buka Dialog Contoh").data(&open_data)))
                (dialog(&dialog_id, "Keluar sekarang?",
                    html! { p { "Tagihan K7P-4Q2 sedang dibuka dan uangnya belum dikonfirmasi. Jika keluar, tagihan tetap menunggu di daftar." } },
                    html! {
                        (button(&ButtonSpec::new("Tetap di Kasir").kind(ButtonKind::Primary).data(&[("dialog-close", "")])))
                        (button(&ButtonSpec::new("Keluar").kind(ButtonKind::Secondary).data(&[("dialog-close", "")])))
                    }))
            }))
        }
    }
}

fn foundations() -> Markup {
    let type_rows = [
        (
            "Display 28/1,2/700 DM Sans",
            "text-display",
            "Pesanan A-023 siap diambil",
        ),
        (
            "Heading besar 22/1,25/700 DM Sans",
            "text-heading-lg",
            "Keranjang dan pembayaran",
        ),
        (
            "Heading sedang 18/1,3/700 DM Sans",
            "text-heading-md",
            "Level pedas",
        ),
        (
            "Badan 16/1,5/400 Inter",
            "",
            "Pesan dari meja, bayar QRIS tanpa biaya tambahan.",
        ),
        (
            "Label UI 14/1,4/600 Inter",
            "text-ui-label",
            "Nama panggilan (opsional)",
        ),
        (
            "Keterangan 13/1,4/500 Inter",
            "text-caption",
            "Sekitar 10 menit \u{b7} Ada pilihan",
        ),
    ];
    html! {
        section id="fondasi" class="sg-section surface-staff" data-theme="light" aria-labelledby="fondasi-h" {
            h2 id="fondasi-h" { "Fondasi" }
            p class="sg-lede" { "Token warna DESIGN.md dengan rasio kontras terhadap putih dan tinta #101828, skala huruf, spasi, radius, dan elevasi." }
            (block("Warna DESIGN.md", None, html! {
                div class="sg-swatches" { @for (t, h) in DESIGN_COLORS { (swatch(t, h)) } }
            }))
            (block("Tambahan terukur (03 2.1, 04 3.6)", Some("Peran mode gelap dan warna grafik; nilai selalu ditulis di samping tanda grafik."), html! {
                div class="sg-swatches" { @for (t, h) in PROPOSED_COLORS { (swatch(t, h)) } }
            }))
            (block("Tipografi", Some("Angka tabular wajib untuk harga, timer, dan kolom angka: Rp15.000, 14:32, 05:42."), html! {
                div class="sg-type" {
                    @for (label, class, sample) in type_rows {
                        div class="sg-type-row" {
                            p class="sg-cap" { (label) }
                            p class=(class) { (sample) }
                        }
                    }
                    div class="sg-type-row" {
                        p class="sg-cap" { "Uang (figure-cash 40/1,1/700 Inter tabular)" }
                        p class="figure-cash" { "Rp100.000" }
                    }
                    div class="sg-type-row" {
                        p class="sg-cap" { "Nomor antrean (tv-queue-number 72/1,05/800 DM Sans)" }
                        p class="idb-hero-code" { "A-023" }
                    }
                }
            }))
            (block("Spasi dan radius", Some("Skala 4/8/12/16/24/32/48 px; radius membedakan kelas komponen."), html! {
                div class="sg-scale" {
                    @for (name, class) in [("2xs 2", "sg-space-2xs"), ("xs 4", "sg-space-xs"), ("sm 8", "sg-space-sm"), ("md 12", "sg-space-md"), ("lg 16", "sg-space-lg"), ("xl 24", "sg-space-xl"), ("2xl 32", "sg-space-2xl"), ("3xl 48", "sg-space-3xl")] {
                        div class="sg-space" { div class=(format!("sg-space-bar {class}")) {} span { (name) } }
                    }
                }
                div class="sg-scale" {
                    @for (name, class) in [("sm 6", "sg-radius-sm"), ("md 8", "sg-radius-md"), ("lg 12", "sg-radius-lg"), ("xl 16", "sg-radius-xl"), ("pill", "sg-radius-pill")] {
                        div class="sg-space" { div class=(format!("sg-radius {class}")) {} span { (name) } }
                    }
                }
            }))
            (block("Elevasi", Some("Level 0 datar dengan border 1 px; level 1 hanya chrome lengket; level 2 hanya dialog dan sheet."), html! {
                div class="sg-grid" {
                    div class="sg-elev" { "Level 0: kartu, tiket, baris tabel" }
                    div class="sg-elev sg-elev-1" { "Level 1: bar keranjang, header lengket" }
                    div class="sg-elev sg-elev-2" { "Level 2: dialog di atas scrim" }
                }
            }))
        }
    }
}

fn customer_section() -> Markup {
    let outlet = demo_outlet();
    let items = demo_items();
    let nick = FieldSpec {
        id: "sg-nick",
        name: "nickname",
        label: "Nama panggilan (opsional)",
        help: Some(
            "Dipakai untuk menandai pesananmu, tidak tampil di layar antrean, dan dihapus otomatis setelah 30 hari.",
        ),
        maxlength: Some(20),
        autocomplete: Some("nickname"),
        ..FieldSpec::default()
    };
    let nick_err = FieldSpec {
        id: "sg-nick-err",
        value: Some("Budi <script>"),
        error: Some(
            "Nama hanya boleh berisi huruf, angka, spasi, titik, koma, atau tanda hubung. Hapus tanda lain lalu coba lagi.",
        ),
        help: None,
        ..nick
    };
    let note = FieldSpec {
        id: "sg-note",
        name: "note",
        label: "Catatan untuk dapur",
        kind: FieldKind::TextArea { rows: 3 },
        maxlength: Some(120),
        value: Some("Tanpa sayur"),
        ..FieldSpec::default()
    };
    html! {
        section id="pelanggan" class="sg-section surface-customer" data-theme="light" aria-labelledby="pelanggan-h" {
            h2 id="pelanggan-h" { "Pelanggan (storefront terang)" }
            p class="sg-lede" { "Preset Warm Culinary: satu warna aksi terracotta, foto menu di kanan, target sentuh 48 px." }
            (block("Header, kartu menu, dan keranjang", Some("Lebar referensi 360 px. Menu habis tetap tampil dengan label Habis hari ini."), html! {
                div class="sg-grid sg-grid-wide" {
                    div class="sg-phone" {
                        header class="cs-header" {
                            div class="cs-brand" { (monogram(&outlet.display_name)) span class="cs-outlet" { (outlet.display_name) } }
                            (identifier_badge(IdentifierKind::Table, "Meja 5"))
                        }
                        (demo_banner())
                        div class="sg-phone-body" {
                            div class="item-list" {
                                @for (i, item) in items.iter().enumerate() {
                                    (menu_item_card_with(item, CardMode::Customer, &CardOptions { eager: i < 4, ..CardOptions::default() }))
                                }
                            }
                            p class="sg-cap" { "Outlet tutup atau pesanan dijeda: menu hanya untuk dilihat." }
                            div class="item-list" {
                                (menu_item_card_with(&items[0], CardMode::Customer, &CardOptions { read_only: true, eager: false }))
                            }
                        }
                    }
                    div class="stack stack-lg" {
                        (cell("Totals jujur", totals_block(&demo_totals())))
                        (cell("Metode bayar", html! {
                            div class="stack stack-sm" role="radiogroup" aria-label="Metode bayar" {
                                (radio_card("sg-pay", "qris", "QRIS", Some("Bayar dari aplikasi e-wallet atau m-banking di HP ini."), Icon::QrCode, true))
                                (radio_card("sg-pay", "cash", "Tunai", Some("Dapatkan kode tagihan, bayar di kasir."), Icon::Money, false))
                            }
                        }))
                        (cell("Jumlah di keranjang", html! {
                            div class="sg-row" {
                                (cart_stepper("sg-line-1", "Es Teh Manis", 1, 20))
                                (stepper("sg-line-2", "Mie Goreng Pedas", 2, 1, 20))
                                (stepper("sg-line-3", copy::QUANTITY, 20, 1, 20))
                            }
                        }))
                    }
                }
            }))
            (block("Tombol", Some("Satu tombol Primary per tampilan; label menyebut hasil aksi."), buttons_specimen(false)))
            (block("Chip status (label pelanggan)", None, chips_specimen(Audience::Customer)))
            (block("Identifier badge, kode tagihan, hitung mundur", None, html! {
                div class="sg-grid" {
                    (cell("Antrean dan konteks", html! {
                        div class="sg-row" {
                            (order_identifiers(Some("A-023"), Some("Meja 5"), ServiceMode::DineIn))
                            (order_identifiers(Some("Q-024"), None, ServiceMode::Takeaway))
                            (identifier_badge(IdentifierKind::Queue { ready: true }, "A-021"))
                        }
                    }))
                    (cell("Nomor antrean (lacak)", html! { div class="sg-row" { (queue_hero("A-023", false)) (queue_hero("A-021", true)) } }))
                    (cell("Kode tagihan tunai", bill_code("K7P4Q2")))
                    (cell("Hitung mundur", html! {
                        div class="stack stack-sm" {
                            (countdown("sg-cd-1", NOW + 14 * MIN + 32_000, NOW, copy::TIME_LEFT))
                            (countdown("sg-cd-2", NOW + 90_000, NOW, copy::TIME_LEFT))
                            (countdown("sg-cd-3", NOW, NOW, copy::TIME_LEFT))
                        }
                    }))
                    (cell("QR kode tagihan", html! {
                        @if let Some(svg) = qr_svg("PM-K7P-4Q2", 200) { (qr_svg_figure(svg, "QR kode tagihan K7P-4Q2")) }
                    }))
                    (cell("Langkah pesanan", progress_steps(&[
                        ProgressStep { label: "Lunas", time: Some("12.41"), state: StepState::Done },
                        ProgressStep { label: "Disiapkan", time: Some("12.44"), state: StepState::Current },
                        ProgressStep { label: "Siap Diambil", time: None, state: StepState::Upcoming },
                        ProgressStep { label: "Selesai", time: None, state: StepState::Upcoming },
                    ])))
                }
            }))
            (block("Kolom isian", Some("Label di atas kolom, bantuan dan error terhubung lewat aria-describedby, isian tidak pernah dihapus saat error."), html! {
                div class="sg-grid" {
                    (text_field(&nick))
                    (text_field(&nick_err))
                    (text_field(&note))
                }
            }))
            (block("Sakelar (C6)", Some("Kotak centang asli dengan role=\"switch\" lewat switch_plain: posisi kenop dan isi jalur menunjukkan status, tanpa kata status ganda."), html! {
                div class="sg-grid" {
                    (cell("Mati", switch_plain("sg-wake-off", "Biarkan layar menyala", false)))
                    (cell("Menyala", switch_plain("sg-wake-on", "Biarkan layar menyala", true)))
                }
            }))
            (block("Pesan sistem dan status data", None, feedback_specimen("Pesanan baru yang lunas akan muncul otomatis di sini.")))
            (block("Panel demo", None, demo_panel(html! {
                div class="sg-row" {
                    (button(&ButtonSpec::new("Simulasikan Bayar Berhasil").kind(ButtonKind::Secondary)))
                    (button(&ButtonSpec::new("Simulasikan Gagal").kind(ButtonKind::DangerGhost)))
                }
            })))
            (block("Sheet bawah", Some("Di ponsel muncul dari bawah; mulai 640 px menjadi modal di tengah."), html! {
                (button(&ButtonSpec::new("Buka Detail Menu").data(&[("dialog-open", "sg-sheet")])))
                (bottom_sheet("sg-sheet", "Mie Goreng Pedas",
                    html! {
                        fieldset class="fieldset stack stack-sm" {
                            legend { "Level pedas \u{b7} Pilih 1" }
                            (radio_card("sg-level", "1", "Level 1", None, Icon::BowlFood, false))
                            (radio_card("sg-level", "3", "Level 3", Some("+Rp2.000"), Icon::BowlFood, true))
                        }
                    },
                    button_with(&ButtonSpec::new("Tambah ke Keranjang \u{b7} Rp17.000").kind(ButtonKind::Primary).size(ButtonSize::Large).data(&[("dialog-close", "")]), &ButtonExtras::BLOCK)))
            }))
            (block("Dialog", None, dialog_specimen("sg-c")))
        }
    }
}

fn staff_section(id: &str, theme: &str, title: &str) -> Markup {
    let items = demo_items();
    let money = FieldSpec {
        id: "",
        name: "amount",
        label: "Uang diterima",
        kind: FieldKind::Money,
        value: Some("100.000"),
        help: Some("Kembalian Rp49.400"),
        ..FieldSpec::default()
    };
    let money_id = format!("{id}-cash");
    let search_id = format!("{id}-search");
    let pin_id = format!("{id}-pin");
    let heading_id = format!("{id}-h");
    let sla = SlaThresholds {
        warn_minutes: 8,
        critical_minutes: 12,
    };
    html! {
        section id=(id) class="sg-section surface-staff" data-theme=(theme) aria-labelledby=(heading_id) {
            h2 id=(heading_id) { (title) }
            p class="sg-lede" { "Permukaan operasional netral: navy sebagai aksi, border 1 px, angka besar untuk dibaca sekilas." }
            (block("Tombol", None, buttons_specimen(true)))
            (block("Chip status (label staf)", None, chips_specimen(Audience::Staff)))
            (block("Kasir: uang, pencarian, PIN", None, html! {
                div class="sg-grid" {
                    (text_field(&FieldSpec { id: &money_id, ..money }))
                    (text_field(&FieldSpec { id: &search_id, name: "code", label: "Pindai atau ketik kode tagihan", kind: FieldKind::Search, placeholder: Some("K7P-4Q2"), autocomplete: Some("off"), ..FieldSpec::default() }))
                    div class="stack" {
                        (text_field(&FieldSpec { id: &pin_id, name: "pin", label: copy::PIN_LABEL, kind: FieldKind::Pin, maxlength: Some(6), autocomplete: Some("off"), ..FieldSpec::default() }))
                        (pin_pad_for(&pin_id, copy::PIN_SUBMIT))
                    }
                }
            }))
            (block("Ketersediaan dan pilihan perangkat", None, html! {
                div class="sg-grid" {
                    div class="stack stack-sm" {
                        (availability_switch(&format!("{id}-av-1"), "Mie Goreng Pedas", true))
                        (availability_switch(&format!("{id}-av-2"), "Nasi Ayam Bakar", false))
                    }
                    div class="stack stack-sm" {
                        (switch_plain(&format!("{id}-sw-1"), "Bunyi tiket", true))
                        (switch_plain(&format!("{id}-sw-2"), "Pintasan satu tombol", false))
                    }
                }
            }))
            (block("Katalog kasir dan daftar admin", None, html! {
                div class="item-tile-grid" { @for item in &items { (menu_item_card(item, CardMode::StaffPicker)) } }
                div class="surface-card" { @for item in &items { (menu_item_card(item, CardMode::Admin)) } }
            }))
            (block("Tabel data", None, table_frame("Penjualan per jam [Contoh Simulasi]",
                html! { tr { th scope="col" { "Jam" } th scope="col" class="num" { "Pesanan" } th scope="col" class="num" { "Omzet" } } },
                html! {
                    @for (h, n, rp) in [("11.00", 8, 236_000), ("12.00", 21, 618_500), ("13.00", 14, 402_000)] {
                        tr { td { (h) } td class="num" { (n) } td class="num" { (crate::format::rupiah(rp)) } }
                    }
                })))
            (block("Antrean dapur", Some("Pita SLA berubah setelah 8 dan 12 menit, selalu dengan ikon dan teks; tidak ada nominal uang di tiket."), html! {
                div class="sg-board" {
                    (kitchen_ticket_with(&demo_ticket("A-031", OrderStatus::Queued, 2, Some("Meja 5"), Some("Tanpa sayur, alergi kacang")), NOW, &sla,
                        &KitchenTicketOptions { is_new: true, ..KitchenTicketOptions::default() }))
                    (kitchen_ticket(&demo_ticket("Q-029", OrderStatus::Preparing, 9, None, None), NOW, &sla))
                    (kitchen_ticket(&demo_ticket("A-027", OrderStatus::Queued, 13, Some("Meja 2"), None), NOW, &sla))
                    (kitchen_ticket(&demo_ticket("A-025", OrderStatus::Ready, 16, Some("Meja 8"), None), NOW, &sla))
                    (kitchen_ticket(&demo_ticket("A-024", OrderStatus::Voided, 18, Some("Meja 1"), None), NOW, &sla))
                }
            }))
            (block("Antrean dapur dengan menu Lainnya", Some("Satu aksi utama per tiket; Panggil Ulang dan Kembalikan ada di menu Lainnya, yang ditutup tombol Escape (10.2 S4)."), html! {
                div class="sg-board" {
                    (kitchen_ticket_overflow(&demo_ticket("Q-033", OrderStatus::Preparing, 5, None, None), NOW, &sla, &KitchenTicketOptions::default()))
                    (kitchen_ticket_overflow(&demo_ticket("A-034", OrderStatus::Ready, 14, Some("Meja 3"), None), NOW, &sla, &KitchenTicketOptions::default()))
                }
            }))
            (block("Pesan sistem dan status data", None, feedback_specimen("Pesanan baru yang lunas akan muncul otomatis di sini.")))
            (block("Formulir admin", Some("Pesan sukses setelah formulir tanpa JavaScript, pilihan, tanggal, dan berkas foto."), admin_fields_specimen(id)))
            (block("Memuat daftar", None, loading_skeleton(SkeletonKind::BillList)))
            (block("Dialog", None, dialog_specimen(id)))
            @if theme == "light" {
                (block("Dialog shell staf", Some("Preferensi Perangkat, Ganti PIN, kunci layar, dan sesi berakhir."), shell_dialogs_specimen()))
            }
        }
    }
}

fn tv_stage(theme: &str, label: &str) -> Markup {
    html! {
        // The theme sits on a wrapper, as on a real page (<html data-theme> around
        // <body class="surface-display">), so the 9.1 light-TV rules apply.
        div class="sg-tv-theme" data-theme=(theme) {
        div class="sg-tv-frame surface-display" role="img" aria-label=(label) {
            div class="sg-tv" {
                div class="sg-tv-head" {
                    div class="sg-tv-outlet" {
                        (monogram("Warung Contoh"))
                        span class="truncate" { "Warung Contoh" }
                        span class="sg-tv-demo" { "Contoh Simulasi" }
                    }
                    div class="sg-tv-status" {
                        span class="sg-tv-dot" {}
                        span { (copy::CONNECTED) }
                        span { (icon_with(Icon::SpeakerHigh, IconWeight::Regular, IconSize::Sm, None)) " Suara aktif" }
                        span class="sg-tv-clock" { "12.00" }
                    }
                }
                div class="sg-tv-main" {
                    div class="sg-tv-col sg-tv-panel" {
                        div class="sg-tv-colhead" { span { "Sedang Disiapkan" } span class="sg-tv-count" { "9 pesanan" } }
                        ol class="sg-tv-codes" {
                            @for c in ["A-012", "Q-013", "A-014", "A-015", "Q-016", "A-017", "A-018", "Q-019"] { li { (c) } }
                            li class="sg-tv-more" { "+1 lainnya" }
                        }
                    }
                    div class="sg-tv-col sg-tv-ready" {
                        div class="sg-tv-colhead" { span { "Siap Diambil" } span class="sg-tv-count" { "7 pesanan" } }
                        div {
                            div class="sg-tv-call" {
                                span class="sg-tv-call-code" { "A-011" }
                                span class="sg-tv-call-side" {
                                    span { "Dipanggil sekarang" }
                                    span { (icon_with(Icon::ForkKnife, IconWeight::Regular, IconSize::Sm, None)) " Makan di sini" }
                                }
                            }
                            ol class="sg-tv-codes" {
                                @for c in ["A-002", "Q-003", "A-004", "A-005", "Q-006", "A-007"] { li { (c) } }
                            }
                        }
                    }
                }
                div class="sg-tv-strip" {
                    span { (icon(Icon::QrCode, None)) b { "Pesan dari meja:" } " scan QR di meja." }
                    span { (icon(Icon::Receipt, None)) b { "Bayar tunai:" } " tunjukkan kode tagihan di kasir." }
                }
            }
        }
        }
    }
}

fn tv_section() -> Markup {
    html! {
        section id="tv" class="sg-section surface-display" data-theme="dark" aria-labelledby="tv-h" {
            h2 id="tv-h" { "Layar antrean TV 16:9" }
            p class="sg-lede" { "Tema gelap bawaan: kuning #FBBF24 hanya untuk panggilan aktif dengan teks #0F172A (10,69:1). Tanpa nama, item, atau nominal." }
            (block("Tema gelap", None, tv_stage("dark", "Pratinjau layar antrean, tema gelap")))
            (block("Tema terang (pilihan outlet)", Some("Kartu panggilan mendapat tepi 2 px #B45309; border halaman memakai #667085."), tv_stage("light", "Pratinjau layar antrean, tema terang")))
        }
    }
}

fn icons_section() -> Markup {
    html! {
        section id="ikon" class="sg-section surface-staff" data-theme="light" aria-labelledby="ikon-h" {
            h2 id="ikon-h" { "Ikon" }
            p class="sg-lede" { "Phosphor Icons 2.1.1 (MIT), SVG inline dengan currentColor; regular, fill, dan bold. Tidak pernah emoji." }
            div class="sg-icons" {
                @for i in Icon::ALL {
                    div class="sg-icon" {
                        span class="sg-icon-weights" {
                            (icon_with(*i, IconWeight::Regular, IconSize::Md, None))
                            (icon_with(*i, IconWeight::Fill, IconSize::Md, None))
                            (icon_with(*i, IconWeight::Bold, IconSize::Md, None))
                        }
                        span { (i.name()) }
                    }
                }
            }
        }
    }
}

/// The storefront section alone, on a page that loads exactly the customer CSS (fonts, tokens,
/// base, components; no ops.css) and `ui.js` (`/_ui/pelanggan` in demo mode).
pub fn styleguide_customer() -> Markup {
    let styles = [ui_url(STYLEGUIDE_CSS)];
    let meta = PageMeta::new("Sistem Desain Pelanggan \u{b7} Pesan Mandiri").with_styles(&styles);
    html! {
        (DOCTYPE)
        html lang="id" data-theme="light" {
            (head(&meta, Surface::Customer, &["ui.js"]))
            body class="surface-customer sg-body" {
                a class="skip-link" href="#main" { (copy::SKIP_TO_CONTENT) }
                header class="sg-top" {
                    div class="sg-brand" {
                        (logo_mark(None))
                        div {
                            h1 { "Sistem Desain Pesan Mandiri: Pelanggan" }
                            p class="sg-note" { (copy::DEMO_LABEL) " Halaman ini memuat CSS dan JS yang sama dengan halaman pelanggan." }
                        }
                    }
                }
                main id="main" tabindex="-1" { (customer_section()) }
                (tail(&meta, true))
            }
        }
    }
}

/// The styleguide page (`/_ui` in demo mode): foundations, then every component and state in
/// the storefront, light staff, dark staff and TV themes, then the icon set.
pub fn styleguide() -> Markup {
    let styles = [ui_url(STYLEGUIDE_CSS)];
    let meta = PageMeta::new("Sistem Desain \u{b7} Pesan Mandiri").with_styles(&styles);
    html! {
        (DOCTYPE)
        html lang="id" data-theme="light" {
            (head(&meta, Surface::Staff, &["ui.js", "staff-shell.js"]))
            body class="surface-staff sg-body" {
                a class="skip-link" href="#main" { (copy::SKIP_TO_CONTENT) }
                header class="sg-top" {
                    div class="sg-brand" {
                        (logo_mark(None))
                        div {
                            h1 { "Sistem Desain Pesan Mandiri" }
                            p class="sg-note" { (copy::DEMO_LABEL) " Semua data di halaman ini adalah contoh." }
                        }
                    }
                    nav class="sg-toc" aria-label="Bagian sistem desain" {
                        a href="#fondasi" { "Fondasi" }
                        a href="#pelanggan" { "Pelanggan" }
                        a href="#staf-terang" { "Staf terang" }
                        a href="#staf-gelap" { "Staf gelap" }
                        a href="#tv" { "TV" }
                        a href="#ikon" { "Ikon" }
                    }
                }
                main id="main" tabindex="-1" {
                    (foundations())
                    (customer_section())
                    (staff_section("staf-terang", "light", "Staf, tema terang (kasir dan admin)"))
                    (staff_section("staf-gelap", "dark", "Staf, tema gelap (dapur)"))
                    (tv_section())
                    (icons_section())
                }
                (tail(&meta, true))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styleguide_renders_every_theme_without_inline_style_or_script() {
        let html = styleguide().into_string();
        for marker in [
            r#"id="fondasi""#,
            r#"class="sg-section surface-customer" data-theme="light""#,
            r#"id="staf-terang" class="sg-section surface-staff" data-theme="light""#,
            r#"id="staf-gelap" class="sg-section surface-staff" data-theme="dark""#,
            r#"id="tv" class="sg-section surface-display" data-theme="dark""#,
            "item-card is-soldout",
            "ticket sla-warn",
            "ticket sla-crit",
            "BATAL / VOID: STOP MASAK",
            "Kembalikan ke Disiapkan",
            "Kedaluwarsa",
            "data-flash",
            r#"id="pm-prefs""#,
            r#"id="pm-pin""#,
            "data-locked",
            r#"type="date""#,
            r#"type="file""#,
            r#"class="select""#,
            "Outlet tutup atau pesanan dijeda: menu hanya untuk dilihat.",
            "Biaya tambahan QRIS",
            "is-warning",
            "is-expired",
            "qr-figure",
            "pinpad",
            r#"role="switch""#,
            "sg-tv-call",
            "[Contoh Simulasi]",
        ] {
            assert!(html.contains(marker), "missing {marker}");
        }
        assert!(!html.contains(crate::STYLE_ATTR), "no inline styles (CSP)");
        assert!(
            !html.contains('\u{2014}') && !html.contains('\u{2013}'),
            "no em or en dash"
        );
        // the only scripts are external ES modules
        for (i, _) in html.match_indices("<script") {
            let tag = &html[i..i + html[i..].find('>').unwrap()];
            assert!(
                tag.contains(r#"type="module""#) && tag.contains("src="),
                "{tag}"
            );
        }
        let path = std::env::var("PM_STYLEGUIDE_OUT").unwrap_or_default();
        if !path.is_empty() {
            std::fs::write(path, &html).unwrap();
        }
    }

    #[test]
    fn customer_styleguide_loads_only_the_customer_set() {
        let html = styleguide_customer().into_string();
        assert!(html.contains(r#"<body class="surface-customer sg-body">"#));
        for css in [
            "css/fonts.css",
            "css/tokens.css",
            "css/base.css",
            "css/components.css",
        ] {
            assert!(html.contains(css), "{css}");
        }
        for staff_only in [
            "ops.css",
            "ops.js",
            "staff-shell.js",
            "announcer.js",
            "btn-success",
            "btn-info",
            "count-badge",
        ] {
            assert!(
                !html.contains(staff_only),
                "{staff_only} on the customer page"
            );
        }
        assert!(html.contains("item-card is-soldout") && html.contains("Habis hari ini"));
        assert!(!html.contains(crate::STYLE_ATTR));
    }

    /// NEW-U2-01 (02 C6, 9.3, OA-08 d): the customer set alone styles the C6 switch. The
    /// customer styleguide renders switch_plain (a native checkbox with role="switch", off and
    /// on) without state words, and components.css, which every customer page loads, holds its
    /// track, knob, checked state and forced-colors rule; the state words stay in ops.css.
    #[test]
    fn customer_styleguide_renders_a_switch_the_customer_css_styles() {
        let html = styleguide_customer().into_string();
        let off = r#"<label class="switch" for="sg-wake-off-switch"><input class="switch-input" id="sg-wake-off-switch" type="checkbox" role="switch" name="sg-wake-off" value="1">"#;
        assert!(html.contains(off), "{html}");
        let on = r#"id="sg-wake-on-switch" type="checkbox" role="switch" name="sg-wake-on" value="1" checked>"#;
        assert!(html.contains(on));
        assert!(
            !html.contains("switch-state"),
            "no state words, so none can show twice"
        );
        let file = |path: &str| {
            let bytes = crate::assets::UiAssets::get(path).expect("embedded").data;
            String::from_utf8(bytes.into_owned()).expect("UTF-8")
        };
        let components = file(crate::assets::COMPONENTS_CSS);
        for rule in [
            ".switch {\n  display: inline-flex;",
            ".switch-input {\n  appearance: none;",
            ".switch-input::before {\n  content: \"\";",
            ".switch-input:checked {\n  color: var(--color-semantic-success);",
            ".switch-input:checked::before {\n  transform: translateX(20px);",
            "  .switch-input:checked::before {\n    forced-color-adjust: none;\n    color: Highlight;",
        ] {
            assert!(components.contains(rule), "components.css lacks {rule}");
        }
        let ops = file(crate::assets::OPS_CSS);
        assert!(ops.contains(".switch-state-on {") && ops.contains(".switch-row {"));
        assert!(
            !ops.contains(".switch-input::before"),
            "one knob, in components.css"
        );
    }
}
