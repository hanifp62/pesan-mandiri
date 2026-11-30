// Local order history pm_history (BUILD_SPEC 9.5, 06 SEC-63): newest first, at most 30 entries,
// pruned after 30 days, each exactly { t, n, total, at } and nothing else. Entries are validated
// on every read; anything else (an injected script string, extra keys, a token that is not 22
// base64url chars) is dropped without being executed or rendered. Pure module.

export { HISTORY_KEY, PREFS_KEY } from "./keys.js";
export const MAX_ENTRIES = 30;
export const MAX_AGE_MS = 30 * 86400000;
const KEYS = ["t", "n", "total", "at"];
const int = Number.isSafeInteger;

/** One well-formed entry. */
export const validEntry = (e) => e !== null && typeof e === "object" && !Array.isArray(e)
  && Object.keys(e).every((k) => KEYS.includes(k)) && typeof e.t === "string" && /^[\w-]{22}$/.test(e.t)
  && typeof e.n === "string" && e.n.length > 0 && e.n.length <= 60 && int(e.total) && e.total >= 0 && int(e.at) && e.at > 0;

/** The valid, unexpired, unique entries of a stored value, newest first, at most 30. */
export function clean(list, nowMs) {
  const seen = new Set();
  const out = (Array.isArray(list) ? list : []).filter((e) => validEntry(e) && nowMs - e.at <= MAX_AGE_MS && !seen.has(e.t) && seen.add(e.t))
    .map(({ t, n, total, at }) => ({ t, n, total, at }));
  return out.sort((a, b) => b.at - a.at).slice(0, MAX_ENTRIES);
}

/** The list with `entry` first (replacing an older entry of the same token), and without one. */
export const withEntry = (list, entry, nowMs) => clean([entry, ...clean(list, nowMs).filter((e) => e.t !== entry.t)], nowMs);
export const without = (list, token, nowMs) => clean(list, nowMs).filter((e) => e.t !== token);
