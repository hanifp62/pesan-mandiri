/**
 * BUILD_SPEC 13.2 release-blocking scenario 3: counter takeaway.
 *
 * Three tests on the cashier (1280x800) tab "Pesanan Bungkus" (S3), each with the kitchen
 * tablet (1024x768) open to see the paid ticket arrive:
 *   A. a cash order: no service-mode choice anywhere, change shown, always takeaway (D-30);
 *   B. a QRIS order shown on the cashier screen, settled through the demo endpoint
 *      (`POST /api/demo/staff/orders/{id}/settle`), detected automatically;
 *   C. a third order shown as QRIS and switched to cash with "Terima Tunai Saja".
 * A fourth test checks copy, branding and the honesty rule on the screens the three captured,
 * that all three finished, and the screen-spec extras they recorded (S2/S3 success panel), so a
 * missing detail never changes a 13.2 verdict.
 *
 * Spec: 13.2 item 3; 10.2 S2 (success panel), S3, S4; 5.4; 7.4; 03 S3.5, S3.11; 0.3; 10.0 C-06.
 * Evidence: tests/e2e/evidence/release-a/s3-*.
 */
import { expect, test } from '@playwright/test';
import type { Browser, Locator, Page } from '@playwright/test';
import { DEMO_STAFF, copyEvidence, openStaffDevice, saveJson, snap, usePmServer } from '../support';
import type { StaffOrderView } from '../support';
import {
  GROUP,
  appendCopy,
  captureCopy,
  copyViolations,
  expectExtrasOk,
  expectNoViolations,
  extra,
  pngSize,
  readFresh,
  resetCopy,
  saveExtras,
} from './release-a/helpers';
import type { CopyCapture, ExtraCheck } from './release-a/helpers';

const pm = usePmServer();
const COPY_FILES = ['s3a-copy.json', 's3b-copy.json', 's3c-copy.json'];
const PARTS = ['s3a', 's3b', 's3c'] as const;
const EXTRA_WAIT = { timeout: 2_000 };

/** S3 success panel "as S2" (10.2): the receipt and tracking QR and "Cetak Struk". */
async function successPanelExtra(extras: ExtraCheck[], success: Locator, orderId: string) {
  await extra(extras, 'counter success panel as S2: receipt and tracking QR from /staff/orders/{id}/qr.svg and "Cetak Struk"', '10.2 S3 ("Success panel as S2")', async () => {
    await expect(success.locator(`img[src^="/staff/orders/${orderId}/qr.svg"]`).first()).toBeVisible(EXTRA_WAIT);
    await expect(success.getByRole('button', { name: 'Cetak Struk' })).toBeVisible(EXTRA_WAIT);
  });
}

/** The cashier on `/staff/kasir?tab=bungkus` and the kitchen board, both logged in. */
async function openCounter(browser: Browser) {
  const kitchen = await openStaffDevice(browser, 'kitchen', pm.server, DEMO_STAFF.kitchen);
  await kitchen.page.goto(kitchen.session.login.redirect_to);
  const kasir = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.cashier);
  const res = await kasir.page.goto('/staff/kasir?tab=bungkus');
  expect(res?.status()).toBe(200);
  const k = kasir.page;
  await expect(k.getByRole('tab', { name: /^Pesanan Bungkus/ })).toHaveAttribute('aria-selected', 'true');
  const cart = k.getByRole('complementary', { name: 'Pesanan bungkus' });
  const success = k.getByRole('region', { name: 'Lunas. Pesanan masuk ke dapur.' });
  /** The kitchen ticket of `code` in "Antre" (AC-S3-15: within 3 s of payment), takeaway. */
  const expectTicket = async (code: string) => {
    const ticket = kitchen.page
      .getByRole('region', { name: 'Papan antrean dapur' })
      .getByRole('region', { name: /^Antre\b/ })
      .getByRole('article', { name: code });
    await expect(ticket).toBeVisible({ timeout: 3_000 });
    await expect(ticket).toContainText('Bungkus');
    return ticket;
  };
  return { kasir, kitchen, k, cart, success, expectTicket };
}

