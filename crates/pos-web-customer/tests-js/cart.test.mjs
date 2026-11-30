// node --test crates/pos-web-customer/tests-js: the CartV1 rules of cart.js (02 4.5; BUILD_SPEC
// 9.5): one line per configuration, 20 portions per line, 30 lines, 12 h lifetime, validated on
// read; the server prices everything again (06 SEC-06).
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  CART_TTL_MS, MAX_LINES, MAX_QTY, estimate, hash, lineKey, lineOf,
  perItem, portions, putLine, shape, toInputs, validCart,
} from "../assets/js/cart.js";
import { fromOrderLines } from "../assets/js/restore.js";

const NOW = 1795748400000;
// The empty cart menu.js starts with (02 4.5 CartV1).
const emptyCart = (outletId, context, serviceMode, nowMs) => ({ v: 1, outlet_id: outletId, context, service_mode: serviceMode, lines: [], updated_at: nowMs });
const line = (item, qty, opts = [], note = null, price = 15000, extra = 0) => ({
  key: lineKey(item, opts, note), item_id: item, qty, option_ids: opts, note, name: item, labels: [], price, extra,
});

test("the line key ignores option order and changes with the note", () => {
  assert.equal(lineKey("i1", ["b", "a"], null), lineKey("i1", ["a", "b"], ""));
  assert.notEqual(lineKey("i1", ["a"], null), lineKey("i1", ["a"], "tanpa daun bawang"));
  assert.match(hash("x"), /^[0-9a-f]{8}$/);
});

test("same configuration merges, capped at 20 portions", () => {
  let cart = emptyCart("o1", { kind: "counter", outlet_slug: "demo" }, "takeaway", NOW);
  cart = putLine(cart, line("i1", 15), NOW);
  cart = putLine(cart, line("i1", 9), NOW);
  assert.equal(cart.lines.length, 1);
  assert.equal(cart.lines[0].qty, MAX_QTY);
  cart = putLine(cart, line("i2", 1, ["o1"], null, 10000, 2000), NOW);
  assert.equal(portions(cart), 21);
  assert.deepEqual(lineOf({ id: "i3", name: "Es Teh", price: 5000 }), { key: lineKey("i3", [], null), item_id: "i3", qty: 1, option_ids: [], note: null, name: "Es Teh", labels: [], price: 5000, extra: 0 });
  assert.equal(estimate(cart), 20 * 15000 + 12000);
});

test("an edited line keeps its place; a 31st line is refused", () => {
  let cart = emptyCart("o1", null, "takeaway", NOW);
  for (let i = 0; i < 3; i += 1) cart = putLine(cart, line(`i${i}`, 1), NOW);
  const edited = line("i1", 2, ["x"]);
  cart = putLine(cart, edited, NOW, cart.lines[1].key);
  assert.deepEqual(cart.lines.map((l) => l.item_id), ["i0", "i1", "i2"]);
  assert.equal(cart.lines[1].qty, 2);
  let full = emptyCart("o1", null, "takeaway", NOW);
  for (let i = 0; i < MAX_LINES; i += 1) full = putLine(full, line(`n${i}`, 1), NOW);
  assert.equal(putLine(full, line("extra", 1), NOW), null);
});

test("a stored cart is used only when valid, of this outlet and younger than 12 h", () => {
  const cart = putLine(emptyCart("o1", null, "takeaway", NOW), line("i1", 1), NOW);
  assert.equal(validCart(cart, "o1", NOW + 1000), true);
  assert.equal(validCart(cart, "o2", NOW), false);
  assert.equal(validCart(cart, "o1", NOW + CART_TTL_MS), false);
  assert.equal(validCart({ ...cart, lines: [{ ...cart.lines[0], qty: 21 }] }, "o1", NOW), false);
  assert.equal(validCart({ ...cart, lines: [{ ...cart.lines[0], price: "15000" }] }, "o1", NOW), false);
  assert.equal(validCart({ ...cart, pending_order: { t: "AAAAAAAAAAAAAAAAAAAAAA" } }, "o1", NOW), true);
  assert.equal(validCart({ ...cart, pending_order: { t: "<script>" } }, "o1", NOW), false);
  assert.equal(validCart({ ...cart, v: 2 }, "o1", NOW), false);
  assert.equal(validCart(null, "o1", NOW), false);
});

