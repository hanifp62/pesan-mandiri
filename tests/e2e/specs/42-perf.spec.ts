/**
 * BUILD_SPEC 13.4 performance budgets (02 4.1), measured on the release binary in the 13.2
 * configuration (POS_ENV=test, POS_DEMO=true, POS_TEST_FIXTURES=true, simulator), demo data:
 *
 * 1. Lighthouse mobile on the C1 menu (/q/{Meja 5 token}): `npx lighthouse@13.6.0` with the
 *    installed Chrome, form factor mobile, simulated throttling (Slow 4G: 150 ms RTT, 1.6 Mbit/s,
 *    CPU x4), performance category only. Three cold runs (Lighthouse resets storage each run); the
 *    median LCP must be at most 2,500 ms and the median CLS below 0.1 (performance-optimization
 *    skill: beat run-to-run noise). Every run's report: evidence/a11y-perf/lighthouse-C1-run<n>.json.
 * 2. JS and CSS per customer page from the network log: every script and stylesheet a page
 *    document requests (first load plus the interactions that load lazy modules), counted once
 *    per URL at its served uncompressed size (what the browser parses): JS at most 60,000 bytes
 *    (fonts are counted separately and excluded), CSS at most 40,000 bytes. The service worker's
 *    own fetches are not the page's and are recorded apart (02 4.1 precache budget 250 KB).
 * 3. Action responses on localhost: p95 of quote (POST /api/orders/quote), order confirm
 *    (POST /api/orders), cash confirm (POST /api/staff/bills/{order_id}/confirm-cash) and the kitchen
 *    transitions "Mulai Siapkan" and "Tandai Siap" under 200 ms [I: targets; values recorded].
 *    Wall time of each HTTP call from the test process, plus the server's own `latency_ms`
 *    (OA-11 a `http_response` line) matched by `x-request-id`. Five warm-up calls per action are
 *    recorded apart and not graded.
 */
import { spawnSync } from 'node:child_process';
import * as fs from 'node:fs';
import { performance } from 'node:perf_hooks';
import { expect, test } from '@playwright/test';
import type { APIResponse, Browser, Page, Request } from '@playwright/test';
import { DEMO_STAFF, PmApi, evidencePath, openDevice, saveJson, snap, tableToken, usePmServer } from '../support';
import {
  CART_S1,
  GROUP,
  lineInput,
  order,
  orderPath,
  paidQris,
  percentiles,
  releaseHolds,
  settle,
  staffApi,
  step,
  ticketOf,
} from './a11y-perf/lib';

const pm = usePmServer();

const LIGHTHOUSE = 'lighthouse@13.6.0';
const CHROME = process.env.CHROME_PATH ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';
const LCP_BUDGET_MS = 2_500;
const CLS_BUDGET = 0.1;
const JS_BUDGET = 60_000;
const CSS_BUDGET = 40_000;
const ACTION_P95_MS = 200;

const median = (xs: number[]) => [...xs].sort((a, b) => a - b)[Math.floor(xs.length / 2)];

// ----- 1. Lighthouse -----

