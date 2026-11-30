// Shared audio core (BUILD_SPEC 11.1, 11.2; 04 D3): the exact 04 5.2 sounds, one AudioContext
// and one master gain per page (one URL, one module instance, 9.8), unlock inside a user gesture,
// master volume, mute and vibration. Every sound duplicates a visual change (WCAG 1.3.3); nothing
// here is the only signal. No audio files, nothing resembling any brand jingle.
// The TV's speech and announcement queue live in announcer.js, which imports this module, so a
// phone page loads only this core (13.4 JS budget).

// ---- 04 5.2 reference implementation (verbatim) -------------------------------------------
const NOTE = { E5: 659.26, G5: 783.99, C6: 1046.5, D6: 1174.66, E6: 1318.51, G6: 1567.98 };
const P = (decay, d2, d3) => (d3 ? [[1, 1, decay], [2, 0.3, d2], [3, 0.08, d3]] : [[1, 1, decay], [2, 0.25, d2]]);
export const SOUNDS = {
  tv_new_order: { peak: 0.16, attack: 0.012, notes: [{ at: 0, f: NOTE.E5, wave: 'sine', partials: [[1, 1, 0.55], [2, 0.25, 0.30]] }] },
  tv_ready_call: { peak: 0.30, attack: 0.008, notes: [
    { at: 0.00, f: NOTE.G5, wave: 'sine', partials: P(0.90, 0.45, 0.27) },
    { at: 0.24, f: NOTE.C6, wave: 'sine', partials: P(0.90, 0.45, 0.27) },
    { at: 0.48, f: NOTE.E6, wave: 'sine', partials: P(1.40, 0.70, 0.42) }] },
  kitchen_new_ticket: { peak: 0.50, attack: 0.004, hold: 0.09, notes: [
    { at: 0.00, f: NOTE.D6, wave: 'triangle', partials: [[1, 1, 0.08]] },
    { at: 0.22, f: NOTE.D6, wave: 'triangle', partials: [[1, 1, 0.08]] }] },
  phone_ready: { peak: 0.40, attack: 0.006, notes: [
    ...[0, 0.60].flatMap((o) => [
      { at: o + 0.00, f: NOTE.C6, wave: 'sine', partials: P(0.45, 0.22) },
      { at: o + 0.12, f: NOTE.E6, wave: 'sine', partials: P(0.45, 0.22) }]),
    { at: 0.24, f: NOTE.G6, wave: 'sine', partials: P(0.45, 0.22) },
    { at: 0.84, f: NOTE.G6, wave: 'sine', partials: P(0.80, 0.40) }] },
};
export function schedule(ctx, dest, id, t0) {          // returns the end time
  const s = SOUNDS[id], hold = s.hold || 0; let end = t0;
  for (const n of s.notes) for (const [mult, amp, decay] of n.partials) {
    const osc = ctx.createOscillator(), g = ctx.createGain(), t = t0 + n.at, stop = t + s.attack + hold + decay + 0.02;
    osc.type = n.wave; osc.frequency.value = n.f * mult;
    g.gain.setValueAtTime(0, t);
    g.gain.linearRampToValueAtTime(s.peak * amp, t + s.attack);
    if (hold) g.gain.setValueAtTime(s.peak * amp, t + s.attack + hold);
    g.gain.exponentialRampToValueAtTime(0.0001, t + s.attack + hold + decay);
    osc.connect(g).connect(dest); osc.start(t); osc.stop(stop); end = Math.max(end, stop);
  }
  return end;
}
// ---- end of the 04 listing ------------------------------------------------------------------

// Payment detected on the phone (BUILD_SPEC 11.2: the S1 parameters).
SOUNDS.phone_paid = SOUNDS.tv_new_order;

let ctx = null;
let master = null;
let level = 1;
let muted = false;
let unlocks = 0;
const listeners = new Set();

function notify() {
  for (const fn of listeners) {
    try {
      fn(state());
    } catch (_) {
      // a listener error must not stop the others
    }
  }
}

