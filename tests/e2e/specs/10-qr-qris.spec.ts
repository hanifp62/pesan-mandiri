/**
 * BUILD_SPEC 13.2 release-blocking scenario 1: QR table, QRIS, kitchen, TV, phone.
 *
 * One test drives the four 13.2 devices as separate contexts: the phone (360x800 touch) orders
 * at Meja 5 and pays with QRIS through the demo settle, the kitchen tablet (1024x768 touch)
 * moves the ticket, and the TV (1920x1080) shows and calls the code. Phone and kitchen are
 * driven with touch taps. Audio, speech and SSE spies (specs/release-a/helpers.ts) record S3 on
 * the kitchen, the TV announcer's sentence and S4 (`phone_ready`) on the phone. The 5 s hold of
 * every forward kitchen step (3.4.4, 3.4.6) is checked by sampling the TV and phone screens
 * every 200 ms until 4.6 s after each tap and comparing each sample with the state read just
 * before the tap; the event arrival times and the server time of each public event cover the
 * rest of the 5 s.
 *
 * Screen-spec details the 13.2 item does not name (C4 copy keys, C6 steps, TV mode label, 11.2
 * S1, 11.6 vibration, S4 "Urungkan") are recorded as extras and graded by the rules test, so
 * they never change the scenario verdict.
 *
 * Spec: 13.2 item 1; 10.0; 10.1 C0, C1, C3, C4, C6; 10.2 S4; 10.3 D1, D2; 3.4.4; 3.4.6; 6.4;
 * 11.2, 11.3, 11.5, 11.6, 11.7; 02 C4/C6 copy; 04 3.7, 5.2, 5.5, 5.8, 6.1, 6.3; 0.3.
 * Evidence: tests/e2e/evidence/release-a/s1-*.
 */
import { expect, test } from '@playwright/test';
import {
  DEMO_STAFF,
  copyEvidence,
  openDevice,
  openStaffDevice,
  saveJson,
  snap,
  tableToken,
  usePmServer,
} from '../support';
import type { OrderSnapshot } from '../support';
import {
  GROUP,
  appendCopy,
  backdropColor,
  captureCopy,
  copyViolations,
  expectExtrasOk,
  expectNoViolations,
  extra,
  firstHeaderText,
  installSpies,
  phoneState,
  pngSize,
  primarySentence,
  readFresh,
  readSpy,
  snapFull,
  resetCopy,
  resetSpy,
  sampleUntil,
  saveExtras,
  soundSummary,
  soundsOf,
  tvState,
  waitFor,
} from './release-a/helpers';
import type { CopyCapture, ExtraCheck } from './release-a/helpers';

const pm = usePmServer();
const COPY_FILE = 's1-copy.json';
const EXTRAS_FILE = 's1-extras.json';
/**
 * The hold is 5 000 ms (3.4.4 Undo); screens are sampled until this long after each tap.
 * PM_RED_HOLD_SAMPLE_MS is set only by the one-off mutation check (sampling past the hold must
 * fail, which proves the sampler reads the live screens); the release run uses 4 600 ms.
 */
const HOLD_SAMPLE_MS = Number(process.env.PM_RED_HOLD_SAMPLE_MS || 4_600);
/** Extras wait briefly: a missing detail is recorded, not waited for. */
const EXTRA_WAIT = { timeout: 2_000 };

