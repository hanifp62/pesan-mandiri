/**
 * Local helpers of group extra-a (13.2 additional: reconnect, late payment, login lockout, idle
 * lock). Shared helpers live in tests/e2e/support and are not edited here.
 */
import type { Page, Request } from '@playwright/test';
import { saveJson } from '../../support';
import type { StaffSession } from '../../support';

export const GROUP = 'extra-a';

/** Outlet time "HH.MM" of an epoch ms (the demo outlet is UTC+7, utc_offset_minutes 420). */
export function hhmm(ms: number, offsetMinutes = 420): string {
  const d = new Date(ms + offsetMinutes * 60_000);
  return `${String(d.getUTCHours()).padStart(2, '0')}.${String(d.getUTCMinutes()).padStart(2, '0')}`;
}

/** Every "HH.MM" between two instants (inclusive), for a time printed somewhere in that window. */
export function hhmmWindow(fromMs: number, toMs: number, offsetMinutes = 420): string[] {
  const out = new Set<string>();
  for (let t = fromMs; t <= toMs; t += 30_000) out.add(hhmm(t, offsetMinutes));
  out.add(hhmm(toMs, offsetMinutes));
  return [...out];
}

export const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

/**
 * Marks a loaded page so a later check can prove it was never reloaded: a window property set
 * now must still be there, and the main frame must not have navigated again.
 */
export async function markNoReload(page: Page): Promise<() => Promise<{ marker: boolean; navigations: number }>> {
  let navigations = 0;
  page.on('framenavigated', (frame) => {
    if (frame === page.mainFrame()) navigations += 1;
  });
  await page.evaluate(() => {
    (window as unknown as { __pmNoReload?: string }).__pmNoReload = 'set-before-block';
  });
  return async () => ({
    marker: await page.evaluate(() => (window as unknown as { __pmNoReload?: string }).__pmNoReload === 'set-before-block'),
    navigations,
  });
}

export interface NetEvent {
  t: number;
  kind: 'request' | 'finished' | 'failed';
  method: string;
  url: string;
  status?: number;
  failure?: string;
}

/** Records the page's requests to paths that match `filter` (times are wall-clock ms). */
export function recordRequests(page: Page, filter: RegExp): NetEvent[] {
  const events: NetEvent[] = [];
  const keep = (r: Request) => filter.test(new URL(r.url()).pathname);
  page.on('request', (r) => {
    if (keep(r)) events.push({ t: Date.now(), kind: 'request', method: r.method(), url: r.url() });
  });
  page.on('requestfinished', async (r) => {
    if (!keep(r)) return;
    const res = await r.response().catch(() => null);
    events.push({ t: Date.now(), kind: 'finished', method: r.method(), url: r.url(), status: res?.status() });
  });
  page.on('requestfailed', (r) => {
    if (keep(r)) events.push({ t: Date.now(), kind: 'failed', method: r.method(), url: r.url(), failure: r.failure()?.errorText });
  });
  return events;
}

/** Gaps (ms) between consecutive request starts. */
export function gaps(times: number[]): number[] {
  const out: number[] = [];
  for (let i = 1; i < times.length; i += 1) out.push(times[i] - times[i - 1]);
  return out;
}

/**
 * Start of the steady polling run in a list of request times: the earliest request from which
 * every later gap is at most `maxGapMs` (other requests before it, such as a one-off probe, are
 * not polling). Null when fewer than `minRun` requests form such a run.
 */
export function steadyRunStart(times: number[], maxGapMs: number, minRun = 3): number | null {
  for (let i = 0; i < times.length; i += 1) {
    const rest = times.slice(i);
    if (rest.length < minRun) return null;
    if (gaps(rest).every((g) => g <= maxGapMs)) return times[i];
  }
  return null;
}

/** Polls `fn` until it returns a truthy value; returns the value and the wall-clock time it was seen. */
export async function waitFor<T>(fn: () => Promise<T>, timeoutMs: number, stepMs = 100): Promise<{ value: T; at: number }> {
  const end = Date.now() + timeoutMs;
  let last: T | undefined;
  for (;;) {
    last = await fn();
    if (last) return { value: last, at: Date.now() };
    if (Date.now() > end) throw new Error(`condition not met within ${timeoutMs} ms (last value ${JSON.stringify(last)})`);
    await sleep(stepMs);
  }
}

/** The kitchen board through a kitchen-capable session. */
export interface Ticket {
  order_id: string;
  queue_code: string;
  status: string;
}
export async function boardTickets(staff: StaffSession): Promise<Ticket[]> {
  const board = await staff.get<{ queued: Ticket[]; preparing: Ticket[]; ready: Ticket[] }>('/api/staff/queue', {
    background: true,
  });
  return [...board.queued, ...board.preparing, ...board.ready];
}

