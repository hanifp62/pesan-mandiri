/**
 * BUILD_SPEC 13.4 accessibility, part 2:
 * - keyboard-only runs of 13.2 scenarios 1 and 2 on desktop contexts (no pointer, no touch):
 *   every focus stop is recorded with its focus ring (2.4.7) and whether author content covers it
 *   (2.4.11); every action is reached with Tab, arrows, Space, Enter and Escape only (2.1.1);
 *   modal dialogs close with Escape and give focus back (2.1.2, 2.4.3); no positive tabindex;
 * - reflow: 320 px wide and 200% zoom (360 px phone = 180 CSS px; S0 also 1280 px = 640 CSS px)
 *   without horizontal page scroll (1.4.10, 02 AC-C1-01, 03 2.10) on every customer page and S0;
 * - reduced motion (prefers-reduced-motion: reduce): nothing loops, nothing slides or scales,
 *   opacity changes take at most 150 ms (02 2.4, 04 7), against a normal-motion control run;
 * - touch targets on customer pages: primary 48 px high, others 44 x 44, 8 px apart (DESIGN 4.2,
 *   02 2.5).
 * Evidence: tests/e2e/evidence/a11y-perf/{kbd,reflow,motion,targets}-*.json and screenshots.
 */
import { expect, test } from '@playwright/test';
import type { Browser, BrowserContextOptions, Page } from '@playwright/test';
import {
  DEMO_STAFF,
  openDevice,
  openStaffDevice,
  saveJson,
  snap,
  tableToken,
  usePmServer,
} from '../support';
import type { Device } from '../support';
import {
  ANIMATION_RECORDER,
  ANNOUNCE_RECORDER,
  GROUP,
  focusStopInPage,
  measureReflowInPage,
  measureTargetsInPage,
  order,
  orderPath,
  paidQris,
  reducedMotionProblems,
  releaseHolds,
  settle,
  staffApi,
  step,
  ticketOf,
} from './a11y-perf/lib';
import type { FocusStop, ReflowReport, SeenAnimation, TargetReport } from './a11y-perf/lib';

const pm = usePmServer();

/** A desktop context: 1280 x 800, no touch, Chrome's desktop user agent (13.2 cashier profile). */
const DESKTOP: BrowserContextOptions = { viewport: { width: 1280, height: 800 }, isMobile: false, hasTouch: false };

class Keys {
  readonly stops: FocusStop[] = [];
  readonly problems: string[] = [];
  readonly log: string[] = [];
  constructor(readonly page: Page, readonly label: string) {}

  /** focusStopInPage, retried when the key press started a navigation (form submit, link). */
  private async focusStop(n: number): Promise<FocusStop | null> {
    for (let attempt = 0; ; attempt++) {
      try {
        return await this.page.evaluate(focusStopInPage, n);
      } catch (e) {
        if (attempt >= 4 || !/Execution context was destroyed|navigat/i.test(String(e))) throw e;
        await this.page.waitForLoadState('domcontentloaded').catch(() => undefined);
        await this.page.waitForTimeout(150);
      }
    }
  }

  async record(): Promise<FocusStop | null> {
    const s = await this.focusStop(this.stops.length + 1);
    if (!s) {
      this.log.push('(focus on body)');
      return null;
    }
    this.stops.push(s);
    this.log.push(`${s.n} ${s.tag}${s.role ? `[${s.role}]` : ''} "${s.name}" ring=${s.ring ? 'yes' : 'NO'} obscured=${s.obscured}`);
    // a heading or landmark that a script focuses (tabindex=-1, 02 2.5) is not a control: no ring needed
    const programmatic = s.tabindex === '-1' && /^(main|h1|h2|h3|section|div|p|article)$/.test(s.tag);
    if (!s.ring && !programmatic) this.problems.push(`2.4.7 no visible focus ring: ${s.tag} "${s.name}"`);
    if (s.obscured === 'fully') this.problems.push(`2.4.11 focused element fully covered: ${s.tag} "${s.name}"`);
    return s;
  }

  async press(key: string): Promise<FocusStop | null> {
    await this.page.keyboard.press(key);
    await this.page.waitForTimeout(60);
    this.log.push(`[${key}]`);
    return this.record();
  }

  /** Tab (or Shift+Tab) until the focused element's name matches; fails when it is not reachable. */
  async tabTo(match: RegExp, options: { max?: number; back?: boolean } = {}): Promise<FocusStop> {
    const max = options.max ?? 80;
    for (let i = 0; i < max; i++) {
      const s = await this.press(options.back ? 'Shift+Tab' : 'Tab');
      if (s && match.test(s.name)) return s;
    }
    throw new Error(`${this.label}: ${match} not reachable with ${options.back ? 'Shift+Tab' : 'Tab'} in ${max} presses\n${this.log.slice(-25).join('\n')}`);
  }

