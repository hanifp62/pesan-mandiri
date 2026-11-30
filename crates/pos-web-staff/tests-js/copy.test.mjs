// node --test crates/pos-web-staff/tests-js: the page copy of the staff modules follows 0.3:
// no em or en dash, no banned button words, no second-person pronoun, "kode tagihan" (never
// "Kode Bayar"), money as Rp15.000, and placeholders that `fmt` fills.
import { test } from "node:test";
import assert from "node:assert/strict";

import { COPY, fmt } from "../assets/js/copy.js";

const entries = Object.entries(COPY);
// en and em dash, built from their code points so this file holds neither character (0.4 item 7)
const DASHES = new RegExp(`[${String.fromCharCode(0x2013)}${String.fromCharCode(0x2014)}]`);

test("copy has no dashes, banned words or second-person pronouns", () => {
  assert.ok(entries.length > 50, `${entries.length} strings`);
  for (const [key, text] of entries) {
    assert.equal(typeof text, "string", key);
    assert.ok(!DASHES.test(text), `${key}: dash`);
    for (const word of ["Kode Bayar", "Submit", "Klik di Sini", "Lanjut Saja", "Mulai Sekarang", "Proses"]) {
      assert.ok(!text.includes(word), `${key}: ${word}`);
    }
    assert.ok(!/\b(Anda|anda|kamu|Kamu)\b/.test(text), `${key}: second-person pronoun`);
    assert.ok(!/\bOK\b/.test(text), `${key}: OK`);
    assert.ok(!/Rp\s\d/.test(text), `${key}: Rp with a space`);
    assert.ok(!/\d+\s*-\s*\d+\s*(menit|detik)/.test(text), `${key}: ranges use "sampai"`);
  }
});

