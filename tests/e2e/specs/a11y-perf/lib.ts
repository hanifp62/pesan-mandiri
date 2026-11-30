/**
 * Local helpers of the WP-QA a11y-perf group (BUILD_SPEC 13.4): axe scans with evidence,
 * order and staff setup through the real API, and the in-page measurements (touch targets,
 * reflow, focus ring, focus obscured, animations). Only specs 40, 41 and 42 import this file;
 * the shared helpers in tests/e2e/support stay untouched.
 */
import { expect } from '@playwright/test';
import type { Browser, Page } from '@playwright/test';
import { AxeBuilder } from '@axe-core/playwright';
import {
  AXE_TAGS,
  PmApi,
  findItem,
  findOption,
  formatViolations,
  loginStaff,
  runAxe,
  saveJson,
  snap,
  tableToken,
} from '../../support';
import type {
  AxeOptions,
  BlockingViolation,
  CartLine,
  MenuSnapshot,
  OrderCreated,
  OrderSnapshot,
  PmHarness,
  StaffCredentials,
  StaffSession,
} from '../../support';

export const GROUP = 'a11y-perf';

/** The 13.2 scenario 1 cart: Mie Goreng Pedas (Level 2) and Es Teh Manis, Rp20.000. */
export const CART_S1: CartLine[] = [{ item: 'Mie Goreng Pedas', options: ['Level 2'] }, { item: 'Es Teh Manis' }];

/** Waits for the document, its fonts and a short quiet period (SSE keeps the network busy, so no networkidle). */
export async function settle(page: Page, ms = 350): Promise<void> {
  await page.waitForLoadState('load');
  await page.evaluate(async () => {
    await (document as Document & { fonts?: { ready: Promise<unknown> } }).fonts?.ready;
  });
  await page.waitForTimeout(ms);
}

export interface ScanOptions extends AxeOptions {
  fullPage?: boolean;
  /** Skip the 10.0 baseline checks (one h1, #sr-status and #sr-alert) for a page outside it. */
  noBaseline?: boolean;
}

export interface PageChecks {
  lang: string;
  title: string;
  viewport: string | null;
  viewportBlocksZoom: boolean;
  h1: string[];
  srStatus: boolean;
  srAlert: boolean;
  orphanInputs: Array<{ tag: string; id: string; name: string; type: string }>;
}

/**
 * Document-level checks of the chrome-devtools-mcp a11y-debugging snippets ("Global Page Checks",
 * "Find Orphaned Form Inputs") plus the BUILD_SPEC 10.0 baseline: one h1 per view and the live
 * regions #sr-status and #sr-alert.
 */
export function pageChecksInPage(): PageChecks {
  const vp = document.querySelector('meta[name="viewport"]')?.getAttribute('content') ?? null;
  const max = vp ? /maximum-scale\s*=\s*([\d.]+)/i.exec(vp) : null;
  const shown = (el: Element) => {
    if ((el as HTMLElement).closest('[hidden], dialog:not([open]), [aria-hidden="true"]')) return false;
    const cs = getComputedStyle(el);
    return cs.display !== 'none' && cs.visibility !== 'hidden';
  };
  const orphan = Array.from(document.querySelectorAll('input, select, textarea'))
    .filter((i) => (i as HTMLInputElement).type !== 'hidden')
    .filter((i) => {
      const hasFor = i.id && document.querySelector(`label[for="${CSS.escape(i.id)}"]`);
      const hasAria = i.getAttribute('aria-label') || i.getAttribute('aria-labelledby');
      return !hasFor && !hasAria && !i.closest('label') && !i.getAttribute('title');
    })
    .map((i) => ({ tag: i.tagName.toLowerCase(), id: i.id, name: (i as HTMLInputElement).name ?? '', type: (i as HTMLInputElement).type ?? '' }));
  return {
    lang: document.documentElement.lang,
    title: document.title,
    viewport: vp,
    viewportBlocksZoom: !!vp && (/user-scalable\s*=\s*(no|0)/i.test(vp) || (!!max && parseFloat(max[1]) < 2)),
    h1: Array.from(document.querySelectorAll('h1')).filter(shown).map((h) => (h.textContent ?? '').replace(/\s+/g, ' ').trim().slice(0, 80)),
    srStatus: !!document.getElementById('sr-status'),
    srAlert: !!document.getElementById('sr-alert'),
    orphanInputs: orphan,
  };
}