  async type(text: string, delay = 60): Promise<void> {
    await this.page.keyboard.type(text, { delay });
    this.log.push(`[type ${JSON.stringify(text)}]`);
  }

  /** The element that has focus now (after an action moved it). */
  async now(): Promise<FocusStop | null> {
    return this.focusStop(0);
  }

  async save(name: string, extra: Record<string, unknown> = {}): Promise<void> {
    const positive = await this.page.evaluate(() =>
      Array.from(document.querySelectorAll('[tabindex]'))
        .filter((e) => Number(e.getAttribute('tabindex')) > 0)
        .map((e) => e.outerHTML.slice(0, 120)),
    );
    await saveJson(GROUP, `kbd-${name}`, { label: this.label, problems: this.problems, positiveTabindex: positive, ...extra, stops: this.stops, log: this.log });
  }
}

/** Escape closes the open modal dialog and focus returns to an element outside it (2.1.2, 2.4.3). */
async function escapeCloses(k: Keys, what: string): Promise<{ closed: boolean; focusAfter: string | null }> {
  await k.page.keyboard.press('Escape');
  await k.page.waitForTimeout(250);
  const closed = (await k.page.locator('dialog[open]').count()) === 0;
  const after = await k.now();
  if (!closed) k.problems.push(`2.1.2 Escape did not close ${what}`);
  if (!after) k.problems.push(`2.4.3 focus dropped to body after closing ${what}`);
  return { closed, focusAfter: after ? `${after.tag} "${after.name}"` : null };
}

/** Tabs through the whole page until focus leaves the document or wraps (2.1.2 no trap). */
async function noTrap(k: Keys, max = 160): Promise<{ escaped: boolean; presses: number }> {
  const seen = new Map<string, number>();
  for (let i = 1; i <= max; i++) {
    await k.page.keyboard.press('Tab');
    const s = await k.now();
    if (!s) return { escaped: true, presses: i };
    const key = `${s.tag}|${s.name}|${s.x}|${s.y}`;
    if (seen.has(key) && (await k.page.locator('dialog[open]').count()) === 0) return { escaped: true, presses: i }; // wrapped to the start
    seen.set(key, i);
  }
  k.problems.push(`2.1.2 Tab never left the page in ${max} presses`);
  return { escaped: false, presses: max };
}

async function loginByKeyboard(k: Keys, code: string, pin: string, withOutletSelect: boolean): Promise<void> {
  await settle(k.page);
  if (withOutletSelect) {
    const first = await k.now();
    expect(first?.name ?? '', 'the outlet select has the initial focus').toMatch(/Outlet|Pilih outlet/);
    await k.type('Kantin Demo', 30); // typeahead picks the option without a pointer
    await expect(k.page.locator('#lg-outlet')).not.toHaveValue('');
    await k.tabTo(/^Kode staf/);
  } else {
    const first = await k.now();
    if (!first || !/Kode staf/.test(first.name)) await k.tabTo(/^Kode staf/);
  }
  await k.type(code);
  await k.tabTo(/^PIN 6 angka/, { max: 3 });
  await k.type(pin);
  await k.press('Enter');
  await k.page.waitForURL(/\/staff\/(kasir|antrean)/);
  await settle(k.page);
}

/** Adds an item from the menu with the keyboard: Enter on "Tambah <item>", choose options, Enter on the CTA. */
async function addItem(k: Keys, item: string, choose?: { arrowDowns: number }): Promise<void> {
  await k.tabTo(new RegExp(`^Tambah ${item}$`), { max: 120 });
  await k.press('Enter');
  await expect(k.page.locator('dialog[open]')).toBeVisible();
  const inside = await k.now();
  if (!inside?.inDialog) k.problems.push(`2.4.3 focus did not move into the ${item} sheet`);
  if (choose) {
    await k.tabTo(/^Level 0$/, { max: 10 });
    if (choose.arrowDowns === 0) await k.press('Space');
    for (let i = 0; i < choose.arrowDowns; i++) await k.press('ArrowDown');
  }
  // a required group without a default (02 C2) keeps the CTA disabled: Tab to its first radio, Space
  const cta = k.page.locator('dialog[open]').getByRole('button', { name: /Tambah ke Keranjang/ });
  if (await cta.isDisabled()) {
    for (let i = 0; i < 15 && (await cta.isDisabled()); i++) {
      const s = await k.press('Tab');
      if (s && s.type === 'radio') await k.press('Space');
    }
  }
  await k.tabTo(/^Tambah ke Keranjang/, { max: 20 });
  await k.press('Enter');
  await expect(k.page.locator('dialog[open]')).toHaveCount(0);
  const back = await k.now();
  if (!back || !new RegExp(item).test(back.name)) k.problems.push(`C2 AC: focus did not return to the ${item} card (now ${back ? back.name : 'body'})`);
}

