import assert from "node:assert/strict";
import test from "node:test";
import { encodeQrMatrix, qrSvg } from "../dist/assets/demo/qr.js";
import { buildTvSpeech, createInitialSeed, DemoStore, normalizeBillCode, speakNumberId } from "../dist/assets/demo/store.js";

function memoryStorage() {
  const map = new Map();
  return {
    getItem: (k) => (map.has(k) ? map.get(k) : null),
    setItem: (k, v) => map.set(k, String(v)),
    removeItem: (k) => map.delete(k),
  };
}

test("initial seed matches crates/pos-core/src/seed.rs catalog", () => {
  const seed = createInitialSeed(1700000000000);
  assert.equal(seed.outlet.name, "KantinKita (FT UNY Demo)");
  assert.equal(seed.categories.length, 3);
  assert.equal(seed.items.length, 12);
  assert.equal(seed.tables.length, 10);
  assert.equal(seed.staff.length, 3);
  assert.equal(seed.pickupSlots.length, 5);
  const lumpia = seed.items.find((i) => i.name === "Lumpia Sayur");
  assert.ok(lumpia && lumpia.available === false, "Lumpia Sayur starts sold out like pos-core seed");
});

test("KantinKita SDG flows: Pre-Order slot, static QRIS confirmation, and SDG 12 leftover logging", () => {
  const store = new DemoStore(memoryStorage());
  const po = store.placeOrder({
    serviceMode: "preorder",
    pickupSlot: "12.00",
    paymentMethod: "cash",
    lines: [{ itemId: "item_kopi_susu", qty: 1, optionIds: ["opt_dingin"], note: "" }],
  });
  assert.equal(po.ok, true);
  assert.equal(po.order.tableLabel, "Pre-Order 12.00");

  const paidQris = store.confirmStaticQrisPayment(po.order.billCode, "Kasir Demo");
  assert.equal(paidQris.ok, true);
  assert.equal(paidQris.order.paymentMethod, "qris");
  assert.equal(paidQris.order.status, "queued");

  const lft = store.recordLeftover("item_mie_goreng", 3, "Sisa jam tutup", "Pemilik Demo");
  assert.equal(lft.ok, true);
  const rep = store.getDailyReport();
  assert.ok(rep.paperSheetsSaved >= 4);
  assert.ok(rep.leftoverTotalPortions >= 5);
  assert.ok(rep.topItems.length > 0);
});

test("full E2E order lifecycle: customer cash -> cashier -> kitchen -> undo -> ready -> TV -> void -> CSV", () => {
  const store = new DemoStore(memoryStorage());

  // 1. Customer places cash dine-in order at Meja 5
  const placed = store.placeOrder({
    serviceMode: "dine_in",
    tableToken: "demo-meja-5",
    paymentMethod: "cash",
    lines: [{ itemId: "item_mie_goreng", qty: 2, optionIds: ["opt_lv2", "opt_telur"], note: "ekstra sawi" }],
    nickname: "Budi Rahasia",
  });
  assert.equal(placed.ok, true);
  assert.equal(placed.order.status, "awaiting_cash");
  assert.equal(placed.order.total, (15000 + 3000) * 2);

  // 2. Cashier confirms cash payment with change calculation
  const paid = store.confirmCashPayment(placed.order.billCode, 50000, "Kasir Demo");
  assert.equal(paid.ok, true);
  assert.equal(paid.order.status, "queued");
  assert.equal(paid.order.cashChange, 14000);
  assert.equal(paid.order.queueCode, "A-004");

  // 3. Kitchen starts preparing -> marks ready -> undoes within 5s -> marks ready again
  const prep = store.transitionKitchen(paid.order.id, "preparing", "Dapur Demo");
  assert.equal(prep.ok, true);
  assert.equal(prep.order.status, "preparing");

  const ready1 = store.transitionKitchen(paid.order.id, "ready", "Dapur Demo");
  assert.equal(ready1.ok, true);
  assert.equal(ready1.order.status, "ready");
  assert.equal(store.getState().tvCall.code, "A-004");
  assert.equal(store.getState().tvCall.speech.primary, "Nomor antrean A empat, pesanan siap diambil.");

  const undone = store.undoReady(paid.order.id, "Dapur Demo");
  assert.equal(undone.ok, true);
  assert.equal(undone.order.status, "preparing");

  const ready2 = store.transitionKitchen(paid.order.id, "ready", "Dapur Demo");
  assert.equal(ready2.ok, true);

  // 4. Privacy check: CSV export never includes customer nickname and neutralizes formula prefixes
  const csv = store.exportDailyCsv();
  assert.ok(!csv.includes("Budi Rahasia"), "nickname never leaks to CSV");
  assert.ok(csv.includes("A-004"));

  // 5. Void requires owner PIN (111111)
  const badVoid = store.voidOrder(paid.order.id, "222222", "=SUM(A1)", "Kasir Demo");
  assert.equal(badVoid.ok, false);
  const okVoid = store.voidOrder(paid.order.id, "111111", "=SUM(A1)", "Pemilik Demo");
  assert.equal(okVoid.ok, true);
  const csvAfterVoid = store.exportDailyCsv();
  assert.ok(csvAfterVoid.includes("'=SUM(A1)"), "CSV neutralizes spreadsheet formula injection");
});

