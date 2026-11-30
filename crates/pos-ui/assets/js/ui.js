// Progressive behavior of the shared pos-ui components (every shell loads this module; safe to
// import again: it installs its listeners once per page). Hooks are data attributes rendered by
// pos_ui::components: data-dialog-open / data-dialog-close, data-stepper, data-counter,
// data-countdown. Call init(root) after inserting server-rendered markup. The staff-only hooks
// (data-pinpad, data-reveal, data-elapsed-since) live in ops.js, which customer pages never load.
// A dialog carrying data-locked (idle lock, ended session) closes only through closeDialog():
// neither Escape nor a data-dialog-close control can dismiss it, so focus stays trapped (10.2
// S1). Chrome's close watcher closes a modal dialog on a second Escape even when "cancel" is
// prevented (that cancel is not cancelable), so the Escape keydown itself is cancelled while a
// locked or busy dialog is open, and a locked dialog closed any other way (Android's back
// gesture sends no keydown) is shown again at once.

import { announce } from "./dom.js";
import { mmss } from "./format.js";
import { isSynced, now, setServerNow } from "./timeclock.js";

const openers = new WeakMap();
const closedByScript = new WeakSet();

function clampInt(v, min, max) {
  const n = Math.trunc(Number(v));
  if (!Number.isFinite(n)) return min;
  return Math.min(max, Math.max(min, n));
}

// ---- dialogs and sheets -------------------------------------------------------------------
/** Opens a <dialog> by id as a modal and remembers the opener for focus return. */
export function openDialog(id, opener = document.activeElement) {
  const dlg = document.getElementById(id);
  if (!(dlg instanceof HTMLDialogElement) || dlg.open) return dlg;
  openers.set(dlg, opener);
  dlg.showModal();
  return dlg;
}

/** Closes a dialog by id or element (also a locked one: this is the only path that can). */
export function closeDialog(target) {
  const dlg = typeof target === "string" ? document.getElementById(target) : target;
  if (dlg instanceof HTMLDialogElement && dlg.open) {
    closedByScript.add(dlg);
    dlg.close();
  }
}

// "close" (capture on document): focus goes back to the opener, unless a locked dialog was closed
// by something other than closeDialog(); that one opens again and keeps the focus inside.
function onClose(ev) {
  const dlg = ev.target;
  if (!(dlg instanceof HTMLDialogElement)) return;
  const byScript = closedByScript.delete(dlg);
  if (!byScript && dlg.hasAttribute("data-locked") && !dlg.open && dlg.isConnected) {
    dlg.showModal();
    return;
  }
  const back = openers.get(dlg);
  openers.delete(dlg);
  if (back && typeof back.focus === "function" && document.contains(back)) back.focus();
}

// Escape is a close request: cancelling its keydown keeps a locked or busy dialog open on every
// press, with or without an earlier user activation.
function onKeydown(ev) {
  if (ev.key === "Escape" && document.querySelector("dialog[open][data-locked], dialog[open][data-busy]")) {
    ev.preventDefault();
  }
}

// ---- busy buttons (DESIGN 7.1) --------------------------------------------------------------
/**
 * Locks a button against double taps and shows its spinner and busy label without changing its
 * width (layout never jumps). setBusy(btn, false) restores it.
 */
export function setBusy(btn, busy) {
  if (!btn) return;
  if (busy) {
    btn.style.setProperty("min-width", `${btn.offsetWidth}px`);
    btn.setAttribute("aria-busy", "true");
    if (btn.tagName === "BUTTON") btn.disabled = true;
    else btn.setAttribute("aria-disabled", "true");
  } else {
    btn.removeAttribute("aria-busy");
    if (btn.tagName === "BUTTON") btn.disabled = false;
    else btn.removeAttribute("aria-disabled");
    btn.style.removeProperty("min-width");
  }
}

/**
 * Data-state timing of 02 2.6: no indicator under 150 ms, then aria-busy on the region (CSS may
 * show a skeleton or dim it) for at least 400 ms. Resolves with the promise's value.
 */
export async function withLoading(region, promise, { delayMs = 150, minVisibleMs = 400 } = {}) {
  let shownAt = 0;
  const timer = setTimeout(() => {
    shownAt = Date.now();
    if (region) region.setAttribute("aria-busy", "true");
  }, delayMs);
  try {
    return await promise;
  } finally {
    clearTimeout(timer);
    if (shownAt) {
      const left = minVisibleMs - (Date.now() - shownAt);
      if (left > 0) await new Promise((r) => setTimeout(r, left));
      if (region) region.removeAttribute("aria-busy");
    }
  }
}

// ---- stepper -----------------------------------------------------------------------------------
function syncStepper(stepper) {
  const input = stepper.querySelector("input");
  if (!input) return;
  const min = Number(input.min || 0);
  const max = Number(input.max || 99);
  const value = clampInt(input.value, min, max);
  input.value = String(value);
  const down = stepper.querySelector('[data-step="-1"]');
  const up = stepper.querySelector('[data-step="1"]');
  const removeAtMin = stepper.hasAttribute("data-remove-at-min");
  const atMin = value <= min;
  if (up) up.disabled = value >= max;
  if (down) {
    down.disabled = atMin && !removeAtMin;
    if (removeAtMin) {
      const minus = down.querySelector('[data-step-icon="minus"]');
      const trash = down.querySelector('[data-step-icon="remove"]');
      if (minus) minus.hidden = atMin;
      if (trash) trash.hidden = !atMin;
      const name = input.getAttribute("aria-label") || "";
      down.setAttribute("aria-label", `${atMin ? "Hapus" : "Kurangi jumlah"}${name && name !== "Jumlah" ? ` ${name}` : ""}`);
    }
  }
}

