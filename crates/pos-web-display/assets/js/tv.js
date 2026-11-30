// Queue TV page (BUILD_SPEC 5.6, 10.3 D1 to D6, 11; research 04). Renders the server's TV
// snapshot, follows the TV stream through pos-ui sse.js, plays calls through the one shared
// announcer of this device, and runs the audio unlock, the sound panel, full screen, the
// cursor, the wake lock, adaptive volume, the clock and the 04 3.10 ladder (reconnecting,
// stale, offline). It never registers a service worker (D-37). Every sentence comes from the
// page's <template id="tv-copy">, every number from the snapshot or the stream, and the DOM is
// built with dom.js (text only). Pure rules live in tv-model.js (node --test).

import { request } from "../../ui/js/api.js";
import { connect } from "../../ui/js/sse.js";
import { isMuted, onStateChange, play, setMaster, setMuted, state as audioState, unlock } from "../../ui/js/audio.js";
import { cancelSpeech, createAnnouncer, indonesianVoices, setPreferredVoice, speakId, voicesReady } from "../../ui/js/announcer.js";
import { keepAwake, wakeLockStatus } from "../../ui/js/wakelock.js";
import { every, now, setServerNow } from "../../ui/js/timeclock.js";
import { hhmm } from "../../ui/js/format.js";
import { announce, h, setText } from "../../ui/js/dom.js";
import * as M from "./tv-model.js";

const MUTE_KEY = "pm_tv_muted";
const REGISTRY_KEY = "pm_tv_announced";
const SHORTCUTS_KEY = "pm_tv_shortcuts";
const EVENTS = ["tv.order_queued", "tv.order_ready", "tv.order_recalled", "tv.order_unready",
  "tv.order_removed", "tv.settings", "tv.reset", "tv.test"];
const TOAST_MS = 6000;
const WAKE_TOAST_MS = 15000;
const WAKE_CHECK_MS = 10000;
const CORNERS_MS = 3000;
const CURSOR_MS = 3000;
const PROBE_MS = 15000;
const UNLOCK_VOICE_DELAY_MS = 700;
const EASE = "cubic-bezier(0.2, 0.8, 0.2, 1)";
const EASE_EXIT = "cubic-bezier(0.4, 0, 1, 1)";

const $ = (id) => document.getElementById(id);

// ---- copy, icons, storage -------------------------------------------------------------------
function readCopy() {
  const out = {};
  const tpl = $("tv-copy");
  if (tpl instanceof HTMLTemplateElement) {
    for (const node of tpl.content.querySelectorAll("[data-k]")) out[node.dataset.k] = node.textContent;
  }
  return out;
}
const T = readCopy();
const t = (key, values) => M.fill(T[key] ?? "", values);

function iconNode(name) {
  const tpl = $("tv-icons");
  const svg = tpl instanceof HTMLTemplateElement ? tpl.content.querySelector(`[data-icon="${name}"]`) : null;
  return svg ? svg.cloneNode(true) : document.createTextNode("");
}

// sessionStorage only (8.F with 20 OA-09 b: the TV keeps its mute flag, the announced-code
// registry, codes only, and the single-key shortcuts flag; none of them holds personal data)
function sessionGet(key) {
  try {
    return JSON.parse(sessionStorage.getItem(key) || "null");
  } catch (_) {
    return null;
  }
}
function sessionSet(key, value) {
  try {
    sessionStorage.setItem(key, JSON.stringify(value));
  } catch (_) {
    // storage refused (private mode): the value lives for this page only
  }
}

function readSnapshot() {
  const node = $("tv-data");
  try {
    return node ? JSON.parse(node.textContent) : null;
  } catch (_) {
    return null;
  }
}

// ---- state ----------------------------------------------------------------------------------
const stage = $("tv-stage");
const el = {
  header: $("tv-header"), banner: $("tv-banner"), bannerBody: $("tv-banner-body"),
  outlet: $("tv-outlet"), logo: $("tv-logo"), demo: $("tv-demo"),
  sound: $("tv-sound"), soundIcon: $("tv-sound-icon"), soundLabel: $("tv-sound-label"),
  fs: $("tv-fs"), clock: $("tv-clock"),
  prep: $("tv-prep"), prepCount: $("tv-prep-count"), prepList: $("tv-prep-list"), prepEmpty: $("tv-prep-empty"),
  ready: $("tv-ready"), readyCount: $("tv-ready-count"), readyList: $("tv-ready-list"),
  call: $("tv-call"), callCode: $("tv-call-code"), callSide: $("tv-call-side"), callLabel: $("tv-call-label"),
  callMode: $("tv-call-mode"), callIdle: $("tv-call-idle"),
  notice: $("tv-notice"), noticeTitle: $("tv-notice-title"), noticeBody: $("tv-notice-body"),
  guide: $("tv-guide"), unlockBar: $("tv-unlock"), unlockOn: $("tv-unlock-on"), silent: $("tv-silent"),
  unlockLead: $("tv-unlock-lead"), unlockToast: $("tv-unlock-toast"),
  panel: $("tv-panel"), volume: $("tv-volume"), voice: $("tv-voice"), voiceField: $("tv-voice-field"),
  voiceNote: $("tv-voice-note"), test: $("tv-test"), mute: $("tv-mute"), muteLabel: $("tv-mute-label"),
  shortcuts: $("tv-shortcuts-switch"), cornersOn: $("tv-corners-on"),
  panelClose: $("tv-panel-close"), toast: $("tv-toast"), corners: $("tv-corners"),
};

