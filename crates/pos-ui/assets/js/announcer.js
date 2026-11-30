// TV announcer (BUILD_SPEC 11.3 to 11.5; 04 5.5, 5.6, 6.4, 6.5): Indonesian speech and the one
// announcement queue per device. Only the TV page imports this module (phones load audio.js
// alone, 13.4 JS budget); it shares audio.js's AudioContext, master gain and mute.
// Calls arrive as the server's TvCall (5.2, 6.4 allowlist): { code, kind: "first" | "recall",
// at_ms, speech: { lang, spoken_code, primary, repeat, recall } | null }. Speech text is always
// built on the server from the queue code only (06 SEC-58); nothing else can reach a speaker.

import { isMuted, masterLevel, onStateChange, play, unlockCount } from "./audio.js";

// ---- voice (04 6.4, 6.5; BUILD_SPEC 11.5) ---------------------------------------------------
const UNHEALTHY_MS = 10 * 60 * 1000;
const WATCHDOG_MS = 12000;
const unhealthy = new Map();
let preferredVoice = null;
let currentUtterance = null;
let primedUnlock = 0;

function synth() {
  return typeof globalThis.speechSynthesis === "object" && globalThis.speechSynthesis ? globalThis.speechSynthesis : null;
}

const normalizedLang = (lang) => String(lang || "").toLowerCase().replace(/_/g, "-");

/** True for id-ID, id_ID, in-ID, ind (Android uses underscores; "in" is the legacy code). */
export function isIndonesian(lang) {
  return /^(id|in|ind)(-|$)/.test(normalizedLang(lang));
}

/**
 * 04 6.5: cancel() once before the first speak() after each unlock, so stale engine state from
 * before the gesture never swallows the first call. Runs at unlock time when this module is
 * already loaded, else right before that first speak().
 */
function primeAfterUnlock() {
  const s = synth();
  if (!s || primedUnlock === unlockCount()) return;
  primedUnlock = unlockCount();
  s.cancel();
}
onStateChange(() => {
  if (unlockCount() > primedUnlock) primeAfterUnlock();
});

/** Remembers the voice chosen in the TV sound panel ("Suara pengumuman", by name). */
export function setPreferredVoice(name) {
  preferredVoice = name || null;
}

/**
 * Indonesian voices only, best first: the voice saved on this device, then exact id-ID before
 * the other Indonesian variants (id-*, in, ind), local voices before network voices within each
 * group (11.5; 04 6.4). Voices marked unhealthy in the last 10 minutes are left out.
 */
export function indonesianVoices() {
  const s = synth();
  if (!s) return [];
  const t = Date.now();
  return s.getVoices()
    .map((v, i) => ({ v, i }))
    .filter(({ v }) => isIndonesian(v.lang) && !((unhealthy.get(v.name) || 0) > t))
    .map(({ v, i }) => ({
      v,
      key: [v.name === preferredVoice ? 0 : 1, normalizedLang(v.lang) === "id-id" ? 0 : 1, v.localService ? 0 : 1, i],
    }))
    .sort((a, b) => {
      for (let k = 0; k < a.key.length; k += 1) if (a.key[k] !== b.key[k]) return a.key[k] - b.key[k];
      return 0;
    })
    .map(({ v }) => v);
}

/** True when an Indonesian voice exists. No candidate means no speech, never an English voice. */
export function hasIndonesianVoice() {
  return indonesianVoices().length > 0;
}

/** Resolves with the Indonesian voices once the browser lists voices (waits at most timeoutMs). */
export function voicesReady(timeoutMs = 3000) {
  const s = synth();
  if (!s) return Promise.resolve([]);
  if (s.getVoices().length > 0) return Promise.resolve(indonesianVoices());
  return new Promise((resolve) => {
    const done = () => {
      clearTimeout(timer);
      s.removeEventListener("voiceschanged", done);
      resolve(indonesianVoices());
    };
    const timer = setTimeout(done, timeoutMs);
    s.addEventListener("voiceschanged", done);
  });
}

/** Stops any speech (watchdog, mute, clear). */
export function cancelSpeech() {
  const s = synth();
  if (s) s.cancel();
  currentUtterance = null;
}

/**
 * Speaks Indonesian text: lang id-ID, rate 0.95, pitch 1, volume = master (BUILD_SPEC 11.5,
 * 04 6.5). Keeps a module-level reference to the utterance until it ends (Chrome may drop the
 * events otherwise). Resolves "end", "error", "timeout" (12 s watchdog, then cancel),
 * "no-voice" or "unsupported".
 */
