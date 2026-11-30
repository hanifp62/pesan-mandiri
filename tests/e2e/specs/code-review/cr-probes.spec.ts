/**
 * Code review of all crates (BUILD_SPEC 13, WP-QA group code-review): dynamic reproductions of
 * the review candidates on the release binary, so every reported finding rests on a measured
 * answer and not on code reading alone (triage-validation Gate 0). Evidence goes to
 * tests/e2e/evidence/code-review/ (one JSON file per probe).
 *
 * The spec asserts what BUILD_SPEC says (5.1 path parameters, 3.4.1 and 06 SEC-35 audit of every
 * applied transition, 2.10 step 8 origin guard, 5.9 upload names), with soft assertions so one
 * run measures every case before it reports.
 */
import { execFileSync } from 'node:child_process';
import { expect, test } from '@playwright/test';
import { DEMO_STAFF, loginStaff, openDevice, saveJson, tableToken, usePmServer } from '../../support';

const GROUP = 'code-review';
const pm = usePmServer();

interface AuditRow {
  id: number;
  action: string;
  target_type: string;
  target_id: string | null;
  actor_kind: string;
  after_json: string | null;
}

/** Read-only look at the audit chain of the run's database (sqlite3 CLI, WAL-safe). */
function auditRowsFor(dbPath: string, targetId: string): AuditRow[] {
  const sql =
    "SELECT id, action, target_type, target_id, actor_kind, after_json FROM audit_log " +
    `WHERE target_id = '${targetId.replace(/[^0-9a-f-]/g, '')}' ORDER BY id`;
  const out = execFileSync('sqlite3', ['-readonly', '-json', dbPath, sql], { encoding: 'utf8' }).trim();
  return out ? (JSON.parse(out) as AuditRow[]) : [];
}

test('CR-5.1-path: a malformed path parameter answers 404, never 400 (5.1), JSON under /api/', async ({
  browser,
}) => {
  const { api, server } = pm;
  const owner = await loginStaff((await openDevice(browser, 'cashier', server)).context, server, DEMO_STAFF.owner);
  // %FF is not UTF-8: axum's own Path<String> rejection would answer 400 text/plain in English
  const probes = [
    { path: '/tv/%FF', api: false, staff: false },
    { path: '/api/tv/%FF/snapshot', api: true, staff: false },
    { path: '/api/tv/%FF/events', api: true, staff: false },
    { path: '/assets/%FF/tv/js/tv.js', api: false, staff: false },
    { path: '/assets/x/staff/%FF', api: false, staff: false },
    { path: '/assets/x/admin/%FF', api: false, staff: false },
    { path: '/assets/x/customer/%FF', api: false, staff: false },
    { path: '/assets/x/ui/%FF', api: false, staff: false },
    { path: '/staff/laporan/%FF', api: false, staff: true },
    // controls: routes that read the parameter as Result<Path<..>> (or a crate extractor)
    { path: '/pesanan/%FF', api: false, staff: false },
    { path: '/q/%FF', api: false, staff: false },
    { path: '/api/orders/%FF', api: true, staff: false },
    { path: '/api/outlets/%FF/menu', api: true, staff: false },
    { path: '/api/staff/orders/%FF', api: true, staff: true },
    { path: '/api/admin/menu-items/%FF', api: true, staff: true },
    { path: '/staff/menu/%FF', api: false, staff: true },
  ];
  const measured: Array<Record<string, unknown>> = [];
  for (const p of probes) {
    const res = p.staff ? await owner.raw('GET', p.path) : await api.raw('GET', p.path);
    const body = (await res.text()).slice(0, 160);
    measured.push({
      path: p.path,
      status: res.status(),
      content_type: res.headers()['content-type'] ?? null,
      body,
    });
  }
  await saveJson(GROUP, 'cr-5.1-path-utf8', measured);
  for (const [i, p] of probes.entries()) {
    const m = measured[i];
    expect.soft(m.status, `${p.path}: 5.1 "a malformed value is a 404 (never 400)"`).toBe(404);
    if (p.api) {
      expect.soft(String(m.content_type), `${p.path}: 5.1 "/api/** JSON only"`).toContain('application/json');
    }
  }
});

