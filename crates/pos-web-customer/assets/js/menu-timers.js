// BUILD_SPEC 6.5 rule 8: while a menu page is open, it refetches the menu snapshot at
// `paused_until` and at `next_open_at` (server-corrected time plus 1 s), in addition to the
// `outlet` events that day_rollover publishes (2.11, BS-26). Pure module: the clock and the
// timer functions are injected, so node --test drives it with fake timers.

export const REFETCH_SLACK_MS = 1000;

/** Delays (ms) until each future refetch moment of an outlet state; past moments are skipped. */
export const refetchDelays = (o, nowMs) => (o && typeof o === "object" ? [o.paused_until, o.next_open_at] : [])
  .filter((at) => Number.isSafeInteger(at) && at > nowMs).map((at) => at - nowMs + REFETCH_SLACK_MS);

/**
 * createRefetchTimers({ now, refetch, setTimer, clearTimer }) -> { update(outlet), stop() }.
 * update() replaces every pending timer with the moments of the new state and returns how
 * many it scheduled; each timer calls refetch() once.
 */
export function createRefetchTimers({ now, refetch, setTimer = setTimeout, clearTimer = clearTimeout }) {
  let pending = [];
  const stop = () => {
    for (const t of pending) clearTimer(t);
    pending = [];
  };
  return {
    update(outlet) {
      stop();
      pending = refetchDelays(outlet, now()).map((ms) => setTimer(() => refetch(), ms));
      return pending.length;
    },
    stop,
  };
}
