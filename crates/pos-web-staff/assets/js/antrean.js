// Antrean Dapur page entry (BUILD_SPEC 10.2 S4, 11.7, 3.4.1, 3.4.6, 6.4, 6.5; 03 S4). One tap moves
// a ticket (optimistic, reconciled by the answer); a forward step shows "Urungkan (5)" on the
// ticket for the server's 5 s window (the public call is held for the same 5 s, so an undone tap
// never reaches the TV or the phone); each ticket shows one primary step and keeps the others in
// its "Lainnya" menu (10.2 S4): "Kembalikan" names its target column; "Panggil Ulang"
// calls a ready number again (once per 15 s, the wait shown on the ticket); a voided ticket shows
// the void band in its column and place until "Hapus dari Layar" (pm_void_dismissed, per device
// and business date, 8.F); after a step focus goes to the next ticket of the column, else to the
// moved ticket, else to the heading of the column it left, never to body (03 S4.6, 02 2.5); on a
// wide board each column scrolls inside the screen with the pill
// "{n} Tiket Lagi di Bawah" and keeps room for the toast; the availability dialog
// switches items and options between Ada and Habis; the ticket sound plays once per new paid
// ticket (coalesced within 2 s) at the device volume after the sound gate; the screen stays
// awake while visible. The board never shows money (06 SEC-58). pos-ui modules relatively.

import { request } from "../../ui/js/api.js";
import { onStateChange, play, playCoalesced, setMaster, state as audioState, unlock as audioUnlock } from "../../ui/js/audio.js";
import { announce, clear, focusElement, h } from "../../ui/js/dom.js";
import { hhmm, mmss } from "../../ui/js/format.js";
import { init as opsInit } from "../../ui/js/ops.js";
import { connect } from "../../ui/js/sse.js";
import { singleKeyShortcutsEnabled, staffPrefs, ticketGain } from "../../ui/js/staff-shell.js";
import { get as storeGet, set as storeSet } from "../../ui/js/store.js";
import { now, setServerNow } from "../../ui/js/timeclock.js";
import { toast } from "../../ui/js/toast.js";
import { keepAwake, onWakeLockChange, wakeLockStatus } from "../../ui/js/wakelock.js";
import { calledAgainAt, joinCodes, openUndos, pillState, voidColumn } from "./board.js";
import { COPY, fmt, isLostAnswer } from "./copy.js";
import { banner, button, chip, icon, isAuthError, put, railBadge, readIsland } from "./kit.js";

const data = readIsland("antrean-data") || {};
if (data.server_now) setServerNow(data.server_now);
const L = data.labels || {};
const offset = Number(data.utc_offset ?? 420);
const root = document.querySelector("[data-antrean]");
const boardEl = root.querySelector("[data-board]");
const byId = (id) => document.getElementById(id);

let board = normalizeBoard(data.board);
const pendingUndo = new Map();
const inFlight = new Set();
const ticketErrors = new Map();
const recallUntil = new Map();
const calledAt = new Map();
const newUntil = new Map();
const arrivedTickets = new Set();
const critAnnounced = new Set();
let connState = "connecting";
let downSince = 0;
let hiddenNew = 0;
const baseTitle = document.title;

function normalizeBoard(b) {
  const empty = { queued: [], preparing: [], ready: [], recently_completed: [], voided: [], availability: [], habis_since_previous_day: [], sla: { warn_minutes: 8, critical_minutes: 12 }, business_date: "" };
  return { ...empty, ...(b || {}) };
}

// ---------------------------------------------------------------- ticket markup (kitchen_ticket_overflow)
const COLUMNS = ["queued", "preparing", "ready"];
const label = (status) => (L.status && L.status[status]) || status;

function voidNote(t, code) {
  let text = fmt(COPY.voidNote, { code });
  if (t.voided_at) text += fmt(COPY.voidAt, { time: hhmm(t.voided_at, offset) });
  text += ".";
  const reason = String(t.void_reason || "").trim().replace(/\.+$/, "");
  if (reason) text += fmt(COPY.voidReason, { reason });
  return text;
}

function slaClass(t) {
  if (t.status !== "queued" && t.status !== "preparing") return "";
  const age = now() - t.paid_at;
  if (age >= board.sla.critical_minutes * 60000) return " sla-crit";
  if (age >= board.sla.warn_minutes * 60000) return " sla-warn";
  return "";
}

function kbutton(cls, attrs, ...children) {
  return h("button", { class: `btn ${cls}`, type: "button", ...attrs }, ...children);
}

// The tickets whose "Lainnya" menu was open when their column re-rendered (order id -> status):
// a stream event or a timer redraws the column under the cook's finger, so the menu opens again
// for the same status. staff-shell.js closes the menus on Escape and on a click outside.
let openMenus = new Map();

function openMenusNow() {
  const open = new Map();
  for (const menu of document.querySelectorAll("article.ticket details.ticket-more[open]")) {
    const art = menu.closest("article.ticket");
    open.set(art.dataset.orderId, art.dataset.status);
  }
  return open;
}

/** The overflow menu of a ticket foot, as pos-ui kitchen_ticket_overflow renders it (10.2 S4). */
function moreMenu(t, code, ...items) {
  return h("details", { class: "ticket-more", open: openMenus.get(t.order_id) === t.status },
    h("summary", { class: "btn btn-secondary", "aria-label": `${L.kitchen.more}, ${code}` }, L.kitchen.more, icon("caret-down")),
    h("div", { class: "ticket-more-panel" }, ...items));
}

