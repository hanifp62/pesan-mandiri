// node --test crates/pos-web-staff/tests-js: the pure board rules of Antrean Dapur (10.2 S4;
// 03 S4.4, S4.9): where a voided ticket stays, the undo windows a reload keeps, and the count of
// the overflow pill "{n} Tiket Lagi di Bawah".
import { test } from "node:test";
import assert from "node:assert/strict";

import { calledAgainAt, hiddenBelow, joinCodes, openUndos, pillState, voidColumn } from "../assets/js/board.js";

const voided = (from) => ({ status: "voided", last_transition: { from, to: "voided", kind: "voided" } });

test("a voided ticket stays in the column it was in (UX-08)", () => {
  assert.equal(voidColumn(voided("queued")), "queued");
  assert.equal(voidColumn(voided("preparing")), "preparing");
  assert.equal(voidColumn(voided("ready")), "ready");
  assert.equal(voidColumn(voided("completed")), "ready");
  // without the void event the step times decide
  assert.equal(voidColumn({ status: "voided", preparing_at: 5 }), "preparing");
  assert.equal(voidColumn({ status: "voided", ready_at: 9, preparing_at: 5 }), "ready");
  assert.equal(voidColumn({ status: "voided", last_transition: { from: "queued", to: "preparing" } }), "queued");
  assert.equal(voidColumn({ status: "voided" }), "queued");
});

test("a reload inside the 5 s keeps this account's undo (UX-12)", () => {
  const step = (over) => ({ transition_id: 7, from: "queued", to: "preparing", kind: "forward", by_name: "Dapur Contoh", undo_until: 10_000, ...over });
  const board = {
    queued: [],
    preparing: [
      { order_id: "a", queue_code: "Q-001", status: "preparing", last_transition: step({}) },
      { order_id: "b", queue_code: "Q-002", status: "preparing", last_transition: step({ by_name: "Kasir Contoh" }) },
      { order_id: "c", queue_code: "Q-003", status: "preparing", last_transition: step({ undo_until: 4_000 }) },
      { order_id: "d", queue_code: "Q-004", status: "preparing", last_transition: step({ kind: "return" }) },
    ],
    ready: [{ order_id: "e", queue_code: "Q-005", status: "ready", last_transition: step({ to: "preparing" }) }],
    recently_completed: [{ order_id: "f", queue_code: "Q-006", status: "completed", last_transition: step({ from: "ready", to: "completed", transition_id: 9 }) }],
  };
  const open = openUndos(board, "Dapur Contoh", 5_000);
  assert.deepEqual([...open.keys()], ["a", "f"]);
  assert.deepEqual(open.get("a"), { transitionId: 7, until: 10_000, code: "Q-001", from: "queued" });
  assert.equal(open.get("f").transitionId, 9);
  // after the window, or without a name, nothing comes back
  assert.equal(openUndos(board, "Dapur Contoh", 10_000).size, 0);
  assert.equal(openUndos(board, "", 5_000).size, 0);
  assert.equal(openUndos(null, "Dapur Contoh", 5_000).size, 0);
});

test("the overflow pill counts the tickets below the visible part (UX-09)", () => {
  assert.deepEqual(hiddenBelow([0, 200, 400, 600], 500), { count: 1, first: 3 });
  assert.deepEqual(hiddenBelow([0, 200, 400, 600], 405), { count: 2, first: 2 });
  assert.deepEqual(hiddenBelow([0, 200], 800), { count: 0, first: -1 });
  assert.deepEqual(hiddenBelow([], 100), { count: 0, first: -1 });
});

test("only a call after the first one reads Dipanggil ulang (UX-13)", () => {
  // the step into Siap Diambil is the first call: same stamp as ready_at
  assert.equal(calledAgainAt({ ready_at: 1000, last_called_at: 1000 }), null);
  assert.equal(calledAgainAt({ ready_at: 1000, last_called_at: 9000 }), 9000);
  assert.equal(calledAgainAt({ ready_at: 1000, last_called_at: 1000 }, 5000), 5000);
  assert.equal(calledAgainAt(null, null), null);
});

test("the pill names the voids below and scrolls to the first of them (R2-03)", () => {
  const t = (top, isVoid = false) => ({ top, isVoid });
  // a 600 px list: two tickets in view, three below, one of them voided
  const list = [t(0), t(300), t(620), t(900, true), t(1200)];
  assert.deepEqual(pillState(list, 600), { count: 3, voids: 1, target: 3 });
  // no void below: the first hidden ticket, as before
  assert.deepEqual(pillState([t(0, true), t(300), t(620)], 600), { count: 1, voids: 0, target: 2 });
  // scrolled to the end: nothing below, the void above is the board note's job
  assert.deepEqual(pillState(list, 1500), { count: 0, voids: 0, target: -1 });
  // a ticket starting within 8 px of the edge counts as below, voided or not
  assert.deepEqual(pillState([t(0), t(595, true)], 600), { count: 1, voids: 1, target: 1 });
});

test("queue codes read as an Indonesian list (R2-03 board note)", () => {
  assert.equal(joinCodes(["Q-022"]), "Q-022");
  assert.equal(joinCodes(["Q-022", "Q-025"]), "Q-022 dan Q-025");
  assert.equal(joinCodes(["Q-022", "Q-025", "A-031"]), "Q-022, Q-025, dan A-031");
  assert.equal(joinCodes([]), "");
});
