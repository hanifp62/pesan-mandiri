/**
 * BUILD_SPEC 13.2 release-blocking scenario 5, "Expiry and recovery": QRIS order, advance the clock
 * past the deadline plus grace, run jobs: C7 shows C-06 exactly (no "saldo terpotong" claim),
 * "Buat QRIS Baru" creates a re-priced order; cash order past its deadline: cashier lookup shows
 * C-12, "Buat Ulang Tagihan" creates a new bill whose code the phone follows through `replaced_by`.
 *
 * Spec behind it: 3.4.4 (QRIS validity, sweeper at payment_expires_at + 30 s; cash bill validity
 * without grace), 7.5 (sweeper), 10.0 honesty rule and the C-06 correction, 10.1 C4 ("Memeriksa
 * pembayaran terakhir..." until the sweeper decides), C5 (replaced banner with link to
 * `replaced_by`), C7 (`final-qris-expired`, reorder re-priced: TOTAL_CHANGED shows the new total
 * before creating, confirm sends `expected_total`), 10.2 S2 (expired C-12 with "Buat Ulang
 * Tagihan"), 5.3 and 5.4 routes, 5.8 C-01 and C-12.
 *
 * Evidence: tests/e2e/evidence/release-b/14-*.
 */
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import { DEMO_STAFF, loginStaff, openDevice, saveJson, snap, tableToken, usePmServer } from '../support';
import { GROUP, balanceClaims, dbRows, hhmm, itemId, orderRows, rupiah, setPrice } from './release-b/helpers';

const pm = usePmServer();

// binding texts: 10.0 correction (C-06), 5.8 (C-01, C-12), 10.1 C5 (replaced banner)
const C06 =
  'Waktu bayar QRIS habis. Pesanan belum masuk dapur. Kalau saldomu sempat terpotong, tunjukkan halaman ini ke kasir agar dicek.';
const C01 =
  'Harga beberapa menu berubah sejak menu dibuka. Pesanan belum dibuat dan belum ada pembayaran. Cek total baru sebelum memesan.';
const c12 = (kode: string, jam: string) =>
  `Tagihan ${kode} kedaluwarsa pukul ${jam}. Belum ada uang yang dicatat dan pesanan belum masuk dapur. Buat ulang tagihan dengan harga dan stok terbaru.`;
const REPLACED = 'Kasir membuat tagihan baru untuk pesananmu.';

/** The order document's state (`data-order-state` of `[data-order-doc]`, 02 1.3). */
const stateOf = (page: Page) => page.locator('[data-order-doc]');

/** Text of a message banner (title, a space, body) inside `box`. */
async function bannerText(box: ReturnType<Page['locator']>): Promise<string> {
  const title = (await box.locator('.banner-title').textContent())?.trim() ?? '';
  const body = (await box.locator('.banner-body').allTextContents()).join(' ').trim();
  return [title, body].filter(Boolean).join(' ');
}

