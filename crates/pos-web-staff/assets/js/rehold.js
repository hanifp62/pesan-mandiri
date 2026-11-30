// The cashier hold of an open cash bill (BUILD_SPEC 3.4.4, 4.7, D-13; 03 P9). Opening a bill
// holds it once (a user action); then, while the bill panel stays open, the page is visible and
// no lock overlay is shown, the hold is sent again every 120 s as a background request
// (X-PM-Background: 1, so it never keeps an unattended session alive), for at most 15 minutes
// after opening. Hidden or locked: no hold goes out. After 15 minutes the timer stops for good;
// reopening the bill holds again. Pure and injectable, so node --test checks it.

/** Interval of the background re-holds. */
export const HOLD_EVERY_MS = 120000;
/** Re-holds end this long after the bill was opened. */
export const HOLD_FOR_MS = 15 * 60000;

/**
 * createRehold({ hold, isVisible, isLocked, now, every, cancel }) -> { open(id), close(), tick(),
 * active(), orderId() }.
 * - hold(orderId, { background }) sends POST /api/staff/bills/{id}/hold (background true for
 *   every re-hold, false for the hold of the open itself);
 * - every(fn, ms) / cancel(handle) default to setInterval / clearInterval.
 */
export function createRehold({
  hold,
  isVisible = () => true,
  isLocked = () => false,
  now = () => Date.now(),
  every = (fn, ms) => setInterval(fn, ms),
  cancel = (handle) => clearInterval(handle),
} = {}) {
  let current = null;
  let openedAt = 0;
  let timer = null;

  const stop = () => {
    if (timer !== null) cancel(timer);
    timer = null;
    current = null;
  };

  /** One timer tick; returns true when a re-hold was sent. */
  const tick = () => {
    if (current === null) return false;
    if (now() - openedAt >= HOLD_FOR_MS) {
      stop();
      return false;
    }
    if (!isVisible() || isLocked()) return false;
    hold(current, { background: true });
    return true;
  };

  return {
    open(orderId) {
      stop();
      current = orderId;
      openedAt = now();
      hold(orderId, { background: false });
      timer = every(tick, HOLD_EVERY_MS);
    },
    close: stop,
    tick,
    active: () => current !== null,
    orderId: () => current,
  };
}

/**
 * The hold request itself: POST /api/staff/bills/{id}/hold through pos-ui api.js `request`, with
 * { background } passed on, so a re-hold carries X-PM-Background: 1 (api.js sets the header for
 * the boolean true only).
 */
export function sendHold(request, orderId, background) {
  return request("POST", `/api/staff/bills/${encodeURIComponent(orderId)}/hold`, { background: background === true });
}