test("QRIS simulator settles directly into kitchen queue and generates crisp SVG QR", () => {
  const store = new DemoStore(memoryStorage());
  const placed = store.placeOrder({
    serviceMode: "takeaway",
    paymentMethod: "qris",
    lines: [{ itemId: "item_air_mineral", qty: 1, optionIds: [], note: "" }],
  });
  assert.equal(placed.ok, true);
  assert.equal(placed.order.status, "awaiting_payment");

  const settled = store.settleQris(placed.order.publicToken);
  assert.equal(settled.ok, true);
  assert.equal(settled.order.status, "queued");
  assert.ok(settled.order.queueCode.startsWith("A-"));

  const mat = encodeQrMatrix("https://websitepos-id.web.app/q/demo-meja-5");
  assert.ok(mat.length >= 25);
  const svg = qrSvg("https://websitepos-id.web.app/q/demo-meja-5");
  assert.ok(svg.startsWith("<svg ") && svg.includes("</svg>"));
});

test("Indonesian queue speech and bill code normalization", () => {
  assert.equal(normalizeBillCode("b4k9m2"), "B4K-9M2");
  assert.equal(speakNumberId(1), "satu");
  assert.equal(speakNumberId(11), "sebelas");
  assert.equal(speakNumberId(24), "dua puluh empat");
  const sp = buildTvSpeech("A-012", "recall");
  assert.equal(sp.spoken_code, "A dua belas");
  assert.ok(sp.recall.includes("A dua belas"));
});

test("all 12 seed items ship authentic photos, hydrate legacy localStorage, and reject unsafe photo URLs", () => {
  const seed = createInitialSeed(1700000000000);
  for (const item of seed.items) {
    assert.ok(item.photoUrl && item.photoUrl.startsWith("/assets/demo/photos/") && item.photoUrl.endsWith(".jpg"), `missing photoUrl on ${item.name}`);
  }

  // Legacy cached state without photoUrl hydrates automatically on load
  const storage = memoryStorage();
  const legacy = createInitialSeed(1700000000000);
  for (const it of legacy.items) delete it.photoUrl;
  storage.setItem("pm_demo_state_v1", JSON.stringify(legacy));
  const migratedStore = new DemoStore(storage);
  assert.equal(migratedStore.getState().items.filter((i) => i.photoUrl?.endsWith(".jpg")).length, 12);

  // Reject unsafe javascript: URL, allow data:image/jpeg and explicit null removal
  const bad = migratedStore.saveMenuItem({ id: "item_mie_goreng", name: "Mie Goreng Pedas", price: 15000, photoUrl: "javascript:alert(1)" });
  assert.equal(bad.ok, false);
  const okData = migratedStore.saveMenuItem({ id: "item_mie_goreng", name: "Mie Goreng Pedas", price: 15000, photoUrl: "data:image/jpeg;base64,/9j/4AAQSkZJRg==" });
  assert.equal(okData.ok, true);
  assert.ok(okData.item.photoUrl.startsWith("data:image/jpeg;base64,"));
  const removed = migratedStore.saveMenuItem({ id: "item_mie_goreng", name: "Mie Goreng Pedas", price: 15000, photoUrl: null });
  assert.equal(removed.ok, true);
  assert.equal(removed.item.photoUrl, null);
});

test("staff PIN change enforces 6-digit validation and authenticates with updated PIN", () => {
  const store = new DemoStore(memoryStorage());
  const badOld = store.changeStaffPin("stf_cashier", "999999", "654321");
  assert.equal(badOld.ok, false);
  const badLen = store.changeStaffPin("stf_cashier", "222222", "123");
  assert.equal(badLen.ok, false);
  const ok = store.changeStaffPin("stf_cashier", "222222", "654321");
  assert.equal(ok.ok, true);
  assert.equal(store.loginStaff("KASIR", "222222").ok, false);
  assert.equal(store.loginStaff("KASIR", "654321").ok, true);
});
