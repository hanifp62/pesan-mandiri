// node --test crates/pos-ui/tests-js: api.js request headers (BUILD_SPEC 12.3: X-PM-Background
// only when `background` is true), CSRF on unsafe methods, error mapping, intent keys.
import { test } from "node:test";
import assert from "node:assert/strict";

const sent = [];
const fired = [];
let csrf = null;
globalThis.document = {
  querySelector: (sel) => (sel === 'meta[name="csrf-token"]' && csrf ? { getAttribute: () => csrf } : null),
  dispatchEvent: (ev) => {
    fired.push({ type: ev.type, code: ev.detail && ev.detail.code });
    return true;
  },
};
globalThis.fetch = async (url, init) => {
  sent.push({ url, init });
  if (url === "/api/network-down") throw new TypeError("Failed to fetch");
  if (url === "/api/fail") {
    return new Response(JSON.stringify({ error: { code: "BILL_EXPIRED", message: "Tagihan sudah kedaluwarsa.", retryable: false } }), {
      status: 410,
      headers: { "Content-Type": "application/json" },
    });
  }
  if (url.startsWith("/api/auth/")) {
    const code = url.slice("/api/auth/".length);
    return new Response(JSON.stringify({ error: { code, message: `pesan ${code}`, retryable: false } }), {
      status: 401,
      headers: { "Content-Type": "application/json" },
    });
  }
  if (url === "/api/no-body-401") return new Response("Unauthorized", { status: 401, headers: { "Content-Type": "text/plain" } });
  if (url === "/api/stall-body") {
    return {
      ok: true,
      status: 200,
      headers: new Headers({ "Content-Type": "application/json" }),
      json: () => new Promise((_, reject) => {
        init.signal.addEventListener("abort", () => reject(new DOMException("Aborted", "AbortError")), { once: true });
      }),
    };
  }
  return new Response(JSON.stringify({ ok: 1 }), { status: 200, headers: { "Content-Type": "application/json" } });
};

const { request, IntentKeys, newKey, ERROR_COPY } = await import("../assets/js/api.js");
const last = () => sent[sent.length - 1].init.headers;

test("a failed fetch never claims a write did not happen (BUILD_SPEC 0.3 honest errors)", async () => {
  // A reset connection after the server acted looks exactly like an unsent request, so a write
  // is "belum pasti" and is retried with the same button (its intent key).
  for (const method of ["POST", "PUT", "PATCH", "DELETE"]) {
    const res = await request(method, "/api/network-down", { body: {} });
    assert.equal(res.ok, false);
    assert.equal(res.status, 0);
    assert.equal(res.error.code, "NETWORK_ERROR", method);
    assert.equal(res.error.message, ERROR_COPY.NETWORK_ERROR, method);
    assert.match(res.error.message, /belum pasti/);
    assert.doesNotMatch(res.error.message, /tidak ada yang berubah|belum terkirim/i, method);
  }
  // A read changes nothing on the server whatever happened to it: the same code, a calmer text.
  const read = await request("GET", "/api/network-down");
  assert.equal(read.error.code, "NETWORK_ERROR");
  assert.equal(read.error.message, ERROR_COPY.NETWORK_ERROR_READ);
  assert.match(read.error.message, /Tidak ada data yang berubah/);
  for (const text of [ERROR_COPY.NETWORK_ERROR, ERROR_COPY.NETWORK_ERROR_READ]) {
    assert.doesNotMatch(text, /[\u2013\u2014]/, "no en or em dash (0.3)");
    assert.ok(text.endsWith("."), text);
  }
});

test("X-PM-Background is sent only when background is true", async () => {
  await request("GET", "/api/staff/summary", { background: true });
  assert.equal(last()["X-PM-Background"], "1");
  await request("GET", "/api/staff/summary");
  assert.equal(last()["X-PM-Background"], undefined);
  await request("GET", "/api/staff/summary", { background: false });
  assert.equal(last()["X-PM-Background"], undefined);
  await request("GET", "/api/staff/summary", { background: "yes" });
  assert.equal(last()["X-PM-Background"], undefined, "only the boolean true");
});

test("CSRF header on unsafe methods only, JSON body, idempotency key", async () => {
  csrf = "tok123";
  await request("POST", "/api/staff/orders", { body: { a: 1 }, idempotencyKey: "k-1" });
  assert.equal(last()["X-CSRF-Token"], "tok123");
  assert.equal(last()["Content-Type"], "application/json");
  assert.equal(last()["Idempotency-Key"], "k-1");
  assert.equal(sent[sent.length - 1].init.body, '{"a":1}');
  await request("GET", "/api/staff/orders");
  assert.equal(last()["X-CSRF-Token"], undefined);
  csrf = null;
  await assert.rejects(() => request("GET", "https://evil.example/x"), TypeError);
});

test("server error bodies are passed through, never thrown", async () => {
  const res = await request("POST", "/api/fail", { body: {} });
  assert.equal(res.ok, false);
  assert.equal(res.status, 410);
  assert.equal(res.error.code, "BILL_EXPIRED");
  assert.equal(res.error.message, "Tagihan sudah kedaluwarsa.");
});

test("only the 5.8 session codes fire pm:auth, with the server's message", async () => {
  fired.length = 0;
  for (const code of ["UNAUTHENTICATED", "SESSION_LOCKED", "SESSION_EXPIRED", "SESSION_REVOKED", "PIN_INVALID", "LOGIN_FAILED"]) {
    const res = await request("POST", `/api/auth/${code}`, { body: {} });
    assert.equal(res.error.code, code);
    assert.equal(res.error.message, `pesan ${code}`, "the server's own text is kept");
  }
  assert.deepEqual(
    fired.map((e) => `${e.type}:${e.code}`),
    ["pm:auth:UNAUTHENTICATED", "pm:auth:SESSION_LOCKED", "pm:auth:SESSION_EXPIRED"],
    "a revoked session answers UNAUTHENTICATED; PIN_INVALID and LOGIN_FAILED stay inline",
  );
});

test("a 401 without a server body logs in again and offers no PIN unlock", async () => {
  fired.length = 0;
  const res = await request("GET", "/api/no-body-401");
  assert.equal(res.error.code, "UNAUTHENTICATED");
  assert.deepEqual(fired.map((e) => e.code), ["UNAUTHENTICATED"]);
  assert.doesNotMatch(res.error.message, /PIN/, res.error.message);
  assert.match(res.error.message, /Masuk lagi/);
});

test("intent keys are stable per intent until done()", () => {
  const a = IntentKeys.get("confirm-cash:ord-1");
  assert.equal(IntentKeys.get("confirm-cash:ord-1"), a);
  assert.notEqual(IntentKeys.get("confirm-cash:ord-2"), a);
  IntentKeys.done("confirm-cash:ord-1");
  assert.notEqual(IntentKeys.get("confirm-cash:ord-1"), a);
  assert.match(newKey(), /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
});

test("timeout covers a stalled JSON response body after headers arrive", async () => {
  const res = await request("GET", "/api/stall-body", { timeoutMs: 25 });
  assert.equal(res.ok, false);
  assert.equal(res.status, 0);
  assert.equal(res.error.code, "TIMEOUT");
  assert.equal(res.error.message, ERROR_COPY.TIMEOUT);
});
