/**
 * Local helpers of the release-a group (BUILD_SPEC 13.2 scenarios 1 to 3). Not a spec file:
 * the projects only run `*.spec.ts`. Shared helpers live in `tests/e2e/support/`; everything
 * here is specific to these scenarios:
 *
 * - spies installed with `context.addInitScript` before the first navigation:
 *   - Web Audio: every synchronous `schedule()` of `audio.js` starts all oscillators of one
 *     sound in one task, so oscillators started in the same task form one group, classified
 *     against the 04 5.2 table (S1 to S4) below;
 *   - speech (TV only): headless Chrome has no reliable speech output, so `speechSynthesis`
 *     is replaced by a recording fake with one id-ID voice; the announcer's sentences land in
 *     the log exactly as it hands them to the engine (text, lang, rate, voice);
 *   - SSE: every event a page subscribes to, with its arrival time and raw data;
 *   - `navigator.vibrate` patterns (11.6).
 * - 04 6.1 and 6.3 speech text, PNG size, QR decoding (Chrome `BarcodeDetector`), TV and
 *   phone state readers, a request log, copy captures for the rules tests.
 */
import * as fs from 'node:fs';
import { expect } from '@playwright/test';
import type { BrowserContext, Locator, Page, Request } from '@playwright/test';
import { evidencePath, snap } from '../../support';

export const GROUP = 'release-a';

// ----------------------------------------------------------------------------------------
// Spies
// ----------------------------------------------------------------------------------------

export interface SoundGroup {
  /** `Date.now()` in the page when the first oscillator of the sound started. */
  t: number;
  oscs: Array<{ type: string; f: number }>;
}
export interface SpeechEntry {
  t: number;
  text?: string;
  lang?: string;
  rate?: number;
  voice?: string;
  cancel?: boolean;
}
export interface SseEntry {
  t: number;
  type: string;
  id: string;
  data: string;
}
export interface SpyLog {
  sounds: SoundGroup[];
  speech: SpeechEntry[];
  sse: SseEntry[];
  vibrate: Array<{ t: number; pattern: unknown }>;
  speechError?: string;
}

function spyScript(fakeSpeech: boolean): string {
  return `(() => {
  if (window.__pmSpy) return;
  const spy = { sounds: [], speech: [], sse: [], vibrate: [] };
  window.__pmSpy = spy;
  const O = window.OscillatorNode && OscillatorNode.prototype;
  if (O && O.start) {
    const start = O.start;
    let group = null;
    O.start = function () {
      if (!group) {
        group = { t: Date.now(), oscs: [] };
        spy.sounds.push(group);
        Promise.resolve().then(() => { group = null; });
      }
      group.oscs.push({ type: this.type, f: Number(this.frequency.value) });
      return start.apply(this, arguments);
    };
  }
  if (window.Navigator && Navigator.prototype.vibrate) {
    const vibrate = Navigator.prototype.vibrate;
    Navigator.prototype.vibrate = function (pattern) {
      spy.vibrate.push({ t: Date.now(), pattern: Array.isArray(pattern) ? pattern.slice() : pattern });
      return vibrate.apply(this, arguments);
    };
  }
  const ES = window.EventSource;
  if (ES) {
    const add = ES.prototype.addEventListener;
    ES.prototype.addEventListener = function (type, fn, opts) {
      const wrapped = function (ev) {
        spy.sse.push({ t: Date.now(), type, id: ev.lastEventId || '', data: typeof ev.data === 'string' ? ev.data : '' });
        return typeof fn === 'function' ? fn.apply(this, arguments) : fn.handleEvent(ev);
      };
      return add.call(this, type, wrapped, opts);
    };
  }
  if (${fakeSpeech ? 'true' : 'false'}) {
    const voice = { name: 'Spy Indonesia', lang: 'id-ID', localService: true, default: true, voiceURI: 'spy-id-ID' };
    const listeners = {};
    const engine = {
      speaking: false, pending: false, paused: false, onvoiceschanged: null,
      getVoices() { return [voice]; },
      speak(u) {
        spy.speech.push({ t: Date.now(), text: String(u.text), lang: u.lang, rate: u.rate, voice: u.voice && u.voice.name });
        engine.speaking = true;
        setTimeout(() => { engine.speaking = false; if (typeof u.onend === 'function') u.onend({ type: 'end' }); }, 300);
      },
      cancel() { spy.speech.push({ t: Date.now(), cancel: true }); },
      pause() {}, resume() {},
      addEventListener(n, f) { (listeners[n] = listeners[n] || []).push(f); },
      removeEventListener(n, f) { listeners[n] = (listeners[n] || []).filter((g) => g !== f); },
    };
    class Utterance {
      constructor(text) { this.text = text; this.lang = ''; this.voice = null; this.rate = 1; this.pitch = 1; this.volume = 1; this.onend = null; this.onerror = null; }
    }
    try {
      Object.defineProperty(window, 'speechSynthesis', { configurable: true, get: () => engine });
      Object.defineProperty(window, 'SpeechSynthesisUtterance', { configurable: true, writable: true, value: Utterance });
    } catch (e) { spy.speechError = String(e); }
  }
})();`;
}

