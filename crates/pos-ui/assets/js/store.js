// localStorage with the 02 4.5 rules: every access in try/catch with an in-memory fallback,
// values validated on read (an invalid entry is discarded, never trusted), JSON only, and a
// subscription to the "storage" event so two open tabs never disagree. Never store payment
// data, QR strings, gateway references or anything about staff (06 SEC-63).

const memory = new Map();
let persistent = true;

function backend() {
  try {
    const probe = "pm_probe";
    localStorage.setItem(probe, "1");
    localStorage.removeItem(probe);
    return localStorage;
  } catch (_) {
    persistent = false;
    return null;
  }
}

/** False when the browser refused storage (private mode, quota): data lives for this page only. */
export function isPersistent() {
  backend();
  return persistent;
}

/** Reads key as JSON; returns null when absent, unreadable or rejected by validate(value). */
export function get(key, validate = () => true) {
  let raw = null;
  const ls = backend();
  if (ls) {
    try {
      raw = ls.getItem(key);
    } catch (_) {
      raw = null;
    }
  } else if (memory.has(key)) {
    raw = memory.get(key);
  }
  if (raw === null || raw === undefined) return null;
  try {
    const value = JSON.parse(raw);
    if (validate(value)) return value;
  } catch (_) {
    // fall through: corrupt entries are removed below
  }
  remove(key);
  return null;
}

/** Writes value as JSON; returns true when it was stored persistently. */
export function set(key, value) {
  const raw = JSON.stringify(value);
  const ls = backend();
  if (ls) {
    try {
      ls.setItem(key, raw);
      return true;
    } catch (_) {
      persistent = false;
    }
  }
  memory.set(key, raw);
  return false;
}

/** Removes key everywhere. */
export function remove(key) {
  memory.delete(key);
  const ls = backend();
  if (ls) {
    try {
      ls.removeItem(key);
    } catch (_) {
      // nothing else to do
    }
  }
}

/** Calls fn(newValue) when another tab changes key; returns an unsubscribe function. */
export function subscribe(key, fn, validate = () => true) {
  const handler = (ev) => {
    if (ev.key !== key) return;
    fn(get(key, validate));
  };
  window.addEventListener("storage", handler);
  return () => window.removeEventListener("storage", handler);
}
