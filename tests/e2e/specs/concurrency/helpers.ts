/**
 * Local helpers of the 13.3 concurrency spec (`specs/30-concurrency.spec.ts`). The shared
 * `support/` helpers stay unchanged; this file only adds what an API-level race needs:
 *
 * - staff sessions on plain request contexts (no browser), with `Origin`, `X-CSRF-Token` and
 *   `Idempotency-Key` handling (4.6, 4.7);
 * - k6-style measurement: every request of a burst is timed, its status and error code kept,
 *   and the burst summarised as a trend (p50, p95, max) and a peak of requests in flight;
 * - a raw SSE client on `node:http`, so a stream stays open while the test reads it;
 * - a local mock of the Midtrans charge endpoint that can hold a charge open (the crash window
 *   between transaction 1 and transaction 2 of 7.2) or answer it;
 * - the `pesan-mandiri init` CLI (2.11) for a database without demo data (the midtrans mode
 *   refuses `POS_DEMO=true`, and `POS_DEMO=false` refuses a database that holds demo data).
 *
 * The file name does not end in `.spec.ts`, so Playwright never runs it as a spec.
 */
import { spawn } from 'node:child_process';
import http from 'node:http';
import type { AddressInfo } from 'node:net';
import { performance } from 'node:perf_hooks';
import { request as playwrightRequest } from '@playwright/test';
import type { APIRequestContext, APIResponse } from '@playwright/test';
import { findItem, findOption } from '../../support';
import type { LogLine, MenuSnapshot, PaymentMethod, ServiceMode, Totals } from '../../support';

// ----- DTOs this spec reads (pos_core::api; only the fields used) -----

export interface BillDetail {
  order_id: string;
  bill_code: string;
  display_code: string;
  status: string;
  payment_status: string;
  total: number;
  expires_at: number | null;
  paid_at: number | null;
  paid_method: PaymentMethod | null;
}
export interface CashConfirmed {
  order_id: string;
  queue_code: string;
  queue_no: number;
  paid_at: number;
  total: number;
  amount_received: number;
  change_due: number;
  receipt_url: string;
  tracking_url: string;
}
export interface CounterOrderCreated {
  order: { order_id: string; public_token: string; queue_code: string | null; status: string; payment_status: string; total: number };
  cash: CashConfirmed | null;
  qris: unknown;
}
export interface ReportOrderRow {
  order_id: string;
  queue_code: string;
  paid_at: number;
  channel: string;
  payment_method: PaymentMethod;
  [key: string]: unknown;
}
export interface CashByStaff {
  staff_id: string;
  display_name: string;
  confirmations: number;
  amount: number;
}
export interface DailyReport {
  business_date: string;
  cash_by_staff: CashByStaff[];
  [key: string]: unknown;
}
export interface ErrorBody {
  error?: { code?: string; message?: string; retryable?: boolean; details?: Record<string, unknown> | null };
}

// ----- small utilities -----

/** The business date (3.7) of `ms` at the outlet offset: the local calendar date, `YYYY-MM-DD`. */
export function businessDate(ms: number, utcOffsetMinutes: number): string {
  return new Date(ms + utcOffsetMinutes * 60_000).toISOString().slice(0, 10);
}

/** The number of a queue code (`A-007` is 7, `Q-1024` is 1024); NaN when it does not parse. */
export function queueNumber(code: string | null | undefined): number {
  const m = /^[A-Z]+-(\d{3,})$/.exec(code ?? '');
  return m ? Number(m[1]) : Number.NaN;
}

/** Milliseconds since the epoch of a log `timestamp` (microsecond ISO text; kept to the ms). */
export function logMs(line: LogLine): number {
  const ts = typeof line.timestamp === 'string' ? line.timestamp : '';
  const m = /^(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2})(\.\d+)?Z$/.exec(ts);
  if (!m) return Number.NaN;
  const frac = (m[2] ?? '.000').slice(0, 4).padEnd(4, '0');
  return Date.parse(`${m[1]}${frac}Z`);
}

/** The `span` of an `http_response` line (OA-11 (a)). */
export function spanOf(line: LogLine): { route?: string; method?: string; client_ip?: string } {
  const span = line.span;
  return span && typeof span === 'object' ? (span as { route?: string; method?: string; client_ip?: string }) : {};
}

