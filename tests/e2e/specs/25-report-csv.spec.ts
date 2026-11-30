/**
 * BUILD_SPEC 13.2 additional scenario "report tiles equal the CSV per the S7 AC, with one voided
 * order present" (10.2 S7 AC, 5.10 CSV, 5.5 routes; 03 S7).
 *
 * Data of one business date: two QRIS table orders (one voided afterwards), a customer cash bill
 * confirmed by the cashier (with a nickname that must never reach the CSV), a counter cash order,
 * a counter QRIS order, and a cancelled unpaid bill (not a CSV row, never in omzet).
 */
import * as fs from 'node:fs';
import { expect, test } from '@playwright/test';
import {
  DEMO_STAFF,
  loginStaff,
  openStaffDevice,
  saveJson,
  saveText,
  snap,
  tableToken,
  usePmServer,
} from '../support';
import type { StaffSession } from '../support';
import {
  DASHES,
  GROUP,
  businessDate,
  confirmCustomerCash,
  counterCashOrder,
  counterLines,
  parseCsv,
  rupiah,
  rupiahIn,
} from './extra-b/helpers';

const pm = usePmServer();

const HEADER =
  'tanggal_operasional,waktu_lunas,nomor_antrean,kanal,mode_layanan,meja,metode_bayar,jumlah_item,subtotal,pajak,biaya_layanan,total,uang_diterima,kembalian,status,dikonfirmasi_oleh';

interface ReportRow {
  order_id: string;
  queue_code: string;
  total: number;
  status: string;
  payment_method: string;
  voidable: boolean;
}

