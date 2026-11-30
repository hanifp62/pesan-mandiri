// node --test crates/pos-ui/tests-js: sse.js (BUILD_SPEC 6.5) with a mock EventSource and fetch:
// the server clock from hello and from a TV snapshot's server_time_ms (rule 6), the pause on an
// auth answer and on the staff stream's session.ended {reason: "locked"} (4.7: a locked screen
// sends no stream and no poll) until "pm:unlocked", and the final close on "revoked" and
// "expired" (6.4, 6.5 rule 3). Round 2: every message of one domain event (same id) is
// delivered once and the snapshot seq bounds them (R2-01), a restarted hub counts again, the
// window's "offline" event and a silent stream reconnect at once with the C-25 banner shown and
// announced, and the TV takes an id gap without a refetch (20 OA-09 a).
import { test } from "node:test";
import assert from "node:assert/strict";

const doc = new EventTarget();
const staffBody = { classList: { contains: (c) => c === "surface-staff" } };
doc.body = staffBody;
doc.querySelector = () => null;
const srStatus = { textContent: "" };
doc.getElementById = (id) => (id === "sr-status" ? srStatus : null);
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
let snapshotAnswer = { status: 200, body: { seq: 7, server_now: 0 } };
globalThis.fetch = async (url, init) => {
  fetches.push({ url, headers: init.headers });
  return new Response(JSON.stringify(snapshotAnswer.body), {
    status: snapshotAnswer.status,
    headers: { "Content-Type": "application/json" },
  });
};

const { connect } = await import("../assets/js/sse.js");
const { offset } = await import("../assets/js/timeclock.js");
const settle = (ms = 10) => new Promise((r) => setTimeout(r, ms));

test("hello and a TV snapshot's server_time_ms set the server clock", async () => {
  const c = connect({ url: "/api/tv/demo/events", snapshotUrl: "/api/tv/demo/snapshot", initial: { seq: 1 }, events: [] });
  try {
    const es = streams.at(-1);
    snapshotAnswer = { status: 200, body: { v: 1, seq: 1, boot_id: "b1" } };
    es.emit("hello", { boot_id: "b1", seq: 1, server_time_ms: Date.now() + 120_000 });
    assert.ok(Math.abs(offset() - 120_000) < 1000, `offset ${offset()}`);
    await settle();
    snapshotAnswer = { status: 200, body: { v: 1, seq: 9, boot_id: "b1", server_time_ms: Date.now() - 30_000 } };
    await c.refresh();
    assert.ok(Math.abs(offset() + 30_000) < 1000, `offset ${offset()}`);
  } finally {
    c.close();
  }
});

test("an auth answer pauses stream and polls; pm:unlocked resumes", async () => {
  snapshotAnswer = { status: 401, body: { error: { code: "SESSION_LOCKED", message: "Layar dikunci.", retryable: false } } };
  const states = [];
  const c = connect({
    url: "/api/staff/events", snapshotUrl: "/api/staff/queue", initial: { seq: 1 }, events: ["order.paid"],
    onState: (s) => states.push(s),
  });
  const es = streams.at(-1);
  await c.refresh();
  assert.equal(c.state(), "paused", "the 401 SESSION_LOCKED answer paused the client");
  assert.equal(es.readyState, MockEventSource.CLOSED, "stream closed");
  assert.equal(fetches.at(-1).headers["X-PM-Background"], "1", "staff refetches are background requests");
  const opened = streams.length;
  const sent = fetches.length;
  es.emit("error", {});
  await c.refresh();
  await settle();
  assert.equal(streams.length, opened, "no reconnect while paused");
  assert.equal(fetches.length, sent, "no snapshot request while paused");
  snapshotAnswer = { status: 200, body: { seq: 8, server_now: Date.now() } };
  doc.dispatchEvent(new CustomEvent("pm:unlocked"));
  await settle();
  assert.equal(streams.length, opened + 1, "a new EventSource after unlock");
  assert.equal(fetches.length, sent + 1, "one snapshot refetch after unlock");
  assert.ok(states.includes("paused") && states.at(-1) === "connecting", states.join(","));
  streams.at(-1).emit("hello", { boot_id: "b2", seq: 8, server_time_ms: Date.now() });
  assert.equal(c.state(), "live");
  c.close();
  assert.equal(c.state(), "closed");
});

