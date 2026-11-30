// node --test crates/pos-web-display/tests/js: the queue TV rules of tv-model.js (BUILD_SPEC 10.3;
// research 04 3.7, 3.10, 3.11, 5.4 to 5.6, 7) and their wiring to the pos-ui announcer (04 5.5
// rules 3 and 4 with the model as the source of the ready column). No npm package, no DOM.
import { test } from "node:test";
import assert from "node:assert/strict";

import * as M from "../../assets/js/tv-model.js";

const entry = (code, at_ms) => ({ code, no: M.numberOf(code), mode: code.startsWith("A") ? "dine_in" : "takeaway", at_ms });
const speech = (code) => ({
  lang: "id-ID",
  spoken_code: `sp ${code}`,
  primary: `Nomor antrean sp ${code}, pesanan siap diambil.`,
  repeat: `Sekali lagi, nomor antrean sp ${code}, pesanan siap diambil.`,
  recall: `Panggilan ulang. Nomor antrean sp ${code}, pesanan siap diambil.`,
});
const tvCall = (code, at_ms, kind = "first") => ({ code, kind, at_ms, speech: speech(code) });
const snap = (over = {}) => ({
  v: 1, seq: 10, boot_id: "b1", server_time_ms: 1_000_000, business_date: "2026-11-27", utc_offset_minutes: 420,
  outlet: { name: "Kantin Demo", logo_url: null, demo: true },
  settings: { voice: true, new_order_chime: true, adaptive_volume: true, ready_ttl_s: 900, theme: "dark", safe_margin_permille: 0, reduce_motion: "auto" },
  preparing: [], ready: [], call: null, ...over,
});
const codes = (items) => items.map((it) => (it.more !== undefined ? `+${it.more}` : it.code));

test("truncate keeps the head, one '+N lainnya' tile and the newest tail (04 3.7, AC-TV-03)", () => {
  const prep = Array.from({ length: 23 }, (_, i) => entry(`A-${String(i + 1).padStart(3, "0")}`, i));
  const shown = codes(M.truncate(prep, M.PREPARING_CAPACITY, M.PREPARING_HEAD));
  assert.deepEqual(shown, ["A-001", "A-002", "A-003", "A-004", "A-005", "A-006", "A-007", "A-008", "+14", "A-023"]);
  const ready = Array.from({ length: 12 }, (_, i) => entry(`Q-${String(i + 1).padStart(3, "0")}`, i));
  const list = codes(M.truncate(ready, M.READY_CAPACITY, M.READY_HEAD));
  assert.deepEqual(list, ["+4", "Q-005", "Q-006", "Q-007", "Q-008", "Q-009", "Q-010", "Q-011", "Q-012"]);
  assert.equal(M.truncate(prep.slice(0, 10), 10, 8).length, 10, "ten fit without a tile");
  const a = codes(M.truncate(prep.slice(0, 11), 10, 8));
  const b = codes(M.truncate(prep.slice(0, 12), 10, 8));
  assert.deepEqual(a.slice(0, 8), b.slice(0, 8), "existing codes keep their place on append");
});

test("the first snapshot sorts FIFO and shows its call; an older call is never promoted (04 3.7)", () => {
  const st = M.emptyState();
  const res = M.applySnapshot(st, snap({
    preparing: [entry("A-009", 30), entry("Q-004", 10), entry("A-003", 10)],
    ready: [entry("Q-002", 50), entry("A-001", 40)],
    call: tvCall("Q-002", 50),
  }), { initial: true });
  assert.deepEqual(st.preparing.map((e) => e.code), ["A-003", "Q-004", "A-009"], "paid_at, then number");
  assert.deepEqual(st.ready.map((e) => e.code), ["A-001", "Q-002"], "ready_at ascending (the API sends newest first)");
  assert.equal(st.live.code, "Q-002");
  assert.deepEqual(res.newlyReady.map((e) => e.code), ["A-001", "Q-002"], "a reload checks every ready number");
  const v = M.view(st);
  assert.equal(v.card.state, "live");
  assert.equal(v.card.mode, "takeaway");
  assert.deepEqual(codes(v.readyList), ["A-001"], "the live number is not repeated in the list");
  assert.equal(v.readyCount, 2, "right count = list + card");
  // the live number is collected: idle_after, and a later refresh with an older call keeps it idle
  M.applyEvent(st, "tv.order_removed", { seq: 11, code: "Q-002" });
  assert.equal(M.view(st).card.state, "idle_after");
  const again = M.applySnapshot(st, snap({ seq: 12, ready: [entry("A-001", 40)], call: tvCall("A-001", 40) }));
  assert.equal(M.view(st).card.state, "idle_after", "no promotion of A-001 (called at 40 < 50)");
  assert.deepEqual(again.newlyReady, [], "nothing new to announce");
  // a newer call found by a snapshot (missed while disconnected) does go live
  const later = M.applySnapshot(st, snap({ seq: 20, ready: [entry("A-001", 40), entry("A-005", 90)], call: tvCall("A-005", 90) }));
  assert.equal(st.live.code, "A-005");
  assert.deepEqual(later.newlyReady.map((e) => e.code), ["A-005"]);
  // a stale screen keeps the last call without amber (04 3.10)
  assert.equal(M.view(st, "stale").card.state, "stale");
  assert.equal(M.view(st, "offline").card.state, "stale");
});

