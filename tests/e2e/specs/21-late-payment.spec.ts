/**
 * BUILD_SPEC 13.2 additional, late payment after cancel: "simulator settlement on a cancelled
 * order: `alert.created` on Kasir, C-09 on the phone, entry in "Perlu Pengembalian Uang"".
 *
 * Spec read for these checks: 7.3 step 4 (paid and the order is cancelled: attempt
 * `paid_unapplied`, alert `late_payment`, never revive the order, publish `PaymentNeedsRefund`),
 * 7.7 (demo settle inserts a simulator `settlement` row and the real pipeline runs), 5.3 (demo
 * routes), 4.3 and 6.4 (`PaymentNeedsRefund` gives `payment.needs_refund` and, for late or double
 * payments, `alert.created` with a `StaffAlert` on C streams; the customer order stream gets
 * `order`), 10.1 C7 `final-late-payment` (C-09 "Pembayaran QRIS masuk setelah pesanan
 * dibatalkan. Uangmu tercatat dan akan dikembalikan. Tunjukkan halaman ini ke kasir." with
 * "Tampilkan Bukti Bayar"), 10.2 S2 alerts banner ("Pembayaran QRIS terlambat Rp{n} untuk pesanan
 * {kode}. Uang pembeli perlu dikembalikan." with "Lihat Detail"), 10.2 S7 "Perlu Pengembalian
 * Uang" (owner sees "Tandai Sudah Dikembalikan"), 5.5 `GET /api/admin/refunds`, 06 SEC-23.
 *
 * Test 1 runs the scenario exactly as 13.2 words it. Test 2 is a probe for the parts after the
 * trigger: it makes a QRIS settlement land while the customer's cancel is in flight (the real
 * 7.3 pipeline decides), and when that yields a late payment it checks the same three places.
 */
import { expect, test } from '@playwright/test';
import type { Browser } from '@playwright/test';
import { DEMO_STAFF, openDevice, openStaffDevice, snap, tableToken, usePmServer } from '../support';
import type { Device, OrderSnapshot, StaffDevice } from '../support';
import { GROUP, cookieHeader, markNoReload, readSse, saveEvidence, sleep, waitFor } from './extra-a/common';
import type { SseEvent } from './extra-a/common';

const pm = usePmServer();

const C09 = 'Pembayaran QRIS masuk setelah pesanan dibatalkan. Uangmu tercatat dan akan dikembalikan. Tunjukkan halaman ini ke kasir.';
const rupiah = (n: number) => `Rp${String(n).replace(/\B(?=(\d{3})+(?!\d))/g, '.')}`;
const alertRe = (amount: number) =>
  new RegExp(`Pembayaran QRIS terlambat ${rupiah(amount).replace('.', '\\.')} untuk pesanan (\\S+|ini)\\. Uang pembeli perlu dikembalikan\\.`);

async function kasirListening(browser: Browser) {
  const kasir = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.cashier);
  await kasir.page.goto('/staff/kasir');
  await expect(kasir.page.getByLabel('Pindai atau ketik kode tagihan')).toBeVisible();
  const stream = readSse(`${pm.server.url}/api/staff/events`, await cookieHeader(kasir.context, pm.server.url));
  expect(await stream.ready).toBe(200);
  return { kasir, stream };
}

async function qrisOrder(table: number): Promise<{ token: string; total: number }> {
  const created = await pm.api.placeOrder({ tableToken: tableToken(pm.fixtures, table), payment: 'qris', lines: [{ item: 'Es Teh Manis' }] });
  // the simulator charge must be pending (not creating) before anything pays it
  await waitFor(async () => (await pm.api.order(created.public_token)).qris?.status === 'pending', 10_000, 100);
  return { token: created.public_token, total: created.order.totals.total };
}

