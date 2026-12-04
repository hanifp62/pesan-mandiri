// node --test crates/pos-ui/tests-js: staff-shell.js session handling (BUILD_SPEC 4.7, 5.8, 6.4,
// 10.2 S1) on a small fake DOM. Each pm:auth code (api.js) and each session.ended reason (sse.js)
// opens the right dialog with the right text: the lock for SESSION_LOCKED and "locked"; the
// session-ended dialog with the 12-hour text only for SESSION_EXPIRED and "expired", the revoked
// text for "revoked" and the UNAUTHENTICATED text otherwise. The texts are read from the
// dialog's data-text-* attributes, which pos_ui::layout renders from pos-core (the Rust test
// `session_dialogs_render_the_pos_core_texts` ties those attributes to the 5.8 catalogue).
// Round 2: a paused stream keeps the connection chip, Escape closes the kitchen tickets'
// "Lainnya" menus, and the phone header sticks at minus its measured context row.
import { test } from "node:test";
import assert from "node:assert/strict";

class FakeElement extends EventTarget {
  constructor(tag, attrs = {}, children = {}) {
    super();
    this.tagName = tag.toUpperCase();
    this.attrs = new Map(Object.entries(attrs));
    this.children = children;
    this.textContent = "";
    this.hidden = false;
    this.dataset = {};
    this.classList = { add() {}, remove() {}, toggle() {}, contains: () => false };
    this.style = { props: {}, setProperty(name, value) { this.props[name] = value; } };
    this.offsetHeight = 0;
  }
  contains(node) {
    return node === this || Object.values(this.children).some((c) => c && c.contains && c.contains(node));
  }
  getAttribute(name) {
    return this.attrs.has(name) ? this.attrs.get(name) : null;
  }
  setAttribute(name, value) {
    this.attrs.set(name, String(value));
  }
  removeAttribute(name) {
    this.attrs.delete(name);
  }
  hasAttribute(name) {
    return this.attrs.has(name);
  }
  querySelector(selector) {
    return this.children[selector] || null;
  }
  querySelectorAll() {
    return [];
  }
  focus() {}
}

class FakeDialog extends FakeElement {
  constructor(id, children) {
    super("dialog", { id, "data-locked": "" }, children);
    this.open = false;
    this.isConnected = true;
  }
  showModal() {
    this.open = true;
  }
  close() {
    this.open = false;
  }
}

globalThis.Element = FakeElement;
globalThis.HTMLDialogElement = FakeDialog;
globalThis.HTMLInputElement = class extends FakeElement {};
globalThis.HTMLTextAreaElement = class extends FakeElement {};

const TEXT = {
  expired: "[teks SESSION_EXPIRED]",
  revoked: "[teks sesi dikeluarkan]",
  unauthenticated: "[teks UNAUTHENTICATED]",
};
const endedText = new FakeElement("p", {
  "data-session-ended-text": "",
  "data-text-expired": TEXT.expired,
  "data-text-revoked": TEXT.revoked,
  "data-text-unauthenticated": TEXT.unauthenticated,
});
const loginLink = new FakeElement("a", { href: "/staff/login" });
const lock = new FakeDialog("pm-lock", { input: new FakeElement("input") });
const ended = new FakeDialog("pm-session-ended", {
  "[data-session-ended-text]": endedText,
  "[data-login-again]": loginLink,
});
const status = new FakeElement("div");
const chip = new FakeElement("span", {}, {
  "[data-conn-text]": new FakeElement("span"),
  '[data-conn-icon="on"]': new FakeElement("svg"),
  '[data-conn-icon="off"]': new FakeElement("svg"),
});
const byId = { "pm-lock": lock, "pm-session-ended": ended, "sr-status": status };
// The phone header (DESIGN 4.1): a 32 px context row above the 56 px title row.
const contextRow = new FakeElement("div");
contextRow.offsetHeight = 32;
const header = new FakeElement("header", {}, { ".ss-context": contextRow });
header.offsetHeight = 88;
const observers = [];
globalThis.ResizeObserver = class {
  constructor(callback) {
    observers.push(callback);
  }
  observe() {}
};
// ops.css below 640 px: sticky at minus the measured context height.
globalThis.getComputedStyle = (el) => ({
  position: "sticky",
  top: el === header ? `-${el.style.props["--ss-ctx-h"] || "0px"}` : "0px",
});
// The kitchen board's "Lainnya" menus (10.2 S4) exist only while their tickets do.
let openMenus = [];
const themeToggle = new FakeElement("input");
themeToggle.checked = false;
const writtenCookies = [];

