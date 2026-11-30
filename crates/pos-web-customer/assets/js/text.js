// Small text helpers shared by the customer page modules: copy templates ("{n} item") filled
// from values, and the page's JSON data island (BUILD_SPEC 5.1; escaped by pos_ui::layout).
// Pure module (no DOM except island), so node --test can import it.

/** Replaces every {key} of a copy template with vars[key]; unknown keys stay as they are. */
export function fmt(template, vars = {}) {
  return String(template ?? "").replace(/\{([a-z_]+)\}/g, (m, k) => (k in vars ? String(vars[k]) : m));
}

/** The parsed JSON island of the page (<script type="application/json" id=...>), or {}. */
export function island(id) {
  try {
    return JSON.parse(document.getElementById(id).textContent);
  } catch (_) {
    // no island or no valid JSON in it
    return {};
  }
}
