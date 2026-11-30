/**
 * Evidence for `tests/e2e/REPORT.md` (BUILD_SPEC 12.9): files under
 * `tests/e2e/evidence/<group>/`. Screenshots are JPEG at quality 70 unless a check needs exact
 * pixels (`{ png: true }`). Inside a test every file is also attached to the Playwright report.
 * First-failure traces are copied by `evidence-reporter.ts`, not here.
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { test } from '@playwright/test';
import type { Locator, Page, TestInfo } from '@playwright/test';

export const EVIDENCE_ROOT = path.resolve(__dirname, '..', 'evidence');

const SAFE_NAME = /^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$/;

function checkName(kind: string, value: string): void {
  if (!SAFE_NAME.test(value)) {
    throw new Error(`${kind} ${JSON.stringify(value)} must match ${SAFE_NAME} (no slashes, no leading dot)`);
  }
}

/** `tests/e2e/evidence/<group>`, created when missing. */
export function evidenceDir(group: string): string {
  checkName('evidence group', group);
  const dir = path.join(EVIDENCE_ROOT, group);
  fs.mkdirSync(dir, { recursive: true });
  return dir;
}

/** `tests/e2e/evidence/<group>/<name>`; `name` includes the extension. */
export function evidencePath(group: string, name: string): string {
  checkName('evidence file', name);
  return path.join(evidenceDir(group), name);
}

async function attach(file: string, contentType: string): Promise<void> {
  let info: TestInfo;
  try {
    info = test.info();
  } catch {
    return; // not inside a test or hook
  }
  await info.attach(path.basename(file), { path: file, contentType });
}

export interface SnapOptions {
  /** Exact pixels: PNG instead of JPEG quality 70. */
  png?: boolean;
  fullPage?: boolean;
  /** Screenshot only this element. */
  locator?: Locator;
}

/** Screenshot to `evidence/<group>/<name>.jpg` (or `.png`); returns the path. */
export async function snap(page: Page, group: string, name: string, options: SnapOptions = {}): Promise<string> {
  const file = evidencePath(group, `${name}.${options.png ? 'png' : 'jpg'}`);
  const shot = options.png ? ({ type: 'png' } as const) : ({ type: 'jpeg', quality: 70 } as const);
  if (options.locator) await options.locator.screenshot({ path: file, ...shot });
  else await page.screenshot({ path: file, fullPage: options.fullPage ?? false, ...shot });
  await attach(file, options.png ? 'image/png' : 'image/jpeg');
  return file;
}

/** Writes `evidence/<group>/<name>.json` (pretty JSON); returns the path. */
export async function saveJson(group: string, name: string, data: unknown): Promise<string> {
  const file = evidencePath(group, `${name}.json`);
  fs.writeFileSync(file, `${JSON.stringify(data, null, 2)}\n`);
  await attach(file, 'application/json');
  return file;
}

/** Writes `evidence/<group>/<name>.<ext>` (default `txt`); returns the path. */
export async function saveText(group: string, name: string, text: string, ext = 'txt'): Promise<string> {
  const file = evidencePath(group, `${name}.${ext}`);
  fs.writeFileSync(file, text);
  await attach(file, 'text/plain');
  return file;
}

/** Copies a file (e.g. `server.logPath`) to `evidence/<group>/<name>` (default: its own name); returns the path. */
export async function copyEvidence(group: string, source: string, name = path.basename(source)): Promise<string> {
  const file = evidencePath(group, name);
  fs.copyFileSync(source, file);
  await attach(file, /\.(log|txt|md)$/.test(name) ? 'text/plain' : 'application/octet-stream');
  return file;
}
