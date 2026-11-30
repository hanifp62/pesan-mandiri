// S3 Kasir: Pesanan Bungkus (BUILD_SPEC 10.2 S3, D-28, D-30; 03 S3): the catalog with search and
// category filters (sold-out tiles disabled with "Habis"), the options dialog (required groups
// have no preselected option, D-26; the maximum disables the rest), the cart (stepper 1 to 50,
// note 120, undo on removal), honest totals, payment "Tunai" (money field, tiles and change as in
// S2) or "QRIS" shown on the cashier screen (countdown, automatic detection, "Cek Status", "Terima
// Tunai Saja", "Batalkan", the demo settlement) and the success panel. Counter orders are always
// takeaway. The cart lives in memory only: staff devices keep no order contents in Web Storage
// (8.F). Imported by kasir.js; pos-ui modules relatively (9.8).

import { IntentKeys, request } from "../../ui/js/api.js";
import { announce, clear, focusElement, h } from "../../ui/js/dom.js";
import { mmss, percentLabel, rupiah } from "../../ui/js/format.js";
import { singleKeyShortcutsEnabled } from "../../ui/js/staff-shell.js";
import { now } from "../../ui/js/timeclock.js";
import { toast } from "../../ui/js/toast.js";
import { closeDialog, init as uiInit, openDialog, setBusy } from "../../ui/js/ui.js";
import { cartTotals, changeState, counterIntent, parseAmount } from "./cash.js";
import { COPY, fmt, isLostAnswer, qrisFailedText } from "./copy.js";
import { banner, button, chip, icon, isAuthError, put, setLabel } from "./kit.js";
import { showSuccess } from "./success.js";

const MAX_QTY = 50;

function normalizeText(s) {
  return String(s || "").normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase().trim();
}

function splitFirst(text) {
  const i = String(text).indexOf(". ");
  return i < 0 ? [text, null] : [text.slice(0, i + 1), text.slice(i + 2)];
}

