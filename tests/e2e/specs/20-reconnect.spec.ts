/**
 * BUILD_SPEC 13.2 additional, reconnect: "block the network for 40 s on phone and TV: banners
 * C-25, polling, recovery without reload".
 *
 * Spec read for these checks: 6.5 rules 1, 4 and 5 (banner after 2 s on customer pages; after
 * 30 s or 3 failed opens poll the snapshot every 5 s while SSE retries; the TV follows 04 3.10;
 * online and visible fetch the snapshot at once), 6.4 (15 s ping, retry 3000 order / 5000 TV),
 * 10.2 S1 and 06 C-25 ("Menyambungkan ulang. Data terakhir pukul {jam}."), 10.3 D1 and 04 3.10
 * (TV reconnecting banner "Koneksi layar terputus. Pesanan yang sudah dibayar tetap tercatat." /
 * "Menyambungkan ulang otomatis setiap 5 detik. Pembaruan terakhir pukul {jam}.", stale at 60 s,
 * offline at 300 s, reconnecting on an EventSource error or 35 s without a message), 04 3.11
 * step 3 (while polling succeeds the TV is healthy, no banner) and 20 OA-09 (a).
 *
 * Ways the network can be blocked, on a phone (C6 tracking a paid order) and on the TV at once,
 * while the kitchen and a second customer change data the devices must show afterwards:
 * 1. the browser goes offline for 40 s (`context.setOffline`, the phone or TV loses its Wi-Fi);
 * 2. packets are dropped for 40 s between browser and server (local proxy, the browser stays
 *    online, no error reaches it: the 35 s watchdog of 04 3.10 must find the outage);
 * 3. the stream path answers HTTP 502 while snapshots answer (TV only, 115 s): banner, polling,
 *    healthy while polling works, and the 60 s stream retry of 6.5 rule 4;
 * 4. the stream path is reset at the TCP level while snapshots answer: polling must keep both
 *    devices current, and the TV must still retry the stream only every 60 s.
 */
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import { DEMO_STAFF, loginStaff, openDevice, snap, tableToken, usePmServer } from '../support';
import type { Device, StaffSession } from '../support';
import {
  GROUP,
  gaps,
  hhmmWindow,
  markNoReload,
  recordConnectionStates,
  recordRequests,
  saveEvidence,
  sleep,
  steadyRunStart,
  ticketByCode,
  transition,
  waitFor,
} from './extra-a/common';
import { startNetProxy } from './extra-a/netproxy';
import type { NetProxy } from './extra-a/netproxy';

const pm = usePmServer();

const BLOCK_MS = 40_000;
const PHONE_BANNER_RE = /^Menyambungkan ulang\. Data terakhir pukul (\d{2}\.\d{2})\.$/;
const TV_TITLE = 'Koneksi layar terputus. Pesanan yang sudah dibayar tetap tercatat.';
const TV_BODY_RE = /^Menyambungkan ulang otomatis setiap 5 detik\. Pembaruan terakhir pukul (\d{2}\.\d{2})\.$/;

async function paidOrder(table: number, item = 'Es Teh Manis'): Promise<{ token: string; code: string }> {
  const created = await pm.api.placeOrder({ tableToken: tableToken(pm.fixtures, table), payment: 'qris', lines: [{ item }] });
  const paid = await pm.api.demoSettle(created.public_token);
  expect(paid.status, 'demo settle makes the order queued').toBe('queued');
  return { token: created.public_token, code: paid.queue_code as string };
}

async function kitchen(browser: import('@playwright/test').Browser): Promise<StaffSession> {
  const dev = await openDevice(browser, 'kitchen', pm.server);
  return loginStaff(dev.context, pm.server, DEMO_STAFF.kitchen);
}

