/**
 * Typed HTTP calls to the server under test, matching the real routes and DTOs:
 * the `/_test/*` hooks (BUILD_SPEC 5.7, `crates/pos-server/src/routes.rs`), the demo settlement
 * endpoints (5.3, 5.4, 06 SEC-25), customer reads and order placement used for setup (5.3,
 * `pos_core::api::{menu, order}`), and staff login with the session CSRF token (4.7,
 * `pos_core::api::staff`).
 *
 * CSRF (2.10 step 8): unsafe requests from Node carry no `Sec-Fetch-Site`, so every POST here
 * sends `Origin: <POS_PUBLIC_BASE_URL>`; staff API calls add `X-CSRF-Token`.
 */
import { randomUUID } from 'node:crypto';
import { request as playwrightRequest } from '@playwright/test';
import type { APIRequestContext, APIResponse, BrowserContext, Page } from '@playwright/test';

// ----- DTOs (field names and enum values as serialized by pos-core) -----

export type Role = 'owner' | 'manager' | 'cashier' | 'kitchen';
export type OrderStatus = 'pending_payment' | 'queued' | 'preparing' | 'ready' | 'completed' | 'cancelled' | 'voided';
export type PaymentStatus = 'unpaid' | 'pending' | 'paid' | 'expired' | 'failed' | 'refunded';
export type AttemptStatus =
  | 'creating'
  | 'pending'
  | 'paid'
  | 'expired'
  | 'failed'
  | 'cancelled'
  | 'refunded'
  | 'paid_unapplied';
export type PaymentMethod = 'qris' | 'cash';
export type ServiceMode = 'dine_in' | 'takeaway';
export type Channel = 'qr_table' | 'qr_counter' | 'cashier';
/** The 2.11 job names `/_test/run-jobs {"job": name}` accepts. */
export type JobName =
  | 'announce_held'
  | 'process_payment_events'
  | 'sweep_expired'
  | 'day_rollover'
  | 'purge_pii'
  | 'housekeeping'
  | 'maintenance';
/** Body of `/_test/advance-clock`: exactly one non-negative integer key. */
export type ClockAdvance = { minutes: number } | { ms: number };

/** `GET /_test/fixtures` (3.9.3, `pos_core::seed::FixtureData`). */
export interface FixtureTable {
  number: number;
  id: string;
  /** Current QR token: `/q/{token}`. */
  token: string;
}
export interface FixtureStaff {
  staff_code: string;
  role: Role;
  outlet_slug: string;
  pin: string;
}
export interface Fixtures {
  /** Demo outlet slug, `demo`. */
  outlet_a: string;
  /** Fixture outlet B slug, `uji-b`. */
  outlet_b: string;
  tables_a: FixtureTable[];
  tables_b: FixtureTable[];
  /** Mie Goreng Pedas. */
  item_a: string;
  /** Level 0 of Mie Goreng Pedas. */
  opt_a1: string;
  /** Level 1 of Mie Goreng Pedas. */
  opt_a2: string;
  /** Lumpia Sayur (seeded Habis). */
  item_sold: string;
  /** Air Mineral. */
  item_a3: string;
  /** Teh Hangat B. */
  item_b: string;
  /** Besar B. */
  opt_b1: string;
  /** OWNERA, MANAGERA, KASIRA, KASIR2A, DAPURA (outlet A) and KASIRB (outlet B). */
  staff: FixtureStaff[];
}

