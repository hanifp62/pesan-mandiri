// Pure helpers of the admin pages (no DOM, no network), shared by menu-admin.js, tables.js,
// report.js and settings.js and unit-tested with node --test (tests-js/). Copy never lives
// here: the pages pass the Indonesian templates that the server rendered into the data island.

/**
 * Fills "{key}" placeholders of a server template: fill("Tambah {n} Meja", { n: 5 }). Keys are
 * lowercase words with digits and underscores ("{p90}"), as in copy::fill.
 */
export function fill(template, values = {}) {
  return String(template).replace(/\{([a-z0-9_]+)\}/g, (m, key) => (key in values ? String(values[key]) : m));
}

/**
 * The 03 S5.7 price caution: "high" when the new price is more than 5 times the old one, "low"
 * when it is less than a fifth, "zero" for Rp0; factor is the rounded ratio for "high".
 */
export function priceCaution(oldPrice, newPrice) {
  const before = Number(oldPrice);
  const after = Number(newPrice);
  if (!Number.isFinite(after)) return { kind: null, factor: 0 };
  if (after === 0) return { kind: "zero", factor: 0 };
  if (!Number.isFinite(before) || before <= 0) return { kind: null, factor: 0 };
  if (after > before * 5) return { kind: "high", factor: Math.round(after / before) };
  if (after * 5 < before) return { kind: "low", factor: 0 };
  return { kind: null, factor: 0 };
}

// The whitespace pos-core's str::trim and char::is_whitespace remove (Unicode White_Space), as in
// pos-ui format.js: JS's \s and trim() add U+FEFF and leave out U+0085, so this class is used
// instead. (format.js is not importable here: its URL path only resolves in the browser.)
const WS = "\\t\\n\\v\\f\\r \\u0085\\u00a0\\u1680\\u2000-\\u200a\\u2028\\u2029\\u202f\\u205f\\u3000";
const EDGE_SPACE = new RegExp(`^[${WS}]+|[${WS}]+$`, "g");
const SPACE_OR_DOT = new RegExp(`[${WS}.]`, "g");

/**
 * What is wrong with an admin price, exactly as pos-core parse_rupiah_input would answer (3.6,
 * 03 S5.5): "empty" (nothing left after "Rp", spaces and dots), "invalid" (not a supported
 * notation), "range" (a supported notation above Rp10.000.000, or more than 12 digits) or null
 * (valid). parseRupiahInput answers null for every problem, so the page asks this for the message.
 */
export function priceProblem(raw, max = 10000000) {
  let s = String(raw ?? "").replace(EDGE_SPACE, "").toLowerCase();
  if (s.startsWith("rp")) s = s.slice(2);
  s = s.replace(SPACE_OR_DOT, "");
  if (s === "") return "empty";
  const k = /(ribu|rb|k)$/.exec(s);
  let value;
  if (k) {
    const m = /^([0-9]+)(?:,([0-9]{1,3}))?$/.exec(s.slice(0, -k[0].length));
    if (!m) return "invalid";
    if (m[1].length > 12) return "range";
    value = Number(m[1]) * 1000 + Number(((m[2] ?? "") + "000").slice(0, 3));
  } else {
    if (!/^[0-9]+(?:,[0-9]{3})*$/.test(s)) return "invalid";
    const digits = s.replace(/,/g, "");
    if (digits.length > 12) return "range";
    value = Number(digits);
  }
  return value > max ? "range" : null;
}

/** The plain-language rule of an option group, from the four server templates. */
export function ruleText(min, max, t) {
  const lo = Number(min);
  const hi = Number(max);
  if (!Number.isInteger(lo) || !Number.isInteger(hi)) return "";
  if (lo === 0 && hi === 1) return t.optional_one;
  if (lo === 0) return fill(t.optional_up_to, { max: hi });
  if (lo === hi) return fill(t.required_n, { n: lo });
  return fill(t.required_range, { min: lo, max: hi });
}

/**
 * Client checks of a group form before it is sent (03 S5.5): returns the message keys that
 * apply, the server repeats every check.
 */
export function groupProblems(min, max, names) {
  const out = [];
  const lo = Number(min);
  const hi = Number(max);
  const filled = names.map((n) => String(n).trim()).filter(Boolean);
  if (Number.isInteger(lo) && Number.isInteger(hi) && lo > hi) out.push({ key: "min_over_max" });
  if (lo >= 1 && filled.length === 0) out.push({ key: "need_option" });
  if (Number.isInteger(hi) && filled.length > 0 && hi > filled.length) out.push({ key: "max_over_count", n: filled.length });
  const seen = new Set();
  for (const n of filled) {
    const k = n.toLowerCase();
    if (seen.has(k)) out.push({ key: "duplicate", name: n });
    seen.add(k);
  }
  if (lo === 1 && hi === 1 && filled.length === 1) out.push({ key: "single_required" });
  return out;
}