test("session.ended locked pauses; pm:unlocked reopens the stream and refetches once", async () => {
  snapshotAnswer = { status: 200, body: { seq: 9, server_now: Date.now() } };
  const ended = [];
  const onEnded = (e) => ended.push(e.detail);
  doc.addEventListener("pm:session-ended", onEnded);
  const c = connect({ url: "/api/staff/events", snapshotUrl: "/api/staff/bills", initial: { seq: 1 }, events: ["cash_bill.created"] });
  try {
    const es = streams.at(-1);
    es.emit("hello", { boot_id: "b1", seq: 1, server_time_ms: Date.now() });
    assert.equal(c.state(), "live");
    await settle();
    const opened = streams.length;
    const sent = fetches.length;
    es.emit("session.ended", { reason: "locked" });
    assert.deepEqual(ended, [{ reason: "locked" }], "staff-shell.js is told to show the lock");
    assert.equal(c.state(), "paused", "paused, not closed: the page survives an unlock (4.7)");
    assert.equal(es.readyState, MockEventSource.CLOSED, "the locked stream is closed");
    es.emit("error", {});
    await c.refresh();
    await settle();
    assert.equal(streams.length, opened, "no reconnect while locked");
    assert.equal(fetches.length, sent, "no snapshot request while locked");
    doc.dispatchEvent(new CustomEvent("pm:unlocked"));
    await settle();
    assert.equal(streams.length, opened + 1, "a new EventSource after unlock");
    assert.equal(fetches.length, sent + 1, "one snapshot request after unlock");
    assert.equal(fetches.at(-1).url, "/api/staff/bills");
    assert.equal(fetches.at(-1).headers["X-PM-Background"], "1", "the refetch is a background request");
    streams.at(-1).emit("hello", { boot_id: "b1", seq: 9, server_time_ms: Date.now() });
    assert.equal(c.state(), "live");
  } finally {
    doc.removeEventListener("pm:session-ended", onEnded);
    c.close();
  }
});

test("session.ended revoked or expired closes for good (6.5 rule 3)", async () => {
  for (const reason of ["revoked", "expired"]) {
    const c = connect({ url: "/api/staff/events", snapshotUrl: "/api/staff/bills", initial: { seq: 1 }, events: [] });
    const es = streams.at(-1);
    es.emit("hello", { boot_id: "b1", seq: 1, server_time_ms: Date.now() });
    await settle();
    const opened = streams.length;
    const sent = fetches.length;
    es.emit("session.ended", { reason });
    assert.equal(c.state(), "closed", reason);
    doc.dispatchEvent(new CustomEvent("pm:unlocked"));
    es.emit("error", {});
    await settle();
    assert.equal(streams.length, opened, `${reason}: no new EventSource`);
    assert.equal(fetches.length, sent, `${reason}: no snapshot request`);
  }
});

test("every message of one domain event is delivered once, bounded by the snapshot (6.4, 6.5 rule 2)", async () => {
  // R2-01: pos-core gives both messages of order.paid with cash_bill.closed the same id.
  const got = [];
  const c = connect({
    url: "/api/staff/events", snapshotUrl: "/api/staff/bills", initial: { seq: 10, boot_id: "b1" },
    events: ["order.paid", "cash_bill.closed", "payment.changed"],
    onEvent: (name, data) => got.push(`${name}@${data.n}`),
  });
  try {
    const es = streams.at(-1);
    es.emit("hello", { boot_id: "b1", seq: 10, server_time_ms: Date.now() });
    es.emit("order.paid", { n: 1 }, 10);
    es.emit("order.paid", { n: 2 }, 11);
    es.emit("cash_bill.closed", { n: 3 }, 11);
    es.emit("cash_bill.closed", { n: 4 }, 11);
    es.emit("payment.changed", { n: 5 }, 12);
    es.emit("order.paid", { n: 6 }, 11);
    assert.deepEqual(
      got,
      ["order.paid@2", "cash_bill.closed@3", "payment.changed@5"],
      "id 10 is in the snapshot, id 11 delivers both names once, an older id is dropped",
    );
  } finally {
    c.close();
  }
});

test("a restarted hub (new boot_id) counts from 1 again", async () => {
  snapshotAnswer = { status: 200, body: { seq: 2, boot_id: "b2", server_now: Date.now() } };
  const got = [];
  const c = connect({
    url: "/api/staff/events", snapshotUrl: "/api/staff/bills", initial: { seq: 50, boot_id: "b1" },
    events: ["order.paid"], onEvent: (_, data) => got.push(data.n),
  });
  try {
    const es = streams.at(-1);
    es.emit("hello", { boot_id: "b1", seq: 50, server_time_ms: Date.now() });
    es.emit("order.paid", { n: 1 }, 51);
    es.emit("hello", { boot_id: "b2", seq: 1, server_time_ms: Date.now() });
    es.emit("order.paid", { n: 2 }, 2);
    await settle();
    es.emit("order.paid", { n: 3 }, 2);
    es.emit("order.paid", { n: 4 }, 3);
    assert.deepEqual(got, [1, 2, 4], "the new boot's events pass before and after its snapshot");
  } finally {
    c.close();
  }
});

