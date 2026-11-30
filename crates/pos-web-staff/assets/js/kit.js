// Markup builders of the staff page modules: the same elements and classes the pos-ui maud
// components render (status chip, identifier badge, bill code, banner, button), so a row or a
// ticket built here after a live event looks exactly like the server's first paint. Icons are
// cloned from the page's <template id="i-{name}"> elements (rendered with pos_ui::icons), so no
// SVG path data lives in JavaScript. Text only, through dom.js (no HTML string sinks).

import { h } from "../../ui/js/dom.js";
import { spellCode } from "../../ui/js/format.js";
import { splitCodes } from "./copy.js";

/** The data island of the page, parsed once (null when missing or malformed). */
export function readIsland(id) {
  const el = document.getElementById(id);
  if (!el) return null;
  try {
    return JSON.parse(el.textContent || "null");
  } catch (_) {
    return null;
  }
}

/** A clone of the icon template i-{name}, or an empty text node when the page has none. */
export function icon(name) {
  const tpl = document.getElementById(`i-${name}`);
  if (tpl instanceof HTMLTemplateElement && tpl.content.firstElementChild) {
    return tpl.content.firstElementChild.cloneNode(true);
  }
  return document.createTextNode("");
}

const CHIP_CLASS = {
  neutral: "chip",
  info: "chip chip-info",
  success: "chip chip-success",
  warning: "chip chip-warning",
  danger: "chip chip-danger",
};

/** pos_ui status_chip: icon plus text, never color alone. */
export function chip(kind, iconName, label, attrs = {}) {
  return h("span", { class: CHIP_CLASS[kind] || "chip", ...attrs }, icon(iconName), h("span", {}, label));
}

/** pos_ui identifier_badge for a table ("Meja 5") or takeaway ("Bungkus"). */
export function placeBadge(isTable, text) {
  return h(
    "span",
    { class: "idb", "data-identifier": isTable ? "table" : "takeaway" },
    h("span", { class: "idb-part" }, icon(isTable ? "fork-knife" : "bag"), text),
  );
}

/** pos_ui bill_code: the display code, read aloud character by character. */
export function billCode(display, extraClass = "") {
  return h(
    "span",
    { class: `bill-code${extraClass ? ` ${extraClass}` : ""}`, "data-identifier": "bill" },
    h("span", { "aria-hidden": "true" }, display),
    h("span", { class: "sr-only" }, `Kode tagihan ${spellCode(display)}`),
  );
}

const BANNER_CLASS = {
  neutral: "banner",
  info: "banner banner-info",
  success: "banner banner-success",
  warning: "banner banner-warning",
  danger: "banner banner-danger",
};

/**
 * A message as text nodes with each queue or bill code ("Q-015", "K7P-4Q2") in a no-wrap span,
 * so a wrapped line never splits the identifier at its hyphen (UX-21). Other values pass as is.
 */
export function codeSafe(text) {
  if (typeof text !== "string") return text;
  return splitCodes(text).map((p) => (p.code ? h("span", { class: "staff-nowrap" }, p.text) : p.text));
}

/** pos_ui banner: icon, title, optional body and actions; danger banners are alerts. */
export function banner(kind, iconName, title, body, actions) {
  const attrs = { class: BANNER_CLASS[kind] || "banner" };
  if (kind === "danger") attrs.role = "alert";
  return h(
    "div",
    attrs,
    icon(iconName),
    h("p", { class: "banner-title" }, codeSafe(title)),
    body ? h("div", { class: "banner-body" }, h("p", {}, codeSafe(body))) : null,
    actions ? h("div", { class: "banner-action" }, actions) : null,
  );
}

/**
 * pos_ui button: { label, kind = "secondary", large, block, icon, type = "button", data, id,
 * disabled, busy, describedBy, ariaLabel }.
 */
