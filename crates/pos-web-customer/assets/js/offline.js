// The offline page (02 4.4 with the BUILD_SPEC 10.0 correction): served by the service worker
// for a failed navigation, so the address bar still holds the page that was asked for and
// "Muat Ulang Halaman" simply reloads it. Lists at most three local history entries (outlet,
// total, time: nothing else is stored, 9.5) with the note that statuses need the internet.

import * as store from "../../ui/js/store.js";
import { rupiah } from "../../ui/js/format.js";
import { cloneTemplate, qs } from "../../ui/js/dom.js";
import { HISTORY_KEY, clean } from "./history-store.js";
import { island } from "./text.js";
import { when } from "./when.js";

const T = island("pm-offline").copy || {};
const section = qs("[data-offline-list]");
const entries = clean(store.get(HISTORY_KEY) || [], Date.now()).slice(0, 3);

if (section && entries.length) {
  const ul = qs("ul", section);
  for (const e of entries) {
    const li = cloneTemplate("tpl-offline-entry");
    qs("[data-outlet]", li).textContent = e.n;
    qs("[data-total]", li).textContent = rupiah(e.total);
    qs("[data-time]", li).textContent = when(e.at, Date.now(), T);
    ul.append(li);
  }
  section.hidden = false;
}

document.addEventListener("click", (ev) => {
  if (ev.target.closest("[data-action=reload]")) location.reload();
});
