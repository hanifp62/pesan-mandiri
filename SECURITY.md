# Keamanan Data Usaha & Privasi (Security Policy)

**Pesan Mandiri** dirancang agar pemilik UMKM, kantin, dan warung makan memegang kendali penuh atas data transaksi dan operasional outletnya sendiri.

## Jaminan Keamanan & Privasi untuk Pemilik Usaha

- **Data penjualan tetap milik Anda**: seluruh data pesanan, menu, dan laporan disimpan di file database lokal pada komputer/server outlet Anda sendiri, bukan di server pihak ketiga.
- **Pembagian peran staf yang ketat**: akun **Kasir**, **Dapur**, **Manajer**, dan **Pemilik** hanya bisa membuka halaman sesuai tugasnya. Aksi sensitif (pembatalan pesanan yang sudah lunas, reset PIN, keluar paksa semua perangkat) wajib menggunakan **PIN Pemilik**.
- **Perlindungan dari salah pencatatan & manipulasi**: setiap perubahan harga, pembatalan transaksi, dan tindakan admin dicatat pada log audit permanen (*append-only*) yang keutuhannya dapat diperiksa kapan saja melalui `pesan-mandiri audit verify`.
- **Pembayaran QRIS terverifikasi ganda**: sistem tidak sekadar memercayai tampilan layar pembeli; setiap notifikasi QRIS Midtrans diverifikasi tanda tangan digitalnya (SHA-512) lalu dicek ulang langsung ke server Midtrans sebelum pesanan dianggap lunas.
- **Ramah privasi pembeli (UU PDP)**: pembeli tidak diminta membuat akun, memasukkan nomor HP, atau email. Nama panggilan (opsional) tidak pernah muncul di layar TV, struk, maupun file CSV laporan, dan otomatis terhapus setelah 30 hari.
- **Keamanan layar kasir otomatis**: layar kasir otomatis terkunci setelah 15 menit tidak digunakan, serta akun dikunci sementara jika terjadi salah masukkan PIN berulang kali.

## Checklist Wajib Sebelum Dipakai Melayani Pelanggan Sungguhan

- [ ] Mode simulasi dimatikan (`POS_DEMO=false`) dan berjalan dalam mode produksi (`POS_ENV=production`, `POS_COOKIE_SECURE=true`).
- [ ] Alamat web memakai **HTTPS** resmi (`POS_PUBLIC_BASE_URL=https://...`).
- [ ] Nilai `POS_PIN_PEPPER` acak minimal 32 byte dibuat khusus untuk outlet Anda dan disimpan aman di luar repositori.
- [ ] Kontak privasi outlet (misalnya WhatsApp admin/kasir) diisi di menu **Pengaturan**, dan `POS_DATA_LOCATION` diisi lokasi penyimpanan server.
- [ ] Folder cadangan harian (`POS_BACKUP_DIR`) diaktifkan agar database otomatis ter-backup setiap hari.
- [ ] Setiap kasir dan staf dapur memakai akun serta PIN masing-masing (tidak memakai PIN standar demo).

## Pelaporan Masalah Keamanan (Privat)

Jika Anda menemukan celah keamanan atau dugaan kebocoran data di outlet:

1. **Jangan mempublikasikan detail kerentanan di issue terbuka** dan jangan pernah membagikan PIN asli, `POS_PIN_PEPPER`, atau `MIDTRANS_SERVER_KEY`.
2. Laporkan secara privat kepada pengelola atau tim IT pendukung disertai ringkasan kendala, halaman terdampak, dan langkah reproduksi.
3. Jika terjadi insiden kehilangan perangkat kasir atau dugaan kebocoran data di outlet, segera tekan **Keluarkan Semua Perangkat** di menu **Pengaturan -> Keamanan** lalu ikuti panduan langkah demi langkah di [`docs/ops/insiden-data.md`](docs/ops/insiden-data.md).

## Referensi Terkait

- Panduan pemasangan awal untuk UMKM: [`docs/ops/panduan-mulai-umkm.md`](docs/ops/panduan-mulai-umkm.md)
- Prosedur respons insiden data pribadi (UU PDP): [`docs/ops/insiden-data.md`](docs/ops/insiden-data.md)
- Panduan aktivasi QRIS Midtrans: [`docs/ops/panduan-midtrans-sandbox.md`](docs/ops/panduan-midtrans-sandbox.md)
