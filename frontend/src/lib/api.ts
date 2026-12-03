import { supabase } from './supabase';
import type {
  Category,
  ConfirmCashResponse,
  DailyReportResponse,
  DiningTable,
  KitchenBoardResponse,
  MenuItemView,
  OrderView,
  Outlet,
  PublicStaffCard,
  RealtimeEvent,
  StaffProfile,
  StorefrontResponse,
  TvBoardResponse,
} from '../types/pos';

const RAW_BASE = (import.meta.env.VITE_API_BASE_URL || '').trim().replace(/\/+$/, '');
export const API_BASE = RAW_BASE;

const PIN_SESSION_KEY = 'websitepos_pin_session_token';

export function getPinSessionToken(): string | null {
  return sessionStorage.getItem(PIN_SESSION_KEY);
}

export function setPinSessionToken(token: string | null): void {
  if (token) {
    sessionStorage.setItem(PIN_SESSION_KEY, token);
  } else {
    sessionStorage.removeItem(PIN_SESSION_KEY);
  }
}

export class ApiError extends Error {
  status: number;
  code: string;
  constructor(status: number, code: string, message: string) {
    super(message);
    this.status = status;
    this.code = code;
  }
}

async function buildAuthHeaders(): Promise<Record<string, string>> {
  const headers: Record<string, string> = {};
  const pinToken = getPinSessionToken();
  if (pinToken) {
    headers['X-Staff-Session'] = pinToken;
    return headers;
  }
  const { data } = await supabase.auth.getSession();
  const jwt = data.session?.access_token;
  if (jwt) {
    headers['Authorization'] = `Bearer ${jwt}`;
  }
  return headers;
}

async function request<T>(
  path: string,
  options: RequestInit = {},
  includeAuth = false
): Promise<T> {
  const headers: Record<string, string> = {
    'Content-Type': 'application/json',
    ...(options.headers as Record<string, string> | undefined),
  };

  if (includeAuth) {
    Object.assign(headers, await buildAuthHeaders());
  }

  const res = await fetch(`${API_BASE}${path}`, {
    ...options,
    headers,
  });

  if (!res.ok) {
    let code = 'HTTP_ERROR';
    let message = `Permintaan gagal (${res.status})`;
    try {
      const body = await res.json();
      if (body?.code) code = body.code;
      if (body?.message) message = body.message;
    } catch {
      // non-JSON response
    }
    throw new ApiError(res.status, code, message);
  }

  return (await res.json()) as T;
}

export interface CreateOrderLinePayload {
  menu_item_id: string;
  quantity: number;
  choice_ids: string[];
  item_note: string;
}