test("events move numbers between the columns and say what to play (6.4, 04 3.11)", () => {
  const st = M.emptyState();
  M.applySnapshot(st, snap(), { initial: true });
  assert.equal(M.view(st).card.state, "idle_empty");
  assert.deepEqual(M.applyEvent(st, "tv.order_queued", { seq: 2, order: entry("A-001", 100) }), [{ type: "new_order" }]);
  assert.deepEqual(M.applyEvent(st, "tv.order_queued", { seq: 3, order: entry("A-001", 100) }), [], "a repeat is silent");
  M.applyEvent(st, "tv.order_queued", { seq: 4, order: entry("Q-002", 110) });
  const ready = M.applyEvent(st, "tv.order_ready", { seq: 5, order: entry("A-001", 200), call: tvCall("A-001", 200) });
  assert.equal(ready[0].type, "call");
  assert.equal(ready[0].call.speech.primary, "Nomor antrean sp A-001, pesanan siap diambil.");
  assert.deepEqual(st.preparing.map((e) => e.code), ["Q-002"], "left the kitchen column");
  assert.equal(st.live.code, "A-001");
  const second = M.applyEvent(st, "tv.order_ready", { seq: 6, order: entry("Q-002", 210), call: tvCall("Q-002", 210) });
  assert.equal(second[0].previous, "A-001", "the old live number moves into the list");
  assert.deepEqual(codes(M.view(st).readyList), ["A-001"]);
  // a recall brings A-001 back into the card (visual always; audio is decided later)
  const recall = M.applyEvent(st, "tv.order_recalled", { seq: 7, call: tvCall("A-001", 300, "recall") });
  assert.equal(recall[0].call.kind, "recall");
  assert.equal(M.view(st).card.code, "A-001");
  assert.deepEqual(codes(M.view(st).readyList), ["Q-002"]);
  // "Kembalikan" from ready: back to its FIFO place on the left, out of the card
  M.applyEvent(st, "tv.order_queued", { seq: 8, order: entry("A-003", 150) });
  const unready = M.applyEvent(st, "tv.order_unready", { seq: 9, order: entry("A-001", 100) });
  assert.deepEqual(unready, [{ type: "cancel", code: "A-001" }]);
  assert.deepEqual(st.preparing.map((e) => e.code), ["A-001", "A-003"], "paid_at order, not append order");
  assert.equal(M.view(st).card.state, "idle_after", "nothing is promoted");
  assert.deepEqual(M.applyEvent(st, "tv.order_removed", { seq: 10, code: "Q-002" }), [{ type: "cancel", code: "Q-002" }]);
  assert.equal(M.view(st).card.state, "idle_empty");
  // a recall of a number this screen does not list (its TTL passed) keeps it hidden, as the
  // snapshot does (04 3.7, AC-TV-06), and asks for a snapshot in case a ready event was missed
  assert.deepEqual(M.applyEvent(st, "tv.order_recalled", { seq: 11, call: tvCall("A-003", 400, "recall") }), [{ type: "refresh" }]);
  assert.equal(M.view(st).card.state, "idle_empty", "nothing goes live");
  assert.deepEqual(st.ready, [], "nothing is listed");
  assert.deepEqual(st.preparing.map((e) => e.code), ["A-001", "A-003"], "the kitchen column is untouched");
  const settings = M.applyEvent(st, "tv.settings", { seq: 12, outlet: { name: "Kantin Baru", logo_url: "//evil/x.png", demo: false }, settings: { theme: "light", safe_margin_permille: 25, ready_ttl_s: 600 } });
  assert.deepEqual(settings, [{ type: "settings" }]);
  assert.equal(st.outlet.name, "Kantin Baru");
  assert.equal(st.outlet.logo_url, null, "only same-origin logo paths");
  assert.equal(st.settings.theme, "light");
  assert.equal(st.settings.ready_ttl_s, 600);
  assert.equal(st.settings.voice, true, "absent keys keep their defaults");
  assert.deepEqual(M.applyEvent(st, "tv.reset", { seq: 13, business_date: "2026-11-28" }), [{ type: "reset", business_date: "2026-11-28" }]);
  assert.deepEqual(M.applyEvent(st, "tv.test", { seq: 14 }), [{ type: "test" }]);
  assert.deepEqual(M.applyEvent(st, "tv.order_ready", { seq: 15, order: { code: "<b>x</b>" } }), [], "invalid codes are ignored");
  assert.deepEqual(M.applyEvent(st, "staff.secret", { nickname: "Budi" }), [], "unknown events change nothing");
});