function ticketEl(t) {
  const id = t.order_id;
  const code = t.queue_code || "-";
  const codeId = `t-${id}-code`;
  const voided = t.status === "voided";
  const isNew = (newUntil.get(id) || 0) > Date.now();
  let cls = `ticket${slaClass(t)}`;
  // pos-ui animates .is-new: only on the ticket's first render, never on each re-render (the
  // "Baru" chip stays for its 60 s)
  if (isNew && !arrivedTickets.has(id)) {
    arrivedTickets.add(id);
    cls += " is-new";
  }
  if (voided) cls += " is-void";
  const context = t.service_mode === "dine_in" && t.table_label ? `${L.service_mode.dine_in} · ${t.table_label}` : L.service_mode[t.service_mode];
  const timerSince = t.status === "queued" || t.status === "preparing" ? t.paid_at : null;
  const readySince = t.status === "ready" && t.ready_at ? fmt(COPY.readySince, { time: hhmm(t.ready_at, offset) }) : null;
  const named = (text) => `${text}, ${code}, ${context}`;
  const back = (to) => `${L.kitchen.return} ke ${label(to)}`;
  const head = h("header", { class: "ticket-head" },
    h("div", { class: "ticket-top" },
      h("h3", { class: "ticket-code", id: codeId }, code),
      timerSince !== null
        ? h("time", { class: "ticket-timer num", "data-elapsed-since": String(timerSince) }, mmss(now() - timerSince))
        : readySince ? h("p", { class: "ticket-timer" }, readySince) : null),
    h("p", { class: "ticket-context" },
      timerSince !== null
        ? [
          h("span", { class: "ticket-sla ticket-sla-warn" }, icon("timer-sm"), fmt(COPY.lateBy, { n: board.sla.warn_minutes })),
          h("span", { class: "ticket-sla ticket-sla-crit" }, icon("warning-octagon"), fmt(COPY.lateBy, { n: board.sla.critical_minutes })),
        ]
        : null,
      t.service_mode === "takeaway" ? chip("neutral", "bag", context) : h("span", { class: "idb" }, h("span", { class: "idb-part" }, icon("fork-knife"), context)),
      isNew ? chip("info", "bell-ringing", L.kitchen.new) : null,
      t.nickname ? h("span", {}, `a.n. ${t.nickname}`) : null));
  const band = voided
    ? h("div", { class: "ticket-void", role: "alert" }, h("p", { class: "ticket-void-title" }, L.kitchen.void), h("p", { class: "ticket-void-note" }, voidNote(t, code)))
    : null;
  const lines = h("div", { class: "ticket-body" }, h("ul", { class: "ticket-lines", role: "list" }, ...(t.items || []).map((line) =>
    h("li", {},
      h("p", { class: "ticket-line-name" }, `${line.qty}x ${line.name}`),
      line.option_labels && line.option_labels.length ? h("p", { class: "ticket-line-options" }, line.option_labels.join(", ")) : null,
      line.note ? h("p", { class: "ticket-note" }, h("span", { class: "ticket-note-label" }, L.kitchen.note), ` ${line.note}`) : null))));
  const foot = h("div", { class: "ticket-foot" });
  const undo = pendingUndo.get(id);
  if (undo && undo.until > now()) {
    put(foot, kbutton("btn-secondary btn-block kb-undo", { "data-action": "undo", "data-order-id": id }, icon("arrow-ccw"), h("span", { "data-undo-label": "" }, undoText(undo))));
  }
  if (t.status === "queued") {
    put(foot, kbutton("btn-info btn-lg btn-block", { "data-action": "transition", "data-expected": "queued", "data-to": "preparing", "data-order-id": id, "aria-label": named(L.kitchen.start) }, L.kitchen.start));
  } else if (t.status === "preparing") {
    put(foot,
      kbutton("btn-success btn-lg btn-block", { "data-action": "transition", "data-expected": "preparing", "data-to": "ready", "data-order-id": id, "aria-label": named(L.kitchen.ready) }, icon("check-bold"), L.kitchen.ready),
      moreMenu(t, code,
        kbutton("btn-secondary btn-block", { "data-action": "return", "data-to": "queued", "data-order-id": id, "aria-label": named(back("queued")) }, icon("arrow-ccw"), back("queued"))));
  } else if (t.status === "ready") {
    const recallDisabled = (recallUntil.get(id) || 0) > Date.now();
    // "Dipanggil ulang {jam}" and, while the 15 s run, the seconds left: the disabled button says
    // why through aria-describedby (03 S4.5, UX-13). The note stays on the ticket, outside the
    // closed menu, so the last call is visible without opening "Lainnya".
    const noteId = `t-${id}-recall`;
    const note = recallText(id, t) ? h("p", { class: "field-help kb-recall-note", id: noteId, "data-recall-note": id }, recallText(id, t)) : null;
    put(foot,
      kbutton("btn-primary btn-lg btn-block", { "data-action": "transition", "data-expected": "ready", "data-to": "completed", "data-order-id": id, "aria-label": named(L.kitchen.collected) }, L.kitchen.collected),
      moreMenu(t, code,
        kbutton("btn-secondary btn-block", { "data-action": "recall", "data-order-id": id, "aria-label": named(L.kitchen.recall), disabled: recallDisabled, "data-note-id": note ? noteId : null, "aria-describedby": note ? noteId : null }, icon("speaker-high"), L.kitchen.recall),
        kbutton("btn-secondary btn-block", { "data-action": "return", "data-to": "preparing", "data-order-id": id, "aria-label": named(back("preparing")) }, icon("arrow-ccw"), back("preparing"))),
      note);
  } else if (t.status === "completed") {
    put(foot, kbutton("btn-secondary btn-block", { "data-action": "return", "data-to": "ready", "data-order-id": id, "aria-label": named(back("ready")) }, icon("arrow-ccw"), back("ready")));
  } else if (voided) {
    put(foot, kbutton("btn-secondary btn-block", { "data-action": "dismiss-void", "data-order-id": id }, L.kitchen.void_dismiss));
  }
  const err = ticketErrors.get(id);
  if (err) foot.prepend(h("p", { class: "field-error kb-ticket-error", role: "alert" }, icon("warning-circle"), h("span", {}, err)));
  return h("article", {
    class: cls,
    "data-order-id": id,
    "data-status": t.status,
    "data-version": String(t.version),
    "aria-labelledby": codeId,
    "data-sla-warn-ms": String(board.sla.warn_minutes * 60000),
    "data-sla-crit-ms": String(board.sla.critical_minutes * 60000),
  }, head, band, lines, foot);
}

function undoText(u) {
  return `${L.undo} (${Math.max(0, Math.ceil((u.until - now()) / 1000))})`;
}

/**
 * "Dipanggil ulang 14.32", plus "bisa lagi dalam 12 detik" while the 15 s run; "" before a call
 * again. The step into Siap Diambil stamps `last_called_at` with `ready_at` (the first call), so
 * only a later stamp is a call again.
 */