function step(stepper, delta) {
  const input = stepper.querySelector("input");
  if (!input) return;
  const min = Number(input.min || 0);
  const max = Number(input.max || 99);
  const current = clampInt(input.value, min, max);
  if (delta < 0 && current <= min && stepper.hasAttribute("data-remove-at-min")) {
    stepper.dispatchEvent(new CustomEvent("pm:stepper-remove", { bubbles: true }));
    return;
  }
  const next = clampInt(current + delta, min, max);
  if (next === current) return;
  input.value = String(next);
  input.dispatchEvent(new Event("input", { bubbles: true }));
  input.dispatchEvent(new Event("change", { bubbles: true }));
  syncStepper(stepper);
}

// ---- countdowns (02 C4) -----------------------------------------------------------------------
const countdowns = new Set();
let ticking = 0;

const THRESHOLDS = [
  [300000, "Sisa waktu 5 menit."],
  [120000, "Sisa waktu 2 menit."],
  [60000, "Sisa waktu 1 menit."],
];

function tickCountdown(el) {
  const expiresAt = Number(el.dataset.expiresAt);
  const remaining = expiresAt - now();
  const value = el.querySelector("[data-countdown-value]");
  if (value) value.textContent = mmss(remaining);
  el.classList.toggle("is-warning", remaining > 0 && remaining <= 120000);
  el.classList.toggle("is-expired", remaining <= 0);
  const spoken = el.querySelector("[data-countdown-spoken]");
  const minutes = Math.floor(Math.max(remaining, 0) / 60000);
  if (spoken) {
    spoken.textContent = remaining <= 0
      ? "Waktu sudah habis."
      : minutes === 0 ? "Sisa waktu kurang dari 1 menit." : `Sisa waktu sekitar ${minutes} menit.`;
  }
  const said = Number(el.dataset.announced || Infinity);
  for (const [ms, text] of THRESHOLDS) {
    if (remaining <= ms && remaining > ms - 1500 && ms < said) {
      el.dataset.announced = String(ms);
      announce(text);
    }
  }
  if (remaining <= 0 && el.dataset.expired !== "1") {
    el.dataset.expired = "1";
    el.dispatchEvent(new CustomEvent("pm:countdown-expired", { bubbles: true }));
  }
}

function tickAll() {
  for (const el of countdowns) {
    if (!document.contains(el)) countdowns.delete(el);
    else tickCountdown(el);
  }
  if (countdowns.size === 0) {
    clearInterval(ticking);
    ticking = 0;
  }
}

function updateCounter(el) {
  const out = document.getElementById(el.dataset.counter);
  const max = el.getAttribute("maxlength");
  if (out && max) out.textContent = `${Array.from(el.value).length}/${max}`;
}

/** Scans root for countdowns, steppers and character counters (call after DOM updates). */
export function init(root = document) {
  for (const el of root.querySelectorAll("[data-countdown]")) {
    if (!isSynced() && el.dataset.serverNow) setServerNow(el.dataset.serverNow);
    countdowns.add(el);
  }
  for (const el of root.querySelectorAll("[data-stepper]")) syncStepper(el);
  for (const el of root.querySelectorAll("textarea[data-counter]")) updateCounter(el);
  if (countdowns.size && !ticking) {
    ticking = setInterval(tickAll, 1000);
    tickAll();
  }
}

// ---- delegation (installed once per page) ---------------------------------------------------
function onClick(ev) {
  const target = ev.target instanceof Element ? ev.target : null;
  if (!target) return;
  const opener = target.closest("[data-dialog-open]");
  if (opener) {
    ev.preventDefault();
    openDialog(opener.getAttribute("data-dialog-open"), opener);
    return;
  }
  const closer = target.closest("[data-dialog-close]");
  if (closer) {
    const dlg = closer.closest("dialog");
    if (dlg) {
      if (!dlg.hasAttribute("data-locked")) closeDialog(dlg);
      return;
    }
  }
  if (target instanceof HTMLDialogElement && target.classList.contains("sheet") && target.open
    && !target.hasAttribute("data-locked")) {
    // light dismiss: a tap on the backdrop area of a sheet closes it
    const r = target.getBoundingClientRect();
    if (ev.clientY < r.top || ev.clientY > r.bottom || ev.clientX < r.left || ev.clientX > r.right) target.close();
    return;
  }
  const stepBtn = target.closest("[data-step]");
  if (stepBtn) {
    const stepper = stepBtn.closest("[data-stepper]");
    if (stepper) step(stepper, Number(stepBtn.dataset.step));
  }
}

function onInput(ev) {
  const el = ev.target;
  if (el instanceof HTMLTextAreaElement && el.dataset.counter) updateCounter(el);
}

function onChange(ev) {
  const el = ev.target;
  if (!(el instanceof HTMLInputElement)) return;
  const stepper = el.closest("[data-stepper]");
  if (stepper) syncStepper(stepper);
}

function onCancel(ev) {
  const dlg = ev.target;
  if (dlg instanceof HTMLDialogElement && (dlg.hasAttribute("data-busy") || dlg.hasAttribute("data-locked"))) {
    ev.preventDefault();
  }
}

const root = document.documentElement;
if (!root.hasAttribute("data-pm-ui")) {
  root.setAttribute("data-pm-ui", "");
  document.addEventListener("click", onClick);
  document.addEventListener("input", onInput);
  document.addEventListener("change", onChange);
  document.addEventListener("cancel", onCancel, true);
  document.addEventListener("close", onClose, true);
  document.addEventListener("keydown", onKeydown, true);
  init();
}
