// JSON requests to same-origin /api routes (05 3.19, 7.1; 06 SEC-13, SEC-45).
// - timeout (default 10 s) through AbortController;
// - Idempotency-Key: a UUID v4 per user intent, reused on every retry of that intent, so a
//   retry after a timeout never creates a second order or a second cash confirmation (02 4.7);
// - X-CSRF-Token from <meta name="csrf-token"> on unsafe methods (staff pages);
// - X-PM-Background: 1 when { background: true }: timers, reconnects, visibility refetches and
//   polls, which must not refresh the staff idle timer (BUILD_SPEC 4.7, D-58);
// - errors mapped to Indonesian copy: the server's own message when it sent the error body,
//   otherwise a sentence that says what happened, the money or order status and the next step.
// The result never throws for HTTP or network failures: { ok, status, data, error, replayed }.

const SAFE_METHODS = new Set(["GET", "HEAD", "OPTIONS"]);
// The session codes of 5.8 (a revoked session answers UNAUTHENTICATED); LOGIN_FAILED and
// PIN_INVALID stay inline errors of their own form.
const AUTH_CODES = new Set(["UNAUTHENTICATED", "SESSION_LOCKED", "SESSION_EXPIRED"]);

/** Copy for failures without a server body: writes are uncertain, reads change nothing. */
export const ERROR_COPY = Object.freeze({
  NETWORK_ERROR: "Koneksi ke server terputus. Status permintaan ini belum pasti. Periksa internet, lalu coba lagi dengan tombol yang sama.",
  NETWORK_ERROR_READ: "Tidak bisa terhubung ke server. Tidak ada data yang berubah. Periksa internet, lalu coba lagi.",
  TIMEOUT: "Server belum menjawab. Status permintaan belum pasti. Coba lagi dengan tombol yang sama; permintaan tidak akan tercatat dua kali.",
  RATE_LIMITED: "Terlalu banyak percobaan dalam waktu singkat. Tidak ada perubahan. Coba lagi sebentar lagi.",
  NOT_FOUND: "Data tidak ditemukan. Tidak ada perubahan. Muat ulang halaman untuk melihat data terbaru.",
  SERVICE_BUSY: "Server sedang sibuk. Data belum berubah. Coba lagi beberapa detik lagi.",
  INTERNAL: "Terjadi gangguan di server. Data belum berubah. Coba lagi, atau minta bantuan kasir.",
  CSRF_REJECTED: "Permintaan ditolak demi keamanan. Tidak ada perubahan. Muat ulang halaman lalu coba lagi.",
  UNAUTHENTICATED: "Server tidak mengenali sesi ini. Tidak ada data yang berubah. Masuk lagi untuk lanjut.",
});

const STATUS_CODE = { 401: "UNAUTHENTICATED", 403: "CSRF_REJECTED", 404: "NOT_FOUND", 429: "RATE_LIMITED", 503: "SERVICE_BUSY" };

/** True for "/path" (never "//host" or an absolute URL): the API is same-origin only. */
function isSameOriginPath(url) {
  const v = String(url);
  return v.startsWith("/") && !v.startsWith("//") && !v.startsWith("/\\");
}

/** The CSRF token rendered by the staff shell, or null. */
export function csrfToken() {
  const meta = document.querySelector('meta[name="csrf-token"]');
  return meta ? meta.getAttribute("content") : null;
}

