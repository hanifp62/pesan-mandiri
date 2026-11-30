// The digital receipt /r/{token} (02 C9): "Simpan sebagai PDF" opens the print dialog (the print
// style sheet hides the actions), "Bagikan" uses the system share sheet and otherwise copies the
// link, confirmed in the status line next to the buttons (the C9 page loads no toast module, ui
// contract 13). The receipt itself is server-rendered without nickname or notes (06 SEC-83).

import { qs } from "../../ui/js/dom.js";
import { island } from "./text.js";

const T = island("pm-receipt").copy || {};
const status = qs("[data-share-status]");

function say(text) {
  if (status) status.textContent = text;
}

async function share() {
  const url = location.href;
  say("");
  if (navigator.share) {
    try {
      await navigator.share({ title: document.title, url });
      return;
    } catch (e) {
      if (e && e.name === "AbortError") return;
    }
  }
  try {
    await navigator.clipboard.writeText(url);
    say(T.copied);
  } catch (_) {
    say(T.copy_failed);
  }
}

document.addEventListener("click", (ev) => {
  const btn = ev.target.closest("[data-action]");
  if (!btn) return;
  if (btn.dataset.action === "print") window.print();
  if (btn.dataset.action === "share") share();
});
