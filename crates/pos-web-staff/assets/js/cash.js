// Cash calculator and cart math of Kasir (BUILD_SPEC 3.6, 10.2 S2 and S3; 03 S2.5). Pure
// functions: quick tiles (exact amount, then the next Rp5.000, Rp10.000, Rp20.000, Rp50.000 and
// Rp100.000 above the total), the change state with the Rp100.000 caution, the money field
// parser and formatter, and the order math the server applies (both rates on the subtotal, half
// up to whole rupiah), so the cart shows the total the server will check as expected_total.

/** Change at or above this amount shows the caution line (3.6). */
export const CAUTION_CHANGE = 100000;
/** Denominations behind the quick tiles. */
export const TILE_STEPS = [5000, 10000, 20000, 50000, 100000];

/** Whole rupiah from the money field ("50.000", "Rp 50000"), or null when empty. */
export function parseAmount(raw) {
  const digits = String(raw ?? "").replace(/[^0-9]/g, "").replace(/^0+(?=\d)/, "");
  if (!digits) return null;
  if (digits.length > 12) return null;
  return Number(digits);
}

/** "50000" -> "50.000" (the field shows dots; the server gets the integer). */
export function groupThousands(n) {
  if (!Number.isFinite(n) || n < 0) return "";
  return String(Math.trunc(n)).replace(/\B(?=(\d{3})+(?!\d))/g, ".");
}

/** Smallest multiple of `step` strictly above `total`. */
function nextAbove(total, step) {
  return (Math.floor(total / step) + 1) * step;
}

/** Quick cash tiles: the exact amount first, then distinct round-ups above the total. */
export function quickTiles(total) {
  const t = Math.max(0, Math.trunc(Number(total) || 0));
  const amounts = [t];
  for (const step of TILE_STEPS) {
    const v = nextAbove(t, step);
    if (!amounts.includes(v)) amounts.push(v);
  }
  return amounts.map((amount, i) => ({ amount, exact: i === 0 }));
}

/**
 * The change tile: { kind: "empty" | "short" | "exact" | "enough", change, short, caution }.
 * The confirmation is possible only for "exact" and "enough".
 */
export function changeState(amount, total) {
  if (amount === null || amount === undefined || !Number.isFinite(amount)) {
    return { kind: "empty", change: 0, short: 0, caution: false };
  }
  if (amount < total) return { kind: "short", change: 0, short: total - amount, caution: false };
  const change = amount - total;
  return { kind: change === 0 ? "exact" : "enough", change, short: 0, caution: change >= CAUTION_CHANGE };
}

/** (base * bp + 5000) / 10000, half up to whole rupiah (3.6 apply_rate_bp). */
export function applyRateBp(base, bp) {
  if (!bp) return 0;
  return Math.floor((base * bp + 5000) / 10000);
}

/**
 * Totals of cart lines [{ unitPrice, optionsPrice, qty }] with the outlet's rates:
 * { subtotal, tax, service, total, itemCount }.
 */
export function cartTotals(lines, taxBp = 0, serviceBp = 0) {
  let subtotal = 0;
  let itemCount = 0;
  for (const l of lines) {
    subtotal += (l.unitPrice + l.optionsPrice) * l.qty;
    itemCount += l.qty;
  }
  const tax = applyRateBp(subtotal, taxBp);
  const service = applyRateBp(subtotal, serviceBp);
  return { subtotal, tax, service, total: subtotal + tax + service, itemCount };
}

/** FNV-1a hex of a string: the cart part of the counter intent key (4.6). */
export function hashText(text) {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i += 1) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  return h.toString(16).padStart(8, "0");
}

/**
 * The intent of a counter order (4.6 `order-create:<cart hash>`): the hash covers what the
 * order is (lines, service mode, nickname, method and expected_total), never the cash handed
 * over, so correcting "Uang diterima" after an unanswered request keeps the same
 * Idempotency-Key and the server replays the first order instead of creating a second one.
 */
export function counterIntent(body) {
  const b = body || {};
  const payment = b.payment || {};
  const lines = (b.lines || []).map((l) => [l.item_id, l.qty, (l.option_ids || []).slice().sort(), l.note || null, l.seen_unit_price]);
  return `order-create:${hashText(JSON.stringify([lines, "takeaway", b.nickname || null, payment.method || null, b.expected_total]))}`;
}
