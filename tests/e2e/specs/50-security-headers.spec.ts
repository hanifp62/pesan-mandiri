/**
 * BUILD_SPEC 13.4 security, WP-QA: the 8.G header scan on one URL per surface and one
 * /uploads/<name>, the 8.F cookie attributes (development names on the test server, __Host-
 * names and Secure on production starts), /_test/* 404 on a production-mode start (port 7527,
 * https POS_PUBLIC_BASE_URL sent as the Host header, POS_COOKIE_SECURE=true, a 32-byte pepper,
 * POS_DATA_LOCATION, empty database) and the 2.12 never-logged grep of this run's server log.
 * Every expectation below is the spec text, not the product's current output.
 * Evidence: tests/e2e/evidence/security/.
 */
import { spawnSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { expect, test, type BrowserContext } from '@playwright/test';
import {
  copyEvidence,
  fixtureStaff,
  loginStaff,
  openDevice,
  pmBin,
  saveJson,
  snap,
  startServer,
  tableToken,
  usePmServer,
  type PmServer,
} from '../support';
import { header, policySet, rawRequest, securityHeaders, setCookies, type RawResponse } from './security/http';

const GROUP = 'security';
const PROD_PORT = 7527;
const PROD_HOST = 'pos.example.test';
const PROD_ORIGIN = `https://${PROD_HOST}`;

// 8.G, verbatim
const CSP_HTML =
  "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' blob:; font-src 'self'; connect-src 'self'; media-src 'self'; manifest-src 'self'; worker-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; require-trusted-types-for 'script'; trusted-types pm-sw";
const CSP_UPLOADS = "default-src 'none'; sandbox";
const PP_BASE = 'camera=(), microphone=(), geolocation=(), payment=(), usb=()';
const PP_KASIR = 'camera=(self), microphone=(), geolocation=(), payment=(), usb=()';
const PP_TV = `${PP_BASE}, fullscreen=(self), screen-wake-lock=(self)`;
// 8.F: the only cookies that may exist (development names; production adds the __Host- prefix)
const ALLOWED_COOKIES = ['pm_sid', 'pm_kd', 'pm_pre', 'pm_dev', 'pm_theme_kasir', 'pm_theme_antrean', 'pm_theme_admin'];

type Kind = 'html' | 'json' | 'sse' | 'upload' | 'other';
interface Target {
  id: string;
  path: string;
  kind: Kind;
  /** Permissions-Policy expected on this page (HTML only). */
  pp?: string;
  robots?: boolean;
  private?: boolean;
  staff?: boolean;
  /** 5.1 exceptions to no-store: the exact Cache-Control (several allowed values when 5.1 and 5.3 disagree). */
  cache?: string[];
}

/** Every 8.G rule that applies to one response; returns readable violations. */
function check8G(t: Target, res: RawResponse, secure: { cookieSecure: boolean; hsts: number }): string[] {
  const v: string[] = [];
  const at = `${t.id} ${t.path} (${res.status})`;
  const want = (name: string, expected: string) => {
    const got = header(res, name);
    if (got !== expected) v.push(`${at}: ${name} is ${JSON.stringify(got)}, 8.G wants ${JSON.stringify(expected)}`);
  };
  want('x-content-type-options', 'nosniff');
  want('referrer-policy', 'same-origin');
  if (header(res, 'x-powered-by')) v.push(`${at}: X-Powered-By present`);
  const server = header(res, 'server');
  if (/\d/.test(server)) v.push(`${at}: Server header carries a version: ${server}`);
  for (const k of Object.keys(res.headers)) if (k.startsWith('access-control-')) v.push(`${at}: ${k} present`);
  const hsts = header(res, 'strict-transport-security');
  if (secure.cookieSecure && secure.hsts > 0) {
    if (hsts !== `max-age=${secure.hsts}`) v.push(`${at}: Strict-Transport-Security is ${JSON.stringify(hsts)}, want max-age=${secure.hsts}`);
  } else if (hsts) v.push(`${at}: Strict-Transport-Security sent although not secure or max-age 0: ${hsts}`);
  if (t.kind === 'html') {
    want('content-security-policy', secure.cookieSecure ? `${CSP_HTML}; upgrade-insecure-requests` : CSP_HTML);
    want('x-frame-options', 'DENY');
    want('cross-origin-opener-policy', 'same-origin');
    if (t.pp) {
      const got = policySet(header(res, 'permissions-policy'));
      const exp = policySet(t.pp);
      if (JSON.stringify(got) !== JSON.stringify(exp)) v.push(`${at}: Permissions-Policy ${JSON.stringify(got)} != ${JSON.stringify(exp)}`);
    }
    if (/data:/.test(header(res, 'content-security-policy').split('img-src')[1]?.split(';')[0] ?? '')) v.push(`${at}: img-src allows data:`);
  }
  if (t.kind === 'json' || t.kind === 'sse' || t.kind === 'upload') want('cross-origin-resource-policy', 'same-origin');
  if (t.kind === 'upload') {
    want('content-security-policy', CSP_UPLOADS);
    want('content-type', 'image/jpeg');
    want('cache-control', 'public, max-age=31536000, immutable');
  }
  if (t.robots) want('x-robots-tag', 'noindex, nofollow');
  if (t.cache) {
    if (!t.cache.includes(header(res, 'cache-control'))) v.push(`${at}: Cache-Control ${JSON.stringify(header(res, 'cache-control'))}, 5.1 wants ${t.cache.join(' or ')}`);
  } else if (t.private && !/\bno-store\b/.test(header(res, 'cache-control'))) v.push(`${at}: Cache-Control ${JSON.stringify(header(res, 'cache-control'))} lacks no-store on a private path`);
  return v;
}

function cookieHeader(cookies: { name: string; value: string }[]): string {
  return cookies.map((c) => `${c.name}=${c.value}`).join('; ');
}

/** 8.F attribute rules for one Set-Cookie line. */
function check8F(c: ReturnType<typeof setCookies>[number], secure: boolean): string[] {
  const v: string[] = [];
  const base = c.name.replace(/^__Host-/, '');
  const at = `Set-Cookie ${c.name}`;
  if (!ALLOWED_COOKIES.includes(base)) v.push(`${at}: not one of the 8.F cookies`);
  const prefixed = ['pm_sid', 'pm_kd', 'pm_pre'].includes(base);
  if (prefixed && secure !== c.name.startsWith('__Host-')) v.push(`${at}: __Host- prefix must be used exactly when POS_COOKIE_SECURE=true`);
  if (c.attrs.path !== '/') v.push(`${at}: Path is ${JSON.stringify(c.attrs.path)}, want /`);
  if ('domain' in c.attrs) v.push(`${at}: Domain attribute present`);
  if (secure !== 'secure' in c.attrs) v.push(`${at}: Secure ${'secure' in c.attrs ? 'present' : 'absent'} with POS_COOKIE_SECURE=${secure}`);
  const strict = ['pm_sid', 'pm_kd', 'pm_pre'].includes(base);
  const wantSameSite = strict ? 'Strict' : 'Lax';
  if ((c.attrs.samesite ?? '').toLowerCase() !== wantSameSite.toLowerCase()) v.push(`${at}: SameSite ${JSON.stringify(c.attrs.samesite)}, want ${wantSameSite}`);
  const httpOnly = 'httponly' in c.attrs;
  if (base.startsWith('pm_theme_') ? httpOnly : !httpOnly) v.push(`${at}: HttpOnly ${httpOnly ? 'present' : 'absent'}`);
  const expired = c.attrs['max-age'] === '0';
  const life: Record<string, number> = { pm_sid: 43_200, pm_kd: 15_552_000, pm_pre: 1_800, pm_dev: 2_592_000 };
  if (!expired && life[base] !== undefined && Number(c.attrs['max-age']) !== life[base]) v.push(`${at}: Max-Age ${c.attrs['max-age']}, 8.F lifetime is ${life[base]} s`);
  const bits: Record<string, number> = { pm_sid: 43, pm_kd: 43, pm_pre: 43, pm_dev: 22 }; // base64url of 256 / 128 bits
  if (!expired && bits[base] !== undefined && !new RegExp(`^[A-Za-z0-9_-]{${bits[base]}}$`).test(c.value)) v.push(`${at}: value is not ${bits[base]} base64url chars`);
  return v;
}

const pm = usePmServer();
test.describe.configure({ mode: 'serial' });

let orderToken = '';
let billCode = '';

test('13.4-headers: 8.G header scan on one URL per surface and one /uploads name (test server)', async ({ browser }) => {
  const { server, api, fixtures } = pm;
  const ctx = await browser.newContext();
  const owner = await loginStaff(ctx, server, fixtureStaff(fixtures, 'OWNERA'));
  const ownerCookie = cookieHeader(await ctx.cookies());

  // a cash order gives the token pages and a bill code for the log grep
  const created = await api.placeOrder({ tableToken: tableToken(fixtures, 5), payment: 'cash', lines: [{ item: 'Es Teh Manis' }] });
  orderToken = created.public_token;
  billCode = created.order.bill?.code ?? '';
  expect(billCode).toMatch(/^[A-Z2-9]{6}$/);

  // one /uploads/<name>: a JPEG made by the browser, uploaded by the owner (5.9)
  const page = await ctx.newPage();
  await page.goto(`${server.url}/privasi`);
  const jpeg = await page.screenshot({ type: 'jpeg', quality: 70 });
  const up = await ctx.request.post(`${server.url}/api/admin/menu-items/${fixtures.item_a3}/photo`, {
    headers: { Origin: server.origin, 'X-CSRF-Token': owner.csrfToken },
    multipart: { photo: { name: 'menu.jpg', mimeType: 'image/jpeg', buffer: jpeg } },
  });
  expect(up.status(), await up.text()).toBe(200);
  const photo = (await up.json()) as { photo_url: string; thumb_url: string };
  expect(photo.photo_url).toMatch(/^\/uploads\/[0-9a-f-]{36}\.jpg$/);
  const asset = /href="(\/assets\/[^"]+\.css)"/.exec(await page.content())?.[1] ?? '/assets/missing.css';

  const targets: Target[] = [
    { id: 'customer-menu (token page)', path: `/q/${tableToken(fixtures, 5)}`, kind: 'html', pp: PP_BASE, robots: true, private: true },
    { id: 'customer-order (token page)', path: `/pesanan/${orderToken}`, kind: 'html', pp: PP_BASE, robots: true, private: true },
    // 5.1 lists the privacy page under no-store, 5.3 gives /privasi no-cache: either passes, the value is recorded
    { id: 'customer-privacy', path: '/privasi', kind: 'html', pp: PP_BASE, cache: ['no-store', 'no-cache'] },
    { id: 'staff-login', path: '/staff/login', kind: 'html', pp: PP_BASE, robots: true, private: true },
    { id: 'staff-kasir', path: '/staff/kasir', kind: 'html', pp: PP_KASIR, robots: true, private: true, staff: true },
    { id: 'staff-antrean', path: '/staff/antrean', kind: 'html', pp: PP_BASE, robots: true, private: true, staff: true },
    { id: 'admin-menu', path: '/staff/menu', kind: 'html', pp: PP_BASE, robots: true, private: true, staff: true },
    { id: 'tv', path: '/tv/demo', kind: 'html', pp: PP_TV, robots: true, private: true },
    { id: 'json-public-menu', path: '/api/outlets/demo/menu', kind: 'json', private: true, cache: ['no-cache'] },
    { id: 'theme-css', path: '/api/outlets/demo/theme.css', kind: 'other', cache: ['no-cache'] },
    { id: 'json-order', path: `/api/orders/${orderToken}`, kind: 'json', private: true },
    { id: 'json-staff', path: '/api/staff/me', kind: 'json', private: true, staff: true },
    { id: 'sse-tv', path: '/api/tv/demo/events', kind: 'sse', private: true },
    { id: 'sse-order', path: `/api/orders/${orderToken}/events`, kind: 'sse', private: true },
    { id: 'upload-photo', path: photo.photo_url, kind: 'upload' },
    { id: 'upload-thumb', path: photo.thumb_url, kind: 'upload' },
    { id: 'service-worker', path: '/sw.js', kind: 'other', cache: ['no-cache'] },
    { id: 'manifest', path: '/manifest.webmanifest', kind: 'other', cache: ['no-cache'] },
    { id: 'robots', path: '/robots.txt', kind: 'other' },
    { id: 'asset-css', path: asset, kind: 'other', cache: ['public, max-age=31536000, immutable'] },
    { id: 'healthz', path: '/healthz', kind: 'other', private: true },
    { id: 'not-found', path: '/zz-qa-no-such-page', kind: 'other' },
  ];
  const records: Record<string, unknown>[] = [];
  const violations: string[] = [];
  for (const t of targets) {
    const res = await rawRequest(server.bindUrl, t.path, {
      headers: t.staff ? { Cookie: ownerCookie } : {},
      headersOnly: t.kind === 'sse',
    });
    if (res.status !== (t.id === 'not-found' ? 404 : 200)) violations.push(`${t.id} ${t.path}: status ${res.status}`);
    if (t.kind === 'sse' && !header(res, 'content-type').startsWith('text/event-stream')) violations.push(`${t.id}: content-type ${header(res, 'content-type')}`);
    if (t.id === 'theme-css' && !header(res, 'etag')) violations.push('theme.css has no ETag (5.1)');
    if (t.id === 'robots' && res.text !== 'User-agent: *\nDisallow: /\n') violations.push(`robots.txt body is ${JSON.stringify(res.text)} (5.7)`);
    violations.push(...check8G(t, res, { cookieSecure: false, hsts: 0 }));
    records.push({ ...t, path: t.path.replace(orderToken, '{order token}').replace(tableToken(fixtures, 5), '{meja 5 token}'), status: res.status, headers: securityHeaders(res) });
  }
  // 06 SEC-57: the upload directory never serves another name or the database
  for (const p of ['/uploads/..%2fdb%2fpos.db', `${photo.photo_url}.php`, photo.photo_url.replace('.jpg', '.JPG'), '/uploads/x.jpg']) {
    const res = await rawRequest(server.bindUrl, p);
    records.push({ id: 'upload-probe', path: p, status: res.status });
    if (res.status !== 404) violations.push(`upload probe ${p}: ${res.status}, want 404`);
  }
  await saveJson(GROUP, 'headers-test-server', { server: 'POS_ENV=test POS_DEMO=true POS_TEST_FIXTURES=true', records, violations });
  expect(violations, violations.join('\n')).toEqual([]);
});