test("ready numbers leave the screen after the TTL (04 3.7, AC-TV-06)", () => {
  const st = M.emptyState();
  M.applySnapshot(st, snap({ ready: [entry("A-001", 0), entry("A-002", 600_000)], call: tvCall("A-002", 600_000) }), { initial: true });
  assert.deepEqual(M.expire(st, 900_000), [], "exactly 15 minutes is still shown");
  assert.deepEqual(M.expire(st, 900_001), ["A-001"]);
  assert.deepEqual(st.ready.map((e) => e.code), ["A-002"]);
  assert.deepEqual(M.expire(st, 1_500_001), ["A-002"]);
  assert.equal(st.live, null, "the live number left with its TTL");
  assert.equal(M.view(st).card.state, "idle_empty");
});

test("the 04 3.10 ladder: 35 s reconnecting, 60 s stale, 300 s offline (AC-TV-09)", () => {
  assert.equal(M.connectionLevel(0, "live"), "healthy");
  assert.equal(M.connectionLevel(34_999, "live"), "healthy");
  assert.equal(M.connectionLevel(35_000, "live"), "reconnecting");
  assert.equal(M.connectionLevel(1_000, "reconnecting"), "reconnecting", "a stream error shows the banner at once");
  assert.equal(M.connectionLevel(1_000, "polling", true), "healthy", "polling that works is healthy (04 3.11 step 3)");
  assert.equal(M.connectionLevel(11_999, "polling", true), "healthy", "one missed poll is tolerated");
  assert.equal(M.connectionLevel(12_000, "polling", true), "reconnecting", "two missed polls are not polling that works");
  assert.equal(M.connectionLevel(59_999, "polling", true), "reconnecting");
  assert.equal(M.connectionLevel(60_000, "reconnecting"), "stale");
  assert.equal(M.connectionLevel(299_999, "reconnecting"), "stale");
  assert.equal(M.connectionLevel(300_000, "reconnecting"), "offline");
});

test("a full outage never flaps back to healthy when sse.js starts polling (UX-DISP-01, 04 3.11 step 3)", () => {
  // the server dies 1 s after the last ping; sse.js polls after 3 failed opens (about 10 s);
  // no poll has answered, so every second of the outage reads reconnecting, then stale
  const levels = [];
  for (let t = 1_000; t <= 70_000; t += 2_500) {
    const state = t < 10_000 ? "reconnecting" : "polling";
    levels.push(M.connectionLevel(t, state, false));
  }
  assert.ok(!levels.includes("healthy"), `no healthy sample: ${levels.join(",")}`);
  assert.equal(levels[levels.length - 1], "stale");
  // the first poll that answers ends the outage at once
  assert.equal(M.connectionLevel(0, "polling", true), "healthy");
  // the default is "no proof": polling alone is never healthy
  assert.equal(M.connectionLevel(0, "polling"), "reconnecting");
});

/**
 * Replays an outage on a link as tv.js drives it: `{ t, state }` is an sse.js state change,
 * `{ t }` a good message (the probe's snapshot or a poll). One level sample per second.
 */
function replay(events, untilMs) {
  const link = M.newLink(0);
  M.linkState(link, "live", 0);
  const queue = events.slice().sort((a, b) => a.t - b.t);
  const samples = [];
  for (let t = 0; t <= untilMs; t += 1_000) {
    while (queue.length > 0 && queue[0].t <= t) {
      const e = queue.shift();
      if (e.state) M.linkState(link, e.state, e.t);
      else M.linkFresh(link, e.t);
    }
    samples.push({ s: t / 1_000, level: M.linkLevel(link, t) });
  }
  return samples;
}

/** Seconds that are not healthy after the screen first turned healthy again after the cut. */
function relapses(samples) {
  const down = samples.findIndex((x) => x.level !== "healthy");
  const back = down < 0 ? -1 : samples.findIndex((x, i) => i > down && x.level === "healthy");
  return back < 0 ? [] : samples.slice(back).filter((x) => x.level !== "healthy").map((x) => x.s);
}

const polls = (from, until) => Array.from({ length: Math.floor((until - from) / 5_000) + 1 }, (_, i) => ({ t: from + i * 5_000 }));

test("polling turns healthy only on a poll after polling began, then stays healthy (EXA-03, 04 3.11 step 3)", () => {
  // the 13.2 run with the stream answering 502: the stream error at once, the unhealthy probe's
  // snapshot 0.95 s after the cut, polling from 10.07 s, the first poll 15.23 s, then every 5 s
  const measured = [{ t: 1, state: "reconnecting" }, { t: 950 }, { t: 10_068, state: "polling" }, ...polls(15_232, 114_000)];
  const run = replay(measured, 114_000);
  assert.deepEqual(relapses(run), [], `no flicker: ${JSON.stringify(run)}`);
  assert.ok(run.filter((x) => x.s >= 1 && x.s <= 15).every((x) => x.level === "reconnecting"),
    `the banner stays until the first poll answers, never healthy on the probe: ${JSON.stringify(run.slice(0, 17))}`);
  assert.ok(run.filter((x) => x.s >= 16).every((x) => x.level === "healthy"), "healthy from the first poll to the end");
  // sse.js asking the first poll at once: healthy from that poll, and no relapse either
  const atOnce = replay([{ t: 1, state: "reconnecting" }, { t: 950 }, { t: 10_068, state: "polling" }, ...polls(10_090, 114_000)], 114_000);
  assert.deepEqual(relapses(atOnce), []);
  assert.equal(atOnce.find((x) => x.s === 10).level, "reconnecting");
  assert.ok(atOnce.filter((x) => x.s >= 11).every((x) => x.level === "healthy"));
});

