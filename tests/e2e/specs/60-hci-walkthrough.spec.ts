/**
 * HCI walkthrough (BUILD_SPEC 13 group "hci"; screens of BUILD_SPEC 10: C0 to C10, S0 to S8,
 * D1 to D6) in the real context sizes of 13.2: phone 360x800 touch, cashier 1280x800, kitchen
 * tablet 1024x768, TV 1920x1080.
 *
 * Every state is captured by `captureState` (specs/hci/hci-kit.ts): a JPEG in
 * tests/e2e/evidence/hci/<id>.jpg, an aria snapshot, and the measures that
 * tests/e2e/evidence/hci/EVALUATION.md grades (Nielsen, Fitts, Hick, Miller, Jakob, Doherty,
 * Von Restorff, peak-end, DESIGN.md conformance, BUILD_SPEC 0.3 copy rules).
 *
 * Rules a machine can check are soft assertions, so one broken rule never hides the screens that
 * follow it; the test still fails and the first failure keeps its trace (retries are off). The
 * rules asserted are the spec's: 0.3 (no U+2014 or U+2013, banned CTA labels, Title Case
 * buttons, "kode tagihan", no second person on staff and TV copy), 10.0 (honesty C-06, one h1,
 * 48/44 px targets, 8 px gaps, no horizontal scroll, one primary per customer view), the exact
 * copy of 5.8 and 10, DESIGN 3 (16 px inputs on phones, no text under 12 px) and WCAG 1.3.1 and
 * 4.1.2 for duplicate ids behind a label or ARIA reference.
 * Tests are independent (each creates its own orders), so a failure never skips another test.
 */
import { expect, test } from '@playwright/test';
import type { Browser, Page } from '@playwright/test';
import {
  DEMO_STAFF,
  PmApi,
  advanceClocks,
  axeViolations,
  findItem,
  formatViolations,
  installClock,
  loginStaff,
  openDevice,
  openStaffDevice,
  saveJson,
  tableToken,
  usePmServer,
} from '../support';
import type { Device, OrderSnapshot, StaffSession } from '../support';
import {
  GROUP,
  captureState,
  flushMeasures,
  recordNetwork,
  timeInPage,
  timeWall,
  visibleText,
  writeSummary,
} from './hci/hci-kit';
import type { CaptureOptions, StateRecord } from './hci/hci-kit';

const pm = usePmServer();
const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

/** Findings already asserted once in this worker (the same control is not re-reported per state). */
const reported = new Set<string>();
const fresh = (list: string[]) =>
  list.filter((l) => {
    const key = l.replace(/ [0-9.]+x[0-9.]+$/, '').replace(/ [0-9.]+px$/, '');
    if (reported.has(key)) return false;
    reported.add(key);
    return true;
  });

/** Soft checks of the machine-checkable rules of one captured state. */
function checkRules(r: StateRecord, opts: { targets?: boolean; scroll?: boolean } = {}): void {
  const where = `${r.id} (${r.screen})`;
  expect.soft(r.issues.dashes, `${where}: U+2014 or U+2013 in visible copy (0.3)`).toEqual([]);
  expect.soft(r.issues.bannedCta, `${where}: banned CTA label (0.3)`).toEqual([]);
  expect.soft(fresh(r.issues.titleCase), `${where}: button not in Title Case (0.3)`).toEqual([]);
  expect.soft(r.issues.kodeBayar, `${where}: "Kode Bayar" instead of "kode tagihan" (D-53)`).toEqual([]);
  expect.soft(fresh(r.issues.secondPerson), `${where}: second-person pronoun on a staff or TV surface (0.3)`).toEqual([]);
  expect.soft(r.issues.honesty, `${where}: saldo claim after a QR was shown (10.0, C-06)`).toEqual([]);
  expect.soft(r.issues.foreignBrand, `${where}: foreign brand name (0.1 item 4)`).toEqual([]);
  expect.soft(r.issues.h1Count, `${where}: one h1 per view (10.0)`).toBe(1);
  expect.soft(fresh(r.issues.dupIds), `${where}: duplicate id behind a label or ARIA reference (WCAG 1.3.1, 4.1.2)`).toEqual([]);
  if (r.surface === 'customer') {
    expect.soft(r.primariesInViewport, `${where}: one primary per view (10.1 C1 AC, Von Restorff)`).toBeLessThanOrEqual(1);
  }
  const coveredPrimary = r.occluded.filter((o) => o.startsWith('[primary]')).map((o) => o.replace(/ under .*$/, ''));
  expect.soft(fresh(coveredPrimary.map((o) => `covered ${o}`)), `${where}: the primary action is covered by another element (10.0 "never obscured")`).toEqual([]);
  if (opts.scroll !== false) expect.soft(r.issues.overflowX, `${where}: horizontal scroll (10.0, DESIGN 4.2)`).toBe(0);
  if (opts.targets !== false) {
    expect.soft(fresh(r.issues.under44), `${where}: targets under 44 px (10.0)`).toEqual([]);
    expect.soft(fresh(r.issues.primaryUnder48), `${where}: primary under 48 px (10.0)`).toEqual([]);
    expect.soft(fresh(r.issues.gapUnder8), `${where}: adjacent targets closer than 8 px (10.0)`).toEqual([]);
  }
  expect.soft(r.issues.textUnder12, `${where}: text under 12 px (DESIGN 3)`).toEqual([]);
  expect.soft(r.issues.inputsUnder16, `${where}: phone inputs under 16 px (DESIGN 3)`).toEqual([]);
}

async function capture(page: Page, id: string, opts: CaptureOptions, rules: { targets?: boolean; scroll?: boolean } = {}) {
  const r = await captureState(page, id, opts);
  checkRules(r, rules);
  return r;
}

async function staff(browser: Browser, who = DEMO_STAFF.owner): Promise<StaffSession> {
  const d = await openDevice(browser, 'cashier', pm.server);
  return loginStaff(d.context, pm.server, who);
}

async function phoneAt(browser: Browser, path: string, overrides = {}): Promise<Device> {
  const phone = await openDevice(browser, 'phone', pm.server, overrides);
  recordNetwork(phone.page);
  await phone.page.goto(path);
  return phone;
}

/** Ticket of an order on the kitchen API (`/api/staff/queue`), by queue code. */
async function ticketId(kitchen: StaffSession, queueCode: string): Promise<{ id: string; status: string }> {
  // rerun-1 test fix: a queue code is unique per outlet and business date only (3.5). When the
  // test clock crosses the outlet's midnight, an open ticket of the day before can carry the same
  // code; the order this walkthrough just paid is the one paid last (KitchenTicket.paid_at).
  const board = await kitchen.get<Record<string, { order_id: string; queue_code: string; status: string; paid_at: number }[]>>('/api/staff/queue');
  let found: { order_id: string; status: string; paid_at: number } | undefined;
  for (const col of ['queued', 'preparing', 'ready', 'recently_completed', 'voided']) {
    for (const t of board[col] ?? []) {
      if (t.queue_code === queueCode && (!found || t.paid_at > found.paid_at)) found = t;
    }
  }
  if (found) return { id: found.order_id, status: found.status };
  throw new Error(`no ticket ${queueCode}`);
}

/** Ends the 5 s hold of 3.4.6 now: move the server clock past it and run announce_held. */
async function passHold(api: PmApi): Promise<void> {
  await api.advanceClock({ ms: 6_000 });
  await api.runJobs('announce_held');
}

async function paidOrder(api: PmApi, table: number, lines: { item: string; options?: string[] }[] = [{ item: 'Kopi Susu' }], extra = {}): Promise<OrderSnapshot> {
  await api.resetLimits();
  const created = await api.placeOrder({ tableToken: tableToken(pm.fixtures, table), payment: 'qris', lines, ...extra });
  return api.demoSettle(created.public_token);
}

/** The order token of a `/pesanan/{token}` page. */
const tokenOf = (page: Page) => new URL(page.url()).pathname.split('/').pop() ?? '';

/**
 * A QRIS settlement that lands on a cancelled order (7.3 step 4, C-09). First as 13.2 words it
 * (cancel, then simulator settle); when the simulator refuses a cancelled order, the settle and
 * the cancel are sent together until the 7.3 pipeline records a late payment.
 */
async function latePaymentOrder(): Promise<{ token: string; tries: Record<string, unknown>[] }> {
  const tries: Record<string, unknown>[] = [];
  for (let i = 0; i < 30; i++) {
    // a fresh customer device per try: unpaid orders of one device are capped at 3 (4.5)
    const api = await PmApi.open(pm.server);
    await api.resetLimits();
    const o = await api.placeOrder({ tableToken: tableToken(pm.fixtures, (i % 7) + 1), payment: 'qris', lines: [{ item: 'Air Mineral' }] });
    const cancel = () => api.raw('POST', `/api/orders/${o.public_token}/cancel`, undefined, { idempotencyKey: true });
    const settle = () => api.raw('POST', `/api/demo/orders/${o.public_token}/settle`);
    let a: number;
    let b: number;
    if (i === 0) {
      a = (await cancel()).status();
      b = (await settle()).status();
    } else {
      const settleFirst = i % 2 === 1;
      const gap = Math.floor(i / 2) % 3;
      const [x, y] = await Promise.all([
        (settleFirst ? settle : cancel)(),
        (async () => {
          if (gap) await sleep(gap);
          return (settleFirst ? cancel : settle)();
        })(),
      ]);
      a = x.status();
      b = y.status();
    }
    const s = await api.order(o.public_token);
    await api.dispose();
    tries.push({ i, mode: i === 0 ? 'cancel then settle' : 'together', a, b, status: s.status, late: Boolean(s.late_payment) });
    if (s.late_payment) return { token: o.public_token, tries };
  }
  throw new Error(`no late payment in ${tries.length} tries: ${JSON.stringify(tries.slice(-4))}`);
}

test.afterAll(async () => {
  await flushMeasures(`w${test.info().workerIndex}-${Date.now()}`);
  writeSummary();
});

// ---------------------------------------------------------------------------------------------
// Customer (pos-web-customer): light, mobile first
// ---------------------------------------------------------------------------------------------