function recallText(id, t) {
  const at = calledAgainAt(t, calledAt.get(id));
  if (!at) return "";
  const left = Math.ceil(((recallUntil.get(id) || 0) - Date.now()) / 1000);
  const time = hhmm(at, offset);
  return left > 0 ? fmt(COPY.recallWait, { time, s: left }) : fmt(COPY.recalledAt, { time });
}

// ---------------------------------------------------------------- board state
function columnOf(status) {
  if (status === "queued" || status === "preparing" || status === "ready") return status;
  if (status === "completed") return "recently_completed";
  if (status === "voided") return "voided";
  return null;
}

function findTicket(id) {
  for (const key of [...COLUMNS, "recently_completed", "voided"]) {
    const t = board[key].find((x) => x.order_id === id);
    if (t) return t;
  }
  return null;
}

function removeEverywhere(id) {
  for (const key of [...COLUMNS, "recently_completed", "voided"]) board[key] = board[key].filter((x) => x.order_id !== id);
}

function dismissedVoids() {
  const v = storeGet("pm_void_dismissed", (x) => x && typeof x === "object" && Array.isArray(x.order_ids) && typeof x.business_date === "string");
  return v && v.business_date === board.business_date ? new Set(v.order_ids) : new Set();
}

function upsert(t) {
  removeEverywhere(t.order_id);
  const key = columnOf(t.status);
  if (!key) return;
  if (key === "voided" && dismissedVoids().has(t.order_id)) return;
  board[key].push(t);
  if (key === "recently_completed") board[key].sort((a, b) => (b.completed_at || 0) - (a.completed_at || 0));
  else if (key !== "voided") board[key].sort((a, b) => a.paid_at - b.paid_at);
}

// ---------------------------------------------------------------- rendering
function focusInfo() {
  const el = document.activeElement;
  const art = el && el.closest ? el.closest("article.ticket") : null;
  return art ? { id: art.dataset.orderId, action: el.dataset ? el.dataset.action : null, more: Boolean(el.closest(".ticket-more")) } : null;
}

/** True when focus landed on `target` (a disabled or hidden control does not take it). */
function restoreFocus(info) {
  if (!info) return false;
  const art = document.querySelector(`article.ticket[data-order-id="${CSS.escape(info.id)}"]`);
  if (!art) return false;
  const summary = art.querySelector(".ticket-more > summary");
  let target = (info.action && art.querySelector(`[data-action="${info.action}"]`)) || (info.more ? summary : null) || art.querySelector(".ticket-foot button");
  // a button inside a closed "Lainnya" menu cannot take focus; the menu's summary does
  const menu = target ? target.closest(".ticket-more") : null;
  if (menu && !menu.open) target = summary;
  if (target) target.focus({ preventScroll: true });
  return Boolean(target) && document.activeElement === target;
}

/** True when no element has focus: it fell to body when its element was drawn again. */
function focusLost() {
  const el = document.activeElement;
  return !el || el === document.body || el === document.documentElement;
}

/** The heading of the list (a board column, or Baru Selesai) that holds ticket `id` now. */
function listHeading(id) {
  const art = document.querySelector(`article.ticket[data-order-id="${CSS.escape(id)}"]`);
  const box = art && art.parentElement ? art.parentElement.closest("[aria-labelledby]") : null;
  return box ? document.getElementById(box.getAttribute("aria-labelledby")) : null;
}

/**
 * Focus for a ticket none of whose controls can take it (02 2.5, WCAG 2.4.3: never body), as
 * after a step that left its column empty while the moved ticket's buttons wait for the server:
 * the ticket itself where it now shows (the next render puts focus on its first button), else the
 * heading of the list it left ("Antre, 0 pesanan"), as for a collected order (Baru Selesai is
 * closed) or a column hidden on a narrow screen.
 */
function holdFocus(id, heading) {
  const art = document.querySelector(`article.ticket[data-order-id="${CSS.escape(id)}"]`);
  for (const el of [art, heading]) {
    if (!el || !el.getClientRects().length) continue;
    if (!el.hasAttribute("tabindex")) el.setAttribute("tabindex", "-1");
    el.focus({ preventScroll: true });
    if (document.activeElement === el) {
      // a keyboard user sees where focus went (2.4.11); a tap never scrolls a column
      if (el.matches(":focus-visible")) el.scrollIntoView({ block: "nearest" });
      return true;
    }
  }
  return false;
}

/** The voided tickets a column shows on top (not dismissed on this device). */
function voidsOf(key) {
  const dismissed = dismissedVoids();
  return board.voided.filter((t) => !dismissed.has(t.order_id) && voidColumn(t) === key);
}

function renderList(key) {
  const name = key === "recently_completed" ? "completed" : key;
  const target = document.querySelector(`[data-list="${name}"]`);
  if (!target) return;
  clear(target);
  // a voided ticket keeps its place among the others (oldest paid first, as antrean.rs renders)
  const tickets = COLUMNS.includes(key) ? [...voidsOf(key), ...board[key]].sort((a, b) => a.paid_at - b.paid_at) : board[key];
  for (const t of tickets) put(target, ticketEl(t));
  const empty = document.querySelector(`[data-empty="${name}"]`);
  if (empty) empty.hidden = tickets.length > 0;
  opsInit(target);
}

/**
 * Draws the lists again and keeps focus where the cook works: on `want` when given (03 S4.6: the
 * next ticket of the column after a step), else on the same control of the focused ticket, else
 * on that ticket or the heading of the list it left, never on body (02 2.5, WCAG 2.4.3).
 */
function render(keys = [...COLUMNS, "recently_completed"], want = null) {
  const info = focusInfo();
  // read before the lists are drawn again: the list the focused ticket is in now
  const heading = info ? listHeading(info.id) : null;
  openMenus = openMenusNow();
  // a voided ticket lives in a board column, so "voided" re-renders the columns
  const lists = new Set(keys.flatMap((k) => (k === "voided" ? COLUMNS : [k])));
  for (const k of lists) renderList(k);
  updateCounts();
  applyOffline();
  const placed = Boolean(want) && restoreFocus(want);
  if (!placed && info && !restoreFocus(info) && focusLost()) holdFocus(info.id, heading);
  fitColumns();
}