/** Installs the spies on every page of `context`; call before the first `goto`. */
export async function installSpies(context: BrowserContext, options: { fakeSpeech?: boolean } = {}): Promise<void> {
  await context.addInitScript(spyScript(options.fakeSpeech ?? false));
}

export async function readSpy(page: Page): Promise<SpyLog> {
  return page.evaluate(() => {
    const spy = (window as unknown as { __pmSpy?: SpyLog }).__pmSpy;
    if (!spy) throw new Error('spies are not installed on this page');
    return JSON.parse(JSON.stringify(spy)) as SpyLog;
  });
}

/** Clears the logs (after an unlock confirmation sound, before the step under test). */
export async function resetSpy(page: Page): Promise<void> {
  await page.evaluate(() => {
    const spy = (window as unknown as { __pmSpy?: SpyLog }).__pmSpy;
    if (!spy) throw new Error('spies are not installed on this page');
    spy.sounds.length = 0;
    spy.speech.length = 0;
    spy.sse.length = 0;
    spy.vibrate.length = 0;
  });
}

// ----------------------------------------------------------------------------------------
// 04 5.2 sound table (BUILD_SPEC 11.2: copied verbatim into audio.js)
// ----------------------------------------------------------------------------------------

const NOTE = { E5: 659.26, G5: 783.99, C6: 1046.5, D6: 1174.66, E6: 1318.51, G6: 1567.98 };
export type SoundId = 'S1' | 'S2' | 'S3' | 'S4';
/** Notes (onset order) and partial multipliers of each sound, from the 04 5.2 table. */
const SOUND_TABLE: Record<SoundId, { wave: string; notes: number[]; mults: number[] }> = {
  // S1 tv_new_order (also phone_paid): E5, partials 1 and 2
  S1: { wave: 'sine', notes: [NOTE.E5], mults: [1, 2] },
  // S2 tv_ready_call: G5, C6, E6, partials 1 to 3
  S2: { wave: 'sine', notes: [NOTE.G5, NOTE.C6, NOTE.E6], mults: [1, 2, 3] },
  // S3 kitchen_new_ticket: D6 twice, partial 1, triangle
  S3: { wave: 'triangle', notes: [NOTE.D6, NOTE.D6], mults: [1] },
  // S4 phone_ready: C6 E6 G6 C6 E6 G6, partials 1 and 2
  S4: { wave: 'sine', notes: [NOTE.C6, NOTE.E6, NOTE.G6, NOTE.C6, NOTE.E6, NOTE.G6], mults: [1, 2] },
};

function expectedOscs(id: SoundId): Array<{ type: string; f: number }> {
  const s = SOUND_TABLE[id];
  return s.notes.flatMap((f) => s.mults.map((m) => ({ type: s.wave, f: f * m })));
}

const byF = (a: { type: string; f: number }, b: { type: string; f: number }) =>
  a.f - b.f || a.type.localeCompare(b.type);

/** The 04 5.2 sound whose oscillators (type and frequency, 0.05 Hz tolerance) match exactly. */
export function classify(group: SoundGroup): SoundId | 'unknown' {
  const got = [...group.oscs].sort(byF);
  for (const id of Object.keys(SOUND_TABLE) as SoundId[]) {
    const want = expectedOscs(id).sort(byF);
    if (want.length === got.length && want.every((w, i) => w.type === got[i].type && Math.abs(w.f - got[i].f) < 0.05)) {
      return id;
    }
  }
  return 'unknown';
}

