// The cart of the menu document (02 4.5 CartV1): pure functions over plain objects, no DOM and
// no storage, so node --test covers them. The browser keeps display snapshots only; the server
// prices everything again on every quote and order (06 SEC-06).

import { MAX_LINES, MAX_QTY, lineKey } from "./keys.js";

export * from "./keys.js";
export const MAX_PORTIONS = 50;
export const CART_TTL_MS = 12 * 3600 * 1000;

const str = (v) => typeof v === "string";
const int = Number.isSafeInteger;
const arr = Array.isArray;
const okLine = (l) => l && str(l.key) && str(l.item_id) && str(l.name) && int(l.qty) && l.qty >= 1 && l.qty <= MAX_QTY
  && arr(l.option_ids) && arr(l.labels) && (l.note === null || str(l.note)) && int(l.price) && int(l.extra);

/** A stored cart is used only when it is well-formed, of this outlet and younger than 12 h. */
export const validCart = (c, outletId, nowMs) => c?.v === 1 && c.outlet_id === outletId
  && arr(c.lines) && c.lines.length <= MAX_LINES && c.lines.every(okLine) && int(c.updated_at)
  && nowMs - c.updated_at < CART_TTL_MS && (c.pending_order === undefined || /^[\w-]{22}$/.test(c.pending_order?.t));

/** Portions and the local estimate (display only until the quote arrives). */
export const portions = (cart) => cart.lines.reduce((n, l) => n + l.qty, 0);
export const estimate = (cart) => cart.lines.reduce((n, l) => n + (l.price + l.extra) * l.qty, 0);

/** Portions per menu item over all its lines (the card caption `c1.card.in_cart`, 02 C1). */
export const perItem = (cart) => cart.lines.reduce((m, l) => m.set(l.item_id, (m.get(l.item_id) || 0) + l.qty), new Map());

/** A cart line for an item and its choices. */
export const lineOf = (it, ids = [], labels = [], note = null, qty = 1, extra = 0) => ({
  key: lineKey(it.id, ids, note), item_id: it.id, qty, option_ids: ids, note, name: it.name, labels, price: it.price, extra,
});

/**
 * Adds a line or merges it into the line with the same key (quantity capped at 20). With
 * `replaceKey`, the edited line is replaced at its position (02 AC-C2-08). Returns the new
 * cart, or null when the cart already has 30 lines.
 */
export function putLine(cart, line, nowMs, replaceKey = null) {
  const lines = cart.lines.slice();
  const at = replaceKey ? lines.findIndex((l) => l.key === replaceKey) : -1;
  if (at >= 0) lines.splice(at, 1);
  const same = lines.findIndex((l) => l.key === line.key);
  if (same >= 0) lines[same] = { ...lines[same], qty: Math.min(MAX_QTY, lines[same].qty + line.qty) };
  else if (lines.length >= MAX_LINES) return null;
  else lines.splice(at >= 0 ? at : lines.length, 0, line);
  return { ...cart, lines, updated_at: nowMs };
}

/**
 * What the server rendered of a snapshot's categories: everything but availability, which menu.js
 * paints in place. An archived or restored item, a price, a name or options change it, so the
 * page renders again (10.2 S5 AC); an item or option selling out does not.
 */
export const shape = (m) => JSON.stringify(m.categories, (k, v) => (k === "available" ? 0 : v));

/** The 5.2 `LineInput` list (seen_unit_price lets the quote report a price change). */
export const toInputs = (cart) => cart.lines.map((l) => ({
  key: l.key, item_id: l.item_id, qty: l.qty, option_ids: l.option_ids, note: l.note, seen_unit_price: l.price,
}));
