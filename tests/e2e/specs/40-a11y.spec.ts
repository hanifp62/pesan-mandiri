/**
 * BUILD_SPEC 13.4 accessibility, part 1: axe-core (WCAG 2.2 AA tags wcag2a, wcag2aa, wcag21a,
 * wcag21aa, wcag22aa) on every page and major state: C0 to C10 (C7 variants), S0, S1 lock,
 * S2 to S8 (S4 dark and light), D1. Zero serious or critical violations per state.
 *
 * Each test builds its states through the real API (13.2 configuration, simulator) and scans
 * them with `scan()` (specs/a11y-perf/lib.ts): one soft assertion per state, so a test reports
 * every failing state, and evidence/a11y-perf/axe-<state>.{json,jpg} for each one.
 */
import * as child from 'node:child_process';
import { expect, test } from '@playwright/test';
import {
  DEMO_STAFF,
  advanceClocks,
  findItem,
  installClock,
  fixtureStaff,
  openDevice,
  openStaffDevice,
  saveJson,
  tableToken,
  usePmServer,
} from '../support';
import {
  GROUP,
  billOf,
  order,
  orderPath,
  paidQris,
  payCash,
  releaseHolds,
  scan,
  settle,
  staffApi,
  step,
  ticketOf,
} from './a11y-perf/lib';

const pm = usePmServer();

test('C0 and C1: landing, table and counter menus, paused menu, 404 and 410 pages', async ({ browser }) => {
  const phone = await openDevice(browser, 'phone', pm.server);
  const page = phone.page;

  await page.goto('/');
  await scan(page, 'C0-landing');

  await page.goto(`/q/${tableToken(pm.fixtures, 5)}`);
  await expect(page.getByRole('banner')).toContainText('Meja 5');
  await scan(page, 'C1-menu-table');

  await page.goto('/o/demo');
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await scan(page, 'C1-menu-counter');

  const res404 = await page.goto('/q/AAAAAAAAAAAAAAAA');
  expect(res404?.status()).toBe(404);
  await scan(page, 'C0-404-unknown-token');

  const owner = await staffApi(browser, pm, DEMO_STAFF.owner);
  const meja9 = pm.fixtures.tables_a.find((t) => t.number === 9)!;
  await owner.post(`/api/admin/tables/${meja9.id}/regenerate-token`, {});
  const res410 = await page.goto(`/q/${meja9.token}`);
  expect(res410?.status()).toBe(410);
  await scan(page, 'C0-410-revoked');

  await owner.post('/api/admin/outlet/pause', { paused: true, minutes: 15 });
  await page.goto(`/q/${tableToken(pm.fixtures, 5)}`);
  await scan(page, 'C1-menu-paused');
  await owner.post('/api/admin/outlet/pause', { paused: false });
  await owner.close();
});