test('13.4-cookies-test: 8.F cookie attributes and Web Storage with development names (test server)', async ({ browser }) => {
  const { server, fixtures } = pm;
  const violations: string[] = [];
  const seen: Record<string, string[]> = {};
  const note = (lines: ReturnType<typeof setCookies>) => {
    for (const c of lines) {
      (seen[c.name] ??= []).push(c.raw.replace(/^([^=;]+)=([^;]{4})[^;]*/, '$1=$2...'));
      violations.push(...check8F(c, false));
    }
  };
  // pm_dev on the first customer page view, pm_pre on the login page (raw Set-Cookie lines)
  note(setCookies(await rawRequest(server.bindUrl, `/q/${tableToken(fixtures, 3)}`)));
  note(setCookies(await rawRequest(server.bindUrl, '/staff/login')));

  // a real login through the page (outlet select, code, PIN): pm_sid, pm_kd, then pm_last_code
  const ctx: BrowserContext = await browser.newContext();
  const page = await ctx.newPage();
  const kasir = fixtureStaff(fixtures, 'KASIRA');
  await page.goto(`${server.url}/staff/login`);
  await page.locator('#lg-outlet').selectOption('demo');
  await page.locator('#lg-code').fill(kasir.staff_code);
  await page.locator('#lg-pin').fill(kasir.pin);
  const loginRes = page.waitForResponse((r) => /\/staff\/login$/.test(new URL(r.url()).pathname) && r.request().method() === 'POST');
  await page.locator('#lg-pin').press('Enter');
  const res = await loginRes;
  const lines = (await res.headersArray()).filter((h) => h.name.toLowerCase() === 'set-cookie').map((h) => h.value);
  note(setCookies({ status: res.status(), headers: { 'set-cookie': lines }, body: Buffer.alloc(0), text: '' }));
  await page.waitForURL(/\/staff\/kasir/);

  // theme cookie written by staff-shell.js (the switch's change handler)
  await page.evaluate(() => {
    const t = document.querySelector('[data-theme-toggle]') as HTMLInputElement | null;
    if (!t) throw new Error('no [data-theme-toggle] on /staff/kasir');
    t.checked = !t.checked;
    t.dispatchEvent(new Event('change', { bubbles: true }));
  });
  const jar = await ctx.cookies();
  const theme = jar.find((c) => c.name === 'pm_theme_kasir');
  if (!theme) violations.push('pm_theme_kasir not written by the theme switch');
  else {
    if (theme.httpOnly || theme.sameSite !== 'Lax' || theme.path !== '/' || theme.secure) violations.push(`pm_theme_kasir attributes ${JSON.stringify(theme)}`);
    const days = (theme.expires * 1000 - Date.now()) / 86_400_000;
    if (days < 364 || days > 366) violations.push(`pm_theme_kasir lifetime ${days.toFixed(1)} days, want 1 year`);
    if (!['light', 'dark'].includes(theme.value)) violations.push(`pm_theme_kasir value ${theme.value}`);
  }
  for (const c of jar) if (!ALLOWED_COOKIES.includes(c.name)) violations.push(`cookie ${c.name} is not an 8.F cookie`);

  // Web Storage on the staff page: only the 8.F keys, and no PIN, token, session or csrf value
  const secrets = [kasir.pin, ...jar.filter((c) => ['pm_sid', 'pm_kd', 'pm_pre'].includes(c.name)).map((c) => c.value)];
  const storage = await page.evaluate(() => ({
    local: Object.fromEntries(Object.keys(localStorage).map((k) => [k, localStorage.getItem(k) ?? ''])),
    session: Object.fromEntries(Object.keys(sessionStorage).map((k) => [k, sessionStorage.getItem(k) ?? ''])),
    csrf: document.querySelector('meta[name="csrf-token"]')?.getAttribute('content') ?? '',
  }));
  secrets.push(storage.csrf);
  for (const k of Object.keys(storage.local)) if (!['pm_last_code', 'pm_staff_prefs', 'pm_void_dismissed'].includes(k)) violations.push(`localStorage key ${k} is not in 8.F`);
  for (const k of Object.keys(storage.session)) if (!/^pm_intent_/.test(k)) violations.push(`sessionStorage key ${k} is not in 8.F`);
  if (storage.local.pm_last_code !== JSON.stringify(kasir.staff_code) && storage.local.pm_last_code !== kasir.staff_code) violations.push(`pm_last_code is ${JSON.stringify(storage.local.pm_last_code)}`);
  for (const [k, val] of Object.entries({ ...storage.local, ...storage.session })) for (const s of secrets) if (s && val.includes(s)) violations.push(`Web Storage ${k} holds a secret (${s.slice(0, 3)}...)`);
  await snap(page, GROUP, 'cookies-kasir-after-ui-login');

  // the TV is its own device (a fresh context: localStorage is per origin, so the staff
  // login's pm_last_code would otherwise show up here): sessionStorage only, no token
  const tvCtx = await browser.newContext();
  const tv = await tvCtx.newPage();
  await tv.goto(`${server.url}/tv/demo`);
  const tvStore = await tv.evaluate(() => ({ local: Object.keys(localStorage), session: Object.fromEntries(Object.keys(sessionStorage).map((k) => [k, sessionStorage.getItem(k) ?? ''])) }));
  if (tvStore.local.length) violations.push(`TV localStorage keys ${tvStore.local.join(',')}`);
  for (const [k, val] of Object.entries(tvStore.session)) if (val.includes(orderToken) || /[A-Za-z0-9_-]{22}/.test(val)) violations.push(`TV sessionStorage ${k} holds a token-like value`);
  await saveJson(GROUP, 'cookies-test-server', { set_cookie_lines: seen, theme, storage_keys: { local: Object.keys(storage.local), session: Object.keys(storage.session), tv: tvStore }, violations });
  await ctx.close();
  await tvCtx.close();
  expect(violations, violations.join('\n')).toEqual([]);
});

