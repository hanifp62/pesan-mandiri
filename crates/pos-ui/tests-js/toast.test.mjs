// node --test crates/pos-ui/tests-js: toast.js timing (02 2.3, 03 2.3), its code spans (BUILD_SPEC
// 0.3) and its landmark (axe "region", 13.4) on a small fake DOM with node's mock timers. A countdown toast ("Urungkan (5)", 03 S4) stops counting while the pointer
// is over it or the focus is inside it, so a keyboard user who reaches the action keeps it
// (WCAG 2.2.1; pos-web-admin UX-06); hover and focus each hold it, and it runs again only when
// both have left. A plain toast keeps the time it had left.
import { test, mock } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const vectors = JSON.parse(readFileSync(new URL("../assets/js/test-vectors.json", import.meta.url), "utf8"));

class FakeNode extends EventTarget {}
class FakeText {
  constructor(data) {
    this.data = data;
  }
  get textContent() {
    return this.data;
  }
  contains(node) {
    return node === this;
  }
}
// Child nodes keep their order (text and elements), so a test can read the toast text as the
// sequence of text runs and `.code-keep` spans that toast.js built.
class FakeElement extends FakeNode {
  constructor(tag) {
    super();
    this.tagName = tag.toUpperCase();
    this.childNodes = [];
    this.attrs = {};
    this.parent = null;
  }
  get children() {
    return this.childNodes.filter((n) => n instanceof FakeElement);
  }
  get childElementCount() {
    return this.children.length;
  }
  setAttribute(name, value) {
    this.attrs[name] = value;
  }
  getAttribute(name) {
    return this.attrs[name] ?? null;
  }
  removeAttribute(name) {
    delete this.attrs[name];
  }
  hasAttribute(name) {
    return name in this.attrs;
  }
  append(...nodes) {
    for (const n of nodes) {
      if (n instanceof FakeNode) {
        n.parent = this;
        this.childNodes.push(n);
      } else {
        this.childNodes.push(new FakeText(String(n)));
      }
    }
  }
  appendChild(node) {
    this.append(node);
    return node;
  }
  get textContent() {
    return this.childNodes.map((c) => c.textContent).join("");
  }
  set textContent(value) {
    this.childNodes = String(value) === "" ? [] : [new FakeText(String(value))];
  }
  remove() {
    if (!this.parent) return;
    this.parent.childNodes = this.parent.childNodes.filter((c) => c !== this);
    this.parent = null;
  }
  contains(node) {
    return node === this || this.childNodes.some((c) => c.contains(node));
  }
}

const toastRegion = new FakeElement("div");
const srStatus = new FakeElement("div");
globalThis.Node = FakeNode;
globalThis.document = {
  createElement: (tag) => new FakeElement(tag),
  getElementById: (id) => ({ "toast-region": toastRegion, "sr-status": srStatus })[id] || null,
  body: new FakeElement("body"),
};

const { toast, dismissToast } = await import("../assets/js/toast.js");

const fire = (el, type, init = {}) => el.dispatchEvent(Object.assign(new Event(type), init));
const shown = () => toastRegion.children.at(-1) || null;
const button = (el) => el.children.find((c) => c.tagName === "BUTTON");

// Each test runs on its own mock clock and ends with no toast and no timer of its own left, so
// a countdown still running at the end of one test cannot reach the next one's clock.
function withClock(run) {
  mock.timers.enable({ apis: ["setTimeout", "setInterval", "Date"] });
  try {
    run();
  } finally {
    dismissToast();
    mock.timers.runAll();
    mock.timers.reset();
    for (const c of [...toastRegion.children]) c.remove();
  }
}

test("a countdown toast stops counting while the focus is inside it (WCAG 2.2.1)", () => {
  withClock(() => {
    toast("Menu diarsipkan.", { action: { label: "Urungkan", countdownS: 5, onClick() {} } });
    const el = shown();
    const btn = button(el);
    assert.equal(btn.textContent, "Urungkan (5)");
    mock.timers.tick(2000);
    assert.equal(btn.textContent, "Urungkan (3)");
    fire(el, "focusin");
    mock.timers.tick(30_000);
    assert.equal(btn.textContent, "Urungkan (3)", "no second passes while focused");
    assert.equal(shown(), el, "still on screen");
    fire(el, "focusout", { relatedTarget: null });
    mock.timers.tick(1000);
    assert.equal(btn.textContent, "Urungkan (2)", "counting again once the focus left");
    mock.timers.tick(2000);
    assert.equal(shown(), null, "dismissed at zero");
  });
});

