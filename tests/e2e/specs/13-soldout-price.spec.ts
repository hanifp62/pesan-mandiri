/**
 * BUILD_SPEC 13.2 release-blocking scenario 4, "Sold out and price change at checkout": while the
 * phone is on C3, the kitchen marks Pangsit Goreng "Habis" and the admin changes Es Teh Manis to
 * Rp6.000; submit shows C-02 then C-01 with the new total; no order exists until the customer
 * confirms the new total.
 *
 * Spec behind it: 10.1 C3 (TOTAL_CHANGED shows C-01 with "Pesan dengan Total Rp{total}" and
 * "Kembali ke Keranjang"; ITEM_SOLD_OUT shows C-02 with "Hapus {Nama menu}"; AC: the server total
 * always equals the displayed total at submit or the order is refused), 5.8 (C-01, C-02 texts),
 * 4.2 order of checks (availability before the expected total), 5.3 (409 from POST /api/orders),
 * 10.2 S4 ("Atur Ketersediaan", Ada/Habis) and S5 (inline price edit, "Dibaca sebagai").
 *
 * Test 1 is the scenario as written. 10.1 C3 also requires a fresh quote "after every change"
 * (and 02 C3 shows a quote-time price change as `c3.price_changed`), so C-01 can only appear when
 * the change reached the server after the last quote the phone saw. The test therefore holds the
 * phone's menu stream and menu refetch (route abort: the phone keeps sending requests but does
 * not hear the menu events, as on a phone whose stream is slow or down) and makes the price
 * change after the C-02 step, while the phone is still on C3. Test 2 measures the same changes
 * with the live stream (an open C3 learns them before the tap).
 *
 * Evidence: tests/e2e/evidence/release-b/13-*.
 */
import { expect, test } from '@playwright/test';
import type { Page, Response } from '@playwright/test';
import { DEMO_STAFF, loginStaff, openDevice, saveJson, snap, tableToken, usePmServer } from '../support';
import { GROUP, itemId, orderRows, rupiah, setAvailable, setPrice } from './release-b/helpers';

const pm = usePmServer();

// 5.8 catalogue, customer surface (binding texts)
const C02_PANGSIT =
  'Pangsit Goreng baru saja habis. Pesanan belum dibuat dan belum ada pembayaran. Hapus menu itu atau pilih pengganti.';
const C02_GENERIC =
  'Ada menu yang baru saja habis. Pesanan belum dibuat dan belum ada pembayaran. Hapus menu itu atau pilih pengganti.';
const C01 =
  'Harga beberapa menu berubah sejak menu dibuka. Pesanan belum dibuat dan belum ada pembayaran. Cek total baru sebelum memesan.';
let c02AtSubmit = '';

interface OrderCall {
  t: number;
  status: number;
  code: string | null;
  expected_total: number | null;
  token: string | null;
}

/** Every POST /api/orders of the page with its answer (status, error code, the expected_total sent). */
function recordOrderPosts(page: Page): OrderCall[] {
  const calls: OrderCall[] = [];
  page.on('response', async (res: Response) => {
    const req = res.request();
    if (req.method() !== 'POST' || !/\/api\/orders$/.test(new URL(req.url()).pathname)) return;
    let body: Record<string, unknown> = {};
    try {
      body = await res.json();
    } catch {
      /* not JSON */
    }
    const sent = req.postDataJSON() as { expected_total?: number } | null;
    const err = (body.error as { code?: string } | undefined) ?? undefined;
    calls.push({
      t: Date.now(),
      status: res.status(),
      code: err?.code ?? null,
      expected_total: sent?.expected_total ?? null,
      token: (body.public_token as string | undefined) ?? null,
    });
  });
  return calls;
}

/** The text of the C3 message banner as the customer reads it: title, a space, body. */
async function bannerText(page: Page): Promise<string> {
  const msg = page.locator('[data-checkout-msg]');
  const title = (await msg.locator('.banner-title').textContent())?.trim() ?? '';
  const body = (await msg.locator('.banner-body').allTextContents()).join(' ').trim();
  return [title, body].filter(Boolean).join(' ');
}