test("a poll that does not answer keeps the banner even with a fresh probe before polling (EXA-03)", () => {
  // the probe answered 0.95 s after the cut; polling begins at 10.07 s and its polls fail until
  // 25 s: no second of 10 to 25 s may read healthy on the probe's 9 s old snapshot
  const run = replay([{ t: 1, state: "reconnecting" }, { t: 950 }, { t: 10_068, state: "polling" }, ...polls(25_090, 60_000)], 60_000);
  assert.ok(run.filter((x) => x.s >= 1 && x.s <= 25).every((x) => x.level === "reconnecting"), JSON.stringify(run.slice(0, 27)));
  assert.ok(run.filter((x) => x.s >= 26).every((x) => x.level === "healthy"));
  // the stream coming back is a good message by itself
  const link = M.newLink(0);
  M.linkState(link, "reconnecting", 1_000);
  M.linkState(link, "polling", 10_000);
  assert.equal(M.linkLevel(link, 10_000), "reconnecting", "no proof yet");
  M.linkState(link, "live", 40_000);
  assert.equal(link.lastOk, 40_000);
  assert.equal(M.linkLevel(link, 40_000), "healthy");
});

test("the registry limits audible calls and drives the resync rule (6.5 rule 7, 04 5.6, AC-TV-10, AC-AU-08)", () => {
  const reg = M.newRegistry("2026-11-27");
  assert.ok(M.canCall(reg, "A-001", 0));
  M.noteCall(reg, "A-001", 0);
  assert.equal(M.canCall(reg, "A-001", 10_000), false, "a recall 10 s later is silent");
  assert.equal(M.canCall(reg, "A-001", 25_000), true, "after 25 s it is audible");
  M.noteCall(reg, "A-001", 25_000);
  M.noteCall(reg, "A-001", 50_000);
  M.noteCall(reg, "A-001", 75_000);
  assert.equal(M.canCall(reg, "A-001", 500_000), false, "a 5th audible call of one order never plays");
  const stored = JSON.parse(JSON.stringify(reg));
  assert.deepEqual(M.readRegistry(stored, "2026-11-27"), reg, "survives a reload in the same session");
  assert.deepEqual(M.readRegistry(stored, "2026-11-28").codes, {}, "a new business day starts empty");
  assert.deepEqual(M.readRegistry({ business_date: "2026-11-27", codes: { "<b>": { n: 1, t: 1 }, "A-002": { n: "x", t: 1 } } }, "2026-11-27").codes, {}, "invalid entries are dropped");
  assert.deepEqual(M.readRegistry("garbage", "2026-11-27"), M.newRegistry("2026-11-27"));
  const now = 1_000_000;
  const newly = [entry("A-001", now - 5_000), entry("A-002", now - 119_000), entry("A-003", now - 121_000)];
  assert.deepEqual(M.resyncCalls(newly, reg, now).map((e) => e.code), ["A-002"], "announced or older than 120 s stay silent");
});