export function soundsOf(log: SpyLog, id: SoundId): SoundGroup[] {
  return log.sounds.filter((g) => classify(g) === id);
}

/** A readable summary for evidence files: `[{ t, sound, oscillators }]`. */
export function soundSummary(log: SpyLog): Array<{ t: number; sound: string; oscillators: number }> {
  return log.sounds.map((g) => ({ t: g.t, sound: classify(g), oscillators: g.oscs.length }));
}

// ----------------------------------------------------------------------------------------
// 04 6.1 templates and 6.2/6.3 number words (only what the scenarios need: 0 to 9999)
// ----------------------------------------------------------------------------------------

const UNITS = ['nol', 'satu', 'dua', 'tiga', 'empat', 'lima', 'enam', 'tujuh', 'delapan', 'sembilan'];

export function numberWordsId(n: number): string {
  if (!Number.isInteger(n) || n < 0 || n > 9999) throw new Error(`out of range: ${n}`);
  if (n < 10) return UNITS[n];
  if (n === 10) return 'sepuluh';
  if (n === 11) return 'sebelas';
  if (n < 20) return `${UNITS[n - 10]} belas`;
  const join = (head: string, rest: number) => (rest === 0 ? head : `${head} ${numberWordsId(rest)}`);
  if (n < 100) return join(`${UNITS[Math.floor(n / 10)]} puluh`, n % 10);
  if (n < 200) return join('seratus', n - 100);
  if (n < 1000) return join(`${UNITS[Math.floor(n / 100)]} ratus`, n % 100);
  if (n < 2000) return join('seribu', n - 1000);
  return join(`${UNITS[Math.floor(n / 1000)]} ribu`, n % 1000);
}

const LETTER: Record<string, string> = { A: 'A', Q: 'Ki' };

/** 04 6.1: `"{letter name} {number words}"`, e.g. A-023 gives "A dua puluh tiga". */
export function spokenCode(code: string): string {
  const m = /^([A-Z])-(\d{3,4})$/.exec(code);
  if (!m || !LETTER[m[1]]) throw new Error(`unexpected queue code ${code}`);
  return `${LETTER[m[1]]} ${numberWordsId(Number(m[2]))}`;
}

/** 04 6.1 first call: `Nomor antrean {spoken_code}, pesanan siap diambil.` */
export function primarySentence(code: string): string {
  return `Nomor antrean ${spokenCode(code)}, pesanan siap diambil.`;
}

// ----------------------------------------------------------------------------------------
// Files, images, QR
// ----------------------------------------------------------------------------------------

/** Width and height from a PNG's IHDR chunk. */
export function pngSize(buf: Buffer): { width: number; height: number } {
  const signature = '89504e470d0a1a0a';
  if (buf.length < 24 || buf.subarray(0, 8).toString('hex') !== signature) throw new Error('not a PNG');
  return { width: buf.readUInt32BE(16), height: buf.readUInt32BE(20) };
}

/** Decodes the QR codes of a rendered `<img>` with Chrome's `BarcodeDetector` (white margin added). */
export async function decodeQr(img: Locator): Promise<string[]> {
  return img.evaluate(async (el) => {
    const image = el as HTMLImageElement;
    await image.decode();
    const Detector = (window as unknown as { BarcodeDetector?: new (o: unknown) => { detect(s: unknown): Promise<Array<{ rawValue: string }>> } }).BarcodeDetector;
    if (!Detector) throw new Error('BarcodeDetector is not available in this browser');
    const canvas = document.createElement('canvas');
    canvas.width = 640;
    canvas.height = 640;
    const g = canvas.getContext('2d');
    if (!g) throw new Error('no 2d context');
    g.fillStyle = '#ffffff';
    g.fillRect(0, 0, 640, 640);
    g.drawImage(image, 40, 40, 560, 560);
    const found = await new Detector({ formats: ['qr_code'] }).detect(canvas);
    return found.map((f) => f.rawValue);
  });
}

/** The background colour behind an element: the first ancestor (or itself) that paints one. */
export async function backdropColor(el: Locator): Promise<string> {
  return el.evaluate((node) => {
    for (let n: Element | null = node; n; n = n.parentElement) {
      const c = getComputedStyle(n).backgroundColor;
      if (c && c !== 'transparent' && !/rgba\(.*,\s*0\)$/.test(c)) return c;
    }
    return 'none';
  });
}

