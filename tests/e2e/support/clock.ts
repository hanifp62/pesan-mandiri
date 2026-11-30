/**
 * Moves the server business clock (`POST /_test/advance-clock`) and Playwright's fake browser
 * clocks together (BUILD_SPEC 13.2 idle lock: "advance the browser clock (Playwright
 * `page.clock`) and the server clock together by 16 min so the background re-holds really run").
 *
 * In `POS_ENV=test` the server clock follows the wall clock plus every advance
 * (`crates/pos-server/src/jobs.rs`); an installed page clock also keeps flowing in real time,
 * so both stay in step between advances.
 */
import type { BrowserContext, Page } from '@playwright/test';
import type { ClockAdvance, PmApi } from './api';

/** A page or a context; the fake clock belongs to the context (`page.clock === context.clock`). */
export type ClockTarget = Page | BrowserContext;

const installed = new WeakSet<BrowserContext>();

function contextOf(target: ClockTarget): BrowserContext {
  return 'newPage' in target ? target : target.context();
}

/** Milliseconds of a {@link ClockAdvance}. */
export function advanceMs(by: ClockAdvance): number {
  return 'minutes' in by ? by.minutes * 60_000 : by.ms;
}

/**
 * Installs the fake clock on the target's context at the server's business time (or `time`).
 * Call it before `page.goto`, so every page timer is a fake one. Returns the start time.
 */
export async function installClock(target: ClockTarget, api: PmApi, options: { time?: number } = {}): Promise<number> {
  const context = contextOf(target);
  const time = options.time ?? (await api.serverNow());
  await context.clock.install({ time });
  installed.add(context);
  return time;
}

export interface AdvanceOptions {
  /** Step size; each step moves the server first, then every target clock. Default 60 000 (1 min). */
  stepMs?: number;
  /** `runFor` fires every timer due in the step (default); `fastForward` fires each due timer at most once (closed laptop lid). */
  mode?: 'runFor' | 'fastForward';
  /** Real-time pause after each step so requests started by page timers reach the server. Default 250 ms. */
  settleMs?: number;
  /** Run the default `/_test/run-jobs` cycle after each step. Default false. */
  runJobs?: boolean;
}

/**
 * Advances the server clock and the clocks of `targets` (installed with {@link installClock})
 * by `by`, in steps. `targets` may be empty to move only the server.
 */
export async function advanceClocks(
  api: PmApi,
  targets: ClockTarget[],
  by: ClockAdvance,
  options: AdvanceOptions = {},
): Promise<void> {
  const total = advanceMs(by);
  const step = options.stepMs ?? 60_000;
  const settleMs = options.settleMs ?? 250;
  if (!Number.isInteger(total) || total < 0) throw new Error(`advance must be a whole number of ms >= 0, got ${total}`);
  if (!Number.isInteger(step) || step <= 0) throw new Error(`stepMs must be a positive whole number, got ${step}`);
  const contexts = [...new Set(targets.map(contextOf))];
  for (const context of contexts) {
    if (!installed.has(context)) throw new Error('call installClock(page, api) before page.goto for every clock target');
  }
  for (let done = 0; done < total; ) {
    const ms = Math.min(step, total - done);
    await api.advanceClock({ ms });
    for (const context of contexts) {
      if (options.mode === 'fastForward') await context.clock.fastForward(ms);
      else await context.clock.runFor(ms);
    }
    if (options.runJobs) await api.runJobs();
    if (settleMs > 0) await new Promise<void>((resolve) => setTimeout(resolve, settleMs));
    done += ms;
  }
}