test("inputs carry the seen price; order lines come back as cart lines", () => {
  const cart = putLine(emptyCart("o1", null, "takeaway", NOW), line("i1", 2, ["a"], "pedas"), NOW);
  assert.deepEqual(toInputs(cart)[0], {
    key: cart.lines[0].key, item_id: "i1", qty: 2, option_ids: ["a"], note: "pedas", seen_unit_price: 15000,
  });
  const back = fromOrderLines([
    { item_id: "i1", qty: 2, name: "Mie", option_labels: ["Level 2"], options: [{ option_id: "a" }], note: "pedas", unit_price: 15000, options_price: 2000 },
    { item_id: null, qty: 1, name: "Hapus" },
  ]);
  assert.equal(back.length, 1);
  assert.equal(back[0].key, lineKey("i1", ["a"], "pedas"));
  assert.equal(back[0].extra, 2000);
  assert.deepEqual(back[0].labels, ["Level 2"]);
});

// 02 C1 `c1.card.in_cart`: a card counts the portions of its item over every configuration.
test("each item counts its portions over all of its lines", () => {
  let cart = emptyCart("o1", { kind: "counter", outlet_slug: "demo" }, "takeaway", NOW);
  assert.equal(perItem(cart).size, 0);
  cart = putLine(cart, line("i1", 2), NOW);
  cart = putLine(cart, line("i1", 3, ["pedas"]), NOW);
  cart = putLine(cart, line("i1", 1, [], "tanpa es"), NOW);
  cart = putLine(cart, line("i2", 4), NOW);
  const per = perItem(cart);
  assert.equal(per.get("i1"), 6);
  assert.equal(per.get("i2"), 4);
  assert.equal(per.get("i3"), undefined);
  assert.equal([...per.values()].reduce((a, b) => a + b, 0), portions(cart));
});

// 10.2 S5 AC (EXB-01): the open menu renders again when the snapshot's items change beyond
// availability; availability alone is painted in place and never renders the page again.
test("the menu shape ignores availability and sees archive, restore, price and options", () => {
  const opt = (id, available = true) => ({ id, name: id, price_delta: 0, is_default: false, available });
  const item = (id, price = 12000, available = true, options = [opt("o1")]) => ({
    id, name: id, description: null, price, photo_url: null, thumb_url: null, prep_minutes: null, available,
    option_groups: [{ id: "g1", name: "Level", min_select: 0, max_select: 1, options }],
  });
  const menu = (...items) => ({ menu_version: "v1", rendered_at: 1, categories: [{ id: "c1", name: "Minuman", items }] });
  const base = shape(menu(item("kopi"), item("teh")));
  assert.equal(shape({ ...menu(item("kopi"), item("teh")), menu_version: "v2", rendered_at: 9 }), base, "only the categories count");
  assert.equal(shape(menu(item("kopi", 12000, false), item("teh", 12000, true, [opt("o1", false)]))), base, "sold out stays in place");
  assert.notEqual(shape(menu(item("teh"))), base, "archived");
  assert.equal(shape(menu(item("kopi"), item("teh"))), base, "restored");
  assert.notEqual(shape(menu(item("kopi", 13000), item("teh"))), base, "price");
  assert.notEqual(shape(menu(item("kopi"), item("teh", 12000, true, [opt("o2")]))), base, "options");
  assert.notEqual(shape({ categories: [{ ...menu(item("kopi"), item("teh")).categories[0], name: "Kopi" }] }), base, "category name");
});
