# Pesan Mandiri

**Sistem kasir (POS) dan pemesanan mandiri lewat QR meja untuk UMKM, kantin, kedai, dan warung makan.**

Pelanggan cukup memindai kode QR di meja memakai kamera HP (tanpa pasang aplikasi dan tanpa buat akun), memilih menu dan level/opsi, lalu membayar langsung via **QRIS** (otomatis lunas) atau **Tunai** (muncul kode tagihan untuk dipindai di kasir tanpa kasir perlu mengetik ulang pesanan). Pesanan yang sudah dibayar langsung masuk ke **papan antrean dapur** dan otomatis berbunyi serta tampil di **layar monitor TV antrean**.

[![Gratis untuk UMKM: Apache-2.0](https://img.shields.io/badge/Lisensi-Gratis%20untuk%20UMKM%20(Apache--2.0)-blue?style=flat-square)](LICENSE)
[![Siap Pakai: Windows, macOS, Linux](https://img.shields.io/badge/Platform-Windows%20%7C%20macOS%20%7C%20Linux-2e7d32?style=flat-square)](#cara-pasang-di-outlet-tanpa-coding)
[![Pembayaran: QRIS & Tunai](https://img.shields.io/badge/Pembayaran-QRIS%20%26%20Tunai-ef6c00?style=flat-square)](#cara-kerja-di-outlet)
[![Tanpa Biaya Langganan Cloud](https://img.shields.io/badge/Biaya%20Server-Tanpa%20Langganan%20Cloud-00695c?style=flat-square)](#keunggulan-untuk-usaha-anda)
[![Keamanan & Privasi UU PDP](https://img.shields.io/badge/Keamanan-Privasi%20UU%20PDP-37474f?style=flat-square)](SECURITY.md)
[![Simulasi Live Web](https://img.shields.io/badge/Coba%20Demo%20Live-websitepos--id.web.app-c2410c?style=flat-square)](https://websitepos-id.web.app/)

> [!TIP]
> **Ingin langsung mencoba tanpa unduh?** Buka simulasi interaktif **Pesan Mandiri v0.1.1** di [**https://websitepos-id.web.app/**](https://websitepos-id.web.app/) (seluruh tampilan Pelanggan QR, Kasir, Antrean Dapur, Admin, dan Monitor TV bersuara disinkronkan langsung dari aset `crates/`).

## Tampilan Aplikasi

| 1. Web Pelanggan di HP (Scan QR Meja) | 2. Layar Kasir (Tagihan Tunai & Bungkus) |
|---|---|
| <img src="docs/screenshots/01-web-pelanggan.jpg" alt="Tampilan Web Pelanggan Pesan Mandiri di HP untuk Meja 5" width="260"> | <img src="docs/screenshots/02-layar-kasir.jpg" alt="Tampilan Layar Kasir Pesan Mandiri memproses kode tagihan tunai" width="520"> |

| 3. Papan Antrean Dapur (Tablet) | 4. Monitor Antrean TV (Bunyi & Suara) |
|---|---|
| <img src="docs/screenshots/03-antrean-dapur.jpg" alt="Tampilan Papan Antrean Dapur Pesan Mandiri pada tablet" width="440"> | <img src="docs/screenshots/04-monitor-tv.jpg" alt="Tampilan Monitor Antrean TV Pesan Mandiri memanggil nomor antrean" width="440"> |

## Cara Kerja di Outlet

```mermaid
flowchart LR
    A["1. Pelanggan Scan QR Meja"] --> B{"Pilih Pembayaran"}
    B -- "QRIS" --> C["Lunas Otomatis"]
    B -- "Tunai" --> D["Scan Kode di Kasir"]
    C --> E["Masuk Layar Dapur"]
    D --> E
    E --> F["Dipanggil di Monitor TV"]
```

### 3 Permukaan Utama dalam Satu Aplikasi

1. **Web Pelanggan (HP Pembeli)**:
   - Memindai QR di meja langsung membuka halaman menu dengan nomor meja terisi otomatis (contoh: **Meja 5**).
   - Mendukung pilihan menu lengkap (level pedas, ukuran, topping/tambahan, dan catatan) serta penanda otomatis menu habis.
   - Pembayaran **QRIS** (terhubung Midtrans, tanpa biaya tambahan di sisi pembeli) otomatis lunas dan memunculkan nomor antrean; pembayaran **Tunai** memunculkan kode tagihan & QR agar kasir tinggal memindai dan menerima uang tanpa mengetik ulang pesanan.
   - Pelanggan dapat memantau status pesanan langsung dari HP hingga berbunyi saat siap diambil, serta menyimpan struk digital.
2. **Web Kasir, Dapur, & Admin**:
   - **Kasir (`/staff/kasir`)**: melayani pembayaran tunai dari kode tagihan HP (pakai scanner QR USB, kamera, atau ketik 6 karakter) dan melayani **Pesanan Bungkus (*take away*)** di konter, lengkap dengan tombol nominal cepat, hitung kembalian otomatis, dan cetak struk termal 58/80 mm.
   - **Dapur (`/staff/antrean`)**: tiket pesanan baru otomatis masuk dan berbunyi; staf dapur cukup menekan **Mulai Siapkan**, **Tandai Siap** (dengan jendela **Urungkan** 5 detik bila salah tekan), dan **Tandai Diambil**, serta bisa langsung menandai menu **Habis** agar hilang dari HP pembeli secara realtime.
   - **Admin Pemilik/Manajer (`/staff/menu`, `/staff/meja`, `/staff/laporan`, `/staff/pengaturan`)**: tambah/edit/hapus menu & foto, ubah harga langsung, cetak kartu QR meja, pantau laporan penjualan harian (total omzet, tunai per kasir, daftar void/refund), serta unduh laporan CSV siap buka di Excel.
3. **Layar Monitor Antrean TV (`/tv/{slug}`)**:
   - Menampilkan daftar antrean **Sedang Disiapkan** dan **Siap Diambil** secara otomatis.
   - Saat pesanan siap, layar memunculkan nomor antrean besar beserta bunyi bel dan pengumuman suara Bahasa Indonesia (*"Nomor antrean A satu, pesanan siap diambil."*).

## Keunggulan untuk Usaha Anda

| Kebutuhan Pemilik Usaha | Solusi di Pesan Mandiri |
|---|---|
| **Tanpa biaya langganan bulanan** | Cukup dijalankan di laptop atau mini-PC kasir Anda sendiri; tidak terikat biaya sewa aplikasi per bulan |
| **Ringan & mudah dipasang** | Hanya **1 file program** dengan database lokal tersimpan di komputer Anda, tanpa instalasi rumit |
| **Mengurangi antrean & salah catat** | Pembeli memilih menu sendiri dari meja; kasir tidak perlu menginput ulang item untuk pembayaran tunai |
| **Data penjualan tetap milik Anda** | Seluruh data transaksi tersimpan di komputer outlet Anda, bisa di-backup otomatis setiap hari dan diekspor ke Excel (CSV) |
| **Aman dari manipulasi & ramah privasi** | Akses dibedakan per peran (Pemilik, Manajer, Kasir, Dapur), pembatalan transaksi lunas wajib PIN Pemilik, riwayat audit tidak bisa dihapus, dan data nama panggilan pembeli terhapus otomatis setelah 30 hari |
| **Cepat di HP pelanggan** | Tampilan ringan dan ramah jaringan seluler lambat, tanpa iklan dan tanpa paksaan unduh aplikasi |

## Kebutuhan Perangkat di Outlet

| Perangkat | Rekomendasi Minimum | Fungsi |
|---|---|---|
| **Komputer Kasir / Server Utama** | Laptop atau mini-PC (Windows, macOS, atau Linux) | Menjalankan program `pesan-mandiri` sekaligus layar Kasir |
| **Jaringan Wi-Fi Lokal** | Router Wi-Fi standar outlet | Menghubungkan komputer kasir, tablet dapur, dan monitor TV |
| **Layar Dapur** | 1 tablet Android/iPad atau HP layar besar | Membuka papan antrean dapur dan status menu habis |
| **Monitor Antrean TV** | 1 TV 32-43 inci + kabel HDMI (atau mini-PC / laptop bekas) | Menampilkan nomor antrean dan memutar suara panggilan |
| **Printer Struk (opsional)** | Printer termal 58 mm atau 80 mm | Mencetak struk transaksi dari kasir |
| **Scanner QR USB (opsional)** | Scanner barcode/QR 2D USB standar | Mempercepat pemindaian kode tagihan tunai di kasir |

## Daftar Isi

- [Tampilan Aplikasi](#tampilan-aplikasi)
- [Cara Kerja di Outlet](#cara-kerja-di-outlet)
- [Keunggulan untuk Usaha Anda](#keunggulan-untuk-usaha-anda)
- [Kebutuhan Perangkat di Outlet](#kebutuhan-perangkat-di-outlet)
- [Cara Pasang di Outlet (Tanpa Coding)](#cara-pasang-di-outlet-tanpa-coding)
- [Panduan Harian Staf (SOP Singkat)](#panduan-harian-staf-sop-singkat)
- [Menyiapkan Layar TV Antrean](#menyiapkan-layar-tv-antrean)
- [Keamanan & Privasi Data Usaha](#keamanan--privasi-data-usaha)
- [Panduan Lanjutan & Referensi Teknis (Untuk Tim IT)](#panduan-lanjutan--referensi-teknis-untuk-tim-it)
- [Lisensi](#lisensi)

## Cara Pasang di Outlet (Tanpa Coding)

Panduan langkah demi langkah lengkap untuk pemilik usaha tersedia di [`docs/ops/panduan-mulai-umkm.md`](docs/ops/panduan-mulai-umkm.md). Ringkasannya:

### 1. Coba Simulasi Demo (Online di Browser atau Offline di Komputer Anda)

- **Langsung di Browser (tanpa instalasi):** buka [**https://websitepos-id.web.app/**](https://websitepos-id.web.app/) untuk mencoba simulasi lengkap **Kantin Demo** (Pelanggan QR Meja 1 sampai 10, Bungkus, Kasir, Antrean Dapur, Admin Menu/Meja/Laporan CSV, dan Monitor TV bersuara).
- **Offline di Komputer Anda (5 Menit):**

1. Unduh paket siap pakai sesuai komputer Anda (**Windows**, **macOS**, atau **Linux**) dari halaman **Releases**, lalu ekstrak foldernya.
2. Jalankan program dalam mode demo untuk mencoba langsung semua layar (sudah terisi **Kantin Demo**, 12 menu, dan Meja 1 sampai 10):

```sh
# macOS / Linux
POS_ENV=development POS_DEMO=true ./pesan-mandiri serve
```

```powershell
# Windows (PowerShell)
$env:POS_ENV="development"; $env:POS_DEMO="true"; .\pesan-mandiri.exe serve
```

3. Buka browser Chrome di komputer Anda dan coba seluruh peran demo berikut:

| Halaman | Alamat di Browser | Akun Demo |
|---|---|---|
| **Kasir** (Tagihan Tunai & Bungkus) | `http://localhost:8080/staff/login` -> `/staff/kasir` | Kode `KASIR`, PIN `222222` |
| **Antrean Dapur** | `http://localhost:8080/staff/antrean` | Kode `DAPUR`, PIN `333333` |
| **Admin** (Menu, Meja QR, Laporan, Pengaturan) | `http://localhost:8080/staff/menu` | Kode `PEMILIK`, PIN `111111` |
| **Layar Monitor TV** | `http://localhost:8080/tv/demo` | Tanpa login (klik **Aktifkan Suara**) |
| **Web Pelanggan (Scan QR Meja)** | Buka `/staff/meja` lalu klik tautan QR **Meja 1-10** | Tanpa login |

> [!TIP]
> Ingin mencoba langsung memindai QR dari HP sungguhan di Wi-Fi yang sama? Lihat panduan praktis di [`docs/ops/panduan-real-world-testing.md`](docs/ops/panduan-real-world-testing.md).

### 2. Siapkan Outlet Sungguhan

Saat sudah siap dipakai untuk usaha Anda (bukan data demo):

1. Buat profil usaha dan akun **Pemilik** pertama kali:
   ```sh
   ./pesan-mandiri init \
     --outlet-name "Nama Usaha Anda" \
     --outlet-slug nama-usaha \
     --owner-name "Nama Pemilik" \
     --owner-code PEMILIK
   ```
2. Masuk sebagai `PEMILIK`, isi daftar **Menu & Harga**, buat daftar **Meja**, cetak **Kartu QR Meja** dari halaman **Meja & QR**, lalu tambahkan akun staf Kasir dan Dapur di **Pengaturan**.
3. Jika ingin mengaktifkan pembayaran **QRIS otomatis** lewat Midtrans, ikuti panduan [`docs/ops/panduan-midtrans-sandbox.md`](docs/ops/panduan-midtrans-sandbox.md).

> [!WARNING]
> Akun demo (`PEMILIK/111111`, `KASIR/222222`, `DAPUR/333333`) hanya aktif di mode simulasi. Pada mode outlet sungguhan, tidak ada akun bawaan selain yang Anda buat sendiri lewat `pesan-mandiri init`.

## Panduan Harian Staf (SOP Singkat)

### Kasir

- **Masuk.** Buka `/staff/login`, isi **Kode staf** dan **PIN**, tekan **Masuk**. Layar langsung menampilkan tab **Tagihan Tunai**.
- **Terima pembayaran tunai dari kode tagihan HP:**
  1. Pembeli menunjukkan kode tagihan di HP (contoh `K7P-4Q2`, disertai QR).
  2. Pindai dengan scanner USB / kamera, atau ketik 6 karakter kode di kolom pencarian.
  3. Cocokkan daftar pesanan. Jika ada menu yang baru habis, centang konfirmasinya.
  4. Isi **Uang diterima** atau ketuk tombol nominal cepat. Layar menghitung kembalian secara otomatis.
  5. Tekan **Konfirmasi Tunai**. Pesanan langsung masuk ke dapur dan nomor antrean muncul. Tekan **Cetak Struk** bila diperlukan.
- **Layani pesanan bungkus di konter:** buka tab **Pesanan Bungkus**, pilih menu, lalu selesaikan lewat **Tunai** atau **QRIS**.
- **Keamanan layar:** kasir otomatis terkunci setelah 15 menit tidak digunakan; cukup buka kembali dengan PIN.

### Dapur

- **Masuk.** Login akun dapur untuk membuka **Antrean Dapur**. Ketuk layar sekali agar bunyi tiket aktif.
- **Alur tiket:** tekan **Mulai Siapkan** -> **Tandai Siap** -> **Tandai Diambil**. Jika salah tekan, klik **Urungkan** dalam 5 detik. Gunakan **Panggil Ulang** untuk memanggil kembali nomor antrean di TV.
- **Menu habis:** tekan **Atur Ketersediaan** dan ubah status menu/pilihan menjadi **Habis**. Menu otomatis langsung tidak bisa dipesan di HP pelanggan.
- **Tiket dibatalkan:** jika muncul label `BATAL / VOID: STOP MASAK`, hentikan pembuatan pesanan lalu tekan **Hapus dari Layar**.

### Pemilik / Manajer

- **Buka outlet:** nyalakan TV dan tekan **Tes Suara di TV** di halaman **Pengaturan** untuk memastikan audio berjalan. Gunakan **Jeda Sampai Dibuka Lagi** jika dapur sedang penuh (kasir konter tetap bisa melayani).
- **Pembatalan pesanan lunas (void):** buka **Laporan**, pilih pesanan, tekan **Batalkan Pesanan**, tulis alasan, pilih cara pengembalian dana, dan masukkan PIN Pemilik.
- **Tutup hari:** buka **Laporan** hari ini, cocokkan bagian **Tunai per kasir** dengan uang di laci, pastikan daftar **Perlu Pengembalian Uang** kosong, lalu klik **Unduh CSV** untuk pembukuan di Excel.
- **Jika tablet kasir hilang / PIN bocor:** buka **Pengaturan** bagian Keamanan, tekan **Keluarkan Semua Perangkat** (wajib PIN Pemilik), lalu ikuti [`docs/ops/insiden-data.md`](docs/ops/insiden-data.md).

## Menyiapkan Layar TV Antrean

Buka alamat `/tv/<slug-usaha>` (contoh `/tv/demo` pada simulasi) di Google Chrome layar penuh (*mode kiosk*) agar suara otomatis aktif begitu perangkat dinyalakan:

- **Windows:**
  ```text
  "C:\Program Files\Google\Chrome\Application\chrome.exe" --kiosk "https://pesan.example.com/tv/warung-nusantara" --autoplay-policy=no-user-gesture-required --user-data-dir="C:\PesanMandiriTV" --no-first-run --noerrdialogs
  ```
- **macOS:**
  ```sh
  open -na "Google Chrome" --args --kiosk "https://pesan.example.com/tv/warung-nusantara" --autoplay-policy=no-user-gesture-required --user-data-dir="$HOME/PesanMandiriTV" --no-first-run
  ```
- **Linux (mini-PC):** gunakan opsi `--kiosk` dan `--autoplay-policy=no-user-gesture-required` yang sama pada autostart desktop.
- **Pintasan keyboard di TV:** `M` (bisukan/nyalakan suara), `F` (layar penuh), `S` (panel tes suara & cek sudut layar), `Escape` (tutup panel).
- **Jika pinggir layar TV terpotong:** aktifkan mode "Just Scan" / "Screen Fit" / "Pas Layar" di remote TV, atau atur **Margin aman layar** di **Pengaturan** bagian Layar antrean.

## Keamanan & Privasi Data Usaha

- **Privasi pembeli terjaga:** Pesan Mandiri tidak meminta akun, nomor HP, email, atau lokasi pembeli, serta tidak memasang skrip pelacak pihak ketiga. Nama panggilan pembeli (opsional) tidak pernah tampil di layar TV, struk, maupun file CSV, dan otomatis dihapus setelah 30 hari.
- **Keamanan transaksi & audit:** setiap perubahan harga, pembatalan pesanan, dan aktivitas sensitif tercatat dalam log audit permanen yang dapat diverifikasi keutuhannya lewat `pesan-mandiri audit verify`.
- **Dokumen keamanan:** rincian kebijakan keamanan dan checklist siap-pakai ada di [`SECURITY.md`](SECURITY.md); langkah penanganan insiden data pribadi (UU PDP) ada di [`docs/ops/insiden-data.md`](docs/ops/insiden-data.md).

## Panduan Lanjutan & Referensi Teknis (Untuk Tim IT)

Bagian di bawah ditujukan bagi tim IT, teknisi jaringan, atau pengelola server yang ingin memasang dengan HTTPS domain sendiri (Caddy), mengonfigurasi variabel lingkungan, atau membangun program dari kode sumber.

<details>
<summary><b>Buka Panduan Teknis (Build dari Sumber, Konfigurasi `.env`, HTTPS Caddy, CLI, & Pengujian)</b></summary>

### Prasyarat Build dari Sumber

| Kebutuhan | Keterangan |
|---|---|
| Rust (`1.100.0`) via [rustup](https://rustup.rs) | Dikunci oleh [`rust-toolchain.toml`](rust-toolchain.toml) beserta `rustfmt` dan `clippy`. |
| Compiler C | SQLite dikompilasi tertanam di dalam biner (macOS: Xcode Command Line Tools; Debian/Ubuntu: `build-essential`). |
| Node.js 20+ (opsional) | Hanya untuk menjalankan unit test JS dan suite Playwright E2E. |
| `sqlite3` (opsional) | Untuk inspeksi atau pemulihan salinan backup database. |

### Menjalankan & Membangun dari Kode Sumber

```sh
# Jalankan mode demo di laptop
POS_ENV=development POS_DEMO=true cargo run -p pos-server --locked

# Jalankan mode demo agar bisa dibuka HP di Wi-Fi yang sama (ganti IP sesuai laptop Anda)
POS_ENV=development POS_DEMO=true POS_BIND=0.0.0.0:8080 \
  POS_PUBLIC_BASE_URL=http://192.168.1.10:8080 cargo run -p pos-server --locked

# Bangun biner rilis produksi (target/release/pesan-mandiri)
cargo build --release -p pos-server --locked
```

### Konfigurasi Variabel Lingkungan

Template lengkap seluruh 22 variabel konfigurasi ada di [`.env.example`](.env.example). Pada mode produksi (`POS_ENV=production`), wajib mengatur:
- `POS_PUBLIC_BASE_URL` (harus `https://...`, tanpa garis miring di akhir)
- `POS_PIN_PEPPER` (acak minimal 32 byte, buat dengan `openssl rand -base64 32`)
- `POS_DATA_LOCATION` (lokasi fisik server, tampil di halaman `/privasi`)
- `POS_COOKIE_SECURE=true`, `POS_DEMO=false`
- `POS_BACKUP_DIR` (disarankan: backup otomatis harian `pos-YYYYMMDD.db`, simpan 7 hari terakhir)
- Jika memakai QRIS Midtrans: `POS_PAYMENT_MODE=midtrans`, `MIDTRANS_SERVER_KEY`, `MIDTRANS_IS_PRODUCTION=true`, `MIDTRANS_QRIS_ACQUIRER=gopay` (atau `"airpay shopee"`).

### Produksi dengan Reverse Proxy HTTPS (Caddy)

Contoh `Caddyfile` di depan `pesan-mandiri` (`POS_BIND=127.0.0.1:8080`, `POS_TRUSTED_PROXIES=127.0.0.1/32,::1/128`):

```caddyfile
pesan.example.com {
    reverse_proxy 127.0.0.1:8080 {
        flush_interval -1
    }
}
```

`flush_interval -1` memastikan pembaruan realtime (SSE) ke HP pembeli, dapur, kasir, dan TV langsung terkirim tanpa tertahan buffer proxy.

### Perintah CLI `pesan-mandiri`

| Perintah | Fungsi |
|---|---|
| `pesan-mandiri serve` | Menjalankan server web dan job latar (default) |
| `pesan-mandiri init --outlet-name ... --outlet-slug ... --owner-name ... --owner-code ...` | Membuat database produksi, outlet pertama, dan akun Pemilik |
| `pesan-mandiri staff reset-pin --owner --code <KODE> [--outlet <slug>]` | Mengatur ulang PIN pemilik dan memutus seluruh sesi aktifnya |
| `pesan-mandiri audit verify` | Memeriksa keutuhan rantai hash log audit (`OK <n> rows`) |

### Pengujian Otomatis

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
node --test crates/*/tests-js/*.test.mjs crates/pos-web-display/tests/js/*.test.mjs
tests/security/run.sh target/release/pesan-mandiri
```

Suite E2E browser (Playwright + axe-core WCAG 2.2 AA) tersedia di [`tests/e2e/`](tests/e2e/README.md) (`cd tests/e2e && PM_PORT=18710 npm test`).

### Struktur Proyek & Dokumen Lengkap

| Folder / Dokumen | Isi |
|---|---|
| `crates/pos-core`, `pos-ui`, `pos-web-*`, `pos-server` | 7 crate Rust penyusun biner tunggal `pesan-mandiri` |
| [`docs/ops/panduan-mulai-umkm.md`](docs/ops/panduan-mulai-umkm.md) | Panduan pemasangan & operasional awal untuk pemilik UMKM |
| [`docs/ops/panduan-real-world-testing.md`](docs/ops/panduan-real-world-testing.md) | Panduan uji perangkat fisik (HP, kasir, dapur, TV, printer) |
| [`docs/ops/panduan-midtrans-sandbox.md`](docs/ops/panduan-midtrans-sandbox.md) | Panduan aktivasi & uji pembayaran QRIS Midtrans |
| [`docs/ops/insiden-data.md`](docs/ops/insiden-data.md) | Prosedur respons insiden data pribadi (UU PDP) |
| [`CHANGELOG.md`](CHANGELOG.md) | Catatan versi dan pembaruan aplikasi |

</details>

## Lisensi

**Pesan Mandiri** dirilis di bawah lisensi **Apache-2.0** (lihat [`LICENSE`](LICENSE)). Aplikasi ini **gratis digunakan dan dijalankan untuk UMKM, kantin, kedai, warung makan, maupun keperluan komersial**. Daftar atribusi aset font dan ikon pihak ketiga tersedia di [`crates/pos-ui/assets/LICENSES.md`](crates/pos-ui/assets/LICENSES.md).