/**
 * Chrome's own issue checks (DevTools Issues panel, chrome-devtools-mcp a11y-debugging
 * "Browser Issues & Audits"): `Audits.enable` replays every issue collected for the page so far.
 */
export async function chromeIssues(page: Page): Promise<Array<{ code: string; detail: string }>> {
  const out: Array<{ code: string; detail: string }> = [];
  try {
    const cdp = await page.context().newCDPSession(page);
    cdp.on('Audits.issueAdded', (e: any) => {
      const issue = e.issue ?? {};
      const details = JSON.stringify(issue.details ?? {}).slice(0, 300);
      out.push({ code: String(issue.code ?? 'unknown'), detail: details });
    });
    await cdp.send('Audits.enable');
    await page.waitForTimeout(150);
    await cdp.send('Audits.disable').catch(() => undefined);
    await cdp.detach().catch(() => undefined);
  } catch (e) {
    out.push({ code: 'cdp-unavailable', detail: String(e).slice(0, 200) });
  }
  return out;
}

/**
 * axe-core with the WCAG 2.2 AA tags (support/axe.ts). Writes evidence/a11y-perf/axe-<state>.json
 * (counts, every violation of any impact, incomplete items) and a JPEG of the state, then checks
 * softly that no serious or critical violation exists, so one test scans every state it owns.
 */
export async function scan(page: Page, state: string, options: ScanOptions = {}): Promise<BlockingViolation[]> {
  await settle(page);
  const report = await runAxe(page, options);
  const r = report.results;
  const checks = await page.evaluate(pageChecksInPage);
  const issues = await chromeIssues(page);
  const contrastRecheck = await recheckContrast(page, r.incomplete.find((v) => v.id === 'color-contrast'));
  const baseline: string[] = [];
  if (checks.lang !== 'id') baseline.push(`3.1.1 html lang is "${checks.lang}", not "id"`);
  if (!checks.title.trim()) baseline.push('2.4.2 the page has no title');
  if (checks.viewportBlocksZoom) baseline.push(`1.4.4 the viewport meta blocks zoom: ${checks.viewport}`);
  if (checks.orphanInputs.length) baseline.push(`1.3.1 form fields without a label: ${JSON.stringify(checks.orphanInputs)}`);
  if (!options.noBaseline) {
    if (checks.h1.length !== 1) baseline.push(`10.0 one h1 per view: found ${checks.h1.length} ${JSON.stringify(checks.h1)}`);
    if (!checks.srStatus || !checks.srAlert) baseline.push(`10.0 live regions: #sr-status ${checks.srStatus}, #sr-alert ${checks.srAlert}`);
  }
  const node = (n: { target: unknown[]; html: string; failureSummary?: string }) => ({
    target: n.target.map((t) => (Array.isArray(t) ? t.join(' >>> ') : String(t))).join(' | '),
    html: n.html.slice(0, 300),
    summary: (n.failureSummary ?? '').replace(/\s+/g, ' ').slice(0, 400),
  });
  await saveJson(GROUP, `axe-${state}`, {
    state,
    url: page.url(),
    at: new Date().toISOString(),
    axe: r.testEngine?.version,
    tags: AXE_TAGS,
    viewport: page.viewportSize(),
    options,
    counts: {
      blocking: report.blocking.length,
      violations: r.violations.length,
      passes: r.passes.length,
      incomplete: r.incomplete.length,
      inapplicable: r.inapplicable.length,
    },
    blocking: report.blocking,
    violations: r.violations.map((v) => ({ id: v.id, impact: v.impact, help: v.help, nodes: v.nodes.slice(0, 12).map(node) })),
    incomplete: r.incomplete.map((v) => ({ id: v.id, impact: v.impact, nodes: v.nodes.length, sample: v.nodes.slice(0, 3).map(node) })),
    pageChecks: checks,
    baselineProblems: baseline,
    chromeIssues: issues,
    contrastRecheck,
  });
  await snap(page, GROUP, `axe-${state}`, { fullPage: options.fullPage });
  expect.soft(report.blocking, `axe ${state} ${page.url()}\n${formatViolations(report.blocking)}`).toEqual([]);
  expect.soft(baseline, `page checks ${state} ${page.url()}`).toEqual([]);
  expect.soft(contrastRecheck?.violations ?? [], `color-contrast re-check ${state} (needs-review nodes, fixed layers hidden)`).toEqual([]);
  return report.blocking;
}

