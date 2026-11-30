// Queue TV state (BUILD_SPEC 10.3 D1, D3, D5; research 04 3.7, 3.10, 3.11, 5.4 to 5.6, 7):
// pure functions over the 6.4 TV payloads, with no DOM, no timers and no storage, so every rule
// below runs under node --test. tv.js owns the page, the stream, audio and storage.
//
// State: { business_date, utc_offset_minutes, outlet, settings, preparing: [TvEntry],
// ready: [TvEntry], live: { code, kind, at_ms } | null, lastCall, callSeq, boot_id, lastCallAt }.
// Lists are FIFO by at_ms (paid_at on the left, ready_at on the right), ties by number. The live
// number stays in `ready`; the right list shows `ready` without it. `lastCall` is the newest call
// this screen showed (it stays when its number leaves the card), `callSeq` the hub seq that
// brought it (the event's seq, or the seq of the snapshot that put it on the card) and `boot_id`
// the hub that counted that seq; `lastCallAt` is the latest call time shown.

export const PREPARING_CAPACITY = 10;
export const PREPARING_HEAD = 8;
export const READY_CAPACITY = 9;
export const READY_HEAD = 0;
export const RECONNECTING_AFTER_MS = 35000;
export const STALE_AFTER_MS = 60000;
export const OFFLINE_AFTER_MS = 300000;
export const POLL_FRESH_MS = 12000;
export const RESYNC_WINDOW_MS = 120000;
export const MAX_AUDIBLE_CALLS = 4;
export const MIN_CALL_GAP_MS = 20000;
export const ADAPTIVE_CHECK_MS = 30000;
export const ADAPTIVE_QUIET_AFTER_MS = 120000;
export const ADAPTIVE_QUIET_AT = 3;
export const ADAPTIVE_LOUD_AT = 5;
export const ADAPTIVE_FACTOR = 0.5;
export const BURST_LIMIT = 5;
export const BURST_WINDOW_MS = 1000;
export const VOLUME_STEPS = [20, 40, 60, 80, 100];
export const DEFAULT_VOLUME = 80;

const CODE = /^[A-Z]-[0-9]{3,}$/;
const MODES = new Set(["dine_in", "takeaway"]);
const DEFAULT_SETTINGS = Object.freeze({
  voice: true,
  new_order_chime: true,
  adaptive_volume: true,
  ready_ttl_s: 900,
  theme: "dark",
  safe_margin_permille: 0,
  reduce_motion: "auto",
});

const fifo = (a, b) => a.at_ms - b.at_ms || a.no - b.no;

/** True for a queue code such as "A-023" or "Q-1024". */
export function isCode(code) {
  return typeof code === "string" && CODE.test(code);
}

/** The number inside a code: "Q-024" gives 24. */
export function numberOf(code) {
  const n = Number(String(code).split("-")[1]);
  return Number.isInteger(n) ? n : 0;
}

/** Four or more digits render at 84% (04 3.5). */
export function isLong(code) {
  return String(code).split("-")[1]?.length > 3;
}

/** A validated TvEntry, or null. An unknown `mode` becomes null (the card then shows no mode). */
export function entry(raw) {
  if (!raw || !isCode(raw.code)) return null;
  const at = Number(raw.at_ms);
  if (!Number.isFinite(at)) return null;
  const no = Number.isInteger(raw.no) ? raw.no : numberOf(raw.code);
  const mode = MODES.has(raw.mode) ? raw.mode : null;
  return { code: raw.code, no, mode, at_ms: at };
}

/** A validated TvCall ({ code, kind, at_ms, speech }), or null. */
export function call(raw) {
  if (!raw || !isCode(raw.code)) return null;
  const at = Number(raw.at_ms);
  const s = raw.speech;
  const speech = s && typeof s.primary === "string" && typeof s.repeat === "string"
    && typeof s.recall === "string" && typeof s.spoken_code === "string" ? s : null;
  return { code: raw.code, kind: raw.kind === "recall" ? "recall" : "first", at_ms: Number.isFinite(at) ? at : 0, speech };
}

