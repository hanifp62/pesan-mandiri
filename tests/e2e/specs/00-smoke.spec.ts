/**
 * Smoke check of the WP-QA harness (BUILD_SPEC 12.9, 13.2): the release server starts with the
 * 13.2 configuration and a fresh data directory, the fixtures and test hooks answer, and the
 * phone, cashier and TV devices open their first screens as separate contexts of one test.
 * Evidence: tests/e2e/evidence/smoke/.
 */
import { expect, test } from '@playwright/test';
import {
  DEMO_STAFF,
  loginStaff,
  openDevice,
  readCsrfToken,
  saveJson,
  snap,
  tableToken,
  usePmServer,
} from '../support';

const GROUP = 'smoke';
const pm = usePmServer();

test('the server runs the 13.2 configuration and its fixtures and test hooks answer', async () => {
  const { server, api, fixtures } = pm;
  expect(server.env).toMatchObject({
    POS_ENV: 'test',
    POS_DEMO: 'true',
    POS_TEST_FIXTURES: 'true',
    POS_PAYMENT_MODE: 'simulator',
  });

  const health = await api.raw('GET', '/healthz');
  expect(health.status()).toBe(200);
  expect((await health.text()).trim()).toBe('ok');

  expect(fixtures.outlet_a).toBe('demo');
  expect(fixtures.outlet_b).toBe('uji-b');
  expect(fixtures.tables_a.map((t) => t.number)).toEqual([1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
  expect(fixtures.staff.map((s) => s.staff_code)).toEqual(['OWNERA', 'MANAGERA', 'KASIRA', 'KASIR2A', 'DAPURA', 'KASIRB']);

  // the JSON log of this start: one bind, one demo seed, and a demo link to the same Meja 5 token
  expect(server.logEvents('listening')).toHaveLength(1);
  expect(server.logEvents('demo_seeded')).toHaveLength(1);
  const links = server.logEvents('demo_link').map((l) => l.url);
  expect(links).toContain(`${server.url}/q/${tableToken(fixtures, 5)}`);

  // test hooks (5.7): the clock moves forward by the advance, jobs and limits answer 204
  const before = await api.serverNow();
  await api.advanceClock({ minutes: 2 });
  expect((await api.serverNow()) - before).toBeGreaterThanOrEqual(120_000);
  await api.runJobs();
  await api.runJobs('purge_pii');
  await api.resetLimits();
});

test('phone, cashier and TV open their first screens as contexts of one test', async ({ browser }) => {
  const { server, fixtures } = pm;
  const meja5 = `/q/${tableToken(fixtures, 5)}`;
  const consoleErrors: Record<string, string[]> = {};

  await test.step('phone: the Meja 5 table QR link shows "Meja 5" at first paint', async () => {
    // first paint is the server-rendered document: with scripts off it must already say "Meja 5"
    const firstPaint = await openDevice(browser, 'phone', server, { javaScriptEnabled: false });
    const res = await firstPaint.page.goto(meja5);
    expect(res?.status()).toBe(200);
    await expect(firstPaint.page.getByRole('banner')).toContainText('Meja 5');
    await snap(firstPaint.page, GROUP, 'phone-meja-5-first-paint');
    await firstPaint.close();

    const phone = await openDevice(browser, 'phone', server);
    await phone.page.goto(meja5);
    await expect(phone.page.getByRole('banner')).toContainText('Meja 5');
    await snap(phone.page, GROUP, 'phone-meja-5');
    consoleErrors.phone = [...phone.consoleErrors];
    await phone.close();
  });

  await test.step('cashier: the demo cashier logs in and opens /staff/kasir', async () => {
    const cashier = await openDevice(browser, 'cashier', server);
    const session = await loginStaff(cashier.context, server, DEMO_STAFF.cashier);
    expect(session.login.staff.role).toBe('cashier');
    expect(session.login.redirect_to).toBe('/staff/kasir');
    const res = await cashier.page.goto('/staff/kasir');
    expect(res?.status()).toBe(200);
    await expect(cashier.page).toHaveURL(`${server.url}/staff/kasir`);
    await expect(cashier.page.getByRole('heading', { level: 1, name: 'Kasir' })).toBeVisible();
    expect(await readCsrfToken(cashier.page)).toBe(session.csrfToken);
    await snap(cashier.page, GROUP, 'cashier-kasir');
    consoleErrors.cashier = [...cashier.consoleErrors];
    await cashier.close();
  });

  await test.step('tv: the queue screen of the demo outlet opens', async () => {
    const tv = await openDevice(browser, 'tv', server);
    const res = await tv.page.goto(`/tv/${fixtures.outlet_a}`);
    expect(res?.status()).toBe(200);
    await expect(tv.page.getByRole('heading', { level: 1, name: 'Kantin Demo' })).toBeVisible();
    await snap(tv.page, GROUP, 'tv-demo');
    consoleErrors.tv = [...tv.consoleErrors];
    await tv.close();
  });

  // recorded for the report, asserted by the scenario specs
  await saveJson(GROUP, 'console-errors', consoleErrors);
});
