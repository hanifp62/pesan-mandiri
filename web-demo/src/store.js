// Pesan Mandiri v0.1.1 live demo state engine.
// Mirrors crates/pos-core/src/seed.rs, order transitions, cash billing, kitchen undo,
// TV queue privacy allowlist, CSV export, and cross-tab realtime sync.

import { businessDate } from "../ui/js/format.js";

export const STORAGE_KEY = "pm_demo_state_v1";
export const SESSION_KEY = "pm_demo_staff_session_v1";
export const HISTORY_KEY = "pm_demo_customer_history_v1";
export const THEME_COOKIES = ["pm_theme_kasir", "pm_theme_antrean", "pm_theme_admin"];
export const UNDO_WINDOW_MS = 5000;
export const PAYMENT_TTL_MS = 15 * 60 * 1000;

const CHANNEL_NAME = "pm_demo_sync_v1";
const BILL_ALPHABET = "23456789ABCDEFGHJKLMNPQRSTUVWXYZ";

const INDONESIAN_DIGITS = {
  0: "nol",
  1: "satu",
  2: "dua",
  3: "tiga",
  4: "empat",
  5: "lima",
  6: "enam",
  7: "tujuh",
  8: "delapan",
  9: "sembilan",
};

function uid(prefix) {
  const rnd = Math.random().toString(36).slice(2, 10);
  return `${prefix}_${Date.now().toString(36)}_${rnd}`;
}

function makeBillCode(existing) {
  for (let attempt = 0; attempt < 32; attempt += 1) {
    let raw = "";
    for (let i = 0; i < 6; i += 1) {
      raw += BILL_ALPHABET[Math.floor(Math.random() * BILL_ALPHABET.length)];
    }
    const formatted = `${raw.slice(0, 3)}-${raw.slice(3)}`;
    if (!existing.has(formatted)) return formatted;
  }
  return `B${String(Date.now()).slice(-2)}-${String(Math.floor(Math.random() * 900 + 100))}`;
}

export function normalizeBillCode(input) {
  const clean = String(input || "").toUpperCase().replace(/[^0-9A-Z]/g, "");
  if (clean.length === 6) return `${clean.slice(0, 3)}-${clean.slice(3)}`;
  return clean;
}

export function speakNumberId(n) {
  const num = Math.trunc(Number(n) || 0);
  if (num <= 0) return "nol";
  if (num < 10) return INDONESIAN_DIGITS[num];
  if (num === 10) return "sepuluh";
  if (num === 11) return "sebelas";
  if (num < 20) return `${INDONESIAN_DIGITS[num - 10]} belas`;
  if (num < 100) {
    const tens = Math.floor(num / 10);
    const rem = num % 10;
    return rem ? `${INDONESIAN_DIGITS[tens]} puluh ${INDONESIAN_DIGITS[rem]}` : `${INDONESIAN_DIGITS[tens]} puluh`;
  }
  if (num < 200) {
    const rem = num - 100;
    return rem ? `seratus ${speakNumberId(rem)}` : "seratus";
  }
  const hundreds = Math.floor(num / 100);
  const rem = num % 100;
  return rem ? `${INDONESIAN_DIGITS[hundreds]} ratus ${speakNumberId(rem)}` : `${INDONESIAN_DIGITS[hundreds]} ratus`;
}

// Mirrors crates/pos-core speech builder: queue code only, zero personal data (UU PDP).
export function buildTvSpeech(code, kind = "first") {
  const [prefix, rawDigits] = String(code || "A-001").split("-");
  const num = Number.parseInt(rawDigits || "1", 10) || 1;
  const spokenCode = `${prefix || "A"} ${speakNumberId(num)}`;
  return {
    lang: "id-ID",
    spoken_code: spokenCode,
    primary: `Nomor antrean ${spokenCode}, pesanan siap diambil.`,
    repeat: `Sekali lagi, nomor antrean ${spokenCode}, silakan ambil pesanan di konter.`,
    recall: `Panggilan ulang, nomor antrean ${spokenCode}, pesanan siap diambil.`,
    kind,
  };
}