/** Starts the takeaway tab; returns the hooks kasir.js calls from the staff stream. */
export function initBungkus(ctx) {
  const { data, labels: L, panel, successSection } = ctx;
  const byId = (id) => document.getElementById(id);
  let menu = data.menu || { categories: [], outlet: {} };
  let items = indexMenu(menu);
  const cart = [];
  let method = "cash";
  let busy = false;
  // a create request whose answer was lost (NETWORK_ERROR, TIMEOUT, in progress): the cart and the
  // amount stay as sent, and the only action resends that exact body with the same key until a
  // 2xx or a definite error, so one order is created at most (4.6, STAFF-V-01)
  let unsure = null;
  let quoteNotice = null;
  let qris = null;
  let category = "";
  let lineSeq = 0;

  const grid = panel.querySelector("[data-menu-grid]");
  const cats = panel.querySelector("[data-categories]");
  const search = byId("ks-search");
  const searchClear = byId("ks-search-clear");
  const linesEl = panel.querySelector("[data-cart-lines]");
  const emptyEl = panel.querySelector("[data-cart-empty]");
  const summaryEl = panel.querySelector("[data-cart-summary]");
  const totalsEl = panel.querySelector("[data-cart-totals]");
  const clearBtn = byId("ks-cart-clear");
  const cashBox = panel.querySelector("[data-cart-cash]");
  const amountInput = byId("ks-cart-amount");
  const tilesEl = panel.querySelector("[data-cart-tiles]");
  const changeEl = panel.querySelector("[data-cart-change]");
  const cashBtn = byId("ks-cart-cash");
  const qrisBtn = byId("ks-cart-qris");
  const reasonEl = panel.querySelector("[data-cart-reason]");
  const nickInput = byId("ks-nickname");
  const tabNote = document.querySelector("[data-cart-count]");
  const cartEl = panel.querySelector("[data-cart]");
  const bodyEl = panel.querySelector("[data-cart-body]");
  const methodEl = panel.querySelector("[data-method]");
  const msgEl = h("div", { class: "ks-cart-msg", "data-cart-msg": "" });
  cashBtn.before(msgEl);
  const searchEmpty = h("div", { class: "ks-search-empty", hidden: true });
  grid.after(searchEmpty);

  function indexMenu(m) {
    const map = new Map();
    for (const c of m.categories || []) for (const it of c.items || []) map.set(it.id, { item: it, categoryId: c.id });
    return map;
  }

  // ---------------------------------------------------------------- catalog
  function tile(item, categoryId) {
    const soldOut = !item.available;
    const chipId = `${item.id}-soldout`;
    const btn = h("button", { class: "item-tile", type: "button", "data-action": "pick-item", "data-item-id": item.id, disabled: soldOut, "aria-describedby": soldOut ? chipId : null },
      h("span", { class: "item-tile-name" }, item.name),
      h("span", { class: "cluster cluster-between" },
        h("span", { class: "price num", "data-amount": String(item.price) }, rupiah(item.price)),
        soldOut ? h("span", { id: chipId }, chip("danger", "prohibit", L.sold_out))
          : item.option_groups && item.option_groups.length ? h("span", { class: "text-caption text-muted" }, L.has_options) : null));
    return h("div", { class: "ks-tile", "data-category-id": categoryId, "data-name": item.name.toLowerCase(), "data-item-id": item.id }, btn);
  }

  function renderGrid() {
    clear(grid);
    for (const c of menu.categories || []) for (const it of c.items || []) put(grid, tile(it, c.id));
    applyFilter();
    updateTileCounts();
  }

  function applyFilter() {
    const q = normalizeText(search ? search.value : "");
    let visible = 0;
    for (const el of grid.querySelectorAll(".ks-tile")) {
      const show = (!category || el.dataset.categoryId === category) && (!q || normalizeText(el.dataset.name).includes(q));
      el.hidden = !show;
      if (show) visible += 1;
    }
    if (searchClear) searchClear.hidden = !q;
    clear(searchEmpty);
    searchEmpty.hidden = !(q && visible === 0);
    if (!searchEmpty.hidden) {
      const reset = button({ label: "Hapus Pencarian", data: { action: "clear-search" } });
      reset.addEventListener("click", clearSearch);
      put(searchEmpty, h("p", { class: "text-muted" }, fmt(COPY.searchEmpty, { q: search.value.trim() })), reset);
    }
  }

  function clearSearch() {
    search.value = "";
    applyFilter();
    focusElement(search);
  }

  function updateTileCounts() {
    const counts = new Map();
    for (const l of cart) counts.set(l.itemId, (counts.get(l.itemId) || 0) + l.qty);
    for (const el of grid.querySelectorAll(".ks-tile")) {
      const btn = el.querySelector(".item-tile");
      for (const old of btn.querySelectorAll("[data-tile-count]")) old.remove();
      const n = counts.get(el.dataset.itemId) || 0;
      if (n > 0) {
        btn.querySelector(".item-tile-name").append(
          h("span", { class: "count-badge ks-tile-count", "aria-hidden": "true", "data-tile-count": "" }, String(n)),
          h("span", { class: "sr-only", "data-tile-count": "" }, `, ${n} di pesanan`));
      }
    }
  }

  if (search) {
    search.addEventListener("input", applyFilter);
    search.addEventListener("keydown", (ev) => {
      if (ev.key === "ArrowDown") {
        const first = grid.querySelector(".ks-tile:not([hidden]) .item-tile:not(:disabled)");
        if (first) {
          ev.preventDefault();
          first.focus();
        }
      }
    });
  }
  if (searchClear) {
    searchClear.hidden = true;
    searchClear.addEventListener("click", clearSearch);
  }
  cats.addEventListener("click", (ev) => {
    const btn = ev.target instanceof Element ? ev.target.closest(".ks-cat") : null;
    if (!btn) return;
    category = btn.dataset.categoryId || "";
    for (const b of cats.querySelectorAll(".ks-cat")) b.setAttribute("aria-pressed", b === btn ? "true" : "false");
    applyFilter();
  });
  grid.addEventListener("click", (ev) => {
    const btn = ev.target instanceof Element ? ev.target.closest('[data-action="pick-item"]') : null;
    if (!btn || btn.disabled) return;
    if (unsure) {
      announce(COPY.cartLocked, { assertive: true });
      return;
    }
    const entry = items.get(btn.dataset.itemId);
    if (!entry) return;
    if (entry.item.option_groups && entry.item.option_groups.length) openOptions(entry.item, btn);
    else addLine(entry.item, [], 1, null);
  });
  // arrows move between visible tiles (03 S3.6)
  grid.addEventListener("keydown", (ev) => {
    const tiles = Array.from(grid.querySelectorAll(".ks-tile:not([hidden]) .item-tile"));
    const i = tiles.indexOf(document.activeElement);
    if (i < 0) return;
    const cols = Math.max(1, getComputedStyle(grid).gridTemplateColumns.split(" ").length);
    let j = -1;
    if (ev.key === "ArrowRight") j = i + 1;
    else if (ev.key === "ArrowLeft") j = i - 1;
    else if (ev.key === "ArrowDown") j = i + cols;
    else if (ev.key === "ArrowUp") j = i - cols;
    if (ev.key === "ArrowUp" && j < 0 && search) {
      ev.preventDefault();
      search.focus();
      return;
    }
    if (j >= 0 && j < tiles.length) {
      ev.preventDefault();
      tiles[j].focus();
    }
  });
  document.addEventListener("keydown", (ev) => {
    if (ev.key !== "/" || panel.hidden || !singleKeyShortcutsEnabled()) return;
    const t = ev.target;
    if (t instanceof HTMLInputElement || t instanceof HTMLTextAreaElement || t instanceof HTMLSelectElement || document.querySelector("dialog[open]")) return;
    ev.preventDefault();
    focusElement(search);
  });

  // ---------------------------------------------------------------- options dialog
  const optDialog = byId("ks-options");
  const optGroups = optDialog.querySelector("[data-opt-groups]");
  const optPrice = optDialog.querySelector("[data-opt-price]");
  const optQty = optDialog.querySelector("[data-opt-qty]");
  const optHint = byId("ks-opt-hint");
  const optAdd = byId("ks-opt-add");
  const optNote = byId("ks-opt-note");
  let opt = null;

  function ruleText(g) {
    if (g.min_select >= 1) return g.max_select === g.min_select ? fmt(COPY.ruleRequired, { n: g.min_select }) : fmt(COPY.ruleRange, { min: g.min_select, max: g.max_select });
    return g.max_select === 1 ? COPY.ruleOptionalOne : fmt(COPY.ruleOptionalMax, { n: g.max_select });
  }

  function stepper(id, name, value, max) {
    return h("div", { class: "stepper", "data-stepper": "" },
      h("button", { class: "btn btn-secondary stepper-btn", type: "button", "data-step": "-1", "aria-label": `Kurangi jumlah ${name}`, "aria-controls": id }, icon("minus")),
      h("input", { class: "stepper-value", id, name: "qty", type: "number", inputmode: "numeric", value: String(value), min: "1", max: String(max), step: "1", "aria-label": name }),
      h("button", { class: "btn btn-secondary stepper-btn", type: "button", "data-step": "1", "aria-label": `Tambah jumlah ${name}`, "aria-controls": id }, icon("plus")));
  }

  function openOptions(item, opener) {
    opt = { item, sel: new Map() };
    for (const g of item.option_groups) {
      const pre = g.options.filter((o) => o.is_default && o.available).slice(0, g.max_select).map((o) => o.id);
      opt.sel.set(g.id, new Set(pre));
    }
    const title = byId("ks-options-title");
    if (title) title.textContent = item.name;
    optPrice.textContent = rupiah(item.price);
    clear(optGroups);
    for (const g of item.option_groups) {
      const type = g.max_select === 1 ? "radio" : "checkbox";
      const legendId = `ks-group-${g.id}`;
      put(optGroups, h("fieldset", { class: "fieldset ks-group", "data-group-id": g.id },
        h("legend", { class: "ks-group-legend", id: legendId }, h("span", { class: "ks-group-name" }, g.name), h("span", { class: "ks-rule" }, ruleText(g))),
        h("p", { class: "field-help ks-group-max", "data-group-max": g.id, hidden: true }, fmt(COPY.maxReached, { n: g.max_select, group: g.name })),
        h("div", { class: "ks-opts" }, ...g.options.map((o) => {
          const id = `ks-opt-${o.id}`;
          const input = h("input", { type, id, name: `g-${g.id}`, value: o.id, disabled: !o.available, checked: opt.sel.get(g.id).has(o.id) });
          return h("label", { class: "ks-opt", for: id }, input, h("span", { class: "ks-opt-name" }, o.name),
            o.price_delta ? h("span", { class: "ks-opt-price num" }, `+${rupiah(o.price_delta)}`) : null,
            o.available ? null : chip("danger", "prohibit", L.sold_out));
        }))));
    }
    optNote.value = "";
    const counter = byId("ks-opt-note-count");
    if (counter) counter.textContent = "0/120";
    clear(optQty);
    put(optQty, h("p", { class: "field-label" }, COPY.quantity), stepper("ks-opt-qty", item.name, 1, MAX_QTY));
    uiInit(optDialog);
    updateOptions();
    openDialog("ks-options", opener);
    const firstRequired = item.option_groups.find((g) => g.min_select > opt.sel.get(g.id).size);
    const focusTarget = firstRequired
      ? optGroups.querySelector(`[data-group-id="${firstRequired.id}"] input:not(:disabled)`)
      : optGroups.querySelector("input:not(:disabled)") || optAdd;
    if (focusTarget) focusTarget.focus();
  }

  function optionTotal() {
    let deltas = 0;
    for (const g of opt.item.option_groups) for (const o of g.options) if (opt.sel.get(g.id).has(o.id)) deltas += o.price_delta;
    const qtyEl = byId("ks-opt-qty");
    const qty = Math.min(MAX_QTY, Math.max(1, Math.trunc(Number(qtyEl ? qtyEl.value : 1)) || 1));
    return { unit: opt.item.price + deltas, qty };
  }

  function updateOptions() {
    if (!opt) return;
    let missing = null;
    for (const g of opt.item.option_groups) {
      const set = opt.sel.get(g.id);
      if (!missing && set.size < g.min_select) missing = g;
      const full = g.max_select > 1 && set.size >= g.max_select;
      for (const input of optGroups.querySelectorAll(`[data-group-id="${g.id}"] input`)) {
        const o = g.options.find((x) => x.id === input.value);
        if (input.type === "checkbox") input.disabled = !o.available || (full && !input.checked);
      }
      const maxLine = optGroups.querySelector(`[data-group-max="${g.id}"]`);
      if (maxLine) maxLine.hidden = !full;
    }
    const { unit, qty } = optionTotal();
    setLabel(optAdd, fmt(COPY.addLabel, { amount: rupiah(unit * qty) }));
    optAdd.disabled = Boolean(missing);
    optHint.textContent = missing ? fmt(COPY.pickFirst, { group: missing.name }) : "";
    optHint.hidden = !missing;
  }

  optGroups.addEventListener("change", (ev) => {
    const input = ev.target;
    if (!(input instanceof HTMLInputElement) || !opt) return;
    const groupEl = input.closest("[data-group-id]");
    const set = opt.sel.get(groupEl.dataset.groupId);
    if (input.type === "radio") {
      set.clear();
      if (input.checked) set.add(input.value);
    } else if (input.checked) set.add(input.value);
    else set.delete(input.value);
    updateOptions();
  });
  optQty.addEventListener("input", updateOptions);
  optQty.addEventListener("change", updateOptions);
  optAdd.addEventListener("click", () => {
    if (!opt || optAdd.disabled) return;
    const chosen = [];
    for (const g of opt.item.option_groups) for (const o of g.options) if (opt.sel.get(g.id).has(o.id)) chosen.push({ id: o.id, name: o.name, delta: o.price_delta });
    const { qty } = optionTotal();
    const note = optNote.value.replace(/\s+/g, " ").trim().slice(0, 120) || null;
    addLine(opt.item, chosen, qty, note);
    closeDialog("ks-options");
    opt = null;
  });

  // ---------------------------------------------------------------- cart
  function totals() {
    return cartTotals(cart, menu.outlet.tax_rate_bp || 0, menu.outlet.service_rate_bp || 0);
  }

  function itemCount() {
    return cart.reduce((n, l) => n + l.qty, 0);
  }

  function addLine(item, options, qty, note) {
    if (unsure) return;
    const ids = options.map((o) => o.id).sort().join(",");
    const same = cart.find((l) => l.itemId === item.id && l.options.map((o) => o.id).sort().join(",") === ids && l.note === note);
    if (same) same.qty = Math.min(MAX_QTY, same.qty + qty);
    else {
      lineSeq += 1;
      cart.push({
        key: `l${lineSeq}`,
        itemId: item.id,
        name: item.name,
        unitPrice: item.price,
        options,
        optionsPrice: options.reduce((n, o) => n + o.delta, 0),
        qty: Math.min(MAX_QTY, qty),
        note,
        available: true,
      });
    }
    quoteNotice = null;
    renderCart();
    // the total and the next payment field stay in view while the cashier adds (R2-02)
    revealPay();
    const t = totals();
    announce(fmt(COPY.added, { item: item.name, n: itemCount(), amount: rupiah(t.total) }));
  }

  function removeLine(key, { undo = true } = {}) {
    if (unsure) return;
    const i = cart.findIndex((l) => l.key === key);
    if (i < 0) return;
    const [line] = cart.splice(i, 1);
    renderCart();
    if (undo) {
      toast(fmt(COPY.lineRemoved, { item: line.name }), {
        action: {
          label: L.undo,
          onClick: () => {
            cart.splice(Math.min(i, cart.length), 0, line);
            renderCart();
          },
        },
      });
    }
  }

  function cartStepper(l) {
    const id = `ks-qty-${l.key}`;
    const locked = Boolean(unsure);
    return h("div", { class: "stepper", "data-stepper": "", "data-remove-at-min": "" },
      h("button", { class: "btn btn-secondary stepper-btn", type: "button", "data-step": "-1", "aria-label": `Kurangi jumlah ${l.name}`, "aria-controls": id, disabled: locked },
        h("span", { "data-step-icon": "minus" }, icon("minus")),
        h("span", { "data-step-icon": "remove", hidden: true }, icon("trash"))),
      h("input", { class: "stepper-value", id, name: "qty", type: "number", inputmode: "numeric", value: String(l.qty), min: "1", max: String(MAX_QTY), step: "1", "aria-label": l.name, disabled: locked }),
      h("button", { class: "btn btn-secondary stepper-btn", type: "button", "data-step": "1", "aria-label": `Tambah jumlah ${l.name}`, "aria-controls": id, disabled: locked }, icon("plus")));
  }

  function lineEl(l) {
    let soldOut = null;
    if (!l.available) {
      const remove = button({ label: COPY.removeLine, data: { action: "remove-line" } });
      remove.addEventListener("click", () => removeLine(l.key, { undo: false }));
      soldOut = banner("warning", "warning", fmt(COPY.cartSoldOut, { item: l.name }), null, remove);
    }
    return h("li", { class: `ks-cart-line${l.available ? "" : " is-soldout"}`, "data-key": l.key },
      h("div", { class: "ks-line-top" }, h("span", { class: "ks-line-name" }, l.name), h("span", { class: "price num", "data-line-total": "" }, rupiah((l.unitPrice + l.optionsPrice) * l.qty))),
      l.options.length ? h("p", { class: "ks-line-opts" }, l.options.map((o) => o.name).join(", ")) : null,
      l.note ? h("p", { class: "ks-line-note text-caption text-muted" }, fmt(COPY.note, { note: l.note })) : null,
      soldOut,
      cartStepper(l));
  }

  function renderCart() {
    clear(linesEl);
    for (const l of cart) put(linesEl, lineEl(l));
    uiInit(linesEl);
    // the stepper module sets its own button states: a locked cart stays locked
    if (unsure) for (const el of linesEl.querySelectorAll("button, input")) el.disabled = true;
    emptyEl.hidden = cart.length > 0;
    clearBtn.disabled = cart.length === 0 || Boolean(unsure);
    renderTotals();
    updateTileCounts();
    updatePay();
    fitCart();
  }

  function renderTotals() {
    const t = totals();
    summaryEl.textContent = fmt(COPY.items, { n: t.itemCount });
    if (tabNote) {
      tabNote.textContent = t.itemCount ? `(${fmt(COPY.items, { n: t.itemCount })})` : "";
      tabNote.hidden = !t.itemCount;
    }
    clear(totalsEl);
    if (!cart.length) return;
    const row = (label, amount, cls = "") => h("div", { class: `totals-row${cls}` }, h("dt", {}, label), h("dd", {}, rupiah(amount)));
    const o = menu.outlet || {};
    put(totalsEl, h("dl", { class: "totals" },
      row(fmt(COPY.subtotalItems, { n: t.itemCount }), t.subtotal),
      o.tax_rate_bp > 0 ? row(`Pajak (${percentLabel(o.tax_rate_bp)})`, t.tax) : null,
      o.service_rate_bp > 0 ? row(`Biaya layanan (${percentLabel(o.service_rate_bp)})`, t.service) : null,
      method === "qris" ? row(L.qris_fee, 0, " is-fee") : null,
      row(L.total, t.total, " is-total")));
    if (quoteNotice) totalsEl.prepend(quoteNotice);
    ctx.renderTiles(tilesEl, t.total, amountInput, () => {
      updatePay();
      showChange();
    });
  }

  linesEl.addEventListener("change", (ev) => {
    const input = ev.target;
    if (!(input instanceof HTMLInputElement) || !input.classList.contains("stepper-value")) return;
    const li = input.closest("[data-key]");
    const line = cart.find((l) => l.key === li.dataset.key);
    if (!line) return;
    if (unsure) {
      input.value = String(line.qty);
      return;
    }
    line.qty = Math.min(MAX_QTY, Math.max(1, Math.trunc(Number(input.value)) || 1));
    input.value = String(line.qty);
    const total = li.querySelector("[data-line-total]");
    if (total) total.textContent = rupiah((line.unitPrice + line.optionsPrice) * line.qty);
    quoteNotice = null;
    renderTotals();
    updateTileCounts();
    updatePay();
  });
  linesEl.addEventListener("pm:stepper-remove", (ev) => {
    const li = ev.target instanceof Element ? ev.target.closest("[data-key]") : null;
    if (li) removeLine(li.dataset.key);
  });
  clearBtn.addEventListener("click", () => {
    if (!cart.length || unsure) return;
    const saved = cart.splice(0, cart.length);
    renderCart();
    toast(COPY.cartCleared, {
      action: {
        label: L.undo,
        onClick: () => {
          cart.push(...saved);
          renderCart();
        },
      },
    });
  });

  // ---------------------------------------------------------------- payment
  for (const radio of panel.querySelectorAll('input[name="ks-method"]')) {
    radio.addEventListener("change", () => {
      if (unsure) setMethod(unsure.kind);
      else if (radio.checked) {
        setMethod(radio.value);
        revealPay();
      }
    });
  }

  function setMethod(value) {
    method = value === "qris" ? "qris" : "cash";
    for (const radio of panel.querySelectorAll('input[name="ks-method"]')) radio.checked = radio.value === method;
    cashBox.hidden = method !== "cash";
    cashBtn.hidden = method !== "cash";
    qrisBtn.hidden = method !== "qris";
    renderTotals();
    updatePay();
  }

  amountInput.addEventListener("input", () => {
    ctx.formatMoneyField(amountInput);
    updatePay();
    showChange();
  });

  function payReason(t) {
    if (unsure) return ctx.online() ? COPY.cartLocked : COPY.reasonOffline;
    if (!cart.length) return COPY.reasonEmpty;
    if (cart.some((l) => !l.available)) return COPY.reasonSoldOut;
    if (quoteNotice) return COPY.useNewPriceFirst;
    if (!ctx.online()) return COPY.reasonOffline;
    if (method === "cash") {
      const st = changeState(parseAmount(amountInput.value), t.total);
      if (st.kind === "empty") return COPY.confirmEnterAmount;
      if (st.kind === "short") return fmt(COPY.confirmShort, { amount: rupiah(st.short) });
    }
    return "";
  }

  function updatePay() {
    const t = totals();
    const locked = Boolean(unsure);
    if (method === "cash") {
      const amount = parseAmount(amountInput.value);
      // UX-01: no "Berikan ke pembeli." while the order's outcome is unknown
      ctx.renderChange(changeEl, locked ? { kind: "hold" } : changeState(amount, t.total));
      ctx.markTiles(tilesEl, amount);
    }
    amountInput.disabled = locked;
    if (nickInput) nickInput.disabled = locked;
    for (const radio of panel.querySelectorAll('input[name="ks-method"]')) radio.disabled = locked;
    for (const tileBtn of tilesEl.querySelectorAll("button")) tileBtn.disabled = locked;
    clearBtn.disabled = cart.length === 0 || locked;
    const reason = payReason(t);
    if (locked) {
      // the one action left is the resend of the same request ("Cek Status Pesanan")
      const btn = unsure.kind === "cash" ? cashBtn : qrisBtn;
      btn.disabled = busy || !ctx.online();
      setLabel(btn, COPY.checkOrder);
    } else {
      cashBtn.disabled = busy || Boolean(reason);
      qrisBtn.disabled = busy || Boolean(reason);
      setLabel(cashBtn, fmt(COPY.payCash, { amount: rupiah(t.total) }));
      setLabel(qrisBtn, fmt(COPY.payQris, { amount: rupiah(t.total) }));
    }
    reasonEl.textContent = reason;
    reasonEl.hidden = !reason;
    syncRegionFocus();
  }

  /**
   * A locked cart (outcome unknown) has no control left to tab to in its scrolling region; the
   * region itself then takes focus, so the keyboard can still scroll its lines (WCAG 2.1.1).
   */
  function syncRegionFocus() {
    const tabbable = bodyEl.querySelector("a[href], button:not(:disabled), input:not(:disabled), textarea:not(:disabled), select:not(:disabled)");
    if (tabbable) {
      for (const name of ["tabindex", "role", "aria-labelledby"]) bodyEl.removeAttribute(name);
    } else {
      bodyEl.setAttribute("tabindex", "0");
      bodyEl.setAttribute("role", "group");
      bodyEl.setAttribute("aria-labelledby", "ks-cart-title");
    }
  }

  // ------------------------------------------------ the cart panel fits the screen (UX-04, R2-02)
  // In the wide layout the panel is sticky and its height follows its real top, so the order
  // button below the cart's scrolling region is on screen from the first paint. The region
  // scrolls on its own and the button never covers one of its controls.
  const wideCart = () => !panel.hidden && getComputedStyle(cartEl).position === "sticky";
  function applyFit() {
    if (!wideCart()) {
      cartEl.style.removeProperty("max-height");
      return;
    }
    const top = Math.max(cartEl.getBoundingClientRect().top, 0);
    cartEl.style.setProperty("max-height", `${Math.max(320, Math.floor(window.innerHeight - top - 16))}px`);
  }
  let fitFrame = 0;
  function fitCart() {
    cancelAnimationFrame(fitFrame);
    fitFrame = requestAnimationFrame(applyFit);
  }
  window.addEventListener("scroll", fitCart, { passive: true });
  window.addEventListener("resize", fitCart);
  if ("ResizeObserver" in window) new ResizeObserver(fitCart).observe(panel.parentElement || panel);

  /**
   * Wide layout: scrolls the cart's region (never the page) until the range from the top of
   * `first` to the bottom of `last` is inside it, up to 12 px from its edges (less when the range
   * only just fits). A range taller than the region shows its start, or its end with `endWins`.
   * The narrow layouts flow with the page and need no help.
   */
  function revealInCart(first, last = first, endWins = false) {
    if (!first || !wideCart()) return;
    applyFit();
    const box = bodyEl.getBoundingClientRect();
    const top = first.getBoundingClientRect().top;
    const bottom = last.getBoundingClientRect().bottom;
    if (bottom <= top) return;
    const room = box.height - (bottom - top);
    if (room < 0) {
      bodyEl.scrollTop += Math.ceil(endWins ? bottom - box.bottom : top - box.top);
      return;
    }
    const gap = Math.min(12, room / 2);
    if (bottom > box.bottom - gap) bodyEl.scrollTop += Math.ceil(bottom - box.bottom + gap);
    else if (top < box.top + gap) bodyEl.scrollTop -= Math.ceil(box.top + gap - top);
  }

  /**
   * The next step of the payment in view: for cash the money field with its quick tiles, or the
   * change once an amount is in; for QRIS the method choice. The order button is always below
   * the region.
   */
  function revealPay() {
    if (!cart.length) return;
    if (method !== "cash") revealInCart(methodEl);
    else if (changeEl.childElementCount > 0 && changeEl.dataset.kind !== "empty") showChange();
    else revealInCart(amountInput.closest(".field") || amountInput, tilesEl.childElementCount ? tilesEl : amountInput);
  }

  /**
   * The typed amount down to its change tile in view, once an amount is typed or picked; when
   * both do not fit, the change to hand over wins (UX-04, R2-02).
   */
  function showChange() {
    if (method === "cash" && amountInput.value) revealInCart(amountInput, changeEl, true);
  }

  function showMsg(kind, text, actions) {
    clear(msgEl);
    if (text) put(msgEl, banner(kind, kind === "danger" ? "warning-circle" : "warning", ...splitFirst(text), actions || null));
  }

  function requestBody(kind) {
    const t = totals();
    return {
      lines: cart.map((l) => ({ key: l.key, item_id: l.itemId, qty: l.qty, option_ids: l.options.map((o) => o.id), note: l.note, seen_unit_price: l.unitPrice })),
      nickname: nickInput && nickInput.value.trim() ? nickInput.value.trim() : null,
      expected_total: t.total,
      payment: kind === "cash" ? { method: "cash", amount_received: parseAmount(amountInput.value) } : { method: "qris" },
    };
  }

  async function createOrder(kind) {
    if (busy) return;
    let body;
    let intent;
    if (unsure) {
      // resend exactly what was sent: same body, same key (a replay answers the first order)
      ({ kind, body, intent } = unsure);
      if (!ctx.online()) {
        announce(COPY.reasonOffline, { assertive: true });
        return;
      }
    } else {
      const reason = payReason(totals());
      if (reason) {
        announce(reason, { assertive: true });
        return;
      }
      body = requestBody(kind);
      intent = counterIntent(body);
    }
    const btn = kind === "cash" ? cashBtn : qrisBtn;
    busy = true;
    updatePay();
    if (!unsure) showMsg(null, "");
    const spin = setTimeout(() => setBusy(btn, true), 300);
    const res = await request("POST", "/api/staff/orders", { body, idempotencyKey: IntentKeys.get(intent) });
    clearTimeout(spin);
    setBusy(btn, false);
    busy = false;
    if (res.ok) {
      IntentKeys.done(intent);
      setUnsure(null);
      showMsg(null, "");
      if (res.data.cash) cashSuccess(res.data.order, res.data.cash);
      else openQris(res.data.order, res.data.qris);
      updatePay();
      return;
    }
    handleCreateError(res, kind, body, intent);
    updatePay();
  }

  function setUnsure(value) {
    unsure = value;
    renderCart();
  }

  function handleCreateError(res, kind, body, intent) {
    const e = res.error;
    if (isAuthError(e)) return;
    const lost = e.code === "NETWORK_ERROR" || e.code === "TIMEOUT" || e.code === "IDEMPOTENCY_IN_PROGRESS";
    // while unsure, an answer that never reached the order (rate limit, busy) settles nothing
    const unsettled = unsure && (res.status === 429 || res.status === 503 || e.code === "IDEMPOTENCY_KEY_REUSED");
    if (lost || unsettled) {
      // the server may have created the order and recorded the cash: say so, claim nothing
      if (!unsure) setUnsure({ kind, body, intent });
      const text = kind === "cash" ? COPY.createUnknownCash : COPY.createUnknownQris;
      showMsg("danger", text);
      announce(text, { assertive: true });
      return;
    }
    if (e.code === "IDEMPOTENCY_KEY_REUSED") {
      // an earlier attempt with this cart was recorded with another body (its answer was lost
      // before a reload): keep the key, so nothing is created twice unless the cashier says so
      const again = button({ label: COPY.createAnyway, data: { action: "create-anyway" } });
      again.addEventListener("click", () => {
        IntentKeys.clear(intent);
        showMsg(null, "");
        createOrder(kind);
      });
      showMsg("warning", COPY.createReused, again);
      return;
    }
    // a definite answer: nothing was created (a domain error rolls back and stores no key)
    if (unsure) setUnsure(null);
    const d = e.details || {};
    if (e.code === "TOTAL_CHANGED" && d.quote) {
      applyQuote(d.quote);
      return;
    }
    if (e.code === "ITEM_SOLD_OUT") {
      const ids = new Set(d.item_ids || []);
      for (const l of cart) if (ids.has(l.itemId)) l.available = false;
      if (d.quote) for (const q of d.quote.lines || []) markFromQuote(q);
      renderCart();
      refreshMenu();
    }
    const field = Array.isArray(e.fields) && e.fields[0];
    showMsg("danger", field && field.message ? field.message : e.message);
  }

  function markFromQuote(q) {
    const line = cart.find((l) => l.key === q.key);
    if (!line) return null;
    const old = line.unitPrice;
    line.unitPrice = q.unit_price;
    line.optionsPrice = q.options_price;
    line.available = q.available !== false;
    return old !== q.unit_price ? { line, old } : null;
  }

  function applyQuote(quote) {
    let changed = null;
    for (const q of quote.lines || []) changed = markFromQuote(q) || changed;
    const total = quote.totals ? quote.totals.total : totals().total;
    const text = changed
      ? fmt(COPY.priceChanged, { item: changed.line.name, old: rupiah(changed.old), new: rupiah(changed.line.unitPrice), amount: rupiah(total) })
      : fmt(COPY.totalChanged, { amount: rupiah(total) });
    const use = button({ label: COPY.useNewPrice, kind: "primary", data: { action: "use-new-price" } });
    use.addEventListener("click", () => {
      quoteNotice = null;
      renderCart();
    });
    quoteNotice = banner("warning", "warning", ...splitFirst(text), use);
    renderCart();
    announce(text, { assertive: true });
  }

  cashBtn.addEventListener("click", () => createOrder("cash"));
  qrisBtn.addEventListener("click", () => createOrder("qris"));

  // ---------------------------------------------------------------- QRIS on the cashier screen
  const qrisDialog = byId("ks-qris");
  const qrisBody = qrisDialog.querySelector("[data-qris-body]");
  const qrisActions = qrisDialog.querySelector("[data-qris-actions]");
  let pollTimer = 0;

  // "Batalkan" is a danger-ghost button: pos-ui gives dark dialogs the raised danger text, 4.5:1
  function qrisButton(label, kind, onClick, busyLabel) {
    const b = button({ label, kind, busy: busyLabel });
    b.addEventListener("click", () => onClick(b));
    return b;
  }

  function countdownEl(expiresAt) {
    return h("p", { class: "countdown", id: "ks-qris-countdown", "data-countdown": "", "data-expires-at": String(expiresAt), "data-server-now": String(Math.round(now())) },
      icon("timer-sm"),
      h("span", { class: "countdown-label" }, COPY.qrisValid),
      h("span", { class: "countdown-value num", "aria-hidden": "true", "data-countdown-value": "" }, mmss(expiresAt - now())),
      h("span", { class: "sr-only", "data-countdown-spoken": "" }));
  }

  function openQris(order, view) {
    // shownHere: this screen drew the QR, so C-06 applies whatever the server's view says
    qris = { order, view, phase: view && view.status === "pending" ? "live" : "failed", shownHere: false };
    renderQris();
    if (!qrisDialog.open) openDialog("ks-qris");
    startPolling();
  }

  function setQrisTitle(text) {
    const title = document.getElementById("ks-qris-title");
    if (title) title.textContent = text;
  }

  function renderQris(statusText) {
    if (!qris) return;
    clear(qrisBody);
    clear(qrisActions);
    setQrisTitle(COPY.qrisTitle);
    const total = qris.order.total;
    const demo = Boolean(data.demo) && Boolean(data.simulator);
    if (qris.phase === "live") {
      const v = qris.view;
      const merchant = v.merchant_name || data.outlet_name;
      const img = h("img", { src: v.image_url, alt: fmt(COPY.qrisAlt, { amount: rupiah(v.amount), name: merchant }), width: "260", height: "260", decoding: "async" });
      qris.shownHere = true;
      put(qrisBody, 
        h("p", { class: "text-muted" }, COPY.qrisLead),
        demo ? h("p", { class: "demo-label" }, L.demo) : null,
        h("div", { class: "ks-qris-grid" },
          h("figure", { class: "qr-figure ks-qris-figure" }, h("div", { class: "qr-figure-code" }, img)),
          h("div", { class: "ks-qris-side stack" },
            h("dl", { class: "totals" },
              h("div", { class: "totals-row is-total" }, h("dt", {}, L.total), h("dd", { class: "figure-cash" }, rupiah(v.amount))),
              h("div", { class: "totals-row is-fee" }, h("dt", {}, L.qris_fee), h("dd", {}, rupiah(0)))),
            h("p", {}, fmt(COPY.qrisPayee, { name: merchant })),
            countdownEl(v.expires_at),
            h("p", { class: "ks-qris-status", role: "status", "data-qris-status": "" }, statusText || COPY.qrisWaiting))));
      uiInit(qrisBody);
      put(qrisActions, 
        qrisButton(COPY.qrisCheck, "secondary", checkQris, COPY.qrisChecking),
        qrisButton(COPY.qrisCash, "primary", () => {
          qris.phase = "cash";
          renderQris();
        }),
        qrisButton(COPY.qrisCancel, "danger-ghost", (b) => openDialog("ks-qris-cancel", b)));
      if (demo) put(qrisActions, qrisButton(COPY.qrisSimulate, "ghost", simulate));
      return;
    }
    if (qris.phase === "cash") {
      const input = h("input", { class: "input input-money", id: "ks-qris-amount", name: "amount_received", type: "text", inputmode: "numeric", autocomplete: "off", maxlength: "13" });
      const tiles = h("div", { class: "ks-tiles", role: "group", "aria-label": COPY.quickTiles });
      const change = h("div", { class: "ks-change" });
      const reasonP = h("p", { class: "field-help ks-reason", id: "ks-qris-cash-reason", hidden: true });
      const confirmBtn = button({ label: fmt(COPY.confirmLabel, { amount: rupiah(total) }), kind: "primary", large: true, block: true, busy: "Mengonfirmasi…", disabled: true, describedBy: "ks-qris-cash-reason" });
      const update = () => {
        const amount = parseAmount(input.value);
        const st = changeState(amount, total);
        ctx.renderChange(change, st);
        ctx.markTiles(tiles, amount);
        // a disabled button says why (UX-11, as the Tagihan Tunai panel does)
        let reason = "";
        if (!ctx.online()) reason = COPY.confirmOffline;
        else if (st.kind === "empty") reason = COPY.confirmEnterAmount;
        else if (st.kind === "short") reason = fmt(COPY.confirmShort, { amount: rupiah(st.short) });
        confirmBtn.disabled = Boolean(reason);
        reasonP.textContent = reason;
        reasonP.hidden = !reason;
      };
      input.addEventListener("input", () => {
        ctx.formatMoneyField(input);
        update();
      });
      ctx.renderTiles(tiles, total, input, update);
      setQrisTitle(COPY.qrisCashTitle);
      put(qrisBody,
        // C-06: the QR was shown, so nothing here claims that no balance was deducted
        banner("info", "info", ...splitFirst(COPY.qrisCashNote)),
        h("div", { class: "ks-total" }, h("span", { class: "text-ui-label text-muted" }, L.total), h("span", { class: "figure-cash" }, rupiah(total))),
        h("div", { class: "field" }, h("label", { class: "field-label", for: "ks-qris-amount" }, "Uang diterima"), h("div", { class: "input-affix" }, h("span", { class: "input-affix-text", "aria-hidden": "true" }, "Rp"), input)),
        tiles,
        change,
        reasonP,
        statusText ? h("p", { class: "ks-qris-status", role: "status" }, statusText) : null);
      confirmBtn.addEventListener("click", () => switchToCash(confirmBtn, input));
      put(qrisActions, confirmBtn, qrisButton(COPY.backToQris, "ghost", () => {
        qris.phase = qris.view && qris.view.status === "pending" ? "live" : "failed";
        renderQris();
      }));
      update();
      focusElement(input);
      return;
    }
    if (qris.phase === "expired") {
      put(qrisBody, banner("warning", "warning", ...splitFirst(COPY.qrisExpired)));
      put(qrisActions, 
        qrisButton(COPY.newQris, "primary", () => {
          closeQris();
          createOrder("qris");
        }),
        qrisButton(COPY.acceptCash, "secondary", () => {
          closeQris();
          setMethod("cash");
          focusElement(amountInput);
        }),
        qrisButton(COPY.backToCart, "ghost", closeQris));
      return;
    }
    // failed: no QR now (the image would answer 404); the text keeps to C-06 once a QR was shown
    put(qrisBody, banner("danger", "warning-circle", ...splitFirst(qrisFailedText(qris.view, qris.shownHere))));
    put(qrisActions, 
      qrisButton(COPY.qrisCash, "primary", () => {
        qris.phase = "cash";
        renderQris();
      }),
      qrisButton(COPY.qrisCancel, "danger-ghost", (b) => openDialog("ks-qris-cancel", b)));
  }

  function closeQris() {
    stopPolling();
    qris = null;
    closeDialog("ks-qris");
    // back at the cart: its method choice is in view, not cut by the region's edge (R2-02)
    revealPay();
  }

  function setStatus(text) {
    const el = qrisBody.querySelector("[data-qris-status]");
    if (el) el.textContent = text;
  }

  function startPolling() {
    stopPolling();
    pollTimer = setInterval(async () => {
      if (!qris || ctx.connState() === "live") return;
      const res = await request("GET", `/api/staff/orders/${encodeURIComponent(qris.order.order_id)}`, { background: true });
      if (res.ok && qris && res.data.payment_status === "paid") {
        if (!paidByCashSwitch()) qrisPaid(res.data);
      }
      else if (res.ok && qris && res.data.payment_status === "failed") chargeFailed();
    }, 5000);
  }

  function stopPolling() {
    clearInterval(pollTimer);
    pollTimer = 0;
  }

  async function checkQris(btn) {
    if (!qris) return;
    setBusy(btn, true);
    const res = await request("POST", `/api/staff/orders/${encodeURIComponent(qris.order.order_id)}/check-payment`);
    setBusy(btn, false);
    if (!qris) return;
    if (!res.ok) {
      if (!isAuthError(res.error)) setStatus(res.error.message);
      return;
    }
    handleView(res.data);
  }

  function handleView(view) {
    if (!qris) return;
    if (view.order.payment_status === "paid") {
      qrisPaid(view.order);
      return;
    }
    if (view.qris) qris.view = view.qris;
    // the cashier is taking cash: keep that phase; "Kembali ke QRIS" reads the stored view
    if (qris.phase === "cash") return;
    if (view.order.status === "cancelled" || (view.qris && view.qris.status === "expired")) {
      qris.phase = "expired";
      renderQris();
    } else if ((view.qris && view.qris.status === "failed") || view.order.payment_status === "failed") {
      // a charge the gateway denied: no QR to show; "Terima Tunai Saja" stays (10.2 S3 AC)
      qris.phase = "failed";
      renderQris();
    } else {
      setStatus(COPY.qrisStillWaiting);
    }
  }

  /** The open charge failed after it was shown (payment.changed or polling). */
  function chargeFailed() {
    if (!qris) return;
    qris.view = { ...(qris.view || {}), status: "failed" };
    if (qris.phase === "live") {
      qris.phase = "failed";
      renderQris();
    }
  }

  async function simulate(btn) {
    if (!qris) return;
    setBusy(btn, true);
    const res = await request("POST", `/api/demo/staff/orders/${encodeURIComponent(qris.order.order_id)}/settle`);
    setBusy(btn, false);
    if (res.ok) handleView(res.data);
    else if (!isAuthError(res.error)) setStatus(res.error.message);
  }

  async function switchToCash(btn, input) {
    if (!qris || qris.cashBusy) return;
    const id = qris.order.order_id;
    const intent = `counter-cash:${id}`;
    // after a lost answer the same body goes again with the same key (a replay, never twice)
    const body = qris.cashSent || { amount_received: parseAmount(input.value), expected_total: qris.order.total };
    qris.cashBusy = true;
    setBusy(btn, true);
    const res = await request("POST", `/api/staff/orders/${encodeURIComponent(id)}/switch-to-cash`, {
      body,
      idempotencyKey: IntentKeys.get(intent),
    });
    setBusy(btn, false);
    if (!qris || qris.order.order_id !== id) return;
    qris.cashBusy = false;
    if (res.ok) {
      IntentKeys.done(intent);
      const order = qris.order;
      closeQris();
      cashSuccess(order, res.data);
      return;
    }
    if (isAuthError(res.error)) return;
    if (isLostAnswer(res.error) || res.error.code === "IDEMPOTENCY_IN_PROGRESS") {
      // the cash may be recorded: the amount stays as sent, the change is held, and the next
      // press (or the order.paid event) replays the same request for the change figure
      qris.cashSent = body;
      input.disabled = true;
      for (const tile of qrisBody.querySelectorAll(".ks-tiles button")) tile.disabled = true;
      const change = qrisBody.querySelector(".ks-change");
      if (change) ctx.renderChange(change, { kind: "hold" });
      setCashStatus(COPY.cashUnknown);
      if (qris.paidSeen && !qris.replayed) {
        // order.paid came while the answer was lost: one replay brings the change figure
        qris.replayed = true;
        switchToCash(btn, input);
        return;
      }
      announce(COPY.cashUnknown, { assertive: true });
      return;
    }
    if (res.error.code === "IDEMPOTENCY_KEY_REUSED") IntentKeys.clear(intent);
    if (res.error.code === "ORDER_ALREADY_PAID") {
      paidDuring(id);
      return;
    }
    renderQris(res.error.message);
  }

  /** The status line of the cash phase, set without rebuilding the typed amount. */
  function setCashStatus(text) {
    let el = qrisBody.querySelector(".ks-qris-status");
    if (!el) {
      el = h("p", { class: "ks-qris-status", role: "status" });
      put(qrisBody, el);
    }
    el.textContent = text;
  }

  async function paidDuring(id) {
    announce(COPY.qrisPaidDuring, { assertive: true });
    const res = await request("GET", `/api/staff/orders/${encodeURIComponent(id)}`, { background: true });
    if (res.ok) qrisPaid(res.data);
  }

  byId("ks-qris-cancel-confirm").addEventListener("click", async (ev) => {
    if (!qris) return;
    const btn = ev.currentTarget;
    const id = qris.order.order_id;
    const intent = `counter-cancel:${id}`;
    qris.cancelling = true;
    setBusy(btn, true);
    const res = await request("POST", `/api/staff/orders/${encodeURIComponent(id)}/cancel`, { idempotencyKey: IntentKeys.get(intent) });
    setBusy(btn, false);
    closeDialog("ks-qris-cancel");
    if (res.ok) {
      IntentKeys.done(intent);
      closeQris();
      toast(COPY.qrisCancelled);
      return;
    }
    if (qris) qris.cancelling = false;
    if (isAuthError(res.error)) return;
    if (res.error.code === "ORDER_ALREADY_PAID") {
      paidDuring(id);
      return;
    }
    setStatus(res.error.message);
  });

  qrisDialog.addEventListener("pm:countdown-expired", () => {
    if (qris && qris.phase === "live") {
      const btn = qrisActions.querySelector("button");
      if (btn) checkQris(btn);
    }
  });

  function qrisPaid(order) {
    if (!qris) return;
    closeQris();
    takeawaySuccess(order, null);
  }

  // ---------------------------------------------------------------- success
  function cashSuccess(order, cash) {
    takeawaySuccess(order, cash);
  }

  function takeawaySuccess(order, cash) {
    const t = totals();
    const receiptTotals = [["Subtotal", t.subtotal]];
    if (menu.outlet.tax_rate_bp > 0) receiptTotals.push([`Pajak (${percentLabel(menu.outlet.tax_rate_bp)})`, t.tax]);
    if (menu.outlet.service_rate_bp > 0) receiptTotals.push([`Biaya layanan (${percentLabel(menu.outlet.service_rate_bp)})`, t.service]);
    receiptTotals.push([L.total, order.total]);
    const lines = Array.isArray(order.items) && order.items.length ? order.items : [];
    cart.splice(0, cart.length);
    amountInput.value = "";
    if (nickInput) nickInput.value = "";
    quoteNotice = null;
    renderCart();
    panel.classList.add("is-success");
    showSuccess(successSection, {
      mode: "takeaway",
      orderId: order.order_id,
      queueCode: (cash && cash.queue_code) || order.queue_code || "",
      total: order.total,
      received: cash ? cash.amount_received : null,
      change: cash ? cash.change_due : null,
      place: L.service_mode.takeaway,
      nickname: order.nickname,
      demo: Boolean(data.demo),
      labels: L,
      offset: ctx.offset,
      onNext: newOrder,
      receipt: {
        outlet: data.outlet_name,
        method: cash || order.payment_method === "cash" ? L.method.cash : L.method.qris,
        lines,
        totals: receiptTotals,
      },
    });
  }

  function newOrder() {
    successSection.hidden = true;
    clear(successSection);
    panel.classList.remove("is-success");
    focusElement(search);
  }

  // ---------------------------------------------------------------- live updates
  async function refreshMenu({ ratesChanged = false } = {}) {
    const res = await request("GET", "/api/staff/menu", { background: true });
    if (!res.ok) return;
    const oldTax = menu.outlet.tax_rate_bp;
    const oldService = menu.outlet.service_rate_bp;
    menu = res.data;
    items = indexMenu(menu);
    for (const l of cart) {
      const entry = items.get(l.itemId);
      l.available = Boolean(entry && entry.item.available);
    }
    renderGrid();
    renderCart();
    if (ratesChanged || oldTax !== menu.outlet.tax_rate_bp || oldService !== menu.outlet.service_rate_bp) toast(COPY.taxChanged);
  }

  function onAvailability(d) {
    if (!d) return;
    if (d.item_id) {
      const entry = items.get(d.item_id);
      if (entry) entry.item.available = Boolean(d.available);
    }
    if (d.option_id) {
      for (const { item } of items.values()) for (const g of item.option_groups || []) for (const o of g.options) if (o.id === d.option_id) o.available = Boolean(d.available);
    }
    for (const l of cart) {
      const entry = items.get(l.itemId);
      const optionsOk = l.options.every((o) => {
        for (const g of (entry && entry.item.option_groups) || []) for (const x of g.options) if (x.id === o.id) return x.available;
        return true;
      });
      l.available = Boolean(entry && entry.item.available) && optionsOk;
    }
    renderGrid();
    renderCart();
  }

  function onOrderPaid(d) {
    if (!qris || !d) return;
    const id = (d.order && d.order.order_id) || (d.ticket && d.ticket.order_id);
    if (id !== qris.order.order_id) return;
    if (paidByCashSwitch()) return;
    if (d.order) qrisPaid(d.order);
    else paidDuring(id);
  }

  /**
   * The open order is paid while a cash switch of this screen is in flight or its answer was
   * lost: that cash paid it, and its own answer (or one replay of the same request) brings the
   * change to hand over, so no QRIS success is shown. True when the switch owns the outcome.
   */
  function paidByCashSwitch() {
    if (!qris || !(qris.cashBusy || qris.cashSent)) return false;
    qris.paidSeen = true;
    const btn = qrisActions.querySelector(".btn-primary");
    const input = qrisBody.querySelector("#ks-qris-amount");
    if (!qris.cashBusy && btn && input && !qris.replayed) {
      qris.replayed = true;
      switchToCash(btn, input);
    }
    return true;
  }

  function onPaymentChanged(d) {
    if (!qris || !d || d.order_id !== qris.order.order_id) return;
    if (d.payment_status === "paid" && paidByCashSwitch()) return;
    if (d.payment_status === "paid") paidDuring(qris.order.order_id);
    else if (d.payment_status === "failed") chargeFailed();
  }

  function onPaymentExpired(d) {
    if (qris && d && d.order_id === qris.order.order_id && qris.phase !== "cash") {
      qris.phase = "expired";
      renderQris();
    }
  }

  function onOrderCancelled(d) {
    if (qris && d && d.order_id === qris.order.order_id && !qris.cancelling) {
      qris.phase = "expired";
      renderQris();
    }
  }

  setMethod("cash");
  renderCart();
  applyFilter();

  return {
    focusSearch: () => {
      if (!panel.hidden) focusElement(successSection.hidden ? search : successSection.querySelector('[data-action="success-next"]'));
      fitCart();
    },
    onAvailability,
    refreshMenu,
    onOrderPaid,
    onPaymentChanged,
    onPaymentExpired,
    onOrderCancelled,
    onConnection: updatePay,
    cartCount: itemCount,
  };
}