const initial = readSnapshot();
if (initial) setServerNow(initial.server_time_ms);
const st = M.emptyState();
const first = M.applySnapshot(st, initial, { initial: true });
let registry = M.readRegistry(sessionGet(REGISTRY_KEY), st.business_date);
let bootId = initial && typeof initial.boot_id === "string" ? initial.boot_id : null;
let lastEventId = 0;
// the last good message, the sse.js state and the polling proof (04 3.10, 3.11; tv-model.js)
const link = M.newLink(now());
let connLevel = "healthy";
let errorState = false;
let lastProbe = 0;
let mutedByChoice = sessionGet(MUTE_KEY) === true;
let speechBlocked = false;
let unlocking = false;
// WCAG 2.1.4: M, F and S (and a letter that unlocks) work until staff switch them off in the
// sound panel; the choice survives a reload of this tab (8.F with 20 OA-09 b, pm_tv_shortcuts)
let shortcutsOn = M.shortcutsSetting(sessionGet(SHORTCUTS_KEY));
let probeUtterance = null;
let volume = M.DEFAULT_VOLUME;
let voiceChoice = "auto";
let adaptive = { quiet: false, lowSince: null };
let panelOpen = false;
let toastText = "";
let toastTimer = 0;
let wakeTimer = 0;
let cornersTimer = 0;
let cursorTimer = 0;
let conn = null;

const saveRegistry = () => sessionSet(REGISTRY_KEY, registry);
function newDay(date) {
  registry = M.newRegistry(date);
  saveRegistry();
  announcer.resetCounts();
}

// ---- sound -----------------------------------------------------------------------------------
const speechOn = () => st.settings.voice && voiceChoice !== "off" && indonesianVoices().length > 0;
const soundMode = () => M.soundState({
  audio: speechBlocked ? "suspended" : audioState(),
  muted: mutedByChoice || isMuted(),
  speech: speechOn(),
});
const soundAllowed = () => audioState() === "running" && !speechBlocked && !isMuted()
  && (connLevel === "healthy" || connLevel === "reconnecting");
const announcer = createAnnouncer({
  isValid: (code) => st.ready.some((e) => e.code === code),
  canSpeak: () => speechOn(),
});

function applyGain() {
  setMaster(M.masterGain(volume, adaptive.quiet, st.settings.adaptive_volume));
}

/**
 * Runs fn once the AudioContext reports "running" (resume() resolves after the gesture), or
 * onTimeout when it does not within timeoutMs.
 */
function whenRunning(fn, timeoutMs = 2000, onTimeout = () => {}) {
  let done = false;
  let off = () => {};
  const timer = setTimeout(() => {
    done = true;
    off();
    onTimeout();
  }, timeoutMs);
  const run = () => {
    if (done || audioState() !== "running") return;
    done = true;
    clearTimeout(timer);
    off();
    fn();
  };
  off = onStateChange(run);
  run();
}

const isKiosk = () => !document.fullscreenElement && window.innerWidth >= screen.width && window.innerHeight >= screen.height;
function requestFullscreen() {
  const root = document.documentElement;
  if (typeof root.requestFullscreen !== "function") return;
  const p = root.requestFullscreen();
  if (p && typeof p.catch === "function") p.catch(() => {});
}

/**
 * The unlock of 04 4.2, inside the gesture: resume audio, clear stale speech, full screen (unless
 * already full screen or kiosk), wake lock, S1 and "Suara pengumuman aktif.", then a toast. The
 * same path unmutes. A second key or click before the context runs changes nothing (one S1).
 */