test('C0 entry, landing, error pages, counter menu, paused menu and C10 privacy on the phone', async ({ browser }) => {
  const { fixtures } = pm;
  const owner = await staff(browser);

  await test.step('landing /', async () => {
    const phone = await phoneAt(browser, '/');
    await capture(phone.page, 'c0-landing', { screen: 'C0', title: 'Landing: outlets and "Masuk Staf"', surface: 'customer' });
    await expect.soft(phone.page.getByText('Pindai QR di meja untuk memesan.')).toBeVisible();
    await expect.soft(phone.page.getByRole('link', { name: 'Masuk Staf' })).toBeVisible();
  });

  await test.step('first paint without JavaScript shows "Meja 5" and c1.noscript', async () => {
    const phone = await phoneAt(browser, `/q/${tableToken(fixtures, 5)}`, { javaScriptEnabled: false });
    await expect.soft(phone.page.getByRole('banner')).toContainText('Meja 5');
    await capture(phone.page, 'c0-first-paint-nojs', { screen: 'C0', title: 'Table QR, first paint with scripts off', surface: 'customer' });
    const text = await visibleText(phone.page);
    expect.soft(text, 'C1 no JS: c1.noscript').toContain('Aktifkan JavaScript');
    expect.soft(text, 'C1 no JS: prices render').toMatch(/Rp\d/);
  });

  await test.step('a cart moves with the customer to another table of the same outlet (c0.cart_moved)', async () => {
    const phone = await phoneAt(browser, `/q/${tableToken(fixtures, 3)}`);
    await phone.page.getByRole('button', { name: 'Tambah Air Mineral' }).click();
    await expect(phone.page.getByRole('link', { name: /1 item/ })).toBeVisible();
    await phone.page.goto(`/q/${tableToken(fixtures, 5)}`);
    await expect.soft(phone.page.getByText('Keranjang sekarang untuk Meja 5.', { exact: false }).first(), 'C0: c0.cart_moved').toBeVisible();
    await expect.soft(phone.page.getByRole('link', { name: /1 item/ }), 'C0 AC-C0-06: the lines move with the cart').toBeVisible();
    await capture(phone.page, 'c0-cart-moved', { screen: 'C0', title: 'Cart moved from Meja 3 to Meja 5 (toast)', surface: 'customer' });
  });

  await test.step('unknown table token: 404 TABLE_QR_INVALID with the outlet list', async () => {
    const phone = await openDevice(browser, 'phone', pm.server);
    const res = await phone.page.goto('/q/ZZZZZZZZZZZZZZZZ');
    expect.soft(res?.status(), 'unknown token answers 404').toBe(404);
    await capture(phone.page, 'c0-404-unknown-table', { screen: 'C0', title: '404 TABLE_QR_INVALID', surface: 'customer' });
  });

  await test.step('revoked and inactive table: 410 pages without a table picker', async () => {
    const tables = await owner.get<{ id: string; number: number }[]>('/api/admin/tables');
    const t9 = tables.find((t) => t.number === 9)!;
    const t8 = tables.find((t) => t.number === 8)!;
    const oldToken = tableToken(fixtures, 9);
    await owner.post(`/api/admin/tables/${t9.id}/regenerate-token`);
    const phone = await openDevice(browser, 'phone', pm.server);
    const res = await phone.page.goto(`/q/${oldToken}`);
    expect.soft(res?.status(), 'revoked token answers 410').toBe(410);
    // 5.8 C-05, rendered as title (first sentence) and body (the rest), pos_ui::copy::split_message
    await expect.soft(phone.page.getByRole('heading', { level: 1 })).toHaveText(/^QR meja ini sudah diganti dan tidak bisa dipakai lagi\.?$/);
    await expect.soft(phone.page.getByText('Belum ada pesanan yang dibuat. Pindai QR terbaru di meja, atau pesan untuk dibawa pulang.')).toBeVisible();
    const counter = phone.page.getByRole('link', { name: 'Pesan Bungkus di Konter' });
    await expect.soft(counter).toHaveAttribute('href', '/o/demo');
    expect.soft(await phone.page.locator('a[href^="/q/"]').count(), 'no table picker on the 410 page (D-66)').toBe(0);
    await capture(phone.page, 'c0-410-revoked', { screen: 'C0', title: '410 C-05 revoked table QR', surface: 'customer' });

    const patch = await owner.raw('PATCH', `/api/admin/tables/${t8.id}`, { is_active: false });
    expect.soft(patch.status(), 'deactivate table 8').toBe(200);
    const res8 = await phone.page.goto(`/q/${tableToken(fixtures, 8)}`);
    expect.soft(res8?.status(), 'inactive table answers 410').toBe(410);
    await expect.soft(phone.page.getByRole('heading', { level: 1 })).toHaveText(/^Meja ini sedang tidak dipakai\.?$/);
    await expect.soft(phone.page.getByText('Belum ada pesanan yang dibuat. Pindai QR di meja lain, atau pesan untuk dibawa pulang.')).toBeVisible();
    await capture(phone.page, 'c0-410-inactive', { screen: 'C0', title: '410 TABLE_INACTIVE', surface: 'customer' });
    await owner.raw('PATCH', `/api/admin/tables/${t8.id}`, { is_active: true });
  });

  await test.step('counter menu /o/demo (Bungkus badge)', async () => {
    const phone = await phoneAt(browser, '/o/demo');
    await expect.soft(phone.page.getByRole('banner')).toContainText('Bungkus');
    await capture(phone.page, 'c0-counter-menu', { screen: 'C0/C1', title: 'Counter menu, takeaway badge', surface: 'customer' });
  });

  await test.step('C1 paused ordering: read-only menu with a banner and no add buttons', async () => {
    const pause = await owner.raw('POST', '/api/admin/outlet/pause', { paused: true, minutes: 15 });
    expect.soft(pause.status(), 'owner pauses ordering for 15 min').toBe(200);
    try {
      const phone = await phoneAt(browser, `/q/${tableToken(fixtures, 5)}`);
      const text = await visibleText(phone.page);
      // a timed pause shows 02 c0.paused.until ("Perkiraan dibuka lagi pukul {jam}."); 10.1's
      // "Buka lagi pukul {jam} {WIB}" is the closed-outlet line when next_open_at is known
      expect.soft(text, 'C1: ORDERING_PAUSED copy plus the reopening time').toMatch(/(Buka lagi|Perkiraan dibuka lagi) pukul \d{2}\.\d{2}/);
      expect.soft(text, 'C1: ORDERING_PAUSED copy (5.8, 05)').toContain('Outlet sedang berhenti menerima pesanan sementara.');
      expect.soft(await phone.page.getByRole('button', { name: /^Tambah / }).count(), 'C1: no add buttons while paused').toBe(0);
      await capture(phone.page, 'c1-paused', { screen: 'C1', title: 'Ordering paused: read-only menu with banner', surface: 'customer' });
    } finally {
      await owner.raw('POST', '/api/admin/outlet/pause', { paused: false, minutes: null });
    }
  });

  await test.step('C10 privacy notice with and without ?outlet', async () => {
    const phone = await phoneAt(browser, '/privasi?outlet=demo');
    await expect.soft(phone.page.getByRole('heading', { level: 1, name: 'Pemberitahuan Privasi' })).toBeVisible();
    for (const h of ['Siapa yang bertanggung jawab', 'Data yang kami simpan', 'Untuk apa', 'Yang tidak pernah tampil', 'Berapa lama', 'Di mana disimpan', 'Hak kamu']) {
      await expect.soft(phone.page.getByRole('heading', { name: h }), `C10 section "${h}"`).toBeVisible();
    }
    const text = await visibleText(phone.page);
    expect.soft(text).toContain('Data pesananmu dikelola oleh Kantin Demo sebagai pengendali data.');
    expect.soft(text).toContain('Midtrans hanya menerima nomor referensi pembayaran dan jumlah yang dibayar.');
    expect.soft(text).toContain('[Contoh Simulasi]');
    await capture(phone.page, 'c10-privacy', { screen: 'C10', title: 'Privacy notice (?outlet=demo)', surface: 'customer', fullPage: true });
    await phone.page.goto('/privasi');
    expect.soft(await visibleText(phone.page)).toContain('outlet tempat kamu memesan');
    await capture(phone.page, 'c10-privacy-no-outlet', { screen: 'C10', title: 'Privacy notice without ?outlet', surface: 'customer' });
  });
});

