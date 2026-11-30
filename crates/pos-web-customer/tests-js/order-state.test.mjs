// node --test crates/pos-web-customer/tests-js: the order document state of order-state.js
// against tests/order-states.json, the vectors src/view.rs also runs (02 AC-C7-01), the
// reload rule of order.js (in place: paid into tracking, tracking steps, QRIS deadline) and
// the 10.0 honesty rule of its action messages.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { actionText, needsReload, orderState, staleView, tableGone } from "../assets/js/order-state.js";

const vectors = JSON.parse(readFileSync(new URL("../tests/order-states.json", import.meta.url), "utf8"));

test("every shared vector gives the same state as src/view.rs", () => {
  const seen = new Set();
  for (const c of vectors.cases) {
    const got = orderState({ ...vectors.base, ...c.patch });
    assert.equal(got, c.state, c.name);
    seen.add(got);
  }
  assert.equal(seen.size, 17);
});

test("garbage never throws and falls back to final-unknown", () => {
  assert.equal(orderState(null), "final-unknown");
  assert.equal(orderState({}), "final-unknown");
  assert.equal(orderState({ status: "pending_payment", payment_method: "bitcoin" }), "final-unknown");
});

test("the paid transition and kitchen steps stay in place", () => {
  for (const from of ["qris-pending", "qris-expiring", "qris-error", "qris-creating", "cash-pending", "tracking-queued"]) {
    assert.equal(needsReload(from, "tracking-queued"), false, from);
  }
  assert.equal(needsReload("tracking-queued", "tracking-preparing"), false);
  assert.equal(needsReload("tracking-ready", "tracking-completed"), false);
  assert.equal(needsReload("qris-pending", "qris-expiring"), false);
  assert.equal(needsReload("qris-expiring", "qris-pending"), false);
});

test("every other change renders the page again", () => {
  assert.equal(needsReload("qris-pending", "final-qris-expired"), true);
  assert.equal(needsReload("qris-pending", "cash-pending"), true);
  assert.equal(needsReload("cash-pending", "qris-creating"), true);
  assert.equal(needsReload("qris-error", "qris-pending"), true);
  assert.equal(needsReload("qris-pending", "final-payment-failed"), true);
  assert.equal(needsReload("final-payment-failed", "qris-pending"), true);
  assert.equal(needsReload("tracking-ready", "final-voided"), true);
  assert.equal(needsReload("final-cancelled", "tracking-queued"), true);
});

// 13.2 scenario 6 (RB-04): the owner marks the refund of a voided order done. The state stays
// final-voided, so only staleView makes the open page render the refund time again.
const voided = {
  ...vectors.base, status: "voided", payment_status: "paid", version: 4, void_reason: "Salah input",
  refund: { amount: 12000, method: "gateway_dashboard", status: "pending", refunded_at: null },
};
const refunded = { ...voided, payment_status: "refunded", version: 5, refund: { ...voided.refund, status: "refunded", refunded_at: 1795863833672 } };

test("a refund marked done on a final page renders it again", () => {
  assert.equal(orderState(voided), "final-voided");
  assert.equal(orderState(refunded), "final-voided");
  assert.equal(needsReload("final-voided", orderState(refunded)), false, "same state");
  assert.equal(staleView("final-voided", voided, refunded), true);
  // a late payment refunded on C7: final-late-payment both times
  const late = { ...vectors.base, status: "cancelled", cancelled_by: "system", version: 7, late_payment: { kind: "late_payment", amount: 8000, paid_at: 1, payment_ref: "PM-X", status: "pending" } };
  const lateDone = { ...late, version: 8, late_payment: { ...late.late_payment, status: "refunded" } };
  assert.equal(orderState(late), "final-late-payment");
  assert.equal(staleView("final-late-payment", late, lateDone), true);
});

test("the same version of a final page, a reconnect snapshot, keeps it", () => {
  assert.equal(staleView("final-voided", voided, { ...voided, server_now: voided.server_now + 5000 }), false);
  assert.equal(staleView("final-voided", refunded, refunded), false);
  assert.equal(staleView("final-voided", refunded, voided), false, "an older version never reloads");
  assert.equal(staleView("final-voided", {}, {}), false, "no version, no reload");
});

