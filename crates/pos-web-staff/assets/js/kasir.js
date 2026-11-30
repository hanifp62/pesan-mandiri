// Kasir page entry (BUILD_SPEC 10.2 S2 and S3, 3.4.4, 4.6, 4.7, 6.5; 03 S2, S3). S2 Tagihan Tunai:
// the scanner-first input (Enter only looks up; after a lookup focus goes to "Uang diterima";
// activation of the confirmation is ignored for 700 ms after a keystroke burst, 06 SEC-32), the
// pending list kept live by the staff stream, the bill panel with every lookup outcome (paid
// C-11, expired C-12 with "Buat Ulang Tagihan", cancelled, wrong QR kinds), the cash calculator
// with quick tiles and change, one idempotency key per bill ("confirm-cash:<order>"), the hold and
// its background re-holds, the alerts of payments that need a refund, the success panel and the
// logout guard. S3 Pesanan Bungkus lives in bungkus.js. Imports pos-ui modules relatively (9.8).

import { IntentKeys, request } from "../../ui/js/api.js";
import { announce, clear, focusElement, h } from "../../ui/js/dom.js";
import { hhmm, percentLabel, rupiah } from "../../ui/js/format.js";
import { connect } from "../../ui/js/sse.js";
import { now, setServerNow } from "../../ui/js/timeclock.js";
import { toast } from "../../ui/js/toast.js";
import { closeDialog, openDialog, setBusy } from "../../ui/js/ui.js";
import { initBungkus } from "./bungkus.js";
import { changeState, groupThousands, parseAmount, quickTiles } from "./cash.js";
import { billJamAt, COPY, fmt } from "./copy.js";
import { banner, billCode, button, catalogueText, chip, icon, isAuthError, placeBadge, put, railBadge, readIsland, setLabel } from "./kit.js";
import { createRehold, sendHold } from "./rehold.js";
import { createBurstGuard, displayCode, inputState, isLookalike, payloadMode, readyToLookUp, SETTLE_MS, typedLength } from "./scanner.js";
import { showSuccess } from "./success.js";

const data = readIsland("kasir-data") || {};
if (data.server_now) setServerNow(data.server_now);
const L = data.labels || {};
const CAT = data.catalogue || {};
const offset = Number(data.utc_offset ?? 420);
const root = document.querySelector("[data-kasir]");
const byId = (id) => document.getElementById(id);
const clock = () => performance.now();

/** The pending list, newest first as pos-core sends it (10.2 S2, core-contract 7.3). */
function billList(list) {
  return Array.isArray(list) ? list.slice() : [];
}

const state = {
  bills: billList(data.bills && data.bills.bills),
  open: null,
  confirming: false,
  unknown: null,
  alerts: Array.isArray(data.alerts && data.alerts.alerts) ? data.alerts.alerts.slice() : [],
  connState: "connecting",
  downSince: 0,
  successFor: null,
};

// ---------------------------------------------------------------- shared helpers
const isPayable = (b) => b && b.status === "pending_payment" && b.payment_status === "unpaid";
const shown = (b) => b.display_code || displayCode(b.bill_code);
const placeOf = (b) => (b.service_mode === "dine_in" && b.table_label ? b.table_label : L.service_mode[b.service_mode]);
const isTable = (b) => b.service_mode === "dine_in" && Boolean(b.table_label);

function online() {
  if (state.connState === "live" || state.connState === "connecting") return true;
  return !state.downSince || Date.now() - state.downSince < 3000;
}

function timeLeft(expiresAt) {
  const left = Number(expiresAt) - now();
  if (!(left > 0)) return { kind: "neutral", text: L.expired, spoken: String(L.expired).toLowerCase(), expired: true };
  const n = Math.ceil(left / 60000);
  return { kind: left <= 5 * 60000 ? "warning" : "neutral", text: fmt(COPY.left, { n }), spoken: fmt(COPY.leftSpoken, { n }), expired: false };
}

// ---------------------------------------------------------------- tabs (D-28)
const tabs = Array.from(root.querySelectorAll('[role="tab"]'));
let bungkus = null;

function selectTab(key, { focusTab = false, focusPanel = true } = {}) {
  for (const t of tabs) {
    const on = t.dataset.tab === key;
    t.setAttribute("aria-selected", on ? "true" : "false");
    t.tabIndex = on ? 0 : -1;
    if (on && focusTab) t.focus();
  }
  for (const p of root.querySelectorAll('[role="tabpanel"]')) p.hidden = p.id !== `ks-panel-${key}`;
  root.dataset.tab = key;
  try {
    history.replaceState(null, "", `/staff/kasir?tab=${key}`);
  } catch (_) {
    // the URL only mirrors the tab
  }
  if (focusPanel) {
    if (key === "tagihan") focusScan();
    else if (bungkus) bungkus.focusSearch();
  }
}

for (const t of tabs) {
  t.addEventListener("click", (ev) => {
    ev.preventDefault();
    selectTab(t.dataset.tab);
  });
  t.addEventListener("keydown", (ev) => {
    const i = tabs.indexOf(t);
    let j = -1;
    if (ev.key === "ArrowRight") j = (i + 1) % tabs.length;
    else if (ev.key === "ArrowLeft") j = (i - 1 + tabs.length) % tabs.length;
    else if (ev.key === "Home") j = 0;
    else if (ev.key === "End") j = tabs.length - 1;
    if (j >= 0) {
      ev.preventDefault();
      selectTab(tabs[j].dataset.tab, { focusTab: true, focusPanel: false });
    }
  });
}

// ---------------------------------------------------------------- scanner input (S2.6)
const scanForm = byId("ks-scan-form");
const codeInput = byId("ks-code");
const scanMsg = root.querySelector("[data-scan-msg]");
const guard = createBurstGuard();
let settleTimer = 0;
let lookupBusy = false;

function focusScan({ select = false } = {}) {
  if (!codeInput || root.dataset.tab !== "tagihan") return;
  focusElement(codeInput);
  if (select) codeInput.select();
}

function showScanMessage(kind, text, actions) {
  clear(scanMsg);
  if (!text) return;
  const iconName = kind === "danger" ? "warning-circle" : kind === "info" ? "info" : "warning";
  const [title, body] = splitFirst(text);
  put(scanMsg, banner(kind, iconName, title, body, actions || null));
}

function splitFirst(text) {
  const i = String(text).indexOf(". ");
  return i < 0 ? [text, null] : [text.slice(0, i + 1), text.slice(i + 2)];
}

codeInput.addEventListener("keydown", (ev) => {
  if (ev.key.length === 1 || ev.key === "Enter") guard.key(clock());
});

