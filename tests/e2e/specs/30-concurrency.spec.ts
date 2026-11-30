/**
 * BUILD_SPEC 13.3 "Concurrency and robustness" against the release binary (WP-QA, 12.9).
 *
 * API level only: every client is a Playwright request context (a phone, a cashier) or a raw
 * `node:http` stream; no browser is needed. Each test builds its own data and is independent
 * of the others; the 40-payment test runs first so that, on the fresh database of this file,
 * its queue numbers are literally 1 to 40.
 *
 * - 13.3-queue-40: 40 orders become paid at the same moment (16 cash bills confirmed by two
 *   cashiers, 20 counter cash orders, 4 QRIS settlements through the payment worker): queue
 *   numbers 1 to 40, no gap, no duplicate (3.4.7, 3.5).
 * - 13.3-cash-20: 20 parallel `confirm-cash` requests on one bill with 20 different keys from two
 *   cashiers: one 200, nineteen 409 and one payment row, read through the daily report's
 *   `cash_by_staff` (a COUNT over the payments table), never from the database (3.4.7, 4.6, 5.4).
 * - 13.3-sse-6: six streams opened at once on one order token: exactly one 429 (6.3 PER_ORDER = 5).
 * - 13.3-restart-qris: the server is killed (SIGKILL) while a QRIS charge waits for the gateway,
 *   then restarted on the same data: the `creating` attempt survives, is still `creating` just
 *   before 2 min, and the sweeper fails it (and clears its `in_progress` key) after 2 min,
 *   driven by /_test/advance-clock and /_test/run-jobs (3.4.3, 3.4.7, 7.2 step 5, 7.5).
 *   The simulator answers a charge at once, so the crash window is made with a local mock of
 *   the Midtrans charge endpoint (MIDTRANS_BASE_URL_OVERRIDE, test only) that holds the call.
 *   midtrans mode refuses POS_DEMO=true, and POS_DEMO=false refuses a demo database, so this
 *   test runs its own server on PM_PORT with a database made by `pesan-mandiri init`.
 *
 * k6 method (k6-load-testing skill; k6 itself is not installed and nothing may be installed):
 * a 1-VU smoke of each request shape in outlet uji-b before every burst, explicit thresholds as
 * hard assertions (checks alone pass nothing), every request timed, trends and the peak of
 * requests in flight recorded. Evidence: tests/e2e/evidence/concurrency/.
 */
import { randomBytes, randomUUID } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { performance } from 'node:perf_hooks';
import { expect, test } from '@playwright/test';
import type { APIResponse } from '@playwright/test';
import {
  PmApi,
  copyEvidence,
  fixtureStaff,
  pmBin,
  pmPort,
  runRoot,
  saveJson,
  startServer,
  tableToken,
  usePmServer,
} from '../support';
import type { OrderCreated, OrderSnapshot, PaymentMethod, PmServer } from '../support';
import {
  brief,
  businessDate,
  canonical,
  cartLines,
  logMs,
  loginStaffApi,
  okJson,
  openSse,
  peakInFlight,
  queueNumber,
  quoteTotals,
  responsesOf,
  runCli,
  sseData,
  startEnv,
  startMockGateway,
  tally,
  timed,
  trend,
} from './concurrency/helpers';
import type {
  ApiStaff,
  BillDetail,
  CashConfirmed,
  CounterOrderCreated,
  DailyReport,
  ErrorBody,
  MockGateway,
  Outcome,
  ReportOrderRow,
  SseConn,
} from './concurrency/helpers';

const GROUP = 'concurrency';
const pm = usePmServer();

const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
const sum = (xs: number[]) => xs.reduce((a, b) => a + b, 0);
const range = (from: number, n: number) => Array.from({ length: n }, (_, k) => from + k);

/** Payment rows behind the report's cash split: confirmations and rupiah, per staff and in total. */
function cashRows(report: DailyReport) {
  return {
    confirmations: sum(report.cash_by_staff.map((c) => c.confirmations)),
    amount: sum(report.cash_by_staff.map((c) => c.amount)),
    by_staff: Object.fromEntries(report.cash_by_staff.map((c) => [c.staff_id, c.confirmations])),
  };
}

