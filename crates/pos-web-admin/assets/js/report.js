// S7 Laporan Harian (BUILD_SPEC 10.2 S7, 03 S7): the hourly column chart drawn as SVG with
// dom.js from the data island (the table twin is server-rendered and stays one toggle away),
// keyboard reading of the bars (Left, Right, Home, End; Escape hides the tooltip), the void
// dialog (POST /api/admin/orders/{id}/void with one idempotency key per order, C-22 under the
// owner PIN when it is missing), and, while today is shown, live updates from the staff stream
// (debounced 2 s refetch of the daily report): every figure, breakdown and list of the report
// is rebuilt; "Pesanan hari ini" and "Perlu Pengembalian Uang" keep their "Data per" time and
// say when a change has not reached them yet. The date form opens a day only on its button.

import { IntentKeys, request } from "../../ui/js/api.js";
import { clear, h, qs, qsa, svg } from "../../ui/js/dom.js";
import { hhmm, percentLabel, rupiah } from "../../ui/js/format.js";
import { connect } from "../../ui/js/sse.js";
import { now } from "../../ui/js/timeclock.js";
import { openDialog, setBusy } from "../../ui/js/ui.js";
import { cashVoidGap, chartModel, durationText, fill, hour2, ordersStale, voidErrorPlace } from "./admin-lib.js";
import { initPage } from "./admin-page.js";

function island() {
  try {
    const el = document.getElementById("pm-admin");
    return el ? JSON.parse(el.textContent || "{}") : {};
  } catch (_) {
    return {};
  }
}

const data = island();
const T = data.copy || {};
const page = qs('[data-page="report"]');

for (const el of qsa("[data-js-hide]")) el.hidden = true;

// ---------------------------------------------------------------- chart
let hours = Array.isArray(data.hours) ? data.hours : [];
let active = -1;

function barName(b) {
  return fill(T.bar_name, { h: hour2(b.hour), n: b.orders, amount: rupiah(b.amount) });
}

function drawChart() {
  const host = qs("[data-chart]");
  if (!host || hours.length === 0) return;
  const width = Math.max(280, Math.floor(host.clientWidth || 640));
  const height = 220;
  const m = chartModel(hours, { width, height, padTop: 30 });
  const root = svg("svg", { viewBox: `0 0 ${width} ${height}`, width: String(width), height: String(height), class: "adm-chart-svg", "aria-hidden": "true", focusable: "false" });
  for (const g of m.grid) {
    root.append(svg("line", { class: "grid", x1: String(m.padLeft), x2: String(width - 8), y1: String(g.y), y2: String(g.y) }));
    root.append(svg("text", { class: "tick", x: String(m.padLeft - 6), y: String(g.y), "text-anchor": "end", "dominant-baseline": "middle" }, String(g.value)));
  }
  m.bars.forEach((b, i) => {
    const cls = i === active ? "bar is-active" : "bar";
    root.append(svg("rect", { class: cls, x: String(b.x), y: String(b.y), width: String(b.w), height: String(Math.max(0, b.h)), rx: "4" }));
    if (i % m.labelEvery === 0) {
      root.append(svg("text", { class: "tick", x: String(b.cx), y: String(height - 8), "text-anchor": "middle" }, hour2(b.hour)));
    }
  });
  root.append(svg("line", { class: "axis", x1: String(m.padLeft), x2: String(width - 8), y1: String(m.baseline), y2: String(m.baseline) }));
  root.append(svg("text", { class: "axis-title", x: "2", y: "10" }, T.axis_orders || ""));
  root.append(svg("text", { class: "axis-title", x: "2", y: String(height - 8) }, T.axis_hour || ""));
  if (m.peak >= 0) {
    const p = m.bars[m.peak];
    root.append(svg("text", { class: "peak", x: String(p.cx), y: String(Math.max(12, p.y - 6)), "text-anchor": "middle" }, String(p.orders)));
  }
  clear(host);
  host.append(root);
  host.setAttribute("tabindex", "0");
  host.setAttribute("role", "group");
  host.setAttribute("aria-label", T.chart_label || "");
}

function showTip(i) {
  const tip = qs("[data-chart-tip]");
  if (!tip) return;
  if (i < 0 || i >= hours.length) {
    tip.hidden = true;
    return;
  }
  const b = hours[i];
  tip.textContent = fill(T.bar_tip, { n: b.orders, amount: rupiah(b.amount), h: hour2(b.hour) });
  tip.hidden = false;
}