test('C2 and C3: item sheet, cart bar, checkout, TOTAL_CHANGED (C-01) and sold out (C-02)', async ({ browser }) => {
  const phone = await openDevice(browser, 'phone', pm.server);
  const page = phone.page;
  await page.goto(`/q/${tableToken(pm.fixtures, 6)}`);
  await settle(page);

  await page.getByRole('button', { name: 'Tambah Mie Goreng Pedas' }).click();
  const sheet = page.locator('dialog[open]');
  await expect(sheet).toBeVisible();
  await scan(page, 'C2-sheet-required-missing');
  await sheet.getByRole('radio', { name: 'Level 2' }).check();
  await scan(page, 'C2-sheet-valid');
  await sheet.getByRole('button', { name: /Tambah ke Keranjang/ }).click();
  await expect(sheet).toBeHidden();
  await scan(page, 'C1-menu-cart-bar-toast');

  await page.getByRole('button', { name: 'Tambah Es Teh Manis' }).click();
  await page.locator('dialog[open]').getByRole('button', { name: /Tambah ke Keranjang/ }).click();
  await page.getByRole('button', { name: 'Tambah Pangsit Goreng' }).click();
  await expect(page.locator('dialog[open]')).toHaveCount(0);
  await page.getByRole('link', { name: /Lihat Keranjang/ }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Keranjang' })).toBeVisible();
  await scan(page, 'C3-checkout-no-method');
  await page.getByRole('radio', { name: /^QRIS/ }).check();
  await scan(page, 'C3-checkout-qris');
  await page.getByRole('radio', { name: /^Tunai di kasir/ }).check();
  await scan(page, 'C3-checkout-cash');

  // a price change while the cart is open is applied inline by the live menu stream
  const owner = await staffApi(browser, pm, DEMO_STAFF.owner);
  const kitchen = await staffApi(browser, pm, DEMO_STAFF.kitchen);
  const menu = await pm.api.menu('demo');
  const esTeh = findItem(menu, 'Es Teh Manis');
  const pangsit = findItem(menu, 'Pangsit Goreng');
  const setPrice = async (price: number) => {
    const view = await owner.get<Record<string, any>>(`/api/admin/menu-items/${esTeh.id}`);
    const res = await owner.raw('PATCH', `/api/admin/menu-items/${esTeh.id}`, { price, expected_updated_at: view.updated_at });
    expect(res.status(), await res.text()).toBe(200);
  };
  await setPrice(6000);
  await expect(page.getByText(/Harga diperbarui/).filter({ visible: true }).first()).toBeVisible();
  await scan(page, 'C3-price-updated-inline');

  // C-01 and C-02 need the change to land between the customer's last quote and the submit: the
  // submit request is held 500 ms in the browser (not changed) while the admin or kitchen acts
  const holdSubmit = async () => {
    await page.route('**/api/orders', async (route) => {
      await new Promise((r) => setTimeout(r, 500));
      await route.continue();
    });
  };
  await holdSubmit();
  await page.getByRole('button', { name: /Dapatkan Kode Tagihan/ }).click();
  await setPrice(7000);
  await expect(page.getByRole('button', { name: /Pesan dengan Total/ }).first()).toBeVisible();
  await scan(page, 'C3-total-changed-C01');
  await page.getByRole('button', { name: 'Kembali ke Keranjang' }).first().click();
  await page.waitForTimeout(800);

  await page.getByRole('button', { name: /Dapatkan Kode Tagihan/ }).click();
  await kitchen.post(`/api/staff/menu-items/${pangsit.id}/availability`, { available: false });
  await expect(page.getByRole('button', { name: /Hapus Pangsit Goreng/ }).first()).toBeVisible();
  await page.waitForTimeout(600);
  await scan(page, 'C3-sold-out-C02');
  await saveJson(GROUP, 'C3-sold-out-C02-aria', { aria: await page.locator('body').ariaSnapshot() });
  await page.unroute('**/api/orders');

  await kitchen.post(`/api/staff/menu-items/${pangsit.id}/availability`, { available: true });
  await setPrice(5000);
  await kitchen.close();
  await owner.close();
});

test('C4: QRIS shown, cancel dialog, two-minute warning, last check, payment failed (C7)', async ({ browser }) => {
  const phone = await openDevice(browser, 'phone', pm.server);
  const page = phone.page;

  const a = await order(pm, { payment: 'qris', table: 5 });
  await page.goto(orderPath(a));
  await expect(page.locator('img[src*="qris.png"]')).toBeVisible();
  await scan(page, 'C4-qris');
  await page.getByRole('button', { name: 'Batalkan Pesanan' }).click();
  await expect(page.locator('dialog[open]')).toBeVisible();
  await scan(page, 'C4-cancel-dialog');
  await page.keyboard.press('Escape');

  const failed = await order(pm, { payment: 'qris', table: 7 });
  await pm.api.demoFail(failed.public_token);
  await page.goto(orderPath(failed));
  await scan(page, 'C7-payment-failed');

  const b = await order(pm, { payment: 'qris', table: 6 });
  const deadline = b.order.qris!.expires_at;
  await pm.api.advanceClock({ ms: deadline - (await pm.api.serverNow()) - 90_000 });
  await page.goto(orderPath(b));
  await scan(page, 'C4-qris-warning');
  await pm.api.advanceClock({ ms: 95_000 });
  await page.goto(orderPath(b));
  await page.waitForTimeout(1_000);
  await scan(page, 'C4-qris-last-check');
});

test('C5: cash bill, extend window, switched from QRIS; C7 cash expired and replaced', async ({ browser }) => {
  const phone = await openDevice(browser, 'phone', pm.server);
  const page = phone.page;

  const cash = await order(pm, { payment: 'cash', table: 8 });
  await page.goto(orderPath(cash));
  await expect(page.getByText(cash.order.bill!.display_code).filter({ visible: true }).first()).toBeVisible();
  await scan(page, 'C5-bill');

  const switched = await order(pm, { payment: 'qris', table: 4 });
  await pm.api.post(`/api/orders/${switched.public_token}/payment`, { method: 'cash' }, { idempotencyKey: true });
  await page.goto(orderPath(switched));
  await scan(page, 'C5-bill-from-qris');

  const late = await order(pm, { payment: 'cash', table: 3 });
  await pm.api.advanceClock({ ms: late.order.bill!.expires_at - (await pm.api.serverNow()) - 240_000 });
  await page.goto(orderPath(late));
  await expect(page.getByRole('button', { name: /Tambah Waktu/ })).toBeEnabled();
  await scan(page, 'C5-bill-extend');

  await pm.api.advanceClock({ ms: 300_000 });
  await pm.api.runJobs();
  await page.goto(orderPath(late));
  await scan(page, 'C7-cash-expired');

  const cashier = await staffApi(browser, pm, DEMO_STAFF.cashier);
  const bill = await billOf(cashier, late);
  await cashier.post(`/api/staff/bills/${bill.order_id}/recreate`, {}, { idempotencyKey: true });
  await page.goto(orderPath(late));
  await page.waitForTimeout(500);
  await scan(page, 'C7-cash-expired-replaced');
  await cashier.close();
});

test('C6 and C7: tracking steps, forget name, cancelled, QRIS expired, voided, refunded, late payment', async ({ browser }) => {
  const phone = await openDevice(browser, 'phone', pm.server);
  const page = phone.page;
  const kitchen = await staffApi(browser, pm, DEMO_STAFF.kitchen);

  const { created, paid } = await paidQris(pm, { table: 2, nickname: 'Rina' });
  await page.goto(orderPath(created));
  await expect(page.getByText(paid.queue_code!).filter({ visible: true }).first()).toBeVisible();
  await scan(page, 'C6-paid-queued');
  await page.getByRole('button', { name: 'Hapus Nama dari Pesanan Ini' }).click();
  await expect(page.locator('dialog[open]')).toBeVisible();
  await scan(page, 'C6-forget-name-dialog');
  await page.keyboard.press('Escape');

  const ticket = await ticketOf(kitchen, paid.queue_code!);
  await step(kitchen, ticket.order_id, 'queued', 'preparing');
  await releaseHolds(pm);
  await page.reload();
  await scan(page, 'C6-preparing');
  await step(kitchen, ticket.order_id, 'preparing', 'ready');
  await releaseHolds(pm);
  await expect(page.locator('#sr-alert')).toContainText(paid.queue_code!, { timeout: 10_000 });
  await scan(page, 'C6-ready');
  await step(kitchen, ticket.order_id, 'ready', 'completed');
  await releaseHolds(pm);
  await page.reload();
  await scan(page, 'C6-completed');

  const cancelled = await order(pm, { payment: 'qris', table: 3 });
  await pm.api.post(`/api/orders/${cancelled.public_token}/cancel`, undefined, { idempotencyKey: true });
  await page.goto(orderPath(cancelled));
  await scan(page, 'C7-cancelled');

  // late payment (C-09): the gateway settles the cancelled order's charge afterwards; the simulator
  // cannot send that, so the settlement row a webhook would store goes into payment_events directly
  // and the real worker (process_payment_events, 7.3 step 4) handles it
  const now = await pm.api.serverNow();
  const sql = `INSERT INTO payment_events (organization_id, outlet_id, provider, provider_ref, provider_transaction_id, transaction_status, status_code, gross_amount, raw_body, received_at)
    SELECT p.organization_id, p.outlet_id, 'simulator', p.provider_ref, COALESCE(p.provider_transaction_id, 'SIM-' || p.provider_ref), 'settlement', '200', p.amount || '.00', '{"demo":true}', ${now}
    FROM payments p JOIN orders o ON o.id = p.order_id WHERE o.public_token = '${cancelled.public_token}' AND p.method = 'qris';`;
  child.execFileSync('sqlite3', ['-cmd', '.timeout 5000', pm.server.dbPath, sql]);
  await pm.api.runJobs('process_payment_events');
  await page.goto(orderPath(cancelled));
  await expect(page.getByText(/Pembayaran QRIS masuk setelah pesanan dibatalkan/).filter({ visible: true }).first()).toBeVisible();
  await scan(page, 'C7-late-payment');

  const expiring = await order(pm, { payment: 'qris', table: 1 });
  await pm.api.advanceClock({ ms: expiring.order.qris!.expires_at - (await pm.api.serverNow()) + 31_000 });
  await pm.api.runJobs();
  await page.goto(orderPath(expiring));
  await expect(page.getByText(/Waktu bayar QRIS habis/).filter({ visible: true }).first()).toBeVisible();
  await scan(page, 'C7-qris-expired');

  // a paid order voided by the owner with the refund through the Midtrans dashboard, then refunded
  const owner = await staffApi(browser, pm, DEMO_STAFF.owner);
  const v = await paidQris(pm, { table: 10 });
  const kitchen2 = await staffApi(browser, pm, DEMO_STAFF.kitchen);
  const vt = await ticketOf(kitchen2, v.paid.queue_code!);
  await owner.post(`/api/admin/orders/${vt.order_id}/void`, { reason: 'Uji aksesibilitas', step_up_pin: DEMO_STAFF.owner.pin, refund: 'gateway_dashboard' }, { idempotencyKey: true });
  await page.goto(orderPath(v.created));
  await scan(page, 'C7-voided-refund-pending');
  const refunds = await owner.get<Array<Record<string, any>>>('/api/admin/refunds');
  const pending = refunds.find((r) => r.queue_code === v.paid.queue_code || r.order_id === vt.order_id) ?? refunds[0];
  await owner.post(`/api/admin/payments/${pending.payment_id}/mark-refunded`, { method: 'gateway_dashboard' }, { idempotencyKey: true });
  await page.goto(orderPath(v.created));
  await scan(page, 'C7-voided-refunded');

  await kitchen2.close();
  await owner.close();
  await kitchen.close();
});

test('C8, C9, C10 and offline: history, receipts, privacy notice, offline page', async ({ browser }) => {
  const phone = await openDevice(browser, 'phone', pm.server);
  const page = phone.page;

  await page.goto('/riwayat');
  await scan(page, 'C8-history-empty');

  const cashier = await staffApi(browser, pm, DEMO_STAFF.cashier);
  const cash = await order(pm, { payment: 'cash', table: 5 });
  await payCash(pm, cashier, cash, 50_000);
  const qris = await paidQris(pm, { table: 6 });
  await page.goto(orderPath(cash));
  await page.goto(orderPath(qris.created));
  await settle(page);
  await page.goto('/riwayat');
  await page.waitForTimeout(1_000);
  await scan(page, 'C8-history');

  await page.goto(`/r/${cash.public_token}`);
  await scan(page, 'C9-receipt-cash');
  await page.goto(`/r/${qris.created.public_token}`);
  await scan(page, 'C9-receipt-qris');

  await page.goto('/privasi?outlet=demo');
  await scan(page, 'C10-privacy');
  await page.goto('/privasi');
  await scan(page, 'C10-privacy-generic');
  await page.goto('/offline');
  await scan(page, 'offline-page');
  await cashier.close();
});

test('S0 and S1: staff login, wrong PIN, lockout, idle lock overlay', async ({ browser }) => {
  const desk = await openDevice(browser, 'cashier', pm.server);
  const page = desk.page;
  await page.goto('/staff/login');
  await scan(page, 'S0-login');

  const kasir2 = fixtureStaff(pm.fixtures, 'KASIR2A');
  const form = async (code: string, pin: string) => {
    const outlet = page.getByLabel('Outlet', { exact: true });
    if (await outlet.count()) await outlet.selectOption({ label: 'Kantin Demo' });
    await page.getByLabel('Kode staf').fill(code);
    await page.getByLabel('PIN 6 angka').fill(pin);
    await page.getByRole('button', { name: 'Masuk', exact: true }).click();
    await page.waitForTimeout(600);
  };
  await form(kasir2.staff_code, '000000');
  await scan(page, 'S0-login-wrong-pin');
  await form(kasir2.staff_code, '000001');
  await form(kasir2.staff_code, '000002');
  await expect(page.getByText(kasir2.staff_code).filter({ visible: true }).first()).toBeVisible();
  await scan(page, 'S0-login-locked');

  // S1 idle lock (C-18): page clock and server clock advanced together by 16 min (13.2 idle lock)
  await pm.api.resetLimits();
  const kasir = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.cashier);
  await installClock(kasir.page, pm.api);
  await kasir.page.goto('/staff/kasir');
  await settle(kasir.page);
  await advanceClocks(pm.api, [kasir.page], { minutes: 16 });
  await expect(kasir.page.getByText('Layar dikunci').filter({ visible: true }).first()).toBeVisible();
  await scan(kasir.page, 'S1-lock-overlay');
});