test('13.3-queue-40: 40 concurrent paid orders get queue numbers 1 to 40 without gaps', async () => {
  const { server, api, fixtures } = pm;
  const ev: Record<string, unknown> = {
    item: '13.3-queue-40',
    spec: 'BUILD_SPEC 13.3; 3.4.7 duplicate or skipped queue numbers; 3.5 orders.queue_code',
    server: { port: server.port, run_dir: server.runDir, bin: pmBin() },
  };
  const staff: ApiStaff[] = [];
  const devices: PmApi[] = [];
  try {
    const menuA = await api.menu('demo');
    const date = businessDate(menuA.server_now, menuA.outlet.utc_offset_minutes);
    ev.business_date = date;
    const manager = await loginStaffApi(server, fixtureStaff(fixtures, 'MANAGERA'));
    staff.push(manager);
    const kasir = [
      await loginStaffApi(server, fixtureStaff(fixtures, 'KASIRA')),
      await loginStaffApi(server, fixtureStaff(fixtures, 'KASIR2A')),
    ];
    staff.push(...kasir);
    const rowsBefore = await manager.get<ReportOrderRow[]>(`/api/admin/reports/daily/orders?date=${date}`);
    const base = rowsBefore.length;
    ev.paid_orders_before = base;

    await test.step('smoke at 1 VU: one request of each burst kind, in outlet uji-b (its own queue counter)', async () => {
      const kasirB = await loginStaffApi(server, fixtureStaff(fixtures, 'KASIRB'));
      staff.push(kasirB);
      const phoneB = await PmApi.open(server);
      devices.push(phoneB);
      const menuB = await phoneB.menu('uji-b');
      const tableB = tableToken(fixtures, 1, 'b');
      const wish = [{ item: 'Teh Hangat B', options: ['Besar B'] }];
      const cash = await phoneB.placeOrder({ tableToken: tableB, outlet: 'uji-b', payment: 'cash', lines: wish });
      const bill = await kasirB.get<BillDetail>(`/api/staff/bills/${cash.order.bill?.code}`);
      const confirmed = await kasirB.post<CashConfirmed>(
        `/api/staff/bills/${bill.order_id}/confirm-cash`,
        { amount_received: bill.total, expected_total: bill.total },
        { idempotencyKey: randomUUID() },
      );
      const linesB = cartLines(menuB, wish);
      const quoteB = await quoteTotals(phoneB.http, server.origin, { kind: 'counter', outlet_slug: 'uji-b' }, 'takeaway', linesB, menuB.menu_version);
      const counter = await kasirB.post<CounterOrderCreated>(
        '/api/staff/orders',
        { lines: linesB, nickname: null, expected_total: quoteB.totals.total, payment: { method: 'cash', amount_received: quoteB.totals.total } },
        { idempotencyKey: randomUUID() },
      );
      let qris = 'not run: outlet uji-b offers no QRIS';
      if (menuB.outlet.qris_available) {
        const q = await phoneB.placeOrder({ tableToken: tableB, outlet: 'uji-b', payment: 'qris', lines: wish });
        await phoneB.demoSettle(q.public_token);
        await expect.poll(async () => (await phoneB.order(q.public_token)).payment_status, { timeout: 20_000 }).toBe('paid');
        qris = `paid, ${(await phoneB.order(q.public_token)).queue_code}`;
      }
      ev.smoke = { confirm_cash: confirmed.queue_code, counter_cash: counter.cash?.queue_code ?? null, qris_settle: qris };
      expect(confirmed.order_id).toBe(bill.order_id);
      expect(counter.cash?.queue_no ?? 0).toBeGreaterThan(0);
    });

    const phones = await Promise.all(range(0, 7).map(() => PmApi.open(server)));
    devices.push(...phones);
    type CustomerOrder = { i: number; phone: PmApi; token: string; method: PaymentMethod; billCode: string | null; orderId: string | null; total: number };
    const customer: CustomerOrder[] = [];
    await test.step('20 unpaid customer orders (16 cash bills, 4 QRIS charges) from 7 phones on tables 1 to 10', async () => {
      // within 4.5: at most 3 unpaid per phone, 8 per table, 20 per IP
      for (let i = 0; i < 20; i++) {
        const method: PaymentMethod = i % 5 === 4 ? 'qris' : 'cash';
        const phone = phones[i % 7];
        const created = await phone.placeOrder({ tableToken: tableToken(fixtures, (i % 10) + 1), payment: method, lines: [{ item: 'Es Teh Manis' }] });
        customer.push({ i, phone, token: created.public_token, method, billCode: created.order.bill?.code ?? null, orderId: null, total: created.order.totals.total });
      }
      let k = 0;
      for (const c of customer.filter((o) => o.method === 'cash')) {
        const bill = await kasir[k++ % 2].get<BillDetail>(`/api/staff/bills/${c.billCode}`);
        c.orderId = bill.order_id;
        c.total = bill.total;
        expect(bill.payment_status).toBe('unpaid');
      }
      for (const c of customer.filter((o) => o.method === 'qris')) {
        expect((await c.phone.order(c.token)).qris?.status).toBe('pending');
      }
    });

    const counterLines = cartLines(menuA, [{ item: 'Air Mineral' }]);
    const counterQuote = await quoteTotals(api.http, server.origin, { kind: 'counter', outlet_slug: 'demo' }, 'takeaway', counterLines, menuA.menu_version);
    const cashBills = customer.filter((c) => c.method === 'cash');
    const qrisOrders = customer.filter((c) => c.method === 'qris');
    const tasks: Array<{ kind: string; label: string; run: () => Promise<APIResponse> }> = [];
    for (let j = 0; j < 20; j++) {
      const counterBy = kasir[j % 2];
      const counterKey = randomUUID();
      tasks.push({
        kind: 'counter-cash',
        label: `counter-${j + 1} by ${counterBy.code}`,
        run: () =>
          counterBy.raw(
            'POST',
            '/api/staff/orders',
            { lines: counterLines, nickname: null, expected_total: counterQuote.totals.total, payment: { method: 'cash', amount_received: 50_000 } },
            { idempotencyKey: counterKey },
          ),
      });
      const bill = cashBills[j];
      if (bill) {
        const confirmBy = kasir[(j + 1) % 2];
        const confirmKey = randomUUID();
        tasks.push({
          kind: 'confirm-cash',
          label: `bill-${bill.i + 1} by ${confirmBy.code}`,
          run: () =>
            confirmBy.raw(
              'POST',
              `/api/staff/bills/${bill.orderId}/confirm-cash`,
              { amount_received: 50_000, expected_total: bill.total },
              { idempotencyKey: confirmKey },
            ),
        });
      }
      const q = qrisOrders[j];
      if (q) tasks.push({ kind: 'qris-settle', label: `qris-${q.i + 1}`, run: () => q.phone.raw('POST', `/api/demo/orders/${q.token}/settle`) });
    }

    const sinceMs = Date.now();
    const t0 = performance.now();
    const outcomes = await test.step(`burst: ${tasks.length} payments sent at once`, () =>
      Promise.all(tasks.map((t) => timed(t.kind, t.label, t.run, t0))),
    );
    const burstMs = performance.now() - t0;

    let qrisPaid = 0;
    await test.step('the payment worker applies the 4 QRIS settlements', async () => {
      await expect
        .poll(
          async () => {
            const snaps = await Promise.all(qrisOrders.map((c) => c.phone.order(c.token)));
            qrisPaid = snaps.filter((s) => s.payment_status === 'paid').length;
            return qrisPaid;
          },
          { timeout: 20_000, intervals: [100, 250, 500, 1000] },
        )
        .toBe(qrisOrders.length);
    });
    const settledMs = performance.now() - t0;

    // the number each payment got, from its own answer (cash) or from the order (QRIS)
    const assigned: Array<{ source: string; label: string; queue_code: string | null; queue_no: number }> = [];
    for (const o of outcomes) {
      if (o.kind === 'confirm-cash' && o.status === 200) {
        const b = o.body as CashConfirmed;
        assigned.push({ source: o.kind, label: o.label, queue_code: b.queue_code, queue_no: b.queue_no });
      } else if (o.kind === 'counter-cash' && o.status === 201) {
        const b = o.body as CounterOrderCreated;
        assigned.push({ source: o.kind, label: o.label, queue_code: b.cash?.queue_code ?? b.order.queue_code, queue_no: b.cash?.queue_no ?? queueNumber(b.order.queue_code) });
      }
    }
    const qrisSnaps = await Promise.all(qrisOrders.map((c) => c.phone.order(c.token)));
    qrisSnaps.forEach((s, k) =>
      assigned.push({ source: 'qris-settle', label: `qris-${qrisOrders[k].i + 1}`, queue_code: s.queue_code, queue_no: queueNumber(s.queue_code) }),
    );
    const numbers = assigned.map((a) => a.queue_no).sort((a, b) => a - b);
    const expected = range(base + 1, 40);
    const duplicates = numbers.filter((n, k) => k > 0 && numbers[k - 1] === n);
    const gaps = expected.filter((n) => !numbers.includes(n));

    // cross-checks: every customer order's own snapshot, the counter orders' views, the report
    const cashSnaps: OrderSnapshot[] = await Promise.all(cashBills.map((c) => c.phone.order(c.token)));
    const confirmCodes = new Map(
      outcomes.filter((o) => o.kind === 'confirm-cash' && o.status === 200).map((o) => [(o.body as CashConfirmed).order_id, (o.body as CashConfirmed).queue_code]),
    );
    const snapshotMismatch = cashBills
      .map((c, k) => ({ bill: c.i + 1, snapshot: cashSnaps[k].queue_code, confirm: confirmCodes.get(c.orderId ?? '') ?? null, status: cashSnaps[k].status, payment_status: cashSnaps[k].payment_status }))
      .filter((m) => m.snapshot !== m.confirm || m.status !== 'queued' || m.payment_status !== 'paid');
    const counterViews = await Promise.all(
      outcomes
        .filter((o) => o.kind === 'counter-cash' && o.status === 201)
        .map((o, k) => kasir[k % 2].get<{ order_id: string; queue_code: string | null; status: string; payment_status: string }>(`/api/staff/orders/${(o.body as CounterOrderCreated).order.order_id}`)),
    );
    const rowsAfter = await manager.get<ReportOrderRow[]>(`/api/admin/reports/daily/orders?date=${date}`);
    const before = new Set(rowsBefore.map((r) => r.order_id));
    const newRows = rowsAfter.filter((r) => !before.has(r.order_id));
    const badFormat = assigned.filter((a) => !/^[A-Z]-\d{3,}$/.test(a.queue_code ?? '') || queueNumber(a.queue_code) !== a.queue_no);

    // server side: one http_response per request, no 5xx (OA-11 (a))
    const log = server.readLog();
    const serverStatus = {
      confirm_cash: tally(responsesOf(log, '/api/staff/bills/{bill}/confirm-cash', sinceMs).map((l) => Number(l.status))),
      counter_cash: tally(responsesOf(log, '/api/staff/orders', sinceMs).map((l) => Number(l.status))),
      qris_settle: tally(responsesOf(log, '/api/demo/orders/{token}/settle', sinceMs).map((l) => Number(l.status))),
    };
    const serverFailures = log.filter((l) => l.event === 'http_failure' && logMs(l) >= sinceMs);
    const burstLines = [
      ...responsesOf(log, '/api/staff/bills/{bill}/confirm-cash', sinceMs),
      ...responsesOf(log, '/api/staff/orders', sinceMs),
      ...responsesOf(log, '/api/demo/orders/{token}/settle', sinceMs),
    ];
    const byKind = (kind: string) => outcomes.filter((o) => o.kind === kind);

    Object.assign(ev, {
      requests: tasks.length,
      client: {
        status_by_kind: {
          confirm_cash: tally(byKind('confirm-cash').map((o) => o.status)),
          counter_cash: tally(byKind('counter-cash').map((o) => o.status)),
          qris_settle: tally(byKind('qris-settle').map((o) => o.status)),
        },
        peak_in_flight: peakInFlight(outcomes),
        first_start_ms: Math.min(...outcomes.map((o) => o.startMs)),
        last_start_ms: Math.max(...outcomes.map((o) => o.startMs)),
        burst_ms: Math.round(burstMs),
        all_paid_ms: Math.round(settledMs),
        http_req_duration_ms: {
          all: trend(outcomes.map((o) => o.ms)),
          confirm_cash: trend(byKind('confirm-cash').map((o) => o.ms)),
          counter_cash: trend(byKind('counter-cash').map((o) => o.ms)),
          qris_settle: trend(byKind('qris-settle').map((o) => o.ms)),
        },
      },
      server: {
        status_by_route: serverStatus,
        latency_ms: trend(burstLines.map((l) => Number(l.latency_ms))),
        first_to_last_response_ms: burstLines.length ? Math.max(...burstLines.map(logMs)) - Math.min(...burstLines.map(logMs)) : null,
        http_failure_lines: serverFailures.length,
      },
      queue: {
        expected: `${base + 1} to ${base + 40}`,
        numbers,
        duplicates,
        gaps,
        bad_format: badFormat,
        assigned: assigned.sort((a, b) => a.queue_no - b.queue_no),
        prefixes: tally(assigned.map((a) => (a.queue_code ?? '?').split('-')[0])),
      },
      cross_checks: {
        customer_snapshot_mismatches: snapshotMismatch,
        counter_views_not_queued_paid: counterViews.filter((v) => v.status !== 'queued' || v.payment_status !== 'paid').length,
        report_rows_new: newRows.length,
        report_codes_match: JSON.stringify(newRows.map((r) => r.queue_code).sort()) === JSON.stringify(assigned.map((a) => a.queue_code).sort()),
      },
      outcomes: outcomes.map(brief),
    });

    // thresholds (k6 style: functional checks fail the run)
    expect(outcomes.filter((o) => o.status < 200 || o.status >= 300).map(brief), 'http_req_failed must be 0').toEqual([]);
    expect(qrisPaid).toBe(4);
    expect(assigned).toHaveLength(40);
    expect(duplicates, 'no queue number twice').toEqual([]);
    expect(gaps, 'no queue number skipped').toEqual([]);
    expect(numbers, `queue numbers ${base + 1} to ${base + 40}`).toEqual(expected);
    expect(base, 'fresh database of this spec file: the 40 payments are the first of the day').toBe(0);
    expect.soft(badFormat, 'queue_code is prefix-NNN and its number is queue_no (3.5)').toEqual([]);
    expect.soft(snapshotMismatch, 'each phone shows the number its confirmation returned').toEqual([]);
    expect.soft(counterViews.filter((v) => v.status !== 'queued' || v.payment_status !== 'paid')).toEqual([]);
    expect.soft(newRows.length, 'the daily report lists 40 new paid orders').toBe(40);
    expect.soft(serverStatus.confirm_cash).toEqual({ '200': 16 });
    expect.soft(serverStatus.counter_cash).toEqual({ '201': 20 });
    expect.soft(serverStatus.qris_settle).toEqual({ '200': 4 });
    expect.soft(serverFailures.length, 'no 5xx during the burst').toBe(0);
  } finally {
    await saveJson(GROUP, 'queue-40', ev);
    for (const s of staff) await s.dispose();
    for (const d of devices) await d.dispose();
  }
});