function activateSound({ fullscreen = true } = {}) {
  if (unlocking) return;
  unlocking = true;
  unlock();
  speechBlocked = false;
  mutedByChoice = false;
  sessionSet(MUTE_KEY, false);
  setMuted(false);
  applyGain();
  if (fullscreen && !document.fullscreenElement && !isKiosk()) requestFullscreen();
  keepAwake("tv");
  whenRunning(() => {
    unlocking = false;
    play("tv_new_order");
    setTimeout(() => {
      voicesReady(1500).then(() => {
        if (speechOn() && soundAllowed() && !announcer.busy()) speakId(T.unlock_sentence);
      });
    }, UNLOCK_VOICE_DELAY_MS);
  }, 2000, () => {
    unlocking = false;
  });
  // Chrome lists its voices lazily: decide "no Indonesian voice" only once the list is known
  voicesReady(1500).then(() => {
    const noVoice = st.settings.voice && voiceChoice !== "off" && indonesianVoices().length === 0;
    showToast(noVoice ? T.toast_no_voice : T.toast_unlocked, TOAST_MS);
    refreshSound();
  });
  clearTimeout(wakeTimer);
  wakeTimer = setTimeout(() => {
    if (wakeLockStatus() !== "held") showToast(T.toast_wake_lock, WAKE_TOAST_MS);
  }, WAKE_CHECK_MS);
  refreshSound();
}

function muteByChoice() {
  mutedByChoice = true;
  sessionSet(MUTE_KEY, true);
  setMuted(true);
  announcer.clear();
  cancelSpeech();
  refreshSound();
}

function toggleMute() {
  if (soundMode() === "muted") activateSound({ fullscreen: false });
  else muteByChoice();
}

/** A call (04 5.5, 5.6): always visual and spoken to screen readers; audible when allowed. */
function handleCall(c) {
  announce(t("call_sr", { kode: c.code }));
  soundCall(c);
}

/** The audible part of a call: lock, mute and a stale screen, then the 04 5.6 limits. */
function soundCall(c) {
  if (!soundAllowed()) return;
  const n = now();
  if (!M.canCall(registry, c.code, n)) return;
  if (announcer.call(c)) {
    M.noteCall(registry, c.code, n);
    saveRegistry();
  }
}

/**
 * The calls a snapshot brings (04 3.11 steps 3 and 5): one status message names them all
 * (04 9, SC 4.1.3), then each is played under the same limits as an event. The first load
 * (`live: false`) only plays: its numbers are already on the page a screen reader opens with.
 */
function runSnapshotCalls(res, { live }) {
  const calls = M.snapshotCalls(res, registry, now());
  if (calls.length === 0) return;
  if (live) announce(t("call_sr", { kode: M.joinCodes(calls.map((c) => c.code), T.list_and) }));
  for (const c of calls) soundCall(c);
}

function playTest() {
  if (soundMode() === "locked" || soundMode() === "muted") activateSound({ fullscreen: false });
  whenRunning(() => announcer.test(T.test_sentence));
}

/** "Tes Suara di TV" from the counter (D-45). */
function remoteTest() {
  if (soundAllowed()) announcer.test(T.test_sentence);
  else showToast(T[M.remoteTestToast(soundMode(), shortcutsOn)], TOAST_MS);
}

/** 04 4.2: load -> AudioContext -> silent speech probe; "not-allowed" means locked. */
function probeSpeech() {
  const synth = globalThis.speechSynthesis;
  if (!synth || typeof globalThis.SpeechSynthesisUtterance !== "function" || audioState() !== "running") return;
  const u = new globalThis.SpeechSynthesisUtterance("tes");
  u.volume = 0;
  u.lang = "id-ID";
  u.onerror = (ev) => {
    if (ev && ev.error === "not-allowed") {
      speechBlocked = true;
      refreshSound();
    }
  };
  probeUtterance = u;
  try {
    synth.speak(u);
  } catch (_) {
    speechBlocked = true;
  }
}

function refreshSound() {
  const mode = soundMode();
  const key = { active: "sound_active", locked: "sound_locked", muted: "sound_muted", chime_only: "sound_chime_only" }[mode];
  setText(el.soundLabel, T[key] ?? "");
  el.soundIcon.replaceChildren(iconNode(mode === "active" || mode === "chime_only" ? "speaker-high" : "speaker-slash"));
  // the label names the action ("Matikan Suara" / "Nyalakan Suara"), so no aria-pressed: a
  // changing label with a pressed state reads backwards (WAI-ARIA APG button pattern)
  el.mute.dataset.muted = String(mode === "muted");
  setText(el.muteLabel, mode === "muted" ? T.unmute : T.mute);
  stage.dataset.sound = mode;
  renderBottom();
}

// ---- bottom row: guidance strip, unlock bar, sound panel, toast (one at a time) ---------------
function fade(node) {
  if (typeof node.animate === "function") node.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 150, easing: "linear" });
}