test('S2 and S3: cash bills, bill panel, change, success; counter orders with options and QRIS', async ({ browser }) => {
  await order(pm, { payment: 'cash', table: 2 });
  const bill = await order(pm, { payment: 'cash', table: 3, lines: [{ item: 'Nasi Goreng Telur', options: ['Level 1'] }, { item: 'Pangsit Goreng' }] });
  const kasir = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.cashier);
  const page = kasir.page;
  await page.goto('/staff/kasir');
  await scan(page, 'S2-kasir');

  const input = page.getByLabel('Pindai atau ketik kode tagihan');
  await input.fill(bill.order.bill!.display_code);
  await input.press('Enter');
  await expect(page.locator('#ks-amount')).toBeVisible();
  await scan(page, 'S2-bill-open');
  await page.locator('#ks-amount').fill('50000');
  await expect(page.getByText(/Kembalian Rp/).filter({ visible: true }).first()).toBeVisible();
  await scan(page, 'S2-bill-change');
  await page.getByRole('button', { name: /Konfirmasi Tunai/ }).click();
  await expect(page.getByRole('button', { name: 'Tagihan Berikutnya' })).toBeVisible();
  await scan(page, 'S2-success');

  await page.goto('/staff/kasir?tab=bungkus');
  await settle(page);
  await scan(page, 'S3-bungkus');
  await page.getByRole('button', { name: /Pangsit Goreng/ }).first().click();
  await page.getByRole('button', { name: /Mie Goreng Pedas/ }).first().click();
  // Mie Goreng Pedas has a required group without a default (Level pedas, D-26): the option dialog must open
  const dlg = page.locator('dialog[open]');
  await expect(dlg).toBeVisible();
  await scan(page, 'S3-item-dialog');
  await dlg.getByRole('radio', { name: 'Level 1' }).check();
  await dlg.getByRole('button', { name: /Tambah/ }).last().click();
  await expect(page.locator('dialog[open]')).toHaveCount(0);
  await scan(page, 'S3-cart');
  await page.getByRole('radio', { name: 'QRIS' }).check();
  await page.getByRole('button', { name: /Tampilkan QRIS/ }).click();
  await expect(page.locator('img[src*="qris.png"]')).toBeVisible();
  await scan(page, 'S3-qris');
});