test('13.3-cash-20: 20 parallel confirm-cash requests with different keys give one 200, nineteen 409 and one payment row', async () => {
  const { server, fixtures } = pm;
  const ev: Record<string, unknown> = {
    item: '13.3-cash-20',
    spec: 'BUILD_SPEC 13.3; 3.4.7 two cashiers confirm one bill; 4.6 idempotency; 5.4 confirm-cash 409 ORDER_ALREADY_PAID',
  };
  const staff: ApiStaff[] = [];
  const devices: PmApi[] = [];
  try {
    const k1 = await loginStaffApi(server, fixtureStaff(fixtures, 'KASIRA'));
    const k2 = await loginStaffApi(server, fixtureStaff(fixtures, 'KASIR2A'));
    const manager = await loginStaffApi(server, fixtureStaff(fixtures, 'MANAGERA'));
    staff.push(k1, k2, manager);
    const cashiers = [k1, k2];
    const phone = await PmApi.open(server);
    devices.push(phone);
    const menuA = await phone.menu('demo');
    const date = businessDate(menuA.server_now, menuA.outlet.utc_offset_minutes);

    await test.step('smoke at 1 VU: one confirm-cash on a bill of outlet uji-b', async () => {
      const kasirB = await loginStaffApi(server, fixtureStaff(fixtures, 'KASIRB'));
      staff.push(kasirB);
      const order = await phone.placeOrder({ tableToken: tableToken(fixtures, 1, 'b'), outlet: 'uji-b', payment: 'cash', lines: [{ item: 'Teh Hangat B', options: ['Besar B'] }] });
      const bill = await kasirB.get<BillDetail>(`/api/staff/bills/${order.order.bill?.code}`);
      const res = await kasirB.raw('POST', `/api/staff/bills/${bill.order_id}/confirm-cash`, { amount_received: 50_000, expected_total: bill.total }, { idempotencyKey: randomUUID() });
      ev.smoke = { status: res.status() };
      expect(res.status()).toBe(200);
    });

    const created = await phone.placeOrder({
      tableToken: tableToken(fixtures, 4),
      payment: 'cash',
      lines: [{ item: 'Mie Goreng Pedas', options: ['Level 2'] }, { item: 'Es Teh Manis' }],
    });
    const bill = await k1.get<BillDetail>(`/api/staff/bills/${created.order.bill?.code}`);
    expect(bill.payment_status).toBe('unpaid');
    const reportBefore = await manager.get<DailyReport>(`/api/admin/reports/daily?date=${date}`);
    const rows0 = cashRows(reportBefore);

    const keys = range(0, 20).map(() => randomUUID());
    const body = { amount_received: 50_000, expected_total: bill.total };
    const confirmPath = `/api/staff/bills/${bill.order_id}/confirm-cash`;
    const sinceMs = Date.now();
    const t0 = performance.now();
    const outcomes: Outcome<CashConfirmed>[] = await test.step('burst: 20 confirm-cash at once, two cashiers, 20 keys', () =>
      Promise.all(keys.map((key, n) => timed<CashConfirmed>('confirm-cash', `#${n + 1} ${cashiers[n % 2].code}`, () => cashiers[n % 2].raw('POST', confirmPath, body, { idempotencyKey: key }), t0))),
    );
    const winners = outcomes.map((o, n) => ({ o, n })).filter(({ o }) => o.status === 200);
    const losers = outcomes.filter((o) => o.status === 409);
    const reportAfter = await manager.get<DailyReport>(`/api/admin/reports/daily?date=${date}`);
    const rows1 = cashRows(reportAfter);
    const snap = await phone.order(created.public_token);
    const billAfter = await k1.get<BillDetail>(`/api/staff/bills/${created.order.bill?.code}`);

    // replays: the winner's key returns the stored result; a loser's key stored nothing (4.6)
    let replay: Outcome<CashConfirmed> | null = null;
    let loserRetry: Outcome | null = null;
    if (winners.length === 1) {
      const w = winners[0];
      replay = await timed<CashConfirmed>('replay', 'winner key again', () => cashiers[w.n % 2].raw('POST', confirmPath, body, { idempotencyKey: keys[w.n] }), t0);
      const l = outcomes.findIndex((o) => o.status === 409);
      if (l >= 0) loserRetry = await timed('loser-retry', `#${l + 1} key again`, () => cashiers[l % 2].raw('POST', confirmPath, body, { idempotencyKey: keys[l] }), t0);
    }
    const reportFinal = await manager.get<DailyReport>(`/api/admin/reports/daily?date=${date}`);
    const rows2 = cashRows(reportFinal);
    const log = server.readLog();
    const serverLines = responsesOf(log, '/api/staff/bills/{bill}/confirm-cash', sinceMs);
    const winner = winners[0]?.o.body ?? null;
    const winnerStaff = winners[0] ? cashiers[winners[0].n % 2].staffId : null;

    Object.assign(ev, {
      order: { total: bill.total, bill_status_before: bill.payment_status },
      client: {
        status: tally(outcomes.map((o) => o.status)),
        codes_409: tally(losers.map((o) => o.code ?? 'none')),
        winner: winners.map(({ o, n }) => ({ request: n + 1, by: cashiers[n % 2].code, body: o.body })),
        peak_in_flight: peakInFlight(outcomes),
        start_spread_ms: Math.round((Math.max(...outcomes.map((o) => o.startMs)) - Math.min(...outcomes.map((o) => o.startMs))) * 10) / 10,
        http_req_duration_ms: trend(outcomes.map((o) => o.ms)),
      },
      payment_rows: {
        source: 'GET /api/admin/reports/daily cash_by_staff (COUNT of payments rows: method cash, status paid or refunded, per confirming staff)',
        before: rows0,
        after_burst: rows1,
        after_replays: rows2,
        added_by_burst: rows1.confirmations - rows0.confirmations,
        amount_added: rows1.amount - rows0.amount,
        winner_staff_added: winnerStaff ? (rows1.by_staff[winnerStaff] ?? 0) - (rows0.by_staff[winnerStaff] ?? 0) : null,
      },
      phone_snapshot: { status: snap.status, payment_status: snap.payment_status, queue_code: snap.queue_code, cash_received: snap.cash_received, change_due: snap.change_due },
      bill_after: { payment_status: billAfter.payment_status, paid_method: billAfter.paid_method },
      replay: replay
        ? { status: replay.status, replayed_header: replay.headers['idempotency-replayed'] ?? null, same_body: canonical(replay.body) === canonical(winner), body: replay.body }
        : null,
      loser_retry: loserRetry ? { status: loserRetry.status, code: loserRetry.code, replayed_header: loserRetry.headers['idempotency-replayed'] ?? null } : null,
      server: {
        status: tally(serverLines.map((l) => Number(l.status))),
        latency_ms: trend(serverLines.map((l) => Number(l.latency_ms))),
        http_failure_lines: log.filter((l) => l.event === 'http_failure' && logMs(l) >= sinceMs).length,
      },
      outcomes: outcomes.map(brief),
    });

    expect(tally(outcomes.map((o) => o.status)), 'one 200 and nineteen 409').toEqual({ '200': 1, '409': 19 });
    expect(rows1.confirmations - rows0.confirmations, 'one payment row').toBe(1);
    expect(rows1.amount - rows0.amount).toBe(bill.total);
    expect.soft(losers.map((o) => o.code), '409 ORDER_ALREADY_PAID (5.4)').toEqual(range(0, 19).map(() => 'ORDER_ALREADY_PAID'));
    expect.soft(winner).toMatchObject({ order_id: bill.order_id, total: bill.total, amount_received: 50_000, change_due: 50_000 - bill.total });
    expect.soft(winnerStaff ? (rows1.by_staff[winnerStaff] ?? 0) - (rows0.by_staff[winnerStaff] ?? 0) : null).toBe(1);
    expect.soft(snap).toMatchObject({ status: 'queued', payment_status: 'paid', queue_code: winner?.queue_code, cash_received: 50_000, change_due: 50_000 - bill.total });
    expect.soft(billAfter).toMatchObject({ payment_status: 'paid', paid_method: 'cash' });
    expect.soft(replay?.status, 'the winning key replays its 200').toBe(200);
    expect.soft(replay?.headers['idempotency-replayed']).toBe('true');
    // deep equality: a JSON object's key order carries no meaning (the first run compared text and failed on key order only)
    expect.soft(replay?.body ?? null, 'the replay returns the same CashConfirmed').toEqual(winner);
    expect.soft(loserRetry?.status, 'a losing key stored nothing: still 409').toBe(409);
    expect.soft(loserRetry?.code).toBe('ORDER_ALREADY_PAID');
    expect.soft(rows2.confirmations - rows0.confirmations, 'still one payment row after both retries').toBe(1);
    expect.soft(tally(serverLines.map((l) => Number(l.status))), 'server log: 20 burst answers plus the two retries').toEqual({ '200': 2, '409': 20 });

    // one sample proves little for a race (triage-validation, statistical-sample rule): the same race on 4 more bills
    const repeats: Array<{ round: number; status: Record<string, number>; payment_rows_added: number; [key: string]: unknown }> = [];
    await test.step('repeat the race on 4 more bills', async () => {
      for (let r = 2; r <= 5; r++) {
        const device = await PmApi.open(server);
        devices.push(device);
        const o = await device.placeOrder({ tableToken: tableToken(fixtures, r + 5), payment: 'cash', lines: [{ item: 'Es Teh Manis', qty: r }] });
        const b = await cashiers[r % 2].get<BillDetail>(`/api/staff/bills/${o.order.bill?.code}`);
        const rowsR0 = cashRows(await manager.get<DailyReport>(`/api/admin/reports/daily?date=${date}`));
        const roundKeys = range(0, 20).map(() => randomUUID());
        const p = `/api/staff/bills/${b.order_id}/confirm-cash`;
        const tr = performance.now();
        const res = await Promise.all(
          roundKeys.map((key, n) =>
            timed<CashConfirmed>('confirm-cash', `round ${r} #${n + 1}`, () => cashiers[n % 2].raw('POST', p, { amount_received: 50_000, expected_total: b.total }, { idempotencyKey: key }), tr),
          ),
        );
        const rowsR1 = cashRows(await manager.get<DailyReport>(`/api/admin/reports/daily?date=${date}`));
        repeats.push({
          round: r,
          total: b.total,
          status: tally(res.map((x) => x.status)),
          codes_409: tally(res.filter((x) => x.status === 409).map((x) => x.code ?? 'none')),
          payment_rows_added: rowsR1.confirmations - rowsR0.confirmations,
          amount_added: rowsR1.amount - rowsR0.amount,
          winner_request: res.findIndex((x) => x.status === 200) + 1,
          peak_in_flight: peakInFlight(res),
          start_spread_ms: Math.round((Math.max(...res.map((x) => x.startMs)) - Math.min(...res.map((x) => x.startMs))) * 10) / 10,
          http_req_duration_ms: trend(res.map((x) => x.ms)),
        });
      }
    });
    ev.repeats = repeats;
    for (const rep of repeats) {
      expect.soft(rep.status, `round ${rep.round}: one 200 and nineteen 409`).toEqual({ '200': 1, '409': 19 });
      expect.soft(rep.payment_rows_added, `round ${rep.round}: one payment row`).toBe(1);
    }
  } finally {
    await saveJson(GROUP, 'cash-20', ev);
    for (const s of staff) await s.dispose();
    for (const d of devices) await d.dispose();
  }
});