function updateCounts() {
  for (const key of COLUMNS) {
    const n = board[key].length;
    for (const el of document.querySelectorAll(`[data-col-count="${key}"], [data-tab-count="${key}"]`)) el.textContent = String(n);
    const voids = voidsOf(key).length;
    for (const el of document.querySelectorAll(`[data-col-sr="${key}"]`)) el.textContent = voids ? fmt(COPY.columnCountVoid, { n, v: voids }) : fmt(COPY.columnCount, { n });
    for (const el of document.querySelectorAll(`[data-tab-void="${key}"]`)) {
      el.textContent = fmt(COPY.tabVoid, { n: voids });
      el.hidden = voids === 0;
    }
    // the wide board's column title carries the same count in a danger chip (R2-03)
    for (const el of document.querySelectorAll(`[data-col-void="${key}"]`)) {
      const text = el.querySelector(".chip > span:last-child");
      if (text) text.textContent = fmt(COPY.tabVoid, { n: voids });
      el.hidden = voids === 0;
    }
  }
  const queued = board.queued.length;
  for (const link of document.querySelectorAll('.ss-nav-link[data-area="antrean"]')) {
    railBadge(link, "antrean", queued, fmt(COPY.railAntrean, { n: queued }));
  }
  for (const link of document.querySelectorAll('.ss-nav-link[data-area="kasir"]')) {
    const badge = link.querySelector("[data-badge]");
    const bills = badge ? Number(badge.textContent) || 0 : 0;
    railBadge(link, "kasir", bills, fmt(COPY.railKasir, { n: bills }));
  }
}

// ---------------------------------------------------------------- connection
function online() {
  if (connState === "live" || connState === "connecting") return true;
  return !downSince || Date.now() - downSince < 3000;
}

const offlineNote = h("p", { class: "field-help kb-offline", id: "kb-offline", hidden: true }, COPY.boardOffline);
root.querySelector(".kb-bar").after(offlineNote);

function applyOffline() {
  const off = !online();
  offlineNote.hidden = !off;
  boardEl.classList.toggle("is-offline", off);
  for (const btn of root.querySelectorAll(".ticket-foot button, #kb-recent .ticket-foot button")) {
    const id = btn.dataset.orderId;
    const recallBlocked = btn.dataset.action === "recall" && (recallUntil.get(id) || 0) > Date.now();
    btn.disabled = off || inFlight.has(id) || recallBlocked;
    const ids = [off ? "kb-offline" : null, btn.dataset.noteId || null].filter(Boolean).join(" ");
    if (ids) btn.setAttribute("aria-describedby", ids);
    else btn.removeAttribute("aria-describedby");
  }
}

function onConnState(st) {
  connState = st;
  if (st === "live" || st === "connecting") downSince = 0;
  else if (!downSince) downSince = Date.now();
  applyOffline();
  setTimeout(applyOffline, 3100);
}

// ---------------------------------------------------------------- actions
function setError(id, text) {
  ticketErrors.set(id, text);
  setTimeout(() => {
    if (ticketErrors.get(id) === text) {
      ticketErrors.delete(id);
      render();
    }
  }, 8000);
}

function nextFocusAfterBump(id) {
  const art = document.querySelector(`article.ticket[data-order-id="${CSS.escape(id)}"]`);
  if (!art || !art.parentElement) return null;
  const siblings = Array.from(art.parentElement.querySelectorAll(":scope > article.ticket"));
  const i = siblings.indexOf(art);
  const next = siblings[i + 1] || siblings[i - 1];
  return next ? { id: next.dataset.orderId, action: null } : null;
}

async function transition(id, expected, to, kind) {
  if (inFlight.has(id) || !online()) return;
  const t = findTicket(id);
  if (!t) return;
  const following = nextFocusAfterBump(id);
  const stamp = {};
  const at = now();
  if (to === "preparing" && kind === "forward") stamp.preparing_at = at;
  if (to === "ready" && kind === "forward") stamp.ready_at = at;
  if (to === "completed") stamp.completed_at = at;
  inFlight.add(id);
  ticketErrors.delete(id);
  upsert({ ...t, ...stamp, status: to });
  // the moved ticket's buttons stay disabled until the answer: focus goes to the next ticket of
  // the column, else to the moved ticket itself (render, holdFocus), and the next render puts it
  // on that ticket's first button ("Urungkan (5)")
  render(undefined, following);
  const res = await request("POST", `/api/staff/orders/${encodeURIComponent(id)}/transition`, { body: { expected, to } });
  inFlight.delete(id);
  const code = t.queue_code;
  if (res.ok) {
    const tk = res.data.ticket;
    upsert(tk);
    if (res.data.applied && kind === "forward" && tk.last_transition && tk.last_transition.undo_until) {
      pendingUndo.set(id, { transitionId: tk.last_transition.transition_id, until: tk.last_transition.undo_until, code, from: expected });
    }
    render();
    if (kind === "forward") {
      const pending = pendingUndo.get(id);
      if (pending) {
        // the ticket may now sit below the fold of its new column: the undo also lives here
        const seconds = Math.max(1, Math.round((pending.until - now()) / 1000));
        toast(fmt(COPY.moved, { code, column: label(to) }), {
          action: { label: L.undo, onClick: () => undo(id), countdownS: seconds },
          timeoutMs: seconds * 1000,
          announce: false,
        });
      }
      announce(fmt(COPY.movedSpoken, { code, column: label(to) }));
    } else toast(fmt(COPY.returned, { code, column: label(to) }));
    return;
  }
  const e = res.error;
  if (e.code === "NETWORK_ERROR" || e.code === "TIMEOUT") {
    // the server may have moved the ticket: no revert and no claim; the snapshot decides
    setError(id, fmt(COPY.bumpUnknown, { code }));
    render(undefined, { id, action: null });
    refresh();
    return;
  }
  upsert(t);
  if (isAuthError(e)) {
    render();
    return;
  }
  setError(id, e.message);
  render(undefined, { id, action: null });
  if (e.code === "ORDER_STATUS_CONFLICT") refresh();
}