/** Phone on C6 and TV on /tv/demo, both with their stream open and the page marked. */
async function openPhoneAndTv(
  browser: import('@playwright/test').Browser,
  base: { url: string },
  token: string,
  code: string,
) {
  const phone = await openDevice(browser, 'phone', base);
  const tv = await openDevice(browser, 'tv', base);
  const phoneSse = phone.page.waitForResponse((r) => new URL(r.url()).pathname === `/api/orders/${token}/events`);
  await phone.page.goto(`/pesanan/${token}`);
  expect((await phoneSse).status()).toBe(200);
  const tvSse = tv.page.waitForResponse((r) => new URL(r.url()).pathname === '/api/tv/demo/events');
  await tv.page.goto('/tv/demo');
  expect((await tvSse).status()).toBe(200);
  await expect(phone.page.locator('[data-order-doc]')).toHaveAttribute('data-order-state', 'tracking-queued');
  await expect(phone.page.locator('[data-connection-banner]')).toBeHidden();
  await expect(tv.page.locator('#tv-stage')).toHaveAttribute('data-conn', 'healthy');
  await expect(tv.page.locator('#tv-banner')).toBeHidden();
  await expect(tv.page.locator('#tv-prep-list')).toContainText(code);
  return { phone, tv };
}

const visible = (page: Page, selector: string) => () => page.locator(selector).isVisible();
const hidden = (page: Page, selector: string) => async () => !(await page.locator(selector).isVisible());

/** Samples the TV connection level once a second until `until` (wall clock). */
async function sampleTvLevels(tv: Device, until: number): Promise<Array<{ t: number; level: string | null }>> {
  const out: Array<{ t: number; level: string | null }> = [];
  while (Date.now() < until) {
    out.push({ t: Date.now(), level: await tv.page.locator('#tv-stage').getAttribute('data-conn').catch(() => null) });
    await sleep(1000);
  }
  return out;
}

/** Checks of the reconnecting texts while the block lasts. */
async function readBanners(phone: Device, tv: Device) {
  return {
    phone: (await phone.page.locator('[data-connection-banner] [data-connection-text]').textContent())?.trim() ?? '',
    tvTitle: (await tv.page.locator('#tv-banner .tv-banner-title').textContent())?.trim() ?? '',
    tvBody: (await tv.page.locator('#tv-banner-body').textContent())?.trim() ?? '',
    phoneSr: (await phone.page.locator('#sr-status').textContent().catch(() => ''))?.trim() ?? '',
  };
}