codeInput.addEventListener("beforeinput", (ev) => {
  if (ev.inputType !== "insertText" || typeof ev.data !== "string" || ev.data.length !== 1) return;
  if (guard.inBurst() || payloadMode(codeInput.value + ev.data)) return;
  if (isLookalike(ev.data)) {
    ev.preventDefault();
    showScanMessage("warning", COPY.lookalike);
  }
});

codeInput.addEventListener("input", () => {
  clearTimeout(settleTimer);
  if (!payloadMode(codeInput.value) && !guard.inBurst()) {
    const pos = codeInput.selectionStart;
    const upper = codeInput.value.toUpperCase();
    if (upper !== codeInput.value) {
      codeInput.value = upper;
      try {
        codeInput.setSelectionRange(pos, pos);
      } catch (_) {
        // the caret stays where the browser put it
      }
    }
  }
  settleTimer = setTimeout(() => {
    if (readyToLookUp(codeInput.value, { burst: guard.inBurst() })) lookup(codeInput.value);
  }, SETTLE_MS);
});

scanForm.addEventListener("submit", (ev) => {
  ev.preventDefault();
  clearTimeout(settleTimer);
  const value = codeInput.value;
  const st = inputState(value);
  if (st === "empty") return;
  if (st === "partial") {
    showScanMessage("warning", fmt(COPY.tooShort, { n: typedLength(value) }));
    return;
  }
  lookup(value);
});

async function lookup(raw, { background = false } = {}) {
  const query = String(raw || "").trim();
  if (!query || lookupBusy || state.confirming) return null;
  lookupBusy = true;
  const code = query.length <= 10 ? query.toUpperCase() : "";
  const timers = background ? [] : [
    setTimeout(() => showScanMessage("info", fmt(COPY.searching, { code })), 400),
    setTimeout(() => showScanMessage("info", fmt(COPY.searchingLong, { code })), 3000),
    setTimeout(() => showScanMessage("info", COPY.searchingSlow), 10000),
  ];
  const res = await request("GET", `/api/staff/bills/${encodeURIComponent(query)}`, { background, timeoutMs: 30000 });
  for (const t of timers) clearTimeout(t);
  lookupBusy = false;
  if (res.ok) {
    if (!background) {
      codeInput.value = "";
      clear(scanMsg);
    }
    openBill(res.data, { focus: !background });
    return res.data;
  }
  if (!background && !isAuthError(res.error)) showLookupError(res.error, query);
  return null;
}

function showLookupError(error, query) {
  const d = error.details || {};
  if (error.code === "BILL_CODE_INVALID" && d.kind && d.kind !== "unknown") {
    let first;
    let next;
    if (d.kind === "table_qr") {
      const label = d.table_label;
      first = label ? fmt(/^meja/i.test(label) ? COPY.tableQr : COPY.tableQrNamed, { label }) : COPY.tableQrPlain;
      next = COPY.tableQrNext;
    } else if (d.kind === "receipt_qr") {
      first = d.queue_code ? fmt(COPY.receiptQr, { code: d.queue_code }) : COPY.receiptQrPlain;
      next = COPY.receiptQrNext;
    } else {
      first = d.queue_code ? fmt(COPY.orderQr, { code: d.queue_code }) : COPY.orderQrPlain;
      next = COPY.orderQrNext;
    }
    showScanMessage("danger", `${first} ${next}`);
    return;
  }
  if (error.code === "NETWORK_ERROR" || error.code === "TIMEOUT") {
    // a slow server is not a lost connection: name the cause the page saw
    const retry = button({ label: L.retry, data: { action: "retry-lookup" } });
    retry.addEventListener("click", () => lookup(query));
    showScanMessage("danger", error.code === "TIMEOUT" ? COPY.lookupTimeout : COPY.lookupNetwork, retry);
    return;
  }
  showScanMessage("danger", error.message);
}

// A scan that lands in "Uang diterima" (a digits-only field) starts with a letter: move it to the
// scanner input (03 S2.6); and a printable key typed outside any field on this tab starts a scan.
function isTextField(el) {
  return el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || el instanceof HTMLSelectElement;
}

document.addEventListener("keydown", (ev) => {
  if (ev.key === "F2") {
    ev.preventDefault();
    if (root.dataset.tab !== "tagihan") selectTab("tagihan", { focusPanel: false });
    focusScan({ select: true });
    return;
  }
  if (root.dataset.tab !== "tagihan" || document.querySelector("dialog[open]")) return;
  if (ev.key === "Escape") {
    // Escape in the account menu (or any open disclosure) closes that menu only; staff-shell.js
    // returns focus to its summary (03 S1.6, UX-03)
    const target = ev.target instanceof Element ? ev.target : null;
    if (ev.defaultPrevented || (target && target.closest("details")) || document.querySelector("details[open]")) return;
    if (!successSection.hidden) {
      ev.preventDefault();
      nextBill();
    } else if (state.open && !state.confirming) {
      ev.preventDefault();
      closeBill();
      focusScan();
    }
    return;
  }
  if (ev.ctrlKey || ev.metaKey || ev.altKey || ev.key.length !== 1) return;
  const target = ev.target;
  if (target === amountInput && /[A-Za-z]/.test(ev.key)) {
    ev.preventDefault();
    guard.key(clock());
    focusScan();
    codeInput.value = ev.key.toUpperCase();
    codeInput.dispatchEvent(new Event("input", { bubbles: true }));
    return;
  }
  if (!isTextField(target) && target !== codeInput && /[0-9A-Za-z]/.test(ev.key)) {
    guard.key(clock());
    focusScan();
  }
});

// ---------------------------------------------------------------- pending list
const billsList = root.querySelector("[data-bills]");
const billsEmpty = root.querySelector("[data-bills-empty]");
const billsFresh = root.querySelector("[data-bills-fresh]");
const newRows = new Map();

// Mirrors kasir.rs `bill_row`: the visible text is the button's name (WCAG 2.5.3), one space
// between the parts.
function billRow(b) {
  const display = shown(b);
  const place = placeOf(b);
  const left = timeLeft(b.expires_at);
  const btn = h("button", { class: "ks-bill", type: "button", "data-action": "open-bill", "data-order-id": b.order_id, "data-code": b.bill_code },
    h("span", { class: "ks-bill-top" }, h("span", { class: "ks-bill-code" }, display), " ", placeBadge(isTable(b), place)),
    " ",
    h("span", { class: "ks-bill-meta" }, b.nickname ? `${fmt(COPY.nickname, { name: b.nickname })} · ${fmt(COPY.items, { n: b.item_count })}` : fmt(COPY.items, { n: b.item_count })),
    " ",
    h("span", { class: "ks-bill-bottom" }, h("span", { class: "price num" }, rupiah(b.total)), " ", h("span", { "data-expires-at": String(b.expires_at) }, chip(left.kind, "timer", left.text))));
  return h("li", { class: "ks-bill-item" }, btn);
}