/** The three places 13.2 names, for a late payment of `amount` on order `token`. */
async function checkLatePaymentEverywhere(
  browser: Browser,
  label: string,
  ctx: { token: string; amount: number; kasir: StaffDevice; staffEvents: SseEvent[]; phone?: Device },
) {
  const out: Record<string, unknown> = {};
  // 1. Kasir: the staff stream sent alert.created, and the banner shows it
  const alertEvent = await waitFor(async () => ctx.staffEvents.find((e) => e.event === 'alert.created'), 10_000).catch(() => null);
  out.alertCreated = alertEvent?.value ?? null;
  out.needsRefundEvent = ctx.staffEvents.find((e) => e.event === 'payment.needs_refund') ?? null;
  const banner = ctx.kasir.page.locator('#ks-alerts');
  await expect(banner, 'alerts banner on Kasir').toBeVisible({ timeout: 10_000 });
  out.kasirBanner = (await banner.innerText()).replace(/\s+/g, ' ').trim();
  await snap(ctx.kasir.page, GROUP, `${label}-kasir-alert`);
  expect(out.kasirBanner as string).toMatch(alertRe(ctx.amount));
  await expect(banner.getByRole('button', { name: 'Lihat Detail' })).toBeVisible();
  expect(alertEvent, 'alert.created on the staff stream').not.toBeNull();
  expect((alertEvent!.value.data as { kind?: string; amount?: number }).kind).toBe('late_payment');
  expect((alertEvent!.value.data as { amount?: number }).amount).toBe(ctx.amount);

  // 2. Phone: C7 final-late-payment with C-09 and the proof of payment
  const phone = ctx.phone ?? (await openDevice(browser, 'phone', pm.server));
  if (!ctx.phone) await phone.page.goto(`/pesanan/${ctx.token}`);
  await expect(phone.page.locator('[data-order-doc]')).toHaveAttribute('data-order-state', 'final-late-payment', { timeout: 15_000 });
  const late = phone.page.locator('[data-late]');
  // title and body are separate paragraphs of the banner: compare the rendered text
  await expect(late).toContainText(C09, { useInnerText: true });
  await late.getByText('Tampilkan Bukti Bayar').click();
  await expect(late).toContainText(rupiah(ctx.amount));
  out.phoneLateText = (await late.innerText()).replace(/\s+/g, ' ').trim();
  await snap(phone.page, GROUP, `${label}-phone-c09`);

  // 3. Laporan: "Perlu Pengembalian Uang" lists the payment; the owner can mark it refunded
  const owner = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.owner);
  await owner.page.goto('/staff/laporan');
  const refunds = owner.page.locator('#refunds');
  await expect(refunds.locator('#refunds-title')).toHaveText('Perlu Pengembalian Uang');
  // rerun-1 test fix: 5.5 lists pending refunds first, then those refunded in the last 7 days, so
  // an earlier payment of the same amount that was marked returned is a second entry; this
  // payment's entry is the one still "Belum dikembalikan".
  const entry = refunds.locator('li.adm-refund', { hasText: rupiah(ctx.amount) }).filter({ hasText: 'Belum dikembalikan' });
  await expect(entry).toHaveCount(1);
  await expect(entry).toContainText('Pembayaran QRIS terlambat');
  await expect(entry).toContainText('Belum dikembalikan');
  await expect(entry.getByRole('button', { name: 'Tandai Sudah Dikembalikan' })).toBeVisible();
  out.refundEntry = (await entry.innerText()).replace(/\s+/g, ' ').trim();
  await snap(owner.page, GROUP, `${label}-laporan-refunds`, { locator: refunds });
  return out;
}

