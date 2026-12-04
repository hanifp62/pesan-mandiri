// Customer, Demo Hub, and TV Display view renderers using crates/pos-ui & surface CSS classes.

import { hhmm, longDate, mmss, rupiah } from "../ui/js/format.js";
import { iconSvg } from "./icons.js";
import { qrSvg } from "./qr.js";

export function esc(val) {
  return String(val ?? "").replace(/[&<>"']/g, (ch) => ({
    "&": "&amp;",
    "<": "&lt;",
    ">": "&gt;",
    "\"": "&quot;",
    "'": "&#39;",
  }[ch]));
}

export function monogramText(name) {
  const words = String(name || "PM")
    .replace(/[^A-Za-z0-9\s]/g, " ")
    .trim()
    .split(/\s+/)
    .filter(Boolean);
  if (words.length >= 2) return `${words[0][0]}${words[1][0]}`.toUpperCase();
  return (words[0] || "PM").slice(0, 2).toUpperCase();
}

export function statusMetaFor(status) {
  return {
    awaiting_payment: { label: "Menunggu QRIS", chip: "chip-warning" },
    awaiting_cash: { label: "Menunggu Tunai", chip: "chip-warning" },
    queued: { label: "Masuk Antrean", chip: "chip-info" },
    preparing: { label: "Sedang Disiapkan", chip: "chip-info" },
    ready: { label: "Siap Diambil", chip: "chip-success" },
    picked_up: { label: "Sudah Diambil", chip: "chip-success" },
    cancelled: { label: "Dibatalkan", chip: "chip-danger" },
    voided: { label: "Void", chip: "chip-danger" },
  }[status] || { label: status, chip: "" };
}

export function demoSwitcherBar(currentPath, appVersion) {
  const links = [
    { href: "/", label: "Beranda", match: (p) => p === "/" },
    { href: "/q/demo-meja-5", label: "QR Meja 5", match: (p) => p.startsWith("/q/") || p.startsWith("/o/") || p.startsWith("/pesanan/") },
    { href: "/preorder", label: "Pre-Order Kelas", match: (p) => p.startsWith("/preorder") },
    { href: "/staff/kasir", label: "Kasir", match: (p) => p.startsWith("/staff/kasir") },
    { href: "/staff/antrean", label: "Dapur", match: (p) => p.startsWith("/staff/antrean") },
    { href: "/staff/laporan", label: "Laporan SDG", match: (p) => p.startsWith("/staff/laporan") },
    { href: "/staff/menu", label: "Admin", match: (p) => p.startsWith("/staff/menu") || p.startsWith("/staff/meja") || p.startsWith("/staff/pengaturan") },
    { href: "/tv/demo", label: "Monitor TV", match: (p) => p.startsWith("/tv/") },
  ];
  return `
    <div class="demo-switcher no-print" role="region" aria-label="Navigasi simulasi Pesan Mandiri">
      <span class="demo-switcher-label">Pesan Mandiri v${esc(appVersion)} [Contoh Simulasi]</span>
      <nav class="demo-switcher-links" aria-label="Pindah layar simulasi">
        ${links.map((l) => `<a class="demo-switcher-link" href="${l.href}" data-nav ${l.match(currentPath) ? 'aria-current="page"' : ""}>${esc(l.label)}</a>`).join("")}
      </nav>
    </div>
  `;
}

