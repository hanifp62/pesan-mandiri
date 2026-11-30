// node --test crates/pos-web-customer/tests-js: BUILD_SPEC 6.5 rule 8. While a menu page is open
// it refetches the menu snapshot at `paused_until` and at `next_open_at` (server-corrected time
// plus 1 s), next to the `outlet` events. Driven with node:test fake timers.
import { test, mock } from "node:test";
import assert from "node:assert/strict";
import { REFETCH_SLACK_MS, createRefetchTimers, refetchDelays } from "../assets/js/menu-timers.js";

const NOW = 1795748400000;

test("delays are the future moments plus 1 s; past ones are skipped", () => {
  assert.equal(REFETCH_SLACK_MS, 1000);
  assert.deepEqual(refetchDelays({ paused_until: NOW + 15 * 60000, next_open_at: null }, NOW), [15 * 60000 + 1000]);
  assert.deepEqual(refetchDelays({ paused_until: null, next_open_at: NOW + 3600000 }, NOW), [3600000 + 1000]);
  assert.deepEqual(refetchDelays({ paused_until: NOW - 1, next_open_at: NOW }, NOW), []);
  assert.deepEqual(refetchDelays(null, NOW), []);
  assert.deepEqual(refetchDelays({ paused_until: "soon" }, NOW), []);
});

test("refetches at paused_until + 1 s, not before", () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    let calls = 0;
    const timers = createRefetchTimers({ now: () => NOW, refetch: () => { calls += 1; } });
    assert.equal(timers.update({ ordering_paused: true, paused_until: NOW + 30 * 60000, next_open_at: null }), 1);
    mock.timers.tick(30 * 60000);
    assert.equal(calls, 0, "not at paused_until itself");
    mock.timers.tick(1000);
    assert.equal(calls, 1, "one refetch 1 s after paused_until");
    mock.timers.tick(24 * 3600000);
    assert.equal(calls, 1, "a timer fires once");
  } finally {
    mock.timers.reset();
  }
});

test("refetches at next_open_at + 1 s for a closed outlet", () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    let calls = 0;
    const timers = createRefetchTimers({ now: () => NOW, refetch: () => { calls += 1; } });
    timers.update({ is_open: false, next_open_at: NOW + 2 * 3600000, paused_until: null });
    mock.timers.tick(2 * 3600000 + 999);
    assert.equal(calls, 0);
    mock.timers.tick(1);
    assert.equal(calls, 1);
  } finally {
    mock.timers.reset();
  }
});

test("a new outlet state replaces the pending timers; stop clears them", () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    let calls = 0;
    let t = NOW;
    const timers = createRefetchTimers({ now: () => t, refetch: () => { calls += 1; } });
    assert.equal(timers.update({ paused_until: NOW + 60000, next_open_at: NOW + 120000 }), 2);
    t = NOW + 10000;
    assert.equal(timers.update({ paused_until: null, next_open_at: null }), 0, "resumed: nothing pending");
    mock.timers.tick(10 * 60000);
    assert.equal(calls, 0, "the replaced timers never fire");
    timers.update({ paused_until: t + 5000 });
    timers.stop();
    mock.timers.tick(60000);
    assert.equal(calls, 0, "stop() cancels");
  } finally {
    mock.timers.reset();
  }
});

test("uses the server-corrected clock it is given", () => {
  const set = [];
  const timers = createRefetchTimers({
    now: () => NOW + 5000,
    refetch: () => {},
    setTimer: (fn, ms) => { set.push(ms); return set.length; },
    clearTimer: () => {},
  });
  timers.update({ paused_until: NOW + 65000 });
  assert.deepEqual(set, [61000]);
});
