/**
 * BUILD_SPEC 13.2 additional scenario "offline page": go offline on the menu, and a navigation
 * gets `/offline` from the service worker with the device history entries (outlet, total, time;
 * at most 3) and no order data (9.5 worker rules, 10.0 history correction, 02 4.4, 06 SEC-61 to 63).
 */
import { expect, test } from '@playwright/test';
import { openDevice, saveJson, snap, tableToken, usePmServer } from '../support';
import { DASHES, GROUP, rupiah } from './extra-b/helpers';

const pm = usePmServer();

test('offline on the menu: /offline lists the last 3 history entries and holds no order data', async ({ browser }) => {
  const api = pm.api;
  // four paid orders whose pages the phone opened (order.js writes { t, n, total, at } on load)
  const placed: Array<{ token: string; total: number; code: string; nickname?: string }> = [];
  const carts = [
    { item: 'Air Mineral', nickname: 'Sari Uji' },
    { item: 'Tahu Crispy' },
    { item: 'Pangsit Goreng' },
    { item: 'Kentang Goreng' },
  ];
  const phone = await openDevice(browser, 'phone', pm.server);
  const p = phone.page;
  for (const c of carts) {
    await api.resetLimits();
    const o = await api.placeOrder({ tableToken: tableToken(pm.fixtures, 5), payment: 'qris', nickname: c.nickname, lines: [{ item: c.item }] });
    const paid = await api.demoSettle(o.public_token);
    placed.push({ token: o.public_token, total: paid.totals.total, code: paid.queue_code!, nickname: c.nickname });
    await p.goto(`/pesanan/${o.public_token}`);
    await expect(p.getByText(paid.queue_code!).filter({ visible: true }).first()).toBeVisible();
  }
  const history = JSON.parse((await p.evaluate(() => localStorage.getItem('pm_history'))) ?? '[]') as Array<{ t: string; total: number }>;
  expect(history.length).toBe(4);

  // the menu, with the service worker active and /offline precached
  const menuUrl = `/q/${tableToken(pm.fixtures, 5)}`;
  await p.goto(menuUrl);
  await expect(p.getByRole('banner')).toContainText('Meja 5');
  await p.waitForFunction(async () => {
    const reg = await navigator.serviceWorker.getRegistration('/');
    return !!reg && !!reg.active && reg.active.state === 'activated';
  });
  await expect
    .poll(() => p.evaluate(async () => !!(await caches.match('/offline'))), { timeout: 10_000 })
    .toBe(true);

  // go offline on the menu: C1 says so within 1 s (02 AC-C1-07)
  await phone.context.setOffline(true);
  await expect(p.getByText('Kamu sedang offline. Kamu masih bisa melihat menu dan mengisi keranjang.')).toBeVisible({ timeout: 1000 });
  await snap(p, GROUP, 'c1-offline-banner');

  // a navigation now: the worker answers with the cached /offline at the same address
  const nav = await p.reload();
  expect(nav?.status()).toBe(200);
  expect(nav?.fromServiceWorker(), 'served by the service worker').toBe(true);
  expect(new URL(p.url()).pathname).toBe(menuUrl);
  await expect(p.getByRole('heading', { level: 1 })).toHaveText('Kamu sedang offline');
  const main = p.locator('main');
  await expect(main).toContainText('Halaman ini butuh internet. Pesanan baru belum bisa dikirim tanpa internet.');
  await expect(main).toContainText('Pesanan terakhir di HP ini');
  await expect(main).toContainText('Status terbaru tampil saat internet tersambung lagi.');
  await expect(p.getByRole('button', { name: 'Muat Ulang Halaman' })).toBeVisible();
  const entries = p.locator('[data-offline-list] li');
  await expect(entries).toHaveCount(3);
  const shown = (await entries.allInnerTexts()).map((t) => t.replace(/\s+/g, ' ').trim());
  // the 3 newest entries, newest first: outlet, total and time only
  const newest = [...placed].reverse().slice(0, 3);
  for (const [i, e] of newest.entries()) {
    expect(shown[i]).toContain('Kantin Demo');
    expect(shown[i]).toContain(rupiah(e.total));
    expect(shown[i]).toMatch(/\d{2}\.\d{2}/);
  }
  await snap(p, GROUP, 'offline-page', { fullPage: true });

  // no order data: no token, queue code, status, item, nickname or order link in the document
  const html = await p.content();
  const leaks: string[] = [];
  for (const o of placed) {
    if (html.includes(o.token)) leaks.push(`token ${o.token}`);
    if (html.includes(o.code)) leaks.push(`queue code ${o.code}`);
    if (o.nickname && html.includes(o.nickname)) leaks.push(`nickname ${o.nickname}`);
  }
  for (const word of ['Air Mineral', 'Tahu Crispy', 'Pangsit Goreng', 'Kentang Goreng', 'Lunas', 'Antre', 'Disiapkan', 'Siap Diambil', 'Menunggu']) {
    if (html.includes(word)) leaks.push(word);
  }
  expect(leaks, 'order data in /offline').toEqual([]);
  await expect(p.locator('a[href^="/pesanan/"], a[href^="/r/"]')).toHaveCount(0);
  expect(DASHES.test(await main.innerText())).toBe(false);
  // nor in what the worker keeps: no order page, receipt or order API in any cache (06 SEC-61)
  const cached = await p.evaluate(async () => {
    const out: string[] = [];
    for (const name of await caches.keys()) {
      for (const req of await (await caches.open(name)).keys()) out.push(`${name} ${new URL(req.url).pathname}`);
    }
    return out;
  });
  expect(cached.filter((c) => /\/pesanan\/|\/r\/|\/api\/orders/.test(c))).toEqual([]);
  const offlineBody = await p.evaluate(async () => (await (await caches.match('/offline'))!.text()));
  for (const o of placed) expect(offlineBody).not.toContain(o.token);

  // other customer navigations fall back the same way; order pages are never served from cache
  await p.goto('/riwayat');
  await expect(p.getByRole('heading', { level: 1 })).toHaveText('Kamu sedang offline');
  const orderNav = await p.goto(`/pesanan/${placed[0].token}`).then(
    (r) => `status ${r?.status()}`,
    (e: Error) => e.message.split('\n')[0],
  );
  expect(orderNav).toMatch(/ERR_INTERNET_DISCONNECTED/);

  // back online, the same address is the menu again
  await phone.context.setOffline(false);
  const back = await p.goto(menuUrl);
  expect(back?.status()).toBe(200);
  await expect(p.getByRole('banner')).toContainText('Meja 5');
  await saveJson(GROUP, 'offline-page', { placed, shown, cached, orderNav });
});

test('the "Muat Ulang Halaman" button of /offline reloads the asked address once online', async ({ browser }) => {
  const phone = await openDevice(browser, 'phone', pm.server);
  const p = phone.page;
  const menuUrl = `/q/${tableToken(pm.fixtures, 6)}`;
  await p.goto(menuUrl);
  await p.waitForFunction(async () => {
    const reg = await navigator.serviceWorker.getRegistration('/');
    return !!reg && !!reg.active && reg.active.state === 'activated';
  });
  await expect.poll(() => p.evaluate(async () => !!(await caches.match('/offline'))), { timeout: 10_000 }).toBe(true);
  await phone.context.setOffline(true);
  await p.reload();
  await expect(p.getByRole('heading', { level: 1 })).toHaveText('Kamu sedang offline');
  // with no history on this device the list stays hidden
  await expect(p.locator('[data-offline-list]')).toBeHidden();
  await phone.context.setOffline(false);
  await Promise.all([p.waitForEvent('load'), p.getByRole('button', { name: 'Muat Ulang Halaman' }).click()]);
  await expect(p.getByRole('banner')).toContainText('Meja 6');
  expect(new URL(p.url()).pathname).toBe(menuUrl);
});