test('13.3-sse-6: six streams on one order token give exactly one 429', async () => {
  const { server, fixtures } = pm;
  const ev: Record<string, unknown> = { item: '13.3-sse-6', spec: 'BUILD_SPEC 13.3; 6.3 SseLimits::PER_ORDER = 5 (the sixth gets 429); 6.4 stream headers; 4.5 Retry-After' };
  const streams: SseConn[] = [];
  const staff: ApiStaff[] = [];
  const devices: PmApi[] = [];
  try {
    const phone = await PmApi.open(server);
    devices.push(phone);
    const a = await phone.placeOrder({ tableToken: tableToken(fixtures, 6), payment: 'cash', lines: [{ item: 'Es Teh Manis' }] });
    const b = await phone.placeOrder({ tableToken: tableToken(fixtures, 6), payment: 'cash', lines: [{ item: 'Es Teh Manis' }] });
    const urlA = `${server.bindUrl}/api/orders/${a.public_token}/events`;
    const sinceMs = Date.now();

    const six = await test.step('six streams on one token, opened at once', () => Promise.all(range(0, 6).map(() => openSse(urlA))));
    streams.push(...six);
    const accepted = six.filter((s) => s.status === 200);
    const refused = six.filter((s) => s.status !== 200);
    const refusal = refused[0];
    let refusalBody: ErrorBody | null = null;
    try {
      refusalBody = refusal ? (JSON.parse(refusal.text) as ErrorBody) : null;
    } catch {
      refusalBody = null;
    }
    const hello = accepted.map((s) => sseData(s.text, 'hello'));

    const otherToken = await openSse(`${server.bindUrl}/api/orders/${b.public_token}/events`);
    streams.push(otherToken);
    const seventh = await openSse(urlA);
    streams.push(seventh);

    // dropping a stream gives its place back (6.2: dropping the body releases the permit)
    const closedAt = performance.now();
    accepted[0]?.close();
    const attempts: number[] = [];
    let reopened: SseConn | null = null;
    while (performance.now() - closedAt < 30_000) {
      const s = await openSse(urlA);
      streams.push(s);
      attempts.push(s.status);
      if (s.status === 200) {
        reopened = s;
        break;
      }
      await sleep(200);
    }
    const releaseMs = Math.round(performance.now() - closedAt);
    const capAgain = await openSse(urlA);
    streams.push(capAgain);

    // the five open streams keep working: paying the bill reaches every one of them
    const kasir = await loginStaffApi(server, fixtureStaff(fixtures, 'KASIRA'));
    staff.push(kasir);
    const billA = await kasir.get<BillDetail>(`/api/staff/bills/${a.order.bill?.code}`);
    await kasir.post<CashConfirmed>(`/api/staff/bills/${billA.order_id}/confirm-cash`, { amount_received: billA.total, expected_total: billA.total }, { idempotencyKey: randomUUID() });
    const live = [...accepted.slice(1), ...(reopened ? [reopened] : [])];
    const paidEvent = (t: string) => t.split('\n\n').some((block) => block.split('\n').includes('event: order') && block.includes('"payment_status":"paid"'));
    const delivered = await Promise.all(live.map((s) => s.waitFor(paidEvent, 10_000).then(() => true, () => false)));

    // the parallel open again on two more tokens (one sample proves little for a race)
    const repeats: Array<{ round: number; status: Record<string, number> }> = [];
    await test.step('repeat the parallel open on 2 more order tokens', async () => {
      const phone2 = await PmApi.open(server);
      devices.push(phone2);
      for (let r = 2; r <= 3; r++) {
        const o = await phone2.placeOrder({ tableToken: tableToken(fixtures, 7), payment: 'cash', lines: [{ item: 'Es Teh Manis' }] });
        const round = await Promise.all(range(0, 6).map(() => openSse(`${server.bindUrl}/api/orders/${o.public_token}/events`)));
        streams.push(...round);
        repeats.push({ round: r, status: tally(round.map((s) => s.status)) });
        for (const s of round) s.close();
      }
    });

    const serverLines = responsesOf(server.readLog(), '/api/orders/{token}/events', sinceMs);
    Object.assign(ev, {
      parallel_six: {
        status: tally(six.map((s) => s.status)),
        ready_ms: six.map((s) => Math.round(s.readyMs)),
        accepted_headers: accepted.map((s) => ({
          'content-type': s.headers['content-type'],
          'cache-control': s.headers['cache-control'],
          'x-accel-buffering': s.headers['x-accel-buffering'],
        })),
        accepted_retry_3000: accepted.map((s) => s.text.includes('retry: 3000')),
        hello,
        refusal: refusal
          ? { status: refusal.status, content_type: refusal.headers['content-type'], retry_after: refusal.headers['retry-after'] ?? null, body: refusalBody }
          : null,
      },
      other_token_while_capped: otherToken.status,
      seventh_while_five_open: seventh.status,
      release: { attempts, reopened_status: reopened?.status ?? null, release_ms: releaseMs, cap_again: capAgain.status },
      delivery_to_open_streams: { streams: live.length, delivered: delivered.filter(Boolean).length },
      repeats,
      server: { status: tally(serverLines.map((l) => Number(l.status))) },
    });

    expect(tally(six.map((s) => s.status)), 'exactly one 429 among six parallel streams').toEqual({ '200': 5, '429': 1 });
    expect.soft(refusal?.headers['content-type'] ?? '').toContain('application/json');
    expect.soft(refusalBody?.error?.code).toBe('RATE_LIMITED');
    expect.soft(Number(refusal?.headers['retry-after'] ?? 0), '429 carries Retry-After (4.5)').toBeGreaterThan(0);
    expect.soft(Number(refusalBody?.error?.details?.retry_after_s ?? -1)).toBe(Number(refusal?.headers['retry-after'] ?? -2));
    for (const s of accepted) {
      expect.soft(s.headers['content-type'] ?? '').toContain('text/event-stream');
      expect.soft(s.headers['cache-control'] ?? '').toContain('no-store');
      expect.soft(s.headers['x-accel-buffering']).toBe('no');
      expect.soft(s.text, 'retry 3000 (6.4)').toContain('retry: 3000');
    }
    for (const h of hello) expect.soft(Object.keys(h ?? {}).sort()).toEqual(expect.arrayContaining(['boot_id', 'seq', 'server_time_ms']));
    expect.soft(otherToken.status, 'the cap is per order token').toBe(200);
    expect.soft(seventh.status, 'still capped while five are open').toBe(429);
    expect.soft(reopened?.status, 'a closed stream frees its place').toBe(200);
    expect.soft(capAgain.status, 'and the cap holds again').toBe(429);
    expect.soft(delivered.every(Boolean), 'every open stream gets the paid update').toBe(true);
    for (const rep of repeats) expect.soft(rep.status, `round ${rep.round}: exactly one 429`).toEqual({ '200': 5, '429': 1 });
  } finally {
    for (const s of streams) s.close();
    await saveJson(GROUP, 'sse-6', ev);
    for (const s of staff) await s.dispose();
    for (const d of devices) await d.dispose();
  }
});