test('Lighthouse mobile, simulated Slow 4G, C1 menu: LCP at most 2.5 s and CLS below 0.1 (median of 3 runs)', async () => {
  test.setTimeout(600_000);
  const token = tableToken(pm.fixtures, 5);
  const url = `${pm.server.url}/q/${token}`;
  const runs: Array<Record<string, any>> = [];
  for (let i = 1; i <= 3; i++) {
    const out = evidencePath(GROUP, `lighthouse-C1-run${i}.json`);
    const args = [
      '--yes',
      '--prefer-offline',
      LIGHTHOUSE,
      url,
      '--output=json',
      `--output-path=${out}`,
      '--only-categories=performance',
      '--form-factor=mobile',
      '--throttling-method=simulate',
      '--throttling.rttMs=150',
      '--throttling.throughputKbps=1638.4',
      '--throttling.cpuSlowdownMultiplier=4',
      '--chrome-flags=--headless=new --no-first-run --no-default-browser-check',
      '--quiet',
    ];
    const t0 = Date.now();
    const r = spawnSync('npx', args, { env: { ...process.env, CHROME_PATH: CHROME }, encoding: 'utf8', timeout: 180_000 });
    const wallMs = Date.now() - t0;
    expect(r.status, `lighthouse run ${i} (exit ${r.status}, signal ${r.signal}):\n${(r.stderr ?? '').slice(-1500)}`).toBe(0);
    const lhr = JSON.parse(fs.readFileSync(out, 'utf8'));
    const a = lhr.audits ?? {};
    const num = (id: string): number | null => (typeof a[id]?.numericValue === 'number' ? a[id].numericValue : null);
    // the LCP element: classic audit, or the LCP insight of newer Lighthouse versions
    const lcpAudit = ['largest-contentful-paint-element', 'lcp-breakdown-insight', 'lcp-discovery-insight'].map((id) => a[id]).find(Boolean);
    const findNode = (v: any): any => {
      if (!v || typeof v !== 'object') return null;
      if (v.type === 'node' && (v.snippet || v.nodeLabel)) return v;
      for (const k of Object.keys(v)) {
        const hit = findNode(v[k]);
        if (hit) return hit;
      }
      return null;
    };
    const node = findNode(lcpAudit?.details);
    runs.push({
      run: i,
      wallMs,
      report: `evidence/${GROUP}/lighthouse-C1-run${i}.json`,
      lighthouseVersion: lhr.lighthouseVersion,
      hostUserAgent: lhr.environment?.hostUserAgent,
      benchmarkIndex: lhr.environment?.benchmarkIndex,
      formFactor: lhr.configSettings?.formFactor,
      throttlingMethod: lhr.configSettings?.throttlingMethod,
      throttling: lhr.configSettings?.throttling,
      screenEmulation: lhr.configSettings?.screenEmulation,
      finalUrl: String(lhr.finalDisplayedUrl ?? lhr.finalUrl ?? '').replace(token, '{meja-5-token}'),
      score: lhr.categories?.performance?.score ?? null,
      fcpMs: num('first-contentful-paint'),
      lcpMs: num('largest-contentful-paint'),
      cls: num('cumulative-layout-shift'),
      tbtMs: num('total-blocking-time'),
      speedIndexMs: num('speed-index'),
      serverResponseMs: num('server-response-time'),
      totalByteWeight: num('total-byte-weight'),
      lcpElement: node ? String(node.snippet ?? node.nodeLabel).slice(0, 200) : null,
      runWarnings: lhr.runWarnings ?? [],
      runtimeError: lhr.runtimeError ?? null,
    });
  }
  const lcps = runs.map((r) => r.lcpMs as number);
  const clss = runs.map((r) => r.cls as number);
  const summary = {
    url: `${pm.server.url}/q/{meja-5-token}`,
    tool: `npx ${LIGHTHOUSE}`,
    chrome: CHROME,
    budgets: { lcpMs: LCP_BUDGET_MS, clsBelow: CLS_BUDGET },
    median: { lcpMs: median(lcps), cls: median(clss), fcpMs: median(runs.map((r) => r.fcpMs)), tbtMs: median(runs.map((r) => r.tbtMs)), score: median(runs.map((r) => r.score)) },
    worst: { lcpMs: Math.max(...lcps), cls: Math.max(...clss) },
    runs,
  };
  await saveJson(GROUP, 'lighthouse-C1-summary', summary);
  for (const r of runs) expect(r.runtimeError, `run ${r.run} runtime error`).toBeNull();
  expect.soft(summary.median.lcpMs, `median LCP of ${JSON.stringify(lcps)}`).toBeLessThanOrEqual(LCP_BUDGET_MS);
  expect.soft(summary.median.cls, `median CLS of ${JSON.stringify(clss)}`).toBeLessThan(CLS_BUDGET);
});