const arrived = new Set();

function renderBills() {
  // a re-render (a hold, a deadline change) keeps the keyboard focus on the same row
  const active = document.activeElement;
  const focusedId = active && billsList.contains(active) && active.dataset ? active.dataset.orderId : null;
  clear(billsList);
  for (const b of state.bills) {
    const li = billRow(b);
    if (newRows.has(b.order_id)) {
      li.classList.add("is-new");
      // the entrance motion plays once per bill, not on every re-render
      if (!arrived.has(b.order_id)) {
        arrived.add(b.order_id);
        li.classList.add("is-arriving");
      }
      li.querySelector(".ks-bill-top").append(chip("info", "bell-ringing", L.kitchen.new));
    }
    if (state.open && state.open.bill.order_id === b.order_id) markRow(li, true);
    put(billsList, li);
  }
  if (focusedId) {
    const again = billsList.querySelector(`[data-order-id="${CSS.escape(focusedId)}"]`);
    if (again) again.focus();
  }
  updateCounts();
}

function markRow(li, on) {
  const btn = li.querySelector(".ks-bill");
  if (btn) {
    if (on) btn.setAttribute("aria-current", "true");
    else btn.removeAttribute("aria-current");
  }
}

function markSelected(orderId) {
  for (const li of billsList.children) {
    const btn = li.querySelector(".ks-bill");
    markRow(li, Boolean(btn && btn.dataset.orderId === orderId));
  }
  // one column (staff.css): an open bill takes the list's place until it is closed
  root.querySelector(".ks-tagihan").classList.toggle("has-bill", Boolean(orderId));
}

function updateCounts() {
  const n = state.bills.length;
  billsEmpty.hidden = n > 0;
  for (const el of root.querySelectorAll("[data-bill-total]")) el.textContent = String(n);
  for (const el of root.querySelectorAll("[data-bill-count]")) {
    el.textContent = String(n);
    el.hidden = n === 0;
  }
  for (const navLink of document.querySelectorAll('.ss-nav-link[data-area="kasir"]')) {
    railBadge(navLink, "kasir", n, fmt(COPY.railKasir, { n }));
  }
  for (const navLink of document.querySelectorAll('.ss-nav-link[data-area="antrean"]')) {
    const badge = navLink.querySelector("[data-badge]");
    const queued = badge ? Number(badge.textContent) || 0 : 0;
    railBadge(navLink, "antrean", queued, fmt(COPY.railAntrean, { n: queued }));
  }
}

billsList.addEventListener("click", (ev) => {
  const btn = ev.target instanceof Element ? ev.target.closest('[data-action="open-bill"]') : null;
  if (btn) lookup(btn.dataset.code);
});

// Up and Down move between rows; Home and End jump (03 S2.6 step 7).
billsList.addEventListener("keydown", (ev) => {
  const rows = Array.from(billsList.querySelectorAll(".ks-bill"));
  const i = rows.indexOf(document.activeElement);
  if (i < 0) return;
  let j = -1;
  if (ev.key === "ArrowDown") j = Math.min(rows.length - 1, i + 1);
  else if (ev.key === "ArrowUp") j = Math.max(0, i - 1);
  else if (ev.key === "Home") j = 0;
  else if (ev.key === "End") j = rows.length - 1;
  if (j >= 0) {
    ev.preventDefault();
    rows[j].focus();
  }
});

setInterval(() => {
  for (const el of billsList.querySelectorAll("[data-expires-at]")) {
    const left = timeLeft(el.dataset.expiresAt);
    clear(el);
    put(el, chip(left.kind, "timer", left.text));
  }
  updateOpenTime();
}, 30000);

let newBatch = [];
let newBatchTimer = 0;
function announceNewBill(b) {
  newBatch.push(b);
  clearTimeout(newBatchTimer);
  newBatchTimer = setTimeout(() => {
    const batch = newBatch;
    newBatch = [];
    if (batch.length === 1) announce(fmt(COPY.newBill, { place: placeOf(batch[0]), amount: rupiah(batch[0].total) }));
    else if (batch.length > 1) announce(fmt(COPY.newBills, { n: batch.length }));
  }, 2000);
}

function onBillCreated(b) {
  if (!b || !b.order_id) return;
  if (state.bills.some((x) => x.order_id === b.order_id)) return;
  state.bills.unshift(b);
  newRows.set(b.order_id, setTimeout(() => {
    newRows.delete(b.order_id);
    renderBills();
  }, 30000));
  renderBills();
  announceNewBill(b);
}

function removeBill(orderId) {
  const before = state.bills.length;
  state.bills = state.bills.filter((b) => b.order_id !== orderId);
  if (state.bills.length !== before) renderBills();
}

// ---------------------------------------------------------------- bill panel
const billPanel = root.querySelector("[data-bill-panel]");
const payPanel = root.querySelector("[data-pay]");
const payIdle = root.querySelector("[data-pay-idle]");
const payForm = root.querySelector("[data-pay-form]");
const payTotal = root.querySelector("[data-pay-total]");
const amountInput = byId("ks-amount");
const tilesEl = root.querySelector("[data-tiles]");
const changeEl = root.querySelector("[data-change]");
const confirmBtn = byId("ks-confirm");
const reasonEl = root.querySelector("[data-confirm-reason]");
const successSection = root.querySelector("[data-success]");
const payMsg = h("div", { class: "ks-pay-msg", "data-pay-msg": "" });
confirmBtn.before(payMsg);

const rehold = createRehold({
  hold: (id, opts) => holdBill(id, opts.background),
  isVisible: () => document.visibilityState === "visible",
  isLocked: () => Boolean(byId("pm-lock") && byId("pm-lock").open),
});

async function holdBill(orderId, background) {
  const res = await sendHold(request, orderId, background);
  if (!state.open || state.open.bill.order_id !== orderId) return;
  if (res.ok) {
    state.open.bill.expires_at = res.data.expires_at;
    updateOpenTime();
    return;
  }
  if (res.status === 409 || res.status === 410) refreshOpenBill();
}

function amountTyped() {
  return parseAmount(amountInput.value) !== null;
}

function needsAck(bill) {
  return Array.isArray(bill.items) && bill.items.some((l) => l.available_now === false);
}

