// node --test crates/pos-web-admin/tests-js: the pure helpers behind the admin pages (S5 to S8).
// The money vectors must agree with pos-core money::apply_rate_bp (BUILD_SPEC 3.6).
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  applyRateBp, bulkRange, cashVoidGap, chartModel, durationText, fill, fitWithin, groupProblems,
  hour2, moveId, niceTicks, ordersStale, priceCaution, priceProblem, probeState, rateConfirmNeeded,
  rateExample, ruleText, takenInRange, voidErrorPlace,
} from "../assets/js/admin-lib.js";
import { readFileSync } from "node:fs";

const RULES = {
  optional_one: "Opsional, pilih satu",
  optional_up_to: "Opsional, pilih sampai {max}",
  required_n: "Wajib pilih {n}",
  required_range: "Wajib pilih {min} sampai {max}",
};

test("fill replaces known keys and keeps unknown ones", () => {
  assert.equal(fill("Tambah {n} Meja", { n: 5 }), "Tambah 5 Meja");
  assert.equal(fill("{a} dan {b}", { a: "Satu" }), "Satu dan {b}");
  assert.equal(fill("Rp{amount}", { amount: 0 }), "Rp0");
  assert.equal(
    fill("Median {median}, 90% pesanan siap dalam {p90}.", { median: "10 mnt", p90: "18 mnt" }),
    "Median 10 mnt, 90% pesanan siap dalam 18 mnt.",
    "keys with digits, as the S7 prep line"
  );
});

// The shared parse_rupiah vectors (pos-ui test-vectors.json, also run by pos-ui format.rs and
// format.test.mjs): a price the parsers accept has no problem, a refused one always has one.
const VECTORS = JSON.parse(readFileSync(new URL("../../pos-ui/assets/js/test-vectors.json", import.meta.url), "utf8"));

test("priceProblem accepts and refuses exactly what the shared parse_rupiah vectors do", () => {
  for (const [raw, expected] of VECTORS.parse_rupiah) {
    assert.equal(priceProblem(raw) === null, expected !== null, JSON.stringify(raw));
  }
});

test("priceProblem names the pos-core PriceParseError kind (Empty, Invalid, OutOfRange)", () => {
  const cases = {
    empty: ["", "   ", "Rp", "rp ", ".", "...", "Rp.", "\u0085", "\u00a0Rp\u3000"],
    invalid: ["abc", "15,5", "20000000,5", "1,2345rb", "rb", "-20000000", "15,,000", "1jt",
      "\ufeff20000000", "200\ufeff00000", "20000000\ufeff", "15\u200b000"],
    range: ["20000000", "Rp20.000.000", "10.000.001", "20,000,000", "20000rb", "10000,5rb",
      "1234567890123", " rp 11.000.000 ", "20000000\u0085", "\u008520000000", "0000000000005000"],
  };
  for (const [kind, inputs] of Object.entries(cases)) {
    for (const raw of inputs) assert.equal(priceProblem(raw), kind, `${JSON.stringify(raw)}: ${kind}`);
  }
  for (const raw of ["10.000.000", "10000rb", "15500", "15,5rb", "Rp15.500", "0", "15\u0085000"]) {
    assert.equal(priceProblem(raw), null, `${JSON.stringify(raw)}: valid`);
  }
});

test("price caution follows 03 S5.7", () => {
  assert.deepEqual(priceCaution(15000, 150000), { kind: "high", factor: 10 });
  assert.deepEqual(priceCaution(15000, 75000), { kind: null, factor: 0 });
  assert.deepEqual(priceCaution(15000, 75001), { kind: "high", factor: 5 });
  assert.deepEqual(priceCaution(15000, 2000), { kind: "low", factor: 0 });
  assert.deepEqual(priceCaution(15000, 3000), { kind: null, factor: 0 });
  assert.deepEqual(priceCaution(15000, 0), { kind: "zero", factor: 0 });
  assert.deepEqual(priceCaution(0, 15000), { kind: null, factor: 0 });
  assert.deepEqual(priceCaution(15000, Number.NaN), { kind: null, factor: 0 });
});

