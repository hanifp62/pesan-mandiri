// Pesan Mandiri v0.1.1 live demo router, event dispatcher, live timers, and audio/voice controller.

import * as audio from "../ui/js/audio.js";
import * as announcer from "../ui/js/announcer.js";
import { hhmm, mmss, rupiah } from "../ui/js/format.js";
import { DemoStore, getStaffTheme, normalizeBillCode, setStaffTheme } from "./store.js";
import {
  renderCustomerMenu,
  renderHistoryPage,
  renderItemOptionDialog,
  renderLanding,
  renderOrderPage,
  renderPrivacyPage,
  renderReceiptPage,
  renderTvDisplay,
} from "./views-customer.js";
import {
  renderAdminMenuBody,
  renderAdminReportBody,
  renderAdminSettingsBody,
  renderAdminTablesBody,
  renderAntreanBody,
  renderKasirBody,
  renderMenuFormDialog,
  renderStaffLogin,
  renderStaffShell,
  renderVoidDialog,
} from "./views-staff.js";

const APP_VERSION = document.documentElement.dataset.appVersion || "0.1.1";
const store = new DemoStore();

const ui = {
  cart: [],
  checkoutOpen: false,
  activeCategoryId: "",
  customerSearch: "",
  pickupSlot: "12.00",
  errorMessage: "",
  kasirTab: "bills",
  kasirSearch: "",
  selectedBillCode: "",
  billQuery: "",
  cashInput: "",
  counterCart: [],
  counterPayment: "cash",
  lastPaidOrder: null,
  stockDrawerOpen: false,
  kitchenSound: false,
  admCategoryId: "",
  admSearch: "",
  admShowArchived: false,
  tvSoundUnlocked: false,
  tvMuted: false,
  tvVolume: 80,
  tvPanelOpen: false,
  tvVoices: [],
  tvSelectedVoice: "",
  lastAnnouncedCallAt: 0,
  lastKitchenChimeAt: 0,
};

const ROUTE_ALIASES = {
  "/kasir": "/staff/kasir",
  "/dapur": "/staff/antrean",
  "/login/staff": "/staff/login",
  "/login/admin": "/staff/login",
  "/admin/menu": "/staff/menu",
  "/admin/meja": "/staff/meja",
  "/admin/laporan": "/staff/laporan",
  "/admin/pengaturan": "/staff/pengaturan",
};

function currentUrl() {
  return new URL(window.location.href);
}

function navigate(href, { replace = false } = {}) {
  const url = new URL(href, window.location.origin);
  if (replace) {
    window.history.replaceState({}, "", url.pathname + url.search + url.hash);
  } else {
    window.history.pushState({}, "", url.pathname + url.search + url.hash);
  }
  ui.errorMessage = "";
  render();
  window.scrollTo({ top: 0, behavior: "instant" });
}

function showToast(message) {
  const region = document.getElementById("toast-region");
  const live = document.getElementById("sr-status");
  if (live) live.textContent = message;
  if (!region) return;
  const el = document.createElement("div");
  el.className = "toast";
  el.textContent = message;
  region.replaceChildren(el);
  window.setTimeout(() => {
    if (el.parentNode === region) el.remove();
  }, 3500);
}

function setSurface(surface, theme, title) {
  document.title = title;
  document.documentElement.setAttribute("data-theme", theme);
  document.body.className =
    surface === "display"
      ? "surface-display tv-body"
      : surface === "staff"
        ? "surface-staff ss-body"
        : "surface-customer cs-body";
}

function announceTvCall(call) {
  if (!call || !call.atMs || call.atMs <= ui.lastAnnouncedCallAt) return;
  ui.lastAnnouncedCallAt = call.atMs;
  if (!ui.tvSoundUnlocked || ui.tvMuted) return;
  audio.play("tv_ready_call");
  if (call.speech) {
    const line = call.kind === "recall" ? call.speech.recall : call.speech.primary;
    window.setTimeout(() => {
      announcer.speakId(line);
    }, 650);
  }
}

