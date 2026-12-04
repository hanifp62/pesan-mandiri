// Staff shell behavior (BUILD_SPEC 10.2 S1, 8.F; 03 S1): theme switch (a cookie per area, so the
// next page renders the right theme with no flash), header clock, connection chip, user and
// "Lainnya" menus, device preferences (pm_staff_prefs: receipt paper width, ticket sound and its
// 5-step volume, single-key shortcuts), "Ganti PIN" (POST /api/staff/me/pin), the idle-lock
// overlay (06 C-18: unlock with the PIN or leave through the logout form) and the session-ended
// dialog (C-19). Also loads ops.js, so every staff page has the PIN pad, reveal and ticket timers.
// The lock and session texts are server-rendered from pos-core (5.8, D-74): this file repeats
// none of them and reads the session-ended variants from the dialog's data-text-* attributes.

import { request } from "./api.js";
import { play, setMaster, state as audioState, unlock } from "./audio.js";
import { announce, focusElement } from "./dom.js";
import { hhmm } from "./format.js";
import "./ops.js";
import { now } from "./timeclock.js";
import { toast } from "./toast.js";
import { closeDialog, openDialog, setBusy } from "./ui.js";

const body = document.body;
const utcOffset = Number(body.dataset.utcOffset || 420);
const byId = (id) => document.getElementById(id);

const COPY = {
  connected: "Terhubung",
  connecting: "Menyambung…",
  disconnected: "Terputus",
  reconnected: "Tersambung lagi. Data sudah diperbarui.",
  lostAnnounce: "Koneksi terputus. Menyambungkan ulang otomatis.",
  unlocked: "Layar terbuka. Lanjutkan pekerjaan.",
  lockPinFormat: "PIN terdiri dari 6 angka. Layar masih terkunci. Periksa PIN lalu coba lagi.",
  pinFormat: "PIN harus 6 angka.",
  pinMismatch: "Ulangan PIN baru tidak sama. PIN belum diganti. Ketik PIN baru yang sama di kedua kolom.",
  pinChanged: "PIN sudah diganti. Sesi akun ini di perangkat lain sudah dikeluarkan.",
  prefsSaved: "Disimpan untuk perangkat ini.",
  soundUnsupported: "Peramban ini tidak bisa memutar bunyi. Tiket baru tetap tampil di layar.",
};

// ---- theme ------------------------------------------------------------------------------------
// Sync the three 8.F per-area cookies together so switching staff areas never jumps themes.
const STAFF_THEME_COOKIES = ["pm_theme_kasir", "pm_theme_antrean", "pm_theme_admin"];

function applyTheme(theme) {
  const root = document.documentElement;
  root.classList.add("theme-switching");
  root.setAttribute("data-theme", theme);
  void root.offsetHeight;
  const meta = document.querySelector('meta[name="color-scheme"]');
  if (meta) meta.setAttribute("content", theme);
  const secure = location.protocol === "https:" ? "; Secure" : "";
  for (const name of STAFF_THEME_COOKIES) {
    document.cookie = `${name}=${theme}; Path=/; Max-Age=31536000; SameSite=Lax${secure}`;
  }
  for (const t of document.querySelectorAll("[data-theme-toggle]")) t.checked = theme === "dark";
  const finish = () => root.classList.remove("theme-switching");
  if (typeof requestAnimationFrame === "function") requestAnimationFrame(finish);
  else finish();
}

for (const toggle of document.querySelectorAll("[data-theme-toggle]")) {
  toggle.addEventListener("change", () => applyTheme(toggle.checked ? "dark" : "light"));
}

// ---- clock ------------------------------------------------------------------------------------
const clocks = document.querySelectorAll("[data-clock]");
function updateClock() {
  const text = hhmm(now(), utcOffset);
  for (const c of clocks) c.textContent = text;
}
if (clocks.length) {
  updateClock();
  setInterval(updateClock, 15000);
}