// ----- 2. JS and CSS per customer page -----

interface DocLog {
  n: number;
  url: string;
  requests: Array<{ url: string; type: string; encoded: number | null }>;
}

/** Every main-frame navigation starts a document; every later page request belongs to it. */
function trackDocuments(page: Page): DocLog[] {
  const docs: DocLog[] = [];
  page.on('request', (req: Request) => {
    if (req.isNavigationRequest() && req.frame() === page.mainFrame()) {
      docs.push({ n: docs.length + 1, url: req.url(), requests: [] });
      return;
    }
    if (docs.length) docs[docs.length - 1].requests.push({ url: req.url(), type: req.resourceType(), encoded: null });
  });
  page.on('requestfinished', async (req: Request) => {
    try {
      const sizes = await req.sizes();
      for (const d of docs) for (const r of d.requests) if (r.url === req.url() && r.encoded === null) r.encoded = sizes.responseBodySize;
    } catch {
      /* the page closed */
    }
  });
  return docs;
}

const servedCache = new Map<string, { decoded: number; status: number; contentType: string }>();

/** The served, uncompressed size of a same-origin asset (what the browser parses). */
async function servedBytes(url: string): Promise<{ decoded: number; status: number; contentType: string }> {
  const hit = servedCache.get(url);
  if (hit) return hit;
  const u = new URL(url);
  const res = await pm.api.raw('GET', u.pathname + u.search);
  const body = await res.body();
  const v = { decoded: body.length, status: res.status(), contentType: res.headers()['content-type'] ?? '' };
  servedCache.set(url, v);
  return v;
}

interface PageCase {
  name: string;
  path: string;
  interact?: (page: Page) => Promise<void>;
}

async function customerPages(browser: Browser): Promise<PageCase[]> {
  const kitchen = await staffApi(browser, pm, DEMO_STAFF.kitchen);
  const owner = await staffApi(browser, pm, DEMO_STAFF.owner);
  const qris = await order(pm, { payment: 'qris', table: 2 });
  const cash = await order(pm, { payment: 'cash', table: 3 });
  const paid = await paidQris(pm, { table: 4, nickname: 'Rina' });
  const ready = await paidQris(pm, { table: 6 });
  const t = await ticketOf(kitchen, ready.paid.queue_code!);
  await step(kitchen, t.order_id, 'queued', 'preparing');
  await releaseHolds(pm);
  await step(kitchen, t.order_id, 'preparing', 'ready');
  await releaseHolds(pm);
  const cancelled = await order(pm, { payment: 'qris', table: 7 });
  await pm.api.post(`/api/orders/${cancelled.public_token}/cancel`, undefined, { idempotencyKey: true });
  const meja9 = pm.fixtures.tables_a.find((x) => x.number === 9)!;
  await owner.post(`/api/admin/tables/${meja9.id}/regenerate-token`, {});
  await kitchen.close();
  await owner.close();
  return [
    { name: 'landing', path: '/' },
    {
      name: 'C1-C3-menu-sheet-checkout',
      path: `/q/${tableToken(pm.fixtures, 5)}`,
      interact: async (p) => {
        await p.getByRole('button', { name: 'Tambah Mie Goreng Pedas' }).click();
        const sheet = p.locator('dialog[open]');
        await sheet.getByRole('radio', { name: 'Level 2' }).check();
        await sheet.getByRole('button', { name: /Tambah ke Keranjang/ }).click();
        await expect(p.locator('dialog[open]')).toHaveCount(0);
        await p.getByRole('button', { name: 'Tambah Es Teh Manis' }).click();
        await p.locator('dialog[open]').getByRole('button', { name: /Tambah ke Keranjang/ }).click();
        await p.getByRole('link', { name: /Lihat Keranjang/ }).click();
        await expect(p.getByRole('heading', { level: 1, name: 'Keranjang' })).toBeVisible();
        await p.getByRole('radio', { name: /^QRIS/ }).check();
        await p.waitForTimeout(800); // the debounced quote (300 ms) and its response
      },
    },
    { name: 'C1-counter', path: '/o/demo' },
    { name: 'C4-qris', path: orderPath(qris) },
    { name: 'C5-cash-bill', path: orderPath(cash) },
    { name: 'C6-paid', path: orderPath(paid.created) },
    { name: 'C6-ready', path: orderPath(ready.created) },
    { name: 'C7-cancelled', path: orderPath(cancelled) },
    { name: 'C8-history', path: '/riwayat' },
    { name: 'C9-receipt', path: `/r/${paid.created.public_token}` },
    { name: 'C10-privacy', path: '/privasi?outlet=demo' },
    { name: 'offline', path: '/offline' },
    { name: 'C0-404', path: '/q/AAAAAAAAAAAAAAAA' },
    { name: 'C0-410', path: `/q/${meja9.token}` },
  ];
}