function resolveRoute(pathname, searchParams) {
  if (ROUTE_ALIASES[pathname]) {
    navigate(ROUTE_ALIASES[pathname] + (searchParams.toString() ? `?${searchParams.toString()}` : ""), { replace: true });
    return null;
  }

  const state = store.getState();

  if (pathname === "/" || pathname === "/index.html") {
    setSurface("customer", "light", `Pesan Mandiri v${APP_VERSION} · Simulasi Interaktif`);
    return renderLanding(state, APP_VERSION);
  }

  if (pathname.startsWith("/q/")) {
    const token = decodeURIComponent(pathname.slice(3));
    const table = state.tables.find((t) => t.qrToken === token) || state.tables[4] || state.tables[0];
    if (!table || !table.active) {
      setSurface("customer", "light", `QR Meja Tidak Aktif · ${state.outlet.name}`);
      return renderLanding(state, APP_VERSION);
    }
    setSurface("customer", "light", `Menu ${table.label} · ${state.outlet.name}`);
    return renderCustomerMenu(state, {
      mode: "dine_in",
      table,
      cart: ui.cart,
      checkoutOpen: ui.checkoutOpen,
      activeCategoryId: ui.activeCategoryId,
      searchQuery: ui.customerSearch,
      appVersion: APP_VERSION,
      errorMessage: ui.errorMessage,
    });
  }

  if (pathname.startsWith("/o/")) {
    setSurface("customer", "light", `Pesan Bungkus · ${state.outlet.name}`);
    return renderCustomerMenu(state, {
      mode: "takeaway",
      table: null,
      cart: ui.cart,
      checkoutOpen: ui.checkoutOpen,
      activeCategoryId: ui.activeCategoryId,
      searchQuery: ui.customerSearch,
      appVersion: APP_VERSION,
      errorMessage: ui.errorMessage,
    });
  }

  if (pathname === "/preorder" || pathname.startsWith("/preorder/")) {
    setSurface("customer", "light", `Pre-Order Kelas · ${state.outlet.name}`);
    return renderCustomerMenu(state, {
      mode: "preorder",
      table: null,
      pickupSlot: ui.pickupSlot,
      cart: ui.cart,
      checkoutOpen: ui.checkoutOpen,
      activeCategoryId: ui.activeCategoryId,
      searchQuery: ui.customerSearch,
      appVersion: APP_VERSION,
      errorMessage: ui.errorMessage,
    });
  }

  if (pathname.startsWith("/pesanan/")) {
    const token = decodeURIComponent(pathname.slice(9));
    const order = state.orders.find((o) => o.publicToken === token);
    if (!order) {
      setSurface("customer", "light", `Pesanan Tidak Ditemukan · ${state.outlet.name}`);
      return renderHistoryPage(state, store.getCustomerHistoryTokens(), APP_VERSION);
    }
    setSurface("customer", "light", `Pesanan ${order.queueCode || order.billCode} · ${state.outlet.name}`);
    return renderOrderPage(state, order, APP_VERSION);
  }

  if (pathname.startsWith("/r/")) {
    const token = decodeURIComponent(pathname.slice(3));
    const order = state.orders.find((o) => o.publicToken === token);
    if (!order) return renderHistoryPage(state, store.getCustomerHistoryTokens(), APP_VERSION);
    setSurface("customer", "light", `Struk ${order.queueCode || order.billCode} · ${state.outlet.name}`);
    return renderReceiptPage(state, order, APP_VERSION);
  }

  if (pathname === "/riwayat") {
    setSurface("customer", "light", `Riwayat Pesanan · ${state.outlet.name}`);
    return renderHistoryPage(state, store.getCustomerHistoryTokens(), APP_VERSION);
  }

  if (pathname === "/privasi") {
    setSurface("customer", "light", `Pemberitahuan Privasi · ${state.outlet.name}`);
    return renderPrivacyPage(state, APP_VERSION);
  }

  if (pathname.startsWith("/tv/")) {
    setSurface("display", state.outlet.tvTheme, `Monitor Antrean TV · ${state.outlet.name}`);
    return renderTvDisplay(state, {
      soundUnlocked: ui.tvSoundUnlocked,
      muted: ui.tvMuted,
      volume: ui.tvVolume,
      panelOpen: ui.tvPanelOpen,
      voices: ui.tvVoices,
      selectedVoice: ui.tvSelectedVoice,
    });
  }

  if (pathname === "/staff" || pathname === "/staff/login") {
    const staff = store.getStaffSession();
    const nextPath = searchParams.get("next") || "";
    if (pathname === "/staff" && staff) {
      const target = staff.role === "kitchen" ? "/staff/antrean" : staff.role === "cashier" ? "/staff/kasir" : "/staff/menu";
      navigate(target, { replace: true });
      return null;
    }
    setSurface("staff", getStaffTheme(), `Masuk Staf · ${state.outlet.name}`);
    return renderStaffLogin(state, { nextPath, errorMessage: ui.errorMessage, appVersion: APP_VERSION });
  }

  if (pathname.startsWith("/staff/")) {
    const areaKey = pathname.slice(7).split("/")[0];
    let staff = store.getStaffSession();
    const adminAreas = ["menu", "meja", "laporan", "pengaturan"];
    if (!staff) {
      if (areaKey === "kasir") {
        store.loginStaff("KASIR", "222222");
      } else if (areaKey === "antrean") {
        store.loginStaff("DAPUR", "333333");
      } else if (adminAreas.includes(areaKey)) {
        store.loginStaff("PEMILIK", "111111");
      } else {
        navigate(`/staff/login?next=${encodeURIComponent(pathname)}`, { replace: true });
        return null;
      }
      staff = store.getStaffSession();
    } else if (adminAreas.includes(areaKey) && !["owner", "manager"].includes(staff.role)) {
      store.loginStaff("PEMILIK", "111111");
      staff = store.getStaffSession();
    } else if (areaKey === "kasir" && staff.role === "kitchen") {
      store.loginStaff("KASIR", "222222");
      staff = store.getStaffSession();
    }

    const theme = getStaffTheme();
    const titles = {
      kasir: "Kasir",
      antrean: "Antrean Dapur",
      menu: "Menu",
      meja: "Meja & QR",
      laporan: "Laporan Harian",
      pengaturan: "Pengaturan",
    };
    setSurface("staff", theme, `${titles[areaKey] || "Staf"} · ${state.outlet.name}`);

    if (areaKey === "kasir") {
      const billFromQuery = searchParams.get("bill");
      if (billFromQuery && !ui.selectedBillCode) {
        ui.selectedBillCode = normalizeBillCode(billFromQuery);
        ui.billQuery = ui.selectedBillCode;
      }
      const body = renderKasirBody(state, staff, {
        tab: ui.kasirTab,
        selectedBillCode: ui.selectedBillCode,
        billQuery: ui.billQuery,
        cashInput: ui.cashInput,
        counterCart: ui.counterCart,
        counterPayment: ui.counterPayment,
        kasirSearch: ui.kasirSearch,
        lastPaidOrder: ui.lastPaidOrder,
        errorMessage: ui.errorMessage,
      });
      return renderStaffShell(state, staff, "kasir", body, { theme, appVersion: APP_VERSION });
    }

    if (areaKey === "antrean") {
      const body = renderAntreanBody(state, {
        stockDrawerOpen: ui.stockDrawerOpen,
        soundEnabled: ui.kitchenSound,
      });
      return renderStaffShell(state, staff, "antrean", body, { theme, appVersion: APP_VERSION });
    }

    if (areaKey === "menu") {
      const body = renderAdminMenuBody(state, {
        selectedCategoryId: ui.admCategoryId,
        showArchived: ui.admShowArchived,
        admSearch: ui.admSearch,
      });
      return renderStaffShell(state, staff, "menu", body, { theme, appVersion: APP_VERSION });
    }

    if (areaKey === "meja") {
      return renderStaffShell(state, staff, "meja", renderAdminTablesBody(state), { theme, appVersion: APP_VERSION });
    }

    if (areaKey === "laporan") {
      return renderStaffShell(state, staff, "laporan", renderAdminReportBody(state, store.getDailyReport()), { theme, appVersion: APP_VERSION });
    }

    if (areaKey === "pengaturan") {
      return renderStaffShell(state, staff, "pengaturan", renderAdminSettingsBody(state, staff), { theme, appVersion: APP_VERSION });
    }
  }

  setSurface("customer", "light", `Pesan Mandiri v${APP_VERSION} · Simulasi Interaktif`);
  return renderLanding(state, APP_VERSION);
}

function render() {
  const root = document.getElementById("app-root");
  if (!root) return;
  const url = currentUrl();
  const html = resolveRoute(url.pathname, url.searchParams);
  if (html !== null) root.innerHTML = html;
}

// Focus-preserving live search filters (zero DOM thrash, keeps keyboard/IME cursor stable)
function applyCustomerSearchFilter(query) {
  ui.customerSearch = query;
  const q = query.trim().toLowerCase();
  const clearBtn = document.querySelector('[data-clear-search="customer"]');
  if (clearBtn) clearBtn.hidden = !q;

  let totalMatched = 0;
  for (const sec of document.querySelectorAll("[data-menu-section]")) {
    let secMatched = 0;
    for (const card of sec.querySelectorAll("[data-menu-card]")) {
      const hay = card.dataset.searchText || "";
      const ok = !q || hay.includes(q);
      card.hidden = !ok;
      if (ok) secMatched += 1;
    }
    sec.hidden = secMatched === 0;
    totalMatched += secMatched;
  }
  const empty = document.getElementById("cs-search-empty");
  if (empty) empty.hidden = totalMatched > 0;
}