test.describe('13.2 additional: reconnect after a 40 s network block', () => {
  test('browser offline 40 s: phone C6 and TV show C-25, poll the snapshot every 5 s, recover without reload', async ({ browser }) => {
    await pm.api.resetLimits();
    const first = await paidOrder(5);
    const dapur = await kitchen(browser);
    const { phone, tv } = await openPhoneAndTv(browser, pm.server, first.token, first.code);
    const phoneNet = recordRequests(phone.page, new RegExp(`^/api/orders/${first.token}(/events)?$`));
    const tvNet = recordRequests(tv.page, /^\/api\/tv\/demo\/(snapshot|events)$/);
    const phoneReloaded = await markNoReload(phone.page);
    const tvReloaded = await markNoReload(tv.page);
    await snap(phone.page, GROUP, 'reconnect-offline-phone-before');

    const blockStart = Date.now();
    await Promise.all([phone.context.setOffline(true), tv.context.setOffline(true)]);
    const blockEnd = blockStart + BLOCK_MS;

    // Banners: phone after 2 s (6.5 rule 4), TV at the EventSource error (04 3.10 Reconnecting).
    const [phoneShown, tvShown] = await Promise.all([
      waitFor(visible(phone.page, '[data-connection-banner]'), 15_000),
      waitFor(visible(tv.page, '#tv-banner'), 15_000),
    ]);
    const texts = await readBanners(phone, tv);
    await snap(phone.page, GROUP, 'reconnect-offline-phone-banner');
    await snap(tv.page, GROUP, 'reconnect-offline-tv-banner');

    // Data changes while both devices are cut off: the phone's order starts cooking, a second
    // customer pays (its code belongs in the TV's "Sedang Disiapkan" column).
    const t1 = await ticketByCode(dapur, first.code);
    await transition(dapur, t1.order_id, 'queued', 'preparing');
    const second = await paidOrder(6, 'Air Mineral');

    const levels = await sampleTvLevels(tv, blockEnd - 2_000);
    const lateTexts = await readBanners(phone, tv);
    await snap(tv.page, GROUP, 'reconnect-offline-tv-late');
    while (Date.now() < blockEnd) await sleep(100);
    const unblockAt = Date.now();
    await Promise.all([phone.context.setOffline(false), tv.context.setOffline(false)]);

    const [phoneBack, tvBack] = await Promise.all([
      waitFor(hidden(phone.page, '[data-connection-banner]'), 20_000),
      waitFor(async () => (await tv.page.locator('#tv-stage').getAttribute('data-conn')) === 'healthy' && !(await tv.page.locator('#tv-banner').isVisible()), 20_000),
    ]);
    await expect(phone.page.locator('[data-order-doc]')).toHaveAttribute('data-order-state', 'tracking-preparing');
    await expect(phone.page.locator('[data-track-title]')).toHaveText('Pesanan sedang disiapkan');
    await expect(tv.page.locator('#tv-prep-list')).toContainText(second.code);
    const phoneNav = await phoneReloaded();
    const tvNav = await tvReloaded();
    await snap(phone.page, GROUP, 'reconnect-offline-phone-after');
    await snap(tv.page, GROUP, 'reconnect-offline-tv-after');

    const during = (events: typeof phoneNet, path: RegExp) =>
      events.filter((e) => e.kind === 'request' && path.test(new URL(e.url).pathname) && e.t >= blockStart && e.t < unblockAt).map((e) => e.t);
    const phonePolls = during(phoneNet, new RegExp(`^/api/orders/${first.token}$`));
    const tvPolls = during(tvNet, /^\/api\/tv\/demo\/snapshot$/);
    const phoneOpens = during(phoneNet, /\/events$/);
    const tvOpens = during(tvNet, /\/events$/);
    const measured = {
      blockStart,
      unblockAt,
      blockMs: unblockAt - blockStart,
      phoneBannerAfterMs: phoneShown.at - blockStart,
      tvBannerAfterMs: tvShown.at - blockStart,
      texts,
      lateTexts,
      tvLevels: levels.map((l) => ({ s: Math.round((l.t - blockStart) / 1000), level: l.level })),
      phonePollOffsetsMs: phonePolls.map((t) => t - blockStart),
      phonePollGapsMs: gaps(phonePolls),
      tvPollOffsetsMs: tvPolls.map((t) => t - blockStart),
      tvPollGapsMs: gaps(tvPolls),
      phoneStreamOpenOffsetsMs: phoneOpens.map((t) => t - blockStart),
      tvStreamOpenOffsetsMs: tvOpens.map((t) => t - blockStart),
      phoneRecoveredAfterMs: phoneBack.at - unblockAt,
      tvRecoveredAfterMs: tvBack.at - unblockAt,
      phoneNav,
      tvNav,
      orders: { first, second },
      consoleErrors: { phone: phone.consoleErrors, tv: tv.consoleErrors },
    };
    await saveEvidence('reconnect-offline', measured);

    // C-25 on the phone, with the time of the last data the page had (a ping or the load).
    expect(measured.phoneBannerAfterMs, 'phone banner 2 s after the stream failed').toBeGreaterThanOrEqual(1_800);
    expect(measured.phoneBannerAfterMs).toBeLessThanOrEqual(4_000);
    const phoneTime = texts.phone.match(PHONE_BANNER_RE);
    expect(phoneTime, `phone banner text: ${texts.phone}`).not.toBeNull();
    expect(hhmmWindow(blockStart - 20_000, blockStart + 1_000)).toContain(phoneTime![1]);
    // TV: 04 3.10 reconnecting banner at the error, its time the last good message.
    expect(measured.tvBannerAfterMs, 'TV banner at the EventSource error').toBeLessThanOrEqual(4_000);
    expect(texts.tvTitle).toBe(TV_TITLE);
    const tvTime = texts.tvBody.match(TV_BODY_RE);
    expect(tvTime, `TV banner body: ${texts.tvBody}`).not.toBeNull();
    expect(hhmmWindow(blockStart - 20_000, blockStart + 1_000)).toContain(tvTime![1]);
    // the banners stay up for the whole block; the TV never reaches "offline" (300 s)
    expect(lateTexts.phone).toMatch(PHONE_BANNER_RE);
    expect(lateTexts.tvTitle).toBe(TV_TITLE);
    expect(levels.every((l) => l.level === 'reconnecting' || l.level === 'stale'), JSON.stringify(measured.tvLevels)).toBe(true);
    // Polling: starts after 30 s or 3 failed opens, then one snapshot attempt every 5 s.
    // (the TV also probes the snapshot every 15 s while unhealthy, tv.js probe(); those
    // requests are not the polling run and only shorten gaps)
    for (const [who, polls] of [['phone', phonePolls], ['tv', tvPolls]] as const) {
      const start = steadyRunStart(polls, 6_500);
      expect(start, `${who} polls the snapshot at least every 5 s: ${JSON.stringify(polls.map((t) => t - blockStart))}`).not.toBeNull();
      expect(start! - blockStart, `${who} polling starts by 30 s`).toBeLessThanOrEqual(31_000);
      expect(unblockAt - polls[polls.length - 1], `${who} keeps polling until the network is back`).toBeLessThanOrEqual(6_500);
    }
    // Recovery without reload: the online event refetches at once (6.5 rule 5).
    expect(measured.phoneRecoveredAfterMs).toBeLessThanOrEqual(10_000);
    expect(measured.tvRecoveredAfterMs).toBeLessThanOrEqual(10_000);
    expect(phoneNav).toEqual({ marker: true, navigations: 0 });
    expect(tvNav).toEqual({ marker: true, navigations: 0 });
  });

  test('packets dropped 40 s (browser stays online): the 35 s watchdog shows C-25 on TV and phone, recovery without reload', async ({ browser }) => {
    await pm.api.resetLimits();
    const first = await paidOrder(7);
    const dapur = await kitchen(browser);
    const proxy: NetProxy = await startNetProxy(pm.server);
    try {
      const { phone, tv } = await openPhoneAndTv(browser, proxy, first.token, first.code);
      const phoneReloaded = await markNoReload(phone.page);
      const tvReloaded = await markNoReload(tv.page);
      // let both streams deliver at least one ping, so the last message is a known instant
      await sleep(16_000);

      const blockStart = Date.now();
      proxy.setMode('drop');
      const blockEnd = blockStart + BLOCK_MS;
      const lastBefore = (path: RegExp) => Math.max(...proxy.sse.filter((m) => path.test(m.path) && m.t <= blockStart).map((m) => m.t));
      const phoneLast = lastBefore(new RegExp(`/api/orders/${first.token}/events`));
      const tvLast = lastBefore(/\/api\/tv\/demo\/events/);

      const t1 = await ticketByCode(dapur, first.code);
      await transition(dapur, t1.order_id, 'queued', 'preparing');
      const second = await paidOrder(8, 'Air Mineral');

      const [phoneShown, tvShown] = await Promise.all([
        waitFor(visible(phone.page, '[data-connection-banner]'), BLOCK_MS - 500),
        waitFor(visible(tv.page, '#tv-banner'), BLOCK_MS - 500),
      ]);
      const texts = await readBanners(phone, tv);
      await snap(phone.page, GROUP, 'reconnect-drop-phone-banner');
      await snap(tv.page, GROUP, 'reconnect-drop-tv-banner');
      // nothing of the changes made during the block may show before the network is back
      const stillQueued = await phone.page.locator('[data-order-doc]').getAttribute('data-order-state');
      const tvHasSecondEarly = ((await tv.page.locator('#tv-prep-list').textContent()) ?? '').includes(second.code);
      while (Date.now() < blockEnd) await sleep(100);
      const unblockAt = Date.now();
      proxy.setMode('open');

      const [phoneBack, tvBack] = await Promise.all([
        waitFor(hidden(phone.page, '[data-connection-banner]'), 20_000),
        waitFor(async () => (await tv.page.locator('#tv-stage').getAttribute('data-conn')) === 'healthy' && !(await tv.page.locator('#tv-banner').isVisible()), 20_000),
      ]);
      await expect(phone.page.locator('[data-order-doc]')).toHaveAttribute('data-order-state', 'tracking-preparing');
      await expect(tv.page.locator('#tv-prep-list')).toContainText(second.code);
      const phoneNav = await phoneReloaded();
      const tvNav = await tvReloaded();
      await snap(phone.page, GROUP, 'reconnect-drop-phone-after');
      await snap(tv.page, GROUP, 'reconnect-drop-tv-after');

      const measured = {
        blockStart,
        unblockAt,
        phoneLastMessageBeforeBlockMs: blockStart - phoneLast,
        tvLastMessageBeforeBlockMs: blockStart - tvLast,
        phoneBannerAfterBlockMs: phoneShown.at - blockStart,
        phoneBannerAfterLastMessageMs: phoneShown.at - phoneLast,
        tvBannerAfterBlockMs: tvShown.at - blockStart,
        tvBannerAfterLastMessageMs: tvShown.at - tvLast,
        texts,
        stillQueued,
        tvHasSecondEarly,
        phoneRecoveredAfterMs: phoneBack.at - unblockAt,
        tvRecoveredAfterMs: tvBack.at - unblockAt,
        phoneNav,
        tvNav,
        proxyLog: proxy.log.map((e) => ({ ...e, t: e.t - blockStart, answeredAt: e.answeredAt ? e.answeredAt - blockStart : undefined })),
        sse: proxy.sse.map((m) => ({ ...m, t: m.t - blockStart })),
        consoleErrors: { phone: phone.consoleErrors, tv: tv.consoleErrors },
      };
      await saveEvidence('reconnect-drop', measured);

      expect(stillQueued).toBe('tracking-queued');
      expect(tvHasSecondEarly).toBe(false);
      // 04 3.10: reconnecting after 35 s without any message (TV level ticks every second)
      expect(measured.tvBannerAfterLastMessageMs, 'TV banner by 35 s after its last message').toBeLessThanOrEqual(35_000 + 2_000);
      expect(measured.tvBannerAfterLastMessageMs).toBeGreaterThanOrEqual(34_000);
      // customer page: the same watchdog drops the stream, then the 2 s banner delay
      expect(measured.phoneBannerAfterLastMessageMs, 'phone banner by watchdog + 2 s').toBeLessThanOrEqual(35_000 + 2_000 + 1_500);
      expect(texts.phone).toMatch(PHONE_BANNER_RE);
      expect(texts.tvTitle).toBe(TV_TITLE);
      expect(texts.tvBody).toMatch(TV_BODY_RE);
      expect(measured.phoneRecoveredAfterMs).toBeLessThanOrEqual(10_000);
      expect(measured.tvRecoveredAfterMs).toBeLessThanOrEqual(10_000);
      expect(phoneNav).toEqual({ marker: true, navigations: 0 });
      expect(tvNav).toEqual({ marker: true, navigations: 0 });
    } finally {
      await proxy.stop();
    }
  });

  test('stream answered HTTP 502, snapshot reachable: the TV shows the banner, turns healthy once polling works, stays healthy, and retries the stream 60 s after polling began', async ({ browser }) => {
    // 6.5 rule 4 / 04 3.11 step 3 on the HTTP-error kind of failure: an error status closes the
    // EventSource (readyState CLOSED), so every reopen is scheduled by sse.js itself. The window
    // is 115 s so a retry that comes later than the 60 s rule is still seen.
    await pm.api.resetLimits();
    const first = await paidOrder(2);
    const proxy: NetProxy = await startNetProxy(pm.server);
    try {
      const tv = await openDevice(browser, 'tv', proxy);
      const tvSse = tv.page.waitForResponse((r) => new URL(r.url()).pathname === '/api/tv/demo/events');
      await tv.page.goto('/tv/demo');
      expect((await tvSse).status()).toBe(200);
      await expect(tv.page.locator('#tv-stage')).toHaveAttribute('data-conn', 'healthy');
      await expect(tv.page.locator('#tv-prep-list')).toContainText(first.code);
      const tvReloaded = await markNoReload(tv.page);
      const sseStates = await recordConnectionStates(tv.page);

      const cutAt = Date.now();
      proxy.setMode('fail-events');
      const levels = await sampleTvLevels(tv, cutAt + 115_000);
      const attempts = proxy.log
        .filter((e) => e.t >= cutAt && e.path === '/api/tv/demo/events')
        .map((e) => e.t - cutAt)
        .filter((t, i, all) => i === 0 || t - all[i - 1] >= 1_000);
      const polls = proxy.log.filter((e) => e.t >= cutAt && e.path === '/api/tv/demo/snapshot').map((e) => e.t - cutAt);
      const states = (await sseStates()).map((s) => ({ ms: s.t - cutAt, state: s.state }));
      const tvNav = await tvReloaded();
      await snap(tv.page, GROUP, 'reconnect-502-tv-polling');

      const lv = levels.map((l) => ({ ms: l.t - cutAt, level: l.level }));
      const run = steadyRunStart(polls, 6_500);
      const downAt = lv.find((l) => l.level !== 'healthy')?.ms ?? null;
      const backAt = downAt === null ? null : (lv.find((l) => l.ms > downAt && l.level === 'healthy')?.ms ?? null);
      const relapses = backAt === null ? [] : lv.filter((l) => l.ms > backAt && l.level !== 'healthy').map((l) => l.ms);
      const pollingBegan = states.find((s) => s.state === 'polling')?.ms ?? null;
      const retriesAfterPolling = pollingBegan === null ? [] : attempts.filter((t) => t > pollingBegan + 1_000);
      const measured = {
        streamAttemptsMs: attempts,
        streamAttemptGapsMs: gaps(attempts),
        snapshotRequestsMs: polls,
        pollingRunStartMs: run,
        sseStates: states,
        pollingBeganMs: pollingBegan,
        retriesAfterPollingMs: retriesAfterPolling,
        firstRetryAfterPollingGapMs: pollingBegan !== null && retriesAfterPolling.length ? retriesAfterPolling[0] - pollingBegan : null,
        tvDownAtMs: downAt,
        tvHealthyAgainAtMs: backAt,
        tvRelapsesMs: relapses,
        levels: lv.map((l) => ({ s: Math.round(l.ms / 1000), level: l.level })),
        tvNav,
        consoleErrors: tv.consoleErrors,
      };
      await saveEvidence('reconnect-stream-502', measured);

      // 04 3.10: reconnecting at the EventSource error
      expect(downAt, JSON.stringify(measured.levels)).not.toBeNull();
      expect(downAt!).toBeLessThanOrEqual(3_000);
      // polling: one snapshot every 5 s from 30 s at the latest (3 failed opens come earlier)
      expect(run, `TV snapshot requests ${JSON.stringify(polls)}`).not.toBeNull();
      expect(run!).toBeLessThanOrEqual(31_000);
      // 04 3.11 step 3: while polling succeeds the TV is healthy (no banner), to the end
      expect(lv.filter((l) => l.ms >= run! + 1_500).every((l) => l.level === 'healthy'), JSON.stringify(measured.levels)).toBe(true);
      expect(tvNav).toEqual({ marker: true, navigations: 0 });
      // no flicker: once healthy again it stays healthy (the banner does not come back)
      expect.soft(relapses, `TV not healthy again after it recovered at ${backAt} ms: ${JSON.stringify(measured.levels)}`).toEqual([]);
      // 6.5 rule 4: "TV retries SSE every 60 s while polling works"
      expect.soft(retriesAfterPolling.length, `stream attempts ${JSON.stringify(attempts)}, polling began ${pollingBegan} ms`).toBeGreaterThan(0);
      expect.soft(measured.firstRetryAfterPollingGapMs ?? -1, `first stream retry after polling began (ms): ${JSON.stringify(attempts)} vs ${pollingBegan}`).toBeGreaterThanOrEqual(57_000);
      expect.soft(measured.firstRetryAfterPollingGapMs ?? -1, `first stream retry after polling began (ms): ${JSON.stringify(attempts)} vs ${pollingBegan}`).toBeLessThanOrEqual(63_000);
    } finally {
      await proxy.stop();
    }
  });

  test('stream path reset, snapshot reachable: polling every 5 s keeps phone C6 and TV current with no TV banner, and the TV retries the stream only every 60 s', async ({ browser }) => {
    await pm.api.resetLimits();
    const first = await paidOrder(9);
    const dapur = await kitchen(browser);
    const proxy: NetProxy = await startNetProxy(pm.server);
    try {
      const { phone, tv } = await openPhoneAndTv(browser, proxy, first.token, first.code);
      const phoneReloaded = await markNoReload(phone.page);
      const tvReloaded = await markNoReload(tv.page);
      const tvStates = await recordConnectionStates(tv.page);

      const cutAt = Date.now();
      proxy.setMode('refuse-events');
      const snapshotsAfterCut = (path: string) =>
        proxy.log.filter((e) => e.path === path && e.t >= cutAt && e.method === 'GET').map((e) => e.t);
      const phoneSnapPath = `/api/orders/${first.token}`;
      const tvSnapPath = '/api/tv/demo/snapshot';
      // polling starts after 30 s or 3 failed opens
      const [phonePollStart, tvPollStart] = await Promise.all([
        waitFor(async () => snapshotsAfterCut(phoneSnapPath).length >= 2, 35_000),
        waitFor(async () => snapshotsAfterCut(tvSnapPath).length >= 2, 35_000),
      ]);
      // 04 3.11 step 3: while polling succeeds the TV is healthy (no banner)
      const tvHealthy = await waitFor(async () => (await tv.page.locator('#tv-stage').getAttribute('data-conn')) === 'healthy', 15_000)
        .then((r) => r.at - cutAt)
        .catch(() => null);
      const tvLevelWhilePolling = await tv.page.locator('#tv-stage').getAttribute('data-conn');
      const tvBannerWhilePolling = await tv.page.locator('#tv-banner').isVisible();
      await snap(tv.page, GROUP, 'reconnect-refused-tv-polling');
      await snap(phone.page, GROUP, 'reconnect-refused-phone-polling');

      // a change becomes public; polling alone must bring it within 5 s (+ render slack)
      const t1 = await ticketByCode(dapur, first.code);
      await transition(dapur, t1.order_id, 'queued', 'preparing');
      const publicAt = (await waitFor(async () => (await pm.api.order(first.token)).status === 'preparing', 15_000, 200)).at;
      const phoneShowsAt = (await waitFor(async () => (await phone.page.locator('[data-order-doc]').getAttribute('data-order-state')) === 'tracking-preparing', 12_000)).at;
      const second = await paidOrder(10, 'Air Mineral');
      const paidAt = Date.now();
      const tvShowsAt = (await waitFor(async () => ((await tv.page.locator('#tv-prep-list').textContent()) ?? '').includes(second.code), 12_000)).at;
      const phoneEventsDuringCut = proxy.log.filter((e) => e.t >= cutAt && e.path === `${phoneSnapPath}/events`);
      const tvEventsDuringCut = proxy.log.filter((e) => e.t >= cutAt && e.path === '/api/tv/demo/events');
      const restoredAt = Date.now();
      proxy.setMode('open');
      const phoneLive = await waitFor(hidden(phone.page, '[data-connection-banner]'), 20_000).then((r) => r.at - restoredAt).catch(() => null);
      const phoneNav = await phoneReloaded();
      const tvNav = await tvReloaded();
      const tvSseStates = (await tvStates()).map((st) => ({ ms: st.t - cutAt, state: st.state }));

      const measured = {
        cutAt,
        tvSseStates,
        phoneSnapshotOffsetsMs: snapshotsAfterCut(phoneSnapPath).map((t) => t - cutAt),
        phoneSnapshotGapsMs: gaps(snapshotsAfterCut(phoneSnapPath)),
        tvSnapshotOffsetsMs: snapshotsAfterCut(tvSnapPath).map((t) => t - cutAt),
        tvSnapshotGapsMs: gaps(snapshotsAfterCut(tvSnapPath)),
        phonePollingSeenAfterMs: phonePollStart.at - cutAt,
        tvPollingSeenAfterMs: tvPollStart.at - cutAt,
        tvHealthyAfterCutMs: tvHealthy,
        tvLevelWhilePolling,
        tvBannerWhilePolling,
        phoneShowsChangeAfterPublicMs: phoneShowsAt - publicAt,
        tvShowsNewCodeAfterPaidMs: tvShowsAt - paidAt,
        phoneStreamAttemptsDuringCut: phoneEventsDuringCut.map((e) => ({ t: e.t - cutAt, outcome: e.outcome })),
        tvStreamAttemptsDuringCut: tvEventsDuringCut.map((e) => ({ t: e.t - cutAt, outcome: e.outcome })),
        tvStreamRetryGapsMs: gaps(tvEventsDuringCut.map((e) => e.t)),
        phoneBannerHiddenAfterRestoreMs: phoneLive,
        phoneNav,
        tvNav,
        consoleErrors: { phone: phone.consoleErrors, tv: tv.consoleErrors },
      };
      await saveEvidence('reconnect-stream-refused', measured);

      // polling run: starts by 30 s after the cut (or after 3 failed opens), then every 5 s
      const phoneRun = steadyRunStart(measured.phoneSnapshotOffsetsMs, 6_500);
      const tvRun = steadyRunStart(measured.tvSnapshotOffsetsMs, 6_500);
      expect(phoneRun, `phone snapshot requests ${JSON.stringify(measured.phoneSnapshotOffsetsMs)}`).not.toBeNull();
      expect(tvRun, `TV snapshot requests ${JSON.stringify(measured.tvSnapshotOffsetsMs)}`).not.toBeNull();
      expect(phoneRun!).toBeLessThanOrEqual(31_000);
      expect(tvRun!).toBeLessThanOrEqual(31_000);
      expect(tvHealthy, 'TV healthy while polling succeeds (04 3.11 step 3)').not.toBeNull();
      // 6.5 rule 4 / 04 3.11 step 3: while polling works the TV retries the stream every 60 s.
      // One EventSource retry shows up as a burst of TCP attempts (Chrome retries a reset
      // connection at once), so attempts less than 1 s apart count as one retry.
      const tvRetries = measured.tvStreamAttemptsDuringCut
        .map((a) => a.t)
        .filter((t, i, all) => i === 0 || t - all[i - 1] >= 1_000);
      const pollingBegan = tvSseStates.find((st) => st.state === 'polling')?.ms ?? null;
      const retriesAfterPolling = pollingBegan === null ? [] : tvRetries.filter((t) => t > pollingBegan + 1_000);
      const tooEarly = retriesAfterPolling.filter((t) => t - pollingBegan! < 57_000);
      await saveEvidence('reconnect-stream-refused-tv-retries', {
        tvRetries,
        tvRetryGapsMs: gaps(tvRetries),
        pollingBeganMs: pollingBegan,
        tvHealthyAfterCutMs: tvHealthy,
        retriesAfterPolling,
        retriesWithin57sOfPolling: tooEarly,
        restoredAfterCutMs: restoredAt - cutAt,
      });
      expect(tvBannerWhilePolling).toBe(false);
      expect(measured.phoneShowsChangeAfterPublicMs).toBeLessThanOrEqual(6_500);
      expect(measured.tvShowsNewCodeAfterPaidMs).toBeLessThanOrEqual(6_500);
      expect(phoneLive, 'phone stream back after the path is restored').not.toBeNull();
      expect(phoneNav).toEqual({ marker: true, navigations: 0 });
      expect(tvNav).toEqual({ marker: true, navigations: 0 });
      // 6.5 rule 4 / 04 3.11 step 3: while polling works the TV retries the stream every 60 s.
      // A reset connection is a network error, so Chrome's EventSource retries on its own; one
      // retry shows up as a burst of TCP attempts, counted once (attempts under 1 s apart).
      expect(pollingBegan, JSON.stringify(tvSseStates)).not.toBeNull();
      expect.soft(tooEarly, `TV stream retries within 60 s after polling began at ${pollingBegan} ms (ms after the cut): ${JSON.stringify(tvRetries)}`).toEqual([]);
    } finally {
      await proxy.stop();
    }
  });
});
