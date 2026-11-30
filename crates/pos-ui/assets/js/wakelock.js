// Screen Wake Lock (04 4.5): acquire while visible, re-acquire on visibilitychange and every
// 60 s when not held. The status is always the real one, so pages can show it honestly.
// Statuses: "unavailable" | "held" | "released" | "denied:<ErrorName>" | "idle".

let sentinel = null;
let status = "idle";
let wanted = false;
let retryTimer = 0;
const listeners = new Set();

function setStatus(next) {
  status = next;
  for (const fn of listeners) fn(status);
}

async function acquire() {
  if (!wanted) return;
  if (!("wakeLock" in navigator)) {
    setStatus("unavailable");
    return;
  }
  if (document.visibilityState !== "visible" || (sentinel && !sentinel.released)) return;
  try {
    sentinel = await navigator.wakeLock.request("screen");
    setStatus("held");
    sentinel.addEventListener("release", () => {
      if (status === "held") setStatus("released");
    });
  } catch (err) {
    setStatus(`denied:${err && err.name ? err.name : "Error"}`);
  }
}

function onVisibility() {
  if (document.visibilityState === "visible") acquire();
}

/**
 * Keeps the screen awake while the page is visible (re-acquired on visibilitychange); returns
 * the current status. `reason` names the caller ("tv", "kitchen", "c5") for debugging only.
 */
export function keepAwake(reason = "page") {
  wanted = String(reason || "page");
  document.addEventListener("visibilitychange", onVisibility);
  if (!retryTimer) {
    retryTimer = setInterval(() => {
      if (status !== "held" && document.visibilityState === "visible") acquire();
    }, 60000);
  }
  acquire();
  return status;
}

/** Releases the lock and stops re-acquiring (for example when a cash bill page is left). */
export async function release() {
  wanted = false;
  clearInterval(retryTimer);
  retryTimer = 0;
  document.removeEventListener("visibilitychange", onVisibility);
  if (sentinel) {
    try {
      await sentinel.release();
    } catch (_) {
      // already released
    }
  }
  sentinel = null;
  setStatus("idle");
}

/** Current status. */
export function wakeLockStatus() {
  return status;
}

/** Subscribes to status changes; returns an unsubscribe function. */
export function onWakeLockChange(fn) {
  listeners.add(fn);
  return () => listeners.delete(fn);
}
