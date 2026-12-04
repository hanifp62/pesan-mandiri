// Staff and Admin Backoffice view renderers built on crates/pos-ui ops.css, staff.css & admin.css.

import { hhmm, mmss, rupiah } from "../ui/js/format.js";
import { iconSvg } from "./icons.js";
import { qrSvg } from "./qr.js";
import { demoSwitcherBar, esc, monogramText, statusMetaFor } from "./views-customer.js";

const ROLE_LABELS = {
  owner: "Pemilik",
  manager: "Manajer",
  cashier: "Kasir",
  kitchen: "Dapur",
};

const NAV_AREAS = [
  { key: "kasir", label: "Kasir", title: "Kasir", href: "/staff/kasir", icon: "cash", roles: ["owner", "manager", "cashier"] },
  { key: "antrean", label: "Antrean", title: "Antrean Dapur", href: "/staff/antrean", icon: "pot", roles: ["owner", "manager", "cashier", "kitchen"] },
  { key: "menu", label: "Menu", title: "Menu", href: "/staff/menu", icon: "fork", roles: ["owner", "manager"] },
  { key: "meja", label: "Meja", title: "Meja & QR", href: "/staff/meja", icon: "qr", roles: ["owner", "manager"] },
  { key: "laporan", label: "Laporan", title: "Laporan Harian", href: "/staff/laporan", icon: "chart", roles: ["owner", "manager"] },
  { key: "pengaturan", label: "Pengaturan", title: "Pengaturan", href: "/staff/pengaturan", icon: "gear", roles: ["owner", "manager"] },
];

export function renderStaffLogin(state, { nextPath, errorMessage = "", appVersion }) {
  return `
    ${demoSwitcherBar("/staff/login", appVersion)}
    <main id="main" class="bare-main" tabindex="-1">
      <div class="bare-card lg-card stack stack-lg">
        <div class="lg-brand">
          <img src="/assets/ui/icons/logo-mark.svg" alt="" width="36" height="36">
          <div>
            <h1 class="text-heading-lg">Masuk Staf</h1>
            <p class="lg-outlet">${esc(state.outlet.name)} [Contoh Simulasi]</p>
          </div>
        </div>

        ${errorMessage ? `<div class="banner banner-danger" role="alert"><p class="banner-title">Gagal masuk</p><div class="banner-body"><p>${esc(errorMessage)}</p></div></div>` : ""}

        <form id="staff-login-form" class="lg-form stack stack-md" data-next="${esc(nextPath || "")}">
          <div class="field">
            <label class="field-label" for="login-code">Kode Staf</label>
            <input class="input" id="login-code" name="code" required autocomplete="off" placeholder="PEMILIK, KASIR, atau DAPUR">
          </div>
          <div class="field">
            <label class="field-label" for="login-pin">PIN (6 digit)</label>
            <input class="input" id="login-pin" name="pin" type="password" inputmode="numeric" maxlength="6" required autocomplete="off" placeholder="Masukkan 6 digit PIN">
          </div>
          <button type="submit" class="btn btn-primary btn-lg btn-block">Masuk</button>
        </form>

        <section class="stack stack-sm" aria-label="Pilih cepat akun demo">
          <p class="text-muted">Akun simulasi siap pakai (klik untuk masuk langsung):</p>
          <div class="hub-actions">
            <button type="button" class="btn" data-quick-login="PEMILIK" data-pin="111111" data-next="${esc(nextPath || "/staff/menu")}">Pemilik (111111)</button>
            <button type="button" class="btn" data-quick-login="KASIR" data-pin="222222" data-next="${esc(nextPath || "/staff/kasir")}">Kasir (222222)</button>
            <button type="button" class="btn" data-quick-login="DAPUR" data-pin="333333" data-next="${esc(nextPath || "/staff/antrean")}">Dapur (333333)</button>
          </div>
        </section>

        <div><a class="btn btn-ghost" href="/" data-nav>Kembali ke Beranda Simulasi</a></div>
      </div>
    </main>
  `;
}

export function renderStaffShell(state, staff, areaKey, bodyHtml, { theme, appVersion }) {
  const outlet = state.outlet;
  const areas = staff.role === "kitchen" ? [] : NAV_AREAS.filter((a) => a.roles.includes(staff.role));
  const currentArea = NAV_AREAS.find((a) => a.key === areaKey) || NAV_AREAS[0];
  const pendingCash = state.orders.filter((o) => o.status === "awaiting_cash").length;
  const queuedTickets = state.orders.filter((o) => o.status === "queued").length;

  const badgeFor = (key) => {
    if (key === "kasir" && pendingCash > 0) return pendingCash;
    if (key === "antrean" && queuedTickets > 0) return queuedTickets;
    return 0;
  };

  const navLinkHtml = (area) => {
    const count = badgeFor(area.key);
    const active = area.key === areaKey;
    return `
      <a class="ss-nav-link" href="${area.href}" data-nav ${active ? 'aria-current="page"' : ""}>
        <span class="ss-nav-icon">${iconSvg(area.icon)}</span>
        <span class="ss-nav-label">${esc(area.label)}</span>
        ${count > 0 ? ` <span class="count-badge" aria-hidden="true">${count}</span>` : ""}
      </a>
    `;
  };

  const isAdmin = ["menu", "meja", "laporan", "pengaturan"].includes(areaKey);

  return `
    ${demoSwitcherBar(currentArea.href, appVersion)}
    <div class="demo-banner no-print" role="note">
      <span class="demo-label">Simulasi</span>
      <span>${esc(outlet.name)} [Contoh Simulasi]: seluruh transaksi pada situs ini adalah simulasi.</span>
    </div>
    <div class="ss-layout ${areas.length ? "has-nav has-sidebar" : ""} ${isAdmin ? "adm" : ""}">
      ${areas.length ? `
        <nav class="ss-rail" aria-label="Navigasi staf">
          <ul class="ss-nav-list" role="list">
            ${areas.map((a) => `<li>${navLinkHtml(a)}</li>`).join("")}
          </ul>
        </nav>
      ` : ""}
      <div class="ss-col">
        <header class="ss-header">
          <div class="ss-heading">
            <h1 class="ss-title" tabindex="-1">${esc(currentArea.title)}</h1>
            <span class="ss-outlet">${esc(outlet.name)}</span>
          </div>
          <div class="ss-context">
            <span class="chip chip-warning">${iconSvg("flask", 14)} Mode Simulasi</span>
            ${!outlet.acceptingOrders ? `<span class="chip chip-warning">Pesanan QR Ditutup</span>` : ""}
            <time class="ss-clock" data-clock>${esc(hhmm(Date.now(), outlet.utcOffsetMinutes))}</time>
          </div>
          <div class="ss-status">
            <span class="chip chip-success conn-chip">${iconSvg("wifi", 14)} <span>Terhubung</span></span>
            <details class="ss-user">
              <summary class="btn btn-ghost" aria-label="Menu akun ${esc(staff.name)}">
                ${iconSvg("user")}
                <span class="ss-user-short truncate">${esc(staff.name)}</span>
                ${iconSvg("caretDown", 14)}
              </summary>
              <div class="ss-user-panel">
                <div class="ss-user-who">
                  <span class="ss-user-name">${esc(staff.name)}</span>
                  <span class="ss-user-role">${esc(ROLE_LABELS[staff.role] || staff.role)} · ${esc(outlet.name)}</span>
                </div>
                <label class="switch ss-menu-link">
                  <input class="switch-input" type="checkbox" role="switch" data-theme-toggle ${theme === "dark" ? "checked" : ""}>
                  <span class="switch-label">Mode Gelap</span>
                </label>
                <a class="ss-menu-link" href="/tv/${esc(outlet.slug)}" data-nav>${iconSvg("tv", 18)} Monitor TV</a>
                <button type="button" class="ss-menu-link" data-action="staff-logout">${iconSvg("signOut", 18)} Keluar</button>
              </div>
            </details>
          </div>
        </header>
        <main id="main" class="ss-main" tabindex="-1">${bodyHtml}</main>
      </div>
    </div>
    ${areas.length ? `
      <nav class="ss-bottom" aria-label="Navigasi staf mobile">
        ${areas.slice(0, 4).map((a) => navLinkHtml(a)).join("")}
      </nav>
    ` : ""}
  `;
}

