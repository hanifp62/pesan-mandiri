/**
 * BUILD_SPEC 13.2 additional scenario "admin flows": create an item with a photo, inline price
 * edit with its interpretation, archive and undo, bulk add tables 11 to 15, regenerate a QR and
 * the old QR shows 410 without a table picker (10.2 S5 and S6, 10.1 C0, 5.5, 5.9; 03 S5 and S6).
 *
 * Every test is self-contained (its own items and tables), so a failure that restarts the server
 * never changes what the next test sees.
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import {
  ApiError,
  DEMO_STAFF,
  findItem,
  openDevice,
  openStaffDevice,
  saveJson,
  snap,
  tableToken,
  usePmServer,
} from '../support';
import { DASHES, GROUP, auditRows, jpegSize, pngBuffer } from './extra-b/helpers';

const pm = usePmServer();

/** Text of the page body with whitespace collapsed (for copy rule checks). */
async function bodyText(page: Page): Promise<string> {
  return (await page.locator('body').innerText()).replace(/\s+/g, ' ');
}

interface AdminItem {
  id: string;
  name: string;
  price: number;
  photo_url: string | null;
  thumb_url: string | null;
  updated_at?: number;
}

test('S5 create a menu item with a photo: stored, re-encoded, served sandboxed, shown to the buyer', async ({ browser }) => {
  const owner = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.owner);
  const page = owner.page;
  await page.goto('/staff/menu/baru');
  await expect(page.getByRole('heading', { level: 1 })).toContainText('Tambah Menu');

  const name = 'Es Kopi Aren Uji';
  await page.getByLabel('Nama menu').fill(name);
  await page.getByLabel('Kategori').selectOption({ label: 'Minuman' });
  await page.getByLabel('Harga', { exact: true }).fill('18rb');
  // 10.2 S5: the interpretation line from parseRupiahInput, shown before saving
  await expect(page.locator('[data-price-preview]')).toHaveText('Dibaca sebagai Rp18.000');
  await page.getByLabel('Deskripsi singkat (opsional)').fill('Kopi susu dingin dengan gula aren.');

  const photoRegion = page.getByRole('region', { name: 'Foto (opsional)' });
  const png = pngBuffer(1000, 800);
  await photoRegion.locator('input[type="file"]').setInputFiles({ name: 'kopi-aren.png', mimeType: 'image/png', buffer: png });
  // the chosen photo is previewed before it is sent (03 S5.4 Photo)
  await expect(page.locator('[data-photo-preview] img')).toBeVisible();
  await snap(page, GROUP, 's5-create-form-with-photo');

  const created = page.waitForResponse((r) => r.url().endsWith('/api/admin/menu-items') && r.request().method() === 'POST');
  const uploaded = page.waitForResponse((r) => /\/api\/admin\/menu-items\/[0-9a-f-]+\/photo$/.test(r.url()));
  await page.getByRole('button', { name: 'Simpan Menu' }).click();
  const createdRes = await created;
  expect(createdRes.status(), 'POST /api/admin/menu-items').toBe(201);
  const uploadRes = await uploaded;
  expect(uploadRes.status(), 'photo upload').toBe(200);
  await page.waitForURL(/\/staff\/menu\/[0-9a-f-]{36}\?ok=menu-created/);
  expect(page.url(), 'no failed photo flag').not.toContain('foto=gagal');
  await expect(page.getByText('Menu baru tersimpan.')).toBeVisible();
  const itemId = /\/staff\/menu\/([0-9a-f-]{36})/.exec(page.url())![1];

  // the item page shows the stored photo instead of the monogram
  await expect(page.locator('[data-photo-preview] img[src^="/uploads/"]')).toBeVisible();
  await snap(page, GROUP, 's5-created-item-page');

  // admin view: two renditions with different v4 names under /uploads (5.9, D-62)
  const items = await owner.session.get<AdminItem[]>('/api/admin/menu-items');
  const item = items.find((i) => i.id === itemId);
  expect(item, 'created item in GET /api/admin/menu-items').toBeTruthy();
  expect(item!.name).toBe(name);
  expect(item!.price).toBe(18000);
  const nameRe = /^\/uploads\/[0-9a-f-]{36}\.jpg$/;
  expect(item!.photo_url).toMatch(nameRe);
  expect(item!.thumb_url).toMatch(nameRe);
  expect(item!.photo_url).not.toBe(item!.thumb_url);

  const served: Record<string, unknown> = {};
  for (const [kind, url, longest, square] of [
    ['detail', item!.photo_url!, 720, false],
    ['thumb', item!.thumb_url!, 288, true],
  ] as const) {
    const res = await pm.api.raw('GET', url);
    expect(res.status(), `${kind} GET ${url}`).toBe(200);
    const h = res.headers();
    expect(h['content-type']).toBe('image/jpeg');
    expect(h['x-content-type-options']).toBe('nosniff');
    expect(h['content-security-policy']).toBe("default-src 'none'; sandbox");
    expect(h['cross-origin-resource-policy']).toBe('same-origin');
    expect(h['cache-control']).toBe('public, max-age=31536000, immutable');
    const body = await res.body();
    // re-encoded JPEG from a PNG upload: the stored file is not the uploaded bytes
    expect(body.subarray(0, 3).equals(Buffer.from([0xff, 0xd8, 0xff])), `${kind} is a JPEG`).toBe(true);
    const size = jpegSize(body);
    expect(size, `${kind} SOF dimensions`).not.toBeNull();
    if (square) expect(size).toEqual({ width: 288, height: 288 });
    else expect(Math.max(size!.width, size!.height)).toBe(longest);
    served[kind] = { url, status: res.status(), headers: h, bytes: body.length, size };
  }

  // files on disk: mode 0600 (5.9), named as served
  const files = fs.readdirSync(pm.server.uploadDir).filter((f) => f.endsWith('.jpg'));
  for (const url of [item!.photo_url!, item!.thumb_url!]) {
    const f = path.basename(url);
    expect(files, `${f} in the upload dir`).toContain(f);
    expect(fs.statSync(path.join(pm.server.uploadDir, f)).mode & 0o777).toBe(0o600);
  }

  // audit: created and photo changed (5.5)
  expect(auditRows(pm.server.dbPath, 'menu.created').some((r) => r.target_id === itemId)).toBe(true);
  expect(auditRows(pm.server.dbPath, 'menu.photo_changed').some((r) => r.target_id === itemId)).toBe(true);

  // the buyer's menu shows the new item with its thumbnail
  const phone = await openDevice(browser, 'phone', pm.server);
  await phone.page.goto(`/q/${tableToken(pm.fixtures, 4)}`);
  const card = phone.page.locator(`[data-item-id="${itemId}"]`).first();
  await expect(card).toBeVisible();
  await expect(card).toContainText(name);
  await expect(card).toContainText('Rp18.000');
  await expect(card.locator('img')).toHaveAttribute('src', item!.thumb_url!);
  await card.scrollIntoViewIfNeeded();
  await snap(phone.page, GROUP, 's5-created-item-on-c1');
  expect(DASHES.test(await bodyText(page)), 'no U+2013 or U+2014 on the item page').toBe(false);
  await saveJson(GROUP, 's5-create-photo', { itemId, item, served, files });
});

