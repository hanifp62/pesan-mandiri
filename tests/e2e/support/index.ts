/**
 * One import for specs: `import { usePmServer, openDevice, ... } from '../support';`
 */
import { test } from '@playwright/test';
import { PmApi } from './api';
import type { Fixtures } from './api';
import { closeDevices, setDeviceScope } from './devices';
import { startServer } from './server';
import type { PmServer, StartServerOptions } from './server';

export * from './api';
export * from './axe';
export * from './clock';
export * from './devices';
export * from './evidence';
export * from './server';

/** What {@link usePmServer} gives a spec file; read it inside tests and hooks, not at import time. */
export interface PmHarness {
  readonly server: PmServer;
  readonly api: PmApi;
  /** `GET /_test/fixtures` as read right after the start (only when `POS_TEST_FIXTURES=true`). */
  readonly fixtures: Fixtures;
  /** Stops the server and starts it again on the same data directory (`env` changes allowed). */
  restart(options?: Omit<StartServerOptions, 'runDir' | 'port'>): Promise<void>;
}

/**
 * One server per spec file: `beforeAll` starts it (fresh data directory, PM_PORT) and opens an
 * API client, `afterAll` stops both, and a failed test gets the server log attached. Devices
 * opened in a test are closed after it, devices opened in `beforeAll` after the file. Call it
 * once at the top of the spec file, before any other hook. After a failure Playwright starts a
 * new worker, so the remaining tests of the file get a new server with a new data directory.
 */
export function usePmServer(options: StartServerOptions = {}): PmHarness {
  let server: PmServer | undefined;
  let api: PmApi | undefined;
  let fixtures: Fixtures | undefined;
  const need = <T>(value: T | undefined, what: string): T => {
    if (value === undefined) throw new Error(`${what} is only available inside tests and hooks of this file`);
    return value;
  };

  const open = async (start: StartServerOptions) => {
    server = await startServer(start);
    api = await PmApi.open(server);
    fixtures = server.env.POS_TEST_FIXTURES === 'true' ? await api.fixtures() : undefined;
  };
  const close = async () => {
    await api?.dispose();
    api = undefined;
    await server?.stop();
  };

  test.beforeAll(async () => {
    await open(options);
  });
  test.beforeEach(() => {
    setDeviceScope('test');
  });
  test.afterEach(async ({}, testInfo) => {
    if (server && testInfo.status !== testInfo.expectedStatus) {
      await testInfo.attach('server-log', { path: server.logPath, contentType: 'text/plain' });
    }
    await closeDevices('test');
    setDeviceScope('file');
  });
  test.afterAll(async () => {
    await closeDevices();
    await close();
  });

  return {
    get server() {
      return need(server, 'server');
    },
    get api() {
      return need(api, 'api');
    },
    get fixtures() {
      return need(fixtures, 'fixtures (POS_TEST_FIXTURES=true)');
    },
    async restart(change = {}) {
      const previous = need(server, 'server');
      await close();
      await open({
        ...options,
        ...change,
        env: { ...options.env, ...change.env },
        port: previous.port,
        runDir: previous.runDir,
      });
    },
  };
}