export function renderKasirBody(state, staff, { tab, selectedBillCode, billQuery, cashInput, counterCart, counterPayment, kasirSearch = "", lastPaidOrder, errorMessage = "" }) {
  const pendingBills = state.orders
    .filter((o) => o.status === "awaiting_cash")
    .sort((a, b) => a.createdAt - b.createdAt);
  const selectedBill = pendingBills.find((o) => o.billCode === selectedBillCode) || pendingBills[0] || null;
  const effectiveCash = cashInput !== "" ? cashInput : selectedBill ? String(selectedBill.total) : "";
  const parsedCash = Math.trunc(Number(effectiveCash) || 0);
  const change = selectedBill ? parsedCash - selectedBill.total : 0;
  const changeKind = change < 0 ? "short" : change === 0 ? "exact" : "enough";

  const activeItems = state.items.filter((i) => !i.archived && i.available);
  const normSearch = String(kasirSearch || "").trim().toLowerCase();
  const visibleCounterItems = activeItems.filter((i) => !normSearch || `${i.name} ${i.description}`.toLowerCase().includes(normSearch));
  const counterTotal = counterCart.reduce((s, l) => s + l.lineTotal, 0);
  const counterQty = counterCart.reduce((s, l) => s + l.qty, 0);

  return `
    <div class="ks">
      ${errorMessage ? `<div class="banner banner-danger" role="alert"><p class="banner-title">Periksa input kasir</p><div class="banner-body"><p>${esc(errorMessage)}</p></div></div>` : ""}

      ${lastPaidOrder ? `
        <div class="banner banner-success" role="status">
          ${iconSvg("check")}
          <p class="banner-title">Pembayaran berhasil · Nomor Antrean ${esc(lastPaidOrder.queueCode)}</p>
          <div class="banner-body cluster u-gap">
            <span>${esc(lastPaidOrder.tableLabel)} · Total ${esc(rupiah(lastPaidOrder.total))}${lastPaidOrder.cashChange != null ? ` · Kembalian ${esc(rupiah(lastPaidOrder.cashChange))}` : ""}</span>
            <a class="btn" href="/r/${esc(lastPaidOrder.publicToken)}" data-nav>${iconSvg("printer")} Cetak Struk</a>
            <a class="btn btn-ghost" href="/staff/antrean" data-nav>Lihat di Dapur</a>
          </div>
        </div>
      ` : ""}

      <div class="ks-tabs" role="tablist" aria-label="Mode kerja kasir">
        <button type="button" class="ks-tab" role="tab" aria-selected="${tab === "bills" ? "true" : "false"}" data-kasir-tab="bills">
          Tagihan Tunai <span class="ks-tab-note">(${pendingBills.length} menunggu)</span>
        </button>
        <button type="button" class="ks-tab" role="tab" aria-selected="${tab === "bungkus" ? "true" : "false"}" data-kasir-tab="bungkus">
          Pesanan Bungkus <span class="ks-tab-note">${counterQty > 0 ? `(${counterQty} item)` : "(Konter)"}</span>
        </button>
      </div>

      ${tab === "bills" ? `
        <div class="demo-kasir-grid">
          <section class="ks-work">
            <form id="kasir-lookup-form" class="ks-scan adm-card">
              <label class="field-label" for="ks-code">Pindai atau ketik kode tagihan tunai (6 karakter)</label>
              <div class="ks-scan-row">
                <input class="input" id="ks-code" name="bill" value="${esc(billQuery)}" placeholder="Contoh: B4K-9M2" autocomplete="off">
                <div class="ks-scan-actions">
                  <button type="submit" class="btn btn-primary btn-lg">Cari Kode Tagihan</button>
                  <a class="btn" href="/q/demo-meja-5" data-nav>Buat Pesanan Pelanggan Baru</a>
                </div>
              </div>
            </form>

            <section class="ks-list" aria-labelledby="ks-pending-title">
              <div class="ks-list-head">
                <h2 class="text-heading-md" id="ks-pending-title">Tagihan Tunai Menunggu (${pendingBills.length})</h2>
                <span class="text-muted">Klik tagihan untuk memproses pembayaran</span>
              </div>
              ${pendingBills.length === 0 ? `
                <div class="adm-card">
                  <p class="text-heading-md">Tidak ada tagihan tunai yang menunggu</p>
                  <p class="text-muted">Pesanan tunai dari QR meja akan langsung muncul di sini. Anda juga dapat membuat pesanan bungkus pada tab sebelah.</p>
                </div>
              ` : `
                <div class="ks-bills">
                  ${pendingBills.map((o) => `
                    <button type="button" class="ks-bill" data-select-bill="${esc(o.billCode)}" ${selectedBill && selectedBill.billCode === o.billCode ? 'aria-current="true"' : ""}>
                      <div class="ks-bill-top">
                        <span class="ks-bill-code">${esc(o.billCode)}</span>
                        <strong class="num">${esc(rupiah(o.total))}</strong>
                      </div>
                      <div class="ks-bill-bottom">
                        <span class="ks-bill-meta">${esc(o.tableLabel)} · ${o.lines.reduce((s, l) => s + l.qty, 0)} item</span>
                        <span class="ks-bill-meta num">${esc(hhmm(o.createdAt, state.outlet.utcOffsetMinutes))}</span>
                      </div>
                    </button>
                  `).join("")}
                </div>
              `}
            </section>
          </section>

          <section class="adm-card" aria-label="Panel terima pembayaran tunai">
            ${selectedBill ? `
              <div class="cluster u-between">
                <div>
                  <h2 class="adm-card-title">Tagihan ${esc(selectedBill.billCode)}</h2>
                  <p class="text-muted">${esc(selectedBill.tableLabel)} · ${selectedBill.lines.reduce((s, l) => s + l.qty, 0)} item</p>
                </div>
                <span class="chip chip-warning">Tunai</span>
              </div>
              <ul class="list-plain stack stack-xs">
                ${selectedBill.lines.map((l) => `
                  <li class="cluster u-between">
                    <span><strong>${l.qty}x</strong> ${esc(l.name)}${l.options.length ? ` (${esc(l.options.map((o) => o.name).join(", "))})` : ""}</span>
                    <span class="num">${esc(rupiah(l.lineTotal))}</span>
                  </li>
                `).join("")}
              </ul>
              <div class="totals">
                <div class="cluster u-between">
                  <strong>Total Tagihan</strong>
                  <strong class="num text-heading-lg">${esc(rupiah(selectedBill.total))}</strong>
                </div>
              </div>
              <form id="kasir-pay-form" class="stack stack-md" data-bill-code="${esc(selectedBill.billCode)}">
                <div class="field">
                  <label class="field-label" for="ks-cash-input">Uang Diterima (Rp)</label>
                  <input class="input num" id="ks-cash-input" name="cash" type="number" min="${selectedBill.total}" step="500" value="${esc(effectiveCash)}" required>
                </div>
                <div class="demo-tender-row" aria-label="Nominal uang cepat">
                  <button type="button" class="btn" data-set-cash="${selectedBill.total}">Uang Pas (${esc(rupiah(selectedBill.total))})</button>
                  <button type="button" class="btn" data-set-cash="20000">Rp20.000</button>
                  <button type="button" class="btn" data-set-cash="50000">Rp50.000</button>
                  <button type="button" class="btn" data-set-cash="100000">Rp100.000</button>
                </div>
                <div class="ks-change" id="ks-change-box" data-kind="${changeKind}" aria-live="polite">
                  <span class="ks-change-note" id="ks-change-note">${change < 0 ? "Uang diterima belum cukup" : change === 0 ? "Uang pas, tidak ada kembalian" : "Kembalian untuk pembeli"}</span>
                  <strong class="ks-change-title num" id="ks-change-display">${change >= 0 ? esc(rupiah(change)) : `Kurang ${esc(rupiah(Math.abs(change)))}`}</strong>
                </div>
                <div class="stack stack-sm">
                  <button type="submit" class="btn btn-primary btn-lg btn-block" ${change < 0 ? "disabled" : ""}>
                    ${iconSvg("check")} Lunas Tunai &amp; Terbitkan Antrean
                  </button>
                  <button type="button" class="btn btn-lg btn-block" data-confirm-static-qris="${esc(selectedBill.billCode)}">
                    ${iconSvg("qr")} Lunas QRIS Statis Kantin (MDR 0%)
                  </button>
                </div>
              </form>
            ` : `
              <p class="text-heading-md">Pilih tagihan di sebelah kiri</p>
              <p class="text-muted">Tagihan tunai pelanggan yang belum dibayar akan tampil di sini.</p>
            `}
          </section>
        </div>
      ` : `
        <div class="demo-kasir-grid">
          <section class="stack stack-md" aria-label="Katalog cepat pesanan bungkus">
            <div class="cluster u-between">
              <h2 class="text-heading-md">Pilih Menu Bungkus (Take Away)</h2>
              <span class="text-muted">${activeItems.length} menu tersedia</span>
            </div>
            <div class="demo-search-bar" role="search" aria-label="Cari menu bungkus">
              <div class="demo-search-field">
                <span class="demo-search-icon" aria-hidden="true">${iconSvg("search", 18)}</span>
                <label class="sr-only" for="ks-menu-search">Cari menu bungkus</label>
                <input class="input demo-search-input" id="ks-menu-search" type="search" value="${esc(kasirSearch)}" placeholder="Cari menu cepat..." autocomplete="off">
              </div>
              <button type="button" class="btn btn-ghost" data-clear-search="kasir" ${normSearch ? "" : "hidden"}>Hapus</button>
            </div>
            <div class="demo-tile-grid">
              ${activeItems.map((item) => {
                const isMatch = !normSearch || `${item.name} ${item.description}`.toLowerCase().includes(normSearch);
                const qtyInCart = counterCart.filter((l) => l.itemId === item.id).reduce((s, l) => s + l.qty, 0);
                return `
                  <button type="button" class="item-tile demo-tile-photo" data-counter-add="${esc(item.id)}" data-ks-tile data-search-text="${esc(`${item.name} ${item.description}`.toLowerCase())}" ${isMatch ? "" : "hidden"}>
                    ${item.photoUrl
                      ? `<img class="demo-tile-thumb" src="${esc(item.photoUrl)}" alt="" width="52" height="52" decoding="async">`
                      : `<span class="monogram demo-tile-thumb-mono" aria-hidden="true">${esc(monogramText(item.name))}</span>`}
                    <span class="demo-tile-text">
                      <span class="demo-tile-top">
                        <span class="item-tile-name">${esc(item.name)}</span>
                        ${qtyInCart > 0 ? `<span class="chip chip-info">${qtyInCart}</span>` : ""}
                      </span>
                      <span class="item-tile-price num">${esc(rupiah(item.price))}</span>
                    </span>
                  </button>
                `;
              }).join("")}
            </div>
            <div id="ks-search-empty" class="adm-card" ${visibleCounterItems.length === 0 ? "" : "hidden"}>
              <p class="text-heading-md">Menu tidak ditemukan</p>
              <p class="text-muted">Tidak ada menu tersedia yang cocok dengan pencarian Anda.</p>
              <div><button type="button" class="btn" data-clear-search="kasir">Tampilkan Semua</button></div>
            </div>
          </section>

          <section class="adm-card" aria-label="Keranjang pesanan bungkus">
            <h2 class="adm-card-title">Keranjang Bungkus (${counterQty} item)</h2>
            ${counterCart.length === 0 ? `
              <p class="text-muted">Ketuk ubin menu di sebelah kiri untuk menambahkan ke pesanan bungkus.</p>
            ` : `
              <ul class="list-plain stack stack-sm">
                ${counterCart.map((l, idx) => `
                  <li class="ks-cart-line">
                    <div class="ks-line-top">
                      <div>
                        <strong>${esc(l.name)}</strong>
                        ${l.options.length ? `<div class="text-muted">${esc(l.options.map((o) => o.name).join(", "))}</div>` : ""}
                      </div>
                      <span class="num">${esc(rupiah(l.lineTotal))}</span>
                    </div>
                    <div class="cluster u-between">
                      <div class="stepper">
                        <button type="button" class="btn btn-icon" data-counter-dec="${idx}" aria-label="Kurangi ${esc(l.name)}">${iconSvg("minus", 16)}</button>
                        <span class="stepper-value num">${l.qty}</span>
                        <button type="button" class="btn btn-icon" data-counter-inc="${idx}" aria-label="Tambah ${esc(l.name)}">${iconSvg("plus", 16)}</button>
                      </div>
                      <button type="button" class="btn btn-danger-ghost btn-icon" data-counter-rm="${idx}" aria-label="Hapus ${esc(l.name)}">${iconSvg("trash", 16)}</button>
                    </div>
                  </li>
                `).join("")}
              </ul>
              <div class="totals">
                <div class="cluster u-between">
                  <strong>Total Bungkus</strong>
                  <strong class="num text-heading-lg">${esc(rupiah(counterTotal))}</strong>
                </div>
              </div>
              <form id="kasir-counter-form" class="stack stack-md">
                <div class="demo-tender-row">
                  <label class="radio-card"><input class="radio-card-input" type="radio" name="counterPay" value="cash" ${counterPayment === "cash" ? "checked" : ""}> <span>${iconSvg("cash")}</span> <span class="radio-card-title">Tunai</span></label>
                  <label class="radio-card"><input class="radio-card-input" type="radio" name="counterPay" value="qris" ${counterPayment === "qris" ? "checked" : ""}> <span>${iconSvg("qr")}</span> <span class="radio-card-title">QRIS</span></label>
                </div>
                <button type="submit" class="btn btn-primary btn-lg btn-block">${iconSvg("check")} Buat &amp; Kirim ke Dapur · ${esc(rupiah(counterTotal))}</button>
              </form>
            `}
          </section>
        </div>
      `}
    </div>
  `;
}

