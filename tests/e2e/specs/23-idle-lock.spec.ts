/**
 * BUILD_SPEC 13.2 additional, idle lock: "with a bill open in the panel, advance the browser
 * clock (Playwright `page.clock`) and the server clock together by 16 min so the background
 * re-holds really run: the overlay appears at 15 min and keeps the open bill, the bill expires
 * 5 min after its last hold, "Keluar" works from the overlay; kitchen not locked".
 *
 * Spec read for these checks: 3.4.4 timers (cashier hold: opening sets `payment_expires_at =
 * max(current, now + 5 min)`, re-holds every 120 s as background requests for at most 15 min
 * after opening, so an unattended open bill still locks the screen and expires at most 5 min
 * after its last hold; staff session idle lock 15 min after the last user-initiated request,
 * kitchen exempt), 4.7 (idle activity: holds, polls and `X-PM-Background: 1` requests never
 * refresh `last_seen_at`; a locked session answers 401 `SESSION_LOCKED`; logout works from a
 * locked screen, `Clear-Site-Data: "cache"`), 5.4 (hold route), 5.8 `SESSION_LOCKED` (C-18),
 * 6.4 staff stream `session.ended` `locked`, 10.2 S1 (lock overlay keeps the page, "Keluar"
 * works from it) and S2 (re-hold rule), D-13, D-58, 06 SEC-40.
 *
 * The bill is opened 25 minutes into its 30-minute life, so the hold deadline (last hold + 5 min)
 * is later than the bill's own deadline and "expires 5 min after its last hold" is observable;
 * with a fresh bill its 30-minute deadline would hide what the holds do.
 */
import { expect, test } from '@playwright/test';
import type { Request } from '@playwright/test';
import {
  DEMO_STAFF,
  advanceClocks,
  installClock,
  loginStaff,
  openDevice,
  snap,
  tableToken,
  usePmServer,
} from '../support';
import { GROUP, dbRows, saveEvidence, sleep, waitFor } from './extra-a/common';

const pm = usePmServer();

const C18 = 'Layar dikunci karena tidak ada aktivitas selama 15 menit. Keranjang dan tagihan yang sedang dibuka tetap tersimpan. Masukkan PIN untuk lanjut.';
const MIN = 60_000;

interface HoldRecord {
  wall: number;
  background: string | undefined;
  status?: number;
  expiresAt?: number;
}

