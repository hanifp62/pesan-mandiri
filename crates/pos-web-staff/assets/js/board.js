// Pure rules of the Antrean Dapur board (BUILD_SPEC 10.2 S4; 03 S4.4, S4.9), shared by
// antrean.js and its node tests: the column a voided ticket stays in, the undo windows that
// survive a reload, and which tickets of a scrolled column sit below its visible part.

const BOARD_COLUMNS = ["queued", "preparing", "ready"];

/**
 * The column a voided ticket stays in (antrean.rs `void_column`): the status the void event left
 * (`last_transition.from`), a collected order in Siap Diambil; without that event the step times.
 */
export function voidColumn(t) {
  const lt = t && t.last_transition;
  const from = lt && lt.to === "voided" ? lt.from : null;
  if (from === "queued" || from === "preparing") return from;
  if (from === "ready" || from === "completed") return "ready";
  if (t && (t.ready_at || t.completed_at)) return "ready";
  if (t && t.preparing_at) return "preparing";
  return "queued";
}

/**
 * The undo windows of this account's own forward steps still open at `now` (03 S4.9
 * `pending_undo`), as antrean.js keeps them: a reload inside the 5 s keeps "Urungkan (n)" on the
 * ticket, so a mistaken tap can still be taken back before the TV call goes out.
 */
export function openUndos(board, staffName, now) {
  const out = new Map();
  if (!board || !staffName) return out;
  for (const key of [...BOARD_COLUMNS, "recently_completed"]) {
    for (const t of board[key] || []) {
      const lt = t.last_transition;
      if (!lt || lt.kind !== "forward" || lt.to !== t.status || lt.by_name !== staffName) continue;
      if (!(Number(lt.undo_until) > now)) continue;
      out.set(t.order_id, { transitionId: lt.transition_id, until: lt.undo_until, code: t.queue_code, from: lt.from });
    }
  }
  return out;
}

/**
 * When a ready ticket was called again ("Panggil Ulang"), or null: the step into Siap Diambil
 * stamps `last_called_at` with `ready_at` (the first call), so only a later stamp, or a call this
 * page saw (`seen`), is a call again (03 S4.5 "Dipanggil ulang {time}").
 */
export function calledAgainAt(t, seen) {
  if (seen) return seen;
  if (t && t.last_called_at && t.ready_at && t.last_called_at > t.ready_at) return t.last_called_at;
  return null;
}

/**
 * Tickets of a scrolled column that start below its visible part: `tops` are the tickets' top
 * offsets inside the list, `viewBottom` the list's scrollTop plus its visible height. A ticket
 * whose top is within 8 px of the edge counts as below. Returns the count and the first index.
 */
export function hiddenBelow(tops, viewBottom) {
  let count = 0;
  let first = -1;
  tops.forEach((top, i) => {
    if (top >= viewBottom - 8) {
      count += 1;
      if (first < 0) first = i;
    }
  });
  return { count, first };
}

/**
 * The overflow pill of a scrolled column (R2-03): `tickets` are `{ top, isVoid }` in list order.
 * Returns how many tickets start below the visible part, how many of them are voided, and the
 * index the pill scrolls to: the first hidden void when there is one (it stops a cook), else
 * the first hidden ticket (-1 when nothing is below).
 */
export function pillState(tickets, viewBottom) {
  const { count, first } = hiddenBelow(tickets.map((t) => t.top), viewBottom);
  const below = (t) => t.top >= viewBottom - 8;
  const voids = tickets.filter((t) => t.isVoid && below(t)).length;
  const firstVoid = tickets.findIndex((t) => t.isVoid && below(t));
  return { count, voids, target: firstVoid >= 0 ? firstVoid : first };
}

/** Queue codes as an Indonesian list: "Q-022", "Q-022 dan Q-025", "Q-022, Q-025, dan Q-031". */
export function joinCodes(codes) {
  if (codes.length < 2) return codes.join("");
  if (codes.length === 2) return `${codes[0]} dan ${codes[1]}`;
  return `${codes.slice(0, -1).join(", ")}, dan ${codes[codes.length - 1]}`;
}