export function createInitialSeed(now = Date.now()) {
  const categories = [
    { id: "cat_makanan", name: "Makanan", sortOrder: 0 },
    { id: "cat_camilan", name: "Camilan", sortOrder: 1 },
    { id: "cat_minuman", name: "Minuman", sortOrder: 2 },
  ];

  const optionGroups = [
    {
      id: "grp_level",
      name: "Level pedas",
      minSelect: 1,
      maxSelect: 1,
      options: [
        { id: "opt_lv0", name: "Level 0", priceDelta: 0, isDefault: false, available: true },
        { id: "opt_lv1", name: "Level 1", priceDelta: 0, isDefault: false, available: true },
        { id: "opt_lv2", name: "Level 2", priceDelta: 0, isDefault: false, available: true },
        { id: "opt_lv3", name: "Level 3", priceDelta: 0, isDefault: false, available: true },
        { id: "opt_lv4", name: "Level 4", priceDelta: 0, isDefault: false, available: true },
        { id: "opt_lv5", name: "Level 5", priceDelta: 0, isDefault: false, available: true },
      ],
    },
    {
      id: "grp_penyajian",
      name: "Penyajian",
      minSelect: 1,
      maxSelect: 1,
      options: [
        { id: "opt_dingin", name: "Dingin", priceDelta: 0, isDefault: true, available: true },
        { id: "opt_hangat", name: "Hangat", priceDelta: 0, isDefault: false, available: true },
      ],
    },
    {
      id: "grp_tambahan",
      name: "Tambahan",
      minSelect: 0,
      maxSelect: 2,
      options: [
        { id: "opt_telur", name: "Telur ceplok", priceDelta: 3000, isDefault: false, available: true },
        { id: "opt_kerupuk", name: "Kerupuk", priceDelta: 2000, isDefault: false, available: true },
      ],
    },
  ];

  const items = [
    { id: "item_mie_goreng", categoryId: "cat_makanan", name: "Mie Goreng Pedas", price: 15000, groupIds: ["grp_level", "grp_tambahan"], prepMinutes: 8, available: true, archived: false, photoUrl: "/assets/demo/photos/mie-goreng-pedas.jpg", description: "Mi goreng dengan sayuran dan pilihan level pedas." },
    { id: "item_mie_kuah", categoryId: "cat_makanan", name: "Mie Kuah Ayam", price: 16000, groupIds: ["grp_level", "grp_tambahan"], prepMinutes: 8, available: true, archived: false, photoUrl: "/assets/demo/photos/mie-kuah-ayam.jpg", description: "Mi kuah kaldu ayam dengan sawi." },
    { id: "item_nasi_goreng", categoryId: "cat_makanan", name: "Nasi Goreng Telur", price: 17000, groupIds: ["grp_level", "grp_tambahan"], prepMinutes: 10, available: true, archived: false, photoUrl: "/assets/demo/photos/nasi-goreng-telur.jpg", description: "Nasi goreng dengan telur orak-arik." },
    { id: "item_ayam_geprek", categoryId: "cat_makanan", name: "Nasi Ayam Geprek", price: 18000, groupIds: ["grp_level"], prepMinutes: 10, available: true, archived: false, photoUrl: "/assets/demo/photos/nasi-ayam-geprek.jpg", description: "Nasi dengan ayam goreng tepung yang digeprek." },
    { id: "item_pangsit", categoryId: "cat_camilan", name: "Pangsit Goreng", price: 10000, groupIds: [], prepMinutes: 5, available: true, archived: false, photoUrl: "/assets/demo/photos/pangsit-goreng.jpg", description: "Pangsit isi ayam, lima buah." },
    { id: "item_tahu_crispy", categoryId: "cat_camilan", name: "Tahu Crispy", price: 8000, groupIds: [], prepMinutes: 5, available: true, archived: false, photoUrl: "/assets/demo/photos/tahu-crispy.jpg", description: "Tahu goreng tepung yang renyah." },
    { id: "item_kentang", categoryId: "cat_camilan", name: "Kentang Goreng", price: 12000, groupIds: [], prepMinutes: 6, available: true, archived: false, photoUrl: "/assets/demo/photos/kentang-goreng.jpg", description: "Kentang goreng dengan saus sambal." },
    { id: "item_lumpia", categoryId: "cat_camilan", name: "Lumpia Sayur", price: 9000, groupIds: [], prepMinutes: 5, available: false, archived: false, photoUrl: "/assets/demo/photos/lumpia-sayur.jpg", description: "Lumpia isi sayuran." },
    { id: "item_es_teh", categoryId: "cat_minuman", name: "Es Teh Manis", price: 5000, groupIds: ["grp_penyajian"], prepMinutes: 2, available: true, archived: false, photoUrl: "/assets/demo/photos/es-teh-manis.jpg", description: "Teh manis segar." },
    { id: "item_jeruk_peras", categoryId: "cat_minuman", name: "Jeruk Peras", price: 7000, groupIds: ["grp_penyajian"], prepMinutes: 3, available: true, archived: false, photoUrl: "/assets/demo/photos/jeruk-peras.jpg", description: "Jeruk peras segar." },
    { id: "item_kopi_susu", categoryId: "cat_minuman", name: "Kopi Susu", price: 12000, groupIds: ["grp_penyajian"], prepMinutes: 3, available: true, archived: false, photoUrl: "/assets/demo/photos/kopi-susu.jpg", description: "Kopi dengan susu." },
    { id: "item_air_mineral", categoryId: "cat_minuman", name: "Air Mineral", price: 4000, groupIds: [], prepMinutes: 1, available: true, archived: false, photoUrl: "/assets/demo/photos/air-mineral.jpg", description: "Air mineral botol." },
  ];

  const tables = Array.from({ length: 10 }, (_, idx) => {
    const number = idx + 1;
    return {
      id: `tbl_${number}`,
      number,
      label: `Meja ${number}`,
      qrToken: `demo-meja-${number}`,
      active: true,
    };
  });

  const staff = [
    { id: "stf_owner", code: "PEMILIK", name: "Pemilik Demo", role: "owner", pin: "111111", active: true },
    { id: "stf_cashier", code: "KASIR", name: "Kasir Demo", role: "cashier", pin: "222222", active: true },
    { id: "stf_kitchen", code: "DAPUR", name: "Dapur Demo", role: "kitchen", pin: "333333", active: true },
  ];

  // Sample active workflow orders derived strictly from the 12 demo items so every surface
  // (Kasir, Dapur, TV, Laporan) is immediately testable without fabricated names.
  const orders = [
    {
      id: "ord_seed_1",
      publicToken: "sim-a001",
      billCode: "K7M-3P9",
      queueNo: 1,
      queueCode: "A-001",
      serviceMode: "dine_in",
      tableNumber: 2,
      tableLabel: "Meja 2",
      nickname: "",
      orderNote: "",
      paymentMethod: "qris",
      paymentStatus: "paid",
      status: "ready",
      lines: [
        { itemId: "item_nasi_goreng", name: "Nasi Goreng Telur", qty: 1, unitPrice: 17000, options: [{ name: "Level 2", priceDelta: 0 }, { name: "Telur ceplok", priceDelta: 3000 }], note: "tanpa acar", lineTotal: 20000 },
        { itemId: "item_es_teh", name: "Es Teh Manis", qty: 1, unitPrice: 5000, options: [{ name: "Dingin", priceDelta: 0 }], note: "", lineTotal: 5000 },
      ],
      total: 25000,
      cashReceived: null,
      cashChange: null,
      cashierName: null,
      createdAt: now - 9 * 60 * 1000,
      paidAt: now - 8 * 60 * 1000,
      preparingAt: now - 6 * 60 * 1000,
      readyAt: now - 2 * 60 * 1000,
      undoUntil: null,
      pickedUpAt: null,
      expiresAt: now + PAYMENT_TTL_MS,
      voidReason: null,
    },
    {
      id: "ord_seed_2",
      publicToken: "sim-a002",
      billCode: "M4R-8T2",
      queueNo: 2,
      queueCode: "A-002",
      serviceMode: "dine_in",
      tableNumber: 5,
      tableLabel: "Meja 5",
      nickname: "",
      orderNote: "",
      paymentMethod: "cash",
      paymentStatus: "paid",
      status: "preparing",
      lines: [
        { itemId: "item_mie_goreng", name: "Mie Goreng Pedas", qty: 1, unitPrice: 15000, options: [{ name: "Level 3", priceDelta: 0 }], note: "", lineTotal: 15000 },
        { itemId: "item_pangsit", name: "Pangsit Goreng", qty: 1, unitPrice: 10000, options: [], note: "", lineTotal: 10000 },
      ],
      total: 25000,
      cashReceived: 50000,
      cashChange: 25000,
      cashierName: "Kasir Demo",
      createdAt: now - 5 * 60 * 1000,
      paidAt: now - 4 * 60 * 1000,
      preparingAt: now - 3 * 60 * 1000,
      readyAt: null,
      undoUntil: null,
      pickedUpAt: null,
      expiresAt: now + PAYMENT_TTL_MS,
      voidReason: null,
    },
    {
      id: "ord_seed_3",
      publicToken: "sim-a003",
      billCode: "P9N-5W4",
      queueNo: 3,
      queueCode: "A-003",
      serviceMode: "takeaway",
      tableNumber: null,
      tableLabel: "Bungkus",
      nickname: "",
      orderNote: "",
      paymentMethod: "qris",
      paymentStatus: "paid",
      status: "queued",
      lines: [
        { itemId: "item_ayam_geprek", name: "Nasi Ayam Geprek", qty: 1, unitPrice: 18000, options: [{ name: "Level 1", priceDelta: 0 }], note: "sambal pisah", lineTotal: 18000 },
        { itemId: "item_air_mineral", name: "Air Mineral", qty: 1, unitPrice: 4000, options: [], note: "", lineTotal: 4000 },
      ],
      total: 22000,
      cashReceived: null,
      cashChange: null,
      cashierName: null,
      createdAt: now - 2 * 60 * 1000,
      paidAt: now - 90 * 1000,
      preparingAt: null,
      readyAt: null,
      undoUntil: null,
      pickedUpAt: null,
      expiresAt: now + PAYMENT_TTL_MS,
      voidReason: null,
    },
    {
      id: "ord_seed_4",
      publicToken: "sim-cash-1",
      billCode: "B4K-9M2",
      queueNo: null,
      queueCode: null,
      serviceMode: "dine_in",
      tableNumber: 3,
      tableLabel: "Meja 3",
      nickname: "",
      orderNote: "",
      paymentMethod: "cash",
      paymentStatus: "pending",
      status: "awaiting_cash",
      lines: [
        { itemId: "item_mie_kuah", name: "Mie Kuah Ayam", qty: 1, unitPrice: 16000, options: [{ name: "Level 2", priceDelta: 0 }, { name: "Kerupuk", priceDelta: 2000 }], note: "", lineTotal: 18000 },
        { itemId: "item_jeruk_peras", name: "Jeruk Peras", qty: 1, unitPrice: 7000, options: [{ name: "Dingin", priceDelta: 0 }], note: "", lineTotal: 7000 },
      ],
      total: 25000,
      cashReceived: null,
      cashChange: null,
      cashierName: null,
      createdAt: now - 60 * 1000,
      paidAt: null,
      preparingAt: null,
      readyAt: null,
      undoUntil: null,
      pickedUpAt: null,
      expiresAt: now + 14 * 60 * 1000,
      voidReason: null,
    },
  ];

  const pickupSlots = [
    { id: "slot_1130", time: "11.30", quota: 15 },
    { id: "slot_1145", time: "11.45", quota: 15 },
    { id: "slot_1200", time: "12.00", quota: 20 },
    { id: "slot_1215", time: "12.15", quota: 15 },
    { id: "slot_1230", time: "12.30", quota: 15 },
  ];

  const leftoverLogs = [
    { id: "lft_seed_1", itemId: "item_nasi_goreng", itemName: "Nasi Goreng Telur", qty: 2, note: "Sisa porsi sebelum tutup", at: now - 35 * 60 * 1000, actor: "Pemilik Demo" },
  ];

  return {
    version: 1,
    outlet: {
      slug: "demo",
      name: "KantinKita (FT UNY Demo)",
      qrisMerchantName: "KANTINKITA FT UNY",
      privacyContact: "Pengelola KantinKita [Contoh Simulasi]",
      utcOffsetMinutes: 420,
      isDemo: true,
      acceptingOrders: true,
      tvTheme: "dark",
    },
    categories,
    optionGroups,
    items,
    tables,
    staff,
    pickupSlots,
    leftoverLogs,
    nextQueueNo: 4,
    orders,
    tvCall: {
      code: "A-001",
      serviceMode: "dine_in",
      kind: "first",
      atMs: now - 2 * 60 * 1000,
      speech: buildTvSpeech("A-001", "first"),
    },
    auditLog: [
      {
        id: "aud_init",
        at: now - 10 * 60 * 1000,
        actor: "Sistem",
        action: "demo.seeded",
        detail: "Data simulasi Kantin Demo v0.1.1 disiapkan (12 menu, 10 meja).",
      },
    ],
    lastEvent: null,
    updatedAt: now,
  };
}