/**
 * axe answers "needs review" for color-contrast when a fixed or sticky layer (cart bar, header,
 * toast) lies over the text at the scanned scroll position. Manual-review step of the
 * wcag-audit-patterns playbook: hide every fixed or sticky layer that is not an ancestor of those
 * nodes (visibility only, layout unchanged), run color-contrast on exactly those nodes, restore.
 */
export async function recheckContrast(
  page: Page,
  incomplete: { nodes: Array<{ target: unknown[] }> } | undefined,
): Promise<{ checked: number; passes: number; violations: Array<{ target: string; summary: string }>; stillIncomplete: Array<{ target: string; summary: string }> } | null> {
  if (!incomplete) return null;
  const selectors = incomplete.nodes.map((n) => n.target).filter((t) => t.length === 1 && typeof t[0] === 'string').map((t) => t[0] as string);
  if (!selectors.length) return null;
  await page.evaluate((sels) => {
    const keep = new Set<Element>();
    for (const s of sels) for (let p: Element | null = document.querySelector(s); p; p = p.parentElement) keep.add(p);
    for (const el of Array.from(document.querySelectorAll('body *'))) {
      const pos = getComputedStyle(el).position;
      if ((pos === 'fixed' || pos === 'sticky') && !keep.has(el)) {
        (el as HTMLElement).dataset.pmVis = (el as HTMLElement).style.visibility || 'unset';
        (el as HTMLElement).style.visibility = 'hidden';
      }
    }
  }, selectors);
  let builder = new AxeBuilder({ page }).withRules(['color-contrast']);
  for (const s of selectors) builder = builder.include(s);
  const res = await builder.analyze();
  await page.evaluate(() => {
    for (const el of Array.from(document.querySelectorAll('[data-pm-vis]'))) {
      const h = el as HTMLElement;
      h.style.visibility = h.dataset.pmVis === 'unset' ? '' : h.dataset.pmVis ?? '';
      delete h.dataset.pmVis;
    }
  });
  const flat = (list: typeof res.violations) =>
    list.flatMap((v) => v.nodes.map((n) => ({ target: n.target.map(String).join(' '), summary: (n.failureSummary ?? '').replace(/\s+/g, ' ').slice(0, 200) })));
  return {
    checked: selectors.length,
    passes: res.passes.reduce((a, v) => a + v.nodes.length, 0),
    violations: flat(res.violations.filter((v) => v.impact === 'serious' || v.impact === 'critical')),
    stillIncomplete: flat(res.incomplete),
  };
}

// ----- customer orders through the real API -----

/** A fresh customer device (own `pm_dev`), so the 3-unpaid-per-device rule (4.5) never blocks setup. */
export async function order(
  pm: PmHarness,
  input: { payment: 'qris' | 'cash'; table?: number; counter?: boolean; lines?: CartLine[]; nickname?: string },
): Promise<OrderCreated> {
  await pm.api.resetLimits();
  const device = await PmApi.open(pm.server);
  try {
    return await device.placeOrder({
      tableToken: input.counter ? undefined : tableToken(pm.fixtures, input.table ?? 5),
      payment: input.payment,
      lines: input.lines ?? CART_S1,
      nickname: input.nickname,
    });
  } finally {
    await device.dispose();
  }
}

export const orderPath = (created: { public_token: string }) => `/pesanan/${created.public_token}`;

/** A staff API session in its own browser context (no page); `close()` ends the context. */
export type StaffApi = StaffSession & { close(): Promise<void> };

export async function staffApi(browser: Browser, pm: PmHarness, who: StaffCredentials): Promise<StaffApi> {
  const context = await browser.newContext({ baseURL: pm.server.url });
  const session = await loginStaff(context, pm.server, who);
  return Object.assign(session, { close: () => context.close() });
}

/** BillDetail of a customer cash order (`GET /api/staff/bills/{code}`). */
export async function billOf(cashier: StaffSession, created: OrderCreated): Promise<Record<string, any>> {
  const code = created.order.bill?.code;
  if (!code) throw new Error(`order ${created.public_token} has no bill code`);
  return cashier.get<Record<string, any>>(`/api/staff/bills/${encodeURIComponent(code)}`);
}

