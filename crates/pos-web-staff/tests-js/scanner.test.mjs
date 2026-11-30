// node --test crates/pos-web-staff/tests-js: the scanner burst protection of Kasir (BUILD_SPEC
// 12.5, 06 SEC-32): a keyboard-wedge burst blocks the cash confirmation for 700 ms after its
// last key, a person's typing never does, and the payload, typed-code and settle rules.
import { test } from "node:test";
import assert from "node:assert/strict";

import {
  ACTIVATION_GUARD_MS,
  BURST_GAP_MS,
  createBurstGuard,
  displayCode,
  inputState,
  isLookalike,
  payloadCode,
  payloadMode,
  readyToLookUp,
  typedCode,
  typedLength,
} from "../assets/js/scanner.js";

test("a scanner burst blocks the confirmation for 700 ms after its last key", () => {
  const g = createBurstGuard();
  // "PM-K7P-4Q2" + Enter at 8 ms per key
  let t = 1000;
  let burst = false;
  for (let i = 0; i < 11; i += 1) {
    burst = g.key(t);
    t += 8;
  }
  const last = t - 8;
  assert.equal(burst, true);
  assert.equal(g.inBurst(), true);
  assert.equal(g.activationBlocked(last), true, "the trailing Enter cannot confirm");
  assert.equal(g.activationBlocked(last + ACTIVATION_GUARD_MS - 1), true);
  assert.equal(g.activationBlocked(last + ACTIVATION_GUARD_MS), false, "free again after 700 ms");
});

test("a person typing never counts as a burst", () => {
  const g = createBurstGuard();
  let t = 0;
  for (let i = 0; i < 12; i += 1) {
    assert.equal(g.key(t), false, `key ${i}`);
    t += 120;
  }
  assert.equal(g.inBurst(), false);
  assert.equal(g.activationBlocked(t), false);
});

test("two quick keys are not a burst, the third is", () => {
  const g = createBurstGuard();
  assert.equal(g.key(0), false);
  assert.equal(g.key(BURST_GAP_MS - 1), false);
  assert.equal(g.key(2 * (BURST_GAP_MS - 1)), true);
  // a pause ends the run
  assert.equal(g.key(1000), false);
  assert.equal(g.inBurst(), false);
});

test("reset forgets the burst", () => {
  const g = createBurstGuard();
  for (let t = 0; t < 50; t += 5) g.key(t);
  assert.equal(g.activationBlocked(60), true);
  g.reset();
  assert.equal(g.activationBlocked(60), false);
  assert.equal(g.inBurst(), false);
});

test("custom thresholds are honoured", () => {
  const g = createBurstGuard({ gapMs: 10, minKeys: 2, guardMs: 100 });
  g.key(0);
  assert.equal(g.key(5), true);
  assert.equal(g.activationBlocked(104), true);
  assert.equal(g.activationBlocked(105), false);
});

test("look-alike characters", () => {
  for (const ch of ["0", "O", "o", "1", "I", "i", "L", "l"]) assert.equal(isLookalike(ch), true, ch);
  for (const ch of ["K", "7", "P", "2", "-", " ", "", "OO"]) assert.equal(isLookalike(ch), false, ch);
});

test("payload mode: the PM- marker and QR URLs", () => {
  assert.equal(payloadMode("PM-K7P-4Q2"), true);
  assert.equal(payloadMode("pm-k7p"), true);
  assert.equal(payloadMode("https://kantin.example/q/abc"), true);
  assert.equal(payloadMode("/pesanan/abc"), true);
  assert.equal(payloadMode("K7P-4Q2"), false);
  assert.equal(payloadMode("k7p4q2"), false);
  assert.equal(payloadMode(""), false);
  assert.equal(payloadMode(null), false);
});

test("typed and scanned codes", () => {
  assert.equal(typedCode("k7p 4q2"), "K7P4Q2");
  assert.equal(typedCode(" K7P-4Q2 "), "K7P4Q2");
  assert.equal(typedCode("K7P4Q"), null, "too short");
  assert.equal(typedCode("K7P4Q22"), null, "too long");
  assert.equal(typedCode("K0P4Q2"), null, "0 is not in the alphabet");
  assert.equal(payloadCode("PM-K7P-4Q2"), "K7P4Q2");
  assert.equal(payloadCode("pm-k7p-4q2"), "K7P4Q2");
  assert.equal(payloadCode("PM-K7P4Q2"), null);
  assert.equal(typedLength("K7P-4"), 4);
  assert.equal(displayCode("K7P4Q2"), "K7P-4Q2");
  assert.equal(displayCode("K7P"), "K7P");
});

test("input states and the lookup without Enter", () => {
  assert.equal(inputState(""), "empty");
  assert.equal(inputState("K7P"), "partial");
  assert.equal(inputState("K7P-4Q2"), "code");
  assert.equal(inputState("PM-K7P"), "payload");
  assert.equal(readyToLookUp("K7P-4Q2"), true, "a complete typed code settles");
  assert.equal(readyToLookUp("K7P-4Q"), false);
  assert.equal(readyToLookUp("PM-K7P-4Q2"), true, "a complete payload settles");
  assert.equal(readyToLookUp("https://kantin.example/q/abc"), false, "a typed URL waits for Enter");
  assert.equal(readyToLookUp("https://kantin.example/q/abc", { burst: true }), true, "a scanned URL settles");
});