async function undo(id) {
  const u = pendingUndo.get(id);
  if (!u) return;
  if (u.until <= now()) {
    pendingUndo.delete(id);
    toast(fmt(COPY.undoTooLate, { code: u.code }));
    render();
    return;
  }
  const res = await request("POST", `/api/staff/orders/${encodeURIComponent(id)}/undo`, { body: { transition_id: u.transitionId } });
  pendingUndo.delete(id);
  if (res.ok) {
    upsert(res.data.ticket);
    render(undefined, { id, action: null });
    toast(fmt(COPY.undone, { code: u.code, column: label(res.data.ticket.status) }));
    return;
  }
  render();
  if (isAuthError(res.error)) return;
  if (res.error.code === "UNDO_WINDOW_PASSED") toast(fmt(COPY.undoTooLate, { code: u.code }));
  else if (isLostAnswer(res.error)) toast(fmt(COPY.undoUnknown, { code: u.code }));
  else toast(res.error.message);
  if (res.error.code === "ORDER_STATUS_CONFLICT" || isLostAnswer(res.error)) refresh();
}

function undoNewest() {
  let best = null;
  for (const [id, u] of pendingUndo) if (u.until > now() && (!best || u.until > best[1].until)) best = [id, u];
  if (best) undo(best[0]);
}

async function recall(id) {
  const t = findTicket(id);
  if (!t || !online()) return;
  recallUntil.set(id, Date.now() + 15000);
  render();
  setTimeout(() => render(), 15100);
  const res = await request("POST", `/api/staff/orders/${encodeURIComponent(id)}/announce`);
  if (res.ok) {
    calledAt.set(id, now());
    render(["ready"]);
    toast(fmt(COPY.recalled, { code: t.queue_code }));
  } else if (!isAuthError(res.error)) toast(res.error.message);
}

function dismissVoid(id) {
  const set = dismissedVoids();
  set.add(id);
  storeSet("pm_void_dismissed", { business_date: board.business_date, order_ids: Array.from(set) });
  render(["voided"]);
}

document.addEventListener("click", (ev) => {
  const btn = ev.target instanceof Element ? ev.target.closest("article.ticket [data-action]") : null;
  if (!btn || btn.disabled) return;
  // a step chosen from the "Lainnya" menu closes it and leaves focus on its summary, where the
  // re-render that follows puts it back (focus inside a closed <details> would be lost)
  const menu = btn.closest("details.ticket-more");
  if (menu) {
    menu.open = false;
    const summary = menu.querySelector("summary");
    if (summary) summary.focus({ preventScroll: true });
  }
  const id = btn.dataset.orderId;
  const t = findTicket(id);
  switch (btn.dataset.action) {
    case "transition":
      transition(id, btn.dataset.expected, btn.dataset.to, "forward");
      break;
    case "return":
      if (t) transition(id, t.status, btn.dataset.to, "return");
      break;
    case "undo":
      undo(id);
      break;
    case "recall":
      recall(id);
      break;
    case "dismiss-void":
      dismissVoid(id);
      break;
    default:
      break;
  }
});

setInterval(() => {
  let changed = false;
  for (const [id, u] of pendingUndo) {
    if (u.until <= now()) {
      pendingUndo.delete(id);
      changed = true;
    }
  }
  if (changed) render();
  for (const el of document.querySelectorAll("[data-undo-label]")) {
    const id = el.closest("article").dataset.orderId;
    const u = pendingUndo.get(id);
    if (u) el.textContent = undoText(u);
  }
  for (const el of document.querySelectorAll("[data-recall-note]")) {
    const text = recallText(el.dataset.recallNote, findTicket(el.dataset.recallNote));
    if (text && el.textContent !== text) el.textContent = text;
  }
}, 250);

// ---------------------------------------------------------------- keyboard (03 S4.6)
function primaryButtons(col) {
  return Array.from(document.querySelectorAll(`[data-list="${col}"] > article.ticket`)).map((a) => a.querySelector(".ticket-foot button:not(.kb-undo)") || a.querySelector(".ticket-foot button"));
}

document.addEventListener("keydown", (ev) => {
  const t = ev.target;
  const typing = t instanceof HTMLInputElement || t instanceof HTMLTextAreaElement || t instanceof HTMLSelectElement;
  if ((ev.ctrlKey || ev.metaKey) && !ev.altKey && (ev.key === "z" || ev.key === "Z") && !typing) {
    ev.preventDefault();
    undoNewest();
    return;
  }
  const art = t instanceof Element ? t.closest("article.ticket") : null;
  if (!art || typing || document.querySelector("dialog[open]:not(#kb-recent)")) return;
  const col = art.parentElement ? art.parentElement.dataset.list : null;
  if (["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Home", "End"].includes(ev.key) && COLUMNS.includes(col)) {
    const list = primaryButtons(col);
    const i = Array.from(art.parentElement.children).indexOf(art);
    let target = null;
    if (ev.key === "ArrowDown") target = list[i + 1];
    else if (ev.key === "ArrowUp") target = list[i - 1];
    else if (ev.key === "Home") target = list[0];
    else if (ev.key === "End") target = list[list.length - 1];
    else {
      const c = COLUMNS.indexOf(col) + (ev.key === "ArrowRight" ? 1 : -1);
      const other = COLUMNS[c] ? primaryButtons(COLUMNS[c]) : [];
      target = other[Math.min(i, other.length - 1)];
    }
    if (target) {
      ev.preventDefault();
      target.focus();
    }
    return;
  }
  if (ev.ctrlKey || ev.metaKey || ev.altKey || !singleKeyShortcutsEnabled()) return;
  const id = art.dataset.orderId;
  const status = art.dataset.status;
  if ((ev.key === "p" || ev.key === "P") && status === "ready") {
    ev.preventDefault();
    recall(id);
  } else if (ev.key === "r" || ev.key === "R") {
    const back = { preparing: "queued", ready: "preparing", completed: "ready" }[status];
    if (back) {
      ev.preventDefault();
      transition(id, status, back, "return");
    }
  }
});

// ---------------------------------------------------------------- narrow screens: column buttons
for (const btn of root.querySelectorAll("[data-show-col]")) {
  btn.addEventListener("click", () => {
    root.dataset.activeCol = btn.dataset.showCol;
    for (const b of root.querySelectorAll("[data-show-col]")) b.setAttribute("aria-pressed", b === btn ? "true" : "false");
    updateVoidPointer();
  });
}

// ---------------------------------------------------------------- sound (11.7) and wake lock
const gate = root.querySelector("[data-sound-gate]");
const soundOff = root.querySelector("[data-sound-off]");
let gateTapped = false;
// The first tap anywhere unlocks the sound; the gate banner leaves only after that tap's click
// has reached its target, so the board never moves under a finger (a shifted tap could hit
// another ticket's button).
let pressing = false;

