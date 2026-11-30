// Service worker registration for customer pages only (05 9.3, 06 SEC-61/62). The only
// Trusted Types policy of the product is created here; its createScriptURL accepts exactly
// "/sw.js". Never registers on staff or TV pages, even if loaded there by mistake.

const path = location.pathname;
const customerPage = !/^\/(staff|tv)(\/|$)/.test(path);

if (customerPage) {
  const policy = window.trustedTypes?.createPolicy("pm-sw", {
    createScriptURL: (url) => {
      if (url !== "/sw.js") throw new TypeError("blocked script URL");
      return url;
    },
  });
  if ("serviceWorker" in navigator) {
    navigator.serviceWorker
      .register(policy ? policy.createScriptURL("/sw.js") : "/sw.js", { scope: "/" })
      .catch(() => {
        // No worker on plain-HTTP LAN addresses (not a secure context): the site still works.
      });
  }
  // 02 4.2: no install prompt over the cart bar or payment controls; /riwayat may offer it.
  window.addEventListener("beforeinstallprompt", (ev) => {
    if (!path.startsWith("/riwayat")) ev.preventDefault();
  });
}