export interface OutletBrief {
  id: string;
  slug: string;
  display_name: string;
  logo_url: string | null;
  is_demo: boolean;
  utc_offset_minutes: number;
  gateway_mode: 'simulator' | 'midtrans';
  pickup_instruction: string;
  privacy_url: string;
}
export interface RateLine {
  label: string;
  rate_bp: number;
  amount: number;
}
export interface Totals {
  subtotal: number;
  tax: RateLine | null;
  service: RateLine | null;
  qris_fee: number;
  total: number;
  item_count: number;
}
export interface OrderLine {
  item_id: string | null;
  name: string;
  qty: number;
  unit_price: number;
  options: Array<{ option_id: string | null; group_name: string; option_name: string; price_delta: number }>;
  option_labels: string[];
  options_price: number;
  line_total: number;
  note: string | null;
}
export interface QrisView {
  status: AttemptStatus;
  image_url: string;
  amount: number;
  expires_at: number;
  merchant_name: string | null;
  qr_shown: boolean;
}
export interface BillView {
  /** Compact code, e.g. `K7P4Q2`. */
  code: string;
  /** Display form, e.g. `K7P-4Q2`. */
  display_code: string;
  /** QR payload `PM-XXX-XXX`. */
  qr_payload: string;
  expires_at: number;
  extensions_left: number;
  can_extend: boolean;
}
/** `GET /api/orders/{token}` and every customer order response (`pos_core::api::OrderSnapshot`). */
export interface OrderSnapshot {
  version: number;
  server_now: number;
  public_token: string;
  status: OrderStatus;
  payment_status: PaymentStatus;
  payment_method: PaymentMethod;
  channel: Channel;
  service_mode: ServiceMode;
  table_label: string | null;
  table_source: 'qr' | 'manual' | null;
  nickname: string | null;
  outlet: OutletBrief;
  lines: OrderLine[];
  totals: Totals;
  qris: QrisView | null;
  bill: BillView | null;
  payment_error: { code: string; retryable: boolean } | null;
  switchable_to: PaymentMethod | null;
  cancellable: boolean;
  qris_available: boolean;
  queue_code: string | null;
  ahead_count: number | null;
  created_at: number;
  paid_at: number | null;
  preparing_at: number | null;
  ready_at: number | null;
  completed_at: number | null;
  cancelled_at: number | null;
  voided_at: number | null;
  refunded_at: number | null;
  last_called_at: number | null;
  cancelled_by: 'customer' | 'cashier' | 'system' | null;
  void_reason: string | null;
  replaced_by: string | null;
  receipt_url: string | null;
  menu_url: string;
  cash_received: number | null;
  change_due: number | null;
  payment_ref: string | null;
  late_payment: Record<string, unknown> | null;
  refund: Record<string, unknown> | null;
  can_forget_name: boolean;
  qris_disabled_notice: boolean;
}
/** 201 of `POST /api/orders`. */
export interface OrderCreated {
  public_token: string;
  /** `/pesanan/{token}`. */
  order_url: string;
  order: OrderSnapshot;
}
export interface MenuOption {
  id: string;
  name: string;
  price_delta: number;
  is_default: boolean;
  available: boolean;
}
export interface MenuOptionGroup {
  id: string;
  name: string;
  min_select: number;
  max_select: number;
  options: MenuOption[];
}
export interface MenuItem {
  id: string;
  name: string;
  description: string | null;
  price: number;
  photo_url: string | null;
  thumb_url: string | null;
  prep_minutes: number | null;
  available: boolean;
  option_groups: MenuOptionGroup[];
}
/** `GET /api/outlets/{slug}/menu` (`pos_core::api::MenuSnapshot`; `outlet` carries more keys). */
export interface MenuSnapshot {
  menu_version: string;
  rendered_at: number;
  server_now: number;
  seq: number;
  boot_id: string;
  context: {
    kind: 'table' | 'counter';
    table_label: string | null;
    table_source: 'qr' | 'manual' | null;
    table_token: string | null;
    table_number: number | null;
  } | null;
  outlet: OutletBrief & { is_open: boolean; ordering_paused: boolean; qris_available: boolean; [key: string]: unknown };
  categories: Array<{ id: string; name: string; items: MenuItem[] }>;
}
/** 200 of `POST /api/orders/quote` (the fields the helpers read). */
export interface Quote {
  menu_version: string;
  totals: Totals;
  all_available: boolean;
  lines: Array<{ key: string | null; available: boolean; unavailable_reason: string | null; [key: string]: unknown }>;
  [key: string]: unknown;
}

