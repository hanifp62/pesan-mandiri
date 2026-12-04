# Catatan Rilis (Changelog)

Riwayat fitur dan pembaruan **Pesan Mandiri** untuk pemilik UMKM, kantin, kedai, dan warung makan.

## [0.1.1] - 2026-12-04

### Penyempurnaan Tampilan, Aksesibilitas & Keamanan

- **Tampilan Staf & Admin Lebih Seragam**: seluruh layar staf (Kasir, Antrean Dapur, Menu, Meja, Laporan, dan Pengaturan) kini memakai tema terang sebagai bawaan agar tidak meloncat warna saat berpindah halaman, disertai transisi perpindahan halaman yang halus, elevasi kartu yang rapi, serta pilihan **Mode Gelap** yang tersinkron otomatis lintas halaman staf.
- **Kenyamanan Layar Sentuh & Kontras WCAG 2.2 AA**: jarak antar tombol kategori di halaman manajemen menu dikembalikan minimal 8 px (Fitts's Law), batas visual tombol filter dan kartu katalog dipertegas memenuhi standar kontras WCAG 1.4.11, serta animasi transisi otomatis menghormati preferensi *Kurangi Gerak*.
- **Kontrak Keamanan Cookie & Optimasi Paket Aset**: penyelarasan cookie preferensi tema staf sesuai daftar izin resmi (tanpa cookie tambahan di luar kontrak keamanan), konsolidasi CSS shell staf agar tidak berulang, dan pengurangan ukuran CSS halaman pelanggan agar lebih ringan dibuka di HP pembeli.

## [0.1.0] - 2026-11-30

### Fitur Utama

- **Pemesanan Mandiri dari Meja (HP Pembeli)**: pelanggan memindai QR meja tanpa perlu mengunduh aplikasi dan tanpa membuat akun; nomor meja terisi otomatis, mendukung pilihan level/topping dan catatan, serta pantau status pesanan secara langsung sampai berbunyi saat siap diambil.
- **Pembayaran QRIS & Tunai Fleksibel**:
  - **QRIS otomatis lunas** melalui integrasi Midtrans (tanpa biaya tambahan di sisi pembeli).
  - **Tunai dengan kode tagihan & QR**: kasir tinggal memindai kode dari HP pembeli dan memasukkan uang diterima tanpa perlu mengetik ulang daftar menu.
- **Layar Kasir & Pesanan Bungkus (`/staff/kasir`)**: terima pembayaran tunai dari meja, layani pesanan bungkus (*take away*) di konter, tombol nominal uang cepat, hitung kembalian otomatis, dan cetak struk termal 58 mm / 80 mm.
- **Papan Antrean Dapur (`/staff/antrean`)**: tiket pesanan lunas masuk secara realtime disertai bunyi notifikasi, tombol proses (*Mulai Siapkan -> Tandai Siap -> Tandai Diambil*) dengan tombol **Urungkan** 5 detik bila salah tekan, serta pengaturan cepat **Menu Habis**.
- **Monitor Antrean TV Bersuara (`/tv/{slug}`)**: menampilkan nomor **Sedang Disiapkan** dan **Siap Diambil**, lengkap dengan bel dan panggilan suara Bahasa Indonesia otomatis.
- **Dashboard Pemilik & Laporan Harian (`/staff/menu`, `/staff/meja`, `/staff/laporan`, `/staff/pengaturan`)**: kelola menu, harga, dan foto, cetak kartu QR per meja, pantau omzet harian & tunai per kasir, unduh laporan CSV siap buka di Excel, serta prosedur pembatalan (*void*) & pencatatan pengembalian dana dengan PIN Pemilik.
- **Keamanan & Privasi Data Usaha**: seluruh data tersimpan lokal di komputer outlet Anda, riwayat audit tidak dapat dimanipulasi, backup otomatis harian, dan penghapusan otomatis nama panggilan pembeli setelah 30 hari sesuai prinsip UU PDP.
- **Paket Siap Pakai Lintas Sistem Operasi**: tersedia paket biner tunggal untuk **Windows**, **macOS**, dan **Linux** tanpa instalasi database atau server tambahan.