function soundState() {
  const prefs = staffPrefs();
  setMaster(ticketGain(prefs));
  const running = audioState() === "running";
  soundOff.hidden = prefs.ticket_sound;
  const hide = !prefs.ticket_sound || running || audioState() === "unsupported";
  if (hide && !gate.hidden && pressing) return;
  gate.hidden = hide;
}

function released() {
  if (!pressing) return;
  pressing = false;
  setTimeout(soundState, 0);
}
document.addEventListener("pointerdown", () => {
  pressing = true;
}, true);
document.addEventListener("click", released, true);
document.addEventListener("pointercancel", released, true);
document.addEventListener("pointerup", () => setTimeout(released, 300), true);

function unlockFromGesture(ev) {
  if (!staffPrefs().ticket_sound || audioState() === "running") return;
  const fromGate = ev && ev.target instanceof Element && ev.target.closest('[data-action="enable-sound"]');
  if (fromGate) gateTapped = true;
  const st = audioUnlock();
  if (st === "unsupported") toast(L.sound_unsupported || "");
}

document.addEventListener("pointerdown", unlockFromGesture, true);
document.addEventListener("keydown", unlockFromGesture, true);
onStateChange((st) => {
  soundState();
  if (st === "running" && gateTapped) {
    gateTapped = false;
    play("kitchen_new_ticket");
    toast(COPY.soundOn);
  }
});
document.addEventListener("pm:prefs", soundState);

const awake = root.querySelector("[data-awake]");
const wakeNote = root.querySelector("[data-wake-note]");
let wakeNoteDismissed = false;
function wakeState(st) {
  awake.hidden = st !== "held";
  const failed = st === "unavailable" || String(st).startsWith("denied");
  wakeNote.hidden = wakeNoteDismissed || !failed;
}
onWakeLockChange(wakeState);
keepAwake("kitchen");
wakeState(wakeLockStatus());

root.addEventListener("click", (ev) => {
  const btn = ev.target instanceof Element ? ev.target.closest("[data-action]") : null;
  if (!btn) return;
  if (btn.dataset.action === "dismiss-wake") {
    wakeNoteDismissed = true;
    wakeNote.hidden = true;
  } else if (btn.dataset.action === "dismiss-reminder") {
    const r = root.querySelector("[data-habis-reminder]");
    if (r) r.hidden = true;
  }
});

// ---------------------------------------------------------------- new tickets, critical SLA, tab title
let batch = [];
let batchTimer = 0;
function announceNew(t) {
  batch.push(t);
  clearTimeout(batchTimer);
  batchTimer = setTimeout(() => {
    const list = batch;
    batch = [];
    if (list.length === 1) {
      const x = list[0];
      const place = x.service_mode === "dine_in" && x.table_label ? x.table_label : L.service_mode[x.service_mode];
      announce(fmt(COPY.newTicket, { code: x.queue_code, place, n: x.item_count }));
    } else if (list.length > 1) {
      announce(fmt(COPY.newTickets, { n: list.length, codes: list.map((x) => x.queue_code).join(", ") }));
    }
  }, 2000);
}

function updateTitle() {
  document.title = document.visibilityState === "hidden" && hiddenNew > 0 ? fmt(COPY.titleHidden, { n: hiddenNew, outlet: data.outlet_name || "" }) : baseTitle;
}
document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "visible") hiddenNew = 0;
  updateTitle();
});

setInterval(() => {
  for (const key of ["queued", "preparing"]) {
    for (const t of board[key]) {
      if (critAnnounced.has(t.order_id)) continue;
      if (now() - t.paid_at >= board.sla.critical_minutes * 60000) {
        critAnnounced.add(t.order_id);
        announce(fmt(COPY.crossedCritical, { code: t.queue_code, n: board.sla.critical_minutes }));
      }
    }
  }
}, 5000);

// ---------------------------------------------------------------- availability dialog
const avRoot = document.querySelector("[data-availability]");
const avOpen = byId("kb-availability-open");

function availabilityItem(id) {
  return board.availability.find((i) => i.item_id === id);
}

function updateAvailabilitySummary() {
  const soldOut = board.availability.filter((i) => !i.available);
  const count = avRoot.querySelector("[data-av-count]");
  const names = avRoot.querySelector("[data-av-names]");
  if (count) count.textContent = String(soldOut.length);
  if (names) names.textContent = soldOut.length ? `: ${soldOut.map((i) => i.name).join(", ")}` : "";
  if (avOpen) {
    const lbl = avOpen.querySelector(".btn-label");
    if (lbl) lbl.textContent = soldOut.length ? `Atur Ketersediaan (${soldOut.length} Habis)` : "Atur Ketersediaan";
  }
  for (const input of avRoot.querySelectorAll("[data-av-item] > label .switch-input")) {
    const li = input.closest("[data-av-item]");
    const item = availabilityItem(li.dataset.avItem);
    if (item) input.checked = item.available;
  }
  for (const li of avRoot.querySelectorAll("[data-av-option]")) {
    const input = li.querySelector(".switch-input");
    for (const item of board.availability) {
      const o = (item.options || []).find((x) => x.option_id === li.dataset.avOption);
      if (o && input) input.checked = o.available;
    }
  }
}

async function setAvailability(kind, id, available, input) {
  const url = kind === "item" ? `/api/staff/menu-items/${encodeURIComponent(id)}/availability` : `/api/staff/options/${encodeURIComponent(id)}/availability`;
  input.disabled = true;
  const res = await request("POST", url, { body: { available } });
  input.disabled = false;
  const labelEl = input.closest("label") ? input.closest("label").querySelector(".switch-label") : null;
  const name = kind === "item" ? (availabilityItem(id) || {}).name || "" : labelEl ? labelEl.textContent.trim() : "";
  if (!res.ok) {
    input.checked = !available;
    if (isAuthError(res.error)) return;
    if (isLostAnswer(res.error)) {
      // the switch may have changed on the server: no "status masih" claim; the snapshot decides
      toast(fmt(COPY.availabilityUnknown, { item: name }));
      refresh();
      return;
    }
    toast(res.error.message);
    return;
  }
  if (kind === "item") {
    const item = availabilityItem(id);
    if (item) item.available = res.data.available;
  } else {
    for (const item of board.availability) for (const o of item.options || []) if (o.option_id === id) o.available = res.data.available;
  }
  updateAvailabilitySummary();
  if (available) toast(fmt(COPY.markedAda, { item: name }));
  else {
    toast(fmt(COPY.markedHabis, { item: name }), {
      action: {
        label: L.undo,
        onClick: () => {
          input.checked = true;
          setAvailability(kind, id, true, input);
        },
      },
    });
  }
}

