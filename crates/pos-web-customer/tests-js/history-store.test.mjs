// node --test crates/pos-web-customer/tests-js: pm_history (BUILD_SPEC 9.5, 06 SEC-63, 02 AC-C8-02):
// exactly { t, n, total, at }, newest first, at most 30, pruned after 30 days, and any injected
// value dropped without being executed or rendered.
import { test } from "node:test";
import assert from "node:assert/strict";
import { MAX_AGE_MS, MAX_ENTRIES, clean, validEntry, withEntry, without } from "../assets/js/history-store.js";

const NOW = 1795748400000;
const token = (i) => `tok${String(i).padStart(19, "0")}`;
const entry = (i, at = NOW - i * 1000) => ({ t: token(i), n: "Kantin Demo", total: 10000 + i, at });

test("a well-formed entry passes", () => {
  assert.equal(token(1).length, 22);
  assert.equal(validEntry(entry(1)), true);
});

test("SEC-63: injected or malformed entries are dropped", () => {
  const bad = [
    { t: "<img src=x onerror=alert(1)>", n: "x", total: 1, at: NOW },
    { t: token(1), n: "<script>alert(1)</script>".repeat(5), total: 1, at: NOW },
    { ...entry(2), queue_code: "A-001" },
    { ...entry(3), nickname: "Budi" },
    { t: token(4), n: "", total: 1, at: NOW },
    { t: token(5), n: "Kantin", total: -1, at: NOW },
    { t: token(6), n: "Kantin", total: 1.5, at: NOW },
    { t: token(7), n: "Kantin", total: 1, at: "kemarin" },
    "javascript:alert(1)",
    null,
    [token(8)],
  ];
  assert.deepEqual(clean(bad, NOW), []);
  assert.deepEqual(clean("not a list", NOW), []);
  assert.deepEqual(clean(null, NOW), []);
});

test("newest first, unique tokens, at most 30, nothing older than 30 days", () => {
  const list = [];
  for (let i = 0; i < 40; i += 1) list.push(entry(i));
  list.push(entry(1));
  list.push({ ...entry(99), at: NOW - MAX_AGE_MS - 1 });
  const out = clean(list.reverse(), NOW);
  assert.equal(out.length, MAX_ENTRIES);
  assert.equal(out[0].t, token(0));
  assert.equal(new Set(out.map((e) => e.t)).size, out.length);
  assert.ok(out.every((e, i) => i === 0 || out[i - 1].at >= e.at));
  assert.ok(!out.some((e) => e.t === token(99)));
});

test("withEntry puts the new order first and replaces an older copy", () => {
  const list = [entry(1), entry(2)];
  const next = withEntry(list, { ...entry(2), at: NOW + 5 }, NOW);
  assert.deepEqual(next.map((e) => e.t), [token(2), token(1)]);
  assert.deepEqual(Object.keys(next[0]).sort(), ["at", "n", "t", "total"]);
});

test("without removes one token", () => {
  assert.deepEqual(without([entry(1), entry(2)], token(1), NOW).map((e) => e.t), [token(2)]);
});