test.describe('13.2 additional: idle lock with a bill open', () => {
  test('re-holds run, the overlay appears at 15 min and keeps the bill, the bill expires 5 min after its last hold, Keluar works; the kitchen stays unlocked', async ({ browser }) => {
    await pm.api.resetLimits();
    // a customer cash bill, 25 minutes old when the cashier opens it
    const created = await pm.api.placeOrder({ tableToken: tableToken(pm.fixtures, 3), payment: 'cash', lines: [{ item: 'Es Teh Manis' }] });
    const bill = created.order.bill!;
    const token = created.public_token;
    const billCreatedExpiry = bill.expires_at;
    // a paid order for the kitchen to act on at the end
    const kitchenOrder = await pm.api.placeOrder({ tableToken: tableToken(pm.fixtures, 4), payment: 'qris', lines: [{ item: 'Air Mineral' }] });
    const kitchenPaid = await pm.api.demoSettle(kitchenOrder.public_token);
    await pm.api.advanceClock({ minutes: 25 });

    // kitchen device: clock installed, logged in, board open (no idle lock for kitchen)
    const kitchen = await openDevice(browser, 'kitchen', pm.server);
    await installClock(kitchen.page, pm.api);
    const dapur = await loginStaff(kitchen.context, pm.server, DEMO_STAFF.kitchen);
    await kitchen.page.goto('/staff/antrean');
    const boardTicket = (await dapur.get<{ queued: Array<{ order_id: string; queue_code: string }> }>('/api/staff/queue', { background: true }))
      .queued.find((t) => t.queue_code === kitchenPaid.queue_code)!;
    const kitchenTicket = kitchen.page.locator(`article.ticket[data-order-id="${boardTicket.order_id}"]`);
    await expect(kitchenTicket).toBeVisible();

    // cashier device: clock installed before the page loads
    const desk = await openDevice(browser, 'cashier', pm.server);
    await installClock(desk.page, pm.api);
    const kasir = await loginStaff(desk.context, pm.server, DEMO_STAFF.cashier);
    const holds: HoldRecord[] = [];
    const holdReqs = new Map<Request, HoldRecord>();
    desk.page.on('request', (r) => {
      if (/\/api\/staff\/bills\/[^/]+\/hold$/.test(new URL(r.url()).pathname)) {
        const rec: HoldRecord = { wall: Date.now(), background: r.headers()['x-pm-background'] };
        holds.push(rec);
        holdReqs.set(r, rec);
      }
    });
    desk.page.on('response', async (res) => {
      const rec = holdReqs.get(res.request());
      if (!rec) return;
      rec.status = res.status();
      const body = (await res.json().catch(() => null)) as { expires_at?: number } | null;
      rec.expiresAt = body?.expires_at;
    });
    await desk.page.goto('/staff/kasir');
    await expect(desk.page.locator('#pm-lock')).toBeHidden();

    // open the bill in the panel (a user action), type the money received
    const lookup = desk.page.waitForResponse((r) => new URL(r.url()).pathname === `/api/staff/bills/${encodeURIComponent(bill.display_code)}` || new URL(r.url()).pathname === `/api/staff/bills/${bill.display_code}`);
    await desk.page.getByLabel('Pindai atau ketik kode tagihan').fill(bill.display_code);
    await desk.page.getByLabel('Pindai atau ketik kode tagihan').press('Enter');
    expect((await lookup).status()).toBe(200);
    const panel = desk.page.locator('#ks-bill');
    await expect(panel).toContainText(bill.display_code);
    await waitFor(async () => holds.length >= 1 && holds[0].status === 200, 10_000);
    const userAt = await pm.api.serverNow(); // the lookup was the last user-initiated request
    const amount = desk.page.locator('#ks-amount'); // "Uang diterima" of the bill panel (the Bungkus tab has its own)
    await amount.fill('50000');
    await expect(desk.page.locator('#ks-pay')).toContainText('Kembalian');
    const panelBefore = (await panel.innerText()).replace(/\s+/g, ' ').trim();
    const amountBefore = await amount.inputValue(); // the money field formats it (Rp thousands)
    const staffId = kasir.login.staff.staff_id;
    const lastSeen = () => dbRows<{ last_seen_at: number }>(pm.server.dbPath, 'SELECT last_seen_at FROM staff_sessions WHERE staff_id = ? AND revoked_at IS NULL ORDER BY created_at DESC LIMIT 1', staffId)[0]?.last_seen_at;
    const lastSeenAtOpen = lastSeen();
    await snap(desk.page, GROUP, 'idle-bill-open');

    // 14 minutes together: re-holds at 2, 4, ..., 14 min; no lock yet
    await advanceClocks(pm.api, [desk.page, kitchen.page], { minutes: 14 });
    await sleep(1_500);
    const at14 = {
      overlay: await desk.page.locator('#pm-lock').isVisible(),
      me: (await kasir.raw('GET', '/api/staff/me', undefined, { background: true })).status(),
      lastSeen: lastSeen(),
      serverNow: await pm.api.serverNow(),
    };
    await snap(desk.page, GROUP, 'idle-14-min');

    // the 15th minute: the lock overlay appears
    const step15 = Date.now();
    await advanceClocks(pm.api, [desk.page, kitchen.page], { minutes: 1 });
    const meAt15 = await kasir.raw('GET', '/api/staff/me', undefined, { background: true });
    const meAt15Body = (await meAt15.json().catch(() => ({}))) as { error?: { code?: string; message?: string } };
    const overlayShown = await waitFor(async () => desk.page.locator('#pm-lock').isVisible(), 20_000).catch(() => null);
    const lockServerNow = await pm.api.serverNow();
    const overlay = desk.page.locator('#pm-lock');
    const overlayText = ((await overlay.textContent().catch(() => '')) ?? '').replace(/\s+/g, ' ').trim();
    const panelUnderLock = (await panel.innerText()).replace(/\s+/g, ' ').trim();
    const amountUnderLock = await amount.inputValue();
    await snap(desk.page, GROUP, 'idle-15-min-locked');

    // on to 16 minutes, then until the hold deadline passes
    await advanceClocks(pm.api, [desk.page, kitchen.page], { minutes: 1 });
    const okHolds = holds.filter((h) => h.status === 200 && typeof h.expiresAt === 'number');
    const lastHold = okHolds[okHolds.length - 1];
    const deadline = (await pm.api.order(token)).bill?.expires_at ?? NaN;
    const toBeforeDeadline = deadline - 30_000 - (await pm.api.serverNow());
    await advanceClocks(pm.api, [desk.page, kitchen.page], { ms: Math.max(0, Math.round(toBeforeDeadline)) }, { stepMs: MIN });
    await pm.api.runJobs('sweep_expired');
    const beforeDeadline = await pm.api.order(token);
    await advanceClocks(pm.api, [desk.page, kitchen.page], { ms: 60_000 });
    await pm.api.runJobs('sweep_expired');
    const afterDeadline = await pm.api.order(token);
    const clocksStoppedAt = Date.now();
    const overlayStill = await overlay.isVisible();
    await snap(desk.page, GROUP, 'idle-bill-expired-still-locked');

    // kitchen: never locked, still acts on a tap after the same 20 idle minutes
    const kitchenOverlay = await kitchen.page.locator('#pm-lock').isVisible();
    const kitchenMe = (await dapur.raw('GET', '/api/staff/me', undefined, { background: true })).status();
    // Every 60 s page-clock step outran the 15 s pings, so the board's stream watchdog dropped
    // the stream on each step (fake time, no real outage). Once the clocks stop jumping the board
    // must reconnect by itself; it refuses taps while offline (antrean.js online()).
    const boardBack = await waitFor(async () => !(await kitchen.page.locator('#kb-offline').isVisible()) && (await kitchen.page.locator('[data-connection-banner]').first().isHidden().catch(() => true)), 30_000)
      .then((r) => r.at)
      .catch(() => null);
    const boardOfflineNote = await kitchen.page.locator('#kb-offline').isVisible();
    const transitionResponse = kitchen.page.waitForResponse((r) => /\/api\/staff\/orders\/[^/]+\/transition$/.test(new URL(r.url()).pathname));
    await kitchenTicket.getByRole('button', { name: 'Mulai Siapkan' }).click();
    const kitchenTransition = (await transitionResponse).status();
    await snap(kitchen.page, GROUP, 'idle-kitchen-after-20-min');

    // "Keluar" from the overlay ends the locked session
    const sessionsBefore = dbRows(pm.server.dbPath, 'SELECT count(*) AS n FROM staff_sessions WHERE staff_id = ?', staffId);
    const logoutResponse = desk.page.waitForResponse((r) => new URL(r.url()).pathname === '/staff/logout');
    await overlay.getByRole('button', { name: 'Keluar' }).click();
    const logout = await logoutResponse;
    const logoutHeaders = await logout.allHeaders();
    await desk.page.waitForURL(/\/staff\/login/);
    const meAfterLogout = (await kasir.raw('GET', '/api/staff/me', undefined, { background: true })).status();
    const sessionsAfter = dbRows(pm.server.dbPath, 'SELECT count(*) AS n FROM staff_sessions WHERE staff_id = ?', staffId);
    await snap(desk.page, GROUP, 'idle-after-keluar');

    const holdTimes = okHolds.map((h) => ({
      minutesAfterOpen: Math.round(((h.expiresAt! - 5 * MIN) - (okHolds[0].expiresAt! - 5 * MIN)) / 1000) / 60,
      background: h.background ?? null,
      expiresAt: h.expiresAt,
    }));
    const measured = {
      bill: { display_code: bill.display_code, createdExpiry: billCreatedExpiry },
      userAt,
      lastSeenAtOpen,
      at14,
      lockAfterStepMs: overlayShown ? overlayShown.at - step15 : null,
      lockServerMinutesAfterUser: (lockServerNow - userAt) / MIN,
      meAt15: { status: meAt15.status(), code: meAt15Body.error?.code, message: meAt15Body.error?.message },
      overlayText,
      panelBefore,
      panelUnderLock,
      amountBefore,
      amountUnderLock,
      holds: holds.map((h) => ({ ...h, wall: h.wall - holds[0].wall })),
      holdTimes,
      lastHoldExpiresAt: lastHold?.expiresAt,
      snapshotDeadline: deadline,
      beforeDeadline: { status: beforeDeadline.status, payment_status: beforeDeadline.payment_status },
      afterDeadline: { status: afterDeadline.status, cancelled_by: afterDeadline.cancelled_by, cancelled_at: afterDeadline.cancelled_at },
      overlayStill,
      kitchen: { overlay: kitchenOverlay, me: kitchenMe, transition: kitchenTransition },
      kitchenBoardBackAfterClocksMs: boardBack === null ? null : boardBack - clocksStoppedAt,
      kitchenBoardOfflineNote: boardOfflineNote,
      // allHeaders(): headers() leaves out some security headers (Playwright docs)
      logout: { status: logout.status(), clearSiteData: logoutHeaders['clear-site-data'] ?? null, location: logoutHeaders.location ?? null },
      meAfterLogout,
      sessionsBefore,
      sessionsAfter,
      consoleErrors: { kasir: desk.consoleErrors, kitchen: kitchen.consoleErrors },
    };
    await saveEvidence('idle-lock', measured);

    // re-holds really ran: every 120 s for 14 minutes, as background requests. The server time
    // of a hold (its expires_at minus 5 min) also contains the real seconds each clock step took
    // (about 0.5 s per minute step), so the minutes are compared rounded.
    expect(holdTimes.map((h) => Math.round(h.minutesAfterOpen))).toEqual([0, 2, 4, 6, 8, 10, 12, 14]);
    expect(holdTimes.slice(1).every((h) => h.background === '1'), 'every re-hold carries X-PM-Background: 1').toBe(true);
    // ... and never refreshed the idle timer
    expect(at14.lastSeen).toBe(lastSeenAtOpen);
    expect(at14.overlay, 'no overlay at 14 minutes').toBe(false);
    expect(at14.me).toBe(200);
    // at 15 minutes: SESSION_LOCKED and the C-18 overlay, the bill still in the panel
    expect(measured.meAt15).toEqual({ status: 401, code: 'SESSION_LOCKED', message: C18 });
    expect(overlayShown, 'lock overlay shown after the 15th minute').not.toBeNull();
    expect(measured.lockAfterStepMs!).toBeLessThanOrEqual(16_000);
    expect(overlayText).toContain('Layar dikunci');
    expect(overlayText).toContain(C18);
    expect(overlayText).toContain('Buka dengan PIN');
    expect(overlayText).toContain('Keluar');
    // the same bill, lines and total stay in the panel; only its live "Sisa n mnt" moves on
    const steady = (t: string) => t.replace(/Sisa \d+ mnt/, 'Sisa n mnt');
    expect(steady(panelUnderLock)).toBe(steady(panelBefore));
    expect(panelUnderLock).toContain(bill.display_code);
    expect(amountBefore).toBe('50.000');
    expect(amountUnderLock).toBe(amountBefore);
    // the bill expires 5 minutes after its last hold (the 14-minute one), not later
    expect(deadline).toBe(lastHold.expiresAt);
    // (14 clock steps also took a few real seconds on the server clock, see above)
    expect(Math.abs(deadline - (okHolds[0].expiresAt! + 14 * MIN))).toBeLessThanOrEqual(15_000);
    expect(deadline).toBeGreaterThan(billCreatedExpiry);
    expect(beforeDeadline.status).toBe('pending_payment');
    expect(afterDeadline.status).toBe('cancelled');
    expect(afterDeadline.cancelled_by).toBe('system');
    expect(overlayStill).toBe(true);
    // kitchen not locked
    expect(measured.kitchen).toEqual({ overlay: false, me: 200, transition: 200 });
    // "Keluar" from the overlay
    expect(logout.status()).toBe(303);
    expect(measured.logout.clearSiteData).toBe('"cache"');
    expect(meAfterLogout).toBe(401);
    expect(desk.page.url()).toMatch(/\/staff\/login/);
  });
});