function settingsOf(raw) {
  const s = { ...DEFAULT_SETTINGS };
  if (!raw || typeof raw !== "object") return s;
  for (const k of ["voice", "new_order_chime", "adaptive_volume"]) if (typeof raw[k] === "boolean") s[k] = raw[k];
  if (Number.isFinite(raw.ready_ttl_s) && raw.ready_ttl_s > 0) s.ready_ttl_s = raw.ready_ttl_s;
  if (raw.theme === "light" || raw.theme === "dark") s.theme = raw.theme;
  if ([0, 25, 50].includes(raw.safe_margin_permille)) s.safe_margin_permille = raw.safe_margin_permille;
  if (["auto", "on", "off"].includes(raw.reduce_motion)) s.reduce_motion = raw.reduce_motion;
  return s;
}

function outletOf(raw) {
  const name = raw && typeof raw.name === "string" ? raw.name : "";
  const logo = raw && typeof raw.logo_url === "string" && raw.logo_url.startsWith("/") && !raw.logo_url.startsWith("//")
    ? raw.logo_url : null;
  return { name, logo_url: logo, demo: Boolean(raw && raw.demo) };
}

const entries = (list) => (Array.isArray(list) ? list.map(entry).filter(Boolean).sort(fifo) : []);
const has = (list, code) => list.some((e) => e.code === code);
const without = (list, code) => list.filter((e) => e.code !== code);
function upsert(list, e) {
  const next = without(list, e.code);
  next.push(e);
  return next.sort(fifo);
}

/** An empty state with the default settings. */
export function emptyState() {
  return {
    business_date: "",
    utc_offset_minutes: 420,
    outlet: outletOf(null),
    settings: settingsOf(null),
    preparing: [],
    ready: [],
    live: null,
    lastCall: null,
    callSeq: 0,
    boot_id: "",
    lastCallAt: 0,
  };
}

const sameCall = (a, b) => Boolean(a && b) && a.code === b.code && a.kind === b.kind && a.at_ms === b.at_ms;

function noteShown(st, c, seq) {
  st.live = { code: c.code, kind: c.kind, at_ms: c.at_ms };
  st.lastCall = { code: c.code, kind: c.kind, at_ms: c.at_ms };
  const s = Number(seq);
  if (Number.isFinite(s) && s > 0) st.callSeq = s;
  st.lastCallAt = Math.max(st.lastCallAt, c.at_ms);
}

/**
 * True when a snapshot's call `c`, already listed in the new `st.ready`, is newer than the
 * newest call this screen showed (04 3.7: the newer call takes the card). Calls are ordered as
 * the stream sent them, not by at_ms: a first call that leaves its 5 s hold after a recall has
 * the older at_ms (TvCall.at_ms is last_called_at, the step time) and is still the newer call
 * (5.2: the snapshot's call is the latest announced call; R2-DSP-04). A snapshot whose seq is
 * below the seq that brought the newest call predates it (its answer crossed the event). While
 * that call's number is still ready, the snapshot's call is at least as new as it, because it
 * is the call sent last among the ready numbers; a different call is therefore newer. Once that
 * number left (collected, voided, returned, past its TTL) the snapshot may name an older call of
 * another number, which must not come back as a new call, so call times decide.
 */
function isNewerCall(st, c, seq, sameBoot) {
  const last = st.lastCall;
  if (!last) return true;
  if (sameCall(c, last)) return false;
  if (sameBoot && Number.isFinite(seq) && seq < st.callSeq) return false;
  if (has(st.ready, last.code)) return true;
  return c.at_ms > st.lastCallAt;
}