export function renderLanding(state, appVersion) {
  const pendingCash = state.orders.filter((o) => o.status === "awaiting_cash").length;
  const activeKitchen = state.orders.filter((o) => ["queued", "preparing", "ready"].includes(o.status)).length;
  const activeTables = state.tables.filter((t) => t.active);
  const showcaseIds = [
    "item_mie_goreng",
    "item_ayam_geprek",
    "item_mie_kuah",
    "item_tahu_crispy",
    "item_jeruk_peras",
    "item_kopi_susu",
  ];
  const showcaseItems = showcaseIds
    .map((id) => state.items.find((i) => i.id === id && !i.archived))
    .filter(Boolean);

  return `
    ${demoSwitcherBar("/", appVersion)}
    <main id="main" class="hub-shell" tabindex="-1">
      <section class="hub-hero">
        <div class="hub-hero-head">
          <div class="hub-brand">
            <img class="hub-logo" src="/assets/ui/icons/logo-mark.svg" alt="" width="40" height="40">
            <div>
              <h1 class="text-display">KantinKita · Pesan Mandiri</h1>
              <p class="text-muted">Kantin Tanpa Kertas, Antre Lebih Singkat · SDG 8 &amp; SDG 12 · v${esc(appVersion)}</p>
            </div>
          </div>
          <div class="hub-actions">
            <a class="btn btn-primary btn-lg" href="/q/demo-meja-5" data-nav>${iconSvg("qr")} Menu QR Meja 5</a>
            <a class="btn btn-lg" href="/preorder" data-nav>${iconSvg("clock")} Pre-Order Kelas</a>
            <a class="btn btn-lg" href="/staff/login" data-nav>${iconSvg("cash")} Masuk Staf</a>
          </div>
        </div>
        <p>
          Sistem pemesanan digital gratis tanpa instalasi (PWA) untuk usaha mikro kantin kampus.
          Mendukung QR meja, pre-order slot ambil dari kelas, jalur kasir (tunai &amp; QRIS statis), layar dapur tiga kolom,
          monitor antrean TV bersuara Bahasa Indonesia, serta pencatatan sisa porsi dan rekap dampak SDG 8 &amp; SDG 12.
        </p>
        <div class="hub-actions">
          <a class="btn" href="https://github.com/hanifp62/pesan-mandiri/releases/latest" target="_blank" rel="noopener noreferrer">${iconSvg("download")} Unduh Aplikasi Offline v${esc(appVersion)}</a>
          <a class="btn btn-ghost" href="https://github.com/hanifp62/pesan-mandiri" target="_blank" rel="noopener noreferrer">Lihat Repositori GitHub</a>
          <button type="button" class="btn btn-ghost" data-action="reset-demo">${iconSvg("undo")} Reset Data Simulasi</button>
        </div>
      </section>

      ${showcaseItems.length ? `
        <section class="hub-showcase" aria-labelledby="hub-showcase-title">
          <div class="hub-showcase-head">
            <div>
              <h2 id="hub-showcase-title" class="text-heading-md">Pratinjau Menu ${esc(state.outlet.name)}</h2>
              <p class="text-muted">12 menu lengkap dengan foto, level pedas, dan ketersediaan realtime.</p>
            </div>
            <a class="btn btn-ghost" href="/q/demo-meja-5" data-nav>Lihat Semua Menu ${iconSvg("arrowRight", 16)}</a>
          </div>
          <div class="hub-photo-grid">
            ${showcaseItems.map((item) => `
              <a class="hub-photo-card" href="/q/demo-meja-5" data-nav>
                ${item.photoUrl
                  ? `<img src="${esc(item.photoUrl)}" alt="${esc(item.name)}" width="720" height="540" decoding="async">`
                  : `<span class="monogram">${esc(monogramText(item.name))}</span>`}
                <div class="hub-photo-meta">
                  <span class="hub-photo-name">${esc(item.name)}</span>
                  <span class="hub-photo-price num">${esc(rupiah(item.price))}</span>
                </div>
              </a>
            `).join("")}
          </div>
        </section>
      ` : ""}

      <section class="hub-grid" aria-label="Pilih permukaan simulasi">
        <article class="hub-card">
          <div class="stack stack-sm">
            <div class="hub-card-head">
              <div>
                <h2 class="text-heading-md">1. Web Pelanggan (HP Pembeli)</h2>
                <p class="text-muted">Tanpa login, pilih menu &amp; bayar QRIS atau Tunai</p>
              </div>
              <span class="hub-card-icon">${iconSvg("qr")}</span>
            </div>
            <p>
              Pilih menu dengan foto, level pedas, penyajian, topping, dan catatan. Bayar lewat simulator QRIS untuk langsung masuk antrean,
              atau pilih Tunai untuk mendapatkan kode tagihan yang diproses di layar Kasir.
            </p>
            <div class="hub-table-pills" aria-label="Pilih meja simulasi">
              ${activeTables.slice(0, 5).map((t) => `<a class="btn" href="/q/${esc(t.qrToken)}" data-nav>${esc(t.label)}</a>`).join("")}
            </div>
          </div>
          <div class="hub-actions">
            <a class="btn btn-primary" href="/q/demo-meja-5" data-nav>Buka Meja 5</a>
            <a class="btn" href="/preorder" data-nav>Pre-Order Kelas</a>
            <a class="btn" href="/o/${esc(state.outlet.slug)}" data-nav>Bungkus</a>
            <a class="btn btn-ghost" href="/riwayat" data-nav>Riwayat</a>
          </div>
        </article>

        <article class="hub-card">
          <div class="stack stack-sm">
            <div class="hub-card-head">
              <div>
                <h2 class="text-heading-md">2. Layar Kasir &amp; Pesanan Bungkus</h2>
                <p class="text-muted">${pendingCash} tagihan tunai menunggu</p>
              </div>
              <span class="hub-card-icon">${iconSvg("cash")}</span>
            </div>
            <p>
              Masukkan atau pilih kode tagihan tunai dari meja, tekan tombol nominal cepat untuk menghitung kembalian otomatis,
              atau input pesanan bungkus (take away) langsung dari konter.
            </p>
            <div class="hub-pin-list">
              <span>Akun Kasir: <strong>KASIR</strong> · PIN <strong>222222</strong></span>
            </div>
          </div>
          <div class="hub-actions">
            <button type="button" class="btn btn-primary" data-quick-login="KASIR" data-pin="222222" data-next="/staff/kasir">Masuk Cepat sebagai Kasir</button>
            <a class="btn" href="/staff/login" data-nav>Halaman Login PIN</a>
          </div>
        </article>

        <article class="hub-card">
          <div class="stack stack-sm">
            <div class="hub-card-head">
              <div>
                <h2 class="text-heading-md">3. Papan Antrean Dapur</h2>
                <p class="text-muted">${activeKitchen} tiket aktif di dapur</p>
              </div>
              <span class="hub-card-icon">${iconSvg("pot")}</span>
            </div>
            <p>
              Lihat tiket lunas lengkap dengan opsi dan catatan tanpa harga. Klik Mulai Siapkan, Tandai Siap
              (tersedia tombol Urungkan 5 detik), Panggil Ulang ke TV, atau tandai menu habis secara langsung.
            </p>
            <div class="hub-pin-list">
              <span>Akun Dapur: <strong>DAPUR</strong> · PIN <strong>333333</strong></span>
            </div>
          </div>
          <div class="hub-actions">
            <button type="button" class="btn btn-primary" data-quick-login="DAPUR" data-pin="333333" data-next="/staff/antrean">Masuk Cepat sebagai Dapur</button>
          </div>
        </article>

        <article class="hub-card">
          <div class="stack stack-sm">
            <div class="hub-card-head">
              <div>
                <h2 class="text-heading-md">4. Monitor TV &amp; Admin Pemilik</h2>
                <p class="text-muted">Panggilan suara Indonesia, QR meja &amp; laporan CSV</p>
              </div>
              <span class="hub-card-icon">${iconSvg("tv")}</span>
            </div>
            <p>
              Monitor antrean 16:9 dengan suara panggilan otomatis Bahasa Indonesia (bebas data pribadi pembeli sesuai UU PDP),
              serta backoffice Pemilik untuk kelola menu, foto, cetak QR meja, void ber-PIN, dan ekspor CSV Excel.
            </p>
            <div class="hub-pin-list">
              <span>Akun Pemilik: <strong>PEMILIK</strong> · PIN <strong>111111</strong></span>
            </div>
          </div>
          <div class="hub-actions">
            <a class="btn btn-primary" href="/tv/${esc(state.outlet.slug)}" data-nav>${iconSvg("bell")} Buka Monitor TV</a>
            <button type="button" class="btn" data-quick-login="PEMILIK" data-pin="111111" data-next="/staff/menu">Masuk Cepat Pemilik</button>
          </div>
        </article>
      </section>

      <footer class="cs-footer">
        <a href="/riwayat" data-nav>Riwayat Pesanan di HP Ini</a>
        <a href="/privasi" data-nav>Pemberitahuan Privasi (UU PDP)</a>
      </footer>
    </main>
  `;
}

function customerHeader(state, badgeText) {
  return `
    <div class="demo-banner" role="note">
      <span class="demo-label">Simulasi</span>
      <span>${esc(state.outlet.name)} [Contoh Simulasi]: seluruh transaksi pada situs ini adalah simulasi.</span>
    </div>
    <header class="cs-header">
      <a class="cs-brand" href="/" data-nav aria-label="Beranda ${esc(state.outlet.name)}">
        <span class="monogram" aria-hidden="true">${esc(monogramText(state.outlet.name))}</span>
        <span class="cs-outlet">${esc(state.outlet.name)}</span>
      </a>
      <span class="idb">
        <span class="idb-part">${esc(badgeText)}</span>
      </span>
    </header>
  `;
}