test("the window's offline event reconnects at once and the banner is shown and announced", async () => {
  // UX-15 (admin) and UX-06 (customer): no waiting for a TCP timeout, C-25 spoken (WCAG 4.1.3).
  snapshotAnswer = { status: 200, body: { seq: 1, server_now: Date.now() } };
  const banner = { hidden: true, textContent: "", querySelector: () => null };
  const c = connect({
    url: "/api/staff/events", snapshotUrl: "/api/staff/queue", initial: { seq: 1, boot_id: "b1" },
    events: [], banner, retryBannerMs: 20,
  });
  try {
    const es = streams.at(-1);
    es.emit("hello", { boot_id: "b1", seq: 1, server_time_ms: Date.now() });
    assert.equal(c.state(), "live");
    srStatus.textContent = "";
    window.dispatchEvent(new Event("offline"));
    assert.equal(c.state(), "reconnecting", "pm:connection changes now, not after a timeout");
    assert.equal(es.readyState, MockEventSource.CLOSED, "the silent stream is dropped");
    await settle(150);
    assert.equal(banner.hidden, false, "the banner timer ran");
    assert.match(banner.textContent, /^Menyambungkan ulang\./);
    assert.equal(srStatus.textContent, banner.textContent, "and said through #sr-status");
    const opened = streams.length;
    window.dispatchEvent(new Event("online"));
    assert.equal(streams.length, opened + 1, "online reconnects at once");
    streams.at(-1).emit("hello", { boot_id: "b1", seq: 1, server_time_ms: Date.now() });
    assert.equal(c.state(), "live");
    assert.equal(banner.hidden, true);
  } finally {
    c.close();
  }
});

test("a stream silent for the watchdog time counts as dropped; pings keep it alive", async () => {
  const c = connect({
    url: "/api/staff/events", snapshotUrl: "/api/staff/queue", initial: { seq: 1, boot_id: "b1" },
    events: [], watchdogMs: 120,
  });
  try {
    const es = streams.at(-1);
    es.emit("hello", { boot_id: "b1", seq: 1, server_time_ms: Date.now() });
    await settle(70);
    es.emit("ping", { server_time_ms: Date.now() });
    await settle(70);
    assert.equal(c.state(), "live", "the ping re-armed the watchdog");
    assert.notEqual(es.readyState, MockEventSource.CLOSED);
    await settle(150);
    assert.equal(c.state(), "reconnecting", "no message for the watchdog time");
    assert.equal(es.readyState, MockEventSource.CLOSED);
  } finally {
    c.close();
  }
});

test("the TV delivers an event after an id gap and fetches nothing (20 OA-09 a)", async () => {
  doc.body = { classList: { contains: (cls) => cls === "surface-display" } };
  const got = [];
  const c = connect({
    url: "/api/tv/demo/events", snapshotUrl: "/api/tv/demo/snapshot", initial: { seq: 5, boot_id: "b1" },
    events: ["tv.order_queued"], onEvent: (name) => got.push(name),
  });
  try {
    const es = streams.at(-1);
    es.emit("hello", { boot_id: "b1", seq: 5, server_time_ms: Date.now() });
    await settle();
    const sent = fetches.length;
    es.emit("tv.order_queued", { seq: 9 }, 9);
    await settle();
    assert.deepEqual(got, ["tv.order_queued"], "the hub-wide seq skips ids in normal operation");
    assert.equal(fetches.length, sent, "a gap alone triggers no snapshot fetch");
  } finally {
    c.close();
    doc.body = staffBody;
  }
});

test("an event with the hello's own seq is still delivered (pos-core reads seq after subscribing)", async () => {
  // realtime.rs: subscribe, then current_seq(); an event published in between is on the stream
  // and counted in hello.seq. The refetch covers it too, but the page need not wait for it.
  snapshotAnswer = { status: 200, body: { seq: 8, boot_id: "b1", server_now: Date.now() } };
  const got = [];
  const c = connect({
    url: "/api/staff/events", snapshotUrl: "/api/staff/bills", initial: { seq: 7, boot_id: "b1" },
    events: ["cash_bill.created"], onEvent: (_, data) => got.push(data.n),
  });
  try {
    const es = streams.at(-1);
    es.emit("hello", { boot_id: "b1", seq: 8, server_time_ms: Date.now() });
    es.emit("cash_bill.created", { n: 1 }, 8);
    assert.deepEqual(got, [1]);
    await settle();
  } finally {
    c.close();
  }
});