test('S4: kitchen board dark and light, availability drawer, void banner', async ({ browser }) => {
  const kitchenApi = await staffApi(browser, pm, DEMO_STAFF.kitchen);
  const owner = await staffApi(browser, pm, DEMO_STAFF.owner);
  const one = await paidQris(pm, { table: 2, lines: [{ item: 'Mie Goreng Pedas', options: ['Level 2'], note: 'Tanpa daun bawang' }] });
  const two = await paidQris(pm, { table: 3 });
  const three = await paidQris(pm, { table: 4 });
  const four = await paidQris(pm, { table: 5 });
  const t2 = await ticketOf(kitchenApi, two.paid.queue_code!);
  const t3 = await ticketOf(kitchenApi, three.paid.queue_code!);
  await step(kitchenApi, t2.order_id, 'queued', 'preparing');
  await step(kitchenApi, t3.order_id, 'queued', 'preparing');
  await releaseHolds(pm);
  await step(kitchenApi, t3.order_id, 'preparing', 'ready');
  await releaseHolds(pm);
  const t4 = await ticketOf(kitchenApi, four.paid.queue_code!);
  await owner.post(`/api/admin/orders/${t4.order_id}/void`, { reason: 'Salah pesan', step_up_pin: DEMO_STAFF.owner.pin, refund: 'gateway_dashboard' }, { idempotencyKey: true });
  void one;

  for (const theme of ['dark', 'light'] as const) {
    const k = await openStaffDevice(browser, 'kitchen', pm.server, DEMO_STAFF.kitchen);
    if (theme === 'light') {
      await k.context.addCookies([{ name: 'pm_theme_antrean', value: 'light', url: pm.server.url }]);
    }
    await k.page.goto('/staff/antrean');
    await expect(k.page.getByText(two.paid.queue_code!).filter({ visible: true }).first()).toBeVisible();
    await scan(k.page, `S4-board-${theme}`);
    await k.page.getByRole('button', { name: /Atur Ketersediaan/ }).first().click();
    await k.page.waitForTimeout(400);
    await scan(k.page, `S4-availability-${theme}`);
    // axe lists duplicate-id-aria (critical) and form-field-multiple-labels as "needs review" here;
    // the review: does every Ada/Habis switch keep a label of its own (4.1.2, 1.3.1)?
    const names = await k.page.evaluate(() => {
      const all = Array.from(document.querySelectorAll('dialog[open] input[role=switch]')) as HTMLInputElement[];
      const counts = new Map<string, number>();
      for (const el of all) counts.set(el.id, (counts.get(el.id) ?? 0) + 1);
      return {
        switches: all.length,
        duplicateIds: [...counts].filter(([, n]) => n > 1).map(([id, n]) => ({ id, n })),
        unlabeled: all
          .filter((el) => el.labels!.length === 0 && !el.getAttribute('aria-label') && !el.getAttribute('aria-labelledby'))
          .map((el) => ({ id: el.id, item: el.closest('[data-av-item]')?.getAttribute('data-name'), visibleLabel: el.closest('label')?.textContent?.replace(/\s+/g, ' ').trim() })),
      };
    });
    const tree = await k.page.locator('dialog[open]').ariaSnapshot();
    const unnamedInTree = tree.split('\n').filter((l) => /- switch( \[|$)/.test(l.trim()) || /^- switch$/.test(l.trim()));
    await saveJson(GROUP, `S4-availability-switch-names-${theme}`, { ...names, unnamedSwitchesInAccessibilityTree: unnamedInTree.length, tree });
    expect.soft(names.unlabeled, `S4 ${theme}: every Ada/Habis switch has a label of its own (4.1.2)`).toEqual([]);
    if (theme === 'dark' && names.duplicateIds.length) {
      // pointer path of a duplicated id: a <label for> resolves to the FIRST element with that id
      const dupId = names.duplicateIds[0].id;
      const states = () => k.page.evaluate((id) => Array.from(document.querySelectorAll(`[id="${id}"]`)).map((e) => (e as HTMLInputElement).checked), dupId);
      const labels = k.page.locator(`dialog[open] label[for="${dupId}"]`);
      const before = await states();
      await labels.nth(1).click();
      await k.page.waitForTimeout(80);
      const afterClick = await states();
      await k.page.waitForTimeout(1500);
      const afterLiveUpdate = await states();
      if (afterLiveUpdate[0] !== before[0]) {
        await labels.nth(0).click(); // restore the option to its seeded state
        await k.page.waitForTimeout(1500);
      }
      const restored = await states();
      await saveJson(GROUP, 'S4-availability-label-click', { dupId, copies: before.length, before, afterClickOnSecondCopy: afterClick, afterLiveUpdate, restored });
      expect.soft(afterClick[1], `S4: a click on the second "${dupId}" label toggles the second switch (it toggled ${JSON.stringify(afterClick)})`).toBe(!before[1]);
    }
    await k.close();
  }
  const portrait = await openStaffDevice(browser, 'kitchen', pm.server, DEMO_STAFF.kitchen, { viewport: { width: 768, height: 1024 }, screen: { width: 768, height: 1024 } });
  await portrait.page.goto('/staff/antrean');
  await settle(portrait.page);
  await scan(portrait.page, 'S4-board-portrait-tabs');
  await kitchenApi.close();
  await owner.close();
});

test('S5 to S8: menu admin, tables and QR cards, daily report with void dialog, settings (owner and manager)', async ({ browser }) => {
  const cashier = await staffApi(browser, pm, DEMO_STAFF.cashier);
  const paidCash = await order(pm, { payment: 'cash', table: 2 });
  await payCash(pm, cashier, paidCash, 20_000);
  await paidQris(pm, { table: 3 });
  await cashier.close();

  const own = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.owner);
  const page = own.page;
  const menu = await pm.api.menu('demo');
  const mie = findItem(menu, 'Mie Goreng Pedas');

  await page.goto('/staff/menu');
  await scan(page, 'S5-menu');
  await page.goto('/staff/menu/baru');
  await scan(page, 'S5-item-new');
  await page.goto(`/staff/menu/${mie.id}`);
  await scan(page, 'S5-item-edit');
  await page.goto('/staff/menu/opsi');
  await scan(page, 'S5-option-groups');

  await page.goto('/staff/meja');
  await scan(page, 'S6-tables');
  await page.goto('/staff/meja/cetak');
  await scan(page, 'S6-print-cards');

  await page.goto('/staff/laporan');
  await settle(page, 800);
  // the hourly chart's table twin ("Tampilkan Sebagai Tabel") is a <details open>: the S7 scan already covers it
  const twin = await page.locator('details[data-chart-twin]').evaluateAll((els) => els.map((d) => ({ open: (d as HTMLDetailsElement).open, shown: !d.closest('[hidden]') })));
  await saveJson(GROUP, 'S7-report-table-twin', { twin });
  await scan(page, 'S7-report');
  await page.getByRole('link', { name: /^Batalkan Pesanan/ }).first().click();
  await expect(page.locator('dialog[open]')).toBeVisible();
  await scan(page, 'S7-void-dialog');
  await page.keyboard.press('Escape');

  await page.goto('/staff/pengaturan');
  await scan(page, 'S8-settings-owner');
  const mgr = await openStaffDevice(browser, 'cashier', pm.server, fixtureStaff(pm.fixtures, 'MANAGERA'));
  await mgr.page.goto('/staff/pengaturan');
  await scan(mgr.page, 'S8-settings-manager');
  await mgr.page.goto('/staff/laporan');
  await mgr.page.getByRole('link', { name: /^Batalkan Pesanan/ }).first().click();
  await expect(mgr.page.locator('dialog[open]')).toBeVisible();
  await scan(mgr.page, 'S7-void-dialog-manager');
});

