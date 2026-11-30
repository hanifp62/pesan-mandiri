// A message banner built from text only (06 SEC-53; DESIGN 7.8): the first sentence of a
// catalogue message is the title, the rest the body, plus optional actions [label, onClick,
// primary = true]. Danger banners are alerts; the others rely on their container's live region.
// Returns the text, so an empty message leaves the box empty and returns "".

import { clear, h } from "../../ui/js/dom.js";

export function banner(box, text, actions = [], kind = "danger") {
  const s = String(text || "");
  const i = s.indexOf(". ") + 1 || s.length;
  const buttons = actions.map(([label, fn, primary]) => {
    const b = h("button", { class: primary === false ? "btn" : "btn btn-primary", type: "button" }, label);
    b.addEventListener("click", fn);
    return b;
  });
  clear(box).append(...(s ? [h("div", { class: `banner banner-plain banner-${kind}`, role: kind === "danger" ? "alert" : null },
    h("p", { class: "banner-title" }, s.slice(0, i)),
    i < s.length ? h("div", { class: "banner-body" }, h("p", {}, s.slice(i + 1))) : null,
    buttons.length ? h("div", { class: "banner-action btn-row" }, buttons) : null)] : []));
  return s;
}
