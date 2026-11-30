/**
 * Starts and stops the release server under test (BUILD_SPEC 12.9 and 13.2).
 *
 * Every start gets the 13.2 configuration (`POS_ENV=test POS_DEMO=true POS_TEST_FIXTURES=true`,
 * simulator), its own port (PM_PORT) and, unless `runDir` is passed, a fresh data directory
 * `<run root>/e2e-<port>-<n>`. The JSON log of each start goes to `<runDir>/server-<k>.log`.
 * The binary is never built here: PM_BIN, default `target/release/pesan-mandiri`.
 */
import { spawn } from 'node:child_process';
import type { ChildProcess } from 'node:child_process';
import * as fs from 'node:fs';
import * as net from 'node:net';
import * as os from 'node:os';
import * as path from 'node:path';

/** `tests/e2e`. */
export const E2E_ROOT = path.resolve(__dirname, '..');
/** The project root (two levels above `tests/e2e`). */
export const PROJECT_ROOT = path.resolve(E2E_ROOT, '..', '..');
/** The release binary built by `cargo build --release -p pos-server --locked`. */
export const DEFAULT_BIN = path.join(PROJECT_ROOT, 'target', 'release', 'pesan-mandiri');
/** Where data directories go unless PM_RUN_ROOT says otherwise. */
export const DEFAULT_RUN_ROOT = path.join(os.tmpdir(), 'pesan-mandiri-e2e');

/** PM_PORT as a number; throws when it is unset or not a TCP port. Each agent passes its own. */
export function pmPort(): number {
  const raw = process.env.PM_PORT;
  const port = Number(raw);
  if (!raw || !Number.isInteger(port) || port < 1024 || port > 65535) {
    throw new Error(`PM_PORT must be set to your own port (1024..65535), got ${JSON.stringify(raw)}`);
  }
  return port;
}

/** PM_BIN, or the release binary in `target/release/pesan-mandiri`. */
export function pmBin(): string {
  return process.env.PM_BIN || DEFAULT_BIN;
}

/** PM_RUN_ROOT, or the temporary `pesan-mandiri-e2e` directory under `os.tmpdir()`. */
export function runRoot(): string {
  return process.env.PM_RUN_ROOT || DEFAULT_RUN_ROOT;
}

/** One parsed line of the JSON log (OA-11 (a)); a line that is not JSON is kept as `raw`. */
export interface LogLine {
  timestamp?: string;
  level?: string;
  message?: string;
  event?: string;
  target?: string;
  raw?: string;
  [key: string]: unknown;
}

/** How the process ended. `graceful` is false when SIGKILL was needed. */
export interface ExitInfo {
  code: number | null;
  signal: NodeJS.Signals | null;
  graceful: boolean;
}

export interface StartServerOptions {
  /** TCP port on 127.0.0.1; default PM_PORT. */
  port?: number;
  /** Binary; default PM_BIN or {@link DEFAULT_BIN}. */
  bin?: string;
  /** Changes to the 13.2 environment; `undefined` removes a variable (e.g. `POS_TEST_FIXTURES`). */
  env?: Record<string, string | undefined>;
  /** Reuse a run directory (restart on the same database and uploads); default: a new one. */
  runDir?: string;
  /** Time to wait for `/healthz` and the `listening` log line; default 30 s. */
  readyTimeoutMs?: number;
}

export interface PmServer {
  readonly port: number;
  /** `POS_PUBLIC_BASE_URL` (default `http://127.0.0.1:<port>`): the URL pages and API calls use. */
  readonly url: string;
  /** The origin the CSRF guard compares `Origin` with (same as `url`). */
  readonly origin: string;
  /** The socket address as a URL, `http://127.0.0.1:<port>` (differs from `url` only when overridden). */
  readonly bindUrl: string;
  readonly runDir: string;
  readonly dbPath: string;
  readonly uploadDir: string;
  /** The JSON log of this start (stdout and stderr). */
  readonly logPath: string;
  readonly pid: number;
  /** The POS_* variables this start used. */
  readonly env: Readonly<Record<string, string>>;
  /** True until the process exits. */
  running(): boolean;
  /** SIGTERM, wait up to `timeoutMs` (default 20 s), then SIGKILL; resolves when the port is free. */
  stop(options?: { timeoutMs?: number }): Promise<ExitInfo>;
  /** The whole log of this start as text. */
  logText(): string;
  /** The log of this start, one object per line. */
  readLog(): LogLine[];
  /** The lines whose `event` equals `event`. */
  logEvents(event: string): LogLine[];
  /** Polls the log until a line matches; throws after `timeoutMs` (default 10 s). */
  waitForLog(predicate: (line: LogLine) => boolean, timeoutMs?: number): Promise<LogLine>;
}