avRoot.addEventListener("change", (ev) => {
  const input = ev.target;
  if (!(input instanceof HTMLInputElement) || !input.classList.contains("switch-input")) return;
  const opt = input.closest("[data-av-option]");
  if (opt) setAvailability("option", opt.dataset.avOption, input.checked, input);
  else {
    const li = input.closest("[data-av-item]");
    if (li) setAvailability("item", li.dataset.avItem, input.checked, input);
  }
});

const avSearch = byId("kb-av-search");
if (avSearch) {
  avSearch.addEventListener("input", () => {
    const q = avSearch.value.normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase().trim();
    let shown = 0;
    for (const li of avRoot.querySelectorAll("[data-av-item]")) {
      const hit = !q || String(li.dataset.name || "").normalize("NFD").replace(/[̀-ͯ]/g, "").includes(q);
      li.hidden = !hit;
      if (hit) shown += 1;
    }
    for (const cat of avRoot.querySelectorAll("[data-av-cat]")) cat.hidden = !cat.querySelector("[data-av-item]:not([hidden])");
    const empty = avRoot.querySelector("[data-av-empty]");
    if (empty) empty.hidden = shown > 0;
  });
}

// ---------------------------------------------------------------- stream
/** This account's own open undo windows from the board (a reload or a reconnect keeps them). */
function adoptUndos() {
  for (const [id, u] of openUndos(board, data.staff_name, now())) if (!pendingUndo.has(id)) pendingUndo.set(id, u);
}

function applySnapshot(snap) {
  if (!snap || !Array.isArray(snap.queued)) return;
  board = normalizeBoard(snap);
  adoptUndos();
  render();
  updateAvailabilitySummary();
  const reminder = root.querySelector("[data-habis-reminder]");
  if (reminder && board.habis_since_previous_day.length === 0) reminder.hidden = true;
}

function onPaid(d) {
  const t = d && d.ticket;
  if (!t || findTicket(t.order_id)) return;
  newUntil.set(t.order_id, Date.now() + 60000);
  setTimeout(() => {
    newUntil.delete(t.order_id);
    render([columnOf(findTicket(t.order_id)?.status || "") || "queued"]);
  }, 60100);
  upsert(t);
  render([columnOf(t.status) || "queued"]);
  announceNew(t);
  if (document.visibilityState === "hidden") {
    hiddenNew += 1;
    updateTitle();
  }
  const prefs = staffPrefs();
  if (prefs.ticket_sound && audioState() === "running") {
    setMaster(ticketGain(prefs));
    playCoalesced("kitchen_new_ticket", 2000);
  }
}

function onChanged(d) {
  if (!d || !d.ticket || inFlight.has(d.order_id)) return;
  const mine = pendingUndo.get(d.order_id);
  if (mine && mine.transitionId === d.transition_id) return;
  upsert(d.ticket);
  render();
}

function onUndone(d) {
  if (!d || !d.ticket) return;
  const mine = pendingUndo.get(d.order_id);
  if (mine && mine.transitionId === d.transition_id) pendingUndo.delete(d.order_id);
  upsert(d.ticket);
  render();
}

function onVoided(d) {
  if (!d || !d.ticket) return;
  pendingUndo.delete(d.order_id);
  upsert(d.ticket);
  render();
  announce(fmt(COPY.voidSpoken, { code: d.queue_code || d.ticket.queue_code }), { assertive: true });
}

function onAnnounced(d) {
  if (!d) return;
  recallUntil.set(d.order_id, Date.now() + 15000);
  calledAt.set(d.order_id, Number(d.at) || now());
  render(["ready"]);
  setTimeout(() => render(["ready"]), 15100);
}

function onAvailability(d) {
  if (!d) return;
  if (d.item_id) {
    const item = availabilityItem(d.item_id);
    if (item) item.available = Boolean(d.available);
  } else if (d.option_id) {
    for (const item of board.availability) for (const o of item.options || []) if (o.option_id === d.option_id) o.available = Boolean(d.available);
  }
  updateAvailabilitySummary();
}

let conn = null;
function refresh() {
  if (conn) conn.refresh();
}

function startStream() {
  conn = connect({
    url: "/api/staff/events",
    snapshotUrl: "/api/staff/queue",
    initial: data.board || null,
    utcOffsetMinutes: offset,
    onSnapshot: applySnapshot,
    onState: onConnState,
    events: {
      "order.paid": onPaid,
      "order.status_changed": onChanged,
      "order.transition_undone": onUndone,
      "order.announced": onAnnounced,
      "order.voided": onVoided,
      "menu.availability_changed": onAvailability,
      "menu.changed": refresh,
      "settings.changed": refresh,
      "business_day.changed": refresh,
    },
  });
}

document.addEventListener("pm:unlocked", () => {
  if (conn && conn.state() === "closed") startStream();
});

// ---------------------------------------------------------------- shortcuts dialog lines
const shortcutList = document.querySelector("[data-shortcuts-list]");
if (shortcutList) {
  const line = (key, text) => h("li", {}, h("kbd", {}, key), ` ${text}`);
  put(shortcutList, line("P", COPY.shortcutP), line("R", COPY.shortcutR), line("Ctrl+Z", COPY.shortcutZ), line("↑ ↓", COPY.shortcutArrows));
}

// ---------------------------------------------------------------- columns fit the screen (UX-09, UX-14)
// From 920 px of content (three columns) each list scrolls inside the screen, so the column
// titles, their counts and the other columns stay in view; the pill names the tickets below and
// scrolls to the first; while a toast shows, the lists end above it (03 S4.8: 72 px reserved).
const tabsEl = root.querySelector(".kb-tabs");
const pills = new Map();
for (const col of root.querySelectorAll(".kb-col")) {
  const key = col.dataset.col;
  const list = col.querySelector(".kb-list");
  if (!list) continue;
  const pill = h("button", { class: "btn btn-secondary btn-block kb-more", type: "button", hidden: true, "data-more": key });
  list.after(pill);
  pill.addEventListener("click", () => {
    const tickets = Array.from(list.querySelectorAll(":scope > article.ticket"));
    const { target } = pillState(tickets.map(pillEntry), list.scrollTop + list.clientHeight);
    if (target >= 0) showTicket(tickets[target]);
  });
  list.addEventListener("scroll", () => {
    updateMore(key);
    queueVoidPointer();
  }, { passive: true });
  pills.set(key, { list, pill });
}

