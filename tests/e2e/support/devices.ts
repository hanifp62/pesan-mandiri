/**
 * The four devices of BUILD_SPEC 13.2: phone 360x800 touch, cashier 1280x800, kitchen tablet
 * 1024x768, TV 1920x1080. `playwright.config.ts` turns each into a project of the same name,
 * and `openDevice` opens any of them as its own context, so one test can drive a phone, the
 * kitchen and the TV together.
 */
import { chromium, devices as playwrightDevices } from '@playwright/test';
import type { Browser, BrowserContext, BrowserContextOptions, Page } from '@playwright/test';
import { loginStaff } from './api';
import type { StaffCredentials, StaffSession } from './api';

export type DeviceName = 'phone' | 'cashier' | 'kitchen' | 'tv';

/** Every key is set on purpose: contexts inherit any key a test leaves out from the project. */
export interface DeviceProfile {
  readonly viewport: { width: number; height: number };
  readonly screen: { width: number; height: number };
  readonly deviceScaleFactor: number;
  readonly isMobile: boolean;
  readonly hasTouch: boolean;
  /** `undefined` keeps Chrome's own (desktop) user agent. */
  readonly userAgent: string | undefined;
}

/** Android Chrome user agent from Playwright's Pixel 7 descriptor. */
const ANDROID_UA = playwrightDevices['Pixel 7'].userAgent;

export const DEVICES: Readonly<Record<DeviceName, DeviceProfile>> = Object.freeze({
  phone: {
    viewport: { width: 360, height: 800 },
    screen: { width: 360, height: 800 },
    deviceScaleFactor: 2,
    isMobile: true,
    hasTouch: true,
    userAgent: ANDROID_UA,
  },
  cashier: {
    viewport: { width: 1280, height: 800 },
    screen: { width: 1280, height: 800 },
    deviceScaleFactor: 1,
    isMobile: false,
    hasTouch: false,
    userAgent: undefined,
  },
  kitchen: {
    viewport: { width: 1024, height: 768 },
    screen: { width: 1024, height: 768 },
    deviceScaleFactor: 1,
    isMobile: false,
    hasTouch: true,
    userAgent: undefined,
  },
  tv: {
    viewport: { width: 1920, height: 1080 },
    screen: { width: 1920, height: 1080 },
    deviceScaleFactor: 1,
    isMobile: false,
    hasTouch: false,
    userAgent: undefined,
  },
});

/** Locale and time zone of every device: Indonesian, WIB (the demo outlet offset is +420). */
export const DEVICE_DEFAULTS: Readonly<BrowserContextOptions> = Object.freeze({
  locale: 'id-ID',
  timezoneId: 'Asia/Jakarta',
});

/** The context options of a device, e.g. for `test.use()` or `browser.newContext()`. */
export function deviceOptions(name: DeviceName): BrowserContextOptions {
  const profile = DEVICES[name];
  return {
    ...DEVICE_DEFAULTS,
    viewport: { ...profile.viewport },
    screen: { ...profile.screen },
    deviceScaleFactor: profile.deviceScaleFactor,
    isMobile: profile.isMobile,
    hasTouch: profile.hasTouch,
    userAgent: profile.userAgent,
  };
}

export interface Device {
  readonly name: DeviceName;
  readonly context: BrowserContext;
  /** The first page of the context. */
  readonly page: Page;
  /** `console.error` texts and uncaught page errors of every page in this context. */
  readonly consoleErrors: string[];
  /** Another page (tab) in the same context, with the same error capture. */
  newPage(): Promise<Page>;
  /** Closes the context; safe to call twice (a kiosk browser is closed by its owner). */
  close(): Promise<void>;
}

/** Where a device was opened: inside a test (closed after it) or in a `beforeAll` (closed in `afterAll`). */
export type DeviceScope = 'test' | 'file';

let currentScope: DeviceScope = 'file';
const openDevices = new Map<Device, DeviceScope>();

/** Used by `usePmServer`: `'test'` from `beforeEach` to `afterEach`, `'file'` otherwise. */
export function setDeviceScope(scope: DeviceScope): void {
  currentScope = scope;
}

/**
 * Closes the devices still open (only those of `scope` when given). `usePmServer` calls it after
 * each test and in `afterAll`, so no page (and no SSE stream) leaks into the next test.
 */
export async function closeDevices(scope?: DeviceScope): Promise<void> {
  const victims = [...openDevices].filter(([, s]) => !scope || s === scope).map(([d]) => d);
  await Promise.all(victims.map((d) => d.close()));
}

function capture(page: Page, errors: string[]): void {
  page.on('console', (msg) => {
    if (msg.type() === 'error') errors.push(`[console] ${msg.text()}`);
  });
  page.on('pageerror', (error) => errors.push(`[pageerror] ${error.message}`));
}

/**
 * Opens device `name` as a new context with `baseURL = server.url`. `overrides` win over the
 * profile (e.g. `{ colorScheme: 'dark' }`, `{ reducedMotion: 'reduce' }`, `{ javaScriptEnabled: false }`).
 * With `usePmServer`, a device opened in a test is closed after that test, one opened in
 * `beforeAll` after the file.
 */
export async function openDevice(
  browser: Browser,
  name: DeviceName,
  server: { url: string },
  overrides: BrowserContextOptions = {},
): Promise<Device> {
  const context = await browser.newContext({ ...deviceOptions(name), baseURL: server.url, ...overrides });
  const consoleErrors: string[] = [];
  context.on('page', (p) => capture(p, consoleErrors));
  const page = await context.newPage();
  const device: Device = {
    name,
    context,
    page,
    consoleErrors,
    newPage: () => context.newPage(),
    async close() {
      if (!openDevices.delete(device)) return;
      try {
        await context.close();
      } catch {
        // its browser is already closed
      }
    },
  };
  openDevices.set(device, currentScope);
  return device;
}

/** A device whose context is logged in as a staff member. */
export type StaffDevice = Device & { readonly session: StaffSession };

/**
 * `openDevice` plus `loginStaff` (`POST /api/staff/login`): every page of the device is logged in.
 * Navigate yourself, e.g. `await kasir.page.goto(kasir.session.login.redirect_to)`.
 */
export async function openStaffDevice(
  browser: Browser,
  name: DeviceName,
  server: { url: string; origin: string },
  who: StaffCredentials,
  overrides: BrowserContextOptions = {},
): Promise<StaffDevice> {
  const device = await openDevice(browser, name, server, overrides);
  const session = await loginStaff(device.context, server, who);
  return Object.assign(device, { session });
}

/**
 * A separate headless Chrome with the TV kiosk flag of the project README
 * (`--autoplay-policy=no-user-gesture-required`). Measured during setup: headless Chrome already
 * runs `AudioContext` without a gesture, so this is for parity with the kiosk setup. Close it when done.
 */
export function launchKioskBrowser(): Promise<Browser> {
  return chromium.launch({
    channel: 'chrome',
    headless: true,
    args: ['--autoplay-policy=no-user-gesture-required'],
  });
}