/** `POST /api/staff/orders` of the next click, with its request body. */
function counterCreate(page: Page) {
  return page.waitForResponse((r) => new URL(r.url()).pathname === '/api/staff/orders' && r.request().method() === 'POST');
}

test.describe('13.2-3 counter takeaway', () => {
  test('A: a cash order without a service-mode choice', async ({ browser }) => {
    const file = COPY_FILES[0];
    const part = PARTS[0];
    resetCopy(file);
    saveExtras(`${part}-extras.json`, []);
    await saveJson(GROUP, `${part}-measured`, { completed: false });
    const { kasir, kitchen, k, cart, success, expectTicket } = await openCounter(browser);
    const measured: Record<string, unknown> = { completed: false };
    const extras: ExtraCheck[] = [];

    await test.step('no service-mode choice on the counter tab (D-30)', async () => {
      await expect(k.getByRole('group', { name: 'Cara makan' })).toHaveCount(0);
      await expect(k.getByRole('radio', { name: /Makan di sini/ })).toHaveCount(0);
      await expect(k.getByRole('radio', { name: /^Bungkus/ })).toHaveCount(0);
      const radios = await cart.getByRole('radio').evaluateAll((els) => els.map((e) => (e as HTMLInputElement).labels?.[0]?.innerText.replace(/\s+/g, ' ').trim() ?? ''));
      measured.cart_radios = radios;
      expect(radios.map((r) => r.split(' ')[0])).toEqual(['Tunai', 'QRIS']);
      appendCopy(file, await captureCopy(k, 'staff', 'S3 empty'));
    });

    let code = '';
    await test.step('cash: Pangsit Goreng and Es Teh Manis, Rp20.000 received, change Rp5.000', async () => {
      await k.getByRole('region', { name: 'Daftar menu' }).getByRole('button', { name: /^Pangsit Goreng/ }).click();
      await k.getByRole('region', { name: 'Daftar menu' }).getByRole('button', { name: /^Es Teh Manis/ }).click();
      const options = k.getByRole('dialog', { name: 'Es Teh Manis' });
      await options.getByRole('button', { name: 'Tambah ke Pesanan · Rp5.000' }).click();
      await expect(options).toBeHidden();
      await expect(cart).toContainText(/Total\s*Rp15\.000/, { useInnerText: true });
      await expect(cart.getByRole('radio', { name: 'Tunai' })).toBeChecked();
      await cart.getByRole('textbox', { name: 'Uang diterima' }).click();
      await k.keyboard.type('20000', { delay: 120 });
      await expect(cart).toContainText(/Kembalian\s*Rp5\.000/, { useInnerText: true });
      const cta = cart.getByRole('button', { name: 'Buat Pesanan dan Terima Tunai · Rp15.000' });
      await expect(cta).toBeEnabled();
      await snap(k, GROUP, 's3a-01-cashier-cash-ready');
      appendCopy(file, await captureCopy(k, 'staff', 'S3 cash ready'));

      const created = counterCreate(k);
      await cta.click();
      const res = await created;
      expect(res.status()).toBe(201);
      const request = JSON.parse(res.request().postData() ?? '{}') as Record<string, unknown>;
      measured.request_keys = Object.keys(request);
      // the counter request carries no service mode (D-30), and the cash amount
      expect(request).not.toHaveProperty('service_mode');
      expect(request.payment).toEqual({ method: 'cash', amount_received: 20_000 });
      const body = (await res.json()) as { order: StaffOrderView; cash: { change_due: number; queue_code: string } | null };
      expect(body.order).toMatchObject({
        service_mode: 'takeaway',
        channel: 'cashier',
        payment_method: 'cash',
        payment_status: 'paid',
        status: 'queued',
        total: 15_000,
      });
      expect(body.cash?.change_due).toBe(5_000);
      code = body.order.queue_code ?? '';
      measured.queue_code = code;
      // 0.3: Q-024 is takeaway ("bungkus")
      expect(code).toMatch(/^Q-\d{3}$/);
      await expect(success).toBeVisible();
      await expect(success).toContainText(new RegExp(`Nomor antrean\\s*${code}`), { useInnerText: true });
      await expect(success).toContainText(/Kembalian\s*Rp5\.000/, { useInnerText: true });
      await expect(success).toContainText('Bungkus · Total Rp15.000 · Diterima Rp20.000');
      await successPanelExtra(extras, success, body.order.order_id);
      await snap(k, GROUP, 's3a-02-cashier-cash-success');
      appendCopy(file, await captureCopy(k, 'staff', 'S3 cash success'));
    });

    await test.step('kitchen: the Q- ticket arrives as Bungkus', async () => {
      await expectTicket(code);
      appendCopy(file, await captureCopy(kitchen.page, 'staff', 'kitchen counter ticket'));
    });
    measured.console_errors = { cashier: kasir.consoleErrors, kitchen: kitchen.consoleErrors };
    measured.completed = true;
    saveExtras('s3a-extras.json', extras);
    await saveJson(GROUP, 's3a-measured', measured);
  });

  test('B: a QRIS order on the cashier screen, settled through the demo endpoint', async ({ browser }) => {
    const file = COPY_FILES[1];
    const part = PARTS[1];
    resetCopy(file);
    saveExtras(`${part}-extras.json`, []);
    await saveJson(GROUP, `${part}-measured`, { completed: false });
    const { kasir, kitchen, k, cart, success, expectTicket } = await openCounter(browser);
    const measured: Record<string, unknown> = { completed: false };
    const extras: ExtraCheck[] = [];

    let orderId = '';
    const dialog = k.getByRole('dialog', { name: 'Pembayaran QRIS' });
    await test.step('QRIS shown on the cashier screen: QR, total, merchant, countdown', async () => {
      await k.getByRole('region', { name: 'Daftar menu' }).getByRole('button', { name: /^Tahu Crispy/ }).click();
      await cart.getByRole('radio', { name: /^QRIS/ }).check();
      const cta = cart.getByRole('button', { name: 'Tampilkan QRIS · Rp8.000' });
      await expect(cta).toBeEnabled();
      const created = counterCreate(k);
      await cta.click();
      const res = await created;
      expect(res.status()).toBe(201);
      const request = JSON.parse(res.request().postData() ?? '{}') as Record<string, unknown>;
      expect(request).not.toHaveProperty('service_mode');
      expect(request.payment).toEqual({ method: 'qris' });
      const body = (await res.json()) as { order: StaffOrderView; qris: { status: string } | null };
      expect(body.order).toMatchObject({ service_mode: 'takeaway', channel: 'cashier', payment_method: 'qris', status: 'pending_payment' });
      expect(body.qris).not.toBeNull();
      orderId = body.order.order_id;

      await expect(dialog).toBeVisible();
      await expect(dialog).toContainText('Hadapkan layar ini ke pembeli.');
      const qr = dialog.locator(`img[src="/staff/orders/${orderId}/qris.png"]`);
      await expect(qr).toBeVisible();
      const box = await qr.boundingBox();
      measured.qr_css_px = box && { width: box.width, height: box.height };
      await extra(extras, 'cashier QRIS dialog: QR at least 260 px, "[Contoh Simulasi]" chip in simulator mode', '03 S3 QRIS dialog (binding per 10.0)', async () => {
        expect(Math.round(box!.width)).toBeGreaterThanOrEqual(260);
        expect(Math.round(box!.height)).toBeGreaterThanOrEqual(260);
        await expect(dialog).toContainText('[Contoh Simulasi]', EXTRA_WAIT);
      });
      const png = await kasir.context.request.get(`/staff/orders/${orderId}/qris.png`);
      expect(png.status()).toBe(200);
      expect(png.headers()['content-type']).toBe('image/png');
      measured.qris_png = pngSize(await png.body());
      await expect(dialog).toContainText(/Total\s*Rp8\.000/, { useInnerText: true });
      await expect(dialog).toContainText(/Biaya tambahan QRIS\s*Rp0/, { useInnerText: true });
      await expect(dialog).toContainText('Penerima: KANTIN DEMO');
      const value = k.locator('#ks-qris-countdown [data-countdown-value]');
      await expect(value).toHaveText(/^\d{2}:\d{2}$/);
      const seconds = (mmss: string) => Number(mmss.slice(0, 2)) * 60 + Number(mmss.slice(3));
      const first = seconds((await value.textContent())!.trim());
      expect(first).toBeGreaterThan(13 * 60);
      await expect.poll(async () => seconds((await value.textContent())!.trim()), { timeout: 5_000 }).toBeLessThan(first);
      for (const name of ['Cek Status', 'Terima Tunai Saja', 'Batalkan']) {
        await expect(dialog.getByRole('button', { name, exact: true })).toBeVisible();
      }
      await snap(k, GROUP, 's3b-01-cashier-qris-shown');
      appendCopy(file, await captureCopy(k, 'staff', 'S3 QRIS dialog', true));
    });

    let code = '';
    await test.step('the demo endpoint settles it and the cashier screen detects the payment', async () => {
      const settled = await kasir.session.demoSettleCounter(orderId);
      const t0 = Date.now();
      expect(settled.order).toMatchObject({ payment_status: 'paid', payment_method: 'qris', status: 'queued' });
      code = settled.order.queue_code ?? '';
      measured.queue_code = code;
      expect(code).toMatch(/^Q-\d{3}$/);
      await expect(success).toBeVisible({ timeout: 3_000 });
      measured.detection_ms = Date.now() - t0;
      await expect(dialog).toBeHidden();
      await expect(success).toContainText(new RegExp(`Nomor antrean\\s*${code}`), { useInnerText: true });
      await expect(success).toContainText('Bungkus · Total Rp8.000');
      await successPanelExtra(extras, success, orderId);
      await snap(k, GROUP, 's3b-02-cashier-qris-paid');
      appendCopy(file, await captureCopy(k, 'staff', 'S3 QRIS paid', true));
    });

    await test.step('kitchen: the Q- ticket arrives as Bungkus', async () => {
      await expectTicket(code);
    });
    measured.console_errors = { cashier: kasir.consoleErrors, kitchen: kitchen.consoleErrors };
    measured.completed = true;
    saveExtras('s3b-extras.json', extras);
    await saveJson(GROUP, 's3b-measured', measured);
  });

  test('C: a QRIS order switched to cash with "Terima Tunai Saja"', async ({ browser }) => {
    const file = COPY_FILES[2];
    const part = PARTS[2];
    resetCopy(file);
    saveExtras(`${part}-extras.json`, []);
    await saveJson(GROUP, `${part}-measured`, { completed: false });
    const { kasir, kitchen, k, cart, success, expectTicket } = await openCounter(browser);
    const measured: Record<string, unknown> = { completed: false };
    const extras: ExtraCheck[] = [];

    let orderId = '';
    const qrisDialog = k.getByRole('dialog', { name: 'Pembayaran QRIS' });
    await test.step('QRIS shown for Kentang Goreng (Rp12.000)', async () => {
      await k.getByRole('region', { name: 'Daftar menu' }).getByRole('button', { name: /^Kentang Goreng/ }).click();
      await cart.getByRole('radio', { name: /^QRIS/ }).check();
      const created = counterCreate(k);
      await cart.getByRole('button', { name: 'Tampilkan QRIS · Rp12.000' }).click();
      const res = await created;
      expect(res.status()).toBe(201);
      orderId = ((await res.json()) as { order: StaffOrderView }).order.order_id;
      await expect(qrisDialog.locator(`img[src="/staff/orders/${orderId}/qris.png"]`)).toBeVisible();
    });

    await test.step('honesty rule C-06: the cancel dialog after the QR was shown', async () => {
      await qrisDialog.getByRole('button', { name: 'Batalkan', exact: true }).click();
      const cancel = k.getByRole('dialog', { name: 'Batalkan pesanan ini?' });
      await expect(cancel).toBeVisible();
      measured.cancel_dialog_text = (await cancel.innerText()).replace(/\s+/g, ' ').trim();
      appendCopy(file, await captureCopy(k, 'staff', 'S3 QRIS cancel dialog', true));
      await cancel.getByRole('button', { name: 'Kembali' }).click();
      await expect(cancel).toBeHidden();
      await expect(qrisDialog).toBeVisible();
    });

    let code = '';
    await test.step('"Terima Tunai Saja": Rp20.000 received, change Rp8.000, switched to cash', async () => {
      await qrisDialog.getByRole('button', { name: 'Terima Tunai Saja' }).click();
      const cash = k.getByRole('dialog', { name: 'Pembayaran tunai' });
      await expect(cash).toBeVisible();
      await expect(cash).toContainText(/Total\s*Rp12\.000/, { useInnerText: true });
      appendCopy(file, await captureCopy(k, 'staff', 'S3 switch to cash dialog', true));
      await cash.getByRole('textbox', { name: 'Uang diterima' }).click();
      await k.keyboard.type('20000', { delay: 120 });
      await expect(cash).toContainText(/Kembalian\s*Rp8\.000/, { useInnerText: true });
      const confirm = cash.getByRole('button', { name: 'Konfirmasi Tunai · Rp12.000' });
      await expect(confirm).toBeEnabled();
      await snap(k, GROUP, 's3c-01-cashier-switch-to-cash');

      const switched = k.waitForResponse((r) => new URL(r.url()).pathname === `/api/staff/orders/${orderId}/switch-to-cash`);
      await confirm.click();
      const res = await switched;
      expect(res.status()).toBe(200);
      expect(JSON.parse(res.request().postData() ?? '{}')).toMatchObject({ amount_received: 20_000, expected_total: 12_000 });
      const body = (await res.json()) as { queue_code: string; change_due: number; total: number };
      expect(body).toMatchObject({ total: 12_000, change_due: 8_000 });
      code = body.queue_code;
      measured.queue_code = code;
      expect(code).toMatch(/^Q-\d{3}$/);

      await expect(success).toBeVisible();
      await expect(success).toContainText(new RegExp(`Nomor antrean\\s*${code}`), { useInnerText: true });
      await expect(success).toContainText(/Kembalian\s*Rp8\.000/, { useInnerText: true });
      await successPanelExtra(extras, success, orderId);
      // the QR is gone from the screen and from the server (no active charge, 5.3 / 5.4)
      await expect(qrisDialog).toBeHidden();
      await expect(k.locator('img[src$="/qris.png"]')).toHaveCount(0);
      const png = await kasir.context.request.get(`/staff/orders/${orderId}/qris.png`);
      measured.qris_png_after_switch = png.status();
      expect(png.status()).toBe(404);
      const view = await kasir.session.get<StaffOrderView>(`/api/staff/orders/${orderId}`);
      expect(view).toMatchObject({ payment_method: 'cash', payment_status: 'paid', status: 'queued', service_mode: 'takeaway' });
      await snap(k, GROUP, 's3c-02-cashier-switch-success');
      appendCopy(file, await captureCopy(k, 'staff', 'S3 switch success', true));
    });

    await test.step('kitchen: the Q- ticket arrives as Bungkus', async () => {
      await expectTicket(code);
      await snap(kitchen.page, GROUP, 's3c-03-kitchen-board');
    });
    measured.console_errors = { cashier: kasir.consoleErrors, kitchen: kitchen.consoleErrors };
    measured.completed = true;
    saveExtras('s3c-extras.json', extras);
    await saveJson(GROUP, 's3c-measured', measured);
    await copyEvidence(GROUP, pm.server.logPath, 's3-server.log');
  });
});

test('13.2-3 rules: copy, branding, honesty and screen details on the counter screens', async () => {
  for (const part of PARTS) {
    const measured = readFresh<{ completed: boolean }>(`${part}-measured.json`);
    expect(measured.completed, `the ${part} counter test finished, so every screen was captured`).toBe(true);
  }
  const captures = COPY_FILES.flatMap((f) => readFresh<CopyCapture[]>(f));
  test.info().annotations.push({ type: 'captures', description: captures.map((c) => `${c.surface}:${c.state}`).join(', ') });
  expect(captures.length, 'screens captured by the three counter tests').toBeGreaterThanOrEqual(9);
  expectNoViolations(copyViolations(captures));
  expectExtrasOk(PARTS.flatMap((part) => readFresh<ExtraCheck[]>(`${part}-extras.json`)));
});