export function renderAntreanBody(state, { stockDrawerOpen, soundEnabled }) {
  const now = Date.now();
  const queued = state.orders.filter((o) => o.status === "queued").sort((a, b) => (a.paidAt || a.createdAt) - (b.paidAt || b.createdAt));
  const preparing = state.orders.filter((o) => o.status === "preparing").sort((a, b) => (a.preparingAt || a.paidAt) - (b.preparingAt || b.paidAt));
  const ready = state.orders.filter((o) => o.status === "ready").sort((a, b) => (b.readyAt || b.paidAt) - (a.readyAt || a.paidAt));
  const activeItems = state.items.filter((i) => !i.archived);

  const ticketHtml = (o) => {
    const startMs = o.paidAt || o.createdAt;
    const elapsedMs = Math.max(0, now - startMs);
    const slaClass = elapsedMs > 15 * 60 * 1000 ? "sla-crit" : elapsedMs > 10 * 60 * 1000 ? "sla-warn" : "";
    const canUndo = o.status === "ready" && o.undoUntil && now < o.undoUntil;
    const undoSec = canUndo ? Math.ceil((o.undoUntil - now) / 1000) : 0;

    return `
      <article class="ticket ${slaClass}">
        <header class="ticket-head">
          <div class="cluster u-between u-full">
            <strong class="text-heading-lg num">${esc(o.queueCode)}</strong>
            <span class="chip">${esc(o.tableLabel)}</span>
            <span class="text-muted num" data-elapsed-from="${startMs}">${esc(mmss(elapsedMs))}</span>
          </div>
        </header>
        <div class="ticket-body stack stack-xs">
          <ul class="list-plain stack stack-xs">
            ${o.lines.map((l) => `
              <li>
                <strong>${l.qty}x ${esc(l.name)}</strong>
                ${l.options.length ? `<div class="text-muted">${esc(l.options.map((op) => op.name).join(", "))}</div>` : ""}
                ${l.note ? `<div class="demo-note-badge">Catatan: ${esc(l.note)}</div>` : ""}
              </li>
            `).join("")}
          </ul>
          ${o.orderNote ? `<p class="demo-note-badge">Catatan pesanan: ${esc(o.orderNote)}</p>` : ""}
        </div>
        <footer class="ticket-foot stack stack-xs">
          ${canUndo ? `
            <div class="demo-undo-bar" data-undo-until="${o.undoUntil}">
              <span data-undo-text>Baru ditandai siap (${undoSec} dtk)</span>
              <button type="button" class="btn" data-kitchen-undo="${esc(o.id)}">${iconSvg("undo", 16)} Urungkan</button>
            </div>
          ` : ""}
          ${o.status === "queued" ? `
            <button type="button" class="btn btn-primary btn-lg btn-block" data-kitchen-next="${esc(o.id)}" data-target="preparing">Mulai Siapkan</button>
          ` : ""}
          ${o.status === "preparing" ? `
            <button type="button" class="btn btn-primary btn-lg btn-block" data-kitchen-next="${esc(o.id)}" data-target="ready">${iconSvg("bell")} Tandai Siap &amp; Panggil TV</button>
          ` : ""}
          ${o.status === "ready" ? `
            <div class="cluster u-gap">
              <button type="button" class="btn u-grow" data-kitchen-recall="${esc(o.id)}">${iconSvg("speakerOn", 18)} Panggil Ulang</button>
              <button type="button" class="btn btn-primary u-grow" data-kitchen-next="${esc(o.id)}" data-target="picked_up">${iconSvg("check", 18)} Sudah Diambil</button>
            </div>
          ` : ""}
        </footer>
      </article>
    `;
  };

  return `
    <div class="stack stack-lg">
      <div class="adm-toolbar">
        <p class="adm-lede">Tiket lunas masuk otomatis tanpa menampilkan harga. Perubahan status langsung tampil di Monitor TV.</p>
        <div class="cluster adm-actions">
          <button type="button" class="btn" data-kitchen-sound>${soundEnabled ? iconSvg("speakerOn", 18) : iconSvg("speakerOff", 18)} ${soundEnabled ? "Bel Dapur Aktif" : "Aktifkan Bel Dapur"}</button>
          <button type="button" class="btn ${stockDrawerOpen ? "btn-primary" : ""}" data-toggle-stock>Kelola Menu Habis (${activeItems.filter((i) => !i.available).length})</button>
        </div>
      </div>

      ${stockDrawerOpen ? `
        <section class="adm-card" aria-label="Status ketersediaan menu dapur">
          <div class="cluster u-between">
            <h2 class="adm-card-title">Status Menu Habis (Sinkron Realtime ke Pelanggan)</h2>
            <button type="button" class="btn btn-ghost" data-toggle-stock>Tutup</button>
          </div>
          <div class="demo-tile-grid">
            ${activeItems.map((i) => `
              <button type="button" class="item-tile demo-tile-photo" data-toggle-avail="${esc(i.id)}">
                ${i.photoUrl
                  ? `<img class="demo-tile-thumb" src="${esc(i.photoUrl)}" alt="" width="52" height="52" decoding="async">`
                  : `<span class="monogram demo-tile-thumb-mono" aria-hidden="true">${esc(monogramText(i.name))}</span>`}
                <span class="demo-tile-text">
                  <span class="item-tile-name">${esc(i.name)}</span>
                  <span class="chip ${i.available ? "chip-success" : "chip-danger"}">${i.available ? "Tersedia" : "Habis"}</span>
                </span>
              </button>
            `).join("")}
          </div>
        </section>
      ` : ""}

      <div class="demo-board">
        <section class="demo-board-col" aria-labelledby="col-queued">
          <div class="demo-col-head">
            <h2 class="text-heading-md" id="col-queued">Antre</h2>
            <span class="chip chip-info">${queued.length}</span>
          </div>
          ${queued.length ? queued.map(ticketHtml).join("") : `<div class="adm-card"><p class="text-muted">Tidak ada tiket baru di antrean.</p></div>`}
        </section>

        <section class="demo-board-col" aria-labelledby="col-preparing">
          <div class="demo-col-head">
            <h2 class="text-heading-md" id="col-preparing">Sedang Disiapkan</h2>
            <span class="chip chip-warning">${preparing.length}</span>
          </div>
          ${preparing.length ? preparing.map(ticketHtml).join("") : `<div class="adm-card"><p class="text-muted">Belum ada pesanan yang sedang dimasak.</p></div>`}
        </section>

        <section class="demo-board-col" aria-labelledby="col-ready">
          <div class="demo-col-head">
            <h2 class="text-heading-md" id="col-ready">Siap Diambil</h2>
            <span class="chip chip-success">${ready.length}</span>
          </div>
          ${ready.length ? ready.map(ticketHtml).join("") : `<div class="adm-card"><p class="text-muted">Belum ada pesanan siap diambil.</p></div>`}
        </section>
      </div>
    </div>
  `;
}