/** `http_response` lines of one route template (exact match) at or after `sinceMs`. */
export function responsesOf(lines: LogLine[], route: string, sinceMs = 0): LogLine[] {
  return lines.filter((l) => l.event === 'http_response' && spanOf(l).route === route && logMs(l) >= sinceMs);
}

/** JSON with object keys sorted at every level: equal values give equal text whatever the key order. */
export function canonical(value: unknown): string {
  const sortKeys = (v: unknown): unknown => {
    if (Array.isArray(v)) return v.map(sortKeys);
    if (v && typeof v === 'object') {
      return Object.fromEntries(
        Object.keys(v as Record<string, unknown>)
          .sort()
          .map((k) => [k, sortKeys((v as Record<string, unknown>)[k])]),
      );
    }
    return v;
  };
  return JSON.stringify(sortKeys(value));
}

/** Counts a list of numbers or strings: `{ "200": 1, "409": 19 }`. */
export function tally(values: Array<string | number>): Record<string, number> {
  const out: Record<string, number> = {};
  for (const v of values) out[String(v)] = (out[String(v)] ?? 0) + 1;
  return out;
}

// ----- k6-style measurement -----

export interface Outcome<T = unknown> {
  kind: string;
  label: string;
  status: number;
  code: string | null;
  body: T | null;
  text: string;
  headers: Record<string, string>;
  /** ms since the burst start (client side, performance.now). */
  startMs: number;
  endMs: number;
  ms: number;
  /** A transport error instead of a response. */
  error: string | null;
}

/** Runs one request of a burst and keeps its timing, status, error code and parsed body. */
export async function timed<T>(kind: string, label: string, run: () => Promise<APIResponse>, t0: number): Promise<Outcome<T>> {
  const startMs = performance.now() - t0;
  try {
    const res = await run();
    const text = await res.text();
    const endMs = performance.now() - t0;
    let body: T | null = null;
    let code: string | null = null;
    try {
      body = JSON.parse(text) as T;
      code = (body as ErrorBody | null)?.error?.code ?? null;
    } catch {
      // not JSON
    }
    return { kind, label, status: res.status(), code, body, text, headers: res.headers(), startMs, endMs, ms: endMs - startMs, error: null };
  } catch (e) {
    const endMs = performance.now() - t0;
    return { kind, label, status: 0, code: null, body: null, text: '', headers: {}, startMs, endMs, ms: endMs - startMs, error: String(e) };
  }
}

export interface Trend {
  count: number;
  min: number;
  avg: number;
  p50: number;
  p90: number;
  p95: number;
  max: number;
}

/** k6 `Trend` summary (nearest-rank percentiles), rounded to 0.1 ms. */
export function trend(values: number[]): Trend {
  const s = [...values].sort((a, b) => a - b);
  const r = (v: number) => Math.round(v * 10) / 10;
  const q = (p: number) => (s.length ? s[Math.min(s.length - 1, Math.max(0, Math.ceil(p * s.length) - 1))] : Number.NaN);
  return {
    count: s.length,
    min: r(s[0] ?? Number.NaN),
    avg: r(s.length ? s.reduce((a, b) => a + b, 0) / s.length : Number.NaN),
    p50: r(q(0.5)),
    p90: r(q(0.9)),
    p95: r(q(0.95)),
    max: r(s[s.length - 1] ?? Number.NaN),
  };
}

/** The largest number of requests in flight at once (client side). */
export function peakInFlight(spans: Array<{ startMs: number; endMs: number }>): number {
  const marks: Array<[number, number]> = [];
  for (const s of spans) {
    marks.push([s.startMs, 1]);
    marks.push([s.endMs, -1]);
  }
  marks.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  let now = 0;
  let peak = 0;
  for (const [, d] of marks) {
    now += d;
    peak = Math.max(peak, now);
  }
  return peak;
}

/** The compact form of an outcome for the evidence JSON (no bodies of successful calls). */
export function brief(o: Outcome): Record<string, unknown> {
  return {
    kind: o.kind,
    label: o.label,
    status: o.status,
    code: o.code,
    start_ms: Math.round(o.startMs * 10) / 10,
    end_ms: Math.round(o.endMs * 10) / 10,
    ms: Math.round(o.ms * 10) / 10,
    ...(o.error ? { error: o.error } : {}),
    ...(o.status >= 400 || o.status === 0 ? { body: o.text.slice(0, 400) } : {}),
  };
}