test('D1: queue TV unlock bar, empty, preparing, live call and ready list, light theme', async ({ browser }) => {
  const tv = await openDevice(browser, 'tv', pm.server);
  const page = tv.page;
  await page.goto('/tv/demo');
  await expect(page.getByRole('button', { name: /Aktifkan Suara/ })).toBeVisible();
  await scan(page, 'D1-unlock-bar');
  await page.getByRole('button', { name: /Lanjut Tanpa Suara/ }).click();
  await scan(page, 'D1-empty');

  const kitchen = await staffApi(browser, pm, DEMO_STAFF.kitchen);
  const orders = [];
  for (const table of [2, 3, 4, 5, 6]) orders.push(await paidQris(pm, { table }));
  await page.waitForTimeout(1_000);
  await scan(page, 'D1-preparing');
  for (const o of orders.slice(0, 3)) {
    const t = await ticketOf(kitchen, o.paid.queue_code!);
    await step(kitchen, t.order_id, 'queued', 'preparing');
    await releaseHolds(pm);
    await step(kitchen, t.order_id, 'preparing', 'ready');
    await releaseHolds(pm);
  }
  await expect(page.getByText(orders[2].paid.queue_code!).filter({ visible: true }).first()).toBeVisible();
  await page.waitForTimeout(800);
  await scan(page, 'D1-live-call-and-ready');

  const owner = await staffApi(browser, pm, DEMO_STAFF.owner);
  const outlet = await owner.get<Record<string, any>>('/api/admin/outlet');
  const patch = await owner.raw('PATCH', '/api/admin/outlet', { tv_theme: 'light', expected_updated_at: outlet.updated_at });
  await saveJson(GROUP, 'D1-light-patch', { status: patch.status(), body: (await patch.text()).slice(0, 400) });
  expect(patch.status(), 'owner switches the TV theme to light (PATCH /api/admin/outlet)').toBe(200);
  await page.reload();
  // the "Lanjut Tanpa Suara" choice is kept in the tab's sessionStorage (8.F), so the bar may not return after a reload
  const unlockAgain = page.getByRole('button', { name: /Lanjut Tanpa Suara/ });
  await page.waitForTimeout(800);
  if (await unlockAgain.isVisible()) await unlockAgain.click();
  await page.waitForTimeout(500);
  const bg = await page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  await saveJson(GROUP, 'D1-light-state', { unlockBarShownAfterReload: await unlockAgain.isVisible(), bodyBackground: bg });
  await scan(page, 'D1-light');
  await owner.close();
  await kitchen.close();
});