export function renderAdminMenuBody(state, { selectedCategoryId, showArchived, admSearch = "" }) {
  const allItems = state.items.filter((i) => (showArchived ? true : !i.archived));
  const inCat = selectedCategoryId ? allItems.filter((i) => i.categoryId === selectedCategoryId) : allItems;
  const normSearch = String(admSearch || "").trim().toLowerCase();
  const visibleRows = inCat.filter((i) => !normSearch || `${i.name} ${i.description}`.toLowerCase().includes(normSearch));

  return `
    <div class="adm-page">
      <div class="adm-toolbar">
        <p class="adm-lede">Kelola katalog menu, foto, harga, dan ketersediaan harian. Perubahan langsung berlaku pada Web Pelanggan dan Kasir.</p>
        <div class="cluster adm-actions">
          <button type="button" class="btn" data-toggle-archived>${showArchived ? "Sembunyikan Arsip" : "Tampilkan Arsip"}</button>
          <button type="button" class="btn btn-primary" data-open-menu-form="new">${iconSvg("plus", 18)} Tambah Menu</button>
        </div>
      </div>

      <div class="adm-split">
        <aside class="adm-card" aria-label="Filter kategori menu">
          <h2 class="adm-card-title">Kategori</h2>
          <ul class="adm-cat-list">
            <li class="adm-cat">
              <button type="button" class="adm-cat-link" data-adm-cat="" ${!selectedCategoryId ? 'aria-current="page"' : ""}>
                <span class="adm-cat-name">Semua Menu</span>
                <span class="adm-count">(${allItems.length})</span>
              </button>
            </li>
            ${state.categories.map((c) => {
              const cnt = allItems.filter((i) => i.categoryId === c.id).length;
              return `
                <li class="adm-cat">
                  <button type="button" class="adm-cat-link" data-adm-cat="${esc(c.id)}" ${selectedCategoryId === c.id ? 'aria-current="page"' : ""}>
                    <span class="adm-cat-name">${esc(c.name)}</span>
                    <span class="adm-count">(${cnt})</span>
                  </button>
                </li>
              `;
            }).join("")}
          </ul>
        </aside>

        <section class="adm-card" aria-label="Daftar item menu">
          <div class="cluster u-between">
            <h2 class="adm-card-title">Daftar Menu (<span id="adm-menu-count">${visibleRows.length}</span>)</h2>
          </div>

          <div class="demo-search-bar" role="search" aria-label="Cari menu admin">
            <div class="demo-search-field">
              <span class="demo-search-icon" aria-hidden="true">${iconSvg("search", 18)}</span>
              <label class="sr-only" for="adm-menu-search">Cari nama menu</label>
              <input class="input demo-search-input" id="adm-menu-search" type="search" value="${esc(admSearch)}" placeholder="Cari nama atau deskripsi menu..." autocomplete="off">
            </div>
            <button type="button" class="btn btn-ghost" data-clear-search="admin" ${normSearch ? "" : "hidden"}>Hapus</button>
          </div>

          <div class="table-wrap">
            <table class="data-table">
              <thead>
                <tr><th>Menu</th><th class="num">Harga</th><th>Status</th><th>Aksi</th></tr>
              </thead>
              <tbody>
                ${inCat.map((item) => {
                  const isMatch = !normSearch || `${item.name} ${item.description}`.toLowerCase().includes(normSearch);
                  return `
                    <tr data-adm-row data-search-text="${esc(`${item.name} ${item.description}`.toLowerCase())}" ${isMatch ? "" : "hidden"}>
                      <td>
                        <div class="adm-menu-cell">
                          ${item.photoUrl
                            ? `<img class="adm-thumb" src="${esc(item.photoUrl)}" alt="" width="44" height="44" loading="lazy" decoding="async">`
                            : `<span class="monogram adm-thumb-fallback" aria-hidden="true">${esc(monogramText(item.name))}</span>`}
                          <div>
                            <div class="adm-strong">${esc(item.name)}</div>
                            <div class="text-muted">${esc(item.description)} · ~${item.prepMinutes} mnt</div>
                          </div>
                        </div>
                      </td>
                      <td class="num">${esc(rupiah(item.price))}</td>
                      <td>
                        ${item.archived ? `<span class="chip">Diarsipkan</span>` : `<span class="chip ${item.available ? "chip-success" : "chip-danger"}">${item.available ? "Tersedia" : "Habis"}</span>`}
                      </td>
                      <td>
                        <div class="cluster u-gap">
                          ${!item.archived ? `<button type="button" class="btn" data-toggle-avail="${esc(item.id)}">${item.available ? "Tandai Habis" : "Tersedia"}</button>` : ""}
                          <button type="button" class="btn" data-open-menu-form="${esc(item.id)}">Ubah</button>
                          <button type="button" class="btn btn-ghost" data-archive-item="${esc(item.id)}">${item.archived ? "Pulihkan" : "Arsipkan"}</button>
                        </div>
                      </td>
                    </tr>
                  `;
                }).join("")}
              </tbody>
            </table>
          </div>
          <div id="adm-search-empty" class="adm-empty-note" ${visibleRows.length === 0 ? "" : "hidden"}>
            Tidak ada menu yang cocok dengan filter pencarian ini.
          </div>
        </section>
      </div>
    </div>
  `;
}