test('S5 inline price edit shows "Dibaca sebagai", cautions a big change, saves on Enter and audits before and after', async ({ browser }) => {
  // an unpaid cash bill created before the change keeps its price (03 AC-S5-03)
  const earlier = await pm.api.placeOrder({ tableToken: tableToken(pm.fixtures, 7), payment: 'cash', lines: [{ item: 'Es Teh Manis' }] });
  expect(earlier.order.totals.total).toBe(5000);

  const owner = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.owner);
  const page = owner.page;
  await page.goto('/staff/menu');
  const row = page.locator('[data-item-id]').filter({ has: page.getByRole('link', { name: 'Es Teh Manis', exact: true }) }).first();
  const summary = row.locator('summary');
  await expect(summary).toHaveAttribute('aria-label', 'Ubah harga Es Teh Manis, sekarang Rp5.000');
  await summary.click();
  const input = row.getByLabel('Harga baru');
  await expect(input).toBeFocused();
  const preview = row.locator('[data-price-preview]');
  const caution = row.locator('[data-price-caution]');

  // a tenfold-plus change is cautioned before saving (03 AC-S5-02), without blocking
  await input.fill('150rb');
  await expect(preview).toHaveText('Dibaca sebagai Rp150.000');
  await expect(caution).toBeVisible();
  await expect(caution).toHaveText(
    'Harga baru 30 kali lipat harga lama (Rp5.000 menjadi Rp150.000). Pastikan tidak ada angka nol berlebih.',
  );
  await snap(page, GROUP, 's5-price-caution');

  // the interpretation line of 10.2 S5, exactly as the spec writes it
  await input.fill('15,5rb');
  await expect(preview).toHaveText('Dibaca sebagai Rp15.500');
  await expect(caution).toBeHidden();
  await snap(page, GROUP, 's5-price-read-as');

  const patched = page.waitForResponse((r) => /\/api\/admin\/menu-items\/[0-9a-f-]+$/.test(r.url()) && r.request().method() === 'PATCH');
  await input.press('Enter');
  const res = await patched;
  expect(res.status(), 'PATCH price').toBe(200);
  expect(((await res.json()) as AdminItem).price).toBe(15500);
  await expect(summary).toHaveAttribute('aria-label', 'Ubah harga Es Teh Manis, sekarang Rp15.500');
  await expect(row.locator('[data-price-text]')).toHaveText('Rp15.500');
  await expect(input).toBeHidden();

  // the buyer's menu and new quotes use the new price; the earlier bill keeps the old one
  const item = findItem(await pm.api.menu(), 'Es Teh Manis');
  expect(item.price).toBe(15500);
  const kept = await pm.api.order(earlier.public_token);
  expect(kept.totals.total, 'earlier cash bill keeps Rp5.000').toBe(5000);

  // audit menu.updated with the price before and after (10.2 S5 AC)
  const audit = auditRows(pm.server.dbPath, 'menu.updated').filter((r) => r.target_id === item.id);
  expect(audit.length, 'one menu.updated row for the edit').toBeGreaterThanOrEqual(1);
  const last = audit[audit.length - 1];
  expect(JSON.parse(last.before_json ?? '{}').price, 'audit before').toBe(5000);
  expect(JSON.parse(last.after_json ?? '{}').price, 'audit after').toBe(15500);
  await saveJson(GROUP, 's5-inline-price', { audit: last, earlierTotal: kept.totals.total, newPrice: item.price });
});