export function renderCustomerMenu(state, { mode, table, pickupSlot = "12.00", cart, checkoutOpen, activeCategoryId, searchQuery = "", appVersion, errorMessage = "" }) {
  const outlet = state.outlet;
  const badgeText = mode === "dine_in" && table ? table.label : mode === "preorder" ? `Pre-Order ${pickupSlot}` : "Bungkus";
  const currentHref = mode === "dine_in" && table ? `/q/${table.qrToken}` : mode === "preorder" ? "/preorder" : `/o/${outlet.slug}`;
  const slots = (state.pickupSlots || []).map((s) => {
    const used = state.orders.filter(
      (o) => o.serviceMode === "preorder" && o.pickupSlot === s.time && !["cancelled", "voided"].includes(o.status)
    ).length;
    return { ...s, used, remaining: Math.max(0, s.quota - used) };
  });
  const visibleItems = state.items.filter((i) => !i.archived);
  const cats = state.categories.filter((c) => visibleItems.some((i) => i.categoryId === c.id));
  const cartQty = cart.reduce((sum, l) => sum + l.qty, 0);
  const cartTotal = cart.reduce((sum, l) => sum + l.lineTotal, 0);
  const readOnly = !outlet.acceptingOrders;
  const normQuery = String(searchQuery || "").trim().toLowerCase();

  if (checkoutOpen) {
    return `
      ${demoSwitcherBar(currentHref, appVersion)}
      ${customerHeader(state, badgeText)}
      <main id="main" class="cs-main checkout page-pad stack stack-lg" tabindex="-1">
        <div class="cluster checkout-head">
          <button type="button" class="btn btn-ghost" data-action="close-checkout">Kembali ke Menu</button>
        </div>
        <h1 class="text-heading-lg">Periksa Pesanan</h1>
        <p class="checkout-context">Layanan: ${esc(badgeText)} · ${esc(outlet.name)}</p>

        ${errorMessage ? `<div class="banner banner-danger" role="alert"><p class="banner-title">Tidak dapat mengirim pesanan</p><div class="banner-body"><p>${esc(errorMessage)}</p></div></div>` : ""}

        ${cart.length === 0 ? `
          <div class="state">
            <span class="state-icon">${iconSvg("bag", 28)}</span>
            <p class="state-title">Keranjang masih kosong</p>
            <p class="state-body">Tambahkan minimal satu menu untuk melanjutkan pembayaran.</p>
            <div class="state-actions">
              <button type="button" class="btn btn-primary" data-action="close-checkout">Pilih Menu</button>
            </div>
          </div>
        ` : `
          <ul class="list-plain stack stack-sm">
            ${cart.map((line, idx) => `
              <li class="cart-line">
                <div>
                  <p class="cart-line-name">${esc(line.name)}</p>
                  ${line.options.length ? `<p class="text-muted">${esc(line.options.map((o) => o.name).join(", "))}</p>` : ""}
                  ${line.note ? `<p class="demo-note-badge">Catatan: ${esc(line.note)}</p>` : ""}
                </div>
                <p class="price num">${esc(rupiah(line.lineTotal))}</p>
                <div class="cart-line-actions">
                  <div class="stepper">
                    <button type="button" class="btn btn-icon" data-cart-dec="${idx}" aria-label="Kurangi ${esc(line.name)}">${iconSvg("minus", 16)}</button>
                    <span class="stepper-value num">${line.qty}</span>
                    <button type="button" class="btn btn-icon" data-cart-inc="${idx}" aria-label="Tambah ${esc(line.name)}">${iconSvg("plus", 16)}</button>
                  </div>
                  <button type="button" class="btn btn-danger-ghost" data-cart-rm="${idx}">${iconSvg("trash", 16)} Hapus</button>
                </div>
              </li>
            `).join("")}
          </ul>

          <form id="checkout-form" class="stack stack-lg" data-service-mode="${esc(mode)}" data-table-token="${esc(table ? table.qrToken : "")}" data-pickup-slot="${esc(mode === "preorder" ? pickupSlot : "")}">
            ${mode === "preorder" ? `
              <fieldset class="fieldset stack stack-sm">
                <legend>Slot Waktu Ambil Pre-Order</legend>
                <div class="hub-table-pills">
                  ${slots.filter((s) => s.remaining > 0).map((s) => `
                    <button type="button" class="btn ${pickupSlot === s.time ? "btn-primary" : ""}" data-select-slot="${esc(s.time)}">
                      ${esc(s.time)} (${s.remaining}/${s.quota})
                    </button>
                  `).join("")}
                </div>
                <p class="field-help">Pesanan masuk dapur otomatis 15 menit sebelum slot. Batas ambil 30 menit setelah siap.</p>
              </fieldset>
            ` : ""}
            <fieldset class="fieldset stack stack-sm">
              <legend>Metode Pembayaran</legend>
              <div class="choice-row">
                <label class="radio-card">
                  <input class="radio-card-input" type="radio" name="paymentMethod" value="qris" ${mode === "preorder" ? "" : "checked"}>
                  <span>${iconSvg("qr")}</span>
                  <span>
                    <span class="radio-card-title">QRIS (Otomatis / Statis)</span>
                    <span class="radio-card-body">MDR 0% usaha mikro BI, tanpa biaya tambahan.</span>
                  </span>
                </label>
                <label class="radio-card">
                  <input class="radio-card-input" type="radio" name="paymentMethod" value="cash" ${mode === "preorder" ? "checked" : ""}>
                  <span>${iconSvg("cash")}</span>
                  <span>
                    <span class="radio-card-title">${mode === "preorder" ? "Bayar di Kasir Saat Ambil" : "Tunai / QRIS di Kasir"}</span>
                    <span class="radio-card-body">Dapatkan kode tagihan 6 karakter untuk konfirmasi di kasir.</span>
                  </span>
                </label>
              </div>
            </fieldset>

            <div class="field">
              <label class="field-label" for="cust-nickname">Nama panggilan (opsional)</label>
              <input class="input" id="cust-nickname" name="nickname" maxlength="40" placeholder="Contoh: Meja sudut" autocomplete="off">
              <p class="field-help">Tidak pernah ditampilkan di layar TV antrean. Terhapus otomatis sesuai kebijakan privasi.</p>
            </div>

            <div class="field">
              <label class="field-label" for="cust-note">Catatan pesanan (opsional)</label>
              <input class="input" id="cust-note" name="orderNote" maxlength="160" placeholder="Contoh: sedotan dipisah" autocomplete="off">
            </div>

            <dl class="totals">
              <div class="totals-row is-fee">
                <dt>Biaya layanan</dt>
                <dd>Rp0</dd>
              </div>
              <div class="totals-row is-total">
                <dt>Total (${cartQty} item)</dt>
                <dd>${esc(rupiah(cartTotal))}</dd>
              </div>
            </dl>

            <div class="checkout-bar">
              <button type="submit" class="btn btn-primary btn-lg btn-block" ${readOnly ? "disabled" : ""}>
                Kirim Pesanan · ${esc(rupiah(cartTotal))}
              </button>
            </div>
          </form>
        `}
      </main>
      <footer class="cs-footer">
        <a href="/riwayat" data-nav>Riwayat Pesanan di HP Ini</a>
        <a href="/privasi" data-nav>Pemberitahuan Privasi</a>
      </footer>
    `;
  }

  let matchedCount = 0;

  return `
    ${demoSwitcherBar(currentHref, appVersion)}
    ${customerHeader(state, badgeText)}
    <main id="main" class="cs-main ${readOnly ? "is-read-only" : ""}" tabindex="-1">
      <div class="menu-banners page-pad">
        ${mode === "preorder" ? `
          <div class="banner banner-info" role="region" aria-label="Pilih slot pre-order dari kelas">
            ${iconSvg("clock")}
            <p class="banner-title">Pre-Order dari Kelas · Slot Ambil ${esc(pickupSlot)}</p>
            <div class="banner-body stack stack-xs">
              <p>Pesan dari kelas, ambil tanpa antre saat jam istirahat. Pilih jam ambil di bawah:</p>
              <div class="hub-table-pills">
                ${slots.filter((s) => s.remaining > 0).map((s) => `
                  <button type="button" class="btn ${pickupSlot === s.time ? "btn-primary" : ""}" data-select-slot="${esc(s.time)}">
                    ${esc(s.time)} (${s.remaining} slot)
                  </button>
                `).join("")}
              </div>
            </div>
          </div>
        ` : ""}
        ${readOnly ? `
          <div class="banner banner-warning" role="status">
            ${iconSvg("clock")}
            <p class="banner-title">Pesanan QR sedang dijeda</p>
            <div class="banner-body"><p>Anda tetap dapat melihat daftar menu. Untuk memesan, silakan langsung ke kasir atau aktifkan kembali di Pengaturan Admin.</p></div>
          </div>
        ` : ""}
      </div>

      <nav class="cat-nav" aria-label="Kategori menu">
        ${cats.map((c, idx) => `
          <a class="cat-chip" href="#cat-${esc(c.id)}" data-cat-jump="${esc(c.id)}" ${(activeCategoryId ? activeCategoryId === c.id : idx === 0) ? 'aria-current="true"' : ""}>
            ${esc(c.name)}
          </a>
        `).join("")}
      </nav>

      <div class="menu-sections page-pad stack stack-lg">
        <h1 class="sr-only">Daftar Menu ${esc(outlet.name)} (${esc(badgeText)})</h1>

        <div class="demo-search-bar" role="search" aria-label="Cari menu">
          <div class="demo-search-field">
            <span class="demo-search-icon" aria-hidden="true">${iconSvg("search", 18)}</span>
            <label class="sr-only" for="cs-menu-search">Cari menu makanan atau minuman</label>
            <input class="input demo-search-input" id="cs-menu-search" type="search" value="${esc(searchQuery)}" placeholder="Cari menu (misal: mie, nasi, kopi)..." autocomplete="off">
          </div>
          <button type="button" class="btn btn-ghost" data-clear-search="customer" ${normQuery ? "" : "hidden"}>Hapus</button>
        </div>

        ${cats.map((c) => {
          const catItems = visibleItems.filter((i) => i.categoryId === c.id);
          const matchingInCat = catItems.filter((i) => !normQuery || `${i.name} ${i.description}`.toLowerCase().includes(normQuery));
          matchedCount += matchingInCat.length;
          return `
            <section class="menu-section" id="cat-${esc(c.id)}" data-menu-section aria-labelledby="title-${esc(c.id)}" ${matchingInCat.length === 0 ? "hidden" : ""}>
              <h2 class="menu-section-title" id="title-${esc(c.id)}">${esc(c.name)}</h2>
              <div class="item-list item-list-grid">
                ${catItems.map((item) => {
                  const isMatch = !normQuery || `${item.name} ${item.description}`.toLowerCase().includes(normQuery);
                  const inCartQty = cart.filter((l) => l.itemId === item.id).reduce((s, l) => s + l.qty, 0);
                  const simpleIdx = item.groupIds.length === 0
                    ? cart.findIndex((l) => l.itemId === item.id && l.optionIds.length === 0 && !l.note)
                    : -1;
                  return `
                    <article class="item-card ${item.available ? "" : "is-soldout"}" data-menu-card data-search-text="${esc(`${item.name} ${item.description}`.toLowerCase())}" ${isMatch ? "" : "hidden"}>
                      <div class="item-card-media" aria-hidden="true">
                        ${item.photoUrl
                          ? `<img src="${esc(item.photoUrl)}" alt="" width="96" height="96" loading="lazy" decoding="async">`
                          : `<span class="monogram">${esc(monogramText(item.name))}</span>`}
                      </div>
                      <div class="item-card-body">
                        <h3 class="item-card-name">
                          <button type="button" class="item-card-open" data-open-detail="${esc(item.id)}">${esc(item.name)}</button>
                        </h3>
                        <p class="item-card-desc">${esc(item.description)}</p>
                        <p class="item-card-meta">~${item.prepMinutes} menit${item.groupIds.length ? " · Pilihan opsi" : ""}</p>
                      </div>
                      <div class="item-card-foot">
                        <span class="item-card-price price num">${esc(rupiah(item.price))}</span>
                        ${item.available ? (
                          simpleIdx >= 0 && !readOnly ? `
                            <div class="stepper" aria-label="Jumlah ${esc(item.name)}">
                              <button type="button" class="btn btn-icon" data-cart-dec="${simpleIdx}" aria-label="Kurangi ${esc(item.name)}">${iconSvg("minus", 16)}</button>
                              <span class="stepper-value num">${cart[simpleIdx].qty}</span>
                              <button type="button" class="btn btn-icon" data-cart-inc="${simpleIdx}" aria-label="Tambah ${esc(item.name)}">${iconSvg("plus", 16)}</button>
                            </div>
                          ` : `
                            <button type="button" class="btn item-card-add" data-open-item="${esc(item.id)}" ${readOnly ? "disabled" : ""}>
                              ${inCartQty > 0 ? `+ Tambah (${inCartQty})` : "+ Tambah"}
                            </button>
                          `
                        ) : `<span class="chip chip-danger">Habis</span>`}
                      </div>
                    </article>
                  `;
                }).join("")}
              </div>
            </section>
          `;
        }).join("")}

        <div id="cs-search-empty" class="state" ${matchedCount === 0 ? "" : "hidden"}>
          <span class="state-icon">${iconSvg("search", 28)}</span>
          <p class="state-title">Menu tidak ditemukan</p>
          <p class="state-body">Tidak ada menu yang cocok dengan kata pencarian tersebut. Coba kata kunci lain atau tampilkan semua menu.</p>
          <div class="state-actions">
            <button type="button" class="btn btn-primary" data-clear-search="customer">Tampilkan Semua Menu</button>
          </div>
        </div>
      </div>

      ${cartQty > 0 ? `
        <div class="cart-bar">
          <button type="button" class="btn btn-primary btn-lg btn-block cart-bar-btn" data-action="open-checkout">
            <span>Lihat Keranjang (${cartQty} item)</span>
            <span class="num">${esc(rupiah(cartTotal))}</span>
          </button>
        </div>
      ` : ""}
    </main>
    <footer class="cs-footer">
      <a href="/riwayat" data-nav>Riwayat Pesanan di HP Ini</a>
      <a href="/privasi" data-nav>Pemberitahuan Privasi</a>
    </footer>
  `;
}

