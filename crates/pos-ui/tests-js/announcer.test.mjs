// node --test crates/pos-ui/tests-js: the TV announcer (BUILD_SPEC 11.3 to 11.5): the 04 5.5 queue
// with a fake clock and 5.2-shaped TvCalls, the 11.5 voice ranking, and the 04 6.5 rule "cancel
// once before the first speak after unlock" with mock Web Audio and speech engines.
import { test } from "node:test";
import assert from "node:assert/strict";

// ---- mock speech engine and Web Audio (installed before the modules load) -----------------
const engine = { voices: [], log: [], listeners: new Map() };
globalThis.speechSynthesis = {
  getVoices: () => engine.voices,
  cancel: () => engine.log.push("cancel"),
  speak: (u) => {
    engine.log.push(`speak:${u.text}`);
    setTimeout(() => u.onend && u.onend(), 0);
  },
  addEventListener: (n, fn) => engine.listeners.set(n, fn),
  removeEventListener: (n) => engine.listeners.delete(n),
};
globalThis.SpeechSynthesisUtterance = class {
  constructor(text) {
    this.text = text;
  }
};
class MockAudioContext {
  constructor() {
    this.state = "running";
    this.currentTime = 0;
    this.destination = {};
  }
  createGain() {
    return { gain: { value: 1, cancelScheduledValues() {}, setValueAtTime() {}, linearRampToValueAtTime() {} }, connect: (n) => n };
  }
  createBuffer() {
    return {};
  }
  createBufferSource() {
    return { connect: () => {}, start: () => {} };
  }
  resume() {
    return Promise.resolve();
  }
}

const voice = (name, lang, localService) => ({ name, lang, localService });

const { createAnnouncer, batchSentence, isIndonesian, indonesianVoices, setPreferredVoice, speakId } =
  await import("../assets/js/announcer.js");
const audio = await import("../assets/js/audio.js");

function fakeClock() {
  let t = 0;
  let seq = 0;
  const timers = new Map();
  return {
    now: () => t,
    setTimer(fn, ms) {
      seq += 1;
      timers.set(seq, { at: t + ms, fn });
      return seq;
    },
    clearTimer(id) {
      timers.delete(id);
    },
    async advance(ms) {
      const end = t + ms;
      for (;;) {
        let next = null;
        for (const [id, tm] of timers) if (tm.at <= end && (!next || tm.at < next[1].at)) next = [id, tm];
        if (!next) break;
        timers.delete(next[0]);
        t = next[1].at;
        next[1].fn();
        for (let i = 0; i < 5; i += 1) await Promise.resolve();
      }
      t = end;
      for (let i = 0; i < 5; i += 1) await Promise.resolve();
    },
  };
}

function harness(overrides = {}) {
  const clock = fakeClock();
  const log = [];
  const announcer = createAnnouncer({
    chime: (id) => {
      log.push([clock.now(), "chime", id]);
      return id === "tv_ready_call" ? 1.91 : 0.58;
    },
    speak: (text) => {
      log.push([clock.now(), "speak", text]);
      return new Promise((resolve) => clock.setTimer(() => resolve("end"), 4000));
    },
    canSpeak: () => true,
    cancel: () => log.push([clock.now(), "cancel"]),
    now: clock.now,
    setTimer: clock.setTimer,
    clearTimer: clock.clearTimer,
    ...overrides,
  });
  return { clock, log, announcer };
}

// A TvCall exactly as BUILD_SPEC 5.2 and the 6.4 allowlist define it.
const call = (code, kind = "first") => ({
  code,
  kind,
  at_ms: 1795755600000,
  speech: {
    lang: "id-ID",
    spoken_code: `${code[0]} ${Number(code.slice(2))}`,
    primary: `Nomor antrean ${code}, pesanan siap diambil.`,
    repeat: `Sekali lagi, nomor antrean ${code}, pesanan siap diambil.`,
    recall: `Panggilan ulang. Nomor antrean ${code}, pesanan siap diambil.`,
  },
});

test("a 5.2 TvCall is accepted; the 05 shape without code is refused", () => {
  const { announcer } = harness();
  assert.equal(announcer.call(call("A-023")), true);
  assert.equal(announcer.call({ queue_code: "A-024", kind: "first", speech: null }), false, "keys on code (6.4)");
  assert.equal(announcer.call({ code: "", kind: "first" }), false);
  assert.equal(announcer.call(null), false);
});

test("single first call: gather 800 ms, chime, voice after 1.2 s, repeat after 700 ms", async () => {
  const { clock, log, announcer } = harness();
  announcer.call(call("A-023"));
  await clock.advance(799);
  assert.equal(log.length, 0, "waits for the gather window");
  await clock.advance(1);
  assert.deepEqual(log[0], [800, "chime", "tv_ready_call"]);
  await clock.advance(1200);
  assert.deepEqual(log[1], [2000, "speak", "Nomor antrean A-023, pesanan siap diambil."]);
  await clock.advance(4000 + 700);
  assert.deepEqual(log[2], [6700, "speak", "Sekali lagi, nomor antrean A-023, pesanan siap diambil."]);
  await clock.advance(10000);
  assert.equal(log.length, 3, "nothing else plays");
});

test("calls inside the gather window become one batch sentence without repeat", async () => {
  const { clock, log, announcer } = harness();
  announcer.call(call("A-023"));
  await clock.advance(300);
  announcer.call(call("Q-024"));
  await clock.advance(20000);
  const speech = log.filter((e) => e[1] === "speak").map((e) => e[2]);
  assert.deepEqual(speech, ["Nomor antrean A 23 dan Q 24, pesanan siap diambil."]);
  assert.equal(log.filter((e) => e[1] === "chime").length, 1, "one chime for the batch");
  assert.equal(batchSentence(["A 1", "A 2", "A 3"]), "Nomor antrean A 1, A 2, dan A 3, pesanan siap diambil.");
});