/**
 * Full-page screenshot taken from the top: a full-page capture of a scrolled page draws the
 * sticky header at the scroll offset, in the middle of the content, which misleads a reader.
 * Evidence only; called after the assertions of a step.
 */
export async function snapFull(page: Page, name: string): Promise<string> {
  await page.evaluate(() => window.scrollTo(0, 0));
  return snap(page, GROUP, name, { fullPage: true });
}

/** Text of the first `<header>` of a server-rendered HTML document (first paint), tags stripped. */
export function firstHeaderText(html: string): string {
  const m = /<header\b[^>]*>([\s\S]*?)<\/header>/i.exec(html);
  if (!m) return '';
  return m[1].replace(/<[^>]+>/g, ' ').replace(/&nbsp;/g, ' ').replace(/\s+/g, ' ').trim();
}

// ----------------------------------------------------------------------------------------
// State readers
// ----------------------------------------------------------------------------------------

export interface TvState {
  prep: string[];
  ready: string[];
  /** `#tv-call[data-call]`: live, idle_empty, idle_after or stale (04 3.7). */
  call: string | null;
  /** Code inside the call card, `null` when the code element is hidden or empty. */
  callCode: string | null;
}

export async function tvState(page: Page): Promise<TvState> {
  return page.evaluate(() => {
    const items = (sel: string) =>
      [...document.querySelectorAll(`${sel} > li`)]
        .filter((li) => (li as HTMLElement).checkVisibility())
        .map((li) => (li.textContent || '').replace(/\s+/g, ' ').trim());
    const card = document.querySelector('#tv-call');
    const code = document.querySelector('#tv-call-code') as HTMLElement | null;
    const callCode = code && code.checkVisibility() ? (code.textContent || '').trim() || null : null;
    return { prep: items('#tv-prep-list'), ready: items('#tv-ready-list'), call: card?.getAttribute('data-call') ?? null, callCode };
  });
}

export interface PhoneState {
  /** Visible `h1` texts. */
  h1: string[];
  /** `#sr-alert` text. */
  alert: string;
  /** C6 progress steps as `label|state|time` (10.1 C6: Lunas, Disiapkan, Siap Diambil, Selesai with times). */
  steps: string[];
}

export async function phoneState(page: Page): Promise<PhoneState> {
  return page.evaluate(() => ({
    h1: [...document.querySelectorAll('h1')]
      .filter((h) => (h as HTMLElement).checkVisibility())
      .map((h) => (h.textContent || '').replace(/\s+/g, ' ').trim()),
    alert: (document.querySelector('#sr-alert')?.textContent || '').replace(/\s+/g, ' ').trim(),
    steps: [...document.querySelectorAll('[data-steps] > li')]
      .filter((li) => (li as HTMLElement).checkVisibility())
      .map((li) => {
        const label = (li.querySelector('.step-label')?.childNodes[0]?.textContent || '').trim();
        const state = li.classList.contains('is-done') ? 'done' : li.classList.contains('is-current') ? 'current' : 'upcoming';
        const time = (li.querySelector('.step-time')?.textContent || '').trim();
        return `${label}|${state}|${time}`;
      }),
  }));
}

/**
 * Samples `read` every `everyMs` until `untilWall` (Date.now() of the test runner, the same
 * clock as the pages and the test-mode server). Returns every sample with its time.
 */
export async function sampleUntil<T>(untilWall: number, read: () => Promise<T>, everyMs = 200): Promise<Array<{ t: number; value: T }>> {
  const out: Array<{ t: number; value: T }> = [];
  while (Date.now() < untilWall) {
    out.push({ t: Date.now(), value: await read() });
    const left = untilWall - Date.now();
    if (left <= 0) break;
    await new Promise((r) => setTimeout(r, Math.min(everyMs, left)));
  }
  return out;
}

/** Polls `find` until it returns a value (or throws after `timeoutMs`). */
export async function waitFor<T>(what: string, find: () => Promise<T | undefined>, timeoutMs = 10_000, everyMs = 100): Promise<T> {
  const end = Date.now() + timeoutMs;
  for (;;) {
    const v = await find();
    if (v !== undefined) return v;
    if (Date.now() > end) throw new Error(`timed out after ${timeoutMs} ms waiting for ${what}`);
    await new Promise((r) => setTimeout(r, everyMs));
  }
}