function applyKasirSearchFilter(query) {
  ui.kasirSearch = query;
  const q = query.trim().toLowerCase();
  const clearBtn = document.querySelector('[data-clear-search="kasir"]');
  if (clearBtn) clearBtn.hidden = !q;

  let matched = 0;
  for (const tile of document.querySelectorAll("[data-ks-tile]")) {
    const ok = !q || (tile.dataset.searchText || "").includes(q);
    tile.hidden = !ok;
    if (ok) matched += 1;
  }
  const empty = document.getElementById("ks-search-empty");
  if (empty) empty.hidden = matched > 0;
}

function applyAdminSearchFilter(query) {
  ui.admSearch = query;
  const q = query.trim().toLowerCase();
  const clearBtn = document.querySelector('[data-clear-search="admin"]');
  if (clearBtn) clearBtn.hidden = !q;

  let matched = 0;
  for (const row of document.querySelectorAll("[data-adm-row]")) {
    const ok = !q || (row.dataset.searchText || "").includes(q);
    row.hidden = !ok;
    if (ok) matched += 1;
  }
  const countEl = document.getElementById("adm-menu-count");
  if (countEl) countEl.textContent = String(matched);
  const empty = document.getElementById("adm-search-empty");
  if (empty) empty.hidden = matched > 0;
}

function openDialogHtml(html, afterOpen) {
  const host = document.getElementById("dialog-host");
  if (!host) return;
  host.innerHTML = html;
  const dlg = host.querySelector("dialog");
  if (dlg) {
    dlg.addEventListener("close", () => {
      host.innerHTML = "";
    });
    if (typeof dlg.showModal === "function") dlg.showModal();
    else dlg.setAttribute("open", "");
    if (afterOpen) afterOpen(dlg);
  }
}

function updateItemDialogTotal(dlg, basePrice, canOrder) {
  const btn = dlg.querySelector("#pm-item-submit");
  if (!btn || !canOrder) return;
  const qtyEl = dlg.querySelector("#pm-item-qty");
  const qty = Number.parseInt(qtyEl?.textContent || "1", 10) || 1;
  let delta = 0;
  for (const inp of dlg.querySelectorAll("input:checked[data-delta]")) {
    delta += Number.parseInt(inp.dataset.delta || "0", 10) || 0;
  }
  btn.textContent = `Tambahkan · ${rupiah((basePrice + delta) * qty)}`;
}

function addLineToCart(targetCart, state, item, optionIds, qty, note) {
  const opts = [];
  let delta = 0;
  for (const oid of optionIds) {
    for (const grp of state.optionGroups) {
      const found = grp.options.find((o) => o.id === oid);
      if (found) {
        opts.push({ id: found.id, name: found.name, priceDelta: found.priceDelta });
        delta += found.priceDelta;
      }
    }
  }
  const cleanNote = String(note || "").trim();
  const keyOpts = opts.map((o) => o.id).sort().join(",");
  const existing = targetCart.find(
    (l) => l.itemId === item.id && l.note === cleanNote && [...l.optionIds].sort().join(",") === keyOpts
  );
  if (existing) {
    existing.qty = Math.min(99, existing.qty + qty);
    existing.lineTotal = (item.price + delta) * existing.qty;
    return;
  }
  targetCart.push({
    itemId: item.id,
    name: item.name,
    unitPrice: item.price,
    optionIds: opts.map((o) => o.id),
    options: opts,
    qty,
    note: cleanNote,
    lineTotal: (item.price + delta) * qty,
  });
}

function triggerCsvDownload(csvText, filename) {
  const blob = new Blob([csvText], { type: "text/csv;charset=utf-8;" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  URL.revokeObjectURL(url);
}

// Compress uploaded Admin Menu image client-side to 720x540 JPEG (max ~60 KB) for smooth localStorage persistence
function resizeImageToJpegDataUrl(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(new Error("Gagal membaca file foto."));
    reader.onload = () => {
      const img = new Image();
      img.onerror = () => reject(new Error("File gambar tidak valid."));
      img.onload = () => {
        const targetW = 720;
        const targetH = 540;
        const canvas = document.createElement("canvas");
        canvas.width = targetW;
        canvas.height = targetH;
        const ctx = canvas.getContext("2d");
        if (!ctx) {
          reject(new Error("Canvas tidak tersedia."));
          return;
        }
        const scale = Math.max(targetW / img.width, targetH / img.height);
        const drawW = img.width * scale;
        const drawH = img.height * scale;
        ctx.drawImage(img, (targetW - drawW) / 2, (targetH - drawH) / 2, drawW, drawH);
        resolve(canvas.toDataURL("image/jpeg", 0.8));
      };
      img.src = String(reader.result || "");
    };
    reader.readAsDataURL(file);
  });
}

