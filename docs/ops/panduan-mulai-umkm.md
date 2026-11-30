# Panduan Pemasangan & Operasional Awal untuk UMKM / Kantin

Panduan ini disusun khusus untuk **pemilik usaha, pengelola kantin, atau operator kasir** agar bisa langsung memasang dan menjalankan **Pesan Mandiri** tanpa perlu memahami pemrograman.

---

## 1. Perangkat yang Perlu Disiapkan

1. **1 Komputer Utama (Kasir / Server)**: laptop atau mini-PC (Windows, macOS, atau Linux) yang terhubung ke Wi-Fi outlet.
2. **1 Tablet / HP Dapur**: perangkat apa pun dengan browser Chrome untuk melihat tiket pesanan masuk.
3. **1 TV Antrean (disarankan)**: TV HDMI yang dihubungkan ke mini-PC atau laptop untuk menampilkan panggilan nomor antrean beserta suara.
4. **Opsional**: printer struk termal 58 mm / 80 mm dan scanner QR USB 2D di meja kasir.

---

## 2. Langkah 1: Coba Mode Simulasi Dulu (5 Menit)

Sebelum memasukkan menu usaha Anda sendiri, coba alur lengkapnya memakai data simulasi bawaan (**Kantin Demo**):

1. Unduh paket biner sesuai sistem operasi komputer Anda dari halaman **Releases** (`Windows`, `macOS`, atau `Linux`), lalu ekstrak.
2. Buka Terminal / PowerShell di dalam folder hasil ekstrak, lalu jalankan:
   - **macOS / Linux:**
     ```sh
     POS_ENV=development POS_DEMO=true ./pesan-mandiri serve
     ```
   - **Windows (PowerShell):**
     ```powershell
     $env:POS_ENV="development"; $env:POS_DEMO="true"; .\pesan-mandiri.exe serve
     ```
3. Buka Chrome di komputer tersebut dan akses:
   - **Kasir**: `http://localhost:8080/staff/login` (Kode: `KASIR`, PIN: `222222`)
   - **Dapur**: `http://localhost:8080/staff/login` (Kode: `DAPUR`, PIN: `333333`)
   - **Pemilik/Admin**: `http://localhost:8080/staff/login` (Kode: `PEMILIK`, PIN: `111111`)
   - **Monitor TV**: `http://localhost:8080/tv/demo` (klik **Aktifkan Suara**)

---

## 3. Langkah 2: Siapkan Outlet Anda Sendiri

Jika simulasi sudah sesuai dengan alur warung/kantin Anda, siapkan database bersih untuk outlet sungguhan:

1. Hentikan mode demo (`Ctrl+C`), lalu hapus folder `data/` demo jika sebelumnya sudah sempat berjalan.
2. Buat akun **Pemilik** pertama dan nama usaha Anda (gunakan PIN 6 angka yang tidak mudah ditebak, hindari `111111` atau `123456`):
   ```sh
   ./pesan-mandiri init \
     --outlet-name "Warung Makan Sejahtera" \
     --outlet-slug warung-sejahtera \
     --owner-name "Pemilik" \
     --owner-code PEMILIK
   ```
3. Jalankan server dan masuk di `/staff/login` menggunakan akun `PEMILIK` yang baru dibuat.

---

## 4. Langkah 3: Isi Menu, Buat QR Meja, & Tambah Staf

Setelah masuk sebagai `PEMILIK`, lengkapi 4 hal berikut secara berurutan:

1. **Menu & Harga (`/staff/menu`)**:
   - Buat kategori (misalnya *Makanan*, *Camilan*, *Minuman*).
   - Tambahkan setiap menu, harga, foto (opsional), dan grup pilihan seperti *Level Pedas* atau *Es/Hangat*.
2. **Meja & Kartu QR (`/staff/meja`)**:
   - Tambahkan nomor meja (misalnya `Meja 1` sampai `Meja 15`).
   - Klik **Cetak Kartu QR**, cetak di kertas tebal atau akrilik meja, lalu letakkan di masing-masing meja.
   - Jika QR meja rusak atau perlu diganti, klik **Buat Ulang QR** agar kode lama langsung tidak berlaku.
3. **Akun Kasir & Dapur (`/staff/pengaturan`)**:
   - Buat akun terpisah untuk tiap kasir (agar laporan **Tunai per kasir** tercatat akurat per orang) dan akun untuk layar dapur.
4. **Pengaturan Outlet & Suara TV (`/staff/pengaturan`)**:
   - Isi jam buka, kontak privasi outlet (misalnya nomor WhatsApp kasir/admin), dan tekan **Tes Suara di TV** untuk memastikan monitor antrean berbunyi jelas.

---

## 5. Langkah 4: Aktifkan Pembayaran QRIS (Opsional)

- Tanpa QRIS, seluruh sistem sudah langsung berjalan 100% untuk **pembayaran tunai** (pelanggan pesan dari QR meja -> muncul kode tagihan -> bayar di kasir tanpa input ulang menu).
- Untuk mengaktifkan **QRIS otomatis lunas** melalui **Midtrans**, ikuti panduan langkah demi langkah di [`panduan-midtrans-sandbox.md`](panduan-midtrans-sandbox.md).

---

## 6. Kebiasaan Operasional Harian

- **Saat buka toko**: nyalakan komputer kasir, tablet dapur (ketuk layar sekali untuk mengaktifkan bunyi), dan monitor TV.
- **Saat menu habis di tengah hari**: staf dapur cukup klik **Atur Ketersediaan** dan tandai **Habis**; menu langsung terkunci di HP pelanggan.
- **Saat tutup toko**: buka menu **Laporan**, cocokkan **Tunai per kasir** dengan uang di laci, lalu tekan **Unduh CSV** untuk arsip pembukuan harian.
- **Backup otomatis**: pastikan variabel `POS_BACKUP_DIR` diarahkan ke folder cadangan (atau flashdisk/drive terpisah) agar database otomatis tersalin setiap pukul 03.00 dan menyimpan 7 hari terakhir.