test('13.2-5 QRIS: past the deadline plus grace C7 shows C-06 exactly with no balance claim, and "Buat QRIS Baru" creates a re-priced order only after the new total is confirmed', async ({
  browser,
}) => {
  const { server, api, fixtures } = pm;
  const esTehId = itemId(await api.menu(), 'Es Teh Manis');
  const phone = await openDevice(browser, 'phone', server);
  const page = phone.page;
  const evidence: Record<string, unknown> = {};

  let token = '';
  await test.step('phone: Meja 3, Es Teh Manis, QRIS: C4 shows the QR and the countdown', async () => {
    await page.goto(`/q/${tableToken(fixtures, 3)}`);
    await page.getByRole('button', { name: 'Tambah Es Teh Manis' }).click();
    await page.getByRole('dialog', { name: 'Es Teh Manis' }).getByRole('button', { name: 'Tambah ke Keranjang · Rp5.000' }).click();
    await page.getByRole('link', { name: /Lihat Keranjang/ }).click();
    await page.getByRole('radio', { name: /^QRIS/ }).check();
    await page.getByRole('button', { name: 'Buat QRIS · Rp5.000' }).click();
    await page.waitForURL(/\/pesanan\/[A-Za-z0-9_-]{22}$/);
    token = new URL(page.url()).pathname.split('/').pop()!;
    await expect(page.getByRole('heading', { level: 1, name: 'Bayar dengan QRIS' })).toBeVisible();
    await expect(page.getByRole('img', { name: /Kode QR/ })).toBeVisible();
    await expect(stateOf(page)).toHaveAttribute('data-order-state', 'qris-pending');
    await snap(page, GROUP, '14-a1-c4');
  });

  const first = await api.order(token);
  expect(first.qris?.status).toBe('pending');
  expect(first.qris?.qr_shown).toBe(true);
  const deadline = first.qris!.expires_at;
  evidence.created = { token, total: first.totals.total, deadline, server_now: first.server_now };

  await test.step('deadline + 5 s, jobs run: still unpaid and not expired (30 s grace, 3.4.4); C4 says "Memeriksa pembayaran terakhir..."', async () => {
    await api.advanceClock({ ms: deadline - (await api.serverNow()) + 5_000 });
    await api.runJobs();
    const snap5 = await api.order(token);
    expect([snap5.status, snap5.payment_status]).toEqual(['pending_payment', 'pending']);
    // the tab comes back to the front: the page fetches the snapshot (6.5 rule 5)
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
    await expect(page.getByText('Memeriksa pembayaran terakhir...')).toBeVisible({ timeout: 20_000 });
    await expect(page.getByRole('img', { name: /Kode QR/ })).toBeHidden();
    await snap(page, GROUP, '14-a2-c4-checking');
  });

  await test.step('deadline + 31 s, jobs run: the order is cancelled as expired; C7 final-qris-expired shows C-06 exactly', async () => {
    await api.advanceClock({ ms: deadline - (await api.serverNow()) + 31_000 });
    await api.runJobs();
    const expired = await api.order(token);
    expect([expired.status, expired.payment_status, expired.cancelled_by]).toEqual(['cancelled', 'expired', 'system']);
    await expect(stateOf(page)).toHaveAttribute('data-order-state', 'final-qris-expired', { timeout: 20_000 });
    await expect(page.getByRole('heading', { level: 1, name: 'Waktu pembayaran habis' })).toBeVisible();
    await expect(page.getByText(C06, { exact: true })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Buat QRIS Baru' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Bayar di Kasir' })).toBeVisible();
    // 10.0 honesty rule: a QR was shown, so no string may claim no balance was deducted
    // (the detector itself finds a claim: the C-07 catalogue text says "belum ada saldo terpotong")
    expect(balanceClaims('Pesanan tersimpan dan belum ada saldo terpotong.')).toEqual(['belum ada saldo terpotong']);
    const html = await page.content();
    const visible = await page.locator('body').innerText();
    const json = JSON.stringify(expired);
    evidence.balance_claims = { html: balanceClaims(html), visible: balanceClaims(visible), snapshot: balanceClaims(json) };
    expect(evidence.balance_claims).toEqual({ html: [], visible: [], snapshot: [] });
    await snap(page, GROUP, '14-a3-c7-qris-expired', { fullPage: true });
  });

  // the owner changes the price after the expiry (a fresh session: the clock moved 15 min)
  const owner = await openDevice(browser, 'cashier', server);
  const pemilik = await loginStaff(owner.context, server, DEMO_STAFF.owner);
  await setPrice(pemilik, esTehId, 7000);
  const before = orderRows(server).length;

  await test.step('"Buat QRIS Baru" after Es Teh Manis became Rp7.000: C-01 with "Pesan dengan Total Rp7.000", no new order yet', async () => {
    const answer = page.waitForResponse((r) => r.url().endsWith(`/api/orders/${token}/reorder`));
    await page.getByRole('button', { name: 'Buat QRIS Baru' }).click();
    const res = await answer;
    expect(res.status()).toBe(409);
    expect(((await res.json()) as { error: { code: string } }).error.code).toBe('TOTAL_CHANGED');
    const box = page.locator('[data-action-msg]');
    await expect(box.getByRole('button', { name: `Pesan dengan Total ${rupiah(7000)}` })).toBeVisible();
    expect(await bannerText(box)).toBe(C01);
    expect(orderRows(server)).toHaveLength(before);
    await snap(page, GROUP, '14-a4-c7-c01', { fullPage: true });
  });

  await test.step('"Pesan dengan Total Rp7.000" creates one QRIS order at Rp7.000 and opens its C4', async () => {
    const answer = page.waitForResponse((r) => r.url().endsWith(`/api/orders/${token}/reorder`));
    await page.locator('[data-action-msg]').getByRole('button', { name: `Pesan dengan Total ${rupiah(7000)}` }).click();
    const res = await answer;
    expect(res.status()).toBe(201);
    expect((res.request().postDataJSON() as { expected_total: number }).expected_total).toBe(7000);
    await page.waitForURL((u) => /\/pesanan\/[A-Za-z0-9_-]{22}$/.test(u.pathname) && !u.pathname.endsWith(token));
    const newToken = new URL(page.url()).pathname.split('/').pop()!;
    await expect(page.getByRole('heading', { level: 1, name: 'Bayar dengan QRIS' })).toBeVisible();
    await expect(page.getByRole('img', { name: /Kode QR/ })).toBeVisible();
    await expect(page.locator('main').getByText(rupiah(7000), { exact: true }).first()).toBeVisible();
    const rows = orderRows(server);
    expect(rows).toHaveLength(before + 1);
    const created = rows.find((r) => r.public_token === newToken);
    expect(created).toMatchObject({ payment_method: 'qris', status: 'pending_payment', total: 7000 });
    const fresh = await api.order(newToken);
    expect(fresh.lines.map((l) => [l.name, l.unit_price, l.option_labels])).toEqual([['Es Teh Manis', 7000, ['Dingin']]]);
    const old = rows.find((r) => r.public_token === token);
    evidence.after = { old, created };
    expect(old).toMatchObject({ status: 'cancelled', payment_status: 'expired' });
    await snap(page, GROUP, '14-a5-c4-reordered');
  });

  await saveJson(GROUP, '14-a-qris-expiry', evidence);
  await setPrice(pemilik, esTehId, 5000);
});

