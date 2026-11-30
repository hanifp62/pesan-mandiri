/**
 * BUILD_SPEC 13.2 additional, login lockout: "3 wrong PINs: C-16 with the code, correct PIN still
 * locked, unlock by owner".
 *
 * Spec read for these checks: 4.7 Login (3 failures per staff and client lock 5 min, reserved
 * before argon2; lockout copy names the staff code, never a person), 3.4.4 PIN lockout timer,
 * 5.4 (`POST /api/staff/login`: 401 `PIN_INVALID` with `attempts_left`, 423 `STAFF_LOCKED`),
 * 5.8 texts of `PIN_INVALID` (C-15 with the code) and `STAFF_LOCKED` (C-16: "Kode {staff_code}
 * dikunci 5 menit karena PIN salah 3 kali. Tidak ada data yang berubah. Coba lagi pukul {jam}
 * atau minta pemilik membuka kunci."), 10.2 S0 (errors C-15, C-16; AC: no staff name anywhere in
 * the HTML; lockout copy shows the code), 5.5 `POST /api/admin/staff/{id}/unlock` (audit
 * `staff.unlocked`) and 10.2 S8 Staf (unlock), with 03 S8 copy ("Terkunci sampai {time}",
 * "Buka Kunci").
 */
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import { DEMO_STAFF, openDevice, openStaffDevice, snap, usePmServer } from '../support';
import { GROUP, dbRows, hhmm, saveEvidence } from './extra-a/common';

const pm = usePmServer();

const CODE = DEMO_STAFF.cashier.staff_code; // KASIR
const RIGHT_PIN = DEMO_STAFF.cashier.pin;
const WRONG_PIN = '135790'; // no demo or fixture account uses it

const pinInvalidText = (left: number) =>
  `PIN salah. Belum masuk ke akun. Sisa ${left} percobaan sebelum kode ${CODE} dikunci 5 menit di perangkat ini.`;
const lockedText = (jam: string) =>
  `Kode ${CODE} dikunci 5 menit karena PIN salah 3 kali. Tidak ada data yang berubah. Coba lagi pukul ${jam} atau minta pemilik membuka kunci.`;

const normalize = (s: string | null) => (s ?? '').replace(/\s+/g, ' ').trim();

interface Attempt {
  status: number;
  code: string | undefined;
  message: string | undefined;
  details: Record<string, unknown> | undefined;
  banner: string;
  setCookies: string[];
}

/** One login through the S0 page: outlet select, "Kode staf", PIN, "Masuk". */
async function attempt(page: Page, pin: string): Promise<Attempt> {
  if (!(await page.locator('#lg-code').isVisible())) throw new Error('login form not shown');
  await page.locator('#lg-outlet').selectOption('demo');
  await page.locator('#lg-code').fill(CODE);
  await page.locator('#lg-pin').fill(pin);
  const response = page.waitForResponse((r) => new URL(r.url()).pathname === '/api/staff/login' && r.request().method() === 'POST');
  await page.getByRole('button', { name: 'Masuk', exact: true }).click();
  const res = await response;
  const body = (await res.json().catch(() => ({}))) as { error?: { code: string; message: string; details?: Record<string, unknown> } };
  const setCookies = (await res.headersArray()).filter((h) => h.name.toLowerCase() === 'set-cookie').map((h) => h.value.split(';')[0]);
  let banner = '';
  if (res.status() >= 400) {
    await expect(page.locator('#lg-error')).not.toBeEmpty();
    // the banner's title and body are separate paragraphs: read the rendered text
    banner = normalize(await page.locator('#lg-error').innerText());
  }
  return {
    status: res.status(),
    code: body.error?.code,
    message: body.error?.message,
    details: body.error?.details,
    banner,
    setCookies,
  };
}

