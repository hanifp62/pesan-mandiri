# Prosedur Insiden Data Pribadi

| | |
|---|---|
| Berlaku untuk | Pesan Mandiri di outlet produksi |
| Dasar | UU No. 27 Tahun 2022 tentang Pelindungan Data Pribadi (UU PDP), Pasal 46 |
| Pemegang dokumen | Operator server (tim mahasiswa), disetujui pemilik kantin |
| Tinjau ulang | Sebelum pilot dimulai dan setelah setiap insiden |

> [!IMPORTANT]
> Jika terjadi kegagalan pelindungan data pribadi, outlet sebagai Pengendali Data Pribadi wajib mengirim pemberitahuan tertulis kepada orang yang datanya terdampak dan kepada lembaga pelindungan data pribadi **paling lambat 3 x 24 jam** (Pasal 46 ayat (1)). Dokumen ini menghitung batas itu sejak insiden pertama kali diketahui, pembacaan yang paling hati-hati. Dokumen ini panduan teknis, bukan nasihat hukum: cocokkan dengan teks resmi UU PDP dan peraturan pelaksananya sebelum go-live.

Prosedur ini punya enam langkah:

| Langkah | Target waktu (internal) | Penanggung jawab |
|---|---|---|
| [1. Deteksi](#4-langkah-1-deteksi) | segera setelah ada tanda | siapa pun yang melihat, lalu operator |
| [2. Tahan](#5-langkah-2-tahan) | sesuai tingkat di bagian 2 (Kritis: paling lambat 15 menit) | operator, dengan izin pemilik |
| [3. Nilai](#6-langkah-3-nilai) | dalam 24 jam | operator dan pemilik |
| [4. Beri tahu](#7-langkah-4-beri-tahu) | sebelum jam ke-72 | pemilik |
| [5. Catat](#8-langkah-5-catat) | sejak jam ke-0 sampai selesai | operator |
| [6. Tinjau](#9-langkah-6-tinjau) | dalam 7 hari setelah layanan pulih | operator dan pemilik |

## 0. Persiapan sebelum go-live

- [ ] Isi tabel kontak di [bagian 1](#1-peran-dan-kontak), cetak, dan simpan satu salinan di dekat kasir.
- [ ] Pemilik mengisi **Kontak privasi** di **Pengaturan** bagian Outlet. Nilai ini tampil di `/privasi` dan menjadi alamat permintaan pembeli.
- [ ] `POS_DATA_LOCATION` sesuai lokasi server yang sebenarnya.
- [ ] `POS_BACKUP_DIR` terisi dan pemulihan dari salinan sudah diuji sekali ([10.4](#104-memulihkan-dari-salinan-harian)).
- [ ] `POS_PIN_PEPPER` dan kunci server Midtrans tersimpan di pengelola kata sandi tim, tidak di chat, repo, atau foto layar.
- [ ] `sqlite3` terpasang di server (`sudo apt install sqlite3` di Debian atau Ubuntu).
- [ ] Umur log journal dibatasi 30 hari: tambahkan `MaxRetentionSec=30day` di bagian `[Journal]` file `/etc/systemd/journald.conf`, lalu `sudo systemctl restart systemd-journald`.
- [ ] Saluran resmi lembaga pelindungan data pribadi sudah dicari dan dicatat di tabel kontak. Jika saluran itu belum jelas, tanyakan ke Kementerian Komunikasi dan Digital.
- [ ] Tim dan pemilik sudah berlatih satu kali dengan skenario "tablet kasir hilang" memakai dokumen ini.

## 1. Peran dan kontak

| Peran | Siapa | Tugas saat insiden |
|---|---|---|
| Pengendali Data Pribadi | Pemilik kantin | Memutuskan tindakan yang mengganggu layanan, menyetujui isi pemberitahuan, menandatangani dan mengirimnya ke lembaga, mengumumkannya ke pembeli. |
| Prosesor | Operator server (tim mahasiswa) | Memeriksa tanda, menyimpan bukti, menjalankan langkah teknis, menulis catatan insiden, memberi tahu pemilik tanpa menunda. |
| Kasir dan dapur | Staf outlet | Melapor ke pemilik bila melihat hal aneh. Tidak mengubah apa pun di server dan tidak membagikan foto layar yang memuat nama pembeli. |
| Penyedia pembayaran | Midtrans | Dihubungi bila kunci server bocor atau ada transaksi dan pengembalian dana yang tidak dikenal. |
| Lembaga | Lembaga pelindungan data pribadi | Menerima pemberitahuan tertulis (Pasal 46 ayat (1)). |
| Pendamping (opsional) | Dosen pembimbing atau penasihat hukum | Membantu menilai kewajiban pemberitahuan dan isi surat. |

| Kontak | Nama | Telepon atau WhatsApp | Cadangan |
|---|---|---|---|
| Pemilik kantin | ______ | ______ | ______ |
| Operator server utama | ______ | ______ | ______ |
| Operator server cadangan | ______ | ______ | ______ |
| Dukungan Midtrans | ______ | ______ | ______ |
| Lembaga pelindungan data pribadi (saluran resmi) | ______ | ______ | ______ |
| Pendamping | ______ | ______ | ______ |

## 2. Apa yang termasuk insiden

Insiden adalah kejadian ketika orang yang tidak berhak membuka, menyalin, mengubah, atau menghapus data pribadi yang disimpan Pesan Mandiri, atau mendapat kesempatan untuk itu. Tentukan tingkatnya, lalu mulai langkah 1.

| Tingkat | Contoh di Pesan Mandiri | Mulai menahan |
|---|---|---|
| Kritis | Server atau akun hosting dikuasai orang lain; file database atau salinan harian tersalin ke luar; file lingkungan (pepper, kunci Midtrans) bocor; kunci Midtrans dipakai pihak lain | segera, paling lambat 15 menit |
| Tinggi | PIN pemilik atau manajer diketahui orang lain; ada yang membuka halaman admin tanpa hak; nama panggilan tampil di layar TV atau tempat umum | dalam 1 jam |
| Sedang | Tablet atau HP kasir hilang dalam keadaan masih masuk; PIN kasir atau dapur dibagikan | dalam 4 jam |
| Rendah | PIN salah berulang yang sudah terkunci otomatis; permintaan aneh dari internet yang sudah ditolak server | hari kerja berikutnya |

Kejadian tingkat Rendah biasanya bukan kebocoran: cukup catat ([bagian 8](#8-langkah-5-catat)). Jika ragu, perlakukan sebagai kebocoran.

## 3. Data yang disimpan

Tabel ini membantu langkah 3 dengan merangkum seluruh kategori data yang disimpan oleh Pesan Mandiri.

| Data | Tempat | Siapa yang melihat | Disimpan |
|---|---|---|---|
| Nama panggilan (opsional) | tabel `orders` | kasir, dapur (jika outlet menyalakannya), pembeli | 30 hari, lalu dihapus otomatis |
| Catatan per menu | tabel `order_items` | dapur, kasir | 30 hari, lalu dihapus otomatis |
| Hash cookie perangkat pembeli | tabel `orders` | tidak tampil di layar mana pun | 30 hari, lalu dihapus otomatis |
| Isi pesanan, total, waktu, meja, nomor antrean | `orders`, `payments` | staf sesuai peran | untuk pembukuan, tanpa data pribadi |
| Nama staf, kode staf, peran, hash PIN, perangkat staf | `staff`, `staff_sessions`, `known_devices` | pemilik, manajer (tanpa hash) | selama bekerja dan masa audit |
| Referensi pembayaran Midtrans | `payments` | pemilik, manajer | untuk pembukuan, tanpa data pribadi |
| IP pengunjung | log server (journal) | operator | sesuai umur log journal, 30 hari |
| Riwayat pesanan di HP pembeli | `localStorage` di HP itu saja | pengguna HP itu | sampai dihapus pembeli |

Hal yang tidak pernah disimpan: akun pembeli, nomor HP, email, alamat, lokasi, dan data kartu. Salinan harian di `POS_BACKUP_DIR` memuat isi database apa adanya pada hari itu, termasuk nama panggilan dan catatan 30 hari terakhir serta hash PIN.

## 4. Langkah 1: Deteksi

Tanda yang perlu ditanggapi:

- Laporan staf atau pembeli, misalnya ada yang bisa masuk ke **Kasir** tanpa diberi akun, atau nama pembeli muncul di tempat yang salah.
- Event keamanan di log server. Setiap baris event keamanan memuat `"security":true`:

  ```sh
  sudo journalctl -u pesan-mandiri --since "24 hours ago" -o cat | grep '"security":true'
  ```

  | Event | Artinya |
  |---|---|
  | `login_locked` | PIN salah berulang; akun dikunci sementara |
  | `unknown_device_blocked` | login dari perangkat baru diblokir |
  | `csrf_rejected` | permintaan dari situs lain ditolak |
  | `host_rejected` | permintaan ke nama host asing ditolak |
  | `rate_limited` | terlalu banyak permintaan dari satu sumber |
  | `token_probe_throttled` | ada yang menebak-nebak token QR meja atau halaman pesanan |
  | `webhook_bad_signature` | notifikasi palsu atas nama Midtrans |
  | `payment_amount_mismatch` | nominal pembayaran dari Midtrans tidak cocok dengan pesanan |
  | `payment_unknown_attempt` | notifikasi untuk pembayaran yang tidak dikenal |
  | `upload_rejected` | file foto menu ditolak |

- Rantai log audit rusak. `pm audit verify` (fungsi `pm` ada di [10.1](#101-menjalankan-perintah-server)) mencetak `OK <n> rows` jika utuh. Jika perintah itu mencetak `BROKEN <id>` dan keluar dengan kode 1, ada yang mengubah file database di luar aplikasi: perlakukan sebagai Kritis.
- Transaksi atau pengembalian dana yang tidak dikenal di dashboard Midtrans.

Setelah operator memastikan tanda itu nyata, ia mencatat waktu tanda itu pertama kali terlihat atau dilaporkan sebagai **jam ke-0**, membuka catatan insiden ([bagian 8](#8-langkah-5-catat)), dan memberi tahu pemilik. Pesan pertama ke grup tim memakai [templat 11.3](#113-pesan-pertama-ke-grup-tim).

## 5. Langkah 2: Tahan

### 5.1 Simpan bukti dulu

Simpan bukti sebelum mengubah apa pun, kecuali kebocoran masih berlangsung dan harus dihentikan saat itu juga; catat keputusan itu di catatan insiden. Perintah ini membuat salinan database yang konsisten walau server masih berjalan, menyimpan log, lalu menghitung sidik jari SHA-256:

```sh
INSIDEN=/root/insiden-$(date +%Y%m%d-%H%M)
sudo install -d -m 700 "$INSIDEN"
sudo -u pesan sqlite3 /var/lib/pesan-mandiri/pos.db ".backup '/var/lib/pesan-mandiri/insiden-salinan.db'"
sudo mv /var/lib/pesan-mandiri/insiden-salinan.db "$INSIDEN/pos-salinan.db"
sudo journalctl -u pesan-mandiri --since "7 days ago" -o cat | sudo tee "$INSIDEN/pesan-mandiri.log" >/dev/null
sudo journalctl -u caddy --since "7 days ago" -o cat | sudo tee "$INSIDEN/caddy.log" >/dev/null
sudo sh -c "cd '$INSIDEN' && sha256sum pos-salinan.db *.log > SHA256SUMS && chmod 400 pos-salinan.db *.log SHA256SUMS"
```

Jangan membuka `pos-salinan.db` dengan alat apa pun setelah sidik jarinya dihitung. Untuk pemeriksaan, pakai salinan kerja ([6.1](#61-hitung-yang-terdampak)). Folder bukti memuat data pribadi: jangan kirim ke chat, jangan unggah ke layanan lain, dan hapus setelah insiden ditutup dan masa simpan catatan selesai.

### 5.2 Tindakan per kasus

| Kasus | Tindakan |
|---|---|
| Tablet atau HP staf hilang, atau ada sesi staf yang mencurigakan | Pemilik membuka **Pengaturan** bagian Keamanan, **Keluarkan Semua Perangkat** (butuh PIN pemilik). Server mencabut semua sesi lain dan semua perangkat yang dikenali di outlet itu. Lalu **Atur Ulang PIN** untuk staf terkait di bagian Staf. |
| PIN kasir atau dapur dibagikan | **Atur Ulang PIN** untuk akun itu (sesi dan perangkatnya ikut dicabut). |
| PIN pemilik diketahui orang lain | `pm staff reset-pin --owner --code PEMILIK` ([10.3](#103-mengatur-ulang-pin-pemilik)), lalu pemilik masuk dengan PIN baru dan menekan **Keluarkan Semua Perangkat**. |
| Kunci server Midtrans bocor | Ganti kunci ([10.6](#106-mengganti-kunci-server-midtrans)). Sampai server memakai kunci baru, kasir melayani tunai. |
| Server, akun hosting, atau file lingkungan dikuasai orang lain | Hentikan layanan (`sudo systemctl stop pesan-mandiri`); semua layar akan menampilkan koneksi terputus dan pesanan yang sudah dibayar tetap tercatat. Ganti kata sandi dan kunci SSH server serta akun hosting, cabut akses anggota tim yang tidak perlu. Ganti pepper ([10.5](#105-mengganti-pos_pin_pepper)) dan kunci Midtrans ([10.6](#106-mengganti-kunci-server-midtrans)). Jika data diubah, pulihkan dari salinan sebelum insiden ([10.4](#104-memulihkan-dari-salinan-harian)). |
| File database atau salinan harian tersalin ke luar, tetapi pepper tidak ikut bocor | PIN tetap terlindungi pepper, tetapi data pembeli di file itu terbuka: lanjut ke langkah 3. Jika tidak yakin file lingkungan aman, ganti pepper. |
| Nama panggilan tampil di layar TV atau tempat umum | Tutup halaman TV atau pindahkan input TV. Matikan **Minta nama panggilan saat memesan** di **Pengaturan** bagian Outlet sampai penyebabnya ditemukan. Ini cacat produk: simpan foto layar sebagai bukti di folder insiden, bukan di chat. |
| Perlu menghentikan pesanan QR sementara | **Pengaturan** bagian Operasional, **Jeda Sampai Dibuka Lagi**. Kasir tetap bisa melayani di konter. Buka lagi dengan **Buka Pesanan QR Lagi**. |

Setelah tindakan, pastikan kebocoran berhenti: ulangi pemeriksaan log di langkah 1 dan jalankan `pm audit verify`.

## 6. Langkah 3: Nilai

Jawab pertanyaan ini di catatan insiden:

1. Data apa yang terbuka (lihat [bagian 3](#3-data-yang-disimpan))?
2. Berapa pembeli dan staf yang terdampak, dan untuk tanggal operasional berapa sampai berapa?
3. Kapan mulai dan kapan berakhir, dan bagaimana caranya?
4. Apakah data hanya bisa dibuka, atau sudah benar-benar disalin atau disebarkan?
5. Apakah kejadiannya masih berlangsung?

Catatan untuk menilai:

- Nama panggilan, catatan, dan hash cookie perangkat hanya ada untuk pesanan 30 hari terakhir, ditambah salinan harian (7 salinan terbaru).
- Hash PIN memakai argon2id dengan `POS_PIN_PEPPER` sebagai kunci rahasia. Jika database bocor tanpa pepper, PIN tidak bisa ditebak dari hash. Jika database dan pepper bocor bersama, anggap semua PIN diketahui: PIN hanya 6 angka.
- Siapa pun yang memegang tautan halaman pesanan (`/pesanan/...`) bisa melihat isi pesanan itu beserta nama panggilannya. Struk (`/r/...`) tidak memuat nama panggilan dan catatan.

### 6.1 Hitung yang terdampak

Pakai salinan kerja, bukan file bukti. Perintah ini hanya menghitung; jangan menampilkan isi nama panggilan atau catatan di layar. Jalankan di sesi terminal yang sama dengan 5.1; di sesi baru, isi dulu `INSIDEN=` dengan folder bukti yang sudah dibuat.

```sh
sudo cp "$INSIDEN/pos-salinan.db" "$INSIDEN/kerja.db"
sudo chmod 600 "$INSIDEN/kerja.db"
sudo sqlite3 "$INSIDEN/kerja.db" "SELECT business_date, count(*) AS pesanan, sum(nickname IS NOT NULL) AS dengan_nama FROM orders GROUP BY business_date ORDER BY business_date;"
sudo sqlite3 "$INSIDEN/kerja.db" "SELECT count(*) AS baris_dengan_catatan FROM order_items WHERE note IS NOT NULL;"
sudo sqlite3 "$INSIDEN/kerja.db" "SELECT role, is_active, count(*) FROM staff GROUP BY role, is_active;"
sudo sqlite3 "$INSIDEN/kerja.db" "SELECT id, datetime(at_ms / 1000, 'unixepoch', '+7 hours') AS waktu_wib, actor_kind, actor_staff_id, action, target_type, target_id FROM audit_log ORDER BY id DESC LIMIT 100;"
```

Log audit mencatat login, penguncian akun, pengaturan, pembatalan, pembayaran, ekspor CSV, dan perubahan staf, tanpa data pribadi pembeli. `+7 hours` mengubah waktu ke WIB.

### 6.2 Putuskan

Pemilik memutuskan bersama operator (dan pendamping bila ada). Jika orang yang tidak berhak membuka atau menyalin data pribadi pada bagian 3, kirim pemberitahuan di langkah 4. Jika hanya ada percobaan yang tertolak dan tidak ada data yang terbuka, cukup catat. Jika ragu, beri tahu.

## 7. Langkah 4: Beri tahu

Batas: **3 x 24 jam sejak jam ke-0**. Pemberitahuan tertulis memuat paling sedikit (Pasal 46 ayat (2)):

1. data pribadi yang terungkap;
2. kapan dan bagaimana data itu terungkap;
3. upaya penanganan dan pemulihan yang sudah dilakukan.

Penerima dan caranya:

- **Pembeli.** Pesan Mandiri tidak menyimpan nomor HP atau email pembeli, jadi pemberitahuan perorangan tidak mungkin. Pemilik menempel pengumuman ([templat 11.1](#111-pengumuman-untuk-pembeli)) di konter dan di meja, lalu menyebarkannya lewat kanal outlet yang ada (misalnya media sosial atau grup WhatsApp pelanggan). UU PDP juga mengenal kewajiban memberi tahu masyarakat dalam hal tertentu (Pasal 46 ayat (3)); cocokkan dengan teks resmi.
- **Staf.** Pemilik memberi tahu langsung staf yang datanya terdampak, dengan isi yang sama.
- **Lembaga.** Pemilik mengirim surat ([templat 11.2](#112-surat-kepada-lembaga)) lewat saluran resmi yang tercatat di tabel kontak. Simpan bukti kirim.

Tulis hanya fakta yang sudah dipastikan. Jangan menjanjikan tindakan yang belum dilakukan, dan jangan menyebut pihak luar yang belum benar-benar terlibat.

## 8. Langkah 5: Catat

Operator menulis catatan ini sejak jam ke-0 dan menyimpannya bersama arsip outlet, di luar server. Simpan juga untuk kejadian yang akhirnya dinilai bukan kebocoran.

```text
ID insiden        : INS-YYYYMMDD-01
Tingkat           : Kritis / Tinggi / Sedang / Rendah
Jam ke-0 (WIB)    : YYYY-MM-DD HH.MM
Pelapor           :
Pemimpin insiden  :
Ringkasan         :

Linimasa (WIB)
HH.MM  apa yang terjadi atau dilakukan, oleh siapa

Data terdampak    : jenis data, jumlah pembeli atau staf, rentang tanggal
Bukti             : folder, isi SHA256SUMS
Tindakan          : apa, kapan, oleh siapa
Keputusan         : perlu pemberitahuan atau tidak, alasannya, siapa yang memutuskan
Pemberitahuan     : kepada siapa, kapan, lewat apa
Status            : terbuka / ditahan / pulih / ditutup
```

## 9. Langkah 6: Tinjau

Dalam 7 hari setelah layanan pulih, operator dan pemilik bertemu dan menjawab:

1. Bagaimana kejadian ini mulai, dan kapan pertama kali bisa terdeteksi?
2. Langkah mana yang lambat atau membingungkan di dokumen ini?
3. Perubahan apa yang mencegahnya terulang (pengaturan, kebiasaan staf, perbaikan kode, pemeriksaan baru di `tests/security/`)?

Tulis jawabannya di catatan insiden, perbarui dokumen ini bila perlu, dan catat perbaikan kode sebagai pekerjaan tim.

## 10. Perintah yang membantu

Semua perintah memakai tata letak produksi di [`README.md`](../../README.md#produksi-dengan-caddy): program `/usr/local/bin/pesan-mandiri`, data `/var/lib/pesan-mandiri`, file lingkungan `/etc/pesan-mandiri/pesan-mandiri.env`, layanan systemd `pesan-mandiri`.

### 10.1 Menjalankan perintah server

Definisikan fungsi ini di setiap sesi terminal. Perintah lalu berjalan sebagai user `pesan` dengan database dan pepper yang sama dengan layanan.

```sh
pm() { sudo -u pesan sh -c 'set -a; . /etc/pesan-mandiri/pesan-mandiri.env; set +a; exec /usr/local/bin/pesan-mandiri "$@"' pesan-mandiri "$@"; }
```

### 10.2 Memeriksa log audit

```sh
pm audit verify
```

Hasil `OK <n> rows` (kode keluar 0) berarti rantai hash utuh. Hasil `BROKEN <id>` (kode keluar 1) berarti seseorang mengubah baris itu, atau baris sebelumnya, di luar aplikasi.

### 10.3 Mengatur ulang PIN pemilik

```sh
pm staff reset-pin --owner --code PEMILIK
```

Ketik PIN baru dua kali saat diminta; layar tidak menampilkannya, dan jika kedua isian berbeda tidak ada yang diubah. Tambahkan `--outlet <slug>` jika kode yang sama dipakai pemilik di beberapa outlet. Perintah ini mencabut sesi dan perangkat pemilik itu dan mencatat audit `staff.pin_reset`. PIN kasir dan dapur diatur ulang di **Pengaturan** bagian Staf.

### 10.4 Memulihkan dari salinan harian

Server membuat `pos-YYYYMMDD.db` di `POS_BACKUP_DIR` setiap pukul 03.00 waktu outlet dan menyimpan 7 salinan terbaru. Pulihkan hanya jika data rusak atau diubah orang lain. Pesanan setelah waktu salinan akan hilang: cocokkan lagi dengan uang di laci, CSV yang sudah diunduh, dan dashboard Midtrans.

```sh
INSIDEN=${INSIDEN:-/root/insiden-$(date +%Y%m%d-%H%M)}
sudo systemctl stop pesan-mandiri
sudo ls -l /var/lib/pesan-mandiri/backups/
sudo install -d -m 700 "$INSIDEN/sebelum-pulih"
sudo sh -c "mv /var/lib/pesan-mandiri/pos.db* '$INSIDEN/sebelum-pulih/'"
sudo install -m 600 -o pesan -g pesan /var/lib/pesan-mandiri/backups/pos-20261127.db /var/lib/pesan-mandiri/pos.db
sudo systemctl start pesan-mandiri
pm audit verify
```

Ganti `pos-20261127.db` dengan salinan terakhir sebelum insiden. Perintah `mv` ikut memindahkan file `pos.db-wal` dan `pos.db-shm` lama; file itu tidak boleh tertinggal di samping database hasil pemulihan. Satu menit setelah start, server menjalankan penghapusan data 30 hari lagi, sehingga nama panggilan lama di salinan ikut terhapus. Latihan sebelum go-live: setelah salinan pertama terbentuk (lewat pukul 03.00) dan sebelum ada pesanan sungguhan, jalankan langkah yang sama di server produksi setelah `INSIDEN=/root/latihan-pulih`, lalu masuk sebagai pemilik dan pastikan menu, meja, dan staf masih ada.

### 10.5 Mengganti `POS_PIN_PEPPER`

Mengganti pepper membuat semua PIN tidak berlaku, termasuk PIN pemilik. Sesi yang sudah masuk tetap berlaku sampai dicabut, jadi langkah terakhir wajib.

```sh
openssl rand -base64 32
sudoedit /etc/pesan-mandiri/pesan-mandiri.env      # ganti nilai POS_PIN_PEPPER
sudo systemctl restart pesan-mandiri
pm staff reset-pin --owner --code PEMILIK
```

Lalu pemilik masuk dengan PIN baru, menekan **Keluarkan Semua Perangkat** di **Pengaturan** bagian Keamanan, dan memakai **Atur Ulang PIN** untuk setiap manajer, kasir, dan dapur di bagian Staf. Sampaikan PIN baru langsung ke orangnya, tidak lewat grup.

### 10.6 Mengganti kunci server Midtrans

1. Buat kunci server baru di dashboard Midtrans (bagian Access Keys). Jika dashboard tidak menyediakan penggantian kunci, minta lewat dukungan Midtrans. Langkah di sisi Midtrans mengikuti dokumentasi Midtrans yang berlaku.
2. `sudoedit /etc/pesan-mandiri/pesan-mandiri.env` dan ganti nilai `MIDTRANS_SERVER_KEY`.
3. `sudo systemctl restart pesan-mandiri`.
4. Periksa **Pengaturan** bagian Pembayaran: statusnya "Terhubung" dengan 4 karakter terakhir kunci baru.
5. Buat satu pesanan QRIS bernilai kecil untuk menguji, lalu batalkan lewat void bila perlu.
6. Di dashboard Midtrans, periksa transaksi dan pengembalian dana selama kunci lama bocor.

### 10.7 Mencabut semua sesi staf

Tidak ada perintah server untuk ini; pemilik melakukannya di web: **Pengaturan** bagian Keamanan, **Keluarkan Semua Perangkat**, isi PIN pemilik. Semua sesi di outlet itu kecuali sesi pemilik yang sedang dipakai dicabut, begitu juga semua perangkat yang dikenali, termasuk perangkat pemilik.

## 11. Templat pemberitahuan

Isi bagian dalam kurung kurawal hanya dengan fakta yang sudah dipastikan, lalu hapus kurung kurawalnya.

### 11.1 Pengumuman untuk pembeli

```text
PEMBERITAHUAN INSIDEN DATA PRIBADI
{nama outlet}, {tanggal}

Pada {tanggal dan jam, WIB} kami mengetahui bahwa {uraian singkat kejadian}.

Data yang terungkap: {contoh: nama panggilan dan catatan pesanan yang diisi saat memesan
lewat QR pada tanggal {awal} sampai {akhir}}. Sistem pemesanan kami tidak menyimpan nomor HP,
email, alamat, atau data kartu pembeli.

Kapan dan bagaimana: {waktu mulai dan berakhir, serta cara kejadian sejauh yang sudah dipastikan}.

Yang sudah kami lakukan: {daftar tindakan yang sudah dilakukan, dengan tanggalnya}.

Yang bisa Anda lakukan: {contoh: tidak ada tindakan yang diperlukan. Abaikan pesan yang mengaku
dari {nama outlet} dan meminta pembayaran di luar kasir atau halaman pesanan resmi}.

Pertanyaan atau permintaan penghapusan data: {kontak privasi outlet, sama dengan di halaman /privasi}.

{nama pemilik}
Pemilik {nama outlet}
```

### 11.2 Surat kepada lembaga

```text
Perihal  : Pemberitahuan kegagalan pelindungan data pribadi
Kepada   : {nama lembaga pelindungan data pribadi}

Pengendali Data Pribadi : {nama outlet}, {alamat}, {telepon}, {email}
Prosesor                : {nama operator server}, {kontak}

1. Data pribadi yang terungkap
   {jenis data, perkiraan jumlah pembeli dan staf, rentang tanggal operasional}
2. Kapan dan bagaimana data terungkap
   {jam ke-0, waktu mulai dan berakhir kejadian, penyebab sejauh yang sudah diketahui}
3. Upaya penanganan dan pemulihan
   {tindakan beserta waktunya: penahanan, penggantian kunci, pemulihan data, perbaikan}
4. Pemberitahuan kepada subjek data
   {cara, tempat, dan waktu pengumuman kepada pembeli dan staf}
5. Narahubung
   {nama, jabatan, telepon, email}

Lampiran: catatan insiden {ID insiden}

{kota}, {tanggal}
{tanda tangan}
{nama pemilik}
```

### 11.3 Pesan pertama ke grup tim

```text
INSIDEN {ID insiden}, tingkat {tingkat}
Jam ke-0: {HH.MM} WIB. Batas pemberitahuan: {tanggal dan jam, 72 jam setelah jam ke-0}.
Ringkasan: {satu kalimat}.
Pemimpin: {nama}. Kabar berikutnya: {HH.MM} WIB.
Jangan mengubah apa pun di server dan jangan membagikan foto layar sampai bukti disimpan.
```