const live = new Set<ChildProcess>();
let exitHookInstalled = false;

function installExitHook(): void {
  if (exitHookInstalled) return;
  exitHookInstalled = true;
  // last resort when a worker ends without running afterAll: never leave a server behind
  process.once('exit', () => {
    for (const child of live) {
      try {
        child.kill('SIGKILL');
      } catch {
        // already gone
      }
    }
  });
}

const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

/** True when something accepts TCP connections on 127.0.0.1:`port`. */
export function portInUse(port: number): Promise<boolean> {
  return new Promise((resolve) => {
    const socket = net.connect({ host: '127.0.0.1', port });
    socket.setTimeout(1000);
    socket.once('connect', () => {
      socket.destroy();
      resolve(true);
    });
    socket.once('timeout', () => {
      socket.destroy();
      resolve(true);
    });
    socket.once('error', () => resolve(false));
  });
}

async function waitPortFree(port: number, timeoutMs: number): Promise<boolean> {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    if (!(await portInUse(port))) return true;
    if (Date.now() > deadline) return false;
    await sleep(200);
  }
}

function newRunDir(root: string, port: number): string {
  fs.mkdirSync(root, { recursive: true });
  const prefix = `e2e-${port}-`;
  let n = 1;
  for (const name of fs.readdirSync(root)) {
    if (name.startsWith(prefix)) {
      const k = Number(name.slice(prefix.length));
      if (Number.isInteger(k) && k >= n) n = k + 1;
    }
  }
  for (;; n++) {
    const dir = path.join(root, `${prefix}${n}`);
    try {
      fs.mkdirSync(dir); // atomic: never shares a directory with another start
      return dir;
    } catch (e) {
      if ((e as NodeJS.ErrnoException).code !== 'EEXIST') throw e;
    }
  }
}

function nextLogPath(runDir: string): string {
  let k = 1;
  while (fs.existsSync(path.join(runDir, `server-${k}.log`))) k++;
  return path.join(runDir, `server-${k}.log`);
}

function parseLog(text: string): LogLine[] {
  const lines: LogLine[] = [];
  for (const line of text.split('\n')) {
    if (!line.trim()) continue;
    try {
      const value: unknown = JSON.parse(line);
      lines.push(value && typeof value === 'object' && !Array.isArray(value) ? (value as LogLine) : { raw: line });
    } catch {
      lines.push({ raw: line });
    }
  }
  return lines;
}

function readText(file: string): string {
  try {
    return fs.readFileSync(file, 'utf8');
  } catch {
    return '';
  }
}

function tail(file: string, lines = 40): string {
  return readText(file).split('\n').slice(-lines).join('\n');
}

async function healthy(bindUrl: string): Promise<boolean> {
  try {
    const res = await fetch(`${bindUrl}/healthz`, { signal: AbortSignal.timeout(1000) });
    return res.ok && (await res.text()).trim() === 'ok';
  } catch {
    return false;
  }
}

/**
 * Starts the server and resolves once `/healthz` answers `ok` and the log shows `listening`.
 * Refuses a port that is already in use (it never tests somebody else's server).
 */