function renderBottom() {
  const mode = soundMode();
  // one row, one message: the panel, then the unlock bar while sound is locked (a toast then
  // speaks inside the bar, so its buttons and the focus stay), then a toast, then the strip
  const showPanel = panelOpen;
  const showUnlock = !showPanel && mode === "locked";
  const showToast = !showPanel && !showUnlock && toastText !== "";
  const showGuide = !showPanel && !showUnlock && !showToast;
  const barToast = showUnlock && toastText !== "";
  el.unlockLead.hidden = barToast;
  el.unlockToast.hidden = !barToast;
  if (barToast && el.unlockToast.textContent !== toastText) setText(el.unlockToast, toastText);
  for (const [node, show] of [[el.panel, showPanel], [el.unlockBar, showUnlock], [el.toast, showToast], [el.guide, showGuide]]) {
    if (node.hidden === !show) continue;
    node.hidden = !show;
    if (show) fade(node);
  }
  if (showToast && el.toast.textContent !== toastText) setText(el.toast, toastText);
  // 04 4.2: "Aktifkan Suara" holds the focus, so a remote's OK hits it; a control the viewer
  // already focused keeps it
  const lost = !document.activeElement || document.activeElement === document.body;
  if (showUnlock && lost) el.unlockOn.focus({ preventScroll: true });
}

function showToast(text, ms) {
  toastText = text || "";
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => {
    toastText = "";
    renderBottom();
  }, ms);
  renderBottom();
  // inside the unlock bar the sentence is not a live region: say it through the status region
  if (toastText && !el.unlockBar.hidden) announce(toastText);
}

function fillVoices() {
  const voices = indonesianVoices();
  const chosen = voiceChoice === "auto" ? (voices[0] ? voices[0].name : "") : voiceChoice;
  el.voice.replaceChildren(
    ...voices.map((v) => h("option", { value: v.name, selected: chosen === v.name }, v.name)),
    h("option", { value: "", selected: voiceChoice === "off" || voices.length === 0 }, T.voice_off),
  );
  el.voice.disabled = voices.length === 0;
  // nothing to pick: the note, with what to do, takes the picker's place (04 4.2, 6.4 rule 4)
  el.voiceField.hidden = voices.length === 0;
  el.voiceNote.hidden = voices.length > 0;
}

function openPanel() {
  panelOpen = true;
  el.sound.setAttribute("aria-expanded", "true");
  fillVoices();
  renderBottom();
  el.volume.focus();
}

function closePanel({ focusBack = true } = {}) {
  panelOpen = false;
  el.sound.setAttribute("aria-expanded", "false");
  renderBottom();
  if (focusBack) el.sound.focus();
}

function showCorners() {
  el.corners.hidden = false;
  clearTimeout(cornersTimer);
  cornersTimer = setTimeout(() => {
    el.corners.hidden = true;
  }, CORNERS_MS);
}

function toggleFullscreen() {
  if (document.fullscreenElement) {
    const p = document.exitFullscreen();
    if (p && typeof p.catch === "function") p.catch(() => {});
  } else {
    requestFullscreen();
  }
}

function refreshFs() {
  const full = Boolean(document.fullscreenElement);
  el.fs.hidden = isKiosk() || typeof document.documentElement.requestFullscreen !== "function";
  el.fs.setAttribute("aria-label", full ? T.fullscreen_exit : T.fullscreen);
  el.fs.replaceChildren(iconNode(full ? "arrows-in" : "arrows-out"));
}

// ---- settings and header ----------------------------------------------------------------------
function renderLogo() {
  const current = el.logo.firstElementChild;
  if (st.outlet.logo_url) {
    if (current && current.tagName === "IMG" && current.getAttribute("src") === st.outlet.logo_url) return;
    el.logo.replaceChildren(h("img", { class: "tv-logo", src: st.outlet.logo_url, alt: st.outlet.name }));
    return;
  }
  const text = M.monogramText(st.outlet.name);
  if (current && current.classList.contains("tv-monogram") && current.textContent === text) return;
  el.logo.replaceChildren(h("span", { class: "tv-monogram", "aria-hidden": "true" }, text));
}

function applySettings() {
  const s = st.settings;
  document.documentElement.dataset.theme = s.theme;
  const scheme = document.querySelector('meta[name="color-scheme"]');
  if (scheme) scheme.setAttribute("content", s.theme);
  document.body.classList.toggle("tv-safe-25", s.safe_margin_permille === 25);
  document.body.classList.toggle("tv-safe-50", s.safe_margin_permille === 50);
  document.body.classList.toggle("reduce-motion", s.reduce_motion === "on");
  if (st.outlet.name && el.outlet.textContent !== st.outlet.name) {
    setText(el.outlet, st.outlet.name);
    document.title = `${document.title.split(" · ")[0]} · ${st.outlet.name}`;
  }
  el.demo.hidden = !st.outlet.demo;
  renderLogo();
  applyGain();
}