test("a snapshot's calls are announced as if they were events (04 3.11 steps 3 and 5; DSP-C-02, DSP-C-03)", () => {
  const now = 1_000_000;
  const reg = M.newRegistry("2026-11-27");
  const st = M.emptyState();
  M.applySnapshot(st, snap({ ready: [entry("A-001", now - 300_000)], call: tvCall("A-001", now - 300_000) }), { initial: true });
  M.noteCall(reg, "A-001", now - 300_000);
  // polling finds two new ready numbers: both are calls, the newest with the snapshot's speech
  const polled = M.applySnapshot(st, snap({
    seq: 11,
    ready: [entry("A-001", now - 300_000), entry("Q-002", now - 4_000), entry("A-003", now - 2_000)],
    call: tvCall("A-003", now - 2_000),
  }));
  const calls = M.snapshotCalls(polled, reg, now);
  assert.deepEqual(calls.map((c) => c.code), ["Q-002", "A-003"]);
  assert.equal(calls[1].speech.primary, "Nomor antrean sp A-003, pesanan siap diambil.");
  assert.equal(calls[0].speech, null, "only the snapshot's own call carries speech");
  assert.ok(calls.every((c) => c.kind === "first"));
  assert.equal(M.joinCodes(calls.map((c) => c.code), "dan"), "Q-002 dan A-003", "one status message names them all");
  for (const c of calls) M.noteCall(reg, c.code, now);
  // a recall of a listed number, found by the next poll, is a call too (once)
  const recalled = M.applySnapshot(st, snap({
    seq: 12,
    ready: [entry("A-001", now - 300_000), entry("Q-002", now - 4_000), entry("A-003", now - 2_000)],
    call: tvCall("A-001", now + 3_000, "recall"),
  }));
  assert.equal(st.live.code, "A-001", "the recalled number goes live");
  assert.deepEqual(M.snapshotCalls(recalled, reg, now + 4_000).map((c) => [c.code, c.kind]), [["A-001", "recall"]]);
  const same = M.applySnapshot(st, snap({ seq: 13, ready: [entry("A-001", now - 300_000)], call: tvCall("A-001", now + 3_000, "recall") }));
  assert.deepEqual(M.snapshotCalls(same, reg, now + 9_000), [], "the same call twice is one call");
  // a call that is more than 120 s old when a refetch finds it only shows
  const late = M.applySnapshot(st, snap({ seq: 14, ready: [entry("A-001", now - 300_000)], call: tvCall("A-001", now + 10_000, "recall") }));
  assert.equal(st.live.code, "A-001");
  assert.deepEqual(M.snapshotCalls(late, reg, now + 10_000 + 121_000), [], "older than 120 s: visual only");
  // a missed ready event and its recall come back through the refetch the recall asked for
  const st2 = M.emptyState();
  M.applySnapshot(st2, snap(), { initial: true });
  assert.deepEqual(M.applyEvent(st2, "tv.order_recalled", { seq: 2, call: tvCall("Q-009", now, "recall") }), [{ type: "refresh" }]);
  const refetched = M.applySnapshot(st2, snap({ seq: 3, ready: [entry("Q-009", now - 400_000)], call: tvCall("Q-009", now, "recall") }));
  assert.equal(M.view(st2).card.code, "Q-009", "listed by the server, so it goes live");
  assert.deepEqual(M.snapshotCalls(refetched, M.newRegistry("2026-11-27"), now + 500).map((c) => [c.code, c.kind]), [["Q-009", "recall"]]);
  // the first load lists every number; the resync rule (not the promotion) picks the calls
  const reload = M.applySnapshot(M.emptyState(), snap({ ready: [entry("A-007", now - 1_000)], call: tvCall("A-007", now - 1_000) }), { initial: true });
  assert.equal(reload.promoted, null);
  assert.deepEqual(M.snapshotCalls(reload, M.newRegistry("2026-11-27"), now).map((c) => c.code), ["A-007"]);
});

test("a refetch puts the call the stream sent last on the card, not the one with the latest call time (R2-DSP-04)", () => {
  const now = 1_000_000;
  const both = [entry("A-001", now - 4_000), entry("Q-002", now - 60_000)];
  // Q-002 is recalled at `now` while A-001, stepped to ready 4 s earlier, waits out its 5 s hold:
  // the stream sends the recall (seq 12), then A-001's first call (seq 14), whose at_ms is the
  // older step time (TvCall.at_ms is last_called_at; 5.2 "latest announced call")
  const st = M.emptyState();
  M.applySnapshot(st, snap({ seq: 10, ready: [entry("Q-002", now - 60_000)], call: tvCall("Q-002", now - 60_000) }), { initial: true });
  M.applyEvent(st, "tv.order_recalled", { seq: 12, call: tvCall("Q-002", now, "recall") });
  assert.equal(st.live.code, "Q-002");
  // this screen misses seq 14 (lag, then resync) and refetches: the server names A-001
  const res = M.applySnapshot(st, snap({ seq: 15, ready: both, call: tvCall("A-001", now - 4_000) }));
  assert.equal(M.view(st).card.code, "A-001", "the card agrees with every screen that followed the stream");
  assert.deepEqual(codes(M.view(st).readyList), ["Q-002"], "the recalled number moves into the list");
  const reg = M.newRegistry("2026-11-27");
  assert.deepEqual(M.snapshotCalls(res, reg, now + 2_000).map((c) => [c.code, c.kind]), [["A-001", "first"]],
    "announced once, with the first-call sentences");
  // the next poll brings the same call: nothing changes and nothing is said
  const again = M.applySnapshot(st, snap({ seq: 16, ready: both, call: tvCall("A-001", now - 4_000) }));
  assert.equal(again.promoted, null);
  assert.deepEqual(M.snapshotCalls(again, reg, now + 7_000), []);
  assert.equal(st.live.code, "A-001");
});

