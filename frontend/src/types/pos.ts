export interface Outlet {
  id: string;
  slug: string;
  display_name: string;
  address: string;
  phone: string;
  logo_url: string | null;
  brand_color: string;
  tax_bps: number;
  service_bps: number;
  accepting_orders: boolean;
  is_demo: boolean;
  utc_offset_minutes: number;
}

export type StaffRole = 'owner' | 'manager' | 'cashier' | 'kitchen';

export interface StaffProfile {
  id: string;
  outlet_id: string;
  auth_user_id: string | null;
  staff_code: string;
  display_name: string;
  role: StaffRole;
  is_active: boolean;
}

export interface PublicStaffCard {
  id: string;
  staff_code: string;
  display_name: string;
  role: StaffRole;
}

export interface Category {
  id: string;
  outlet_id: string;
  name: string;
  sort_order: number;
  is_active: boolean;
}

export interface OptionChoice {
  id: string;
  group_id: string;
  name: string;
  price_delta_idr: number;
  is_available: boolean;
  sort_order: number;
}

export interface OptionGroup {
  id: string;
  name: string;
  is_required: boolean;
  max_select: number;
  choices: OptionChoice[];
}

export interface MenuItemView {
  id: string;
  category_id: string;
  name: string;
  description: string;
  price_idr: number;
  prep_minutes: number;
  photo_url: string | null;
  is_available: boolean;
  sort_order: number;
  option_groups: OptionGroup[];
}

export interface DiningTable {
  id: string;
  outlet_id: string;
  table_number: number;
  label: string;
  qr_token: string;
  is_active: boolean;
  qr_issued_at: string;
}

export interface StorefrontResponse {
  outlet: Outlet;
  table: DiningTable | null;
  categories: Category[];
  menu_items: MenuItemView[];
}

export interface SelectedOptionSnapshot {
  group: string;
  name: string;
  price_delta_idr: number;
}

export interface OrderItem {
  id: string;
  order_id: string;
  menu_item_id: string | null;
  item_name: string;
  unit_price_idr: number;
  quantity: number;
  line_total_idr: number;
  selected_options: SelectedOptionSnapshot[];
  item_note: string;
}

export interface OrderView {
  id: string;
  outlet_id: string;
  table_id: string | null;
  table_label: string | null;
  order_type: 'dine_in' | 'takeaway';
  customer_nickname: string;
  bill_code: string;
  queue_code: string | null;
  tracking_token: string;
  payment_method: 'cash' | 'qris';
  payment_status: 'unpaid' | 'paid' | 'expired' | 'refunded';
  kitchen_status: 'pending_payment' | 'queued' | 'preparing' | 'ready' | 'completed' | 'voided';
  subtotal_idr: number;
  tax_idr: number;
  service_idr: number;
  total_idr: number;
  notes: string;
  business_date: string;
  paid_at: string | null;
  preparing_at: string | null;
  ready_at: string | null;
  completed_at: string | null;
  voided_at: string | null;
  void_reason: string | null;
  expires_at: string | null;
  created_at: string;
  items: OrderItem[];
}

export interface ConfirmCashResponse {
  order: OrderView;
  cash_received_idr: number;
  change_idr: number;
}

export interface KitchenTicketItem {
  item_name: string;
  quantity: number;
  selected_options: SelectedOptionSnapshot[];
  item_note: string;
}

export interface KitchenTicket {
  id: string;
  queue_code: string;
  order_type: 'dine_in' | 'takeaway';
  table_label: string | null;
  customer_nickname: string;
  kitchen_status: string;
  notes: string;
  paid_at: string | null;
  preparing_at: string | null;
  ready_at: string | null;
  items: KitchenTicketItem[];
}

export interface AvailabilityRow {
  id: string;
  category_name: string;
  name: string;
  is_available: boolean;
}

export interface KitchenBoardResponse {
  queued: KitchenTicket[];
  preparing: KitchenTicket[];
  ready: KitchenTicket[];
  recently_completed: KitchenTicket[];
  availability: AvailabilityRow[];
  server_now: string;
}

export interface TvOrderCard {
  id: string;
  queue_code: string;
  order_type: 'dine_in' | 'takeaway';
  table_label: string | null;
  ready_at: string | null;
}

export interface TvBoardResponse {
  outlet: Outlet;
  preparing: TvOrderCard[];
  ready: TvOrderCard[];
  server_now: string;
}

export interface CashierCashSummary {
  staff_name: string;
  cash_orders: number;
  cash_total_idr: number;
}

export interface TopMenuRow {
  item_name: string;
  qty_sold: number;
  revenue_idr: number;
}

export interface DailyReportResponse {
  date: string;
  total_revenue_idr: number;
  paid_orders: number;
  cash_total_idr: number;
  qris_total_idr: number;
  voided_orders: number;
  avg_ticket_idr: number;
  cash_by_cashier: CashierCashSummary[];
  top_items: TopMenuRow[];
  orders: OrderView[];
}

export interface RealtimeEvent {
  outlet_id: string;
  kind: string;
  order_id: string | null;
  queue_code: string | null;
  table_label: string | null;
  recall: boolean;
  timestamp: string;
}
