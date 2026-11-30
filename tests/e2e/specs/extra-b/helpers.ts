/**
 * Local helpers of the WP-QA group extra-b (specs 24 to 28: admin flows, report vs CSV, privacy,
 * TV sound test, offline page). Shared helpers live in ../../support and are not edited here.
 *
 * Not a spec file (no `.spec.ts`), so Playwright never runs it on its own.
 */
import { execFileSync } from 'node:child_process';
import { deflateSync, crc32 } from 'node:zlib';
import type { Locator, Page } from '@playwright/test';
import type { Fixtures, MenuSnapshot, PmApi, StaffSession } from '../../support';
import { findItem } from '../../support';

/** Evidence group of these specs (tests/e2e/evidence/extra-b/). */
export const GROUP = 'extra-b';

// ----- money -----

/** "Rp27.000" or "Rp 27.000" -> 27000 (the first rupiah amount in `text`). */
export function rupiahIn(text: string): number {
  const m = /Rp\s?([\d.]+)/.exec(text);
  if (!m) throw new Error(`no rupiah amount in ${JSON.stringify(text)}`);
  return Number(m[1].replace(/\./g, ''));
}

/** 27000 -> "Rp27.000" (BUILD_SPEC 0.3 money format: no space, dot thousands). */
export function rupiah(n: number): string {
  return `Rp${String(n).replace(/\B(?=(\d{3})+(?!\d))/g, '.')}`;
}

/** U+2014 and U+2013 are forbidden in copy (BUILD_SPEC 0.3). */
export const DASHES = /[–—]/;

// ----- images -----

/**
 * A valid RGB PNG of `width` x `height` (a gradient, so the encoder has real pixels to decode).
 * Built with zlib only: no image library is a dependency of the test package.
 */
