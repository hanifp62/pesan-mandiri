// Behaviour every admin page shares (BUILD_SPEC 10.0 data states, 03 2.5 and 2.10), imported
// by menu-admin.js, tables.js, report.js and settings.js. All copy comes from the page's data
// island (#pm-admin, key "page"), written by the server.
// - Offline: on pages without a staff stream the connection chip and banner follow a small
//   background probe of the server (on load, every 15 s, when a form field gains focus, and
//   when the tab shows again or the device comes back online), never the browser's online flag
//   alone: the chip says nothing until the first answer. On a stream page sse.js owns both (it
//   reacts to "offline" and to a silent stream). A form sent while the server is out of reach
//   is held back with an Indonesian message instead of the browser's error page (nothing is
//   lost on the screen).
// - A success flash that the page opened away from (redirect to a section) is repeated as a
//   toast, so the confirmation is in view.
// - After a re-render with errors, focus goes to the first invalid field or to the error banner.
// - Inline panels (details.adm-disclosure) get "Batal" and Escape, and move focus inside when
//   opened by the user.
// - guardUnsaved(forms) asks before leaving a page with unsaved edits.

import { request } from "../../ui/js/api.js";
import { qs, qsa } from "../../ui/js/dom.js";
import { hhmm } from "../../ui/js/format.js";
import { onOnline, onVisible } from "../../ui/js/live.js";
import { toast } from "../../ui/js/toast.js";
import { fill, probeState } from "./admin-lib.js";

// The reachability probe: a small ManagerOps read (5.5) that every viewer of an admin page may
// make, sent as a background request so it never counts as a person at the screen (4.7).
const PROBE_URL = "/api/admin/approvers";
const PROBE_EVERY_MS = 15000;
const RETRY_MS = 3000;
const PROBE_TIMEOUT_MS = 8000;
// a person starting to edit a form gets a fresh answer before the save (at most every 5 s)
const FRESH_MS = 5000;
// 03 2.5: the banner after 3 s of continuous disconnection (no flapping)
const BANNER_AFTER_MS = 3000;

function island() {
  try {
    const el = document.getElementById("pm-admin");
    return el ? JSON.parse(el.textContent || "{}") : {};
  } catch (_) {
    return {};
  }
}

const P = (island().copy || {}).page || {};
const utcOffset = Number(document.body.dataset.utcOffset || 420);

function connection(state) {
  document.dispatchEvent(new CustomEvent("pm:connection", { detail: { state } }));
}

/**
 * Offline handling (03 2.5 offline row). `ownsBanner`: the page has no staff stream, so this
 * module drives the shell's connection chip and banner itself from the reachability probe
 * (any HTTP answer is "Terhubung"; a network error or timeout turns the chip at once and shows
 * the banner after 3 s); pages with a stream leave both to sse.js and only hold back forms sent
 * while the browser is offline. Like live.js, the probe follows the session (4.7): a locked
 * screen pauses it, an ended session stops it.
 */
export function guardOffline({ ownsBanner = true } = {}) {
  const banner = qs("[data-connection-banner]");
  const text = banner ? qs("[data-connection-text]", banner) : null;
  // "pending" until the first answer: the chip (hidden while pending) claims nothing unseen
  let status = { state: "pending", downSince: 0, banner: false };
  let timer = 0;
  let bannerTimer = 0;
  let paused = false;
  let stopped = false;
  let inFlight = false;
  let checkedAt = 0;
  const showBanner = (since) => {
    if (!banner || !P.offline_banner) return;
    if (text) text.textContent = fill(P.offline_banner, { time: hhmm(since || Date.now(), utcOffset) });
    banner.hidden = false;
  };
  const apply = (next) => {
    const before = status.state;
    status = next;
    clearTimeout(bannerTimer);
    if (next.banner) showBanner(next.downSince);
    else if (banner) banner.hidden = true;
    // the banner comes 3 s after the first failure even when no probe ends at that moment
    if (next.state === "reconnecting") {
      const wait = Math.max(0, BANNER_AFTER_MS - (Date.now() - next.downSince));
      bannerTimer = setTimeout(() => apply(probeState(status, false, Date.now(), BANNER_AFTER_MS)), wait);
    }
    if (next.state !== before) connection(next.state);
  };
  const down = () => apply(probeState(status, false, Date.now(), BANNER_AFTER_MS));
  const schedule = (ms) => {
    clearTimeout(timer);
    if (!stopped && !paused) timer = setTimeout(probe, ms);
  };
  async function probe() {
    clearTimeout(timer);
    if (stopped || paused || inFlight) return;
    // a hidden tab probes again when it shows (onVisible below)
    if (document.visibilityState === "hidden") return;
    inFlight = true;
    let res;
    try {
      res = await request("GET", PROBE_URL, { background: true, timeoutMs: PROBE_TIMEOUT_MS });
    } finally {
      inFlight = false;
      checkedAt = Date.now();
    }
    if (stopped) return;
    const reachable = res.status > 0 && navigator.onLine !== false;
    apply(probeState(status, reachable, Date.now(), BANNER_AFTER_MS));
    schedule(reachable ? PROBE_EVERY_MS : RETRY_MS);
  }
  if (ownsBanner) window.addEventListener("offline", down);
  // capture: runs before the page's own submit handlers, which then never start a request
  document.addEventListener("submit", (ev) => {
    const offline = navigator.onLine === false;
    if (!offline && !(ownsBanner && status.downSince > 0)) return;
    ev.preventDefault();
    ev.stopImmediatePropagation();
    if (ownsBanner) {
      if (!status.downSince) down();
      // a short outage ends at the next answer, so the next press of the same button saves
      probe();
    }
    // on a stream page sse.js owns the chip and the C-25 banner (it reacts to "offline" itself),
    // so the toast alone says why nothing was sent
    if (P.offline_blocked) toast(P.offline_blocked);
  }, true);
  if (!ownsBanner) return;
  document.addEventListener("pm:auth", (ev) => {
    if (ev.detail && ev.detail.code === "SESSION_LOCKED") paused = true;
    else stopped = true;
    clearTimeout(timer);
  });
  document.addEventListener("pm:session-ended", (ev) => {
    if (ev.detail && ev.detail.reason === "locked") paused = true;
    else stopped = true;
    clearTimeout(timer);
  });
  document.addEventListener("pm:unlocked", () => {
    if (!paused) return;
    paused = false;
    probe();
  });
  onVisible(probe);
  onOnline(probe);
  document.addEventListener("focusin", (ev) => {
    const el = ev.target;
    if (!(el instanceof Element) || !el.closest("form")) return;
    if (status.state === "live" && Date.now() - checkedAt > FRESH_MS) probe();
  });
  if (navigator.onLine === false) down();
  probe();
}