/** Cashier confirms a customer cash bill with `amount` (default the exact total). */
export async function payCash(pm: PmHarness, cashier: StaffSession, created: OrderCreated, amount?: number) {
  await pm.api.resetLimits();
  const bill = await billOf(cashier, created);
  const total = created.order.totals.total;
  return cashier.post<Record<string, any>>(
    `/api/staff/bills/${bill.order_id}/confirm-cash`,
    { amount_received: amount ?? total, expected_total: total },
    { idempotencyKey: true },
  );
}

/** The kitchen ticket of a queue code (`GET /api/staff/queue`). */
export async function ticketOf(kitchen: StaffSession, queueCode: string): Promise<Record<string, any>> {
  const board = await kitchen.get<Record<string, any>>('/api/staff/queue');
  for (const col of ['queued', 'preparing', 'ready', 'recent', 'recently_completed', 'completed']) {
    const hit = (board[col] ?? []).find((t: Record<string, any>) => t.queue_code === queueCode);
    if (hit) return hit;
  }
  throw new Error(`no kitchen ticket ${queueCode}; board keys ${Object.keys(board).join(',')}`);
}

export async function step(kitchen: StaffSession, orderId: string, expected: string, to: string) {
  return kitchen.post<Record<string, any>>(`/api/staff/orders/${orderId}/transition`, { expected, to });
}

/** Ends the 5 s holds of 3.4.6: moves the server clock 6 s and runs `announce_held`. */
export async function releaseHolds(pm: PmHarness): Promise<void> {
  await pm.api.advanceClock({ ms: 6_000 });
  await pm.api.runJobs('announce_held');
}

/** A QRIS order paid through the simulator: returns the creation and the paid snapshot. */
export async function paidQris(pm: PmHarness, input: { table?: number; lines?: CartLine[]; nickname?: string } = {}) {
  const created = await order(pm, { payment: 'qris', ...input });
  const paid: OrderSnapshot = await pm.api.demoSettle(created.public_token);
  return { created, paid };
}

// ----- in-page measurements (run with page.evaluate; plain functions, no closures) -----

export interface TargetReport {
  url: string;
  viewport: { w: number; h: number };
  targets: Array<{ name: string; tag: string; cls: string; w: number; h: number; x: number; y: number; fixed: boolean; inline: boolean; primary: boolean; via: string }>;
  small: Array<{ name: string; w: number; h: number; need: number; inline: boolean }>;
  close: Array<{ a: string; b: string; gap: number }>;
}

/**
 * DESIGN 4.2 and 02 2.5: primary actions at least 48 px high, every other target at least
 * 44 x 44, 8 px between adjacent targets. A visually hidden input is measured by its label; a
 * button that stretches over its card with a positioned ::after is measured by that card.
 * Inline links inside running text are listed with `inline: true` (WCAG 2.5.8 inline exception).
 */