function openBill(bill, { focus = true, recreated = null } = {}) {
  closeSuccess();
  const prev = state.open;
  const same = prev && prev.bill.order_id === bill.order_id;
  if (prev && !same && isPayable(prev.bill) && amountTyped()) toast(fmt(COPY.billSwitched, { code: shown(prev.bill) }));
  if (!same) {
    rehold.close();
    amountInput.value = "";
    state.unknown = null;
  }
  state.open = { bill, ack: same ? prev.ack : false, recreated: recreated || (same ? prev.recreated : null) };
  markSelected(bill.order_id);
  renderBillPanel();
  if (isPayable(bill)) {
    if (!same) rehold.open(bill.order_id);
    showPayForm();
    if (focus) {
      focusElement(amountInput);
      announce(fmt(COPY.billOpened, { code: shown(bill), amount: rupiah(bill.total) }));
    }
  } else {
    rehold.close();
    hidePayForm();
    if (focus) focusScan();
  }
}

function closeBill() {
  rehold.close();
  state.open = null;
  state.unknown = null;
  amountInput.value = "";
  clear(billPanel);
  hidePayForm();
  markSelected(null);
}

async function refreshOpenBill() {
  if (!state.open) return;
  const res = await request("GET", `/api/staff/bills/${encodeURIComponent(state.open.bill.bill_code)}`, { background: true });
  if (res.ok && state.open && state.open.bill.order_id === res.data.order_id) openBill(res.data, { focus: false });
}

function linesList(bill) {
  return h("ul", { class: "ks-lines list-plain", role: "list" }, ...bill.items.map((bl) => {
    // BillLine flattens OrderLine: name, qty, option_labels, line_total, note, available_now
    const l = bl;
    return h("li", { class: "ks-line" },
      h("div", { class: "ks-line-top" }, h("span", { class: "ks-line-name" }, `${l.qty}x ${l.name}`), h("span", { class: "price num" }, rupiah(l.line_total))),
      l.option_labels && l.option_labels.length ? h("p", { class: "ks-line-opts" }, l.option_labels.join(", ")) : null,
      l.note ? h("p", { class: "ticket-note" }, h("span", { class: "ticket-note-label" }, L.kitchen.note), ` ${l.note}`) : null,
      bl.available_now === false ? chip("danger", "prohibit", L.sold_out_today) : null);
  }));
}

function totalsBlock(bill) {
  const count = bill.items.reduce((n, bl) => n + bl.qty, 0);
  const row = (label, amount, cls = "") => h("div", { class: `totals-row${cls}` }, h("dt", {}, label), h("dd", {}, rupiah(amount)));
  return h("dl", { class: "totals" },
    row(fmt(COPY.subtotalItems, { n: count }), bill.subtotal),
    bill.tax_bp > 0 ? row(`Pajak (${percentLabel(bill.tax_bp)})`, bill.tax_amount) : null,
    bill.service_bp > 0 ? row(`Biaya layanan (${percentLabel(bill.service_bp)})`, bill.service_amount) : null,
    row(L.total, bill.total, " is-total"));
}

function outcome(kind, text, actions) {
  return h("div", { class: "ks-outcome" }, banner(kind, kind === "danger" ? "warning-circle" : kind === "success" ? "check-circle" : "warning", ...splitFirst(text), actions));
}

function closeButton() {
  const b = button({ label: COPY.closeBill, data: { action: "close-bill" } });
  b.addEventListener("click", () => {
    closeBill();
    focusScan();
  });
  return b;
}

function billHeader(bill) {
  const status = bill.status === "cancelled" && bill.cancel_reason === "expired" ? L.expired : L.status[bill.status];
  const chipKind = isPayable(bill) ? "warning" : bill.payment_status === "paid" ? "success" : "danger";
  const chipIcon = isPayable(bill) ? "timer" : bill.payment_status === "paid" ? "check" : "prohibit";
  const ctx = [isTable(bill) ? L.service_mode.dine_in : L.service_mode.takeaway, bill.nickname ? fmt(COPY.nickname, { name: bill.nickname }) : null, L.channel[bill.channel]].filter(Boolean);
  return h("div", { class: "ks-bill-head" },
    h("div", { class: "ks-bill-id" }, h("h2", { class: "sr-only", id: "ks-bill-title" }, `Tagihan ${shown(bill)}`), billCode(shown(bill), "ks-bill-code-lg"), chip(chipKind, chipIcon, isPayable(bill) ? L.status.pending_payment : status)),
    h("p", { class: "ks-bill-ctx" }, placeBadge(isTable(bill), placeOf(bill)), h("span", {}, ctx.join(" · "))),
    h("p", { class: "ks-bill-time text-caption text-muted", "data-bill-time": "" }, billTimeText(bill)));
}

function billTimeText(bill) {
  const parts = [fmt(COPY.made, { time: hhmm(bill.created_at, offset) })];
  if (isPayable(bill) && bill.expires_at) parts.push(timeLeft(bill.expires_at).text);
  return parts.join(" · ");
}

function updateOpenTime() {
  if (!state.open) return;
  const el = billPanel.querySelector("[data-bill-time]");
  if (el) el.textContent = billTimeText(state.open.bill);
}