test('S5 copy of the inline price editor follows 03 S5.5 (saved message, decimal error)', async ({ browser }) => {
  // 10.0: research copy keys that BUILD_SPEC does not change are binding as written
  const owner = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.owner);
  const page = owner.page;
  await page.goto('/staff/menu');
  const row = page.locator('[data-item-id]').filter({ has: page.getByRole('link', { name: 'Jeruk Peras', exact: true }) }).first();
  await row.locator('summary').click();
  const input = row.getByLabel('Harga baru');
  await input.fill('7,5');
  const decimal = (await row.locator('[data-price-preview]').innerText()).trim();
  await input.fill('8000');
  await expect(row.locator('[data-price-preview]')).toHaveText('Dibaca sebagai Rp8.000');
  await input.press('Enter');
  const toast = page.locator('#toast-region');
  await expect(toast).toContainText('Harga');
  const saved = (await toast.innerText()).replace(/\s+/g, ' ').trim();
  await saveJson(GROUP, 's5-price-copy', { decimal, saved });
  expect.soft(decimal, '03 S5.5 price error for a decimal comma').toBe('Tulis harga tanpa koma desimal, contoh 15500.');
  expect.soft(saved, '03 S5.5 saved message').toContain(
    'Harga disimpan. Berlaku untuk pesanan berikutnya; tagihan yang sudah dibuat tetap memakai harga lama.',
  );
});

