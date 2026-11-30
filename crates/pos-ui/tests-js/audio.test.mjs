// node --test crates/pos-ui/tests-js: the 04 5.2 sounds of audio.js with a mock AudioContext (no
// real audio). The TV announcement queue and voice are tested in announcer.test.mjs.
import { test } from "node:test";
import assert from "node:assert/strict";
import { SOUNDS, schedule, state, unlock, unlockCount } from "../assets/js/audio.js";

function mockContext() {
  const oscillators = [];
  const param = () => {
    const calls = [];
    return {
      calls,
      value: 0,
      setValueAtTime: (v, t) => calls.push(["set", v, t]),
      linearRampToValueAtTime: (v, t) => calls.push(["lin", v, t]),
      exponentialRampToValueAtTime: (v, t) => calls.push(["exp", v, t]),
    };
  };
  const node = () => ({ connect(n) { return n; } });
  return {
    oscillators,
    createOscillator() {
      const o = { ...node(), type: "", frequency: { value: 0 }, startAt: null, stopAt: null,
        start(t) { this.startAt = t; }, stop(t) { this.stopAt = t; } };
      oscillators.push(o);
      return o;
    },
    createGain() {
      const g = { ...node(), gain: param() };
      const last = oscillators[oscillators.length - 1];
      if (last) last.gain = g.gain;
      return g;
    },
  };
}

const near = (a, b, eps = 1e-6) => Math.abs(a - b) < eps;

test("S1 to S4 follow the 04 5.2 table", () => {
  const expectations = {
    tv_new_order: { count: 2, base: [659.26], length: 0.58 },
    tv_ready_call: { count: 9, base: [783.99, 1046.5, 1318.51], length: 1.91 },
    kitchen_new_ticket: { count: 2, base: [1174.66], length: 0.41 },
    phone_ready: { count: 12, base: [1046.5, 1318.51, 1567.98], length: 1.67 },
  };
  for (const [id, exp] of Object.entries(expectations)) {
    const ctx = mockContext();
    const end = schedule(ctx, {}, id, 10);
    assert.equal(ctx.oscillators.length, exp.count, `${id} oscillator count`);
    for (const f of exp.base) {
      assert.ok(ctx.oscillators.some((o) => near(o.frequency.value, f)), `${id} has ${f} Hz`);
    }
    assert.ok(Math.abs(end - 10 - exp.length) < 0.02, `${id} length ${end - 10}`);
    for (const o of ctx.oscillators) {
      const peak = SOUNDS[id].peak;
      const lin = o.gain.calls.find((c) => c[0] === "lin");
      assert.ok(lin[1] <= peak + 1e-9, `${id} never exceeds its peak gain`);
      assert.ok(o.gain.calls.some((c) => c[0] === "exp" && c[1] === 0.0001), `${id} decays to 0.0001`);
    }
  }
  assert.equal(SOUNDS.phone_paid, SOUNDS.tv_new_order, "phone_paid uses the S1 parameters");
  assert.equal(ctxWave("kitchen_new_ticket"), "triangle");
});

function ctxWave(id) {
  const ctx = mockContext();
  schedule(ctx, {}, id, 0);
  return ctx.oscillators[0].type;
}

test("unlock without Web Audio reports unsupported and counts nothing", () => {
  assert.equal(state(), "unsupported");
  assert.equal(unlock(), "unsupported");
  assert.equal(unlockCount(), 0);
});