export async function ticketByCode(staff: StaffSession, code: string): Promise<Ticket> {
  const t = (await boardTickets(staff)).find((x) => x.queue_code === code);
  if (!t) throw new Error(`no ticket ${code} on the board`);
  return t;
}

/** `POST /api/staff/orders/{id}/transition` (`expected` -> `to`). */
export async function transition(staff: StaffSession, orderId: string, expected: string, to: string): Promise<unknown> {
  return staff.post(`/api/staff/orders/${orderId}/transition`, { expected, to });
}

export async function saveEvidence(name: string, data: unknown): Promise<string> {
  return saveJson(GROUP, name, data);
}

/**
 * Read-only rows from the server's SQLite database (evidence only: login_guard, sessions,
 * audit). Uses Node's built-in `node:sqlite`; the server keeps writing in WAL mode meanwhile.
 */
export function dbRows<T = Record<string, unknown>>(dbPath: string, sql: string, ...params: Array<string | number>): T[] {
  // eslint-disable-next-line @typescript-eslint/no-require-imports
  const { DatabaseSync } = require('node:sqlite') as typeof import('node:sqlite');
  const db = new DatabaseSync(dbPath, { readOnly: true });
  try {
    return db.prepare(sql).all(...params) as T[];
  } finally {
    db.close();
  }
}

export interface SseEvent {
  t: number;
  event: string;
  id: string | null;
  data: unknown;
}

/**
 * A Node-side EventSource reader (evidence of what a stream sent, e.g. `alert.created` on the
 * staff stream): GET `url` with the given cookies and collect every event until `close()`.
 */
export function readSse(url: string, cookieHeader: string): { events: SseEvent[]; ready: Promise<number>; close: () => void } {
  // eslint-disable-next-line @typescript-eslint/no-require-imports
  const http = require('node:http') as typeof import('node:http');
  const events: SseEvent[] = [];
  let req: import('node:http').ClientRequest | null = null;
  const ready = new Promise<number>((resolve, reject) => {
    req = http.get(url, { headers: { Accept: 'text/event-stream', Cookie: cookieHeader } }, (res) => {
      resolve(res.statusCode ?? 0);
      let buf = '';
      res.setEncoding('utf8');
      res.on('data', (chunk: string) => {
        buf += chunk;
        let cut: number;
        while ((cut = buf.indexOf('\n\n')) >= 0) {
          const block = buf.slice(0, cut);
          buf = buf.slice(cut + 2);
          let event = 'message';
          let id: string | null = null;
          const data: string[] = [];
          for (const line of block.split('\n')) {
            if (line.startsWith('event:')) event = line.slice(6).trim();
            else if (line.startsWith('id:')) id = line.slice(3).trim();
            else if (line.startsWith('data:')) data.push(line.slice(5).replace(/^ /, ''));
          }
          if (!data.length && event === 'message') continue;
          let parsed: unknown = data.join('\n');
          try {
            parsed = JSON.parse(parsed as string);
          } catch {
            // keep the raw text
          }
          events.push({ t: Date.now(), event, id, data: parsed });
        }
      });
    });
    req.on('error', (e) => reject(e));
  });
  return {
    events,
    ready,
    close: () => {
      req?.destroy();
    },
  };
}

/**
 * Records the connection states that pos-ui `sse.js` announces with the `pm:connection` event
 * ("connecting", "live", "reconnecting", "polling", "paused", "closed"), with the page's wall
 * clock (no fake clock is installed where this is used, so it matches the test's `Date.now()`).
 */
export async function recordConnectionStates(page: Page): Promise<() => Promise<Array<{ t: number; state: string }>>> {
  await page.evaluate(() => {
    const w = window as unknown as { __pmConn?: Array<{ t: number; state: string }> };
    w.__pmConn = [];
    document.addEventListener('pm:connection', (e) => {
      w.__pmConn!.push({ t: Date.now(), state: String((e as CustomEvent<{ state?: string }>).detail?.state) });
    });
  });
  return () => page.evaluate(() => (window as unknown as { __pmConn?: Array<{ t: number; state: string }> }).__pmConn ?? []);
}

/** The `Cookie` header a browser context would send to `url`. */
export async function cookieHeader(context: import('@playwright/test').BrowserContext, url: string): Promise<string> {
  return (await context.cookies(url)).map((c) => `${c.name}=${c.value}`).join('; ');
}
