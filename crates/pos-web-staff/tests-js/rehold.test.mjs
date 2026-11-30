// node --test crates/pos-web-staff/tests-js: the re-hold timer of an open cash bill (BUILD_SPEC
// 12.5, 4.7, D-13): a hold when the bill opens, then a background re-hold every 120 s while the
// page is visible and unlocked, never after 15 minutes.
import { test } from "node:test";
import assert from "node:assert/strict";

import { HOLD_EVERY_MS, HOLD_FOR_MS, createRehold } from "../assets/js/rehold.js";

/** A rehold with a fake clock and timer. */
function harness() {
  const env = { t: 0, visible: true, locked: false, holds: [], timers: new Map(), nextHandle: 1, cancelled: [] };
  const r = createRehold({
    hold: (id, opts) => env.holds.push({ id, background: opts.background, at: env.t }),
    isVisible: () => env.visible,
    isLocked: () => env.locked,
    now: () => env.t,
    every: (fn, ms) => {
      const h = env.nextHandle;
      env.nextHandle += 1;
      env.timers.set(h, { fn, ms });
      return h;
    },
    cancel: (h) => {
      env.timers.delete(h);
      env.cancelled.push(h);
    },
  });
  /** Moves the clock and fires the timer at every interval boundary. */
  env.run = (ms) => {
    const end = env.t + ms;
    while (env.t + HOLD_EVERY_MS <= end) {
      env.t += HOLD_EVERY_MS;
      for (const { fn } of Array.from(env.timers.values())) fn();
    }
    env.t = end;
  };
  return { r, env };
}

test("opening a bill holds it once as a user action", () => {
  const { r, env } = harness();
  r.open("order-1");
  assert.deepEqual(env.holds, [{ id: "order-1", background: false, at: 0 }]);
  assert.equal(r.active(), true);
  assert.equal(r.orderId(), "order-1");
  assert.equal(env.timers.size, 1);
  assert.equal(Array.from(env.timers.values())[0].ms, HOLD_EVERY_MS);
});

test("every re-hold is a background request", () => {
  const { r, env } = harness();
  r.open("order-1");
  env.run(3 * HOLD_EVERY_MS);
  const rehold = env.holds.slice(1);
  assert.equal(rehold.length, 3);
  for (const h of rehold) assert.equal(h.background, true, "X-PM-Background: 1");
});

test("no re-hold while the page is hidden", () => {
  const { r, env } = harness();
  r.open("order-1");
  env.visible = false;
  env.run(2 * HOLD_EVERY_MS);
  assert.equal(env.holds.length, 1);
  env.visible = true;
  env.run(HOLD_EVERY_MS);
  assert.equal(env.holds.length, 2, "resumes once visible again");
});

test("no re-hold while the lock overlay is shown", () => {
  const { r, env } = harness();
  r.open("order-1");
  env.locked = true;
  env.run(4 * HOLD_EVERY_MS);
  assert.equal(env.holds.length, 1, "a locked screen never keeps a bill open");
  assert.equal(r.tick(), false);
});

test("the re-holds stop for good 15 minutes after opening", () => {
  const { r, env } = harness();
  r.open("order-1");
  env.run(HOLD_FOR_MS + 5 * HOLD_EVERY_MS);
  const backgrounds = env.holds.filter((h) => h.background);
  assert.ok(backgrounds.length >= 6 && backgrounds.length <= 7, `got ${backgrounds.length}`);
  for (const h of backgrounds) assert.ok(h.at < HOLD_FOR_MS, `hold at ${h.at}`);
  assert.equal(r.active(), false, "the timer is gone");
  assert.equal(env.timers.size, 0);
  // reopening the bill holds again
  r.open("order-1");
  assert.equal(env.holds.at(-1).background, false);
  assert.equal(r.active(), true);
});

test("closing or opening another bill stops the old timer", () => {
  const { r, env } = harness();
  r.open("order-1");
  r.open("order-2");
  assert.equal(env.timers.size, 1);
  assert.equal(env.cancelled.length, 1);
  env.run(HOLD_EVERY_MS);
  assert.equal(env.holds.at(-1).id, "order-2");
  r.close();
  assert.equal(r.active(), false);
  assert.equal(r.orderId(), null);
  env.run(3 * HOLD_EVERY_MS);
  assert.equal(env.holds.filter((h) => h.id === "order-2").length, 2);
  assert.equal(r.tick(), false);
});

test("re-holds go out through api.js with X-PM-Background: 1", async () => {
  const sent = [];
  globalThis.document = { querySelector: () => null, dispatchEvent: () => true };
  globalThis.fetch = async (url, init) => {
    sent.push({ url, init });
    return new Response(JSON.stringify({ expires_at: 1 }), { status: 200, headers: { "Content-Type": "application/json" } });
  };
  const { request } = await import("../../pos-ui/assets/js/api.js");
  const { sendHold } = await import("../assets/js/rehold.js");
  let t = 0;
  let locked = false;
  const pending = [];
  const r = createRehold({
    hold: (id, opts) => pending.push(sendHold(request, id, opts.background)),
    now: () => t,
    isLocked: () => locked,
    every: () => 1,
    cancel: () => {},
  });
  r.open("8d6f0f2e-2b51-4c79-9a8f-0d3e1b2c3d4e");
  t += HOLD_EVERY_MS;
  r.tick();
  locked = true;
  t += HOLD_EVERY_MS;
  r.tick();
  await Promise.all(pending);
  assert.equal(sent.length, 2, "nothing goes out while locked");
  assert.equal(sent[0].url, "/api/staff/bills/8d6f0f2e-2b51-4c79-9a8f-0d3e1b2c3d4e/hold");
  assert.equal(sent[0].init.method, "POST");
  assert.equal(sent[0].init.headers["X-PM-Background"], undefined, "the open is the cashier's own action");
  assert.equal(sent[1].init.headers["X-PM-Background"], "1", "the re-hold is background");
});
