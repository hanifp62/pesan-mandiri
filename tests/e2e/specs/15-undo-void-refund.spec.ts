/**
 * BUILD_SPEC 13.2 release-blocking scenario 6, "Undo, void, refund": kitchen taps "Tandai Siap"
 * then "Urungkan" within 3 s: TV and phone never show ready (inspect TV stream and DOM); manager
 * voids a paid QRIS order from Laporan without PIN (C-22), then with the owner PIN and
 * "Dikembalikan lewat dashboard Midtrans": kitchen shows the void banner, TV removes the code, the
 * phone shows the refund pending; owner marks it refunded; the phone updates.
 *
 * Spec behind it: 3.4.1 (forward, undo within 5 s, void by an active owner's step-up), 3.4.6 (held
 * announcements: an undone step never reaches the TV or the phone, also through a snapshot fetched
 * during the hold), OA-08 (a) and OA-10 (a), 4.7 step-up (absent PIN: 403 STEP_UP_REQUIRED, C-22),
 * 6.4 (TV events and allowlist, customer `order` event for PaymentNeedsRefund and
 * PaymentRefunded), 7.6 (void and mark_refunded), 10.1 C6/C7 (`final-voided` with "Uangmu sedang
 * dikembalikan" or "Uang sudah dikembalikan pukul {jam}"), 10.2 S4 (void band "BATAL / VOID:
 * STOP MASAK", "Urungkan (5)") and S7 (void dialog, "Perlu Pengembalian Uang", "Tandai Sudah
 * Dikembalikan"), 10.3 D1.
 *
 * The TV and phone streams are read through the Chrome DevTools Protocol
 * (Network.eventSourceMessageReceived) and their DOM through a MutationObserver that logs every
 * change, so a ready state shown for a moment is still caught. A positive control (the same tap
 * without "Urungkan") proves the detectors see "ready" when it is published.
 *
 * Evidence: tests/e2e/evidence/release-b/15-*.
 */
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import { DEMO_STAFF, fixtureStaff, loginStaff, openDevice, saveJson, snap, tableToken, usePmServer } from '../support';
import { GROUP, dbRows, hhmm, recordSse, watchDom } from './release-b/helpers';
import type { DomChange, SseMessage } from './release-b/helpers';

const pm = usePmServer();

// 5.8 STEP_UP_REQUIRED, void variant (C-22)
const C22_VOID =
  'Membatalkan pesanan yang sudah lunas butuh PIN pemilik. Pesanan belum dibatalkan. Minta pemilik memasukkan PIN.';
const REASON = 'Pembeli salah memilih menu';

const stateOf = (page: Page) => page.locator('[data-order-doc]');

/** TV DOM watch: "Sedang Disiapkan", the whole "Siap Diambil" column (live call card and list), the call code (10.3 D1). */
const TV_WATCH = { prep: '#tv-prep-list', ready: '#tv-ready', call: '#tv-call-code' };
/** Phone DOM watch: the order document state, the alert region and the view title. */
const PHONE_WATCH = { state: { sel: '[data-order-doc]', attr: 'data-order-state' }, alert: '#sr-alert', title: 'main h1' };

const parse = (m: SseMessage): Record<string, unknown> => {
  try {
    return JSON.parse(m.data) as Record<string, unknown>;
  } catch {
    return {};
  }
};

