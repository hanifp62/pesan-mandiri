// Order document /pesanan/{token} (BUILD_SPEC 10.1 C4 to C7, 11.6; 02 C4 to C7). The server
// renders the current state; this module follows the order stream (6.4, version mode): the
// paid transition and every tracking step change in place, so audio unlocked on this page
// survives them (02 1.2); any other state change, and a change that only the server paints (a
// refund marked done on a final page), reloads the page (order-state.js decides).
// It also runs the C4 actions (check, save image, switch, cancel, demo), the C5 wake lock and
// extension, the C6 ready call (phone_ready, vibration, repeats at +30 s and +90 s, 3 plays at
// most), the optional notification, "Hapus Nama dari Pesanan Ini", and the C7 recovery.

import { IntentKeys, request } from "../../ui/js/api.js";
import { connect } from "../../ui/js/sse.js";
import * as store from "../../ui/js/store.js";
import { hhmm, rupiah } from "../../ui/js/format.js";
import { now } from "../../ui/js/timeclock.js";
import { toast } from "../../ui/js/toast.js";
import { announce, clear, cloneTemplate, focusElement, h, qs, qsa } from "../../ui/js/dom.js";
import { closeDialog, setBusy } from "../../ui/js/ui.js";
import * as audio from "../../ui/js/audio.js";
import { keepAwake, onWakeLockChange, release } from "../../ui/js/wakelock.js";
import { actionText, needsReload, orderState, staleView, tableGone } from "./order-state.js";
import { HISTORY_KEY, PREFS_KEY, cartKey, historyWith } from "./keys.js";
import { fromOrderLines } from "./restore.js";
import { fmt, island } from "./text.js";
import { banner } from "./msg.js";

const data = island("pm-order");
const T = data.copy || {};
let order = data.order;
const doc = qs("[data-order-doc]");

if (order && doc) start();