export function renderMenuFormDialog(state, editItem = null) {
  const photoUrl = editItem?.photoUrl || "";
  const previewName = editItem?.name || "Menu Baru";
  return `
    <dialog id="pm-menu-dialog" class="demo-dialog" aria-labelledby="pm-menu-dlg-title">
      <div class="demo-dialog-head">
        <h2 id="pm-menu-dlg-title" class="text-heading-md">${editItem ? "Ubah Menu" : "Tambah Menu Baru"}</h2>
        <button type="button" class="btn btn-ghost btn-icon" data-close-dialog aria-label="Tutup">${iconSvg("x")}</button>
      </div>
      <form id="pm-menu-form" class="stack stack-md" data-edit-id="${esc(editItem ? editItem.id : "")}">
        <div class="adm-photo">
          <div class="adm-photo-preview" id="m-photo-preview" data-fallback="${esc(monogramText(previewName))}">
            ${photoUrl
              ? `<img src="${esc(photoUrl)}" alt="${esc(previewName)}" width="96" height="96">`
              : `<span class="monogram">${esc(monogramText(previewName))}</span>`}
          </div>
          <div class="stack stack-xs">
            <span class="field-label">Foto Menu (4:3, otomatis dikompresi)</span>
            <div class="cluster u-gap">
              <label class="btn" for="m-photo-file">${iconSvg("camera", 18)} Pilih Foto</label>
              <input id="m-photo-file" class="sr-only" type="file" accept="image/jpeg,image/png,image/webp">
              <button type="button" class="btn btn-ghost" id="m-photo-clear" data-clear-menu-photo ${photoUrl ? "" : "hidden"}>Hapus Foto</button>
            </div>
            <input type="hidden" id="m-photo-url" name="photoUrl" value="${esc(photoUrl)}">
          </div>
        </div>

        <div class="field">
          <label class="field-label" for="m-name">Nama Menu</label>
          <input class="input" id="m-name" name="name" required value="${esc(editItem ? editItem.name : "")}" placeholder="Contoh: Bakso Urat">
        </div>
        <div class="adm-two">
          <div class="field">
            <label class="field-label" for="m-cat">Kategori</label>
            <select class="select" id="m-cat" name="categoryId">
              ${state.categories.map((c) => `<option value="${esc(c.id)}" ${editItem && editItem.categoryId === c.id ? "selected" : ""}>${esc(c.name)}</option>`).join("")}
            </select>
          </div>
          <div class="field">
            <label class="field-label" for="m-price">Harga (Rp)</label>
            <input class="input num" id="m-price" name="price" type="number" min="500" step="500" required value="${esc(editItem ? editItem.price : 15000)}">
          </div>
        </div>
        <div class="adm-two">
          <div class="field">
            <label class="field-label" for="m-desc">Deskripsi singkat</label>
            <input class="input" id="m-desc" name="description" value="${esc(editItem ? editItem.description : "")}" placeholder="Contoh: Porsi hangat siap saji.">
          </div>
          <div class="field">
            <label class="field-label" for="m-prep">Estimasi masak (menit)</label>
            <input class="input num" id="m-prep" name="prepMinutes" type="number" min="1" max="90" value="${esc(editItem ? editItem.prepMinutes : 5)}">
          </div>
        </div>
        <p id="pm-menu-error" class="field-error" role="alert" hidden></p>
        <div class="adm-form-footer">
          <button type="submit" class="btn btn-primary btn-lg">Simpan Menu</button>
          <button type="button" class="btn btn-ghost" data-close-dialog>Batal</button>
        </div>
      </form>
    </dialog>
  `;
}