export function measureTargetsInPage(): TargetReport {
  const sel = [
    'a[href]', 'button', 'input:not([type=hidden])', 'select', 'textarea', 'summary',
    '[role=button]', '[role=switch]', '[role=tab]', '[role=link]', '[role=checkbox]', '[role=radio]',
    '[tabindex]:not([tabindex="-1"])',
  ].join(',');
  const vw = document.documentElement.clientWidth;
  const visible = (el: Element) => {
    const cs = getComputedStyle(el);
    if (cs.visibility === 'hidden' || cs.display === 'none') return false;
    if ((el as HTMLElement).closest('[hidden], [inert], dialog:not([open])')) return false;
    const r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0;
  };
  const tiny = (el: Element) => {
    const r = el.getBoundingClientRect();
    const cs = getComputedStyle(el);
    return r.width <= 4 || r.height <= 4 || cs.opacity === '0' || cs.clipPath.includes('inset(50%') || cs.clip.startsWith('rect(0');
  };
  const name = (el: Element) => {
    const h = el as HTMLElement;
    const label = h.getAttribute('aria-label') || (h as HTMLInputElement).labels?.[0]?.innerText || h.innerText || h.getAttribute('title') || h.getAttribute('name') || h.id || h.tagName;
    return `${h.tagName.toLowerCase()} "${String(label).replace(/\s+/g, ' ').trim().slice(0, 60)}"`;
  };
  const out: TargetReport = { url: location.href, viewport: { w: vw, h: innerHeight }, targets: [], small: [], close: [] };
  const seen = new Set<Element>();
  const boxes: Array<{ el: Element; name: string; r: DOMRect; fixed: boolean; inline: boolean; layer: Element | null }> = [];
  // a modal dialog makes the rest of the page inert: only its own targets count while it is open
  const modal = Array.from(document.querySelectorAll('dialog[open]')).find((d) => d.matches(':modal')) ?? null;
  const scope: ParentNode = modal ?? document;
  for (const raw of Array.from(scope.querySelectorAll(sel))) {
    if (!visible(raw)) continue;
    let el: Element = raw;
    let via = 'self';
    const lab = raw instanceof HTMLInputElement && raw.type !== 'text' && raw.type !== 'number' ? raw.labels?.[0] || raw.closest('label') : null;
    if (raw instanceof HTMLInputElement && (tiny(raw) || (lab && lab.contains(raw)))) {
      // the label is the pointer target of a radio, checkbox or switch (clicking it toggles the input)
      if (!lab) continue;
      el = lab;
      via = 'label';
    } else {
      const after = getComputedStyle(raw, '::after');
      if (after.content !== 'none' && after.position === 'absolute' && after.inset === '0px') {
        let p = raw.parentElement;
        while (p && getComputedStyle(p).position === 'static') p = p.parentElement;
        if (p) {
          el = p;
          via = 'stretched ::after';
        }
      }
    }
    if (seen.has(el)) continue;
    seen.add(el);
    const r = el.getBoundingClientRect();
    if (r.right < 1 || r.left > vw - 1 || r.width < 2 || r.height < 2) continue; // off-screen (skip link)
    let fixed = false;
    let layer: Element | null = null;
    for (let p: Element | null = el; p; p = p.parentElement) {
      const pos = getComputedStyle(p).position;
      if (pos === 'fixed' || pos === 'sticky') {
        fixed = true;
        layer = p;
        break;
      }
    }
    const cs = getComputedStyle(raw);
    const inline = raw.tagName === 'A' && cs.display === 'inline' && !!raw.parentElement && /\S/.test((raw.parentElement.textContent ?? '').replace(raw.textContent ?? '', ''));
    const primary = /\bbtn-primary\b|\bbtn-lg\b/.test((raw as HTMLElement).className || '');
    const n = name(raw);
    out.targets.push({ name: n, tag: raw.tagName.toLowerCase(), cls: String((raw as HTMLElement).className || '').slice(0, 60), w: Math.round(r.width), h: Math.round(r.height), x: Math.round(r.left), y: Math.round(r.top + scrollY), fixed, inline, primary, via });
    const need = primary ? 48 : 44;
    if (r.height < need - 0.5 || r.width < 44 - 0.5) out.small.push({ name: n, w: Math.round(r.width * 10) / 10, h: Math.round(r.height * 10) / 10, need, inline });
    boxes.push({ el, name: n, r, fixed, inline, layer });
  }
  for (let i = 0; i < boxes.length; i++) {
    for (let j = i + 1; j < boxes.length; j++) {
      const A = boxes[i];
      const B = boxes[j];
      // a fixed or sticky bar moves over the content that scrolls under it: compare targets of one layer only
      if (A.layer !== B.layer) continue;
      if (A.el.contains(B.el) || B.el.contains(A.el)) continue;
      const a = A.r;
      const b = B.r;
      const dx = Math.max(0, Math.max(a.left, b.left) - Math.min(a.right, b.right));
      const dy = Math.max(0, Math.max(a.top, b.top) - Math.min(a.bottom, b.bottom));
      const ox = Math.min(a.right, b.right) - Math.max(a.left, b.left);
      const oy = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
      let gap: number;
      if (ox > 0 && oy > 0) {
        const inside = (p: DOMRect, q: DOMRect) => p.left >= q.left - 0.5 && p.right <= q.right + 0.5 && p.top >= q.top - 0.5 && p.bottom <= q.bottom + 0.5;
        if (inside(a, b) || inside(b, a)) continue; // a control on top of a stretched card target
        gap = -1; // partial overlap
      } else if (ox > 0) gap = dy;
      else if (oy > 0) gap = dx;
      else continue; // diagonal neighbours are not adjacent
      if (gap < 7.5) out.close.push({ a: A.name, b: B.name, gap: Math.round(gap * 10) / 10 });
    }
  }
  return out;
}

export interface ReflowReport {
  url: string;
  viewport: { w: number; h: number };
  scrollWidth: number;
  clientWidth: number;
  horizontalScroll: boolean;
  clipped: Array<{ name: string; right: number; width: number }>;
  /** The innermost offenders: past the right edge, with no element child that is past it too. */
  culprits: Array<{ name: string; right: number; width: number; whiteSpace: string; minWidth: string }>;
}

