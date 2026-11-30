// Menu document (BUILD_SPEC 10.1 C0 to C3; 02 C0 to C3). The server renders the menu, one item
// sheet per item and the checkout view #keranjang; this module adds the local cart
// (pm_cart_<outlet>), the item sheets (live price, group rules, add or edit), the cart bar, the
// menu stream (sold out in place, outlet open or paused), the refetch timers of 6.5 rule 8, and
// the checkout: lines with steppers and an 8 s undo, the server quote (300 ms debounce, newest
// request wins), honest totals and order creation with one Idempotency-Key per cart intent (4.6
// "order-create:<hash>", reused on every retry, 02 4.7). 409 TOTAL_CHANGED shows C-01 with the
// new total, 409 ITEM_SOLD_OUT shows C-02 with "Hapus" and substitutes: the server total always
// equals the total on the button, or no order exists. Imports are relative (9.8).

import { IntentKeys, request } from "../../ui/js/api.js";
import { connect } from "../../ui/js/sse.js";
import * as store from "../../ui/js/store.js";
import { hhmm, rupiah } from "../../ui/js/format.js";
import { now, setServerNow } from "../../ui/js/timeclock.js";
import { toast } from "../../ui/js/toast.js";
import { announce, clear, cloneTemplate, focusElement, h, qs, qsa } from "../../ui/js/dom.js";
import { closeDialog, init as initUi, openDialog, setBusy } from "../../ui/js/ui.js";
import { createRefetchTimers } from "./menu-timers.js";
import * as C from "./cart.js";
import { fmt, island } from "./text.js";
import { banner } from "./msg.js";

const data = island("pm-menu");
const T = data.copy || {};
let menu = data.menu;
const doc = qs("[data-menu-doc]");
const $ = (s, root = doc) => qs(s, root);
const $$ = (s, root = doc) => qsa(s, root);
const on = (el, type, fn) => el.addEventListener(type, fn);
const byId = (id) => document.getElementById(id);

if (menu && doc) start();