export function renderAdminTablesBody(state) {
  const origin = typeof location !== "undefined" ? location.origin : "https://websitepos-id.web.app";
  return `
    <div class="adm-page">
      <div class="adm-toolbar no-print">
        <p class="adm-lede">Setiap QR meja dapat langsung dipindai kamera HP atau diklik untuk membuka halaman pesan mandiri meja tersebut.</p>
        <div class="cluster adm-actions">
          <button type="button" class="btn" data-action="print-page">${iconSvg("printer", 18)} Cetak Semua QR</button>
          <button type="button" class="btn btn-primary" data-action="add-table">${iconSvg("plus", 18)} Tambah Meja</button>
        </div>
      </div>

      <div class="demo-qr-grid">
        ${state.tables.map((t) => {
          const fullUrl = `${origin}/q/${t.qrToken}`;
          return `
            <article class="demo-qr-card">
              <div class="cluster u-between u-full">
                <h2 class="text-heading-md">${esc(t.label)}</h2>
                <span class="chip ${t.active ? "chip-success" : "chip-danger"}">${t.active ? "Aktif" : "Nonaktif"}</span>
              </div>
              ${qrSvg(fullUrl, { label: `QR pemesanan untuk ${t.label}` })}
              <p class="text-muted">${esc(state.outlet.name)} · Pindai untuk memesan</p>
              <div class="cluster no-print u-gap u-center">
                <a class="btn btn-primary" href="/q/${esc(t.qrToken)}" data-nav>Buka Menu</a>
                <button type="button" class="btn" data-rotate-qr="${esc(t.id)}">Ganti QR</button>
                <button type="button" class="btn btn-ghost" data-toggle-table="${esc(t.id)}">${t.active ? "Nonaktifkan" : "Aktifkan"}</button>
              </div>
            </article>
          `;
        }).join("")}
      </div>
    </div>
  `;
}