/**
 * WCAG 1.4.10 / 02 AC-C1-01: `scrollingElement.scrollWidth <= clientWidth`, plus every visible
 * element whose right edge passes the viewport outside a scrolling container (content an
 * `overflow: hidden` ancestor would cut off without showing a scroll bar).
 */
export function measureReflowInPage(): ReflowReport {
  const se = document.scrollingElement as HTMLElement;
  const cw = se.clientWidth;
  const clipped: ReflowReport['clipped'] = [];
  const over = new Set<Element>();
  const scrollsX = (el: Element) => {
    const o = getComputedStyle(el).overflowX;
    return (o === 'auto' || o === 'scroll') && el !== se && el !== document.body;
  };
  for (const el of Array.from(document.body.querySelectorAll('*'))) {
    const r = el.getBoundingClientRect();
    if (r.width === 0 || r.height === 0 || r.right <= cw + 1) continue;
    const cs = getComputedStyle(el);
    if (cs.visibility === 'hidden' || cs.position === 'fixed' && r.left >= cw) continue;
    if ((el as HTMLElement).closest('[hidden], dialog:not([open])')) continue;
    if (r.width <= 2 && r.height <= 2) continue; // visually hidden text
    if (el.tagName.toLowerCase() !== 'svg' && el.closest('svg')) continue; // path geometry is clipped by its svg box
    let inScroller = false;
    for (let p = el.parentElement; p && p !== document.body; p = p.parentElement) {
      if (scrollsX(p)) {
        inScroller = true;
        break;
      }
    }
    if (inScroller) continue;
    if (cs.clip.startsWith('rect(0') || cs.clipPath.includes('inset(50%')) continue;
    const h = el as HTMLElement;
    const cls = typeof h.className === 'string' ? h.className.split(' ')[0] : '';
    const label = (h.getAttribute('aria-label') || h.innerText || cls || h.tagName).toString().replace(/\s+/g, ' ').slice(0, 50);
    clipped.push({ name: `${el.tagName.toLowerCase()}.${cls} "${label}"`, right: Math.round(r.right), width: Math.round(r.width) });
    over.add(el);
  }
  const culprits: ReflowReport['culprits'] = [];
  for (const el of over) {
    if (Array.from(el.children).some((c) => over.has(c))) continue;
    const h = el as HTMLElement;
    const cs = getComputedStyle(el);
    const r = el.getBoundingClientRect();
    const cls = typeof h.className === 'string' ? h.className.split(' ').slice(0, 2).join('.') : '';
    const label = (h.getAttribute('aria-label') || h.innerText || h.tagName).toString().replace(/\s+/g, ' ').slice(0, 40);
    culprits.push({ name: `${el.tagName.toLowerCase()}.${cls} "${label}"`, right: Math.round(r.right), width: Math.round(r.width), whiteSpace: cs.whiteSpace, minWidth: cs.minWidth });
  }
  return {
    url: location.href,
    viewport: { w: innerWidth, h: innerHeight },
    scrollWidth: se.scrollWidth,
    clientWidth: cw,
    horizontalScroll: se.scrollWidth > cw,
    clipped: clipped.slice(0, 15),
    culprits: culprits.slice(0, 10),
  };
}

export interface FocusStop {
  n: number;
  tag: string;
  name: string;
  role: string | null;
  type: string | null;
  x: number;
  y: number;
  w: number;
  h: number;
  ring: string | null;
  obscured: 'no' | 'partly' | 'fully' | 'offscreen';
  inDialog: boolean;
  tabindex: string | null;
}

