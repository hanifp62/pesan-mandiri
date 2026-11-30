/**
 * BUILD_SPEC 13.2 additional scenario "privacy": forget the name on the order page ("Hapus Nama
 * dari Pesanan Ini", C-28), clear the device history ("Hapus Riwayat di HP Ini", C-29), and the
 * /privasi values including the Midtrans sentence (10.1 C6, C8, C10; 8.E; 9.5; 06 SEC-81 to 87).
 */
import { expect, test } from '@playwright/test';
import {
  DEMO_STAFF,
  loginStaff,
  openDevice,
  openStaffDevice,
  saveJson,
  snap,
  tableToken,
  usePmServer,
} from '../support';
import { DASHES, GROUP, orderOnPhone, sqlRows } from './extra-b/helpers';

const pm = usePmServer();

const C28 = 'Nama panggilan dihapus dari pesanan ini. Pesanan dan pembayaran tidak berubah.';
const C29 = 'Riwayat pesanan di HP ini sudah dihapus. Pesanan dan struk di outlet tetap tersimpan.';

test('C6 "Hapus Nama dari Pesanan Ini": confirm, C-28, the name is gone everywhere and nothing else changed', async ({ browser }) => {
  const phone = await openDevice(browser, 'phone', pm.server);
  const p = phone.page;
  const nick = 'Rara Uji';
  const token = await orderOnPhone(p, `/q/${tableToken(pm.fixtures, 5)}`, { item: 'Air Mineral', nickname: nick, payment: 'qris' });
  await p.getByRole('button', { name: 'Simulasikan Bayar Berhasil' }).click();
  await expect(p.getByText(`Atas nama ${nick}`)).toBeVisible();
  const forget = p.getByRole('button', { name: 'Hapus Nama dari Pesanan Ini' });
  await expect(forget).toBeVisible();
  const before = await pm.api.order(token);
  expect(before).toMatchObject({ nickname: nick, can_forget_name: true, payment_status: 'paid' });

  // privacy on the TV while the name exists: never in the TV page or its snapshot (D6, 6.4)
  const tv = await openDevice(browser, 'tv', pm.server);
  await tv.page.goto('/tv/demo');
  await expect(tv.page.getByText(before.queue_code!).first()).toBeVisible();
  expect(await tv.page.content()).not.toContain(nick);
  expect(await (await pm.api.raw('GET', '/api/tv/demo/snapshot')).text()).not.toContain(nick);

  await forget.click();
  const dialog = p.getByRole('dialog', { name: 'Hapus nama dari pesanan ini?' });
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText('Pesanan dan pembayaran tidak berubah.');
  await snap(p, GROUP, 'c6-forget-confirm');
  const posted = p.waitForResponse((r) => r.url().endsWith(`/api/orders/${token}/forget-name`));
  await dialog.getByRole('button', { name: 'Hapus Nama', exact: true }).click();
  expect((await posted).status()).toBe(200);
  await expect(p.locator('#toast-region')).toContainText(C28);
  await expect(forget).toHaveCount(0);
  await expect(p.getByText(`Atas nama ${nick}`)).toHaveCount(0);
  await snap(p, GROUP, 'c6-forget-done');

  // the order and payment did not change; the name is gone from the API and the database
  const after = await pm.api.order(token);
  expect(after.nickname).toBeNull();
  expect(after.can_forget_name).toBe(false);
  expect({ status: after.status, pay: after.payment_status, total: after.totals.total, code: after.queue_code }).toEqual({
    status: before.status,
    pay: before.payment_status,
    total: before.totals.total,
    code: before.queue_code,
  });
  const db = sqlRows<{ nickname: string | null }>(pm.server.dbPath, `select nickname from orders where public_token = '${token}'`);
  expect(db).toEqual([{ nickname: null }]);
  // a reload shows neither the name nor the button
  await p.reload();
  await expect(p.getByRole('button', { name: 'Hapus Nama dari Pesanan Ini' })).toHaveCount(0);
  expect(await p.content()).not.toContain(nick);
  // repeating is harmless (idempotent by value, 5.3)
  const again = await pm.api.raw('POST', `/api/orders/${token}/forget-name`);
  expect(again.status()).toBe(200);
  await saveJson(GROUP, 'c6-forget-name', { token, before: { nickname: before.nickname }, after: { nickname: after.nickname, status: after.status }, db });
});

