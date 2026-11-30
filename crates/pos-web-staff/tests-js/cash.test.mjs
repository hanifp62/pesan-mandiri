// node --test crates/pos-web-staff/tests-js: the cash calculator and cart math of Kasir (3.6,
// 10.2 S2 and S3): the money field, the quick tiles, the change state and the totals the server
// checks as expected_total.
import { test } from "node:test";
import assert from "node:assert/strict";

import {
  CAUTION_CHANGE,
  applyRateBp,
  cartTotals,
  changeState,
  groupThousands,
  hashText,
  parseAmount,
  quickTiles,
} from "../assets/js/cash.js";

test("the money field reads digits only", () => {
  assert.equal(parseAmount("50.000"), 50000);
  assert.equal(parseAmount("Rp 50000"), 50000);
  assert.equal(parseAmount("007"), 7);
  assert.equal(parseAmount(""), null);
  assert.equal(parseAmount("abc"), null);
  assert.equal(parseAmount("1234567890123"), null, "more than 12 digits");
  assert.equal(groupThousands(1500000), "1.500.000");
  assert.equal(groupThousands(0), "0");
  assert.equal(groupThousands(-1), "");
});

test("quick tiles: the exact amount, then distinct round-ups above the total", () => {
  assert.deepEqual(
    quickTiles(38000).map((t) => t.amount),
    [38000, 40000, 50000, 100000],
  );
  assert.equal(quickTiles(38000)[0].exact, true);
  assert.deepEqual(
    quickTiles(50000).map((t) => t.amount),
    [50000, 55000, 60000, 100000],
    "a round total still gets the next notes, without duplicates",
  );
  assert.deepEqual(quickTiles(0).map((t) => t.amount), [0, 5000, 10000, 20000, 50000, 100000]);
  for (const total of [1, 4000, 27500, 99999, 123456]) {
    const amounts = quickTiles(total).map((t) => t.amount);
    assert.equal(new Set(amounts).size, amounts.length, `distinct for ${total}`);
    assert.ok(amounts.slice(1).every((a) => a > total), `above ${total}`);
  }
});

test("the change state", () => {
  assert.deepEqual(changeState(null, 38000), { kind: "empty", change: 0, short: 0, caution: false });
  assert.deepEqual(changeState(30000, 38000), { kind: "short", change: 0, short: 8000, caution: false });
  assert.deepEqual(changeState(38000, 38000), { kind: "exact", change: 0, short: 0, caution: false });
  assert.deepEqual(changeState(50000, 38000), { kind: "enough", change: 12000, short: 0, caution: false });
  assert.equal(changeState(38000 + CAUTION_CHANGE, 38000).caution, true, "Rp100.000 change cautions");
});

test("rates apply on the subtotal, half up to whole rupiah", () => {
  assert.equal(applyRateBp(10000, 1000), 1000);
  assert.equal(applyRateBp(12345, 1000), 1235);
  assert.equal(applyRateBp(12344, 1000), 1234);
  assert.equal(applyRateBp(10000, 0), 0);
  const t = cartTotals(
    [
      { unitPrice: 18000, optionsPrice: 2000, qty: 2 },
      { unitPrice: 5000, optionsPrice: 0, qty: 1 },
    ],
    1000,
    500,
  );
  assert.deepEqual(t, { subtotal: 45000, tax: 4500, service: 2250, total: 51750, itemCount: 3 });
  assert.deepEqual(cartTotals([]), { subtotal: 0, tax: 0, service: 0, total: 0, itemCount: 0 });
});

test("the intent hash is stable and spreads", () => {
  assert.equal(hashText("abc"), hashText("abc"));
  assert.notEqual(hashText("abc"), hashText("abd"));
  assert.match(hashText(""), /^[0-9a-f]{8}$/);
});

test("the counter intent names the order, not the cash handed over (STAFF-V-01)", async () => {
  const { counterIntent } = await import("../assets/js/cash.js");
  const lines = [{ key: "l1", item_id: "m1", qty: 2, option_ids: ["o2", "o1"], note: null, seen_unit_price: 15000 }];
  const cash = (amount) => ({ lines, nickname: null, expected_total: 33000, payment: { method: "cash", amount_received: amount } });
  // a corrected amount after a lost answer keeps the key, so the server replays the first order
  assert.equal(counterIntent(cash(35000)), counterIntent(cash(50000)));
  assert.match(counterIntent(cash(35000)), /^order-create:[0-9a-f]{8}$/);
  // the option order inside a line does not matter; what is ordered does
  const reordered = { ...cash(35000), lines: [{ ...lines[0], option_ids: ["o1", "o2"] }] };
  assert.equal(counterIntent(reordered), counterIntent(cash(35000)));
  assert.notEqual(counterIntent({ ...cash(35000), expected_total: 34000 }), counterIntent(cash(35000)));
  assert.notEqual(counterIntent({ ...cash(35000), lines: [{ ...lines[0], qty: 3 }] }), counterIntent(cash(35000)));
  assert.notEqual(counterIntent({ ...cash(35000), nickname: "Budi" }), counterIntent(cash(35000)));
  assert.notEqual(counterIntent({ ...cash(35000), payment: { method: "qris" } }), counterIntent(cash(35000)));
});
