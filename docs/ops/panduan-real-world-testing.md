# Panduan Uji Perangkat Fisik di Outlet (Real-World Testing)

Gunakan panduan ini untuk menguji **Pesan Mandiri** secara langsung pada perangkat nyata (HP pembeli, tablet/laptop kasir & dapur, TV monitor, dan printer termal) sebelum mulai melayani pelanggan sungguhan.

## 1. Jalankan Server Rilis di Jaringan Wi-Fi Lokal

Cari alamat IP laptop Anda di Wi-Fi (contoh: `ipconfig getifaddr en0` di macOS, misal hasilnya `192.168.1.10`), lalu jalankan binary rilis bersih:

```sh
# Mode demo cepat (12 menu, Meja 1 sampai 10, akun PEMILIK/111111, KASIR/222222, DAPUR/333333)
POS_ENV=development \
POS_DEMO=true \
POS_BIND=0.0.0.0:8080 \
POS_PUBLIC_BASE_URL=http://192.168.1.10:8080 \
target/release/pesan-mandiri serve
```

> [!TIP]
> Jika ingin menguji di laptop sendiri saja terlebih dahulu, gunakan `POS_BIND=127.0.0.1:8080` dan `POS_PUBLIC_BASE_URL=http://localhost:8080`.

Saat pertama kali dijalankan dengan database kosong, terminal mencetak alamat penting (`"event":"demo_link"`), termasuk tautan QR untuk **Meja 1 sampai Meja 10**. Kartu QR juga bisa langsung dilihat dan dicetak dari `/staff/meja`.

## 2. Daftar Alamat 3 Permukaan Utama

| Permukaan | Alamat | Kredensial Demo |
|---|---|---|
| **1. Web Pelanggan (HP)** | Tautan `/q/...` (Meja 1 sampai 10) atau `/o/demo` (bungkus) | Tanpa login |
| **2a. Web Kasir** | `/staff/login` -> `/staff/kasir` | Kode `KASIR`, PIN `222222` |
| **2b. Papan Antrean Dapur** | `/staff/login` -> `/staff/antrean` | Kode `DAPUR`, PIN `333333` |
| **2c. Web Admin** | `/staff/menu`, `/staff/meja`, `/staff/laporan`, `/staff/pengaturan` | Kode `PEMILIK`, PIN `111111` |
| **3. Layar Monitor TV** | `/tv/demo` | Tanpa login (klik sekali untuk aktifkan suara) |

## 3. Skenario Uji Operasional Lengkap

1. **Alur QR Meja + Bayar QRIS (Simulator / Sandbox)**:
   - Pindai QR **Meja 5** dari HP -> pastikan header menampilkan **Meja 5** otomatis tanpa login.
   - Pilih menu beropsi (misal level pedas & tambahan), isi nama panggilan opsional, pilih **QRIS**.
   - Konfirmasi pembayaran -> cek halaman HP langsung berubah lunas dengan nomor antrean, tiket muncul di `/staff/antrean`, dan nomor antrean otomatis masuk kolom **Sedang Disiapkan** di `/tv/demo` sambil membunyikan chime S1.
2. **Alur QR Meja + Bayar Tunai (Kode Tagihan)**:
   - Buat pesanan baru di HP, pilih **Tunai** -> layar HP memunculkan kode tagihan (misal `K7P-4Q2`) beserta QR.
   - Di `/staff/kasir`, pindai dengan scanner USB atau ketik kode tagihan, masukkan nominal uang diterima, lalu tekan **Konfirmasi Tunai**.
   - Verifikasi kasir tidak perlu menginput ulang item, kembalian akurat, dan pesanan langsung masuk antrean dapur & TV.
3. **Alur Pesanan Bungkus (Take Away) di Kasir**:
   - Di `/staff/kasir` tab **Pesanan Bungkus**, pilih menu dan selesaikan pembayaran tunai atau QRIS.
   - Verifikasi awalan kode antrean bungkus tampil berbeda dari dine-in.
4. **Alur Panggilan Dapur -> Monitor TV**:
   - Di `/staff/antrean`, tekan **Mulai Siapkan**, lalu **Tandai Siap**.
   - Pastikan tombol **Urungkan** berfungsi dalam jendela 5 detik.
   - Setelah 5 detik, pastikan `/tv/demo` memindahkan nomor ke **Siap Diambil**, membunyikan chime S2 + suara panggilan Bahasa Indonesia, dan HP pembeli ikut berbunyi/bergetar.
   - Tekan **Tandai Diambil** -> nomor hilang dari TV setelah 5 detik.
5. **Alur Admin**:
   - Di `/staff/menu`, coba edit harga inline, tambah/hapus menu, dan tandai menu habis -> cek perubahan muncul otomatis di HP pembeli tanpa reload manual.
   - Di `/staff/laporan`, cek total penjualan harian dan unduh **CSV** (pastikan terbuka rapi di Excel tanpa kolom nama panggilan pembeli).

## 4. Checklist 5 Uji Perangkat Fisik (Wajib Diverifikasi Langsung)

| No | Perangkat & Aspek | Yang Harus Diperiksa |
|---|---|---|
| 1 | **Audio & Suara TTS (HP, Tablet, TV)** | Pastikan chime S1 (pesanan masuk TV), chime S2 + suara Bahasa Indonesia (siap diambil), bunyi tiket dapur, dan bunyi/getar HP pembeli terdengar jelas tanpa jeda panjang. |
| 2 | **Aksesibilitas Layar (VoiceOver / TalkBack)** | Coba navigasi halaman menu, keranjang, dan status pesanan di iOS VoiceOver atau Android TalkBack. |
| 3 | **HP Android & iOS Nyata** | Scan QR meja dari kamera bawaan, cek gulir daftar menu, buka sheet pilihan, pastikan tidak ada geser menyamping (*horizontal overflow*), dan uji tombol sentuh nyaman dipakai satu tangan. |
| 4 | **Printer Termal 58 mm & 80 mm** | Cetak struk dari Kasir (**Cetak Struk**) dan dari halaman struk pembeli (`/r/{token}`). Cek tidak ada teks terpotong, total/kembalian benar, nama panggilan tidak tercetak, dan QR pelacakan bisa dipindai. |
| 5 | **Keterbacaan TV dari 3 m & 8 m** | Buka `/tv/demo` layar penuh pada TV 16:9 (1920x1080). Pastikan nomor panggilan live, daftar **Siap Diambil**, dan **Sedang Disiapkan** terbaca jelas dari jarak antrean. Catat jika teks strip panduan bawah perlu diperbesar untuk ruangan Anda. |

## 5. Langkah Setelah Uji Lapangan Selesai

Setelah seluruh uji perangkat fisik lulus dan Anda siap menggunakan aplikasi di outlet sungguhan:

1. Hentikan server mode demo (`Ctrl+C`) lalu bersihkan folder `data/` demo agar database bersih.
2. Lanjutkan ke [`panduan-mulai-umkm.md`](panduan-mulai-umkm.md) untuk inisialisasi nama usaha, akun Pemilik, daftar menu, dan cetak kartu QR meja.
3. Jika ingin mengaktifkan pembayaran QRIS otomatis, ikuti [`panduan-midtrans-sandbox.md`](panduan-midtrans-sandbox.md).