// ---- rendering with motion (04 7) --------------------------------------------------------------
const burst = M.createBurstGuard();
const running = new Set();
let frame = 0;
let firstRender = true;
let lastKeys = { prep: new Set(), ready: new Set(), live: null };

const reducedMotion = () => st.settings.reduce_motion === "on"
  || (typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches);

function run(node, keyframes, duration, easing) {
  if (typeof node.animate !== "function") return;
  const a = node.animate(keyframes, { duration, easing });
  running.add(a);
  const done = () => running.delete(a);
  a.onfinish = done;
  a.oncancel = done;
}

function enter(node, fu) {
  if (reducedMotion()) run(node, [{ opacity: 0 }, { opacity: 1 }], 120, "linear");
  else run(node, [{ opacity: 0, transform: `translateY(${0.6 * fu}px)` }, { opacity: 1, transform: "none" }], 200, EASE);
}

function flip(node, from, to) {
  const dx = from.left - to.left;
  const dy = from.top - to.top;
  if (reducedMotion() || (Math.abs(dx) < 0.5 && Math.abs(dy) < 0.5)) return;
  run(node, [{ transform: `translate(${dx}px, ${dy}px)` }, { transform: "none" }], 200, EASE);
}

function flipFromCard(node, from, to) {
  if (reducedMotion() || !from || to.height === 0) return;
  const scale = from.height / to.height;
  const keys = [
    { transformOrigin: "0 0", transform: `translate(${from.left - to.left}px, ${from.top - to.top}px) scale(${scale})` },
    { transformOrigin: "0 0", transform: "none" },
  ];
  run(node, keys, 250, EASE);
}

/** The leaving number fades at its old place while the list has already moved on. */
function ghostExit(node, rect) {
  if (reducedMotion() || !rect || typeof node.animate !== "function") return;
  const ghost = node.cloneNode(true);
  ghost.classList.add("tv-ghost");
  ghost.setAttribute("aria-hidden", "true");
  ghost.removeAttribute("data-key");
  for (const [prop, value] of [["left", rect.left], ["top", rect.top], ["width", rect.width], ["height", rect.height]]) {
    ghost.style.setProperty(prop, `${value}px`);
  }
  document.body.append(ghost);
  const a = ghost.animate([{ opacity: 1, transform: "none" }, { opacity: 0, transform: "scale(0.96)" }], { duration: 150, easing: EASE_EXIT, fill: "forwards" });
  const done = () => ghost.remove();
  a.onfinish = done;
  a.oncancel = done;
  running.add(a);
}

function codeItem(code, kind) {
  return h("li", { class: `tv-code ${kind}${M.isLong(code) ? " is-long" : ""}`, "data-key": code }, code);
}

function renderList(ol, items, kind, ctx) {
  const old = new Map();
  for (const li of Array.from(ol.children)) {
    old.set(li.dataset.key, { li, rect: ctx.animate ? li.getBoundingClientRect() : null });
  }
  const next = items.map((it) => {
    if (it.more !== undefined) {
      const li = old.has("more") ? old.get("more").li : h("li", { class: "tv-more", "data-key": "more" });
      setText(li, t("more", { n: it.more }));
      return li;
    }
    return old.has(it.code) ? old.get(it.code).li : codeItem(it.code, kind);
  });
  const keep = new Set(next.map((li) => li.dataset.key));
  ol.replaceChildren(...next);
  if (!ctx.animate) return;
  for (const [key, o] of old) {
    if (!keep.has(key) && key !== "more") ghostExit(o.li, o.rect);
  }
  for (const li of next) {
    const key = li.dataset.key;
    const to = li.getBoundingClientRect();
    if (old.has(key)) flip(li, old.get(key).rect, to);
    else if (ctx.origin && ctx.origin.code === key) flipFromCard(li, ctx.origin.rect, to);
    else enter(li, ctx.fu);
  }
}

