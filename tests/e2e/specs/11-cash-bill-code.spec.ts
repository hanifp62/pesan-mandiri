/**
 * BUILD_SPEC 13.2 release-blocking scenario 2: cash with bill code.
 *
 * One test drives the four 13.2 devices as separate contexts: phone (360x800 touch, driven with
 * taps), cashier (1280x800), kitchen tablet (1024x768: the paid ticket and S3) and TV
 * (1920x1080). The phone orders cash at Meja 3 (Rp27.000) and shows C5; the QR on the phone is
 * decoded with Chrome's BarcodeDetector and typed into the cashier's scanner field at scanner
 * speed (5 ms per key) followed by Enter twice, like a keyboard-wedge scanner. The request log
 * proves exactly one lookup and no confirm request; Rp50.000 gives "Kembalian Rp23.000"; the
 * phone turns to C6 with the same queue code and the TV queues it with S1 (audio spy). A
 * nickname canary typed at checkout is looked for on every TV channel.
 *
 * Screen-spec details the 13.2 item does not name (C5 copy, S2 success panel) are recorded as
 * extras and graded by the rules test, so they never change the scenario verdict.
 *
 * Spec: 13.2 item 2; 10.1 C3, C5, C6; 10.2 S2, S4; 06 SEC-32; 3.5; 6.4; 11.2, 11.7; 10.3 D6;
 * 04 8; 0.3.
 * Evidence: tests/e2e/evidence/release-a/s2-*.
 */
import { expect, test } from '@playwright/test';
import {
  DEMO_STAFF,
  copyEvidence,
  openDevice,
  openStaffDevice,
  saveJson,
  snap,
  tableToken,
  usePmServer,
} from '../support';
import type { OrderSnapshot } from '../support';
import {
  GROUP,
  appendCopy,
  captureCopy,
  copyViolations,
  decodeQr,
  expectExtrasOk,
  expectNoViolations,
  extra,
  installSpies,
  readFresh,
  readSpy,
  snapFull,
  recordRequests,
  resetCopy,
  resetSpy,
  saveExtras,
  soundSummary,
  soundsOf,
  tvState,
  waitFor,
} from './release-a/helpers';
import type { CopyCapture, ExtraCheck } from './release-a/helpers';

const pm = usePmServer();
const COPY_FILE = 's2-copy.json';
const EXTRAS_FILE = 's2-extras.json';
/** 3.5: 6 characters of 23456789ABCDEFGHJKMNPQRSTUVWXYZ, shown as XXX-XXX. */
const BILL_CODE = /^[2-9A-HJKMNP-Z]{3}-[2-9A-HJKMNP-Z]{3}$/;
const NICK = 'ZXNICK481';
const EXTRA_WAIT = { timeout: 2_000 };