/** Init script for a customer page: counts the named menu-stream events it receives. */
function menuStreamSpy(): void {
  const seen: Record<string, number> = {};
  const Native = window.EventSource;
  class SpyEventSource extends Native {
    constructor(url: string | URL, init?: EventSourceInit) {
      super(url, init);
      for (const name of ['menu', 'availability', 'outlet', 'hello']) {
        this.addEventListener(name, () => {
          seen[name] = (seen[name] ?? 0) + 1;
        });
      }
    }
  }
  window.EventSource = SpyEventSource as unknown as typeof EventSource;
  // the page's snapshot refetches (`GET /api/outlets/{slug}/menu`), counted where they start
  const nativeFetch = window.fetch.bind(window);
  window.fetch = (input: RequestInfo | URL, init?: RequestInit) => {
    const url = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url;
    if (/\/api\/outlets\/[^/]+\/menu/.test(url)) seen.snapshot_fetch = (seen.snapshot_fetch ?? 0) + 1;
    return nativeFetch(input, init);
  };
  (window as unknown as { __pmMenuEvents: Record<string, number> }).__pmMenuEvents = seen;
}

test('S5 archive with the 10 s "Menu diarsipkan. Urungkan" toast: the buyer menu loses and regains the item', async ({ browser }) => {
  const phone = await openDevice(browser, 'phone', pm.server);
  await phone.context.addInitScript(menuStreamSpy);
  const menuFetches: number[] = [];
  phone.page.on('request', (r) => {
    if (r.url().includes('/api/outlets/demo/menu')) menuFetches.push(Date.now());
  });
  await phone.page.goto(`/q/${tableToken(pm.fixtures, 2)}`);
  const kopi = findItem(await pm.api.menu(), 'Kopi Susu');
  const card = phone.page.locator(`[data-item-id="${kopi.id}"]`).first();
  await expect(card).toBeVisible();
  // the menu stream is open before the change (its hello arrived)
  await expect.poll(() => phone.page.evaluate(() => (window as unknown as { __pmMenuEvents: Record<string, number> }).__pmMenuEvents.hello ?? 0)).toBeGreaterThan(0);

  const owner = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.owner);
  const page = owner.page;
  await page.goto('/staff/menu');
  // rerun-1 test fix: the S5 header counts every item the outlet has now; the first test of this
  // file adds one on the same server, so the demo seed's 12 was the wrong expectation. The buyer
  // menu lists the same unarchived items (sold out included).
  const itemCount = (await pm.api.menu()).categories.reduce((n, c) => n + c.items.length, 0);
  await expect(page.getByText(`${itemCount} menu · 1 Habis`)).toBeVisible();
  const archived = page.waitForResponse((r) => r.url().endsWith(`/api/admin/menu-items/${kopi.id}/archive`));
  await page.getByRole('button', { name: 'Arsipkan Kopi Susu' }).click();
  expect((await archived).status()).toBe(200);
  const tArchived = Date.now();

  const toast = page.locator('#toast-region');
  await expect(toast).toContainText('Menu diarsipkan.');
  const undoInToast = toast.getByRole('button', { name: /^Urungkan/ });
  await expect(undoInToast).toBeVisible();
  const label = (await undoInToast.innerText()).trim();
  expect(label, 'the toast counts down from 10 s').toMatch(/^Urungkan \((10|9)\)$/);
  // the inline undo next to the row takes the focus (keyboard users get it where they are)
  const inlineUndo = page.locator('[data-undo-row] button');
  await expect(inlineUndo).toBeFocused();
  await expect(page.locator('[data-undo-row]')).toContainText('Kopi Susu diarsipkan dan tidak tampil lagi di menu pembeli.');
  await snap(page, GROUP, 's5-archived-toast');

  // 10.2 S5 AC: the archived item vanishes from an open customer menu within one event
  await expect.soft(card, 'archived item card on the open C1 menu').toBeHidden({ timeout: 5000 });
  const vanishMs = (await card.isHidden()) ? Date.now() - tArchived : null;
  const spyNow = () => phone.page.evaluate(() => ({ ...(window as unknown as { __pmMenuEvents: Record<string, number> }).__pmMenuEvents }));
  const eventsAfterArchive = await spyNow();
  const addButton = card.locator('[data-action="add-item"]');
  const addStillEnabled = (await addButton.count()) > 0 ? await addButton.first().isEnabled() : null;
  expect((await pm.api.menu()).categories.flatMap((c) => c.items).some((i) => i.id === kopi.id), 'snapshot omits it').toBe(false);
  await snap(phone.page, GROUP, 's5-archived-c1');

  // Urungkan in the toast, inside its 10 s window, restores it
  const restored = page.waitForResponse((r) => r.url().endsWith(`/api/admin/menu-items/${kopi.id}/restore`));
  await undoInToast.click();
  expect((await restored).status()).toBe(200);
  expect(Date.now() - tArchived, 'undo used inside the 10 s window').toBeLessThan(10_000);
  const tRestored = Date.now();
  await expect(page.locator('[data-undo-row]')).toHaveCount(0);
  await expect(card).toBeVisible({ timeout: 5000 });
  const backMs = Date.now() - tRestored;
  expect((await pm.api.menu()).categories.flatMap((c) => c.items).some((i) => i.id === kopi.id)).toBe(true);
  await expect(toast).toContainText('Menu dipulihkan dari arsip.');
  const toastAfter = (await toast.innerText()).replace(/\s+/g, ' ').trim();
  expect(auditRows(pm.server.dbPath, 'menu.deleted').some((r) => r.target_id === kopi.id)).toBe(true);
  expect(auditRows(pm.server.dbPath, 'menu.restored').some((r) => r.target_id === kopi.id)).toBe(true);

  // second archive, observed for 15 s on the open menu, then the inline Urungkan (no time limit)
  const before2 = await spyNow();
  const archived2 = page.waitForResponse((r) => r.url().endsWith(`/api/admin/menu-items/${kopi.id}/archive`));
  await page.getByRole('button', { name: 'Arsipkan Kopi Susu' }).click();
  expect((await archived2).status()).toBe(200);
  const t2 = Date.now();
  await phone.page.waitForTimeout(15_000);
  const after2 = await spyNow();
  const stillVisibleAfter15s = await card.isVisible();
  const fetchRequestsAfter2 = menuFetches.filter((t) => t >= t2).length;
  const fresh = await phone.newPage();
  await fresh.goto(`/q/${tableToken(pm.fixtures, 2)}`);
  await expect(fresh.locator(`[data-item-id="${kopi.id}"]`), 'a freshly loaded C1 omits the archived item').toHaveCount(0);
  await fresh.close();
  const quote = await pm.api.raw('POST', '/api/orders/quote', {
    context: { kind: 'table', table_token: tableToken(pm.fixtures, 2) },
    service_mode: 'dine_in',
    lines: [{ key: 'a', item_id: kopi.id, qty: 1, option_ids: [], note: null, seen_unit_price: kopi.price }],
    menu_version: (await pm.api.menu()).menu_version,
  });
  const quoteBody = (await quote.json().catch(() => null)) as { lines?: Array<{ available: boolean; unavailable_reason: string | null }>; totals?: { total: number } } | null;
  expect(quoteBody?.lines?.[0]?.available, 'an archived item is never quoted as available').toBe(false);
  const restored2 = page.waitForResponse((r) => r.url().endsWith(`/api/admin/menu-items/${kopi.id}/restore`));
  await page.locator('[data-undo-row] button').click();
  expect((await restored2).status()).toBe(200);
  const again = await phone.newPage();
  await again.goto(`/q/${tableToken(pm.fixtures, 2)}`);
  await expect(again.locator(`[data-item-id="${kopi.id}"]`).first(), 'a freshly loaded C1 lists the restored item').toBeVisible();
  await again.close();

  await saveJson(GROUP, 's5-archive-undo', {
    toastLabel: label,
    vanishMs,
    eventsAfterArchive,
    addButtonEnabledOnStaleCard: addStillEnabled,
    backMs,
    toastAfter,
    secondArchive: {
      eventsBefore: before2,
      eventsAfter15s: after2,
      snapshotRequestsSeenByPlaywright: fetchRequestsAfter2,
      stillVisibleAfter15s,
      quoteWhileArchived: { status: quote.status(), line: quoteBody?.lines?.[0], total: quoteBody?.totals?.total },
    },
  });
});