test('13.2-1 QR table, QRIS, kitchen, TV and phone with the 5 s hold', async ({ browser }) => {
  test.setTimeout(180_000);
  const { server, fixtures, api } = pm;
  const measured: Record<string, unknown> = { completed: false };
  const save = () => saveJson(GROUP, 's1-measured', measured);
  const extras: ExtraCheck[] = [];
  const saveX = () => saveExtras(EXTRAS_FILE, extras);
  resetCopy(COPY_FILE);
  saveX();
  save();

  // ---- devices: TV and kitchen first, so they are listening before the order exists ----
  const tv = await openDevice(browser, 'tv', server);
  await installSpies(tv.context, { fakeSpeech: true });
  const kitchen = await openStaffDevice(browser, 'kitchen', server, DEMO_STAFF.kitchen);
  await installSpies(kitchen.context);
  const phone = await openDevice(browser, 'phone', server);
  await installSpies(phone.context);
  const k = kitchen.page;
  const p = phone.page;

  await test.step('TV: /tv/demo opens and its sound is activated (D2)', async () => {
    const res = await tv.page.goto(`/tv/${fixtures.outlet_a}`);
    expect(res?.status()).toBe(200);
    await extra(extras, 'TV unlock bar text', '10.3 D2', () =>
      expect(tv.page.getByText('Ketuk layar untuk mengaktifkan suara')).toBeVisible(EXTRA_WAIT),
    );
    await tv.page.getByRole('button', { name: 'Aktifkan Suara' }).click();
    // 04 3.8 sound state. rerun-1 test fix: the header no longer labels its button with the state
    // ("Suara aktif" was a research string that breaks 0.3 Title Case buttons naming the outcome,
    // a defect by BUILD_SPEC 10.0; HCI-F03). The state is now status text beside the "Atur Suara"
    // button, which it describes.
    const soundButton = tv.page.getByRole('button', { name: 'Atur Suara' });
    await expect(soundButton).toBeVisible();
    await expect(soundButton).toHaveAccessibleDescription(/^\s*Suara aktif\s*$/);
    appendCopy(COPY_FILE, await captureCopy(tv.page, 'tv', 'empty, sound on'));
    await resetSpy(tv.page);
  });

  await test.step('kitchen: the board opens; one tap on the screen activates ticket sound (S4, 04 5.8)', async () => {
    const res = await k.goto(kitchen.session.login.redirect_to);
    expect(res?.status()).toBe(200);
    const gate = k.getByText('Bunyi tiket belum aktif. Ketuk layar sekali.');
    await expect(gate).toBeVisible();
    appendCopy(COPY_FILE, await captureCopy(k, 'staff', 'kitchen board, sound gate'));
    // "Ketuk layar sekali": a tap on a non-interactive part of the screen (the bar's own text)
    await gate.tap();
    await expect(gate).toBeHidden();
    appendCopy(COPY_FILE, await captureCopy(k, 'staff', 'kitchen board empty'));
    await resetSpy(k);
  });

  const meja5 = `/q/${tableToken(fixtures, 5)}`;
  await test.step('phone: /q/{Meja 5 token} shows "Meja 5" at first paint (C0)', async () => {
    const res = await p.goto(meja5);
    expect(res?.status()).toBe(200);
    // first paint = the server-rendered document, before any script runs
    const header = firstHeaderText(await res!.text());
    measured.first_paint_header = header;
    expect(header).toContain('Meja 5');
    await expect(p.getByRole('banner')).toContainText('Meja 5');
    await snap(p, GROUP, 's1-01-phone-menu');
    appendCopy(COPY_FILE, await captureCopy(p, 'customer', 'C1 menu Meja 5'));
  });

  await test.step('phone: adds Mie Goreng Pedas (Level 2) and Es Teh Manis (C1, C2)', async () => {
    await p.getByRole('button', { name: 'Tambah Mie Goreng Pedas' }).tap();
    const mie = p.getByRole('dialog', { name: 'Mie Goreng Pedas' });
    // Level pedas has no default (D-26): the CTA stays disabled until a level is chosen
    await expect(mie.getByRole('button', { name: /^Tambah ke Keranjang/ })).toBeDisabled();
    await mie.getByRole('radio', { name: 'Level 2' }).check();
    await expect(mie.getByRole('button', { name: 'Tambah ke Keranjang · Rp15.000' })).toBeEnabled();
    await mie.getByRole('button', { name: 'Tambah ke Keranjang · Rp15.000' }).tap();
    await expect(mie).toBeHidden();

    await p.getByRole('button', { name: 'Tambah Es Teh Manis' }).tap();
    const esTeh = p.getByRole('dialog', { name: 'Es Teh Manis' });
    await esTeh.getByRole('button', { name: 'Tambah ke Keranjang · Rp5.000' }).tap();
    await expect(esTeh).toBeHidden();
    // cart bar (C1): "{n} item · Rp{total}" and "Lihat Keranjang"
    await expect(p.getByRole('link', { name: /Lihat Keranjang/ })).toContainText('2 item · Rp20.000');
  });

  let token = '';
  await test.step('phone: checks out with QRIS (C3)', async () => {
    await p.getByRole('link', { name: /Lihat Keranjang/ }).tap();
    await expect(p.getByRole('heading', { level: 1, name: 'Keranjang' })).toBeVisible();
    await p.getByRole('radio', { name: /^QRIS/ }).check();
    const cta = p.getByRole('button', { name: 'Buat QRIS · Rp20.000' });
    await expect(cta).toBeEnabled();
    await snap(p, GROUP, 's1-02-phone-checkout');
    appendCopy(COPY_FILE, await captureCopy(p, 'customer', 'C3 checkout QRIS'));
    const created = p.waitForResponse((r) => r.url().endsWith('/api/orders') && r.request().method() === 'POST');
    await cta.tap();
    const res = await created;
    expect(res.status()).toBe(201);
    // the page navigates to the order document at once, so the token comes from its URL
    await p.waitForURL(/\/pesanan\/[A-Za-z0-9_-]{22}$/);
    token = new URL(p.url()).pathname.split('/').pop()!;
    measured.order_token = token;
  });

  await test.step('phone: C4 shows the QR, the merchant line and the countdown', async () => {
    const qr = p.locator(`img[src="/pesanan/${token}/qris.png"]`);
    await expect(qr).toBeVisible();
    const box = await qr.boundingBox();
    measured.c4_qr_css_px = box && { width: box.width, height: box.height };
    expect(box!.width).toBeGreaterThanOrEqual(256);
    expect(box!.height).toBeGreaterThanOrEqual(256);
    measured.c4_qr_backdrop = await backdropColor(qr);
    expect(measured.c4_qr_backdrop).toBe('rgb(255, 255, 255)');
    const png = await phone.context.request.get(`/pesanan/${token}/qris.png`);
    expect(png.status()).toBe(200);
    expect(png.headers()['content-type']).toBe('image/png');
    const size = pngSize(await png.body());
    measured.c4_qris_png = size;
    expect(size.width).toBeGreaterThanOrEqual(768);

    // merchant line: merchant name + C-32 (06 SEC-89)
    await expect(p.getByText('KANTIN DEMO', { exact: true })).toBeVisible();
    await expect(
      p.getByText('Pastikan nama merchant di aplikasi pembayaranmu: KANTIN DEMO. Total yang dibayar: Rp20.000.'),
    ).toBeVisible();
    // no deeplink (D-34)
    await expect(p.getByRole('link', { name: /^Buka / })).toHaveCount(0);

    // countdown mm:ss from the 15 min QRIS validity, and it runs
    const value = p.locator('#qris-countdown [data-countdown-value]');
    await expect(value).toHaveText(/^\d{2}:\d{2}$/);
    const first = (await value.textContent())!.trim();
    const seconds = (mmss: string) => Number(mmss.slice(0, 2)) * 60 + Number(mmss.slice(3));
    expect(seconds(first)).toBeGreaterThan(13 * 60);
    expect(seconds(first)).toBeLessThanOrEqual(15 * 60);
    await expect.poll(async () => seconds((await value.textContent())!.trim()), { timeout: 5_000 }).toBeLessThan(seconds(first));
    measured.c4_countdown_first = first;

    // extras: the 02 C4 copy keys 10.1 C4 names (binding per 10.0)
    // demo outlet + simulator: the QR is a simulation, so the alt is 02 c4.demo.alt, not c4.qr_alt
    await extra(extras, 'C4 QR alt text on the demo outlet c4.demo.alt', '10.1 C4; 02 c4.demo.alt', () =>
      expect(qr).toHaveAttribute('alt', 'Kode QR contoh simulasi, tidak bisa dibayar', EXTRA_WAIT),
    );
    await extra(extras, 'C4 demo panel text c4.demo.body', '10.1 C4 DemoPanel; 7.7; 02 c4.demo.body', () =>
      expect(p.getByText('Mode demo. QR ini tidak bisa dibayar dengan e-wallet sungguhan.')).toBeVisible(EXTRA_WAIT),
    );
    await extra(extras, 'C4 h1 c4.h1', '02 c4.h1', () =>
      expect(p.getByRole('heading', { level: 1 })).toHaveText('Bayar dengan QRIS', EXTRA_WAIT),
    );
    await extra(extras, 'C4 payee label c4.payee_label', '10.1 C4; 02 c4.payee_label', () =>
      expect(p.getByText('Nama penerima di aplikasimu:')).toBeVisible(EXTRA_WAIT),
    );
    await extra(extras, 'C4 amount note c4.amount_note', '10.1 C4; 02 c4.amount_note', () =>
      expect(p.getByText('Sudah termasuk semua biaya. Biaya tambahan QRIS Rp0.')).toBeVisible(EXTRA_WAIT),
    );
    await extra(extras, 'C4 countdown label c4.countdown', '02 c4.countdown', () =>
      expect(p.locator('#qris-countdown')).toContainText(/Bayar dalam\s*\d{2}:\d{2}/, EXTRA_WAIT),
    );
    saveX();
    await snapFull(p, 's1-03-phone-c4-qris');
    appendCopy(COPY_FILE, await captureCopy(p, 'customer', 'C4 QRIS', true));
    save();
  });

  let code = '';
  await test.step('demo settle: the phone shows "Lunas" and the queue code', async () => {
    const settle = p.waitForResponse((r) => r.url().endsWith(`/api/demo/orders/${token}/settle`));
    await p.getByRole('button', { name: 'Simulasikan Bayar Berhasil' }).tap();
    const res = await settle;
    expect(res.status()).toBe(200);
    const snapNow = (await res.json()) as OrderSnapshot;
    expect(snapNow.payment_status).toBe('paid');
    expect(snapNow.status).toBe('queued');
    code = snapNow.queue_code ?? '';
    measured.queue_code = code;
    // 0.3: A-023 is dine-in ("makan di sini")
    expect(code).toMatch(/^A-\d{3}$/);

    await expect(p.locator('#sr-status')).toHaveText(`Pembayaran diterima. Nomor antreanmu ${code}.`);
    // C6 hero badge: caption "Nomor antrean" and the code (two spans, no space in textContent)
    await expect(p.locator('[data-queue-hero]')).toHaveText(new RegExp(`^Nomor antrean\\s*${code}$`));
    await expect(p.getByRole('listitem').filter({ hasText: 'Lunas' }).first()).toBeVisible();
    await expect(p.getByRole('heading', { level: 1 })).toHaveText('Menunggu giliran dapur');
    await extra(extras, 'C6 progress steps Lunas, Disiapkan, Siap Diambil, Selesai; Lunas done with its time', '10.1 C6', async () => {
      const steps = (await phoneState(p)).steps;
      measured.c6_steps_paid = steps;
      expect(steps.map((s) => s.split('|')[0])).toEqual(['Lunas', 'Disiapkan', 'Siap Diambil', 'Selesai']);
      expect(steps[0]).toMatch(/^Lunas\|done\|\d{2}\.\d{2}$/);
    });
    // 11.2: phone_paid plays only when audio was unlocked before the payment (it was not here)
    measured.phone_sounds_at_paid = soundSummary(await readSpy(p));
    saveX();
    await snapFull(p, 's1-04-phone-paid');
    appendCopy(COPY_FILE, await captureCopy(p, 'customer', 'C6 paid', true));
  });

  const board = k.getByRole('region', { name: 'Papan antrean dapur' });
  const column = (name: RegExp) => board.getByRole('region', { name });
  const ANTRE = /^Antre\b/;
  const DISIAPKAN = /^Disiapkan\b/;
  const SIAP = /^Siap Diambil\b/;
  const ticket = (col: RegExp) => column(col).getByRole('article', { name: code });

  await test.step('kitchen: the ticket is in "Antre" with S3 (audio spy)', async () => {
    await expect(ticket(ANTRE)).toBeVisible({ timeout: 3_000 });
    await expect(ticket(ANTRE).getByRole('button', { name: /^Mulai Siapkan/ })).toBeVisible();
    const log = await waitFor('S3 on the kitchen board', async () => {
      const l = await readSpy(k);
      return soundsOf(l, 'S3').length > 0 ? l : undefined;
    }, 5_000);
    const paidEvent = log.sse.find((e) => e.type === 'order.paid');
    expect(paidEvent, 'order.paid reached the kitchen stream').toBeTruthy();
    const s3 = soundsOf(log, 'S3');
    measured.kitchen_sounds = soundSummary(log);
    measured.kitchen_s3_after_paid_ms = s3[0].t - paidEvent!.t;
    expect(s3).toHaveLength(1);
    expect(s3[0].t).toBeGreaterThanOrEqual(paidEvent!.t);
    // no money on the board (S4 AC)
    await expect(board).not.toContainText('Rp');
    await snap(k, GROUP, 's1-05-kitchen-antre');
    appendCopy(COPY_FILE, await captureCopy(k, 'staff', 'kitchen ticket in Antre'));
  });

  await test.step('TV: the paid code is in "Sedang Disiapkan"', async () => {
    await expect.poll(async () => (await tvState(tv.page)).prep, { timeout: 5_000 }).toContain(code);
    const log = await readSpy(tv.page);
    measured.tv_after_paid = { sounds: soundSummary(log), sse: log.sse.map((e) => e.type) };
    await extra(extras, 'TV plays S1 tv_new_order once when the code is queued (new_order_chime default on)', '11.2; 3.1 tv_new_order_chime DEFAULT 1', async () => {
      const l = await waitFor('S1 on the TV', async () => {
        const x = await readSpy(tv.page);
        return soundsOf(x, 'S1').length > 0 ? x : undefined;
      }, 3_000);
      const queued = l.sse.find((e) => e.type === 'tv.order_queued');
      expect(queued).toBeTruthy();
      expect(soundsOf(l, 'S1')).toHaveLength(1);
      expect(soundsOf(l, 'S1')[0].t).toBeGreaterThanOrEqual(queued!.t);
    });
    saveX();
    await snap(tv.page, GROUP, 's1-06-tv-queued');
    appendCopy(COPY_FILE, await captureCopy(tv.page, 'tv', 'code queued'));
  });

  await test.step('phone: sound activated on C6 (11.6)', async () => {
    await p.getByRole('button', { name: 'Aktifkan Bunyi dan Getar' }).tap();
    await expect(p.getByText('Bunyi aktif. Pastikan volume HP menyala.')).toBeVisible();
    await resetSpy(p);
    await resetSpy(tv.page);
    save();
  });

  /** Taps a forward step and returns the tap time and the server's step time and undo deadline. */
  const tapStep = async (col: RegExp, button: RegExp, to: string) => {
    const transition = k.waitForResponse((r) => /\/api\/staff\/orders\/[^/]+\/transition$/.test(new URL(r.url()).pathname) && r.request().method() === 'POST');
    const tap = Date.now();
    await ticket(col).getByRole('button', { name: button }).tap();
    const res = await transition;
    expect(res.status()).toBe(200);
    const body = (await res.json()) as { applied: boolean; ticket: { status: string; last_transition: { at: number; undo_until: number | null; to: string } } };
    expect(body.applied).toBe(true);
    expect(body.ticket.status).toBe(to);
    const last = body.ticket.last_transition;
    expect(last.to).toBe(to);
    // 3.4.4: undo window and public hold are both 5 s
    expect(last.undo_until! - last.at).toBe(5_000);
    return { tap, at: last.at, undoUntil: last.undo_until! };
  };

  const both = async () => ({ tv: await tvState(tv.page), phone: await phoneState(p) });
  type Both = Awaited<ReturnType<typeof both>>;
  /** "Within 5 s nothing changes on TV and phone": every sample equals the state before the tap. */
  const expectUnchanged = (samples: Array<{ t: number; value: Both }>, before: Both, tap: number) => {
    expect(samples.length, 'samples inside the hold').toBeGreaterThanOrEqual(15);
    for (const s of samples) {
      expect(s.value.phone, `phone at +${s.t - tap} ms`).toEqual(before.phone);
      expect(s.value.tv, `TV at +${s.t - tap} ms`).toEqual(before.tv);
    }
  };

  await test.step('kitchen "Mulai Siapkan": TV and phone unchanged for 5 s, then the phone shows "preparing"', async () => {
    const before = await both();
    measured.before_preparing = before;
    expect(before.phone.h1).toEqual(['Menunggu giliran dapur']);
    expect(before.tv.prep).toContain(code);
    const step = await tapStep(ANTRE, /^Mulai Siapkan/, 'preparing');
    // staff views show the real status at once (3.4.6 rule 4)
    await expect(ticket(DISIAPKAN)).toBeVisible({ timeout: 1_000 });
    await extra(extras, 'kitchen ticket shows "Urungkan" with a countdown after a forward tap', '10.2 S4', () =>
      expect(ticket(DISIAPKAN).getByRole('button', { name: /^Urungkan/ })).toBeVisible(EXTRA_WAIT),
    );
    let midOrder: OrderSnapshot | undefined;
    const samples = await sampleUntil(step.tap + HOLD_SAMPLE_MS, async () => {
      if (!midOrder && Date.now() - step.tap > 2_000) midOrder = await api.order(token);
      return both();
    });
    measured.hold_preparing = { samples: samples.length, first_t: samples[0]?.t - step.tap, last_t: samples.at(-1)!.t - step.tap };
    expectUnchanged(samples, before, step.tap);
    // a public snapshot fetched inside the hold shows the "from" status without its time (3.4.6 rule 4, 5)
    expect(midOrder!.status).toBe('queued');
    expect(midOrder!.preparing_at).toBeNull();

    await expect(p.getByRole('heading', { level: 1 })).toHaveText('Pesanan sedang disiapkan', { timeout: 8_000 });
    const log = await readSpy(p);
    const ev = log.sse.find((e) => e.type === 'order' && (JSON.parse(e.data) as OrderSnapshot).status === 'preparing');
    expect(ev).toBeTruthy();
    const evSnap = JSON.parse(ev!.data) as OrderSnapshot;
    measured.phone_preparing_after_tap_ms = ev!.t - step.tap;
    expect(evSnap.server_now).toBeGreaterThanOrEqual(step.undoUntil);
    expect(ev!.t - step.tap).toBeGreaterThanOrEqual(4_900);
    // TV: "preparing" has no visible change (3.4.5), the code stays in "Sedang Disiapkan"
    expect((await tvState(tv.page)).prep).toContain(code);
    saveX();
    await snap(p, GROUP, 's1-07-phone-preparing');
    save();
  });

  await test.step('kitchen "Tandai Siap": TV and phone unchanged for 5 s, then the TV calls the code', async () => {
    const before = await both();
    measured.before_ready = before;
    expect(before.tv.prep).toContain(code);
    expect(before.tv.call).toBe('idle_empty');
    expect(before.phone.h1).toEqual(['Pesanan sedang disiapkan']);
    await resetSpy(tv.page);
    await resetSpy(p);

    const step = await tapStep(DISIAPKAN, /^Tandai Siap/, 'ready');
    await expect(ticket(SIAP)).toBeVisible({ timeout: 1_000 });
    let midOrder: OrderSnapshot | undefined;
    let midTv: { preparing: Array<{ code: string }>; ready: Array<{ code: string }>; call: { code: string } | null } | undefined;
    const samples = await sampleUntil(step.tap + HOLD_SAMPLE_MS, async () => {
      if (!midOrder && Date.now() - step.tap > 2_000) {
        midOrder = await api.order(token);
        midTv = await api.get(`/api/tv/${fixtures.outlet_a}/snapshot`);
      }
      return both();
    });
    await saveJson(GROUP, 's1-hold-ready-samples', samples.map((s) => ({ ms: s.t - step.tap, ...s.value })));
    measured.hold_ready = { samples: samples.length, last_t: samples.at(-1)!.t - step.tap };
    expectUnchanged(samples, before, step.tap);
    expect(midOrder!.status).toBe('preparing');
    expect(midOrder!.ready_at).toBeNull();
    expect(midTv!.preparing.map((e) => e.code)).toContain(code);
    expect(midTv!.ready.map((e) => e.code)).not.toContain(code);
    expect(midTv!.call?.code ?? null).not.toBe(code);
    // nothing was announced inside the hold
    const holdTv = await readSpy(tv.page);
    expect(holdTv.sse.filter((e) => e.type === 'tv.order_ready')).toEqual([]);
    expect(holdTv.speech.filter((e) => e.text)).toEqual([]);
    expect(soundsOf(holdTv, 'S2')).toEqual([]);
    const holdPhone = await readSpy(p);
    expect(soundsOf(holdPhone, 'S4')).toEqual([]);

    // after the hold: the code moves to the live call card
    const call = tv.page.locator('#tv-call');
    await expect(call).toHaveAttribute('data-call', 'live', { timeout: 8_000 });
    await expect(tv.page.locator('#tv-call-code')).toHaveText(code);
    await expect(call).toContainText('Dipanggil sekarang');
    await expect.poll(async () => (await tvState(tv.page)).prep).not.toContain(code);
    await extra(extras, 'TV live call card shows the mode label "Makan di sini" for an A- code', '10.3 D1; 04 3.7', () =>
      expect(call).toContainText('Makan di sini', EXTRA_WAIT),
    );
    const tvLog = await readSpy(tv.page);
    const readyEv = tvLog.sse.find((e) => e.type === 'tv.order_ready');
    expect(readyEv).toBeTruthy();
    measured.tv_ready_after_tap_ms = readyEv!.t - step.tap;
    expect(readyEv!.t - step.tap).toBeGreaterThanOrEqual(4_900);
    const payload = JSON.parse(readyEv!.data) as { call: { code: string; kind: string; speech: { primary: string } | null } };
    expect(payload.call.code).toBe(code);
    expect(payload.call.kind).toBe('first');
    // 04 6.1 / 6.3: the server's sentence for this code
    const primary = primarySentence(code);
    measured.primary_sentence = primary;
    expect(payload.call.speech?.primary).toBe(primary);
    await snap(tv.page, GROUP, 's1-08-tv-live-call');
    appendCopy(COPY_FILE, await captureCopy(tv.page, 'tv', 'live call'));

    // the announcer receives the primary sentence: S2, then the voice 1.2 s later (11.3, 11.5)
    const spoken = await waitFor('the primary sentence on the TV speech engine', async () => {
      const l = await readSpy(tv.page);
      const s = l.speech.find((e) => e.text === primary);
      return s ? { log: l, s } : undefined;
    }, 6_000);
    await saveJson(GROUP, 's1-spy-tv', { sounds: soundSummary(spoken.log), speech: spoken.log.speech, sse: spoken.log.sse });
    expect(spoken.s.lang).toBe('id-ID');
    expect(spoken.s.rate).toBe(0.95);
    measured.tv_voice = spoken.s.voice;
    const firstText = spoken.log.speech.find((e) => e.text);
    expect(firstText?.text, 'the first sentence spoken for the call').toBe(primary);
    const s2 = soundsOf(spoken.log, 'S2');
    expect(s2.length).toBeGreaterThanOrEqual(1);
    measured.tv_voice_after_s2_ms = spoken.s.t - s2[0].t;
    expect(spoken.s.t - s2[0].t).toBeGreaterThanOrEqual(1_000);
    expect(spoken.s.t - s2[0].t).toBeLessThanOrEqual(2_500);

    // the phone shows ready and plays phone_ready (S4)
    await expect(p.getByRole('heading', { level: 1 })).toHaveText('Pesanan siap diambil', { timeout: 8_000 });
    await expect(p.locator('#sr-alert')).toHaveText(`Pesanan ${code} siap diambil.`);
    await expect(p.getByRole('button', { name: 'Matikan Bunyi' })).toBeVisible();
    const phoneLog = await waitFor('phone_ready (S4) on the phone', async () => {
      const l = await readSpy(p);
      return soundsOf(l, 'S4').length > 0 ? l : undefined;
    }, 5_000);
    const phoneReady = phoneLog.sse.find((e) => e.type === 'order' && (JSON.parse(e.data) as OrderSnapshot).status === 'ready');
    expect(phoneReady).toBeTruthy();
    const phoneSnap = JSON.parse(phoneReady!.data) as OrderSnapshot;
    expect(phoneSnap.server_now).toBeGreaterThanOrEqual(step.undoUntil);
    measured.phone_ready_after_tap_ms = phoneReady!.t - step.tap;
    expect(phoneReady!.t - step.tap).toBeGreaterThanOrEqual(4_900);
    const s4 = soundsOf(phoneLog, 'S4');
    measured.phone_s4_after_ready_event_ms = s4[0].t - phoneReady!.t;
    measured.phone_vibrate = phoneLog.vibrate;
    expect(s4[0].t).toBeGreaterThanOrEqual(phoneReady!.t);
    expect(s4[0].t - phoneReady!.t).toBeLessThan(3_000);
    await extra(extras, 'phone vibrates [200, 100, 200, 100, 400] with the ready sound', '11.6', async () => {
      expect(phoneLog.vibrate.map((v) => v.pattern)).toContainEqual([200, 100, 200, 100, 400]);
    });
    await extra(extras, 'C6 ready: "Siap Diambil" is the current step with its time', '10.1 C6', async () => {
      const steps = (await phoneState(p)).steps;
      measured.c6_steps_ready = steps;
      expect(steps[2]).toMatch(/^Siap Diambil\|current\|\d{2}\.\d{2}$/);
    });
    saveX();
    await saveJson(GROUP, 's1-spy-phone', { sounds: soundSummary(phoneLog), vibrate: phoneLog.vibrate, sse: phoneLog.sse.map((e) => ({ t: e.t, type: e.type })) });
    await snapFull(p, 's1-09-phone-ready');
    appendCopy(COPY_FILE, await captureCopy(p, 'customer', 'C6 ready', true));
    save();
  });

  await test.step('kitchen "Tandai Diambil": TV and phone unchanged for 5 s, then the TV removes the code', async () => {
    await resetSpy(tv.page);
    const before = await both();
    measured.before_completed = before;
    expect(before.tv.call).toBe('live');
    expect(before.tv.callCode).toBe(code);
    expect(before.phone.h1).toEqual(['Pesanan siap diambil']);
    const step = await tapStep(SIAP, /^Tandai Diambil/, 'completed');
    const samples = await sampleUntil(step.tap + HOLD_SAMPLE_MS, both);
    measured.hold_completed = { samples: samples.length, last_t: samples.at(-1)!.t - step.tap };
    expectUnchanged(samples, before, step.tap);
    await expect.poll(async () => tvState(tv.page), { timeout: 8_000 }).toMatchObject({ call: 'idle_empty' });
    const after = await tvState(tv.page);
    expect(after.prep).not.toContain(code);
    expect(after.ready).not.toContain(code);
    // visible text only: the hidden call-card element keeps its last text (not shown, not in the a11y tree)
    await expect(tv.page.getByRole('region', { name: 'Siap Diambil' })).not.toContainText(code, { useInnerText: true });
    const log = await readSpy(tv.page);
    const removed = log.sse.find((e) => e.type === 'tv.order_removed');
    expect(removed).toBeTruthy();
    expect(JSON.parse(removed!.data)).toMatchObject({ code });
    measured.tv_removed_after_tap_ms = removed!.t - step.tap;
    expect(removed!.t - step.tap).toBeGreaterThanOrEqual(4_900);
    await expect(p.getByRole('heading', { level: 1 })).toHaveText('Pesanan selesai', { timeout: 8_000 });
    measured.phone_after_collected = await phoneState(p);
    // the board drops the collected ticket from "Siap Diambil" (it moves to "Baru Selesai")
    await expect(ticket(SIAP)).toBeHidden({ timeout: 8_000 });
    await snap(tv.page, GROUP, 's1-10-tv-removed');
    appendCopy(COPY_FILE, await captureCopy(tv.page, 'tv', 'after collected'));
    appendCopy(COPY_FILE, await captureCopy(k, 'staff', 'kitchen after collected'));
  });

  measured.console_errors = { phone: phone.consoleErrors, kitchen: kitchen.consoleErrors, tv: tv.consoleErrors };
  measured.completed = true;
  saveX();
  save();
  await copyEvidence(GROUP, server.logPath, 's1-server.log');
});