test('13.3-restart-qris: after a crash during a QRIS charge the sweeper fails the creating attempt after 2 min', async () => {
  const port = pmPort();
  const ev: Record<string, unknown> = {
    item: '13.3-restart-qris',
    spec: 'BUILD_SPEC 13.3; 3.4.3 creating -> failed by the sweeper 2 min after a crash; 3.4.7; 4.6 IDEMPOTENCY_IN_PROGRESS; 7.2 step 5; 7.5 stale work',
  };
  const devices: PmApi[] = [];
  const staff: ApiStaff[] = [];
  let gw: MockGateway | null = null;
  let srv: PmServer | null = null;
  let finished = false;
  const runDir = path.join(runRoot(), `restart-${port}-${Date.now()}`);
  const timeline: Array<Record<string, unknown>> = [];
  const mark = (step: string, extra: Record<string, unknown> = {}) => timeline.push({ step, wall: new Date().toISOString(), ...extra });

  // this test needs PM_PORT for its own server (no demo data); the shared 13.2 server stops and comes back at the end
  await pm.server.stop();
  try {
    gw = await startMockGateway();
    fs.mkdirSync(runDir, { recursive: true });
    const changes: Record<string, string | undefined> = {
      POS_DEMO: 'false',
      POS_TEST_FIXTURES: undefined,
      POS_PAYMENT_MODE: 'midtrans',
      MIDTRANS_SERVER_KEY: 'SB-Mid-server-QAMOCKKEY0000000000000',
      MIDTRANS_BASE_URL_OVERRIDE: gw.url,
      POS_PIN_PEPPER: randomBytes(32).toString('base64'),
    };
    ev.setup = { run_dir: runDir, mock_gateway: gw.url, env: { ...changes, MIDTRANS_SERVER_KEY: '<sandbox-shaped mock key>', POS_PIN_PEPPER: '<random 32 bytes>' } };

    let pin = '';
    await test.step('pesan-mandiri init: an outlet without demo data', async () => {
      const init = await runCli(
        pmBin(),
        ['init', '--outlet-name', 'Kantin Uji Restart', '--outlet-slug', 'uji-restart', '--owner-name', 'Pemilik Uji', '--owner-code', 'PEMILIK', '--generate-pin'],
        startEnv(port, runDir, changes),
        runDir,
      );
      pin = /PIN pemilik[^:\n]*:\s*(\d{6})/.exec(init.stdout)?.[1] ?? '';
      ev.init = { exit: init.code, stdout: init.stdout.replace(/\b\d{6}\b/g, '<PIN>'), stderr: init.stderr.slice(0, 2000) };
      expect(init.code, init.stderr).toBe(0);
      expect(pin).toMatch(/^\d{6}$/);
    });

    srv = await startServer({ port, runDir, env: changes });
    mark('server 1 ready', { pid: srv.pid });
    const owner = await loginStaffApi(srv, { staff_code: 'PEMILIK', pin, outlet_slug: 'uji-restart' });
    staff.push(owner);
    let expiryMinutes = 15;
    await test.step('owner: merchant name (QRIS needs one), a category and one item', async () => {
      const settings = await owner.get<{ updated_at: number; qris_expiry_minutes: number }>('/api/admin/outlet');
      expiryMinutes = settings.qris_expiry_minutes;
      await okJson(
        await owner.raw('PATCH', '/api/admin/outlet', { qris_merchant_name: 'KANTIN UJI RESTART', expected_updated_at: settings.updated_at, step_up_pin: pin }),
        'PATCH /api/admin/outlet',
      );
      // 5.5: POST answers 201 with the category (or the list; both shapes are read)
      const made = await owner.post<{ id: string; name: string } | Array<{ id: string; name: string }>>('/api/admin/categories', { name: 'Minuman Uji', sort_order: null });
      const categoryId = Array.isArray(made) ? made.find((c) => c.name === 'Minuman Uji')?.id : made.id;
      await owner.post('/api/admin/menu-items', {
        category_id: categoryId,
        name: 'Teh Tawar Uji',
        description: null,
        price: 5000,
        prep_minutes: null,
        sort_order: null,
        option_group_ids: [],
      });
    });

    const phone = await PmApi.open(srv);
    devices.push(phone);
    const menu = await phone.menu('uji-restart');
    expect(menu.outlet.qris_available, 'midtrans mode with a merchant name offers QRIS').toBe(true);
    const x = await phone.placeOrder({ outlet: 'uji-restart', payment: 'cash', lines: [{ item: 'Teh Tawar Uji' }] });
    const lines = cartLines(menu, [{ item: 'Teh Tawar Uji' }]);
    const quote = await quoteTotals(phone.http, srv.origin, { kind: 'counter', outlet_slug: 'uji-restart' }, 'takeaway', lines, menu.menu_version);
    const createBody = {
      context: { kind: 'counter', outlet_slug: 'uji-restart' },
      service_mode: 'takeaway',
      nickname: null,
      payment_method: 'qris',
      lines,
      menu_version: quote.menu_version,
      expected_total: quote.totals.total,
    };
    const paymentPath = `/api/orders/${x.public_token}/payment`;
    const K1 = randomUUID(); // switch order X to QRIS (orders.payment:{X})
    const K2 = randomUUID(); // a new QRIS order (orders.create:{outlet})

    // two charges enter the gateway call (transaction 1 committed) and the gateway holds them
    gw.mode = 'hang';
    const tBefore = await phone.serverNow('uji-restart');
    const inflight = [
      phone.raw('POST', paymentPath, { method: 'qris' }, { idempotencyKey: K1 }).then((r) => ({ status: r.status() }), (e) => ({ error: String(e).slice(0, 160) })),
      phone.raw('POST', '/api/orders', createBody, { idempotencyKey: K2 }).then((r) => ({ status: r.status() }), (e) => ({ error: String(e).slice(0, 160) })),
    ];
    const held = await gw.waitForCharges(2, 8_000);
    const tAfter = await phone.serverNow('uji-restart');
    mark('both charges held by the gateway', { business_before: tBefore, business_after: tAfter });

    // crash: SIGKILL inside the 10 s gateway timeout, before transaction 2 can run
    const crashed = srv;
    process.kill(crashed.pid, 'SIGKILL');
    await expect.poll(() => crashed.running(), { timeout: 10_000 }).toBe(false);
    const exit = await crashed.stop();
    const clients = await Promise.all(inflight);
    mark('server 1 killed', { exit });
    const crashLog = crashed.readLog();
    ev.crash = {
      exit,
      held_charges: held.map((h) => ({ path: h.path, outcome: h.outcome, closed_by_server_death: h.closedAt !== null, provider_ref: (h.body as { transaction_details?: { order_id?: string } })?.transaction_details?.order_id ?? null })),
      clients,
      qris_charge_failed_lines: crashLog.filter((l) => l.event === 'qris_charge_failed').length,
    };
    expect(exit.signal).toBe('SIGKILL');
    expect(crashLog.filter((l) => l.event === 'qris_charge_failed'), 'transaction 2 never ran before the kill').toEqual([]);

    // restart: same configuration, same data, same port
    gw.mode = 'answer';
    srv = await startServer({ port, runDir, env: changes });
    mark('server 2 ready', { pid: srv.pid });
    const restartedAt = Date.now();
    const s0 = await phone.order(x.public_token);
    const tTx1 = (s0.qris?.expires_at ?? Number.NaN) - expiryMinutes * 60_000;
    const r1 = await phone.raw('POST', paymentPath, { method: 'qris' }, { idempotencyKey: K1 });
    const r1Body = (await r1.json().catch(() => null)) as ErrorBody | null;
    const r2 = await phone.raw('POST', '/api/orders', createBody, { idempotencyKey: K2 });
    const r2Body = (await r2.json().catch(() => null)) as ErrorBody | null;
    const now0 = await phone.serverNow('uji-restart');
    ev.after_restart = {
      business_now: now0,
      attempt_created_at: tTx1,
      attempt_age_ms: now0 - tTx1,
      window: { business_before: tBefore, business_after: tAfter },
      order_x: { status: s0.status, payment_method: s0.payment_method, payment_status: s0.payment_status, qris_status: s0.qris?.status ?? null, payment_error: s0.payment_error },
      retry_k1: { status: r1.status(), code: r1Body?.error?.code ?? null, retry_after: r1.headers()['retry-after'] ?? null },
      retry_k2: { status: r2.status(), code: r2Body?.error?.code ?? null, retry_after: r2.headers()['retry-after'] ?? null },
      gateway_charges: gw.charges().length,
    };
    expect(s0.qris?.status, 'the creating attempt survived the crash').toBe('creating');
    expect(tTx1).toBeGreaterThanOrEqual(tBefore);
    expect(tTx1).toBeLessThanOrEqual(tAfter);

    // just before 2 min: nothing is swept
    const nowA = await phone.serverNow('uji-restart');
    const toJustBefore = tBefore + 119_500 - nowA; // the oldest possible attempt is then 119.5 s old
    if (toJustBefore > 0) await phone.advanceClock({ ms: toJustBefore });
    await phone.runJobs('sweep_expired');
    const nowA2 = await phone.serverNow('uji-restart');
    const s1 = await phone.order(x.public_token);
    const r1b = await phone.raw('POST', paymentPath, { method: 'qris' }, { idempotencyKey: K1 });
    const r1bBody = (await r1b.json().catch(() => null)) as ErrorBody | null;
    const r2b = await phone.raw('POST', '/api/orders', createBody, { idempotencyKey: K2 });
    const r2bBody = (await r2b.json().catch(() => null)) as ErrorBody | null;
    const sweepsBefore = srv.logEvents('sweep');
    mark('just before 2 min', { advanced_ms: toJustBefore, business_now: nowA2 });
    ev.just_before_2_min = {
      oldest_possible_age_ms: nowA2 - tBefore,
      order_x: { payment_status: s1.payment_status, qris_status: s1.qris?.status ?? null, payment_error: s1.payment_error },
      retry_k1: { status: r1b.status(), code: r1bBody?.error?.code ?? null },
      retry_k2: { status: r2b.status(), code: r2bBody?.error?.code ?? null },
      sweep_lines: sweepsBefore,
    };

    // just after 2 min: the sweeper fails both creating attempts and drops both in_progress keys
    const nowB = await phone.serverNow('uji-restart');
    const toJustAfter = tAfter + 120_500 - nowB; // the youngest possible attempt is then 120.5 s old
    if (toJustAfter > 0) await phone.advanceClock({ ms: toJustAfter });
    await phone.runJobs('sweep_expired');
    const nowB2 = await phone.serverNow('uji-restart');
    const s2 = await phone.order(x.public_token);
    const sweeps = srv.logEvents('sweep');
    const failedBySweep = sum(sweeps.map((l) => Number(l.attempts_failed ?? 0)));
    const keysBySweep = sum(sweeps.map((l) => Number(l.keys_deleted ?? 0)));
    mark('just after 2 min', { advanced_ms: toJustAfter, business_now: nowB2 });

    // recovery with the same intent keys (02 4.7: a key is kept until a 2xx answer)
    const r3 = await phone.raw('POST', paymentPath, { method: 'qris' }, { idempotencyKey: K1 });
    const r3Body = (await r3.json().catch(() => null)) as (OrderSnapshot & ErrorBody) | null;
    const r4 = await phone.raw('POST', '/api/orders', createBody, { idempotencyKey: K2 });
    const r4Body = (await r4.json().catch(() => null)) as (OrderCreated & ErrorBody) | null;
    mark('retries after the sweep');
    ev.just_after_2_min = {
      youngest_possible_age_ms: nowB2 - tAfter,
      order_x: { status: s2.status, payment_status: s2.payment_status, qris_status: s2.qris?.status ?? null, payment_error: s2.payment_error, switchable_to: s2.switchable_to },
      sweep_lines: sweeps,
      attempts_failed: failedBySweep,
      keys_deleted: keysBySweep,
      retry_k1: { status: r3.status(), code: r3Body?.error?.code ?? null, payment_status: r3Body?.payment_status ?? null, qris_status: r3Body?.qris?.status ?? null },
      retry_k2: { status: r4.status(), code: r4Body?.error?.code ?? null, new_order_qris: r4Body?.order?.qris?.status ?? null, replayed: r4.headers()['idempotency-replayed'] ?? null },
      gateway: gw.requests.map((r) => ({ at: r.at, method: r.method, path: r.path, outcome: r.outcome, provider_ref: (r.body as { transaction_details?: { order_id?: string } })?.transaction_details?.order_id ?? null })),
    };

    // the order whose 201 was lost is not left behind: at its QRIS deadline plus the 30 s grace the
    // sweeper cancels it as expired (3.4.4, 7.5); its charge was never confirmed, so per 7.2 step 5
    // it expires unpaid at the gateway (a settlement on it would arrive as a late payment)
    const nowC = await phone.serverNow('uji-restart');
    const toOrphanDeadline = tAfter + expiryMinutes * 60_000 + 30_000 + 1_000 - nowC;
    const gwSeen = gw.requests.length;
    const sweepSeen = srv.logEvents('sweep').length;
    if (toOrphanDeadline > 0) await phone.advanceClock({ ms: toOrphanDeadline });
    await phone.runJobs('sweep_expired');
    const nowC2 = await phone.serverNow('uji-restart');
    const orphanSweeps = srv.logEvents('sweep').slice(sweepSeen);
    const ownerAgain = await loginStaffApi(srv, { staff_code: 'PEMILIK', pin, outlet_slug: 'uji-restart' }); // the first session is idle-locked by now
    staff.push(ownerAgain);
    const report = await ownerAgain.get<DailyReport & { expired_unpaid: number }>(`/api/admin/reports/daily?date=${businessDate(tAfter, menu.outlet.utc_offset_minutes)}`);
    const s3 = await phone.order(x.public_token);
    mark('orphan deadline passed', { advanced_ms: toOrphanDeadline, business_now: nowC2 });
    ev.orphan_expiry = {
      business_now_minus_window_end_ms: nowC2 - tAfter,
      sweep_lines: orphanSweeps,
      qris_expired: sum(orphanSweeps.map((l) => Number(l.qris_expired ?? 0))),
      report_expired_unpaid: report.expired_unpaid,
      gateway_calls: gw.requests.slice(gwSeen).map((r) => ({ method: r.method, path: r.path, outcome: r.outcome })),
      order_x_after: { status: s3.status, payment_status: s3.payment_status, qris_status: s3.qris?.status ?? null },
    };
    ev.timeline = timeline;

    expect(r1.status(), 'retry during the crash window: 409').toBe(409);
    expect.soft(r1Body?.error?.code).toBe('IDEMPOTENCY_IN_PROGRESS');
    expect.soft(r1.headers()['retry-after']).toBe('1');
    expect.soft(r2.status()).toBe(409);
    expect.soft(r2Body?.error?.code).toBe('IDEMPOTENCY_IN_PROGRESS');
    expect(nowA2 - tBefore, 'the check ran before 2 min').toBeLessThan(120_000);
    expect(s1.qris?.status, 'not failed before 2 min').toBe('creating');
    expect.soft(r1bBody?.error?.code).toBe('IDEMPOTENCY_IN_PROGRESS');
    expect.soft(r2bBody?.error?.code).toBe('IDEMPOTENCY_IN_PROGRESS');
    expect.soft(sum(sweepsBefore.map((l) => Number(l.attempts_failed ?? 0))), 'no sweep failed an attempt before 2 min').toBe(0);
    expect(nowB2 - tAfter, 'the check ran after 2 min').toBeGreaterThan(120_000);
    expect(s2.qris?.status, 'the sweeper failed the creating attempt').toBe('failed');
    expect.soft(s2).toMatchObject({ status: 'pending_payment', payment_status: 'failed', payment_error: { code: 'GATEWAY_UNAVAILABLE', retryable: true } });
    expect.soft(failedBySweep, 'both creating attempts failed (order X and the order whose 201 was lost)').toBe(2);
    expect.soft(keysBySweep, 'both in_progress keys deleted').toBe(2);
    expect.soft(r3.status(), 'Coba Buat QRIS Lagi with the kept key charges again').toBe(200);
    expect.soft(r3Body?.qris?.status).toBe('pending');
    expect.soft(r4.status(), 'the lost order creation retried with its key').toBe(201);
    expect.soft(r4Body?.order?.qris?.status).toBe('pending');
    expect.soft(gw.charges().length, 'two charges before the crash, two after the sweep, none in between').toBe(4);
    expect.soft(sum(orphanSweeps.map((l) => Number(l.qris_expired ?? 0))), 'the orphan order expires at its deadline').toBe(1);
    expect.soft(report.expired_unpaid, 'daily report: one order expired unpaid').toBe(1);
    expect.soft(s3, 'order X keeps its new charge (its own deadline is later)').toMatchObject({ status: 'pending_payment', payment_status: 'pending' });
    finished = true;
    ev.finished_after_ms = Date.now() - restartedAt;
  } finally {
    ev.timeline = timeline;
    await saveJson(GROUP, 'restart-qris', ev);
    for (const s of staff) await s.dispose();
    for (const d of devices) await d.dispose();
    if (srv?.running()) await srv.stop();
    for (const name of ['server-1.log', 'server-2.log']) {
      const file = path.join(runDir, name);
      if (fs.existsSync(file)) await copyEvidence(GROUP, file, `restart-qris-${name}`);
    }
    if (gw) await gw.close();
    // the shared 13.2 server comes back on its own data for anything that runs after this test
    if (finished) await pm.restart();
  }
});
