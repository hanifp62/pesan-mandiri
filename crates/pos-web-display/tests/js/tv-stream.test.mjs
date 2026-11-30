// node --test crates/pos-web-display/tests/js: the TV's stream options (tv-model.js
// STREAM_OPTIONS, which tv.js spreads into pos-ui sse.js connect) run against the real sse.js with
// a mock EventSource and fetch. 04 AC-TV-11 as 20 OA-09 (a) reads it: events at or below the
// snapshot seq are ignored, one `resync` triggers exactly one snapshot fetch, and an id gap alone
// triggers none (the SSE id is the hub-wide seq, so a TV stream skips ids in normal operation).
import { test } from "node:test";
import assert from "node:assert/strict";

const doc = new EventTarget();
doc.body = { classList: { contains: (cls) => cls === "surface-display" } };
doc.querySelector = () => null;
doc.getElementById = () => null;
doc.visibilityState = "visible";
globalThis.document = doc;
globalThis.window = new EventTarget();

const streams = [];
class MockEventSource {
  static CLOSED = 2;
  constructor(url) {
    this.url = url;
    this.readyState = 0;
    this.listeners = {};
    streams.push(this);
  }
  addEventListener(name, fn) {
    (this.listeners[name] ||= []).push(fn);
  }
  emit(name, data, id) {
    for (const fn of this.listeners[name] || []) fn({ data: JSON.stringify(data), lastEventId: id ? String(id) : "" });
  }
  close() {
    this.readyState = MockEventSource.CLOSED;
  }
}
globalThis.EventSource = MockEventSource;

const fetches = [];
let answer = { v: 1, seq: 20, boot_id: "b1", server_time_ms: Date.now() };
globalThis.fetch = async (url) => {
  fetches.push(String(url));
  return new Response(JSON.stringify(answer), { status: 200, headers: { "Content-Type": "application/json" } });
};

const { connect } = await import("../../../pos-ui/assets/js/sse.js");
const M = await import("../../assets/js/tv-model.js");
const settle = (ms = 10) => new Promise((r) => setTimeout(r, ms));

/** The TV's connect call (tv.js), with every delivered event and snapshot recorded. */
function tvConnect() {
  const got = { events: [], snapshots: [] };
  const names = ["tv.order_queued", "tv.order_ready", "tv.order_recalled", "tv.order_removed"];
  const conn = connect({
    ...M.STREAM_OPTIONS,
    url: "/api/tv/demo/events",
    snapshotUrl: "/api/tv/demo/snapshot",
    initial: { v: 1, seq: 10, boot_id: "b1" },
    onSnapshot: (snap) => got.snapshots.push(snap.seq),
    events: Object.fromEntries(names.map((name) => [name, (data) => got.events.push(data.seq)])),
  });
  const es = streams.at(-1);
  es.emit("hello", { boot_id: "b1", seq: 10, server_time_ms: Date.now() });
  return { conn, es, got };
}

test("the TV's options turn off the sse.js banner and the gap refetch (20 OA-09 a)", () => {
  assert.equal(M.STREAM_OPTIONS.gapRefetch, false);
  assert.equal(M.STREAM_OPTIONS.banner, null, "the 04 3.10 ladder draws the TV's own banner");
  assert.equal(M.STREAM_OPTIONS.pollMs, 5000, "04 3.11 step 3: the snapshot every 5 s while down");
  assert.ok(Object.isFrozen(M.STREAM_OPTIONS));
});

test("events at or below the snapshot seq are ignored and a gap alone fetches nothing (AC-TV-11)", async () => {
  const { conn, es, got } = tvConnect();
  try {
    await settle();
    assert.equal(fetches.length, 0, "the hello of a first open with a page snapshot fetches nothing");
    for (const seq of [9, 10]) es.emit("tv.order_queued", { seq }, seq);
    es.emit("tv.order_ready", { seq: 14 }, 14);
    es.emit("tv.order_removed", { seq: 19 }, 19);
    await settle();
    assert.deepEqual(got.events, [14, 19], "9 and 10 are in the page snapshot already; 11 to 13 belong to others");
    assert.equal(fetches.length, 0, "a gap alone triggers no snapshot fetch");
    assert.equal(conn.state(), "live");
  } finally {
    conn.close();
  }
});

test("one resync triggers exactly one snapshot fetch, which then bounds the events (AC-TV-11)", async () => {
  const { conn, es, got } = tvConnect();
  try {
    await settle();
    const sent = fetches.length;
    answer = { v: 1, seq: 20, boot_id: "b1", server_time_ms: Date.now() };
    es.emit("resync", { reason: "lagged", missed: 3 });
    await settle();
    assert.equal(fetches.length, sent + 1, "exactly one fetch");
    assert.equal(fetches.at(-1), "/api/tv/demo/snapshot");
    assert.deepEqual(got.snapshots, [20]);
    es.emit("tv.order_ready", { seq: 18 }, 18);
    es.emit("tv.order_recalled", { seq: 20 }, 20);
    es.emit("tv.order_ready", { seq: 23 }, 23);
    await settle();
    assert.deepEqual(got.events, [23], "18 and 20 are in the refetched snapshot");
    assert.equal(fetches.length, sent + 1, "the gap from 20 to 23 fetches nothing more");
  } finally {
    conn.close();
  }
});