test('13.2-1 rules: copy, branding, privacy, honesty and screen details on the scenario 1 screens', async () => {
  const measured = readFresh<{ completed: boolean }>('s1-measured.json');
  expect(measured.completed, 'the scenario 1 test finished, so every screen was captured').toBe(true);
  const captures = readFresh<CopyCapture[]>(COPY_FILE);
  test.info().annotations.push({ type: 'captures', description: captures.map((c) => `${c.surface}:${c.state}`).join(', ') });
  expect(captures.length, 'screens captured by the scenario 1 test').toBeGreaterThanOrEqual(11);
  expectNoViolations(
    copyViolations(captures, {
      tvForbidden: ['Rp', 'Meja 5', 'Mie Goreng Pedas', 'Es Teh Manis', 'QRIS'],
    }),
  );
  expectExtrasOk(readFresh<ExtraCheck[]>(EXTRAS_FILE));
});

test('10.0 C-06 honesty: the C4 dialogs after the QR was shown', async ({ browser }) => {
  const { api, fixtures, server } = pm;
  const order = await api.placeOrder({ tableToken: tableToken(fixtures, 6), payment: 'qris', lines: [{ item: 'Air Mineral' }] });
  const phone = await openDevice(browser, 'phone', server);
  const p = phone.page;
  await p.goto(order.order_url);
  await expect(p.locator(`img[src="/pesanan/${order.public_token}/qris.png"]`)).toBeVisible();
  const captures = [await captureCopy(p, 'customer', 'C4', true)];

  await p.getByRole('button', { name: 'Batalkan Pesanan' }).tap();
  const cancel = p.getByRole('dialog', { name: 'Batalkan pesanan ini?' });
  await expect(cancel).toBeVisible();
  captures.push(await captureCopy(p, 'customer', 'C4 cancel dialog', true));
  await cancel.getByRole('button', { name: 'Kembali' }).tap();
  await expect(cancel).toBeHidden();

  await p.getByRole('button', { name: 'Bayar di Kasir' }).tap();
  const toCash = p.getByRole('dialog', { name: 'Ganti ke bayar tunai?' });
  await expect(toCash).toBeVisible();
  captures.push(await captureCopy(p, 'customer', 'C4 switch-to-cash dialog', true));
  await snap(p, GROUP, 's1-11-phone-c4-switch-dialog');
  await toCash.getByRole('button', { name: 'Tetap Bayar QRIS' }).tap();
  await expect(toCash).toBeHidden();

  // nothing changed: the order still waits for its QRIS payment
  expect(await api.order(order.public_token)).toMatchObject({ status: 'pending_payment', payment_method: 'qris' });
  await saveJson(GROUP, 's1-honesty-c4', captures.map((c) => ({ state: c.state, text: c.text })));
  expectNoViolations(copyViolations(captures));
});