/**
 * Replaces the queue with a snapshot (04 3.11 steps 1 and 5; 3.10 "Recovered"). The live card
 * follows the snapshot's call on the first load, or when the call is newer than anything shown
 * (`isNewerCall`: the order of the stream, not call times); otherwise the current live number
 * stays while it is still ready, and an older call is never promoted into the card (04 3.7).
 * Returns { newlyReady, call, promoted, dayChanged }: the ready numbers this state did not list
 * before (every one on the first load) for the resync rule, and `promoted`, the snapshot's call
 * when it went live because it is newer than anything this screen showed (a call or recall it
 * missed; never on the first load or a new day).
 */
export function applySnapshot(st, snap, { initial = false } = {}) {
  if (!snap || typeof snap !== "object") return { newlyReady: [], call: null, promoted: null, dayChanged: false };
  const before = new Set(st.ready.map((e) => e.code));
  const dayChanged = !initial && st.business_date !== "" && typeof snap.business_date === "string"
    && snap.business_date !== st.business_date;
  const seq = Number(snap.seq);
  // a restarted hub counts from 1 again, so its seq says nothing about the old one's
  const sameBoot = typeof snap.boot_id !== "string" || st.boot_id === "" || snap.boot_id === st.boot_id;
  if (!sameBoot) st.callSeq = 0;
  if (typeof snap.boot_id === "string") st.boot_id = snap.boot_id;
  if (typeof snap.business_date === "string") st.business_date = snap.business_date;
  if (Number.isInteger(snap.utc_offset_minutes)) st.utc_offset_minutes = snap.utc_offset_minutes;
  st.outlet = outletOf(snap.outlet);
  st.settings = settingsOf(snap.settings);
  st.preparing = entries(snap.preparing);
  st.ready = entries(snap.ready);
  const c = call(snap.call);
  const listed = c && has(st.ready, c.code);
  let promoted = null;
  if (initial || dayChanged) {
    st.lastCall = null;
    st.callSeq = 0;
    st.lastCallAt = 0;
    if (c) noteShown(st, c, seq);
    if (!listed) st.live = null;
  } else if (listed && isNewerCall(st, c, seq, sameBoot)) {
    noteShown(st, c, seq);
    promoted = c;
  } else if (st.live && !has(st.ready, st.live.code)) {
    st.live = null;
  }
  const newlyReady = st.ready.filter((e) => initial || dayChanged || !before.has(e.code));
  return { newlyReady, call: c, promoted, dayChanged };
}

/**
 * The calls a snapshot brings, "announced as if they were events" (04 3.11 steps 3 and 5): the
 * resync rule over the numbers this screen did not list before, plus the promoted call of a
 * number already listed (a recall found by polling or by a refetch) while it is at most 120 s
 * old. A number appears once; the snapshot's own call lends it its speech.
 */
export function snapshotCalls(res, reg, serverNowMs) {
  if (!res) return [];
  const own = (code) => (res.call && res.call.code === code ? res.call : null);
  // a number this screen never announced gets the first-call sentences, even after a recall
  const out = resyncCalls(res.newlyReady || [], reg, serverNowMs).map((e) => {
    const c = own(e.code);
    return { code: e.code, kind: "first", at_ms: c ? c.at_ms : e.at_ms, speech: c ? c.speech : null };
  });
  const p = res.promoted;
  if (p && !out.some((c) => c.code === p.code) && p.at_ms >= serverNowMs - RESYNC_WINDOW_MS) out.push({ ...p });
  return out;
}

/** "A-001", "A-001 dan A-002", "A-001, A-002, dan A-003" (PUEBI list; `and` from the copy). */
export function joinCodes(codes, and) {
  const list = codes.filter(isCode);
  if (list.length <= 2) return list.join(` ${and} `);
  return `${list.slice(0, -1).join(", ")}, ${and} ${list[list.length - 1]}`;
}

// An event's call goes live at once: events arrive in the stream's order, so it is the newest.
function goLive(st, c, seq) {
  const previous = st.live && st.live.code !== c.code ? st.live.code : null;
  noteShown(st, c, seq);
  return previous;
}

function dropCode(st, code) {
  st.preparing = without(st.preparing, code);
  st.ready = without(st.ready, code);
  if (st.live && st.live.code === code) st.live = null;
}