// EXA-02 (6.5 rule 4, 04 3.11 step 3): while polling works the TV retries the stream every 60 s,
// counted from the failure that started the polling, whatever way the stream fails.
const tvBody = { classList: { contains: (cls) => cls === "surface-display" } };
const opensAfter = (from) => streams.length - from;

test("the TV retries a refused stream (HTTP error) 60 s after polling began, no later", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "setInterval", "Date"], now: 1_000_000 });
  doc.body = tvBody;
  snapshotAnswer = { status: 200, body: { seq: 1, boot_id: "b1" } };
  const states = [];
  const c = connect({
    url: "/api/tv/demo/events", snapshotUrl: "/api/tv/demo/snapshot", initial: { seq: 1, boot_id: "b1" },
    events: [], onState: (s) => states.push(s),
  });
  try {
    streams.at(-1).emit("hello", { boot_id: "b1", seq: 1 });
    const refuse = () => {
      const es = streams.at(-1);
      es.readyState = MockEventSource.CLOSED; // a 502 answer fails the connection
      es.emit("error");
    };
    refuse();
    t.mock.timers.tick(5_000);
    refuse();
    t.mock.timers.tick(5_000);
    const before = streams.length;
    const polled = fetches.length;
    refuse(); // the third failed open: polling begins, the next try waits 60 s
    assert.equal(c.state(), "polling");
    assert.equal(fetches.length, polled + 1, "the first poll goes out at once, not 5 s later");
    // the 35 s watchdog of that failed open must not push the retry back (it gave 95 s)
    t.mock.timers.tick(59_999);
    assert.equal(opensAfter(before), 0, "no stream request before 60 s");
    t.mock.timers.tick(1);
    assert.equal(opensAfter(before), 1, "the retry comes 60 s after polling began");
    refuse();
    t.mock.timers.tick(60_000);
    assert.equal(opensAfter(before), 2, "and every 60 s while polling works");
  } finally {
    c.close();
    doc.body = staffBody;
  }
});

test("while polling, the TV ends the browser's own reconnect loop and retries every 60 s", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "setInterval", "Date"], now: 2_000_000 });
  doc.body = tvBody;
  snapshotAnswer = { status: 200, body: { seq: 1, boot_id: "b1" } };
  const c = connect({
    url: "/api/tv/demo/events", snapshotUrl: "/api/tv/demo/snapshot", initial: { seq: 1, boot_id: "b1" },
    events: [],
  });
  try {
    const es = streams.at(-1);
    es.emit("hello", { boot_id: "b1", seq: 1 });
    // a reset connection: the browser keeps the source CONNECTING and retries by itself
    es.emit("error");
    t.mock.timers.tick(5_000);
    es.emit("error");
    assert.notEqual(es.readyState, MockEventSource.CLOSED, "before polling the browser retries");
    t.mock.timers.tick(5_000);
    const before = streams.length;
    es.emit("error");
    assert.equal(c.state(), "polling");
    assert.equal(es.readyState, MockEventSource.CLOSED, "polling ends the browser's 5 s retries");
    t.mock.timers.tick(59_999);
    assert.equal(opensAfter(before), 0);
    t.mock.timers.tick(1);
    assert.equal(opensAfter(before), 1, "one stream request 60 s after polling began");
  } finally {
    c.close();
    doc.body = staffBody;
  }
});

test("a phone keeps the browser's own reconnect while it polls (5 s, not the TV's 60 s)", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "setInterval", "Date"], now: 3_000_000 });
  doc.body = { classList: { contains: (cls) => cls === "surface-customer" } };
  snapshotAnswer = { status: 200, body: { seq: 1, version: 1 } };
  const c = connect({
    url: "/api/orders/x/events", snapshotUrl: "/api/orders/x", initial: { seq: 1, version: 1 },
    events: [], mode: "version",
  });
  try {
    const es = streams.at(-1);
    es.emit("hello", { boot_id: "b1", seq: 1 });
    for (let i = 0; i < 3; i += 1) {
      es.emit("error");
      t.mock.timers.tick(5_000);
    }
    assert.equal(c.state(), "polling");
    assert.notEqual(es.readyState, MockEventSource.CLOSED, "the browser keeps retrying");
  } finally {
    c.close();
    doc.body = staffBody;
  }
});
