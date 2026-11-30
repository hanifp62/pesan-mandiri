// Fallbacks around the realtime stream (BUILD_SPEC 9.7, 6.5 rules 4 and 5): snapshot polling,
// and callbacks when the page becomes visible again or the device comes back online.
// Polls and refetches from timers are background requests on staff pages (4.7), so they never
// count as a person at the screen for the idle lock. Like sse.js, polling follows the session
// (4.7: a locked screen sends nothing): an auth answer that locks ("pm:auth" SESSION_LOCKED, or
// the staff stream's "pm:session-ended" with reason "locked") pauses it, "pm:unlocked" sends one
// poll right away and restarts the timer, and an ended session (SESSION_EXPIRED,
// UNAUTHENTICATED, "revoked", "expired": the session-ended dialog) stops it for good.

import { request } from "./api.js";

const staffPage = () => document.body && document.body.classList.contains("surface-staff");

/**
 * Fetches `url` now and every `ms` milliseconds while the page is visible; calls
 * onData(data) after each successful answer and onError(result) after a failed one.
 * Paused while the session is locked, stopped once it has ended (see above).
 * Returns stop().
 */
export function pollSnapshot(url, ms, { onData = () => {}, onError = () => {} } = {}) {
  const period = Math.max(1000, Number(ms) || 5000);
  let timer = 0;
  let stopped = false;
  let paused = false;
  let inFlight = false;
  const schedule = () => {
    clearTimeout(timer);
    if (!stopped && !paused) timer = setTimeout(run, period);
  };
  async function run() {
    if (stopped || paused || inFlight) return;
    if (document.visibilityState === "visible") {
      inFlight = true;
      try {
        const res = await request("GET", url, { background: staffPage() });
        if (stopped) return;
        if (res.ok) onData(res.data);
        else onError(res);
      } finally {
        inFlight = false;
      }
    }
    schedule();
  }
  const pause = () => {
    paused = true;
    clearTimeout(timer);
  };
  const resume = () => {
    if (stopped || !paused) return;
    paused = false;
    run();
  };
  const stop = () => {
    stopped = true;
    clearTimeout(timer);
    document.removeEventListener("pm:auth", onAuth);
    document.removeEventListener("pm:session-ended", onEnded);
    document.removeEventListener("pm:unlocked", resume);
  };
  function onAuth(ev) {
    if (ev.detail && ev.detail.code === "SESSION_LOCKED") pause();
    else stop();
  }
  function onEnded(ev) {
    if (ev.detail && ev.detail.reason === "locked") pause();
    else stop();
  }
  document.addEventListener("pm:auth", onAuth);
  document.addEventListener("pm:session-ended", onEnded);
  document.addEventListener("pm:unlocked", resume);
  run();
  return stop;
}

/** Calls fn() whenever the page becomes visible again. Returns a function that removes it. */
export function onVisible(fn) {
  const handler = () => {
    if (document.visibilityState === "visible") fn();
  };
  document.addEventListener("visibilitychange", handler);
  return () => document.removeEventListener("visibilitychange", handler);
}

/** Calls fn() when the device comes back online. Returns a function that removes it. */
export function onOnline(fn) {
  window.addEventListener("online", fn);
  return () => window.removeEventListener("online", fn);
}
