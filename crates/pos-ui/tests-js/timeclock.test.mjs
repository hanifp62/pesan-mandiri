// node --test crates/pos-ui/tests-js: the server-corrected clock (BUILD_SPEC 9.7 timeclock.js).
import { test } from "node:test";
import assert from "node:assert/strict";
import { setServerNow, now, offset, isSynced, every } from "../assets/js/timeclock.js";

test("now() follows the server clock, not the device clock", () => {
  assert.equal(isSynced(), false);
  setServerNow(Date.now() + 90_000);
  assert.equal(isSynced(), true);
  assert.ok(Math.abs(offset() - 90_000) < 50);
  assert.ok(Math.abs(now() - (Date.now() + 90_000)) < 50);
  setServerNow("not a number");
  assert.ok(Math.abs(offset() - 90_000) < 50, "invalid input is ignored");
});

test("every() ticks on whole seconds and stops", async () => {
  let ticks = 0;
  const stop = every(1000, () => {
    ticks += 1;
  });
  await new Promise((r) => setTimeout(r, 2300));
  stop();
  const seen = ticks;
  assert.ok(seen >= 1 && seen <= 3, `ticks ${seen}`);
  await new Promise((r) => setTimeout(r, 1200));
  assert.equal(ticks, seen, "no tick after stop()");
});