// Global click handler
document.addEventListener("click", (ev) => {
  for (const openMenu of document.querySelectorAll("details.ss-user[open]")) {
    if (!openMenu.contains(ev.target)) openMenu.removeAttribute("open");
  }

  const navLink = ev.target.closest("a[data-nav]");
  if (navLink && !ev.metaKey && !ev.ctrlKey && !ev.shiftKey) {
    ev.preventDefault();
    ui.checkoutOpen = false;
    navigate(navLink.getAttribute("href"));
    return;
  }

  const closeDlg = ev.target.closest("[data-close-dialog]");
  if (closeDlg) {
    const dlg = closeDlg.closest("dialog");
    if (dlg) dlg.close();
    return;
  }

  const clearSearch = ev.target.closest("[data-clear-search]");
  if (clearSearch) {
    const scope = clearSearch.dataset.clearSearch;
    if (scope === "customer") {
      const inp = document.getElementById("cs-menu-search");
      if (inp) {
        inp.value = "";
        inp.focus();
      }
      applyCustomerSearchFilter("");
    } else if (scope === "kasir") {
      const inp = document.getElementById("ks-menu-search");
      if (inp) {
        inp.value = "";
        inp.focus();
      }
      applyKasirSearchFilter("");
    } else if (scope === "admin") {
      const inp = document.getElementById("adm-menu-search");
      if (inp) {
        inp.value = "";
        inp.focus();
      }
      applyAdminSearchFilter("");
    }
    return;
  }

  const quickLogin = ev.target.closest("[data-quick-login]");
  if (quickLogin) {
    const res = store.loginStaff(quickLogin.dataset.quickLogin, quickLogin.dataset.pin);
    if (res.ok) {
      showToast(`Masuk sebagai ${res.staff.name}`);
      navigate(quickLogin.dataset.next || "/staff");
    }
    return;
  }

  const selectSlot = ev.target.closest("[data-select-slot]");
  if (selectSlot) {
    ui.pickupSlot = selectSlot.dataset.selectSlot;
    showToast(`Slot ambil Pre-Order dipilih: ${ui.pickupSlot}`);
    render();
    return;
  }

  const confirmStaticQris = ev.target.closest("[data-confirm-static-qris]");
  if (confirmStaticQris) {
    const res = store.confirmStaticQrisPayment(
      confirmStaticQris.dataset.confirmStaticQris,
      store.getStaffSession()?.name || "Kasir Demo"
    );
    if (!res.ok) {
      ui.errorMessage = res.error;
      render();
      return;
    }
    ui.lastPaidOrder = res.order;
    ui.selectedBillCode = "";
    ui.billQuery = "";
    ui.cashInput = "";
    ui.errorMessage = "";
    showToast(`QRIS statis dikonfirmasi. Antrean ${res.order.queueCode} dikirim ke dapur.`);
    render();
    return;
  }

  const catJump = ev.target.closest("[data-cat-jump]");
  if (catJump) {
    ev.preventDefault();
    const id = catJump.dataset.catJump;
    ui.activeCategoryId = id;
    if (ui.customerSearch) {
      const inp = document.getElementById("cs-menu-search");
      if (inp) inp.value = "";
      applyCustomerSearchFilter("");
    }
    for (const chip of document.querySelectorAll("[data-cat-jump]")) {
      if (chip.dataset.catJump === id) chip.setAttribute("aria-current", "true");
      else chip.removeAttribute("aria-current");
    }
    const sec = document.getElementById(`cat-${id}`);
    if (sec) sec.scrollIntoView({ behavior: "smooth", block: "start" });
    return;
  }

  // Clicking item name/card opens the full 4:3 photo detail sheet (even for items without options)
  const openDetail = ev.target.closest("[data-open-detail]");
  if (openDetail) {
    const state = store.getState();
    const item = state.items.find((i) => i.id === openDetail.dataset.openDetail);
    if (!item) return;
    const canOrder = item.available && state.outlet.acceptingOrders;
    openDialogHtml(renderItemOptionDialog(state, item), (dlg) => {
      updateItemDialogTotal(dlg, item.price, canOrder);
    });
    return;
  }

  // Clicking "+ Tambah" adds simple items in 1 tap or opens option sheet for configurable items
  const openItem = ev.target.closest("[data-open-item]");
  if (openItem) {
    const state = store.getState();
    const item = state.items.find((i) => i.id === openItem.dataset.openItem);
    if (!item || !item.available) return;
    if (item.groupIds.length === 0) {
      addLineToCart(ui.cart, state, item, [], 1, "");
      showToast(`${item.name} ditambahkan ke keranjang.`);
      render();
      return;
    }
    openDialogHtml(renderItemOptionDialog(state, item), (dlg) => {
      updateItemDialogTotal(dlg, item.price, state.outlet.acceptingOrders);
    });
    return;
  }

  const sheetInc = ev.target.closest("[data-sheet-inc]");
  if (sheetInc) {
    const dlg = sheetInc.closest("dialog");
    const qtyEl = dlg?.querySelector("#pm-item-qty");
    const itemId = dlg?.querySelector("#pm-item-form")?.dataset.itemId;
    const state = store.getState();
    const item = state.items.find((i) => i.id === itemId);
    if (qtyEl && item) {
      qtyEl.textContent = String(Math.min(99, (Number.parseInt(qtyEl.textContent, 10) || 1) + 1));
      updateItemDialogTotal(dlg, item.price, item.available && state.outlet.acceptingOrders);
    }
    return;
  }

  const sheetDec = ev.target.closest("[data-sheet-dec]");
  if (sheetDec) {
    const dlg = sheetDec.closest("dialog");
    const qtyEl = dlg?.querySelector("#pm-item-qty");
    const itemId = dlg?.querySelector("#pm-item-form")?.dataset.itemId;
    const state = store.getState();
    const item = state.items.find((i) => i.id === itemId);
    if (qtyEl && item) {
      qtyEl.textContent = String(Math.max(1, (Number.parseInt(qtyEl.textContent, 10) || 1) - 1));
      updateItemDialogTotal(dlg, item.price, item.available && state.outlet.acceptingOrders);
    }
    return;
  }

  const reorderBtn = ev.target.closest("[data-reorder-token]");
  if (reorderBtn) {
    const state = store.getState();
    const order = state.orders.find((o) => o.publicToken === reorderBtn.dataset.reorderToken);
    if (!order) return;
    let added = 0;
    let skipped = 0;
    for (const line of order.lines) {
      const item = state.items.find((i) => i.id === line.itemId && !i.archived && i.available);
      if (!item) {
        skipped += 1;
        continue;
      }
      const optIds = [];
      for (const opt of line.options || []) {
        for (const grp of state.optionGroups) {
          const found = grp.options.find((o) => o.name === opt.name);
          if (found) optIds.push(found.id);
        }
      }
      addLineToCart(ui.cart, state, item, optIds, line.qty, line.note || "");
      added += 1;
    }
    ui.checkoutOpen = added > 0;
    showToast(
      skipped > 0
        ? `${added} menu dimuat ke keranjang (${skipped} menu sedang habis).`
        : `${added} menu dimuat ulang ke keranjang.`
    );
    const target = order.tableNumber ? `/q/demo-meja-${order.tableNumber}` : `/o/${state.outlet.slug}`;
    navigate(target);
    return;
  }

  const actionEl = ev.target.closest("[data-action]");
  if (actionEl) {
    const act = actionEl.dataset.action;
    if (act === "open-checkout") {
      ui.checkoutOpen = true;
      render();
      return;
    }
    if (act === "close-checkout") {
      ui.checkoutOpen = false;
      render();
      return;
    }
    if (act === "reset-demo") {
      store.resetSimulation();
      ui.cart = [];
      ui.counterCart = [];
      ui.checkoutOpen = false;
      ui.customerSearch = "";
      ui.kasirSearch = "";
      ui.admSearch = "";
      ui.lastPaidOrder = null;
      ui.selectedBillCode = "";
      showToast("Data simulasi Kantin Demo berhasil direset ke kondisi awal.");
      render();
      return;
    }
    if (act === "print-page") {
      window.print();
      return;
    }
    if (act === "clear-history") {
      store.clearCustomerHistory();
      showToast("Riwayat perangkat dibersihkan.");
      render();
      return;
    }
    if (act === "staff-logout") {
      store.logoutStaff();
      showToast("Anda telah keluar.");
      navigate("/staff/login");
      return;
    }
    if (act === "add-table") {
      const res = store.addTable(store.getStaffSession()?.name || "Pemilik Demo");
      if (res.ok) showToast(`${res.table.label} ditambahkan.`);
      return;
    }
    if (act === "download-csv") {
      const rep = store.getDailyReport();
      triggerCsvDownload(store.exportDailyCsv(), `laporan-pesan-mandiri-${rep.date}.csv`);
      showToast("Laporan CSV berhasil diunduh.");
      return;
    }
    if (act === "tv-test-voice") {
      store.triggerTvTestVoice(store.getStaffSession()?.name || "Pemilik Demo");
      showToast("Panggilan tes suara dikirim ke Monitor TV.");
      return;
    }
  }

  const clearPhotoBtn = ev.target.closest("[data-clear-menu-photo]");
  if (clearPhotoBtn) {
    const dlg = clearPhotoBtn.closest("dialog");
    const hiddenInput = dlg?.querySelector("#m-photo-url");
    const preview = dlg?.querySelector("#m-photo-preview");
    if (hiddenInput) hiddenInput.value = "";
    if (preview) {
      const span = document.createElement("span");
      span.className = "monogram";
      span.textContent = preview.dataset.fallback || "PM";
      preview.replaceChildren(span);
    }
    clearPhotoBtn.hidden = true;
    return;
  }

  const cartInc = ev.target.closest("[data-cart-inc]");
  if (cartInc) {
    const idx = Number.parseInt(cartInc.dataset.cartInc, 10);
    const line = ui.cart[idx];
    if (line) {
      const unit = line.lineTotal / line.qty;
      line.qty = Math.min(99, line.qty + 1);
      line.lineTotal = unit * line.qty;
      render();
    }
    return;
  }

  const cartDec = ev.target.closest("[data-cart-dec]");
  if (cartDec) {
    const idx = Number.parseInt(cartDec.dataset.cartDec, 10);
    const line = ui.cart[idx];
    if (line) {
      if (line.qty <= 1) {
        ui.cart.splice(idx, 1);
      } else {
        const unit = line.lineTotal / line.qty;
        line.qty -= 1;
        line.lineTotal = unit * line.qty;
      }
      render();
    }
    return;
  }

  const cartRm = ev.target.closest("[data-cart-rm]");
  if (cartRm) {
    ui.cart.splice(Number.parseInt(cartRm.dataset.cartRm, 10), 1);
    render();
    return;
  }

  const qrisSettle = ev.target.closest("[data-qris-settle]");
  if (qrisSettle) {
    audio.unlock();
    const res = store.settleQris(qrisSettle.dataset.qrisSettle);
    if (res.ok) {
      audio.play("phone_paid");
      showToast(`QRIS lunas. Nomor antrean Anda: ${res.order.queueCode}`);
    }
    return;
  }

  const qrisFail = ev.target.closest("[data-qris-fail]");
  if (qrisFail) {
    store.failQris(qrisFail.dataset.qrisFail);
    showToast("Simulasi QRIS gagal dijalankan.");
    return;
  }

  const switchPay = ev.target.closest("[data-switch-pay]");
  if (switchPay) {
    store.switchPaymentMethod(switchPay.dataset.token, switchPay.dataset.switchPay);
    showToast("Metode pembayaran diperbarui.");
    return;
  }

  const extBill = ev.target.closest("[data-extend-bill]");
  if (extBill) {
    store.extendCashBill(extBill.dataset.extendBill);
    showToast("Batas waktu kode tagihan diperpanjang 15 menit.");
    return;
  }

  const cancelOrd = ev.target.closest("[data-cancel-order]");
  if (cancelOrd) {
    store.cancelOrder(cancelOrd.dataset.cancelOrder);
    showToast("Pesanan dibatalkan.");
    return;
  }

  const forgetName = ev.target.closest("[data-forget-name]");
  if (forgetName) {
    store.forgetNickname(forgetName.dataset.forgetName);
    showToast("Nama panggilan dihapus dari pesanan ini.");
    return;
  }

  const kasirTab = ev.target.closest("[data-kasir-tab]");
  if (kasirTab) {
    ui.kasirTab = kasirTab.dataset.kasirTab;
    ui.errorMessage = "";
    render();
    return;
  }

  const selBill = ev.target.closest("[data-select-bill]");
  if (selBill) {
    ui.selectedBillCode = selBill.dataset.selectBill;
    ui.billQuery = ui.selectedBillCode;
    const found = store.getState().orders.find((o) => o.billCode === ui.selectedBillCode);
    ui.cashInput = found ? String(found.total) : "";
    ui.errorMessage = "";
    render();
    return;
  }

  const setCash = ev.target.closest("[data-set-cash]");
  if (setCash) {
    ui.cashInput = setCash.dataset.setCash;
    render();
    return;
  }

  const counterAdd = ev.target.closest("[data-counter-add]");
  if (counterAdd) {
    const state = store.getState();
    const item = state.items.find((i) => i.id === counterAdd.dataset.counterAdd);
    if (!item) return;
    const defaultOptIds = [];
    for (const gid of item.groupIds) {
      const grp = state.optionGroups.find((g) => g.id === gid);
      if (grp && grp.minSelect > 0) {
        const def = grp.options.find((o) => o.isDefault) || grp.options[0];
        if (def) defaultOptIds.push(def.id);
      }
    }
    addLineToCart(ui.counterCart, state, item, defaultOptIds, 1, "");
    render();
    return;
  }

  const counterInc = ev.target.closest("[data-counter-inc]");
  if (counterInc) {
    const line = ui.counterCart[Number.parseInt(counterInc.dataset.counterInc, 10)];
    if (line) {
      const unit = line.lineTotal / line.qty;
      line.qty = Math.min(99, line.qty + 1);
      line.lineTotal = unit * line.qty;
      render();
    }
    return;
  }

  const counterDec = ev.target.closest("[data-counter-dec]");
  if (counterDec) {
    const idx = Number.parseInt(counterDec.dataset.counterDec, 10);
    const line = ui.counterCart[idx];
    if (line) {
      if (line.qty <= 1) {
        ui.counterCart.splice(idx, 1);
      } else {
        const unit = line.lineTotal / line.qty;
        line.qty -= 1;
        line.lineTotal = unit * line.qty;
      }
      render();
    }
    return;
  }

  const counterRm = ev.target.closest("[data-counter-rm]");
  if (counterRm) {
    ui.counterCart.splice(Number.parseInt(counterRm.dataset.counterRm, 10), 1);
    render();
    return;
  }

  const kitchenNext = ev.target.closest("[data-kitchen-next]");
  if (kitchenNext) {
    audio.unlock();
    const res = store.transitionKitchen(
      kitchenNext.dataset.kitchenNext,
      kitchenNext.dataset.target,
      store.getStaffSession()?.name || "Dapur Demo"
    );
    if (res.ok) {
      showToast(`Tiket ${res.order.queueCode} diperbarui.`);
    }
    return;
  }

  const kitchenUndo = ev.target.closest("[data-kitchen-undo]");
  if (kitchenUndo) {
    const res = store.undoReady(kitchenUndo.dataset.kitchenUndo, store.getStaffSession()?.name || "Dapur Demo");
    showToast(res.ok ? `Status siap ${res.order.queueCode} diurungkan.` : res.error);
    return;
  }

  const kitchenRecall = ev.target.closest("[data-kitchen-recall]");
  if (kitchenRecall) {
    const res = store.recallOrder(kitchenRecall.dataset.kitchenRecall, store.getStaffSession()?.name || "Dapur Demo");
    if (res.ok) showToast(`Panggilan ulang ${res.order.queueCode} dikirim ke Monitor TV.`);
    return;
  }

  const kitchenSound = ev.target.closest("[data-kitchen-sound]");
  if (kitchenSound) {
    audio.unlock();
    ui.kitchenSound = !ui.kitchenSound;
    if (ui.kitchenSound) audio.play("kitchen_new_ticket");
    render();
    return;
  }

  const toggleStock = ev.target.closest("[data-toggle-stock]");
  if (toggleStock) {
    ui.stockDrawerOpen = !ui.stockDrawerOpen;
    render();
    return;
  }

  const toggleAvail = ev.target.closest("[data-toggle-avail]");
  if (toggleAvail) {
    const res = store.toggleItemAvailability(toggleAvail.dataset.toggleAvail, store.getStaffSession()?.name || "Staf");
    if (res.ok) showToast(`${res.item.name}: ${res.item.available ? "Tersedia" : "Habis"}`);
    return;
  }

  const admCat = ev.target.closest("[data-adm-cat]");
  if (admCat) {
    ui.admCategoryId = admCat.dataset.admCat;
    render();
    return;
  }

  const toggleArch = ev.target.closest("[data-toggle-archived]");
  if (toggleArch) {
    ui.admShowArchived = !ui.admShowArchived;
    render();
    return;
  }

  const openMenuForm = ev.target.closest("[data-open-menu-form]");
  if (openMenuForm) {
    const id = openMenuForm.dataset.openMenuForm;
    const state = store.getState();
    const existing = id === "new" ? null : state.items.find((i) => i.id === id) || null;
    openDialogHtml(renderMenuFormDialog(state, existing));
    return;
  }

  const archiveItem = ev.target.closest("[data-archive-item]");
  if (archiveItem) {
    const res = store.toggleArchiveItem(archiveItem.dataset.archiveItem, store.getStaffSession()?.name || "Pemilik Demo");
    if (res.ok) showToast(`${res.item.name} ${res.item.archived ? "diarsipkan" : "dipulihkan"}.`);
    return;
  }

  const toggleTable = ev.target.closest("[data-toggle-table]");
  if (toggleTable) {
    const res = store.toggleTableActive(toggleTable.dataset.toggleTable, store.getStaffSession()?.name || "Pemilik Demo");
    if (res.ok) showToast(`${res.table.label}: ${res.table.active ? "Aktif" : "Nonaktif"}`);
    return;
  }

  const rotateQr = ev.target.closest("[data-rotate-qr]");
  if (rotateQr) {
    const res = store.rotateTableQr(rotateQr.dataset.rotateQr, store.getStaffSession()?.name || "Pemilik Demo");
    if (res.ok) showToast(`QR baru diterbitkan untuk ${res.table.label}.`);
    return;
  }

  const openVoid = ev.target.closest("[data-open-void]");
  if (openVoid) {
    const order = store.getState().orders.find((o) => o.id === openVoid.dataset.openVoid);
    if (order) openDialogHtml(renderVoidDialog(order));
    return;
  }

  if (ev.target.closest("[data-tv-unlock]")) {
    audio.unlock();
    audio.setMaster(ui.tvVolume / 100);
    audio.setMuted(false);
    ui.tvSoundUnlocked = true;
    ui.tvMuted = false;
    announcer.voicesReady(1500).then((voices) => {
      ui.tvVoices = voices;
      if (!ui.tvSelectedVoice && voices[0]) {
        ui.tvSelectedVoice = voices[0].name;
        announcer.setPreferredVoice(voices[0].name);
      }
      render();
    });
    audio.play("tv_ready_call");
    render();
    return;
  }

  if (ev.target.closest("[data-tv-silent]")) {
    ui.tvSoundUnlocked = true;
    ui.tvMuted = true;
    audio.setMuted(true);
    render();
    return;
  }

  if (ev.target.closest("[data-tv-toggle-panel]")) {
    ui.tvPanelOpen = !ui.tvPanelOpen;
    if (ui.tvPanelOpen) {
      announcer.voicesReady(1000).then((voices) => {
        ui.tvVoices = voices;
        render();
      });
    }
    render();
    return;
  }

  if (ev.target.closest("[data-tv-test]")) {
    audio.unlock();
    audio.setMuted(false);
    ui.tvSoundUnlocked = true;
    ui.tvMuted = false;
    audio.play("tv_ready_call");
    window.setTimeout(() => {
      announcer.speakId("Nomor antrean A satu, pesanan siap diambil.");
    }, 650);
    render();
    return;
  }

  if (ev.target.closest("[data-tv-mute]")) {
    ui.tvMuted = !ui.tvMuted;
    audio.setMuted(ui.tvMuted);
    if (ui.tvMuted) announcer.cancelSpeech();
    render();
    return;
  }

  if (ev.target.closest("[data-tv-fullscreen]")) {
    if (document.fullscreenElement) {
      document.exitFullscreen?.();
    } else {
      document.documentElement.requestFullscreen?.();
    }
  }
});