export function renderItemOptionDialog(state, item) {
  const groups = item.groupIds.map((gid) => state.optionGroups.find((g) => g.id === gid)).filter(Boolean);
  const canOrder = item.available && state.outlet.acceptingOrders;
  return `
    <dialog id="pm-item-dialog" class="sheet" aria-labelledby="pm-item-title">
      <div class="sheet-handle" aria-hidden="true"></div>
      <div class="dialog-header">
        <div>
          <h2 id="pm-item-title" class="dialog-title">${esc(item.name)}</h2>
          <div class="sheet-meta-row">
            <p class="sheet-price num">${esc(rupiah(item.price))}</p>
            <span class="text-muted">~${item.prepMinutes} menit</span>
            ${!item.available ? `<span class="chip chip-danger">Habis</span>` : ""}
          </div>
        </div>
        <button type="button" class="btn btn-ghost btn-icon" data-close-dialog aria-label="Tutup">${iconSvg("x")}</button>
      </div>
      <form id="pm-item-form" class="sheet-form" data-item-id="${esc(item.id)}">
        <div class="sheet-body stack stack-md">
          ${item.photoUrl ? `<img class="sheet-photo" src="${esc(item.photoUrl)}" alt="${esc(item.name)}" width="720" height="540" decoding="async">` : ""}
          <p class="text-muted">${esc(item.description)}</p>
          ${groups.map((g) => {
            const isMulti = g.maxSelect > 1;
            const reqLabel = g.minSelect === g.maxSelect ? `Wajib pilih ${g.minSelect}` : `Opsional, maks ${g.maxSelect}`;
            return `
              <fieldset class="fieldset stack stack-sm" data-group-id="${esc(g.id)}" data-min="${g.minSelect}" data-max="${g.maxSelect}">
                <legend>${esc(g.name)} <span class="opt-req">· ${esc(reqLabel)}</span></legend>
                ${g.options.map((opt) => `
                  <label class="opt">
                    <input type="${isMulti ? "checkbox" : "radio"}" name="grp_${esc(g.id)}" value="${esc(opt.id)}" data-delta="${opt.priceDelta}" ${opt.isDefault ? "checked" : ""} ${!canOrder ? "disabled" : ""}>
                    <span class="opt-name">${esc(opt.name)}</span>
                    ${opt.priceDelta > 0 ? `<span class="opt-price num">+${esc(rupiah(opt.priceDelta))}</span>` : ""}
                  </label>
                `).join("")}
              </fieldset>
            `;
          }).join("")}
          <div class="field">
            <label class="field-label" for="pm-item-note">Catatan item (opsional)</label>
            <input class="input" id="pm-item-note" name="note" maxlength="120" placeholder="Contoh: tanpa bawang" ${!canOrder ? "disabled" : ""}>
          </div>
          <p id="pm-item-error" class="field-error" role="alert" hidden></p>
        </div>
        <div class="sheet-footer">
          <div class="cluster u-between u-gap">
            <div class="stepper">
              <button type="button" class="btn btn-icon" data-sheet-dec aria-label="Kurangi jumlah" ${!canOrder ? "disabled" : ""}>${iconSvg("minus", 16)}</button>
              <span class="stepper-value num" id="pm-item-qty">1</span>
              <button type="button" class="btn btn-icon" data-sheet-inc aria-label="Tambah jumlah" ${!canOrder ? "disabled" : ""}>${iconSvg("plus", 16)}</button>
            </div>
            <button type="submit" class="btn btn-primary btn-lg u-grow" id="pm-item-submit" ${!canOrder ? "disabled" : ""}>
              ${!item.available ? "Menu Sedang Habis" : !state.outlet.acceptingOrders ? "Pesanan QR Dijeda" : `Tambahkan · ${esc(rupiah(item.price))}`}
            </button>
          </div>
        </div>
      </form>
    </dialog>
  `;
}