test('keyboard only, scenario 1 on desktop: menu, sheet, checkout QRIS, kitchen board, TV', async ({ browser }) => {
  const customer = await openDevice(browser, 'cashier', pm.server, DESKTOP);
  const page = customer.page;
  const k = new Keys(page, 'scenario 1 customer (desktop, keyboard)');
  await page.goto(`/q/${tableToken(pm.fixtures, 5)}`);
  await settle(page);

  // 02 2.5: the skip link is the first focusable element and visible on focus
  const first = await k.press('Tab');
  expect(first?.name, 'first Tab stop is the skip link').toBe('Lewati ke daftar menu');
  expect(first?.ring, 'the skip link shows a focus ring').toBeTruthy();
  await snap(page, GROUP, 'kbd-s1-skip-link');
  await k.press('Enter');
  const main = await k.now();
  expect(main?.tag, 'the skip link moves focus to main').toBe('main');

  await addItem(k, 'Mie Goreng Pedas', { arrowDowns: 2 });
  await addItem(k, 'Es Teh Manis');
  await k.tabTo(/Lihat Keranjang/, { max: 60 });
  await k.press('Enter');
  await expect(page.getByRole('heading', { level: 1, name: 'Keranjang' })).toBeVisible();
  await k.tabTo(/^QRIS/, { max: 40 });
  await k.press('Space');
  await expect(page.getByRole('radio', { name: /^QRIS/ })).toBeChecked();
  await snap(page, GROUP, 'kbd-s1-checkout');
  await k.tabTo(/^Buat QRIS/, { max: 20 });
  await k.press('Enter');
  await page.waitForURL(/\/pesanan\//);
  await expect(page.locator('img[src*="qris.png"]')).toBeVisible();
  await settle(page);

  // C4: the cancel dialog opens and closes with the keyboard
  await k.tabTo(/^Batalkan Pesanan$/, { max: 40 });
  await k.press('Enter');
  await expect(page.locator('dialog[open]')).toBeVisible();
  const inDialog = await k.now();
  const cancelDialog = await escapeCloses(k, 'the cancel dialog');
  await k.tabTo(/^Simulasikan Bayar Berhasil/, { max: 40 });
  await k.press('Enter');
  await expect(page.getByText(/Nomor antrean/).filter({ visible: true }).first()).toBeVisible();
  const code = (await pm.api.order(page.url().split('/pesanan/')[1].split(/[?#]/)[0])).queue_code!;
  await snap(page, GROUP, 'kbd-s1-paid');
  const trap = await noTrap(k);
  await k.save('scenario1-customer', { cancelDialog: { focusInside: inDialog?.inDialog ?? false, ...cancelDialog }, noTrap: trap, queueCode: code });

  // kitchen: login through S0 opened as the kitchen's bookmark (?outlet=demo), board by keyboard
  const kitchen = await openDevice(browser, 'kitchen', pm.server, { hasTouch: false, isMobile: false });
  const kk = new Keys(kitchen.page, 'scenario 1 kitchen (keyboard)');
  await kitchen.page.goto('/staff/login?outlet=demo');
  await loginByKeyboard(kk, DEMO_STAFF.kitchen.staff_code, DEMO_STAFF.kitchen.pin, false);
  await expect(kitchen.page).toHaveURL(/\/staff\/antrean/);
  await expect(kitchen.page.getByText(code).filter({ visible: true }).first()).toBeVisible();
  const codeRe = code.replace('-', '.?');
  // focus is judged after the step's POST answered and the board re-rendered (500 ms), not mid-request
  const stepByEnter = async (): Promise<FocusStop | null> => {
    const answered = kitchen.page.waitForResponse((r) => /\/api\/staff\/orders\/[^/]+\/transition$/.test(r.url()) && r.request().method() === 'POST', { timeout: 10_000 });
    await kk.press('Enter');
    await answered;
    await kitchen.page.waitForTimeout(500);
    const settled = await kk.now();
    kk.log.push(`(settled 500 ms after the answer: ${settled ? `${settled.tag} "${settled.name}"` : 'body'})`);
    return settled;
  };
  await kk.tabTo(new RegExp(`^Mulai Siapkan.*${codeRe}`), { max: 60 });
  const afterStart = await stepByEnter();
  await kk.tabTo(new RegExp(`^Tandai Siap.*${codeRe}`), { max: 60 });
  const afterReady = await stepByEnter();
  await snap(kitchen.page, GROUP, 'kbd-s1-kitchen-undo-window');
  await releaseHolds(pm);
  await kitchen.page.waitForTimeout(600);
  await kk.tabTo(new RegExp(`^Tandai Diambil.*${codeRe}`), { max: 60 });
  const afterCollected = await stepByEnter();
  await releaseHolds(pm);
  // 2.4.3 (03 2.10): after a forward step the moved ticket's button is replaced; focus should stay on the board, not drop to body
  for (const [what, f] of [['Mulai Siapkan', afterStart], ['Tandai Siap', afterReady], ['Tandai Diambil', afterCollected]] as const) {
    if (!f) kk.problems.push(`2.4.3 focus dropped to body after "${what}" on the kitchen board`);
  }
  const kTrap = await noTrap(kk);
  await kk.save('scenario1-kitchen', {
    focusAfterStart: afterStart ? `${afterStart.tag} "${afterStart.name}"` : 'body',
    focusAfterReady: afterReady ? `${afterReady.tag} "${afterReady.name}"` : 'body',
    focusAfterCollected: afterCollected ? `${afterCollected.tag} "${afterCollected.name}"` : 'body',
    noTrap: kTrap,
  });

  // TV: the unlock bar, the sound control and the shortcuts are keyboard operable
  const tv = await openDevice(browser, 'tv', pm.server);
  const tk = new Keys(tv.page, 'scenario 1 TV (keyboard)');
  await tv.page.goto('/tv/demo');
  await settle(tv.page);
  const tvFirst = (await tk.now()) ?? (await tk.press('Tab'));
  await tk.tabTo(/Lanjut Tanpa Suara/, { max: 10 });
  await tk.press('Enter');
  await expect(tv.page.getByRole('button', { name: /Aktifkan Suara/ })).toBeHidden();
  const afterUnlock = await tk.now();
  // 04 9 (2.1.1): unlock, mute, full screen and the sound panel all work with keys. One Tab cycle
  // (a press may leave the document and come back at its start) lists every reachable control.
  const tvCycle: string[] = [];
  for (let i = 0; i < 16; i++) {
    const s = await tk.press('Tab');
    if (!s) continue;
    if (tvCycle.includes(s.name)) break;
    tvCycle.push(s.name);
  }
  if (!tvCycle.some((n) => /Suara/.test(n))) tk.problems.push('2.1.1 (04 9): the TV sound control is not reachable with Tab');
  let soundPanel: Record<string, unknown> = { reached: false };
  if (tvCycle.some((n) => /Suara/.test(n))) {
    await tk.tabTo(/Suara/, { max: 16 });
    await tk.press('Enter');
    await tv.page.waitForTimeout(300);
    const panelOpen = await tv.page.locator('#tv-panel').isVisible();
    const expanded = await tv.page.locator('#tv-sound').getAttribute('aria-expanded');
    const inPanel = await tk.now();
    await tv.page.keyboard.press('Escape');
    await tv.page.waitForTimeout(300);
    const panelClosed = !(await tv.page.locator('#tv-panel').isVisible());
    const back = await tk.now();
    soundPanel = { reached: true, panelOpen, ariaExpanded: expanded, focusAfterOpen: inPanel ? inPanel.name : 'body', panelClosedByEscape: panelClosed, focusAfterEscape: back ? back.name : 'body' };
    if (!panelOpen) tk.problems.push('2.1.1 (04 9): Enter on the sound control did not open the sound panel');
    if (panelOpen && !panelClosed) tk.problems.push('2.1.2: Escape did not close the TV sound panel');
    if (panelOpen && panelClosed && (!back || !/Suara/.test(back.name))) tk.problems.push(`2.4.3: focus did not return to the sound control after Escape (now ${back ? back.name : 'body'})`);
  }
  const tvTrap = await noTrap(tk, 40);
  await snap(tv.page, GROUP, 'kbd-s1-tv');
  await tk.save('scenario1-tv', { initialFocus: tvFirst ? tvFirst.name : 'body', focusAfterUnlockChoice: afterUnlock ? afterUnlock.name : 'body', tabCycle: tvCycle, soundPanel, noTrap: tvTrap });

  const problems = [...k.problems, ...kk.problems, ...tk.problems];
  expect(problems, problems.join('\n')).toEqual([]);
});

test('keyboard only, scenario 2 on desktop: cash bill on the customer side, cashier lookup and confirm', async ({ browser }) => {
  const customer = await openDevice(browser, 'cashier', pm.server, DESKTOP);
  const page = customer.page;
  const k = new Keys(page, 'scenario 2 customer (desktop, keyboard)');
  await page.goto(`/q/${tableToken(pm.fixtures, 6)}`);
  await settle(page);
  await k.press('Tab');
  await k.press('Enter'); // skip link
  await addItem(k, 'Mie Goreng Pedas', { arrowDowns: 0 }); // Level 0 is focused but not chosen yet
  await addItem(k, 'Kopi Susu');
  await k.tabTo(/Lihat Keranjang/, { max: 60 });
  await k.press('Enter');
  // a radio group is one Tab stop; the arrow keys move to and choose the next option
  await k.tabTo(/^QRIS/, { max: 40 });
  await k.press('ArrowDown');
  await expect(page.getByRole('radio', { name: /^Tunai di kasir/ })).toBeChecked();
  await k.tabTo(/^Dapatkan Kode Tagihan/, { max: 20 });
  const total = (await k.now())!.name.match(/Rp([\d.]+)/)![1];
  await k.press('Enter');
  await page.waitForURL(/\/pesanan\//);
  await settle(page);
  const token = page.url().split('/pesanan/')[1].split(/[?#]/)[0];
  const snap1 = await pm.api.order(token);
  const display = snap1.bill!.display_code;
  await snap(page, GROUP, 'kbd-s2-bill');
  const trap = await noTrap(k);
  await k.save('scenario2-customer', { total, billCode: display, noTrap: trap });

  // cashier: S0 with the outlet select by keyboard, then the scanner-first input
  const desk = await openDevice(browser, 'cashier', pm.server, DESKTOP);
  const ck = new Keys(desk.page, 'scenario 2 cashier (keyboard)');
  await desk.page.goto('/staff/login');
  await loginByKeyboard(ck, DEMO_STAFF.cashier.staff_code, DEMO_STAFF.cashier.pin, true);
  await expect(desk.page).toHaveURL(/\/staff\/kasir/);
  const start = await ck.now();
  if (!start || !/Pindai atau ketik kode tagihan/.test(start.name)) await ck.tabTo(/^Pindai atau ketik kode tagihan/, { max: 30 });
  await ck.type(display, 80);
  await ck.press('Enter');
  await expect(desk.page.locator('#ks-amount')).toBeVisible();
  await desk.page.waitForTimeout(300);
  const afterLookup = await ck.now();
  expect(afterLookup?.name ?? '', 'S2: after lookup focus goes to "Uang diterima"').toMatch(/Uang diterima/);
  await ck.type('50000', 80);
  await expect(desk.page.getByText(/Kembalian Rp23\.000/).filter({ visible: true }).first()).toBeVisible();
  await desk.page.waitForTimeout(800); // 06 SEC-32: activation is ignored 700 ms after a key burst
  await ck.tabTo(/^Konfirmasi Tunai/, { max: 20 });
  await ck.press('Enter');
  await expect(desk.page.getByRole('button', { name: 'Tagihan Berikutnya' })).toBeVisible();
  await snap(desk.page, GROUP, 'kbd-s2-success');
  const success = await ck.now();
  await ck.tabTo(/^Tagihan Berikutnya$/, { max: 30 });
  await ck.press('Enter');
  const back = await ck.now();
  expect(back?.name ?? '', '"Tagihan Berikutnya" puts focus back on the scanner input').toMatch(/Pindai atau ketik kode tagihan/);
  const cTrap = await noTrap(ck);
  await ck.save('scenario2-cashier', { focusAfterLookup: afterLookup?.name, focusOnSuccess: success?.name ?? 'body', focusAfterNext: back?.name, noTrap: cTrap });

  // the phone document follows to C6 with the queue code
  await expect(page.getByText(/Nomor antrean/).filter({ visible: true }).first()).toBeVisible({ timeout: 10_000 });
  const problems = [...k.problems, ...ck.problems];
  expect(problems, problems.join('\n')).toEqual([]);
});

// ----- reflow -----

interface PageCase {
  name: string;
  path: string;
  prepare?: (page: Page) => Promise<void>;
}

async function customerCases(browser: Browser): Promise<PageCase[]> {
  const kitchen = await staffApi(browser, pm, DEMO_STAFF.kitchen);
  const qris = await order(pm, { payment: 'qris', table: 2 });
  const cash = await order(pm, { payment: 'cash', table: 3 });
  const paid = await paidQris(pm, { table: 4, nickname: 'Rina' });
  const ready = await paidQris(pm, { table: 5 });
  const t = await ticketOf(kitchen, ready.paid.queue_code!);
  await step(kitchen, t.order_id, 'queued', 'preparing');
  await releaseHolds(pm);
  await step(kitchen, t.order_id, 'preparing', 'ready');
  await releaseHolds(pm);
  const cancelled = await order(pm, { payment: 'qris', table: 7 });
  await pm.api.post(`/api/orders/${cancelled.public_token}/cancel`, undefined, { idempotencyKey: true });
  await kitchen.close();
  const meja5 = `/q/${tableToken(pm.fixtures, 5)}`;
  return [
    { name: 'landing', path: '/' },
    { name: 'C1-menu', path: meja5 },
    { name: 'C1-counter', path: '/o/demo' },
    {
      name: 'C2-sheet',
      path: meja5,
      prepare: async (p) => {
        await p.getByRole('button', { name: 'Tambah Mie Goreng Pedas' }).click();
        await expect(p.locator('dialog[open]')).toBeVisible();
      },
    },
    {
      name: 'C3-checkout',
      path: meja5,
      prepare: async (p) => {
        await p.getByRole('button', { name: 'Tambah Pangsit Goreng' }).click();
        await p.getByRole('button', { name: 'Tambah Air Mineral' }).click();
        await p.getByRole('link', { name: /Lihat Keranjang/ }).click();
        await p.getByRole('radio', { name: /^QRIS/ }).check();
      },
    },
    { name: 'C4-qris', path: orderPath(qris) },
    { name: 'C5-bill', path: orderPath(cash) },
    { name: 'C6-paid', path: orderPath(paid.created) },
    { name: 'C6-ready', path: orderPath(ready.created) },
    { name: 'C7-cancelled', path: orderPath(cancelled) },
    { name: 'C8-history', path: '/riwayat' },
    { name: 'C9-receipt', path: `/r/${paid.created.public_token}` },
    { name: 'C10-privacy', path: '/privasi?outlet=demo' },
    { name: 'offline', path: '/offline' },
    { name: 'C0-404', path: '/q/AAAAAAAAAAAAAAAA' },
  ];
}

test('reflow: 320 px and 200% zoom without horizontal scroll on every customer page and S0', async ({ browser }) => {
  const cases = await customerCases(browser);
  const sizes: Array<{ label: string; options: BrowserContextOptions }> = [
    { label: '320', options: { viewport: { width: 320, height: 640 }, screen: { width: 320, height: 640 }, deviceScaleFactor: 2 } },
    { label: 'zoom200-of-360', options: { viewport: { width: 180, height: 400 }, screen: { width: 180, height: 400 }, deviceScaleFactor: 4 } },
  ];
  const rows: Array<ReflowReport & { case: string; size: string }> = [];
  for (const size of sizes) {
    const phone = await openDevice(browser, 'phone', pm.server, size.options);
    for (const c of cases) {
      await phone.page.goto(c.path);
      await settle(phone.page);
      if (c.prepare) await c.prepare(phone.page);
      await phone.page.waitForTimeout(300);
      const r = await phone.page.evaluate(measureReflowInPage);
      rows.push({ case: c.name, size: size.label, ...r });
      await snap(phone.page, GROUP, `reflow-${size.label}-${c.name}`, { fullPage: true });
    }
    await phone.close();
  }
  // S0: 320 px phone, 1280 px desktop at 200% (640 CSS px), 360 px phone at 200% (180 CSS px)
  const s0Sizes: Array<{ label: string; device: 'phone' | 'cashier'; options: BrowserContextOptions }> = [
    { label: '320', device: 'phone', options: sizes[0].options },
    { label: 'zoom200-of-1280', device: 'cashier', options: { viewport: { width: 640, height: 400 }, screen: { width: 640, height: 400 }, deviceScaleFactor: 2 } },
    { label: 'zoom200-of-360', device: 'phone', options: sizes[1].options },
  ];
  for (const size of s0Sizes) {
    const d = await openDevice(browser, size.device, pm.server, size.options);
    await d.page.goto('/staff/login');
    await settle(d.page);
    const r = await d.page.evaluate(measureReflowInPage);
    rows.push({ case: 'S0-login', size: size.label, ...r });
    await snap(d.page, GROUP, `reflow-${size.label}-S0-login`, { fullPage: true });
    await d.close();
  }
  await saveJson(GROUP, 'reflow-results', rows);
  // required: customer pages at 320 px and at 200% of the 360 px phone (02 AC-C1-01, ui-contract 13);
  // S0 at 320 px and at 200% of the 1280 px desktop (03 2.10). S0 at 200% of 360 px is recorded only.
  const required = rows.filter((r) => !(r.case === 'S0-login' && r.size === 'zoom200-of-360'));
  const failing = required.filter((r) => r.horizontalScroll || r.clipped.length > 0);
  expect(
    failing.map((r) => `${r.size} ${r.case}: scrollWidth ${r.scrollWidth} > clientWidth ${r.clientWidth}=${r.horizontalScroll}; innermost ${JSON.stringify(r.culprits.slice(0, 4))}`),
    'no horizontal page scroll and nothing cut off at the right edge',
  ).toEqual([]);
});

// ----- reduced motion -----

async function motionRun(browser: Browser, reduced: boolean) {
  const opts: BrowserContextOptions = { reducedMotion: reduced ? 'reduce' : 'no-preference' };
  const label = reduced ? 'reduced' : 'normal';
  const seen: Record<string, SeenAnimation[]> = {};
  const read = async (d: Device) => (await d.page.evaluate(() => (window as any).__pmAnimations?.() ?? [])) as SeenAnimation[];

  // customer: menu, sheet, add (toast, cart bar), checkout, QRIS order document, paid and ready tracking
  const phone = await openDevice(browser, 'phone', pm.server, opts);
  await phone.context.addInitScript(ANIMATION_RECORDER);
  await phone.page.goto(`/q/${tableToken(pm.fixtures, 6)}`);
  await settle(phone.page);
  await phone.page.getByRole('button', { name: 'Tambah Mie Goreng Pedas' }).click();
  await phone.page.locator('dialog[open]').getByRole('radio', { name: 'Level 1' }).check();
  await phone.page.waitForTimeout(300);
  await phone.page.locator('dialog[open]').getByRole('button', { name: /Tambah ke Keranjang/ }).click();
  await phone.page.waitForTimeout(400);
  await phone.page.getByRole('link', { name: /Lihat Keranjang/ }).click();
  await phone.page.waitForTimeout(400);
  seen.customerMenu = await read(phone);

  const kitchen = await staffApi(browser, pm, DEMO_STAFF.kitchen);
  const qris = await order(pm, { payment: 'qris', table: 7 });
  await phone.page.goto(orderPath(qris));
  await settle(phone.page, 800);
  await pm.api.demoSettle(qris.public_token);
  await expect(phone.page.getByText(/Nomor antrean/).filter({ visible: true }).first()).toBeVisible({ timeout: 10_000 });
  await phone.page.waitForTimeout(500);
  const q = (await pm.api.order(qris.public_token)).queue_code!;
  const t = await ticketOf(kitchen, q);

  // kitchen board (dark) and TV watch the same order move
  const board = await openStaffDevice(browser, 'kitchen', pm.server, DEMO_STAFF.kitchen, opts);
  await board.context.addInitScript(ANIMATION_RECORDER);
  await board.page.goto('/staff/antrean');
  await settle(board.page);
  const tv = await openDevice(browser, 'tv', pm.server, opts);
  await tv.context.addInitScript(ANIMATION_RECORDER);
  await tv.page.goto('/tv/demo');
  await settle(tv.page);
  await tv.page.getByRole('button', { name: /Lanjut Tanpa Suara/ }).click();
  const fresh = await paidQris(pm, { table: 8 }); // a new ticket arrives on the board and the TV
  await board.page.waitForTimeout(800);
  await step(kitchen, t.order_id, 'queued', 'preparing');
  await releaseHolds(pm);
  await step(kitchen, t.order_id, 'preparing', 'ready');
  await releaseHolds(pm);
  await expect(phone.page.locator('#sr-alert')).toContainText(q, { timeout: 10_000 });
  await phone.page.waitForTimeout(800);
  await tv.page.waitForTimeout(800);
  await snap(phone.page, GROUP, `motion-${label}-C6-ready`);
  await snap(tv.page, GROUP, `motion-${label}-D1-live`);
  await step(kitchen, t.order_id, 'ready', 'completed');
  await releaseHolds(pm);
  await tv.page.waitForTimeout(800);
  void fresh;
  seen.customerOrder = await read(phone);
  seen.kitchenBoard = await read(board);
  seen.tv = await read(tv);
  await kitchen.close();
  for (const d of [phone, board, tv]) await d.close();
  return { label, seen };
}

test('reduced motion: no looping, sliding or scaling motion, opacity changes at most 150 ms', async ({ browser }) => {
  const normal = await motionRun(browser, false);
  const reduced = await motionRun(browser, true);
  const problems: Record<string, string[]> = {};
  for (const [surface, list] of Object.entries(reduced.seen)) problems[surface] = reducedMotionProblems(list);
  const motionInNormal = Object.fromEntries(
    Object.entries(normal.seen).map(([s, list]) => [s, list.filter((a) => a.props.some((p) => /transform|translate|scale/.test(p)) && (a.duration ?? 0) > 1).length]),
  );
  await saveJson(GROUP, 'motion-results', { problems, motionInNormal, normal: normal.seen, reduced: reduced.seen });
  const all = Object.entries(problems).flatMap(([s, list]) => list.map((p) => `${s}: ${p}`));
  expect(all, all.join('\n')).toEqual([]);
});

// ----- live-region announcements (automated half of the 13.4 VoiceOver smoke test) -----

test('C4 to C6 announcements: each text is written once into #sr-status or #sr-alert (DOM half of the VoiceOver check)', async ({ browser }) => {
  const phone = await openDevice(browser, 'phone', pm.server);
  await phone.context.addInitScript(ANNOUNCE_RECORDER);
  const kitchen = await staffApi(browser, pm, DEMO_STAFF.kitchen);
  const created = await order(pm, { payment: 'qris', table: 5 });
  await phone.page.goto(orderPath(created));
  await settle(phone.page, 800);
  await expect(phone.page.locator('img[src*="qris.png"]')).toBeVisible();
  await pm.api.demoSettle(created.public_token);
  await expect(phone.page.getByText(/Nomor antrean/).filter({ visible: true }).first()).toBeVisible({ timeout: 10_000 });
  const code = (await pm.api.order(created.public_token)).queue_code!;
  await phone.page.waitForTimeout(1_000);
  const t = await ticketOf(kitchen, code);
  await step(kitchen, t.order_id, 'queued', 'preparing');
  await releaseHolds(pm);
  await phone.page.waitForTimeout(1_500);
  await step(kitchen, t.order_id, 'preparing', 'ready');
  await releaseHolds(pm);
  await expect(phone.page.locator('#sr-alert')).toContainText(code, { timeout: 10_000 });
  await phone.page.waitForTimeout(1_500);
  await step(kitchen, t.order_id, 'ready', 'completed');
  await releaseHolds(pm);
  await phone.page.waitForTimeout(1_500);
  const log = (await phone.page.evaluate(() => (window as any).__pmAnnouncements())) as Array<{ region: string; text: string; t: number }>;
  await kitchen.close();
  const counts = new Map<string, number>();
  for (const a of log) counts.set(`${a.region}|${a.text}`, (counts.get(`${a.region}|${a.text}`) ?? 0) + 1);
  const repeated = [...counts].filter(([, n]) => n > 1).map(([k, n]) => `${k} x${n}`);
  const readyAlert = log.filter((a) => a.region === 'sr-alert' && a.text === `Pesanan ${code} siap diambil.`);
  const paidStatus = log.filter((a) => a.region === 'sr-status' && a.text.includes(code));
  await saveJson(GROUP, 'announcements-C4-C6', { queueCode: code, log, repeated, readyAlertCount: readyAlert.length, statusWithCode: paidStatus.map((a) => a.text) });
  expect.soft(repeated, 'no announcement text is written twice').toEqual([]);
  expect.soft(readyAlert.length, '10.1 C6: #sr-alert "Pesanan {kode} siap diambil." exactly once').toBe(1);
  expect.soft(paidStatus.length, '02 C4: the paid state is announced politely with the queue number').toBeGreaterThanOrEqual(1);
});

// ----- touch targets -----

test('touch targets on customer pages: primary 48 px, others 44 x 44, 8 px apart', async ({ browser }) => {
  const cases = await customerCases(browser);
  const phone = await openDevice(browser, 'phone', pm.server);
  const reports: Array<TargetReport & { case: string }> = [];
  for (const c of cases) {
    await phone.page.goto(c.path);
    await settle(phone.page);
    if (c.prepare) await c.prepare(phone.page);
    await phone.page.waitForTimeout(300);
    const r = await phone.page.evaluate(measureTargetsInPage);
    reports.push({ case: c.name, ...r });
  }
  await saveJson(GROUP, 'targets-results', reports);
  const small = reports.flatMap((r) => r.small.filter((s) => !s.inline).map((s) => `${r.case}: ${s.name} ${s.w}x${s.h} (needs ${s.need === 48 ? '48 high' : '44x44'})`));
  const inline = reports.flatMap((r) => r.small.filter((s) => s.inline).map((s) => `${r.case}: ${s.name} ${s.w}x${s.h}`));
  const close = reports.flatMap((r) => r.close.map((c) => `${r.case}: ${c.a} <-> ${c.b} gap ${c.gap}`));
  await saveJson(GROUP, 'targets-summary', { small, inlineLinksUnder44: inline, closerThan8px: close, pages: reports.map((r) => ({ case: r.case, targets: r.targets.length })) });
  expect.soft(small, `targets smaller than DESIGN 4.2\n${small.join('\n')}`).toEqual([]);
  expect.soft(close, `adjacent targets closer than 8 px\n${close.join('\n')}`).toEqual([]);
});
