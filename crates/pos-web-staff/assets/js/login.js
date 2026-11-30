// S0 Masuk Staf (BUILD_SPEC 10.2 S0, 4.7; 03 S0 as corrected by 10.0). The form works without
// JavaScript (POST /staff/login with the pre-session _csrf); this module adds the JSON login
// (POST /api/staff/login), the uppercase staff code, "Masuk" enabled only with a code and exactly
// 6 digits (with the reason shown), inline errors that keep the code and clear the PIN, the
// lockout countdown of C-16 (another code can still log in), the server-unreachable message
// (an attempt that never reached the server is not a wrong PIN) and the last staff code of
// this device (localStorage pm_last_code, 8.F; never a name or a PIN).

import { request } from "../../ui/js/api.js";
import { announce, clear, focusElement, h } from "../../ui/js/dom.js";
import { mmss } from "../../ui/js/format.js";
import { get as storeGet, set as storeSet } from "../../ui/js/store.js";
import { now, setServerNow } from "../../ui/js/timeclock.js";
import { COPY, fmt } from "./copy.js";
import { banner, put, splitMessage } from "./kit.js";
import { loginTarget } from "./next.js";

const CODE_RE = /^[A-Z0-9]{3,12}$/;

function start(formEl) {
  const byId = (id) => document.getElementById(id);
  const code = byId("lg-code");
  const pin = byId("lg-pin");
  const outletSelect = byId("lg-outlet");
  const outletHidden = formEl.querySelector('input[type="hidden"][name="outlet_slug"]');
  const nextInput = formEl.querySelector('input[name="next"]');
  const submit = formEl.querySelector("[data-pin-submit]");
  const hint = byId("lg-submit-hint");
  const errorBox = byId("lg-error");
  const serverNow = Number(formEl.dataset.serverNow);
  if (serverNow) setServerNow(serverNow);
  let lock = null;
  let lockTimer = 0;
  let busy = false;

  const last = storeGet("pm_last_code", (v) => typeof v === "string" && CODE_RE.test(v));
  if (last && code && !code.value) code.value = last;

  if (submit) {
    submit.setAttribute("aria-describedby", "lg-submit-hint");
    submit.dataset.label = submit.textContent;
  }

  const pinDigits = () => (pin ? pin.value.replace(/[^0-9]/g, "") : "");
  const codeValue = () => (code ? code.value.trim().toUpperCase() : "");
  const locked = () => Boolean(lock && lock.code === codeValue() && lock.until > now());

  function update() {
    const ready = codeValue().length >= 3 && pinDigits().length === 6 && !locked() && !busy;
    if (submit) submit.disabled = !ready;
    if (hint) hint.hidden = ready || busy || locked();
    if (pin) pin.disabled = locked();
    for (const key of formEl.querySelectorAll(".pinpad-key:not([data-pin-submit])")) key.disabled = locked();
  }

  function fieldError(input, message) {
    if (!input) return;
    const field = input.closest(".field");
    if (!field) return;
    let p = field.querySelector(".field-error");
    if (!p) {
      p = h("p", { class: "field-error", id: `${input.id}-error` }, h("span", {}));
      const label = field.querySelector(".input-affix") || input;
      label.after(p);
    }
    clear(p);
    put(p, h("span", {}, message));
    input.setAttribute("aria-invalid", "true");
    const ids = new Set((input.getAttribute("aria-describedby") || "").split(/\s+/).filter(Boolean));
    ids.add(p.id);
    input.setAttribute("aria-describedby", Array.from(ids).join(" "));
  }

  // The banner above the form names what went wrong with a field: the field says so too
  // (aria-invalid, aria-describedby="lg-error"), so the error is read with it (UX-16).
  function markInvalid(input) {
    if (!input) return;
    input.setAttribute("aria-invalid", "true");
    const ids = new Set((input.getAttribute("aria-describedby") || "").split(/\s+/).filter(Boolean));
    ids.add("lg-error");
    input.setAttribute("aria-describedby", Array.from(ids).join(" "));
  }

  function unmark(input) {
    if (!input || !input.hasAttribute("aria-invalid")) return;
    input.removeAttribute("aria-invalid");
    const ids = (input.getAttribute("aria-describedby") || "").split(/\s+/).filter((x) => x && x !== "lg-error");
    if (ids.length) input.setAttribute("aria-describedby", ids.join(" "));
    else input.removeAttribute("aria-describedby");
  }

  function clearErrors() {
    clear(errorBox);
    for (const el of formEl.querySelectorAll('[aria-invalid="true"]')) unmark(el);
    for (const p of formEl.querySelectorAll(".field-error")) p.remove();
  }

  function showBanner(message, { locked: isLock = false } = {}) {
    clear(errorBox);
    const [title, body] = splitMessage(message);
    put(errorBox, banner("danger", isLock ? "lock" : "warning-circle", `${title}.`, body || null));
    if (isLock) put(errorBox, h("p", { class: "lg-countdown text-caption", "data-lock-countdown": "" }), h("p", { class: "text-caption text-muted" }, COPY.lockHelp));
  }

  function tickLock() {
    const el = errorBox.querySelector("[data-lock-countdown]");
    if (!lock) return;
    const left = lock.until - now();
    if (left <= 0) {
      clearInterval(lockTimer);
      const freed = lock.code;
      lock = null;
      if (el) el.textContent = "";
      clear(errorBox);
      update();
      announce(fmt(COPY.unlockedAgain, { code: freed }));
      return;
    }
    if (el) el.textContent = fmt(COPY.lockCountdown, { mmss: mmss(left) });
  }

  if (code) {
    code.addEventListener("input", () => {
      const pos = code.selectionStart;
      const clean = code.value.toUpperCase().replace(/[^A-Z0-9]/g, "").slice(0, 12);
      if (clean !== code.value) {
        code.value = clean;
        try {
          code.setSelectionRange(pos, pos);
        } catch (_) {
          // the caret stays where the browser put it
        }
      }
      unmark(code);
      update();
    });
  }
  if (pin) {
    pin.addEventListener("input", () => {
      unmark(pin);
      update();
    });
  }
  if (outletSelect) outletSelect.addEventListener("change", update);

  formEl.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    if (busy || locked()) return;
    if (codeValue().length < 3 || pinDigits().length !== 6) {
      update();
      return;
    }
    busy = true;
    clearErrors();
    update();
    const slow = setTimeout(() => {
      if (submit) submit.textContent = COPY.loginBusy;
    }, 300);
    const outlet = outletSelect ? outletSelect.value || null : outletHidden ? outletHidden.value || null : null;
    const res = await request("POST", "/api/staff/login", { body: { staff_code: codeValue(), outlet_slug: outlet, pin: pinDigits() } });
    clearTimeout(slow);
    busy = false;
    if (submit) submit.textContent = submit.dataset.label || "Masuk";
    if (res.ok) {
      storeSet("pm_last_code", codeValue());
      const target = loginTarget(nextInput ? nextInput.value : "", res.data.staff.role, res.data.redirect_to);
      location.assign(target);
      return;
    }
    const e = res.error;
    if (pin) pin.value = "";
    if (e.code === "NETWORK_ERROR" || e.code === "TIMEOUT") {
      showBanner(COPY.loginNetwork);
    } else if (e.code === "VALIDATION_FAILED" && e.fields.length) {
      for (const f of e.fields) {
        if (f.field === "outlet_slug") fieldError(outletSelect, f.message);
        else if (f.field === "pin") fieldError(pin, f.message);
        else showBanner(f.message);
      }
    } else if (e.code === "STAFF_LOCKED") {
      markInvalid(code);
      const d = e.details || {};
      if (d.server_now) setServerNow(d.server_now);
      lock = { code: codeValue(), until: Number(d.locked_until) || now() + 5 * 60000 };
      showBanner(e.message, { locked: true });
      clearInterval(lockTimer);
      lockTimer = setInterval(tickLock, 1000);
      tickLock();
    } else {
      showBanner(e.message);
      if (e.code === "PIN_INVALID") markInvalid(pin);
      else if (e.code === "LOGIN_FAILED") {
        markInvalid(code);
        markInvalid(pin);
      }
    }
    update();
    if (e.code === "PIN_INVALID" || e.code === "VALIDATION_FAILED") focusElement(e.fields && e.fields.some((f) => f.field === "outlet_slug") ? outletSelect : pin);
    else if (!locked()) focusElement(code);
  });

  update();
  if (code && code.value && pin && !(outletSelect && !outletSelect.value)) focusElement(pin);
}

const form = document.querySelector("[data-login-form]");
if (form) start(form);