/** Repeats an out-of-view success flash as a toast once the page has scrolled to its anchor. */
export function flashInView() {
  const check = () => {
    const box = qs("[data-flash]");
    if (!box) return;
    const r = box.getBoundingClientRect();
    if (r.bottom > 0 && r.top < window.innerHeight) return;
    const title = qs(".banner-title", box);
    const message = title ? title.textContent.trim() : "";
    if (message) toast(message, { announce: false });
  };
  afterLoad(check);
}

/** Runs `fn` once the page has loaded, after the browser scrolled to the URL's fragment. */
function afterLoad(fn) {
  if (document.readyState === "complete") setTimeout(fn, 0);
  else window.addEventListener("load", () => setTimeout(fn, 0), { once: true });
}

/**
 * After a 4xx re-render: focus the error summary, else the first invalid field, else the
 * first error banner. It waits for the load: the browser's scroll to the form's #anchor moves
 * the focus to the page at load time, which would undo an earlier focus.
 */
export function focusFirstError() {
  const summary = qs("[data-error-summary]");
  const field = qs('[aria-invalid="true"]:not([type="hidden"])');
  const alert = qs(".adm-alert");
  let target = null;
  if (summary) target = summary;
  else if (field && typeof field.focus === "function" && !field.closest("[hidden]")) target = field;
  else if (alert) {
    alert.setAttribute("tabindex", "-1");
    target = alert;
  }
  if (!target) return;
  const el = target;
  afterLoad(() => {
    if (document.activeElement && document.activeElement !== document.body && document.activeElement !== el) return;
    el.focus();
  });
}

/** "Batal", Escape and focus for the inline panels of rows (rename, Ganti QR, staff). */
export function initDisclosures() {
  for (const details of qsa("details.adm-disclosure")) {
    const summary = qs("summary", details);
    let byUser = false;
    const close = () => {
      details.open = false;
      if (summary) summary.focus();
    };
    if (summary) summary.addEventListener("click", () => {
      byUser = true;
    });
    details.addEventListener("toggle", () => {
      if (!details.open || !byUser) return;
      byUser = false;
      const body = qs(".adm-disclosure-body", details) || details;
      const target = qs("[data-initial-focus]", body) || qs("input:not([type=hidden]), select, textarea", body);
      if (!target) return;
      target.focus();
      // a name to change is selected whole, so typing replaces it
      if (target.tagName === "INPUT" && target.type === "text" && target.value) target.select();
    });
    details.addEventListener("keydown", (ev) => {
      if (ev.key !== "Escape" || !details.open) return;
      ev.preventDefault();
      close();
    });
    for (const btn of qsa("[data-disclosure-close]", details)) {
      btn.hidden = false;
      btn.addEventListener("click", close);
    }
  }
}

function serialize(form) {
  const pairs = [];
  for (const el of qsa("input, select, textarea", form)) {
    if (!el.name || el.name === "_csrf" || el.type === "file") continue;
    if (el.type === "checkbox" || el.type === "radio") pairs.push(`${el.name}=${el.checked ? el.value : ""}`);
    else pairs.push(`${el.name}=${el.value}`);
  }
  return pairs.join("&");
}

/**
 * Asks the browser to confirm leaving while one of `forms` holds unsaved edits (03 S5.5
 * "Unsaved guard"); a form that is being sent never asks. A form the server sent back with
 * errors holds unsaved values from the start.
 */
export function guardUnsaved(forms) {
  const list = forms.filter(Boolean);
  if (list.length === 0) return;
  let sending = false;
  const initial = new Map();
  for (const form of list) {
    const failed = Boolean(qs('[aria-invalid="true"]', form)) || Boolean(qs("[data-error-summary]"));
    initial.set(form, failed ? null : serialize(form));
    // a submit the page script stops (a client check failed) keeps the guard
    form.addEventListener("submit", (ev) => {
      sending = true;
      setTimeout(() => {
        if (ev.defaultPrevented) sending = false;
      }, 0);
    });
  }
  window.addEventListener("beforeunload", (ev) => {
    if (sending) return;
    const dirty = list.some((form) => {
      const start = initial.get(form);
      return start === null || serialize(form) !== start;
    });
    if (!dirty) return;
    ev.preventDefault();
    ev.returnValue = "";
  });
  return {
    /** Marks the page as being left on purpose (a script navigation after a save). */
    release() {
      sending = true;
    },
  };
}

/** The shared start of an admin page module. */
export function initPage({ ownsBanner = true } = {}) {
  guardOffline({ ownsBanner });
  flashInView();
  focusFirstError();
  initDisclosures();
}