const doc = new EventTarget();
doc.body = new FakeElement("body");
doc.documentElement = new FakeElement("html");
Object.defineProperty(doc, "cookie", {
  get() {
    return writtenCookies.join("; ");
  },
  set(v) {
    writtenCookies.push(String(v));
  },
});
const selectors = { "[data-conn-chip]": chip, ".ss-header": header };
doc.querySelector = (selector) => selectors[selector] || null;
doc.querySelectorAll = (selector) => {
  if (selector.includes("details.ticket-more")) return openMenus;
  if (selector === "[data-theme-toggle]") return [themeToggle];
  return [];
};
doc.getElementById = (id) => byId[id] || null;
doc.contains = () => true;
doc.activeElement = null;
globalThis.document = doc;
globalThis.window = new EventTarget();
globalThis.location = { pathname: "/staff/kasir", protocol: "http:" };

await import("../assets/js/staff-shell.js");

const settle = (ms = 90) => new Promise((r) => setTimeout(r, ms));
function reset() {
  lock.open = false;
  ended.open = false;
  endedText.textContent = "";
}
const auth = (code, message = "pesan dari server") =>
  doc.dispatchEvent(new CustomEvent("pm:auth", { detail: { code, message } }));
const sessionEnded = (reason) => doc.dispatchEvent(new CustomEvent("pm:session-ended", { detail: { reason } }));

test("each pm:auth code opens its dialog with its text", () => {
  reset();
  auth("SESSION_LOCKED");
  assert.equal(lock.open, true, "SESSION_LOCKED opens the PIN overlay");
  assert.equal(ended.open, false);

  auth("SESSION_EXPIRED");
  assert.equal(lock.open, false, "the lock gives way to the ended session");
  assert.equal(ended.open, true);
  assert.equal(endedText.textContent, TEXT.expired, "SESSION_EXPIRED: the 12-hour text (C-19)");
  assert.equal(loginLink.getAttribute("href"), "/staff/login?next=/staff/kasir");

  for (const code of ["UNAUTHENTICATED", "SESSION_REVOKED", undefined]) {
    reset();
    auth(code);
    assert.equal(ended.open, true, String(code));
    assert.equal(endedText.textContent, TEXT.unauthenticated, `${code}: never the 12-hour text`);
  }
});

test("each session.ended reason opens its dialog with its text", () => {
  reset();
  sessionEnded("locked");
  assert.equal(lock.open, true, "locked: the PIN overlay");
  assert.equal(ended.open, false);
  for (const [reason, text] of [["revoked", TEXT.revoked], ["expired", TEXT.expired], ["other", TEXT.unauthenticated]]) {
    reset();
    sessionEnded(reason);
    assert.equal(ended.open, true, reason);
    assert.equal(lock.open, false, reason);
    assert.equal(endedText.textContent, text, reason);
  }
});

test("an ended session is never offered the PIN overlay", () => {
  reset();
  auth("UNAUTHENTICATED");
  auth("SESSION_LOCKED");
  sessionEnded("locked");
  assert.equal(ended.open, true);
  assert.equal(lock.open, false, "no unlock for a session that is gone");
});

test("without a rendered text the server's own message is shown", () => {
  reset();
  endedText.removeAttribute("data-text-unauthenticated");
  try {
    auth("UNAUTHENTICATED", "Sesi tidak ditemukan.");
    assert.equal(endedText.textContent, "Sesi tidak ditemukan.");
  } finally {
    endedText.setAttribute("data-text-unauthenticated", TEXT.unauthenticated);
  }
});