test('S6 bulk add tables 11 to 15: preview names the count, the list and the new QR work, a taken range is refused', async ({ browser }) => {
  const owner = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.owner);
  const page = owner.page;
  await page.goto('/staff/meja');
  await expect(page.getByText('10 meja aktif · 0 nonaktif')).toBeVisible();
  await page.getByRole('link', { name: 'Tambah Beberapa Meja' }).click();
  const form = page.locator('[data-bulk-form]');
  await form.getByLabel('Nomor awal').fill('11');
  await form.getByLabel('Nomor akhir').fill('15');
  await expect(form.locator('[data-bulk-preview]')).toHaveText('Akan menambah 5 meja: Meja 11 sampai Meja 15.');
  const add = form.getByRole('button', { name: 'Tambah 5 Meja' });
  await expect(add).toBeVisible();
  await snap(page, GROUP, 's6-bulk-preview');
  await Promise.all([page.waitForURL(/\/staff\/meja/), add.click()]);
  await expect(page.getByText('Meja baru tersimpan. Cetak QR setiap meja sebelum dipakai.')).toBeVisible();
  await expect(page.getByText('15 meja aktif · 0 nonaktif')).toBeVisible();
  for (let n = 11; n <= 15; n++) {
    await expect(page.getByRole('cell', { name: `Meja ${n}`, exact: true })).toBeVisible();
  }
  await snap(page, GROUP, 's6-bulk-added', { fullPage: true });

  const tables = await owner.session.get<Array<{ id: string; number: number; label: string; qr_url: string; is_active: boolean }>>('/api/admin/tables');
  const added = tables.filter((t) => t.number >= 11 && t.number <= 15);
  expect(added.map((t) => [t.number, t.label, t.is_active])).toEqual([11, 12, 13, 14, 15].map((n) => [n, `Meja ${n}`, true]));
  const createdAudit = auditRows(pm.server.dbPath, 'table.created');
  for (const t of added) expect(createdAudit.some((r) => r.target_id === t.id), `table.created for Meja ${t.number}`).toBe(true);

  // 03 AC-S6-01: the new QR opens the menu showing its label at first paint
  const meja13 = added.find((t) => t.number === 13)!;
  const phone = await openDevice(browser, 'phone', pm.server, { javaScriptEnabled: false });
  const res = await phone.page.goto(new URL(meja13.qr_url).pathname);
  expect(res?.status()).toBe(200);
  await expect(phone.page.getByRole('banner')).toContainText('Meja 13');
  await snap(phone.page, GROUP, 's6-meja-13-first-paint');

  // a range over numbers in use is named before a press and refused by the API (5.5, 03 AC-S6-02)
  await form.getByLabel('Nomor awal').fill('14');
  await form.getByLabel('Nomor akhir').fill('16');
  await expect(form.locator('[data-bulk-preview]')).toContainText('Nomor yang sudah dipakai: 14, 15.');
  await expect(form.getByRole('button', { name: 'Periksa Rentang Meja' })).toBeVisible();
  const refused = await owner.session.raw('POST', '/api/admin/tables/bulk', { from: 14, to: 16 });
  expect(refused.status()).toBe(409);
  const refusedBody = await refused.text();
  expect(refusedBody).toContain('14');
  expect(refusedBody).toContain('15');
  expect((await owner.session.get<unknown[]>('/api/admin/tables')).length, 'nothing added by the refused range').toBe(15);
  await saveJson(GROUP, 's6-bulk', { added, refused: { status: refused.status(), body: JSON.parse(refusedBody) } });
});