test('CR-3.4.1-announce-audit: "Panggil Ulang" appends an audit row like every applied transition', async ({
  browser,
}) => {
  const { api, fixtures, server } = pm;
  const created = await api.placeOrder({
    tableToken: tableToken(fixtures, 3),
    payment: 'cash',
    lines: [{ item: 'Es Teh Manis' }],
  });
  const kitchen = await openDevice(browser, 'kitchen', server);
  const dapur = await loginStaff(kitchen.context, server, DEMO_STAFF.kitchen);
  const kasir = await loginStaff((await openDevice(browser, 'cashier', server)).context, server, DEMO_STAFF.cashier);

  // pay the cash bill at the cashier (the 3.4.1 paid row), then find the ticket on the board
  const bill = await kasir.get<{ order_id: string; total: number }>(
    `/api/staff/bills/${encodeURIComponent(created.order.bill?.code ?? '')}`,
  );
  await kasir.post(`/api/staff/bills/${bill.order_id}/confirm-cash`, {
    amount_received: bill.total,
    expected_total: bill.total,
  }, { idempotencyKey: true });
  const orderId = bill.order_id;

  const step = await dapur.post<{ applied: boolean }>(`/api/staff/orders/${orderId}/transition`, {
    expected: 'queued',
    to: 'ready',
  });
  expect(step.applied).toBe(true);
  // the 5 s hold ends; announce_held publishes the first call
  await api.advanceClock({ ms: 6_000 });
  await api.runJobs('announce_held');
  const before = auditRowsFor(server.dbPath, orderId);

  const recall = await dapur.raw('POST', `/api/staff/orders/${orderId}/announce`);
  const recallBody = await recall.json();
  const after = auditRowsFor(server.dbPath, orderId);
  const added = after.filter((r) => !before.some((b) => b.id === r.id));
  const evidence = {
    order_id: orderId,
    recall_status: recall.status(),
    recall_applied: recallBody?.applied ?? null,
    audit_before: before.map((r) => ({ id: r.id, action: r.action, after: r.after_json })),
    audit_added_by_recall: added.map((r) => ({ id: r.id, action: r.action, after: r.after_json })),
  };
  await saveJson(GROUP, 'cr-3.4.1-announce-audit', evidence);

  // control: the forward step of this order was audited as order.transition (the query works)
  expect(before.map((r) => r.action)).toContain('order.transition');
  expect(recall.status()).toBe(200);
  expect(recallBody.applied).toBe(true);
  // 3.4.1: "Every applied transition also appends audit order.transition (kind, from, to,
  // staff)"; 06 SEC-35 (MUST): "Each successful transition writes one audit row and one event"
  expect(added.map((r) => r.action), 'audit rows written by the applied "Panggil Ulang"').toContain(
    'order.transition',
  );
});

test('CR-3.4.4-extend-deadline: a cash bill past its deadline is not extended back to life', async () => {
  const { api, fixtures } = pm;
  const created = await api.placeOrder({
    tableToken: tableToken(fixtures, 4),
    payment: 'cash',
    lines: [{ item: 'Es Teh Manis' }],
  });
  const token = created.public_token;
  const deadline = created.order.bill?.expires_at ?? 0;
  const now = await api.serverNow();
  // 1 s past the deadline; the sweeper (every 15 s) has not closed the bill yet
  await api.advanceClock({ ms: deadline - now + 1_000 });
  const before = await api.order(token);
  const ext = await api.raw('POST', `/api/orders/${token}/extend`, undefined, { idempotencyKey: true });
  const extBody = await ext.json().catch(() => null);
  await api.runJobs('sweep_expired');
  const after = await api.order(token);
  await saveJson(GROUP, 'cr-3.4.4-extend-after-deadline', {
    deadline,
    server_now_before_advance: now,
    status_before_extend: before.status,
    extend_status: ext.status(),
    extend_code: extBody?.error?.code ?? null,
    new_deadline: extBody?.bill?.expires_at ?? null,
    status_after_sweep: after.status,
    cancel_reason_after_sweep: (after as unknown as Record<string, unknown>).cancel_reason ?? null,
  });
  expect(before.status, 'the sweeper had not run yet (precondition)').toBe('pending_payment');
  // 3.4.4: the bill is valid until payment_expires_at and the sweeper cancels it then; the cash
  // paths refuse a bill past its deadline (06 SEC-30 confirm, 4.2 hold "410 BILL_EXPIRED, also
  // for a bill past its deadline that the sweeper has not closed yet")
  expect.soft(ext.status(), 'extend of a bill already past its deadline').not.toBe(200);
  expect.soft(after.status, 'the expired bill is cancelled by the next sweep').toBe('cancelled');
});