function renderBillPanel() {
  clear(billPanel);
  const open = state.open;
  if (!open) return;
  const bill = open.bill;
  const jamAt = billJamAt(bill);
  const vals = {
    kode: shown(bill),
    metode: bill.paid_method ? L.method[bill.paid_method] : "",
    jam: jamAt ? hhmm(jamAt, offset) : "",
    queue_code: bill.queue_code || "",
  };
  put(billPanel, billHeader(bill));
  if (bill.payment_status === "paid" || bill.payment_status === "refunded" || bill.status === "voided") {
    let text = catalogueText(CAT, "ORDER_ALREADY_PAID", vals);
    if (bill.confirmed_by_name && bill.paid_at) {
      text = text.replace(` pukul ${vals.jam}.`, ` pukul ${vals.jam} (dikonfirmasi oleh ${bill.confirmed_by_name}).`);
    }
    const actions = [];
    if (bill.public_token) {
      const a = h("a", { class: "btn btn-secondary", href: `/r/${bill.public_token}`, rel: "noopener" }, h("span", { class: "btn-label" }, L.view_receipt));
      a.target = "_blank";
      actions.push(a);
    }
    actions.push(closeButton());
    put(billPanel, outcome("success", text, h("div", { class: "btn-row" }, ...actions)));
    return;
  }
  if (bill.status === "cancelled" && bill.cancel_reason === "expired") {
    const actions = [];
    if (bill.replaced_by_display_code) {
      put(billPanel, outcome("info", fmt(COPY.replacedInfo, { code: bill.replaced_by_display_code })));
      const go = button({ label: fmt(COPY.openReplacement, { code: bill.replaced_by_display_code }), kind: "primary" });
      go.addEventListener("click", () => lookup(bill.replaced_by_display_code));
      actions.push(go);
    } else if (bill.can_recreate) {
      const re = button({ label: COPY.recreate, kind: "primary", busy: "Membuat ulang…", data: { action: "recreate" } });
      re.addEventListener("click", () => recreate(bill, re));
      actions.push(re);
    }
    actions.push(closeButton());
    put(billPanel, outcome("danger", catalogueText(CAT, "BILL_EXPIRED", vals), h("div", { class: "btn-row" }, ...actions)));
    put(billPanel, linesList(bill), totalsBlock(bill));
    return;
  }
  if (bill.status === "cancelled") {
    put(billPanel, outcome("danger", catalogueText(CAT, "BILL_CANCELLED", vals), closeButton()));
    return;
  }
  // payable
  if (open.recreated) {
    const r = open.recreated;
    put(billPanel, r.price_changed
      ? outcome("warning", fmt(COPY.recreatedChanged, { old: rupiah(r.previous_total), new: rupiah(bill.total) }))
      : outcome("info", fmt(COPY.recreatedSame, { code: shown(bill) })));
  }
  if (needsAck(bill)) {
    const names = bill.items.filter((l) => l.available_now === false).map((l) => l.name);
    const box = h("input", { type: "checkbox", id: "ks-ack", class: "ks-ack-input" });
    box.checked = open.ack;
    box.addEventListener("change", () => {
      open.ack = box.checked;
      updatePay();
    });
    put(billPanel, h("div", { class: "ks-habis" },
      banner("warning", "warning", fmt(COPY.habisItem, { item: names.join(", ") }), null,
        h("label", { class: "ks-ack", for: "ks-ack" }, box, h("span", {}, COPY.habisAck)))));
  }
  put(billPanel, linesList(bill), totalsBlock(bill));
  const cancel = button({ label: COPY.cancelBill, kind: "danger-ghost", data: { action: "cancel-bill" } });
  cancel.addEventListener("click", () => openCancel(bill, cancel));
  put(billPanel, h("div", { class: "ks-bill-foot" }, cancel));
}

// ---------------------------------------------------------------- cash calculator
function renderTiles(el, total, input, after) {
  clear(el);
  for (const t of quickTiles(total)) {
    const b = button({ label: t.exact ? COPY.tileExact : rupiah(t.amount), large: true, data: { amount: String(t.amount) } });
    b.classList.add("ks-tile-btn");
    b.addEventListener("click", () => {
      input.value = groupThousands(t.amount);
      after();
    });
    put(el, b);
  }
}

function markTiles(el, amount) {
  for (const b of el.querySelectorAll("[data-amount]")) {
    b.setAttribute("aria-pressed", Number(b.dataset.amount) === amount ? "true" : "false");
  }
}

function renderChange(el, st) {
  clear(el);
  el.dataset.kind = st.kind;
  if (st.kind === "hold") {
    // the outcome of a confirmation is unknown: no change figure, no "Berikan ke pembeli."
    put(el, h("p", { class: "ks-change-title" }, icon("warning-circle"), COPY.holdChange));
    return;
  }
  if (st.kind === "empty") {
    put(el, h("p", { class: "text-ui-label" }, COPY.change), h("p", { class: "figure-cash" }, COPY.changeNone));
    return;
  }
  if (st.kind === "short") {
    put(el, h("p", { class: "ks-change-title" }, icon("warning-circle"), fmt(COPY.changeShortTitle, { amount: rupiah(st.short) })), h("p", {}, COPY.changeShort));
    return;
  }
  put(el, 
    h("p", { class: "text-ui-label" }, COPY.change),
    h("p", { class: "figure-cash" }, rupiah(st.change)),
    h("p", { class: "ks-change-note" }, icon("check-circle"), st.kind === "exact" ? COPY.changeExact : COPY.changeGive),
    st.caution ? chip("warning", "warning", fmt(COPY.changeCaution, { amount: rupiah(st.change) })) : null,
  );
}

let changeSpeech = 0;
function speakChange(st) {
  clearTimeout(changeSpeech);
  changeSpeech = setTimeout(() => {
    if (st.kind === "short") announce(`${fmt(COPY.changeShortTitle, { amount: rupiah(st.short) })}. ${COPY.changeShort}`);
    else if (st.kind === "exact") announce(COPY.changeExact);
    else if (st.kind === "enough") announce(`${COPY.change} ${rupiah(st.change)}.`);
  }, 500);
}

/** Keeps digits and shows thousand dots while typing (the caret goes to the end). */
function formatMoneyField(input) {
  const amount = parseAmount(input.value);
  const text = amount === null ? "" : groupThousands(amount);
  if (input.value !== text) input.value = text;
  return amount;
}

function showPayForm() {
  const bill = state.open.bill;
  payIdle.hidden = true;
  payForm.hidden = false;
  payTotal.textContent = rupiah(bill.total);
  renderTiles(tilesEl, bill.total, amountInput, updatePay);
  updatePay();
}

function hidePayForm() {
  payForm.hidden = true;
  payIdle.hidden = false;
  clear(payMsg);
}

function confirmReason(st, bill) {
  if (!online()) return COPY.confirmOffline;
  if (state.unknown) return "";
  if (needsAck(bill) && !state.open.ack) return COPY.confirmAck;
  if (st.kind === "empty") return COPY.confirmEnterAmount;
  if (st.kind === "short") return fmt(COPY.confirmShort, { amount: rupiah(st.short) });
  return "";
}

function updatePay() {
  if (!state.open || !isPayable(state.open.bill)) return;
  const bill = state.open.bill;
  const amount = parseAmount(amountInput.value);
  const unknown = Boolean(state.unknown);
  const st = changeState(amount, bill.total);
  // UX-01: while the outcome is unknown the panel never says "Berikan ke pembeli." and the
  // button only asks for the status again (same key, same body)
  renderChange(changeEl, unknown ? { kind: "hold" } : st);
  if (!unknown) speakChange(st);
  markTiles(tilesEl, amount);
  for (const tile of tilesEl.querySelectorAll("button")) tile.disabled = unknown;
  const reason = confirmReason(st, bill);
  confirmBtn.disabled = Boolean(reason) || state.confirming;
  const note = reason || (unknown ? COPY.confirmUnknownReason : "");
  reasonEl.textContent = note;
  reasonEl.hidden = !note;
  setLabel(confirmBtn, unknown ? COPY.checkPayment : fmt(COPY.confirmLabel, { amount: rupiah(bill.total) }));
  amountInput.disabled = unknown;
}

amountInput.addEventListener("input", () => {
  formatMoneyField(amountInput);
  clear(payMsg);
  updatePay();
});

payForm.addEventListener("submit", (ev) => {
  ev.preventDefault();
  confirmCash({ resend: Boolean(state.unknown) });
});

