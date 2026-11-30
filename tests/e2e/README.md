# Pesan Mandiri end-to-end checks (WP-QA)

Playwright and axe-core checks for BUILD_SPEC section 13 (work package 12.9). Test tooling only: nothing here is a product dependency, and QA agents write only `tests/e2e/**` and `tests/security/results/**`.

- Server under test: the release binary `target/release/pesan-mandiri` (built with `cargo build --release -p pos-server --locked`).
- Packages (exact pins, already installed in `node_modules`): `@playwright/test` 1.65.1 and `@axe-core/playwright` 4.14.1. Do not run `npm install`. Only if `node_modules` is missing: `PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1 npm ci`.
- Browser: the installed Google Chrome (`channel: 'chrome'`), headless. Never run `npx playwright install`.
- Rules (`playwright.config.ts`): one worker, retries 0, `test.only` refused, trace kept on failure, screenshot on failure, test timeout 240 s, `expect` timeout 15 s. A product failure stays a failure with its evidence; never hide it with `test.skip`, `test.fixme`, `test.fail` or a retry. Change a test only when the test itself is wrong, and say so in the report.

## Run

```sh
cd tests/e2e

# one spec (the usual case: run only your own files)
PM_PORT=18710 PM_GROUP=scenario-1 npm run test:one -- specs/10-qr-qris.spec.ts

# one test of a spec, by title
PM_PORT=18710 npx playwright test specs/10-qr-qris.spec.ts -g "phone shows Lunas"

# everything
PM_PORT=18710 npm test
```

| Variable | Meaning |
|---|---|
| `PM_PORT` | **Required.** Your own TCP port on 127.0.0.1 (see the port rule). |
| `PM_GROUP` | Evidence group for automatic failure copies; default: the spec file name without `.spec.ts`. |
| `PM_RESULTS_ID` | Results folder name; default `port-<PM_PORT>`. |
| `PM_BIN` | Server binary; default `target/release/pesan-mandiri`. |
| `PM_RUN_ROOT` | Where data directories go; default `os.tmpdir()/pesan-mandiri-e2e`. |

### Port rule

Every agent passes its own `PM_PORT`; never use another agent's port. `startServer` refuses a port that is still in use after 10 s, so a spec never tests someone else's server. A second server at the same time (for example a production-mode start) needs a second port that you own, passed as `{ port }`. A leftover server: `lsof -nP -iTCP:$PM_PORT -sTCP:LISTEN`, then `kill <pid>` (`<runDir>/server.json` also holds the pid). Check that your port is free before you finish.

## Layout

| Path | Content |
|---|---|
| `specs/` | Spec files, `NN-name.spec.ts`. `*.phone.spec.ts`, `*.kitchen.spec.ts`, `*.tv.spec.ts` run in that device's project; every other spec runs in `cashier`. |
| `support/` | Shared helpers; import everything from `../support`. |
| `evidence/<group>/` | Evidence for `REPORT.md`: screenshots, JSON results, logs, and `failures/<test>/` (trace, screenshot, error) copied automatically for every failed test. Kept between runs. |
| `results/<PM_RESULTS_ID>/` | Playwright output, cleared at the start of each run: `report.json`, `html/`, `artifacts/`. Ignored by `.gitignore`. |

## Projects and devices (BUILD_SPEC 13.2)

