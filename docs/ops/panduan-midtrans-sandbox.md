# Panduan Uji Live Midtrans Sandbox QRIS

Dokumen ini memandu pengujian alur pembayaran QRIS nyata menggunakan **Midtrans Sandbox** pada server lokal sebelum memakai kredensial produksi.

> [!IMPORTANT]
> Mode `POS_PAYMENT_MODE=midtrans` **tidak dapat digabung dengan `POS_DEMO=true`** (server menolak start dengan kode keluar `2`). Anda harus memakai database non-demo yang diinisialisasi lewat `pesan-mandiri init`.

## 1. Prasyarat

1. Akun **Midtrans Dashboard** pada mode **Sandbox** (ambil **Server Key** yang berawalan `SB-Mid-server-...` di menu *Settings -> Access Keys*).
2. Tunnel HTTPS lokal agar Midtrans Sandbox dapat mengirim webhook pembayaran ke laptop Anda, misalnya:
   - **Cloudflare Quick Tunnel** (gratis tanpa akun): `cloudflared tunnel --url http://127.0.0.1:8080`
   - Atau **ngrok**: `ngrok http 8080`
3. Binary `pesan-mandiri` sudah dibangun (`cargo build --release -p pos-server --locked`).

## 2. Siapkan Database Non-Demo (Sekali Saja)

Gunakan file database terpisah agar data demo Anda tetap bersih, misalnya `data/sandbox.db`:

```sh
export POS_ENV=development
export POS_DATABASE_URL=sqlite://data/sandbox.db
export POS_PIN_PEPPER="$(openssl rand -base64 32)"

# Simpan nilai POS_PIN_PEPPER yang dihasilkan di tempat aman (catatan lokal Anda)
echo "POS_PIN_PEPPER=$POS_PIN_PEPPER"

target/release/pesan-mandiri init \
  --outlet-name "Warung Uji Sandbox" \
  --outlet-slug uji-sandbox \
  --owner-name "Pemilik" \
  --owner-code PEMILIK
```

Masukkan PIN 6 digit (bukan angka berulang atau berurutan, misalnya `258369`) dua kali.

## 3. Nyalakan Tunnel HTTPS & Catat URL Publik

Di terminal pertama:

```sh
cloudflared tunnel --url http://127.0.0.1:8080
```

Catat URL HTTPS yang tampil, misalnya `https://contoh-acak.trycloudflare.com` (tanpa garis miring di akhir).

## 4. Atur Webhook di Dashboard Midtrans Sandbox

1. Buka **Midtrans Dashboard (Sandbox)** -> *Settings* -> *Configuration*.
2. Isi **Payment Notification URL** dengan:
   ```text
   https://contoh-acak.trycloudflare.com/api/payments/midtrans/notify
   ```
3. Simpan perubahan.

## 5. Jalankan Server dengan Mode Midtrans Sandbox

Di terminal kedua (ganti `POS_PUBLIC_BASE_URL`, `POS_PIN_PEPPER`, dan `MIDTRANS_SERVER_KEY` sesuai nilai Anda):

```sh
POS_ENV=development \
POS_DEMO=false \
POS_BIND=127.0.0.1:8080 \
POS_DATABASE_URL=sqlite://data/sandbox.db \
POS_UPLOAD_DIR=data/sandbox-uploads \
POS_PUBLIC_BASE_URL=https://contoh-acak.trycloudflare.com \
POS_COOKIE_SECURE=true \
POS_TRUSTED_PROXIES=127.0.0.1/32,::1/128 \
POS_PIN_PEPPER="TEMPEL_PEPPER_DARI_LANGKAH_2" \
POS_PAYMENT_MODE=midtrans \
MIDTRANS_IS_PRODUCTION=false \
MIDTRANS_SERVER_KEY="SB-Mid-server-KUNCI_SANDBOX_ANDA" \
MIDTRANS_QRIS_ACQUIRER=gopay \
target/release/pesan-mandiri serve
```

> [!NOTE]
> Jika ingin mencoba acquirer ShopeePay, ganti `MIDTRANS_QRIS_ACQUIRER="airpay shopee"`.

## 6. Lengkapi Data Outlet & Uji Transaksi QRIS End-to-End

1. Buka `https://contoh-acak.trycloudflare.com/staff/login`, masuk sebagai `PEMILIK`.
2. Di **Pengaturan -> Pembayaran**:
   - Pastikan status gateway menampilkan **"Terhubung"** dan 4 karakter terakhir Server Key.
   - Aktifkan **QRIS** dan isi **Nama merchant QRIS** (misal `Warung Uji Sandbox`), lalu simpan.
3. Di **Menu**, tambahkan minimal 1 item (misal `Mie Pedas`, harga `15000`).
4. Di **Meja & QR**, buat minimal 1 meja (`Meja 1`) dan buka tautan QR meja tersebut di HP Anda.
5. Di tab browser lain, buka `/tv/uji-sandbox` (klik **Aktifkan Suara**) dan `/staff/antrean` (masuk sebagai staf dapur atau pemilik).
6. Di HP, pilih menu lalu tekan bayar dengan **QRIS**:
   - Server memanggil `POST /v2/charge` ke `api.sandbox.midtrans.com` dan menampilkan kode QRIS nyata (biaya tambahan `Rp0`).
7. Buka **Midtrans Simulator QRIS** (`https://simulator.sandbox.midtrans.com/qris/index`), tempel URL gambar QR atau string QRIS dari transaksi di Dashboard Midtrans Sandbox, lalu klik **Pay**.
8. Verifikasi otomatis:
   - Server menerima webhook di `/api/payments/midtrans/notify`, memverifikasi tanda tangan `SHA-512` (*constant-time*), lalu melakukan cek ulang status ke `GET /v2/{order_id}/status` sebelum menandai lunas.
   - Halaman HP otomatis berganti ke status **Lunas / Sedang Disiapkan** dengan nomor antrean (misal `A-001`).
   - Layar TV `/tv/uji-sandbox` otomatis memunculkan `A-001` di kolom **Sedang Disiapkan** dan membunyikan chime S1.
   - Saat dapur menekan **Tandai Siap**, setelah jeda 5 detik (*undo window*), TV membunyikan chime S2 + suara panggilan Bahasa Indonesia dan HP pembeli ikut berbunyi.
9. Periksa keutuhan log audit setelah uji selesai:
   ```sh
   POS_ENV=development POS_DATABASE_URL=sqlite://data/sandbox.db \
     target/release/pesan-mandiri audit verify
   ```
   Hasil wajib `OK <n> rows`.

## 7. Checklist Sebelum Pindah ke Midtrans Production

- Ganti `MIDTRANS_IS_PRODUCTION=true` dan pakai Server Key produksi (tanpa awalan `SB-`).
- Pastikan `POS_ENV=production`, `POS_COOKIE_SECURE=true`, `POS_PUBLIC_BASE_URL=https://<domain-resmi>`, dan `POS_DATA_LOCATION` terisi.
- Perbarui **Payment Notification URL** di Dashboard Midtrans Production ke `https://<domain-resmi>/api/payments/midtrans/notify`.
- Lakukan 1 transaksi asli nominal kecil (misal `Rp1.000`), pastikan webhook masuk, lalu uji prosedur **Void + Refund** melalui Dashboard Midtrans dan tandai selesai di halaman **Laporan**.