test("rule text covers the four templates", () => {
  assert.equal(ruleText(0, 1, RULES), "Opsional, pilih satu");
  assert.equal(ruleText(0, 3, RULES), "Opsional, pilih sampai 3");
  assert.equal(ruleText(1, 1, RULES), "Wajib pilih 1");
  assert.equal(ruleText(1, 2, RULES), "Wajib pilih 1 sampai 2");
  assert.equal(ruleText("x", 2, RULES), "");
  for (const s of [ruleText(0, 3, RULES), ruleText(1, 2, RULES)]) {
    assert.ok(!/[\u2013\u2014]/.test(s), "no en or em dash in rule text");
  }
});

test("group problems name every client check", () => {
  const keys = (min, max, names) => groupProblems(min, max, names).map((p) => p.key);
  assert.deepEqual(keys(2, 1, ["Pedas", "Manis"]), ["min_over_max"]);
  assert.deepEqual(keys(1, 1, []), ["need_option"]);
  assert.deepEqual(keys(0, 3, ["Keju", "Telur"]), ["max_over_count"]);
  assert.equal(groupProblems(0, 3, ["Keju", "Telur"])[0].n, 2);
  assert.deepEqual(keys(0, 2, ["Keju", " keju "]), ["duplicate"]);
  assert.equal(groupProblems(0, 2, ["Keju", " keju "])[0].name, "keju");
  assert.deepEqual(keys(1, 1, ["Original"]), ["single_required"]);
  assert.deepEqual(keys(0, 1, ["Pedas", "Tidak Pedas"]), []);
  assert.deepEqual(keys(1, 1, ["  ", ""]), ["need_option"]);
});

test("bulk range preview checks blank, order and the limit", () => {
  assert.deepEqual(bulkRange("1", "10"), { ok: true, n: 10, from: 1, to: 10, error: null });
  assert.deepEqual(bulkRange(" 11 ", "11"), { ok: true, n: 1, from: 11, to: 11, error: null });
  assert.equal(bulkRange("", "10").error, "blank");
  assert.equal(bulkRange("1", "x").error, "blank");
  assert.equal(bulkRange("1.5", "3").error, "blank");
  assert.equal(bulkRange("10", "1").error, "order");
  assert.deepEqual(bulkRange("1", "51"), { ok: false, n: 51, error: "max" });
  assert.equal(bulkRange("1", "50").ok, true);
  assert.equal(bulkRange("1", "5", 4).error, "max");
});

test("moveId swaps neighbours and stops at the edges", () => {
  assert.deepEqual(moveId(["a", "b", "c"], "b", "up"), ["b", "a", "c"]);
  assert.deepEqual(moveId(["a", "b", "c"], "b", "down"), ["a", "c", "b"]);
  assert.deepEqual(moveId(["a", "b", "c"], "a", "up"), ["a", "b", "c"]);
  assert.deepEqual(moveId(["a", "b", "c"], "c", "down"), ["a", "b", "c"]);
  assert.deepEqual(moveId(["a", "b"], "z", "up"), ["a", "b"]);
  const ids = ["a", "b"];
  moveId(ids, "b", "up");
  assert.deepEqual(ids, ["a", "b"], "the input list is not changed");
});

test("rate arithmetic equals pos-core apply_rate_bp (3.6)", () => {
  assert.equal(applyRateBp(50000, 1000), 5000);
  assert.equal(applyRateBp(15500, 1100), 1705);
  assert.equal(applyRateBp(12345, 1000), 1235);
  assert.equal(applyRateBp(5, 1000), 1);
  assert.equal(applyRateBp(4, 1000), 0);
  assert.equal(applyRateBp(50000, 0), 0);
  assert.equal(rateExample(50000, 1000, 500), 57500);
  assert.equal(rateExample(50000, 0, 0), 50000);
  assert.equal(rateExample(50000, 1100, 0), 55500);
});

test("photo downscale keeps the ratio within 1600 px", () => {
  assert.deepEqual(fitWithin(4000, 3000), { width: 1600, height: 1200, scaled: true });
  assert.deepEqual(fitWithin(3000, 4000), { width: 1200, height: 1600, scaled: true });
  assert.deepEqual(fitWithin(1600, 900), { width: 1600, height: 900, scaled: false });
  assert.deepEqual(fitWithin(0, 900), { width: 0, height: 0, scaled: false });
  assert.deepEqual(fitWithin(1000, 500, 500), { width: 500, height: 250, scaled: true });
});