document.addEventListener("keydown", (ev) => {
  if (ev.key === "Escape") {
    for (const openMenu of document.querySelectorAll("details.ss-user[open]")) {
      openMenu.removeAttribute("open");
      openMenu.querySelector("summary")?.focus();
    }
  }
});

// Change & input events
document.addEventListener("change", (ev) => {
  if (ev.target.matches("[data-theme-toggle]")) {
    const next = ev.target.checked ? "dark" : "light";
    setStaffTheme(next);
    showToast(next === "dark" ? "Mode Gelap aktif untuk seluruh layar staf." : "Mode Terang aktif untuk seluruh layar staf.");
    return;
  }
  if (ev.target.matches("#pm-item-form input")) {
    const dlg = ev.target.closest("dialog");
    const itemId = dlg?.querySelector("#pm-item-form")?.dataset.itemId;
    const state = store.getState();
    const item = state.items.find((i) => i.id === itemId);
    if (dlg && item) updateItemDialogTotal(dlg, item.price, item.available && state.outlet.acceptingOrders);
    return;
  }
  if (ev.target.id === "m-photo-file") {
    const file = ev.target.files?.[0];
    const dlg = ev.target.closest("dialog");
    const errEl = dlg?.querySelector("#pm-menu-error");
    if (!file || !dlg) return;
    resizeImageToJpegDataUrl(file)
      .then((dataUrl) => {
        const hiddenInput = dlg.querySelector("#m-photo-url");
        const preview = dlg.querySelector("#m-photo-preview");
        const clearBtn = dlg.querySelector("#m-photo-clear");
        if (hiddenInput) hiddenInput.value = dataUrl;
        if (preview) {
          const img = document.createElement("img");
          img.src = dataUrl;
          img.alt = "Pratinjau foto menu";
          img.width = 96;
          img.height = 96;
          preview.replaceChildren(img);
        }
        if (clearBtn) clearBtn.hidden = false;
        if (errEl) errEl.hidden = true;
      })
      .catch((err) => {
        if (errEl) {
          errEl.textContent = err?.message || "Gagal memproses foto.";
          errEl.hidden = false;
        }
      });
    return;
  }
  if (ev.target.matches('input[name="counterPay"]')) {
    ui.counterPayment = ev.target.value;
    return;
  }
  if (ev.target.matches("[data-tv-volume]")) {
    ui.tvVolume = Number.parseInt(ev.target.value, 10) || 80;
    audio.setMaster(ui.tvVolume / 100);
    return;
  }
  if (ev.target.matches("[data-tv-voice]")) {
    ui.tvSelectedVoice = ev.target.value;
    announcer.setPreferredVoice(ui.tvSelectedVoice);
  }
});