export function button(spec) {
  const kind = spec.kind || "secondary";
  let cls = `btn btn-${kind}`;
  if (spec.large) cls += " btn-lg";
  if (spec.block) cls += " btn-block";
  const attrs = { class: cls, type: spec.type || "button" };
  if (spec.id) attrs.id = spec.id;
  if (spec.disabled) attrs.disabled = true;
  if (spec.describedBy) attrs["aria-describedby"] = spec.describedBy;
  if (spec.ariaLabel) attrs["aria-label"] = spec.ariaLabel;
  for (const [k, v] of Object.entries(spec.data || {})) attrs[`data-${k}`] = v;
  if (spec.busy) attrs["data-busy-label"] = spec.busy;
  return h(
    "button",
    attrs,
    spec.icon ? h("span", { class: "btn-icon-slot" }, icon(spec.icon)) : null,
    spec.busy ? h("span", { class: "spinner", "aria-hidden": "true" }) : null,
    h("span", { class: "btn-label" }, spec.label),
    spec.busy ? h("span", { class: "btn-label-busy", "aria-hidden": "true" }, spec.busy) : null,
  );
}

/** Sets the visible label of a pos-ui button. */
export function setLabel(btn, text) {
  const label = btn && btn.querySelector(".btn-label");
  if (label) label.textContent = text;
}

/**
 * Fills {name} placeholders from values; returns null when one stays unresolved, so the caller
 * can use the catalogue's placeholder-free fallback (the pos-core render rule).
 */
export function fill(template, values) {
  let missing = false;
  const text = String(template || "").replace(/\{([^{}]+)\}/g, (_, key) => {
    const v = values ? values[key] : undefined;
    if (v === undefined || v === null || v === "") {
      missing = true;
      return "";
    }
    return String(v);
  });
  return missing ? null : text;
}

/** A catalogue text of the page island ({ CODE: { message, fallback } }) filled from values. */
export function catalogueText(catalogue, code, values) {
  const entry = catalogue && catalogue[code];
  if (!entry) return "";
  return fill(entry.message, values) ?? entry.fallback;
}

/** Splits "First sentence. Rest." into [first without the period, rest] (copy::split_message). */
export function splitMessage(message) {
  const text = String(message || "");
  const i = text.indexOf(". ");
  if (i < 0) return [text.replace(/\.$/, ""), ""];
  return [text.slice(0, i), text.slice(i + 2)];
}

/** The staff session answers that the shell's lock overlay or the login redirect handles. */
const AUTH_CODES = new Set(["UNAUTHENTICATED", "SESSION_LOCKED", "SESSION_EXPIRED"]);

/**
 * True for an error the page must not show inline: api.js already fired "pm:auth", the shell
 * shows the PIN overlay (or the login page), and nothing was recorded, so the cashier simply
 * repeats the action after unlocking.
 */
export function isAuthError(e) {
  return Boolean(e && AUTH_CODES.has(e.code));
}

/**
 * Element.append without the "null" text: skips null, undefined and false children (the same
 * rule as pos-ui dom.js h()), so conditional parts can be passed inline.
 */
export function put(el, ...children) {
  for (const c of children) if (c !== null && c !== undefined && c !== false) el.append(c);
  return el;
}

/**
 * The count badge of a staff rail link: the number after one space, so the accessible name
 * ("Kasir, 3 tagihan tunai menunggu") contains the visible "Kasir 3" (WCAG 2.5.3); no badge and
 * no aria-label at zero. The server-rendered badge already has the space (pos-ui); a badge this
 * module adds gets one here, never a second.
 */
export function railBadge(link, area, n, name) {
  let badge = link.querySelector("[data-badge]");
  if (n > 0) {
    if (!badge) {
      badge = h("span", { class: "count-badge", "aria-hidden": "true", "data-badge": area });
      link.append(badge);
    }
    const before = badge.previousSibling;
    if (!before || before.nodeType !== 3 || !/\s$/.test(before.textContent)) badge.before(" ");
    badge.textContent = String(n);
    link.setAttribute("aria-label", name);
  } else {
    if (badge) badge.remove();
    link.removeAttribute("aria-label");
  }
}