| Device and project | Viewport | Touch | Mobile | Notes |
|---|---|---|---|---|
| `phone` | 360x800, scale 2 | yes | yes | Android Chrome user agent (Playwright's Pixel 7) |
| `cashier` | 1280x800 | no | no | default project of every spec without a device suffix |
| `kitchen` | 1024x768 | yes | no | tablet |
| `tv` | 1920x1080 | no | no | |

Every device uses `locale: 'id-ID'` and `timezoneId: 'Asia/Jakarta'`. The project only picks the default `page` fixture; one test can open any number of devices as separate contexts with `openDevice`.

## Server per spec file: `usePmServer`

```ts
import { expect, test } from '@playwright/test';
import { openDevice, tableToken, usePmServer } from '../support';

const pm = usePmServer(); // first line after the imports, before any other hook

test('phone sees Meja 5', async ({ browser }) => {
  const phone = await openDevice(browser, 'phone', pm.server);
  await phone.page.goto(`/q/${tableToken(pm.fixtures, 5)}`);
  await expect(phone.page.getByRole('banner')).toContainText('Meja 5');
});
```

- `beforeAll` starts the release server on `PM_PORT` with a fresh data directory `<run root>/e2e-<port>-<n>` and the 13.2 environment (`POS_ENV=test POS_DEMO=true POS_TEST_FIXTURES=true POS_PAYMENT_MODE=simulator`, `POS_PUBLIC_BASE_URL=http://127.0.0.1:<port>`), opens `pm.api` and reads `pm.fixtures`. `afterAll` closes devices, the API client and the server (SIGTERM, then the port is checked free).
- Devices opened inside a test are closed after that test, devices opened in `beforeAll` after the file, so no page or SSE stream leaks into the next test.
- A failed test gets the server log attached. After a failure Playwright starts a new worker, so the remaining tests of that file get a new server and a new data directory (new table tokens). Use `test.describe.configure({ mode: 'serial' })` when tests depend on each other.
- `pm.restart({ env })` stops the server and starts it again on the same data directory and port (open pages reconnect by themselves).

## Helper API

All helpers are exported from `support/index.ts`. Signatures are in the source with TSDoc.

### server.ts

| Helper | Example |
|---|---|
| `startServer(options?: StartServerOptions): Promise<PmServer>` | `const srv = await startServer({ port: 18711, env: { POS_DEMO: 'false', POS_TEST_FIXTURES: undefined } });` |
| `PmServer.stop(options?): Promise<ExitInfo>` | `const exit = await srv.stop(); expect(exit.graceful).toBe(true);` |
| `PmServer.readLog(): LogLine[]` | `srv.readLog().filter((l) => l.level === 'ERROR')` |
| `PmServer.logEvents(event): LogLine[]` | `srv.logEvents('demo_link').map((l) => l.url)` |
| `PmServer.waitForLog(predicate, timeoutMs?)` | `await srv.waitForLog((l) => l.event === 'sweep')` |
| `PmServer.logText(): string` | `expect(srv.logText()).not.toContain(DEMO_STAFF.cashier.pin)` |
| `PmServer.running(): boolean` | `expect(srv.running()).toBe(false)` |
| fields `port`, `url`, `origin`, `bindUrl`, `runDir`, `dbPath`, `uploadDir`, `logPath`, `pid`, `env` | `fs.statSync(srv.dbPath).mode & 0o777` |
| `pmPort()`, `pmBin()`, `runRoot()`, `portInUse(port)` | `expect(await portInUse(pm.server.port)).toBe(true)` |

`StartServerOptions`: `port` (default `PM_PORT`), `bin`, `env` (changes to the 13.2 set; `undefined` removes a variable), `runDir` (restart on existing data), `readyTimeoutMs` (default 30 s). Readiness means `/healthz` answers `ok` and the log shows `listening`. POS_* and MIDTRANS_* variables of your shell are never passed through.

A production-mode start for the `/_test/*` 404 check (measured during setup: 404 with `Host: pos.example.test`, 421 with the default `127.0.0.1` Host):

```ts
const prod = await startServer({ port: secondPort, env: {
  POS_ENV: 'production', POS_DEMO: 'false', POS_TEST_FIXTURES: undefined,
  POS_PUBLIC_BASE_URL: 'https://pos.example.test', POS_COOKIE_SECURE: 'true',
  POS_PIN_PEPPER: '<at least 32 bytes>', POS_DATA_LOCATION: 'Indonesia (Jakarta)' } });
const api = await PmApi.open({ url: prod.bindUrl, origin: prod.origin });
const res = await api.raw('GET', '/_test/fixtures', undefined, { headers: { Host: 'pos.example.test' } });
```

### api.ts

`PmApi` is one customer device (its own cookie jar and `pm_dev`). Every POST carries `Origin`, because the CSRF guard (2.10 step 8) refuses unsafe requests without `Sec-Fetch-Site: same-origin` or the exact origin (403 `CSRF_REJECTED`). `get` and `post` throw `ApiError` (`status`, `code`, `body`) on a non-2xx status; `raw` never throws and never follows redirects.

| Helper | Example |
|---|---|
| `PmApi.open(server): Promise<PmApi>` and `dispose()` | `const other = await PmApi.open(pm.server); /* a second phone */ await other.dispose();` |
| `raw(method, path, body?, options?): Promise<APIResponse>` | `expect((await pm.api.raw('POST', '/api/orders', {}, { headers: { Origin: 'http://evil.test' } })).status()).toBe(403)` |
| `get<T>(path, options?)`, `post<T>(path, body?, options?)` | `await pm.api.post('/api/orders/quote', body)` |
| `fixtures(): Promise<Fixtures>` | `const fx = await pm.api.fixtures(); // re-read after QR regeneration` |
| `advanceClock({ minutes } or { ms }): Promise<void>` | `await pm.api.advanceClock({ minutes: 16 })` |
| `runJobs(job?: JobName): Promise<void>` | `await pm.api.runJobs(); await pm.api.runJobs('purge_pii');` |
| `resetLimits(): Promise<void>` | `await pm.api.resetLimits()` |
| `serverNow(slug?): Promise<number>` | `const t = await pm.api.serverNow()` |
| `menu(slug?, tableToken?): Promise<MenuSnapshot>` | `findItem(await pm.api.menu(), 'Es Teh Manis').price` |
| `order(token): Promise<OrderSnapshot>` | `expect((await pm.api.order(token)).queue_code).toBe('A-001')` |
| `demoSettle(token)`, `demoFail(token)`: `Promise<OrderSnapshot>` | `await pm.api.demoSettle(created.public_token)` |
| `placeOrder(input: PlaceOrderInput): Promise<OrderCreated>` | `await pm.api.placeOrder({ tableToken: tableToken(fx, 5), payment: 'qris', lines: [{ item: 'Mie Goreng Pedas', options: ['Level 2'] }, { item: 'Es Teh Manis' }] })` |
| `findItem(menu, name)`, `findOption(item, name)` | `findOption(findItem(menu, 'Mie Goreng Pedas'), 'Level 2').id` |
| `tableToken(fixtures, number, outlet?)` | `tableToken(pm.fixtures, 5)` |
| `fixtureStaff(fixtures, code)` | `fixtureStaff(pm.fixtures, 'MANAGERA')` |
| `DEMO_STAFF.owner / .cashier / .kitchen` | `DEMO_STAFF.cashier // KASIR, 222222, outlet demo` |
| `loginStaff(context, server, who): Promise<StaffSession>` | `const kasir = await loginStaff(device.context, pm.server, DEMO_STAFF.cashier);` |
| `StaffSession.get/post/raw` (cookies, `Origin`, `X-CSRF-Token`) | `await kasir.post('/api/staff/orders/' + id + '/transition', body)` |
| `StaffSession.demoSettleCounter(orderId)` | `await kasir.demoSettleCounter(created.order.order_id)` |
| `StaffSession.logout()`, fields `login`, `csrfToken`, `context` | `expect(kasir.login.redirect_to).toBe('/staff/kasir')` |
| `readCsrfToken(page): Promise<string>` | `expect(await readCsrfToken(page)).toBe(kasir.csrfToken)` |

`placeOrder` quotes first and sends the quoted total with a fresh `Idempotency-Key`; a required option group you leave out gets its default option (Penyajian: Dingin), and a group without a default (Level pedas) must be named. `CallOptions`: `headers`, `idempotencyKey` (`true` for a fresh UUID), `background` (`X-PM-Background: 1`, a timer-driven call that never refreshes the staff idle timer). Types: `Fixtures`, `OrderSnapshot`, `OrderCreated`, `MenuSnapshot`, `LoginResponse`, `StaffOrderView`, `CounterOrderView`, `ApiErrorBody`, and the enum unions (`OrderStatus`, `PaymentStatus`, `Role`, `JobName`, ...).

Staff login notes: two outlets are active in the fixture seed, so every login sends `outlet_slug` (fixture accounts and `DEMO_STAFF` carry it). `loginStaff` stores `pm_sid` and `pm_kd` in the context, so every page of that context is logged in. Lockouts and the unknown-device ceiling live in the database; `resetLimits` clears only rate-limit buckets.

### clock.ts

| Helper | Example |
|---|---|
| `installClock(target, api, { time? }): Promise<number>` | `await installClock(kasir.page, pm.api); await kasir.page.goto('/staff/kasir');` |
| `advanceClocks(api, targets, by, options?): Promise<void>` | `await advanceClocks(pm.api, [kasir.page], { minutes: 16 });` |
| `advanceMs(by): number` | `advanceMs({ minutes: 2 }) // 120000` |

Install before `page.goto` (advanceClocks refuses a target that was not installed with `installClock`). Each step (default 1 min) moves the server first, then every target clock with `runFor` (or `fastForward`), then waits `settleMs` (default 250 ms) so requests fired by page timers reach the server; `runJobs: true` runs the job cycle after each step. In test mode the server clock is the wall clock plus every advance, and an installed page clock also keeps flowing. Measured during setup: 16 steps of 1 min take about 4 s, the page clock then trails the server by about 1.3 s, and the cashier screen shows "Layar dikunci" while `/api/staff/me` answers 401 `SESSION_LOCKED`.

### axe.ts

| Helper | Example |
|---|---|
| `AXE_TAGS` | `wcag2a, wcag2aa, wcag21a, wcag21aa, wcag22aa` (WCAG 2.2 AA, BUILD_SPEC 10.0) |
| `axeViolations(page, options?): Promise<BlockingViolation[]>` | `const v = await axeViolations(page); expect(v, formatViolations(v)).toEqual([]);` |
| `runAxe(page, options?): Promise<AxeReport>` | `const r = await runAxe(page); await saveJson('a11y', 'c1-menu', r.results);` |
| `formatViolations(violations): string` | assertion message, as above |

`AxeOptions`: `include`, `exclude`, `disableRules` (say why in the test). Run axe while the page clock flows (not after `clock.pauseAt`). axe opens and closes a helper `about:blank` page in the same context.

### devices.ts

| Helper | Example |
|---|---|
| `openDevice(browser, name, server, overrides?): Promise<Device>` | `const tv = await openDevice(browser, 'tv', pm.server, { reducedMotion: 'reduce' });` |
| `Device.page`, `.context`, `.consoleErrors`, `.newPage()`, `.close()` | `expect(tv.consoleErrors).toEqual([])` |
| `openStaffDevice(browser, name, server, who, overrides?): Promise<StaffDevice>` | `const kasir = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.cashier); await kasir.page.goto(kasir.session.login.redirect_to);` |
| `DEVICES`, `DEVICE_DEFAULTS`, `deviceOptions(name)` | `test.use(deviceOptions('kitchen'))` |
| `closeDevices(scope?)` | `await closeDevices() // usePmServer already does this` |
| `launchKioskBrowser(): Promise<Browser>` | `const kiosk = await launchKioskBrowser(); const tv = await openDevice(kiosk, 'tv', pm.server); /* ... */ await kiosk.close();` |

`overrides` take any context option: `colorScheme`, `reducedMotion`, `javaScriptEnabled: false` (what the first paint shows), `serviceWorkers: 'block'`, `permissions`. Measured during setup: headless Chrome already gives `AudioContext.state === 'running'` without a gesture in every context, so `launchKioskBrowser` (the README kiosk flag `--autoplay-policy=no-user-gesture-required`) is only needed for parity; the TV page still shows "Suara belum aktif" until it is activated.

### evidence.ts and the failure copies

| Helper | Example |
|---|---|
| `snap(page, group, name, { png?, fullPage?, locator? }): Promise<string>` | `await snap(phone.page, 'scenario-1', 'c4-qris')` writes `evidence/scenario-1/c4-qris.jpg` |
| `saveJson(group, name, data)` | `await saveJson('a11y', 'c1-axe', report.blocking)` |
| `saveText(group, name, text, ext?)` | `await saveText('scenario-2', 'bill-code', code)` |
| `copyEvidence(group, source, name?)` | `await copyEvidence('scenario-1', pm.server.logPath, 'server.log')` |
| `evidenceDir(group)`, `evidencePath(group, name)`, `EVIDENCE_ROOT` | `fs.writeFileSync(evidencePath('perf', 'lcp.json'), json)` |

Screenshots are JPEG at quality 70; pass `{ png: true }` only when a check needs exact pixels. Group and file names are `[A-Za-z0-9][A-Za-z0-9._-]*`. Inside a test every file is also attached to the HTML report. `support/evidence-reporter.ts` copies the trace, screenshots, attachments and `error.txt` of every failed test to `evidence/<PM_GROUP or spec>/failures/<project>-<test>/`; a later failure of the same test replaces that copy, a later pass never deletes it.

## Facts measured during setup

- The release build starts in about 0.2 s with the 13.2 environment and stops on SIGTERM in about 0.15 s (exit 0).
- Log events seen at start: `config_warning` (development pepper), `demo_seeded`, `listening`, and one `demo_link` per table and screen with its URL.
- `/_test/*` hooks pass the Host and CSRF guards like every route: a POST without `Origin` answers 403.
- Placing the scenario 1 cart (Mie Goreng Pedas Level 2 plus Es Teh Manis) through the API gives Rp20.000; demo settle turns it `queued` and `paid` with queue code `A-001`; a counter QRIS order settled from the cashier gets `Q-...`.
- The S0 login page renders a pre-session `_csrf` input; staff pages render `<meta name="csrf-token">` equal to `LoginResponse.csrf_token`.

## Manual checks

What a script cannot run here (VoiceOver, a real phone, a real printer, a real TV) is reported as `manual` or `not_run` with the reason, never as pass. Lighthouse runs through Chrome DevTools, not through this package.