test('JS at most 60 KB and CSS at most 40 KB per customer page (served uncompressed bytes, from the network log)', async ({ browser }) => {
  test.setTimeout(300_000);
  const cases = await customerPages(browser);
  const rows: Array<Record<string, any>> = [];
  const swFetches: Array<{ url: string; type: string }> = [];
  for (const c of cases) {
    const phone = await openDevice(browser, 'phone', pm.server);
    const docs = trackDocuments(phone.page);
    phone.context.on('request', (req) => {
      if (req.serviceWorker()) swFetches.push({ url: req.url().replace(pm.server.url, ''), type: req.resourceType() });
    });
    await phone.page.goto(c.path);
    await settle(phone.page, 600);
    if (c.interact) await c.interact(phone.page);
    await phone.page.waitForTimeout(400);
    const inlineScripts = await phone.page.evaluate(() =>
      Array.from(document.scripts)
        .filter((s) => !s.src && !/json/i.test(s.type))
        .map((s) => ({ type: s.type || 'classic', bytes: new TextEncoder().encode(s.text).length })),
    );
    const dataIslands = await phone.page.evaluate(() =>
      Array.from(document.scripts)
        .filter((s) => !s.src && /json/i.test(s.type))
        .reduce((n, s) => n + new TextEncoder().encode(s.text).length, 0),
    );
    if (c.name.startsWith('C1-C3')) await snap(phone.page, GROUP, 'perf-C3-checkout-after-interactions');
    for (const d of docs) {
      const unique = new Map<string, { type: string; encoded: number | null }>();
      for (const r of d.requests) if (!unique.has(r.url) || unique.get(r.url)!.encoded === null) unique.set(r.url, { type: r.type, encoded: r.encoded });
      const files: Array<{ path: string; type: string; decoded: number; encoded: number | null; status: number }> = [];
      for (const [url, info] of unique) {
        if (!['script', 'stylesheet', 'font'].includes(info.type)) continue;
        if (!url.startsWith(pm.server.url)) {
          files.push({ path: url, type: `${info.type} (third party)`, decoded: -1, encoded: info.encoded, status: 0 });
          continue;
        }
        const s = await servedBytes(url);
        files.push({ path: url.replace(pm.server.url, ''), type: info.type, decoded: s.decoded, encoded: info.encoded, status: s.status });
      }
      const sum = (type: string, key: 'decoded' | 'encoded') => files.filter((f) => f.type === type).reduce((n, f) => n + (f[key] ?? 0), 0);
      rows.push({
        case: c.name,
        document: d.n,
        url: d.url.replace(pm.server.url, '').replace(/\/(q|pesanan|r)\/[A-Za-z0-9_-]{16,}/, '/$1/{token}'),
        js: { files: files.filter((f) => f.type === 'script').length, served: sum('script', 'decoded') + inlineScripts.reduce((n, s) => n + s.bytes, 0), transfer: sum('script', 'encoded') },
        css: { files: files.filter((f) => f.type === 'stylesheet').length, served: sum('stylesheet', 'decoded'), transfer: sum('stylesheet', 'encoded') },
        fontsExcluded: { files: files.filter((f) => f.type === 'font').length, served: sum('font', 'decoded'), transfer: sum('font', 'encoded') },
        inlineScripts,
        jsonDataIslandBytes: dataIslands,
        thirdParty: files.filter((f) => f.type.includes('third party')).map((f) => f.path),
        files: files.map((f) => ({ ...f, path: f.path.replace(/\/(pesanan|r|q)\/[A-Za-z0-9_-]{16,}/, '/$1/{token}') })),
      });
    }
    await phone.close();
  }
  const sw = [...new Map(swFetches.map((f) => [f.url, f])).values()];
  let swBytes = 0;
  for (const f of sw) if (!f.url.startsWith('http')) swBytes += (await servedBytes(pm.server.url + f.url)).decoded;
  const swScript = await servedBytes(`${pm.server.url}/sw.js`).catch(() => null);
  await saveJson(GROUP, 'perf-bytes-per-page', {
    budgets: { jsServedBytes: JS_BUDGET, cssServedBytes: CSS_BUDGET, note: 'served = uncompressed body as sent; fonts excluded from JS; each URL counted once per document' },
    pages: rows,
    serviceWorker: { script: swScript, fetchedByWorker: sw, fetchedByWorkerServedBytes: swBytes },
  });
  const over = rows.flatMap((r) => [
    ...(r.js.served > JS_BUDGET ? [`${r.case} doc ${r.document}: JS ${r.js.served} > ${JS_BUDGET}`] : []),
    ...(r.css.served > CSS_BUDGET ? [`${r.case} doc ${r.document}: CSS ${r.css.served} > ${CSS_BUDGET}`] : []),
    ...(r.thirdParty.length ? [`${r.case}: third-party assets ${r.thirdParty.join(', ')}`] : []),
  ]);
  expect(rows.length, 'every customer page produced a document').toBeGreaterThanOrEqual(cases.length);
  expect(over, over.join('\n')).toEqual([]);
});