/** The production configuration the task names (empty database, simulator, port 7527). */
function prodEnv(extra: Record<string, string | undefined> = {}): Record<string, string | undefined> {
  return {
    POS_ENV: 'production',
    POS_DEMO: 'false',
    POS_TEST_FIXTURES: undefined,
    POS_PUBLIC_BASE_URL: PROD_ORIGIN,
    POS_COOKIE_SECURE: 'true',
    POS_PIN_PEPPER: PEPPER,
    POS_DATA_LOCATION: 'Indonesia (Jakarta)',
    ...extra,
  };
}
const PEPPER = crypto.randomBytes(32).toString('base64');
let prodRunDir = '';

test('13.4-prod-test-hooks: every /_test/* path answers 404 on a production-mode start (port 7527)', async () => {
  let prod: PmServer | undefined;
  try {
    prod = await startServer({ port: PROD_PORT, env: prodEnv() });
    prodRunDir = prod.runDir;
    const H = { Host: PROD_HOST };
    const U = { ...H, Origin: PROD_ORIGIN, 'Content-Type': 'application/json' };
    const getBase = await rawRequest(prod.bindUrl, '/zz-qa-no-such-route', { headers: H });
    const postBase = await rawRequest(prod.bindUrl, '/zz-qa-no-such-route', { method: 'POST', headers: U, body: '{}' });
    const probes: [string, string, string?][] = [
      ['GET', '/_test/fixtures'],
      ['POST', '/_test/advance-clock', '{"minutes":1}'],
      ['POST', '/_test/advance-clock', '{"ms":1000}'],
      ['POST', '/_test/run-jobs', '{}'],
      ['POST', '/_test/run-jobs', '{"job":"purge_pii"}'],
      ['POST', '/_test/reset-limits', ''],
      ['GET', '/_test/advance-clock'],
      ['GET', '/_test/run-jobs'],
      ['GET', '/_test/reset-limits'],
      ['POST', '/_test/fixtures', '{}'],
      ['GET', '/_test/'],
      ['GET', '/_test/zz'],
      ['GET', '/_ui'],
      ['GET', '/_ui/pelanggan'],
      ['POST', '/api/demo/orders/AAAAAAAAAAAAAAAAAAAAAA/settle', '{}'],
    ];
    const rows: Record<string, unknown>[] = [];
    const violations: string[] = [];
    for (const [method, p, body] of probes) {
      const res = await rawRequest(prod.bindUrl, p, { method, headers: method === 'GET' ? H : U, body });
      const base = p.startsWith('/api/') ? undefined : method === 'GET' ? getBase : postBase;
      rows.push({ method, path: p, status: res.status, content_type: header(res, 'content-type'), bytes: res.body.length, same_body_as_unknown_route: base ? res.text === base.text : null });
      if (res.status !== 404) violations.push(`${method} ${p}: ${res.status}, 5.7 wants 404 outside POS_ENV=test`);
      if (base && res.text !== base.text) violations.push(`${method} ${p}: 404 body differs from an unknown route's 404`);
      if (p.startsWith('/api/demo') && !/"NOT_FOUND"/.test(res.text)) violations.push(`${p}: body ${res.text.slice(0, 80)} lacks NOT_FOUND (06 SEC-25)`);
    }
    // controls: the Host allowlist and the CSRF guard run before routing in production
    const local = await rawRequest(prod.bindUrl, '/_test/fixtures', { headers: { Host: `127.0.0.1:${PROD_PORT}` } });
    const foreign = await rawRequest(prod.bindUrl, '/_test/run-jobs', { method: 'POST', headers: { ...H, Origin: 'https://evil.example', 'Content-Type': 'application/json' }, body: '{}' });
    const health = await rawRequest(prod.bindUrl, '/healthz', { headers: { Host: 'evil.example' } });
    rows.push({ control: 'Host 127.0.0.1 in production', status: local.status, code: /"code":"([A-Z_]+)"/.exec(local.text)?.[1] });
    rows.push({ control: 'foreign Origin on POST /_test/run-jobs', status: foreign.status, code: /"code":"([A-Z_]+)"/.exec(foreign.text)?.[1] });
    rows.push({ control: '/healthz with a foreign Host (exempt)', status: health.status });
    if (local.status !== 421 || !/HOST_NOT_ALLOWED/.test(local.text)) violations.push(`Host 127.0.0.1 in production: ${local.status}, 2.10 step 5 wants 421 HOST_NOT_ALLOWED`);
    if (foreign.status !== 403) violations.push(`foreign Origin: ${foreign.status}, want 403 CSRF_REJECTED`);
    if (health.status !== 200) violations.push(`/healthz exempt from Host: ${health.status}`);

    // production headers: CSP with upgrade-insecure-requests, no HSTS while POS_HSTS_MAX_AGE is 0
    const pages: Target[] = [
      { id: 'prod-landing', path: '/', kind: 'html', pp: PP_BASE },
      { id: 'prod-login', path: '/staff/login', kind: 'html', pp: PP_BASE, robots: true, private: true },
      { id: 'prod-privacy', path: '/privasi', kind: 'html', pp: PP_BASE },
      { id: 'prod-json-404', path: '/api/outlets/zz/menu', kind: 'json', private: true },
      { id: 'prod-healthz', path: '/healthz', kind: 'other', private: true },
    ];
    const headerRows: Record<string, unknown>[] = [];
    const cookieLines: string[] = [];
    for (const t of pages) {
      const res = await rawRequest(prod.bindUrl, t.path, { headers: H });
      headerRows.push({ id: t.id, path: t.path, status: res.status, headers: securityHeaders(res) });
      violations.push(...check8G(t, res, { cookieSecure: true, hsts: 0 }));
      for (const c of setCookies(res)) {
        cookieLines.push(c.raw.replace(/^([^=;]+)=([^;]{4})[^;]*/, '$1=$2...'));
        violations.push(...check8F(c, true));
      }
    }
    if (!cookieLines.some((l) => l.startsWith('__Host-pm_pre='))) violations.push('the production login page set no __Host-pm_pre');
    const warned = prod.readLog().some((l) => /Database kosong/.test(String(l.message ?? l.raw ?? '')));
    rows.push({ log_empty_database_warning: warned });
    if (!warned) violations.push('2.11: no "Database kosong" warning on an empty production database');
    await saveJson(GROUP, 'prod-test-hooks', {
      config: { POS_ENV: 'production', POS_PUBLIC_BASE_URL: PROD_ORIGIN, Host: PROD_HOST, POS_COOKIE_SECURE: 'true', POS_PIN_PEPPER: '32 random bytes, base64', POS_DATA_LOCATION: 'Indonesia (Jakarta)', database: 'empty', port: PROD_PORT },
      probes: rows,
      headers: headerRows,
      set_cookie_lines: cookieLines,
      violations,
    });
    expect(violations, violations.join('\n')).toEqual([]);
  } finally {
    if (prod) {
      await copyEvidence(GROUP, prod.logPath, 'prod-empty-server.log');
      await prod.stop();
    }
  }
});