export interface StaffBrief {
  staff_id: string;
  display_name: string;
  role: Role;
  outlet: OutletBrief;
}
/** 200 of `POST /api/staff/login`. */
export interface LoginResponse {
  staff: StaffBrief;
  /** Send as `X-CSRF-Token`; the same value pages render in `<meta name="csrf-token">`. */
  csrf_token: string;
  /** Role home: `/staff/kasir` or `/staff/antrean`. */
  redirect_to: string;
  server_now: number;
}
/** `pos_core::api::StaffOrderView` (main fields). */
export interface StaffOrderView {
  order_id: string;
  public_token: string;
  version: number;
  queue_code: string | null;
  bill_code: string | null;
  status: OrderStatus;
  payment_status: PaymentStatus;
  payment_method: PaymentMethod;
  channel: Channel;
  service_mode: ServiceMode;
  table_label: string | null;
  total: number;
  item_count: number;
  [key: string]: unknown;
}
/** 200 of the counter order routes, e.g. `POST /api/demo/staff/orders/{id}/settle`. */
export interface CounterOrderView {
  order: StaffOrderView;
  qris: QrisView | null;
  payment_error: { code: string; retryable: boolean } | null;
}

/** The body of every `/api` error (5.8, `pos_core::error`). */
export interface ApiErrorBody {
  error: {
    code: string;
    message: string;
    retryable: boolean;
    details: unknown;
    fields: Array<{ field: string; [key: string]: unknown }>;
  };
}

/** A non-2xx answer; `code` is the 5.8 error code when the body had one. */
export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly code: string | undefined,
    readonly body: string,
    what: string,
  ) {
    super(`${what}: HTTP ${status}${code ? ` ${code}` : ''} ${body.slice(0, 300)}`);
    this.name = 'ApiError';
  }

  static async from(res: APIResponse, what: string): Promise<ApiError> {
    const body = await res.text();
    let code: string | undefined;
    try {
      code = (JSON.parse(body) as Partial<ApiErrorBody>).error?.code;
    } catch {
      // not JSON
    }
    return new ApiError(res.status(), code, body, what);
  }
}

async function json<T>(res: APIResponse, what: string): Promise<T> {
  if (!res.ok()) throw await ApiError.from(res, what);
  if (res.status() === 204) return undefined as T;
  return (await res.json()) as T;
}

export type Method = 'GET' | 'HEAD' | 'POST' | 'PUT' | 'PATCH' | 'DELETE';

export interface CallOptions {
  /** Extra headers; they win over the defaults (e.g. a wrong `Origin` for a CSRF test). */
  headers?: Record<string, string>;
  /** Sends `Idempotency-Key` (4.6); `true` sends a fresh UUID. */
  idempotencyKey?: string | true;
  /** Sends `X-PM-Background: 1`: a timer-driven call that never refreshes the staff idle timer (4.7). */
  background?: boolean;
}

function headersFor(method: Method, origin: string, options: CallOptions, csrf?: string): Record<string, string> {
  const headers: Record<string, string> = {};
  if (method !== 'GET' && method !== 'HEAD') {
    headers.Origin = origin;
    if (csrf) headers['X-CSRF-Token'] = csrf;
  }
  if (options.idempotencyKey) {
    headers['Idempotency-Key'] = options.idempotencyKey === true ? randomUUID() : options.idempotencyKey;
  }
  if (options.background) headers['X-PM-Background'] = '1';
  return { ...headers, ...options.headers };
}

/** Sends one request; JSON bodies for objects, no body for `undefined`; redirects are not followed. */
function send(
  http: APIRequestContext,
  method: Method,
  url: string,
  body: unknown,
  headers: Record<string, string>,
): Promise<APIResponse> {
  return http.fetch(url, {
    method,
    headers,
    ...(body === undefined ? {} : { data: body }),
    failOnStatusCode: false,
    maxRedirects: 0,
  });
}