function renderCard(card, ctx) {
  const before = el.callCode.hidden ? null : el.callCode.textContent;
  el.call.dataset.call = card.state;
  const hasCode = card.code !== null;
  el.callCode.hidden = !hasCode;
  el.callSide.hidden = !hasCode;
  el.callIdle.hidden = hasCode;
  if (!hasCode) {
    setText(el.callIdle, card.state === "idle_after" ? T.idle_after : T.idle_empty);
    return;
  }
  setText(el.callCode, card.code);
  el.callCode.classList.toggle("is-long", M.isLong(card.code));
  setText(el.callLabel, card.state === "stale" ? T.call_last : T.call_live);
  if (card.mode) {
    const label = card.mode === "dine_in" ? T.mode_dine_in : T.mode_takeaway;
    el.callMode.replaceChildren(iconNode(card.mode === "dine_in" ? "fork-knife" : "bag"), h("span", {}, label));
    el.callMode.hidden = false;
  } else {
    el.callMode.hidden = true;
  }
  if (ctx.animate && card.state === "live" && card.code !== before) {
    const keys = reducedMotion()
      ? [{ opacity: 0 }, { opacity: 1 }]
      : [{ opacity: 0, transform: "scale(0.96)" }, { opacity: 1, transform: "none" }];
    for (const node of [el.callCode, el.callSide]) run(node, keys, reducedMotion() ? 150 : 250, EASE);
  }
}

const keysOf = (items) => new Set(items.filter((it) => it.code).map((it) => it.code));
const changed = (a, b) => [...a].filter((k) => !b.has(k)).length + [...b].filter((k) => !a.has(k)).length;

function render() {
  for (const a of running) a.finish();
  const v = M.view(st, connLevel);
  stage.dataset.conn = connLevel;
  const down = connLevel === "reconnecting" || connLevel === "stale" || connLevel === "offline";
  // the banner replaces the header (04 3.10), but the outlet name stays the view's h1 for
  // assistive technology (10.0): tv.css hides the replaced header visually and drops its controls
  el.header.classList.toggle("tv-header-replaced", down);
  el.banner.hidden = !down;
  const jam = hhmm(link.lastOk, st.utc_offset_minutes);
  if (down) setText(el.bannerBody, t("banner_body", { jam }));
  const notice = connLevel === "offline" ? ["offline_title", "offline_body"]
    : connLevel === "error" ? ["error_title", "error_body"] : null;
  el.notice.hidden = !notice;
  el.prep.hidden = Boolean(notice);
  el.ready.hidden = Boolean(notice);
  if (notice) {
    setText(el.noticeTitle, t(notice[0], { jam }));
    setText(el.noticeBody, t(notice[1], { jam }));
  }
  setText(el.prepCount, t("count", { n: v.preparingCount }));
  setText(el.readyCount, t("count", { n: v.readyCount }));
  el.prepEmpty.hidden = v.preparingCount > 0;

  const keys = { prep: keysOf(v.preparing), ready: keysOf(v.readyList), live: v.card.code };
  const changes = changed(lastKeys.prep, keys.prep) + changed(lastKeys.ready, keys.ready) + (keys.live !== lastKeys.live ? 1 : 0);
  const withinBudget = burst.note(changes, Date.now());
  const animate = !firstRender && withinBudget && !notice && document.visibilityState === "visible";
  const fu = stage.getBoundingClientRect().width / 100;
  const prevLive = el.callCode.hidden ? null : el.callCode.textContent;
  const origin = animate && prevLive && prevLive !== v.card.code ? { code: prevLive, rect: el.callCode.getBoundingClientRect() } : null;
  const ctx = { animate, fu, origin };
  renderCard(v.card, ctx);
  renderList(el.prepList, v.preparing, "tv-code-prep", ctx);
  renderList(el.readyList, v.readyList, "tv-code-ready", ctx);
  lastKeys = keys;
  firstRender = false;
}

function scheduleRender() {
  if (frame) return;
  frame = requestAnimationFrame(() => {
    frame = 0;
    render();
  });
}

// ---- connection ladder (04 3.10, 3.11) ----------------------------------------------------------
function recomputeLevel() {
  const level = errorState ? "error" : M.linkLevel(link, now());
  if (level === connLevel) return;
  connLevel = level;
  if (level === "stale" || level === "offline") announcer.clear();
  scheduleRender();
}

/**
 * A good message (snapshot, event, ping, hello): the level is updated at once, before its calls
 * run, so a screen that was stale plays them (6.5 rule 7; AC-TV-10).
 */
function markFresh() {
  M.linkFresh(link, now());
  errorState = false;
  recomputeLevel();
}

/** While unhealthy, ask the snapshot every 15 s: a 404 means the outlet address is unknown. */
async function probe() {
  lastProbe = Date.now();
  const res = await request("GET", snapshotUrl, { timeoutMs: 8000 });
  if (res.status === 404) {
    errorState = true;
    recomputeLevel();
  } else if (res.ok) {
    errorState = false;
    if (conn) conn.refresh();
  }
}