test("nice ticks start at 0 and cover the maximum", () => {
  for (const max of [0, 1, 2, 3, 7, 10, 13, 48, 120]) {
    const ticks = niceTicks(max);
    assert.equal(ticks[0], 0, `ticks of ${max} start at 0`);
    assert.ok(ticks[ticks.length - 1] >= Math.max(1, max), `ticks of ${max} cover it`);
    assert.ok(ticks.length >= 2 && ticks.length <= 4, `ticks of ${max}: ${ticks}`);
    for (const t of ticks) assert.ok(Number.isInteger(t), "integer ticks");
  }
  assert.deepEqual(niceTicks(10), [0, 5, 10]);
});

test("chart model places bars inside the plot and marks the peak", () => {
  const hours = [
    { hour: 10, orders: 2, amount: 40000 },
    { hour: 11, orders: 0, amount: 0 },
    { hour: 12, orders: 9, amount: 180000 },
    { hour: 13, orders: 4, amount: 80000 },
  ];
  const m = chartModel(hours, { width: 400, height: 220 });
  assert.equal(m.bars.length, 4);
  assert.equal(m.peak, 2);
  assert.equal(m.baseline, 220 - 28);
  for (const b of m.bars) {
    assert.ok(b.w <= 24 && b.w >= 4, "bar width within 4 to 24 px");
    assert.ok(b.x >= m.padLeft && b.x + b.w <= m.padLeft + m.plotW + 0.001, "bar inside the plot");
    assert.ok(Math.abs(b.y + b.h - m.baseline) < 0.001, "bars stand on the baseline");
  }
  assert.equal(m.bars[1].h, 0);
  assert.ok(m.bars[2].h > m.bars[3].h && m.bars[3].h > m.bars[0].h);
  assert.equal(m.grid[0].value, 0);
  assert.equal(m.grid[0].y, m.baseline);

  const empty = chartModel([], { width: 400 });
  assert.equal(empty.peak, -1);
  assert.deepEqual(empty.bars, []);

  const quiet = chartModel([{ hour: 9, orders: 0, amount: 0 }], { width: 400 });
  assert.equal(quiet.peak, -1, "no peak label when no order was paid");

  const dense = chartModel(Array.from({ length: 16 }, (_, i) => ({ hour: 7 + i, orders: i, amount: 0 })), { width: 320 });
  assert.equal(dense.labelEvery, 2, "every other hour label on narrow charts");
});

test("hour2 pads hours", () => {
  assert.equal(hour2(8), "08");
  assert.equal(hour2(23), "23");
});

test("the bulk preview names the numbers already in use (AC-S6-02)", () => {
  assert.deepEqual(takenInRange([1, 2, 12, 13, 40], 12, 15), [12, 13]);
  assert.deepEqual(takenInRange([15, 13, 15], 13, 20), [13, 15], "sorted, once each");
  assert.deepEqual(takenInRange([1, 2], 3, 9), []);
  assert.deepEqual(takenInRange([5], 9, 2), [], "a reversed range takes nothing");
  assert.deepEqual(takenInRange(null, 1, 5), []);
});

test("durations follow copy::duration", () => {
  const t = ["{s} dtk", "{m} mnt", "{m} mnt {s} dtk"];
  assert.equal(durationText(45, t), "45 dtk");
  assert.equal(durationText(720, t), "12 mnt");
  assert.equal(durationText(750, t), "12 mnt 30 dtk");
  assert.equal(durationText(-3, t), "0 dtk");
  assert.equal(durationText(59.9, t), "59 dtk");
});

test("the cash gap is the voided cash (06 SEC-34)", () => {
  const staff = [{ confirmations: 12, amount: 330000 }, { confirmations: 8, amount: 215000 }];
  assert.deepEqual(cashVoidGap({ orders: 19, amount: 523000 }, staff), { n: 1, amount: 22000 });
  assert.deepEqual(cashVoidGap({ orders: 20, amount: 545000 }, staff), { n: 0, amount: 0 });
  assert.deepEqual(cashVoidGap(undefined, []), { n: 0, amount: 0 });
});

test("the orders list is stale when the live totals count other rows", () => {
  assert.equal(ordersStale("43", "2", { paid_orders: 43, voided_orders: 2 }), false);
  assert.equal(ordersStale("43", "2", { paid_orders: 46, voided_orders: 2 }), true, "new paid orders");
  assert.equal(ordersStale("43", "2", { paid_orders: 43, voided_orders: 3 }), true, "a void elsewhere");
  assert.equal(ordersStale("0", "0", null), false);
});