// ----- fixtures -----

/** The QR token of table `number` (outlet A by default); throws when it does not exist. */
export function tableToken(fixtures: Fixtures, number: number, outlet: 'a' | 'b' = 'a'): string {
  const table = (outlet === 'a' ? fixtures.tables_a : fixtures.tables_b).find((t) => t.number === number);
  if (!table) throw new Error(`no table ${number} in outlet ${outlet}`);
  return table.token;
}

/** The fixture account with this staff code (e.g. `KASIRA`); throws when it does not exist. */
export function fixtureStaff(fixtures: Fixtures, staffCode: string): FixtureStaff {
  const staff = fixtures.staff.find((s) => s.staff_code === staffCode);
  if (!staff) throw new Error(`no fixture staff ${staffCode}`);
  return staff;
}

/** The demo accounts of 3.9.1 (printed on the demo login page; not in `/_test/fixtures`). */
export const DEMO_STAFF: Readonly<Record<'owner' | 'cashier' | 'kitchen', FixtureStaff>> = Object.freeze({
  owner: { staff_code: 'PEMILIK', role: 'owner', outlet_slug: 'demo', pin: '111111' },
  cashier: { staff_code: 'KASIR', role: 'cashier', outlet_slug: 'demo', pin: '222222' },
  kitchen: { staff_code: 'DAPUR', role: 'kitchen', outlet_slug: 'demo', pin: '333333' },
});

// ----- menu lookups and order placement -----

/** The menu item with exactly this name; throws when absent. */
export function findItem(menu: MenuSnapshot, name: string): MenuItem {
  for (const category of menu.categories) {
    const item = category.items.find((i) => i.name === name);
    if (item) return item;
  }
  throw new Error(`no menu item named ${JSON.stringify(name)}`);
}

/** The option of `item` with exactly this name (any group); throws when absent. */
export function findOption(item: MenuItem, name: string): MenuOption {
  for (const group of item.option_groups) {
    const option = group.options.find((o) => o.name === name);
    if (option) return option;
  }
  throw new Error(`${JSON.stringify(item.name)} has no option named ${JSON.stringify(name)}`);
}

/** One cart line by menu names, e.g. `{ item: 'Mie Goreng Pedas', options: ['Level 2'] }`. */
export interface CartLine {
  item: string;
  qty?: number;
  /** Option names; a required group left out gets its default option, as the item sheet does. */
  options?: string[];
  note?: string;
}

export interface PlaceOrderInput {
  /** Table QR token (`tableToken(fixtures, 5)`); omit for a counter (takeaway) order. */
  tableToken?: string;
  /** Outlet slug; default `demo`. */
  outlet?: string;
  payment: PaymentMethod;
  lines: CartLine[];
  /** Default `dine_in` at a table, `takeaway` at the counter. */
  serviceMode?: ServiceMode;
  nickname?: string;
}

function lineInput(menu: MenuSnapshot, line: CartLine, index: number) {
  const item = findItem(menu, line.item);
  const optionIds = (line.options ?? []).map((name) => findOption(item, name).id);
  for (const group of item.option_groups) {
    if (group.min_select < 1 || group.options.some((o) => optionIds.includes(o.id))) continue;
    const fallback = group.options.find((o) => o.is_default);
    if (!fallback) throw new Error(`${JSON.stringify(item.name)} needs a choice in ${JSON.stringify(group.name)}`);
    optionIds.push(fallback.id);
  }
  return {
    key: `line-${index}`,
    item_id: item.id,
    qty: line.qty ?? 1,
    option_ids: optionIds,
    note: line.note ?? null,
    seen_unit_price: item.price,
  };
}

// ----- the API client (one customer device: its own cookie jar and `pm_dev`) -----