test("hover and focus each hold a countdown; it runs again only when both have left", () => {
  withClock(() => {
    toast("Meja dinonaktifkan.", { action: { label: "Urungkan", countdownS: 5, onClick() {} } });
    const el = shown();
    const btn = button(el);
    fire(el, "pointerenter");
    fire(el, "focusin");
    fire(el, "pointerleave");
    mock.timers.tick(10_000);
    assert.equal(btn.textContent, "Urungkan (5)", "the focus still holds it after the pointer left");
    // Focus moving inside the toast is not leaving it.
    fire(el, "focusout", { relatedTarget: btn });
    mock.timers.tick(10_000);
    assert.equal(btn.textContent, "Urungkan (5)");
    fire(el, "focusout", { relatedTarget: null });
    mock.timers.tick(1000);
    assert.equal(btn.textContent, "Urungkan (4)");
  });
});

test("a plain toast pauses on hover and keeps the time it had left", () => {
  withClock(() => {
    toast("Disimpan untuk perangkat ini.");
    const el = shown();
    mock.timers.tick(1000);
    fire(el, "pointerenter");
    mock.timers.tick(60_000);
    assert.equal(shown(), el, "held while hovered");
    fire(el, "pointerleave");
    mock.timers.tick(2999);
    assert.equal(shown(), el, "3 s of the 4 s were left");
    mock.timers.tick(1);
    assert.equal(shown(), null);
  });
});

test("a leave without an enter does not restart the timer", () => {
  withClock(() => {
    toast("Disimpan untuk perangkat ini.");
    const el = shown();
    mock.timers.tick(3000);
    fire(el, "pointerleave");
    fire(el, "focusout", { relatedTarget: null });
    mock.timers.tick(1000);
    assert.equal(shown(), null, "dismissed on time");
  });
});

// The toast text as toast.js built it: plain runs as strings, `.code-keep` spans as ["code", text].
const runs = (el) =>
  el.children[0].childNodes
    .filter((n) => n.textContent !== "")
    .map((n) => (n instanceof FakeElement ? [n.getAttribute("class"), n.textContent] : n.textContent));

test("queue and bill codes sit in nowrap spans; the announcement stays the plain sentence", () => {
  withClock(() => {
    const message = "Tagihan TSA-WVY ditutup. Pesanan A-023 dan Q-1024 dipanggil.";
    toast(message);
    assert.deepEqual(runs(shown()), [
      "Tagihan ",
      ["code-keep", "TSA-WVY"],
      " ditutup. Pesanan ",
      ["code-keep", "A-023"],
      " dan ",
      ["code-keep", "Q-1024"],
      " dipanggil.",
    ]);
    assert.equal(shown().textContent, message, "the text reads exactly as given");
    mock.timers.tick(60);
    assert.equal(srStatus.textContent, message, "#sr-status gets the plain string");
  });
});

test("the code spans follow the shared code_keep vectors (format::code_keep is the Rust twin)", () => {
  withClock(() => {
    for (const [text, expected] of vectors.code_keep) {
      toast(text);
      const want = expected.map((run) => (Array.isArray(run) ? ["code-keep", run[0]] : run));
      assert.deepEqual(runs(shown()), want, JSON.stringify(text));
      assert.equal(shown().textContent, text, "nothing added or lost");
    }
  });
});

test("the region is a named landmark only while it holds a toast, never a live region", () => {
  withClock(() => {
    toastRegion.setAttribute("data-label", "Pemberitahuan");
    try {
      assert.equal(toastRegion.hasAttribute("role"), false, "no empty landmark before a toast");
      const first = toast("Disimpan untuk perangkat ini.");
      assert.equal(toastRegion.getAttribute("role"), "region");
      assert.equal(toastRegion.getAttribute("aria-label"), "Pemberitahuan");
      assert.equal(toastRegion.hasAttribute("aria-live"), false, "speech stays with #sr-status");
      toast("Meja dinonaktifkan.", { action: { label: "Urungkan", countdownS: 5, onClick() {} } });
      assert.equal(toastRegion.getAttribute("role"), "region", "a replacing toast keeps it");
      first.dismiss();
      assert.equal(toastRegion.getAttribute("role"), "region", "a stale handle cannot clear it");
      mock.timers.tick(5000);
      assert.equal(shown(), null, "the countdown ended");
      assert.equal(toastRegion.hasAttribute("role"), false, "empty again: no role");
      assert.equal(toastRegion.hasAttribute("aria-label"), false, "empty again: no name");
      toast("Disimpan untuk perangkat ini.");
      dismissToast();
      assert.deepEqual(toastRegion.attrs, { "data-label": "Pemberitahuan" });
    } finally {
      toastRegion.removeAttribute("data-label");
    }
    toast("Tanpa label dari server.");
    assert.equal(toastRegion.hasAttribute("role"), false, "no name, no landmark");
  });
});