test("raising a rate from 0 asks first (03 S8.5, AC-S8-03)", () => {
  assert.equal(rateConfirmNeeded(0, 0, 1000, 0), true);
  assert.equal(rateConfirmNeeded("0", "0", 0, 500), true);
  assert.equal(rateConfirmNeeded(0, 0, 0, 0), false);
  assert.equal(rateConfirmNeeded(1000, 0, 1100, 0), false, "already charging");
});

test("the connection chip follows the probe, the banner waits 3 s (03 2.5)", () => {
  const t0 = 1_000_000;
  // any answer is reachable; nothing is claimed before it
  assert.deepEqual(probeState({ state: "pending", downSince: 0 }, true, t0), { state: "live", downSince: 0, banner: false });
  // the first failure turns the chip at once, without the banner
  const first = probeState({ state: "live", downSince: 0 }, false, t0);
  assert.deepEqual(first, { state: "reconnecting", downSince: t0, banner: false });
  // still down 2.9 s later: no banner yet (no flapping)
  assert.deepEqual(probeState(first, false, t0 + 2900), { state: "reconnecting", downSince: t0, banner: false });
  // 3 s of continuous down time: banner and "Terputus", the start time is kept for the banner
  const long = probeState(first, false, t0 + 3000);
  assert.deepEqual(long, { state: "polling", downSince: t0, banner: true });
  assert.deepEqual(probeState(long, false, t0 + 60000), { state: "polling", downSince: t0, banner: true });
  // one answer ends the down time
  assert.deepEqual(probeState(long, true, t0 + 61000), { state: "live", downSince: 0, banner: false });
  // the wait is a parameter
  assert.equal(probeState(first, false, t0 + 1000, 1000).banner, true);
});

test("a void answer lands under the field it is about (R2-01, DESIGN 7.7)", () => {
  const GONE = "Pemilik yang dipilih sudah tidak aktif. Pesanan belum dibatalkan. Periksa pemilik yang menyetujui, lalu coba lagi.";
  const WRONG = "PIN pemilik tidak cocok.";
  // pos-core's 422 when a manager names none of several owners: its own sentence, under the select
  assert.deepEqual(
    voidErrorPlace({ code: "VALIDATION_FAILED", message: "Periksa isian.", fields: [{ field: "approver_staff_id", rule: "required", message: "Pilih pemilik yang menyetujui pembatalan ini." }] }, GONE),
    { place: "approver", message: "Pilih pemilik yang menyetujui pembatalan ini." }
  );
  // an owner deactivated meanwhile: APPROVER_INVALID with details.field, the PIN was not checked
  const gone = voidErrorPlace({ code: "APPROVER_INVALID", message: WRONG, details: { field: "approver_staff_id" }, fields: [] }, GONE);
  assert.deepEqual(gone, { place: "approver", message: GONE });
  assert.ok(!gone.message.includes("tidak cocok"), "never called a wrong PIN");
  // a wrong PIN, C-22 and the lock stay under the PIN
  assert.deepEqual(voidErrorPlace({ code: "APPROVER_INVALID", message: WRONG, details: { attempts_left: 2 }, fields: [] }, GONE), { place: "pin", message: WRONG });
  assert.equal(voidErrorPlace({ code: "STEP_UP_REQUIRED", message: "Masukkan PIN pemilik.", details: { form: "void" } }, GONE).place, "pin");
  assert.equal(voidErrorPlace({ code: "STAFF_LOCKED", message: "Dikunci.", details: null }, GONE).place, "pin");
  // the reason's own message under the reason; anything else in the dialog's alert line
  assert.deepEqual(
    voidErrorPlace({ code: "VALIDATION_FAILED", message: "Periksa isian.", fields: [{ field: "reason", message: "Isi alasan 3 sampai 200 karakter." }] }, GONE),
    { place: "reason", message: "Isi alasan 3 sampai 200 karakter." }
  );
  assert.deepEqual(
    voidErrorPlace({ code: "VALIDATION_FAILED", message: "Periksa isian.", fields: [{ field: "refund", message: "Pilih cara mengembalikan uang." }] }, GONE),
    { place: "form", message: "Pilih cara mengembalikan uang." }
  );
  assert.deepEqual(voidErrorPlace({ code: "ORDER_NOT_VOIDABLE", message: "Pesanan ini tidak bisa dibatalkan." }, GONE), { place: "form", message: "Pesanan ini tidak bisa dibatalkan." });
  assert.equal(voidErrorPlace(null, GONE).place, "form");
});