function toastShown() {
  return Boolean(document.querySelector("#toast-region .toast"));
}

function updateMore(key) {
  const entry = pills.get(key);
  if (!entry) return;
  const { list, pill } = entry;
  if (!list.style.maxHeight) {
    pill.hidden = true;
    return;
  }
  const tickets = Array.from(list.querySelectorAll(":scope > article.ticket"), pillEntry);
  const { count, voids } = pillState(tickets, list.scrollTop + list.clientHeight);
  pill.textContent = voids ? fmt(COPY.moreBelowVoid, { n: count, v: voids }) : fmt(COPY.moreBelow, { n: count });
  pill.hidden = count === 0;
}

function pillEntry(a) {
  return { top: a.offsetTop, isVoid: a.classList.contains("is-void") };
}

/**
 * Brings a ticket into view: its column (tablet tabs), its list (wide board) and the page, then
 * focuses its first button ("Hapus dari Layar" on a voided ticket).
 */
function showTicket(article) {
  const col = article.closest(".kb-col");
  const tab = col && root.querySelector(`[data-show-col="${col.dataset.col}"]`);
  if (tab && !article.getClientRects().length) tab.click();
  const reduce = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  const list = article.closest(".kb-list");
  if (list && list.style.maxHeight) list.scrollTo({ top: Math.max(0, article.offsetTop - 8), behavior: reduce ? "auto" : "smooth" });
  else article.scrollIntoView({ block: "start", behavior: reduce ? "auto" : "smooth" });
  const target = article.querySelector(".ticket-foot button");
  if (target) target.focus({ preventScroll: true });
}

// ---------------------------------------------------------------- a void out of sight (R2-03)
// A voided ticket keeps its place in its column (UX-08), which may be below the visible part of
// a scrolled list or in a column the tablet does not show. While one is out of sight, a danger
// note above the board names it and brings it into view; #sr-alert already spoke the void.
const voidPointer = h("div", { class: "kb-void-pointer", "data-void-pointer": "", hidden: true });
root.querySelector(".kb-notes").prepend(voidPointer);
let voidPointerKey = null;

/** True when the void band of a voided ticket is wholly on screen. */
function voidInSight(article) {
  if (!article.getClientRects().length) return false;
  const band = article.querySelector(".ticket-void") || article;
  const r = band.getBoundingClientRect();
  const list = article.closest(".kb-list");
  const box = list && list.style.maxHeight ? list.getBoundingClientRect() : { top: 0, bottom: window.innerHeight };
  return r.top >= Math.max(box.top, 0) - 1 && r.bottom <= Math.min(box.bottom, window.innerHeight) + 1;
}

function updateVoidPointer() {
  const hidden = Array.from(root.querySelectorAll(".kb-list > article.ticket.is-void")).filter((a) => !voidInSight(a));
  const key = hidden.map((a) => a.dataset.orderId).join(",");
  if (key === voidPointerKey) return;
  voidPointerKey = key;
  clear(voidPointer);
  voidPointer.hidden = hidden.length === 0;
  if (!hidden.length) return;
  const codeOf = (a) => (findTicket(a.dataset.orderId) || {}).queue_code || "";
  const text = fmt(COPY.voidSpoken, { code: joinCodes(hidden.map(codeOf)) });
  const i = text.indexOf(". ");
  const show = button({ kind: "secondary", label: fmt(COPY.voidShow, { code: codeOf(hidden[0]) }), data: { action: "show-void", "order-id": hidden[0].dataset.orderId } });
  const note = banner("danger", "warning-octagon", text.slice(0, i + 1), text.slice(i + 2), show);
  // the void was announced once by onVoided; this note is the lasting visual pointer
  note.removeAttribute("role");
  put(voidPointer, note);
}

voidPointer.addEventListener("click", (ev) => {
  const btn = ev.target instanceof Element ? ev.target.closest('[data-action="show-void"]') : null;
  const article = btn && root.querySelector(`.kb-list > article.ticket[data-order-id="${CSS.escape(btn.dataset.orderId)}"]`);
  if (article) showTicket(article);
});
let voidFrame = 0;
function queueVoidPointer() {
  cancelAnimationFrame(voidFrame);
  voidFrame = requestAnimationFrame(updateVoidPointer);
}
window.addEventListener("scroll", queueVoidPointer, { passive: true });

let fitFrame = 0;
function fitColumns() {
  cancelAnimationFrame(fitFrame);
  fitFrame = requestAnimationFrame(() => {
    const wide = tabsEl && getComputedStyle(tabsEl).display === "none";
    const reserve = toastShown() ? 88 : 16;
    for (const [key, { list }] of pills) {
      if (wide) {
        // from the list's place in the document, not in the viewport: a scrolled page never
        // lengthens the lists (which would lengthen the page in turn)
        const top = list.getBoundingClientRect().top + window.scrollY;
        // the pill's row (48 px and its gap) stays inside the screen as well
        list.style.setProperty("max-height", `${Math.max(240, Math.floor(window.innerHeight - top - reserve - 60))}px`);
      } else list.style.removeProperty("max-height");
      updateMore(key);
    }
    updateVoidPointer();
  });
}
window.addEventListener("resize", fitColumns);
if ("ResizeObserver" in window) new ResizeObserver(fitColumns).observe(root);
const toastWatch = new MutationObserver(fitColumns);
function watchToasts() {
  const region = document.getElementById("toast-region");
  if (region) {
    toastWatch.observe(region, { childList: true });
    return;
  }
  // toast.js creates its region with the first toast
  const created = new MutationObserver(() => {
    const r = document.getElementById("toast-region");
    if (!r) return;
    created.disconnect();
    toastWatch.observe(r, { childList: true });
    fitColumns();
  });
  created.observe(document.body, { childList: true });
}
watchToasts();

// ---------------------------------------------------------------- start
adoptUndos();
render();
updateAvailabilitySummary();
soundState();
startStream();