export const api = {
  // Public Storefront & Monitor TV (Tanpa Login)
  getTableMenu: (qrToken: string) =>
    request<StorefrontResponse>(`/api/public/table/${encodeURIComponent(qrToken)}`),

  getCounterMenu: (slug: string) =>
    request<StorefrontResponse>(`/api/public/outlet/${encodeURIComponent(slug)}`),

  createPublicOrder: (payload: {
    outlet_slug?: string;
    qr_token?: string;
    customer_nickname: string;
    payment_method: 'cash' | 'qris';
    notes: string;
    items: CreateOrderLinePayload[];
  }) =>
    request<OrderView>('/api/public/orders', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),

  getPublicOrder: (trackingToken: string) =>
    request<OrderView>(`/api/public/orders/${encodeURIComponent(trackingToken)}`),

  simulateQrisPaid: (trackingToken: string) =>
    request<OrderView>(`/api/public/orders/${encodeURIComponent(trackingToken)}/simulate-qris`, {
      method: 'POST',
    }),

  getTvBoard: (slug: string) =>
    request<TvBoardResponse>(`/api/public/tv/${encodeURIComponent(slug)}`),

  // Hybrid Auth
  getPinProfiles: (outletSlug = 'demo') =>
    request<{ outlet: Outlet; profiles: PublicStaffCard[] }>(
      `/api/staff/profiles?outlet_slug=${encodeURIComponent(outletSlug)}`
    ),

  pinLogin: (payload: { outlet_slug?: string; staff_code: string; pin: string }) =>
    request<{ session_token: string; staff: StaffProfile; outlet: Outlet }>('/api/auth/pin-login', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),

  getMe: () =>
    request<{ staff: StaffProfile; outlet: Outlet; auth_mode: 'pin' | 'supabase_jwt' }>(
      '/api/auth/me',
      {},
      true
    ),

  logoutPin: () =>
    request<{ ok: boolean }>('/api/auth/logout', { method: 'POST' }, true),

  // Kasir
  getPendingBills: () => request<OrderView[]>('/api/cashier/pending-bills', {}, true),

  lookupBill: (billCode: string) =>
    request<OrderView>(`/api/cashier/lookup/${encodeURIComponent(billCode)}`, {}, true),

  confirmCash: (orderId: string, cashReceivedIdr: number) =>
    request<ConfirmCashResponse>(
      `/api/cashier/orders/${orderId}/confirm-cash`,
      {
        method: 'POST',
        body: JSON.stringify({ cash_received_idr: cashReceivedIdr }),
      },
      true
    ),

  createCounterOrder: (payload: {
    customer_nickname: string;
    payment_method: 'cash' | 'qris';
    cash_received_idr?: number;
    notes: string;
    items: CreateOrderLinePayload[];
  }) =>
    request<ConfirmCashResponse>(
      '/api/cashier/counter-order',
      {
        method: 'POST',
        body: JSON.stringify(payload),
      },
      true
    ),

  // Dapur (KDS)
  getKitchenBoard: () => request<KitchenBoardResponse>('/api/kitchen/board', {}, true),

  transitionKitchenOrder: (
    orderId: string,
    status: 'queued' | 'preparing' | 'ready' | 'completed',
    recall = false
  ) =>
    request<{ ok: boolean; status: string }>(
      `/api/kitchen/orders/${orderId}/status`,
      {
        method: 'POST',
        body: JSON.stringify({ status, recall }),
      },
      true
    ),

  toggleMenuAvailability: (itemId: string, isAvailable: boolean) =>
    request<{ ok: boolean; is_available: boolean }>(
      `/api/kitchen/menu/${itemId}/availability`,
      {
        method: 'PATCH',
        body: JSON.stringify({ is_available: isAvailable }),
      },
      true
    ),

  // Admin / Pemilik
  getAdminCatalog: () =>
    request<{ categories: Category[]; menu_items: MenuItemView[] }>('/api/admin/catalog', {}, true),

  createCategory: (name: string) =>
    request<Category>(
      '/api/admin/categories',
      { method: 'POST', body: JSON.stringify({ name }) },
      true
    ),

  createMenuItem: (payload: {
    category_id: string;
    name: string;
    description: string;
    price_idr: number;
    prep_minutes?: number;
    photo_url?: string | null;
  }) =>
    request<{ id: string }>(
      '/api/admin/menu',
      { method: 'POST', body: JSON.stringify(payload) },
      true
    ),

  updateMenuItem: (
    itemId: string,
    payload: Partial<{
      category_id: string;
      name: string;
      description: string;
      price_idr: number;
      prep_minutes: number;
      photo_url: string | null;
      is_available: boolean;
      is_archived: boolean;
    }>
  ) =>
    request<{ ok: boolean }>(
      `/api/admin/menu/${itemId}`,
      { method: 'PATCH', body: JSON.stringify(payload) },
      true
    ),

  getAdminTables: () => request<DiningTable[]>('/api/admin/tables', {}, true),

  bulkCreateTables: (from: number, to: number) =>
    request<{ created: number }>(
      '/api/admin/tables/bulk',
      { method: 'POST', body: JSON.stringify({ from, to }) },
      true
    ),

  regenerateTableQr: (tableId: string) =>
    request<DiningTable>(`/api/admin/tables/${tableId}/regenerate-qr`, { method: 'POST' }, true),

  toggleTableActive: (tableId: string, isActive: boolean) =>
    request<{ ok: boolean }>(
      `/api/admin/tables/${tableId}`,
      { method: 'PATCH', body: JSON.stringify({ is_active: isActive }) },
      true
    ),

  getAdminStaff: () => request<StaffProfile[]>('/api/admin/staff', {}, true),

  createStaff: (payload: {
    staff_code: string;
    display_name: string;
    role: 'cashier' | 'kitchen' | 'manager';
    pin: string;
  }) =>
    request<StaffProfile>(
      '/api/admin/staff',
      { method: 'POST', body: JSON.stringify(payload) },
      true
    ),

  resetStaffPin: (staffId: string, pin: string) =>
    request<{ ok: boolean }>(
      `/api/admin/staff/${staffId}/pin`,
      { method: 'POST', body: JSON.stringify({ pin }) },
      true
    ),

  getDailyReport: (date?: string) =>
    request<DailyReportResponse>(
      `/api/admin/reports/daily${date ? `?date=${encodeURIComponent(date)}` : ''}`,
      {},
      true
    ),

  voidOrder: (orderId: string, reason: string) =>
    request<{ ok: boolean }>(
      `/api/admin/orders/${orderId}/void`,
      { method: 'POST', body: JSON.stringify({ reason }) },
      true
    ),

  getSettings: () => request<Outlet>('/api/admin/settings', {}, true),

  updateSettings: (
    payload: Partial<{
      display_name: string;
      address: string;
      phone: string;
      tax_bps: number;
      service_bps: number;
      accepting_orders: boolean;
    }>
  ) =>
    request<Outlet>(
      '/api/admin/settings',
      { method: 'PATCH', body: JSON.stringify(payload) },
      true
    ),
};

export function subscribeEvents(
  onEvent: (ev: RealtimeEvent) => void,
  onStatus?: (connected: boolean) => void
): () => void {
  if (API_BASE.includes('/functions/v1/')) {
    onStatus?.(true);
    return () => {};
  }
  const es = new EventSource(`${API_BASE}/api/events/stream`);
  const kinds = [
    'order.created',
    'order.paid',
    'order.updated',
    'order.ready',
    'order.recalled',
    'order.voided',
    'menu.updated',
    'resync',
  ];

  es.onopen = () => onStatus?.(true);
  es.onerror = () => onStatus?.(false);

  kinds.forEach((kind) => {
    es.addEventListener(kind, (evt) => {
      try {
        const parsed = JSON.parse((evt as MessageEvent).data) as RealtimeEvent;
        onEvent(parsed);
      } catch {
        onEvent({
          outlet_id: '',
          kind,
          order_id: null,
          queue_code: null,
          table_label: null,
          recall: false,
          timestamp: new Date().toISOString(),
        });
      }
    });
  });

  return () => {
    es.close();
  };
}