document.addEventListener("input", (ev) => {
  if (ev.target.id === "cs-menu-search") {
    applyCustomerSearchFilter(ev.target.value);
    return;
  }
  if (ev.target.id === "ks-menu-search") {
    applyKasirSearchFilter(ev.target.value);
    return;
  }
  if (ev.target.id === "adm-menu-search") {
    applyAdminSearchFilter(ev.target.value);
    return;
  }
  if (ev.target.id === "ks-cash-input") {
    ui.cashInput = ev.target.value;
    const form = ev.target.closest("#kasir-pay-form");
    const bill = store.getState().orders.find((o) => o.billCode === form?.dataset.billCode);
    if (bill && form) {
      const diff = (Number.parseInt(ui.cashInput, 10) || 0) - bill.total;
      const submitBtn = form.querySelector('button[type="submit"]');
      const box = form.querySelector("#ks-change-box");
      const display = form.querySelector("#ks-change-display");
      const note = form.querySelector("#ks-change-note");
      if (submitBtn) submitBtn.disabled = diff < 0;
      if (box) box.dataset.kind = diff < 0 ? "short" : diff === 0 ? "exact" : "enough";
      if (note) note.textContent = diff < 0 ? "Uang diterima belum cukup" : diff === 0 ? "Uang pas, tidak ada kembalian" : "Kembalian untuk pembeli";
      if (display) display.textContent = diff >= 0 ? rupiah(diff) : `Kurang ${rupiah(Math.abs(diff))}`;
    }
  }
});