function start() {
  const $ = (s) => qs(s, doc);
  const on = (el, type, fn, opts) => el.addEventListener(type, fn, opts);
  const token = order.public_token;
  const off = order.outlet.utc_offset_minutes;
  const base = `/api/orders/${token}`;
  let state = doc.dataset.orderState;
  const prefs = () => store.get(PREFS_KEY, (p) => p?.v === 1) || { v: 1 };
  const setPrefs = (patch) => store.set(PREFS_KEY, { ...prefs(), ...patch, v: 1 });
  const clock = (ms) => hhmm(ms, off);

  // The order stays findable from /riwayat (also a counter order opened from the cashier's QR).
  const remember = (o) => store.set(HISTORY_KEY, historyWith(store.get(HISTORY_KEY), o));
  remember(order);

  // 02 4.5 rule 5: the cart is cleared once the order is paid; a final unpaid state frees it.
  function syncCart(s) {
    const key = cartKey(s.outlet.id);
    const cart = store.get(key);
    if (cart?.pending_order?.t !== token) return;
    if (s.payment_status === "paid" || s.payment_status === "refunded") store.remove(key);
    else if (orderState(s).startsWith("final-")) store.set(key, { ...cart, pending_order: undefined });
  }
  syncCart(order);

  // At most three stream-driven reloads per 30 s, so a flapping state never loops (sessionStorage
  // guard); a reload after the customer's own action (`user`) always runs and starts the count
  // again, so a chain of switches never leaves a stale page. The page this module reloaded moves
  // focus to its new heading, so the change is read (02 2.5).
  const rk = `pm_reload_${token}`;
  let last = {};
  try {
    last = JSON.parse(sessionStorage.getItem(rk)) || {};
  } catch (_) {
    // no storage or a broken entry: no guard and no focus move
  }
  if (Date.now() - last.at < 1e4) focusElement($("h1"));
  let behind = false;
  function reload(user) {
    const n = user ? 0 : Date.now() - last.at < 3e4 ? last.n + 1 : 1;
    try {
      sessionStorage.setItem(rk, JSON.stringify({ n, at: Date.now() }));
    } catch (_) {
      // reload anyway
    }
    if (n <= 3) return location.reload();
    // The guard held this reload, so the page is behind the order: a notice at the top of the
    // view says so once and offers the reload, which the customer's own tap always runs.
    if (behind) return;
    behind = true;
    const box = h("div");
    $("[data-view]:not([hidden])")?.prepend(box);
    announce(banner(box, T.stale, [[T.reload, () => reload(1), false]], "info"));
  }

  // A failed action: the message names what happened and what to do, in the current view.
  function say(err, actions = []) {
    const box = $("[data-view]:not([hidden]) [data-action-msg]");
    if (box && banner(box, err && actionText(order, err, T.qris_down), actions)) focusElement(box);
  }
  // With an intent, the POST carries its Idempotency-Key, kept only while a retry may still
  // succeed (02 4.7).
  async function post(btn, url, opts = {}, intent = "") {
    setBusy(btn, true);
    const res = await request("POST", url, intent ? { ...opts, idempotencyKey: IntentKeys.get(intent) } : opts);
    setBusy(btn, false);
    if (intent && (res.ok || (res.status && !res.error.retryable))) IntentKeys.done(intent);
    return res;
  }

  // ---- C6 tracking, in place --------------------------------------------------------------------
  const track = $("[data-view=track]");
  const stopBtn = $("[data-action=stop-sound]");
  const plays = [];
  let repeats = [];
  const chime = () => {
    if (audio.state() !== "running") return;
    audio.play("phone_ready");
    plays.push(Date.now());
  };
  const stopRepeats = () => {
    repeats.forEach(clearTimeout);
    repeats = [];
    if (stopBtn) stopBtn.hidden = true;
  };
  function readyCall(s) {
    announce(fmt(T.ready_alert, { kode: s.queue_code }), { assertive: true });
    // The ready banner and the green hero are the peak of the page (02 C6 peak 2): a customer who
    // scrolled down to the details gets them back in view (no move when already in view; a jump
    // instead of a glide under reduced motion). Focus stays where it is.
    $("[data-ready-banner]").scrollIntoView({
      block: "nearest", behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth",
    });
    stopRepeats();
    chime();
    audio.vibrate([200, 100, 200, 100, 400]);
    if (audio.state() === "running") {
      repeats = [3e4, 9e4].map((ms) => setTimeout(chime, ms));
      stopBtn.hidden = false;
    }
    if (document.hidden && window.Notification?.permission === "granted") {
      navigator.serviceWorker?.ready.then((reg) => reg.showNotification(fmt(T.notif_title, { kode: s.queue_code }), {
        body: T.notif_body, tag: `order-${token}`, renotify: true, data: { url: `/pesanan/${token}` },
      })).catch(() => {});
    }
  }
  function paintTrack(prev, s, status) {
    const code = s.queue_code || "";
    const rank = { queued: 0, preparing: 1, ready: 2, completed: 4 }[status];
    const times = [s.paid_at, s.preparing_at, s.ready_at, s.completed_at];
    const chip = $("[data-chip]");
    clear(chip).append(cloneTemplate(`tpl-chip-${status}`));
    $("[data-track-title]").textContent = T[`h_${status}`];
    const hero = $("[data-queue-hero]");
    hero.classList.toggle("is-ready", status === "ready");
    qs(".idb-hero-code", hero).textContent = code;
    $("[data-ready-banner]").hidden = status !== "ready";
    $("[data-ready-title]").textContent = fmt(T.ready_title, { kode: code });
    const ahead = $("[data-ahead]");
    ahead.hidden = rank > 1 || !Number.isFinite(s.ahead_count);
    ahead.textContent = ahead.hidden ? "" : s.ahead_count > 0 ? fmt(T.ahead, { n: s.ahead_count }) : T.ahead_zero;
    // The four steps (Lunas, Disiapkan, Siap Diambil, Selesai) with their times (10.1 C6).
    qsa("[data-steps] > li", doc).forEach((li, i) => {
      const st = i < rank || (!i && s.paid_at) ? "done" : i === rank ? "current" : "upcoming";
      const marker = qs(".step-marker", li);
      const label = qs(".step-label", li);
      const sr = qs(".sr-only", label);
      let time = qs("time", li);
      li.className = `step is-${st}`;
      if (st === "current") li.setAttribute("aria-current", "step");
      else li.removeAttribute("aria-current");
      clear(marker);
      if (st === "done") marker.append(cloneTemplate("tpl-check"));
      if (st === "done" && !sr) label.append(h("span", { class: "sr-only" }, ", selesai"));
      if (st !== "done" && sr) sr.remove();
      if (times[i] && !time) li.append((time = h("time", { class: "step-time" })));
      if (time) time.textContent = times[i] ? clock(times[i]) : "";
    });
    $("[data-notify]").hidden = status === "completed";
    $("[data-redundancy]").textContent = fmt(T.redundancy, { kode: code });
    $("[data-completed]").hidden = status !== "completed";
    $("[data-receipt]").hidden = !s.receipt_url;
    if (!s.nickname) for (const el of qsa("[data-nick], [data-forget]", doc)) el.remove();
    document.title = fmt(T.title_track, { status: chip.textContent.trim(), kode: code });
    const before = prev?.status;
    if (status === "ready" && before !== "ready") readyCall(s);
    else if (status === "ready" && prev.last_called_at !== s.last_called_at && plays.filter((t) => Date.now() - t < 12e4).length < 3) chime();
    else if (status === "preparing" && before === "queued") announce(fmt(T.sr_preparing, { kode: code }));
    if (status === "completed") {
      stopRepeats();
      release();
    }
  }
  function toTracking(prev, s, status) {
    const paid = $("[data-paid-banner]");
    if (!state.startsWith("tracking-")) {
      for (const v of qsa("[data-view=qris], [data-view=cash]", doc)) v.hidden = true;
      track.hidden = false;
      qs("[data-paid-text]", paid).textContent = s.payment_method === "qris" ? T.paid_qris : T.paid_cash;
      paid.hidden = false;
      // C5 kept the screen on for the cashier; C6 keeps it on only by choice (02 C6).
      setWake(Boolean(prefs().wake_lock_opt_in));
      audio.play("phone_paid");
      announce(fmt(T.paid_status, { kode: s.queue_code }));
      focusElement($("#track-title"));
    } else if (prev.status !== s.status) paid.hidden = true;
    paintTrack(prev, s, status);
  }

  // ---- the stream ---------------------------------------------------------------------------------
  function apply(s) {
    if (!s || s.public_token !== token) return;
    const prev = order;
    const next = orderState(s);
    order = s;
    syncCart(s);
    if (needsReload(state, next) || staleView(state, prev, s)) return reload();
    if (next.startsWith("tracking-")) toTracking(prev, s, next.slice(9));
    if (next === "qris-expiring") expiring();
    if (next === "cash-pending" && s.bill) {
      const cd = $("[data-countdown]");
      const text = $("[data-deadline-text]");
      cd.dataset.expiresAt = s.bill.expires_at;
      delete cd.dataset.expired;
      delete cd.dataset.announced;
      text.textContent = text.textContent.replace(/\d{2}\.\d{2}$/, clock(s.bill.expires_at));
    }
    state = next;
    doc.dataset.orderState = next;
  }
  const live = connect({
    url: `${base}/events`, snapshotUrl: base, initial: order, mode: "version", pollMs: 5e3,
    utcOffsetMinutes: off, onSnapshot: apply, events: { order: apply },
  });

  // ---- C4 and C5 timing ------------------------------------------------------------------------
  const payStatus = $("[data-pay-status]");
  const payNote = $("[data-pay-note]");
  const note = (text) => {
    payNote.textContent = text;
    payNote.hidden = false;
  };
  function expiring() {
    if (payStatus) payStatus.textContent = T.expiring;
    const block = $("[data-qr-block]");
    if (block) block.hidden = true;
  }
  on(doc, "pm:countdown-expired", (ev) => {
    if (ev.target.id === "qris-countdown") expiring();
    setTimeout(live.refresh, 1500);
  });
  if (state === "qris-creating") {
    setTimeout(() => {
      $("[data-creating-slow]").hidden = false;
    }, 1e4);
  }
  // Offline (02 C4, C5): the offline lines show (customer.css) and the manual check waits for
  // the network, its visible reason as its description (AC-C4-09; online that line is display
  // none and the button has no description). A line that only appears is not read, so going
  // offline announces the line of the view on screen (WCAG 4.1.3).
  const check = $("[data-action=check]");
  const net = (ev) => {
    const lost = !navigator.onLine;
    const line = $("[data-view]:not([hidden]) .when-offline");
    doc.classList.toggle("is-offline", lost);
    if (check) {
      check.disabled = lost;
      check[lost ? "setAttribute" : "removeAttribute"]("aria-describedby", "check-why");
    }
    if (ev && lost && line) announce(line.innerText);
  };
  for (const t of ["online", "offline"]) on(window, t, net);
  net();
  on(document, "visibilitychange", () => {
    if (document.visibilityState === "visible" && state === "qris-pending") note(T.dont_pay_twice);
  });
  // C5: "Tambah Waktu" opens 5 minutes before the deadline (the C4 two-minute warning is CSS on
  // the countdown's own warning state).
  const extend = $("[data-action=extend]");
  setInterval(() => {
    const b = order.bill;
    const left = b ? b.expires_at - now() : 0;
    if (extend && b) extend.disabled = !(b.extensions_left > 0 && left > 0 && left <= 3e5);
  }, 1e3);

  async function payment(btn, method) {
    const res = await post(btn, `${base}/payment`, { body: { method } }, `payment:${token}:${method}`);
    closeDialog(btn.closest("dialog"));
    if (res.ok) return reload(1);
    if (res.error.code !== "ORDER_ALREADY_PAID") return say(res.error);
    toast(method === "cash" ? T.already_paid_qris : T.already_paid_cash);
    live.refresh();
  }

  // ---- C7 recovery: never type the order again (AC-C7-01 to 03) ----------------------------------
  // `counter` (true only from a table that takes no more orders) restores the lines as a counter
  // takeaway order, whatever menu_url the page was rendered with.
  function restore(counter) {
    const o = order.outlet;
    const url = counter === true ? `/o/${o.slug}` : order.menu_url;
    const table = url.startsWith("/q/");
    store.set(cartKey(o.id), {
      v: 1, outlet_id: o.id, lines: fromOrderLines(order.lines), updated_at: now(),
      context: table ? { kind: "table", table_token: url.slice(3) } : { kind: "counter", outlet_slug: o.slug },
      service_mode: table ? order.service_mode : "takeaway",
    });
    location.assign(`${url}#keranjang`);
  }
  async function reorder(btn, method, expected) {
    const body = { payment_method: method, expected_total: expected };
    const res = await post(btn, `${base}/reorder`, { body, timeoutMs: 3e4 }, `reorder:${token}:${expected ?? "old"}`);
    if (res.ok) {
      remember(res.data.order);
      return location.assign(res.data.order_url);
    }
    const e = res.error;
    const quote = e.details?.quote;
    if (e.code === "TOTAL_CHANGED" && quote) {
      return say(e, [[fmt(T.confirm_total, { rupiah: rupiah(quote.totals.total) }), () => reorder(btn, method, quote.totals.total)]]);
    }
    if (e.code === "ITEM_SOLD_OUT") return say(e, [[T.back_to_cart, restore]]);
    if (tableGone(e.code)) return say(e, [[T.takeaway, () => restore(true)]]);
    // No answer (network or timeout): the order may exist, so the text promises nothing about it
    // and the same button retries with the same key (4.7).
    say(res.status ? e : { message: T.retry_error });
  }

  // ---- C6 panel: sound, notification, wake lock ---------------------------------------------------
  const soundBtn = $("[data-action=sound]");
  const soundState = $("[data-sound-state]");
  function paintSound() {
    if (!soundBtn) return;
    const st = audio.state();
    soundBtn.hidden = st === "unsupported";
    soundBtn.textContent = st === "running" ? T.sound_test : "vibrate" in navigator ? T.sound_enable : T.sound_enable_plain;
    soundState.textContent = st === "unsupported" ? T.sound_unsupported : st === "running" ? T.sound_on
      : prefs().sound_opt_in ? T.sound_locked : "";
  }
  audio.onStateChange(paintSound);
  paintSound();
  // A returning customer who enabled sound once gets it back on the first tap anywhere (02 C6).
  if (prefs().sound_opt_in) {
    for (const type of ["pointerdown", "keydown"]) on(document, type, audio.unlock, { capture: true, once: true });
  }
  const notifRow = $("[data-notif-row]");
  if (notifRow && window.Notification && navigator.serviceWorker) notifRow.hidden = false;
  const wake = $('input[name="wake"]');
  const wakeLine = $("[data-wake]");
  function setWake(keep) {
    if (wake) wake.checked = keep;
    if (keep) keepAwake("c6");
    else release();
  }
  onWakeLockChange((st) => {
    if (wakeLine) wakeLine.hidden = st !== "held";
  });
  if (state === "cash-pending") keepAwake("c5");
  if (wake && prefs().wake_lock_opt_in && /^tracking-(?!completed)/.test(state)) setWake(true);
  if (wake) {
    on(wake, "change", () => {
      setPrefs({ wake_lock_opt_in: wake.checked });
      setWake(wake.checked);
    });
  }
  on(window, "pagehide", release);
  // Any tap on the tracking view stops the ready-call repeats (02 C6).
  if (track) on(track, "pointerdown", stopRepeats);

  // ---- every action -----------------------------------------------------------------------------------
  on(doc, "click", async (ev) => {
    const btn = ev.target.closest("[data-action]");
    const act = btn?.dataset.action;
    if (act === "stop-sound") stopRepeats();
    if (act === "wake-off") release();
    if (act === "to-cash") payment(btn, "cash");
    if (/-qris$/.test(act)) payment(btn, "qris");
    if (act === "reorder") reorder(btn, btn.dataset.method);
    if (act === "restore") restore();
    if (act === "sound") {
      audio.unlock();
      audio.play("phone_ready");
      audio.vibrate(80);
      setPrefs({ sound_opt_in: true });
      paintSound();
    }
    if (act === "notif") {
      const p = await Notification.requestPermission();
      btn.textContent = p === "granted" ? T.notif_on : T.notif_denied;
      btn.disabled = true;
    }
    if (act === "save-qr" && navigator.canShare) {
      // Same-phone payment: the share sheet saves the image to the gallery (02 C4).
      ev.preventDefault();
      try {
        const href = btn.getAttribute("href");
        const blob = await (await fetch(href, { cache: "no-store" })).blob();
        const file = new File([blob], btn.download, { type: "image/png" });
        if (navigator.canShare({ files: [file] })) return await navigator.share({ files: [file] });
        h("a", { href, download: btn.download }).click();
      } catch (e) {
        if (e?.name === "AbortError") return;
        return toast(T.save_error);
      }
    }
    if (act === "save-qr") toast(T.save_downloaded);
    if (act === "check") {
      const res = await post(btn, `${base}/check`);
      btn.disabled = true;
      setTimeout(net, 5e3);
      if (!res.ok) return note(res.error.message);
      apply(res.data);
      if (orderState(res.data) === "qris-pending") payStatus.textContent = fmt(T.not_yet, { jam: clock(now()) });
    }
    if (act === "cancel") {
      const res = await post(btn, `${base}/cancel`, {}, `cancel:${token}`);
      closeDialog(btn.closest("dialog"));
      if (res.ok) reload(1);
      else if (res.error.code === "ORDER_ALREADY_PAID") live.refresh();
      else say(res.error);
    }
    if (act === "extend") {
      const res = await post(btn, `${base}/extend`, {}, `extend:${token}:${order.bill.expires_at}`);
      if (!res.ok) return say(res.error);
      // The button turns disabled for the new deadline: focus goes to the deadline it moved.
      focusElement($("[data-deadline-text]"));
      apply(res.data);
      toast(fmt(T.extended, { jam: clock(res.data.bill.expires_at) }));
    }
    if (/^demo-/.test(act)) {
      const res = await post(btn, `/api/demo/orders/${token}/${act.slice(5)}`);
      if (res.ok) apply(res.data);
      else say(res.error);
    }
    if (act === "forget") {
      const res = await post(btn, `${base}/forget-name`);
      closeDialog(btn.closest("dialog"));
      if (!res.ok) return say(res.error);
      apply(res.data);
      toast(T.name_forgotten);
    }
  });
}
