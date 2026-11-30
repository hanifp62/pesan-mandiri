// Realtime client (BUILD_SPEC 6.5): one EventSource per page, snapshot refetch on every hello
// that may have missed something, on resync, on visibility and on online; events at or below
// the snapshot's seq (or older order versions) are dropped; after 2 s (customer) or 3 s (staff)
// offline the connection banner shows "Menyambungkan ulang. Data terakhir pukul HH.MM." and is
// announced through #sr-status (C-25, WCAG 4.1.3); after 30 s or 3 failed opens the snapshot is
// polled while SSE keeps retrying (the TV retries SSE every 60 s while polling works). On staff
// pages every refetch and poll is a background request (X-PM-Background: 1, 4.7). The server
// clock comes from snapshots (server_now, or the TV's server_time_ms), hello and ping (rule 6).
// Seq streams deliver every message of one domain event: pos-core gives them all the same id
// (6.4: order.paid with cash_bill.closed), so an id equal to the last one is new when its event
// name is. A stream that goes quiet counts as dropped: the window's "offline" event, or no
// message for two 15 s pings, starts the reconnect (state, banner timer, a new EventSource).
// No gap refetch by default: the hub's seq is shared by every outlet and audience, so ids skip
// in normal operation (20 OA-09 a; the option stays for a caller that wants it).
// A request answered with an auth code (api.js fires "pm:auth": SESSION_LOCKED, SESSION_EXPIRED,
// UNAUTHENTICATED) pauses the stream and the polling, so a locked screen sends nothing (4.7);
// "pm:unlocked" (staff-shell.js after a good PIN) resumes and refetches. The staff stream's own
// "session.ended" (6.4) does the same for reason "locked" (the page and its state survive an
// unlock), and stops for good for "revoked" and "expired" (6.5 rule 3). Fires "pm:connection"
// ({ state }), "pm:reconnected" and "pm:session-ended" ({ reason }).

import { request } from "./api.js";
import { announce } from "./dom.js";
import { hhmm } from "./format.js";
import { now, setServerNow } from "./timeclock.js";

const BANNER_NO_TIME = "Menyambungkan ulang. Data di layar mungkin belum yang terbaru.";
const RESTART_MS = 5000;
const TV_RESTART_MS = 60000;
const POLL_AFTER_MS = 30000;
// Two 15 s pings (6.4) and 5 s of slack without any message: the stream is gone.
const WATCHDOG_MS = 35000;
// 6.4 names the tick "ping"; 04 3.11 TV clients also know it as "tv.ping".
const PING_EVENTS = ["ping", "tv.ping"];
const CONTROL_EVENTS = ["hello", "resync", "session.ended", ...PING_EVENTS];

const bodyHas = (cls) => Boolean(document.body?.classList.contains(cls));

function emit(name, detail) {
  document.dispatchEvent(new CustomEvent(name, { detail }));
}

function parse(data) {
  try {
    return JSON.parse(data);
  } catch (_) {
    return null;
  }
}

/** The server clock of a snapshot, hello or ping payload (server_now or server_time_ms). */
function serverClock(data) {
  if (!data || typeof data !== "object") return null;
  const v = data.server_now ?? data.server_time_ms;
  return Number.isFinite(Number(v)) && Number(v) > 0 ? Number(v) : null;
}

/**
 * connect({
 *   url, snapshotUrl,            // same-origin paths
 *   onSnapshot: (snapshot) => {...},
 *   onEvent: (name, data, ev) => {...},  // every domain event named in `events`
 *   events: ["order.paid", ...] or { "order.paid": (data, ev) => {...} },
 *   retryBannerMs,               // default 2000 on customer pages, 3000 on staff and TV pages
 *   pollMs: 5000,                // 5000 for order, board, bills and TV; 15000 for the menu
 *   isNewer: (data, current) => boolean,  // optional freshness rule; default seq or version
 *   initial,                     // the snapshot rendered into the page (data island) or null
 *   onState: (state) => {...},   // "connecting" | "live" | "reconnecting" | "polling" | "paused" | "closed"
 *   mode: "seq" | "version",     // order streams compare snapshot.version
 *   gapRefetch: false,           // refetch on a gap (id > last + 1); off everywhere (OA-09 a)
 *   watchdogMs: 35000,           // silence that counts as a dropped stream (two pings + 5 s)
 *   utcOffsetMinutes: 420, banner: "[data-connection-banner]",
 * }) -> { close(), refresh(), state(), lastUpdate() }
 */