test('13.2-2 cash with bill code: scanner burst, one lookup, change Rp23.000, C6 and TV', async ({ browser }) => {
  test.setTimeout(150_000);
  const { server, fixtures, api } = pm;
  const measured: Record<string, unknown> = { completed: false };
  const save = () => saveJson(GROUP, 's2-measured', measured);
  const extras: ExtraCheck[] = [];
  const saveX = () => saveExtras(EXTRAS_FILE, extras);
  resetCopy(COPY_FILE);
  saveX();
  save();

  const tv = await openDevice(browser, 'tv', server);
  await installSpies(tv.context, { fakeSpeech: true });
  const kasir = await openStaffDevice(browser, 'cashier', server, DEMO_STAFF.cashier);
  const kitchen = await openStaffDevice(browser, 'kitchen', server, DEMO_STAFF.kitchen);
  await installSpies(kitchen.context);
  const phone = await openDevice(browser, 'phone', server);
  await installSpies(phone.context);
  const k = kasir.page;
  const p = phone.page;
  const billRequests = recordRequests(k, /^\/api\/staff\/bills\//);

  await test.step('TV: /tv/demo opens with sound on', async () => {
    await tv.page.goto(`/tv/${fixtures.outlet_a}`);
    await tv.page.getByRole('button', { name: 'Aktifkan Suara' }).click();
    // 04 3.8 sound state. rerun-1 test fix: the state is status text beside the "Atur Suara"
    // button, which it describes (HCI-F03; BUILD_SPEC 10.0 and 0.3), not the button's label.
    const soundButton = tv.page.getByRole('button', { name: 'Atur Suara' });
    await expect(soundButton).toBeVisible();
    await expect(soundButton).toHaveAccessibleDescription(/^\s*Suara aktif\s*$/);
    appendCopy(COPY_FILE, await captureCopy(tv.page, 'tv', 'empty, sound on'));
    await resetSpy(tv.page);
  });

  await test.step('kitchen: the board opens with ticket sound on', async () => {
    await kitchen.page.goto(kitchen.session.login.redirect_to);
    const gate = kitchen.page.getByText('Bunyi tiket belum aktif. Ketuk layar sekali.');
    await expect(gate).toBeVisible();
    await gate.tap();
    await expect(gate).toBeHidden();
    await resetSpy(kitchen.page);
  });

  const scan = k.getByRole('textbox', { name: 'Pindai atau ketik kode tagihan' });
  await test.step('cashier: S2 "Tagihan Tunai" opens with the scanner field focused', async () => {
    const res = await k.goto('/staff/kasir');
    expect(res?.status()).toBe(200);
    await expect(k.getByRole('tab', { name: /^Tagihan Tunai/ })).toHaveAttribute('aria-selected', 'true');
    await expect(scan).toBeFocused();
    appendCopy(COPY_FILE, await captureCopy(k, 'staff', 'S2 empty'));
  });

  let token = '';
  await test.step('phone: orders cash at Meja 3 for Rp27.000 (C1, C3)', async () => {
    await p.goto(`/q/${tableToken(fixtures, 3)}`);
    await expect(p.getByRole('banner')).toContainText('Meja 3');
    await p.getByRole('button', { name: 'Tambah Nasi Goreng Telur' }).tap();
    const sheet = p.getByRole('dialog', { name: 'Nasi Goreng Telur' });
    await sheet.getByRole('radio', { name: 'Level 1' }).check();
    await sheet.getByRole('button', { name: 'Tambah ke Keranjang · Rp17.000' }).tap();
    await expect(sheet).toBeHidden();
    await p.getByRole('button', { name: 'Tambah Pangsit Goreng' }).tap();
    await expect(p.getByRole('link', { name: /Lihat Keranjang/ })).toContainText('2 item · Rp27.000');
    await p.getByRole('link', { name: /Lihat Keranjang/ }).tap();
    await p.getByRole('radio', { name: /^Tunai/ }).check();
    // optional nickname (C3), used as a canary for the TV privacy rule (D6)
    await p.getByRole('textbox', { name: 'Nama panggilan (opsional)' }).fill(NICK);
    const cta = p.getByRole('button', { name: 'Dapatkan Kode Tagihan · Rp27.000' });
    await expect(cta).toBeEnabled();
    await snap(p, GROUP, 's2-01-phone-checkout-cash');
    appendCopy(COPY_FILE, await captureCopy(p, 'customer', 'C3 checkout cash'));
    const created = p.waitForResponse((r) => r.url().endsWith('/api/orders') && r.request().method() === 'POST');
    await cta.tap();
    expect((await created).status()).toBe(201);
    await p.waitForURL(/\/pesanan\/[A-Za-z0-9_-]{22}$/);
    token = new URL(p.url()).pathname.split('/').pop()!;
  });

  let billCode = '';
  let scanned = '';
  await test.step('phone: C5 shows a K7P-4Q2-style code and its QR', async () => {
    const badge = p.locator('[data-identifier="bill"]');
    await expect(badge).toBeVisible();
    billCode = (await badge.locator('[aria-hidden="true"]').textContent())!.trim();
    measured.bill_code = billCode;
    expect(billCode).toMatch(BILL_CODE);
    // spelled out for screen readers (c5.code_aria; an sr-only span next to the aria-hidden code)
    await expect(badge).toContainText(`Kode tagihan ${billCode.replace('-', '').split('').join(' ')}`);
    await expect(p.getByText('Rp27.000').first()).toBeVisible();

    const qr = p.locator(`img[src="/pesanan/${token}/bill.svg"]`);
    await expect(qr).toBeVisible();
    const svg = await phone.context.request.get(`/pesanan/${token}/bill.svg`);
    expect(svg.status()).toBe(200);
    expect(svg.headers()['content-type']).toContain('image/svg+xml');
    // what a scanner reads from the phone screen (3.5: "PM-" + display code)
    const values = await decodeQr(qr);
    measured.c5_qr_decoded = values;
    expect(values).toEqual([`PM-${billCode}`]);
    scanned = values[0];

    const snapNow = (await api.order(token)) as OrderSnapshot;
    expect(snapNow.bill?.display_code).toBe(billCode);
    expect(snapNow.bill?.qr_payload).toBe(`PM-${billCode}`);
    expect(snapNow.totals.total).toBe(27_000);

    await extra(extras, 'C5 h1 c5.h1', '02 c5.h1', () =>
      expect(p.getByRole('heading', { level: 1 })).toHaveText('Tunjukkan kode ini ke kasir', EXTRA_WAIT),
    );
    await extra(extras, 'C5 QR alt text c5.qr_alt', '02 c5.qr_alt', () =>
      expect(qr).toHaveAttribute('alt', `Kode QR tagihan ${billCode}`, EXTRA_WAIT),
    );
    await extra(extras, 'C5 deadline "Berlaku sampai pukul {jam}"', '10.1 C5', () =>
      expect(p.getByText(/Berlaku sampai pukul \d{2}\.\d{2}/).first()).toBeVisible(EXTRA_WAIT),
    );
    saveX();
    await snapFull(p, 's2-02-phone-c5');
    appendCopy(COPY_FILE, await captureCopy(p, 'customer', 'C5 bill code'));
    save();
  });

  await test.step('cashier: the new bill appears in the pending list (cash_bill.created)', async () => {
    const row = k.getByRole('region', { name: /^Tagihan tunai/ }).getByRole('button', { name: new RegExp(billCode) });
    await expect(row).toBeVisible({ timeout: 5_000 });
    // the live list update must not take the scanner's focus
    await expect(scan).toBeFocused();
    await snap(k, GROUP, 's2-03-cashier-pending');
  });

  await test.step('cashier: scanner-speed burst plus Enter twice gives one lookup and no confirm', async () => {
    billRequests.length = 0;
    const lookedUp = k.waitForResponse((r) => r.request().method() === 'GET' && new URL(r.url()).pathname.startsWith('/api/staff/bills/'));
    const t0 = Date.now();
    await k.keyboard.type(scanned, { delay: 5 });
    await k.keyboard.press('Enter');
    await k.waitForTimeout(10);
    await k.keyboard.press('Enter');
    measured.burst_ms = Date.now() - t0;
    expect((await lookedUp).status()).toBe(200);
    // let any late handler fire (the 700 ms scanner guard of SEC-32 and more)
    await k.waitForTimeout(1_500);

    const lookups = billRequests.filter((r) => r.method === 'GET');
    const confirms = billRequests.filter((r) => r.method === 'POST' && r.path.endsWith('/confirm-cash'));
    measured.requests_after_burst = billRequests.map((r) => ({ ms: r.t - t0, method: r.method, path: r.path }));
    expect(lookups, 'GET /api/staff/bills/{code} after the burst').toHaveLength(1);
    expect(confirms, 'confirm-cash requests after the burst').toHaveLength(0);

    await expect(k.getByRole('heading', { name: `Tagihan ${billCode}` })).toBeVisible();
    // SEC-32: after lookup focus goes to "Uang diterima", never to the confirm button
    const money = k.getByRole('complementary', { name: 'Pembayaran tunai' }).getByRole('textbox', { name: 'Uang diterima' });
    await expect(money).toBeFocused();
    await expect(k.getByRole('button', { name: 'Konfirmasi Tunai · Rp27.000' })).toBeDisabled();
    await snap(k, GROUP, 's2-04-cashier-bill-open');
    appendCopy(COPY_FILE, await captureCopy(k, 'staff', 'S2 bill open'));
    save();
  });

  let queueCode = '';
  let orderId = '';
  const success = k.getByRole('region', { name: 'Lunas. Pesanan masuk ke dapur.' });
  await test.step('cashier: Rp50.000 shows "Kembalian Rp23.000"; confirming creates one payment', async () => {
    const panel = k.getByRole('complementary', { name: 'Pembayaran tunai' });
    await k.keyboard.type('50000', { delay: 120 });
    await expect(panel.getByRole('textbox', { name: 'Uang diterima' })).toHaveValue('50.000');
    await expect(panel).toContainText(/Kembalian\s*Rp23\.000/, { useInnerText: true });
    const confirm = k.getByRole('button', { name: 'Konfirmasi Tunai · Rp27.000' });
    await expect(confirm).toBeEnabled();
    await snap(k, GROUP, 's2-05-cashier-change');
    appendCopy(COPY_FILE, await captureCopy(k, 'staff', 'S2 change shown'));

    const confirmed = k.waitForResponse((r) => r.url().endsWith('/confirm-cash') && r.request().method() === 'POST');
    await confirm.click();
    const res = await confirmed;
    expect(res.status()).toBe(200);
    orderId = /\/api\/staff\/bills\/([^/]+)\/confirm-cash$/.exec(new URL(res.url()).pathname)?.[1] ?? '';
    const body = (await res.json()) as { queue_code: string; total: number; amount_received: number; change_due: number };
    expect(body).toMatchObject({ total: 27_000, amount_received: 50_000, change_due: 23_000 });
    queueCode = body.queue_code;
    measured.queue_code = queueCode;
    expect(queueCode).toMatch(/^A-\d{3}$/);
    expect(billRequests.filter((r) => r.path.endsWith('/confirm-cash'))).toHaveLength(1);

    await expect(success).toBeVisible();
    await expect(success).toContainText(new RegExp(`Nomor antrean\\s*${queueCode}`), { useInnerText: true });
    await expect(success).toContainText(/Kembalian\s*Rp23\.000/, { useInnerText: true });
    await extra(extras, 'S2 success panel: receipt and tracking QR from /staff/orders/{id}/qr.svg, "Cetak Struk", "Tagihan Berikutnya"', '10.2 S2', async () => {
      const qrs = success.locator('img[src*="/qr.svg"]');
      await expect(qrs.first()).toBeVisible(EXTRA_WAIT);
      measured.success_qr_srcs = await qrs.evaluateAll((els) => els.map((e) => e.getAttribute('src')));
      expect(measured.success_qr_srcs as string[]).toEqual(expect.arrayContaining([expect.stringMatching(/^\/staff\/orders\/[^/]+\/qr\.svg/)]));
      await expect(success.getByRole('button', { name: 'Cetak Struk' })).toBeVisible(EXTRA_WAIT);
      await expect(success.getByRole('button', { name: 'Tagihan Berikutnya' })).toBeVisible(EXTRA_WAIT);
    });
    saveX();
    await snap(k, GROUP, 's2-06-cashier-success');
    appendCopy(COPY_FILE, await captureCopy(k, 'staff', 'S2 success'));
    save();
  });

  await test.step('phone: turns to C6 with the same queue code (no reload)', async () => {
    await expect(p.getByRole('heading', { level: 1 })).toHaveText('Menunggu giliran dapur', { timeout: 5_000 });
    await expect(p.getByText('Pembayaran tunai diterima. Pesananmu masuk antrean dapur.')).toBeVisible();
    await expect(p.locator('[data-queue-hero]')).toHaveText(new RegExp(`^Nomor antrean\\s*${queueCode}$`));
    expect(new URL(p.url()).pathname).toBe(`/pesanan/${token}`);
    const log = await readSpy(p);
    // the change arrived on the order stream, not through a reload
    expect(log.sse.some((e) => e.type === 'order' && (JSON.parse(e.data) as OrderSnapshot).queue_code === queueCode)).toBe(true);
    await snapFull(p, 's2-07-phone-c6');
    appendCopy(COPY_FILE, await captureCopy(p, 'customer', 'C6 after cash'));
  });

  await test.step('TV: queues the code with S1 (audio spy), never the nickname', async () => {
    await expect.poll(async () => (await tvState(tv.page)).prep, { timeout: 5_000 }).toContain(queueCode);
    const log = await waitFor('S1 on the TV', async () => {
      const l = await readSpy(tv.page);
      return soundsOf(l, 'S1').length > 0 ? l : undefined;
    }, 5_000);
    const queued = log.sse.find((e) => e.type === 'tv.order_queued');
    expect(queued).toBeTruthy();
    expect(JSON.parse(queued!.data)).toMatchObject({ order: { code: queueCode } });
    const s1 = soundsOf(log, 'S1');
    measured.tv_sounds = soundSummary(log);
    measured.tv_s1_after_queued_ms = s1[0].t - queued!.t;
    expect(s1).toHaveLength(1);
    expect(s1[0].t).toBeGreaterThanOrEqual(queued!.t);
    await saveJson(GROUP, 's2-spy-tv', { sounds: soundSummary(log), sse: log.sse });

    // D6 / 10.3: a nickname typed at checkout never reaches the TV HTML, snapshot or stream
    const html = await tv.page.content();
    const snapshot = await (await tv.context.request.get(`/api/tv/${fixtures.outlet_a}/snapshot`)).text();
    measured.tv_nickname_found = {
      dom: html.includes(NICK),
      snapshot: snapshot.includes(NICK),
      stream: log.sse.some((e) => e.data.includes(NICK)),
    };
    expect(measured.tv_nickname_found).toEqual({ dom: false, snapshot: false, stream: false });
    await snap(tv.page, GROUP, 's2-08-tv-queued');
    appendCopy(COPY_FILE, await captureCopy(tv.page, 'tv', 'code queued'));
  });

  await test.step('kitchen: the cash-paid ticket arrives in "Antre" with S3', async () => {
    const ticket = kitchen.page
      .getByRole('region', { name: 'Papan antrean dapur' })
      .getByRole('region', { name: /^Antre\b/ })
      .getByRole('article', { name: queueCode });
    await expect(ticket).toBeVisible({ timeout: 3_000 });
    await expect(ticket).toContainText('Meja 3');
    const log = await waitFor('S3 on the kitchen board', async () => {
      const l = await readSpy(kitchen.page);
      return soundsOf(l, 'S3').length > 0 ? l : undefined;
    }, 5_000);
    measured.kitchen_sounds = soundSummary(log);
    expect(soundsOf(log, 'S3')).toHaveLength(1);
    // D-31: nicknames on tickets only when the outlet switch is on (default off)
    await extra(extras, 'kitchen ticket hides the nickname (switch default off)', '10.0 D-31; 10.2 S4', () =>
      expect(ticket).not.toContainText(NICK, EXTRA_WAIT),
    );
    saveX();
    await snap(kitchen.page, GROUP, 's2-09-kitchen-antre');
    appendCopy(COPY_FILE, await captureCopy(kitchen.page, 'staff', 'kitchen cash ticket'));
  });

  await test.step('cashier: "Tagihan Berikutnya" returns focus to the scanner field (S2)', async () => {
    await extra(extras, '"Tagihan Berikutnya" puts focus back on the scanner input', '10.2 S2', async () => {
      await success.getByRole('button', { name: 'Tagihan Berikutnya' }).click(EXTRA_WAIT);
      await expect(scan).toBeFocused(EXTRA_WAIT);
      await expect(success).toBeHidden(EXTRA_WAIT);
    });
    saveX();
  });

  measured.order_id = orderId;
  measured.console_errors = { phone: phone.consoleErrors, cashier: kasir.consoleErrors, kitchen: kitchen.consoleErrors, tv: tv.consoleErrors };
  measured.completed = true;
  saveX();
  save();
  await copyEvidence(GROUP, server.logPath, 's2-server.log');
});

test('13.2-2 rules: copy, branding, privacy, honesty and screen details on the scenario 2 screens', async () => {
  const measured = readFresh<{ completed: boolean }>('s2-measured.json');
  expect(measured.completed, 'the scenario 2 test finished, so every screen was captured').toBe(true);
  const captures = readFresh<CopyCapture[]>(COPY_FILE);
  test.info().annotations.push({ type: 'captures', description: captures.map((c) => `${c.surface}:${c.state}`).join(', ') });
  expect(captures.length, 'screens captured by the scenario 2 test').toBeGreaterThanOrEqual(10);
  expectNoViolations(
    copyViolations(captures, {
      tvForbidden: [NICK, 'Rp', 'Meja 3', 'Nasi Goreng Telur', 'Pangsit Goreng', 'Tunai di kasir'],
    }),
  );
  expectExtrasOk(readFresh<ExtraCheck[]>(EXTRAS_FILE));
});
