// node --test crates/pos-web-customer/tests-js: copy templates filled at runtime (text.js).
import { test } from "node:test";
import assert from "node:assert/strict";
import { fmt } from "../assets/js/text.js";

test("fmt fills every placeholder and leaves unknown ones", () => {
  assert.equal(fmt("{n} item · {rupiah}", { n: 3, rupiah: "Rp45.000" }), "3 item · Rp45.000");
  assert.equal(fmt("{menu} dan {menu}", { menu: "Es Teh" }), "Es Teh dan Es Teh");
  assert.equal(fmt("Pesanan {kode}", {}), "Pesanan {kode}");
  assert.equal(fmt(undefined, { a: 1 }), "");
});
