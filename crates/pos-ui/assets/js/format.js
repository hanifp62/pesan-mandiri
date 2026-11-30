// Display formats and admin input parsers (twin of pos_core::money and pos_ui::format, which
// the server uses; both follow test-vectors.json, BUILD_SPEC 3.6, 3.7, 9.7). Money "Rp15.000" (no space, dot thousands, no
// decimals; never Intl currency style, which adds a space and decimals for IDR), clock "13.05",
// durations "14:32", dates "Jumat, 27 November 2026", business dates "2026-11-27".

const DAYS = ["Minggu", "Senin", "Selasa", "Rabu", "Kamis", "Jumat", "Sabtu"];
const MONTHS = ["Januari", "Februari", "Maret", "April", "Mei", "Juni", "Juli", "Agustus",
  "September", "Oktober", "November", "Desember"];
const PRICE_MAX = 10000000;
const PERCENT_MAX_BP = 2500;
// The whitespace pos-core's str::trim and char::is_whitespace remove (Unicode White_Space): JS's
// \s and trim() add U+FEFF and leave out U+0085, so the parsers use this class instead.
const WS = "\\t\\n\\v\\f\\r \\u0085\\u00a0\\u1680\\u2000-\\u200a\\u2028\\u2029\\u202f\\u205f\\u3000";
const SPACE_OR_DOT = new RegExp(`[${WS}.]`, "g");
const EDGE_SPACE = new RegExp(`^[${WS}]+|[${WS}]+$`, "g");
const trimSpace = (s) => s.replace(EDGE_SPACE, "");

const pad = (n) => String(n).padStart(2, "0");

/** 15000 -> "Rp15.000"; -5000 -> "-Rp5.000". */
export function rupiah(amount) {
  const n = Math.trunc(Number(amount) || 0);
  const digits = String(Math.abs(n));
  let grouped = "";
  for (let i = 0; i < digits.length; i += 1) {
    if (i > 0 && (digits.length - i) % 3 === 0) grouped += ".";
    grouped += digits[i];
  }
  return (n < 0 ? "-Rp" : "Rp") + grouped;
}

/** Basis points as an Indonesian percent: 1000 -> "10%", 250 -> "2,5%", 1025 -> "10,25%". */
export function percentLabel(bp) {
  const n = Math.trunc(Number(bp) || 0);
  const sign = n < 0 ? "-" : "";
  const abs = Math.abs(n);
  const whole = Math.floor(abs / 100);
  const frac = abs % 100;
  if (frac === 0) return `${sign}${whole}%`;
  if (frac % 10 === 0) return `${sign}${whole},${frac / 10}%`;
  return `${sign}${whole},${pad(frac)}%`;
}

/** Outlet-local "HH.MM" for a ms timestamp; "--.--" when out of range. */
export function hhmm(ms, utcOffsetMinutes = 420) {
  const d = new Date(Number(ms) + Number(utcOffsetMinutes) * 60000);
  if (Number.isNaN(d.getTime())) return "--.--";
  return `${pad(d.getUTCHours())}.${pad(d.getUTCMinutes())}`;
}

/** Remaining or elapsed ms as "mm:ss" (minutes keep growing past 59); negative is "00:00". */
export function mmss(ms) {
  const total = Math.max(0, Math.floor(Number(ms) / 1000) || 0);
  return `${pad(Math.floor(total / 60))}:${pad(total % 60)}`;
}

/** "Jumat, 27 November 2026" in outlet local time; "" when out of range. */
export function longDate(ms, utcOffsetMinutes = 420) {
  const d = new Date(Number(ms) + Number(utcOffsetMinutes) * 60000);
  if (Number.isNaN(d.getTime())) return "";
  return `${DAYS[d.getUTCDay()]}, ${d.getUTCDate()} ${MONTHS[d.getUTCMonth()]} ${d.getUTCFullYear()}`;
}

/** Business date "YYYY-MM-DD" in outlet local time (3.7); "" when out of range. */
export function businessDate(ms, utcOffsetMinutes = 420) {
  const d = new Date(Number(ms) + Number(utcOffsetMinutes) * 60000);
  if (Number.isNaN(d.getTime())) return "";
  return `${d.getUTCFullYear()}-${pad(d.getUTCMonth() + 1)}-${pad(d.getUTCDate())}`;
}

/** "K7P-4Q2" -> "K 7 P 4 Q 2" for screen readers. */
export function spellCode(code) {
  return String(code).toUpperCase().replace(/[^0-9A-Z]/g, "").split("").join(" ");
}

/**
 * Reads a typed price exactly as the server's pos_core::money::parse_rupiah_input (BUILD_SPEC
 * 3.6): remove "Rp", spaces (the White_Space class above, so a pasted no-break space is a
 * space and U+FEFF is not) and dots; a comma followed by exactly three digits groups thousands
 * and any other comma is refused; a suffix "rb", "ribu" or "k" (any case) multiplies by 1.000 and
 * then allows one decimal comma with one to three digits ("15,5rb" is 15500); at most 12 digits
 * per number. Accepts 0 to 10.000.000; returns null for anything else (shown as an inline error,
 * never guessed).
 */
export function parseRupiahInput(raw) {
  let s = trimSpace(String(raw ?? "")).toLowerCase();
  if (s.startsWith("rp")) s = s.slice(2);
  s = s.replace(SPACE_OR_DOT, "");
  if (s === "") return null;
  let thousands = false;
  for (const suffix of ["ribu", "rb", "k"]) {
    if (s.endsWith(suffix)) {
      s = s.slice(0, -suffix.length);
      thousands = true;
      break;
    }
  }
  let value;
  if (thousands) {
    const m = /^([0-9]+)(?:,([0-9]{1,3}))?$/.exec(s);
    if (!m || m[1].length > 12) return null;
    value = Number(m[1]) * 1000 + Number(((m[2] ?? "") + "000").slice(0, 3));
  } else {
    const parts = s.split(",");
    if (!/^[0-9]+$/.test(parts[0]) || parts.slice(1).some((p) => !/^[0-9]{3}$/.test(p))) return null;
    const digits = parts.join("");
    if (digits.length > 12) return null;
    value = Number(digits);
  }
  if (!Number.isSafeInteger(value) || value < 0 || value > PRICE_MAX) return null;
  return value;
}

/**
 * Reads a typed rate exactly as pos_core::money::parse_percent_bp (BUILD_SPEC 3.6): "10", "2,5",
 * "2.5", "10,25" with an optional trailing "%", one or two whole digits and at most two
 * decimals, 0 to 25 percent. Returns basis points (250 for "2,5") or null.
 */
export function parsePercentInput(raw) {
  let s = trimSpace(String(raw ?? ""));
  if (s.endsWith("%")) s = trimSpace(s.slice(0, -1));
  const m = /^([0-9]{1,2})(?:[.,]([0-9]{1,2}))?$/.exec(s);
  if (!m) return null;
  const bp = Number(m[1]) * 100 + Number(((m[2] ?? "") + "00").slice(0, 2));
  return bp <= PERCENT_MAX_BP ? bp : null;
}
