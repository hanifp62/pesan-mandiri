// The order document's state (02 1.3 with the BUILD_SPEC 10.1 corrections), the browser twin
// of src/view.rs; both are checked against tests/order-states.json. Pure module.

/** The data-order-state of a public OrderSnapshot. */
export function orderState(s) {
  const st = (s || {}).status;
  const q = s && s.qris;
  if (st === "pending_payment") {
    if (s.payment_method === "cash") return s.bill ? "cash-pending" : "final-unknown";
    if (s.payment_method !== "qris") return "final-unknown";
    // A failed charge is C-07 on C4 only while no QR was ever shown (10.0 honesty rule).
    if (s.payment_error || (q && q.status === "failed")) return q && q.qr_shown !== false ? "final-payment-failed" : "qris-error";
    if (!q || q.status === "creating") return "qris-creating";
    return q.status === "pending" && q.expires_at > s.server_now ? "qris-pending" : "qris-expiring";
  }
  if (["queued", "preparing", "ready", "completed"].includes(st)) return `tracking-${st}`;
  if (st === "voided") return "final-voided";
  if (st !== "cancelled") return "final-unknown";
  if (s.late_payment) return "final-late-payment";
  if (s.replaced_by) return "final-replaced";
  if (s.cancelled_by === "system") return s.payment_method === "qris" ? "final-qris-expired" : "final-cash-expired";
  return s.cancelled_by === "customer" || s.cancelled_by === "cashier" ? "final-cancelled" : "final-unknown";
}

const live = (st) => /^(qris-|cash-pending|tracking-)/.test(st);

/**
 * True when the page must be rendered again by the server: every change except the paid
 * transition into tracking, a tracking step, and a QRIS deadline reached on the same charge.
 */
export function needsReload(current, next) {
  if (current === next || (next.startsWith("tracking-") && live(current))) return false;
  return !(new Set([current, next, "qris-pending", "qris-expiring"]).size === 2);
}

const lateKey = (s) => JSON.stringify(s?.late_payment ?? null);

/**
 * True when a snapshot that keeps the page's state changes what the server rendered and this
 * module never paints in place. A final page (C7) paints nothing, so any newer version renders
 * it again: the owner marks the refund of a voided order or of a late payment done without a
 * state change (PaymentRefunded gives event `order`, 6.4; 13.2 scenario 6). A live page paints
 * its steps and timers, but not the C-09 banner of a late or double payment (shown, refunded)
 * or the C5 notice of a disabled QRIS.
 */
export function staleView(state, prev, next) {
  if (String(state).startsWith("final-")) return Number(next?.version) > Number(prev?.version);
  return lateKey(prev) !== lateKey(next) || Boolean(prev?.qris_disabled_notice) !== Boolean(next?.qris_disabled_notice);
}

/**
 * The text of a failed action on the order page (10.0 honesty rule, 06 SEC-23, C-06). The
 * catalogue text of QRIS_UNAVAILABLE, GATEWAY_UNAVAILABLE and GATEWAY_REJECTED says that no
 * balance was deducted, which holds only while no QR was ever shown for the order (C-07,
 * `qr_shown` false): otherwise `honest` replaces it. A cash order carries no QRIS view, and it
 * may have switched away from a shown QR, so it gets `honest` too.
 */
export const actionText = (s, e, honest) => (/QRIS_UN|GATEWAY/.test(e.code) && s.qris?.qr_shown !== false ? honest : e.message);

/**
 * True when a C7 reorder was refused because the order's table takes no more orders: its QR was
 * replaced since the order (06 SEC-04) or the table is inactive (OA-08 (b)). The catalogue text
 * offers takeaway, so the page offers the same lines as a counter order instead of a dead end.
 */
export const tableGone = (code) => code === "TABLE_QR_REVOKED" || code === "TABLE_INACTIVE";