test('CR-2.10-csrf and CR-5.9-uploads: origin guard matrix and upload names (pass checks)', async ({
  playwright,
}) => {
  const { api, server } = pm;
  // a bare request context: no default Origin, no Sec-Fetch-Site (the harness client adds Origin)
  const bare = await playwright.request.newContext({ baseURL: server.url });
  const quote = { outlet_slug: 'demo', service_mode: 'takeaway', lines: [] };
  const cases: Array<{ name: string; headers: Record<string, string>; allowed: boolean }> = [
    { name: 'no Origin, no Sec-Fetch-Site', headers: {}, allowed: false },
    { name: 'Sec-Fetch-Site same-site (Origin exact)', headers: { 'Sec-Fetch-Site': 'same-site', Origin: server.origin }, allowed: false },
    { name: 'Sec-Fetch-Site none', headers: { 'Sec-Fetch-Site': 'none' }, allowed: false },
    { name: 'Sec-Fetch-Site same-origin', headers: { 'Sec-Fetch-Site': 'same-origin' }, allowed: true },
    { name: 'Origin exact', headers: { Origin: server.origin }, allowed: true },
    { name: 'Origin with trailing slash', headers: { Origin: `${server.origin}/` }, allowed: false },
    { name: 'Origin null', headers: { Origin: 'null' }, allowed: false },
    { name: 'Origin other port', headers: { Origin: 'http://127.0.0.1:1' }, allowed: false },
  ];
  const csrf: Array<Record<string, unknown>> = [];
  for (const c of cases) {
    const res = await bare.post('/api/orders/quote', {
      data: quote,
      headers: { 'Content-Type': 'application/json', ...c.headers },
      maxRedirects: 0,
    });
    const body = await res.json().catch(() => null);
    csrf.push({ case: c.name, status: res.status(), code: body?.error?.code ?? null, allowed: c.allowed });
  }
  await bare.dispose();
  const uploads: Array<Record<string, unknown>> = [];
  // (no "%2e%2e" case: the client's URL parser turns /uploads/%2e%2e into "/" before sending)
  for (const name of ['..%2F..%2Fpos.db', '.x.jpg.tmp', '00000000-0000-0000-0000-000000000000.jpg', 'a'.repeat(36) + '.jpg']) {
    const res = await api.raw('GET', `/uploads/${name}`);
    uploads.push({
      name,
      status: res.status(),
      csp: res.headers()['content-security-policy'] ?? null,
    });
  }
  await saveJson(GROUP, 'cr-2.10-csrf-matrix', csrf);
  await saveJson(GROUP, 'cr-5.9-upload-names', uploads);
  for (const c of csrf) {
    if (c.allowed) expect.soft(c.code, String(c.case)).not.toBe('CSRF_REJECTED');
    else {
      expect.soft(c.status, String(c.case)).toBe(403);
      expect.soft(c.code, String(c.case)).toBe('CSRF_REJECTED');
    }
  }
  for (const u of uploads) {
    expect.soft(u.status, String(u.name)).toBe(404);
    expect.soft(u.csp, String(u.name)).toBe("default-src 'none'; sandbox");
  }
});