// ---- connection chip --------------------------------------------------------------------------
const chip = document.querySelector("[data-conn-chip]");
let lastAnnounced = "";
document.addEventListener("pm:connection", (ev) => {
  if (!chip) return;
  const st = ev.detail && ev.detail.state;
  // A paused stream (locked screen, 4.7) is not a lost connection: the lock overlay explains
  // the pause, so the chip keeps its last state until sse.js reconnects after "pm:unlocked".
  if (st === "paused") {
    chip.dataset.state = st;
    return;
  }
  chip.classList.remove("is-pending", "chip-success", "chip-warning", "chip-danger");
  const text = chip.querySelector("[data-conn-text]");
  const on = chip.querySelector('[data-conn-icon="on"]');
  const off = chip.querySelector('[data-conn-icon="off"]');
  let label = COPY.connected;
  let kind = "chip-success";
  if (st === "reconnecting" || st === "connecting") {
    label = COPY.connecting;
    kind = "chip-warning";
  } else if (st === "polling" || st === "closed") {
    label = COPY.disconnected;
    kind = "chip-danger";
  }
  chip.classList.add(kind);
  chip.dataset.state = st || "";
  if (text) text.textContent = label;
  if (on) on.hidden = kind !== "chip-success";
  if (off) off.hidden = kind === "chip-success";
  // Only a polling stream is still reconnecting on its own; a paused one (locked screen) and a
  // closed one (session ended) are explained by their dialogs, so neither is announced.
  if (st === "polling" && lastAnnounced !== COPY.disconnected) {
    lastAnnounced = COPY.disconnected;
    announce(COPY.lostAnnounce);
  }
  if (label === COPY.connected && lastAnnounced === COPY.disconnected) {
    lastAnnounced = label;
    announce(COPY.connected);
  }
});
document.addEventListener("pm:reconnected", () => toast(COPY.reconnected));

// ---- disclosure menus ---------------------------------------------------------------------------
// A menu stays open while a dialog opened from it is open, so closing the dialog returns focus
// to the menu item that opened it (a closed <details> would swallow that focus). The kitchen
// tickets' "Lainnya" menus (10.2 S4) come and go with the board, so menus are looked up when a
// key or click arrives. Escape closes them and focuses the summary of the one that held focus.
const MENUS = "details[data-user-menu], details.ss-more, details.ticket-more";
const dialogOpen = () => Boolean(document.querySelector("dialog[open]"));
document.addEventListener("keydown", (ev) => {
  if (ev.key !== "Escape" || dialogOpen()) return;
  let back = null;
  for (const m of document.querySelectorAll(MENUS)) {
    if (!m.open) continue;
    const held = m.contains(document.activeElement);
    m.open = false;
    if (held || !back) back = m.querySelector("summary") || back;
  }
  if (back) back.focus();
});
document.addEventListener("click", (ev) => {
  const target = ev.target instanceof Element ? ev.target : null;
  if (!target || target.closest("dialog") || dialogOpen()) return;
  for (const m of document.querySelectorAll(MENUS)) {
    if (m.open && !m.contains(target)) m.open = false;
  }
});

// ---- compact header on phones (DESIGN 4.1) -----------------------------------------------------
// Below 640 px the context row (chips, clock) scrolls away above the sticky title row: the
// header sticks at minus that row's height (--ss-ctx-h, ops.css). The height that stays stuck
// feeds the scroll padding, so a focused control never ends under the header (WCAG 2.4.11).
const header = document.querySelector(".ss-header");
const context = header && header.querySelector(".ss-context");
if (context && typeof ResizeObserver === "function") {
  const measure = () => {
    header.style.setProperty("--ss-ctx-h", `${context.offsetHeight}px`);
    const css = getComputedStyle(header);
    const stuck = css.position === "sticky" ? header.offsetHeight + (parseFloat(css.top) || 0) : 0;
    document.documentElement.style.setProperty("--ss-stuck-h", `${Math.max(0, stuck)}px`);
  };
  new ResizeObserver(measure).observe(header);
  measure();
}

// ---- logout guard hook ----------------------------------------------------------------------------
for (const form of document.querySelectorAll("[data-logout-form]")) {
  form.addEventListener("submit", (ev) => {
    const guard = new CustomEvent("pm:before-logout", { cancelable: true });
    if (!document.dispatchEvent(guard)) ev.preventDefault();
  });
}

// ---- field errors in the shell's own dialogs ---------------------------------------------------
function showFieldError(errorEl, message, field) {
  if (errorEl) {
    errorEl.textContent = message;
    errorEl.hidden = false;
  }
  if (field) {
    field.setAttribute("aria-invalid", "true");
    const ids = new Set((field.getAttribute("aria-describedby") || "").split(/\s+/).filter(Boolean));
    if (errorEl && errorEl.id) ids.add(errorEl.id);
    field.setAttribute("aria-describedby", Array.from(ids).join(" "));
    focusElement(field);
  }
}

function clearFieldErrors(form, errorEl) {
  if (errorEl) errorEl.hidden = true;
  for (const f of form.querySelectorAll('[aria-invalid="true"]')) f.removeAttribute("aria-invalid");
}

const digitsOf = (el) => (el ? el.value.replace(/[^0-9]/g, "") : "");

// ---- session: idle lock and ended -------------------------------------------------------------
function safeNext() {
  const path = location.pathname;
  return /^\/staff(\/[a-z0-9-]+)*\/?$/.test(path) ? path : null;
}

