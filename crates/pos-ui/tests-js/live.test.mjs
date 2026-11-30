// node --test crates/pos-ui/tests-js: live.js pollSnapshot follows the session like sse.js (4.7:
// a locked screen sends nothing). A 401 SESSION_LOCKED answer pauses the polling, "pm:unlocked"
// sends one background request at once and restarts the timer; SESSION_EXPIRED,
// UNAUTHENTICATED and the staff stream's session.ended "revoked" or "expired" stop it for good.
// Timers are node:test mocks, so the periods run without waiting.
import { mock, test } from "node:test";
import assert from "node:assert/strict";

const doc = new EventTarget();
doc.body = { classList: { contains: (c) => c === "surface-staff" } };
doc.querySelector = () => null;
doc.visibilityState = "visible";
globalThis.document = doc;
globalThis.window = new EventTarget();

const fetches = [];
let answer = { status: 200, body: { seq: 1 } };
globalThis.fetch = async (url, init) => {
  fetches.push({ url, headers: init.headers });
  const { status, body } = answer;
  return {
    ok: status >= 200 && status < 300,
    status,
    headers: { get: (name) => (name === "Content-Type" ? "application/json" : null) },
    json: async () => body,
  };
};

const { pollSnapshot } = await import("../assets/js/live.js");

const PERIOD = 5000;
const locked = { status: 401, body: { error: { code: "SESSION_LOCKED", message: "Layar dikunci.", retryable: false } } };
const authError = (code) => ({ status: 401, body: { error: { code, message: "Sesi berakhir.", retryable: false } } });
const flush = async () => {
  for (let i = 0; i < 6; i += 1) await new Promise((r) => setImmediate(r));
};
const fire = (name, detail) => doc.dispatchEvent(new CustomEvent(name, { detail }));

function start() {
  mock.timers.enable({ apis: ["setTimeout"] });
  fetches.length = 0;
  answer = { status: 200, body: { seq: 1 } };
  const seen = { data: 0, errors: [] };
  const stop = pollSnapshot("/api/staff/queue", PERIOD, {
    onData: () => {
      seen.data += 1;
    },
    onError: (res) => seen.errors.push(res.error.code),
  });
  return { stop, seen };
}

function finish(stop) {
  stop();
  mock.timers.reset();
}

test("a 401 SESSION_LOCKED answer stops the polling; pm:unlocked polls at once and resumes", async () => {
  const { stop, seen } = start();
  try {
    await flush();
    assert.equal(fetches.length, 1, "the first poll runs at once");
    assert.equal(fetches[0].headers["X-PM-Background"], "1", "staff polls are background requests");
    mock.timers.tick(PERIOD);
    await flush();
    assert.equal(fetches.length, 2, "one poll per period");
    assert.equal(seen.data, 2);

    answer = locked;
    let auth = 0;
    const count = () => {
      auth += 1;
    };
    doc.addEventListener("pm:auth", count);
    mock.timers.tick(PERIOD);
    await flush();
    assert.equal(fetches.length, 3, "the poll that met the lock");
    assert.deepEqual(seen.errors, ["SESSION_LOCKED"]);
    mock.timers.tick(PERIOD * 6);
    await flush();
    assert.equal(fetches.length, 3, "no request while the screen is locked");
    assert.equal(auth, 1, "pm:auth fired once, not once per period");
    doc.removeEventListener("pm:auth", count);

    answer = { status: 200, body: { seq: 9 } };
    fire("pm:unlocked");
    await flush();
    assert.equal(fetches.length, 4, "pm:unlocked sends one request right away");
    assert.equal(fetches[3].headers["X-PM-Background"], "1", "and it is a background request");
    assert.equal(seen.data, 3);
    fire("pm:unlocked");
    await flush();
    assert.equal(fetches.length, 4, "a second pm:unlocked while running adds nothing");
    mock.timers.tick(PERIOD - 1);
    await flush();
    assert.equal(fetches.length, 4);
    mock.timers.tick(1);
    await flush();
    assert.equal(fetches.length, 5, "the timer runs again after the unlock");
  } finally {
    finish(stop);
  }
});

for (const code of ["SESSION_EXPIRED", "UNAUTHENTICATED"]) {
  test(`${code} stops the polling for good`, async () => {
    const { stop, seen } = start();
    try {
      await flush();
      answer = authError(code);
      mock.timers.tick(PERIOD);
      await flush();
      assert.equal(fetches.length, 2);
      assert.deepEqual(seen.errors, [], "the session-ended dialog speaks, not the page");
      fire("pm:unlocked");
      mock.timers.tick(PERIOD * 6);
      await flush();
      assert.equal(fetches.length, 2, "no request after the session ended, unlock included");
    } finally {
      finish(stop);
    }
  });
}

test("the stream's session.ended: locked pauses, revoked and expired stop", async () => {
  const { stop } = start();
  try {
    await flush();
    fire("pm:session-ended", { reason: "locked" });
    mock.timers.tick(PERIOD * 3);
    await flush();
    assert.equal(fetches.length, 1, "paused by the stream's lock");
    fire("pm:unlocked");
    await flush();
    assert.equal(fetches.length, 2, "resumed with one request");
    fire("pm:session-ended", { reason: "revoked" });
    fire("pm:unlocked");
    mock.timers.tick(PERIOD * 3);
    await flush();
    assert.equal(fetches.length, 2, "revoked ends it");
  } finally {
    finish(stop);
  }
  const second = start();
  try {
    await flush();
    fire("pm:session-ended", { reason: "expired" });
    fire("pm:unlocked");
    mock.timers.tick(PERIOD * 3);
    await flush();
    assert.equal(fetches.length, 1, "expired ends it");
  } finally {
    finish(second.stop);
  }
});

test("stop() ends the timer and the session listeners", async () => {
  const { stop } = start();
  try {
    await flush();
    fire("pm:session-ended", { reason: "locked" });
    stop();
    fire("pm:unlocked");
    mock.timers.tick(PERIOD * 3);
    await flush();
    assert.equal(fetches.length, 1, "nothing after stop()");
  } finally {
    finish(stop);
  }
});