export function renderOrderPage(state, order, appVersion) {
  const outlet = state.outlet;
  const now = Date.now();
  const remaining = Math.max(0, (order.expiresAt || now) - now);
  const statusMeta = statusMetaFor(order.status);
  const stepIndex = { queued: 0, preparing: 1, ready: 2, picked_up: 3 }[order.status] ?? -1;

  const steps = [
    { label: "Pembayaran Lunas & Masuk Antrean", at: order.paidAt },
    { label: "Sedang Disiapkan Dapur", at: order.preparingAt },
    { label: "Pesanan Siap Diambil", at: order.readyAt },
    { label: "Pesanan Diambil", at: order.pickedUpAt },
  ];

  return `
    ${demoSwitcherBar(`/pesanan/${order.publicToken}`, appVersion)}
    ${customerHeader(state, order.tableLabel)}
    <main id="main" class="cs-main order-doc page-pad stack stack-lg" tabindex="-1">
      <div class="hero-wrap">
        <span class="chip ${statusMeta.chip}">${esc(statusMeta.label)}</span>
        ${order.queueCode ? `
          <div class="idb-hero ${order.status === "ready" ? "is-ready" : ""}">
            <span class="idb-hero-caption">Nomor Antrean</span>
            <h1 class="idb-hero-code num">${esc(order.queueCode)}</h1>
          </div>
          <p class="hero-context">${esc(order.tableLabel)} · ${esc(outlet.name)}</p>
        ` : `
          <h1 class="text-heading-lg">${esc(statusMeta.label)}</h1>
          <p class="pay-amount-value num">${esc(rupiah(order.total))}</p>
        `}
      </div>

      ${order.status === "awaiting_payment" ? `
        <section class="bill-panel" aria-label="Pembayaran QRIS Simulasi">
          <p class="payee-name">${esc(outlet.qrisMerchantName)} [Contoh Simulasi]</p>
          ${qrSvg(`QRIS-SIM:${outlet.slug}:${order.billCode}:${order.total}`, { label: `QRIS simulasi untuk tagihan ${order.billCode}` })}
          <p class="countdown num ${remaining < 180000 ? "is-warning" : ""}" data-countdown-until="${order.expiresAt}">
            <span>Batas waktu:</span>
            <span class="countdown-value" data-countdown-value>${esc(mmss(remaining))}</span>
          </p>
          <p class="text-muted">Mode simulasi aktif. Tekan tombol di bawah untuk menyimulasikan pembayaran QRIS berhasil dan mengirim tiket ke Dapur.</p>
          <div class="stack stack-sm u-full">
            <button type="button" class="btn btn-primary btn-lg btn-block" data-qris-settle="${esc(order.publicToken)}">${iconSvg("check")} Simulasikan QRIS Lunas</button>
            <button type="button" class="btn btn-block" data-switch-pay="cash" data-token="${esc(order.publicToken)}">Ganti ke Bayar Tunai di Kasir</button>
            <button type="button" class="btn btn-danger-ghost btn-block" data-qris-fail="${esc(order.publicToken)}">Simulasikan QRIS Gagal</button>
          </div>
        </section>
      ` : ""}

      ${order.status === "awaiting_cash" ? `
        <section class="bill-panel" aria-label="Kode Tagihan Tunai">
          <p class="text-muted">Tunjukkan kode atau QR ini ke kasir untuk membayar tunai:</p>
          <p class="bill-code">${esc(order.billCode)}</p>
          ${qrSvg(order.billCode, { label: `Kode tagihan tunai ${order.billCode}` })}
          <p class="countdown num ${remaining < 180000 ? "is-warning" : ""}" data-countdown-until="${order.expiresAt}">
            <span>Berlaku:</span>
            <span class="countdown-value" data-countdown-value>${esc(mmss(remaining))}</span>
          </p>
          <div class="stack stack-sm u-full">
            <button type="button" class="btn btn-primary btn-block" data-quick-login="KASIR" data-pin="222222" data-next="/staff/kasir?bill=${esc(order.billCode)}">Buka di Layar Kasir untuk Bayar Simulasi</button>
            <button type="button" class="btn btn-block" data-switch-pay="qris" data-token="${esc(order.publicToken)}">Ganti ke QRIS</button>
            <div class="cluster u-center u-gap">
              <button type="button" class="btn btn-ghost" data-extend-bill="${esc(order.publicToken)}">Perpanjang 15 Menit</button>
              <button type="button" class="btn btn-danger-ghost" data-cancel-order="${esc(order.publicToken)}">Batalkan Pesanan</button>
            </div>
          </div>
        </section>
      ` : ""}

      ${stepIndex >= 0 ? `
        <section class="payee stack stack-md" aria-label="Tahap pesanan">
          <h2 class="text-heading-md">Status Pesanan</h2>
          <ol class="steps">
            ${steps.map((s, idx) => {
              const cls = idx < stepIndex ? "is-done" : idx === stepIndex ? "is-current" : "is-upcoming";
              return `
                <li class="step ${cls}" ${idx === stepIndex ? 'aria-current="step"' : ""}>
                  <span class="step-marker" aria-hidden="true">${idx <= stepIndex ? iconSvg("check", 16) : iconSvg("clock", 16)}</span>
                  <span class="step-label">${esc(s.label)}</span>
                  <time class="step-time num">${s.at ? esc(hhmm(s.at, outlet.utcOffsetMinutes)) : "-"}</time>
                </li>
              `;
            }).join("")}
          </ol>
          <div class="cluster u-gap">
            <a class="btn btn-primary" href="/r/${esc(order.publicToken)}" data-nav>${iconSvg("printer")} Lihat Struk Digital</a>
            <a class="btn" href="/tv/${esc(outlet.slug)}" data-nav>${iconSvg("tv")} Lihat di Monitor TV</a>
          </div>
        </section>
      ` : ""}

      <details class="order-details" open>
        <summary>Rincian Pesanan (${order.lines.reduce((s, l) => s + l.qty, 0)} item)</summary>
        <div class="order-lines stack stack-sm">
          ${order.lines.map((l) => `
            <div class="order-line">
              <span class="num">${l.qty}x</span>
              <div class="order-line-main">
                <strong>${esc(l.name)}</strong>
                ${l.options.length ? `<span class="text-muted">${esc(l.options.map((o) => o.name).join(", "))}</span>` : ""}
                ${l.note ? `<span class="demo-note-badge">Catatan: ${esc(l.note)}</span>` : ""}
              </div>
              <span class="num">${esc(rupiah(l.lineTotal))}</span>
            </div>
          `).join("")}
          <div class="totals">
            <div class="cluster u-between">
              <strong>Total</strong>
              <strong class="num">${esc(rupiah(order.total))}</strong>
            </div>
          </div>
          ${order.nickname ? `
            <div class="cluster u-between">
              <span class="text-muted">Nama panggilan: ${esc(order.nickname)}</span>
              <button type="button" class="btn btn-ghost" data-forget-name="${esc(order.publicToken)}">Hapus Nama</button>
            </div>
          ` : ""}
        </div>
      </details>

      <div class="exit-actions cluster u-gap">
        <button type="button" class="btn btn-primary" data-reorder-token="${esc(order.publicToken)}">${iconSvg("repeat", 18)} Pesan Lagi</button>
        <a class="btn" href="${order.tableNumber ? `/q/demo-meja-${order.tableNumber}` : `/o/${esc(outlet.slug)}`}" data-nav>Buka Menu</a>
        <a class="btn btn-ghost" href="/riwayat" data-nav>Riwayat</a>
      </div>
    </main>
    <footer class="cs-footer">
      <a href="/riwayat" data-nav>Riwayat Pesanan di HP Ini</a>
      <a href="/privasi" data-nav>Pemberitahuan Privasi</a>
    </footer>
  `;
}

