// Toasts (02 2.3, 03 2.3): one at a time at the bottom of the content area, 4 s (8 s with an
// action such as "Urungkan"), paused while hovered or focused, announced through #sr-status
// (a stable live region announces reliably; the visual toast is not itself a live region).
// A countdown action ("Urungkan (5)") pauses too: its seconds stop while the pointer is over
// the toast or the focus is inside it, so a keyboard user who reaches it keeps it (WCAG 2.2.1).

import { announce, h } from "./dom.js";

// A queue code (A-023) or a bill code (TSA-WVY) never breaks at its hyphen (BUILD_SPEC 0.3):
// the one capture group keeps each code in the split, and each becomes a `.code-keep` span
// (white-space: nowrap) built as text, never markup. `format::code_keep` is the Rust twin.
const CODE = /\b([A-Z]-\d{2,4}|[A-Z0-9]{3}-[A-Z0-9]{3})\b/;
let current = null;

// `layout::tail` renders #toast-region; a page without it gets a plain one with the first toast.
const region = () =>
  document.getElementById("toast-region") ||
  document.body.appendChild(h("div", { id: "toast-region", class: "toast-region" }));

// While #toast-region holds a toast it is a region landmark named by its data-label, which the
// server renders from copy::TOAST_REGION_LABEL (axe "region", BUILD_SPEC 13.4); empty again it
// loses both attributes, so no page keeps an empty landmark. It never becomes a live region:
// every toast is spoken once through #sr-status (deviation D6 of docs/impl/ui-contract.md).
function landmark(r) {
  const label = r.childElementCount && r.getAttribute("data-label");
  for (const [k, v] of [["role", "region"], ["aria-label", label]]) {
    if (label) r.setAttribute(k, v);
    else r.removeAttribute(k);
  }
}

/**
 * toast("Es Teh Manis dihapus.", { action: { label: "Urungkan", onClick }, timeoutMs })
 * Optional action.countdownS appends a live countdown to the label ("Urungkan (5)", 03 S4).
 * Returns { dismiss() }. A new toast replaces the current one.
 */
export function toast(message, { action = null, timeoutMs, announce: speak = true } = {}) {
  current?.dismiss();
  const r = region();
  const parts = String(message ?? "").split(CODE).map((s, i) => (i % 2 ? h("span", { class: "code-keep" }, s) : s));
  const el = h("div", { class: "toast", "data-toast": "" }, h("p", { class: "toast-text" }, parts));
  let remainingMs = timeoutMs ?? (action ? 8000 : 4000);
  // schedule() sets startedAt before any hover or focus can hold the toast; clearTimeout and
  // clearInterval accept the unset timers.
  let startedAt, timer, countdownTimer, tick;
  let hovered = false, focused = false;
  const stop = () => {
    clearTimeout(timer);
    clearInterval(countdownTimer);
  };
  const handle = {
    dismiss() {
      stop();
      el.remove();
      landmark(r);
      if (current === handle) current = null;
    },
  };
  if (action?.label) {
    const btn = h("button", { class: "btn", type: "button" }, action.label);
    if (action.countdownS) {
      let s = action.countdownS;
      btn.textContent = `${action.label} (${s})`;
      remainingMs = s * 1000;
      tick = () => {
        if (--s <= 0) handle.dismiss();
        else btn.textContent = `${action.label} (${s})`;
      };
    }
    btn.addEventListener("click", () => {
      handle.dismiss();
      if (typeof action.onClick === "function") action.onClick();
    });
    el.append(btn);
  }
  // A countdown toast ends on its own last tick; a plain one on its timeout.
  const schedule = () => {
    stop();
    startedAt = Date.now();
    if (tick) countdownTimer = setInterval(tick, 1000);
    else timer = setTimeout(handle.dismiss, remainingMs);
  };
  // Hover and focus each hold the toast; it runs again only when both have left.
  const hold = (why) => () => {
    if (!hovered && !focused) {
      stop();
      remainingMs -= Date.now() - startedAt;
    }
    if (why === "pointer") hovered = true;
    else focused = true;
  };
  const release = (why) => (ev) => {
    const wasHeld = hovered || focused;
    if (why === "pointer") hovered = false;
    else if (!(ev && ev.relatedTarget && el.contains(ev.relatedTarget))) focused = false;
    if (wasHeld && !hovered && !focused) schedule();
  };
  for (const [type, on] of [["pointerenter", hold("pointer")], ["pointerleave", release("pointer")], ["focusin", hold("focus")], ["focusout", release("focus")]]) {
    el.addEventListener(type, on);
  }
  r.append(el);
  landmark(r);
  current = handle;
  schedule();
  if (speak) announce(action?.label ? `${message} Tombol ${action.label} tersedia.` : message);
  return handle;
}

/** Removes the current toast, if any. */
export function dismissToast() {
  current?.dismiss();
}