// ----------------------------------------------------------------------------------------
// Request log
// ----------------------------------------------------------------------------------------

export interface LoggedRequest {
  t: number;
  method: string;
  path: string;
  body: string | null;
}

/** Records the page's requests whose path matches `filter` (keeps recording until the page closes). */
export function recordRequests(page: Page, filter: RegExp): LoggedRequest[] {
  const list: LoggedRequest[] = [];
  page.on('request', (r: Request) => {
    const url = new URL(r.url());
    if (filter.test(url.pathname)) list.push({ t: Date.now(), method: r.method(), path: url.pathname, body: r.postData() });
  });
  return list;
}

// ----------------------------------------------------------------------------------------
// Copy captures (BUILD_SPEC 0.3 rules, branding, privacy, honesty C-06)
// ----------------------------------------------------------------------------------------

export type Surface = 'customer' | 'staff' | 'tv';

export interface CopyCapture {
  surface: Surface;
  state: string;
  url: string;
  /** `document.body.innerText`. */
  text: string;
  /** Visible text of CTA buttons (not toggles, tabs, switches or data rows), with their own label. */
  buttons: string[];
  /** Whether a QRIS code had already been shown for the order on screen (honesty rule C-06). */
  qrShown: boolean;
}

export async function captureCopy(page: Page, surface: Surface, state: string, qrShown = false): Promise<CopyCapture> {
  const { text, buttons } = await page.evaluate(() => {
    const visible = (el: Element) => (el as HTMLElement).checkVisibility();
    const buttons = [...document.querySelectorAll('button, a.btn, [role="button"]')]
      .filter(visible)
      .filter((b) => !b.hasAttribute('aria-pressed') && !b.hasAttribute('aria-expanded') && !['switch', 'tab', 'radio'].includes(b.getAttribute('role') || ''))
      .map((b) => ((b as HTMLElement).innerText || '').replace(/\s+/g, ' ').trim())
      .filter((t) => t.length > 0);
    return { text: document.body.innerText, buttons };
  });
  return { surface, state, url: new URL(page.url()).pathname, text, buttons, qrShown };
}

/** Appends a capture to `evidence/release-a/<file>` (a JSON array the rules test reads). */
export function appendCopy(file: string, capture: CopyCapture): void {
  const path = evidencePath(GROUP, file);
  const list: CopyCapture[] = fs.existsSync(path) ? JSON.parse(fs.readFileSync(path, 'utf8')) : [];
  list.push(capture);
  fs.writeFileSync(path, JSON.stringify(list, null, 1));
}

export function resetCopy(file: string): void {
  fs.writeFileSync(evidencePath(GROUP, file), '[]');
}

export function readCopy(file: string): CopyCapture[] {
  const path = evidencePath(GROUP, file);
  return fs.existsSync(path) ? JSON.parse(fs.readFileSync(path, 'utf8')) : [];
}

/** A rules test only grades evidence its own run wrote: the scenario files take about 1 min. */
const FRESH_MS = 15 * 60_000;

/**
 * Reads `evidence/release-a/<file>` and fails when it is missing or older than 15 min, so a
 * rules test run alone (`-g`) never passes on a previous run's captures.
 */
export function readFresh<T>(file: string): T {
  const path = evidencePath(GROUP, file);
  expect(fs.existsSync(path), `${file} was written by the scenario test of this run`).toBe(true);
  const age = Date.now() - fs.statSync(path).mtimeMs;
  expect(age, `${file} is from this run (age ${Math.round(age / 1000)} s)`).toBeLessThan(FRESH_MS);
  return JSON.parse(fs.readFileSync(path, 'utf8')) as T;
}

// ----------------------------------------------------------------------------------------
// Screen-spec details ("extras")
// ----------------------------------------------------------------------------------------

/**
 * One detail of a screen spec (10.1, 10.2, 10.3, 11) that the scenario passes through but that
 * the 13.2 item does not name. It is checked and recorded without stopping the scenario, so a
 * missing detail is reported as its own finding and never changes the 13.2 verdict; the rules
 * test of the same file fails on any extra that is not ok.
 */
export interface ExtraCheck {
  name: string;
  /** Spec reference, e.g. "10.1 C4 c4.qr_alt". */
  ref: string;
  ok: boolean;
  detail?: string;
}