test('13.2-6 undo: "Tandai Siap" then "Urungkan" within 3 s never shows ready on the TV or the phone (stream, DOM and snapshots); the same tap without undo does', async ({
  browser,
}) => {
  const { server, api, fixtures } = pm;
  const created = await api.placeOrder({ tableToken: tableToken(fixtures, 8), payment: 'qris', lines: [{ item: 'Tahu Crispy' }] });
  const paid = await api.demoSettle(created.public_token);
  const code = paid.queue_code!;
  const token = created.public_token;
  expect(paid.status).toBe('queued');

  const tv = await openDevice(browser, 'tv', server);
  const tvSse = await recordSse(tv.page);
  const tvDom = await watchDom(tv.page, TV_WATCH);
  await tv.page.goto('/tv/demo');
  await expect(tv.page.locator('#tv-prep-list')).toContainText(code);

  const phone = await openDevice(browser, 'phone', server);
  const phoneSse = await recordSse(phone.page);
  const phoneDom = await watchDom(phone.page, PHONE_WATCH);
  await phone.page.goto(created.order_url);
  await expect(stateOf(phone.page)).toHaveAttribute('data-order-state', 'tracking-queued');

  const kitchen = await openDevice(browser, 'kitchen', server);
  await loginStaff(kitchen.context, server, DEMO_STAFF.kitchen);
  await kitchen.page.goto('/staff/antrean');
  const ticket = kitchen.page.getByRole('article', { name: code });

  await test.step('kitchen "Mulai Siapkan"; after its hold the phone shows Disiapkan (the streams work)', async () => {
    await ticket.getByRole('button', { name: /^Mulai Siapkan/ }).click();
    await expect(stateOf(phone.page)).toHaveAttribute('data-order-state', 'tracking-preparing', { timeout: 15_000 });
    expect(tvSse.messages.some((m) => m.event === 'hello')).toBe(true);
    expect(phoneSse.messages.some((m) => m.event === 'hello')).toBe(true);
  });

  // public snapshots polled every 200 ms from the tap to the end of the window (3.4.6 rule 5)
  const polls: Array<{ t: number; tvReady: string[]; tvCall: string | null; status: string; readyAt: number | null }> = [];
  const poll = async (until: number) => {
    while (Date.now() < until) {
      const [tvSnap, order] = await Promise.all([
        api.get<{ ready: Array<{ code: string }>; call: { code: string } | null }>('/api/tv/demo/snapshot'),
        api.order(token),
      ]);
      polls.push({
        t: Date.now(),
        tvReady: tvSnap.ready.map((e) => e.code),
        tvCall: tvSnap.call?.code ?? null,
        status: order.status,
        readyAt: order.ready_at,
      });
      await new Promise((r) => setTimeout(r, 200));
    }
  };

  const timing: Record<string, number> = {};
  await test.step('"Tandai Siap" then "Urungkan" within 3 s: the kitchen ticket goes back to Disiapkan', async () => {
    const t0 = Date.now();
    timing.t0 = t0;
    const watcher = poll(t0 + 10_000);
    await ticket.getByRole('button', { name: /^Tandai Siap/ }).click();
    timing.ready_tap_ms = Date.now() - t0;
    const undo = ticket.getByRole('button', { name: /^Urungkan/ });
    await expect(undo).toBeVisible();
    await kitchen.page.waitForTimeout(1_200);
    await undo.click();
    timing.undo_tap_ms = Date.now() - t0;
    expect(timing.undo_tap_ms).toBeLessThan(3_000);
    await snap(tv.page, GROUP, '15-a1-tv-during-hold');
    await expect(kitchen.page.locator('#sr-status')).toContainText(`${code} dikembalikan ke Disiapkan.`);
    await expect(ticket.getByRole('button', { name: /^Tandai Siap/ })).toBeVisible();
    await snap(kitchen.page, GROUP, '15-a2-kitchen-undone');
    // past the 5 s hold, an announce_held run and a margin
    await watcher;
    await snap(tv.page, GROUP, '15-a3-tv-after-window');
    await snap(phone.page, GROUP, '15-a4-phone-after-window');
  });

  const sinceT0 = (m: { t: number }) => m.t >= timing.t0;
  const tvReadyEvents = tvSse.messages.filter(
    (m) => sinceT0(m) && /^tv\.order_(ready|recalled)$/.test(m.event) && m.data.includes(code),
  );
  const phoneReadyEvents = phoneSse.messages.filter((m) => {
    if (!sinceT0(m) || m.event !== 'order') return false;
    const s = parse(m);
    return s.status === 'ready' || s.ready_at != null;
  });
  const tvDomReady = tvDom.filter((c) => sinceT0(c) && (c.name === 'ready' || c.name === 'call') && (c.value ?? '').includes(code));
  const phoneDomReady = phoneDom.filter(
    (c) => sinceT0(c) && ((c.name === 'state' && c.value === 'tracking-ready') || /siap diambil/i.test(c.value ?? '')),
  );
  const pollReady = polls.filter((p) => p.tvReady.includes(code) || p.tvCall === code || p.status === 'ready' || p.readyAt != null);
  const undoEvidence = {
    code,
    timing,
    polls: polls.length,
    poll_ready: pollReady,
    tv_ready_events: tvReadyEvents,
    phone_ready_events: phoneReadyEvents,
    tv_dom_ready: tvDomReady,
    phone_dom_ready: phoneDomReady,
    tv_stream: tvSse.messages.filter((m) => m.event !== 'ping').map((m) => ({ ...m, t: m.t - timing.t0 })),
    phone_stream: phoneSse.messages.filter((m) => m.event !== 'ping').map((m) => ({ ...m, t: m.t - timing.t0, data: m.data.slice(0, 160) })),
    tv_dom: tvDom.map((c: DomChange) => ({ ...c, t: c.t - timing.t0 })),
    phone_dom: phoneDom.map((c: DomChange) => ({ ...c, t: c.t - timing.t0 })),
  };
  await saveJson(GROUP, '15-a-undo-window', undoEvidence);

  await test.step('in the window: no ready on the TV stream, TV DOM, phone stream, phone DOM or any public snapshot', async () => {
    expect(polls.length).toBeGreaterThan(20);
    expect.soft(tvReadyEvents, 'TV stream: tv.order_ready / tv.order_recalled with the code').toEqual([]);
    expect.soft(tvDomReady, 'TV DOM: the code in "Siap Diambil" or the live call card').toEqual([]);
    expect.soft(phoneReadyEvents, 'phone stream: an order event with status ready or ready_at').toEqual([]);
    expect.soft(phoneDomReady, 'phone DOM: tracking-ready or "siap diambil"').toEqual([]);
    expect.soft(pollReady, 'public snapshots during the hold').toEqual([]);
    await expect.soft(stateOf(phone.page)).toHaveAttribute('data-order-state', 'tracking-preparing');
  });

  await test.step('positive control: "Tandai Siap" without undo reaches the TV live card and the phone after the 5 s hold', async () => {
    const t2 = Date.now();
    await ticket.getByRole('button', { name: /^Tandai Siap/ }).click();
    await expect(tv.page.locator('#tv-call-code')).toHaveText(code, { timeout: 15_000 });
    const tvAt = Date.now() - t2;
    // the newest call sits in the live card of "Siap Diambil", not in the list under it (04 3.x)
    await expect(tv.page.getByRole('region', { name: 'Siap Diambil' })).toContainText(code);
    await expect(tv.page.locator('#tv-prep-list')).not.toContainText(code);
    await expect(stateOf(phone.page)).toHaveAttribute('data-order-state', 'tracking-ready', { timeout: 15_000 });
    const phoneAt = Date.now() - t2;
    const readyEvent = tvSse.messages.find((m) => m.t >= t2 && m.event === 'tv.order_ready' && m.data.includes(code));
    expect(readyEvent, 'TV stream carries tv.order_ready for the code').toBeTruthy();
    const firstTvDom = tvDom.find((c) => c.t >= t2 && (c.name === 'ready' || c.name === 'call') && (c.value ?? '').includes(code));
    const control = { tv_ready_after_ms: tvAt, phone_ready_after_ms: phoneAt, first_tv_dom_ms: firstTvDom ? firstTvDom.t - t2 : null, ready_event: readyEvent };
    await saveJson(GROUP, '15-a-positive-control', control);
    // the hold: nothing public before 5 s (a little slack for the two clocks)
    expect.soft(control.first_tv_dom_ms ?? 0, 'TV showed ready before the 5 s hold ended').toBeGreaterThanOrEqual(4_500);
    await snap(tv.page, GROUP, '15-a5-tv-control-ready');
    await snap(phone.page, GROUP, '15-a6-phone-control-ready');
  });
});