export function renderAdminReportBody(state, report) {
  const qrisPct = report.grossRevenue > 0 ? Math.round((report.qrisTotal / report.grossRevenue) * 100) : 0;
  const cashPct = report.grossRevenue > 0 ? 100 - qrisPct : 0;

  return `
    <div class="adm-page">
      <div class="adm-toolbar">
        <p class="adm-lede">Ringkasan transaksi harian untuk tanggal bisnis ${esc(report.date)}. Nama panggilan pelanggan tidak pernah dimuat di laporan maupun CSV.</p>
        <div class="cluster adm-actions">
          <button type="button" class="btn btn-primary" data-action="download-csv">${iconSvg("download", 18)} Unduh CSV (Excel)</button>
        </div>
      </div>

      <section class="demo-kpi-grid" aria-label="Ringkasan omzet dan dampak SDG">
        <article class="demo-kpi">
          <span class="text-muted">Total Omzet Lunas (SDG 8.3)</span>
          <strong class="demo-kpi-value">${esc(rupiah(report.grossRevenue))}</strong>
          <span class="text-muted">${report.paidCount} transaksi (${report.preorderCount} pre-order)</span>
        </article>
        <article class="demo-kpi">
          <span class="text-muted">Kertas Dihemat (SDG 12.5)</span>
          <strong class="demo-kpi-value">${report.paperSheetsSaved} lembar</strong>
          <span class="text-muted">~${report.paperSheetsSaved * 2} gram kertas pesanan dicegah</span>
        </article>
        <article class="demo-kpi">
          <span class="text-muted">Rata-Rata Waktu Siap (SDG 8.2)</span>
          <strong class="demo-kpi-value">${report.avgReadyMinutes} menit</strong>
          <span class="text-muted">QRIS ${qrisPct}% · Tunai ${cashPct}%</span>
        </article>
        <article class="demo-kpi">
          <span class="text-muted">Sisa Porsi Tercatat (SDG 12.3)</span>
          <strong class="demo-kpi-value">${report.leftoverTotalPortions} porsi</strong>
          <span class="text-muted">Void: ${report.voidCount} (${esc(rupiah(report.voidTotal))})</span>
        </article>
      </section>

      <div class="adm-two">
        <section class="adm-card" aria-label="Proporsi metode pembayaran">
          <h2 class="adm-card-title">Proporsi Pembayaran &amp; Menu Terlaris</h2>
          <svg class="demo-mix-bar" viewBox="0 0 100 10" preserveAspectRatio="none" role="img" aria-label="Proporsi QRIS ${qrisPct} persen dan Tunai ${cashPct} persen">
            <rect class="demo-bar-qris" x="0" y="0" width="${qrisPct}" height="10"></rect>
            <rect class="demo-bar-cash" x="${qrisPct}" y="0" width="${cashPct}" height="10"></rect>
          </svg>
          <div class="demo-legend">
            <span class="demo-legend-item"><span class="demo-legend-dot is-qris" aria-hidden="true"></span> <strong>QRIS:</strong> <span class="num">${qrisPct}% (${esc(rupiah(report.qrisTotal))})</span></span>
            <span class="demo-legend-item"><span class="demo-legend-dot is-cash" aria-hidden="true"></span> <strong>Tunai:</strong> <span class="num">${cashPct}% (${esc(rupiah(report.cashTotal))})</span></span>
          </div>
          <h3 class="adm-subtitle u-mt-sm">Menu Terlaris Hari Ini</h3>
          ${report.topItems.length === 0 ? `<p class="text-muted">Belum ada transaksi lunas hari ini.</p>` : `
            <ul class="list-plain stack stack-xs">
              ${report.topItems.map((it) => `
                <li class="cluster u-between">
                  <span><strong>${esc(it.name)}</strong> (${it.qty} porsi)</span>
                  <span class="num">${esc(rupiah(it.revenue))}</span>
                </li>
              `).join("")}
            </ul>
          `}
          <h3 class="adm-subtitle u-mt-sm">Setoran Tunai per Kasir</h3>
          ${report.byCashier.length === 0 ? `<p class="text-muted">Belum ada transaksi tunai lunas hari ini.</p>` : `
            <ul class="list-plain stack stack-xs">
              ${report.byCashier.map((c) => `
                <li class="cluster u-between">
                  <span><strong>${esc(c.name)}</strong> (${c.count} transaksi)</span>
                  <strong class="num">${esc(rupiah(c.total))}</strong>
                </li>
              `).join("")}
            </ul>
          `}
        </section>

        <section class="adm-card" aria-label="Pencatatan sisa porsi saat tutup">
          <h2 class="adm-card-title">Catat Sisa Porsi Saat Tutup (SDG 12.3)</h2>
          <p class="text-muted">Bantu penjual menentukan jumlah porsi masak besok berbasis data untuk menekan sisa makanan.</p>
          <form id="pm-leftover-form" class="stack stack-sm">
            <div class="adm-two">
              <div class="field">
                <label class="field-label" for="lft-item">Menu</label>
                <select class="select" id="lft-item" name="itemId">
                  ${state.items.filter((i) => !i.archived).map((i) => `<option value="${esc(i.id)}">${esc(i.name)}</option>`).join("")}
                </select>
              </div>
              <div class="field">
                <label class="field-label" for="lft-qty">Sisa Porsi</label>
                <input class="input num" id="lft-qty" name="qty" type="number" min="0" max="500" value="1" required>
              </div>
            </div>
            <div class="field">
              <label class="field-label" for="lft-note">Catatan (opsional)</label>
              <input class="input" id="lft-note" name="note" maxlength="120" placeholder="Contoh: hujan saat jam istirahat">
            </div>
            <div><button type="submit" class="btn btn-primary">Simpan Catatan Sisa Porsi</button></div>
          </form>
          ${report.leftovers.length ? `
            <ul class="list-plain stack stack-xs u-mt-sm">
              ${report.leftovers.slice(0, 5).map((l) => `
                <li class="cluster u-between">
                  <span><strong>${esc(l.itemName)}</strong>${l.note ? ` · ${esc(l.note)}` : ""}</span>
                  <span class="chip chip-warning">${l.qty} porsi</span>
                </li>
              `).join("")}
            </ul>
          ` : ""}
        </section>
      </div>

      <section class="adm-card" aria-label="Daftar transaksi hari ini">
        <h2 class="adm-card-title">Daftar Transaksi (${report.orders.length})</h2>
        <div class="table-wrap">
          <table class="data-table">
            <thead>
              <tr><th>Antrean</th><th>Layanan</th><th>Metode</th><th>Status</th><th class="num">Total</th><th>Aksi</th></tr>
            </thead>
            <tbody>
              ${report.orders.map((o) => {
                const st = statusMetaFor(o.status);
                return `
                  <tr>
                    <td class="adm-code">${esc(o.queueCode || o.billCode)}</td>
                    <td>${esc(o.tableLabel)}</td>
                    <td>${esc(o.paymentMethod.toUpperCase())}</td>
                    <td><span class="chip ${st.chip}">${esc(st.label)}</span></td>
                    <td class="num">${esc(rupiah(o.total))}</td>
                    <td>
                      <div class="cluster u-gap">
                        <a class="btn btn-ghost" href="/r/${esc(o.publicToken)}" data-nav>Struk</a>
                        ${o.paymentStatus === "paid" ? `<button type="button" class="btn btn-danger-ghost" data-open-void="${esc(o.id)}">Void</button>` : `<span class="text-muted">${esc(o.voidReason || "")}</span>`}
                      </div>
                    </td>
                  </tr>
                `;
              }).join("")}
            </tbody>
          </table>
        </div>
      </section>
    </div>
  `;
}

