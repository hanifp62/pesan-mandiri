/**
 * axe-core through Playwright (BUILD_SPEC 13.4: zero serious or critical violations on every
 * page and major state). Tags: WCAG 2.2 AA, the 10.0 accessibility baseline, as used by the
 * ui-contract axe runs (`wcag2a`, `wcag2aa`, `wcag21a`, `wcag21aa`, `wcag22aa`).
 *
 * Run it while the page clock is flowing (not after `clock.pauseAt`): axe uses timers.
 */
import { AxeBuilder } from '@axe-core/playwright';
import type { Page } from '@playwright/test';
import type { AxeResults } from 'axe-core';

export const AXE_TAGS: readonly string[] = Object.freeze(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa']);

export interface AxeOptions {
  /** CSS selectors to limit the scan to. */
  include?: string[];
  /** CSS selectors to leave out (say why in the test). */
  exclude?: string[];
  /** Rule ids to switch off (say why in the test). */
  disableRules?: string[];
}

/** One serious or critical violation, trimmed for reports and assertion messages. */
export interface BlockingViolation {
  id: string;
  impact: 'serious' | 'critical';
  help: string;
  helpUrl: string;
  nodes: Array<{ target: string; html: string; failureSummary: string }>;
}

export interface AxeReport {
  url: string;
  /** Serious and critical violations only. */
  blocking: BlockingViolation[];
  /** The full axe result (all impacts, passes, incomplete). */
  results: AxeResults;
}

/** Runs axe on the page with {@link AXE_TAGS}; returns the full result and the blocking subset. */
export async function runAxe(page: Page, options: AxeOptions = {}): Promise<AxeReport> {
  let builder = new AxeBuilder({ page }).withTags([...AXE_TAGS]);
  for (const selector of options.include ?? []) builder = builder.include(selector);
  for (const selector of options.exclude ?? []) builder = builder.exclude(selector);
  if (options.disableRules?.length) builder = builder.disableRules(options.disableRules);
  const results = await builder.analyze();
  const blocking: BlockingViolation[] = [];
  for (const v of results.violations) {
    if (v.impact !== 'serious' && v.impact !== 'critical') continue;
    blocking.push({
      id: v.id,
      impact: v.impact,
      help: v.help,
      helpUrl: v.helpUrl,
      nodes: v.nodes.map((n) => ({
        target: n.target.map((t) => (Array.isArray(t) ? t.join(' >>> ') : String(t))).join(' | '),
        html: n.html,
        failureSummary: n.failureSummary ?? '',
      })),
    });
  }
  return { url: page.url(), blocking, results };
}

/** The serious and critical violations of the page (13.4), `[]` when there are none. */
export async function axeViolations(page: Page, options: AxeOptions = {}): Promise<BlockingViolation[]> {
  return (await runAxe(page, options)).blocking;
}

/** A readable list for an assertion message: `expect(v, formatViolations(v)).toEqual([])`. */
export function formatViolations(violations: BlockingViolation[]): string {
  if (!violations.length) return 'no serious or critical axe violations';
  return violations
    .map((v) => `${v.impact} ${v.id}: ${v.help} (${v.helpUrl})\n${v.nodes.map((n) => `  - ${n.target}: ${n.failureSummary.replace(/\s+/g, ' ')}`).join('\n')}`)
    .join('\n');
}