test('C1 menu, C2 item sheet and C3 checkout to C4 QRIS and the paid moment on the phone', async ({ browser }) => {
  const phone = await phoneAt(browser, `/q/${tableToken(pm.fixtures, 5)}`);
  const page = phone.page;
  await expect(page.getByRole('banner')).toContainText('Meja 5');

  await test.step('C1 menu at 360 px and 320 px', async () => {
    await capture(page, 'c1-menu', { screen: 'C1', title: 'Menu, top of page', surface: 'customer' });
    await capture(page, 'c1-menu-full', { screen: 'C1', title: 'Menu, full page (sold-out card, footer)', surface: 'customer', fullPage: true });
    const lumpia = page.getByRole('article').filter({ has: page.getByRole('heading', { name: 'Lumpia Sayur' }) });
    await expect.soft(lumpia.getByText('Habis hari ini')).toBeVisible();
    await expect.soft(lumpia.getByRole('button', { name: 'Tambah Lumpia Sayur' })).toBeDisabled();
    await page.setViewportSize({ width: 320, height: 800 });
    await capture(page, 'c1-menu-320', { screen: 'C1', title: 'Menu at 320 px', surface: 'customer' });
    await page.setViewportSize({ width: 360, height: 800 });
  });

  await test.step('C2 item sheet: required group without default, live CTA total, quantity', async () => {
    await timeInPage(page, 'c2-open', 'tap "Tambah" on an item with options until the sheet is open', page.getByRole('button', { name: 'Tambah Mie Goreng Pedas' }), {
      selector: 'dialog[open]',
    });
    const sheet = page.getByRole('dialog', { name: 'Mie Goreng Pedas' });
    const cta = sheet.getByRole('button', { name: /^Tambah ke Keranjang · Rp/ });
    await expect.soft(cta).toBeDisabled();
    await expect.soft(sheet.getByText('Pilih 1 opsi Level pedas.'), 'C2: the missing group named under the CTA').toBeVisible();
    await capture(page, 'c2-sheet-required', { screen: 'C2', title: 'Item sheet, required group not chosen yet', surface: 'customer' });
    await sheet.getByRole('radio', { name: 'Level 2' }).check();
    await expect.soft(cta).toBeEnabled();
    await timeInPage(page, 'c2-cta-total', 'tick an extra (+Rp3.000) until the CTA total changes', sheet.getByRole('checkbox', { name: /Telur ceplok/ }), {
      selector: 'dialog[open] button',
      text: 'Rp18.000',
    });
    await timeInPage(page, 'c2-qty', 'tap "Tambah jumlah" until the CTA shows the doubled total', sheet.getByRole('button', { name: 'Tambah jumlah' }), {
      selector: 'dialog[open] button',
      text: 'Rp36.000',
    });
    await capture(page, 'c2-sheet-valid', { screen: 'C2', title: 'Item sheet, valid choice, qty 2, extra ticked', surface: 'customer' });
    await sheet.getByRole('button', { name: 'Kurangi jumlah' }).click();
    await sheet.getByRole('checkbox', { name: /Telur ceplok/ }).uncheck();
    await expect.soft(cta).toHaveText(/Rp15\.000/);
  });

  await test.step('add to cart: cart bar, focus return, toast', async () => {
    const sheet = page.getByRole('dialog', { name: 'Mie Goreng Pedas' });
    await timeInPage(page, 'c1-add', 'tap "Tambah ke Keranjang" until the cart bar shows the item', sheet.getByRole('button', { name: /^Tambah ke Keranjang/ }), {
      selector: 'a[href="#keranjang"]',
      text: '1 item',
    });
    const focused = await page.evaluate(() => document.activeElement?.getAttribute('aria-label') ?? document.activeElement?.textContent?.trim() ?? '');
    expect.soft(focused, 'C2 AC: focus returns to the item card on close').toContain('Mie Goreng Pedas');
    await capture(page, 'c1-cart-bar', { screen: 'C1', title: 'Menu with cart bar after the first add', surface: 'customer' });
    await page.getByRole('button', { name: 'Tambah Es Teh Manis' }).click();
    const sheet2 = page.getByRole('dialog', { name: 'Es Teh Manis' });
    await capture(page, 'c2-sheet-defaults', { screen: 'C2', title: 'Item sheet with seeded defaults (Es Teh Manis)', surface: 'customer' });
    await sheet2.getByRole('button', { name: /^Tambah ke Keranjang/ }).click();
    await expect(page.getByRole('link', { name: /2 item/ })).toBeVisible();
  });

  await test.step('C3 cart and checkout choices', async () => {
    await timeInPage(page, 'c3-open', 'tap "Lihat Keranjang" until the cart is shown', page.getByRole('link', { name: /Lihat Keranjang/ }), {
      selector: 'h1#keranjang',
    });
    await capture(page, 'c3-cart', { screen: 'C3', title: 'Cart before choosing a payment method', surface: 'customer' });
    await capture(page, 'c3-cart-full', { screen: 'C3', title: 'Cart, full page', surface: 'customer', fullPage: true });
    const plus = page.getByRole('button', { name: 'Tambah jumlah Es Teh Manis' });
    await timeInPage(page, 'c3-qty-value', 'tap + on a cart line until its quantity shows 2', plus, { selector: 'input[type=number], [role=spinbutton]', value: '2' });
    await page.waitForTimeout(900);
    const quoteText = await visibleText(page);
    expect.soft(quoteText, 'C3: quote after a change').toMatch(/Total\s*Rp25\.000/);
    await page.getByRole('button', { name: /Kurangi jumlah Es Teh Manis|Hapus Es Teh Manis/ }).first().click();
    await page.waitForTimeout(900);
    await page.getByRole('radio', { name: /^Tunai/ }).check();
    await expect.soft(page.getByRole('button', { name: /^Dapatkan Kode Tagihan · Rp20\.000$/ })).toBeVisible();
    await capture(page, 'c3-cart-tunai', { screen: 'C3', title: 'Cart with cash chosen', surface: 'customer' });
    await page.getByRole('radio', { name: /^QRIS/ }).check();
    const pay = page.getByRole('button', { name: /^Buat QRIS · Rp20\.000$/ });
    await expect.soft(pay).toBeVisible();
    await page.getByRole('textbox', { name: 'Nama panggilan (opsional)' }).fill('ZXNICK481');
    await capture(page, 'c3-cart-qris', { screen: 'C3', title: 'Cart with QRIS chosen and a nickname', surface: 'customer' });
    await page.setViewportSize({ width: 320, height: 800 });
    await capture(page, 'c3-cart-320', { screen: 'C3', title: 'Cart at 320 px', surface: 'customer' });
    await page.setViewportSize({ width: 360, height: 800 });
  });

  await test.step('C3 remove a line at quantity 1: "Hapus" and the 8 s undo toast', async () => {
    await page.getByRole('button', { name: 'Hapus Es Teh Manis' }).click();
    const undo = page.getByRole('button', { name: 'Urungkan' });
    await expect.soft(undo, 'C3: undo toast after removing a line (c3.undo)').toBeVisible();
    // 10.0 "focus visible and never obscured": does the toast cover the pay CTA bar?
    const toastBox = await page.getByRole('region', { name: 'Pemberitahuan' }).boundingBox().catch(() => null);
    const ctaBox = await page.getByRole('button', { name: /^Buat QRIS · Rp/ }).boundingBox().catch(() => null);
    const overlap = toastBox && ctaBox ? Math.max(0, Math.min(toastBox.y + toastBox.height, ctaBox.y + ctaBox.height) - Math.max(toastBox.y, ctaBox.y)) : 0;
    test.info().annotations.push({ type: 'c3-undo-toast-overlap', description: JSON.stringify({ toastBox, ctaBox, overlapPx: overlap }) });
    await capture(page, 'c3-undo-toast', {
      screen: 'C3',
      title: 'Line removed: undo toast',
      surface: 'customer',
      notes: [`toast and pay CTA vertical overlap: ${Math.round(overlap)} px`, `toast ${JSON.stringify(toastBox)}`, `cta ${JSON.stringify(ctaBox)}`],
    });
    await undo.click();
    await expect.soft(page.getByRole('button', { name: /^Buat QRIS · Rp20\.000$/ }), 'C3: undo restores the line and the total').toBeVisible();
  });

  await test.step('C4 QRIS payment', async () => {
    const pay = page.getByRole('button', { name: /^Buat QRIS · Rp/ });
    await timeWall('c3-to-c4', 'tap "Buat QRIS" until the QR image is visible on /pesanan', () => pay.click(), async () => {
      await page.waitForURL(/\/pesanan\//);
      await expect(page.locator('img[src$="/qris.png"]')).toBeVisible();
    });
    const qr = page.locator('img[src$="/qris.png"]');
    const box = await qr.boundingBox();
    expect.soft(box?.width ?? 0, 'C4: QR at least 256 CSS px').toBeGreaterThanOrEqual(256);
    const text = await visibleText(page);
    expect.soft(text, 'C4: C-32 merchant line').toMatch(/Pastikan nama merchant di aplikasi pembayaranmu: .+\. Total yang dibayar: Rp20\.000\./);
    expect.soft(text, 'C4: countdown mm:ss').toMatch(/\b(1[0-5]|0\d):[0-5]\d\b/);
    expect.soft(text, 'C4: no deeplink (D-34)').not.toMatch(/Buka (GoPay|OVO|DANA|ShopeePay|aplikasi)/);
    await capture(page, 'c4-qris', { screen: 'C4', title: 'QRIS payment, top', surface: 'customer', qrShown: true });
    await capture(page, 'c4-qris-full', { screen: 'C4', title: 'QRIS payment, full page with demo panel', surface: 'customer', qrShown: true, fullPage: true });
    await page.setViewportSize({ width: 320, height: 800 });
    await capture(page, 'c4-qris-320', { screen: 'C4', title: 'QRIS payment at 320 px', surface: 'customer', qrShown: true });
    await page.setViewportSize({ width: 360, height: 800 });
    const check = page.getByRole('button', { name: 'Cek Status Pembayaran' });
    await timeInPage(page, 'c4-check', 'tap "Cek Status Pembayaran" until the button shows it is busy or disabled', check, {
      selector: 'button[disabled], button[aria-disabled="true"], button[aria-busy="true"]',
    });
    await capture(page, 'c4-check-status', { screen: 'C4', title: 'After "Cek Status Pembayaran"', surface: 'customer', qrShown: true });
  });

  await test.step('C4 warning at 2:00 or less (chip and c4.warning)', async () => {
    const snapNow = await pm.api.order(tokenOf(page));
    const left = (snapNow.qris?.expires_at ?? 0) - snapNow.server_now;
    expect.soft(left, 'QRIS deadline is in the future').toBeGreaterThan(130_000);
    await pm.api.advanceClock({ ms: Math.max(0, left - 115_000) });
    await page.reload();
    await expect.soft(page.getByText('Waktu hampir habis.', { exact: false }).first(), 'C4: c4.warning under 2:00').toBeVisible();
    await capture(page, 'c4-warning', { screen: 'C4', title: 'QRIS with under 2 minutes left: warning chip and note', surface: 'customer', qrShown: true });
  });

  await test.step('peak: the paid moment (demo settle from the page)', async () => {
    const settle = page.getByRole('button', { name: 'Simulasikan Bayar Berhasil' });
    await timeInPage(page, 'c4-paid', 'tap "Simulasikan Bayar Berhasil" until "Pembayaran diterima" is announced', settle, {
      selector: '#sr-status',
      text: 'Pembayaran diterima',
    });
    await expect.soft(page.locator('#sr-status')).toHaveText(/^Pembayaran diterima\. Nomor antreanmu [AQ]-\d{3}\.$/);
    await page.waitForTimeout(600);
    await capture(page, 'c6-paid', { screen: 'C6', title: 'Paid: queue code, steps, notify panel', surface: 'customer', qrShown: true });
    await capture(page, 'c6-paid-full', { screen: 'C6', title: 'Paid, full page', surface: 'customer', qrShown: true, fullPage: true });
    const code = (await visibleText(page)).match(/\b[AQ]-\d{3}\b/)?.[0] ?? '';
    expect.soft(code, 'Miller: queue code letter + 3 digits').toMatch(/^[AQ]-\d{3}$/);
  });
});

test('C3 recovery on the phone: C-02 sold out and C-01 total changed', async ({ browser }) => {
  const owner = await staff(browser);
  const kitchen = await staff(browser, DEMO_STAFF.kitchen);
  const menu = await pm.api.menu();
  const pangsit = findItem(menu, 'Pangsit Goreng');
  const esTeh = findItem(menu, 'Es Teh Manis');
  const phone = await phoneAt(browser, `/q/${tableToken(pm.fixtures, 6)}`);
  const page = phone.page;
  await page.getByRole('button', { name: 'Tambah Pangsit Goreng' }).click();
  await page.getByRole('button', { name: 'Tambah Es Teh Manis' }).click();
  await page.getByRole('dialog', { name: 'Es Teh Manis' }).getByRole('button', { name: /^Tambah ke Keranjang/ }).click();
  await page.getByRole('link', { name: /Lihat Keranjang/ }).click();
  await page.getByRole('radio', { name: /^Tunai/ }).check();
  // the add toasts of the menu are gone before the kitchen acts (a real customer reads the cart first)
  await expect(page.getByRole('region', { name: 'Pemberitahuan' })).toHaveCount(0, { timeout: 15_000 });
  try {
    await test.step('C-02: an item sells out while the customer is on C3', async () => {
      const alert = page.getByRole('alert').filter({ hasText: 'Pangsit Goreng baru saja habis.' });
      // C1/C3: the availability event reaches the open cart (13.2 [I] measure: within 2 s on a LAN)
      const live = await timeWall(
        'c3-sold-out-live',
        'kitchen marks an item Habis (API) until the open cart shows C-02 (SSE)',
        () => kitchen.post(`/api/staff/menu-items/${pangsit.id}/availability`, { available: false }),
        () => expect(alert).toBeVisible({ timeout: 5_000 }),
        2_000,
      );
      expect.soft(live.ms, 'availability shown within 2 s (C1 AC, localhost)').toBeLessThan(2_000);
      await expect.soft(alert.getByText('Pesanan belum dibuat dan belum ada pembayaran. Hapus menu itu atau pilih pengganti.')).toBeVisible();
      await capture(page, 'c3-c02-sold-out', { screen: 'C3', title: `C-02 arrives while the payment section is in view (${live.ms} ms after the kitchen tap)`, surface: 'customer' });
      const cta = page.getByRole('button', { name: /Habis/ }).last();
      if (await cta.count()) {
        await cta.click();
        await page.waitForTimeout(400);
      } else {
        await alert.scrollIntoViewIfNeeded();
      }
      await capture(page, 'c3-c02-alert', { screen: 'C3', title: 'C-02 in view after the CTA (what happened, money status, next step)', surface: 'customer' });
      await alert.getByRole('button', { name: 'Hapus Pangsit Goreng' }).click();
    });

    await test.step('a price change while the cart is open and connected (live re-quote)', async () => {
      const item = await owner.get<{ updated_at: number }>(`/api/admin/menu-items/${esTeh.id}`);
      const patch = await owner.raw('PATCH', `/api/admin/menu-items/${esTeh.id}`, { price: 6000, expected_updated_at: item.updated_at });
      expect.soft(patch.status(), 'price change accepted').toBe(200);
      await expect.soft(page.getByRole('button', { name: /^Dapatkan Kode Tagihan · Rp6\.000$/ }), 'live menu event re-quotes the cart').toBeVisible({ timeout: 5_000 });
      await capture(page, 'c3-price-changed-live', { screen: 'C3', title: 'Cart after a live price change (menu event, re-quote)', surface: 'customer' });
    });

    await test.step('C-01: the price changes while the order request is on its way (TOTAL_CHANGED)', async () => {
      // The owner's change lands between the customer's tap and the server reading the order: the
      // request is held in the network until the change is saved (a race a slow phone can meet).
      // Going offline does not produce C-01: the page refetches on `online` (6.5 rule 5). The live
      // `menu` event of that change refetches the menu right after the 409; that refetch is held
      // until C-01 is captured, then released to record what the page shows next.
      let held = false;
      let releaseMenu: () => void = () => undefined;
      const menuHeld = new Promise<void>((resolve) => (releaseMenu = resolve));
      const menuUrl = /\/api\/outlets\/[^/]+\/menu(\?|$)/;
      await page.route(menuUrl, async (route) => {
        await menuHeld;
        await route.continue();
      });
      await page.route('**/api/orders', async (route) => {
        if (route.request().method() !== 'POST' || held) return route.continue();
        held = true;
        const item = await owner.get<{ updated_at: number }>(`/api/admin/menu-items/${esTeh.id}`);
        const patch = await owner.raw('PATCH', `/api/admin/menu-items/${esTeh.id}`, { price: 7000, expected_updated_at: item.updated_at });
        expect.soft(patch.status(), 'second price change accepted').toBe(200);
        await route.continue();
      });
      await page.getByRole('button', { name: /^Dapatkan Kode Tagihan · Rp6\.000$/ }).click();
      await expect.soft(page.getByText('Harga beberapa menu berubah sejak menu dibuka.', { exact: false }).first(), 'C-01 text').toBeVisible();
      await expect.soft(page.getByRole('button', { name: /^Pesan dengan Total Rp7\.000$/ })).toBeVisible();
      await expect.soft(page.getByRole('button', { name: 'Kembali ke Keranjang' })).toBeVisible();
      expect.soft(page.url(), 'no order exists until the customer confirms the new total').not.toMatch(/\/pesanan\//);
      await capture(page, 'c3-c01-total-changed', { screen: 'C3', title: 'C-01 TOTAL_CHANGED with the new total', surface: 'customer' });
      await page.unroute('**/api/orders');
      releaseMenu();
      await page.unroute(menuUrl);
      await page.waitForTimeout(800);
      const confirm = page.getByRole('button', { name: /^Pesan dengan Total Rp7\.000$/ });
      const cta = page.getByRole('button', { name: /^Dapatkan Kode Tagihan · Rp7\.000$/ });
      await expect.soft(confirm.or(cta).first(), 'after the live refetch the new total stays in view').toBeVisible();
      const stillC01 = (await confirm.count()) > 0;
      await capture(page, 'c3-c01-after-refetch', {
        screen: 'C3',
        title: 'After the live menu refetch that follows C-01',
        surface: 'customer',
        notes: [stillC01 ? 'C-01 still shown' : 'C-01 replaced by the re-quoted cart (line note "Harga diperbarui", CTA with the new total)'],
      });
      expect.soft(page.url(), 'still no order').not.toMatch(/\/pesanan\//);
      await (stillC01 ? confirm : cta).click();
      await page.waitForURL(/\/pesanan\//);
      await capture(page, 'c5-after-c01', { screen: 'C5', title: 'Cash bill created after confirming the new total', surface: 'customer' });
    });
  } finally {
    await kitchen.post(`/api/staff/menu-items/${pangsit.id}/availability`, { available: true });
    const item = await owner.get<{ updated_at: number }>(`/api/admin/menu-items/${esTeh.id}`);
    await owner.raw('PATCH', `/api/admin/menu-items/${esTeh.id}`, { price: 5000, expected_updated_at: item.updated_at });
  }
});

test('C6 tracking to the ready peak and the end, with kitchen S4 and TV D1 in step, and C9 receipt', async ({ browser }) => {
  const created = await pm.api.placeOrder({
    tableToken: tableToken(pm.fixtures, 7),
    payment: 'qris',
    nickname: 'ZXNICK481',
    lines: [{ item: 'Nasi Goreng Telur', options: ['Level 1'], note: 'ZXNOTE482' }],
  });
  const phone = await phoneAt(browser, `/pesanan/${created.public_token}`);
  await expect(phone.page.locator('img[src$="/qris.png"]')).toBeVisible();
  const paid = await pm.api.demoSettle(created.public_token);
  const code = paid.queue_code!;
  const dapur = await openStaffDevice(browser, 'kitchen', pm.server, DEMO_STAFF.kitchen);
  recordNetwork(dapur.page);
  await dapur.page.goto('/staff/antrean');
  const tv = await openDevice(browser, 'tv', pm.server);
  await tv.page.goto(`/tv/${pm.fixtures.outlet_a}`);
  await tv.page.getByRole('button', { name: 'Lanjut Tanpa Suara' }).click().catch(() => undefined);

  await test.step('paid and queued on phone, kitchen and TV', async () => {
    await expect(phone.page.locator('#sr-status')).toContainText(code);
    await capture(phone.page, 'c6-queued', { screen: 'C6', title: `Tracking, queued (${code})`, surface: 'customer', qrShown: true });
    await expect(dapur.page.getByText(code).first()).toBeVisible();
    await capture(dapur.page, 's4-board-one-queued', { screen: 'S4', title: 'Kitchen board, one paid ticket (dark default)', surface: 'kitchen' });
    await capture(tv.page, 'd1-tv-queued', { screen: 'D1', title: 'TV with one order being prepared', surface: 'tv' }, { targets: false });
  });

  await test.step('C6 reconnecting banner (customer: after 2 s)', async () => {
    await phone.context.setOffline(true);
    await phone.page.waitForTimeout(3_500);
    await capture(phone.page, 'c6-reconnecting', { screen: 'C6', title: 'Tracking 3.5 s after the network dropped', surface: 'customer', qrShown: true });
    await phone.context.setOffline(false);
    await phone.page.waitForTimeout(1_500);
  });

  await test.step('C6 "Hapus Nama dari Pesanan Ini": confirm, then C-28', async () => {
    const forget = phone.page.getByRole('button', { name: 'Hapus Nama dari Pesanan Ini' });
    await expect.soft(forget, 'C6: forget-name button when a nickname exists').toBeVisible();
    if (await forget.count()) {
      await forget.click();
      await capture(phone.page, 'c6-forget-name-confirm', { screen: 'C6', title: 'Forget-name confirm dialog', surface: 'customer', qrShown: true });
      await phone.page.getByRole('dialog').getByRole('button', { name: /Hapus Nama/ }).click();
      await phone.page.waitForTimeout(500);
      await capture(phone.page, 'c6-name-removed', { screen: 'C6', title: 'After the name was removed (C-28 toast)', surface: 'customer', qrShown: true });
    }
  });

  await test.step('kitchen: "Mulai Siapkan" is optimistic, with a 5 s undo', async () => {
    // rerun-1 test fix: the board can also hold the order that the C1 to C4 test of this file paid
    // on the same server, so each kitchen tap names this order's ticket ("<action>, <code>, ...")
    const start = dapur.page.getByRole('button', { name: new RegExp(`^Mulai Siapkan, ${code},`) });
    const t = await timeInPage(dapur.page, 's4-start', 'tap "Mulai Siapkan" until the undo countdown shows (optimistic, S4 AC 100 ms)', start, {
      selector: 'button',
      text: 'Urungkan',
    }, 100);
    expect.soft(t.ms, 'S4 AC: board applies a transition within 100 ms of the tap').toBeLessThan(100);
    await capture(dapur.page, 's4-undo-countdown', { screen: 'S4', title: 'Ticket in Disiapkan with the "Urungkan (5)" countdown', surface: 'kitchen' });
    await dapur.page.waitForTimeout(300);
    const phoneText = await visibleText(phone.page);
    expect.soft(phoneText, '3.4.6: a held step never shows on the phone inside the hold').not.toMatch(/Sedang disiapkan|Disiapkan pukul/i);
    await passHold(pm.api);
    await phone.page.waitForTimeout(800);
    await capture(phone.page, 'c6-preparing', { screen: 'C6', title: 'Tracking, preparing (after the hold)', surface: 'customer', qrShown: true });
  });

  await test.step('peak: the ready call on phone and TV', async () => {
    await dapur.page.getByRole('button', { name: new RegExp(`^Tandai Siap, ${code},`) }).click();
    await capture(dapur.page, 's4-after-ready-tap', { screen: 'S4', title: 'Ticket marked ready, inside the hold', surface: 'kitchen' });
    const ready = await timeWall(
      'c6-ready',
      'hold ends (advance + announce_held) until the phone says the order is ready (#sr-alert)',
      () => passHold(pm.api),
      () => expect(phone.page.locator('#sr-alert')).toHaveText(`Pesanan ${code} siap diambil.`, { timeout: 5_000 }),
      1_000,
    );
    expect.soft(ready.ms, 'ready call reaches the phone within 1 s').toBeLessThan(1_000);
    await expect.soft(tv.page.getByText('Dipanggil sekarang')).toBeVisible();
    await expect.soft(tv.page.getByText(code).first()).toBeVisible();
    await capture(phone.page, 'c6-ready', { screen: 'C6', title: `Ready peak on the phone (${code})`, surface: 'customer', qrShown: true });
    await capture(phone.page, 'c6-ready-full', { screen: 'C6', title: 'Ready, full page', surface: 'customer', qrShown: true, fullPage: true });
    await capture(tv.page, 'd1-tv-live-call', { screen: 'D1', title: `Live call card "Dipanggil sekarang" ${code}`, surface: 'tv' }, { targets: false });
    await capture(dapur.page, 's4-board-ready', { screen: 'S4', title: 'Ticket in Siap Diambil', surface: 'kitchen' });
  });

  await test.step('end: collected, receipt', async () => {
    await dapur.page.getByRole('button', { name: new RegExp(`^Tandai Diambil, ${code},`) }).click();
    await passHold(pm.api);
    await phone.page.waitForTimeout(1000);
    await capture(phone.page, 'c6-completed', { screen: 'C6', title: 'Collected: the end of the journey', surface: 'customer', qrShown: true });
    await tv.page.waitForTimeout(500);
    await capture(tv.page, 'd1-tv-after-collected', { screen: 'D1', title: 'TV after the code was collected', surface: 'tv' }, { targets: false });
    const tvHtml = await tv.page.content();
    for (const canary of ['ZXNICK481', 'ZXNOTE482', 'Rp']) expect.soft(tvHtml, `D6: no ${canary} on the TV`).not.toContain(canary);
    await phone.page.getByRole('link', { name: 'Lihat Struk' }).click();
    await phone.page.waitForURL(/\/r\//);
    await capture(phone.page, 'c9-receipt', { screen: 'C9', title: 'Receipt on the phone', surface: 'customer', fullPage: true, qrShown: true });
    const receiptHtml = await phone.page.content();
    expect.soft(receiptHtml, 'C9: no nickname').not.toContain('ZXNICK481');
    expect.soft(receiptHtml, 'C9: no note').not.toContain('ZXNOTE482');
    await phone.page.emulateMedia({ media: 'print' });
    await phone.page.setViewportSize({ width: 219, height: 800 });
    await capture(phone.page, 'c9-receipt-print-58mm', { screen: 'C9', title: 'Receipt, print media at 58 mm (219 CSS px)', surface: 'customer', fullPage: true, qrShown: true }, { targets: false });
  });
});

test('C5 cash bill and S2 cashier from lookup to payment, outcomes and recreate', async ({ browser }) => {
  const created = await pm.api.placeOrder({
    tableToken: tableToken(pm.fixtures, 2),
    payment: 'cash',
    lines: [{ item: 'Mie Goreng Pedas', options: ['Level 1'] }, { item: 'Es Teh Manis' }],
  });
  const bill = created.order.bill!;
  const phone = await phoneAt(browser, `/pesanan/${created.public_token}`);
  const kasir = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.cashier);
  recordNetwork(kasir.page);
  const scan = kasir.page.getByRole('textbox', { name: 'Pindai atau ketik kode tagihan' });

  await test.step('C5 on the phone', async () => {
    expect.soft(bill.display_code, 'Miller: bill code in two chunks of three, no 0 1 I L O (3.5)').toMatch(/^[2-9A-HJKMNP-Z]{3}-[2-9A-HJKMNP-Z]{3}$/);
    // c5.code_aria: the spelled code reaches screen readers. The build uses a visually hidden span
    // next to an aria-hidden visible code instead of an aria-label attribute (same accessible text;
    // ARIA 1.2 prohibits aria-label on a generic span). Either form passes.
    const spelled = `Kode tagihan ${bill.code.split('').join(' ')}`;
    const asLabel = await phone.page.locator(`[aria-label="${spelled}"]`).count();
    const asText = await phone.page.getByText(spelled, { exact: true }).count();
    expect.soft(asLabel + asText, `C5 AC c5.code_aria: "${spelled}" in the accessibility tree`).toBeGreaterThan(0);
    const selectable = await phone.page.locator('[data-identifier="bill"] [aria-hidden="true"]').first().evaluate((e) => getComputedStyle(e).userSelect).catch(() => 'missing');
    expect.soft(selectable, 'C5 AC: the code text is selectable').not.toBe('none');
    await expect.soft(phone.page.locator('img[src$="/bill.svg"]')).toBeVisible();
    expect.soft(await visibleText(phone.page), 'C5: deadline as a clock time').toMatch(/Berlaku sampai pukul \d{2}\.\d{2}/);
    await capture(phone.page, 'c5-cash-bill', { screen: 'C5', title: `Cash bill code ${bill.display_code}`, surface: 'customer', notes: [`c5.code_aria: aria-label ${asLabel}, sr-only text ${asText}; user-select ${selectable}`] });
    await capture(phone.page, 'c5-cash-bill-full', { screen: 'C5', title: 'Cash bill, full page', surface: 'customer', fullPage: true });
    await phone.page.setViewportSize({ width: 320, height: 800 });
    await capture(phone.page, 'c5-cash-bill-320', { screen: 'C5', title: 'Cash bill at 320 px', surface: 'customer' });
    await phone.page.setViewportSize({ width: 360, height: 800 });
  });

  await test.step('S2: pending list, scanner burst, bill panel', async () => {
    await kasir.page.goto('/staff/kasir');
    await expect(kasir.page.getByText(bill.display_code).first()).toBeVisible();
    await capture(kasir.page, 's2-pending', { screen: 'S2', title: 'Kasir with one pending cash bill', surface: 'staff' });
    await scan.focus();
    await timeWall('s2-lookup', 'scanner burst (PM- payload, Enter twice) until the bill panel shows the confirm button', async () => {
      await kasir.page.keyboard.type(bill.qr_payload, { delay: 5 });
      await kasir.page.keyboard.press('Enter');
      await kasir.page.keyboard.press('Enter');
    }, () => expect(kasir.page.getByRole('button', { name: /^Konfirmasi Tunai · Rp20\.000$/ })).toBeVisible());
    const focused = await kasir.page.evaluate(() => {
      const el = document.activeElement as HTMLInputElement | null;
      return el?.labels?.[0]?.innerText ?? el?.getAttribute('aria-label') ?? '';
    });
    expect.soft(focused, 'S2: after lookup focus goes to "Uang diterima"').toContain('Uang diterima');
    await capture(kasir.page, 's2-bill-panel', { screen: 'S2', title: 'Bill panel after the scan', surface: 'staff' });
  });

  await test.step('S2: tile, change, confirm, success (peak and end for the cashier)', async () => {
    // rerun-1 test fix: 06 SEC-32 (MUST): "Konfirmasi Tunai" ignores activation within 700 ms after a
    // scanner-speed burst. With the captures above taking about 40 ms each, the tap landed 0.62 s
    // after the scan and was ignored by design; a cashier never taps that fast after a scan.
    await kasir.page.waitForTimeout(750);
    const tile = kasir.page.getByRole('button', { name: /^Rp50\.000$/ }).first();
    await timeInPage(kasir.page, 's2-tile', 'tap the Rp50.000 tile until "Kembalian Rp30.000" shows', tile, { selector: '[data-change]', text: 'Rp30.000' });
    await capture(kasir.page, 's2-bill-change', { screen: 'S2', title: 'Rp50.000 received, change Rp30.000', surface: 'staff' });
    const confirm = kasir.page.getByRole('button', { name: /^Konfirmasi Tunai · Rp20\.000$/ });
    await timeInPage(kasir.page, 's2-confirm', 'tap "Konfirmasi Tunai" until the success panel shows', confirm, { selector: '[data-success]' });
    await expect.soft(kasir.page.getByRole('button', { name: 'Tagihan Berikutnya' })).toBeVisible();
    await capture(kasir.page, 's2-success', { screen: 'S2', title: 'Success panel: queue code, change, receipt QR', surface: 'staff' });
    await expect.soft(phone.page.getByText(/[AQ]-\d{3}/).filter({ visible: true }).first(), 'C5 to C6: the phone shows the queue code').toBeVisible({ timeout: 5_000 });
    await capture(phone.page, 'c6-after-cash', { screen: 'C5/C6', title: 'Phone after the cashier confirmed the cash', surface: 'customer' });
    await kasir.page.getByRole('button', { name: 'Tagihan Berikutnya' }).click();
    const back = await kasir.page.evaluate(() => (document.activeElement as HTMLInputElement | null)?.labels?.[0]?.innerText ?? '');
    expect.soft(back, 'S2: "Tagihan Berikutnya" puts focus back on the scanner input').toContain('Pindai atau ketik kode tagihan');
  });

  await test.step('S2: lookup outcomes', async () => {
    const lookup = async (input: string, id: string, title: string, expected?: string) => {
      await scan.fill('');
      await scan.focus();
      await kasir.page.keyboard.type(input, { delay: 5 });
      await kasir.page.keyboard.press('Enter');
      await kasir.page.waitForTimeout(700);
      if (expected) await expect.soft(kasir.page.getByText(expected, { exact: false }).first(), `${id}: ${expected}`).toBeVisible();
      await capture(kasir.page, id, { screen: 'S2', title, surface: 'staff' });
    };
    await lookup(bill.code, 's2-lookup-paid', 'Lookup of a bill that is already paid (C-11)', `Tagihan ${bill.display_code} sudah lunas`);
    // 10.2 S2 "Ini QR meja {label}, bukan kode tagihan." with the label "Meja 3"; the build drops the
    // doubled word ("Ini QR Meja 3, bukan kode tagihan."), so the check is case-insensitive on the rest
    await lookup(`${pm.server.url}/q/${tableToken(pm.fixtures, 3)}`, 's2-lookup-table-qr', 'Lookup of a table QR');
    await expect.soft(kasir.page.getByText(/Ini QR (meja )?Meja 3, bukan kode tagihan\./i).first(), 'S2: table QR outcome').toBeVisible();
    await lookup(`${pm.server.url}/r/${created.public_token}`, 's2-lookup-receipt-qr', 'Lookup of a receipt QR', 'Ini QR struk pesanan');
    await lookup('ZZZ-ZZZ', 's2-lookup-not-found', 'Lookup of an unknown code');
  });

  await test.step('S2: cancel a bill (dialog with optional reason)', async () => {
    const other = await pm.api.placeOrder({ tableToken: tableToken(pm.fixtures, 6), payment: 'cash', lines: [{ item: 'Air Mineral' }] });
    await scan.fill('');
    await scan.focus();
    await kasir.page.keyboard.type(other.order.bill!.code, { delay: 5 });
    await kasir.page.keyboard.press('Enter');
    await expect(kasir.page.getByRole('button', { name: /^Konfirmasi Tunai/ })).toBeVisible();
    await kasir.page.getByRole('button', { name: 'Batalkan Tagihan' }).first().click();
    await kasir.page.waitForTimeout(300);
    await capture(kasir.page, 's2-cancel-dialog', { screen: 'S2', title: '"Batalkan Tagihan" dialog', surface: 'staff' });
    await kasir.page.keyboard.press('Escape');
  });

  await test.step('C-12 expired bill, "Buat Ulang Tagihan", phone follows replaced_by', async () => {
    const late = await pm.api.placeOrder({ tableToken: tableToken(pm.fixtures, 4), payment: 'cash', lines: [{ item: 'Air Mineral' }] });
    await pm.api.advanceClock({ minutes: 31 });
    await pm.api.runJobs();
    const phone2 = await phoneAt(browser, `/pesanan/${late.public_token}`);
    await capture(phone2.page, 'c7-cash-expired', { screen: 'C7', title: 'final-cash-expired on the phone', surface: 'customer' });
    const kasir2 = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.cashier);
    await kasir2.page.goto('/staff/kasir');
    const scan2 = kasir2.page.getByRole('textbox', { name: 'Pindai atau ketik kode tagihan' });
    await scan2.focus();
    await kasir2.page.keyboard.type(late.order.bill!.code, { delay: 5 });
    await kasir2.page.keyboard.press('Enter');
    await expect.soft(kasir2.page.getByText(`Tagihan ${late.order.bill!.display_code} kedaluwarsa pukul`, { exact: false }).first()).toBeVisible();
    await capture(kasir2.page, 's2-lookup-expired', { screen: 'S2', title: 'C-12 expired bill with "Buat Ulang Tagihan"', surface: 'staff' });
    await kasir2.page.getByRole('button', { name: 'Buat Ulang Tagihan' }).first().click();
    await kasir2.page.waitForTimeout(800);
    await capture(kasir2.page, 's2-recreate', { screen: 'S2', title: 'After "Buat Ulang Tagihan"', surface: 'staff' });
    const confirmRecreate = kasir2.page.getByRole('dialog').getByRole('button', { name: /Buat Ulang Tagihan|Buat Tagihan Baru/ });
    if (await confirmRecreate.count()) {
      await confirmRecreate.first().click();
      await kasir2.page.waitForTimeout(800);
      await capture(kasir2.page, 's2-recreated', { screen: 'S2', title: 'New bill after recreate', surface: 'staff' });
    }
    await expect.soft(phone2.page.getByText('Kasir membuat tagihan baru untuk pesananmu.')).toBeVisible({ timeout: 5_000 });
    await capture(phone2.page, 'c5-replaced', { screen: 'C5', title: 'Old bill page after the cashier recreated it', surface: 'customer' });
  });
});

test('C7 final and exception states on the phone, and the S2 late-payment alert', async ({ browser }) => {
  const t = (n: number) => tableToken(pm.fixtures, n);
  // each step orders from its own customer device: a device may hold 3 unpaid orders (4.5)
  const devices: PmApi[] = [];
  const device = async () => {
    const d = await PmApi.open(pm.server);
    devices.push(d);
    return d;
  };
  test.info().annotations.push({ type: 'devices', description: 'one PmApi device per C7 step' });
  const C06 = 'Waktu bayar QRIS habis. Pesanan belum masuk dapur. Kalau saldomu sempat terpotong, tunjukkan halaman ini ke kasir agar dicek.';
  const C09 = 'Pembayaran QRIS masuk setelah pesanan dibatalkan. Uangmu tercatat dan akan dikembalikan. Tunjukkan halaman ini ke kasir.';

  await test.step('final-cancelled by the customer (confirm dialog)', async () => {
    const api = await device();
    await api.resetLimits();
    const o = await api.placeOrder({ tableToken: t(1), payment: 'qris', lines: [{ item: 'Tahu Crispy' }] });
    const phone = await phoneAt(browser, `/pesanan/${o.public_token}`);
    await phone.page.getByRole('button', { name: 'Batalkan Pesanan' }).first().click();
    await capture(phone.page, 'c4-cancel-confirm', { screen: 'C4', title: 'Cancel confirm dialog', surface: 'customer', qrShown: true });
    await phone.page.getByRole('dialog').getByRole('button', { name: /Batalkan Pesanan/ }).click();
    await phone.page.waitForTimeout(800);
    // 10.1 C7 names the reorder "Pesan Lagi" and the menu link "Kembali ke Menu"; the 02 C7 state
    // table (binding copy keys) names them "Pesan Ulang Menu Ini" and "Lihat Menu" (02 C6 uses
    // "Pesan Lagi" for a new order with an empty cart). The check is the one-tap recovery itself.
    const reorder = phone.page.getByRole('button', { name: /^(Pesan Ulang Menu Ini|Pesan Lagi)$/ });
    const toMenu = phone.page.getByRole('link', { name: /^(Lihat Menu|Kembali ke Menu)$/ });
    await expect.soft(reorder.first(), 'C7: one-tap reorder').toBeVisible();
    await expect.soft(toMenu.first(), 'C7: back to the menu').toBeVisible();
    const labels = [await reorder.first().textContent().catch(() => null), await toMenu.first().textContent().catch(() => null)];
    await capture(phone.page, 'c7-cancelled', { screen: 'C7', title: 'final-cancelled', surface: 'customer', qrShown: true, notes: [`recovery labels: ${JSON.stringify(labels)}`] });
  });

  await test.step('final-payment-failed (demo fail)', async () => {
    const api = await device();
    await api.resetLimits();
    const o = await api.placeOrder({ tableToken: t(1), payment: 'qris', lines: [{ item: 'Tahu Crispy' }] });
    const phone = await phoneAt(browser, `/pesanan/${o.public_token}`);
    await phone.page.getByRole('button', { name: 'Simulasikan Gagal' }).click();
    await phone.page.waitForTimeout(1000);
    await capture(phone.page, 'c7-payment-failed', { screen: 'C7', title: 'final-payment-failed after a failed QRIS', surface: 'customer', qrShown: true });
  });

  await test.step('C4 "Bayar di Kasir": the QR goes at once and C5 shows the QRIS-disabled notice', async () => {
    const api = await device();
    await api.resetLimits();
    const o = await api.placeOrder({ tableToken: t(2), payment: 'qris', lines: [{ item: 'Tahu Crispy' }] });
    const phone = await phoneAt(browser, `/pesanan/${o.public_token}`);
    await expect(phone.page.locator('img[src$="/qris.png"]')).toBeVisible();
    await phone.page.getByRole('button', { name: 'Bayar di Kasir' }).first().click();
    const dlg = phone.page.getByRole('dialog');
    if (await dlg.count()) {
      await capture(phone.page, 'c4-switch-confirm', { screen: 'C4', title: '"Bayar di Kasir" confirm', surface: 'customer', qrShown: true });
      await dlg.getByRole('button', { name: 'Ganti ke Tunai' }).click();
    }
    await expect.soft(phone.page.locator('img[src$="/qris.png"]'), 'C4 AC: the QR disappears after switching to cash').toHaveCount(0);
    await expect.soft(phone.page.locator('img[src$="/bill.svg"]'), 'C4 to C5: the same document shows the cash bill').toBeVisible();
    // 7.4 step 4: the "QRIS sebelumnya sudah dinonaktifkan" line belongs to the gateway-unreachable
    // case (expire_pending); the simulator's expire succeeds, so it is not expected here
    await capture(phone.page, 'c5-after-switch', { screen: 'C5', title: 'Cash bill after "Bayar di Kasir" (QR gone)', surface: 'customer', qrShown: true });
  });

  await test.step('final-late-payment (C-09) on the phone and the alert on Kasir', async () => {
    const late = await latePaymentOrder();
    await saveJson(GROUP, 'late-payment-tries', late.tries);
    const phone = await phoneAt(browser, `/pesanan/${late.token}`);
    // C-09 is rendered as a title sentence and a body paragraph (pos_ui::copy::split_message)
    await expect.soft(phone.page.locator('main'), 'C7 final-late-payment: C-09').toContainText(C09, { useInnerText: true, timeout: 10_000 });
    await capture(phone.page, 'c7-late-payment', { screen: 'C7', title: 'final-late-payment with C-09', surface: 'customer', qrShown: true, fullPage: true, notes: [`tries: ${late.tries.length}`] });
    const proof = phone.page.locator('summary', { hasText: 'Tampilkan Bukti Bayar' });
    await expect.soft(proof, 'C7: "Tampilkan Bukti Bayar" (amount, time, payment_ref)').toHaveCount(1);
    if (await proof.count()) {
      await proof.first().click();
      await phone.page.waitForTimeout(300);
      await capture(phone.page, 'c7-late-payment-proof', { screen: 'C7', title: '"Tampilkan Bukti Bayar" (amount, time, ref)', surface: 'customer', qrShown: true });
    }
    const kasir = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.cashier);
    await kasir.page.goto('/staff/kasir');
    await expect.soft(kasir.page.getByText('Pembayaran QRIS terlambat', { exact: false }).first(), 'S2 alerts banner').toBeVisible();
    await capture(kasir.page, 's2-alert-late-payment', { screen: 'S2', title: 'Kasir with the late-payment alert banner', surface: 'staff' });
  });

  await test.step('final-voided with refund pending, then refunded', async () => {
    const paid = await paidOrder(await device(), 1, [{ item: 'Tahu Crispy' }]);
    const phone = await phoneAt(browser, `/pesanan/${paid.public_token}`);
    const owner = await staff(browser);
    const kitchen = await staff(browser, DEMO_STAFF.kitchen);
    const ticket = await ticketId(kitchen, paid.queue_code!);
    const voidRes = await owner.post<{ refund: { payment_id: string } | null }>(`/api/admin/orders/${ticket.id}/void`, {
      reason: 'Salah input menu',
      step_up_pin: DEMO_STAFF.owner.pin,
      refund: 'gateway_dashboard',
    }, { idempotencyKey: true });
    await phone.page.waitForTimeout(1200);
    await capture(phone.page, 'c7-voided', { screen: 'C7', title: 'final-voided, refund pending', surface: 'customer', qrShown: true });
    expect.soft(voidRes.refund, 'the void of a paid QRIS order records a pending refund').not.toBeNull();
    if (voidRes.refund) {
      const marked = await owner.post<{ status: string; refunded_at: number | null }>(`/api/admin/payments/${voidRes.refund.payment_id}/mark-refunded`, { method: 'gateway_dashboard' });
      // 13.2 scenario 6 and 10.1 C6: the open page follows the refund ("Uang sudah dikembalikan pukul {jam}")
      const live = await phone.page.getByText(/Uang sudah dikembalikan pukul/).first().waitFor({ timeout: 5_000 }).then(() => true, () => false);
      await capture(phone.page, 'c7-voided-refunded', { screen: 'C7', title: `final-voided 5 s after the owner marked the refund (${live ? 'updated' : 'not updated'})`, surface: 'customer', qrShown: true });
      const api = await pm.api.order(paid.public_token);
      await phone.page.reload();
      const afterReload = await phone.page.getByText(/Uang sudah dikembalikan pukul/).count();
      await capture(phone.page, 'c7-voided-refunded-reload', { screen: 'C7', title: 'final-voided after a reload', surface: 'customer', qrShown: true });
      await saveJson(GROUP, 'c7-voided-refund', {
        marked,
        liveUpdateWithin5s: live,
        shownAfterReload: afterReload > 0,
        snapshot: { status: api.status, payment_status: api.payment_status, version: (api as unknown as { version?: number }).version, refund: (api as unknown as { refund?: unknown }).refund },
      });
      expect.soft(live, 'C7: the open page shows "Uang sudah dikembalikan pukul {jam}" after "Tandai Sudah Dikembalikan" (13.2 scenario 6)').toBe(true);
    }
  });

  await test.step('final-qris-expired (C-06 exactly) and "Buat QRIS Baru"', async () => {
    const api = await device();
    await api.resetLimits();
    const o = await api.placeOrder({ tableToken: t(1), payment: 'qris', lines: [{ item: 'Tahu Crispy' }] });
    const phone = await phoneAt(browser, `/pesanan/${o.public_token}`);
    await expect(phone.page.locator('img[src$="/qris.png"]')).toBeVisible();
    await pm.api.advanceClock({ minutes: 17 });
    await pm.api.runJobs();
    await phone.page.waitForTimeout(1500);
    await expect.soft(phone.page.getByText(C06, { exact: false }), 'C-06 exactly').toBeVisible({ timeout: 10_000 });
    await expect.soft(phone.page.getByRole('button', { name: 'Buat QRIS Baru' })).toBeVisible();
    await capture(phone.page, 'c7-qris-expired', { screen: 'C7', title: 'final-qris-expired (C-06)', surface: 'customer', qrShown: true });
    await phone.page.getByRole('button', { name: 'Buat QRIS Baru' }).click();
    await phone.page.waitForTimeout(1500);
    await capture(phone.page, 'c7-qris-renewed', { screen: 'C4', title: 'After "Buat QRIS Baru"', surface: 'customer', qrShown: true });
  });
  for (const d of devices) await d.dispose();
});

test('C8 riwayat and the offline page on the phone', async ({ browser }) => {
  const phone = await phoneAt(browser, `/q/${tableToken(pm.fixtures, 10)}`);
  const page = phone.page;
  await page.getByRole('button', { name: 'Tambah Air Mineral' }).click();
  await page.getByRole('link', { name: /Lihat Keranjang/ }).click();
  await page.getByRole('radio', { name: /^Tunai/ }).check();
  await page.getByRole('button', { name: /^Dapatkan Kode Tagihan/ }).click();
  await page.waitForURL(/\/pesanan\//);

  await test.step('C8 riwayat online', async () => {
    await page.goto('/riwayat');
    await page.waitForTimeout(1200);
    await capture(page, 'c8-riwayat', { screen: 'C8', title: 'Riwayat with one entry (online, status chip)', surface: 'customer' });
    await page.getByRole('button', { name: 'Hapus Riwayat di HP Ini' }).click();
    await capture(page, 'c8-clear-confirm', { screen: 'C8', title: 'Clear history confirm (C-29)', surface: 'customer' });
    await page.keyboard.press('Escape');
  });

  await test.step('offline page', async () => {
    await page.goto(`/q/${tableToken(pm.fixtures, 10)}`);
    await page.waitForTimeout(1500);
    await phone.context.setOffline(true);
    const served = await page.goto(`/q/${tableToken(pm.fixtures, 10)}`).then(() => true, () => false);
    if (served) {
      await capture(page, 'c8-offline', { screen: 'C8/offline', title: 'Navigation while offline (service worker /offline)', surface: 'customer' });
    }
    await phone.context.setOffline(false);
    if (!served) {
      await page.goto('/offline');
      await capture(page, 'c8-offline', { screen: 'C8/offline', title: '/offline opened directly (the worker did not serve it offline)', surface: 'customer', notes: ['offline navigation failed in headless Chrome; page opened online'] });
    }
  });
});

// ---------------------------------------------------------------------------------------------
// Staff and admin (pos-web-staff, pos-web-admin)
// ---------------------------------------------------------------------------------------------

test('S0 login and S1 shell: errors, lockout, user menu, connection banner, idle lock, revoked session', async ({ browser }) => {
  const names: string[] = [];
  for (const who of [DEMO_STAFF.owner, DEMO_STAFF.cashier, DEMO_STAFF.kitchen]) {
    const d = await openDevice(browser, 'cashier', pm.server);
    const s = await loginStaff(d.context, pm.server, who);
    names.push((s.login.staff as unknown as { display_name: string }).display_name);
  }
  const device = await openDevice(browser, 'cashier', pm.server);
  recordNetwork(device.page);
  const page = device.page;

  await test.step('S0 login page has no staff names', async () => {
    await page.goto('/staff/login');
    const html = await page.content();
    for (const n of names) expect.soft(html, `S0 AC: no staff name "${n}" in the login HTML`).not.toContain(n);
    await capture(page, 's0-login', { screen: 'S0', title: 'Masuk Staf (two outlets: outlet select)', surface: 'login' });
  });

  const fill = async (code: string, pin: string) => {
    await page.getByRole('combobox', { name: 'Outlet' }).selectOption({ label: 'Kantin Demo' }).catch(() => undefined);
    await page.getByRole('textbox', { name: 'Kode staf' }).fill(code);
    await page.getByRole('textbox', { name: /PIN/ }).fill(pin);
    await page.getByRole('button', { name: 'Masuk' }).click();
    await page.waitForTimeout(700);
  };

  await test.step('S0 errors: wrong PIN (C-15), lockout (C-16)', async () => {
    await fill('KASIR2A', '000000');
    await expect.soft(page.getByText('PIN salah.', { exact: false }).first()).toBeVisible();
    await capture(page, 's0-pin-invalid', { screen: 'S0', title: 'Wrong PIN (C-15)', surface: 'login' });
    await fill('KASIR2A', '000001');
    await fill('KASIR2A', '000002');
    await expect.soft(page.getByText('Kode KASIR2A dikunci 5 menit', { exact: false }).first()).toBeVisible();
    await capture(page, 's0-locked', { screen: 'S0', title: 'Code locked after 3 wrong PINs (C-16)', surface: 'login' });
  });

  await test.step('S0 at phone width', async () => {
    const phone = await openDevice(browser, 'phone', pm.server);
    await phone.page.goto('/staff/login');
    await capture(phone.page, 's0-login-phone', { screen: 'S0', title: 'Masuk Staf at 360 px', surface: 'login' });
  });

  await test.step('S0 to S1: sign in with the keypad, shell and user menu', async () => {
    await page.goto('/staff/login');
    await page.getByRole('combobox', { name: 'Outlet' }).selectOption({ label: 'Kantin Demo' }).catch(() => undefined);
    await page.getByRole('textbox', { name: 'Kode staf' }).fill('KASIR');
    for (const d of '222222') await page.getByRole('group', { name: 'Papan angka PIN' }).getByRole('button', { name: d, exact: true }).click();
    await timeWall('s0-login', 'tap "Masuk" until the Kasir page heading shows', () => page.getByRole('button', { name: 'Masuk' }).click(), () =>
      expect(page.getByRole('heading', { level: 1, name: 'Kasir' })).toBeVisible(),
    );
    await capture(page, 's1-kasir-shell', { screen: 'S1', title: 'Shell: nav rail, top bar, Kasir tab', surface: 'staff' });
    await page.locator('[data-user-menu] > summary').click();
    await page.waitForTimeout(300);
    await capture(page, 's1-user-menu', { screen: 'S1', title: 'User menu (Ganti PIN, device prefs, Keluar)', surface: 'staff' });
    await page.keyboard.press('Escape');
  });

  await test.step('S1 connection banner C-25 (staff: after 3 s)', async () => {
    await device.context.setOffline(true);
    await page.waitForTimeout(4_500);
    await expect.soft(page.getByText('Menyambungkan ulang.', { exact: false }).first(), 'S1: C-25 after 3 s').toBeVisible();
    await capture(page, 's1-reconnecting', { screen: 'S1', title: 'Kasir 4.5 s after the network dropped (C-25)', surface: 'staff' });
    await device.context.setOffline(false);
    await page.waitForTimeout(2_000);
  });

  await test.step('S1 idle lock after 15 min, then unlock', async () => {
    const locked = await openDevice(browser, 'cashier', pm.server);
    await installClock(locked.page, pm.api);
    await loginStaff(locked.context, pm.server, DEMO_STAFF.cashier);
    await locked.page.goto('/staff/kasir');
    await advanceClocks(pm.api, [locked.page], { minutes: 16 });
    await expect.soft(locked.page.getByText('Layar dikunci').first()).toBeVisible();
    await capture(locked.page, 's1-idle-lock', { screen: 'S1', title: 'Idle lock overlay (C-18)', surface: 'staff' });
    const pin = locked.page.getByRole('dialog').getByRole('textbox').first();
    if (await pin.count()) {
      await pin.fill(DEMO_STAFF.cashier.pin);
      await locked.page.getByRole('dialog').getByRole('button', { name: /Buka dengan PIN/ }).click();
      await locked.page.waitForTimeout(800);
      await capture(locked.page, 's1-unlocked', { screen: 'S1', title: 'After unlocking with the PIN', surface: 'staff' });
    }
  });

  await test.step('S1 session revoked by the owner (C-19, "Masuk Lagi")', async () => {
    const owner = await staff(browser);
    const res = await owner.raw('POST', '/api/admin/sessions/revoke-all', { step_up_pin: DEMO_STAFF.owner.pin });
    expect.soft(res.status(), 'owner "Keluarkan Semua Perangkat"').toBe(204);
    await expect.soft(page.getByRole('link', { name: 'Masuk Lagi' }).or(page.getByRole('button', { name: 'Masuk Lagi' })).first(), 'S1: C-19 with "Masuk Lagi"').toBeVisible({ timeout: 10_000 });
    await capture(page, 's1-session-revoked', { screen: 'S1', title: 'Session ended (revoked) overlay with "Masuk Lagi"', surface: 'staff' });
  });
});

test('S3 counter takeaway: catalog, options, cash and QRIS with "Terima Tunai Saja"', async ({ browser }) => {
  const kasir = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.cashier);
  recordNetwork(kasir.page);
  const page = kasir.page;
  await page.goto('/staff/kasir?tab=bungkus');
  await capture(page, 's3-catalog', { screen: 'S3', title: 'Pesanan Bungkus: catalog and empty cart', surface: 'staff' });

  await test.step('item with options, cart, cash', async () => {
    await page.getByRole('button', { name: /Mie Goreng Pedas/ }).first().click();
    await page.waitForTimeout(300);
    await capture(page, 's3-options', { screen: 'S3', title: 'Item options dialog', surface: 'staff' });
    await page.getByRole('dialog').getByRole('radio', { name: /Level 1/ }).check();
    await page.getByRole('dialog').getByRole('button', { name: /Tambah/ }).last().click();
    await page.getByRole('button', { name: /Tahu Crispy/ }).first().click();
    await page.waitForTimeout(300);
    await capture(page, 's3-cart', { screen: 'S3', title: 'Cart with two lines', surface: 'staff' });
    expect.soft(await page.getByRole('radio', { name: /Makan di/ }).count(), 'S3 AC: counter orders never ask for dine-in (D-30)').toBe(0);
    await page.getByRole('radio', { name: /^Tunai/ }).check();
    await page.getByRole('button', { name: 'Uang Pas' }).click();
    await capture(page, 's3-cash-ready', { screen: 'S3', title: 'Cash chosen, exact amount tile tapped', surface: 'staff' });
    const pay = page.getByRole('button', { name: /^Buat Pesanan dan Terima Tunai · Rp/ });
    await expect(pay).toBeEnabled();
    await timeInPage(page, 's3-cash', 'tap "Buat Pesanan dan Terima Tunai" until the success panel shows', pay, { selector: '[data-success-bungkus]' });
    await page.waitForTimeout(300);
    await capture(page, 's3-success', { screen: 'S3', title: 'Counter cash success panel', surface: 'staff' });
  });

  await test.step('QRIS on the cashier screen, then "Terima Tunai Saja"', async () => {
    await page.goto('/staff/kasir?tab=bungkus');
    await page.getByRole('button', { name: /Kopi Susu/ }).first().click();
    const dlg = page.getByRole('dialog');
    if (await dlg.count()) await dlg.getByRole('button', { name: /Tambah/ }).last().click();
    await page.getByRole('radio', { name: /^QRIS/ }).check();
    await page.getByRole('button', { name: /^Tampilkan QRIS · Rp/ }).click();
    await page.waitForTimeout(1200);
    await capture(page, 's3-qris-panel', { screen: 'S3', title: 'QRIS shown on the cashier screen for the buyer', surface: 'staff', qrShown: true });
    await page.getByRole('button', { name: 'Terima Tunai Saja' }).click();
    await page.waitForTimeout(500);
    await capture(page, 's3-switch-cash', { screen: 'S3', title: '"Terima Tunai Saja": amount entry', surface: 'staff', qrShown: true });
  });
});

test('S4 kitchen board: columns, undo, overflow, availability, void, SLA, light theme, portrait', async ({ browser }) => {
  const orders: OrderSnapshot[] = [];
  for (const [n, item] of [[1, 'Mie Kuah Ayam'], [3, 'Nasi Ayam Geprek'], [4, 'Kentang Goreng'], [6, 'Jeruk Peras']] as const) {
    orders.push(await paidOrder(pm.api, n, [{ item, options: item === 'Mie Kuah Ayam' || item === 'Nasi Ayam Geprek' ? ['Level 0'] : undefined }]));
  }
  const dapur = await openDevice(browser, 'kitchen', pm.server);
  await installClock(dapur.page, pm.api);
  const session = await loginStaff(dapur.context, pm.server, DEMO_STAFF.kitchen);
  recordNetwork(dapur.page);
  const page = dapur.page;
  await page.goto('/staff/antrean');
  await expect(page.getByText(orders[0].queue_code!).first()).toBeVisible();
  await capture(page, 's4-board-dark', { screen: 'S4', title: 'Board, dark default, four tickets in Antre, sound gate', surface: 'kitchen' });
  const html = await page.content();
  expect.soft(html, 'S4 AC: no money amount anywhere on the board').not.toMatch(/Rp\s?\d/);

  await test.step('move tickets through the columns', async () => {
    for (const o of orders.slice(0, 2)) {
      const id = (await ticketId(session, o.queue_code!)).id;
      await session.post(`/api/staff/orders/${id}/transition`, { expected: 'queued', to: 'preparing' });
    }
    const readyId = (await ticketId(session, orders[0].queue_code!)).id;
    await session.post(`/api/staff/orders/${readyId}/transition`, { expected: 'preparing', to: 'ready' });
    await passHold(pm.api);
    await page.waitForTimeout(800);
    await capture(page, 's4-board-columns', { screen: 'S4', title: 'Board with tickets in all three columns', surface: 'kitchen' });
  });

  await test.step('overflow menu and drawers', async () => {
    const more = page.getByRole('button', { name: /Lainnya|Aksi lain|Menu tiket/ }).first();
    if (await more.count()) {
      await more.click();
      await capture(page, 's4-overflow', { screen: 'S4', title: 'Ticket overflow menu (Kembalikan, Panggil Ulang)', surface: 'kitchen' });
      await page.keyboard.press('Escape');
    }
    // rerun-1 test fix: once the test clock passes the outlet's midnight, the 10.2 S4 new-day
    // reminder ("{n} menu masih Habis sejak kemarin. Periksa lagi?") adds a second "Atur
    // Ketersediaan" button for the same drawer; the header button comes first.
    await page.getByRole('button', { name: /Atur Ketersediaan/ }).first().click();
    await page.waitForTimeout(300);
    await capture(page, 's4-availability', { screen: 'S4', title: '"Atur Ketersediaan" drawer', surface: 'kitchen' });
    // 13.4 axe on the drawer, and what a duplicated switch id does to names and label clicks
    const v = await axeViolations(page, { include: ['#kb-availability'] });
    await saveJson(GROUP, 's4-availability-axe', v);
    expect.soft(v, `S4 availability drawer: axe serious or critical (13.4)\n${formatViolations(v)}`).toEqual([]);
    const probe = await page.evaluate(() => {
      const ids = Array.from(document.querySelectorAll('#kb-availability input[role="switch"]')).map((i) => i.id);
      const dup = ids.find((id, i) => ids.indexOf(id) !== i);
      if (!dup) return { dup: null as string | null, copies: 0, unnamed: 0 };
      const copies = Array.from(document.querySelectorAll(`#kb-availability input[id="${dup}"]`)) as HTMLInputElement[];
      const unnamed = Array.from(document.querySelectorAll('#kb-availability input[role="switch"]')).filter((i) => (i as HTMLInputElement).labels?.length === 0).length;
      return { dup, copies: copies.length, unnamed };
    });
    test.info().annotations.push({ type: 's4-availability-duplicate-ids', description: JSON.stringify(probe) });
    await saveJson(GROUP, 's4-availability-duplicate-ids', probe);
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Baru Selesai' }).click();
    await page.waitForTimeout(300);
    await capture(page, 's4-recent', { screen: 'S4', title: '"Baru Selesai" drawer', surface: 'kitchen' });
    await page.keyboard.press('Escape');
  });

  await test.step('void banner on a ticket', async () => {
    const owner = await staff(browser);
    const id = (await ticketId(session, orders[3].queue_code!)).id;
    await owner.post(`/api/admin/orders/${id}/void`, { reason: 'Pembeli batal', step_up_pin: DEMO_STAFF.owner.pin, refund: 'gateway_dashboard' }, { idempotencyKey: true });
    await page.waitForTimeout(1000);
    await expect.soft(page.getByText('BATAL / VOID: STOP MASAK').first()).toBeVisible();
    await capture(page, 's4-void-banner', { screen: 'S4', title: 'Void banner "BATAL / VOID: STOP MASAK"', surface: 'kitchen' });
  });

  await test.step('SLA bands with time', async () => {
    await advanceClocks(pm.api, [page], { minutes: 9 });
    await capture(page, 's4-sla-warn', { screen: 'S4', title: 'Tickets after 9 min (warn band)', surface: 'kitchen' });
    await advanceClocks(pm.api, [page], { minutes: 4 });
    await capture(page, 's4-sla-critical', { screen: 'S4', title: 'Tickets after 13 min (critical band)', surface: 'kitchen' });
  });

  await test.step('light theme and portrait tablet', async () => {
    await page.locator('[data-user-menu] > summary').click();
    const dark = page.locator('[data-theme-toggle]');
    if (await dark.count()) {
      await dark.first().click();
      await page.keyboard.press('Escape');
      await page.waitForTimeout(400);
      await capture(page, 's4-board-light', { screen: 'S4', title: 'Board in light theme', surface: 'kitchen' });
    }
    await page.setViewportSize({ width: 768, height: 1024 });
    await page.waitForTimeout(400);
    await capture(page, 's4-portrait', { screen: 'S4', title: 'Tablet portrait 768x1024 (tabs with counts)', surface: 'kitchen' });
  });
});

test('S5 to S8 admin screens as owner and manager, light and dark', async ({ browser }) => {
  for (const n of [2, 3]) await paidOrder(pm.api, n, [{ item: 'Nasi Ayam Geprek', options: ['Level 1'] }]);
  const cash = await pm.api.placeOrder({ tableToken: tableToken(pm.fixtures, 5), payment: 'cash', lines: [{ item: 'Es Teh Manis' }] });
  const k = await staff(browser, DEMO_STAFF.cashier);
  const billView = await k.get<{ order_id: string; total: number }>(`/api/staff/bills/${cash.order.bill!.code}`);
  await k.post(`/api/staff/bills/${billView.order_id}/confirm-cash`, { amount_received: 10_000, expected_total: billView.total }, { idempotencyKey: true });
  // one voided QRIS order whose refund is still pending, for "Perlu Pengembalian Uang"
  const toVoid = await paidOrder(pm.api, 4, [{ item: 'Kentang Goreng' }]);
  const kitchen = await staff(browser, DEMO_STAFF.kitchen);
  const ownerApi = await staff(browser);
  await ownerApi.post(`/api/admin/orders/${(await ticketId(kitchen, toVoid.queue_code!)).id}/void`, { reason: 'Salah input menu', step_up_pin: DEMO_STAFF.owner.pin, refund: 'gateway_dashboard' }, { idempotencyKey: true });

  const owner = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.owner);
  recordNetwork(owner.page);
  const page = owner.page;

  await test.step('S5 menu', async () => {
    await page.goto('/staff/menu');
    await capture(page, 's5-menu', { screen: 'S5', title: 'Menu list', surface: 'admin' });
    await capture(page, 's5-menu-full', { screen: 'S5', title: 'Menu list, full page', surface: 'admin', fullPage: true });
    const price = page.getByRole('textbox', { name: /Harga/ }).first();
    if (await price.count()) {
      await price.fill('15.500');
      await page.waitForTimeout(300);
      await expect.soft(page.getByText('Dibaca sebagai Rp15.500').first()).toBeVisible();
      await capture(page, 's5-price-interpretation', { screen: 'S5', title: 'Inline price edit with interpretation line', surface: 'admin' });
      await page.reload();
    }
    await page.goto('/staff/menu/baru');
    await capture(page, 's5-item-form', { screen: 'S5', title: 'New item form', surface: 'admin', fullPage: true });
    await page.goto('/staff/menu/opsi');
    await capture(page, 's5-option-groups', { screen: 'S5', title: 'Option groups', surface: 'admin', fullPage: true });
  });

  await test.step('S6 tables and QR', async () => {
    await page.goto('/staff/meja');
    await capture(page, 's6-meja', { screen: 'S6', title: 'Tables and QR', surface: 'admin' });
    const regen = page.getByRole('button', { name: /Ganti QR/ }).first();
    if (await regen.count()) {
      await regen.click();
      await page.waitForTimeout(300);
      await capture(page, 's6-regenerate-confirm', { screen: 'S6', title: '"Ganti QR" confirm', surface: 'admin' });
      await page.keyboard.press('Escape');
    }
    const bulk = page.getByRole('button', { name: 'Tambah Beberapa Meja' });
    if (await bulk.count()) {
      await bulk.first().click();
      await page.waitForTimeout(300);
      await capture(page, 's6-bulk-add', { screen: 'S6', title: '"Tambah Beberapa Meja" dialog', surface: 'admin' });
      await page.keyboard.press('Escape');
    }
    await page.goto('/staff/meja/cetak');
    // the printed cards are read by customers at the table: customer register (0.3)
    await capture(page, 's6-print-cards', { screen: 'S6', title: 'Printable QR cards (screen)', surface: 'admin', fullPage: true, customerCopy: '[data-sheet]' }, { targets: false });
  });

  await test.step('S7 report, refunds and void dialog', async () => {
    await page.goto('/staff/laporan');
    await capture(page, 's7-laporan', { screen: 'S7', title: 'Daily report (top)', surface: 'admin' });
    await capture(page, 's7-laporan-full', { screen: 'S7', title: 'Daily report, full page (refunds list)', surface: 'admin', fullPage: true });
    await expect.soft(page.getByText('Perlu Pengembalian Uang').first(), 'S7: refunds list').toBeVisible();
    const asTable = page.getByRole('button', { name: /Tampilkan sebagai tabel/ }).or(page.getByRole('switch', { name: /Tampilkan sebagai tabel/ }));
    if (await asTable.count()) {
      await asTable.first().click();
      await capture(page, 's7-chart-table', { screen: 'S7', title: 'Hourly chart as table', surface: 'admin' });
    }
    const mgr = await openStaffDevice(browser, 'cashier', pm.server, { staff_code: 'MANAGERA', pin: '572046', outlet_slug: 'demo' });
    await mgr.page.goto('/staff/laporan');
    // orchestrator closing run (F5): the opener is a link named "Batalkan Pesanan {kode}" (as
    // 15-undo-void-refund), and the block is asserted, so both captures must exist
    const voidLink = mgr.page.getByRole('link', { name: /^Batalkan Pesanan [A-Z]-\d{3,4}$/ }).first();
    await expect(voidLink, 'S7: a paid order offers the void link').toBeVisible();
    const voidName = (await voidLink.getAttribute('aria-label')) ?? '';
    await voidLink.click();
    const voidDialog = mgr.page.getByRole('dialog', { name: voidName });
    await expect(voidDialog).toBeVisible();
    await mgr.page.waitForTimeout(300);
    await capture(mgr.page, 's7-void-dialog', { screen: 'S7', title: 'Void dialog as manager (owner select, PIN)', surface: 'admin' });
    await voidDialog.getByRole('textbox', { name: 'Alasan pembatalan' }).fill('Salah input menu');
    await voidDialog.getByRole('radio', { name: /^Dikembalikan lewat dashboard Midtrans|^Uang tunai dikembalikan/ }).first().check();
    await voidDialog.getByRole('combobox', { name: 'Pemilik yang menyetujui' }).selectOption({ label: 'Pemilik Demo' });
    const voidAnswer = mgr.page.waitForResponse((r) => r.url().endsWith('/void') && r.request().method() === 'POST');
    await voidDialog.getByRole('button', { name: 'Batalkan Pesanan Ini' }).click();
    expect((await voidAnswer).status(), 'no PIN: 403 STEP_UP_REQUIRED').toBe(403);
    await expect(voidDialog.getByText('Membatalkan pesanan yang sudah lunas butuh PIN pemilik.', { exact: false }), 'C-22 without a PIN').toBeVisible();
    await capture(mgr.page, 's7-void-c22', { screen: 'S7', title: 'Void without the owner PIN (C-22)', surface: 'admin' });
    await mgr.page.keyboard.press('Escape');
  });

  await test.step('S8 settings as owner and manager', async () => {
    await page.goto('/staff/pengaturan');
    await capture(page, 's8-settings-owner', { screen: 'S8', title: 'Settings as owner (top)', surface: 'admin' });
    await capture(page, 's8-settings-owner-full', { screen: 'S8', title: 'Settings as owner, full page', surface: 'admin', fullPage: true });
    const mgr = await openStaffDevice(browser, 'cashier', pm.server, { staff_code: 'MANAGERA', pin: '572046', outlet_slug: 'demo' });
    await mgr.page.goto('/staff/pengaturan');
    await capture(mgr.page, 's8-settings-manager', { screen: 'S8', title: 'Settings as manager', surface: 'admin', fullPage: true });
  });

  await test.step('staff dark theme on an admin screen', async () => {
    await page.goto('/staff/laporan');
    await page.locator('[data-user-menu] > summary').click();
    const dark = page.locator('[data-theme-toggle]');
    if (await dark.count()) {
      await dark.first().click();
      await page.keyboard.press('Escape');
      await page.waitForTimeout(400);
      await capture(page, 's7-laporan-dark', { screen: 'S7', title: 'Daily report in dark theme', surface: 'admin' });
      await page.goto('/staff/menu');
      await capture(page, 's5-menu-dark', { screen: 'S5', title: 'Menu list in dark theme', surface: 'admin' });
    }
  });
});

// ---------------------------------------------------------------------------------------------
// Queue TV (pos-web-display)
// ---------------------------------------------------------------------------------------------

test('D1 to D6 queue TV: unlock, idle, busy, overflow, reconnecting, stale, reduced motion, privacy, 3 m model', async ({ browser }) => {
  const tv = await openDevice(browser, 'tv', pm.server);
  const page = tv.page;
  await page.goto(`/tv/${pm.fixtures.outlet_a}`);

  await test.step('D2 unlock bar, then idle without sound', async () => {
    await expect.soft(page.getByText('Ketuk layar untuk mengaktifkan suara', { exact: false })).toBeVisible();
    await expect.soft(page.getByRole('button', { name: 'Aktifkan Suara' })).toBeVisible();
    await expect.soft(page.getByRole('button', { name: 'Lanjut Tanpa Suara' })).toBeVisible();
    await page.waitForTimeout(600);
    await capture(page, 'd2-tv-unlock', { screen: 'D2', title: 'Audio unlock bar', surface: 'tv' }, { targets: false });
    await page.getByRole('button', { name: 'Lanjut Tanpa Suara' }).click();
    await page.waitForTimeout(400);
    const text = await visibleText(page);
    expect.soft(text, 'OA-08 guidance strip').toContain('Ambil pesanan saat nomor antrean dipanggil');
    expect.soft(text, 'D1 guidance strip names "kode tagihan"').toContain('Tunjukkan kode tagihan ke kasir');
    await capture(page, 'd1-tv-idle', { screen: 'D1', title: 'Idle TV without sound', surface: 'tv' }, { targets: false });
  });

  await test.step('D2 sound on (a second TV page)', async () => {
    const loud = await openDevice(browser, 'tv', pm.server);
    await loud.page.goto(`/tv/${pm.fixtures.outlet_a}`);
    await loud.page.getByRole('button', { name: 'Aktifkan Suara' }).click();
    await loud.page.waitForTimeout(500);
    await capture(loud.page, 'd2-tv-sound-on', { screen: 'D2', title: 'After "Aktifkan Suara" (header state, toast)', surface: 'tv' }, { targets: false });
    await loud.close();
  });

  await test.step('busy board with a live call and the "+N lainnya" overflow', async () => {
    const kitchen = await staff(browser, DEMO_STAFF.kitchen);
    const made: OrderSnapshot[] = [];
    for (let i = 0; i < 26; i++) made.push(await paidOrder(pm.api, (i % 7) + 1, [{ item: 'Air Mineral' }], { nickname: i === 0 ? 'ZXNICK481' : undefined }));
    for (const o of made.slice(0, 20)) {
      const id = (await ticketId(kitchen, o.queue_code!)).id;
      await kitchen.post(`/api/staff/orders/${id}/transition`, { expected: 'queued', to: 'preparing' });
    }
    await passHold(pm.api);
    for (const o of made.slice(0, 14)) {
      const id = (await ticketId(kitchen, o.queue_code!)).id;
      await kitchen.post(`/api/staff/orders/${id}/transition`, { expected: 'preparing', to: 'ready' });
      await passHold(pm.api);
    }
    await page.waitForTimeout(1500);
    await expect.soft(page.getByText(/\+\d+ lainnya/).first(), 'D1: "+N lainnya" overflow tile').toBeVisible();
    await capture(page, 'd1-tv-busy', { screen: 'D1', title: 'Busy TV: preparing list, ready list, live call, overflow tiles', surface: 'tv' }, { targets: false });
    const html = await page.content();
    for (const canary of ['ZXNICK481', 'Rp', 'Meja ']) expect.soft(html, `D6: TV HTML has no "${canary}"`).not.toContain(canary);
    const sizes = await page.evaluate(() => {
      const out: { text: string; px: number; weight: string; family: string }[] = [];
      for (const el of Array.from(document.querySelectorAll('body *'))) {
        const own = Array.from(el.childNodes).some((n) => n.nodeType === 3 && /\b[AQ]-\d{3}\b|\+\d+ lainnya|Pindai QR|Dipanggil/.test(n.textContent ?? ''));
        if (!own) continue;
        const s = getComputedStyle(el);
        const r = el.getBoundingClientRect();
        if (r.width < 1) continue;
        out.push({ text: (el.textContent ?? '').trim().slice(0, 14), px: parseFloat(s.fontSize), weight: s.fontWeight, family: s.fontFamily.split(',')[0] });
      }
      return out;
    });
    await saveJson(GROUP, 'd1-tv-text-sizes', sizes);
    await captureState(page, 'd1-tv-busy-sizes', { screen: 'D1', title: 'TV text sizes (for the 3 m model)', surface: 'tv', notes: [JSON.stringify(sizes.slice(0, 30))] });
  });

  await test.step('reconnecting, stale and recovered', async () => {
    await tv.context.setOffline(true);
    await page.waitForTimeout(5_000);
    await capture(page, 'd1-tv-reconnecting', { screen: 'D1', title: 'TV 5 s after the network dropped (banner replaces the header)', surface: 'tv' }, { targets: false });
    await page.waitForTimeout(62_000);
    await capture(page, 'd1-tv-stale', { screen: 'D1', title: 'TV 67 s after the network dropped (stale: counts hidden, last call)', surface: 'tv' }, { targets: false });
    await tv.context.setOffline(false);
    await page.waitForTimeout(6_000);
    await capture(page, 'd1-tv-recovered', { screen: 'D1', title: 'TV after the network came back', surface: 'tv' }, { targets: false });
  });

  await test.step('D5 reduced motion', async () => {
    const calm = await openDevice(browser, 'tv', pm.server, { reducedMotion: 'reduce' });
    await calm.page.goto(`/tv/${pm.fixtures.outlet_a}`);
    await calm.page.getByRole('button', { name: 'Lanjut Tanpa Suara' }).click().catch(() => undefined);
    const durations = await calm.page.evaluate(() =>
      Array.from(document.querySelectorAll('body *'))
        .map((e) => getComputedStyle(e))
        .filter((s) => s.animationName !== 'none' || parseFloat(s.transitionDuration) > 0.01)
        .map((s) => `${s.animationName}/${s.animationDuration}/${s.transitionDuration}`)
        .slice(0, 20),
    );
    test.info().annotations.push({ type: 'tv-reduced-motion', description: JSON.stringify(durations) });
    await capture(calm.page, 'd5-tv-reduced-motion', { screen: 'D5', title: 'TV with prefers-reduced-motion', surface: 'tv', notes: [`animated elements: ${JSON.stringify(durations)}`] }, { targets: false });
  });
});