test("a snapshot older than the newest call shown never takes the card; a restarted hub counts again (R2-DSP-04)", () => {
  const now = 2_000_000;
  const both = [entry("A-001", now - 9_000), entry("Q-002", now - 8_000)];
  const st = M.emptyState();
  M.applySnapshot(st, snap({ seq: 30, boot_id: "b1", ready: both, call: tvCall("Q-002", now - 8_000) }), { initial: true });
  M.applyEvent(st, "tv.order_recalled", { seq: 40, call: tvCall("A-001", now, "recall") });
  // an answer computed before seq 40 (it crossed the event) still names Q-002's first call
  const crossed = M.applySnapshot(st, snap({ seq: 35, boot_id: "b1", ready: both, call: tvCall("Q-002", now - 8_000) }));
  assert.equal(crossed.promoted, null);
  assert.equal(st.live.code, "A-001", "the recall this screen already showed stays on the card");
  // the hub restarts and counts from 1 again: its snapshot is not ordered against the old seq
  const restarted = M.applySnapshot(st, snap({ seq: 3, boot_id: "b2", ready: both, call: tvCall("Q-002", now + 5_000, "recall") }));
  assert.deepEqual([restarted.promoted?.code, restarted.promoted?.kind], ["Q-002", "recall"]);
  assert.equal(st.live.code, "Q-002", "a call made after the restart goes live");
  // from then on the new hub's seq orders the calls
  M.applyEvent(st, "tv.order_recalled", { seq: 5, call: tvCall("A-001", now + 9_000, "recall") });
  const stale = M.applySnapshot(st, snap({ seq: 4, boot_id: "b2", ready: both, call: tvCall("Q-002", now + 5_000, "recall") }));
  assert.equal(stale.promoted, null, "seq 4 predates the recall at seq 5");
  assert.equal(st.live.code, "A-001");
  // a number that left the screen never brings an older call back (04 3.7), whatever the seq
  M.applyEvent(st, "tv.order_removed", { seq: 6, code: "A-001" });
  const left = M.applySnapshot(st, snap({ seq: 7, boot_id: "b2", ready: [entry("Q-002", now - 8_000)], call: tvCall("Q-002", now + 5_000, "recall") }));
  assert.equal(left.promoted, null);
  assert.equal(M.view(st).card.state, "idle_after");
});

test("lists of numbers read as one sentence (PUEBI)", () => {
  assert.equal(M.joinCodes(["A-001"], "dan"), "A-001");
  assert.equal(M.joinCodes(["A-001", "Q-002"], "dan"), "A-001 dan Q-002");
  assert.equal(M.joinCodes(["A-001", "Q-002", "A-003"], "dan"), "A-001, Q-002, dan A-003");
  assert.equal(M.joinCodes(["<b>", "A-001"], "dan"), "A-001", "only queue codes");
});