// ----- staff sessions on plain request contexts -----

export interface StaffWho {
  staff_code: string;
  pin: string;
  outlet_slug?: string;
}

export interface CallOpts {
  idempotencyKey?: string;
  headers?: Record<string, string>;
}

export interface ApiStaff {
  readonly code: string;
  readonly staffId: string;
  readonly role: string;
  readonly csrf: string;
  readonly http: APIRequestContext;
  raw(method: string, path: string, body?: unknown, options?: CallOpts): Promise<APIResponse>;
  get<T>(path: string): Promise<T>;
  post<T>(path: string, body?: unknown, options?: CallOpts): Promise<T>;
  dispose(): Promise<void>;
}

/** Throws with the status and the start of the body unless the answer is 2xx. */
export async function okJson<T>(res: APIResponse, what: string): Promise<T> {
  const text = await res.text();
  if (res.status() < 200 || res.status() >= 300) throw new Error(`${what}: HTTP ${res.status()} ${text.slice(0, 400)}`);
  return (text ? JSON.parse(text) : undefined) as T;
}

/** `POST /api/staff/login` on a new request context; its cookie jar then holds `pm_sid` and `pm_kd`. */
export async function loginStaffApi(server: { url: string; origin: string }, who: StaffWho): Promise<ApiStaff> {
  const ctx = await playwrightRequest.newContext({ baseURL: server.url });
  const res = await ctx.fetch('/api/staff/login', {
    method: 'POST',
    headers: { Origin: server.origin },
    data: { staff_code: who.staff_code, outlet_slug: who.outlet_slug ?? null, pin: who.pin },
    failOnStatusCode: false,
    maxRedirects: 0,
  });
  let login: { csrf_token: string; staff: { staff_id: string; role: string } };
  try {
    login = await okJson(res, `staff login ${who.staff_code}`);
  } catch (e) {
    await ctx.dispose();
    throw e;
  }
  const csrf = login.csrf_token;
  const raw = (method: string, path: string, body?: unknown, options: CallOpts = {}) => {
    const headers: Record<string, string> = {};
    if (method !== 'GET' && method !== 'HEAD') {
      headers.Origin = server.origin;
      headers['X-CSRF-Token'] = csrf;
    }
    if (options.idempotencyKey) headers['Idempotency-Key'] = options.idempotencyKey;
    Object.assign(headers, options.headers ?? {});
    return ctx.fetch(path, {
      method,
      headers,
      ...(body === undefined ? {} : { data: body }),
      failOnStatusCode: false,
      maxRedirects: 0,
    });
  };
  return {
    code: who.staff_code,
    staffId: login.staff.staff_id,
    role: login.staff.role,
    csrf,
    http: ctx,
    raw,
    get: async <T>(path: string) => okJson<T>(await raw('GET', path), `GET ${path}`),
    post: async <T>(path: string, body?: unknown, options: CallOpts = {}) =>
      okJson<T>(await raw('POST', path, body, options), `POST ${path}`),
    dispose: () => ctx.dispose(),
  };
}

// ----- carts and quotes -----

export interface CartWish {
  item: string;
  qty?: number;
  options?: string[];
}

/** `LineInput`s (5.2) for a menu: named options, plus each required group's default. */
export function cartLines(menu: MenuSnapshot, wishes: CartWish[]) {
  return wishes.map((w, i) => {
    const item = findItem(menu, w.item);
    const optionIds = (w.options ?? []).map((name) => findOption(item, name).id);
    for (const group of item.option_groups) {
      if (group.min_select < 1 || group.options.some((o) => optionIds.includes(o.id))) continue;
      const fallback = group.options.find((o) => o.is_default);
      if (!fallback) throw new Error(`${JSON.stringify(item.name)} needs a choice in ${JSON.stringify(group.name)}`);
      optionIds.push(fallback.id);
    }
    return { key: `line-${i}`, item_id: item.id, qty: w.qty ?? 1, option_ids: optionIds, note: null, seen_unit_price: item.price };
  });
}