test('13.2-5 cash: past its deadline the cashier lookup shows C-12, and "Buat Ulang Tagihan" creates a new bill whose code the phone follows through replaced_by', async ({
  browser,
}) => {
  const { server, api, fixtures } = pm;
  const phone = await openDevice(browser, 'phone', server);
  const page = phone.page;
  const evidence: Record<string, unknown> = {};

  let token = '';
  await test.step('phone: Meja 4, Air Mineral, Tunai: C5 shows the bill code and its deadline', async () => {
    await page.goto(`/q/${tableToken(fixtures, 4)}`);
    await page.getByRole('button', { name: 'Tambah Air Mineral' }).click();
    await page.getByRole('link', { name: /Lihat Keranjang/ }).click();
    await page.getByRole('radio', { name: /^Tunai di kasir/ }).check();
    await page.getByRole('button', { name: 'Dapatkan Kode Tagihan · Rp4.000' }).click();
    await page.waitForURL(/\/pesanan\/[A-Za-z0-9_-]{22}$/);
    token = new URL(page.url()).pathname.split('/').pop()!;
    await expect(stateOf(page)).toHaveAttribute('data-order-state', 'cash-pending');
    await snap(page, GROUP, '14-b1-c5');
  });
  const bill = (await api.order(token)).bill!;
  const offset = (await api.order(token)).outlet.utc_offset_minutes;
  await expect(page.getByText(`Berlaku sampai pukul ${hhmm(bill.expires_at, offset)}`)).toBeVisible();
  evidence.bill = bill;

  await test.step('past the deadline (cash bills have no grace) the jobs cancel the bill as expired; the phone shows C7 final-cash-expired', async () => {
    // 65 s past the deadline: the sweeper and the cashier both act in a later minute than the deadline
    await api.advanceClock({ ms: bill.expires_at - (await api.serverNow()) + 65_000 });
    await api.runJobs();
    const s = await api.order(token);
    expect([s.status, s.cancelled_by]).toEqual(['cancelled', 'system']);
    await expect(stateOf(page)).toHaveAttribute('data-order-state', 'final-cash-expired', { timeout: 20_000 });
    await expect(page.getByRole('heading', { level: 1, name: 'Kode tagihan kedaluwarsa' })).toBeVisible();
    await snap(page, GROUP, '14-b2-c7-cash-expired');
  });

  const kasir = await openDevice(browser, 'cashier', server);
  await loginStaff(kasir.context, server, DEMO_STAFF.cashier);
  const panel = kasir.page.getByRole('region', { name: 'Tagihan dibuka' });
  let jamShown = '';
  await test.step('cashier types the code: the lookup shows C-12 with "Buat Ulang Tagihan"', async () => {
    await kasir.page.goto('/staff/kasir');
    const lookup = kasir.page.waitForResponse((r) => r.url().includes(`/api/staff/bills/`) && r.request().method() === 'GET');
    await kasir.page.getByRole('textbox', { name: 'Pindai atau ketik kode tagihan' }).fill(bill.code);
    expect((await lookup).status()).toBe(200);
    const alert = panel.getByRole('alert');
    await expect(alert.getByRole('button', { name: 'Buat Ulang Tagihan' })).toBeVisible();
    const text = (await alert.locator('p').allTextContents()).map((t) => t.trim()).join(' ');
    jamShown = /kedaluwarsa pukul (\d{2}\.\d{2})\./.exec(text)?.[1] ?? '';
    const cancelledAt = dbRows<{ cancelled_at: number }>(server, `SELECT cancelled_at FROM orders WHERE public_token = '${token}'`)[0]
      .cancelled_at;
    evidence.c12 = {
      text,
      jam_shown: jamShown,
      jam_deadline: hhmm(bill.expires_at, offset),
      jam_cancelled: hhmm(cancelledAt, offset),
    };
    // C-12 with the bill code; {jam} is recorded against the deadline (finding RB-02 when they differ)
    expect([c12(bill.display_code, hhmm(bill.expires_at, offset)), c12(bill.display_code, hhmm(cancelledAt, offset))]).toContain(text);
    await snap(kasir.page, GROUP, '14-b3-kasir-c12');
  });

  let newToken = '';
  let newCode = '';
  await test.step('"Buat Ulang Tagihan" creates a new bill at the same total; the cashier panel opens it', async () => {
    const answer = kasir.page.waitForResponse((r) => /\/api\/staff\/bills\/[^/]+\/recreate$/.test(r.url()));
    await panel.getByRole('button', { name: 'Buat Ulang Tagihan' }).click();
    const res = await answer;
    expect(res.status()).toBe(201);
    const body = (await res.json()) as { bill: { display_code: string; bill_code: string; order_id: string } };
    newCode = body.bill.display_code;
    expect(newCode).not.toBe(bill.display_code);
    await expect(panel.getByRole('heading', { name: `Tagihan ${newCode}` })).toBeVisible();
    // title and body are separate paragraphs (no space between them in textContent)
    await expect(panel).toContainText(`Tagihan baru ${newCode} sudah dibuat dengan total yang sama.`);
    await expect(panel).toContainText('Terima uang seperti biasa.');
    const rows = orderRows(server);
    const oldRow = rows.find((r) => r.public_token === token)!;
    const newRow = rows.find((r) => r.id === oldRow.replaced_by_order_id);
    expect(newRow).toMatchObject({ status: 'pending_payment', payment_method: 'cash', total: 4000 });
    newToken = newRow!.public_token;
    evidence.recreated = { old: oldRow, new: newRow, new_code: newCode };
    await snap(kasir.page, GROUP, '14-b4-kasir-recreated');
  });

  await test.step('the phone on the old bill follows replaced_by: banner and "Lihat Pesanan Baru" to the new bill code', async () => {
    expect((await api.order(token)).replaced_by).toBe(newToken);
    await expect(stateOf(page)).toHaveAttribute('data-order-state', 'final-replaced', { timeout: 20_000 });
    await expect(page.getByText(REPLACED, { exact: true })).toBeVisible();
    const link = page.getByRole('link', { name: 'Lihat Pesanan Baru' });
    await expect(link).toHaveAttribute('href', `/pesanan/${newToken}`);
    await snap(page, GROUP, '14-b5-c7-replaced');
    await link.click();
    await page.waitForURL(new RegExp(`/pesanan/${newToken}$`));
    await expect(stateOf(page)).toHaveAttribute('data-order-state', 'cash-pending');
    await expect(page.getByRole('img', { name: `Kode QR tagihan ${newCode}` })).toBeVisible();
    await expect(page.getByText(`sebutkan ${newCode}.`)).toBeVisible();
    await snap(page, GROUP, '14-b6-c5-new-bill');
  });

  await saveJson(GROUP, '14-b-cash-expiry', evidence);
});