test('13.2-6 void and refund: manager without PIN gets C-22; with the owner PIN and "Dikembalikan lewat dashboard Midtrans" the kitchen shows the void band, the TV removes the code, the phone shows the refund pending; the owner marks it refunded and the phone updates', async ({
  browser,
}) => {
  const { server, api, fixtures } = pm;
  const created = await api.placeOrder({ tableToken: tableToken(fixtures, 9), payment: 'qris', lines: [{ item: 'Kentang Goreng' }] });
  const paid = await api.demoSettle(created.public_token);
  const code = paid.queue_code!;
  const token = created.public_token;
  const offset = paid.outlet.utc_offset_minutes;
  const evidence: Record<string, unknown> = { code, token };

  const tv = await openDevice(browser, 'tv', server);
  const tvSse = await recordSse(tv.page);
  const tvDom = await watchDom(tv.page, TV_WATCH);
  await tv.page.goto('/tv/demo');
  await expect(tv.page.locator('#tv-prep-list')).toContainText(code);

  const phone = await openDevice(browser, 'phone', server);
  const phoneSse = await recordSse(phone.page);
  await phone.page.goto(created.order_url);
  await expect(stateOf(phone.page)).toHaveAttribute('data-order-state', 'tracking-queued');

  const kitchen = await openDevice(browser, 'kitchen', server);
  await loginStaff(kitchen.context, server, DEMO_STAFF.kitchen);
  await kitchen.page.goto('/staff/antrean');
  const ticket = kitchen.page.getByRole('article', { name: code });
  await expect(ticket).toBeVisible();

  const manager = await openDevice(browser, 'cashier', server);
  await loginStaff(manager.context, server, fixtureStaff(fixtures, 'MANAGERA'));
  await manager.page.goto('/staff/laporan');
  const dialog = manager.page.getByRole('dialog', { name: `Batalkan Pesanan ${code}` });
  const pin = dialog.getByRole('textbox', { name: 'PIN pemilik' });
  const pinError = async () => {
    const id = await pin.getAttribute('id');
    const el = manager.page.locator(`[id="${id}-js-error"]`);
    return (await el.count()) ? ((await el.textContent()) ?? '').trim() : '';
  };

  await test.step('manager opens the void dialog from "Pesanan hari ini" and fills reason and "Dikembalikan lewat dashboard Midtrans"', async () => {
    await manager.page.getByRole('link', { name: `Batalkan Pesanan ${code}` }).click();
    await expect(dialog).toBeVisible();
    await dialog.getByRole('textbox', { name: 'Alasan pembatalan' }).fill(REASON);
    await dialog.getByRole('radio', { name: /^Dikembalikan lewat dashboard Midtrans/ }).check();
  });

  await test.step('without the owner and without the PIN: the dialog names both fields and sends nothing (recorded)', async () => {
    let sent = 0;
    const count = (r: { url(): string }) => {
      if (r.url().includes(`/void`)) sent += 1;
    };
    manager.page.on('request', count);
    await dialog.getByRole('button', { name: 'Batalkan Pesanan Ini' }).click();
    await manager.page.waitForTimeout(500);
    manager.page.off('request', count);
    const select = dialog.getByRole('combobox', { name: 'Pemilik yang menyetujui' });
    const selectId = await select.getAttribute('id');
    evidence.both_missing = {
      requests_sent: sent,
      owner_message: ((await manager.page.locator(`[id="${selectId}-js-error"]`).textContent()) ?? '').trim(),
      pin_message: await pinError(),
    };
    await snap(manager.page, GROUP, '15-b1-void-both-missing');
  });

  await test.step('owner chosen, PIN empty: 403 STEP_UP_REQUIRED and C-22 under the PIN; the order stays paid', async () => {
    await dialog.getByRole('combobox', { name: 'Pemilik yang menyetujui' }).selectOption({ label: 'Pemilik Demo' });
    const answer = manager.page.waitForResponse((r) => r.url().endsWith('/void') && r.request().method() === 'POST');
    await dialog.getByRole('button', { name: 'Batalkan Pesanan Ini' }).click();
    const res = await answer;
    expect(res.status()).toBe(403);
    expect(((await res.json()) as { error: { code: string } }).error.code).toBe('STEP_UP_REQUIRED');
    await expect.poll(pinError).toBe(C22_VOID);
    expect((await api.order(token)).status).toBe('queued');
    await expect(tv.page.locator('#tv-prep-list')).toContainText(code);
    await snap(manager.page, GROUP, '15-b2-void-c22');
  });

  const tVoid = Date.now();
  await test.step('owner PIN entered: the void succeeds and the report says so', async () => {
    await pin.fill(DEMO_STAFF.owner.pin);
    const answer = manager.page.waitForResponse((r) => r.url().endsWith('/void') && r.request().method() === 'POST');
    await dialog.getByRole('button', { name: 'Batalkan Pesanan Ini' }).click();
    expect((await answer).status()).toBe(200);
    await manager.page.waitForURL(/\/staff\/laporan\?.*ok=order-voided/);
    const row = dbRows<{ status: string; payment_status: string; void_reason: string }>(
      server,
      `SELECT status, payment_status, void_reason FROM orders WHERE public_token = '${token}'`,
    )[0];
    expect(row).toEqual({ status: 'voided', payment_status: 'paid', void_reason: REASON });
    await snap(manager.page, GROUP, '15-b3-laporan-voided', { fullPage: true });
  });

  await test.step('kitchen shows the void band with the reason', async () => {
    await expect(ticket).toContainText('BATAL / VOID: STOP MASAK', { timeout: 10_000 });
    await expect(ticket).toContainText(REASON);
    await snap(kitchen.page, GROUP, '15-b4-kitchen-void-band');
  });

  await test.step('TV removes the code (tv.order_removed on the stream)', async () => {
    await expect(tv.page.locator('#tv-prep-list')).not.toContainText(code, { timeout: 10_000 });
    await expect(tv.page.locator('#tv-ready')).not.toContainText(code);
    const removed = tvSse.messages.find((m) => m.t >= tVoid && m.event === 'tv.order_removed');
    expect(removed && parse(removed)).toMatchObject({ code });
    expect(Object.keys(parse(removed!)).sort()).toEqual(['code', 'seq']);
    evidence.tv_removed = removed;
    evidence.tv_dom_after_void = tvDom.filter((c) => c.t >= tVoid).map((c) => ({ ...c, t: c.t - tVoid }));
    await snap(tv.page, GROUP, '15-b5-tv-code-removed');
  });

  await test.step('phone shows C7 final-voided with the refund pending', async () => {
    await expect(stateOf(phone.page)).toHaveAttribute('data-order-state', 'final-voided', { timeout: 10_000 });
    await expect(phone.page.getByRole('heading', { level: 1, name: 'Pesanan dibatalkan outlet' })).toBeVisible();
    await expect(phone.page.locator('main')).toContainText('Uangmu sedang dikembalikan');
    await expect(phone.page.locator('main')).toContainText(`Alasan: ${REASON}.`);
    await snap(phone.page, GROUP, '15-b6-phone-refund-pending', { fullPage: true });
  });

  await test.step('"Perlu Pengembalian Uang" lists the payment as not yet refunded', async () => {
    const refunds = manager.page.getByRole('region', { name: 'Perlu Pengembalian Uang' });
    await expect(refunds.locator('li', { hasText: code })).toContainText('Belum dikembalikan');
  });

  const owner = await openDevice(browser, 'cashier', server);
  await loginStaff(owner.context, server, DEMO_STAFF.owner);
  const tMark = Date.now();
  let refundedAt = 0;
  await test.step('owner marks the refund done ("Lewat dashboard Midtrans", "Tandai Sudah Dikembalikan")', async () => {
    await owner.page.goto('/staff/laporan');
    const entry = owner.page.getByRole('region', { name: 'Perlu Pengembalian Uang' }).locator('li', { hasText: code });
    await entry.getByRole('radio', { name: 'Lewat dashboard Midtrans' }).check();
    await Promise.all([
      owner.page.waitForURL(/\/staff\/laporan/),
      entry.getByRole('button', { name: 'Tandai Sudah Dikembalikan' }).click(),
    ]);
    const marked = owner.page.getByRole('region', { name: 'Perlu Pengembalian Uang' }).locator('li', { hasText: code });
    await expect(marked).toContainText(/Dikembalikan pukul \d{2}\.\d{2} oleh Pemilik Demo/);
    const pay = dbRows<{ status: string; refund_method: string; refunded_at: number }>(
      server,
      `SELECT p.status, p.refund_method, p.refunded_at FROM payments p JOIN orders o ON o.id = p.order_id WHERE o.public_token = '${token}' AND p.status = 'refunded'`,
    );
    expect(pay).toHaveLength(1);
    expect(pay[0].refund_method).toBe('gateway_dashboard');
    refundedAt = pay[0].refunded_at;
    await snap(owner.page, GROUP, '15-b7-owner-marked-refunded', { fullPage: true });
  });

  const refundedText = `Uang sudah dikembalikan pukul ${hhmm(refundedAt, offset)}.`;
  await test.step('the open phone page updates to "Uang sudah dikembalikan pukul {jam}." without a reload', async () => {
    const after = phoneSse.messages.filter((m) => m.t >= tMark && m.event === 'order');
    evidence.phone_events_after_mark = after.map((m) => ({ t: m.t - tMark, refund: parse(m).refund, status: parse(m).status }));
    await expect.soft(phone.page.locator('main')).toContainText(refundedText, { timeout: 10_000 });
    evidence.phone_events_after_mark = phoneSse.messages
      .filter((m) => m.t >= tMark && m.event === 'order')
      .map((m) => ({ t: m.t - tMark, refund: parse(m).refund, status: parse(m).status }));
    evidence.phone_main_text_without_reload = (await phone.page.locator('main').innerText()).slice(0, 600);
    await snap(phone.page, GROUP, '15-b8-phone-after-mark-no-reload', { fullPage: true });
  });

  await test.step('diagnosis: after a reload the server-rendered page shows the refund time', async () => {
    await phone.page.reload();
    await expect.soft(phone.page.locator('main')).toContainText(refundedText);
    evidence.phone_main_text_after_reload = (await phone.page.locator('main').innerText()).slice(0, 600);
    await snap(phone.page, GROUP, '15-b9-phone-after-reload', { fullPage: true });
  });

  await saveJson(GROUP, '15-b-void-refund', evidence);
});