function onSnapshot(snap) {
  if (!snap || typeof snap !== "object") return;
  if (typeof snap.boot_id === "string" && snap.boot_id !== bootId) {
    bootId = snap.boot_id;
    lastEventId = 0;
  }
  if (Number(snap.seq) < lastEventId) {
    // a snapshot computed before an event already applied: ask again instead of going back
    setTimeout(() => conn && conn.refresh(), 0);
    return;
  }
  markFresh();
  const res = M.applySnapshot(st, snap);
  if (res.dayChanged || registry.business_date !== st.business_date) newDay(st.business_date);
  applySettings();
  runSnapshotCalls(res, { live: true });
  refreshSound();
  scheduleRender();
}

function runEffect(fx) {
  switch (fx.type) {
    case "new_order":
      if (st.settings.new_order_chime && soundAllowed()) announcer.newOrder();
      break;
    case "call":
      handleCall(fx.call);
      break;
    case "settings":
      applySettings();
      refreshSound();
      break;
    case "reset":
      newDay(fx.business_date || st.business_date);
      if (conn) conn.refresh();
      break;
    case "test":
      remoteTest();
      break;
    case "refresh":
      if (conn) conn.refresh();
      break;
    default:
      // "cancel": the announcer drops a queued call whose number left (04 5.5 rule 3)
      break;
  }
}

function onTvEvent(name) {
  return (data, ev) => {
    markFresh();
    const id = Number(ev && ev.lastEventId);
    if (Number.isFinite(id) && id > lastEventId) lastEventId = id;
    for (const fx of M.applyEvent(st, name, data)) runEffect(fx);
    scheduleRender();
  };
}

function tick() {
  const n = now();
  const clock = hhmm(n, st.utc_offset_minutes);
  if (el.clock.textContent !== clock) setText(el.clock, clock);
  if (M.expire(st, n).length > 0) scheduleRender();
  recomputeLevel();
  if (connLevel !== "healthy" && Date.now() - lastProbe >= PROBE_MS) probe();
}

// ---- input --------------------------------------------------------------------------------------
/** The screen's visible, enabled controls in page order (header, unlock bar or sound panel). */
function controls() {
  return Array.from(stage.querySelectorAll("button, select, input"))
    .filter((n) => !n.disabled && n.getClientRects().length > 0);
}

/** Arrow keys move the focus to the previous or next control, wrapping (a remote's D-pad, 04 4.2). */
function moveFocus(step) {
  const list = controls();
  if (list.length === 0) return;
  const i = list.indexOf(document.activeElement);
  const next = i < 0 ? (step > 0 ? 0 : list.length - 1) : (i + step + list.length) % list.length;
  list[next].focus();
}

function onKeydown(ev) {
  if (ev.defaultPrevented || ev.ctrlKey || ev.metaKey || ev.altKey) return;
  const key = ev.key;
  const target = ev.target instanceof Element ? ev.target : null;
  const inSelect = target instanceof HTMLSelectElement;
  if (soundMode() === "locked" && key !== "Escape") {
    // 04 4.2 "any key unlocks" (a remote's OK is Enter), except the keys that move the focus to
    // "Lanjut Tanpa Suara" (WCAG 2.1.1) and, with shortcuts off, printable keys (WCAG 2.1.4)
    const onControl = Boolean(target && target.closest("#tv-silent, #tv-panel, #tv-fs, #tv-sound"));
    const action = M.lockedKeyAction(key, { onControl, shortcuts: shortcutsOn });
    if (action === "unlock") {
      if (!ev.repeat) activateSound();
      ev.preventDefault();
      return;
    }
    if (action === "tab" || action === "none") return;
  }
  // a remote's D-pad and OK (04 4.2): the arrows move the focus (a picker keeps up and down for
  // its value), and OK toggles the shortcuts switch
  const onSwitch = Boolean(el.shortcuts) && target === el.shortcuts;
  const act = M.controlKey(key, inSelect ? "picker" : onSwitch ? "switch" : "other");
  if (act === "prev" || act === "next") {
    moveFocus(act === "next" ? 1 : -1);
    ev.preventDefault();
    return;
  }
  if (act === "toggle") {
    if (!ev.repeat) el.shortcuts.click();
    ev.preventDefault();
    return;
  }
  if (ev.repeat) return;
  if (key === "Escape") {
    if (!el.corners.hidden) el.corners.hidden = true;
    else if (panelOpen) closePanel();
    return;
  }
  if (inSelect || !shortcutsOn) return;
  const shortcut = M.shortcutOf(key);
  if (shortcut === "mute") toggleMute();
  else if (shortcut === "fullscreen") toggleFullscreen();
  else if (shortcut === "panel") {
    if (panelOpen) closePanel();
    else openPanel();
  } else return;
  ev.preventDefault();
}