export async function extra(list: ExtraCheck[], name: string, ref: string, check: () => Promise<unknown>): Promise<void> {
  try {
    await check();
    list.push({ name, ref, ok: true });
  } catch (e) {
    const message = (e as Error).message ?? String(e);
    list.push({ name, ref, ok: false, detail: message.split('\n').slice(0, 8).join('\n') });
  }
}

export function saveExtras(file: string, list: ExtraCheck[]): void {
  fs.writeFileSync(evidencePath(GROUP, file), JSON.stringify(list, null, 1));
}

/** Rules-test assertion: every recorded extra passed (the list names each failure). */
export function expectExtrasOk(list: ExtraCheck[]): void {
  const failed = list.filter((x) => !x.ok).map((x) => `${x.name} (${x.ref}): ${x.detail ?? ''}`);
  expect(failed, failed.join('\n\n')).toEqual([]);
}

const FUNCTION_WORDS = new Set(['di', 'ke', 'dari', 'dan', 'dengan', 'atau', 'untuk', 'yang']);
const BANNED_CTA = [/^ok$/i, /^submit$/i, /^proses$/i, /^lanjut saja$/i, /^mulai sekarang$/i, /^klik di sini$/i];
/** Staff (03 0.3) and TV (04) copy has no second-person pronoun. */
const PRONOUN = /\b(kamu|anda|kau|engkau|kalian)\b|\b(nomor|pesanan|uang|saldo|hp|meja|kode|struk|giliran)mu\b/i;

/**
 * BUILD_SPEC 0.3 Title Case check of one CTA label: the part before " · " (a price suffix),
 * without parentheses; labels with digits left are data rows, not CTAs.
 */
export function titleCaseProblem(label: string): string | null {
  const core = label.split(' · ')[0].replace(/\([^)]*\)/g, '').trim();
  if (!core || /\d/.test(core)) return null;
  const words = core.split(/\s+/);
  for (let i = 0; i < words.length; i += 1) {
    const w = words[i].replace(/^[^\p{L}]+|[^\p{L}]+$/gu, '');
    if (!w) continue;
    const lower = w.toLowerCase();
    if (i > 0 && FUNCTION_WORDS.has(lower)) {
      if (w !== lower) return `function word "${w}" capitalized`;
      continue;
    }
    if (w[0] !== w[0].toUpperCase()) return `word "${w}" not capitalized`;
  }
  return null;
}

export interface RuleOptions {
  /** Texts that must never appear on the TV (nickname canary, item names, money). */
  tvForbidden?: Array<string | RegExp>;
}

/** Every BUILD_SPEC 0.3 / branding / privacy / honesty problem found in the captures. */
export function copyViolations(captures: CopyCapture[], options: RuleOptions = {}): string[] {
  const out: string[] = [];
  for (const c of captures) {
    const where = `${c.surface}:${c.state}`;
    if (/[–—]/.test(c.text)) out.push(`${where}: U+2013 or U+2014 in the text`);
    if (/kode bayar/i.test(c.text)) out.push(`${where}: "kode bayar" instead of "kode tagihan" (D-53)`);
    if (/gacoan/i.test(c.text)) out.push(`${where}: third-party brand name in the text`);
    if (c.qrShown && /(tidak|belum) ada saldo (yang )?terpotong/i.test(c.text)) {
      out.push(`${where}: honesty rule C-06, a "no balance deducted" claim after the QR was shown`);
    }
    if (c.surface !== 'customer') {
      const m = PRONOUN.exec(c.text);
      if (m) out.push(`${where}: second-person pronoun "${m[0]}" on a ${c.surface} surface`);
    }
    if (c.surface === 'tv') {
      for (const f of options.tvForbidden ?? []) {
        if (typeof f === 'string' ? c.text.includes(f) : f.test(c.text)) out.push(`${where}: TV shows ${String(f)} (04 8, D6)`);
      }
    }
    for (const b of c.buttons) {
      if (BANNED_CTA.some((r) => r.test(b))) out.push(`${where}: banned CTA label "${b}"`);
      const p = titleCaseProblem(b);
      if (p) out.push(`${where}: button "${b}" is not Title Case (${p})`);
    }
  }
  return [...new Set(out)];
}

/** `expect` with the list printed, so a failure names every violation. */
export function expectNoViolations(violations: string[]): void {
  expect(violations, violations.join('\n')).toEqual([]);
}