function setActive(i) {
  active = Math.max(-1, Math.min(hours.length - 1, i));
  drawChart();
  showTip(active);
  const host = qs("[data-chart]");
  if (host && active >= 0) host.setAttribute("aria-label", `${T.chart_label} ${barName(hours[active])}`);
}

function initChart() {
  const host = qs("[data-chart]");
  if (!host) return;
  drawChart();
  host.addEventListener("keydown", (ev) => {
    if (ev.key === "ArrowRight") setActive(active < 0 ? 0 : active + 1);
    else if (ev.key === "ArrowLeft") setActive(active < 0 ? hours.length - 1 : active - 1);
    else if (ev.key === "Home") setActive(0);
    else if (ev.key === "End") setActive(hours.length - 1);
    else if (ev.key === "Escape") {
      active = -1;
      drawChart();
      showTip(-1);
    } else return;
    ev.preventDefault();
  });
  host.addEventListener("pointermove", (ev) => {
    const rect = host.getBoundingClientRect();
    const m = chartModel(hours, { width: Math.max(280, Math.floor(host.clientWidth || 640)), height: 220, padTop: 30 });
    const x = ev.clientX - rect.left;
    const idx = m.bars.findIndex((b) => x >= b.cx - (m.plotW / hours.length) / 2 && x < b.cx + (m.plotW / hours.length) / 2);
    if (idx !== active) setActive(idx);
  });
  host.addEventListener("pointerleave", () => {
    active = -1;
    drawChart();
    showTip(-1);
  });
  if ("ResizeObserver" in window) new ResizeObserver(() => drawChart()).observe(host);
  const twin = qs("[data-chart-twin]");
  if (twin) {
    const summary = qs("summary", twin);
    const sync = () => {
      if (summary) summary.textContent = twin.open ? T.hide_table : T.show_table;
    };
    twin.open = false;
    sync();
    twin.addEventListener("toggle", sync);
  }
}

// ---------------------------------------------------------------- void dialog
/** A message under one field of the dialog, tied with aria-describedby and aria-invalid. */
function fieldError(input, message) {
  const wrap = input.closest(".field") || input.parentElement;
  if (!wrap) return;
  let p = qs("[data-js-error]", wrap);
  if (!p) {
    p = h("p", { class: "field-error", id: `${input.id}-js-error`, "data-js-error": "", role: "alert" });
    wrap.append(p);
  }
  p.textContent = message;
  input.setAttribute("aria-invalid", "true");
  const ids = new Set((input.getAttribute("aria-describedby") || "").split(" ").filter(Boolean));
  ids.add(p.id);
  input.setAttribute("aria-describedby", [...ids].join(" "));
}

function clearFieldError(input) {
  if (!input) return;
  const wrap = input.closest(".field") || input.parentElement;
  const p = wrap ? qs("[data-js-error]", wrap) : null;
  if (p) p.remove();
  input.removeAttribute("aria-invalid");
  const ids = (input.getAttribute("aria-describedby") || "").split(" ").filter((id) => id && id !== `${input.id}-js-error`);
  if (ids.length) input.setAttribute("aria-describedby", ids.join(" "));
  else input.removeAttribute("aria-describedby");
}

/** The owner select of a manager's dialog (several owners), or null. */
function approverSelect(form) {
  const el = qs('select[name="approver_staff_id"]', form);
  return el instanceof HTMLSelectElement ? el : null;
}