/** "unsupported" | "locked" (no context yet) | "suspended" | "running" | "interrupted" | "closed". */
export function state() {
  if (!ctx) {
    return typeof globalThis.AudioContext === "function" || typeof globalThis.webkitAudioContext === "function"
      ? "locked"
      : "unsupported";
  }
  return ctx.state;
}

/** Subscribes to audio state changes (also fired by every unlock()); returns an unsubscribe function. */
export function onStateChange(fn) {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

/** How many times unlock() ran on this page (announcer.js primes speech once per unlock, 04 6.5). */
export function unlockCount() {
  return unlocks;
}

/**
 * Unlocks audio. Call synchronously inside a user gesture handler (click, keydown, pointerdown)
 * with no await before it (02 4.6): creates the context, resumes it, plays a one-sample silent
 * buffer (primes iOS) and returns the resulting state. The UI shows the real state afterwards.
 */
export function unlock() {
  const AC = globalThis.AudioContext || globalThis.webkitAudioContext;
  if (typeof AC !== "function") return "unsupported";
  if (!ctx) {
    ctx = new AC();
    master = ctx.createGain();
    master.gain.value = muted ? 0 : level;
    master.connect(ctx.destination);
    ctx.onstatechange = notify;
  }
  if (ctx.state !== "running" && typeof ctx.resume === "function") {
    const p = ctx.resume();
    if (p && typeof p.then === "function") p.then(notify, notify);
  }
  try {
    const buf = ctx.createBuffer(1, 1, 22050);
    const src = ctx.createBufferSource();
    src.buffer = buf;
    src.connect(ctx.destination);
    src.start(0);
  } catch (_) {
    // priming is best effort
  }
  unlocks += 1;
  notify();
  return ctx.state;
}

/** Plays a sound now; returns its length in seconds (0 when audio is locked or muted). */
export function play(id) {
  if (!ctx || ctx.state !== "running" || muted || !SOUNDS[id]) return 0;
  const t0 = ctx.currentTime + 0.02;
  return schedule(ctx, master, id, t0) - ctx.currentTime;
}

const lastPlayed = new Map();

/** Plays a sound at most once per windowMs (kitchen: tickets within 2 s share one S3, 11.7). */
export function playCoalesced(id, windowMs = 2000) {
  const t = Date.now();
  if (t - (lastPlayed.get(id) || 0) < windowMs) return 0;
  lastPlayed.set(id, t);
  return play(id);
}

/** Master gain 0..1 with a short ramp (TV 5 steps, default 0.8; kitchen ticket_volume / 5). */
export function setMaster(gain, rampMs = 50) {
  level = Math.min(1, Math.max(0, Number(gain) || 0));
  if (master && ctx && !muted) {
    master.gain.cancelScheduledValues(ctx.currentTime);
    master.gain.setValueAtTime(master.gain.value, ctx.currentTime);
    master.gain.linearRampToValueAtTime(level, ctx.currentTime + rampMs / 1000);
  }
}

/** Current master gain. */
export function masterLevel() {
  return level;
}

/** Mute ramps the master to 0 in 50 ms and stops speech (04 5.7); unmute never replays. */
export function setMuted(flag) {
  muted = Boolean(flag);
  if (master && ctx) {
    master.gain.cancelScheduledValues(ctx.currentTime);
    master.gain.setValueAtTime(master.gain.value, ctx.currentTime);
    master.gain.linearRampToValueAtTime(muted ? 0 : level, ctx.currentTime + 0.05);
  }
  if (muted) {
    try {
      if (globalThis.speechSynthesis) globalThis.speechSynthesis.cancel();
    } catch (_) {
      // no speech engine: nothing to stop
    }
  }
  notify();
}

/** True while muted. */
export function isMuted() {
  return muted;
}

/** Vibrates where supported (never on iOS Safari); needs a prior user gesture. */
export function vibrate(pattern) {
  try {
    if (typeof navigator.vibrate === "function") return navigator.vibrate(pattern);
  } catch (_) {
    // ignored: vibration is an extra channel only
  }
  return false;
}