test('13.4-prod-cookies: __Host- names, Secure and HSTS after pesan-mandiri init (port 7527)', async () => {
  expect(prodRunDir, 'needs the production data directory of the previous test').not.toBe('');
  const env = prodEnv({ POS_HSTS_MAX_AGE: '300' });
  // pesan-mandiri init on the same empty database (2.11), with the same pepper
  const dbPath = path.join(prodRunDir, 'db', 'pos.db');
  const cliEnv: Record<string, string> = { PATH: process.env.PATH ?? '', HOME: process.env.HOME ?? '' };
  for (const [k, v] of Object.entries(env)) if (v !== undefined) cliEnv[k] = v;
  cliEnv.POS_DATABASE_URL = `sqlite://${dbPath}`;
  cliEnv.POS_UPLOAD_DIR = path.join(prodRunDir, 'uploads');
  const init = spawnSync(pmBin(), ['init', '--outlet-name', 'Kantin Uji Produksi', '--outlet-slug', 'uji-produksi', '--generate-pin'], { env: cliEnv, encoding: 'utf8', input: '' });
  const pin = /\b(\d{6})\b/.exec(init.stdout)?.[1];
  fs.writeFileSync(path.join(prodRunDir, 'init-exit.txt'), `exit ${init.status}\n`);
  expect(init.status, `init failed: ${init.stderr}`).toBe(0);
  expect(pin, 'init --generate-pin printed no 6-digit PIN').toBeTruthy();

  let prod: PmServer | undefined;
  try {
    prod = await startServer({ port: PROD_PORT, runDir: prodRunDir, env });
    const H = { Host: PROD_HOST };
    const violations: string[] = [];
    const lines: string[] = [];
    const login = await rawRequest(prod.bindUrl, '/api/staff/login', {
      method: 'POST',
      headers: { ...H, Origin: PROD_ORIGIN, 'Content-Type': 'application/json' },
      body: JSON.stringify({ staff_code: 'PEMILIK', pin, outlet_slug: 'uji-produksi' }),
    });
    expect(login.status, login.text.slice(0, 300)).toBe(200);
    const counter = await rawRequest(prod.bindUrl, '/o/uji-produksi', { headers: H });
    const loginPage = await rawRequest(prod.bindUrl, '/staff/login', { headers: H });
    for (const res of [login, counter, loginPage]) {
      for (const c of setCookies(res)) {
        lines.push(c.raw.replace(/^([^=;]+)=([^;]{4})[^;]*/, '$1=$2...'));
        violations.push(...check8F(c, true));
      }
    }
    for (const name of ['__Host-pm_sid', '__Host-pm_kd', '__Host-pm_pre', 'pm_dev']) if (!lines.some((l) => l.startsWith(`${name}=`))) violations.push(`no ${name} Set-Cookie seen`);
    // HSTS on every response once POS_HSTS_MAX_AGE > 0 and secure (8.G)
    const sample: Target[] = [
      { id: 'prod-login', path: '/staff/login', kind: 'html', pp: PP_BASE, robots: true, private: true },
      { id: 'prod-counter-menu', path: '/o/uji-produksi', kind: 'html', pp: PP_BASE },
      { id: 'prod-json', path: '/api/outlets/uji-produksi/menu', kind: 'json', private: true, cache: ['no-cache'] },
      { id: 'prod-healthz', path: '/healthz', kind: 'other', private: true },
      { id: 'prod-404', path: '/zz-qa-no-such-route', kind: 'other' },
    ];
    const headerRows: Record<string, unknown>[] = [];
    for (const t of sample) {
      const res = await rawRequest(prod.bindUrl, t.path, { headers: H });
      headerRows.push({ id: t.id, status: res.status, headers: securityHeaders(res) });
      violations.push(...check8G(t, res, { cookieSecure: true, hsts: 300 }));
    }
    await saveJson(GROUP, 'prod-cookies', { config: 'production, POS_COOKIE_SECURE=true, POS_HSTS_MAX_AGE=300, after init', set_cookie_lines: lines, headers: headerRows, violations });
    expect(violations, violations.join('\n')).toEqual([]);
  } finally {
    if (prod) {
      await copyEvidence(GROUP, prod.logPath, 'prod-init-server.log');
      await prod.stop();
    }
  }
});