export function renderReceiptPage(state, order, appVersion) {
  const outlet = state.outlet;
  const statusMeta = statusMetaFor(order.status);
  return `
    ${demoSwitcherBar(`/r/${order.publicToken}`, appVersion)}
    ${customerHeader(state, order.tableLabel)}
    <main id="main" class="cs-main receipt page-pad stack stack-md" tabindex="-1">
      <div class="cluster receipt-actions no-print u-gap">
        <a class="btn btn-ghost" href="/pesanan/${esc(order.publicToken)}" data-nav>Kembali ke Status</a>
        <button type="button" class="btn btn-primary" data-action="print-page">${iconSvg("printer")} Cetak Struk</button>
      </div>
      <section class="payee stack stack-sm" aria-label="Struk digital">
        <h1 class="receipt-outlet">${esc(outlet.name)} [Contoh Simulasi]</h1>
        <dl class="receipt-meta">
          <div class="cluster u-between"><dt>Nomor Antrean</dt><dd class="num">${esc(order.queueCode || "-")}</dd></div>
          <div class="cluster u-between"><dt>Kode Tagihan</dt><dd class="num">${esc(order.billCode)}</dd></div>
          <div class="cluster u-between"><dt>Layanan</dt><dd>${esc(order.tableLabel)}</dd></div>
          <div class="cluster u-between"><dt>Waktu</dt><dd>${esc(longDate(order.paidAt || order.createdAt, outlet.utcOffsetMinutes))} ${esc(hhmm(order.paidAt || order.createdAt, outlet.utcOffsetMinutes))}</dd></div>
          <div class="cluster u-between"><dt>Pembayaran</dt><dd>${esc(order.paymentMethod.toUpperCase())} (${esc(statusMeta.label)})</dd></div>
        </dl>
        <table class="receipt-lines">
          <thead><tr><th>Menu</th><th class="num">Qty</th><th class="num">Subtotal</th></tr></thead>
          <tbody>
            ${order.lines.map((l) => `
              <tr>
                <td>
                  <strong>${esc(l.name)}</strong>
                  ${l.options.length ? `<div class="text-muted">${esc(l.options.map((o) => o.name).join(", "))}</div>` : ""}
                  ${l.note ? `<div class="text-muted">Catatan: ${esc(l.note)}</div>` : ""}
                </td>
                <td class="num">${l.qty}</td>
                <td class="num">${esc(rupiah(l.lineTotal))}</td>
              </tr>
            `).join("")}
          </tbody>
        </table>
        <div class="totals stack stack-2xs">
          <div class="cluster u-between"><strong>Total</strong><strong class="num">${esc(rupiah(order.total))}</strong></div>
          ${order.cashReceived != null ? `<div class="cluster u-between"><span>Tunai Diterima</span><span class="num">${esc(rupiah(order.cashReceived))}</span></div>` : ""}
          ${order.cashChange != null ? `<div class="cluster u-between"><span>Kembalian</span><span class="num">${esc(rupiah(order.cashChange))}</span></div>` : ""}
        </div>
      </section>
    </main>
  `;
}

