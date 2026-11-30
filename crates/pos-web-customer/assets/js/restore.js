// Cart lines rebuilt from the lines of an order snapshot (C7 "Ubah Pesanan", "Pesan Ulang Menu
// Ini"): the same line keys as the menu, at most 30 lines of 1 to 20 portions. Pure module.

import { MAX_LINES, MAX_QTY, lineKey } from "./keys.js";

const str = (v) => typeof v === "string";

export function fromOrderLines(lines) {
  const out = [];
  for (const l of Array.isArray(lines) ? lines : []) {
    if (!l || !str(l.item_id)) continue;
    const ids = (l.options || []).map((o) => o.option_id).filter(str);
    const note = (str(l.note) && l.note) || null;
    out.push({
      key: lineKey(l.item_id, ids, note), item_id: l.item_id, qty: Math.min(MAX_QTY, Math.max(1, l.qty | 0)),
      option_ids: ids, note, name: String(l.name), labels: (l.option_labels || []).map(String),
      price: l.unit_price | 0, extra: l.options_price | 0,
    });
  }
  return out.slice(0, MAX_LINES);
}
