// node --test crates/pos-ui/tests-js: format.js must agree with pos_ui::format and pos-core on
// every shared vector (BUILD_SPEC 3.6, 3.7, 9.7, 12.3 "JS vectors equal Rust vectors").
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  businessDate, hhmm, longDate, mmss, parsePercentInput, parseRupiahInput, percentLabel, rupiah, spellCode,
} from "../assets/js/format.js";

const vectors = JSON.parse(readFileSync(new URL("../assets/js/test-vectors.json", import.meta.url), "utf8"));

test("rupiah vectors", () => {
  for (const [n, s] of vectors.rupiah) assert.equal(rupiah(n), s, `rupiah(${n})`);
});

test("percent vectors", () => {
  for (const [bp, s] of vectors.percent) assert.equal(percentLabel(bp), s, `percent(${bp})`);
});

test("mmss vectors", () => {
  for (const [ms, s] of vectors.mmss) assert.equal(mmss(ms), s, `mmss(${ms})`);
});

test("hhmm vectors", () => {
  for (const [ms, offset, s] of vectors.hhmm) assert.equal(hhmm(ms, offset), s, `hhmm(${ms}, ${offset})`);
  assert.equal(hhmm(Number.MAX_SAFE_INTEGER, 420), "--.--");
});

test("business date and long date vectors (3.7)", () => {
  for (const [ms, offset, s] of vectors.business_date) assert.equal(businessDate(ms, offset), s, `businessDate(${ms}, ${offset})`);
  for (const [ms, offset, s] of vectors.long_date) assert.equal(longDate(ms, offset), s, `longDate(${ms}, ${offset})`);
  assert.equal(businessDate(Number.MAX_SAFE_INTEGER, 420), "");
});

test("parse rupiah vectors (3.6)", () => {
  for (const [input, expected] of vectors.parse_rupiah) assert.equal(parseRupiahInput(input), expected, `parse(${JSON.stringify(input)})`);
});

test("parse percent vectors (3.6)", () => {
  for (const [input, expected] of vectors.parse_percent) assert.equal(parsePercentInput(input), expected, `percent(${JSON.stringify(input)})`);
});

test("spell code vectors", () => {
  for (const [input, expected] of vectors.spell_code) assert.equal(spellCode(input), expected);
});