export class PmApi {
  private constructor(
    /** The underlying request context (base URL = the server URL). */
    readonly http: APIRequestContext,
    readonly origin: string,
  ) {}

  /** A client for `server`; call `dispose()` when done. A second client is a second customer device. */
  static async open(server: { url: string; origin: string }): Promise<PmApi> {
    return new PmApi(await playwrightRequest.newContext({ baseURL: server.url }), server.origin);
  }

  dispose(): Promise<void> {
    return this.http.dispose();
  }

  /** Any request; never throws on a status. Unsafe methods carry `Origin`. */
  raw(method: Method, path: string, body?: unknown, options: CallOptions = {}): Promise<APIResponse> {
    return send(this.http, method, path, body, headersFor(method, this.origin, options));
  }

  /** GET and parse JSON; throws {@link ApiError} on a non-2xx status. */
  async get<T>(path: string, options: CallOptions = {}): Promise<T> {
    return json<T>(await this.raw('GET', path, undefined, options), `GET ${path}`);
  }

  /** POST (JSON body unless `undefined`) and parse JSON; `undefined` for 204; throws {@link ApiError}. */
  async post<T>(path: string, body?: unknown, options: CallOptions = {}): Promise<T> {
    return json<T>(await this.raw('POST', path, body, options), `POST ${path}`);
  }

  /** `GET /_test/fixtures`. Re-read after QR regeneration: tokens are the current ones. */
  fixtures(): Promise<Fixtures> {
    return this.get<Fixtures>('/_test/fixtures');
  }

  /** `POST /_test/advance-clock`: moves the server business clock forward (204). */
  async advanceClock(by: ClockAdvance): Promise<void> {
    await this.post<void>('/_test/advance-clock', by);
  }

  /** `POST /_test/run-jobs`: `{}` runs announce_held, process_payment_events, sweep_expired and day_rollover; a name runs one job. */
  async runJobs(job?: JobName): Promise<void> {
    await this.post<void>('/_test/run-jobs', job ? { job } : {});
  }

  /** `POST /_test/reset-limits`: clears every rate-limit bucket (not lockouts or the device ceiling). */
  async resetLimits(): Promise<void> {
    await this.post<void>('/_test/reset-limits');
  }

  /** The server business clock (`server_now` of the menu snapshot). */
  async serverNow(slug = 'demo'): Promise<number> {
    return (await this.menu(slug)).server_now;
  }

  /** `GET /api/outlets/{slug}/menu`, with the table context when `tableToken` is given. */
  menu(slug = 'demo', tableToken?: string): Promise<MenuSnapshot> {
    const query = tableToken ? `?table_token=${encodeURIComponent(tableToken)}` : '';
    return this.get<MenuSnapshot>(`/api/outlets/${slug}/menu${query}`);
  }

  /** `GET /api/orders/{token}`. */
  order(token: string): Promise<OrderSnapshot> {
    return this.get<OrderSnapshot>(`/api/orders/${token}`);
  }

  /** `POST /api/demo/orders/{token}/settle`: the simulator pays the active QRIS charge. */
  demoSettle(token: string): Promise<OrderSnapshot> {
    return this.post<OrderSnapshot>(`/api/demo/orders/${token}/settle`);
  }

  /** `POST /api/demo/orders/{token}/fail`: the simulator fails the active QRIS charge. */
  demoFail(token: string): Promise<OrderSnapshot> {
    return this.post<OrderSnapshot>(`/api/demo/orders/${token}/fail`);
  }