/** `POST /api/orders/quote` through any request context; returns the totals and menu version. */
export async function quoteTotals(
  http: APIRequestContext,
  origin: string,
  context: Record<string, string>,
  serviceMode: ServiceMode,
  lines: unknown[],
  menuVersion: string,
): Promise<{ totals: Totals; menu_version: string }> {
  const res = await http.fetch('/api/orders/quote', {
    method: 'POST',
    headers: { Origin: origin },
    data: { context, service_mode: serviceMode, lines, menu_version: menuVersion },
    failOnStatusCode: false,
    maxRedirects: 0,
  });
  return okJson(res, 'POST /api/orders/quote');
}

// ----- SSE client (node:http) -----

export interface SseConn {
  readonly url: string;
  readonly status: number;
  readonly headers: http.IncomingHttpHeaders;
  /** Everything received so far (the whole body for a refused stream). */
  readonly text: string;
  readonly ended: boolean;
  /** ms from the request to the hello event (200) or to the end of the body (refusal). */
  readonly readyMs: number;
  /** Resolves with the text once `predicate(text)` holds; rejects after `timeoutMs`. */
  waitFor(predicate: (text: string) => boolean, timeoutMs?: number): Promise<string>;
  /** Drops the connection (the client goes away). */
  close(): void;
}

/**
 * Opens `GET url` as an event stream on its own connection. Resolves when a 200 stream has
 * delivered its `hello` event, or when a refused stream's body has ended.
 */
export function openSse(url: string, readyTimeoutMs = 10_000): Promise<SseConn> {
  return new Promise((resolve, reject) => {
    const t0 = performance.now();
    let settled = false;
    const req = http.get(url, { agent: false, headers: { Accept: 'text/event-stream', 'Cache-Control': 'no-cache' } });
    const timer = setTimeout(() => {
      if (settled) return;
      settled = true;
      req.destroy();
      reject(new Error(`no SSE answer within ${readyTimeoutMs} ms: ${url}`));
    }, readyTimeoutMs);
    req.on('error', (e) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      reject(e);
    });
    req.on('response', (res) => {
      let text = '';
      let ended = false;
      let readyMs = Number.NaN;
      const listeners: Array<() => void> = [];
      const notify = () => {
        for (const l of [...listeners]) l();
      };
      res.setEncoding('utf8');
      res.on('data', (chunk: string) => {
        text += chunk;
        notify();
      });
      res.on('end', () => {
        ended = true;
        notify();
      });
      res.on('close', () => {
        ended = true;
        notify();
      });
      res.on('error', () => {
        ended = true;
        notify();
      });
      const conn: SseConn = {
        url,
        status: res.statusCode ?? 0,
        headers: res.headers,
        get text() {
          return text;
        },
        get ended() {
          return ended;
        },
        get readyMs() {
          return readyMs;
        },
        waitFor(predicate, timeoutMs = 10_000) {
          return new Promise((done, fail) => {
            if (predicate(text)) {
              done(text);
              return;
            }
            const remove = () => {
              const i = listeners.indexOf(check);
              if (i >= 0) listeners.splice(i, 1);
            };
            const t = setTimeout(() => {
              remove();
              fail(new Error(`stream text did not match within ${timeoutMs} ms; got: ${text.slice(-400)}`));
            }, timeoutMs);
            const check = () => {
              if (predicate(text)) {
                clearTimeout(t);
                remove();
                done(text);
              }
            };
            listeners.push(check);
          });
        },
        close() {
          res.destroy();
          req.destroy();
        },
      };
      const ready = () => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        readyMs = performance.now() - t0;
        resolve(conn);
      };
      if (conn.status === 200) {
        const check = () => {
          if (text.includes('event: hello')) {
            listeners.splice(listeners.indexOf(check), 1);
            ready();
          }
        };
        listeners.push(check);
        check();
      } else {
        const check = () => {
          if (ended) {
            listeners.splice(listeners.indexOf(check), 1);
            ready();
          }
        };
        listeners.push(check);
      }
    });
  });
}

/** The `data:` JSON of the first event named `name` in an SSE text, or null. */
export function sseData(text: string, name: string): Record<string, unknown> | null {
  for (const block of text.split('\n\n')) {
    const lines = block.split('\n');
    if (!lines.includes(`event: ${name}`)) continue;
    const data = lines.filter((l) => l.startsWith('data:')).map((l) => l.slice(5).trimStart()).join('\n');
    try {
      return JSON.parse(data) as Record<string, unknown>;
    } catch {
      return null;
    }
  }
  return null;
}