/** A new UUID v4 (crypto.randomUUID, or getRandomValues on plain-HTTP LAN addresses). */
export function newKey() {
  if (globalThis.crypto && typeof globalThis.crypto.randomUUID === "function") {
    try {
      return globalThis.crypto.randomUUID();
    } catch (_) {
      // randomUUID needs a secure context; fall through to getRandomValues
    }
  }
  const b = globalThis.crypto.getRandomValues(new Uint8Array(16));
  b[6] = (b[6] & 0x0f) | 0x40;
  b[8] = (b[8] & 0x3f) | 0x80;
  const hex = Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

const memoryKeys = new Map();

/**
 * One Idempotency-Key per intent named "<action>:<target>" (BUILD_SPEC 4.6, D-68; for example
 * "confirm-cash:<order-id>"), kept in sessionStorage key pm_intent_<intent> (8.F) so a reload
 * during a slow request retries with the same key. done(intent) after a 2xx answer.
 */
export const IntentKeys = Object.freeze({
  get(intent) {
    const name = `pm_intent_${intent}`;
    try {
      let key = sessionStorage.getItem(name);
      if (!key) {
        key = newKey();
        sessionStorage.setItem(name, key);
      }
      return key;
    } catch (_) {
      if (!memoryKeys.has(name)) memoryKeys.set(name, newKey());
      return memoryKeys.get(name);
    }
  },
  done(intent) {
    const name = `pm_intent_${intent}`;
    memoryKeys.delete(name);
    try {
      sessionStorage.removeItem(name);
    } catch (_) {
      // storage unavailable: the in-memory copy is already gone
    }
  },
  /** Same as done(): forget the key when the intent's input changed. */
  clear(intent) {
    IntentKeys.done(intent);
  },
});

function retryAfter(headers) {
  const v = Number(headers.get("Retry-After"));
  return Number.isFinite(v) && v > 0 ? v : null;
}

function mapError(status, data, headers) {
  const e = data && typeof data === "object" ? data.error : null;
  if (e && typeof e.code === "string" && typeof e.message === "string") {
    return {
      code: e.code,
      message: e.message,
      retryable: Boolean(e.retryable),
      details: e.details ?? null,
      fields: Array.isArray(e.fields) ? e.fields : [],
      retryAfterS: retryAfter(headers),
    };
  }
  const code = STATUS_CODE[status] || "INTERNAL";
  return {
    code,
    message: ERROR_COPY[code] || ERROR_COPY.INTERNAL,
    retryable: status >= 500 || status === 429,
    details: null,
    fields: [],
    retryAfterS: retryAfter(headers),
  };
}

/**
 * request("POST", "/api/orders", { body, idempotencyKey: IntentKeys.get("pay:" + hash) })
 * resolves to { ok, status, data, error, replayed }. A 401 with a session code also fires a
 * "pm:auth" event on document: the staff shell opens its PIN overlay for SESSION_LOCKED (the page
 * is kept) and its session-ended dialog for SESSION_EXPIRED and UNAUTHENTICATED.
 */
export async function request(method, url, { body, idempotencyKey, timeoutMs = 10000, background = false, signal } = {}) {
  if (!isSameOriginPath(url)) throw new TypeError("api.js: only same-origin paths are allowed");
  const verb = String(method).toUpperCase();
  const headers = { Accept: "application/json" };
  if (body !== undefined) headers["Content-Type"] = "application/json";
  if (idempotencyKey) headers["Idempotency-Key"] = idempotencyKey;
  if (background === true) headers["X-PM-Background"] = "1";
  if (!SAFE_METHODS.has(verb)) {
    const token = csrfToken();
    if (token) headers["X-CSRF-Token"] = token;
  }
  const controller = new AbortController();
  let timedOut = false;
  const timer = setTimeout(() => {
    timedOut = true;
    controller.abort();
  }, timeoutMs);
  if (signal) {
    if (signal.aborted) controller.abort();
    else signal.addEventListener("abort", () => controller.abort(), { once: true });
  }
  let res;
  let data = null;
  try {
    res = await fetch(url, {
      method: verb,
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
      credentials: "same-origin",
      cache: "no-store",
      signal: controller.signal,
    });
    const type = res.headers.get("Content-Type") || "";
    if (res.status !== 204 && type.includes("application/json")) {
      try {
        data = await res.json();
      } catch (err) {
        if (timedOut) throw err;
        data = null;
      }
    }
  } catch (_) {
    const code = timedOut ? "TIMEOUT" : "NETWORK_ERROR";
    const text = code === "NETWORK_ERROR" && SAFE_METHODS.has(verb) ? "NETWORK_ERROR_READ" : code;
    return {
      ok: false,
      status: 0,
      data: null,
      replayed: false,
      error: { code, message: ERROR_COPY[text], retryable: true, details: null, fields: [], retryAfterS: null },
    };
  } finally {
    clearTimeout(timer);
  }
  const replayed = res.headers.get("Idempotency-Replayed") === "true";
  if (res.ok) return { ok: true, status: res.status, data, error: null, replayed };
  const error = mapError(res.status, data, res.headers);
  if (AUTH_CODES.has(error.code)) {
    document.dispatchEvent(new CustomEvent("pm:auth", { detail: error }));
  }
  return { ok: false, status: res.status, data, error, replayed };
}

/** GET shorthand. */
export function getJson(url, options = {}) {
  return request("GET", url, options);
}

/** POST shorthand. */
export function postJson(url, body, options = {}) {
  return request("POST", url, { ...options, body });
}