test("only a polling stream is announced as reconnecting", async () => {
  const connection = (state) => doc.dispatchEvent(new CustomEvent("pm:connection", { detail: { state } }));
  for (const state of ["closed", "paused"]) {
    status.textContent = "";
    connection(state);
    await settle();
    assert.equal(status.textContent, "", `${state}: nothing is reconnecting, nothing is announced`);
  }
  connection("polling");
  await settle();
  assert.equal(status.textContent, "Koneksi terputus. Menyambungkan ulang otomatis.");
  connection("live");
  await settle();
  assert.equal(status.textContent, "Terhubung", "the way back is announced once");
});

test("a paused stream keeps the last chip: a locked screen is no lost connection (UX-15)", async () => {
  const connection = (state) => doc.dispatchEvent(new CustomEvent("pm:connection", { detail: { state } }));
  const text = chip.querySelector("[data-conn-text]");
  const on = chip.querySelector('[data-conn-icon="on"]');
  connection("live");
  assert.equal(text.textContent, "Terhubung");
  status.textContent = "";
  connection("paused");
  assert.equal(text.textContent, "Terhubung", "not the red Terputus next to the PIN prompt");
  assert.equal(on.hidden, false, "the connected icon stays");
  assert.equal(chip.dataset.state, "paused", "the state is still recorded");
  await settle();
  assert.equal(status.textContent, "", "nothing is announced");
  connection("connecting");
  assert.equal(text.textContent, "Menyambung…", "sse.js reconnects after pm:unlocked");
  connection("live");
  assert.equal(text.textContent, "Terhubung");
});

test("Escape closes an open ticket menu and focuses its summary (10.2 S4)", () => {
  const summary = new FakeElement("summary");
  const item = new FakeElement("button");
  let focused = null;
  summary.focus = () => {
    focused = summary;
  };
  const menu = new FakeElement("details", {}, { summary, button: item });
  menu.open = true;
  const other = new FakeElement("details", {}, { summary: new FakeElement("summary") });
  other.open = true;
  openMenus = [menu, other];
  doc.activeElement = item;
  try {
    const esc = new Event("keydown");
    Object.defineProperty(esc, "key", { value: "Escape" });
    doc.dispatchEvent(esc);
    assert.equal(menu.open, false);
    assert.equal(other.open, false, "every open menu closes");
    assert.equal(focused, summary, "focus returns to the menu that held it, not the last one");
    // A click outside an open menu closes it; a click inside keeps it.
    menu.open = true;
    const inside = new Event("click");
    Object.defineProperty(inside, "target", { value: item });
    item.closest = () => null;
    doc.dispatchEvent(inside);
    assert.equal(menu.open, true);
    const outsideTarget = new FakeElement("main");
    outsideTarget.closest = () => null;
    const outside = new Event("click");
    Object.defineProperty(outside, "target", { value: outsideTarget });
    doc.dispatchEvent(outside);
    assert.equal(menu.open, false);
  } finally {
    openMenus = [];
    doc.activeElement = null;
  }
});

test("the phone header sticks at minus its context row; the stuck height feeds the scroll padding", () => {
  // DESIGN 4.1 (UX-10, UX-14) and WCAG 2.4.11: measured once at load and on every resize.
  assert.equal(header.style.props["--ss-ctx-h"], "32px");
  assert.equal(doc.documentElement.style.props["--ss-stuck-h"], "56px", "88 px header, 32 px scroll away");
  assert.equal(observers.length, 1, "one ResizeObserver on the header");
  // The QR chip appears and the context row wraps to two lines.
  contextRow.offsetHeight = 64;
  header.offsetHeight = 120;
  observers[0]();
  assert.equal(header.style.props["--ss-ctx-h"], "64px");
  assert.equal(doc.documentElement.style.props["--ss-stuck-h"], "56px", "still one 56 px row stays");
});

test("theme toggle syncs only the three 8.F per-area theme cookies", () => {
  writtenCookies.length = 0;
  themeToggle.checked = true;
  themeToggle.dispatchEvent(new Event("change"));
  assert.equal(doc.documentElement.getAttribute("data-theme"), "dark");
  const names = writtenCookies.map((line) => line.split("=")[0]);
  assert.deepEqual(names, ["pm_theme_kasir", "pm_theme_antrean", "pm_theme_admin"]);
  for (const line of writtenCookies) {
    assert.ok(line.includes("=dark; Path=/; Max-Age=31536000; SameSite=Lax"), line);
  }
});