export function renderHistoryPage(state, tokens, appVersion) {
  const myOrders = tokens
    .map((tok) => state.orders.find((o) => o.publicToken === tok))
    .filter(Boolean);
  const sampleOrders = myOrders.length ? myOrders : state.orders.slice(0, 4);

  return `
    ${demoSwitcherBar("/riwayat", appVersion)}
    ${customerHeader(state, "Riwayat")}
    <main id="main" class="cs-main page-pad stack stack-lg history" tabindex="-1">
      <div class="cluster u-between">
        <h1 class="text-heading-lg">Riwayat Pesanan di Perangkat Ini</h1>
        ${myOrders.length ? `<button type="button" class="btn btn-danger-ghost" data-action="clear-history">Bersihkan</button>` : ""}
      </div>
      ${myOrders.length === 0 ? `<p class="text-muted">Belum ada pesanan baru dari sesi Anda. Di bawah ini contoh pesanan aktif pada simulasi saat ini:</p>` : ""}
      <ul class="list-plain stack stack-sm">
        ${sampleOrders.map((o) => {
          const st = statusMetaFor(o.status);
          return `
            <li>
              <a class="history-entry" href="/pesanan/${esc(o.publicToken)}" data-nav>
                <div class="cluster u-between">
                  <span class="history-code num">${esc(o.queueCode || o.billCode)}</span>
                  <span class="chip ${st.chip}">${esc(st.label)}</span>
                </div>
                <div class="cluster u-between">
                  <span class="history-outlet">${esc(o.tableLabel)} · ${o.lines.reduce((s, l) => s + l.qty, 0)} item</span>
                  <strong class="num">${esc(rupiah(o.total))}</strong>
                </div>
              </a>
            </li>
          `;
        }).join("")}
      </ul>
      <div class="exit-actions">
        <a class="btn btn-primary" href="/q/demo-meja-5" data-nav>Pesan dari Meja 5</a>
      </div>
    </main>
  `;
}

export function renderPrivacyPage(state, appVersion) {
  return `
    ${demoSwitcherBar("/privasi", appVersion)}
    ${customerHeader(state, "Privasi")}
    <main id="main" class="cs-main privacy page-pad stack stack-md" tabindex="-1">
      <h1 class="text-heading-lg">Pemberitahuan Privasi (UU PDP)</h1>
      <p>
        Pesan Mandiri mengumpulkan data seminimal mungkin. Anda dapat memesan tanpa akun, tanpa email, dan tanpa nomor telepon.
      </p>
      <section class="payee stack stack-xs">
        <h2 class="text-heading-md">Perlindungan Nama Panggilan &amp; Catatan</h2>
        <p>Nama panggilan opsional dan catatan pesanan tidak pernah tampil di Monitor TV antrean, laporan harian, ekspor CSV, maupun log audit.</p>
        <p>Pada server produksi offline, nama panggilan dan catatan otomatis terhapus setelah 30 hari sementara pencatatan omzet tetap utuh.</p>
        <p>Pada situs simulasi web ini, data disimpan hanya di penyimpanan lokal browser perangkat Anda dan dapat dihapus kapan saja melalui tombol Reset Data Simulasi.</p>
      </section>
      <p class="text-muted">Kontak privasi outlet: ${esc(state.outlet.privacyContact)}</p>
      <div><a class="btn" href="/" data-nav>Kembali ke Beranda Simulasi</a></div>
    </main>
  `;
}