function initVoid() {
  const dialog = qs("#void-dialog");
  const form = dialog ? qs("[data-void-form]", dialog) : null;
  for (const link of qsa("[data-void-open]")) {
    link.addEventListener("click", (ev) => {
      if (!dialog || !form) return;
      const row = link.closest("[data-order-id]");
      if (!row) return;
      ev.preventDefault();
      const order = qs("[data-void-order]", form);
      if (order) order.value = row.dataset.orderId;
      // the dialog's title names the order; the line under it its total and method
      const heading = qs("#void-dialog-title");
      if (heading) heading.textContent = link.getAttribute("aria-label") || "";
      const title = qs("[data-void-title]", form);
      if (title) title.textContent = fill(T.void_total, { total: rupiah(Number(row.dataset.total) || 0), method: row.dataset.methodLabel || "" });
      clearFieldError(qs('input[name="step_up_pin"]', form));
      clearFieldError(approverSelect(form));
      clearFieldError(qs('textarea[name="reason"]', form));
      const dash = qs("[data-refund-dashboard]", form);
      const cash = row.dataset.method === "cash";
      if (dash) {
        dash.hidden = cash;
        const radio = qs("input", dash);
        if (radio && cash) radio.checked = false;
      }
      const cashRadio = qs('input[name="refund"][value="cash_returned"]', form);
      if (cashRadio && cash) cashRadio.checked = true;
      const err = qs("[data-void-error]", form);
      if (err) err.hidden = true;
      openDialog("void-dialog", link);
      const reason = qs('textarea[name="reason"]', form);
      if (reason) reason.focus();
    });
  }
  if (!form) return;
  const select = approverSelect(form);
  if (select) select.addEventListener("change", () => clearFieldError(select));
  form.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    const v = (name) => {
      const el = form.elements.namedItem(name);
      if (!el) return "";
      if (el instanceof RadioNodeList) return el.value;
      return "value" in el ? String(el.value) : "";
    };
    const pin = qs('input[name="step_up_pin"]', form);
    const reason = qs('textarea[name="reason"]', form);
    // the owner select is required when several owners can approve (10.2 S7): an empty choice
    // is named here, with the PIN when that is empty too, so both show at once; pos-core answers
    // a request without the choice with the same sentence (422 on approver_staff_id)
    if (select && !select.value) {
      fieldError(select, T.approver_needed);
      if (pin && !pin.value) fieldError(pin, T.pin_needed);
      select.focus();
      return;
    }
    const orderId = v("order_id");
    const body = {
      reason: v("reason").trim() || null,
      approver_staff_id: v("approver_staff_id") || null,
      step_up_pin: v("step_up_pin") || null,
      refund: v("refund") || null,
    };
    const btn = qs('button[type="submit"]', form);
    setBusy(btn, true);
    const intent = `void:${orderId}`;
    const res = await request("POST", `/api/admin/orders/${orderId}/void`, { body, idempotencyKey: IntentKeys.get(intent) });
    setBusy(btn, false);
    if (res.ok) {
      IntentKeys.done(intent);
      const date = page ? page.dataset.date : "";
      location.assign(`/staff/laporan?tanggal=${encodeURIComponent(date)}&ok=order-voided#pesanan`);
      return;
    }
    if (res.error.code === "IDEMPOTENCY_KEY_REUSED") IntentKeys.clear(intent);
    const err = qs("[data-void-error]", form);
    // each answer goes under the field it is about (C-22 and the PIN errors under the PIN; an
    // owner deactivated meanwhile under the owner select, never called a wrong PIN); a single
    // owner shown as text, or any other answer, uses the dialog's alert line
    const where = voidErrorPlace(res.error, T.approver_gone);
    const target = { approver: select, pin, reason }[where.place] || null;
    for (const el of [select, pin, reason]) {
      if (el !== target) clearFieldError(el);
    }
    if (target) {
      if (err) err.hidden = true;
      fieldError(target, where.message);
      target.focus();
    } else if (err) {
      err.textContent = where.message;
      err.hidden = false;
    }
  });
}

// ---------------------------------------------------------------- live today
function kpi(name, text) {
  const el = qs(`[data-kpi="${name}"]`);
  if (el) el.textContent = text;
  return el;
}

function breakdown(list, key) {
  return (Array.isArray(list) ? list : []).find((b) => b.key === key) || { orders: 0, amount: 0 };
}

function show(el, visible) {
  if (el) el.hidden = !visible;
}

/** "Menu terlaris": the same rows the server renders (rank, name, portions, amount, bar). */
function rankItem(rank, t, max) {
  const w = Math.max(4, Math.floor((Number(t.qty) * 1000) / max));
  return h("li", { class: "adm-rank" },
    h("span", { class: "adm-rank-no num", "aria-hidden": "true" }, String(rank)),
    h("div", { class: "adm-rank-main" },
      h("p", { class: "adm-rank-line" },
        h("span", { class: "adm-strong" }, t.name),
        h("span", { class: "num" }, `${fill(T.portions, { n: t.qty })} \u00b7 ${rupiah(t.amount)}`)),
      svg("svg", { class: "adm-rank-bar", viewBox: "0 0 1000 12", preserveAspectRatio: "none", "aria-hidden": "true", focusable: "false" },
        svg("rect", { class: "bar-series", x: "0", y: "0", width: String(w), height: "12" }))));
}

function applyTop(top) {
  const list = Array.isArray(top) ? top : [];
  const max = Math.max(1, ...list.map((t) => Number(t.qty) || 0));
  const first = qs('[data-rank="top"]');
  const rest = qs('[data-rank="rest"]');
  if (first) first.replaceChildren(...list.slice(0, 5).map((t, i) => rankItem(i + 1, t, max)));
  if (rest) rest.replaceChildren(...list.slice(5).map((t, i) => rankItem(i + 6, t, max)));
  show(qs("[data-rank-more]"), list.length > 5);
  show(qs("[data-rank-empty]"), list.length === 0);
  const card = qs("#terlaris");
  if (card) card.hidden = false;
  const best = kpi("best", list.length ? fill(T.best_seller, { name: list[0].name, n: list[0].qty }) : "");
  show(best, list.length > 0);
}