export async function startServer(options: StartServerOptions = {}): Promise<PmServer> {
  const port = options.port ?? pmPort();
  const bin = options.bin ?? pmBin();
  if (!fs.existsSync(bin)) {
    throw new Error(`server binary not found: ${bin} (set PM_BIN; the setup agent builds it, never rebuild here)`);
  }
  if (!(await waitPortFree(port, 10_000))) {
    throw new Error(
      `port ${port} is already in use; stop that process first (lsof -nP -iTCP:${port} -sTCP:LISTEN)`,
    );
  }

  const runDir = options.runDir ?? newRunDir(runRoot(), port);
  fs.mkdirSync(runDir, { recursive: true });
  const dbPath = path.join(runDir, 'db', 'pos.db');
  const uploadDir = path.join(runDir, 'uploads');
  const logPath = nextLogPath(runDir);
  const bindUrl = `http://127.0.0.1:${port}`;

  const pos: Record<string, string> = {
    POS_ENV: 'test',
    POS_DEMO: 'true',
    POS_TEST_FIXTURES: 'true',
    POS_PAYMENT_MODE: 'simulator',
    POS_BIND: `127.0.0.1:${port}`,
    POS_PUBLIC_BASE_URL: bindUrl,
    POS_DATABASE_URL: `sqlite://${dbPath}`,
    POS_UPLOAD_DIR: uploadDir,
  };
  for (const [key, value] of Object.entries(options.env ?? {})) {
    if (value === undefined) delete pos[key];
    else pos[key] = value;
  }
  // nothing from the caller's shell may change the configuration under test
  const env: Record<string, string> = {};
  for (const [key, value] of Object.entries(process.env)) {
    if (value !== undefined && !key.startsWith('POS_') && !key.startsWith('MIDTRANS_')) env[key] = value;
  }
  Object.assign(env, pos);

  installExitHook();
  const fd = fs.openSync(logPath, 'a');
  let child: ChildProcess;
  try {
    child = spawn(bin, ['serve'], { cwd: runDir, env, stdio: ['ignore', fd, fd] });
  } finally {
    fs.closeSync(fd);
  }
  live.add(child);

  let exitInfo: ExitInfo | undefined;
  let spawnError: Error | undefined;
  let killed = false;
  const exited = new Promise<ExitInfo>((resolve) => {
    child.once('exit', (code, signal) => {
      live.delete(child);
      exitInfo = { code, signal, graceful: !killed };
      resolve(exitInfo);
    });
  });
  child.once('error', (e) => {
    spawnError = e;
  });

  const url = pos.POS_PUBLIC_BASE_URL ?? bindUrl;
  const logText = () => readText(logPath);
  const readLog = () => parseLog(logText());

  const deadline = Date.now() + (options.readyTimeoutMs ?? 30_000);
  for (;;) {
    if (spawnError) throw new Error(`could not start ${bin}: ${spawnError.message}`);
    if (exitInfo) {
      throw new Error(
        `pesan-mandiri exited before it was ready (code ${exitInfo.code}, signal ${exitInfo.signal}); log ${logPath}:\n${tail(logPath)}`,
      );
    }
    if ((await healthy(bindUrl)) && readLog().some((l) => l.event === 'listening')) break;
    if (Date.now() > deadline) {
      child.kill('SIGKILL');
      await exited;
      throw new Error(`pesan-mandiri was not ready on ${bindUrl} in time; log ${logPath}:\n${tail(logPath)}`);
    }
    await sleep(100);
  }

  const pid = child.pid ?? -1;
  fs.writeFileSync(
    path.join(runDir, 'server.json'),
    `${JSON.stringify({ pid, port, logPath, startedAt: new Date().toISOString(), env: pos }, null, 2)}\n`,
  );

  const server: PmServer = {
    port,
    url,
    origin: url,
    bindUrl,
    runDir,
    dbPath,
    uploadDir,
    logPath,
    pid,
    env: Object.freeze({ ...pos }),
    running: () => exitInfo === undefined,
    async stop({ timeoutMs = 20_000 } = {}) {
      if (!exitInfo) {
        child.kill('SIGTERM');
        let timer: NodeJS.Timeout | undefined;
        const timeout = new Promise<'timeout'>((resolve) => {
          timer = setTimeout(() => resolve('timeout'), timeoutMs);
        });
        const outcome = await Promise.race([exited, timeout]);
        clearTimeout(timer);
        if (outcome === 'timeout') {
          killed = true;
          child.kill('SIGKILL');
        }
      }
      const info = await exited;
      if (!(await waitPortFree(port, 5_000))) {
        throw new Error(`port ${port} still in use after the server exited`);
      }
      return info;
    },
    logText,
    readLog,
    logEvents: (event) => readLog().filter((l) => l.event === event),
    async waitForLog(predicate, timeoutMs = 10_000) {
      const until = Date.now() + timeoutMs;
      for (;;) {
        const hit = readLog().find(predicate);
        if (hit) return hit;
        if (Date.now() > until) throw new Error(`no matching log line within ${timeoutMs} ms in ${logPath}`);
        await sleep(100);
      }
    },
  };
  return server;
}