export function connect(options) {
  const opts = {
    initial: null,
    events: {},
    onSnapshot: () => {},
    onEvent: null,
    onState: () => {},
    isNewer: null,
    mode: "seq",
    retryBannerMs: bodyHas("surface-customer") ? 2000 : 3000,
    pollMs: 5000,
    gapRefetch: false,
    watchdogMs: WATCHDOG_MS,
    utcOffsetMinutes: 420,
    banner: "[data-connection-banner]",
    ...options,
  };
  const eventNames = Array.isArray(opts.events) ? opts.events.slice() : Object.keys(opts.events);
  const handlers = Array.isArray(opts.events) ? {} : opts.events;
  const background = bodyHas("surface-staff");
  const restartMs = bodyHas("surface-display") ? TV_RESTART_MS : RESTART_MS;
  let current = opts.initial;
  let es = null;
  let state = "connecting";
  let closed = false;
  let paused = false;
  // 6.5 rule 2 compares with the snapshot: ids at or below the last applied snapshot's seq are
  // in it already. Between snapshots, lastId and the names delivered at it let every message of
  // one domain event through once (they share the id) and drop anything older.
  let baseSeq = 0;
  let lastId = 0;
  let namesAtId = new Set();
  let watchdog = 0;
  let bootId = null;
  let version = -Infinity;
  let lastFresh = 0;
  let failures = 0;
  let downSince = 0;
  let wasDown = false;
  let bannerTimer = 0;
  let pollTimer = 0;
  let restartTimer = 0;
  let fetching = null;

  const bannerEl = typeof opts.banner === "string" ? document.querySelector(opts.banner) : opts.banner;

  const setState = (next) => {
    if (state === next) return;
    state = next;
    opts.onState(next);
    emit("pm:connection", { state: next });
  };

  const markFresh = () => {
    lastFresh = now();
  };

  const syncClock = (data) => {
    const t = serverClock(data);
    if (t) setServerNow(t);
  };

  const showBanner = () => {
    if (!bannerEl || paused) return;
    const textEl = bannerEl.querySelector("[data-connection-text]") || bannerEl;
    textEl.textContent = lastFresh
      ? `Menyambungkan ulang. Data terakhir pukul ${hhmm(lastFresh, opts.utcOffsetMinutes)}.`
      : BANNER_NO_TIME;
    bannerEl.hidden = false;
    // A banner that appears is a status message (WCAG 4.1.3): say it once, politely.
    announce(textEl.textContent);
  };

  const hideBanner = () => {
    clearTimeout(bannerTimer);
    bannerTimer = 0;
    if (bannerEl) bannerEl.hidden = true;
  };

  const stopPolling = () => {
    clearInterval(pollTimer);
    pollTimer = 0;
  };

  // The first poll goes out at once: the screen is current from the moment polling begins
  // ("while polling succeeds, the state is healthy", 04 3.11 step 3), not 5 s later.
  const startPolling = () => {
    if (pollTimer || closed || paused) return;
    setState("polling");
    pollTimer = setInterval(refresh, opts.pollMs);
    refresh();
  };

  const applySnapshot = (snap, notify = true) => {
    if (!snap || typeof snap !== "object") return;
    if (typeof opts.isNewer === "function" && current && notify && !opts.isNewer(snap, current)) return;
    current = snap;
    if (opts.mode === "version") {
      const v = Number(snap.version);
      if (Number.isFinite(v)) {
        if (v < version) return;
        version = v;
      }
    } else if (Number.isFinite(Number(snap.seq))) {
      baseSeq = Number(snap.seq);
      // A snapshot older than the last delivered id (a restarted hub counts from 1 again, or the
      // answer crossed the event) restarts the cursor; anything at or below it is dropped anyway.
      if (baseSeq < lastId) {
        lastId = 0;
        namesAtId = new Set();
      }
    }
    if (typeof snap.boot_id === "string") bootId = snap.boot_id;
    syncClock(snap);
    markFresh();
    if (notify) opts.onSnapshot(snap);
  };

  async function refresh() {
    if (closed || paused || !opts.snapshotUrl) return null;
    if (fetching) return fetching;
    fetching = request("GET", opts.snapshotUrl, { background })
      .then((res) => {
        const snap = res.ok ? res.data : null;
        if (snap) applySnapshot(snap);
        return snap;
      })
      .catch(() => null)
      .finally(() => {
        fetching = null;
      });
    return fetching;
  }

  const goLive = () => {
    stopPolling();
    hideBanner();
    failures = 0;
    downSince = 0;
    setState("live");
    if (wasDown) {
      wasDown = false;
      emit("pm:reconnected", {});
    }
  };

  const onHello = (ev) => {
    const hello = parse(ev.data) || {};
    syncClock(hello);
    const reconnect = wasDown || failures > 0;
    const changedBoot = typeof hello.boot_id === "string" && hello.boot_id !== bootId;
    const missed = opts.mode === "seq" && Number(hello.seq) > Math.max(baseSeq, lastId);
    // A restarted hub (new boot_id) counts from 1 again: forget the old cursor until the
    // refetched snapshot sets the new one. The hello's own seq is no base: pos-core reads it
    // after subscribing, so this stream may still deliver an event with that very id.
    if (changedBoot && bootId !== null) {
      baseSeq = 0;
      lastId = 0;
      namesAtId = new Set();
    }
    if (typeof hello.boot_id === "string") bootId = hello.boot_id;
    if (opts.mode === "version" || reconnect || changedBoot || missed || !opts.initial) {
      refresh();
    }
    markFresh();
    goLive();
  };

  const call = (name, data, ev) => {
    const handler = handlers[name];
    if (typeof handler === "function") handler(data, ev);
  };

  const onDomainEvent = (name, ev) => {
    const data = parse(ev.data);
    if (data === null) return;
    if (opts.mode === "seq") {
      const id = Number(ev.lastEventId);
      if (Number.isFinite(id) && id > 0) {
        if (id <= baseSeq || id < lastId || (id === lastId && namesAtId.has(name))) return;
        if (id > lastId) {
          const last = Math.max(baseSeq, lastId);
          lastId = id;
          namesAtId = new Set();
          if (opts.gapRefetch && last > 0 && id > last + 1) {
            namesAtId.add(name);
            refresh();
            return;
          }
        }
        namesAtId.add(name);
      }
    } else if (data && Number.isFinite(Number(data.version))) {
      const v = Number(data.version);
      if (v <= version) return;
      version = v;
    }
    if (typeof opts.isNewer === "function" && current && !opts.isNewer(data, current)) return;
    syncClock(data);
    markFresh();
    call(name, data, ev);
    if (typeof opts.onEvent === "function") opts.onEvent(name, data, ev);
  };

  const onError = () => {
    if (closed || paused) return;
    failures += 1;
    if (!downSince) downSince = Date.now();
    wasDown = true;
    if (state === "live" || state === "connecting") setState("reconnecting");
    if (!bannerTimer && bannerEl?.hidden) {
      bannerTimer = setTimeout(showBanner, opts.retryBannerMs);
    }
    if (failures >= 3 || Date.now() - downSince >= POLL_AFTER_MS) startPolling();
    // While polling works the TV retries the stream every 60 s (rule 4): end the browser's own
    // reconnect loop (it retries every few seconds) and reopen on the TV schedule instead.
    if (pollTimer && restartMs > RESTART_MS) es?.close();
    if (es?.readyState === EventSource.CLOSED) {
      // A refused stream (for example 401 on a locked session) only says "closed": ask the
      // snapshot once, so an auth answer pauses everything before the next reopen.
      if (background) refresh();
      // Nothing to watch until the reopen: a watchdog left running would close the next try
      // and push the restart back by a whole interval.
      clearTimeout(watchdog);
      clearTimeout(restartTimer);
      restartTimer = setTimeout(open, pollTimer ? restartMs : RESTART_MS);
    }
  };

  // Every message proves the stream alive; silence for watchdogMs means it is gone (a frozen
  // server or a dead network path the browser has not noticed), and so does "offline".
  const alive = () => {
    clearTimeout(watchdog);
    watchdog = closed || paused ? 0 : setTimeout(stale, opts.watchdogMs);
  };

  // A quiet stream is handled like a failed one: "reconnecting" at once, the banner timer, the
  // polling rule, and a new EventSource after the restart delay.
  function stale() {
    // A closed stream already waits for its reopen; only an open or connecting one goes stale.
    if (closed || paused || !es || es.readyState === EventSource.CLOSED) return;
    es.close();
    onError();
  }

  function open() {
    if (closed || paused) return;
    es?.close();
    es = new EventSource(opts.url);
    const on = (name, fn) =>
      es.addEventListener(name, (ev) => {
        alive();
        fn(ev);
      });
    on("hello", onHello);
    on("resync", refresh);
    for (const pingName of PING_EVENTS) {
      on(pingName, (ev) => {
        const data = parse(ev.data);
        syncClock(data);
        markFresh();
        call(pingName, data, ev);
      });
    }
    on("session.ended", (ev) => {
      const data = parse(ev.data) || {};
      call("session.ended", data, ev);
      if (typeof opts.onEvent === "function") opts.onEvent("session.ended", data, ev);
      // Locked: wait for "pm:unlocked", which reopens the stream and refetches the snapshot.
      if (data.reason === "locked") pause();
      else close();
      emit("pm:session-ended", data);
    });
    for (const name of eventNames) {
      if (CONTROL_EVENTS.includes(name)) continue;
      on(name, (ev) => onDomainEvent(name, ev));
    }
    es.addEventListener("error", onError);
    alive();
  }

  const pause = () => {
    if (closed || paused) return;
    paused = true;
    es?.close();
    es = null;
    stopPolling();
    clearTimeout(restartTimer);
    clearTimeout(watchdog);
    hideBanner();
    setState("paused");
  };

  const resume = () => {
    if (closed || !paused) return;
    paused = false;
    failures = 0;
    downSince = 0;
    setState("connecting");
    open();
    refresh();
  };

  const onVisible = () => {
    if (document.visibilityState === "visible") refresh();
  };
  // Back online: refetch, and reconnect now rather than after the restart delay.
  const onOnline = () => {
    refresh();
    if (state !== "live") {
      clearTimeout(restartTimer);
      open();
    }
  };

  function close() {
    if (closed) return;
    closed = true;
    es?.close();
    stopPolling();
    clearTimeout(restartTimer);
    clearTimeout(bannerTimer);
    clearTimeout(watchdog);
    document.removeEventListener("visibilitychange", onVisible);
    document.removeEventListener("pm:auth", pause);
    document.removeEventListener("pm:unlocked", resume);
    window.removeEventListener("online", onOnline);
    window.removeEventListener("offline", stale);
    setState("closed");
  }

  if (opts.initial) applySnapshot(opts.initial, false);
  document.addEventListener("visibilitychange", onVisible);
  document.addEventListener("pm:auth", pause);
  document.addEventListener("pm:unlocked", resume);
  window.addEventListener("online", onOnline);
  window.addEventListener("offline", stale);
  open();
  return {
    close,
    refresh,
    state: () => state,
    lastUpdate: () => lastFresh,
  };
}