// 0.3: buttons in Title Case with the short function words lowercase after the first word
const FUNCTION_WORDS = new Set(["di", "ke", "dari", "dan", "dengan", "atau", "untuk", "yang"]);
function titleCaseProblem(label) {
  const words = label.split(/[\s·]+/).filter(Boolean);
  for (const [i, word] of words.entries()) {
    const core = word.replace(/^[("]+|[)",.:;!?]+$/g, "");
    if (!core || /^[0-9]/.test(core) || /^Rp/.test(core)) continue;
    if (i > 0 && FUNCTION_WORDS.has(core.toLowerCase())) {
      if (core !== core.toLowerCase()) return `"${core}" is a function word`;
      continue;
    }
    if (core[0] !== core[0].toUpperCase()) return `"${core}" is not capitalised`;
  }
  return null;
}

test("button labels are in Title Case, the column overflow button included (0.3, HCI-F05)", () => {
  const buttons = ["alertDetail", "cancelBill", "closeBill", "confirmLabel", "createAnyway", "moreBelow", "moreBelowVoid", "openReplacement", "print", "recreate", "removeLine", "useNewPrice", "voidShow"];
  for (const key of buttons) {
    const text = fmt(COPY[key], { n: 3, v: 1, code: "A-005", amount: "Rp27.000" });
    assert.equal(titleCaseProblem(text), null, `${key}: ${text}`);
  }
  assert.equal(fmt(COPY.moreBelow, { n: 3 }), "3 Tiket Lagi di Bawah");
  assert.equal(fmt(COPY.moreBelowVoid, { n: 3, v: 1 }), "3 Tiket Lagi di Bawah, 1 Batal");
});

test("the honesty rule: no claim that no balance was deducted", () => {
  for (const [key, text] of entries) {
    assert.ok(!/tidak ada saldo (yang )?terpotong/i.test(text), `${key}: C-06`);
  }
});

test("fmt fills every placeholder and leaves a missing value out", () => {
  assert.equal(fmt("Tagihan {code} dibuka.", { code: "K7P-4Q2" }), "Tagihan K7P-4Q2 dibuka.");
  assert.equal(fmt("Sisa {n} mnt", { n: 3 }), "Sisa 3 mnt");
  assert.equal(fmt("{a} dan {b}", { a: "x" }), "x dan ");
  assert.equal(fmt("{n} item", { n: 0 }), "0 item", "zero is a value");
  for (const [key, text] of entries) {
    const names = Array.from(text.matchAll(/\{([a-z]+)\}/g), (m) => m[1]);
    const values = Object.fromEntries(names.map((n) => [n, "X"]));
    assert.ok(!/\{[a-z]+\}/.test(fmt(text, values)), `${key}: unfilled placeholder`);
  }
});

test("C-06: only a QRIS that never showed a QR may say no balance was deducted (STAFF-V-02)", async () => {
  const { qrisFailedText } = await import("../assets/js/copy.js");
  const claims = (text) => /(belum|tidak) ada saldo (yang )?terpotong/i.test(text);
  // the charge failed before a QR existed: the claim is allowed (10.0)
  assert.equal(qrisFailedText({ status: "failed", qr_shown: false }, false), COPY.qrisFailed);
  assert.equal(qrisFailedText(null, false), COPY.qrisFailed);
  // shown by the server's record, by this screen, or unknown (no key): never the claim
  for (const [view, here] of [[{ status: "failed", qr_shown: true }, false], [{ status: "failed" }, false], [{ status: "failed", qr_shown: false }, true], [null, true]]) {
    const text = qrisFailedText(view, here);
    assert.equal(text, COPY.qrisDenied, JSON.stringify(view));
    assert.ok(!claims(text), text);
  }
  // every other string that speaks about a balance keeps to C-06 as well
  for (const [key, text] of entries) {
    if (key !== "qrisFailed") assert.ok(!claims(text), `${key}: C-06`);
  }
});

test("codes keep together: messages split into text and code parts (UX-21)", async () => {
  const { splitCodes } = await import("../assets/js/copy.js");
  const parts = splitCodes("Pembayaran QRIS terlambat Rp27.000 untuk pesanan Q-015. Tagihan K7P-4Q2 pukul 14.32.");
  assert.deepEqual(parts.filter((p) => p.code).map((p) => p.text), ["Q-015", "K7P-4Q2"]);
  assert.equal(parts.map((p) => p.text).join(""), "Pembayaran QRIS terlambat Rp27.000 untuk pesanan Q-015. Tagihan K7P-4Q2 pukul 14.32.");
  assert.deepEqual(splitCodes("Tanpa kode, Wi-Fi dan 14.32."), [{ text: "Tanpa kode, Wi-Fi dan 14.32.", code: false }]);
  assert.deepEqual(splitCodes(""), []);
});

test("C-12 names the deadline the customer saw, not the minute the sweeper ran (RB-02)", async () => {
  const { billJamAt } = await import("../assets/js/copy.js");
  // C5 said "Berlaku sampai pukul 18.48"; the sweeper cancelled the bill at 18.49.05
  const deadline = Date.UTC(2026, 10, 28, 11, 48, 0);
  const swept = Date.UTC(2026, 10, 28, 11, 49, 5);
  const expired = { status: "cancelled", cancel_reason: "expired", payment_status: "unpaid", expires_at: deadline, cancelled_at: swept };
  assert.equal(billJamAt(expired), deadline);
  // pos-core's BILL_EXPIRED order: payment_expires_at, then cancelled_at
  assert.equal(billJamAt({ ...expired, expires_at: null }), swept);
  // C-11 names the payment; another cancellation keeps its own time; an open bill has none
  assert.equal(billJamAt({ status: "completed", payment_status: "paid", paid_at: swept, expires_at: deadline }), swept);
  assert.equal(billJamAt({ status: "cancelled", cancel_reason: "customer", cancelled_at: swept, expires_at: deadline }), swept);
  assert.equal(billJamAt({ status: "pending_payment", payment_status: "unpaid", expires_at: deadline }), null);
  assert.equal(billJamAt(null), null);
});

test("a lost answer never says nothing changed (STAFF-V-05)", async () => {
  const { isLostAnswer } = await import("../assets/js/copy.js");
  for (const code of ["NETWORK_ERROR", "TIMEOUT"]) assert.ok(isLostAnswer({ code, message: "" }), code);
  assert.ok(!isLostAnswer({ code: "UNDO_WINDOW_PASSED" }));
  assert.ok(!isLostAnswer(null));
  for (const key of ["cashUnknown", "bumpUnknown", "undoUnknown", "availabilityUnknown", "loginNetwork", "createUnknownCash", "createUnknownQris", "confirmUnknown"]) {
    assert.ok(/belum pasti/i.test(COPY[key]), `${key}: says the outcome is not certain`);
    assert.ok(!/tidak (berubah|dihitung)|tidak ada yang berubah|Status masih/.test(COPY[key]), `${key}: no claim`);
  }
  assert.equal(fmt(COPY.undoUnknown, { code: "A-023" }).includes("A-023"), true, "names the ticket");
});

test("the pages show pos-ui's own text for a failed request: unsure for a write, nothing changed for a read", async () => {
  // the staff errorText override is retired (round 3): pos-ui api.js words a lost write as
  // uncertain and only a read as harmless, so `res.error.message` is honest at every call site
  const saved = { document: globalThis.document, fetch: globalThis.fetch };
  globalThis.document = { querySelector: () => null, dispatchEvent: () => true };
  globalThis.fetch = async () => {
    throw new TypeError("Failed to fetch");
  };
  try {
    const { request } = await import("../../pos-ui/assets/js/api.js");
    const { isLostAnswer } = await import("../assets/js/copy.js");
    for (const path of ["/api/staff/orders/o1/undo", "/api/staff/bills/o1/cancel", "/api/staff/orders/o1/announce"]) {
      const res = await request("POST", path, { body: {} });
      assert.equal(res.ok, false);
      assert.ok(isLostAnswer(res.error), path);
      assert.match(res.error.message, /belum pasti/, path);
      assert.doesNotMatch(res.error.message, /tidak ada (yang|data yang) berubah|belum terkirim/i, path);
    }
    const read = await request("GET", "/api/staff/queue");
    assert.equal(read.error.code, "NETWORK_ERROR");
    assert.match(read.error.message, /Tidak ada data yang berubah/);
  } finally {
    globalThis.document = saved.document;
    globalThis.fetch = saved.fetch;
  }
});