async function confirmCash({ resend = false } = {}) {
  const open = state.open;
  if (!open || !isPayable(open.bill) || state.confirming) return;
  if (!resend && guard.activationBlocked(clock())) return;
  const bill = open.bill;
  const amount = resend && open.sent ? open.sent.amount_received : parseAmount(amountInput.value);
  const st = changeState(amount, bill.total);
  const reason = resend ? "" : confirmReason(st, bill);
  if (reason) {
    announce(reason, { assertive: true });
    return;
  }
  const intent = `confirm-cash:${bill.order_id}`;
  const body = resend && open.sent ? open.sent : { amount_received: amount, expected_total: bill.total, ack_unavailable_items: Boolean(open.ack) };
  open.sent = body;
  state.confirming = true;
  confirmBtn.disabled = true;
  const busy = setTimeout(() => setBusy(confirmBtn, true), 300);
  const res = await request("POST", `/api/staff/bills/${encodeURIComponent(bill.order_id)}/confirm-cash`, { body, idempotencyKey: IntentKeys.get(intent) });
  clearTimeout(busy);
  setBusy(confirmBtn, false);
  state.confirming = false;
  if (res.ok) {
    IntentKeys.done(intent);
    state.unknown = null;
    cashSuccess(bill, res.data);
    return;
  }
  handleConfirmError(res, bill, intent);
}

function handleConfirmError(res, bill, intent) {
  const e = res.error;
  clear(payMsg);
  if (isAuthError(e)) {
    updatePay();
    return;
  }
  if (e.code === "NETWORK_ERROR" || e.code === "TIMEOUT" || e.code === "IDEMPOTENCY_IN_PROGRESS") {
    // the warning sits next to the button, which now reads "Cek Status Pembayaran"
    state.unknown = true;
    put(payMsg, banner("danger", "warning-circle", ...splitFirst(COPY.confirmUnknown)));
    updatePay();
    announce(COPY.confirmUnknown, { assertive: true });
    return;
  }
  state.unknown = null;
  if (res.status >= 500) {
    const retry = button({ label: L.retry, data: { action: "retry-cash" } });
    retry.addEventListener("click", () => confirmCash({ resend: true }));
    put(payMsg, banner("danger", "warning-circle", ...splitFirst(COPY.confirmServer), retry));
    updatePay();
    return;
  }
  if (e.code === "IDEMPOTENCY_KEY_REUSED") IntentKeys.clear(intent);
  if (e.code === "ORDER_ALREADY_PAID") {
    removeBill(bill.order_id);
    rehold.close();
    hidePayForm();
    clear(billPanel);
    put(billPanel, billHeader({ ...bill, status: "queued", payment_status: "paid" }), outcome("success", e.message, closeButton()));
    return;
  }
  if (e.code === "BILL_EXPIRED" || e.code === "BILL_CANCELLED" || e.code === "TOTAL_CHANGED" || e.code === "UNAVAILABLE_ITEMS_NOT_ACKNOWLEDGED") {
    put(payMsg, banner("danger", "warning-circle", ...splitFirst(e.message)));
    refreshOpenBill();
    return;
  }
  put(payMsg, banner("danger", "warning-circle", ...splitFirst(e.message)));
  updatePay();
}

function cashSuccess(bill, cash) {
  rehold.close();
  removeBill(bill.order_id);
  state.successFor = bill.order_id;
  state.open = null;
  amountInput.value = "";
  clear(billPanel);
  hidePayForm();
  markSelected(null);
  root.querySelector(".ks-tagihan").classList.add("is-success");
  showSuccess(successSection, {
    mode: "bill",
    orderId: cash.order_id,
    queueCode: cash.queue_code,
    total: cash.total,
    received: cash.amount_received,
    change: cash.change_due,
    place: placeOf(bill),
    nickname: bill.nickname,
    demo: Boolean(data.demo),
    labels: L,
    offset,
    onNext: nextBill,
    receipt: {
      outlet: data.outlet_name,
      method: L.method.cash,
      lines: bill.items,
      totals: receiptTotals(bill),
    },
  });
}

function receiptTotals(bill) {
  const rows = [["Subtotal", bill.subtotal]];
  if (bill.tax_bp > 0) rows.push([`Pajak (${percentLabel(bill.tax_bp)})`, bill.tax_amount]);
  if (bill.service_bp > 0) rows.push([`Biaya layanan (${percentLabel(bill.service_bp)})`, bill.service_amount]);
  rows.push([L.total, bill.total]);
  return rows;
}

function closeSuccess() {
  if (successSection.hidden) return;
  successSection.hidden = true;
  clear(successSection);
  root.querySelector(".ks-tagihan").classList.remove("is-success");
  state.successFor = null;
}

function nextBill() {
  closeSuccess();
  focusScan();
}

// ---------------------------------------------------------------- recreate (C-12) and cancel
async function recreate(bill, btn) {
  const intent = `recreate:${bill.order_id}`;
  setBusy(btn, true);
  const res = await request("POST", `/api/staff/bills/${encodeURIComponent(bill.order_id)}/recreate`, { idempotencyKey: IntentKeys.get(intent) });
  setBusy(btn, false);
  if (res.ok) {
    IntentKeys.done(intent);
    removeBill(bill.order_id);
    openBill(res.data.bill, { recreated: { previous_total: res.data.previous_total, price_changed: res.data.price_changed } });
    return;
  }
  if (isAuthError(res.error)) return;
  billPanel.prepend(outcome("danger", res.error.message));
}

let cancelTarget = null;
function openCancel(bill, opener) {
  cancelTarget = bill;
  const dlg = byId("ks-cancel");
  const title = byId("ks-cancel-title");
  if (title) title.textContent = fmt(COPY.cancelTitle, { code: shown(bill) });
  byId("ks-cancel-reason").value = "";
  byId("ks-cancel-error").hidden = true;
  openDialog("ks-cancel", opener);
  const back = dlg.querySelector("[data-dialog-close]:not(.btn-icon)");
  if (back) back.focus();
}

byId("ks-cancel-confirm").addEventListener("click", async (ev) => {
  const bill = cancelTarget;
  if (!bill) return;
  const btn = ev.currentTarget;
  const reason = byId("ks-cancel-reason").value.trim();
  const intent = `cancel-bill:${bill.order_id}`;
  setBusy(btn, true);
  const res = await request("POST", `/api/staff/bills/${encodeURIComponent(bill.order_id)}/cancel`, {
    body: { reason: reason || null },
    idempotencyKey: IntentKeys.get(intent),
  });
  setBusy(btn, false);
  if (res.ok) {
    IntentKeys.done(intent);
    closeDialog("ks-cancel");
    removeBill(bill.order_id);
    if (state.open && state.open.bill.order_id === bill.order_id) closeBill();
    toast(fmt(COPY.cancelled, { code: shown(bill) }));
    focusScan();
    return;
  }
  if (isAuthError(res.error)) return;
  if (res.error.code === "IDEMPOTENCY_KEY_REUSED") IntentKeys.clear(intent);
  const err = byId("ks-cancel-error");
  err.textContent = res.error.message;
  err.hidden = false;
});