/** Bulk add preview (S6): { ok, n, error } with error "blank", "order" or "max". */
export function bulkRange(fromRaw, toRaw, max = 50) {
  const from = Number(String(fromRaw).trim());
  const to = Number(String(toRaw).trim());
  if (String(fromRaw).trim() === "" || String(toRaw).trim() === "" || !Number.isInteger(from) || !Number.isInteger(to)) {
    return { ok: false, n: 0, error: "blank" };
  }
  if (to < from) return { ok: false, n: 0, error: "order" };
  const n = to - from + 1;
  if (n > max) return { ok: false, n, error: "max" };
  return { ok: true, n, from, to, error: null };
}

/** Moves `id` one place up or down in `ids` (category reorder); a no-op at the edges. */
export function moveId(ids, id, direction) {
  const list = ids.slice();
  const i = list.indexOf(id);
  if (i < 0) return list;
  const j = direction === "up" ? i - 1 : i + 1;
  if (j < 0 || j >= list.length) return list;
  [list[i], list[j]] = [list[j], list[i]];
  return list;
}

/** BUILD_SPEC 3.6 apply_rate_bp: (base * bp + 5000) / 10000, whole rupiah, half up. */
export function applyRateBp(base, bp) {
  return Math.floor((Number(base) * Number(bp) + 5000) / 10000);
}

/** The S8 worked example: what an order of `base` costs with both rates. */
export function rateExample(base, taxBp, serviceBp) {
  return Number(base) + applyRateBp(base, taxBp) + applyRateBp(base, serviceBp);
}

/** Size of a downscaled photo whose longest side is at most `max` (03 S5.7, about 1600 px). */
export function fitWithin(width, height, max = 1600) {
  const w = Number(width);
  const h = Number(height);
  if (!(w > 0 && h > 0)) return { width: 0, height: 0, scaled: false };
  const longest = Math.max(w, h);
  if (longest <= max) return { width: w, height: h, scaled: false };
  const k = max / longest;
  return { width: Math.round(w * k), height: Math.round(h * k), scaled: true };
}

/** Clean integer y ticks for a count axis: 0 and two or three round steps above the maximum. */
export function niceTicks(max) {
  const top = Math.max(1, Math.ceil(Number(max) || 0));
  const raw = top / 2;
  const pow = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 5, 10].map((m) => m * pow).find((s) => s >= raw) || pow * 10;
  const whole = Math.max(1, Math.round(step));
  const ticks = [];
  for (let v = 0; v <= top + whole - 1; v += whole) {
    ticks.push(v);
    if (v >= top) break;
  }
  return ticks;
}

/**
 * Geometry of the hourly column chart (03 S7.3): bars at most 24 px wide, a hairline grid on
 * the ticks, the peak hour marked for its direct label. `hours` = [{ hour, orders, amount }].
 */
export function chartModel(hours, { width = 640, height = 220, padLeft = 32, padBottom = 28, padTop = 18 } = {}) {
  const list = Array.isArray(hours) ? hours : [];
  const plotW = Math.max(1, width - padLeft - 8);
  const plotH = Math.max(1, height - padBottom - padTop);
  const max = list.reduce((m, h) => Math.max(m, Number(h.orders) || 0), 0);
  const ticks = niceTicks(max);
  const top = ticks[ticks.length - 1] || 1;
  const slot = list.length ? plotW / list.length : plotW;
  const barW = Math.max(4, Math.min(24, slot * 0.6));
  let peak = -1;
  list.forEach((h, i) => {
    if ((Number(h.orders) || 0) > 0 && (peak < 0 || Number(h.orders) > Number(list[peak].orders))) peak = i;
  });
  const bars = list.map((h, i) => {
    const n = Number(h.orders) || 0;
    const bh = (n / top) * plotH;
    return {
      hour: Number(h.hour),
      orders: n,
      amount: Number(h.amount) || 0,
      x: padLeft + slot * i + (slot - barW) / 2,
      y: padTop + plotH - bh,
      w: barW,
      h: bh,
      cx: padLeft + slot * i + slot / 2,
    };
  });
  const grid = ticks.map((v) => ({ value: v, y: padTop + plotH - (v / top) * plotH }));
  return { bars, grid, peak, baseline: padTop + plotH, plotW, plotH, padLeft, padTop, width, height, labelEvery: slot < 28 ? 2 : 1 };
}

/** "08" for 8: two-digit hours of the chart and its names. */
export function hour2(h) {
  return String(h).padStart(2, "0");
}