test('C8 "Hapus Riwayat di HP Ini": confirm, C-29, pm_history and the saved nickname are gone, the orders stay', async ({ browser }) => {
  const phone = await openDevice(browser, 'phone', pm.server);
  const p = phone.page;
  // a paid QRIS order with a nickname, then an unpaid cash bill (a created bill keeps the cart
  // pending until it is paid, 02 c3.pending, so the paid order comes first)
  const t1 = await orderOnPhone(p, `/q/${tableToken(pm.fixtures, 8)}`, { item: 'Air Mineral', nickname: 'Dodi Uji', payment: 'qris' });
  await p.getByRole('button', { name: 'Simulasikan Bayar Berhasil' }).click();
  await expect(p.getByText('Nomor antrean').first()).toBeVisible();
  const t2 = await orderOnPhone(p, `/q/${tableToken(pm.fixtures, 8)}`, { item: 'Tahu Crispy', payment: 'cash' });
  await expect(p.getByText('Kode tagihan', { exact: false }).first()).toBeVisible();
  const stored = await p.evaluate(() => ({ h: localStorage.getItem('pm_history'), pr: localStorage.getItem('pm_prefs') }));
  const history = JSON.parse(stored.h ?? '[]') as Array<Record<string, unknown>>;
  // 9.5: entries keep only { t, n, total, at }
  expect(history.map((e) => Object.keys(e).sort())).toEqual([['at', 'n', 't', 'total'], ['at', 'n', 't', 'total']]);
  expect(history.map((e) => e.t)).toEqual([t2, t1]);
  expect(JSON.parse(stored.pr ?? '{}').nickname).toBe('Dodi Uji');

  // an injected entry (06 SEC-63) is dropped without running anything
  await p.evaluate(() => {
    const h = JSON.parse(localStorage.getItem('pm_history') || '[]');
    h.push({ t: '"><img src=x onerror="window.__pmPwned=1">', n: '<img src=x onerror="window.__pmPwned=2">', total: 1, at: Date.now() });
    localStorage.setItem('pm_history', JSON.stringify(h));
  });
  await p.goto('/riwayat');
  await expect(p.getByRole('heading', { level: 1 })).toBeVisible();
  const list = p.locator('main');
  await expect(list).toContainText('Kantin Demo');
  await expect(list).toContainText('Rp4.000');
  await expect(list).toContainText('Rp8.000');
  expect(await p.evaluate(() => (window as unknown as { __pmPwned?: number }).__pmPwned)).toBeUndefined();
  await snap(p, GROUP, 'c8-history-before');

  await p.getByRole('button', { name: 'Hapus Riwayat di HP Ini' }).click();
  const dialog = p.getByRole('dialog', { name: 'Hapus riwayat di HP ini?' });
  await expect(dialog).toBeVisible();
  await dialog.getByRole('button', { name: 'Hapus Riwayat', exact: true }).click();
  await expect(p.locator('#toast-region')).toContainText(C29);
  await expect(list).not.toContainText('Rp4.000');
  await snap(p, GROUP, 'c8-history-cleared');
  const left = await p.evaluate(() => ({ h: localStorage.getItem('pm_history'), pr: localStorage.getItem('pm_prefs') }));
  expect(left.h, 'pm_history deleted').toBeNull();
  const prefs = JSON.parse(left.pr ?? '{}');
  expect(prefs.nickname, 'pm_prefs.nickname deleted').toBeUndefined();
  // the outlet keeps the orders and the receipt (C-29 says so)
  for (const t of [t1, t2]) expect((await pm.api.raw('GET', `/api/orders/${t}`)).status()).toBe(200);
  expect((await pm.api.raw('GET', `/r/${t1}`)).status()).toBe(200);
  // a new checkout no longer prefills the nickname
  await p.goto(`/q/${tableToken(pm.fixtures, 8)}`);
  await p.locator('article.item-card', { hasText: 'Air Mineral' }).getByRole('button', { name: 'Tambah Air Mineral', exact: true }).click();
  await p.getByRole('link', { name: /Lihat Keranjang/ }).or(p.getByRole('button', { name: /Lihat Keranjang/ })).first().click();
  await expect(p.getByLabel('Nama panggilan (opsional)')).toHaveValue('');
  await saveJson(GROUP, 'c8-clear-history', { before: { history, prefs: JSON.parse(stored.pr ?? '{}') }, after: { history: left.h, prefs } });
});