/** Phone: Meja {n} menu, Pangsit Goreng and Es Teh Manis (default Dingin) in the cart, C3 with QRIS. */
async function openC3WithPangsitAndEsTeh(phone: Page, token: string): Promise<void> {
  await phone.goto(`/q/${token}`);
  await phone.getByRole('button', { name: 'Tambah Pangsit Goreng' }).click();
  await phone.getByRole('button', { name: 'Tambah Es Teh Manis' }).click();
  const sheet = phone.getByRole('dialog', { name: 'Es Teh Manis' });
  await sheet.getByRole('button', { name: 'Tambah ke Keranjang · Rp5.000' }).click();
  await phone.getByRole('link', { name: /2 item · Rp15\.000 Lihat Keranjang/ }).click();
  await expect(phone.getByRole('heading', { level: 1, name: 'Keranjang' })).toBeVisible();
  await phone.getByRole('radio', { name: /^QRIS/ }).check();
  await expect(phone.getByRole('button', { name: 'Buat QRIS · Rp15.000' })).toBeEnabled();
}

test('13.2-4: a submit on C3 after the kitchen sold out Pangsit Goreng and the admin re-priced Es Teh Manis shows C-02, then C-01 with the new total, and no order exists until the customer confirms', async ({
  browser,
}) => {
  const { server, api, fixtures } = pm;
  const menu = await api.menu();
  const pangsitId = itemId(menu, 'Pangsit Goreng');
  const esTehId = itemId(menu, 'Es Teh Manis');
  const before = orderRows(server).length;

  const phone = await openDevice(browser, 'phone', server);
  const posts = recordOrderPosts(phone.page);
  // the phone keeps sending requests but does not hear the menu stream or its refetch
  const held: string[] = [];
  await phone.page.route(/\/api\/outlets\/demo\/(events|menu)(\?|$)/, async (route) => {
    held.push(`${route.request().method()} ${new URL(route.request().url()).pathname}`);
    await route.abort();
  });

  await test.step('phone: Meja 5, Pangsit Goreng and Es Teh Manis, C3 with QRIS for Rp15.000', async () => {
    await openC3WithPangsitAndEsTeh(phone.page, tableToken(fixtures, 5));
    await snap(phone.page, GROUP, '13-a1-c3-before', { fullPage: true });
  });

  const kitchen = await openDevice(browser, 'kitchen', server);
  const dapur = await loginStaff(kitchen.context, server, DEMO_STAFF.kitchen);
  await test.step('kitchen: Atur Ketersediaan, Pangsit Goreng to Habis', async () => {
    await kitchen.page.goto('/staff/antrean');
    await kitchen.page.getByRole('button', { name: /^Atur Ketersediaan/ }).click();
    const drawer = kitchen.page.getByRole('dialog', { name: 'Atur Ketersediaan' });
    const sw = drawer.getByRole('switch', { name: 'Pangsit Goreng' });
    await expect(sw).toBeChecked();
    const saved = kitchen.page.waitForResponse(
      (r) => r.url().endsWith(`/api/staff/menu-items/${pangsitId}/availability`) && r.request().method() === 'POST',
    );
    await sw.click();
    expect((await saved).status()).toBe(200);
    await expect(sw).not.toBeChecked();
    await snap(kitchen.page, GROUP, '13-a2-kitchen-habis');
    await drawer.getByRole('button', { name: 'Tutup' }).first().click();
  });

  await test.step('phone: submit shows C-02 with "Hapus Pangsit Goreng"; no order exists', async () => {
    await phone.page.getByRole('button', { name: 'Buat QRIS · Rp15.000' }).click();
    const msg = phone.page.locator('[data-checkout-msg]');
    await expect(msg.getByRole('button', { name: 'Hapus Pangsit Goreng' })).toBeVisible();
    // 5.8 defines C-02 in two forms: named, and the generic "Ada menu yang baru saja habis."
    // The form shown is recorded (finding RB-01 when the generic form names no item).
    c02AtSubmit = await bannerText(phone.page);
    expect([C02_PANGSIT, C02_GENERIC]).toContain(c02AtSubmit);
    // the line itself names the item that is gone
    await expect(phone.page.locator('[data-cart-lines]')).toContainText(
      'Pangsit Goreng sudah tidak tersedia. Hapus menu ini untuk lanjut membayar.',
    );
    expect(posts.map((p) => [p.status, p.code])).toEqual([[409, 'ITEM_SOLD_OUT']]);
    expect(orderRows(server)).toHaveLength(before);
    await snap(phone.page, GROUP, '13-a3-c02', { fullPage: true });
    await msg.getByRole('button', { name: 'Hapus Pangsit Goreng' }).click();
    // only Es Teh Manis is left, re-quoted at the price the phone still knows
    await expect(phone.page.locator('[data-cart-lines] [data-line]')).toHaveCount(1);
    await expect(phone.page.getByRole('button', { name: 'Buat QRIS · Rp5.000' })).toBeEnabled();
  });

  const owner = await openDevice(browser, 'cashier', server);
  const pemilik = await loginStaff(owner.context, server, DEMO_STAFF.owner);
  await test.step('admin: S5 inline price edit, Es Teh Manis to Rp6.000 ("Dibaca sebagai Rp6.000")', async () => {
    await owner.page.goto('/staff/menu');
    const row = owner.page.locator(`#item-${esTehId}`);
    await row.locator('summary').click();
    await row.getByLabel('Harga baru').fill('6000');
    await expect(row.locator('[data-price-preview]')).toHaveText('Dibaca sebagai Rp6.000');
    const saved = owner.page.waitForResponse(
      (r) => r.url().endsWith(`/api/admin/menu-items/${esTehId}`) && r.request().method() === 'PATCH',
    );
    await row.getByRole('button', { name: 'Simpan Harga' }).click();
    expect((await saved).status()).toBe(200);
    await snap(owner.page, GROUP, '13-a4-admin-price');
    expect((await api.menu()).categories.flatMap((c) => c.items).find((i) => i.id === esTehId)?.price).toBe(6000);
  });

  await test.step('phone: submit shows C-01 with "Pesan dengan Total Rp6.000"; still no order', async () => {
    await phone.page.getByRole('button', { name: 'Buat QRIS · Rp5.000' }).click();
    const msg = phone.page.locator('[data-checkout-msg]');
    await expect(msg.getByRole('button', { name: `Pesan dengan Total ${rupiah(6000)}` })).toBeVisible();
    await expect(msg.getByRole('button', { name: 'Kembali ke Keranjang' })).toBeVisible();
    expect(await bannerText(phone.page)).toBe(C01);
    // the totals block already shows the server's new total (details.quote)
    await expect(phone.page.locator('[data-totals-slot] [data-total]')).toHaveText(rupiah(6000));
    expect(posts.map((p) => [p.status, p.code, p.expected_total])).toEqual([
      [409, 'ITEM_SOLD_OUT', 15000],
      [409, 'TOTAL_CHANGED', 5000],
    ]);
    expect(orderRows(server)).toHaveLength(before);
    await snap(phone.page, GROUP, '13-a5-c01', { fullPage: true });
  });

  await test.step('phone: "Pesan dengan Total Rp6.000" creates the one order at Rp6.000 (C4)', async () => {
    await phone.page.locator('[data-checkout-msg]').getByRole('button', { name: `Pesan dengan Total ${rupiah(6000)}` }).click();
    await phone.page.waitForURL(/\/pesanan\/[A-Za-z0-9_-]{22}$/);
    await expect(phone.page.getByRole('heading', { level: 1, name: 'Bayar dengan QRIS' })).toBeVisible();
    await expect(phone.page.locator('main').getByText(rupiah(6000), { exact: true }).first()).toBeVisible();
    const last = posts[posts.length - 1];
    expect([last.status, last.expected_total]).toEqual([201, 6000]);
    const rows = orderRows(server);
    expect(rows).toHaveLength(before + 1);
    const created = rows[rows.length - 1];
    // the page left for /pesanan/{token} before the 201 body could be read, so the URL names the order
    const token = new URL(phone.page.url()).pathname.split('/').pop();
    expect(created).toMatchObject({ payment_method: 'qris', status: 'pending_payment', total: 6000, public_token: token });
    const snapshot = await api.order(created.public_token);
    expect(snapshot.lines.map((l) => [l.name, l.qty, l.unit_price])).toEqual([['Es Teh Manis', 1, 6000]]);
    await snap(phone.page, GROUP, '13-a6-c4-new-total', { fullPage: true });
    await saveJson(GROUP, '13-a-order-posts', { posts, c02_at_submit: c02AtSubmit, held_requests: held, orders_before: before, created });
  });

  // restore the demo data for the next test of this file
  await setAvailable(dapur, pangsitId, true);
  await setPrice(pemilik, esTehId, 5000);
});