// ---------------------------------------------------------------- alerts (refund needed)
const alertsRegion = byId("ks-alerts");
const alertList = alertsRegion.querySelector("[data-alert-list]");

function alertText(a) {
  const code = a.bill_display_code || a.queue_code;
  const target = code ? fmt(COPY.alertTarget, { code }) : COPY.alertTargetPlain;
  return fmt(a.kind === "double_payment" ? COPY.alertDouble : COPY.alertLate, { amount: rupiah(a.amount), target });
}

function renderAlerts() {
  clear(alertList);
  // one banner whatever the count, with one "Lihat Detail"; the dialog lists every payment
  const n = state.alerts.length;
  if (n) {
    const more = button({ label: COPY.alertDetail, data: { "dialog-open": "ks-alerts-dialog" } });
    put(alertList, banner("warning", "warning-circle", n === 1 ? alertText(state.alerts[0]) : fmt(COPY.alertsMany, { n }), null, more));
  }
  alertsRegion.hidden = n === 0;
  const details = document.querySelector("[data-alert-details]");
  if (details) {
    clear(details);
    for (const a of state.alerts) {
      put(details, h("li", { class: "ks-alert-detail" },
        h("p", { class: "text-ui-label" }, a.kind === "double_payment" ? COPY.alertKindDouble : COPY.alertKindLate),
        h("p", {}, alertText(a)),
        h("p", { class: "text-caption text-muted" }, [fmt(COPY.alertAt, { time: hhmm(a.at, offset) }), a.payment_ref ? fmt(COPY.alertRef, { ref: a.payment_ref }) : null].filter(Boolean).join(" · "))));
    }
  }
}

function onAlert(a) {
  if (!a || state.alerts.some((x) => x.payment_id === a.payment_id)) return;
  state.alerts.unshift(a);
  renderAlerts();
  announce(alertText(a), { assertive: true });
}

function onRefunded(d) {
  const before = state.alerts.length;
  state.alerts = state.alerts.filter((a) => a.payment_id !== d.payment_id);
  if (state.alerts.length !== before) renderAlerts();
}

// An alert created or refunded while the stream was down never arrives as an event: every bills
// snapshot (reconnect, resync, visible again, online again, polling) reads the alerts too.
let alertsFetch = null;
function refreshAlerts() {
  if (alertsFetch) return;
  alertsFetch = request("GET", "/api/staff/alerts", { background: true })
    .then((res) => {
      if (!res.ok || !Array.isArray(res.data.alerts)) return;
      const before = state.alerts.map((a) => a.payment_id).join(",");
      const fresh = res.data.alerts.filter((a) => !state.alerts.some((x) => x.payment_id === a.payment_id));
      state.alerts = res.data.alerts.slice();
      if (state.alerts.map((a) => a.payment_id).join(",") !== before) renderAlerts();
      if (fresh.length === 1) announce(alertText(fresh[0]), { assertive: true });
      else if (fresh.length > 1) announce(fmt(COPY.alertsMany, { n: fresh.length }), { assertive: true });
    })
    .finally(() => {
      alertsFetch = null;
    });
}

// ---------------------------------------------------------------- stream events
function eventTime(d) {
  return hhmm(Number(d.at) || now(), offset);
}

// pos-core sends a bill's close as its own `cash_bill.closed` next to the `order.paid` or
// `payment.changed` of the same domain event, and a QRIS order that moved to cash as
// `cash_bill.created` (6.4); sse.js delivers every message of one event (R2-01 fixed in pos-ui).
function onBillClosed(d) {
  if (!d || !d.order_id) return;
  removeBill(d.order_id);
  const open = state.open;
  if (!open || open.bill.order_id !== d.order_id || state.successFor === d.order_id || state.confirming) return;
  if (state.unknown && d.reason === "paid") {
    // the lost confirmation went through: the replay of the same request shows its change
    confirmCash({ resend: true });
    return;
  }
  const vals = { code: shown(open.bill), time: eventTime(d), name: d.by_name || "", queue: d.queue_code || "" };
  let text = null;
  let kind = "danger";
  if (d.reason === "paid") {
    kind = "success";
    // pos-core names the cashier and the bill code only for a cash confirmation
    const byCash = Boolean(d.bill_code || d.by_name);
    if (byCash && d.by_name && d.queue_code) text = fmt(COPY.paidElsewhere, vals);
    else {
      text = fmt(byCash ? COPY.paidElsewhereCash : COPY.paidByQris, vals);
      if (d.queue_code) text += ` Nomor antreannya ${d.queue_code}.`;
    }
  } else if (d.reason === "cancelled") {
    text = d.by_name ? fmt(COPY.cancelledByStaff, vals) : fmt(COPY.cancelledByBuyer, vals);
  } else if (d.reason === "switched") {
    text = fmt(COPY.switchedToQris, vals);
  } else {
    refreshOpenBill();
    return;
  }
  rehold.close();
  hidePayForm();
  clear(billPanel);
  // the header shows the bill as it is now, not "Menunggu Bayar" above "baru saja dilunasi"; a
  // bill switched to QRIS is not cancelled: it keeps its status and loses its cash countdown
  const closedAs = d.reason === "paid" ? { status: "queued", payment_status: "paid", queue_code: d.queue_code || open.bill.queue_code }
    : d.reason === "switched" ? { payment_status: "pending" }
      : { status: "cancelled", payment_status: "unpaid" };
  const bill = { ...open.bill, ...closedAs };
  put(billPanel, billHeader(bill), outcome(kind, text, closeButton()));
  state.open = { ...open, bill };
  announce(text, { assertive: true });
}

/** A new expiry of a listed or open bill (its list change comes as `cash_bill.*`). */
function onPaymentChanged(d) {
  if (bungkus) bungkus.onPaymentChanged(d);
  if (!d || !d.order_id) return;
  const row = state.bills.find((b) => b.order_id === d.order_id);
  if (row && d.expires_at) {
    row.expires_at = d.expires_at;
    renderBills();
  }
  if (state.open && state.open.bill.order_id === d.order_id && d.expires_at) {
    state.open.bill.expires_at = d.expires_at;
    updateOpenTime();
  }
}

function onAvailability(d) {
  if (!state.open || !d || !d.item_id) return;
  if (state.open.bill.items.some((bl) => bl.item_id === d.item_id)) refreshOpenBill();
}