test('C10 /privasi states the outlet values, the Midtrans sentence and the data location, all from settings', async ({ browser }) => {
  const phone = await openDevice(browser, 'phone', pm.server);
  const p = phone.page;

  // linked from the C1 footer and the C3 nickname helper (C-27)
  await p.goto(`/q/${tableToken(pm.fixtures, 3)}`);
  await expect(p.getByRole('contentinfo').getByRole('link', { name: 'Pemberitahuan Privasi' })).toHaveAttribute('href', '/privasi?outlet=demo');
  await p.locator('article.item-card', { hasText: 'Air Mineral' }).getByRole('button', { name: 'Tambah Air Mineral', exact: true }).click();
  await p.getByRole('link', { name: /Lihat Keranjang/ }).or(p.getByRole('button', { name: /Lihat Keranjang/ })).first().click();
  await expect(p.getByText('Dipakai untuk menandai pesananmu, tidak tampil di layar antrean, dan dihapus otomatis setelah 30 hari.')).toBeVisible();
  await expect(p.getByRole('link', { name: 'Baca Pemberitahuan Privasi' })).toHaveAttribute('href', /\/privasi\?outlet=demo/);

  const sections = async () => {
    const article = p.getByRole('article', { name: 'Pemberitahuan Privasi' });
    const regions = article.getByRole('region');
    const out: Array<{ h: string; body: string }> = [];
    for (let i = 0; i < (await regions.count()); i++) {
      const r = regions.nth(i);
      out.push({ h: (await r.getByRole('heading').innerText()).trim(), body: (await r.locator('p').allInnerTexts()).join(' ').trim() });
    }
    return out;
  };
  const expected = (outlet: string, location: string, contact: string) => [
    {
      h: 'Siapa yang bertanggung jawab',
      body: `Data pesananmu dikelola oleh ${outlet} sebagai pengendali data. Server ini dijalankan untuk ${outlet} sebagai prosesor data. Pembayaran QRIS diproses oleh Midtrans sebagai penyedia jasa pembayaran terpisah. Midtrans hanya menerima nomor referensi pembayaran dan jumlah yang dibayar.`,
    },
    {
      h: 'Data yang kami simpan',
      body: 'Isi pesanan, nama panggilan bila kamu mengisinya, catatan untuk dapur, status pembayaran, dan kode acak di browser untuk mencegah pesanan palsu. Kami tidak meminta akun, nomor HP, email, atau lokasi, dan tidak memakai pelacak atau skrip pihak ketiga.',
    },
    { h: 'Untuk apa', body: 'Untuk membuat dan menyiapkan pesananmu, memanggil nomor antrean, dan menyusun laporan penjualan outlet.' },
    { h: 'Yang tidak pernah tampil', body: 'Nama panggilan dan catatan tidak tampil di layar antrean dan tidak masuk laporan penjualan.' },
    {
      h: 'Berapa lama',
      body: 'Nama panggilan, catatan, dan kode browser dihapus otomatis 30 hari setelah tanggal pesanan. Total penjualan tetap disimpan untuk pembukuan outlet.',
    },
    { h: 'Di mana disimpan', body: `Data disimpan di server yang berlokasi di ${location}.` },
    {
      h: 'Hak kamu',
      body: `Kamu bisa menghapus nama dari pesanan lewat tombol Hapus Nama dari Pesanan Ini di halaman pesanan. Untuk pertanyaan atau permintaan lain, hubungi ${contact}.`,
    },
  ];

  // 1. the demo outlet with seed values; POS_DATA_LOCATION unset in demo = "komputer demo ini" (2.7)
  let res = await p.goto('/privasi?outlet=demo');
  expect(res?.status()).toBe(200);
  // 5.3 writes `no-cache` for /privasi, 5.1 lists privacy pages with the `no-store` pages; the
  // product uses the stricter 5.1 value (documented in pos-web-customer pages/privacy.rs)
  expect(['no-store', 'no-cache']).toContain(res?.headers()['cache-control']);
  await expect(p).toHaveTitle(/Pemberitahuan Privasi/);
  await expect(p.getByRole('heading', { level: 1 })).toHaveText('Pemberitahuan Privasi');
  expect(await sections()).toEqual(expected('Kantin Demo', 'komputer demo ini', 'Kasir Kantin Demo [Contoh Simulasi]'));
  await expect(p.getByRole('article', { name: 'Pemberitahuan Privasi' })).toContainText('[Contoh Simulasi]');
  expect(DASHES.test(await p.locator('main').innerText())).toBe(false);
  await snap(p, GROUP, 'c10-privasi-demo', { fullPage: true });

  // 2. without ?outlet: "outlet tempat kamu memesan" and "kasir outlet"
  await p.goto('/privasi');
  expect(await sections()).toEqual(expected('outlet tempat kamu memesan', 'komputer demo ini', 'kasir outlet'));

  // 3. values come from settings: the owner changes the privacy contact in S8 "Outlet"
  const owner = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.owner);
  await owner.page.goto('/staff/pengaturan');
  const contact = 'WhatsApp kasir 0812 0000 1111 [Contoh Simulasi]';
  await owner.page.getByLabel('Kontak privasi').fill(contact);
  await Promise.all([owner.page.waitForURL(/\/staff\/pengaturan/), owner.page.getByRole('button', { name: 'Simpan Outlet' }).click()]);
  await expect(owner.page.getByText('Data outlet tersimpan.')).toBeVisible();
  await p.goto('/privasi?outlet=demo');
  expect((await sections())[6]).toEqual(expected('Kantin Demo', 'komputer demo ini', contact)[6]);

  // 4. and the data location comes from POS_DATA_LOCATION (06 SEC-87)
  await owner.close();
  await phone.close();
  await pm.restart({ env: { POS_DATA_LOCATION: 'Indonesia (Jakarta) pusat data uji' } });
  const phone2 = await openDevice(browser, 'phone', pm.server);
  res = await phone2.page.goto('/privasi?outlet=demo');
  expect(res?.status()).toBe(200);
  const p2 = phone2.page;
  const s2 = await (async () => {
    const regions = p2.getByRole('article', { name: 'Pemberitahuan Privasi' }).getByRole('region');
    return (await regions.nth(5).locator('p').innerText()).trim();
  })();
  expect(s2).toBe('Data disimpan di server yang berlokasi di Indonesia (Jakarta) pusat data uji.');
  await snap(p2, GROUP, 'c10-privasi-location');
  await saveJson(GROUP, 'c10-privasi', { contact, location: s2 });
});