/**
 * Applies one TV event (6.4 names and data) and returns its effects for tv.js:
 * { type: "new_order" } (S1), { type: "call", call, previous } (S2 and voice; `previous` is the
 * number that leaves the card), { type: "cancel", code }, { type: "settings" },
 * { type: "reset", business_date }, { type: "test" }, { type: "refresh" } (fetch a snapshot).
 * The visual state always changes at once;
 * whether a sound plays is decided later (validity, limits, mute, lock).
 */
export function applyEvent(st, name, data) {
  const d = data && typeof data === "object" ? data : {};
  switch (name) {
    case "tv.order_queued": {
      const e = entry(d.order);
      if (!e) return [];
      const known = has(st.preparing, e.code);
      dropCode(st, e.code);
      st.preparing = upsert(st.preparing, e);
      return known ? [] : [{ type: "new_order" }];
    }
    case "tv.order_ready": {
      const e = entry(d.order);
      if (!e) return [];
      const c = call(d.call) || { code: e.code, kind: "first", at_ms: e.at_ms, speech: null };
      st.preparing = without(st.preparing, e.code);
      const prev = has(st.ready, e.code) ? st.ready.find((x) => x.code === e.code) : null;
      st.ready = upsert(st.ready, { ...e, mode: e.mode ?? (prev ? prev.mode : null) });
      const previous = goLive(st, { ...c, code: e.code }, d.seq);
      return [{ type: "call", call: { ...c, code: e.code }, previous }];
    }
    case "tv.order_recalled": {
      const c = call(d.call);
      if (!c) return [];
      // 04 3.7, AC-TV-06: a number this screen does not list (its TTL since ready_at passed)
      // stays hidden, as it is in the snapshot. The screen asks for a snapshot in case it
      // missed the ready event; a listed number then goes live through `promoted`.
      if (!has(st.ready, c.code)) return [{ type: "refresh" }];
      const previous = goLive(st, c, d.seq);
      return [{ type: "call", call: c, previous }];
    }
    case "tv.order_unready": {
      const e = entry(d.order);
      if (!e) return [];
      dropCode(st, e.code);
      st.preparing = upsert(st.preparing, e);
      return [{ type: "cancel", code: e.code }];
    }
    case "tv.order_removed": {
      if (!isCode(d.code)) return [];
      dropCode(st, d.code);
      return [{ type: "cancel", code: d.code }];
    }
    case "tv.settings":
      st.outlet = outletOf(d.outlet);
      st.settings = settingsOf(d.settings);
      return [{ type: "settings" }];
    case "tv.reset":
      return [{ type: "reset", business_date: typeof d.business_date === "string" ? d.business_date : "" }];
    case "tv.test":
      return [{ type: "test" }];
    default:
      return [];
  }
}

/** Removes ready numbers older than the TTL (04 3.7; AC-TV-06); returns the removed codes. */
export function expire(st, nowMs) {
  const limit = nowMs - st.settings.ready_ttl_s * 1000;
  const gone = st.ready.filter((e) => e.at_ms < limit).map((e) => e.code);
  for (const code of gone) dropCode(st, code);
  return gone;
}

/** 04 3.7 truncate: keep `head` oldest, one { more: n } tile, then the newest tail. */
export function truncate(list, capacity, head) {
  if (list.length <= capacity) return list.slice();
  const h = Math.min(head, capacity - 1);
  const tail = capacity - h - 1;
  const hidden = list.length - h - tail;
  return [...list.slice(0, h), { more: hidden }, ...list.slice(list.length - tail)];
}

/**
 * What the screen shows (04 3.7, 3.10): the truncated lists, the counts (list plus card on the
 * right), and the call card: "live" (amber), "stale" (the last call without amber when the
 * data is 60 s old or more), "idle_after" or "idle_empty". No older number is ever promoted.
 */
