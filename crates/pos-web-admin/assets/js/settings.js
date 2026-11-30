// S8 Pengaturan (BUILD_SPEC 10.2 S8, 03 S8): enhancement of the server-rendered sections.
// Without this module each section is a plain form post. With it:
// - each section shows "Belum disimpan" when edited and its save button waits for a change
//   ("Belum ada perubahan."); leaving with unsaved edits asks the browser to confirm;
// - the tax section updates the worked example ("Contoh: pesanan Rp50.000 menjadi ...") and
//   the warning while typing; raising a rate from 0 asks first in a dialog ("Aktifkan pajak dan
//   biaya layanan?", "Batal" focused, 03 S8.5) instead of the no-JS checkbox;
// - the in-page links move the focus to the section heading they open;
// - the hours switch enables the weekday rows, and "Salin Senin ke Semua Hari" copies Monday;
// - "Tes Suara di TV" answers with the number of TV screens reached;
// - "Salin Tautan" copies the TV address;
// - a new staff PIN is compared with its repeat before the form is sent.

import { request } from "../../ui/js/api.js";
import { qs, qsa } from "../../ui/js/dom.js";
import { parsePercentInput, percentLabel, rupiah } from "../../ui/js/format.js";
import { toast } from "../../ui/js/toast.js";
import { closeDialog, openDialog, setBusy } from "../../ui/js/ui.js";
import { fill, rateConfirmNeeded, rateExample } from "./admin-lib.js";
import { initPage } from "./admin-page.js";

function island() {
  try {
    const el = document.getElementById("pm-admin");
    return el ? JSON.parse(el.textContent || "{}") : {};
  } catch (_) {
    return {};
  }
}

const T = island().copy || {};
const page = qs('[data-page="settings"]');

for (const el of qsa("[data-js-hide]")) el.hidden = true;

function serialize(form) {
  const pairs = [];
  for (const el of qsa("input, select, textarea", form)) {
    if (!el.name || el.name === "_csrf" || el.name === "step_up_pin") continue;
    if (el.type === "checkbox" || el.type === "radio") pairs.push(`${el.name}=${el.checked ? el.value : ""}`);
    else pairs.push(`${el.name}=${el.value}`);
  }
  return pairs.join("&");
}

const dirty = new Set();
let submitting = false;

function initSection(form) {
  const section = form.closest("[data-section]");
  const chip = section ? qs("[data-dirty]", section) : null;
  const save = qs('.adm-form-footer button[type="submit"]', form);
  const note = qs("[data-pristine]", form);
  // a section the server sent back with errors holds unsaved values: it starts as changed
  const failed = Boolean(qs('[aria-invalid="true"], .banner-danger', form) || (section && qs(".banner-danger", section)));
  const initial = failed ? null : serialize(form);
  const update = () => {
    const changed = initial === null || serialize(form) !== initial;
    if (chip) chip.hidden = !changed;
    if (save) save.disabled = !changed;
    if (note) note.hidden = changed;
    if (changed) dirty.add(form);
    else dirty.delete(form);
  };
  form.addEventListener("input", update);
  form.addEventListener("change", update);
  form.addEventListener("submit", () => {
    submitting = true;
  });
  update();
}

window.addEventListener("beforeunload", (ev) => {
  if (submitting || dirty.size === 0) return;
  ev.preventDefault();
  ev.returnValue = "";
});

function initTax() {
  const form = qs("[data-tax-form]");
  if (!form) return;
  const tax = qs('input[name="tax_rate_bp"]', form);
  const service = qs('input[name="service_rate_bp"]', form);
  const example = qs("[data-tax-example]", form);
  const warning = qs("[data-tax-warning]", form);
  const update = () => {
    const t = tax && tax.value.trim() !== "" ? parsePercentInput(tax.value) : 0;
    const s = service && service.value.trim() !== "" ? parsePercentInput(service.value) : 0;
    if (t === null || s === null) {
      if (example) example.textContent = T.rate_error;
      return;
    }
    if (example) example.textContent = fill(T.rate_example, { total: rupiah(rateExample(50000, t, s)) });
    if (warning) warning.hidden = !(t > 0 || s > 0);
  };
  for (const el of [tax, service]) if (el) el.addEventListener("input", update);
  update();
  initTaxConfirm(form, tax, service);
}