function start() {
  // The stored cart's age is checked on the server clock, so a phone clock that is hours off
  // never drops a cart silently (02 4.5 rule 3).
  setServerNow(menu.server_now);
  const o0 = menu.outlet;
  const off = o0.utc_offset_minutes;
  const cx = menu.context || {};
  const table = cx.kind === "table";
  const context = table ? { kind: "table", table_token: cx.table_token } : { kind: "counter", outlet_slug: o0.slug };
  const key = C.cartKey(o0.id);
  const valid = (c) => C.validCart(c, o0.id, now());
  const rendered = doc.dataset.readOnly === "true";
  let ro = rendered;
  const items = new Map();
  for (const c of menu.categories) for (const it of c.items) items.set(it.id, it);

  // ---- cart storage (02 4.5 rules 1 to 5); a cart follows its outlet to another table --------
  let cart = store.get(key, valid) || { v: 1, outlet_id: o0.id, context, service_mode: table ? "dine_in" : "takeaway", lines: [], updated_at: now() };
  if (JSON.stringify(cart.context) !== JSON.stringify(context)) {
    if (cart.lines.length && table) toast(fmt(T.cart_moved, { meja: cx.table_label }));
    cart = { ...cart, context, service_mode: table ? cart.service_mode : "takeaway" };
  }
  const save = (next) => {
    store.set(key, (cart = next));
    paintCart();
  };
  const cartWith = (patch) => save({ ...cart, ...patch, updated_at: now() });
  store.subscribe(key, (v) => {
    if (!v) return;
    cart = v;
    paintCart();
    refresh();
  }, valid);
  if (!store.isPersistent()) banner($(".menu-banners").appendChild(h("div")), T.no_storage, [], "warning");

  // ---- cart bar and "n di keranjang" ------------------------------------------------------------
  const bar = $("[data-cart-bar]");
  const sum = $("[data-cart-summary]");
  const cells = $$("[data-cell]");
  function paintCart() {
    const n = C.portions(cart);
    if (sum) {
      sum.textContent = fmt(T.summary, { n, rupiah: rupiah(C.estimate(cart)) });
      sum.parentNode.hidden = ro;
    }
    bar.hidden = !ro && !n;
    lift();
    // Every card says how many portions of it the cart holds, whatever their options (02 C1).
    const per = C.perItem(cart);
    for (const cell of cells) {
      const k = per.get(cell.dataset.cell);
      const p = $("[data-in-cart]", cell);
      if (!k) p?.remove();
      else (p || $(".item-card-body", cell).appendChild(h("p", { class: "item-card-meta", "data-in-cart": true }))).textContent = fmt(T.in_cart, { n: k });
    }
  }
  // A toast rises right above the bottom bar on screen wherever that bar rests (above the footer
  // at the end of the page too), never over its button (10.0, HCI-F02): #toast-region moves into
  // the bar (customer.css places it there), back to the body while no bar shows.
  const tr = byId("toast-region");
  function lift() {
    const to = [$(".checkout-bar"), bar, document.body].find((b) => b.getClientRects().length);
    if (tr && tr.parentNode !== to) to.append(tr);
  }
  let addT;
  function add(line, replace = null) {
    const old = cart.lines.find((l) => l.key === replace);
    const same = cart.lines.find((l) => l.key === line.key && l !== old);
    const next = C.portions(cart) - (old ? old.qty : 0) + line.qty <= C.MAX_PORTIONS && C.putLine(cart, line, now(), replace);
    if (!next) return toast(next === null ? T.max_lines : T.max_total);
    save(next);
    if (same && same.qty + line.qty > C.MAX_QTY) toast(T.max_qty);
    else {
      addT = toast(fmt(T.added, { menu: line.name }), { announce: false });
      announce(fmt(T.sr_cart, { n: C.portions(cart), rupiah: rupiah(C.estimate(cart)) }));
    }
    refresh();
    return true;
  }

  // ---- item sheets (10.1 C2): defaults from the server markup, sold-out options marked -----------
  const qtyOf = (v) => Math.max(1, Math.min(C.MAX_QTY, Math.trunc(v) || 1));
  let editing;
  const sheetOf = (id) => byId(`sheet-${id}`);
  function paintSheet(sheet) {
    const r = { item: items.get(sheet.id.slice(6)), extra: 0, ids: [], labels: [], missing: "" };
    for (const fs of $$("[data-group]", sheet)) {
      const { min, max, label } = fs.dataset;
      const picked = $$("input:checked", fs).filter((i) => i.value);
      const full = max > 1 && picked.length >= max;
      for (const i of picked) {
        r.extra += Number(i.dataset.delta);
        r.ids.push(i.value);
        r.labels.push(i.dataset.label);
      }
      if (max > 1) for (const i of $$("input", fs)) i.disabled = !i.checked && (i.dataset.sold === "1" || full);
      const err = $("[data-group-error]", fs);
      err.hidden = !full;
      err.textContent = full ? fmt(T.max_reached, { n: max, grup: label }) : "";
      if (!r.missing && picked.length < min) r.missing = fmt(min === max ? T.hint_one : T.hint_min, { n: min, grup: label });
    }
    r.qty = qtyOf($(".stepper-value", sheet).value);
    r.note = $("textarea", sheet).value.trim().slice(0, 120) || null;
    const blocked = !r.item.available || ro;
    const cta = $("[data-action=sheet-add]", sheet);
    $(".btn-label", cta).textContent = !r.item.available ? T.sold_cta : ro ? T.closed_cta
      : `${editing ? T.save : T.add} · ${rupiah((r.item.price + r.extra) * r.qty)}`;
    cta.disabled = blocked || Boolean(r.missing);
    $("[data-sheet-hint]", sheet).textContent = blocked ? "" : r.missing;
    return r;
  }
  function openSheet(id, opener, edit = null) {
    const sheet = sheetOf(id);
    if (!sheet) return;
    const line = (editing = edit) && cart.lines.find((l) => l.key === edit);
    for (const i of $$("[data-group] input", sheet)) {
      i.disabled = i.dataset.sold === "1";
      i.checked = !line ? i.defaultChecked && !i.disabled : i.value ? line.option_ids.includes(i.value)
        : !$$("input", i.closest("fieldset")).some((x) => line.option_ids.includes(x.value));
    }
    $(".stepper-value", sheet).value = line ? line.qty : 1;
    $("textarea", sheet).value = line?.note || "";
    initUi(sheet);
    paintSheet(sheet);
    openDialog(sheet.id, opener);
  }
  for (const type of ["input", "change"]) {
    on(doc, type, (ev) => {
      const sheet = ev.target.closest("dialog.sheet");
      if (sheet) paintSheet(sheet);
    });
  }
  on(doc, "click", (ev) => {
    const t = ev.target.closest("[data-action]");
    const a = t?.dataset.action;
    const it = items.get(t?.dataset.itemId);
    if (a === "cat") {
      pin = now();
      mark(t.dataset.cat);
    }
    if (a === "open-item") openSheet(t.dataset.itemId, t);
    if (a === "edit-line") openSheet(t.dataset.itemId, t, t.closest("[data-line]").dataset.key);
    if (a === "add-item" && it.available && !ro) {
      if (it.option_groups.length) openSheet(it.id, t);
      else add(C.lineOf(it));
    }
    if (a === "sheet-add") {
      const sheet = t.closest("dialog");
      const r = paintSheet(sheet);
      if (!t.disabled && add(C.lineOf(r.item, r.ids, r.labels, r.note, r.qty, r.extra), editing) === true) closeDialog(sheet);
    }
    if (/-cart$/.test(a)) {
      ev.preventDefault();
      if (a === "close-cart") return close();
      history.pushState({ cart: 1 }, "", "#keranjang");
      show(true);
    }
  });

  // ---- live menu: availability and outlet state (02 C1 realtime) ----------------------------------
  function setItem(id, ok) {
    const it = items.get(id);
    const card = $(`[data-cell="${id}"] .item-card`);
    if (!it || !card || it.available === ok) return;
    it.available = ok;
    card.classList.toggle("is-soldout", !ok);
    // The "Habis hari ini" chip sits before the (now disabled) add button, as rendered (10.1 C1).
    const btn = $("[data-action=add-item]", card);
    const chip = byId(`${id}-soldout`);
    if (!ok && !chip) $(".item-card-foot", card).insertBefore(h("span", { id: `${id}-soldout` }, cloneTemplate("tpl-soldout")), btn);
    if (ok && chip) chip.remove();
    if (btn) {
      btn.disabled = !ok;
      btn[ok ? "removeAttribute" : "setAttribute"]("aria-describedby", `${id}-soldout`);
    }
    if (sheetOf(id).open) paintSheet(sheetOf(id));
    if (!ok) announce(fmt(T.sold_now, { menu: it.name }));
  }
  function setOption(id, ok) {
    for (const i of $$(`[data-group] input[value="${id}"]`)) {
      if ((i.dataset.sold === "1") !== ok) continue;
      i.dataset.sold = ok ? "" : "1";
      i.disabled = !ok;
      if (!ok) i.checked = false;
      $(".opt-name", i.parentNode).textContent = ok ? i.dataset.label : `${i.dataset.label} · ${T.sold_suffix}`;
      if (i.closest("dialog").open) paintSheet(i.closest("dialog"));
    }
  }
  // Opening or closing renders the page again (the server words the next opening day and time);
  // a pause and its end change the page in place, the cart stays (02 C0 states).
  const paused = $("[data-banner=paused]");
  const info = $("[data-bar-info]");
  function applyOutlet(o) {
    const next = !o.is_open || o.ordering_paused;
    if (o.is_open !== o0.is_open || (!next && rendered)) return location.reload();
    paused.hidden = !o.is_open || !o.ordering_paused;
    $("[data-until]", paused).textContent = o.paused_until ? fmt(T.until, { jam: hhmm(o.paused_until, off) }) : "";
    if (next !== ro) {
      doc.classList.toggle("is-read-only", (ro = next));
      toast(ro ? T.paused_started : T.paused_resumed);
      for (const s of $$("dialog.sheet[open]")) paintSheet(s);
      info.hidden = !ro;
      info.textContent = ro ? T.bar_paused : "";
    }
    const qris = $('input[name="payment_method"][value="qris"]');
    if (qris && (qris.disabled = !o.qris_available)) qris.checked = false;
    paintCart();
    timers.update(o);
    refresh();
  }
  // A `menu` event refetches the snapshot (6.4). The cards and sheets are the server's markup, so
  // a snapshot newer than the last one whose items differ beyond availability (10.2 S5: archive,
  // restore, a price, a name, options) renders the page again, like an opening or closing does
  // (applyOutlet): an archived item leaves an open menu, and a restored one comes back, within
  // one event (10.2 S5 AC). The cart stays (02 4.5). The checkout view is never pulled away (its
  // quote already prices every change, 13.2-4): going back to the menu fetches a snapshot, which
  // renders it then. A snapshot older than the page (the worker's cached copy) changes nothing.
  const base = `/api/outlets/${o0.slug}`;
  const live = connect({
    url: `${base}/events`,
    snapshotUrl: `${base}/menu${table ? `?table_token=${encodeURIComponent(cx.table_token)}` : ""}`,
    initial: menu,
    pollMs: 15e3,
    utcOffsetMinutes: off,
    // A snapshot (reconnect, `menu` event, timers) brings what the events may have missed.
    onSnapshot: (snap) => {
      if (snap.outlet.id !== o0.id) return;
      if (!open && snap.rendered_at > menu.rendered_at && C.shape(snap) !== C.shape(menu)) return location.reload();
      for (const c of snap.categories) {
        for (const it of c.items) {
          setItem(it.id, it.available);
          for (const g of it.option_groups) for (const o of g.options) setOption(o.id, o.available);
        }
      }
      menu = { ...snap, categories: menu.categories };
      applyOutlet(menu.outlet);
    },
    events: {
      availability: (d) => {
        for (const x of d.items || []) setItem(x.id, x.available);
        for (const x of d.options || []) setOption(x.id, x.available);
        refresh();
      },
      outlet: (d) => applyOutlet((menu.outlet = { ...menu.outlet, ...d })),
      menu: () => live.refresh(),
    },
  });
  const timers = createRefetchTimers({ now, refetch: () => live.refresh() });

  // ---- category chips: anchor links plus scroll spy (10.1 C1) --------------------------------------
  // The current chip is the last section whose top passed under the sticky bars; a tapped chip
  // is current at once and stays so while its jump settles (a short last section may never
  // reach the top). The chip row scrolls sideways only, never the page.
  const chips = $$("[data-cat]");
  const sections = $$("[data-section]");
  let pin = 0;
  let cur;
  function mark(cat) {
    if (cat === cur) return;
    cur = cat;
    for (const c of chips) {
      if (c.dataset.cat !== cat) c.removeAttribute("aria-current");
      else {
        c.setAttribute("aria-current", "true");
        const n = c.parentNode;
        n.scrollLeft = c.offsetLeft - (n.clientWidth - c.offsetWidth) / 2;
      }
    }
  }
  on(window, "scroll", () => {
    const s = sections.filter((x) => x.getBoundingClientRect().top < 160).pop() || sections[0];
    if (s && now() - pin > 800) mark(s.id.slice(4));
  });

  // ---- C3 checkout #keranjang ---------------------------------------------------------------------------
  const view = $("[data-checkout]");
  const form = $("[data-checkout-form]");
  const list = $("[data-cart-lines]");
  const msg = $("[data-checkout-msg]");
  const slot = $("[data-totals-slot]");
  const cta = $("[data-action=submit-order]");
  const label = $(".btn-label", cta);
  const wait = $("[data-wait]");
  const nick = $("#nickname");
  const title = document.title;
  let quote, ctrl, failed, quoting, busy, timer, y = 0, open = false;
  const prefs = store.get(C.PREFS_KEY, (p) => p?.v === 1) || {};
  const radio = (name, value) => $(`input[name="${name}"][value="${value}"]`);
  const picked = (name) => ($(`input[name="${name}"]:checked`) || {}).value;
  if (nick) nick.value = String(prefs.nickname || "").slice(0, 20);
  for (const r of [radio("payment_method", prefs.last_payment_method), radio("service_mode", cart.service_mode)]) {
    if (r && !r.disabled) r.checked = true;
  }
  const body = () => ({ context, service_mode: picked("service_mode") || "takeaway", lines: C.toInputs(cart), menu_version: menu.menu_version });
  const say = (text, actions, kind) => banner(msg, text, actions, kind);
  function refresh() {
    if (!open) return;
    render();
    requote(300);
  }

  // The view is history-aware, so Android back returns to the menu.
  function show(inCart) {
    if (inCart === open) return;
    if ((open = inCart)) {
      y = window.scrollY;
      addT?.dismiss();
    }
    view.hidden = !inCart;
    $("[data-view=menu]").hidden = inCart;
    doc.classList.toggle("in-checkout", inCart);
    document.title = inCart ? `${T.cart_title} · ${o0.display_name}` : title;
    window.scrollTo(0, inCart ? 0 : y);
    lift();
    if (!inCart) {
      // Back on the menu, focus goes to the cart bar's button, else to the first category chip
      // (empty cart, ordering paused), else to the menu's heading (no category at all), never
      // to the body (02 2.5). The snapshot renders a menu that changed meanwhile.
      live.refresh();
      focusElement([$(".btn", bar), chips[0], $("#menu h1")].find((el) => el?.getClientRects().length));
      return ctrl?.abort();
    }
    render();
    requote(0);
    focusElement($("#keranjang"));
  }
  // A history step to a #cat- entry clears focus right after popstate (the browser's fragment
  // step), so the view changes one task later and the focus it sets stays (02 2.5).
  on(window, "popstate", () => setTimeout(show, 0, location.hash === "#keranjang"));
  function close() {
    if (history.state?.cart) return history.back();
    history.replaceState(null, "", location.pathname + location.search);
    show(false);
  }

  function render() {
    const pend = cart.pending_order;
    $("[data-cart-empty]").hidden = cart.lines.length > 0;
    form.hidden = !cart.lines.length;
    $("[data-pending]").hidden = !pend;
    // A pending order locks the lines and choices (still read aloud, shown dimmed) and hides
    // "Tambah Menu Lain", which could not reach that order; the bar's one primary button,
    // "Lanjutkan Pembayaran", stays live (02 C3, AC-C3-06).
    $("[data-lock]").disabled = !!pend;
    $("[data-lock] > a").hidden = !!pend;
    clear(list);
    cart.lines.forEach((l, i) => {
      const li = cloneTemplate("tpl-line");
      const input = $(".stepper-value", li);
      const edit = $("[data-action=edit-line]", li);
      li.dataset.key = l.key;
      $("[data-name]", li).textContent = l.name;
      $("[data-opts]", li).textContent = l.labels.join(", ");
      $("[data-note]", li).textContent = l.note ? fmt(T.note_line, { catatan: l.note }) : "";
      input.id = `line-${i}-qty`;
      input.value = l.qty;
      input.setAttribute("aria-label", l.name);
      for (const b of $$("[data-step]", li)) b.setAttribute("aria-controls", input.id);
      $('[data-step="1"]', li).setAttribute("aria-label", fmt(T.step_up, { menu: l.name }));
      edit.setAttribute("aria-label", `${edit.textContent} ${l.name}`);
      edit.dataset.itemId = l.item_id;
      list.append(li);
    });
    initUi(list);
    paintQuote();
  }
  function paintQuote() {
    const t = quote?.totals;
    for (const li of $$("[data-line]", list)) {
      const l = cart.lines.find((x) => x.key === li.dataset.key);
      const q = quote?.lines.find((x) => x.key === li.dataset.key);
      const alert = $("[data-alert]", li);
      if (!l) continue;
      $("[data-line-total]", li).textContent = rupiah(q ? q.line_total : (l.price + l.extra) * l.qty);
      alert.textContent = !q ? "" : !q.available
        ? fmt(String(q.unavailable_reason).startsWith("option") ? T.option_gone : T.line_gone, { menu: l.name })
        : q.price_changed_from != null ? fmt(T.price_line, { menu: l.name, baru: rupiah(q.unit_price), lama: rupiah(q.price_changed_from) }) : "";
      alert.hidden = !alert.textContent;
    }
    // The totals block of the server template: subtotal, tax, service, the QRIS fee, the total.
    const dl = cloneTemplate("tpl-totals");
    [[fmt(T.subtotal, { n: t ? t.item_count : C.portions(cart) }), t ? t.subtotal : C.estimate(cart)],
      t?.tax && [t.tax.label, t.tax.amount], t?.service && [t.service.label, t.service.amount]].forEach((v, i) => {
      const row = $(`[data-row="${i}"]`, dl);
      if (!v) return row.remove();
      row.firstChild.textContent = v[0];
      row.lastChild.textContent = rupiah(v[1]);
    });
    $("[data-total]", dl).textContent = rupiah(t ? t.total : C.estimate(cart));
    $("[data-estimate]", dl).hidden = !!t;
    clear(slot).append(dl);
    paint();
  }

  // The pay button shows one honest state at a time (10.1 C3).
  function paint() {
    doc.classList.toggle("is-offline", !navigator.onLine);
    lift();
    if (busy) return;
    const pay = picked("payment_method");
    const [text, act] = cart.pending_order ? [T.cta_resume, "resume"]
      : ro ? [T.closed_cta]
      : !navigator.onLine ? [T.cta_offline]
      : quoting ? [T.cta_counting]
      : failed || !quote ? [T.cta_requote, "requote"]
      : !quote.all_available ? [T.cta_fix, "fix"]
      : !pay ? [T.cta_choose, "choose"]
      : [fmt(pay === "qris" ? T.cta_qris : T.cta_cash, { rupiah: rupiah(quote.totals.total) }), "submit"];
    label.textContent = text;
    cta.disabled = !act;
    cta.dataset.mode = act;
  }
  function requote(ms) {
    clearTimeout(timer);
    quoting = true;
    paint();
    timer = setTimeout(runQuote, ms);
  }
  async function runQuote() {
    ctrl?.abort();
    if (!cart.lines.length) {
      quoting = false;
      quote = null;
      return paint();
    }
    const mine = (ctrl = new AbortController());
    slot.ariaBusy = "true";
    // 02 2.6: a quote still running at 3 s says what it is doing (the live wait line); the
    // request's own 10 s timeout then ends in the requote banner and "Hitung Ulang Total".
    const slowQ = setTimeout(() => busy || (wait.textContent = T.quote_slow), 3e3);
    const res = await request("POST", "/api/orders/quote", { body: body(), signal: mine.signal });
    clearTimeout(slowQ);
    if (mine.signal.aborted) return;
    if (!busy) wait.textContent = "";
    slot.ariaBusy = null;
    quoting = false;
    failed = !res.ok && (!res.status || res.status >= 500);
    quote = res.ok ? res.data : null;
    if (!res.ok) say(failed ? T.quote_error : res.error.message, [], failed ? "info" : "danger");
    else if (!quote.all_available) soldOut();
    else clear(msg);
    if (res.ok) announce(fmt(T.total_now, { rupiah: rupiah(quote.totals.total) }));
    paintQuote();
  }

  // C-02: sold-out lines get "Hapus" and up to two substitutes each.
  function soldOut(err) {
    const gone = quote ? quote.lines.filter((q) => !q.available) : [];
    const actions = [];
    for (const q of gone) {
      const l = cart.lines.find((x) => x.key === q.key);
      if (!l) continue;
      actions.push([fmt(T.remove_item, { menu: l.name }), () => removeLine(l.key, false)]);
      for (const sub of (quote.substitutes[l.item_id] || []).slice(0, 2)) {
        actions.push([fmt(T.substitute, { menu: sub.name, rupiah: rupiah(sub.price) }), () => {
          removeLine(l.key, false);
          const it = items.get(sub.id);
          if (sub.has_groups || !it) openSheet(sub.id, cta);
          else save(C.putLine(cart, C.lineOf(it), now()) || cart);
          render();
        }, false]);
      }
    }
    actions.push([T.other_menu, close, false]);
    const one = gone.length === 1 && cart.lines.find((x) => x.key === gone[0].key);
    say(err ? err.message : one ? fmt(T.sold_msg, { menu: one.name }) : T.sold_msg_any, actions);
  }
  function removeLine(lineKey, undo = true) {
    const at = cart.lines.findIndex((l) => l.key === lineKey);
    const line = cart.lines[at];
    // Focus stays in the list: on the line now at that place, or on the heading (02 2.5).
    const put = (lines) => {
      cartWith({ lines });
      render();
      requote(300);
      focusElement($$("[data-line]", list)[at] || $("#keranjang"));
    };
    if (!line) return;
    put(cart.lines.filter((l) => l !== line));
    if (undo) {
      toast(fmt(T.removed, { menu: line.name }), {
        timeoutMs: 8e3,
        action: { label: T.undo, onClick: () => put([...cart.lines.slice(0, at), line, ...cart.lines.slice(at)]) },
      });
    }
  }

  on(list, "change", (ev) => {
    const li = ev.target.closest("[data-line]");
    if (!li || !ev.target.classList.contains("stepper-value")) return;
    const qty = qtyOf(ev.target.value);
    cartWith({ lines: cart.lines.map((l) => (l.key === li.dataset.key ? { ...l, qty } : l)) });
    paintQuote();
    requote(300);
  });
  on(list, "pm:stepper-remove", (ev) => removeLine(ev.target.closest("[data-line]").dataset.key));
  on(view, "change", (ev) => {
    const { name, value } = ev.target;
    if (name === "payment_method") $("[data-pay-error]").hidden = true;
    if (name === "service_mode") cartWith({ service_mode: value });
    paint();
  });
  on(window, "online", paint);
  on(window, "offline", () => {
    paint();
    announce(T.offline);
  });
  on(form, "submit", (ev) => {
    ev.preventDefault();
    const act = cta.dataset.mode;
    if (act === "resume") location.assign(`/pesanan/${cart.pending_order.t}`);
    if (act === "requote") requote(0);
    if (act === "fix") focusElement(msg);
    if (act === "submit") submit();
    if (act === "choose") {
      $("[data-pay-error]").hidden = false;
      const r = $('input[name="payment_method"]:not(:disabled)');
      if (r) r.focus();
    }
  });

  // Order creation (02 4.7): the same key on every retry of one cart intent.
  async function submit() {
    const b = { ...body(), nickname: nick?.value.trim() || null, payment_method: picked("payment_method"), expected_total: quote.totals.total };
    const intent = `order-create:${C.hash(JSON.stringify(b))}`;
    const qris = b.payment_method === "qris";
    const slow =[[3e3, qris ? T.wait_qris : T.wait_cash], [1e4, T.wait_long]].map(([ms, text]) => setTimeout(() => { wait.textContent = text; }, ms));
    busy = true;
    label.textContent = qris ? T.busy_qris : T.busy_cash;
    setBusy(cta, true);
    form.ariaBusy = "true";
    const res = await request("POST", "/api/orders", { body: b, idempotencyKey: IntentKeys.get(intent), timeoutMs: 3e4 });
    slow.forEach(clearTimeout);
    wait.textContent = "";
    busy = false;
    setBusy(cta, false);
    form.ariaBusy = null;
    const e = res.error || {};
    const c = e.code;
    // A timeout or a retryable answer keeps the key; a final answer frees it.
    if (res.ok || (res.status && !e.retryable)) IntentKeys.done(intent);
    if (res.ok) {
      const d = res.data;
      // AC-C8-01: the history entry exists before the browser leaves for the order page.
      store.set(C.HISTORY_KEY, C.historyWith(store.get(C.HISTORY_KEY), d.order));
      store.set(C.PREFS_KEY, { ...prefs, v: 1, last_payment_method: b.payment_method, nickname: b.nickname || undefined });
      cartWith({ pending_order: { t: d.public_token, at: now() } });
      return location.assign(d.order_url);
    }
    if (c === "IDEMPOTENCY_IN_PROGRESS") return setTimeout(submit, 1e3);
    if (e.details?.quote) quote = e.details.quote;
    paintQuote();
    const again = () => {
      clear(msg);
      submit();
    };
    const cash = () => {
      radio("payment_method", "cash").checked = true;
      clear(msg);
      paint();
    };
    // C-01, C-03 and C-04, QRIS down, network: what happened, the money, the next step.
    if (c === "ITEM_SOLD_OUT") soldOut(e);
    else if (c === "TOTAL_CHANGED") say(e.message, [[fmt(T.confirm_total, { rupiah: rupiah(quote.totals.total) }), again], [T.back_to_cart, () => clear(msg), false]]);
    else if (/RATE_LIMITED|UNPAID/.test(c)) say(e.message, [[T.my_orders, () => location.assign("/riwayat")]]);
    else if (c === "QRIS_UNAVAILABLE") say(e.message, [[T.cash_instead, cash]]);
    else say(e.message, !res.status || e.retryable ? [[T.send_again, again]] : []);
    focusElement(msg);
    paint();
  }

  if (ro) doc.classList.add("is-read-only");
  paintCart();
  timers.update(menu.outlet);
  if (location.hash === "#keranjang") show(true);
}