test('S6 regenerate the QR of Meja 5: the old QR shows the 410 page with C-05 and no table picker', async ({ browser }) => {
  const oldToken = tableToken(pm.fixtures, 5);
  const owner = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.owner);
  const page = owner.page;
  await page.goto('/staff/meja');
  const row = page.getByRole('row').filter({ has: page.getByRole('cell', { name: 'Meja 5', exact: true }) });
  await row.locator('summary[aria-label="Ganti QR Meja 5"]').click();
  await expect(row).toContainText('QR lama Meja 5 langsung tidak berlaku. Cetak dan tempel QR baru.');
  const replace = row.getByRole('button', { name: 'Ganti QR Meja 5', exact: true });
  await expect(replace, 'disabled until the acknowledgement is ticked').toBeDisabled();
  await row.getByLabel('Saya akan mengganti kartu QR di Meja 5.').check();
  await expect(replace).toBeEnabled();
  await snap(page, GROUP, 's6-regenerate-confirm');
  await Promise.all([page.waitForURL(/\/staff\/meja/), replace.click()]);
  await expect(page.getByText('QR baru untuk Meja 5 sudah aktif. Kartu lama tidak berlaku lagi.')).toBeVisible();
  await snap(page, GROUP, 's6-regenerated');

  const fresh = await pm.api.fixtures();
  const newToken = tableToken(fresh, 5);
  expect(newToken).not.toBe(oldToken);
  const meja5 = fresh.tables_a.find((t) => t.number === 5)!;
  expect(auditRows(pm.server.dbPath, 'table.token_regenerated').some((r) => r.target_id === meja5.id)).toBe(true);

  // the old QR: 410 page, C-05, outlet named, scan instruction, counter link, no table picker
  const phone = await openDevice(browser, 'phone', pm.server);
  const res = await phone.page.goto(`/q/${oldToken}`);
  expect(res?.status(), 'old QR answers 410').toBe(410);
  const p = phone.page;
  const text = await bodyText(p);
  expect(text).toContain('QR meja ini sudah diganti dan tidak bisa dipakai lagi');
  expect(text).toContain('Belum ada pesanan yang dibuat. Pindai QR terbaru di meja, atau pesan untuk dibawa pulang.');
  expect(text).toContain('Kantin Demo');
  expect(text).toMatch(/Pindai QR/);
  const counter = p.getByRole('link', { name: 'Pesan Bungkus di Konter' });
  await expect(counter).toHaveAttribute('href', '/o/demo');
  // D-66, 10.1 C0: no table picker of any kind, no link to any table menu
  await expect(p.locator('select')).toHaveCount(0);
  await expect(p.locator('form')).toHaveCount(0);
  await expect(p.locator('input:not([type="hidden"])')).toHaveCount(0);
  await expect(p.getByRole('listbox')).toHaveCount(0);
  await expect(p.getByRole('radio')).toHaveCount(0);
  const hrefs = await p.locator('a[href]').evaluateAll((as) => as.map((a) => a.getAttribute('href') ?? ''));
  expect(hrefs.filter((h) => h.startsWith('/q/') || h.includes('meja=')), 'no table links').toEqual([]);
  expect(text, 'no table labels offered').not.toMatch(/Meja \d+/);
  expect(DASHES.test(text)).toBe(false);
  await snap(p, GROUP, 's6-old-qr-410');

  // no order can be created with the revoked token (10.1 C0 AC)
  let refused: ApiError | undefined;
  try {
    await pm.api.placeOrder({ tableToken: oldToken, payment: 'cash', lines: [{ item: 'Air Mineral' }] });
  } catch (e) {
    refused = e as ApiError;
  }
  expect(refused, 'order with the revoked token is refused').toBeInstanceOf(ApiError);
  expect([409, 410]).toContain(refused!.status);
  expect(refused!.code).toBe('TABLE_QR_REVOKED');

  // the counter link works, and the new QR opens Meja 5
  await counter.click();
  await expect(p).toHaveURL(/\/o\/demo$/);
  await expect(p.getByRole('banner')).toContainText('Bungkus');
  const ok = await p.goto(`/q/${newToken}`);
  expect(ok?.status()).toBe(200);
  await expect(p.getByRole('banner')).toContainText('Meja 5');
  await saveJson(GROUP, 's6-regenerate', { status410: res?.status(), hrefs, refused: { status: refused!.status, code: refused!.code } });
});