/** The focused element: name, box, where its focus ring is drawn, and whether author content covers it (2.4.7, 2.4.11). */
export function focusStopInPage(n: number): FocusStop | null {
  const el = document.activeElement as HTMLElement | null;
  if (!el || el === document.body || el === document.documentElement) return null;
  const tiny = (e: Element) => {
    const r = e.getBoundingClientRect();
    return r.width <= 4 || r.height <= 4 || getComputedStyle(e).opacity === '0';
  };
  const box: Element = el instanceof HTMLInputElement && tiny(el) ? el.labels?.[0] || el.closest('label') || el : el;
  const outline = (cs: CSSStyleDeclaration) => cs.outlineStyle !== 'none' && parseFloat(cs.outlineWidth) >= 1 && !/rgba\(\d+, \d+, \d+, 0\)/.test(cs.outlineColor);
  let ring: string | null = null;
  const chain: Element[] = [el];
  for (let p = el.parentElement, i = 0; p && i < 3; p = p.parentElement, i++) chain.push(p);
  for (const c of chain) {
    const cs = getComputedStyle(c);
    if (outline(cs)) {
      ring = `${c === el ? 'self' : c.tagName.toLowerCase() + '.' + String((c as HTMLElement).className).split(' ')[0]} outline ${cs.outlineWidth} ${cs.outlineColor}`;
      break;
    }
    for (const pseudo of ['::after', '::before']) {
      const ps = getComputedStyle(c, pseudo);
      if (ps.content !== 'none' && outline(ps)) {
        ring = `${c === el ? 'self' : c.tagName.toLowerCase()}${pseudo} outline ${ps.outlineWidth} ${ps.outlineColor}`;
        break;
      }
    }
    if (ring) break;
    if (c === el && cs.boxShadow !== 'none' && /0px 0px 0px [2-9]/.test(cs.boxShadow) && el.matches(':focus-visible')) {
      ring = `self box-shadow ${cs.boxShadow}`;
      break;
    }
  }
  const r = box.getBoundingClientRect();
  let obscured: FocusStop['obscured'] = 'no';
  if (r.bottom <= 0 || r.top >= innerHeight || r.right <= 0 || r.left >= innerWidth) obscured = 'offscreen';
  else {
    const pts: Array<[number, number]> = [
      [r.left + r.width / 2, r.top + r.height / 2],
      [r.left + 3, r.top + 3],
      [r.right - 3, r.top + 3],
      [r.left + 3, r.bottom - 3],
      [r.right - 3, r.bottom - 3],
    ];
    let hits = 0;
    let inside = 0;
    for (const [x, y] of pts) {
      if (x < 0 || y < 0 || x >= innerWidth || y >= innerHeight) continue;
      inside++;
      const top = document.elementFromPoint(x, y);
      if (top && (box.contains(top) || top.contains(box) || el.contains(top))) hits++;
    }
    if (inside === 0) obscured = 'offscreen';
    else if (hits === 0) obscured = 'fully';
    else if (hits < inside) obscured = 'partly';
  }
  const label = el.getAttribute('aria-label') || (el as HTMLInputElement).labels?.[0]?.innerText || el.innerText || el.getAttribute('title') || el.id || '';
  return {
    n,
    tag: el.tagName.toLowerCase(),
    name: String(label).replace(/\s+/g, ' ').trim().slice(0, 80),
    role: el.getAttribute('role'),
    type: el instanceof HTMLInputElement ? el.type : null,
    x: Math.round(r.left),
    y: Math.round(r.top),
    w: Math.round(r.width),
    h: Math.round(r.height),
    ring,
    obscured,
    inDialog: !!el.closest('dialog[open], [role=dialog], [aria-modal=true]'),
    tabindex: el.getAttribute('tabindex'),
  };
}

/** Records every animation the document runs (CSS animations, transitions, WAAPI); read with `window.__pmAnimations()`. */
export const ANIMATION_RECORDER = `(() => {
  const seen = new Map();
  const describe = (t) => {
    if (!t || !t.tagName) return '';
    const cls = typeof t.className === 'string' ? t.className.split(/\\s+/).filter(Boolean).slice(0, 2).join('.') : '';
    return t.tagName.toLowerCase() + (t.id ? '#' + t.id : '') + (cls ? '.' + cls : '');
  };
  const tick = () => {
    try {
      for (const a of document.getAnimations()) {
        const t = a.effect && a.effect.target;
        const kind = a.constructor && a.constructor.name || 'Animation';
        const label = a.animationName || a.transitionProperty || a.id || '';
        const key = kind + '|' + label + '|' + describe(t) + '|' + (a.effect && a.effect.pseudoElement || '');
        if (seen.has(key)) continue;
        let props = [];
        try {
          props = Array.from(new Set(a.effect.getKeyframes().flatMap((k) => Object.keys(k).filter((p) => !['offset', 'computedOffset', 'easing', 'composite'].includes(p)))));
        } catch (e) {}
        if (!props.length && a.transitionProperty) props = [a.transitionProperty];
        const timing = a.effect ? a.effect.getComputedTiming() : {};
        seen.set(key, { kind, label, target: describe(t), pseudo: a.effect && a.effect.pseudoElement || null, props, duration: typeof timing.duration === 'number' ? timing.duration : null, iterations: timing.iterations === Infinity ? 'Infinity' : timing.iterations, playState: a.playState, t: Math.round(performance.now()) });
      }
    } catch (e) {}
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
  window.__pmAnimations = () => Array.from(seen.values());
})();`;