test('S7 KPI tiles equal the CSV of the same date (omzet, lunas, item, Tunai and QRIS, void line)', async ({ browser }) => {
  const api = pm.api;
  const date = await businessDate(api);

  // ---- data ----
  const kasirCtx = await browser.newContext({ baseURL: pm.server.url });
  const kasir: StaffSession = await loginStaff(kasirCtx, pm.server, DEMO_STAFF.cashier);

  const q1 = await api.placeOrder({
    tableToken: tableToken(pm.fixtures, 1),
    payment: 'qris',
    lines: [{ item: 'Mie Goreng Pedas', options: ['Level 2'] }, { item: 'Es Teh Manis' }],
  });
  await api.demoSettle(q1.public_token);
  const q2 = await api.placeOrder({
    tableToken: tableToken(pm.fixtures, 2),
    payment: 'qris',
    lines: [{ item: 'Nasi Goreng Telur', options: ['Level 1'] }, { item: 'Jeruk Peras' }],
  });
  await api.demoSettle(q2.public_token);
  const nick = 'ZXNICK481';
  const c3 = await api.placeOrder({
    tableToken: tableToken(pm.fixtures, 3),
    payment: 'cash',
    nickname: nick,
    lines: [{ item: 'Kopi Susu', qty: 2 }],
  });
  const c3paid = await confirmCustomerCash(kasir, c3.order.bill!.display_code, 50000);
  const k4 = await counterCashOrder(kasir, api, [{ item: 'Pangsit Goreng' }, { item: 'Air Mineral' }], 20000);
  const menu = await api.menu('demo');
  const k5Lines = [{ item: 'Tahu Crispy' }];
  const k5 = await kasir.post<{ order: { order_id: string } }>(
    '/api/staff/orders',
    { lines: counterLines(menu, k5Lines), nickname: null, expected_total: 8000, payment: { method: 'qris' } },
    { idempotencyKey: true },
  );
  await kasir.demoSettleCounter(k5.order.order_id);
  // a cancelled unpaid cash bill: never a CSV row, never omzet
  const x6 = await api.placeOrder({ tableToken: tableToken(pm.fixtures, 6), payment: 'cash', lines: [{ item: 'Kentang Goreng' }] });
  await api.post(`/api/orders/${x6.public_token}/cancel`, undefined, { idempotencyKey: true });

  // void the second QRIS order as the owner (own PIN, refund through the Midtrans dashboard)
  const ownerDev = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.owner);
  const owner = ownerDev.session;
  const before = await owner.get<ReportRow[]>(`/api/admin/reports/daily/orders?date=${date}`);
  const q2code = (await api.order(q2.public_token)).queue_code!;
  const q2row = before.find((r) => r.queue_code === q2code);
  expect(q2row, `report row of ${q2code}`).toBeTruthy();
  const voided = await owner.raw(
    'POST',
    `/api/admin/orders/${q2row!.order_id}/void`,
    { reason: 'Salah input uji', step_up_pin: DEMO_STAFF.owner.pin, refund: 'gateway_dashboard' },
    { idempotencyKey: true },
  );
  expect(voided.status(), 'owner void').toBe(200);

  // ---- the page ----
  const page = ownerDev.page;
  await page.goto(`/staff/laporan?tanggal=${date}`);
  await expect(page.getByRole('heading', { level: 1 })).toContainText('Laporan');
  const kpi = async (key: string) => (await page.locator(`[data-kpi="${key}"]`).first().innerText()).replace(/\s+/g, ' ').trim();
  await expect(page.locator('[data-kpi="voids"]')).toBeVisible();
  const tiles = {
    omzet: await kpi('omzet'),
    paid: await kpi('paid'),
    avg: await kpi('avg'),
    items: await kpi('items'),
    cash: await kpi('cash'),
    qris: await kpi('qris'),
    voids: await kpi('voids'),
    channels: await kpi('channels'),
    modes: await kpi('modes'),
    cancelled: await kpi('cancelled'),
  };
  await snap(page, GROUP, 's7-report-tiles', { fullPage: true });

  // ---- the CSV, downloaded through "Unduh CSV" ----
  const link = page.getByRole('link', { name: 'Unduh CSV' });
  await expect(link).toHaveAttribute('href', `/staff/laporan/${date}.csv`);
  const [download] = await Promise.all([page.waitForEvent('download'), link.click()]);
  expect(download.suggestedFilename()).toBe(`laporan-${date}.csv`);
  const bytes = fs.readFileSync(await download.path());
  const raw = await owner.raw('GET', `/staff/laporan/${date}.csv`);
  const h = raw.headers();
  expect(raw.status()).toBe(200);
  expect(h['content-type']).toBe('text/csv; charset=utf-8');
  expect(h['content-disposition']).toBe(`attachment; filename="laporan-${date}.csv"`);
  expect(h['x-content-type-options']).toBe('nosniff');
  expect(h['cache-control']).toContain('no-store');
  expect(bytes.subarray(0, 3).equals(Buffer.from([0xef, 0xbb, 0xbf])), 'UTF-8 BOM').toBe(true);
  const text = bytes.subarray(3).toString('utf8');
  await saveText(GROUP, `s7-laporan-${date}`, text, 'csv');
  expect(text.split('\r\n').length, 'CRLF line ends').toBeGreaterThan(1);
  expect(/[^\r]\n/.test(text), 'no bare LF').toBe(false);
  const rows = parseCsv(text).filter((r) => r.length > 1 || r[0] !== '');
  expect(rows[0].join(','), 'header row exactly (5.10)').toBe(HEADER);
  const firstData = text.split('\r\n')[1] ?? '';
  expect(firstData.startsWith('"'), 'every field quoted').toBe(true);
  const col = Object.fromEntries(rows[0].map((name, i) => [name, i]));
  const data = rows.slice(1).map((r) => Object.fromEntries(Object.entries(col).map(([k, i]) => [k, r[i]])));

  // what the CSV says (5.10 values)
  expect(data.length, 'one row per paid or voided order (5 of them; the cancelled bill is absent)').toBe(5);
  const kept = data.filter((r) => r.status !== 'Void');
  const voids = data.filter((r) => r.status === 'Void');
  const num = (v: string) => Number(v);
  const sum = (rs: typeof data, k: string) => rs.reduce((s, r) => s + num(r[k]), 0);
  const byMethod = (m: string) => kept.filter((r) => r.metode_bayar === m);
  const fromCsv = {
    omzet: sum(kept, 'total'),
    paid: kept.length,
    items: sum(kept, 'jumlah_item'),
    cash: { amount: sum(byMethod('Tunai'), 'total'), count: byMethod('Tunai').length },
    qris: { amount: sum(byMethod('QRIS'), 'total'), count: byMethod('QRIS').length },
    voids: { count: voids.length, amount: sum(voids, 'total') },
  };

  // ---- the 10.2 S7 AC: tiles equal the CSV ----
  const tilesNum = {
    omzet: rupiahIn(tiles.omzet),
    paid: Number(tiles.paid.replace(/\D/g, '')),
    items: Number(tiles.items.replace(/\D/g, '')),
    cash: { amount: rupiahIn(tiles.cash), count: Number(/(\d+) pesanan/.exec(tiles.cash)?.[1]) },
    qris: { amount: rupiahIn(tiles.qris), count: Number(/(\d+) pesanan/.exec(tiles.qris)?.[1]) },
    voids: { count: Number(/^(\d+) void/.exec(tiles.voids)?.[1]), amount: rupiahIn(tiles.voids) },
  };
  await saveJson(GROUP, 's7-report-vs-csv', { date, tiles, tilesNum, fromCsv, csvRows: data });
  expect(tilesNum.omzet, 'Omzet = sum(total) of non-Void rows').toBe(fromCsv.omzet);
  expect(tilesNum.paid, 'Pesanan lunas = number of non-Void rows').toBe(fromCsv.paid);
  expect(tilesNum.items, 'Item terjual = sum(jumlah_item) of non-Void rows').toBe(fromCsv.items);
  expect(tilesNum.cash, 'Tunai amount and count').toEqual(fromCsv.cash);
  expect(tilesNum.qris, 'QRIS amount and count').toEqual(fromCsv.qris);
  expect(tilesNum.voids, 'void line = the Void rows').toEqual(fromCsv.voids);
  expect(tiles.voids).toBe(`${fromCsv.voids.count} void (${rupiah(fromCsv.voids.amount)}) sudah dikurangkan dari omzet.`);
  // 03 AC-S7-03: Rata-rata = omzet / lunas, rounded to the rupiah
  expect(rupiahIn(tiles.avg)).toBe(Math.round(fromCsv.omzet / fromCsv.paid));

  // ---- and both equal what was sold (so they are not equal by being equally wrong) ----
  expect(fromCsv).toEqual({
    omzet: 20000 + 24000 + 14000 + 8000,
    paid: 4,
    items: 2 + 2 + 2 + 1,
    cash: { amount: 24000 + 14000, count: 2 },
    qris: { amount: 20000 + 8000, count: 2 },
    voids: { count: 1, amount: 24000 },
  });

  // ---- CSV row values (5.10) ----
  const q1code = (await api.order(q1.public_token)).queue_code!;
  const byCode = Object.fromEntries(data.map((r) => [r.nomor_antrean, r]));
  expect(byCode[q2code].status).toBe('Void');
  expect(byCode[q2code].metode_bayar).toBe('QRIS');
  expect(byCode[q1code]).toMatchObject({ kanal: 'QR Meja', mode_layanan: 'Makan di tempat', meja: 'Meja 1', metode_bayar: 'QRIS', dikonfirmasi_oleh: '' });
  expect(byCode[c3paid.queue_code]).toMatchObject({ kanal: 'QR Meja', metode_bayar: 'Tunai', uang_diterima: '50000', kembalian: '26000', dikonfirmasi_oleh: kasir.login.staff.display_name });
  expect(byCode[k4.queue_code]).toMatchObject({ kanal: 'Kasir', mode_layanan: 'Bungkus', metode_bayar: 'Tunai', uang_diterima: '20000', kembalian: '6000' });
  for (const r of data) {
    expect(r.tanggal_operasional).toBe(date);
    expect(r.waktu_lunas).toMatch(/^\d{2}\.\d{2}$/);
    expect(['QR Meja', 'QR Konter', 'Kasir']).toContain(r.kanal);
    expect(['Makan di tempat', 'Bungkus']).toContain(r.mode_layanan);
    expect(['QRIS', 'Tunai']).toContain(r.metode_bayar);
  }
  // no nickname, note, token, bill code or gateway reference (5.10, 06 SEC-65)
  expect(text).not.toContain(nick);
  for (const t of [q1.public_token, q2.public_token, c3.public_token]) expect(text).not.toContain(t);
  expect(text).not.toContain(c3.order.bill!.display_code);

  // the "Pesanan hari ini" table lists the same orders, the void among them
  const ordersCard = page.locator('[data-orders-count]');
  await expect(ordersCard).toHaveAttribute('data-orders-count', String(data.length));
  await expect(ordersCard).toHaveAttribute('data-voids-count', '1');

  // the JSON report agrees (5.5)
  const json = await owner.get<{ totals: { omzet: number; kept_orders: number; items_sold: number; voided_orders: number; voided_amount: number }; by_method: Array<{ key: string; orders: number; amount: number }> }>(
    `/api/admin/reports/daily?date=${date}`,
  );
  expect(json.totals).toMatchObject({ omzet: fromCsv.omzet, kept_orders: fromCsv.paid, items_sold: fromCsv.items, voided_orders: 1, voided_amount: 24000 });
  expect(DASHES.test(await page.locator('main').innerText()), 'no U+2013 or U+2014 on S7').toBe(false);
  await kasirCtx.close();
});

test('S7 a past day without sales shows zero tiles and a CSV with the header only', async ({ browser }) => {
  const ownerDev = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.owner);
  const today = await businessDate(pm.api);
  const yesterday = new Date(Date.parse(`${today}T00:00:00Z`) - 86_400_000).toISOString().slice(0, 10);
  await ownerDev.page.goto(`/staff/laporan?tanggal=${yesterday}`);
  await expect(ownerDev.page.locator('[data-kpi="omzet"]')).toHaveText('Rp0');
  await expect(ownerDev.page.locator('[data-kpi="paid"]')).toHaveText('0');
  const res = await ownerDev.session.raw('GET', `/staff/laporan/${yesterday}.csv`);
  expect(res.status()).toBe(200);
  const body = (await res.body()).subarray(3).toString('utf8');
  const rows = parseCsv(body).filter((r) => r.length > 1 || r[0] !== '');
  expect(rows.map((r) => r.join(','))).toEqual([HEADER]);
  // a malformed file name is 404, never a crash (5.5 `{file}` rule)
  expect((await ownerDev.session.raw('GET', `/staff/laporan/${yesterday}.xlsx`)).status()).toBe(404);
  await snap(ownerDev.page, GROUP, 's7-past-day-empty');
});