export function view(st, conn = "healthy") {
  const live = st.live && has(st.ready, st.live.code) ? st.live : null;
  const readyList = live ? without(st.ready, live.code) : st.ready.slice();
  const dim = conn === "stale" || conn === "offline";
  let card;
  if (live) {
    const e = st.ready.find((x) => x.code === live.code);
    card = { state: dim ? "stale" : "live", code: live.code, mode: e ? e.mode : null };
  } else {
    card = { state: st.ready.length > 0 ? "idle_after" : "idle_empty", code: null, mode: null };
  }
  return {
    preparing: truncate(st.preparing, PREPARING_CAPACITY, PREPARING_HEAD),
    readyList: truncate(readyList, READY_CAPACITY, READY_HEAD),
    preparingCount: st.preparing.length,
    readyCount: st.ready.length,
    card,
  };
}

/**
 * The 04 3.10 ladder from the age of the last good message (event, ping, hello or snapshot)
 * and the stream state of sse.js: "healthy" below 35 s with the stream live, "reconnecting"
 * after a stream error or 35 s of silence, "stale" from 60 s, "offline" from 300 s. Polling
 * counts as healthy only while it works (04 3.11 step 3): `polled` says a good message arrived
 * after polling began (linkState), and the last one is under 12 s old (two missed 5 s polls).
 * sse.js starts polling after three failed opens even when the server is gone, so without that
 * proof the banner stays from the first error until data flows again.
 */
export function connectionLevel(ageMs, sseState, polled = false) {
  if (ageMs >= OFFLINE_AFTER_MS) return "offline";
  if (ageMs >= STALE_AFTER_MS) return "stale";
  if (ageMs >= RECONNECTING_AFTER_MS || sseState === "reconnecting" || sseState === "closed") return "reconnecting";
  if (sseState === "polling" && !(polled && ageMs < POLL_FRESH_MS)) return "reconnecting";
  return "healthy";
}

/**
 * The bookkeeping behind connectionLevel, kept here so node --test can replay an outage: tv.js
 * holds one link, calls linkFresh on every good message and linkState on every sse.js state
 * change, and draws linkLevel. `lastOk` is the time of the last good message (the banner shows
 * it), `stream` the sse.js state, `polled` the 04 3.11 step 3 proof that polling works.
 */
export function newLink(now) {
  return { lastOk: now, stream: "connecting", polled: true };
}

/** A good message at `now` (snapshot, event, ping or hello): the screen is current. */
export function linkFresh(link, now) {
  link.lastOk = now;
  link.polled = true;
}

/**
 * An sse.js state change at `now`. "live" is a good message by itself. Every other state starts
 * without the polling proof, so "polling" turns healthy only on a good message that arrives after
 * polling began. A snapshot from before is no poll: the unhealthy probe of tv.js answers about
 * 1 s after the cut, and counted as proof it read healthy the moment polling began (about 10 s)
 * and fell back to reconnecting once it was 12 s old, before the first poll landed (EXA-03).
 */
export function linkState(link, stream, now) {
  link.stream = stream;
  if (stream === "live") linkFresh(link, now);
  else link.polled = false;
}

/** The 04 3.10 level of `link` at `now`. */
export function linkLevel(link, now) {
  return connectionLevel(now - link.lastOk, link.stream, link.polled);
}

/**
 * The TV's options for pos-ui sse.js `connect` (6.5; tv.js spreads them): the snapshot is polled
 * every 5 s while the stream is down, the TV draws its own 04 3.10 banner (none from sse.js),
 * and an id gap triggers no snapshot fetch. 20 OA-09 (a): the SSE id is the hub-wide seq that
 * every outlet and audience shares, so a TV stream skips ids in normal operation; a reconnect's
 * hello, a `resync` and a changed boot_id cover every way the TV can miss an event, and each of
 * them refetches the snapshot once (04 AC-TV-11 as OA-09 a reads it).
 */
export const STREAM_OPTIONS = Object.freeze({ pollMs: 5000, banner: null, gapRefetch: false });