test.describe('13.2 additional: login lockout', () => {
  test('3 wrong PINs lock the code with C-16, the correct PIN stays locked, the owner unlocks it', async ({ browser }) => {
    // a fresh device: no known-device cookie, so the lockout key is this client (4.7)
    const desk = await openDevice(browser, 'cashier', pm.server);
    const page = desk.page;
    await page.goto('/staff/login');

    const a1 = await attempt(page, WRONG_PIN);
    const a2 = await attempt(page, WRONG_PIN);
    await snap(page, GROUP, 'lockout-c15-second-wrong', { fullPage: true });
    const a3 = await attempt(page, WRONG_PIN);
    const lockedAt = Date.now();
    await snap(page, GROUP, 'lockout-c16-third-wrong', { fullPage: true });
    const lockedUntil = Number(a3.details?.locked_until);
    const jam = hhmm(lockedUntil);
    const htmlAtLock = await page.content();

    // The correct PIN on a freshly loaded page (no client-side lock state): still locked.
    await page.goto('/staff/login');
    const a4 = await attempt(page, RIGHT_PIN);
    await snap(page, GROUP, 'lockout-c16-correct-pin-still-locked', { fullPage: true });
    const sessionAfterRightPin = (await desk.context.cookies()).filter((c) => /pm_sid$/.test(c.name));
    const guardLocked = dbRows<{ failures: number; locked_until: number | null }>(
      pm.server.dbPath,
      `SELECT g.failures, g.locked_until FROM login_guard g JOIN staff s ON s.id = g.staff_id WHERE s.staff_code = ?`,
      CODE,
    );

    // The owner unlocks it on another device: Pengaturan, section Staf, "Buka Kunci".
    const owner = await openStaffDevice(browser, 'cashier', pm.server, DEMO_STAFF.owner);
    await owner.page.goto('/staff/pengaturan#staf');
    const row = owner.page.locator('tr', { has: owner.page.locator('td.adm-code', { hasText: new RegExp(`^${CODE}$`) }) });
    await expect(row).toHaveCount(1);
    const displayName = normalize(await row.locator('th').first().textContent()).replace(/ · .*$/, '');
    await expect(row).toContainText(`Terkunci sampai ${jam}`);
    await snap(owner.page, GROUP, 'lockout-owner-sees-locked', { locator: row });
    const unlockResponse = owner.page.waitForResponse((r) => new URL(r.url()).pathname === '/staff/pengaturan' && r.request().method() === 'POST');
    await row.getByRole('button', { name: 'Buka Kunci' }).click();
    const unlockStatus = (await unlockResponse).status();
    await owner.page.waitForLoadState('load');
    const rowAfter = owner.page.locator('tr', { has: owner.page.locator('td.adm-code', { hasText: new RegExp(`^${CODE}$`) }) });
    await expect(rowAfter).not.toContainText('Terkunci');
    await expect(rowAfter.getByRole('button', { name: 'Buka Kunci' })).toHaveCount(0);
    await snap(owner.page, GROUP, 'lockout-owner-after-unlock', { locator: rowAfter });
    const guardAfter = dbRows(pm.server.dbPath,
      `SELECT g.failures, g.locked_until FROM login_guard g JOIN staff s ON s.id = g.staff_id WHERE s.staff_code = ?`, CODE);
    const audit = dbRows<{ action: string; actor_staff_id: string | null; target_id: string | null }>(
      pm.server.dbPath,
      `SELECT action, actor_staff_id, target_id FROM audit_log WHERE action IN ('staff.login_failed','staff.locked','staff.unlocked','staff.login_succeeded') ORDER BY id`,
    );

    // Back on the first device: the correct PIN now logs in.
    await page.goto('/staff/login');
    const a5 = await attempt(page, RIGHT_PIN);
    await page.waitForURL(/\/staff\/kasir/);
    await snap(page, GROUP, 'lockout-login-after-unlock');

    const measured = {
      attempts: [a1, a2, a3, a4, a5].map((a) => ({ ...a, setCookies: a.setCookies.map((c) => c.split('=')[0]) })),
      lockedUntil,
      lockedForMs: lockedUntil - Number(a3.details?.server_now ?? lockedAt),
      jam,
      sessionAfterRightPin: sessionAfterRightPin.map((c) => c.name),
      guardLocked,
      guardAfter,
      unlockStatus,
      audit,
      displayNameInLockedHtml: displayName.length > 0 && htmlAtLock.includes(displayName),
      displayNameChecked: displayName,
      finalUrl: page.url(),
      consoleErrors: desk.consoleErrors,
    };
    await saveEvidence('login-lockout', measured);

    // 1st and 2nd wrong PIN: C-15 with the code and the attempts left
    expect([a1.status, a1.code, a1.details?.attempts_left]).toEqual([401, 'PIN_INVALID', 2]);
    expect(a1.message).toBe(pinInvalidText(2));
    expect(a1.banner).toContain(pinInvalidText(2));
    expect([a2.status, a2.code, a2.details?.attempts_left]).toEqual([401, 'PIN_INVALID', 1]);
    expect(a2.banner).toContain(pinInvalidText(1));
    // 3rd wrong PIN: C-16 naming the code and the time the lock ends (5 minutes)
    expect([a3.status, a3.code]).toEqual([423, 'STAFF_LOCKED']);
    expect(measured.lockedForMs).toBeGreaterThanOrEqual(299_000);
    expect(measured.lockedForMs).toBeLessThanOrEqual(301_000);
    expect(a3.message).toBe(lockedText(jam));
    expect(a3.banner).toContain(lockedText(jam));
    // correct PIN: still locked, no session
    expect([a4.status, a4.code]).toEqual([423, 'STAFF_LOCKED']);
    expect(a4.banner).toContain(lockedText(jam));
    expect(a4.setCookies.filter((c) => /pm_sid=/.test(c))).toEqual([]);
    expect(sessionAfterRightPin).toEqual([]);
    expect(guardLocked).toHaveLength(1);
    expect(guardLocked[0].failures).toBe(3);
    // S0 AC: no staff name on the page, the copy names the code
    expect(displayName.length).toBeGreaterThan(0);
    expect(measured.displayNameInLockedHtml, `staff name "${displayName}" on the locked login page`).toBe(false);
    // owner unlock: the lock row is cleared and audited
    expect(unlockStatus).toBeLessThan(400);
    expect(guardAfter.filter((g) => (g as { locked_until: number | null }).locked_until !== null)).toEqual([]);
    expect(audit.map((a) => a.action)).toEqual(expect.arrayContaining(['staff.locked', 'staff.unlocked']));
    // after the unlock the correct PIN works
    expect(a5.status).toBe(200);
    expect(page.url()).toMatch(/\/staff\/kasir/);
  });
});