// Form submissions
document.addEventListener("submit", (ev) => {
  const form = ev.target;
  if (!(form instanceof HTMLFormElement)) return;

  if (form.id === "pm-item-form") {
    ev.preventDefault();
    const state = store.getState();
    const item = state.items.find((i) => i.id === form.dataset.itemId);
    if (!item || !item.available || !state.outlet.acceptingOrders) return;
    const selectedOptIds = [];
    for (const fs of form.querySelectorAll("fieldset[data-group-id]")) {
      const min = Number.parseInt(fs.dataset.min || "0", 10);
      const max = Number.parseInt(fs.dataset.max || "1", 10);
      const checked = Array.from(fs.querySelectorAll("input:checked")).map((i) => i.value);
      if (checked.length < min || checked.length > max) {
        const err = form.querySelector("#pm-item-error");
        if (err) {
          err.textContent = `Harap pilih opsi sesuai ketentuan (${min} sampai ${max}).`;
          err.hidden = false;
        }
        return;
      }
      selectedOptIds.push(...checked);
    }
    const qty = Number.parseInt(form.querySelector("#pm-item-qty")?.textContent || "1", 10) || 1;
    const note = form.querySelector("#pm-item-note")?.value || "";
    addLineToCart(ui.cart, state, item, selectedOptIds, qty, note);
    form.closest("dialog")?.close();
    showToast(`${item.name} ditambahkan ke keranjang.`);
    render();
    return;
  }

  if (form.id === "checkout-form") {
    ev.preventDefault();
    const fd = new FormData(form);
    const res = store.placeOrder({
      serviceMode: form.dataset.serviceMode,
      tableToken: form.dataset.tableToken || null,
      pickupSlot: form.dataset.pickupSlot || ui.pickupSlot || null,
      paymentMethod: String(fd.get("paymentMethod") || "qris"),
      lines: ui.cart,
      nickname: String(fd.get("nickname") || ""),
      orderNote: String(fd.get("orderNote") || ""),
    });
    if (!res.ok) {
      ui.errorMessage = res.error;
      render();
      return;
    }
    ui.cart = [];
    ui.checkoutOpen = false;
    navigate(`/pesanan/${res.order.publicToken}`);
    return;
  }

  if (form.id === "staff-login-form") {
    ev.preventDefault();
    const fd = new FormData(form);
    const res = store.loginStaff(fd.get("code"), fd.get("pin"));
    if (!res.ok) {
      ui.errorMessage = res.error;
      render();
      return;
    }
    const fallback = res.staff.role === "kitchen" ? "/staff/antrean" : res.staff.role === "cashier" ? "/staff/kasir" : "/staff/menu";
    navigate(form.dataset.next || fallback);
    return;
  }

  if (form.id === "kasir-lookup-form") {
    ev.preventDefault();
    const fd = new FormData(form);
    const code = normalizeBillCode(fd.get("bill"));
    ui.billQuery = code;
    const found = store.getState().orders.find((o) => o.billCode === code && o.status === "awaiting_cash");
    if (!found) {
      ui.errorMessage = `Kode tagihan ${code || "-"} tidak ditemukan pada daftar tagihan tunai menunggu.`;
    } else {
      ui.selectedBillCode = found.billCode;
      ui.cashInput = String(found.total);
      ui.errorMessage = "";
    }
    render();
    return;
  }

  if (form.id === "kasir-pay-form") {
    ev.preventDefault();
    const fd = new FormData(form);
    const res = store.confirmCashPayment(
      form.dataset.billCode,
      fd.get("cash"),
      store.getStaffSession()?.name || "Kasir Demo"
    );
    if (!res.ok) {
      ui.errorMessage = res.error;
      render();
      return;
    }
    ui.lastPaidOrder = res.order;
    ui.selectedBillCode = "";
    ui.billQuery = "";
    ui.cashInput = "";
    ui.errorMessage = "";
    showToast(`Tagihan lunas. Nomor antrean ${res.order.queueCode} dikirim ke dapur.`);
    render();
    return;
  }

  if (form.id === "kasir-counter-form") {
    ev.preventDefault();
    const fd = new FormData(form);
    const pay = String(fd.get("counterPay") || "cash");
    const total = ui.counterCart.reduce((s, l) => s + l.lineTotal, 0);
    const res = store.createCounterOrder({
      lines: ui.counterCart,
      paymentMethod: pay,
      cashReceived: pay === "cash" ? total : null,
      cashierName: store.getStaffSession()?.name || "Kasir Demo",
    });
    if (!res.ok) {
      ui.errorMessage = res.error;
      render();
      return;
    }
    ui.counterCart = [];
    ui.lastPaidOrder = res.order;
    ui.errorMessage = "";
    showToast(`Pesanan bungkus ${res.order.queueCode} masuk antrean dapur.`);
    render();
    return;
  }

  if (form.id === "pm-menu-form") {
    ev.preventDefault();
    const fd = new FormData(form);
    const rawPhoto = String(fd.get("photoUrl") || "").trim();
    const res = store.saveMenuItem({
      id: form.dataset.editId || null,
      name: fd.get("name"),
      categoryId: fd.get("categoryId"),
      price: fd.get("price"),
      description: fd.get("description"),
      prepMinutes: fd.get("prepMinutes"),
      photoUrl: rawPhoto ? rawPhoto : null,
    }, store.getStaffSession()?.name || "Pemilik Demo");
    if (!res.ok) {
      const err = form.querySelector("#pm-menu-error");
      if (err) {
        err.textContent = res.error;
        err.hidden = false;
      }
      return;
    }
    form.closest("dialog")?.close();
    showToast(`Menu "${res.item.name}" disimpan.`);
    return;
  }

  if (form.id === "pm-void-form") {
    ev.preventDefault();
    const fd = new FormData(form);
    const res = store.voidOrder(
      form.dataset.orderId,
      fd.get("pin"),
      fd.get("reason"),
      store.getStaffSession()?.name || "Pemilik Demo"
    );
    if (!res.ok) {
      const err = form.querySelector("#pm-void-error");
      if (err) {
        err.textContent = res.error;
        err.hidden = false;
      }
      return;
    }
    form.closest("dialog")?.close();
    showToast(`Transaksi ${res.order.queueCode || res.order.billCode} berhasil di-void.`);
    return;
  }

  if (form.id === "pm-settings-form") {
    ev.preventDefault();
    const fd = new FormData(form);
    store.updateOutletSettings({
      name: String(fd.get("name") || ""),
      acceptingOrders: form.querySelector('input[name="acceptingOrders"]')?.checked === true,
      tvTheme: String(fd.get("tvTheme") || "dark"),
    }, store.getStaffSession()?.name || "Pemilik Demo");
    showToast("Pengaturan outlet disimpan dan disinkronkan.");
    return;
  }

  if (form.id === "pm-leftover-form") {
    ev.preventDefault();
    const fd = new FormData(form);
    const res = store.recordLeftover(
      fd.get("itemId"),
      fd.get("qty"),
      fd.get("note"),
      store.getStaffSession()?.name || "Pemilik Demo"
    );
    if (res.ok) {
      showToast(`Sisa porsi ${res.entry.itemName} (${res.entry.qty} porsi) dicatat.`);
    } else {
      showToast(res.error);
    }
    return;
  }

  if (form.id === "pm-pin-form") {
    ev.preventDefault();
    const staff = store.getStaffSession();
    if (!staff) return;
    const fd = new FormData(form);
    const res = store.changeStaffPin(staff.id, fd.get("oldPin"), fd.get("newPin"));
    const errEl = form.querySelector("#pm-pin-error");
    if (!res.ok) {
      if (errEl) {
        errEl.textContent = res.error;
        errEl.hidden = false;
      }
      return;
    }
    if (errEl) errEl.hidden = true;
    form.reset();
    showToast(`PIN untuk ${staff.code} berhasil diperbarui.`);
  }
});