// The session-ended text per kind, rendered by pos_ui::layout on [data-session-ended-text]:
// the 5.8 SESSION_EXPIRED and UNAUTHENTICATED messages and pos_ui::copy's revoked sentence.
const ENDED_TEXT = {
  expired: "data-text-expired",
  revoked: "data-text-revoked",
  unauthenticated: "data-text-unauthenticated",
};

function showLock() {
  const dlg = byId("pm-lock");
  const ended = byId("pm-session-ended");
  // An ended session cannot be unlocked: its dialog stays the only way on.
  if (!dlg || dlg.open || (ended && ended.open)) return;
  openDialog("pm-lock");
  focusElement(dlg.querySelector("input"));
}

/** Shows the session-ended dialog: kind "expired", "revoked" or "unauthenticated". */
function showEnded(kind, serverMessage) {
  const dlg = byId("pm-session-ended");
  if (!dlg) return;
  const text = dlg.querySelector("[data-session-ended-text]");
  const value = text && (text.getAttribute(ENDED_TEXT[kind] || ENDED_TEXT.unauthenticated) || serverMessage);
  if (value) text.textContent = value;
  const link = dlg.querySelector("[data-login-again]");
  const next = safeNext();
  if (link && next) link.setAttribute("href", `/staff/login?next=${next}`);
  closeDialog("pm-lock");
  if (!dlg.open) openDialog("pm-session-ended");
}

// api.js: SESSION_LOCKED unlocks with the PIN; SESSION_EXPIRED is the 12-hour end (C-19);
// UNAUTHENTICATED (no live session: revoked, deactivated, logged out elsewhere) logs in again.
document.addEventListener("pm:auth", (ev) => {
  const detail = ev.detail || {};
  if (detail.code === "SESSION_LOCKED") showLock();
  else if (detail.code === "SESSION_EXPIRED") showEnded("expired", detail.message);
  else showEnded("unauthenticated", detail.message);
});

// sse.js: the staff stream's session.ended (6.4) with reason locked, revoked or expired.
document.addEventListener("pm:session-ended", (ev) => {
  const reason = ev.detail && ev.detail.reason;
  if (reason === "locked") showLock();
  else showEnded(reason === "revoked" || reason === "expired" ? reason : "unauthenticated");
});

const unlockForm = document.querySelector("[data-unlock-form]");
if (unlockForm) {
  unlockForm.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    const input = unlockForm.querySelector("input");
    const error = byId("pm-lock-error");
    const btn = unlockForm.querySelector('[type="submit"]');
    clearFieldErrors(unlockForm, error);
    const pin = digitsOf(input);
    if (pin.length !== 6) {
      showFieldError(error, COPY.lockPinFormat, input);
      return;
    }
    setBusy(btn, true);
    const res = await request("POST", "/api/staff/unlock", { body: { pin } });
    setBusy(btn, false);
    if (input) input.value = "";
    if (res.ok) {
      closeDialog("pm-lock");
      announce(COPY.unlocked);
      document.dispatchEvent(new CustomEvent("pm:unlocked"));
      return;
    }
    // A session that ended meanwhile already moved to its own dialog (pm:auth).
    const lock = byId("pm-lock");
    if (lock && lock.open) showFieldError(error, res.error.message, input);
  });
}

// ---- Ganti PIN (BUILD_SPEC 4.7, 5.4: OwnPinChangeRequest; 204 revokes the account's other sessions)
const pinForm = document.querySelector("[data-pin-form]");
if (pinForm) {
  pinForm.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    const current = byId("pm-pin-current");
    const next = byId("pm-pin-new");
    const again = byId("pm-pin-again");
    const error = byId("pm-pin-error");
    const btn = pinForm.querySelector('[type="submit"]');
    clearFieldErrors(pinForm, error);
    if (digitsOf(current).length !== 6) return showFieldError(error, COPY.pinFormat, current);
    if (digitsOf(next).length !== 6) return showFieldError(error, COPY.pinFormat, next);
    if (digitsOf(next) !== digitsOf(again)) return showFieldError(error, COPY.pinMismatch, again);
    setBusy(btn, true);
    const res = await request("POST", "/api/staff/me/pin", {
      body: { current_pin: digitsOf(current), new_pin: digitsOf(next) },
    });
    setBusy(btn, false);
    if (res.ok) {
      pinForm.reset();
      closeDialog("pm-pin");
      toast(COPY.pinChanged);
      return;
    }
    showFieldError(error, res.error.message, res.error.code === "PIN_TOO_WEAK" ? next : current);
  });
}

// ---- device preferences: pm_staff_prefs (BUILD_SPEC 8.F, 11.7; 03 2.7, WCAG 2.1.4) ----------
// { "paper_width": 58 | 80 | null, "ticket_sound": bool, "ticket_volume": 1..5, "shortcuts": bool };
// validated on read, every access in try/catch. Nothing personal is stored.
const PREFS_KEY = "pm_staff_prefs";
const PREF_DEFAULTS = Object.freeze({ paper_width: null, ticket_sound: true, ticket_volume: 5, shortcuts: true });

