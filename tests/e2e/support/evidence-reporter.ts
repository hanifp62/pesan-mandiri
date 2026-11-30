/**
 * Copies the first-failure artifacts of every failed test (retries are off, so the first failure
 * is the only one) to `tests/e2e/evidence/<group>/failures/<test>/`: the trace, screenshots,
 * other attachments with a file, and `error.txt`. `<group>` is PM_GROUP, else the spec file name
 * without `.spec.ts`. The Playwright results folder is cleared on every run; this copy is not.
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { Reporter, TestCase, TestResult } from '@playwright/test/reporter';

const EVIDENCE_ROOT = path.resolve(__dirname, '..', 'evidence');

function slug(text: string, max = 90): string {
  const s = text
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '');
  return (s || 'test').slice(0, max).replace(/-+$/, '');
}

// eslint-disable-next-line no-control-regex
const ANSI = /\u001b\[[0-9;]*m/g;

class EvidenceReporter implements Reporter {
  onTestEnd(test: TestCase, result: TestResult): void {
    if (result.status === test.expectedStatus || result.status === 'skipped') return;
    const spec = path.basename(test.location.file).replace(/\.spec\.ts$/, '');
    const group = process.env.PM_GROUP ? slug(process.env.PM_GROUP, 60) : slug(spec, 60);
    const project = test.parent.project()?.name ?? 'project';
    // titlePath: root, project, file, describes..., title
    const dir = path.join(EVIDENCE_ROOT, group, 'failures', slug(`${project} ${test.titlePath().slice(3).join(' ')}`));
    // the latest failure of a test replaces its previous copy; a later pass never deletes it
    fs.rmSync(dir, { recursive: true, force: true });
    fs.mkdirSync(dir, { recursive: true });
    const names = new Set<string>();
    const sources = new Set<string>();
    for (const a of result.attachments) {
      if (!a.path || sources.has(a.path) || !fs.existsSync(a.path)) continue;
      sources.add(a.path);
      let name = `${slug(a.name, 60)}${path.extname(a.path)}`;
      for (let k = 2; names.has(name); k++) name = `${slug(a.name, 60)}-${k}${path.extname(a.path)}`;
      names.add(name);
      fs.copyFileSync(a.path, path.join(dir, name));
    }
    const errors = result.errors.map((e) => (e.stack || e.message || '').replace(ANSI, '')).join('\n\n');
    fs.writeFileSync(
      path.join(dir, 'error.txt'),
      `${test.titlePath().filter(Boolean).join(' > ')}\nstatus: ${result.status} (expected ${test.expectedStatus})\n` +
        `file: ${test.location.file}:${test.location.line}\n\n${errors}\n`,
    );
  }

  printsToStdio(): boolean {
    return false;
  }
}

export default EvidenceReporter;
