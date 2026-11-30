// Scanner-first bill input (BUILD_SPEC 10.2 S2, 06 SEC-32; 03 S2.6). Pure helpers without DOM
// access, so node --test checks them: the keystroke burst guard (a keyboard-wedge scanner types
// faster than a person; activation of the cash confirmation is ignored for 700 ms after such a
// burst, so a scan's trailing Enter can never confirm a payment), the payload and typed-code
// rules (the PM- marker of D-12, URLs of table, receipt and order QR codes), the look-alike
// rejection while a person types, and the 150 ms settle rule for the lookup without Enter.

/** Keys closer together than this belong to one scanner burst. */
export const BURST_GAP_MS = 30;
/** A burst needs at least this many keys under BURST_GAP_MS apart (two intervals). */
export const BURST_MIN_KEYS = 3;
/** Activation of the cash confirmation is ignored this long after the last burst key. */
export const ACTIVATION_GUARD_MS = 700;
/** A complete code opens the bill after this pause without Enter. */
export const SETTLE_MS = 150;
/** The bill code alphabet (3.5): no 0, 1, I, L, O. */
export const BILL_ALPHABET = "23456789ABCDEFGHJKMNPQRSTUVWXYZ";

const LOOKALIKE = /^[01ILO]$/i;

/**
 * createBurstGuard() -> { key(t), inBurst(), activationBlocked(t), reset() }.
 * key(t) records one keystroke at time t (ms, any monotonic clock) and returns true when it is
 * part of a burst; activationBlocked(t) is true for ACTIVATION_GUARD_MS after the last burst key.
 */
export function createBurstGuard({ gapMs = BURST_GAP_MS, minKeys = BURST_MIN_KEYS, guardMs = ACTIVATION_GUARD_MS } = {}) {
  let last = -Infinity;
  let run = 0;
  let burstEnd = -Infinity;
  return {
    key(t) {
      run = t - last < gapMs ? run + 1 : 1;
      last = t;
      if (run >= minKeys) burstEnd = t;
      return run >= minKeys;
    },
    inBurst() {
      return run >= minKeys;
    },
    activationBlocked(t) {
      return t - burstEnd < guardMs;
    },
    reset() {
      last = -Infinity;
      run = 0;
      burstEnd = -Infinity;
    },
  };
}

/** True for a character a person may mistype for a code character (0, O, 1, I, L). */
export function isLookalike(ch) {
  return typeof ch === "string" && LOOKALIKE.test(ch);
}

/**
 * True while the raw field text is a scanned payload rather than a typed code: the bill QR
 * marker "PM-" (a typed code never has a hyphen right after two letters) or a URL of a table,
 * receipt or order QR. In payload mode no character is rejected and the lookup waits for Enter,
 * the full PM-XXX-XXX pattern or the settle pause.
 */
export function payloadMode(raw) {
  const v = String(raw || "").trim();
  return /^pm-/i.test(v) || /[:/?#]/.test(v);
}

/** The 6-character code of a complete typed code ("k7p 4q2", "K7P-4Q2"), else null. */
export function typedCode(raw) {
  const compact = String(raw || "").trim().toUpperCase().replace(/[\s-]+/g, "");
  if (compact.length !== 6) return null;
  for (const ch of compact) if (!BILL_ALPHABET.includes(ch)) return null;
  return compact;
}

/** The code inside a complete bill QR payload "PM-K7P-4Q2", else null. */
export function payloadCode(raw) {
  const m = /^PM-([0-9A-Z]{3})-([0-9A-Z]{3})$/.exec(String(raw || "").trim().toUpperCase());
  return m ? `${m[1]}${m[2]}` : null;
}

/** Letters and digits typed so far (for the "Baru terisi {n}" hint). */
export function typedLength(raw) {
  return String(raw || "").replace(/[^0-9A-Za-z]/g, "").length;
}

/**
 * What the field holds right now: "empty", "payload" (scanned text, look up as it is),
 * "code" (a complete typed code) or "partial" (keep typing).
 */
export function inputState(raw) {
  const v = String(raw || "").trim();
  if (!v) return "empty";
  if (payloadMode(v)) return "payload";
  return typedCode(v) ? "code" : "partial";
}

/**
 * True when the field should open the bill without Enter once SETTLE_MS pass without a key: a
 * complete typed code, a complete PM- payload, or any payload that arrived as a burst (a URL
 * from a scanner has no fixed length).
 */
export function readyToLookUp(raw, { burst = false } = {}) {
  const st = inputState(raw);
  if (st === "code") return true;
  if (st !== "payload") return false;
  return payloadCode(raw) !== null || burst;
}

/** "K7P4Q2" -> "K7P-4Q2". */
export function displayCode(code) {
  const c = String(code || "");
  return c.length === 6 ? `${c.slice(0, 3)}-${c.slice(3)}` : c;
}