export function renderVoidDialog(order) {
  return `
    <dialog id="pm-void-dialog" class="demo-dialog" aria-labelledby="pm-void-title">
      <div class="demo-dialog-head">
        <h2 id="pm-void-title" class="text-heading-md">Void Transaksi ${esc(order.queueCode || order.billCode)}</h2>
        <button type="button" class="btn btn-ghost btn-icon" data-close-dialog aria-label="Tutup">${iconSvg("x")}</button>
      </div>
      <p class="text-muted">Pembatalan transaksi lunas (${esc(rupiah(order.total))}) wajib memakai PIN Pemilik dan tercatat permanen di log audit.</p>
      <form id="pm-void-form" class="stack stack-md" data-order-id="${esc(order.id)}">
        <div class="field">
          <label class="field-label" for="void-reason">Alasan pembatalan</label>
          <input class="input" id="void-reason" name="reason" required placeholder="Contoh: salah input pesanan">
        </div>
        <div class="field">
          <label class="field-label" for="void-pin">PIN Pemilik (Demo: 111111)</label>
          <input class="input" id="void-pin" name="pin" type="password" inputmode="numeric" maxlength="6" required>
        </div>
        <p id="pm-void-error" class="field-error" role="alert" hidden></p>
        <div class="adm-form-footer">
          <button type="submit" class="btn btn-danger btn-lg">Konfirmasi Void</button>
          <button type="button" class="btn btn-ghost" data-close-dialog>Batal</button>
        </div>
      </form>
    </dialog>
  `;
}

export function renderAdminSettingsBody(state, staff) {
  const outlet = state.outlet;
  return `
    <div class="adm-page">
      <div class="adm-two">
        <section class="adm-card">
          <h2 class="adm-card-title">Pengaturan Outlet &amp; TV</h2>
          <form id="pm-settings-form" class="stack stack-md">
            <div class="field">
              <label class="field-label" for="set-name">Nama Outlet</label>
              <input class="input" id="set-name" name="name" value="${esc(outlet.name)}" required maxlength="60">
            </div>
            <label class="adm-check">
              <input type="checkbox" name="acceptingOrders" ${outlet.acceptingOrders ? "checked" : ""}>
              <span class="adm-check-text">
                <span class="adm-check-title">Terima Pesanan QR Pelanggan</span>
                <span class="text-muted">Jika dimatikan, pelanggan hanya melihat menu dengan spanduk jeda pesanan.</span>
              </span>
            </label>
            <div class="field">
              <label class="field-label" for="set-tv-theme">Tema Monitor Antrean TV</label>
              <select class="select" id="set-tv-theme" name="tvTheme">
                <option value="dark" ${outlet.tvTheme === "dark" ? "selected" : ""}>Gelap (kontras tinggi untuk ruangan)</option>
                <option value="light" ${outlet.tvTheme === "light" ? "selected" : ""}>Terang (ruang sangat terang)</option>
              </select>
            </div>
            <div class="adm-form-footer">
              <button type="submit" class="btn btn-primary btn-lg">Simpan Pengaturan</button>
              <button type="button" class="btn" data-action="tv-test-voice">${iconSvg("speakerOn", 18)} Kirim Tes Suara TV</button>
            </div>
          </form>
        </section>

        <section class="adm-card">
          <h2 class="adm-card-title">Kontrol Simulasi &amp; Keamanan</h2>
          <p class="text-muted">Data simulasi berjalan lokal di browser dan tersinkron otomatis lintas tab pada perangkat ini.</p>
          <div class="stack stack-sm">
            <button type="button" class="btn btn-danger" data-action="reset-demo">${iconSvg("undo", 18)} Reset Data Simulasi ke Awal</button>
            <a class="btn" href="/tv/${esc(outlet.slug)}" data-nav>${iconSvg("tv", 18)} Buka Layar Monitor TV</a>
          </div>

          <h3 class="adm-subtitle u-mt-md">Ganti PIN Akun Aktif (${esc(staff.code)})</h3>
          <form id="pm-pin-form" class="stack stack-sm">
            <div class="adm-two">
              <div class="field">
                <label class="field-label" for="pin-old">PIN Lama</label>
                <input class="input num" id="pin-old" name="oldPin" type="password" inputmode="numeric" maxlength="6" required placeholder="6 digit">
              </div>
              <div class="field">
                <label class="field-label" for="pin-new">PIN Baru (6 digit)</label>
                <input class="input num" id="pin-new" name="newPin" type="password" inputmode="numeric" maxlength="6" required placeholder="6 digit angka">
              </div>
            </div>
            <p id="pm-pin-error" class="field-error" role="alert" hidden></p>
            <div><button type="submit" class="btn">${iconSvg("key", 16)} Simpan PIN Baru</button></div>
          </form>

          <h3 class="adm-subtitle u-mt-md">Staf Terdaftar</h3>
          <ul class="list-plain stack stack-xs">
            ${state.staff.map((s) => `<li class="cluster u-between"><span><strong>${esc(s.name)}</strong> (${esc(s.code)})</span><span class="chip">${esc(ROLE_LABELS[s.role] || s.role)}</span></li>`).join("")}
          </ul>
        </section>
      </div>

      <section class="adm-card" aria-label="Log audit append-only">
        <h2 class="adm-card-title">Log Audit Aktivitas (${state.auditLog.length} terbaru)</h2>
        <div class="table-wrap">
          <table class="data-table">
            <thead><tr><th>Waktu</th><th>Aktor</th><th>Aksi</th><th>Detail</th></tr></thead>
            <tbody>
              ${state.auditLog.slice(0, 15).map((a) => `
                <tr>
                  <td class="num">${esc(hhmm(a.at, outlet.utcOffsetMinutes))}</td>
                  <td>${esc(a.actor)}</td>
                  <td><code>${esc(a.action)}</code></td>
                  <td>${esc(a.detail)}</td>
                </tr>
              `).join("")}
            </tbody>
          </table>
        </div>
      </section>
    </div>
  `;
}
