// The success panel of a paid cash bill or counter order (BUILD_SPEC 10.2 S2 and S3; 03 S2.5,
// S3.5): the queue code large, the change in figure-cash (or "Uang pas"), the summary line, the
// receipt and tracking QR images (/staff/orders/{id}/qr.svg), "Cetak Struk" and the next-step
// button. Printing fills #ks-receipt (the only part shown in print) and opens the browser print
// dialog; staff-shell.js applies the device's paper width class before printing (8.F).

import { announce, clear, focusElement, h } from "../../ui/js/dom.js";
import { hhmm, rupiah } from "../../ui/js/format.js";
import { now } from "../../ui/js/timeclock.js";
import { COPY, fmt } from "./copy.js";
import { button, icon, put } from "./kit.js";

function qrFigure(orderId, target, caption, alt) {
  const img = h("img", {
    src: `/staff/orders/${encodeURIComponent(orderId)}/qr.svg?target=${target}`,
    alt,
    width: "160",
    height: "160",
    decoding: "async",
  });
  return h("figure", { class: "qr-figure ks-qr" }, h("div", { class: "qr-figure-code" }, img), h("figcaption", {}, caption));
}

/**
 * Renders the panel into `section` and focuses the next-step button.
 * info: { orderId, queueCode, total, received, change, place, nickname, demo, labels,
 *         mode: "bill" | "takeaway", onNext, receipt: { lines, totals, method, outlet } }.
 */
export function showSuccess(section, info) {
  clear(section);
  const titleId = `${section.id}-title`;
  const cash = Number.isFinite(info.change);
  const summary = [info.place, info.nickname ? fmt(COPY.nickname, { name: info.nickname }) : null, fmt(COPY.summaryTotal, { amount: rupiah(info.total) })];
  if (cash) summary.push(fmt(COPY.summaryReceived, { amount: rupiah(info.received) }));
  const next = button({
    label: info.mode === "bill" ? COPY.nextBill : COPY.newOrder,
    kind: "primary",
    large: true,
    data: { action: "success-next" },
  });
  next.addEventListener("click", () => info.onNext());
  const print = button({ label: COPY.print, icon: "printer", data: { action: "print" } });
  print.addEventListener("click", () => printReceipt(info));
  const qrs = info.mode === "bill"
    ? [
      qrFigure(info.orderId, "receipt", COPY.qrReceipt, fmt(COPY.qrReceiptAlt, { code: info.queueCode })),
      qrFigure(info.orderId, "tracking", COPY.qrTracking, fmt(COPY.qrTrackingAlt, { code: info.queueCode })),
    ]
    : [qrFigure(info.orderId, "tracking", COPY.qrTracking, fmt(COPY.qrTrackingAlt, { code: info.queueCode }))];
  put(section, 
    h("div", { class: "ks-success-head" },
      icon("check-circle"),
      h("h2", { class: "text-heading-lg", id: titleId }, COPY.successTitle),
      info.demo ? h("span", { class: "demo-label" }, info.labels.demo) : null),
    h("div", { class: "ks-success-grid" },
      h("div", { class: "ks-success-queue stack-sm" },
        h("p", { class: "idb-hero", "data-queue-hero": "" },
          h("span", { class: "idb-hero-caption" }, COPY.queueCaption),
          h("span", { class: "idb-hero-code" }, info.queueCode)),
        h("p", { class: "ks-say" }, fmt(COPY.sayQueue, { code: info.queueCode }))),
      cash
        ? h("div", { class: "ks-success-change" },
          h("p", { class: "text-ui-label text-muted" }, COPY.change),
          h("p", { class: "figure-cash" }, rupiah(info.change)),
          h("p", {}, info.change > 0 ? COPY.changeGive : COPY.changeExact))
        : null),
    h("p", { class: "ks-success-summary" }, summary.filter(Boolean).join(" · ")),
    h("p", { class: "text-muted" }, info.mode === "bill" ? COPY.phoneShows : COPY.calledOnTv),
    h("div", { class: "ks-success-qrs" }, ...qrs, info.mode === "takeaway" ? h("p", { class: "ks-qr-hint" }, COPY.trackHint) : null),
    h("div", { class: "btn-row ks-success-actions" }, print, next),
  );
  section.hidden = false;
  announce(cash && info.change > 0
    ? fmt(COPY.successSpoken, { code: info.queueCode, amount: rupiah(info.change) })
    : fmt(COPY.successSpokenNoChange, { code: info.queueCode }));
  focusElement(next);
}

/** Fills the print block and prints it. */
export function printReceipt(info) {
  const r = info.receipt || {};
  const target = document.getElementById("ks-receipt");
  if (!target) return;
  clear(target);
  const rows = (r.lines || []).map((l) =>
    h("li", { class: "ks-receipt-line" },
      h("span", {}, `${l.qty}x ${l.name}`),
      h("span", { class: "num" }, rupiah(l.line_total)),
      l.option_labels && l.option_labels.length ? h("span", { class: "ks-receipt-opt" }, l.option_labels.join(", ")) : null));
  const totals = (r.totals || []).map(([label, amount]) => h("div", { class: "ks-receipt-row" }, h("span", {}, label), h("span", { class: "num" }, rupiah(amount))));
  put(target, 
    h("p", { class: "ks-receipt-outlet" }, r.outlet || ""),
    h("p", {}, `${COPY.receiptTitle} · ${hhmm(now(), info.offset ?? 420)}`),
    info.demo ? h("p", {}, info.labels.demo) : null,
    h("p", { class: "ks-receipt-queue" }, `${COPY.queueCaption} ${info.queueCode}`),
    h("ul", { class: "ks-receipt-lines" }, ...rows),
    h("div", { class: "ks-receipt-totals" }, ...totals),
    h("p", {}, fmt(COPY.receiptMethod, { method: r.method || "" })),
    Number.isFinite(info.change)
      ? h("div", { class: "ks-receipt-totals" },
        h("div", { class: "ks-receipt-row" }, h("span", {}, COPY.summaryReceived.replace(" {amount}", "")), h("span", { class: "num" }, rupiah(info.received))),
        h("div", { class: "ks-receipt-row" }, h("span", {}, COPY.change), h("span", { class: "num" }, rupiah(info.change))))
      : null,
    h("figure", { class: "ks-receipt-qr" },
      h("img", { src: `/staff/orders/${encodeURIComponent(info.orderId)}/qr.svg?target=receipt`, alt: fmt(COPY.qrReceiptAlt, { code: info.queueCode }), width: "120", height: "120" }),
      h("figcaption", {}, COPY.qrReceipt)),
  );
  window.print();
}