test("keys while sound is locked: Tab and arrows reach 'Lanjut Tanpa Suara', OK unlocks (04 4.2, WCAG 2.1.1, 2.1.4)", () => {
  assert.equal(M.lockedKeyAction("Tab"), "tab", "the browser moves the focus; no unlock, no S1");
  for (const k of ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"]) assert.equal(M.lockedKeyAction(k), "move", k);
  for (const k of ["Shift", "Control", "Alt", "Meta", "CapsLock"]) assert.equal(M.lockedKeyAction(k), "none", `${k} alone does nothing`);
  assert.equal(M.lockedKeyAction("Escape"), "none");
  assert.equal(M.lockedKeyAction("Enter"), "unlock", "a remote's OK");
  assert.equal(M.lockedKeyAction(" "), "unlock");
  assert.equal(M.lockedKeyAction("a"), "unlock", "any other key, as 04 4.2 says");
  assert.equal(M.lockedKeyAction("Enter", { onControl: true }), "press", "a focused button runs itself");
  assert.equal(M.lockedKeyAction(" ", { onControl: true }), "press");
  assert.equal(M.lockedKeyAction("m", { shortcuts: false }), "none", "single-key shortcuts off: letters do nothing");
  assert.equal(M.lockedKeyAction("Enter", { shortcuts: false }), "unlock", "OK still unlocks");
  assert.equal(M.lockedKeyAction(" ", { shortcuts: false }), "unlock");
  assert.equal(M.arrowStep("ArrowRight"), 1);
  assert.equal(M.arrowStep("ArrowUp"), -1);
  assert.equal(M.arrowStep("a"), 0);
  assert.equal(M.shortcutOf("M"), "mute");
  assert.equal(M.shortcutOf("f"), "fullscreen");
  assert.equal(M.shortcutOf("s"), "panel");
  assert.equal(M.shortcutOf("x"), null);
});

test("the D-pad leaves the sound panel pickers and OK flips the switch (04 4.2, R2-DSP-01)", () => {
  // a picker keeps up and down for its value; left and right move out of it
  assert.equal(M.controlKey("ArrowUp", "picker"), null, "the browser steps the value");
  assert.equal(M.controlKey("ArrowDown", "picker"), null);
  assert.equal(M.controlKey("ArrowRight", "picker"), "next", "the D-pad is never stuck in a picker");
  assert.equal(M.controlKey("ArrowLeft", "picker"), "prev");
  // buttons and the switch: every arrow moves the focus, as in the unlock bar
  for (const control of ["other", "switch"]) {
    assert.equal(M.controlKey("ArrowRight", control), "next", control);
    assert.equal(M.controlKey("ArrowDown", control), "next", control);
    assert.equal(M.controlKey("ArrowLeft", control), "prev", control);
    assert.equal(M.controlKey("ArrowUp", control), "prev", control);
  }
  // a remote's OK is Enter: it flips the switch; Space stays the browser's own toggle
  assert.equal(M.controlKey("Enter", "switch"), "toggle");
  assert.equal(M.controlKey(" ", "switch"), null);
  assert.equal(M.controlKey("Enter", "other"), null, "a button runs itself on Enter");
  assert.equal(M.controlKey("Enter", "picker"), null);
  assert.equal(M.controlKey("m", "other"), null, "letters are the shortcuts' business");

  // walk the panel the way tv.js does (moveFocus wraps): from the volume picker, the D-pad
  // reaches "Tutup" with ArrowRight and comes back with ArrowLeft, never stopping in a picker
  const panel = ["tv-sound", "tv-fs", "tv-volume", "tv-voice", "tv-shortcuts-switch", "tv-test", "tv-mute", "tv-corners-on", "tv-panel-close"];
  const kind = (id) => (id === "tv-volume" || id === "tv-voice" ? "picker" : id === "tv-shortcuts-switch" ? "switch" : "other");
  const press = (at, key) => {
    const act = M.controlKey(key, kind(panel[at]));
    if (act === null) return at;
    return (at + (act === "next" ? 1 : -1) + panel.length) % panel.length;
  };
  let at = panel.indexOf("tv-volume");
  const path = [];
  for (let i = 0; i < 6; i++) {
    at = press(at, "ArrowRight");
    path.push(panel[at]);
  }
  assert.deepEqual(path, ["tv-voice", "tv-shortcuts-switch", "tv-test", "tv-mute", "tv-corners-on", "tv-panel-close"]);
  assert.equal(panel[press(panel.indexOf("tv-volume"), "ArrowDown")], "tv-volume", "ArrowDown changes the volume, the focus stays");
  at = panel.indexOf("tv-volume");
  for (let i = 0; i < 3; i++) at = press(at, "ArrowLeft");
  assert.equal(panel[at], "tv-panel-close", "ArrowLeft wraps round to Tutup as well");
});

test("the counter's sound test names only a next step that works (D-45, R2-DSP-02)", () => {
  assert.equal(M.remoteTestToast("muted", true), "toast_test_muted", "M works: the toast may name it");
  assert.equal(M.remoteTestToast("muted", false), "toast_test_muted_no_keys", "M is off: the panel alone");
  for (const shortcuts of [true, false]) {
    assert.equal(M.remoteTestToast("locked", shortcuts), "toast_test_locked", "OK and a click unlock either way");
  }
});

test("the shortcuts switch keeps its stored value; absent means on (8.F, 20 OA-09 b, WCAG 2.1.4)", () => {
  assert.equal(M.shortcutsSetting(null), true, "nothing stored (a new tab, or storage refused)");
  assert.equal(M.shortcutsSetting(true), true);
  assert.equal(M.shortcutsSetting(false), false, "switched off before the reload: stays off");
  for (const foreign of ["false", 0, "", {}, []]) assert.equal(M.shortcutsSetting(foreign), true, JSON.stringify(foreign));
  // with the switch off, a letter neither unlocks the sound nor runs M, F or S
  const on = M.shortcutsSetting(false);
  assert.equal(M.lockedKeyAction("m", { shortcuts: on }), "none");
  assert.equal(M.remoteTestToast("muted", on), "toast_test_muted_no_keys");
});

test("adaptive volume: 3 or fewer for 2 minutes is -6 dB, 5 or more is back (11.8, AC-AU-09)", () => {
  let s = { quiet: false, lowSince: null };
  s = M.adaptiveStep(s, 3, 0);
  assert.equal(s.quiet, false);
  s = M.adaptiveStep(s, 2, 90_000);
  assert.equal(s.quiet, false, "not yet 2 minutes");
  s = M.adaptiveStep(s, 1, 120_000);
  assert.equal(s.quiet, true);
  assert.equal(M.masterGain(80, s.quiet, true), 0.4, "0.5 x the 80% setting");
  s = M.adaptiveStep(s, 4, 150_000);
  assert.equal(s.quiet, true, "4 keeps the level (hysteresis)");
  s = M.adaptiveStep(s, 5, 180_000);
  assert.equal(s.quiet, false);
  assert.equal(M.masterGain(80, s.quiet, true), 0.8);
  assert.equal(M.masterGain(80, true, false), 0.8, "the outlet switched it off");
  s = M.adaptiveStep({ quiet: false, lowSince: null }, 3, 0);
  s = M.adaptiveStep(s, 4, 60_000);
  s = M.adaptiveStep(s, 3, 90_000);
  s = M.adaptiveStep(s, 3, 200_000);
  assert.equal(s.quiet, false, "the 2 minutes restart after a busier check");
  assert.deepEqual(M.VOLUME_STEPS, [20, 40, 60, 80, 100]);
  assert.equal(M.DEFAULT_VOLUME, 80);
});

test("more than 5 visual changes within 1 s are applied without animation (04 7)", () => {
  const g = M.createBurstGuard();
  assert.equal(g.note(1, 0), true);
  assert.equal(g.note(4, 100), true);
  assert.equal(g.note(1, 200), false, "6 changes within 1 s");
  assert.equal(g.note(1, 1_150), true, "the window moved on");
  assert.equal(M.createBurstGuard().note(9, 0), false, "a resync of 9 changes is instant");
});

test("sound state names, initials and placeholders (04 3.8)", () => {
  assert.equal(M.soundState({ audio: "suspended", muted: false, speech: true }), "locked");
  assert.equal(M.soundState({ audio: "running", muted: true, speech: true }), "muted");
  assert.equal(M.soundState({ audio: "suspended", muted: true, speech: true }), "muted", "mute wins over the lock");
  assert.equal(M.soundState({ audio: "running", muted: false, speech: false }), "chime_only");
  assert.equal(M.soundState({ audio: "running", muted: false, speech: true }), "active");
  assert.equal(M.monogramText("kantin demo sejahtera"), "KD");
  assert.equal(M.monogramText(""), "?");
  assert.equal(M.fill("+{n} lainnya", { n: 14 }), "+14 lainnya");
  assert.equal(M.fill("Nomor {kode} siap diambil.", { kode: "A-023" }), "Nomor A-023 siap diambil.");
  assert.equal(M.fill("pukul {jam}", {}), "pukul {jam}", "unknown values stay visible in tests");
  assert.equal(M.isLong("Q-1024"), true);
  assert.equal(M.isLong("A-023"), false);
});

// ---- wiring with the pos-ui announcer (the TV's only sound queue) -----------------------------
const engine = { log: [] };
globalThis.speechSynthesis = {
  getVoices: () => [{ name: "Damayanti", lang: "id-ID", localService: true }],
  cancel: () => engine.log.push("cancel"),
  speak: (u) => {
    engine.log.push(`speak:${u.text}`);
    setTimeout(() => u.onend && u.onend(), 0);
  },
  addEventListener() {},
  removeEventListener() {},
};
globalThis.SpeechSynthesisUtterance = class {
  constructor(text) {
    this.text = text;
  }
};
const { createAnnouncer } = await import("../../../pos-ui/assets/js/announcer.js");

function fakeClock() {
  let t = 0;
  let seq = 0;
  const timers = new Map();
  return {
    now: () => t,
    setTimer(fn, ms) {
      seq += 1;
      timers.set(seq, { at: t + ms, fn });
      return seq;
    },
    clearTimer(id) {
      timers.delete(id);
    },
    async advance(ms) {
      const end = t + ms;
      for (;;) {
        let next = null;
        for (const [id, tm] of timers) if (tm.at <= end && (!next || tm.at < next[1].at)) next = [id, tm];
        if (!next) break;
        timers.delete(next[0]);
        t = next[1].at;
        await next[1].fn();
        await new Promise((r) => setImmediate(r));
      }
      t = end;
    },
  };
}

test("two ready events 100 ms apart play one chime and one batch sentence (AC-AU-04)", async () => {
  const st = M.emptyState();
  M.applySnapshot(st, snap(), { initial: true });
  const clock = fakeClock();
  const played = [];
  const spoken = [];
  const a = createAnnouncer({
    ...clock,
    chime: (id) => {
      played.push(id);
      return 1.9;
    },
    speak: async (text) => {
      spoken.push(text);
      return "end";
    },
    canSpeak: () => true,
    cancel: () => {},
    isValid: (code) => st.ready.some((e) => e.code === code),
  });
  for (const [code, at] of [["A-001", 0], ["Q-002", 100]]) {
    const fx = M.applyEvent(st, "tv.order_ready", { seq: 1, order: entry(code, at), call: tvCall(code, at) });
    if (at > 0) await clock.advance(100);
    a.call(fx[0].call);
  }
  await clock.advance(20_000);
  assert.deepEqual(played, ["tv_ready_call"], "one S2");
  assert.deepEqual(spoken, ["Nomor antrean sp A-001 dan sp Q-002, pesanan siap diambil."]);
});

test("a number that leaves the ready column before its call starts is never spoken (AC-AU-05)", async () => {
  const st = M.emptyState();
  M.applySnapshot(st, snap(), { initial: true });
  const clock = fakeClock();
  const spoken = [];
  const a = createAnnouncer({
    ...clock,
    chime: () => 1,
    speak: async (text) => {
      spoken.push(text);
      return "end";
    },
    canSpeak: () => true,
    cancel: () => {},
    isValid: (code) => st.ready.some((e) => e.code === code),
  });
  const fx = M.applyEvent(st, "tv.order_ready", { seq: 1, order: entry("A-007", 0), call: tvCall("A-007", 0) });
  a.call(fx[0].call);
  await clock.advance(300);
  M.applyEvent(st, "tv.order_unready", { seq: 2, order: entry("A-007", 0) });
  await clock.advance(20_000);
  assert.deepEqual(spoken, [], "dropped at start: the gather window had not ended");
});
