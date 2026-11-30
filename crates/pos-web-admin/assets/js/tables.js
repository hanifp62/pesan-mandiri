// S6 Meja & QR (BUILD_SPEC 10.2 S6, 03 S6): enhancement of the server-rendered list and the
// print page. Without this module every action is a form post. With it:
// - "Cetak Kartu QR ({n})" counts the selected tables and is disabled with its reason at 0;
// - "Tambah Beberapa Meja" previews the range and names the count on its button, so one press
//   adds the tables (the server checks the range again); numbers already in use are named and
//   the button falls back to "Periksa Rentang Meja", which adds nothing;
// - "Nonaktifkan" applies at once with an "Urungkan" toast (PATCH /api/admin/tables/{id}) and
//   keeps the focus on its button;
// - "Ganti QR" stays disabled until the acknowledgement is ticked;
// - the print page prints with "Cetak" and shows the cards-per-page choice without reloading.

import { request } from "../../ui/js/api.js";
import { qs, qsa } from "../../ui/js/dom.js";
import { toast } from "../../ui/js/toast.js";
import { setBusy } from "../../ui/js/ui.js";
import { bulkRange, fill, takenInRange } from "./admin-lib.js";
import { initPage } from "./admin-page.js";

function island() {
  try {
    const el = document.getElementById("pm-admin");
    return el ? JSON.parse(el.textContent || "{}") : {};
  } catch (_) {
    return {};
  }
}

const data = island();
const T = data.copy || {};
const NUMBERS = Array.isArray(data.numbers) ? data.numbers : [];
const page = qs("[data-page]");
const kind = page ? page.dataset.page : "";

for (const el of qsa("[data-js-hide]")) el.hidden = true;

function initPrintCount() {
  const button = qs("[data-print-count]");
  const label = qs("[data-print-label]");
  const reason = qs("[data-print-reason]");
  const all = qs("[data-pick-all]");
  const picks = qsa("[data-pick]");
  const update = () => {
    const n = picks.filter((p) => p.checked).length;
    if (label) label.textContent = fill(T.print_cards, { n });
    if (button) button.disabled = n === 0;
    if (reason) reason.hidden = n > 0;
    if (all) {
      all.checked = n > 0 && n === picks.length;
      all.indeterminate = n > 0 && n < picks.length;
    }
  };
  for (const p of picks) p.addEventListener("change", update);
  if (all) {
    const label = all.closest("[data-pick-all-label]");
    if (label) label.hidden = false;
    all.addEventListener("change", () => {
      for (const p of picks) p.checked = all.checked;
      update();
    });
  }
  update();
}

function initBulk() {
  const form = qs("[data-bulk-form]");
  if (!form) return;
  const from = qs('input[name="from"]', form);
  const to = qs('input[name="to"]', form);
  const intent = qs("[data-bulk-intent]", form);
  const preview = qs("[data-bulk-preview]", form);
  const button = qs('[data-bulk-check] button[type="submit"]', form);
  const label = button ? qs(".btn-label", button) : null;
  const update = () => {
    const r = bulkRange(from ? from.value : "", to ? to.value : "");
    const taken = r.ok ? takenInRange(NUMBERS, r.from, r.to) : [];
    if (r.ok && taken.length > 0) {
      // AC-S6-02 and 5.5: a range over numbers in use is refused, so it is named before a press
      if (preview) {
        preview.hidden = false;
        preview.textContent = `${fill(T.taken, { list: taken.join(", ") })} ${T.range_taken}`;
      }
      if (intent) intent.value = "bulk-check";
      if (label) label.textContent = T.check_range;
      return;
    }
    if (r.ok) {
      if (preview) {
        preview.hidden = false;
        preview.textContent = fill(T.bulk_preview, { n: r.n, from: r.from, to: r.to });
      }
      if (intent) intent.value = "bulk";
      if (label) label.textContent = fill(T.add_n, { n: r.n });
      return;
    }
    if (intent) intent.value = "bulk-check";
    if (label) label.textContent = T.check_range;
    if (!preview) return;
    preview.hidden = r.error === "blank";
    preview.textContent = r.error === "order" ? T.range_order : r.error === "max" ? T.range_max : "";
  };
  for (const el of [from, to]) if (el) el.addEventListener("input", update);
  const span = qs("[data-bulk-check]", form);
  if (span) span.hidden = false;
  update();
}

function setRowActive(row, active) {
  row.dataset.active = active ? "1" : "0";
  for (const chip of qsa("[data-table-status] [data-when]", row)) {
    chip.hidden = (chip.dataset.when === "on") !== active;
  }
  const form = qs("[data-active-form]", row);
  if (!form) return;
  const value = qs('input[name="active"]', form);
  if (value) value.value = active ? "0" : "1";
  const label = qs("button .btn-label", form);
  if (label) label.textContent = active ? T.deactivate : T.activate;
}

async function patchActive(row, active) {
  return request("PATCH", `/api/admin/tables/${row.dataset.tableId}`, { body: { label: null, is_active: active } });
}

function initActive() {
  for (const form of qsa("[data-active-form]")) {
    const row = form.closest("[data-table-id]");
    if (!row) continue;
    form.addEventListener("submit", async (ev) => {
      ev.preventDefault();
      const active = row.dataset.active !== "1";
      const btn = qs("button", form);
      setBusy(btn, true);
      const res = await patchActive(row, active);
      setBusy(btn, false);
      // the button was disabled while busy, which drops the focus: give it back
      if (btn) btn.focus();
      if (!res.ok) {
        toast(res.error.message);
        return;
      }
      setRowActive(row, active);
      const label = row.dataset.label || "";
      if (active) {
        toast(fill(T.activated, { label }));
        return;
      }
      toast(fill(T.deactivated, { label }), {
        action: {
          label: T.undo,
          countdownS: 10,
          onClick: async () => {
            const back = await patchActive(row, true);
            if (back.ok) {
              setRowActive(row, true);
              toast(fill(T.activated, { label }));
            } else {
              toast(back.error.message);
            }
          },
        },
      });
    });
  }
}

function initReplace() {
  for (const form of qsa("[data-replace-form]")) {
    const ack = qs("[data-replace-ack]", form);
    const button = qs('button[type="submit"]', form);
    if (!ack || !button) continue;
    const sync = () => {
      button.disabled = !ack.checked;
    };
    ack.addEventListener("change", sync);
    sync();
  }
}

function initPrintPage() {
  const print = qs("[data-print]");
  if (print) {
    print.hidden = false;
    print.addEventListener("click", () => window.print());
  }
  // choosing 6 or 8 per page changes the sheet in place (no navigation on input, WCAG 3.2.2)
  const layout = qs("[data-layout-form]");
  const sheet = qs("[data-sheet]");
  if (layout && sheet) {
    for (const r of qsa("[data-per-page]", layout)) {
      r.addEventListener("change", () => {
        if (!r.checked) return;
        sheet.classList.toggle("per-6", r.value !== "8");
        sheet.classList.toggle("per-8", r.value === "8");
        try {
          const url = new URL(location.href);
          url.searchParams.set("per_page", r.value);
          history.replaceState(null, "", `${url.pathname}${url.search}`);
        } catch (_) {
          // without history the choice still applies to this print
        }
      });
    }
  }
}

initPage();
if (kind === "tables") {
  initPrintCount();
  initBulk();
  initActive();
  initReplace();
}
if (kind === "tables-print") initPrintPage();