const MODIFIER_KEYS = new Set(["Shift", "Control", "Alt", "AltGraph", "Meta", "OS", "Super", "Hyper",
  "CapsLock", "NumLock", "ScrollLock", "Fn", "FnLock", "Symbol", "SymbolLock"]);
const ARROWS = { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1 };

/** -1 or 1 for an arrow key (focus moves to the previous or next control), else 0. */
export function arrowStep(key) {
  return ARROWS[key] || 0;
}

/**
 * What a keydown does while the browser still blocks sound (04 4.2 with WCAG 2.1.1 and 2.1.4):
 * "none" for Escape and bare modifiers, "tab" for Tab (the browser moves focus), "move" for an
 * arrow key (tv.js moves focus, a remote's D-pad), "press" for Enter or Space on one of the
 * screen's own controls (the button runs), "none" for a printable key while single-key
 * shortcuts are off, and "unlock" for any other key (a remote's OK is Enter).
 */
export function lockedKeyAction(key, { onControl = false, shortcuts = true } = {}) {
  if (key === "Escape" || MODIFIER_KEYS.has(key)) return "none";
  if (key === "Tab") return "tab";
  if (arrowStep(key) !== 0) return "move";
  if (onControl && (key === "Enter" || key === " ")) return "press";
  if (!shortcuts && typeof key === "string" && key.length === 1 && key !== " ") return "none";
  return "unlock";
}

/**
 * What a key does on the focused control once the locked-sound rules let it through (a remote's
 * D-pad and OK, 04 4.2: "All controls are reachable with Tab and arrow keys"). "prev" or "next"
 * moves the focus to the previous or next control, wrapping; "toggle" flips the switch, because
 * a remote's OK is Enter and the APG switch pattern allows Enter next to Space; null leaves the
 * key to the browser. `control` is "picker" (a `select`), "switch" or "other". A picker keeps
 * ArrowUp and ArrowDown for its value, so ArrowLeft and ArrowRight move out of it and the D-pad
 * never gets stuck in the sound panel (R2-DSP-01).
 */
export function controlKey(key, control = "other") {
  if (control === "picker" && (key === "ArrowUp" || key === "ArrowDown")) return null;
  const step = arrowStep(key);
  if (step !== 0) return step > 0 ? "next" : "prev";
  if (control === "switch" && key === "Enter") return "toggle";
  return null;
}

/** The single-key shortcut of a key (04 4.2): "mute" (M), "fullscreen" (F), "panel" (S) or null. */
export function shortcutOf(key) {
  return { m: "mute", f: "fullscreen", s: "panel" }[String(key).toLowerCase()] || null;
}

/**
 * The sound panel's "Pintasan satu tombol" switch from its stored value (8.F with 20 OA-09 b:
 * `pm_tv_shortcuts` in sessionStorage, WCAG 2.1.4). Only a stored `false` turns M, F and S off;
 * an absent, unreadable or foreign value means on.
 */
export function shortcutsSetting(stored) {
  return stored !== false;
}

/**
 * The copy key of the toast for the counter's "Tes Suara di TV" (D-45) while this screen cannot
 * play it. Its next step has to work (0.3): the muted text names the M key only while the
 * single-key shortcuts are on, and otherwise points to the sound panel alone (R2-DSP-02).
 */
export function remoteTestToast(mode, shortcuts) {
  if (mode !== "muted") return "toast_test_locked";
  return shortcuts ? "toast_test_muted" : "toast_test_muted_no_keys";
}

// ---- announced-number registry (6.5 rule 7; 04 3.11 step 5, 5.6) --------------------------

/** A registry for a business date: { business_date, codes: { code: { n, t } } }. */
export function newRegistry(businessDate) {
  return { business_date: String(businessDate || ""), codes: {} };
}

/** A stored registry if it is valid and of `businessDate`, else a new one (codes only, 8.F). */
export function readRegistry(value, businessDate) {
  if (!value || typeof value !== "object" || value.business_date !== businessDate || typeof value.codes !== "object") {
    return newRegistry(businessDate);
  }
  const reg = newRegistry(businessDate);
  for (const [code, v] of Object.entries(value.codes || {})) {
    if (isCode(code) && v && Number.isInteger(v.n) && v.n > 0 && Number.isFinite(v.t)) reg.codes[code] = { n: v.n, t: v.t };
  }
  return reg;
}