function applyCash(r) {
  const list = Array.isArray(r.cash_by_staff) ? r.cash_by_staff : [];
  const body = qs("[data-cash-body]");
  if (body) {
    body.replaceChildren(...list.map((c) => h("tr", {},
      h("th", { scope: "row" }, c.display_name),
      h("td", { class: "num" }, String(c.confirmations)),
      h("td", { class: "num" }, rupiah(c.amount)))));
  }
  show(qs("[data-cash-table]"), list.length > 0);
  show(qs("[data-cash-empty]"), list.length === 0);
  const gap = cashVoidGap(breakdown(r.by_method, "cash"), list);
  const note = kpi("cash-void", gap.n > 0 ? fill(T.cash_void, { n: gap.n, amount: rupiah(gap.amount) }) : "");
  show(note, gap.n > 0);
}

function applySdg(sdg) {
  if (!sdg || !qs("[data-sdg]")) return;
  const none = Number(sdg.orders_total) === 0;
  kpi("sdg-ratio", none ? T.not_yet : percentLabel(sdg.self_order_ratio_bp));
  const of = kpi("sdg-of", ` ${fill(T.sdg_of, { n: sdg.self_order_orders, m: sdg.orders_total })}`);
  show(of, !none);
  kpi("sdg-slips", fill(T.sheets, { n: sdg.paper_slips_avoided_estimate }));
  if (sdg.paper_grams_avoided_estimate !== null && sdg.paper_grams_avoided_estimate !== undefined) {
    kpi("sdg-grams", fill(T.grams, { g: sdg.paper_grams_avoided_estimate }));
  }
  if (sdg.median_paid_to_ready_s !== null && sdg.median_paid_to_ready_s !== undefined) {
    kpi("sdg-prep", durationText(sdg.median_paid_to_ready_s, T.durations));
  }
}

function applyTwin() {
  const body = qs("[data-twin-body]");
  if (!body) return;
  body.replaceChildren(...hours.map((b) => h("tr", {},
    h("th", { scope: "row" }, fill(T.hour_range, { h: hour2(b.hour) })),
    h("td", { class: "num" }, String(b.orders)),
    h("td", { class: "num" }, rupiah(b.amount)))));
}

const changedAt = { pesanan: 0, refunds: 0 };

/** The notice of a list the refresh does not rebuild, from the first change it missed. */
function markStale(list) {
  const box = qs(`[data-stale="${list}"]`);
  if (!box) return;
  if (!changedAt[list]) changedAt[list] = now();
  const text = qs("[data-stale-text]", box);
  if (text) text.textContent = fill(T.stale, { time: hhmm(changedAt[list], Number(data.utc_offset_minutes) || 420) });
  box.hidden = false;
}