export class DemoStore {
  constructor(storage = globalThis.localStorage) {
    this.storage = storage || null;
    this.listeners = new Set();
    this.channel = typeof globalThis.BroadcastChannel === "function" ? new globalThis.BroadcastChannel(CHANNEL_NAME) : null;
    if (this.channel && typeof this.channel.unref === "function") this.channel.unref();
    this.state = this._load();

    if (this.channel) {
      this.channel.onmessage = (ev) => {
        if (ev?.data?.type === "sync" && ev.data.state) {
          this.state = ev.data.state;
          this._emit(ev.data.event || null);
        }
      };
    }
    if (typeof globalThis.addEventListener === "function") {
      globalThis.addEventListener("storage", (ev) => {
        if (ev.key === STORAGE_KEY && ev.newValue) {
          try {
            this.state = JSON.parse(ev.newValue);
            this._emit(this.state.lastEvent || null);
          } catch (_) {
            // ignore corrupted storage writes from another tab
          }
        }
      });
    }
  }

  _load() {
    if (this.storage) {
      try {
        const raw = this.storage.getItem(STORAGE_KEY);
        if (raw) {
          const parsed = JSON.parse(raw);
          if (parsed && parsed.version === 1 && Array.isArray(parsed.items)) {
            // Hydrate canonical demo photos onto cached states saved before photos shipped,
            // while respecting explicit null (photo removed by Admin).
            const fresh = createInitialSeed();
            const defaults = new Map(fresh.items.map((it) => [it.id, it.photoUrl]));
            let migrated = false;
            for (const item of parsed.items) {
              if (item.photoUrl === undefined && defaults.has(item.id)) {
                item.photoUrl = defaults.get(item.id);
                migrated = true;
              }
            }
            if (!Array.isArray(parsed.pickupSlots)) {
              parsed.pickupSlots = fresh.pickupSlots;
              migrated = true;
            }
            if (!Array.isArray(parsed.leftoverLogs)) {
              parsed.leftoverLogs = fresh.leftoverLogs;
              migrated = true;
            }
            if (parsed.outlet && parsed.outlet.name === "Kantin Demo") {
              parsed.outlet.name = fresh.outlet.name;
              parsed.outlet.qrisMerchantName = fresh.outlet.qrisMerchantName;
              migrated = true;
            }
            if (migrated) this._persist(parsed, null, false);
            return parsed;
          }
        }
      } catch (_) {
        // fall back to fresh seed
      }
    }
    const seed = createInitialSeed();
    this._persist(seed, null, false);
    return seed;
  }

  _persist(nextState, event = null, notify = true) {
    nextState.updatedAt = Date.now();
    nextState.lastEvent = event ? { ...event, at: nextState.updatedAt } : null;
    this.state = nextState;
    if (this.storage) {
      try {
        this.storage.setItem(STORAGE_KEY, JSON.stringify(nextState));
      } catch (_) {
        // storage quota fallback keeps in-memory state functional
      }
    }
    if (this.channel && notify) {
      try {
        this.channel.postMessage({ type: "sync", state: nextState, event: nextState.lastEvent });
      } catch (_) {
        // ignore closed channel
      }
    }
    if (notify) this._emit(nextState.lastEvent);
  }

