// Staff-only progressive behavior (the companion of ops.css): the PIN pad (data-pinpad), the
// password and PIN reveal toggle (data-reveal), PIN fields that keep digits only (.pin-input), the
// photo picker's chosen-name line (data-file-input), and the kitchen's elapsed timers with their
// SLA bands (data-elapsed-since on a .ticket). The staff
// and bare-staff shells load it (staff-shell.js imports it); customer pages never do (13.4 JS
// budget). Safe to import again: listeners are installed once per page. Call init(root) after
// inserting tickets, next to ui.js init(root).

import { mmss } from "./format.js";
import { now } from "./timeclock.js";

// ---- PIN pad (03 S0) ---------------------------------------------------------------------
// The digit limit lives in data-maxdigits (no maxlength, so a pasted "12 34 56" stays whole).
function pinLimit(input) {
  return Number(input.dataset.maxdigits || input.getAttribute("maxlength")) || 6;
}

function pinKey(pad, key) {
  const input = document.getElementById(pad.dataset.pinpad);
  if (!input || input.disabled) return;
  const max = pinLimit(input);
  if (key === "back") input.value = input.value.slice(0, -1);
  else if (/^[0-9]$/.test(key) && input.value.length < max) input.value += key;
  input.dispatchEvent(new Event("input", { bubbles: true }));
}

/** Keeps only the first maxdigits digits of a PIN field (paste of "12 34 56" becomes 123456). */
export function cleanPin(input) {
  const max = pinLimit(input);
  const digits = input.value.replace(/[^0-9]/g, "").slice(0, max);
  if (digits !== input.value) input.value = digits;
}

// ---- password reveal ------------------------------------------------------------------------
function reveal(btn) {
  const input = document.getElementById(btn.dataset.reveal);
  if (!input) return;
  const show = input.type === "password";
  input.type = show ? "text" : "password";
  const showEl = btn.querySelector("[data-reveal-show]");
  const hideEl = btn.querySelector("[data-reveal-hide]");
  if (showEl) showEl.hidden = show;
  if (hideEl) hideEl.hidden = !show;
}

// ---- photo picker (S5) ----------------------------------------------------------------------
// The visible "Pilih Foto" is the input's label; this line shows the chosen file name (or the
// server's "Belum ada foto dipilih.") and joins the input's description once it is visible.
function fileStatus(input) {
  const out = document.getElementById(input.dataset.fileInput || "");
  if (!out) return;
  if (out.dataset.empty === undefined) out.dataset.empty = out.textContent;
  const names = Array.from(input.files || [], (f) => f.name).join(", ");
  out.textContent = names || out.dataset.empty;
  if (out.hidden) {
    out.hidden = false;
    const ids = (input.getAttribute("aria-describedby") || "").split(/\s+/).filter(Boolean);
    if (!ids.includes(out.id)) input.setAttribute("aria-describedby", ids.concat(out.id).join(" "));
  }
}

// ---- elapsed timers and SLA bands (03 S4.3) ------------------------------------------------
const elapsed = new Set();
let ticking = 0;

function tickElapsed(el) {
  const since = Number(el.dataset.elapsedSince);
  if (!Number.isFinite(since)) return;
  const age = now() - since;
  el.textContent = mmss(age);
  const ticket = el.closest(".ticket");
  if (ticket && /^(queued|preparing)$/.test(ticket.dataset.status || "")) {
    const warn = Number(ticket.dataset.slaWarnMs);
    const crit = Number(ticket.dataset.slaCritMs);
    ticket.classList.toggle("sla-crit", Number.isFinite(crit) && age >= crit);
    ticket.classList.toggle("sla-warn", Number.isFinite(warn) && age >= warn && !(age >= crit));
  }
}

function tickAll() {
  for (const el of elapsed) {
    if (!document.contains(el)) elapsed.delete(el);
    else tickElapsed(el);
  }
  if (elapsed.size === 0) {
    clearInterval(ticking);
    ticking = 0;
  }
}

/** Scans root for photo pickers and elapsed timers (kitchen tickets); starts the 1 s tick. */
export function init(root = document) {
  for (const input of root.querySelectorAll("input[data-file-input]")) fileStatus(input);
  for (const el of root.querySelectorAll("[data-elapsed-since]")) elapsed.add(el);
  if (elapsed.size && !ticking) {
    ticking = setInterval(tickAll, 1000);
    tickAll();
  }
}

// ---- delegation (installed once per page) ---------------------------------------------------
function onClick(ev) {
  const target = ev.target instanceof Element ? ev.target : null;
  if (!target) return;
  const key = target.closest("[data-key]");
  if (key) {
    const pad = key.closest("[data-pinpad]");
    if (pad) pinKey(pad, key.dataset.key);
    return;
  }
  const rev = target.closest("[data-reveal]");
  if (rev) reveal(rev);
}

function onInput(ev) {
  const el = ev.target;
  if (el instanceof HTMLInputElement && el.classList.contains("pin-input")) cleanPin(el);
}

function onChange(ev) {
  const el = ev.target;
  if (el instanceof HTMLInputElement && el.dataset.fileInput) fileStatus(el);
}

const root = document.documentElement;
if (!root.hasAttribute("data-pm-ops")) {
  root.setAttribute("data-pm-ops", "");
  document.addEventListener("click", onClick);
  document.addEventListener("input", onInput);
  document.addEventListener("change", onChange);
  init();
}