// ----- 3. Action responses -----

interface Sample {
  ms: number;
  requestId: string | null;
  serverMs?: number | null;
}

test('action responses on localhost: p95 of quote, order confirm, cash confirm and kitchen transitions under 200 ms', async ({ browser }) => {
  test.setTimeout(400_000);
  const WARMUP = 5;
  const N = 60;
  const NQ = 100;
  const cashier = await staffApi(browser, pm, DEMO_STAFF.cashier);
  const kitchen = await staffApi(browser, pm, DEMO_STAFF.kitchen);
  const token = tableToken(pm.fixtures, 5);
  const menu = await pm.api.menu('demo', token);
  const lines = CART_S1.map((l, i) => lineInput(menu, l, i));
  const context = { kind: 'table', table_token: token };
  const quoteBody = { context, service_mode: 'dine_in', lines, menu_version: menu.menu_version };
  const samples: Record<string, Sample[]> = { quote: [], order_confirm: [], bill_lookup: [], cash_confirm: [], transition_start: [], transition_ready: [] };

  const timed = async (name: string, expected: number, call: () => Promise<APIResponse>): Promise<any> => {
    const t0 = performance.now();
    const res = await call();
    const text = await res.text();
    const ms = performance.now() - t0;
    expect(res.status(), `${name}: ${text.slice(0, 300)}`).toBe(expected);
    samples[name].push({ ms, requestId: res.headers()['x-request-id'] ?? null });
    return text ? JSON.parse(text) : undefined;
  };

  // quote: one customer device, the scenario 1 cart (Mie Goreng Pedas Level 2, Es Teh Manis)
  await pm.api.resetLimits();
  const device = await PmApi.open(pm.server);
  let total = 0;
  for (let i = 0; i < WARMUP + NQ; i++) {
    const q = await timed('quote', 200, () => device.raw('POST', '/api/orders/quote', quoteBody));
    total = q.totals.total;
  }
  await device.dispose();
  expect(total, 'scenario 1 total').toBe(20_000);

  // one cash order per round: customer confirm, cashier lookup and cash confirm, kitchen start and ready
  for (let i = 0; i < WARMUP + N; i++) {
    await pm.api.resetLimits(); // OrderCreateDevice/IP and BillLookup buckets; not part of the timing
    const d = await PmApi.open(pm.server);
    const q = await d.post<any>('/api/orders/quote', quoteBody);
    const created = await timed('order_confirm', 201, () =>
      d.raw('POST', '/api/orders', { ...quoteBody, nickname: null, payment_method: 'cash', expected_total: q.totals.total }, { idempotencyKey: true }),
    );
    await d.dispose();
    const bill = await timed('bill_lookup', 200, () => cashier.raw('GET', `/api/staff/bills/${encodeURIComponent(created.order.bill.code)}`));
    await timed('cash_confirm', 200, () =>
      cashier.raw('POST', `/api/staff/bills/${bill.order_id}/confirm-cash`, { amount_received: 50_000, expected_total: q.totals.total }, { idempotencyKey: true }),
    );
    await timed('transition_start', 200, () => kitchen.raw('POST', `/api/staff/orders/${bill.order_id}/transition`, { expected: 'queued', to: 'preparing' }));
    await timed('transition_ready', 200, () => kitchen.raw('POST', `/api/staff/orders/${bill.order_id}/transition`, { expected: 'preparing', to: 'ready' }));
  }
  await releaseHolds(pm);

  // the server's own latency_ms for exactly these requests
  await new Promise((r) => setTimeout(r, 500));
  const byId = new Map<string, { latency: number; route: string }>();
  for (const l of pm.server.logEvents('http_response') as Array<Record<string, any>>) {
    const id = l.span?.request_id;
    if (id) byId.set(id, { latency: Number(l.latency_ms), route: String(l.span?.route ?? '') });
  }
  const result: Record<string, any> = {};
  for (const [name, list] of Object.entries(samples)) {
    for (const s of list) s.serverMs = s.requestId && byId.has(s.requestId) ? byId.get(s.requestId)!.latency : null;
    const graded = list.slice(WARMUP);
    const server = graded.map((s) => s.serverMs).filter((v): v is number => typeof v === 'number');
    result[name] = {
      route: list.find((s) => s.requestId && byId.has(s.requestId!)) ? byId.get(list.find((s) => s.requestId && byId.has(s.requestId!))!.requestId!)!.route : null,
      warmupMs: list.slice(0, WARMUP).map((s) => Math.round(s.ms * 10) / 10),
      client: percentiles(graded.map((s) => s.ms)),
      server: server.length ? percentiles(server) : null,
      matchedServerLines: server.length,
    };
  }
  await saveJson(GROUP, 'perf-action-latency', {
    budgetP95Ms: ACTION_P95_MS,
    method: 'client: wall time of the HTTP call from the Playwright test process on localhost (127.0.0.1); server: latency_ms of the http_response log line with the same x-request-id (whole milliseconds)',
    warmup: WARMUP,
    samples: { quote: NQ, others: N },
    result,
    raw: Object.fromEntries(Object.entries(samples).map(([k, v]) => [k, v.map((s) => ({ ms: Math.round(s.ms * 100) / 100, serverMs: s.serverMs }))])),
  });
  await cashier.close();
  await kitchen.close();
  const graded = ['quote', 'order_confirm', 'cash_confirm', 'transition_start', 'transition_ready'];
  const over = graded.filter((k) => result[k].client.p95 >= ACTION_P95_MS).map((k) => `${k}: client p95 ${result[k].client.p95} ms`);
  expect(over, `p95 under ${ACTION_P95_MS} ms\n${JSON.stringify(Object.fromEntries(graded.map((k) => [k, result[k].client])), null, 1)}`).toEqual([]);
});
