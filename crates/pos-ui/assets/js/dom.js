// Safe DOM building (06 SEC-53): text children only, allowlisted attributes, never an inline
// event handler, never a style attribute, and none of the HTML-string sinks the CI grep bans.
// Works under the strict CSP with Trusted Types enforced (05 8.4).

const SVG_NS = "http://www.w3.org/2000/svg";
const BLOCKED_TAGS = new Set(["script", "style", "iframe", "object", "embed", "link", "meta", "base", "frame", "frameset"]);
const ATTRS = new Set([
  "id", "class", "href", "src", "srcset", "sizes", "alt", "title", "role", "type", "name", "value",
  "for", "rel", "tabindex", "hidden", "disabled", "checked", "selected", "readonly", "required",
  "placeholder", "inputmode", "autocomplete", "enterkeyhint", "maxlength", "minlength", "min", "max",
  "step", "pattern", "width", "height", "loading", "decoding", "datetime", "lang", "dir", "colspan",
  "rowspan", "scope", "headers", "download", "form", "method", "action", "novalidate", "accept",
  "open", "translate", "spellcheck", "rows", "cols", "label", "start", "reversed", "draggable",
]);
const SVG_ATTRS = new Set([
  "viewBox", "width", "height", "x", "y", "x1", "x2", "y1", "y2", "cx", "cy", "r", "rx", "ry", "d",
  "points", "fill", "stroke", "stroke-width", "stroke-dasharray", "stroke-linecap", "stroke-linejoin",
  "opacity", "fill-opacity", "transform", "text-anchor", "dominant-baseline", "font-size",
  "font-weight", "class", "id", "role", "focusable", "shape-rendering", "vector-effect",
  "preserveAspectRatio", "xmlns",
]);
const URL_ATTRS = new Set(["href", "src", "action"]);

/** True for a same-origin relative URL: "/path", "?q", "#frag" (never "//host" or "/\host"). */
export function isSafeUrl(value) {
  const v = String(value);
  if (v.startsWith("#") || v.startsWith("?")) return true;
  return v.startsWith("/") && !v.startsWith("//") && !v.startsWith("/\\");
}

function setAttr(el, name, value, svg) {
  if (value === null || value === undefined || value === false) return;
  const lower = name.toLowerCase();
  if (lower.startsWith("on") || lower === "style") {
    throw new TypeError(`dom.js: attribute ${name} is not allowed`);
  }
  const ok = lower.startsWith("aria-") || lower.startsWith("data-") || (svg ? SVG_ATTRS.has(name) : ATTRS.has(lower));
  if (!ok) throw new TypeError(`dom.js: attribute ${name} is not allowlisted`);
  if (URL_ATTRS.has(lower) && !isSafeUrl(value)) {
    throw new TypeError(`dom.js: ${name} must be a same-origin path`);
  }
  el.setAttribute(name, value === true ? "" : String(value));
}

function appendChildren(el, children) {
  for (const child of children.flat(Infinity)) {
    if (child === null || child === undefined || child === false) continue;
    el.append(child instanceof Node ? child : String(child));
  }
}

/**
 * Creates an element: h("p", { class: "chip" }, "Lunas"). Children are Nodes or text (strings
 * become text nodes, never markup). Throws on blocked tags and unknown or unsafe attributes.
 */
export function h(tag, attrs = {}, ...children) {
  const name = String(tag).toLowerCase();
  if (BLOCKED_TAGS.has(name)) throw new TypeError(`dom.js: <${name}> is not allowed`);
  const el = document.createElement(name);
  for (const [k, v] of Object.entries(attrs || {})) setAttr(el, k, v, false);
  appendChildren(el, children);
  return el;
}

/** Creates an SVG element (charts, icons built from server data). */
export function svg(tag, attrs = {}, ...children) {
  const name = String(tag);
  if (BLOCKED_TAGS.has(name.toLowerCase()) || name.toLowerCase() === "foreignobject") {
    throw new TypeError(`dom.js: <${name}> is not allowed`);
  }
  const el = document.createElementNS(SVG_NS, name);
  for (const [k, v] of Object.entries(attrs || {})) setAttr(el, k, v, true);
  appendChildren(el, children);
  return el;
}

/** Removes every child of el. */
export function clear(el) {
  if (el) el.replaceChildren();
  return el;
}

/** Sets text content (never markup). */
export function setText(el, text) {
  if (el) el.textContent = text === null || text === undefined ? "" : String(text);
  return el;
}

/** Clones a <template id=...>: the single element child, or the fragment when several. */
export function cloneTemplate(id) {
  const tpl = document.getElementById(id);
  if (!(tpl instanceof HTMLTemplateElement)) throw new TypeError(`dom.js: no <template id="${id}">`);
  const frag = tpl.content.cloneNode(true);
  return frag.childElementCount === 1 ? frag.firstElementChild : frag;
}

/** querySelector shorthand. */
export function qs(selector, root = document) {
  return root.querySelector(selector);
}

/** querySelectorAll as an array. */
export function qsa(selector, root = document) {
  return Array.from(root.querySelectorAll(selector));
}

let announceTimer = 0;

/**
 * Announces a full sentence through the page's live regions (#sr-status polite, #sr-alert
 * assertive; 02 2.5). Clearing first makes a repeated identical message announce again.
 */
export function announce(text, { assertive = false } = {}) {
  const region = document.getElementById(assertive ? "sr-alert" : "sr-status");
  if (!region) return;
  region.textContent = "";
  clearTimeout(announceTimer);
  announceTimer = setTimeout(() => {
    region.textContent = String(text);
  }, 60);
}

/** Moves focus to el (adding tabindex=-1 when needed) without scrolling it under sticky chrome. */
export function focusElement(el) {
  if (!el) return;
  if (!el.hasAttribute("tabindex") && !/^(A|BUTTON|INPUT|SELECT|TEXTAREA)$/.test(el.tagName)) {
    el.setAttribute("tabindex", "-1");
  }
  el.focus({ preventScroll: false });
}