  _emit(event) {
    for (const fn of this.listeners) {
      try {
        fn(this.state, event);
      } catch (_) {
        // listener failure must not halt other subscribers
      }
    }
  }

  subscribe(fn) {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  getState() {
    return this.state;
  }

  _clone() {
    return JSON.parse(JSON.stringify(this.state));
  }

  _issueQueue(draft) {
    const no = draft.nextQueueNo;
    draft.nextQueueNo += 1;
    const code = `A-${String(no).padStart(3, "0")}`;
    return { no, code };
  }

  _audit(draft, actor, action, detail) {
    draft.auditLog.unshift({ id: uid("aud"), at: Date.now(), actor, action, detail });
    if (draft.auditLog.length > 100) draft.auditLog.length = 100;
  }

  resetSimulation() {
    const fresh = createInitialSeed();
    this._persist(fresh, { kind: "reset" });
    return fresh;
  }

  getStaffSession() {
    if (!this.storage) return null;
    try {
      const raw = this.storage.getItem(SESSION_KEY);
      if (!raw) return null;
      const sess = JSON.parse(raw);
      const found = this.state.staff.find((s) => s.id === sess.id && s.active);
      return found ? { id: found.id, code: found.code, name: found.name, role: found.role } : null;
    } catch (_) {
      return null;
    }
  }

  loginStaff(code, pin) {
    const cleanCode = String(code || "").trim().toUpperCase();
    const cleanPin = String(pin || "").trim();
    const member = this.state.staff.find((s) => s.code === cleanCode && s.active);
    if (!member || member.pin !== cleanPin) {
      return { ok: false, error: "Kode staf atau PIN tidak cocok. Gunakan akun simulasi: PEMILIK / 111111, KASIR / 222222, atau DAPUR / 333333." };
    }
    const sess = { id: member.id, code: member.code, name: member.name, role: member.role };
    if (this.storage) this.storage.setItem(SESSION_KEY, JSON.stringify(sess));
    const draft = this._clone();
    this._audit(draft, member.name, "staff.login", `${member.code} (${member.role}) masuk.`);
    this._persist(draft, { kind: "staff_login", staffId: member.id });
    return { ok: true, staff: sess };
  }

  logoutStaff() {
    if (this.storage) this.storage.removeItem(SESSION_KEY);
    this._emit({ kind: "staff_logout" });
  }

  changeStaffPin(staffId, oldPin, newPin) {
    const cleanNew = String(newPin || "").trim();
    if (!/^[0-9]{6}$/.test(cleanNew)) {
      return { ok: false, error: "PIN baru harus tepat 6 digit angka." };
    }
    const draft = this._clone();
    const member = draft.staff.find((s) => s.id === staffId);
    if (!member || member.pin !== String(oldPin || "").trim()) {
      return { ok: false, error: "PIN lama tidak cocok." };
    }
    member.pin = cleanNew;
    this._audit(draft, member.name, "staff.change_pin", `${member.code} mengubah PIN.`);
    this._persist(draft, { kind: "staff_updated" });
    return { ok: true };
  }

  getCustomerHistoryTokens() {
    if (!this.storage) return [];
    try {
      const list = JSON.parse(this.storage.getItem(HISTORY_KEY) || "[]");
      return Array.isArray(list) ? list : [];
    } catch (_) {
      return [];
    }
  }

  rememberOrderToken(token) {
    if (!this.storage || !token) return;
    const prev = this.getCustomerHistoryTokens().filter((t) => t !== token);
    prev.unshift(token);
    if (prev.length > 30) prev.length = 30;
    this.storage.setItem(HISTORY_KEY, JSON.stringify(prev));
  }

  clearCustomerHistory() {
    if (this.storage) this.storage.removeItem(HISTORY_KEY);
    this._emit({ kind: "history_cleared" });
  }

  placeOrder({ serviceMode, tableToken = null, pickupSlot = null, paymentMethod, lines, nickname = "", orderNote = "" }) {
    const draft = this._clone();
    if (!draft.outlet.acceptingOrders) {
      return { ok: false, error: "Pesanan QR sedang dijeda sementara oleh kasir." };
    }
    if (!Array.isArray(lines) || lines.length === 0) {
      return { ok: false, error: "Keranjang masih kosong. Pilih minimal satu menu." };
    }
    let table = null;
    if (serviceMode === "dine_in") {
      table = draft.tables.find((t) => t.qrToken === tableToken && t.active);
      if (!table) return { ok: false, error: "QR meja tidak aktif atau tidak ditemukan." };
    }
    let slotObj = null;
    if (serviceMode === "preorder") {
      slotObj = (draft.pickupSlots || []).find((s) => s.time === pickupSlot);
      if (!slotObj) return { ok: false, error: "Pilih slot waktu ambil pre-order terlebih dahulu." };
      const used = draft.orders.filter(
        (o) => o.serviceMode === "preorder" && o.pickupSlot === slotObj.time && !["cancelled", "voided"].includes(o.status)
      ).length;
      if (used >= slotObj.quota) return { ok: false, error: `Kuota slot ${slotObj.time} sudah penuh. Pilih slot lain.` };
    }

    const builtLines = [];
    let total = 0;
    for (const reqLine of lines) {
      const item = draft.items.find((i) => i.id === reqLine.itemId && !i.archived);
      if (!item || !item.available) {
        return { ok: false, error: `Menu "${reqLine.name || "pilihan"}" sedang habis. Hapus dari keranjang untuk lanjut.` };
      }
      const qty = Math.max(1, Math.min(99, Math.trunc(Number(reqLine.qty) || 1)));
      const opts = [];
      let optSum = 0;
      for (const optId of reqLine.optionIds || []) {
        for (const grp of draft.optionGroups) {
          const foundOpt = grp.options.find((o) => o.id === optId);
          if (foundOpt) {
            opts.push({ name: foundOpt.name, priceDelta: foundOpt.priceDelta });
            optSum += foundOpt.priceDelta;
          }
        }
      }
      const lineTotal = (item.price + optSum) * qty;
      total += lineTotal;
      builtLines.push({
        itemId: item.id,
        name: item.name,
        qty,
        unitPrice: item.price,
        options: opts,
        note: String(reqLine.note || "").trim().slice(0, 120),
        lineTotal,
      });
    }

    const now = Date.now();
    const existingBills = new Set(draft.orders.map((o) => o.billCode));
    const billCode = makeBillCode(existingBills);
    const isQris = paymentMethod === "qris";
    const resolvedMode = serviceMode === "dine_in" ? "dine_in" : serviceMode === "preorder" ? "preorder" : "takeaway";
    const order = {
      id: uid("ord"),
      publicToken: uid("tok"),
      billCode,
      queueNo: null,
      queueCode: null,
      serviceMode: resolvedMode,
      pickupSlot: slotObj ? slotObj.time : null,
      tableNumber: table ? table.number : null,
      tableLabel: table ? table.label : slotObj ? `Pre-Order ${slotObj.time}` : "Bungkus",
      nickname: String(nickname || "").trim().slice(0, 40),
      orderNote: String(orderNote || "").trim().slice(0, 160),
      paymentMethod: isQris ? "qris" : "cash",
      paymentStatus: "pending",
      status: isQris ? "awaiting_payment" : "awaiting_cash",
      lines: builtLines,
      total,
      cashReceived: null,
      cashChange: null,
      cashierName: null,
      createdAt: now,
      paidAt: null,
      preparingAt: null,
      readyAt: null,
      undoUntil: null,
      pickedUpAt: null,
      expiresAt: now + PAYMENT_TTL_MS,
      voidReason: null,
    };

    draft.orders.unshift(order);
    this._audit(draft, "Pelanggan", "order.created", `${order.tableLabel}, ${order.paymentMethod.toUpperCase()}, total ${order.total}.`);
    this._persist(draft, { kind: "order_created", orderId: order.id, paymentMethod: order.paymentMethod });
    this.rememberOrderToken(order.publicToken);
    return { ok: true, order };
  }

  settleQris(publicToken) {
    const draft = this._clone();
    const order = draft.orders.find((o) => o.publicToken === publicToken);
    if (!order) return { ok: false, error: "Pesanan tidak ditemukan." };
    if (order.status !== "awaiting_payment") return { ok: true, order };
    const { no, code } = this._issueQueue(draft);
    const now = Date.now();
    order.queueNo = no;
    order.queueCode = code;
    order.paymentStatus = "paid";
    order.status = "queued";
    order.paidAt = now;
    this._audit(draft, "Simulator QRIS", "payment.qris_settled", `${code} lunas via QRIS (${order.total}).`);
    this._persist(draft, { kind: "order_paid", orderId: order.id, queueCode: code });
    return { ok: true, order };
  }

  failQris(publicToken) {
    const draft = this._clone();
    const order = draft.orders.find((o) => o.publicToken === publicToken);
    if (!order) return { ok: false, error: "Pesanan tidak ditemukan." };
    if (order.status !== "awaiting_payment") return { ok: false, error: "Status pesanan tidak dapat diubah." };
    order.paymentStatus = "failed";
    order.status = "cancelled";
    this._audit(draft, "Simulator QRIS", "payment.qris_failed", `Tagihan ${order.billCode} disimulasikan gagal.`);
    this._persist(draft, { kind: "order_cancelled", orderId: order.id });
    return { ok: true, order };
  }

  switchPaymentMethod(publicToken, nextMethod) {
    const draft = this._clone();
    const order = draft.orders.find((o) => o.publicToken === publicToken);
    if (!order) return { ok: false, error: "Pesanan tidak ditemukan." };
    if (order.status !== "awaiting_payment" && order.status !== "awaiting_cash") {
      return { ok: false, error: "Metode pembayaran hanya dapat diganti sebelum lunas." };
    }
    const isQris = nextMethod === "qris";
    order.paymentMethod = isQris ? "qris" : "cash";
    order.status = isQris ? "awaiting_payment" : "awaiting_cash";
    order.expiresAt = Date.now() + PAYMENT_TTL_MS;
    this._persist(draft, { kind: "order_updated", orderId: order.id });
    return { ok: true, order };
  }

  extendCashBill(publicToken) {
    const draft = this._clone();
    const order = draft.orders.find((o) => o.publicToken === publicToken);
    if (!order || order.status !== "awaiting_cash") return { ok: false, error: "Tagihan tunai tidak aktif." };
    order.expiresAt = Date.now() + PAYMENT_TTL_MS;
    this._persist(draft, { kind: "order_updated", orderId: order.id });
    return { ok: true, order };
  }

  cancelOrder(publicToken) {
    const draft = this._clone();
    const order = draft.orders.find((o) => o.publicToken === publicToken);
    if (!order) return { ok: false, error: "Pesanan tidak ditemukan." };
    if (order.status !== "awaiting_payment" && order.status !== "awaiting_cash") {
      return { ok: false, error: "Pesanan yang sudah dibayar tidak bisa dibatalkan mandiri." };
    }
    order.status = "cancelled";
    order.paymentStatus = "cancelled";
    this._audit(draft, "Pelanggan", "order.cancelled", `Tagihan ${order.billCode} dibatalkan sebelum dibayar.`);
    this._persist(draft, { kind: "order_cancelled", orderId: order.id });
    return { ok: true, order };
  }

  forgetNickname(publicToken) {
    const draft = this._clone();
    const order = draft.orders.find((o) => o.publicToken === publicToken);
    if (!order) return { ok: false, error: "Pesanan tidak ditemukan." };
    order.nickname = "";
    this._persist(draft, { kind: "order_updated", orderId: order.id });
    return { ok: true, order };
  }

  confirmCashPayment(billInput, cashReceived, cashierName = "Kasir Demo") {
    const normalized = normalizeBillCode(billInput);
    const draft = this._clone();
    const order = draft.orders.find((o) => o.billCode === normalized && o.status === "awaiting_cash");
    if (!order) {
      return { ok: false, error: `Kode tagihan ${normalized || "-"} tidak ditemukan atau sudah lunas.` };
    }
    const received = Math.trunc(Number(cashReceived) || 0);
    if (received < order.total) {
      return { ok: false, error: "Uang diterima lebih kecil dari total tagihan." };
    }
    const { no, code } = this._issueQueue(draft);
    const now = Date.now();
    order.queueNo = no;
    order.queueCode = code;
    order.paymentStatus = "paid";
    order.status = "queued";
    order.paidAt = now;
    order.cashReceived = received;
    order.cashChange = received - order.total;
    order.cashierName = cashierName;
    this._audit(draft, cashierName, "cashier.confirm_cash", `${order.billCode} -> ${code}, tunai ${received}, kembali ${order.cashChange}.`);
    this._persist(draft, { kind: "order_paid", orderId: order.id, queueCode: code });
    return { ok: true, order };
  }

  confirmStaticQrisPayment(billInput, cashierName = "Kasir Demo") {
    const normalized = normalizeBillCode(billInput);
    const draft = this._clone();
    const order = draft.orders.find((o) => o.billCode === normalized && (o.status === "awaiting_cash" || o.status === "awaiting_payment"));
    if (!order) {
      return { ok: false, error: `Kode tagihan ${normalized || "-"} tidak ditemukan atau sudah lunas.` };
    }
    const { no, code } = this._issueQueue(draft);
    const now = Date.now();
    order.queueNo = no;
    order.queueCode = code;
    order.paymentMethod = "qris";
    order.paymentStatus = "paid";
    order.status = "queued";
    order.paidAt = now;
    order.cashReceived = null;
    order.cashChange = null;
    order.cashierName = cashierName;
    this._audit(draft, cashierName, "cashier.confirm_qris", `${order.billCode} -> ${code}, lunas QRIS statis kantin (${order.total}).`);
    this._persist(draft, { kind: "order_paid", orderId: order.id, queueCode: code });
    return { ok: true, order };
  }

  recordLeftover(itemId, qty, note = "", actor = "Pemilik Demo") {
    const cleanQty = Math.trunc(Number(qty) || 0);
    if (cleanQty < 0 || cleanQty > 500) {
      return { ok: false, error: "Jumlah sisa porsi harus antara 0 sampai 500." };
    }
    const draft = this._clone();
    const item = draft.items.find((i) => i.id === itemId);
    if (!item) return { ok: false, error: "Menu tidak ditemukan." };
    if (!Array.isArray(draft.leftoverLogs)) draft.leftoverLogs = [];
    const entry = {
      id: uid("lft"),
      itemId: item.id,
      itemName: item.name,
      qty: cleanQty,
      note: String(note || "").trim().slice(0, 120),
      at: Date.now(),
      actor,
    };
    draft.leftoverLogs.unshift(entry);
    this._audit(draft, actor, "sdg12.leftover", `Catat sisa porsi ${item.name}: ${cleanQty} porsi.`);
    this._persist(draft, { kind: "leftover_recorded", entry });
    return { ok: true, entry };
  }

  createCounterOrder({ lines, paymentMethod = "cash", cashReceived = null, cashierName = "Kasir Demo", nickname = "" }) {
    const draft = this._clone();
    if (!Array.isArray(lines) || lines.length === 0) {
      return { ok: false, error: "Pilih minimal satu menu untuk pesanan bungkus." };
    }
    const builtLines = [];
    let total = 0;
    for (const reqLine of lines) {
      const item = draft.items.find((i) => i.id === reqLine.itemId && !i.archived && i.available);
      if (!item) return { ok: false, error: `Menu "${reqLine.name || "pilihan"}" sedang tidak tersedia.` };
      const qty = Math.max(1, Math.min(99, Math.trunc(Number(reqLine.qty) || 1)));
      const opts = [];
      let optSum = 0;
      for (const optId of reqLine.optionIds || []) {
        for (const grp of draft.optionGroups) {
          const foundOpt = grp.options.find((o) => o.id === optId);
          if (foundOpt) {
            opts.push({ name: foundOpt.name, priceDelta: foundOpt.priceDelta });
            optSum += foundOpt.priceDelta;
          }
        }
      }
      const lineTotal = (item.price + optSum) * qty;
      total += lineTotal;
      builtLines.push({
        itemId: item.id,
        name: item.name,
        qty,
        unitPrice: item.price,
        options: opts,
        note: String(reqLine.note || "").trim().slice(0, 120),
        lineTotal,
      });
    }

    const isCash = paymentMethod === "cash";
    const received = isCash ? Math.trunc(Number(cashReceived) || total) : null;
    if (isCash && received < total) {
      return { ok: false, error: "Uang diterima lebih kecil dari total pesanan bungkus." };
    }

    const now = Date.now();
    const { no, code } = this._issueQueue(draft);
    const existingBills = new Set(draft.orders.map((o) => o.billCode));
    const order = {
      id: uid("ord"),
      publicToken: uid("tok"),
      billCode: makeBillCode(existingBills),
      queueNo: no,
      queueCode: code,
      serviceMode: "takeaway",
      tableNumber: null,
      tableLabel: "Bungkus",
      nickname: String(nickname || "").trim().slice(0, 40),
      orderNote: "",
      paymentMethod: isCash ? "cash" : "qris",
      paymentStatus: "paid",
      status: "queued",
      lines: builtLines,
      total,
      cashReceived: received,
      cashChange: isCash ? received - total : null,
      cashierName,
      createdAt: now,
      paidAt: now,
      preparingAt: null,
      readyAt: null,
      undoUntil: null,
      pickedUpAt: null,
      expiresAt: now + PAYMENT_TTL_MS,
      voidReason: null,
    };

    draft.orders.unshift(order);
    this._audit(draft, cashierName, "cashier.counter_order", `Pesanan bungkus ${code} (${order.paymentMethod.toUpperCase()}, ${total}).`);
    this._persist(draft, { kind: "order_paid", orderId: order.id, queueCode: code });
    return { ok: true, order };
  }

  transitionKitchen(orderId, targetStatus, actor = "Dapur Demo") {
    const draft = this._clone();
    const order = draft.orders.find((o) => o.id === orderId);
    if (!order) return { ok: false, error: "Tiket tidak ditemukan." };
    const now = Date.now();
    if (targetStatus === "preparing" && order.status === "queued") {
      order.status = "preparing";
      order.preparingAt = now;
      this._audit(draft, actor, "kitchen.preparing", `${order.queueCode} mulai disiapkan.`);
      this._persist(draft, { kind: "kitchen_preparing", orderId: order.id, queueCode: order.queueCode });
      return { ok: true, order };
    }
    if (targetStatus === "ready" && (order.status === "queued" || order.status === "preparing")) {
      order.status = "ready";
      order.readyAt = now;
      order.undoUntil = now + UNDO_WINDOW_MS;
      draft.tvCall = {
        code: order.queueCode,
        serviceMode: order.serviceMode,
        kind: "first",
        atMs: now,
        speech: buildTvSpeech(order.queueCode, "first"),
      };
      this._audit(draft, actor, "kitchen.ready", `${order.queueCode} siap diambil.`);
      this._persist(draft, { kind: "tv_call", orderId: order.id, queueCode: order.queueCode, call: draft.tvCall });
      return { ok: true, order };
    }
    if (targetStatus === "picked_up" && order.status === "ready") {
      order.status = "picked_up";
      order.pickedUpAt = now;
      order.undoUntil = null;
      if (draft.tvCall && draft.tvCall.code === order.queueCode) {
        draft.tvCall = null;
      }
      this._audit(draft, actor, "kitchen.picked_up", `${order.queueCode} sudah diambil.`);
      this._persist(draft, { kind: "kitchen_picked_up", orderId: order.id, queueCode: order.queueCode });
      return { ok: true, order };
    }
    return { ok: false, error: "Perpindahan status tiket tidak valid." };
  }

  undoReady(orderId, actor = "Dapur Demo") {
    const draft = this._clone();
    const order = draft.orders.find((o) => o.id === orderId);
    if (!order || order.status !== "ready") return { ok: false, error: "Tiket tidak sedang berstatus siap." };
    if (order.undoUntil && Date.now() > order.undoUntil) {
      return { ok: false, error: "Jendela Urungkan 5 detik sudah berakhir." };
    }
    order.status = "preparing";
    order.readyAt = null;
    order.undoUntil = null;
    if (draft.tvCall && draft.tvCall.code === order.queueCode) {
      draft.tvCall = null;
    }
    this._audit(draft, actor, "kitchen.undo_ready", `Status siap ${order.queueCode} diurungkan.`);
    this._persist(draft, { kind: "kitchen_undo", orderId: order.id, queueCode: order.queueCode });
    return { ok: true, order };
  }

  recallOrder(orderId, actor = "Dapur Demo") {
    const draft = this._clone();
    const order = draft.orders.find((o) => o.id === orderId && o.status === "ready");
    if (!order) return { ok: false, error: "Hanya pesanan siap diambil yang dapat dipanggil ulang." };
    const now = Date.now();
    draft.tvCall = {
      code: order.queueCode,
      serviceMode: order.serviceMode,
      kind: "recall",
      atMs: now,
      speech: buildTvSpeech(order.queueCode, "recall"),
    };
    this._audit(draft, actor, "kitchen.recall", `Panggil ulang ${order.queueCode}.`);
    this._persist(draft, { kind: "tv_call", orderId: order.id, queueCode: order.queueCode, call: draft.tvCall });
    return { ok: true, order };
  }

  toggleItemAvailability(itemId, actor = "Staf") {
    const draft = this._clone();
    const item = draft.items.find((i) => i.id === itemId);
    if (!item) return { ok: false, error: "Menu tidak ditemukan." };
    item.available = !item.available;
    this._audit(draft, actor, "menu.availability", `${item.name} -> ${item.available ? "Tersedia" : "Habis"}.`);
    this._persist(draft, { kind: "menu_updated", itemId: item.id });
    return { ok: true, item };
  }

  saveMenuItem(payload, actor = "Pemilik Demo") {
    const name = String(payload.name || "").trim();
    const price = Math.trunc(Number(payload.price) || 0);
    if (!name) return { ok: false, error: "Nama menu wajib diisi." };
    if (price < 500 || price > 10000000) return { ok: false, error: "Harga harus antara Rp500 sampai Rp10.000.000." };
    let nextPhotoUrl;
    if (payload.photoUrl !== undefined) {
      if (payload.photoUrl === null || payload.photoUrl === "") {
        nextPhotoUrl = null;
      } else if (typeof payload.photoUrl === "string") {
        const cleanUrl = payload.photoUrl.trim();
        const isSafeDemoPhoto = cleanUrl.startsWith("/assets/demo/photos/") && /^[a-z0-9/_.-]+$/i.test(cleanUrl);
        const isSafeDataUrl = /^data:image\/(?:jpeg|png|webp);base64,[A-Za-z0-9+/=]+$/.test(cleanUrl) && cleanUrl.length <= 260000;
        if (!isSafeDemoPhoto && !isSafeDataUrl) {
          return { ok: false, error: "Format foto tidak didukung atau ukuran terlalu besar (maks 200 KB setelah kompresi)." };
        }
        nextPhotoUrl = cleanUrl;
      } else {
        return { ok: false, error: "Format foto tidak valid." };
      }
    }
    const draft = this._clone();
    if (payload.id) {
      const existing = draft.items.find((i) => i.id === payload.id);
      if (!existing) return { ok: false, error: "Menu tidak ditemukan." };
      existing.name = name;
      existing.price = price;
      existing.categoryId = payload.categoryId || existing.categoryId;
      existing.description = String(payload.description || "").trim();
      existing.prepMinutes = Math.max(1, Math.min(90, Math.trunc(Number(payload.prepMinutes) || existing.prepMinutes)));
      if (nextPhotoUrl !== undefined) existing.photoUrl = nextPhotoUrl;
      this._audit(draft, actor, "menu.update", `Ubah menu ${existing.name} (${existing.price}).`);
      this._persist(draft, { kind: "menu_updated", itemId: existing.id });
      return { ok: true, item: existing };
    }
    const item = {
      id: uid("item"),
      categoryId: payload.categoryId || draft.categories[0].id,
      name,
      price,
      groupIds: Array.isArray(payload.groupIds) ? payload.groupIds : [],
      prepMinutes: Math.max(1, Math.min(90, Math.trunc(Number(payload.prepMinutes) || 5))),
      available: true,
      archived: false,
      photoUrl: nextPhotoUrl === undefined ? null : nextPhotoUrl,
      description: String(payload.description || "").trim(),
    };
    draft.items.push(item);
    this._audit(draft, actor, "menu.create", `Tambah menu baru ${item.name} (${item.price}).`);
    this._persist(draft, { kind: "menu_updated", itemId: item.id });
    return { ok: true, item };
  }

  toggleArchiveItem(itemId, actor = "Pemilik Demo") {
    const draft = this._clone();
    const item = draft.items.find((i) => i.id === itemId);
    if (!item) return { ok: false, error: "Menu tidak ditemukan." };
    item.archived = !item.archived;
    this._audit(draft, actor, item.archived ? "menu.archive" : "menu.restore", `${item.name}.`);
    this._persist(draft, { kind: "menu_updated", itemId: item.id });
    return { ok: true, item };
  }

  addTable(actor = "Pemilik Demo") {
    const draft = this._clone();
    const nextNum = draft.tables.reduce((m, t) => Math.max(m, t.number), 0) + 1;
    const table = {
      id: `tbl_${nextNum}_${Date.now().toString(36).slice(-3)}`,
      number: nextNum,
      label: `Meja ${nextNum}`,
      qrToken: `demo-meja-${nextNum}`,
      active: true,
    };
    draft.tables.push(table);
    this._audit(draft, actor, "table.create", `Tambah ${table.label}.`);
    this._persist(draft, { kind: "tables_updated" });
    return { ok: true, table };
  }

  toggleTableActive(tableId, actor = "Pemilik Demo") {
    const draft = this._clone();
    const tbl = draft.tables.find((t) => t.id === tableId);
    if (!tbl) return { ok: false, error: "Meja tidak ditemukan." };
    tbl.active = !tbl.active;
    this._audit(draft, actor, "table.toggle", `${tbl.label} -> ${tbl.active ? "Aktif" : "Nonaktif"}.`);
    this._persist(draft, { kind: "tables_updated" });
    return { ok: true, table: tbl };
  }

  rotateTableQr(tableId, actor = "Pemilik Demo") {
    const draft = this._clone();
    const tbl = draft.tables.find((t) => t.id === tableId);
    if (!tbl) return { ok: false, error: "Meja tidak ditemukan." };
    tbl.qrToken = `demo-meja-${tbl.number}-${Math.random().toString(36).slice(2, 6)}`;
    this._audit(draft, actor, "table.rotate_qr", `QR ${tbl.label} diperbarui.`);
    this._persist(draft, { kind: "tables_updated" });
    return { ok: true, table: tbl };
  }

  voidOrder(orderId, ownerPin, reason, actor = "Pemilik Demo") {
    const cleanReason = String(reason || "").trim();
    if (!cleanReason) return { ok: false, error: "Alasan pembatalan (void) wajib diisi." };
    const draft = this._clone();
    const owner = draft.staff.find((s) => s.role === "owner" && s.active);
    if (!owner || owner.pin !== String(ownerPin || "").trim()) {
      return { ok: false, error: "PIN Pemilik tidak cocok. (PIN demo Pemilik: 111111)" };
    }
    const order = draft.orders.find((o) => o.id === orderId);
    if (!order || order.paymentStatus !== "paid") {
      return { ok: false, error: "Hanya pesanan yang sudah lunas yang dapat di-void." };
    }
    order.status = "voided";
    order.paymentStatus = "voided";
    order.voidReason = cleanReason;
    if (draft.tvCall && draft.tvCall.code === order.queueCode) {
      draft.tvCall = null;
    }
    this._audit(draft, actor, "order.void", `${order.queueCode || order.billCode} di-void: ${cleanReason}`);
    this._persist(draft, { kind: "order_voided", orderId: order.id });
    return { ok: true, order };
  }

  updateOutletSettings(patch, actor = "Pemilik Demo") {
    const draft = this._clone();
    if (typeof patch.name === "string" && patch.name.trim()) {
      draft.outlet.name = patch.name.trim().slice(0, 60);
    }
    if (typeof patch.acceptingOrders === "boolean") {
      draft.outlet.acceptingOrders = patch.acceptingOrders;
    }
    if (patch.tvTheme === "dark" || patch.tvTheme === "light") {
      draft.outlet.tvTheme = patch.tvTheme;
    }
    if (typeof patch.privacyContact === "string" && patch.privacyContact.trim()) {
      draft.outlet.privacyContact = patch.privacyContact.trim().slice(0, 120);
    }
    this._audit(draft, actor, "outlet.settings", `Pengaturan outlet diperbarui (QR ${draft.outlet.acceptingOrders ? "buka" : "jeda"}, TV ${draft.outlet.tvTheme}).`);
    this._persist(draft, { kind: "settings_updated" });
    return { ok: true, outlet: draft.outlet };
  }

  triggerTvTestVoice(actor = "Pemilik Demo") {
    const draft = this._clone();
    const now = Date.now();
    const call = {
      code: "A-001",
      serviceMode: "dine_in",
      kind: "first",
      atMs: now,
      speech: buildTvSpeech("A-001", "first"),
    };
    draft.tvCall = call;
    this._audit(draft, actor, "tv.test_voice", "Tes suara TV dikirim ke monitor antrean.");
    this._persist(draft, { kind: "tv_call", call });
    return { ok: true, call };
  }

  getDailyReport() {
    const paid = this.state.orders.filter((o) => o.paymentStatus === "paid");
    const voided = this.state.orders.filter((o) => o.status === "voided");
    const qrisOrders = paid.filter((o) => o.paymentMethod === "qris");
    const cashOrders = paid.filter((o) => o.paymentMethod === "cash");
    const byCashier = new Map();
    for (const o of cashOrders) {
      const key = o.cashierName || "Kasir Demo";
      const cur = byCashier.get(key) || { name: key, count: 0, total: 0 };
      cur.count += 1;
      cur.total += o.total;
      byCashier.set(key, cur);
    }
    const itemSales = new Map();
    let readyDurSumMs = 0;
    let readyDurCount = 0;
    for (const o of paid) {
      for (const l of o.lines) {
        const cur = itemSales.get(l.name) || { name: l.name, qty: 0, revenue: 0 };
        cur.qty += l.qty;
        cur.revenue += l.lineTotal;
        itemSales.set(l.name, cur);
      }
      if (o.readyAt && o.paidAt && o.readyAt >= o.paidAt) {
        readyDurSumMs += o.readyAt - o.paidAt;
        readyDurCount += 1;
      }
    }
    const topItems = Array.from(itemSales.values()).sort((a, b) => b.qty - a.qty).slice(0, 5);
    const leftovers = Array.isArray(this.state.leftoverLogs) ? this.state.leftoverLogs : [];
    const leftoverTotalPortions = leftovers.reduce((s, l) => s + (l.qty || 0), 0);
    const preorderCount = paid.filter((o) => o.serviceMode === "preorder").length;
    const paperSheetsSaved = paid.length;
    const avgReadyMinutes = readyDurCount > 0 ? Math.max(1, Math.round(readyDurSumMs / readyDurCount / 60000)) : 5;
    return {
      date: businessDate(Date.now(), this.state.outlet.utcOffsetMinutes),
      grossRevenue: paid.reduce((s, o) => s + o.total, 0),
      paidCount: paid.length,
      qrisTotal: qrisOrders.reduce((s, o) => s + o.total, 0),
      qrisCount: qrisOrders.length,
      cashTotal: cashOrders.reduce((s, o) => s + o.total, 0),
      cashCount: cashOrders.length,
      voidCount: voided.length,
      voidTotal: voided.reduce((s, o) => s + o.total, 0),
      byCashier: Array.from(byCashier.values()),
      topItems,
      leftovers,
      leftoverTotalPortions,
      preorderCount,
      paperSheetsSaved,
      avgReadyMinutes,
      orders: this.state.orders.filter((o) => o.paymentStatus === "paid" || o.status === "voided"),
    };
  }

  exportDailyCsv() {
    const rep = this.getDailyReport();
    const safeCell = (val) => {
      let s = String(val ?? "");
      if (/^[=+\-@\t\r]/.test(s)) s = `'${s}`;
      if (/[",\n\r]/.test(s)) return `"${s.replace(/"/g, "\"\"")}"`;
      return s;
    };
    const header = ["Tanggal", "No Antrean", "Kode Tagihan", "Layanan", "Metode", "Status", "Total (Rp)", "Kasir", "Alasan Void"];
    const rows = [header.map(safeCell).join(",")];
    for (const o of rep.orders) {
      rows.push([
        businessDate(o.paidAt || o.createdAt, this.state.outlet.utcOffsetMinutes),
        o.queueCode || "-",
        o.billCode,
        o.tableLabel,
        o.paymentMethod.toUpperCase(),
        o.status,
        o.total,
        o.cashierName || "-",
        o.voidReason || "",
      ].map(safeCell).join(","));
    }
    return `\uFEFF${rows.join("\r\n")}\r\n`;
  }
}

export function getStaffTheme(storage = globalThis.localStorage) {
  if (storage) {
    const saved = storage.getItem("pm_demo_staff_theme");
    if (saved === "dark" || saved === "light") return saved;
  }
  return "light";
}

export function setStaffTheme(theme, storage = globalThis.localStorage) {
  const clean = theme === "dark" ? "dark" : "light";
  if (storage) storage.setItem("pm_demo_staff_theme", clean);
  if (typeof document !== "undefined") {
    document.documentElement.setAttribute("data-theme", clean);
    for (const name of THEME_COOKIES) {
      document.cookie = `${name}=${clean}; Path=/staff; Max-Age=31536000; SameSite=Lax`;
    }
  }
  return clean;
}