/**
 * Records every non-empty text written into the live regions #sr-status and #sr-alert (10.0,
 * 02 2.5); read with `window.__pmAnnouncements()`. A screen reader speaks each such write, so a
 * text written twice is spoken twice.
 */
export const ANNOUNCE_RECORDER = `(() => {
  const log = [];
  const t0 = performance.now();
  window.__pmAnnouncements = () => log.slice();
  const watch = () => {
    for (const id of ['sr-status', 'sr-alert']) {
      const el = document.getElementById(id);
      if (!el || el.__pmWatched) continue;
      el.__pmWatched = true;
      let last = el.textContent || '';
      if (last.trim()) log.push({ region: id, text: last.trim(), t: Math.round(performance.now() - t0), initial: true });
      new MutationObserver(() => {
        const now = (el.textContent || '').trim();
        if (now && now !== last) log.push({ region: id, text: now, t: Math.round(performance.now() - t0) });
        last = now;
      }).observe(el, { childList: true, characterData: true, subtree: true });
    }
  };
  document.addEventListener('DOMContentLoaded', watch);
  new MutationObserver(watch).observe(document, { childList: true, subtree: true });
})();`;

export interface SeenAnimation {
  kind: string;
  label: string;
  target: string;
  pseudo: string | null;
  props: string[];
  duration: number | null;
  iterations: number | 'Infinity';
  playState: string;
  t: number;
}

export const MOTION_PROPS = /^(transform|translate|scale|rotate|left|right|top|bottom|inset|margin|width|height|max-height|background-position|offset)/;

/** Under reduced motion (02 2.4, 04 7): nothing loops, nothing moves (instant is at most 1 ms), opacity changes take at most 150 ms. */
export function reducedMotionProblems(list: SeenAnimation[]): string[] {
  const problems: string[] = [];
  for (const a of list) {
    const d = a.duration ?? 0;
    if (a.iterations === 'Infinity' && d > 1) problems.push(`loops: ${a.kind} ${a.label} on ${a.target} (${d} ms x Infinity)`);
    const moving = a.props.filter((p) => MOTION_PROPS.test(p));
    if (moving.length && d > 1) problems.push(`moves: ${a.kind} ${a.label} on ${a.target}${a.pseudo ?? ''} animates ${moving.join(',')} for ${d} ms`);
    else if (d > 150) problems.push(`long: ${a.kind} ${a.label} on ${a.target} animates ${a.props.join(',')} for ${d} ms (over 150 ms)`);
  }
  return problems;
}

/**
 * A `QuoteRequest` / `CreateOrderRequest` line by menu names, the same rule as support/api.ts
 * `placeOrder` (not exported there): a required group left out gets its default option.
 */
export function lineInput(menu: MenuSnapshot, line: CartLine, index: number) {
  const item = findItem(menu, line.item);
  const optionIds = (line.options ?? []).map((name) => findOption(item, name).id);
  for (const group of item.option_groups) {
    if (group.min_select < 1 || group.options.some((o) => optionIds.includes(o.id))) continue;
    const fallback = group.options.find((o) => o.is_default);
    if (!fallback) throw new Error(`${JSON.stringify(item.name)} needs a choice in ${JSON.stringify(group.name)}`);
    optionIds.push(fallback.id);
  }
  return { key: `line-${index}`, item_id: item.id, qty: line.qty ?? 1, option_ids: optionIds, note: line.note ?? null, seen_unit_price: item.price };
}

/** p50, p95, max of a sample (nearest rank). */
export function percentiles(values: number[]): { n: number; p50: number; p95: number; max: number; mean: number } {
  const s = [...values].sort((a, b) => a - b);
  const at = (p: number) => s[Math.min(s.length - 1, Math.max(0, Math.ceil((p / 100) * s.length) - 1))];
  const mean = s.reduce((a, b) => a + b, 0) / Math.max(1, s.length);
  return { n: s.length, p50: round(at(50)), p95: round(at(95)), max: round(s[s.length - 1]), mean: round(mean) };
}

const round = (v: number) => Math.round(v * 100) / 100;