export function speakId(text, { rate = 0.95, pitch = 1, volume } = {}) {
  const s = synth();
  if (!s || typeof globalThis.SpeechSynthesisUtterance !== "function") return Promise.resolve("unsupported");
  const voice = indonesianVoices()[0];
  if (!voice) return Promise.resolve("no-voice");
  primeAfterUnlock();
  return new Promise((resolve) => {
    const u = new globalThis.SpeechSynthesisUtterance(String(text));
    u.lang = "id-ID";
    u.voice = voice;
    u.rate = rate;
    u.pitch = pitch;
    u.volume = isMuted() ? 0 : (volume ?? masterLevel());
    currentUtterance = u;
    let settled = false;
    const finish = (result) => {
      if (settled) return;
      settled = true;
      clearTimeout(watchdog);
      if (currentUtterance === u) currentUtterance = null;
      resolve(result);
    };
    const watchdog = setTimeout(() => {
      s.cancel();
      finish("timeout");
    }, WATCHDOG_MS);
    u.onend = () => finish("end");
    u.onerror = (ev) => {
      if (["network", "synthesis-failed", "synthesis-unavailable"].includes(ev && ev.error)) {
        unhealthy.set(voice.name, Date.now() + UNHEALTHY_MS);
      }
      finish("error");
    };
    s.speak(u);
  });
}

// ---- announcement queue (04 5.5 rules 1 to 11, 5.6 limits; BUILD_SPEC 11.3) -------------------
const GATHER_MS = 800;
const COOLDOWN_MS = 600;
const VOICE_DELAY_MS = 1200;
const REPEAT_GAP_MS = 700;
const CALL_EXPIRY_MS = 60000;
const NEW_ORDER_EXPIRY_MS = 5000;
const NEW_ORDER_MIN_GAP_MS = 8000;

/** Batch sentence for 2 or 3 spoken codes (04 6.1, mirroring the server's batch_announcement). */
export function batchSentence(spokenCodes) {
  const c = spokenCodes.slice(0, 3);
  if (c.length === 2) return `Nomor antrean ${c[0]} dan ${c[1]}, pesanan siap diambil.`;
  if (c.length === 3) return `Nomor antrean ${c[0]}, ${c[1]}, dan ${c[2]}, pesanan siap diambil.`;
  return null;
}

/**
 * One announcement queue per device: createAnnouncer({ speak, mode }) (BUILD_SPEC 9.7, 11.3).
 * call(tvCall) takes a 5.2 TvCall ({ code, kind: "first" | "recall", at_ms, speech }) and returns
 * false when it is refused (no code, or the 04 5.6 limits); newOrder() queues the soft S1;
 * test(text) plays S2 and a test sentence; clear() empties the queue (mute, lock, stale);
 * resetCounts() starts a new business day. mode "tv" (default) applies the 04 5.6 limits (at most
 * 4 audible calls per code per day, 20 s apart); any other mode lifts them. Dependencies (chime,
 * speak, canSpeak, cancel, isValid, now, setTimer, clearTimer) are injectable for tests.
 */
