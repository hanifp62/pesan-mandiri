// Server-corrected clock shared by every pos-ui module (BUILD_SPEC 9.7, 6.5 rule 6).
// A wrong device clock must never distort countdowns, SLA timers or payment deadlines, so
// every timer reads now() = Date.now() + (server_now - Date.now() at the last snapshot or ping).
// Import relatively (./timeclock.js, ../../ui/js/timeclock.js): one URL, one offset per page.

let offsetMs = 0;
let known = false;

/** Records the server clock (ms since epoch) seen in a snapshot, ping or rendered page. */
export function setServerNow(serverNowMs) {
  const n = Number(serverNowMs);
  if (!Number.isFinite(n) || n <= 0) return;
  offsetMs = n - Date.now();
  known = true;
}

/** Server-corrected current time in ms. */
export function now() {
  return Date.now() + offsetMs;
}

/** Offset applied to Date.now() (server minus device), in ms. */
export function offset() {
  return offsetMs;
}

/** True once a server time has been recorded. */
export function isSynced() {
  return known;
}

/**
 * Calls fn() every `ms` milliseconds, aligned to whole seconds of the server clock, until the
 * returned stop() runs. Uses setTimeout with a function, never a string (06 SEC-53).
 */
export function every(ms, fn) {
  const period = Math.max(1000, Math.round(Number(ms) / 1000) * 1000 || 1000);
  let timer = 0;
  let stopped = false;
  const next = () => {
    const wait = period - (now() % period);
    return wait < 50 ? wait + period : wait;
  };
  const tick = () => {
    if (stopped) return;
    try {
      fn();
    } finally {
      if (!stopped) timer = setTimeout(tick, next());
    }
  };
  timer = setTimeout(tick, next());
  return () => {
    stopped = true;
    clearTimeout(timer);
  };
}

/** every(1000, fn): one tick per whole second. */
export function everySecond(fn) {
  return every(1000, fn);
}