/** Table numbers of `numbers` inside from..to, ascending (S6 bulk preview, AC-S6-02). */
export function takenInRange(numbers, from, to) {
  const lo = Number(from);
  const hi = Number(to);
  if (!Number.isInteger(lo) || !Number.isInteger(hi) || hi < lo) return [];
  const seen = new Set();
  for (const n of Array.isArray(numbers) ? numbers : []) {
    const v = Number(n);
    if (Number.isInteger(v) && v >= lo && v <= hi) seen.add(v);
  }
  return [...seen].sort((a, b) => a - b);
}

/**
 * "12 mnt 30 dtk" from seconds with the server's three templates
 * [seconds only, whole minutes, minutes and seconds] (copy::DURATIONS).
 */
export function durationText(secs, templates) {
  const t = Array.isArray(templates) ? templates : ["{s}", "{m}", "{m} {s}"];
  const total = Math.max(0, Math.floor(Number(secs) || 0));
  const m = Math.floor(total / 60);
  const s = total % 60;
  if (m === 0) return fill(t[0], { s });
  if (s === 0) return fill(t[1], { m });
  return fill(t[2], { m, s });
}

/**
 * The difference between "Tunai per kasir" (every cash confirmation, 06 SEC-34) and the Tunai
 * figure (voids left out): { n, amount }, both 0 when the figures agree.
 */
export function cashVoidGap(cashBreakdown, cashByStaff) {
  const list = Array.isArray(cashByStaff) ? cashByStaff : [];
  const staffN = list.reduce((sum, c) => sum + (Number(c.confirmations) || 0), 0);
  const staffAmount = list.reduce((sum, c) => sum + (Number(c.amount) || 0), 0);
  const n = staffN - (Number(cashBreakdown && cashBreakdown.orders) || 0);
  const amount = staffAmount - (Number(cashBreakdown && cashBreakdown.amount) || 0);
  return n > 0 && amount > 0 ? { n, amount } : { n: 0, amount: 0 };
}

/**
 * True when the live report counts other orders than the server-rendered "Pesanan hari ini"
 * table shows: more paid orders (voids included) or more voids than its rows.
 */
export function ordersStale(rowCount, voidRowCount, totals) {
  if (!totals) return false;
  return Number(totals.paid_orders) !== Number(rowCount) || Number(totals.voided_orders) !== Number(voidRowCount);
}

/**
 * Where the S7 void dialog shows a failed answer (DESIGN 7.7), as { place, message }:
 * "approver" for pos-core's 422 on approver_staff_id and for an APPROVER_INVALID that names the
 * approver (details.field: the chosen owner is no longer active and the PIN was not checked,
 * so the text is the page's `approverGone`, never the catalogue's wrong-PIN text); "pin" for
 * STEP_UP_REQUIRED, a wrong PIN and STAFF_LOCKED; "reason" for a 422 on the reason; "form"
 * (the dialog's alert line) for anything else.
 */
export function voidErrorPlace(error, approverGone) {
  const e = error || {};
  const fields = Array.isArray(e.fields) ? e.fields : [];
  const field = (name) => fields.find((f) => f && f.field === name);
  const approver = field("approver_staff_id");
  if (approver) return { place: "approver", message: approver.message || e.message };
  if (e.code === "APPROVER_INVALID" && e.details && e.details.field === "approver_staff_id") {
    return { place: "approver", message: approverGone };
  }
  if (["STEP_UP_REQUIRED", "APPROVER_INVALID", "STAFF_LOCKED"].includes(e.code)) return { place: "pin", message: e.message };
  const reason = field("reason");
  if (reason) return { place: "reason", message: reason.message || e.message };
  const other = fields.find((f) => f && f.message);
  return { place: "form", message: other ? other.message : e.message };
}

/** S8 tax: raising a rate from 0 (both stored rates 0) needs the confirmation of 03 S8.5. */
export function rateConfirmNeeded(storedTax, storedService, tax, service) {
  const before = (Number(storedTax) || 0) + (Number(storedService) || 0);
  const after = (Number(tax) || 0) + (Number(service) || 0);
  return before === 0 && after > 0;
}

/**
 * The connection state of an admin page without a staff stream after one reachability probe
 * (03 2.5 offline row): any HTTP answer means the server is reachable ("live"); a network
 * error, a timeout or a browser offline event starts the down time. The chip changes at once
 * ("reconnecting"); after `bannerAfterMs` of continuous down time the page shows the banner and
 * the chip says "polling" (Terputus). Returns { state, downSince, banner }.
 */
export function probeState(prev, reachable, now, bannerAfterMs = 3000) {
  if (reachable) return { state: "live", downSince: 0, banner: false };
  const downSince = prev && prev.downSince > 0 ? prev.downSince : now;
  const long = now - downSince >= bannerAfterMs;
  return { state: long ? "polling" : "reconnecting", downSince, banner: long };
}