// Realtime state sync listener (same tab + cross-tab via BroadcastChannel)
store.subscribe((state, event) => {
  const path = window.location.pathname;
  if (event?.kind === "tv_call" && path.startsWith("/tv/")) {
    announceTvCall(event.call || state.tvCall);
  }
  if (event?.kind === "order_paid" && path.startsWith("/staff/antrean") && ui.kitchenSound) {
    if (event.at > ui.lastKitchenChimeAt) {
      ui.lastKitchenChimeAt = event.at;
      audio.play("kitchen_new_ticket");
    }
  }
  if (event?.kind === "tv_call" && path.startsWith("/pesanan/")) {
    const token = decodeURIComponent(path.slice(9));
    const currentOrder = state.orders.find((o) => o.publicToken === token);
    if (currentOrder && currentOrder.queueCode === event.queueCode) {
      audio.play("phone_ready");
    }
  }
  render();
});

// Zero-flicker targeted live clock, kitchen elapsed SLA, payment countdown, and undo bar updates
window.setInterval(() => {
  const now = Date.now();
  const state = store.getState();
  const clockText = hhmm(now, state.outlet.utcOffsetMinutes);
  for (const el of document.querySelectorAll("[data-clock]")) {
    el.textContent = clockText;
  }

  for (const el of document.querySelectorAll("[data-elapsed-from]")) {
    const startMs = Number(el.dataset.elapsedFrom);
    if (!Number.isFinite(startMs)) continue;
    const elapsed = Math.max(0, now - startMs);
    el.textContent = mmss(elapsed);
    const ticket = el.closest(".ticket");
    if (ticket) {
      ticket.classList.toggle("sla-crit", elapsed > 15 * 60 * 1000);
      ticket.classList.toggle("sla-warn", elapsed > 10 * 60 * 1000 && elapsed <= 15 * 60 * 1000);
    }
  }

  for (const el of document.querySelectorAll("[data-countdown-until]")) {
    const untilMs = Number(el.dataset.countdownUntil);
    if (!Number.isFinite(untilMs)) continue;
    const rem = Math.max(0, untilMs - now);
    const valEl = el.querySelector("[data-countdown-value]");
    if (valEl) valEl.textContent = mmss(rem);
    el.classList.toggle("is-expired", rem === 0);
    el.classList.toggle("is-warning", rem > 0 && rem < 180000);
  }

  let undoExpired = false;
  for (const bar of document.querySelectorAll("[data-undo-until]")) {
    const untilMs = Number(bar.dataset.undoUntil);
    if (!Number.isFinite(untilMs)) continue;
    if (now >= untilMs) {
      undoExpired = true;
    } else {
      const sec = Math.ceil((untilMs - now) / 1000);
      const txt = bar.querySelector("[data-undo-text]");
      if (txt) txt.textContent = `Baru ditandai siap (${sec} dtk)`;
    }
  }
  if (undoExpired && !document.querySelector("dialog[open]")) {
    render();
  }
}, 1000);

window.addEventListener("popstate", () => {
  ui.checkoutOpen = false;
  render();
});

render();