function cleanPrefs(raw) {
  const p = raw && typeof raw === "object" && !Array.isArray(raw) ? raw : {};
  return {
    paper_width: p.paper_width === 58 || p.paper_width === 80 ? p.paper_width : null,
    ticket_sound: typeof p.ticket_sound === "boolean" ? p.ticket_sound : PREF_DEFAULTS.ticket_sound,
    ticket_volume: Number.isInteger(p.ticket_volume) && p.ticket_volume >= 1 && p.ticket_volume <= 5 ? p.ticket_volume : PREF_DEFAULTS.ticket_volume,
    shortcuts: typeof p.shortcuts === "boolean" ? p.shortcuts : PREF_DEFAULTS.shortcuts,
  };
}

/** The device preferences, validated (defaults when missing or malformed). */
export function staffPrefs() {
  try {
    return cleanPrefs(JSON.parse(localStorage.getItem(PREFS_KEY) || "null"));
  } catch (_) {
    return cleanPrefs(null);
  }
}

/** True when single-character shortcuts may run (they also never run inside text fields). */
export function singleKeyShortcutsEnabled() {
  return staffPrefs().shortcuts;
}

/** Master gain of the kitchen's ticket sound: ticket_volume / 5, or 0 while "Bunyi tiket" is off. */
export function ticketGain(prefs = staffPrefs()) {
  return prefs.ticket_sound ? prefs.ticket_volume / 5 : 0;
}

const volumeLabel = (step) => `${step * 20}%`;

function syncPrefControls(prefs) {
  for (const el of document.querySelectorAll("[data-pref]")) {
    const key = el.dataset.pref;
    if (!(key in prefs)) continue;
    if (el.type === "radio") el.checked = el.value === String(prefs[key] ?? "auto");
    else if (el.type === "checkbox") el.checked = Boolean(prefs[key]);
    else if (el.type === "range") {
      el.value = String(prefs[key]);
      el.setAttribute("aria-valuetext", volumeLabel(prefs[key]));
    }
  }
  for (const out of document.querySelectorAll('[data-pref-output="ticket_volume"]')) {
    out.textContent = volumeLabel(prefs.ticket_volume);
  }
}

/** Merges `patch` into the device preferences; returns the stored (validated) result. */
export function setStaffPrefs(patch) {
  const next = cleanPrefs({ ...staffPrefs(), ...patch });
  try {
    localStorage.setItem(PREFS_KEY, JSON.stringify(next));
  } catch (_) {
    // storage unavailable: the preference lasts for this page only
  }
  syncPrefControls(next);
  document.dispatchEvent(new CustomEvent("pm:prefs", { detail: next }));
  return next;
}

function prefValue(el) {
  if (el.type === "checkbox") return el.checked;
  if (el.dataset.pref === "paper_width") return el.value === "auto" ? null : Number(el.value);
  return Number(el.value);
}

syncPrefControls(staffPrefs());
for (const el of document.querySelectorAll("[data-pref]")) {
  if (el.type === "range") {
    el.addEventListener("input", () => {
      el.setAttribute("aria-valuetext", volumeLabel(Number(el.value)));
      for (const out of document.querySelectorAll('[data-pref-output="ticket_volume"]')) out.textContent = volumeLabel(Number(el.value));
    });
  }
  el.addEventListener("change", () => {
    if (el.type === "radio" && !el.checked) return;
    setStaffPrefs({ [el.dataset.pref]: prefValue(el) });
    toast(COPY.prefsSaved);
  });
}
window.addEventListener("storage", (ev) => {
  if (ev.key === PREFS_KEY) syncPrefControls(staffPrefs());
});

// "Tes Bunyi Tiket": the click is the user gesture that unlocks audio (02 4.6); the kitchen's
// S3 plays at the chosen volume, also while "Bunyi tiket" is off (an explicit preview).
for (const btn of document.querySelectorAll("[data-pref-test]")) {
  btn.addEventListener("click", () => {
    if (unlock() === "unsupported" || audioState() === "unsupported") {
      toast(COPY.soundUnsupported);
      return;
    }
    setMaster(staffPrefs().ticket_volume / 5);
    play("kitchen_new_ticket");
  });
}

// Paper width is applied right before printing (8.F): .paper-58 or .paper-80 on <body>;
// without a preference the fluid print width applies.
window.addEventListener("beforeprint", () => {
  const width = staffPrefs().paper_width;
  document.body.classList.toggle("paper-58", width === 58);
  document.body.classList.toggle("paper-80", width === 80);
});