test('13.2-4 live stream: an open C3 learns the sold-out item and the new price before the tap, and the order is created only at the new total', async ({
  browser,
}) => {
  const { server, api, fixtures } = pm;
  const menu = await api.menu();
  const pangsitId = itemId(menu, 'Pangsit Goreng');
  const esTehId = itemId(menu, 'Es Teh Manis');
  expect(menu.categories.flatMap((c) => c.items).find((i) => i.id === esTehId)?.price).toBe(5000);
  const before = orderRows(server).length;
  const measured: Record<string, number> = {};

  const phone = await openDevice(browser, 'phone', server);
  const posts = recordOrderPosts(phone.page);
  await openC3WithPangsitAndEsTeh(phone.page, tableToken(fixtures, 6));

  const kitchen = await openDevice(browser, 'kitchen', server);
  const dapur = await loginStaff(kitchen.context, server, DEMO_STAFF.kitchen);
  const owner = await openDevice(browser, 'cashier', server);
  const pemilik = await loginStaff(owner.context, server, DEMO_STAFF.owner);
  const msg = phone.page.locator('[data-checkout-msg]');

  await test.step('kitchen marks Pangsit Goreng Habis: the open C3 shows C-02 without a tap (10.1 C1 AC: within 2 s on a LAN)', async () => {
    const t0 = Date.now();
    await setAvailable(dapur, pangsitId, false);
    await expect(msg.getByRole('button', { name: 'Hapus Pangsit Goreng' })).toBeVisible({ timeout: 10_000 });
    measured.soldout_to_c3_ms = Date.now() - t0;
    expect(await bannerText(phone.page)).toBe(C02_PANGSIT);
    await expect(phone.page.getByRole('button', { name: 'Selesaikan Menu yang Habis' })).toBeVisible();
    await snap(phone.page, GROUP, '13-b1-c3-live-c02', { fullPage: true });
  });

  await test.step('admin sets Es Teh Manis to Rp6.000: the open C3 shows the new price and total without a tap', async () => {
    const t0 = Date.now();
    await setPrice(pemilik, esTehId, 6000);
    await expect(phone.page.locator('[data-cart-lines]')).toContainText(
      'Harga diperbarui: Es Teh Manis sekarang Rp6.000 (sebelumnya Rp5.000). Total sudah disesuaikan.',
      { timeout: 10_000 },
    );
    measured.price_to_c3_ms = Date.now() - t0;
    await snap(phone.page, GROUP, '13-b2-c3-live-price', { fullPage: true });
  });

  await test.step('submit on the live C3 focuses C-02 and sends no order; "Hapus Pangsit Goreng" leaves Rp6.000 on the button', async () => {
    await phone.page.getByRole('button', { name: 'Selesaikan Menu yang Habis' }).click();
    await expect(phone.page.locator('[data-checkout-msg]')).toBeFocused();
    expect(posts).toEqual([]);
    expect(orderRows(server)).toHaveLength(before);
    await msg.getByRole('button', { name: 'Hapus Pangsit Goreng' }).click();
    await expect(phone.page.getByRole('button', { name: 'Buat QRIS · Rp6.000' })).toBeEnabled();
    expect(orderRows(server)).toHaveLength(before);
  });

  await test.step('the tap on "Buat QRIS · Rp6.000" creates the one order at Rp6.000', async () => {
    await phone.page.getByRole('button', { name: 'Buat QRIS · Rp6.000' }).click();
    await phone.page.waitForURL(/\/pesanan\/[A-Za-z0-9_-]{22}$/);
    expect(posts.map((p) => [p.status, p.expected_total])).toEqual([[201, 6000]]);
    const rows = orderRows(server);
    expect(rows).toHaveLength(before + 1);
    expect(rows[rows.length - 1]).toMatchObject({ payment_method: 'qris', total: 6000 });
    await snap(phone.page, GROUP, '13-b3-c4', { fullPage: true });
    await saveJson(GROUP, '13-b-live', { measured, posts });
  });

  await setAvailable(dapur, pangsitId, true);
  await setPrice(pemilik, esTehId, 5000);
});