async function onSettings(d) {
  const keys = (d && d.keys) || [];
  if (keys.some((k) => /ordering_paused|is_open|accepting/.test(k))) {
    const res = await request("GET", "/api/staff/summary", { background: true });
    const chipEl = document.querySelector('[data-chip="qr-closed"]');
    if (res.ok && chipEl) chipEl.hidden = Boolean(res.data.accepting_orders);
  }
  if (bungkus && keys.some((k) => /tax|service|qris|nickname/.test(k))) bungkus.refreshMenu({ ratesChanged: true });
}

function applyBills(snap) {
  if (!snap || !Array.isArray(snap.bills)) return;
  state.bills = billList(snap.bills);
  renderBills();
  refreshAlerts();
  if (state.open && isPayable(state.open.bill) && !snap.bills.some((b) => b.order_id === state.open.bill.order_id)) refreshOpenBill();
}

function onConnState(st) {
  state.connState = st;
  if (st === "live" || st === "connecting") state.downSince = 0;
  else if (!state.downSince) state.downSince = Date.now();
  billsFresh.hidden = st === "live" || st === "connecting";
  if (!billsFresh.hidden && conn) billsFresh.textContent = fmt(COPY.fresh, { time: hhmm(conn.lastUpdate() || now(), offset) });
  updatePay();
  if (bungkus) bungkus.onConnection();
  setTimeout(() => {
    updatePay();
    if (bungkus) bungkus.onConnection();
  }, 3100);
}

let conn = null;
function startStream() {
  conn = connect({
    url: "/api/staff/events",
    snapshotUrl: "/api/staff/bills",
    initial: data.bills || null,
    utcOffsetMinutes: offset,
    onSnapshot: applyBills,
    onState: onConnState,
    events: {
      "cash_bill.created": onBillCreated,
      "cash_bill.closed": onBillClosed,
      "payment.changed": onPaymentChanged,
      "menu.availability_changed": (d) => {
        onAvailability(d);
        if (bungkus) bungkus.onAvailability(d);
      },
      "menu.changed": () => bungkus && bungkus.refreshMenu(),
      "settings.changed": onSettings,
      "alert.created": onAlert,
      "payment.refunded": onRefunded,
      "order.paid": (d) => bungkus && bungkus.onOrderPaid(d),
      "order.payment_expired": (d) => bungkus && bungkus.onPaymentExpired(d),
      "order.cancelled": (d) => bungkus && bungkus.onOrderCancelled(d),
      "business_day.changed": () => conn && conn.refresh(),
    },
  });
}

// A session.ended("locked") closes the stream; after a good PIN it starts again.
document.addEventListener("pm:unlocked", () => {
  if (conn && conn.state() === "closed") startStream();
  if (state.open && isPayable(state.open.bill)) holdBill(state.open.bill.order_id, false);
});

// ---------------------------------------------------------------- camera scanning (BarcodeDetector)
const cameraBtn = byId("ks-camera");
const cameraHint = root.querySelector("[data-camera-hint]");
cameraBtn.hidden = true;
let cameraStream = null;
let cameraTimer = 0;

async function cameraSupported() {
  if (!window.isSecureContext || !("BarcodeDetector" in window) || !navigator.mediaDevices) return false;
  try {
    const formats = await window.BarcodeDetector.getSupportedFormats();
    return Array.isArray(formats) && formats.includes("qr_code");
  } catch (_) {
    return false;
  }
}

cameraSupported().then((ok) => {
  cameraBtn.hidden = !ok;
  cameraHint.hidden = ok;
});

function stopCamera() {
  clearInterval(cameraTimer);
  if (cameraStream) for (const tr of cameraStream.getTracks()) tr.stop();
  cameraStream = null;
}

cameraBtn.addEventListener("click", async () => {
  const err = byId("ks-camera-error");
  err.hidden = true;
  openDialog("ks-camera-dialog", cameraBtn);
  try {
    cameraStream = await navigator.mediaDevices.getUserMedia({ video: { facingMode: "environment" } });
    const video = byId("ks-camera-video");
    video.srcObject = cameraStream;
    await video.play();
    const detector = new window.BarcodeDetector({ formats: ["qr_code"] });
    cameraTimer = setInterval(async () => {
      try {
        const found = await detector.detect(video);
        if (found && found[0] && found[0].rawValue) {
          stopCamera();
          closeDialog("ks-camera-dialog");
          codeInput.value = found[0].rawValue;
          lookup(found[0].rawValue);
        }
      } catch (_) {
        // a frame that cannot be read is skipped
      }
    }, 250);
  } catch (e) {
    err.textContent = e && e.name === "NotFoundError" ? COPY.cameraMissing : COPY.cameraDenied;
    err.hidden = false;
  }
});
byId("ks-camera-dialog").addEventListener("close", stopCamera);

// ---------------------------------------------------------------- logout guard (03 S1.5)
document.addEventListener("pm:before-logout", (ev) => {
  const billOpen = state.open && isPayable(state.open.bill) && amountTyped();
  const cart = bungkus ? bungkus.cartCount() : 0;
  if (!billOpen && cart === 0) return;
  ev.preventDefault();
  const text = byId("ks-logout-guard").querySelector("[data-guard-text]");
  text.textContent = billOpen ? fmt(COPY.guardBill, { code: shown(state.open.bill) }) : fmt(COPY.guardCart, { n: cart });
  openDialog("ks-logout-guard");
  const stay = byId("ks-guard-stay");
  if (stay) stay.focus();
});
byId("ks-guard-leave").addEventListener("click", () => {
  const form = document.querySelector("form[data-logout-form]");
  closeDialog("ks-logout-guard");
  if (form) form.submit();
});

// ---------------------------------------------------------------- shortcuts dialog lines
const shortcutList = document.querySelector("[data-shortcuts-list]");
if (shortcutList) {
  const line = (key, text) => h("li", {}, h("kbd", {}, key), ` ${text}`);
  put(shortcutList, line("F2", COPY.shortcutF2), line("Esc", COPY.shortcutEsc), line("/", COPY.shortcutSlash));
}

// ---------------------------------------------------------------- start
renderBills();
renderAlerts();
bungkus = initBungkus({
  data,
  labels: L,
  catalogue: CAT,
  offset,
  online,
  guard,
  clock,
  panel: byId("ks-panel-bungkus"),
  successSection: root.querySelector("[data-success-bungkus]"),
  renderTiles,
  markTiles,
  renderChange,
  formatMoneyField,
  connState: () => state.connState,
});
startStream();
if (root.dataset.tab === "bungkus") bungkus.focusSearch();
else focusScan();