test('13.4-log-2.12: this run\'s test-server log holds no token, bill code, canary or PIN', async () => {
  const { server, fixtures } = pm;
  expect(orderToken, 'needs the order of the first test').not.toBe('');
  const log = server.logText();
  const lines = log.split('\n');
  const tableTokens = fixtures.tables_a.map((t) => t.token).concat(fixtures.tables_b.map((t) => t.token));
  const hits: string[] = [];
  for (const [i, l] of lines.entries()) {
    const demoLink = l.includes('"event":"demo_link"');
    if (l.includes(orderToken)) hits.push(`line ${i + 1}: order token`);
    if (billCode && (l.includes(billCode) || l.includes(`${billCode.slice(0, 3)}-${billCode.slice(3)}`))) hits.push(`line ${i + 1}: bill code`);
    if (!demoLink) for (const t of tableTokens) if (l.includes(t)) hits.push(`line ${i + 1}: table token outside demo_link`);
    for (const s of fixtures.staff) if (new RegExp(`["=]${s.pin}(?!\\d)`).test(l)) hits.push(`line ${i + 1}: PIN of ${s.staff_code}`);
    if (/ZXNICK481|ZXNOTE482/.test(l)) hits.push(`line ${i + 1}: canary`);
    if (/"(uri|path|query|cookie|referer|authorization)":/i.test(l)) hits.push(`line ${i + 1}: forbidden key`);
  }
  const routes = [...new Set(lines.map((l) => /"route":"([^"]*)"/.exec(l)?.[1]).filter(Boolean))];
  await saveJson(GROUP, 'log-2.12-spec-run', { lines: lines.length, routes, hits });
  await copyEvidence(GROUP, server.logPath, 'spec-run-server.log');
  expect(routes).toContain('/pesanan/{token}');
  expect(hits, hits.join('\n')).toEqual([]);
});

test('SEC-61-browser: the service worker caches only versioned assets, /offline and the public menu (phone)', async ({ browser }) => {
  const { server, fixtures } = pm;
  const phone = await openDevice(browser, 'phone', server);
  const page = phone.page;
  await page.goto(`/q/${tableToken(fixtures, 5)}`);
  await page.evaluate(() => navigator.serviceWorker.ready.then(() => true));
  await page.reload(); // now controlled: the menu API goes through the worker
  await page.waitForLoadState('networkidle');
  await page.goto(`/pesanan/${orderToken}`);
  await page.waitForLoadState('networkidle');
  await page.goto('/privasi');
  await page.waitForLoadState('networkidle');
  const cached = await page.evaluate(async () => {
    const out: Record<string, string[]> = {};
    for (const name of await caches.keys()) out[name] = (await (await caches.open(name)).keys()).map((r) => new URL(r.url).pathname + new URL(r.url).search);
    return out;
  });
  const urls = Object.values(cached).flat();
  const bad = urls.filter((u) => !(/^\/assets\/[^/]+\/(ui|customer)\//.test(u) || u === '/offline' || /^\/api\/outlets\/[a-z0-9-]+\/menu(\?.*)?$/.test(u)));
  const leaks = urls.filter((u) => u.includes(orderToken) || /\/(pesanan|r|staff|tv)\/|\/api\/orders/.test(u));
  await saveJson(GROUP, 'sec-61-sw-caches', { caches: Object.fromEntries(Object.entries(cached).map(([k, v]) => [k, v.map((u) => u.replace(tableToken(fixtures, 5), '{meja 5 token}'))])), bad, leaks });
  expect(urls.length, 'the worker cached nothing; it did not install').toBeGreaterThan(0);
  expect(urls).toContain('/offline');
  expect(bad, bad.join('\n')).toEqual([]);
  expect(leaks, leaks.join('\n')).toEqual([]);
});

test('SEC-63-browser: /riwayat drops a hostile localStorage entry and renders text only (phone)', async ({ browser }) => {
  const { server } = pm;
  const phone = await openDevice(browser, 'phone', server);
  const page = phone.page;
  const now = Date.now();
  const hostile = [
    { t: '<img src=x onerror="window.__pwned=1">', n: 'ZXBADT1', total: 1000, at: now },
    { t: orderToken, n: '<img src=x onerror="window.__pwned=2">ZXHTMLN', total: 4000, at: now, evil: '<script>window.__pwned=3</script>' },
    { t: 'AAAAAAAAAAAAAAAAAAAAAA', n: 'ZXBADT2', total: '<b>1</b>', at: 'kemarin' },
    '<svg onload="window.__pwned=4">',
  ];
  await page.goto('/offline');
  await page.evaluate((h) => localStorage.setItem('pm_history', JSON.stringify(h)), hostile);
  const dialogs: string[] = [];
  page.on('dialog', (d) => {
    dialogs.push(d.message());
    void d.dismiss();
  });
  await page.goto('/riwayat');
  await page.waitForLoadState('networkidle');
  const result = await page.evaluate(() => ({
    pwned: (window as unknown as { __pwned?: number }).__pwned ?? null,
    injected: document.querySelectorAll('main img[src="x"], main svg[onload], main script:not([type="application/json"])').length,
    text: document.querySelector('main')?.textContent ?? '',
    stored: localStorage.getItem('pm_history'),
  }));
  await snap(page, GROUP, 'sec-63-riwayat-hostile');
  await saveJson(GROUP, 'sec-63-riwayat', { planted: hostile.length, pwned: result.pwned, injected: result.injected, dialogs, shows_bad_token_entries: /ZXBADT/.test(result.text), shows_html_name_as_text: result.text.includes('ZXHTMLN'), stored_after: result.stored?.replace(orderToken, '{order token}') ?? null });
  expect(result.pwned, 'a planted handler ran').toBeNull();
  expect(dialogs).toEqual([]);
  expect(result.injected, 'planted markup became elements').toBe(0);
  expect(result.text, 'entries with an invalid token or total were rendered').not.toMatch(/ZXBADT/);
});
