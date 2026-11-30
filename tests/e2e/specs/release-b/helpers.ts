/**
 * Local helpers of the release-b group (BUILD_SPEC 13.2 scenarios 4 to 6). Shared helpers live in
 * tests/e2e/support/ and are not changed here; everything below only reads the product:
 *
 * - `dbRows` reads the server's SQLite file read-only (`sqlite3 -readonly -json`), the strongest
 *   proof that "no order exists" at a given moment (13.2 scenario 4) or that a row changed.
 * - `recordSse` captures every EventSource message a page receives through the Chrome DevTools
 *   Protocol (`Network.eventSourceMessageReceived`), so the TV and phone streams can be inspected
 *   without touching page code (13.2 scenario 6 "inspect TV stream").
 * - `watchDom` logs every change of chosen elements (text or attribute) with a timestamp through a
 *   MutationObserver, so a state that shows for a moment and goes away is still recorded.
 * - `rupiah` formats like the product (`Rp6.000`), `setPrice` and `setAvailable` restore data.
 */
import { execFileSync } from 'node:child_process';
import type { Page } from '@playwright/test';
import type { MenuSnapshot, PmServer, StaffSession } from '../../support';
import { findItem } from '../../support';

export const GROUP = 'release-b';

/** `Rp6.000` (Indonesian grouping, no space), as `pos-ui` formats money. */
export function rupiah(n: number): string {
  return `Rp${Math.round(n).toLocaleString('id-ID')}`;
}

/** `HH.MM` of an epoch-ms time at a UTC offset in minutes (the outlet clock, `hhmm` of format.js). */
export function hhmm(ms: number, offsetMinutes: number): string {
  const d = new Date(ms + offsetMinutes * 60_000);
  return `${String(d.getUTCHours()).padStart(2, '0')}.${String(d.getUTCMinutes()).padStart(2, '0')}`;
}

/** Rows of a read-only query on the server's database (`sqlite3 -readonly -json`). */
export function dbRows<T = Record<string, unknown>>(server: PmServer, sql: string): T[] {
  const out = execFileSync('/usr/bin/sqlite3', ['-readonly', '-json', server.dbPath, sql], {
    encoding: 'utf8',
    timeout: 10_000,
  });
  return out.trim() ? (JSON.parse(out) as T[]) : [];
}

export interface OrderRow {
  id: string;
  public_token: string;
  status: string;
  payment_status: string;
  payment_method: string;
  total: number;
  bill_code: string | null;
  replaced_by_order_id: string | null;
  cancel_reason: string | null;
  queue_code: string | null;
  created_at: number;
}

/** Every order of every outlet, oldest first. */
export function orderRows(server: PmServer): OrderRow[] {
  return dbRows<OrderRow>(
    server,
    'SELECT id, public_token, status, payment_status, payment_method, total, bill_code, replaced_by_order_id, cancel_reason, queue_code, created_at FROM orders ORDER BY created_at, id',
  );
}

export interface SseMessage {
  /** Wall-clock ms in the test process when CDP reported the message. */
  t: number;
  url: string;
  event: string;
  id: string;
  data: string;
}

/**
 * Starts recording the EventSource messages of `page` (call before `page.goto`). The returned
 * array fills while the page lives; `opened` counts the stream requests seen.
 */
export async function recordSse(page: Page): Promise<{ messages: SseMessage[]; urls: Map<string, string> }> {
  const cdp = await page.context().newCDPSession(page);
  const urls = new Map<string, string>();
  const messages: SseMessage[] = [];
  cdp.on('Network.requestWillBeSent', (e: { requestId: string; request: { url: string } }) => {
    urls.set(e.requestId, e.request.url);
  });
  cdp.on(
    'Network.eventSourceMessageReceived',
    (e: { requestId: string; eventName: string; eventId: string; data: string }) => {
      messages.push({ t: Date.now(), url: urls.get(e.requestId) ?? '?', event: e.eventName, id: e.eventId, data: e.data });
    },
  );
  await cdp.send('Network.enable');
  return { messages, urls };
}

export interface DomChange {
  /** Wall-clock ms in the test process when the change reached the test. */
  t: number;
  name: string;
  value: string | null;
}

/**
 * Logs every change of the watched elements (call before `page.goto`; survives reloads). Each
 * entry of `watch` is a CSS selector, read as normalized text, or `{ sel, attr }` for an attribute.
 */
export async function watchDom(
  page: Page,
  watch: Record<string, string | { sel: string; attr: string }>,
): Promise<DomChange[]> {
  const log: DomChange[] = [];
  const fn = `__pmDomPush_${Math.random().toString(36).slice(2, 8)}`;
  await page.exposeFunction(fn, (name: string, value: string | null) => {
    log.push({ t: Date.now(), name, value });
  });
  await page.addInitScript(
    ({ fn: push, watch: cfg }) => {
      const last: Record<string, string | null | undefined> = {};
      const read = () => {
        for (const [name, spec] of Object.entries(cfg)) {
          const sel = typeof spec === 'string' ? spec : spec.sel;
          const el = document.querySelector(sel);
          let v: string | null = null;
          if (el) v = typeof spec === 'string' ? (el.textContent || '').replace(/\s+/g, ' ').trim() : el.getAttribute(spec.attr);
          if (last[name] !== v) {
            last[name] = v;
            (window as unknown as Record<string, (n: string, v: string | null) => void>)[push](name, v);
          }
        }
      };
      const start = () => {
        read();
        new MutationObserver(read).observe(document.documentElement, {
          subtree: true,
          childList: true,
          characterData: true,
          attributes: true,
        });
      };
      if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start);
      else start();
    },
    { fn, watch },
  );
  return log;
}

/** Owner or manager: sets an item's price through the admin API (5.5), reading `updated_at` first. */
export async function setPrice(staff: StaffSession, itemId: string, price: number): Promise<void> {
  const item = await staff.get<{ updated_at: number }>(`/api/admin/menu-items/${itemId}`);
  const res = await staff.raw('PATCH', `/api/admin/menu-items/${itemId}`, { price, expected_updated_at: item.updated_at });
  if (!res.ok()) throw new Error(`PATCH price ${itemId}: ${res.status()} ${await res.text()}`);
}

/** Any staff role with KitchenOps: the Ada/Habis switch of an item (5.4). */
export async function setAvailable(staff: StaffSession, itemId: string, available: boolean): Promise<void> {
  const res = await staff.raw('POST', `/api/staff/menu-items/${itemId}/availability`, { available });
  if (!res.ok()) throw new Error(`availability ${itemId}: ${res.status()} ${await res.text()}`);
}

export function itemId(menu: MenuSnapshot, name: string): string {
  return findItem(menu, name).id;
}

/** The phrases the 10.0 honesty rule forbids once a QR was shown (06 SEC-23, C-06). */
export const FORBIDDEN_BALANCE_CLAIMS = ['tidak ada saldo terpotong', 'belum ada saldo terpotong'];

/** Every forbidden balance claim found in `text` (case-insensitive). */
export function balanceClaims(text: string): string[] {
  const low = text.toLowerCase();
  return FORBIDDEN_BALANCE_CLAIMS.filter((p) => low.includes(p));
}