export function pngBuffer(width: number, height: number): Buffer {
  const raw = Buffer.alloc((width * 3 + 1) * height);
  for (let y = 0; y < height; y++) {
    const row = y * (width * 3 + 1);
    raw[row] = 0; // filter: none
    for (let x = 0; x < width; x++) {
      const o = row + 1 + x * 3;
      raw[o] = (x * 255) / width;
      raw[o + 1] = (y * 255) / height;
      raw[o + 2] = 160;
    }
  }
  const chunk = (type: string, data: Buffer) => {
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    const td = Buffer.concat([Buffer.from(type, 'ascii'), data]);
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(td) >>> 0);
    return Buffer.concat([len, td, crc]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 2; // colour type RGB
  ihdr[10] = 0;
  ihdr[11] = 0;
  ihdr[12] = 0;
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('IDAT', deflateSync(raw)),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

/** Width and height from a baseline or progressive JPEG's SOF marker; null when none is found. */
export function jpegSize(buf: Buffer): { width: number; height: number } | null {
  if (buf[0] !== 0xff || buf[1] !== 0xd8) return null;
  let i = 2;
  while (i + 9 < buf.length) {
    if (buf[i] !== 0xff) {
      i++;
      continue;
    }
    const marker = buf[i + 1];
    const len = buf.readUInt16BE(i + 2);
    if (marker >= 0xc0 && marker <= 0xcf && marker !== 0xc4 && marker !== 0xc8 && marker !== 0xcc) {
      return { height: buf.readUInt16BE(i + 5), width: buf.readUInt16BE(i + 7) };
    }
    i += 2 + len;
  }
  return null;
}

// ----- database (read only, sqlite3 CLI of macOS) -----

export interface AuditRow {
  action: string;
  target_type: string;
  target_id: string | null;
  actor_staff_id: string | null;
  before_json: string | null;
  after_json: string | null;
}

/** Rows of `audit_log` for one action, oldest first (read-only connection; WAL is fine). */
export function auditRows(dbPath: string, action: string): AuditRow[] {
  if (!/^[a-z_.]+$/.test(action)) throw new Error(`bad action ${action}`);
  const out = execFileSync(
    'sqlite3',
    [
      '-readonly',
      '-json',
      dbPath,
      `select action, target_type, target_id, actor_staff_id, before_json, after_json from audit_log where action = '${action}' order by id`,
    ],
    { encoding: 'utf8' },
  ).trim();
  return out ? (JSON.parse(out) as AuditRow[]) : [];
}

/** One scalar or row set through the sqlite3 CLI (read only), as JSON rows. */
export function sqlRows<T = Record<string, unknown>>(dbPath: string, sql: string): T[] {
  const out = execFileSync('sqlite3', ['-readonly', '-json', dbPath, sql], { encoding: 'utf8' }).trim();
  return out ? (JSON.parse(out) as T[]) : [];
}

// ----- CSV (5.10: BOM, CRLF, quoted fields with doubled quotes) -----

/** Parses RFC 4180 CSV (quoted or plain fields, CRLF or LF). The BOM must be removed first. */
export function parseCsv(text: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let field = '';
  let quoted = false;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (quoted) {
      if (c === '"' && text[i + 1] === '"') {
        field += '"';
        i++;
      } else if (c === '"') {
        quoted = false;
      } else {
        field += c;
      }
      continue;
    }
    if (c === '"') quoted = true;
    else if (c === ',') {
      row.push(field);
      field = '';
    } else if (c === '\r' && text[i + 1] === '\n') {
      row.push(field);
      rows.push(row);
      row = [];
      field = '';
      i++;
    } else if (c === '\n') {
      row.push(field);
      rows.push(row);
      row = [];
      field = '';
    } else field += c;
  }
  if (field !== '' || row.length) {
    row.push(field);
    rows.push(row);
  }
  return rows;
}

// ----- orders used as report data -----

/** The customer quote of `lines` (tax and service are 0 in the demo seed, so total = sum). */
export async function counterTotal(api: PmApi, lines: Array<{ item: string; qty?: number }>): Promise<number> {
  const menu = await api.menu('demo');
  return lines.reduce((sum, l) => sum + findItem(menu, l.item).price * (l.qty ?? 1), 0);
}

/** Line inputs for `POST /api/staff/orders` (items without required groups, or their defaults). */
export function counterLines(menu: MenuSnapshot, lines: Array<{ item: string; qty?: number }>) {
  return lines.map((l, i) => {
    const item = findItem(menu, l.item);
    const option_ids: string[] = [];
    for (const g of item.option_groups) {
      if (g.min_select < 1) continue;
      const d = g.options.find((o) => o.is_default);
      if (!d) throw new Error(`${item.name} needs a choice in ${g.name}`);
      option_ids.push(d.id);
    }
    return { key: `c-${i}`, item_id: item.id, qty: l.qty ?? 1, option_ids, note: null, seen_unit_price: item.price };
  });
}

/** A paid counter cash order created by the cashier (`POST /api/staff/orders`, channel `cashier`). */
export async function counterCashOrder(
  kasir: StaffSession,
  api: PmApi,
  lines: Array<{ item: string; qty?: number }>,
  received?: number,
): Promise<{ order_id: string; queue_code: string; total: number }> {
  const menu = await api.menu('demo');
  const total = await counterTotal(api, lines);
  const res = await kasir.post<{ order: { order_id: string; queue_code: string | null }; cash: { queue_code: string } | null }>(
    '/api/staff/orders',
    {
      lines: counterLines(menu, lines),
      nickname: null,
      expected_total: total,
      payment: { method: 'cash', amount_received: received ?? total },
    },
    { idempotencyKey: true },
  );
  return { order_id: res.order.order_id, queue_code: res.cash?.queue_code ?? String(res.order.queue_code), total };
}

/** Looks up a customer's cash bill by its code and confirms it (S2 path through the API). */
export async function confirmCustomerCash(
  kasir: StaffSession,
  billCode: string,
  received?: number,
): Promise<{ order_id: string; queue_code: string; total: number }> {
  const detail = await kasir.get<{ order_id: string; total?: number; totals?: { total: number } }>(
    `/api/staff/bills/${encodeURIComponent(billCode)}`,
  );
  const total = detail.totals?.total ?? detail.total;
  if (typeof total !== 'number') throw new Error(`no total in bill ${billCode}: ${JSON.stringify(detail).slice(0, 300)}`);
  await kasir.post(`/api/staff/bills/${detail.order_id}/hold`, undefined, { background: true });
  const done = await kasir.post<{ order_id: string; queue_code: string }>(
    `/api/staff/bills/${detail.order_id}/confirm-cash`,
    { amount_received: received ?? total, expected_total: total },
    { idempotencyKey: true },
  );
  return { order_id: done.order_id, queue_code: done.queue_code, total };
}

/** Today's business date of the demo outlet (`YYYY-MM-DD`, outlet offset 420 = WIB). */
export async function businessDate(api: PmApi, offsetMinutes = 420): Promise<string> {
  const now = await api.serverNow('demo');
  return new Date(now + offsetMinutes * 60_000).toISOString().slice(0, 10);
}

// ----- TV: speech and stream spy (browser API boundary only) -----

/**
 * Init script for TV pages: a stand-in `speechSynthesis` with one id-ID voice that records every
 * spoken text in `window.__pmSpy.spoken` (headless Chrome has no Indonesian voice, so the real
 * engine would make the announcer fall back to chimes and prove nothing), and an `EventSource`
 * subclass that counts opened streams and received `tv.test` events. The page code is untouched.
 */
export function tvSpyInit(): void {
  type Spied = { spoken: string[]; sse: { opens: number; urls: string[]; tvTest: number } };
  const spy: Spied = { spoken: [], sse: { opens: 0, urls: [], tvTest: 0 } };
  const voice = { name: 'Spy Bahasa Indonesia', lang: 'id-ID', localService: true, default: true, voiceURI: 'spy-id-ID' };
  class SpyUtterance {
    text: string;
    lang = '';
    voice: unknown = null;
    rate = 1;
    pitch = 1;
    volume = 1;
    onstart: ((e: Event) => void) | null = null;
    onend: ((e: Event) => void) | null = null;
    onerror: ((e: Event) => void) | null = null;
    constructor(text?: string) {
      this.text = String(text ?? '');
    }
    addEventListener(): void {}
    removeEventListener(): void {}
  }
  const synth = {
    speaking: false,
    pending: false,
    paused: false,
    onvoiceschanged: null,
    getVoices: () => [voice],
    speak(u: SpyUtterance) {
      spy.spoken.push(String(u.text));
      setTimeout(() => {
        try {
          u.onstart?.(new Event('start'));
        } catch {
          /* page handler error is the page's own */
        }
        try {
          u.onend?.(new Event('end'));
        } catch {
          /* idem */
        }
      }, 30);
    },
    cancel() {},
    pause() {},
    resume() {},
    addEventListener() {},
    removeEventListener() {},
    dispatchEvent() {
      return true;
    },
  };
  Object.defineProperty(window, 'SpeechSynthesisUtterance', { value: SpyUtterance, configurable: true, writable: true });
  Object.defineProperty(window, 'speechSynthesis', { value: synth, configurable: true });
  const Native = window.EventSource;
  class SpyEventSource extends Native {
    constructor(url: string | URL, init?: EventSourceInit) {
      super(url, init);
      spy.sse.urls.push(String(url));
      this.addEventListener('open', () => {
        spy.sse.opens += 1;
      });
      this.addEventListener('tv.test', () => {
        spy.sse.tvTest += 1;
      });
    }
  }
  window.EventSource = SpyEventSource as unknown as typeof EventSource;
  (window as unknown as { __pmSpy: Spied }).__pmSpy = spy;
}

export interface TvSpy {
  spoken: string[];
  sse: { opens: number; urls: string[]; tvTest: number };
}

export function readTvSpy(page: Page): Promise<TvSpy> {
  return page.evaluate(() => (window as unknown as { __pmSpy: TvSpy }).__pmSpy);
}

// ----- a customer order placed through the phone UI (C1 -> C3 -> C4 or C5) -----

export interface PhoneOrderInput {
  /** Item without option groups, added with its card's "Tambah" button (KD-01). */
  item: string;
  nickname?: string;
  payment: 'qris' | 'cash';
}

/**
 * Opens `menuPath` (`/q/{token}` or `/o/{slug}`), adds `item`, fills the nickname, picks the
 * payment and presses the pay CTA. Returns the public order token once `/pesanan/{token}` is open.
 */
export async function orderOnPhone(page: Page, menuPath: string, input: PhoneOrderInput): Promise<string> {
  await page.goto(menuPath);
  const card = page.locator('article.item-card', { hasText: input.item }).first();
  await card.getByRole('button', { name: `Tambah ${input.item}`, exact: true }).click();
  await page.getByRole('link', { name: /Lihat Keranjang/ }).or(page.getByRole('button', { name: /Lihat Keranjang/ })).first().click();
  if (input.nickname !== undefined) await page.getByLabel('Nama panggilan (opsional)').fill(input.nickname);
  await page.getByRole('radio', { name: input.payment === 'qris' ? /^QRIS/ : /^Tunai di kasir/ }).check();
  const cta = page.getByRole('button', { name: input.payment === 'qris' ? /^Buat QRIS · Rp/ : /^Dapatkan Kode Tagihan · Rp/ });
  await cta.click();
  await page.waitForURL(/\/pesanan\/[A-Za-z0-9_-]{22}$/);
  return /\/pesanan\/([A-Za-z0-9_-]{22})$/.exec(page.url())![1];
}

// ----- small DOM helpers -----

/** Text of every element matching `selector` inside `root`, trimmed. */
export async function texts(root: Locator): Promise<string[]> {
  return (await root.allInnerTexts()).map((t) => t.replace(/\s+/g, ' ').trim());
}

/** The tables of outlet A in the fixtures, by number. */
export function tableByNumber(fx: Fixtures, n: number) {
  const t = fx.tables_a.find((x) => x.number === n);
  if (!t) throw new Error(`no fixture table ${n}`);
  return t;
}