export function createAnnouncer(deps = {}) {
  const tvLimits = (deps.mode ?? "tv") === "tv";
  const d = {
    mode: "tv",
    chime: (id) => play(id),
    speak: (text) => speakId(text),
    canSpeak: () => hasIndonesianVoice(),
    cancel: () => cancelSpeech(),
    isValid: () => true,
    now: () => Date.now(),
    setTimer: (fn, ms) => setTimeout(fn, ms),
    clearTimer: (t) => clearTimeout(t),
    maxCallsPerCode: tvLimits ? 4 : Infinity,
    minGapMs: tvLimits ? 20000 : 0,
    ...deps,
  };
  let queue = [];
  let busy = false;
  let cooldownUntil = 0;
  let gatherUntil = 0;
  let wakeTimer = null;
  let lastNewOrderAt = -Infinity;
  let generation = 0;
  const audible = new Map();
  const isCall = (it) => it.kind !== "new_order";

  const wake = (ms) => {
    if (wakeTimer !== null) d.clearTimer(wakeTimer);
    wakeTimer = d.setTimer(() => {
      wakeTimer = null;
      pump();
    }, Math.max(0, ms));
  };

  const finish = (gen) => {
    if (gen !== generation) return;
    busy = false;
    cooldownUntil = d.now() + COOLDOWN_MS;
    wake(COOLDOWN_MS);
  };

  const sentences = (batch) => {
    const first = batch[0];
    if (first.kind === "test") return { first: first.text, repeat: null };
    if (batch.length === 1) {
      if (!first.speech) return { first: null, repeat: null };
      return first.kind === "recall"
        ? { first: first.speech.recall, repeat: null }
        : { first: first.speech.primary, repeat: first.speech.repeat };
    }
    const codes = batch.filter((b) => b.speech).map((b) => b.speech.spoken_code);
    if (codes.length === 1) return { first: batch.find((b) => b.speech).speech.primary, repeat: null };
    return { first: batchSentence(codes), repeat: null };
  };

  const start = (batch) => {
    busy = true;
    const gen = generation;
    const t0 = d.now();
    for (const it of batch) {
      if (!it.code) continue;
      const a = audible.get(it.code) || { count: 0, last: -Infinity };
      a.count += 1;
      a.last = t0;
      audible.set(it.code, a);
    }
    const chimeS = d.chime("tv_ready_call") || 0;
    const lines = sentences(batch);
    if (!lines.first || !d.canSpeak()) {
      d.setTimer(() => finish(gen), Math.max(chimeS * 1000, 1));
      return;
    }
    d.setTimer(async () => {
      if (gen !== generation) return;
      await d.speak(lines.first);
      if (gen !== generation) return;
      const waiting = queue.some((it) => isCall(it) && it.expires > d.now());
      if (lines.repeat && !waiting) {
        d.setTimer(async () => {
          if (gen !== generation) return;
          await d.speak(lines.repeat);
          finish(gen);
        }, REPEAT_GAP_MS);
      } else {
        finish(gen);
      }
    }, VOICE_DELAY_MS);
  };

  const startNewOrder = () => {
    busy = true;
    lastNewOrderAt = d.now();
    const gen = generation;
    const s = d.chime("tv_new_order") || 0;
    d.setTimer(() => finish(gen), Math.max(s * 1000, 1));
  };

  function pump() {
    if (busy) return;
    const t = d.now();
    queue = queue.filter((it) => it.expires > t);
    if (queue.length === 0) return;
    if (t < cooldownUntil) {
      wake(cooldownUntil - t);
      return;
    }
    const calls = queue.filter(isCall);
    if (calls.length > 0) {
      if (t < gatherUntil) {
        wake(gatherUntil - t);
        return;
      }
      let batch = [calls[0]];
      if (calls[0].kind === "ready_call") batch = calls.filter((c) => c.kind === "ready_call").slice(0, 3);
      queue = queue.filter((it) => !batch.includes(it));
      batch = batch.filter((it) => it.kind === "test" || d.isValid(it.code));
      if (batch.length === 0) {
        pump();
        return;
      }
      start(batch);
      return;
    }
    const order = queue.find((it) => it.kind === "new_order");
    if (!order) return;
    if (t - lastNewOrderAt < NEW_ORDER_MIN_GAP_MS) {
      wake(lastNewOrderAt + NEW_ORDER_MIN_GAP_MS - t);
      return;
    }
    queue = queue.filter((it) => it !== order);
    startNewOrder();
  }

  const enqueueCall = (item) => {
    const t = d.now();
    const idle = !busy && t >= cooldownUntil && !queue.some(isCall);
    queue.push(item);
    if (idle) gatherUntil = t + GATHER_MS;
    pump();
  };

  return {
    call(tvCall) {
      if (!tvCall || typeof tvCall.code !== "string" || tvCall.code === "") return false;
      const code = tvCall.code;
      const t = d.now();
      const a = audible.get(code);
      if (a && (a.count >= d.maxCallsPerCode || t - a.last < d.minGapMs)) return false;
      queue = queue.filter((it) => it.code !== code);
      enqueueCall({
        kind: tvCall.kind === "recall" ? "recall" : "ready_call",
        code,
        speech: tvCall.speech || null,
        expires: t + CALL_EXPIRY_MS,
      });
      return true;
    },
    newOrder() {
      if (queue.some((it) => it.kind === "new_order")) return false;
      const t = d.now();
      queue.push({ kind: "new_order", expires: t + NEW_ORDER_EXPIRY_MS });
      pump();
      return true;
    },
    test(text) {
      enqueueCall({ kind: "test", text, expires: d.now() + CALL_EXPIRY_MS });
    },
    clear() {
      generation += 1;
      queue = [];
      busy = false;
      gatherUntil = 0;
      if (wakeTimer !== null) d.clearTimer(wakeTimer);
      wakeTimer = null;
      d.cancel();
    },
    resetCounts() {
      audible.clear();
    },
    size() {
      return queue.length;
    },
    busy() {
      return busy;
    },
  };
}