// ----- mock Midtrans gateway -----

export interface MockRequest {
  at: number;
  method: string;
  path: string;
  body: unknown;
  /** `held`/`answered` (charge), `status:<state>`, `expire:<state>`, `cancel:<state>`, `unknown_ref`, `not_found`. */
  outcome: string;
  /** When a held charge's connection closed (the caller went away). */
  closedAt: number | null;
}

export interface MockGateway {
  readonly url: string;
  /** `hang`: hold every charge open without an answer; `answer`: 201 pending with a QR string. */
  mode: 'hang' | 'answer';
  readonly requests: MockRequest[];
  charges(): MockRequest[];
  waitForCharges(n: number, timeoutMs?: number): Promise<MockRequest[]>;
  close(): Promise<void>;
}

/**
 * A local stand-in for the Midtrans Core API calls of 7.1: `POST /v2/charge`, and
 * `GET /v2/{ref}/status`, `POST /v2/{ref}/expire`, `POST /v2/{ref}/cancel`. Every charge it
 * received (also a held one: the request did reach the gateway) is a pending transaction;
 * status reports it, expire answers 407 `expire`, cancel 200 `cancel`; an unknown ref is 404.
 * It listens on an OS-assigned port of 127.0.0.1 and records method, path and body of each
 * call (never headers: they carry the Basic auth).
 */
export async function startMockGateway(): Promise<MockGateway> {
  const held = new Set<http.ServerResponse>();
  const requests: MockRequest[] = [];
  const waiters: Array<() => void> = [];
  const known = new Map<string, { state: string; amount: number }>();
  const txBody = (ref: string, t: { state: string; amount: number }, statusCode: string, message: string) => ({
    status_code: statusCode,
    status_message: message,
    transaction_id: `mock-${ref}`,
    order_id: ref,
    merchant_id: 'MOCKQA',
    gross_amount: `${t.amount}.00`,
    currency: 'IDR',
    payment_type: 'qris',
    transaction_status: t.state,
    fraud_status: 'accept',
  });
  const server = http.createServer((req, res) => {
    const chunks: Buffer[] = [];
    req.on('data', (c: Buffer) => chunks.push(c));
    req.on('end', () => {
      const raw = Buffer.concat(chunks).toString('utf8');
      let body: unknown = raw;
      try {
        body = raw ? JSON.parse(raw) : null;
      } catch {
        // keep the text
      }
      const entry: MockRequest = { at: Date.now(), method: req.method ?? '', path: req.url ?? '', body, outcome: 'not_found', closedAt: null };
      requests.push(entry);
      const json = (status: number, value: unknown) => {
        res.writeHead(status, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify(value));
      };
      const op = /^\/v2\/([^/]+)\/(status|expire|cancel)$/.exec(entry.path);
      if (entry.method === 'POST' && entry.path === '/v2/charge') {
        const b = (body ?? {}) as { transaction_details?: { order_id?: string; gross_amount?: number } };
        const ref = b.transaction_details?.order_id ?? 'UNKNOWN';
        const tx = { state: 'pending', amount: b.transaction_details?.gross_amount ?? 0 };
        known.set(ref, tx);
        if (gateway.mode === 'hang') {
          entry.outcome = 'held';
          held.add(res);
          res.on('close', () => {
            held.delete(res);
            entry.closedAt = Date.now();
          });
        } else {
          entry.outcome = 'answered';
          json(200, {
            ...txBody(ref, tx, '201', 'Success, QRIS transaction is created'),
            acquirer: 'gopay',
            qr_string: `00020101021226590016ID.CO.MOCKQA.WWW011893600000000000000002120000000000005204581453033605802ID5920MOCK GATEWAY UJI QA6007JAKARTA6105101106304${ref.slice(-4)}`,
          });
        }
      } else if (op) {
        const [, ref, verb] = op;
        const tx = known.get(ref);
        if (!tx) {
          entry.outcome = 'unknown_ref';
          json(200, { status_code: '404', status_message: "Transaction doesn't exist." });
        } else if (verb === 'status') {
          entry.outcome = `status:${tx.state}`;
          json(200, txBody(ref, tx, tx.state === 'pending' ? '201' : tx.state === 'expire' ? '407' : '200', 'Success, transaction is found'));
        } else if (verb === 'expire') {
          if (tx.state === 'pending') tx.state = 'expire';
          entry.outcome = `expire:${tx.state}`;
          json(200, txBody(ref, tx, tx.state === 'expire' ? '407' : '412', 'Success, transaction is expired'));
        } else {
          if (tx.state === 'pending') tx.state = 'cancel';
          entry.outcome = `cancel:${tx.state}`;
          json(200, txBody(ref, tx, tx.state === 'cancel' ? '200' : '412', 'Success, transaction is canceled'));
        }
      } else {
        json(404, { status_code: '404', status_message: 'not mocked' });
      }
      for (const w of [...waiters]) w();
    });
  });
  await new Promise<void>((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => resolve());
  });
  const { port } = server.address() as AddressInfo;
  const gateway: MockGateway = {
    url: `http://127.0.0.1:${port}`,
    mode: 'answer',
    requests,
    charges: () => requests.filter((r) => r.method === 'POST' && r.path === '/v2/charge'),
    waitForCharges(n, timeoutMs = 10_000) {
      return new Promise((resolve, reject) => {
        const check = () => {
          const c = gateway.charges();
          if (c.length >= n) {
            clearTimeout(t);
            const i = waiters.indexOf(check);
            if (i >= 0) waiters.splice(i, 1);
            resolve(c);
          }
        };
        const t = setTimeout(() => {
          const i = waiters.indexOf(check);
          if (i >= 0) waiters.splice(i, 1);
          reject(new Error(`mock gateway saw ${gateway.charges().length} of ${n} charges within ${timeoutMs} ms`));
        }, timeoutMs);
        waiters.push(check);
        check();
      });
    },
    async close() {
      for (const res of held) res.destroy();
      server.closeAllConnections();
      await new Promise<void>((resolve) => server.close(() => resolve()));
    },
  };
  return gateway;
}