export function renderTvDisplay(state, { soundUnlocked, muted, volume, panelOpen, voices, selectedVoice }) {
  const outlet = state.outlet;
  const preparing = state.orders
    .filter((o) => o.status === "queued" || o.status === "preparing")
    .sort((a, b) => (a.paidAt || a.createdAt) - (b.paidAt || b.createdAt));
  const ready = state.orders
    .filter((o) => o.status === "ready")
    .sort((a, b) => (a.readyAt || a.paidAt) - (b.readyAt || b.paidAt));

  const liveCall = state.tvCall && ready.some((r) => r.queueCode === state.tvCall.code) ? state.tvCall : null;
  const readyRest = ready.filter((r) => !liveCall || r.queueCode !== liveCall.code);
  const callState = liveCall ? "live" : ready.length ? "idle_after" : "idle_empty";
  const soundLabel = muted ? "Suara dibisukan" : soundUnlocked ? "Suara aktif" : "Suara belum aktif";

  return `
    <div class="tv-stage" id="tv-stage" data-slug="${esc(outlet.slug)}" data-conn="healthy">
      <header class="tv-header" id="tv-header">
        <div class="tv-brand">
          <span class="tv-logo-slot"><span class="tv-monogram" aria-hidden="true">${esc(monogramText(outlet.name))}</span></span>
          <h1 class="tv-outlet">${esc(outlet.name)}</h1>
          <span class="tv-demo">[Contoh Simulasi]</span>
        </div>
        <div class="tv-status">
          <p class="tv-conn"><span class="tv-dot" aria-hidden="true"></span><span>Terhubung</span></p>
          <p class="tv-sound-state">
            <span>${muted || !soundUnlocked ? iconSvg("speakerOff", 18) : iconSvg("speakerOn", 18)}</span>
            <span>${esc(soundLabel)}</span>
          </p>
          <button type="button" class="tv-sound" data-tv-toggle-panel aria-expanded="${panelOpen ? "true" : "false"}">Atur Suara</button>
          <a class="tv-sound demo-tv-home no-print" href="/" data-nav aria-label="Kembali ke Beranda Simulasi">${iconSvg("home", 18)} Beranda</a>
          <button type="button" class="tv-fs" data-tv-fullscreen aria-label="Layar penuh">${iconSvg("fullscreen", 18)}</button>
          <p class="tv-clock" data-clock>${esc(hhmm(Date.now(), outlet.utcOffsetMinutes))}</p>
        </div>
      </header>

      <main class="tv-main" id="main" tabindex="-1">
        <section class="tv-col tv-prep" aria-labelledby="tv-prep-title">
          <div class="tv-col-head">
            <h2 class="tv-col-title" id="tv-prep-title">${iconSvg("pot")} <span>Sedang Disiapkan</span></h2>
            <p class="tv-count">${preparing.length} pesanan</p>
          </div>
          <ol class="tv-list tv-list-prep">
            ${preparing.slice(0, 10).map((o) => `<li class="tv-code tv-code-prep">${esc(o.queueCode)}</li>`).join("")}
          </ol>
          <p class="tv-empty" ${preparing.length ? "hidden" : ""}>Belum ada pesanan yang sedang disiapkan.</p>
        </section>

        <section class="tv-col tv-ready" aria-labelledby="tv-ready-title">
          <div class="tv-col-head">
            <h2 class="tv-col-title" id="tv-ready-title">${iconSvg("bell")} <span>Siap Diambil</span></h2>
            <p class="tv-count">${ready.length} pesanan</p>
          </div>
          <div class="tv-call" data-call="${callState}">
            ${liveCall ? `
              <p class="tv-call-code">${esc(liveCall.code)}</p>
              <div class="tv-call-side">
                <p class="tv-call-label">${liveCall.kind === "recall" ? "Panggilan ulang" : "Dipanggil sekarang"}</p>
                <p class="tv-call-mode">${liveCall.serviceMode === "takeaway" ? `${iconSvg("bag")} <span>Bungkus</span>` : `${iconSvg("fork")} <span>Di Tempat</span>`}</p>
              </div>
            ` : `
              <p class="tv-call-idle">${ready.length ? "Silakan ambil pesanan yang tertera di bawah." : "Belum ada pesanan siap diambil."}</p>
            `}
          </div>
          <ol class="tv-list tv-list-ready">
            ${readyRest.slice(0, 9).map((o) => `<li class="tv-code tv-code-ready">${esc(o.queueCode)}</li>`).join("")}
          </ol>
        </section>
      </main>

      <div class="tv-bottom">
        <ul class="tv-guide">
          <li>${iconSvg("qr", 18)} <span><strong>Pindai QR</strong> di meja untuk memesan</span></li>
          <li>${iconSvg("cash", 18)} <span><strong>Bayar QRIS</strong> atau tunai di kasir</span></li>
          <li>${iconSvg("bell", 18)} <span><strong>Tunggu nomor</strong> dipanggil di layar ini</span></li>
        </ul>

        ${!soundUnlocked ? `
          <div class="tv-island tv-unlock">
            <p class="tv-unlock-text"><strong>Aktifkan suara panggilan.</strong> Browser memerlukan satu klik agar bel dan suara Bahasa Indonesia berbunyi otomatis.</p>
            <div class="tv-actions">
              <button type="button" class="btn btn-primary btn-lg" data-tv-unlock>${iconSvg("speakerOn")} Aktifkan Suara</button>
              <button type="button" class="btn btn-lg" data-tv-silent>Mode Senyap</button>
            </div>
          </div>
        ` : ""}

        ${panelOpen ? `
          <section class="tv-panel" aria-label="Pengaturan suara TV">
            <div class="tv-field">
              <label for="tv-volume">Volume</label>
              <select class="select" id="tv-volume" data-tv-volume>
                ${[20, 40, 60, 80, 100].map((v) => `<option value="${v}" ${volume === v ? "selected" : ""}>${v}%</option>`).join("")}
              </select>
            </div>
            <div class="tv-field">
              <label for="tv-voice">Suara Bahasa Indonesia</label>
              <select class="select" id="tv-voice" data-tv-voice>
                ${voices.length === 0 ? `<option value="">Bel saja (suara id-ID tidak tersedia)</option>` : voices.map((v) => `<option value="${esc(v.name)}" ${selectedVoice === v.name ? "selected" : ""}>${esc(v.name)} (${esc(v.lang)})</option>`).join("")}
              </select>
            </div>
            <div class="tv-actions">
              <button type="button" class="btn btn-primary btn-lg" data-tv-test>${iconSvg("bell")} Tes Suara</button>
              <button type="button" class="btn btn-lg" data-tv-mute>${muted ? "Nyalakan Suara" : "Bisukan"}</button>
              <button type="button" class="btn btn-ghost btn-lg" data-tv-toggle-panel>Tutup</button>
            </div>
          </section>
        ` : ""}
      </div>
    </div>
  `;
}
