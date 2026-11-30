/**
 * Local helpers of the HCI walkthrough (specs/60-hci-walkthrough.spec.ts, BUILD_SPEC 10 and 13.4,
 * DESIGN.md). Not a spec file: it only measures what a screen renders.
 *
 * - `captureState` takes the JPEG evidence of one screen state, an aria snapshot, and the metrics
 *   that the evaluation uses (copy, target sizes for Fitts, primaries for Von Restorff, type scale,
 *   colour tokens, spacing scale, overflow), and checks the BUILD_SPEC 0.3 and 10.0 rules that a
 *   machine can check. Rule breaks are returned (and soft-asserted by the spec), never hidden.
 * - `timeInPage` measures feedback latency inside the page (Doherty, under 400 ms).
 * - `recordNetwork` keeps the duration of each API call a page makes.
 *
 * Every number here is measured in headless Chrome on localhost; nothing is a human measure.
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { EVIDENCE_ROOT, PROJECT_ROOT, saveJson, saveText, snap } from '../../support';

export const GROUP = 'hci';
export type Surface = 'customer' | 'login' | 'staff' | 'kitchen' | 'admin' | 'tv';

/** Canonical design colour tokens loaded from pos-ui CSS and Rust token tables. */
function loadTokens(): Map<string, string> {
  const tokens = new Map<string, string>();
  for (const rel of [
    ['crates', 'pos-ui', 'assets', 'css', 'tokens.css'],
    ['crates', 'pos-ui', 'assets', 'css', 'ops.css'],
  ]) {
    const css = fs.readFileSync(path.join(PROJECT_ROOT, ...rel), 'utf8');
    for (const m of css.matchAll(/--(pm-[a-z0-9-]+):\s*(#[0-9A-Fa-f]{6})/g)) {
      tokens.set(m[2].toUpperCase(), m[1]);
    }
  }
  const rs = fs.readFileSync(path.join(PROJECT_ROOT, 'crates', 'pos-ui', 'src', 'tokens.rs'), 'utf8');
  for (const m of rs.matchAll(/\("([a-z0-9-]+)",\s*"(#[0-9A-Fa-f]{6})"\)/g)) {
    if (!tokens.has(m[2].toUpperCase())) tokens.set(m[2].toUpperCase(), `design:${m[1]}`);
  }
  for (const extra of ['#FFFFFF', '#000000']) if (!tokens.has(extra)) tokens.set(extra, 'white/black');
  return tokens;
}
export const TOKENS = loadTokens();

/** DESIGN 4.2 spacing scale (plus 0 and 1 px hairlines). */
export const SPACING_SCALE = new Set([0, 1, 2, 4, 8, 12, 16, 24, 32, 48]);
/** BUILD_SPEC 0.3: CTAs never use these labels. */
export const BANNED_CTA = ['ok', 'submit', 'proses', 'lanjut saja', 'mulai sekarang', 'klik di sini'];
/** Button labels the spec itself writes verbatim (C9 "Simpan sebagai PDF"): never a 0.3 finding. */
export const SPEC_VERBATIM_LABELS = new Set(['Simpan sebagai PDF']);
/** BUILD_SPEC 0.3: short function words stay lowercase inside Title Case buttons. */
export const FUNCTION_WORDS = new Set(['di', 'ke', 'dari', 'dan', 'dengan', 'atau', 'untuk', 'yang']);
/** BUILD_SPEC 0.3 register: staff and TV copy has no second-person pronoun. */
const SECOND_PERSON = /\b(kamu|anda|kau|engkau|pesananmu|nomormu|saldomu|uangmu|mejamu|antreanmu|aplikasimu|pembayaranmu|kodemu)\b/i;
/** BUILD_SPEC 10.0 honesty rule (C-06): forbidden once a QR was shown for the order. */
const HONESTY = /(tidak|belum) ada saldo (yang )?terpotong/i;
/** BUILD_SPEC 0.1 item 4: the brand that must never appear. */
const FOREIGN_BRAND = /gacoan|hompimpa|mie suit|gobak sodor|sluku bathok|petak umpet|es teklek/i;

export interface Box {
  name: string;
  text: string;
  tag: string;
  role: string;
  cls: string;
  x: number;
  y: number;
  w: number;
  h: number;
  inline: boolean;
  disabled: boolean;
  primaryByClass: boolean;
  filled: boolean;
  bg: string;
  fg: string;
  fontSize: number;
  fontWeight: string;
  radius: string;
  inViewport: boolean;
  /** rendered text lines inside the control (a composite tile has more than one) */
  lines: number;
  /** the part of the hit area that scrolling ancestors let through (used for the 8 px gap check) */
  vis: { x: number; y: number; w: number; h: number };
  /** nearest fixed or sticky ancestor ("page" when none): a toast or a sticky bar floats over the page */
  layer: string;
}

export interface Metrics {
  url: string;
  viewport: { w: number; h: number };
  overflowX: number;
  h1: string[];
  text: string;
  attrText: string[];
  buttons: Box[];
  targets: Box[];
  fonts: Record<string, { family: string; size: number; weight: string; lh: string } | null>;
  smallText: { text: string; size: number }[];
  minTextPx: number;
  inputsUnder16: { name: string; size: number }[];
  colors: { text: Record<string, number>; bg: Record<string, number>; border: Record<string, number> };
  spacing: Record<string, number>;
  radii: Record<string, number>;
  live: { srStatus: boolean; srAlert: boolean };
  theme: { dataTheme: string | null; colorScheme: string; bodyBg: string; htmlBg: string };
  tabular: { text: string; numeric: string }[];
  /** ids used more than once whose duplicate breaks a label[for], aria-labelledby or aria-describedby */
  dupIds: string[];
  /** lines of text inside `customerCopy` regions (customer register allowed on a staff page) */
  customerLines: string[];
  /** in-viewport targets whose centre hits another element (covered by a sticky bar or overlay) */
  occluded: string[];
}

export interface StateIssues {
  dashes: string[];
  bannedCta: string[];
  titleCase: string[];
  kodeBayar: string[];
  secondPerson: string[];
  honesty: string[];
  foreignBrand: string[];
  h1Count: number;
  overflowX: number;
  under44: string[];
  primaryUnder48: string[];
  gapUnder8: string[];
  textUnder12: string[];
  textUnder13: string[];
  inputsUnder16: string[];
  dupIds: string[];
}

export interface StateRecord {
  id: string;
  screen: string;
  title: string;
  surface: Surface;
  url: string;
  viewport: { w: number; h: number };
  screenshot: string;
  aria: string;
  at: string;
  primaries: string[];
  primaryCount: number;
  /** primaries inside the viewport at capture time (Von Restorff: one per view) */
  primariesInViewport: number;
  /** filled with an action colour without .btn-primary (selected chips, tabs, success buttons) */
  filledOthers: string[];
  buttonCount: number;
  buttonLabels: string[];
  h1: string[];
  issues: StateIssues;
  tokenConformance: { textColors: number; bgColors: number; nonToken: Record<string, number> };
  spacingOnScale: number | null;
  radii: Record<string, number>;
  fonts: Metrics['fonts'];
  minTextPx: number;
  theme: Metrics['theme'];
  live: Metrics['live'];
  occluded: string[];
  notes: string[];
}

/** In-page measurement. Self-contained: it runs inside the page. */
function measure(arg: { customerCopy?: string }): Metrics {
  const vw = window.innerWidth;
  const vh = window.innerHeight;
  type R = { x: number; y: number; w: number; h: number };
  const rectOf = (e: Element): R => {
    const r = e.getBoundingClientRect();
    return { x: r.x, y: r.y, w: r.width, h: r.height };
  };
  const intersect = (a: R, b: R): R | null => {
    const x = Math.max(a.x, b.x);
    const y = Math.max(a.y, b.y);
    const r = Math.min(a.x + a.w, b.x + b.w);
    const btm = Math.min(a.y + a.h, b.y + b.h);
    return r > x && btm > y ? { x, y, w: r - x, h: btm - y } : null;
  };
  const union = (a: R, b: R): R => {
    const x = Math.min(a.x, b.x);
    const y = Math.min(a.y, b.y);
    return { x, y, w: Math.max(a.x + a.w, b.x + b.w) - x, h: Math.max(a.y + a.h, b.y + b.h) - y };
  };
  // A control whose ::after or ::before is absolutely positioned (the "stretched link" pattern:
  // the item card name button covers the whole card) is hit-tested on that pseudo-element too.
  const hitArea = (e: Element): R => {
    let area = rectOf(e);
    for (const pseudo of ['::after', '::before']) {
      const ps = getComputedStyle(e, pseudo);
      if (!ps.content || ps.content === 'none' || ps.content === 'normal' || ps.position !== 'absolute') continue;
      let cb = e.parentElement;
      while (cb && cb !== document.body && getComputedStyle(cb).position === 'static') cb = cb.parentElement;
      if (!cb) continue;
      const c = rectOf(cb);
      const px = (v: string) => (/^-?[0-9.]+px$/.test(v) ? parseFloat(v) : null);
      const [t, r, b, l] = [px(ps.top), px(ps.right), px(ps.bottom), px(ps.left)];
      const p = t !== null && r !== null && b !== null && l !== null ? { x: c.x + l, y: c.y + t, w: c.w - l - r, h: c.h - t - b } : c;
      if (p.w > 0 && p.h > 0) area = union(area, p);
    }
    return area;
  };
  // The part of a box that scrolling ancestors (overflow other than visible) let through.
  const clipped = (e: Element, box: R): R | null => {
    let out: R | null = box;
    for (let p = e.parentElement; p && p !== document.body && p !== document.documentElement && out; p = p.parentElement) {
      const s = getComputedStyle(p);
      if (s.overflowX !== 'visible' || s.overflowY !== 'visible') out = intersect(out, rectOf(p));
      if (s.position === 'fixed') break;
    }
    return out;
  };
  const hex = (c: string): string => {
    const m = c.match(/rgba?\(([^)]+)\)/);
    if (!m) return c;
    const p = m[1].split(/[,\s/]+/).filter(Boolean).map(Number);
    const a = p.length > 3 ? p[3] : 1;
    if (a === 0) return 'transparent';
    const h = '#' + p.slice(0, 3).map((n) => Math.round(n).toString(16).padStart(2, '0')).join('').toUpperCase();
    return a < 1 ? `${h}@${Math.round(a * 100) / 100}` : h;
  };
  const shown = (el: Element): boolean => {
    if (!(el instanceof HTMLElement || el instanceof SVGElement)) return false;
    const r = el.getBoundingClientRect();
    if (r.width < 1 || r.height < 1) return false;
    const s = getComputedStyle(el);
    if (s.visibility === 'hidden' || s.display === 'none' || Number(s.opacity) === 0) return false;
    if (s.clip === 'rect(0px, 0px, 0px, 0px)' || s.clipPath === 'inset(50%)') return false;
    if (el.closest('[hidden], [inert], details:not([open]) > :not(summary)')) return false;
    return true;
  };
  const nameOf = (el: Element): string => {
    const aria = el.getAttribute('aria-label');
    if (aria) return aria.trim();
    const by = el.getAttribute('aria-labelledby');
    if (by) return by.split(/\s+/).map((id) => document.getElementById(id)?.textContent?.trim() ?? '').join(' ').trim();
    if (el instanceof HTMLInputElement && el.labels && el.labels.length) return el.labels[0].innerText.trim();
    if (el instanceof HTMLInputElement && (el.type === 'submit' || el.type === 'button')) return el.value;
    return ((el as HTMLElement).innerText ?? el.textContent ?? '').replace(/\s+/g, ' ').trim();
  };
  const ACTION_BG = new Set(['#C2410C', '#26345E', '#16845B', '#047857', '#C7D2FE', '#34D399', '#1D4ED8']);
  const layers = new Map<Element, string>();
  const layerOf = (e: Element): string => {
    for (let p: Element | null = e; p && p !== document.body; p = p.parentElement) {
      const pos = getComputedStyle(p).position;
      if (pos === 'fixed' || pos === 'sticky') {
        if (!layers.has(p)) layers.set(p, `${p.tagName.toLowerCase()}#${layers.size + 1}`);
        return layers.get(p)!;
      }
    }
    return 'page';
  };
  const boxOf = (el: Element, target: Element, area: R): Omit<Box, 'vis' | 'layer'> => {
    const t = target as HTMLElement;
    const r = { x: area.x, y: area.y, width: area.w, height: area.h, bottom: area.y + area.h, top: area.y, right: area.x + area.w, left: area.x };
    const s = getComputedStyle(t);
    const bg = hex(s.backgroundColor);
    const parentBlock = el.closest('p, li, dd, td, label, span.hint');
    const ownText = (el.textContent ?? '').trim();
    const inline =
      el.tagName === 'A' &&
      !!parentBlock &&
      !/\bbtn\b/.test(el.className.toString()) &&
      (parentBlock.textContent ?? '').trim().length > ownText.length + 3;
    return {
      name: nameOf(el),
      text: ((el as HTMLElement).innerText ?? '').replace(/\s+/g, ' ').trim(),
      tag: el.tagName.toLowerCase(),
      role: el.getAttribute('role') ?? '',
      cls: el.getAttribute('class') ?? '',
      x: Math.round(r.x),
      y: Math.round(r.y),
      w: Math.round(r.width * 10) / 10,
      h: Math.round(r.height * 10) / 10,
      inline,
      disabled: (el as HTMLButtonElement).disabled === true || el.getAttribute('aria-disabled') === 'true',
      primaryByClass: /\bbtn-primary\b/.test(el.getAttribute('class') ?? ''),
      filled: ACTION_BG.has(bg),
      bg,
      fg: hex(s.color),
      fontSize: parseFloat(s.fontSize),
      fontWeight: s.fontWeight,
      radius: s.borderTopLeftRadius,
      inViewport: r.bottom > 0 && r.top < vh && r.right > 0 && r.left < vw,
      lines: ((el as HTMLElement).innerText ?? '').split('\n').filter((l) => l.trim()).length,
    };
  };
  const all = Array.from(document.querySelectorAll('body *'));
  const buttons: Box[] = [];
  const targets: Box[] = [];
  const occluded: string[] = [];
  const seen = new Set<Element>();
  // with a modal dialog open, the rest of the page is inert: measure the dialog only
  const scope: ParentNode = document.querySelector('dialog:modal') ?? document;
  const interactive = scope.querySelectorAll(
    'a[href], button, input:not([type=hidden]), select, textarea, summary, [role=button], [role=tab], [role=switch], [role=radio], [role=checkbox], [role=link]',
  );
  for (const el of Array.from(interactive)) {
    let target: Element = el;
    if (el instanceof HTMLInputElement && (el.type === 'radio' || el.type === 'checkbox') && el.labels && el.labels.length) {
      // the label is part of the target (activation behaviour), so the larger box counts
      const r = el.getBoundingClientRect();
      const l = el.labels[0].getBoundingClientRect();
      if (l.width * l.height > r.width * r.height) target = el.labels[0];
    }
    if (seen.has(target)) continue;
    seen.add(target);
    if (!shown(target)) continue;
    // hit area (stretched pseudo-element included), then what scrolling ancestors let through
    const own = target === el ? hitArea(el) : rectOf(target);
    const visible = clipped(target, own);
    if (!visible) continue;
    // in the viewport, the centre of the visible part must hit the control itself
    const vis = intersect(visible, { x: 0, y: 0, w: vw, h: vh });
    if (vis) {
      const hit = document.elementFromPoint(vis.x + vis.w / 2, vis.y + vis.h / 2);
      if (hit && !(el.contains(hit) || target.contains(hit) || hit.contains(el))) {
        const primary = /\bbtn-primary\b/.test(el.getAttribute('class') ?? '') ? '[primary] ' : '';
        occluded.push(`${primary}${el.tagName.toLowerCase()} "${nameOf(el).slice(0, 40)}" under ${hit.tagName.toLowerCase()}.${(hit.getAttribute('class') ?? '').split(' ')[0]}`);
        continue;
      }
    }
    const box = { ...boxOf(el, target, own), layer: layerOf(target), vis: { x: Math.round(visible.x), y: Math.round(visible.y), w: Math.round(visible.w * 10) / 10, h: Math.round(visible.h * 10) / 10 } };
    targets.push(box);
    const isButton =
      el.tagName === 'BUTTON' ||
      el.getAttribute('role') === 'button' ||
      (el instanceof HTMLInputElement && (el.type === 'submit' || el.type === 'button')) ||
      (el.tagName === 'A' && /\bbtn\b/.test(el.getAttribute('class') ?? ''));
    if (isButton) buttons.push(box);
  }
  const fontOf = (sel: string) => {
    const el = Array.from(document.querySelectorAll(sel)).find(shown) as HTMLElement | undefined;
    if (!el) return null;
    const s = getComputedStyle(el);
    return { family: s.fontFamily, size: parseFloat(s.fontSize), weight: s.fontWeight, lh: s.lineHeight };
  };
  const smallText: { text: string; size: number }[] = [];
  let minTextPx = 999;
  const colors = { text: {} as Record<string, number>, bg: {} as Record<string, number>, border: {} as Record<string, number> };
  const spacing: Record<string, number> = {};
  const radii: Record<string, number> = {};
  const bump = (o: Record<string, number>, k: string) => (o[k] = (o[k] ?? 0) + 1);
  const tabular: { text: string; numeric: string }[] = [];
  let count = 0;
  for (const el of all) {
    if (count > 2500) break;
    if (!shown(el)) continue;
    count++;
    const s = getComputedStyle(el);
    const hasText = Array.from(el.childNodes).some((n) => n.nodeType === 3 && (n.textContent ?? '').trim().length > 0);
    if (hasText) {
      const size = parseFloat(s.fontSize);
      const txt = (el.textContent ?? '').replace(/\s+/g, ' ').trim().slice(0, 60);
      if (size < minTextPx) minTextPx = size;
      if (size < 13) smallText.push({ text: txt, size });
      bump(colors.text, hex(s.color));
      if (/Rp\s?\d|^\d{1,2}[:.]\d{2}$/.test(txt) && tabular.length < 40) tabular.push({ text: txt, numeric: s.fontVariantNumeric });
    }
    const bg = hex(s.backgroundColor);
    if (bg !== 'transparent') bump(colors.bg, bg);
    if (s.borderTopStyle !== 'none' && parseFloat(s.borderTopWidth) > 0) bump(colors.border, hex(s.borderTopColor));
    for (const p of ['paddingTop', 'paddingRight', 'paddingBottom', 'paddingLeft', 'rowGap', 'columnGap'] as const) {
      const v = s[p];
      if (!v || v === 'normal' || v === 'auto') continue;
      const n = Math.round(parseFloat(v) * 2) / 2;
      if (n > 0 && n < 200) bump(spacing, String(n));
    }
    if (s.borderTopLeftRadius !== '0px' && (bg !== 'transparent' || s.borderTopStyle !== 'none')) bump(radii, s.borderTopLeftRadius);
  }
  const inputsUnder16: { name: string; size: number }[] = [];
  for (const el of Array.from(document.querySelectorAll('input:not([type=hidden]):not([type=radio]):not([type=checkbox]), select, textarea'))) {
    if (!shown(el)) continue;
    const size = parseFloat(getComputedStyle(el).fontSize);
    if (size < 16) inputsUnder16.push({ name: nameOf(el), size });
  }
  const attrText: string[] = [];
  for (const el of Array.from(document.querySelectorAll('[aria-label], [title], [placeholder], img[alt]'))) {
    for (const a of ['aria-label', 'title', 'placeholder', 'alt']) {
      const v = el.getAttribute(a);
      if (v && v.trim()) attrText.push(v.trim());
    }
  }
  // duplicate ids that a label[for], aria-labelledby or aria-describedby points at: the
  // association lands on the first element only (WCAG 1.3.1, 4.1.2)
  const idCount = new Map<string, number>();
  for (const e of Array.from(document.querySelectorAll('[id]'))) idCount.set(e.id, (idCount.get(e.id) ?? 0) + 1);
  const referenced = new Set<string>();
  for (const l of Array.from(document.querySelectorAll('label[for]'))) referenced.add(l.getAttribute('for') ?? '');
  for (const e of Array.from(document.querySelectorAll('[aria-labelledby], [aria-describedby]'))) {
    for (const a of ['aria-labelledby', 'aria-describedby']) for (const id of (e.getAttribute(a) ?? '').split(/\s+/)) if (id) referenced.add(id);
  }
  const dupIds = Array.from(idCount)
    .filter(([id, n]) => n > 1 && referenced.has(id))
    .map(([id, n]) => `${id} x${n}`)
    .slice(0, 30);
  const customerLines = arg.customerCopy
    ? Array.from(document.querySelectorAll(arg.customerCopy)).flatMap((e) => ((e as HTMLElement).innerText ?? '').split('\n').map((l) => l.trim()).filter(Boolean))
    : [];
  const html = document.documentElement;
  return {
    url: location.href,
    viewport: { w: vw, h: vh },
    overflowX: Math.max(0, html.scrollWidth - html.clientWidth),
    // an h1 counts when it is in the accessibility tree, visually hidden (sr-only) or not
    h1: Array.from(document.querySelectorAll('h1'))
      .filter((h) => h.getClientRects().length > 0 && getComputedStyle(h).visibility !== 'hidden' && !h.closest('[hidden], [aria-hidden="true"]'))
      .map((h) => (h.textContent ?? '').replace(/\s+/g, ' ').trim()),
    text: document.body.innerText,
    attrText,
    buttons,
    targets,
    fonts: {
      h1: fontOf('h1'),
      h2: fontOf('h2'),
      body: fontOf('main p, p'),
      button: fontOf('.btn-primary, button'),
      input: fontOf('input:not([type=hidden]):not([type=radio]):not([type=checkbox])'),
    },
    smallText: smallText.slice(0, 30),
    minTextPx: minTextPx === 999 ? 0 : minTextPx,
    inputsUnder16,
    colors,
    spacing,
    radii,
    live: { srStatus: !!document.getElementById('sr-status'), srAlert: !!document.getElementById('sr-alert') },
    theme: {
      dataTheme: html.getAttribute('data-theme') ?? document.body.getAttribute('data-theme'),
      colorScheme: getComputedStyle(html).colorScheme,
      bodyBg: hex(getComputedStyle(document.body).backgroundColor),
      htmlBg: hex(getComputedStyle(html).backgroundColor),
    },
    tabular,
    dupIds,
    customerLines,
    occluded: occluded.slice(0, 30),
  };
}

/** Title Case per BUILD_SPEC 0.3: capitalised words, lowercase function words after the first. */
export function titleCaseProblem(label: string): string | null {
  const words = label.replace(/[·•|]/g, ' ').split(/\s+/).filter(Boolean);
  for (let i = 0; i < words.length; i++) {
    const core = words[i].replace(/^[("'[“]+|[)"'\].,:;!?”]+$/g, '');
    if (!core) continue;
    // a unit after a number is content, not a label word: "2 item", "(1 Habis)", "15 menit"
    if (i > 0 && /^\(?[0-9][0-9.,]*$/.test(words[i - 1])) continue;
    if (/^[0-9+\-]/.test(core) || /^Rp/.test(core)) continue;
    if (/^[A-Z0-9-]+$/.test(core)) continue;
    const lower = core.toLowerCase();
    if (i > 0 && FUNCTION_WORDS.has(lower)) {
      if (core !== lower) return `function word "${core}" should be lowercase`;
      continue;
    }
    if (core[0] !== core[0].toUpperCase()) return `"${core}" is not capitalised`;
  }
  return null;
}

function analyse(m: Metrics, surface: Surface, opts: { qrShown?: boolean }): StateIssues {
  const lines = [...m.text.split('\n'), ...m.attrText].map((l) => l.trim()).filter(Boolean);
  const visibleButtons = m.buttons.filter((b) => b.text.length > 0);
  const issues: StateIssues = {
    dashes: lines.filter((l) => /[—–]/.test(l)),
    bannedCta: visibleButtons.filter((b) => BANNED_CTA.includes(b.text.toLowerCase())).map((b) => b.text),
    titleCase: [],
    kodeBayar: lines.filter((l) => /kode bayar/i.test(l)),
    secondPerson: surface === 'customer' ? [] : lines.filter((l) => SECOND_PERSON.test(l) && !m.customerLines.includes(l)),
    honesty: opts.qrShown ? lines.filter((l) => HONESTY.test(l)) : [],
    foreignBrand: lines.filter((l) => FOREIGN_BRAND.test(l)),
    h1Count: m.h1.length,
    overflowX: m.overflowX,
    under44: [],
    primaryUnder48: [],
    gapUnder8: [],
    textUnder12: m.smallText.filter((t) => t.size < 12).map((t) => `${t.size}px "${t.text}"`),
    textUnder13: m.smallText.map((t) => `${t.size}px "${t.text}"`),
    inputsUnder16: surface === 'customer' ? m.inputsUnder16.map((i) => `${i.size}px ${i.name}`) : [],
    dupIds: m.dupIds,
  };
  const seenLabels = new Set<string>();
  for (const b of visibleButtons) {
    // the PIN pad digits and single symbols are not words; a multi-line tile is content, not a label
    if (/^[0-9]$/.test(b.text) || seenLabels.has(b.text) || b.lines > 1 || SPEC_VERBATIM_LABELS.has(b.text)) continue;
    seenLabels.add(b.text);
    const problem = titleCaseProblem(b.text);
    if (problem) issues.titleCase.push(`${b.text}: ${problem}`);
  }
  const touch = m.targets.filter((t) => !t.inline && t.inViewport !== undefined);
  for (const t of touch) {
    const min = Math.min(t.w, t.h);
    const label = `${t.tag}${t.role ? `[${t.role}]` : ''} "${(t.name || t.text).slice(0, 40)}" ${t.w}x${t.h}`;
    if (min < 44 && !t.disabled) issues.under44.push(label);
    if (t.primaryByClass && t.h < 48 && !t.disabled) issues.primaryUnder48.push(label);
  }
  // 8 px gap between adjacent small targets (DESIGN 4.2): only pairs where one is under 48 px
  const small = touch.filter((t) => Math.min(t.w, t.h) < 48);
  for (let i = 0; i < small.length; i++) {
    for (let j = 0; j < touch.length; j++) {
      const a = small[i].vis;
      const b = touch[j].vis;
      if (small[i] === touch[j] || small[i].layer !== touch[j].layer) continue;
      const dx = Math.max(0, Math.max(a.x, b.x) - Math.min(a.x + a.w, b.x + b.w));
      const dy = Math.max(0, Math.max(a.y, b.y) - Math.min(a.y + a.h, b.y + b.h));
      const overlapping = dx === 0 && dy === 0;
      const gap = Math.max(dx, dy);
      // 1 px tolerance for sub-pixel layout (rem and flex rounding): 7.6 px counts as 8 px
      if (!overlapping && gap < 7 && (dx === 0 || dy === 0)) {
        const key = `"${(small[i].name || small[i].text).slice(0, 24)}" to "${(touch[j].name || touch[j].text).slice(0, 24)}" ${Math.round(gap * 10) / 10}px`;
        if (!issues.gapUnder8.includes(key) && issues.gapUnder8.length < 20) issues.gapUnder8.push(key);
      }
    }
  }
  return issues;
}

function conformance(m: Metrics) {
  const tally = (o: Record<string, number>) => {
    let ok = 0;
    let all = 0;
    const off: Record<string, number> = {};
    for (const [k, n] of Object.entries(o)) {
      const base = k.split('@')[0];
      all += n;
      if (TOKENS.has(base)) ok += n;
      else off[k] = (off[k] ?? 0) + n;
    }
    return { share: all ? Math.round((ok / all) * 1000) / 10 : 100, off };
  };
  const t = tally(m.colors.text);
  const b = tally(m.colors.bg);
  return { textColors: t.share, bgColors: b.share, nonToken: { ...t.off, ...b.off } };
}

function spacingShare(m: Metrics): number | null {
  let ok = 0;
  let all = 0;
  for (const [k, n] of Object.entries(m.spacing)) {
    all += n;
    if (SPACING_SCALE.has(Number(k))) ok += n;
  }
  return all ? Math.round((ok / all) * 1000) / 10 : null;
}

const records: StateRecord[] = [];

export interface CaptureOptions {
  /** BUILD_SPEC 10 screen id, e.g. "C4". */
  screen: string;
  title: string;
  surface: Surface;
  /** A QR was already shown for this order (honesty rule C-06 applies). */
  qrShown?: boolean;
  fullPage?: boolean;
  notes?: string[];
  /** CSS selector of customer-facing copy on a staff page (printed table cards): customer register */
  customerCopy?: string;
}

/** Screenshot, aria snapshot and metrics of one state; writes `state-<id>.json`. */
export async function captureState(page: Page, id: string, opts: CaptureOptions): Promise<StateRecord> {
  await page.waitForTimeout(150);
  const shot = await snap(page, GROUP, id, { fullPage: opts.fullPage ?? false });
  const aria = await page.locator('body').ariaSnapshot({ timeout: 10_000 }).catch((e) => `aria snapshot failed: ${e}`);
  const ariaFile = await saveText(GROUP, `${id}.aria`, aria, 'txt');
  const m = await page.evaluate(measure, { customerCopy: opts.customerCopy });
  const issues = analyse(m, opts.surface, { qrShown: opts.qrShown });
  const primaries = m.buttons.filter((b) => b.primaryByClass && !b.disabled);
  const filled = m.buttons.filter((b) => !b.primaryByClass && b.filled && !b.disabled);
  const record: StateRecord = {
    id,
    screen: opts.screen,
    title: opts.title,
    surface: opts.surface,
    url: m.url.replace(/\/(q|pesanan|r)\/[A-Za-z0-9_-]{10,}/, '/$1/{token}'),
    viewport: m.viewport,
    screenshot: path.relative(EVIDENCE_ROOT, shot),
    aria: path.relative(EVIDENCE_ROOT, ariaFile),
    at: new Date().toISOString(),
    primaries: primaries.map((b) => `${b.text || b.name}${b.disabled ? ' (disabled)' : ''} ${b.w}x${b.h}`),
    primaryCount: primaries.length,
    primariesInViewport: primaries.filter((b) => b.inViewport && b.filled).length,
    filledOthers: filled.map((b) => `${b.text || b.name} ${b.w}x${b.h} ${b.bg}`),
    buttonCount: m.buttons.length,
    buttonLabels: m.buttons.map((b) => b.text || `[${b.name}]`).slice(0, 80),
    h1: m.h1,
    issues,
    tokenConformance: conformance(m),
    spacingOnScale: opts.surface === 'tv' ? null : spacingShare(m),
    radii: m.radii,
    fonts: m.fonts,
    minTextPx: m.minTextPx,
    theme: m.theme,
    live: m.live,
    occluded: m.occluded,
    notes: opts.notes ?? [],
  };
  records.push(record);
  await saveJson(GROUP, `state-${id}`, { ...record, metrics: { ...m, text: m.text.slice(0, 6000) } });
  return record;
}

/** Visible text of the page, whitespace collapsed (for copy assertions). */
export async function visibleText(page: Page): Promise<string> {
  return (await page.evaluate(() => document.body.innerText)).replace(/\s+/g, ' ');
}

export interface Timing {
  id: string;
  what: string;
  ms: number;
  method: string;
  budgetMs: number;
}
const timings: Timing[] = [];

/**
 * Doherty: arm an in-page timer, then click `target` with a real (trusted) Playwright click, and
 * wait (MutationObserver plus animation frames) until an element matching `done.selector` is
 * shown and, when given, contains `done.text` or has `done.value`. The time runs from the first
 * input event of the click (pointerdown, mousedown or click) to the DOM change, in
 * `performance.now()` of the page, so Playwright's own round trips are not counted.
 */
export async function timeInPage(
  page: Page,
  id: string,
  what: string,
  target: Locator,
  done: { selector: string; text?: string; value?: string; gone?: boolean },
  budgetMs = 400,
): Promise<Timing> {
  await target.scrollIntoViewIfNeeded();
  await page.evaluate((d) => {
    const w = window as unknown as { __hciDone?: Promise<number> };
    const ok = (): boolean => {
      const list = Array.from(document.querySelectorAll(d.selector)).filter((e) => {
        const r = e.getBoundingClientRect();
        return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility !== 'hidden';
      });
      if (d.gone) return list.length === 0;
      return list.some(
        (e) =>
          (!d.text || (e.textContent ?? '').replace(/\s+/g, ' ').includes(d.text)) &&
          (d.value === undefined || (e as HTMLInputElement).value === d.value),
      );
    };
    if (ok()) throw new Error(`done condition already true before the action: ${d.selector} ${d.text ?? d.value ?? ''}`);
    const types = ['pointerdown', 'mousedown', 'touchstart', 'click', 'keydown'];
    w.__hciDone = new Promise<number>((resolve, reject) => {
      let t0 = 0;
      let finished = false;
      const start = () => {
        if (!t0) t0 = performance.now();
      };
      const stop = () => {
        finished = true;
        obs.disconnect();
        for (const t of types) window.removeEventListener(t, start, true);
      };
      const check = () => {
        if (finished || !t0) return;
        if (ok()) {
          const ms = performance.now() - t0;
          stop();
          resolve(ms);
        } else if (performance.now() - t0 > 8000) {
          stop();
          reject(new Error(`not done 8 s after the click: ${d.selector} ${d.text ?? d.value ?? ''}`));
        }
      };
      const obs = new MutationObserver(check);
      obs.observe(document.documentElement, { subtree: true, childList: true, attributes: true, characterData: true });
      for (const t of types) window.addEventListener(t, start, true);
      const frame = () => {
        if (finished) return;
        check();
        if (!finished) requestAnimationFrame(frame);
      };
      requestAnimationFrame(frame);
    });
  }, done);
  await target.click();
  const ms = await page.evaluate(() => (window as unknown as { __hciDone: Promise<number> }).__hciDone);
  const t: Timing = { id, what, ms: Math.round(ms * 10) / 10, method: 'trusted click; in-page time from the first input event to the DOM change', budgetMs };
  timings.push(t);
  return t;
}

/** Doherty for a step that navigates: wall time in the test process from the action to `done`. */
export async function timeWall(id: string, what: string, act: () => Promise<unknown>, done: () => Promise<unknown>, budgetMs = 400): Promise<Timing> {
  const t0 = performance.now();
  await act();
  await done();
  const t: Timing = { id, what, ms: Math.round((performance.now() - t0) * 10) / 10, method: 'test-process wall time (includes Playwright round trips)', budgetMs };
  timings.push(t);
  return t;
}

export interface NetEntry {
  method: string;
  path: string;
  status: number;
  ms: number;
}
const network: NetEntry[] = [];

/** Keeps method, route (tokens masked), status and duration of every `/api/` call of the page. */
export function recordNetwork(page: Page): void {
  page.on('requestfinished', async (req) => {
    const url = new URL(req.url());
    if (!url.pathname.startsWith('/api/') || url.pathname.endsWith('/events')) return;
    const res = await req.response().catch(() => null);
    const t = req.timing();
    network.push({
      method: req.method(),
      path: url.pathname.replace(/\/[A-Za-z0-9_-]{16,}(?=\/|$)/g, '/{id}').replace(/\/[0-9a-f-]{36}(?=\/|$)/g, '/{id}'),
      status: res?.status() ?? 0,
      ms: Math.round((t.responseEnd > 0 ? t.responseEnd : 0) * 10) / 10,
    });
  });
}

/** Writes what this worker measured; the summary merges every worker's files. */
export async function flushMeasures(tag: string): Promise<void> {
  if (timings.length) await saveJson(GROUP, `timings-${tag}`, timings);
  if (network.length) await saveJson(GROUP, `network-${tag}`, network);
  timings.length = 0;
  network.length = 0;
}

/** Merges every `state-*.json`, `timings-*.json` and `network-*.json` of evidence/hci. */
export function writeSummary(): string {
  const dir = path.join(EVIDENCE_ROOT, GROUP);
  const files = fs.readdirSync(dir);
  const states = files
    .filter((f) => f.startsWith('state-') && f.endsWith('.json'))
    .map((f) => JSON.parse(fs.readFileSync(path.join(dir, f), 'utf8')) as StateRecord & { metrics?: unknown })
    .map(({ metrics: _m, ...rest }) => rest)
    .sort((a, b) => a.id.localeCompare(b.id));
  const timingsAll = files
    .filter((f) => f.startsWith('timings-') && f.endsWith('.json'))
    .flatMap((f) => JSON.parse(fs.readFileSync(path.join(dir, f), 'utf8')) as Timing[]);
  const net = files
    .filter((f) => f.startsWith('network-') && f.endsWith('.json'))
    .flatMap((f) => JSON.parse(fs.readFileSync(path.join(dir, f), 'utf8')) as NetEntry[]);
  const byRoute: Record<string, number[]> = {};
  for (const n of net) (byRoute[`${n.method} ${n.path}`] ??= []).push(n.ms);
  const pct = (a: number[], p: number) => {
    const s = [...a].sort((x, y) => x - y);
    return s[Math.min(s.length - 1, Math.ceil((p / 100) * s.length) - 1)];
  };
  const routes = Object.fromEntries(
    Object.entries(byRoute).map(([k, v]) => [k, { n: v.length, p50: pct(v, 50), p95: pct(v, 95), max: Math.max(...v) }]),
  );
  const file = path.join(dir, 'walkthrough-summary.json');
  fs.writeFileSync(file, `${JSON.stringify({ generatedAt: new Date().toISOString(), states, timings: timingsAll, routes }, null, 2)}\n`);
  return file;
}

export function capturedRecords(): readonly StateRecord[] {
  return records;
}