test.describe('13.2 additional: late payment after cancel', () => {
  test('simulator settlement on a cancelled QRIS order: alert.created on Kasir, C-09 on the phone, entry in Perlu Pengembalian Uang', async ({ browser }) => {
    await pm.api.resetLimits();
    const { kasir, stream } = await kasirListening(browser);
    try {
      const order = await qrisOrder(5);
      // the customer sees the QR on C4, then cancels the order there
      const phone = await openDevice(browser, 'phone', pm.server);
      await phone.page.goto(`/pesanan/${order.token}`);
      await expect(phone.page.locator('[data-order-doc]')).toHaveAttribute('data-order-state', 'qris-pending');
      await phone.page.locator('[data-dialog-open="dlg-cancel"]').click();
      await phone.page.locator('#dlg-cancel [data-action="cancel"]').click();
      await expect(phone.page.locator('[data-order-doc]')).toHaveAttribute('data-order-state', 'final-cancelled', { timeout: 15_000 });
      const cancelled = await pm.api.order(order.token);
      await snap(phone.page, GROUP, 'late-cancelled-c7');

      // the simulator settles the charge after the cancel (13.2)
      const settle = await pm.api.raw('POST', `/api/demo/orders/${order.token}/settle`);
      const settleBody = await settle.json().catch(async () => settle.text());
      const after = await pm.api.order(order.token);
      await sleep(1_500);
      const evidence: Record<string, unknown> = {
        cancelled: { status: cancelled.status, cancelled_by: cancelled.cancelled_by, qris: cancelled.qris },
        settle: { status: settle.status(), body: settleBody },
        after: { status: after.status, payment_status: after.payment_status, late_payment: after.late_payment },
        staffEvents: stream.events.map((e) => ({ t: e.t, event: e.event })),
      };
      await saveEvidence('late-payment-simulator', evidence);
      expect(settle.status(), `demo settle on a cancelled order answered ${settle.status()} ${JSON.stringify(settleBody)}`).toBe(200);
      expect(after.status, 'never revive a cancelled order (D-10)').toBe('cancelled');
      expect(after.late_payment, 'the snapshot carries the late payment').not.toBeNull();
      const downstream = await checkLatePaymentEverywhere(browser, 'late-simulator', {
        token: order.token,
        amount: order.total,
        kasir,
        staffEvents: stream.events,
        phone,
      });
      await saveEvidence('late-payment-simulator', { ...evidence, downstream });
    } finally {
      stream.close();
    }
  });

  test('probe: a settlement that lands while the cancel is in flight becomes a late payment shown on Kasir, the phone and Laporan', async ({ browser }) => {
    // rerun-1 test fix: the first test of this file leaves its late payment pending on the same
    // server (it checks "Tandai Sudah Dikembalikan" without pressing it), so the Kasir banner showed
    // the summary for two payments and Laporan two Rp5.000 entries. The owner marks every pending
    // payment returned first (5.5 mark-refunded), so the probe sees only the payment its race makes.
    const owner = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.owner);
    for (const r of await owner.session.get<Array<{ payment_id: string; status: string }>>('/api/admin/refunds')) {
      if (r.status === 'pending') await owner.session.post(`/api/admin/payments/${r.payment_id}/mark-refunded`, { method: 'gateway_dashboard' });
    }
    await owner.close();
    const { kasir, stream } = await kasirListening(browser);
    // The customer's phone stays on the order page (C4) through the race, so C-09 has to arrive
    // over the order stream with nobody touching the phone.
    const phone = await openDevice(browser, 'phone', pm.server);
    try {
      const attempts: Array<Record<string, unknown>> = [];
      let late: { token: string; total: number; snap: OrderSnapshot; noReload: () => Promise<{ marker: boolean; navigations: number }>; seenAt: number } | null = null;
      for (let i = 0; i < 40 && !late; i += 1) {
        await pm.api.resetLimits();
        const order = await qrisOrder((i % 10) + 1);
        await phone.page.goto(`/pesanan/${order.token}`);
        await expect(phone.page.locator('[data-order-doc]')).toHaveAttribute('data-order-state', 'qris-pending');
        const noReload = await markNoReload(phone.page);
        const cancel = () => pm.api.raw('POST', `/api/orders/${order.token}/cancel`, undefined, { idempotencyKey: true });
        const settle = () => pm.api.raw('POST', `/api/demo/orders/${order.token}/settle`);
        const settleFirst = i % 2 === 0;
        const gapMs = Math.floor(i / 2) % 3; // 0, 1 or 2 ms between the two requests
        const [a, b] = await Promise.all([
          (settleFirst ? settle : cancel)(),
          (async () => {
            if (gapMs) await sleep(gapMs);
            return (settleFirst ? cancel : settle)();
          })(),
        ]);
        const s = await pm.api.order(order.token);
        attempts.push({ i, settleFirst, gapMs, first: a.status(), second: b.status(), status: s.status, payment: s.payment_status, late: Boolean(s.late_payment) });
        if (s.late_payment) late = { token: order.token, total: order.total, snap: s, noReload, seenAt: Date.now() };
      }
      await saveEvidence('late-payment-race-attempts', attempts);
      expect(late, `no settlement landed after a cancel in ${attempts.length} tries: ${JSON.stringify(attempts.slice(-6))}`).not.toBeNull();
      expect(late!.snap.status).toBe('cancelled');
      const downstream = await checkLatePaymentEverywhere(browser, 'late-race', {
        token: late!.token,
        amount: late!.total,
        kasir,
        staffEvents: stream.events,
        phone,
      });
      const phoneNav = await late!.noReload();
      await saveEvidence('late-payment-race', {
        attempts: attempts.length,
        lateSnapshot: { status: late!.snap.status, payment_status: late!.snap.payment_status, late_payment: late!.snap.late_payment },
        downstream,
        phoneNav,
        phoneConsoleErrors: phone.consoleErrors,
        staffEvents: stream.events.map((e) => ({ t: e.t, event: e.event, data: e.event === 'alert.created' ? e.data : undefined })),
      });
      // The phone that was on C4 during the race turned to C-09 by itself: the test never
      // navigated it after the race. order.js swaps to another view (C4 to C7, and a late payment
      // arriving) with its own stream-driven reload (at most three per 30 s), so `navigations` is
      // recorded as evidence, not asserted; 13.2 asks for no reload only in the reconnect item.
      expect(phone.page.url()).toBe(`${pm.server.url}/pesanan/${late!.token}`);
    } finally {
      stream.close();
    }
  });
});