  /** Quote then `POST /api/orders` with a fresh `Idempotency-Key` and the quoted total. */
  async placeOrder(input: PlaceOrderInput): Promise<OrderCreated> {
    const slug = input.outlet ?? 'demo';
    const menu = await this.menu(slug, input.tableToken);
    const context = input.tableToken
      ? { kind: 'table', table_token: input.tableToken }
      : { kind: 'counter', outlet_slug: slug };
    const serviceMode: ServiceMode = input.serviceMode ?? (input.tableToken ? 'dine_in' : 'takeaway');
    const lines = input.lines.map((line, i) => lineInput(menu, line, i));
    const quote = await this.post<Quote>('/api/orders/quote', {
      context,
      service_mode: serviceMode,
      lines,
      menu_version: menu.menu_version,
    });
    return this.post<OrderCreated>(
      '/api/orders',
      {
        context,
        service_mode: serviceMode,
        nickname: input.nickname ?? null,
        payment_method: input.payment,
        lines,
        menu_version: quote.menu_version,
        expected_total: quote.totals.total,
      },
      { idempotencyKey: true },
    );
  }
}

// ----- staff sessions -----

export interface StaffCredentials {
  staff_code: string;
  pin: string;
  /** Required while two outlets are active (the fixture seed): `demo` or `uji-b`. */
  outlet_slug?: string;
}

/** A logged-in browser context: its cookie jar holds `pm_sid` and `pm_kd`. */
export interface StaffSession {
  readonly context: BrowserContext;
  readonly login: LoginResponse;
  readonly csrfToken: string;
  /** Any request through the context's cookies; unsafe methods carry `Origin` and `X-CSRF-Token`. */
  raw(method: Method, path: string, body?: unknown, options?: CallOptions): Promise<APIResponse>;
  get<T>(path: string, options?: CallOptions): Promise<T>;
  post<T>(path: string, body?: unknown, options?: CallOptions): Promise<T>;
  /** `POST /api/demo/staff/orders/{id}/settle` (counter QRIS order, demo simulator). */
  demoSettleCounter(orderId: string): Promise<CounterOrderView>;
  /** `POST /api/staff/logout` (204). */
  logout(): Promise<void>;
}

/**
 * `POST /api/staff/login` through `context.request`, so the session cookies land in `context`
 * and every page opened in it afterwards is logged in. Throws {@link ApiError} on 401/423/429.
 */
export async function loginStaff(
  context: BrowserContext,
  server: { url: string; origin: string },
  who: StaffCredentials,
): Promise<StaffSession> {
  const url = (path: string) => (path.startsWith('http') ? path : `${server.url}${path}`);
  const res = await send(
    context.request,
    'POST',
    url('/api/staff/login'),
    { staff_code: who.staff_code, outlet_slug: who.outlet_slug ?? null, pin: who.pin },
    headersFor('POST', server.origin, {}),
  );
  const login = await json<LoginResponse>(res, `staff login ${who.staff_code}`);
  const csrfToken = login.csrf_token;
  const raw = (method: Method, path: string, body?: unknown, options: CallOptions = {}) =>
    send(context.request, method, url(path), body, headersFor(method, server.origin, options, csrfToken));
  const session: StaffSession = {
    context,
    login,
    csrfToken,
    raw,
    get: async <T>(path: string, options: CallOptions = {}) =>
      json<T>(await raw('GET', path, undefined, options), `GET ${path}`),
    post: async <T>(path: string, body?: unknown, options: CallOptions = {}) =>
      json<T>(await raw('POST', path, body, options), `POST ${path}`),
    demoSettleCounter: (orderId: string) =>
      session.post<CounterOrderView>(`/api/demo/staff/orders/${orderId}/settle`),
    logout: async () => {
      await session.post<void>('/api/staff/logout');
    },
  };
  return session;
}

/** The staff CSRF token of the open page: `<meta name="csrf-token">`, else the first `_csrf` input (login page pre-session). */
export async function readCsrfToken(page: Page): Promise<string> {
  const token = await page.evaluate(() => {
    const meta = document.querySelector('meta[name="csrf-token"]')?.getAttribute('content');
    if (meta) return meta;
    const input = document.querySelector('input[name="_csrf"]');
    return input instanceof HTMLInputElement ? input.value : null;
  });
  if (!token) throw new Error(`no CSRF token on ${page.url()}`);
  return token;
}