function applyReport(r) {
  if (!r || !r.totals) return;
  const t = r.totals;
  const kept = Number(t.kept_orders) || 0;
  kpi("omzet", rupiah(t.omzet));
  kpi("omzet-note", fill(T.omzet_note, { n: kept }));
  kpi("paid", String(kept));
  kpi("channels", fill(T.channels, {
    a: breakdown(r.by_channel, "qr_table").orders,
    b: breakdown(r.by_channel, "qr_counter").orders,
    c: breakdown(r.by_channel, "cashier").orders,
  }));
  kpi("avg", kept > 0 ? rupiah(t.avg_ticket) : T.not_yet);
  kpi("items", String(t.items_sold));
  const cash = breakdown(r.by_method, "cash");
  const qris = breakdown(r.by_method, "qris");
  const cashPct = t.omzet > 0 ? Math.floor((cash.amount * 100 + Math.floor(t.omzet / 2)) / t.omzet) : 0;
  const qrisPct = t.omzet > 0 ? 100 - cashPct : 0;
  kpi("cash", fill(T.method_line, { amount: rupiah(cash.amount), pct: `${cashPct}%`, n: cash.orders }));
  kpi("qris", fill(T.method_line, { amount: rupiah(qris.amount), pct: `${qrisPct}%`, n: qris.orders }));
  const seg = qs("[data-seg]");
  if (seg) {
    seg.hidden = !(t.omzet > 0);
    seg.setAttribute("aria-label", fill(T.split_label, { cash: cashPct, qris: qrisPct }));
    const cashW = t.omzet > 0 ? Math.floor((cash.amount * 1000) / t.omzet) : 0;
    const gapW = cash.amount > 0 ? 6 : 0;
    const c = qs("[data-seg-cash]", seg);
    const q = qs("[data-seg-qris]", seg);
    if (c) c.setAttribute("width", String(cashW));
    if (q) {
      q.setAttribute("x", String(cash.amount > 0 ? cashW + gapW : 0));
      q.setAttribute("width", String(qris.amount > 0 ? Math.max(0, 1000 - cashW - gapW) : 0));
    }
  }
  kpi("modes", fill(T.modes, { a: breakdown(r.by_service_mode, "dine_in").orders, b: breakdown(r.by_service_mode, "takeaway").orders }));
  const cancelled = (Number(r.cancelled_by_customer) || 0) + (Number(r.cancelled_by_cashier) || 0);
  kpi("cancelled", fill(T.cancelled_line, { n: cancelled, m: r.expired_unpaid }));
  kpi("cancelled-by", fill(T.cancelled_by, { n: r.cancelled_by_customer, m: r.cancelled_by_cashier }));
  const voids = kpi("voids", fill(T.void_line, { n: t.voided_orders, amount: rupiah(t.voided_amount) }));
  show(voids, Number(t.voided_orders) > 0);
  const prep = r.prep || {};
  const timed = prep.median_paid_to_ready_s !== null && prep.median_paid_to_ready_s !== undefined && prep.p90_paid_to_ready_s !== null && prep.p90_paid_to_ready_s !== undefined;
  const prepEl = kpi("prep", timed ? fill(T.prep_line, {
    median: durationText(prep.median_paid_to_ready_s, T.durations),
    p90: durationText(prep.p90_paid_to_ready_s, T.durations),
    n: prep.ready_count,
  }) : T.no_prep);
  if (prepEl) prepEl.classList.toggle("text-muted", !timed);
  applyTop(r.top_items);
  applyCash(r);
  applySdg(r.sdg);
  show(qs("[data-empty-today]"), kept === 0 && Number(t.voided_orders) === 0);
  const byHour = new Map((r.by_hour || []).map((b) => [Number(b.hour), b]));
  const known = new Set(hours.map((x) => x.hour));
  for (const hr of byHour.keys()) known.add(hr);
  const sorted = [...known].sort((x, y) => x - y);
  if (sorted.length) {
    const lo = sorted[0];
    const hi = sorted[sorted.length - 1];
    hours = [];
    for (let hr = lo; hr <= hi; hr += 1) {
      const b = byHour.get(hr);
      hours.push({ hour: hr, orders: b ? b.orders : 0, amount: b ? b.amount : 0 });
    }
    show(qs("[data-hourly]"), kept > 0);
    drawChart();
    applyTwin();
    const peak = hours.reduce((best, x) => (x.orders > (best ? best.orders : 0) ? x : best), null);
    const summary = qs("[data-chart-summary]");
    if (summary && peak) summary.textContent = fill(T.peak, { h: hour2(peak.hour), n: peak.orders });
  }
  const orders = qs("#pesanan");
  if (orders && ordersStale(orders.dataset.ordersCount, orders.dataset.voidsCount, t)) markStale("pesanan");
  const updated = qs("[data-updated]");
  if (updated) updated.textContent = fill(T.live_as_of, { time: hhmm(now(), Number(data.utc_offset_minutes) || 420) });
}

function initLive() {
  if (!data.today || !page) return;
  let timer = 0;
  let live = null;
  const later = () => {
    clearTimeout(timer);
    timer = setTimeout(() => {
      if (live) live.refresh();
    }, 2000);
  };
  // a void or a refund changes "Perlu Pengembalian Uang", which the refresh does not rebuild
  const refundsChanged = () => {
    markStale("refunds");
    later();
  };
  live = connect({
    url: "/api/staff/events",
    snapshotUrl: `/api/admin/reports/daily?date=${encodeURIComponent(data.date)}`,
    initial: null,
    pollMs: 15000,
    utcOffsetMinutes: Number(data.utc_offset_minutes) || 420,
    onSnapshot: applyReport,
    events: {
      "order.paid": later,
      "cash_bill.closed": later,
      "order.cancelled": later,
      "order.voided": refundsChanged,
      "payment.refunded": refundsChanged,
      "order.status_changed": later,
    },
  });
}

initPage({ ownsBanner: !data.today });
initChart();
initVoid();
initLive();
