// Local order history /riwayat (BUILD_SPEC 10.1 C8; 02 C8 with the 10.0 correction). Entries come
// from pm_history ({ t, n, total, at } only, validated on every read, 06 SEC-63) and render as
// text. Online, POST /api/orders/status adds the status chip and the queue code (at most 30
// tokens; nothing personal comes back); active entries refresh every 15 s while the page is
// visible and again when it becomes visible. An empty history sends no request (AC-C8-04).
// "Hapus Riwayat di HP Ini" deletes pm_history and pm_prefs.nickname (C-29).

import { request } from "../../ui/js/api.js";
import * as store from "../../ui/js/store.js";
import { hhmm, rupiah } from "../../ui/js/format.js";
import { toast } from "../../ui/js/toast.js";
import { announce, clear, cloneTemplate, focusElement, qs } from "../../ui/js/dom.js";
import { closeDialog, setBusy } from "../../ui/js/ui.js";
import { HISTORY_KEY, PREFS_KEY, clean, without } from "./history-store.js";
import { fmt, island } from "./text.js";
import { deviceOffset, when } from "./when.js";
import { banner } from "./msg.js";

const T = island("pm-history").copy || {};
const root = qs("[data-history]");
const ACTIVE = new Set(["pending_payment", "queued", "preparing", "ready"]);
const REFRESH_MS = 15000;
const RECENT_MS = 12 * 3600 * 1000;

if (root) start();

function start() {
  const msg = qs("[data-history-msg]", root);
  const refreshBtn = qs("[data-action=refresh]", root);
  const clearBtn = qs("[data-dialog-open]", root);
  const empty = qs("[data-history-empty]", root);
  const sections = { active: qs('[data-list="active"]', root), past: qs('[data-list="past"]', root) };
  const known = new Map();
  let fetchedAt = 0;
  let failed = false;
  let busy = false;

  // AC-C8-02: invalid, expired and surplus entries are dropped on every load.
  function load() {
    const raw = store.get(HISTORY_KEY);
    const list = clean(raw || [], Date.now());
    if (raw !== null && JSON.stringify(raw) !== JSON.stringify(list)) {
      if (list.length) store.set(HISTORY_KEY, list);
      else store.remove(HISTORY_KEY);
    }
    return list;
  }

  const offline = () => navigator.onLine === false;
  const isActive = (e) => {
    const s = known.get(e.t);
    if (!s) return Date.now() - e.at < RECENT_MS;
    return s.found && !s.replaced_by && ACTIVE.has(s.status);
  };

  const note = () => banner(msg, !store.isPersistent() ? T.no_storage : offline() ? T.offline : failed ? T.error : "", [], "warning");

  function entry(e) {
    const s = known.get(e.t);
    const li = cloneTemplate("tpl-entry");
    const link = qs("[data-entry]", li);
    const total = rupiah(s && Number.isSafeInteger(s.total) ? s.total : e.total);
    const time = when(e.at, Date.now(), T);
    let code = "";
    let chip = null;
    if (s && !s.found) chip = cloneTemplate("tpl-chip-missing");
    else if (s) {
      chip = cloneTemplate(`tpl-chip-${s.status}`);
      code = s.replaced_by ? T.replaced : s.status === "pending_payment" ? T.waiting : s.queue_code || "";
    }
    link.setAttribute("href", `/pesanan/${e.t}`);
    qs("[data-code]", li).textContent = code;
    qs("[data-code]", li).hidden = !code;
    if (chip) qs("[data-chip]", li).append(chip);
    qs("[data-outlet]", li).textContent = e.n;
    qs("[data-total]", li).textContent = total;
    qs("[data-time]", li).textContent = fetchedAt && offline() && s
      ? `${time} · ${fmt(T.as_of, { jam: hhmm(fetchedAt, deviceOffset(fetchedAt)) })}`
      : time;
    if (s && !s.found) {
      const rm = qs("[data-action=remove]", li);
      rm.textContent = T.remove;
      // The name keeps the visible label first (WCAG 2.5.3) and says which entry it removes.
      rm.setAttribute("aria-label", fmt(T.remove_label, { outlet: e.n, rupiah: total }));
      rm.dataset.token = e.t;
      rm.hidden = false;
    }
    return li;
  }

  function render() {
    const list = load();
    for (const [name, section] of Object.entries(sections)) {
      const ul = qs("ul", section);
      clear(ul);
      const items = list.filter((e) => isActive(e) === (name === "active"));
      for (const e of items) ul.append(entry(e));
      section.hidden = items.length === 0;
    }
    empty.hidden = list.length > 0;
    refreshBtn.hidden = list.length === 0 || offline();
    clearBtn.hidden = list.length === 0;
    note();
    return list;
  }

  async function refresh(manual = false) {
    const list = load();
    if (!list.length || offline() || busy) return;
    busy = true;
    if (manual) setBusy(refreshBtn, true);
    for (const s of Object.values(sections)) s.setAttribute("aria-busy", "true");
    const res = await request("POST", "/api/orders/status", { body: { tokens: list.map((e) => e.t) } });
    for (const s of Object.values(sections)) s.removeAttribute("aria-busy");
    if (manual) setBusy(refreshBtn, false);
    busy = false;
    failed = !res.ok || !Array.isArray(res.data);
    if (!failed) {
      fetchedAt = Date.now();
      for (const item of res.data) {
        if (!item || typeof item.token !== "string") continue;
        const before = known.get(item.token);
        known.set(item.token, item);
        // A change on an active entry is announced politely (02 C8).
        if (before && before.found && item.found && before.status !== item.status && ACTIVE.has(before.status)) {
          const chip = cloneTemplate(`tpl-chip-${item.status}`).textContent.trim();
          announce(fmt(T.changed, { kode: item.queue_code || T.waiting, status: chip.toLowerCase() }));
        }
      }
    }
    render();
  }

  render();
  refresh();
  setInterval(() => {
    if (document.visibilityState === "visible" && load().some(isActive)) refresh();
  }, REFRESH_MS);
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") refresh();
  });
  window.addEventListener("online", () => refresh());
  window.addEventListener("offline", render);

  root.addEventListener("click", (ev) => {
    const btn = ev.target.closest("[data-action]");
    if (!btn) return;
    const act = btn.dataset.action;
    if (act === "refresh") refresh(true);
    if (act === "remove") {
      store.set(HISTORY_KEY, without(load(), btn.dataset.token, Date.now()));
      known.delete(btn.dataset.token);
      render();
      focusElement(qs("h1", root));
    }
    // Back to the previous page when it was one of ours, else to the start page.
    if (act === "back" && document.referrer.startsWith(`${location.origin}/`) && history.length > 1) {
      ev.preventDefault();
      history.back();
    }
  });
  document.addEventListener("click", (ev) => {
    if (!ev.target.closest("[data-action=clear]")) return;
    store.remove(HISTORY_KEY);
    const prefs = store.get(PREFS_KEY);
    if (prefs && typeof prefs === "object" && "nickname" in prefs) {
      delete prefs.nickname;
      store.set(PREFS_KEY, prefs);
    }
    known.clear();
    closeDialog("dlg-clear");
    render();
    toast(T.cleared);
  });
}