// ----- the CLI -----

export interface CliResult {
  code: number | null;
  signal: NodeJS.Signals | null;
  stdout: string;
  stderr: string;
}

/** Runs `pesan-mandiri <args>` with exactly `env` (plus the caller's non-POS variables). */
export function runCli(bin: string, args: string[], env: Record<string, string>, cwd: string, timeoutMs = 60_000): Promise<CliResult> {
  const full: Record<string, string> = {};
  for (const [k, v] of Object.entries(process.env)) {
    if (v !== undefined && !k.startsWith('POS_') && !k.startsWith('MIDTRANS_')) full[k] = v;
  }
  Object.assign(full, env);
  return new Promise((resolve, reject) => {
    const child = spawn(bin, args, { cwd, env: full, stdio: ['ignore', 'pipe', 'pipe'] });
    let stdout = '';
    let stderr = '';
    child.stdout.setEncoding('utf8').on('data', (c: string) => (stdout += c));
    child.stderr.setEncoding('utf8').on('data', (c: string) => (stderr += c));
    const t = setTimeout(() => child.kill('SIGKILL'), timeoutMs);
    child.once('error', (e) => {
      clearTimeout(t);
      reject(e);
    });
    child.once('exit', (code, signal) => {
      clearTimeout(t);
      resolve({ code, signal, stdout, stderr });
    });
  });
}

/** The 13.2 start environment of `support/server.ts` with changes; used for the CLI of the same data dir. */
export function startEnv(port: number, runDir: string, changes: Record<string, string | undefined>): Record<string, string> {
  const env: Record<string, string> = {
    POS_ENV: 'test',
    POS_DEMO: 'true',
    POS_TEST_FIXTURES: 'true',
    POS_PAYMENT_MODE: 'simulator',
    POS_BIND: `127.0.0.1:${port}`,
    POS_PUBLIC_BASE_URL: `http://127.0.0.1:${port}`,
    POS_DATABASE_URL: `sqlite://${runDir}/db/pos.db`,
    POS_UPLOAD_DIR: `${runDir}/uploads`,
  };
  for (const [k, v] of Object.entries(changes)) {
    if (v === undefined) delete env[k];
    else env[k] = v;
  }
  return env;
}