/** 03 S8.5: from 0 to above 0 the owner confirms in a dialog before the form is sent. */
function initTaxConfirm(form, tax, service) {
  const box = qs("[data-confirm-rates]", form);
  const check = box ? qs('input[name="confirm_rates"]', box) : null;
  const dialog = document.getElementById("tax-confirm");
  if (!box || !check || !dialog) return;
  box.hidden = true;
  const body = qs("[data-tax-confirm-body]", dialog);
  const confirm = qs("[data-tax-confirm]", dialog);
  const cancel = qs("[data-tax-cancel]", dialog);
  const rate = (el) => (el && el.value.trim() !== "" ? parsePercentInput(el.value) : 0);
  form.addEventListener("submit", (ev) => {
    const t = rate(tax);
    const s = rate(service);
    if (t === null || s === null || check.checked) return;
    if (!rateConfirmNeeded(form.dataset.tax, form.dataset.service, t, s)) return;
    ev.preventDefault();
    submitting = false;
    if (body) body.textContent = fill(T.tax_confirm_body, { total: rupiah(rateExample(50000, t, s)) });
    if (confirm) confirm.textContent = fill(T.tax_confirm_rates, { p: percentLabel(t), s: percentLabel(s) });
    openDialog("tax-confirm", qs('.adm-form-footer button[type="submit"]', form));
    if (cancel) cancel.focus();
  });
  if (confirm) {
    confirm.addEventListener("click", () => {
      check.checked = true;
      closeDialog(dialog);
      submitting = true;
      if (form.requestSubmit) form.requestSubmit();
      else form.submit();
    });
  }
}

/** The in-page links focus the heading of the section they open (03 S8.6). */
function initToc() {
  for (const link of qsa(".adm-toc a[href^='#']")) {
    link.addEventListener("click", () => {
      const id = (link.getAttribute("href") || "").slice(1);
      const heading = document.getElementById(`${id}-title`);
      if (heading) setTimeout(() => heading.focus(), 0);
    });
  }
}

function initHours() {
  const limited = qs("[data-hours-limited]");
  const grid = qs("[data-hours-grid]");
  if (!limited || !grid) return;
  const copyMonday = qs("[data-copy-monday]");
  const sync = () => {
    for (const el of qsa("input", grid)) el.disabled = !limited.checked;
    grid.classList.toggle("is-off", !limited.checked);
    if (copyMonday) copyMonday.disabled = !limited.checked;
  };
  limited.addEventListener("change", sync);
  sync();
  if (!copyMonday) return;
  copyMonday.hidden = false;
  copyMonday.addEventListener("click", () => {
    const monday = qs('[data-day="1"]', grid);
    if (!monday) return;
    const open = qs("[data-day-open]", monday);
    const from = qs("[data-day-from]", monday);
    const to = qs("[data-day-to]", monday);
    for (const row of qsa("[data-day]", grid)) {
      if (row === monday) continue;
      const o = qs("[data-day-open]", row);
      const f = qs("[data-day-from]", row);
      const t = qs("[data-day-to]", row);
      if (o && open) o.checked = open.checked;
      if (f && from) f.value = from.value;
      if (t && to) t.value = to.value;
    }
    grid.dispatchEvent(new Event("change", { bubbles: true }));
  });
}

function initTvTest() {
  const form = qs("[data-tv-test]");
  if (!form) return;
  form.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    const btn = qs("button", form);
    setBusy(btn, true);
    const res = await request("POST", "/api/admin/tv/test-voice");
    setBusy(btn, false);
    if (!res.ok) {
      toast(res.error.message);
      return;
    }
    const n = Number(res.data && res.data.delivered_to) || 0;
    toast(n > 0 ? fill(T.tv_sent, { n }) : T.tv_none);
  });
}

function initCopy() {
  for (const btn of qsa("[data-copy-url]")) {
    const source = document.getElementById(btn.dataset.copyUrl);
    if (!source || !navigator.clipboard) continue;
    btn.hidden = false;
    btn.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(source.textContent.trim());
        toast(T.link_copied);
      } catch (_) {
        // the clipboard was refused: the address stays visible to copy by hand
      }
    });
  }
}

function initPins() {
  for (const form of qsa("form")) {
    const pairs = [["pin", "pin_again"], ["new_pin", "new_pin_again"]];
    for (const [a, b] of pairs) {
      const first = qs(`input[name="${a}"]`, form);
      const again = qs(`input[name="${b}"]`, form);
      if (!first || !again) continue;
      form.addEventListener("submit", (ev) => {
        if (first.value === again.value) return;
        ev.preventDefault();
        submitting = false;
        again.setAttribute("aria-invalid", "true");
        const wrap = again.closest(".field");
        let p = wrap ? qs("[data-js-error]", wrap) : null;
        if (!p && wrap) {
          p = document.createElement("p");
          p.className = "field-error";
          p.setAttribute("data-js-error", "");
          p.setAttribute("role", "alert");
          wrap.append(p);
        }
        if (p) p.textContent = T.pin_mismatch;
        again.focus();
      });
    }
  }
}

initPage();
if (page) {
  initToc();
  for (const form of qsa("[data-section-form]")) initSection(form);
  initTax();
  initHours();
  initTvTest();
  initCopy();
  initPins();
}
