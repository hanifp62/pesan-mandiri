/**
 * BUILD_SPEC 13.2 additional scenario "TV sound test": "Tes Suara di TV" (10.2 S8, D-45) answers
 * with `delivered_to` = the TV streams open for the outlet at that moment (4.2 `tv_test_voice`,
 * 6.3 `tv_streams`), and every open TV receives `tv.test` and speaks its constant sentence
 * (6.4, 11.4, 04 6.1) or, when its sound is still locked, says so on screen.
 *
 * TV pages run with a speech and stream spy (extra-b/helpers.ts `tvSpyInit`): headless Chrome has
 * no Indonesian voice, so without it the announcer would fall back to chimes and prove nothing.
 */
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import {
  DEMO_STAFF,
  fixtureStaff,
  loginStaff,
  openDevice,
  openStaffDevice,
  saveJson,
  snap,
  tableToken,
  usePmServer,
} from '../support';
import type { Device } from '../support';
import { GROUP, readTvSpy, tvSpyInit } from './extra-b/helpers';

const pm = usePmServer();

const TEST_SENTENCE = 'Tes suara pengumuman. Nomor antrean A nol, pesanan siap diambil.';
const LOCKED_TOAST = 'Tes suara dari kasir diterima, tetapi suara layar ini belum aktif. Tekan OK di remote atau klik layar sekali.';

async function openTv(browser: Parameters<typeof openDevice>[0], slug: string): Promise<Device> {
  const tv = await openDevice(browser, 'tv', pm.server);
  await tv.context.addInitScript(tvSpyInit);
  await tv.page.goto(`/tv/${slug}`);
  // the stream is open on the server once the browser saw its `open`
  await expect.poll(async () => (await readTvSpy(tv.page)).sse.opens).toBeGreaterThan(0);
  return tv;
}

async function activate(page: Page): Promise<void> {
  await page.getByRole('button', { name: 'Aktifkan Suara' }).click();
  await expect(page.locator('[data-sound]')).toHaveAttribute('data-sound', 'active');
  // the unlock confirmation is spoken first (04 4.2); wait for it so it is not counted as the test
  await expect.poll(async () => (await readTvSpy(page)).spoken).toContain('Suara pengumuman aktif.');
}

test('Tes Suara di TV: delivered_to equals the open TV pages of the outlet, each TV speaks or says it is locked', async ({ browser }) => {
  const owner = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.owner);
  const page = owner.page;
  await page.goto('/staff/pengaturan');
  const testButton = page.getByRole('button', { name: 'Tes Suara di TV' });
  await expect(testButton).toBeVisible();
  const toast = page.locator('#toast-region');
  const press = async () => {
    await pm.api.resetLimits(); // `TvTest` allows 1 per 10 s per outlet (4.5)
    const res = page.waitForResponse((r) => r.url().endsWith('/api/admin/tv/test-voice'));
    await testButton.click();
    const r = await res;
    expect(r.status()).toBe(200);
    return ((await r.json()) as { delivered_to: number }).delivered_to;
  };

  // no TV open: 0 and the S8 copy for it
  expect(await press()).toBe(0);
  await expect(toast).toContainText('Tidak ada layar antrean yang terhubung.');

  // three TVs of the demo outlet, plus streams that must not count: another outlet's TV, a
  // customer menu (menu stream) and the kitchen board (staff stream)
  const tvs = [await openTv(browser, 'demo'), await openTv(browser, 'demo'), await openTv(browser, 'demo')];
  const otherTv = await openTv(browser, 'uji-b');
  const phone = await openDevice(browser, 'phone', pm.server);
  await phone.page.goto(`/q/${tableToken(pm.fixtures, 5)}`);
  const kitchen = await openStaffDevice(browser, 'kitchen', pm.server, DEMO_STAFF.kitchen);
  await kitchen.page.goto('/staff/antrean');
  await expect(kitchen.page.getByRole('heading', { level: 1 })).toBeVisible();

  for (const tv of tvs) await expect(tv.page.locator('[data-sound]')).toHaveAttribute('data-sound', 'locked');
  await activate(tvs[0].page);
  await activate(tvs[1].page);
  const spokenBefore = await Promise.all(tvs.map(async (tv) => (await readTvSpy(tv.page)).spoken.length));

  const delivered = await press();
  expect(delivered, 'delivered_to = 3 open TV pages of the demo outlet').toBe(3);
  await expect(toast).toContainText('Terkirim ke 3 layar antrean.');
  await snap(page, GROUP, 's8-tv-test-sent-3');

  // every demo TV received exactly one tv.test; the other outlet's TV none
  for (const tv of tvs) await expect.poll(async () => (await readTvSpy(tv.page)).sse.tvTest).toBe(1);
  expect((await readTvSpy(otherTv.page)).sse.tvTest).toBe(0);
  // the two unlocked TVs speak the 11.4 test sentence once; the locked one says so on screen
  for (const i of [0, 1]) {
    await expect.poll(async () => (await readTvSpy(tvs[i].page)).spoken.slice(spokenBefore[i])).toEqual([TEST_SENTENCE]);
  }
  await expect(tvs[2].page.getByText(LOCKED_TOAST).first()).toBeVisible();
  expect((await readTvSpy(tvs[2].page)).spoken).toEqual([]);
  await snap(tvs[0].page, GROUP, 'd1-tv-test-active');
  await snap(tvs[2].page, GROUP, 'd1-tv-test-locked');
  const spies = await Promise.all([...tvs, otherTv].map((tv) => readTvSpy(tv.page)));

  // a TV page that closes is no longer counted
  await tvs[2].close();
  await pm.api.resetLimits();
  await expect
    .poll(async () => {
      await pm.api.resetLimits();
      const r = await owner.session.post<{ delivered_to: number }>('/api/admin/tv/test-voice');
      return r.delivered_to;
    }, { timeout: 15_000 })
    .toBe(2);
  // a TV that navigated away is not counted either
  await tvs[1].page.goto('about:blank');
  await expect
    .poll(async () => {
      await pm.api.resetLimits();
      return (await owner.session.post<{ delivered_to: number }>('/api/admin/tv/test-voice')).delivered_to;
    }, { timeout: 15_000 })
    .toBe(1);

  // 4.5: a second test inside 10 s is refused; 4.7: a manager may test, a cashier may not
  await pm.api.resetLimits();
  expect((await owner.session.raw('POST', '/api/admin/tv/test-voice')).status()).toBe(200);
  const again = await owner.session.raw('POST', '/api/admin/tv/test-voice');
  expect(again.status()).toBe(429);
  expect(((await again.json()) as { error?: { code?: string } }).error?.code).toBe('RATE_LIMITED');
  await pm.api.resetLimits();
  const mgrCtx = await browser.newContext({ baseURL: pm.server.url });
  const manager = await loginStaff(mgrCtx, pm.server, fixtureStaff(pm.fixtures, 'MANAGERA'));
  const byManager = await manager.post<{ delivered_to: number }>('/api/admin/tv/test-voice');
  expect(byManager.delivered_to).toBe(1);
  const kasirCtx = await browser.newContext({ baseURL: pm.server.url });
  const kasir = await loginStaff(kasirCtx, pm.server, DEMO_STAFF.cashier);
  await pm.api.resetLimits();
  expect((await kasir.raw('POST', '/api/admin/tv/test-voice')).status()).toBe(403);
  await mgrCtx.close();
  await kasirCtx.close();
  await saveJson(GROUP, 'tv-sound-test', { delivered, spies, managerDelivered: byManager.delivered_to });
});