/** 04 5.6: at most 4 audible calls per number per day, at least 20 s apart. */
export function canCall(reg, code, nowMs) {
  const r = reg.codes[code];
  return !r || (r.n < MAX_AUDIBLE_CALLS && nowMs - r.t >= MIN_CALL_GAP_MS);
}

/** Records an audible call. */
export function noteCall(reg, code, nowMs) {
  const r = reg.codes[code] || { n: 0, t: 0 };
  reg.codes[code] = { n: r.n + 1, t: nowMs };
  return reg;
}

/**
 * 6.5 rule 7 (04 3.11 step 5): after a reconnect or a reload, a ready number is announced only
 * when it is not in the registry and became ready within the last 120 s; older ones appear
 * silently.
 */
export function resyncCalls(newlyReady, reg, serverNowMs) {
  return newlyReady.filter((e) => !reg.codes[e.code] && e.at_ms >= serverNowMs - RESYNC_WINDOW_MS);
}

// ---- adaptive quiet volume (BUILD_SPEC 11.8; 04 5.4) ----------------------------------------

/**
 * One 30 s check: 3 or fewer numbers shown for 2 minutes lowers the master by 6 dB; 5 or more
 * brings it back; 4 keeps the current level (hysteresis). `st` is { quiet, lowSince }.
 */
export function adaptiveStep(st, shown, nowMs) {
  if (shown <= ADAPTIVE_QUIET_AT) {
    const lowSince = st.lowSince ?? nowMs;
    return { quiet: st.quiet || nowMs - lowSince >= ADAPTIVE_QUIET_AFTER_MS, lowSince };
  }
  if (shown >= ADAPTIVE_LOUD_AT) return { quiet: false, lowSince: null };
  return { quiet: st.quiet, lowSince: null };
}

/** Master gain 0..1 from the volume step (percent) and the adaptive state. */
export function masterGain(stepPercent, quiet, adaptive) {
  const base = Math.min(100, Math.max(0, Number(stepPercent) || 0)) / 100;
  return adaptive && quiet ? base * ADAPTIVE_FACTOR : base;
}

// ---- motion budget (04 7) --------------------------------------------------------------------

/**
 * "More than 5 visual changes within 1 s are applied without animation": note(count, now)
 * returns true while the window holds 5 changes or fewer.
 */
export function createBurstGuard(limit = BURST_LIMIT, windowMs = BURST_WINDOW_MS) {
  let marks = [];
  return {
    note(count, nowMs) {
      marks = marks.filter((m) => nowMs - m.at < windowMs);
      if (count > 0) marks.push({ at: nowMs, count });
      return marks.reduce((sum, m) => sum + m.count, 0) <= limit;
    },
  };
}

// ---- sound state (04 3.8, 4.2, 6.4) ----------------------------------------------------------

/**
 * The header sound state: "muted" (staff muted this screen), "locked" (the browser still blocks
 * audio), "chime_only" (no Indonesian voice, or speech switched off) or "active".
 */
export function soundState({ audio, muted, speech }) {
  if (muted) return "muted";
  if (audio !== "running") return "locked";
  return speech ? "active" : "chime_only";
}

/** Initials of up to two words, uppercase (the logo fallback; pos_ui::components::monogram_text). */
export function monogramText(name) {
  const letters = String(name || "").split(/\s+/).map((w) => [...w].find((c) => /[\p{L}\p{N}]/u.test(c)))
    .filter(Boolean).slice(0, 2).join("").toUpperCase();
  return letters || "?";
}

/** Fills {n}, {jam} and {kode} placeholders. */
export function fill(text, values = {}) {
  return String(text).replace(/\{(n|jam|kode)\}/g, (m, k) => (k in values ? String(values[k]) : m));
}
