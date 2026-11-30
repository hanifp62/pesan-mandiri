// Storage keys and identities shared by the customer pages (02 4.5; BUILD_SPEC 9.5): the cart
// key pm_cart_<outlet_id> and its line keys, and the newest entry of the local history pm_history
// ({ t, n, total, at } only; every reader cleans the list again with history-store.js). Pure.

export const MAX_QTY = 20;
export const MAX_LINES = 30;
export const HISTORY_KEY = "pm_history";
export const PREFS_KEY = "pm_prefs";
export const cartKey = (outletId) => `pm_cart_${outletId}`;

/** FNV-1a 32-bit as 8 hex chars (line keys and the order intent hash of 4.6). */
export function hash(text) {
  const s = String(text);
  let h = 0x811c9dc5;
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 0x01000193) >>> 0;
  return h.toString(16).padStart(8, "0");
}

/** One key per configuration: same item, same options and same note merge into one line. */
export const lineKey = (itemId, optionIds, note) => hash([itemId, [...optionIds].sort().join(","), note || ""].join("|"));

/** A stored history list with order snapshot `o` first (at most 30, no second copy of it). */
export const historyWith = (list, o) => [
  { t: o.public_token, n: String(o.outlet.display_name).slice(0, 60), total: o.totals.total, at: o.created_at },
  ...(Array.isArray(list) ? list : []).filter((e) => e?.t !== o.public_token),
].slice(0, MAX_LINES);