test("a live page renders again only for the C-09 banner and the disabled QRIS notice", () => {
  const paid = { ...vectors.base, status: "preparing", payment_status: "paid", version: 3, ahead_count: 2 };
  assert.equal(staleView("tracking-preparing", paid, { ...paid, version: 4, ahead_count: 1 }), false, "painted in place");
  const twice = { ...paid, version: 4, late_payment: { kind: "double_payment", amount: 8000, paid_at: 1, payment_ref: "PM-Y", status: "pending" } };
  assert.equal(staleView("tracking-preparing", paid, twice), true, "C-09 banner shown");
  assert.equal(staleView("tracking-preparing", twice, { ...twice, version: 5, late_payment: { ...twice.late_payment, status: "refunded" } }), true, "C-09 refunded");
  assert.equal(staleView("tracking-preparing", twice, { ...twice, version: 5 }), false);
  const bill = { ...vectors.base, payment_method: "cash", bill: { code: "K7P-4Q2" }, qris_disabled_notice: false };
  assert.equal(staleView("cash-pending", bill, { ...bill, qris_disabled_notice: true }), true);
  assert.equal(staleView("cash-pending", bill, { ...bill, version: 9 }), false);
});

// The catalogue texts of pos-core that claim no balance was deducted (5.8, C-07).
const CLAIMS = {
  QRIS_UNAVAILABLE: "Pembayaran QRIS sedang tidak tersedia di outlet ini. Belum ada saldo terpotong. Pilih bayar tunai di kasir.",
  GATEWAY_UNAVAILABLE: "QRIS belum bisa dibuat karena layanan pembayaran sedang gangguan. Pesanan tersimpan dan belum ada saldo terpotong. Bayar tunai di kasir dengan kode tagihan.",
  GATEWAY_REJECTED: "QRIS tidak bisa dibuat untuk pesanan ini. Tidak ada saldo terpotong. Bayar tunai di kasir.",
};
const HONEST = "QRIS belum bisa dibuat. Pesanan belum masuk dapur. Kalau saldomu sempat terpotong, tunjukkan halaman ini ke kasir agar dicek. Bayar tunai di kasir.";
const claims = (text) => /(belum|tidak) ada saldo terpotong/i.test(text);

test("after a QR was shown, a QRIS or gateway error never claims an untouched balance", () => {
  const failedAfterQr = { ...vectors.base, qris: { ...vectors.base.qris, status: "failed", qr_shown: true } };
  const oldPayload = { ...vectors.base, qris: { status: "expired" } };
  const cash = { ...vectors.base, payment_method: "cash", qris: null };
  for (const [code, message] of Object.entries(CLAIMS)) {
    for (const s of [failedAfterQr, oldPayload, cash]) {
      const text = actionText(s, { code, message }, HONEST);
      assert.equal(text, HONEST, code);
      assert.ok(!claims(text), code);
    }
  }
});

test("before any QR existed, C-07 keeps its catalogue text; other errors keep theirs", () => {
  const beforeQr = { ...vectors.base, qris: { ...vectors.base.qris, status: "failed", qr_shown: false } };
  assert.equal(actionText(beforeQr, { code: "GATEWAY_UNAVAILABLE", message: CLAIMS.GATEWAY_UNAVAILABLE }, HONEST), CLAIMS.GATEWAY_UNAVAILABLE);
  const other = { code: "ORDER_NOT_PAYABLE", message: "Pesanan ini sudah tidak bisa dibayar." };
  assert.equal(actionText({ ...vectors.base, qris: { qr_shown: true } }, other, HONEST), other.message);
  assert.equal(actionText(vectors.base, { message: "Koneksi bermasalah." }, HONEST), "Koneksi bermasalah.");
});

// 06 SEC-04 and OA-08 (b): a reorder refused for the table gets the counter takeaway path; every
// other refusal keeps its own handling (ITEM_SOLD_OUT goes back to the cart, the rest is text).
test("only a table that takes no more orders leads to the counter takeaway path", () => {
  assert.equal(tableGone("TABLE_QR_REVOKED"), true);
  assert.equal(tableGone("TABLE_INACTIVE"), true);
  for (const code of ["TABLE_QR_INVALID", "ITEM_SOLD_OUT", "TOTAL_CHANGED", "OUTLET_CLOSED", "NETWORK_ERROR", undefined]) {
    assert.equal(tableGone(code), false, String(code));
  }
});