test('S0 the staff login page names no staff member (privacy rule, 10.2 S0 AC, 06 SEC-43)', async ({ browser }) => {
  const names: string[] = [];
  for (const who of [DEMO_STAFF.owner, DEMO_STAFF.cashier, DEMO_STAFF.kitchen, ...pm.fixtures.staff]) {
    await pm.api.resetLimits();
    const ctx = await browser.newContext({ baseURL: pm.server.url });
    names.push((await loginStaff(ctx, pm.server, who)).login.staff.display_name);
    await ctx.close();
  }
  expect(names.length).toBe(9);
  const cashier = await openDevice(browser, 'cashier', pm.server);
  const seen: Record<string, string[]> = {};
  for (const path of ['/staff/login', '/staff/login?outlet=demo', '/staff/login?outlet=uji-b']) {
    const res = await cashier.page.goto(path);
    expect(res?.status()).toBe(200);
    const html = await cashier.page.content();
    seen[path] = names.filter((n) => html.includes(n));
  }
  await snap(cashier.page, GROUP, 's0-login-no-names');
  await saveJson(GROUP, 's0-login-names', { names, seen });
  expect(seen).toEqual({ '/staff/login': [], '/staff/login?outlet=demo': [], '/staff/login?outlet=uji-b': [] });
});