/** aria-keyshortcuts names only keys that work (the sound panel switch turns them off). */
function refreshShortcuts() {
  for (const [node, keys] of [[el.sound, "S"], [el.fs, "F"], [el.mute, "M"]]) {
    if (shortcutsOn) node.setAttribute("aria-keyshortcuts", keys);
    else node.removeAttribute("aria-keyshortcuts");
  }
}

function onClick(ev) {
  wakeCursor();
  if (soundMode() !== "locked") return;
  const target = ev.target instanceof Element ? ev.target : null;
  if (target && target.closest("#tv-panel, #tv-silent, #tv-fs, #tv-sound")) return;
  activateSound();
}

function wakeCursor() {
  document.body.classList.remove("tv-cursor-hidden");
  clearTimeout(cursorTimer);
  cursorTimer = setTimeout(() => document.body.classList.add("tv-cursor-hidden"), CURSOR_MS);
}

function own(node, handler) {
  node.addEventListener("click", (ev) => {
    ev.stopPropagation();
    wakeCursor();
    handler(ev);
  });
}

// ---- start --------------------------------------------------------------------------------------
const snapshotUrl = `/api/tv/${encodeURIComponent(stage.dataset.slug || "")}/snapshot`;
const eventsUrl = `/api/tv/${encodeURIComponent(stage.dataset.slug || "")}/events`;

setMuted(mutedByChoice);
if (!mutedByChoice) unlock(); // no gesture: "running" only when autoplay is allowed (kiosk, 04 4.2)
probeSpeech();
onStateChange(() => refreshSound());
applySettings();
refreshSound();
refreshFs();
render();

own(el.silent, () => muteByChoice());
own(el.sound, () => {
  if (soundMode() === "locked") activateSound({ fullscreen: false });
  if (panelOpen) closePanel();
  else openPanel();
});
own(el.fs, () => {
  if (soundMode() === "locked") activateSound({ fullscreen: false });
  toggleFullscreen();
});
own(el.test, () => playTest());
own(el.mute, () => toggleMute());
own(el.cornersOn, () => showCorners());
own(el.panelClose, () => closePanel());
el.panel.addEventListener("click", (ev) => ev.stopPropagation());
el.volume.addEventListener("change", () => {
  volume = M.VOLUME_STEPS.includes(Number(el.volume.value)) ? Number(el.volume.value) : M.DEFAULT_VOLUME;
  applyGain();
});
if (el.shortcuts) {
  el.shortcuts.checked = shortcutsOn;
  el.shortcuts.addEventListener("change", () => {
    shortcutsOn = el.shortcuts.checked;
    sessionSet(SHORTCUTS_KEY, shortcutsOn);
    refreshShortcuts();
  });
}
refreshShortcuts();
el.voice.addEventListener("change", () => {
  if (el.voice.value === "") {
    voiceChoice = "off";
  } else {
    voiceChoice = el.voice.value;
    setPreferredVoice(voiceChoice);
  }
  refreshSound();
});
document.addEventListener("keydown", onKeydown);
document.addEventListener("click", onClick);
document.addEventListener("pointermove", wakeCursor, { passive: true });
document.addEventListener("fullscreenchange", refreshFs);
window.addEventListener("resize", refreshFs);
wakeCursor();

// polling, no sse.js banner (the 04 3.10 ladder draws the TV's own) and no gap refetch
// (20 OA-09 a); tests/js/tv-stream.test.mjs runs these options against sse.js
conn = connect({
  ...M.STREAM_OPTIONS,
  url: eventsUrl,
  snapshotUrl,
  initial,
  onSnapshot,
  events: Object.fromEntries([
    ...EVENTS.map((name) => [name, onTvEvent(name)]),
    ["ping", () => markFresh()],
  ]),
  onState: (state) => {
    if (state === "live") errorState = false;
    // "live" is fresh by itself; any other state waits for a poll that answers after polling
    // began, never the probe's snapshot from before it (04 3.11 step 3, EXA-03)
    M.linkState(link, state, now());
    recomputeLevel();
  },
  utcOffsetMinutes: st.utc_offset_minutes,
});

keepAwake("tv");
every(1000, tick);
setInterval(() => {
  adaptive = M.adaptiveStep(adaptive, st.preparing.length + st.ready.length, Date.now());
  applyGain();
}, M.ADAPTIVE_CHECK_MS);
voicesReady().then(() => {
  refreshSound();
  if (panelOpen) fillVoices();
});
runSnapshotCalls(first, { live: false });
// keep the probe utterance referenced until it settles (Chrome drops events otherwise, 04 6.5)
if (probeUtterance) probeUtterance.onend = () => { probeUtterance = null; };
