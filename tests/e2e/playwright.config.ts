/**
 * Playwright configuration for WP-QA (BUILD_SPEC 12.9 and 13).
 *
 * - Installed Google Chrome (`channel: 'chrome'`), headless; one worker; retries 0 (a failure is
 *   recorded with its first-failure trace, never retried away); `test.only` is refused.
 * - Projects are the 13.2 devices. `*.phone.spec.ts`, `*.kitchen.spec.ts` and `*.tv.spec.ts` run
 *   with that device as the default `page`; every other spec runs in `cashier`. Any test can open
 *   the other devices as extra contexts with `openDevice()` (support/devices.ts).
 * - Results go to `results/<PM_RESULTS_ID or port-PM_PORT>/` so agents on different ports never
 *   clear each other's reports: `report.json`, `html/`, `artifacts/` (traces, screenshots).
 */
import * as path from 'node:path';
import { defineConfig } from '@playwright/test';
import { deviceOptions } from './support/devices';

const port = process.env.PM_PORT;
const runId = process.env.PM_RESULTS_ID || (port ? `port-${port}` : 'no-port');
const results = path.join(__dirname, 'results', runId);

export default defineConfig({
  testDir: './specs',
  outputDir: path.join(results, 'artifacts'),
  fullyParallel: false,
  workers: 1,
  retries: 0,
  forbidOnly: true,
  // clock-driven scenarios (5 s holds, 16 min idle lock in steps, 40 s network block) fit easily
  timeout: 240_000,
  expect: { timeout: 15_000 },
  reporter: [
    ['list'],
    ['json', { outputFile: path.join(results, 'report.json') }],
    ['html', { outputFolder: path.join(results, 'html'), open: 'never' }],
    ['./support/evidence-reporter.ts'],
  ],
  use: {
    channel: 'chrome',
    headless: true,
    baseURL: port ? `http://127.0.0.1:${port}` : undefined,
    trace: 'retain-on-failure',
    screenshot: 'only-on-failure',
    video: 'off',
    actionTimeout: 15_000,
    navigationTimeout: 30_000,
  },
  projects: [
    {
      name: 'cashier',
      testMatch: /.*\.spec\.ts$/,
      testIgnore: /\.(phone|kitchen|tv)\.spec\.ts$/,
      use: deviceOptions('cashier'),
    },
    { name: 'phone', testMatch: /.*\.phone\.spec\.ts$/, use: deviceOptions('phone') },
    { name: 'kitchen', testMatch: /.*\.kitchen\.spec\.ts$/, use: deviceOptions('kitchen') },
    { name: 'tv', testMatch: /.*\.tv\.spec\.ts$/, use: deviceOptions('tv') },
  ],
});