test("recall speaks once; no voice means chime only; invalid codes are dropped", async () => {
  const a = harness();
  a.announcer.call(call("A-030", "recall"));
  await a.clock.advance(20000);
  assert.deepEqual(a.log.filter((e) => e[1] === "speak").map((e) => e[2]), ["Panggilan ulang. Nomor antrean A-030, pesanan siap diambil."]);

  const b = harness({ canSpeak: () => false });
  b.announcer.call(call("A-031"));
  await b.clock.advance(20000);
  assert.deepEqual(b.log.map((e) => e[1]), ["chime"], "S2 only, no repeat");

  const c = harness({ isValid: (code) => code !== "A-032" });
  c.announcer.call(call("A-032"));
  await c.clock.advance(20000);
  assert.equal(c.log.length, 0, "collected before start: dropped silently");

  const d = harness();
  d.announcer.call({ ...call("A-033"), speech: null });
  await d.clock.advance(20000);
  assert.deepEqual(d.log.map((e) => e[1]), ["chime"], "out of the spoken range: chime only");
});

test("single flight with 600 ms cooldown and priority over the new-order chime", async () => {
  const { clock, log, announcer } = harness();
  announcer.call(call("A-040"));
  announcer.newOrder();
  await clock.advance(30000);
  const kinds = log.filter((e) => e[1] === "chime").map((e) => e[2]);
  assert.equal(kinds[0], "tv_ready_call", "calls run before the soft chime");
  assert.ok(log.find((e) => e[2] && e[2].startsWith("Sekali lagi")), "the first call completed with its repeat");
  assert.equal(kinds.includes("tv_new_order"), false, "the new-order chime expired unplayed (5 s)");
});

test("same code within 20 s stays silent; at most 4 audible calls; clear() empties the queue", async () => {
  const { clock, log, announcer } = harness();
  assert.equal(announcer.call(call("A-050")), true);
  await clock.advance(5000);
  assert.equal(announcer.call(call("A-050", "recall")), false, "within 20 s of the last audible call");
  await clock.advance(30000);
  for (let i = 0; i < 3; i += 1) {
    assert.equal(announcer.call(call("A-050", "recall")), true);
    await clock.advance(25000);
  }
  assert.equal(announcer.call(call("A-050", "recall")), false, "fifth audible call refused");
  announcer.resetCounts();
  assert.equal(announcer.call(call("A-050", "recall")), true, "new business day");
  announcer.clear();
  assert.equal(announcer.size(), 0);
  assert.ok(log.some((e) => e[1] === "cancel"));
});

test("new-order chime plays alone at once and is coalesced to one per 8 s", async () => {
  const { clock, log, announcer } = harness();
  announcer.newOrder();
  assert.deepEqual(log[0], [0, "chime", "tv_new_order"], "idle queue: plays at once");
  await clock.advance(2000);
  announcer.newOrder();
  await clock.advance(6000);
  assert.equal(log.filter((e) => e[2] === "tv_new_order").length, 1, "second one dropped after 5 s unplayed");
  await clock.advance(5000);
  announcer.newOrder();
  await clock.advance(1000);
  assert.equal(log.filter((e) => e[2] === "tv_new_order").length, 2, "allowed again after 8 s");
});

test("Indonesian voice detection accepts id, in and ind with either separator", () => {
  for (const lang of ["id-ID", "id_ID", "in-ID", "ind", "ID"]) assert.equal(isIndonesian(lang), true, lang);
  for (const lang of ["en-US", "idx", "", undefined]) assert.equal(isIndonesian(lang), false, String(lang));
});

test("voices rank saved first, then exact id-ID, then other Indonesian; local before network", () => {
  engine.voices = [
    voice("English", "en-US", true),
    voice("Network id-ID", "id-ID", false),
    voice("Legacy in", "in-ID", true),
    voice("Local id_ID", "id_ID", true),
    voice("Network ind", "ind", false),
  ];
  setPreferredVoice(null);
  assert.deepEqual(indonesianVoices().map((v) => v.name), ["Local id_ID", "Network id-ID", "Legacy in", "Network ind"]);
  setPreferredVoice("Network ind");
  assert.equal(indonesianVoices()[0].name, "Network ind", "the voice saved on this device wins");
  setPreferredVoice(null);
});

test("speech is cancelled once before the first speak after each unlock (04 6.5)", async () => {
  engine.voices = [voice("Local id_ID", "id_ID", true)];
  engine.log = [];
  await speakId("Sebelum unlock.");
  assert.deepEqual(engine.log, ["speak:Sebelum unlock."], "no unlock yet: nothing to prime");
  globalThis.AudioContext = MockAudioContext;
  engine.log = [];
  assert.equal(audio.unlock(), "running");
  assert.deepEqual(engine.log, ["cancel"], "unlock primes the engine once");
  await speakId("Nomor antrean A dua puluh tiga, pesanan siap diambil.");
  await speakId("Sekali lagi.");
  assert.deepEqual(engine.log, ["cancel", "speak:Nomor antrean A dua puluh tiga, pesanan siap diambil.", "speak:Sekali lagi."]);
  audio.unlock();
  assert.equal(engine.log.at(-1), "cancel", "a later unlock primes again");
  delete globalThis.AudioContext;
});
