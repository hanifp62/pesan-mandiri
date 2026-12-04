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
  assert.equal(seed.outlet.name, "Kantin Demo");
  assert.equal(seed.categories.length, 3);
  assert.equal(seed.items.length, 12);
  assert.equal(seed.tables.length, 10);
  assert.equal(seed.staff.length, 3);
  const lumpia = seed.items.find((i) => i.name === "Lumpia Sayur");
  assert.ok(lumpia && lumpia.available === false, "Lumpia Sayur starts sold out like pos-core seed");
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
