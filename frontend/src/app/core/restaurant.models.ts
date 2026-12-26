export type DeviceKind = 'waiter_phone' | 'counter_pos' | 'kds_screen';
export type OrderType = 'dine_in' | 'takeaway' | 'delivery';
export type KdsStatus = 'draft' | 'queued' | 'preparing' | 'ready' | 'served' | 'voided';
export type PrepStation = 'doner' | 'hot' | 'cold' | 'bar';

export interface ModifierOption {
  id: string;
  code: string;
  name_i18n: Record<string, string>;
  price_delta: string;
  is_default: boolean;
}

export interface ModifierGroup {
  id: string;
  code: string;
  name_i18n: Record<string, string>;
  selection_mode: 'single_required' | 'single_optional' | 'multi';
  min_select: number;
  max_select: number;
  modifiers: ModifierOption[];
}

export interface TerminalMenuItem {
  variant_id: string;
  product_id: string;
  product_name: string;
  variant_name: string;
  sku: string;
  barcodes: string[];
  exact_match: boolean;
  product_type: string;
  category_id: string | null;
  category_name_i18n: Record<string, string> | null;
  track_inventory: boolean;
  uom_symbol: string;
  retail_price: string;
  on_hand_qty: string | null;
  available_qty: string | null;
  has_recipe: boolean;
  prep_station: string;
  available_portions: number | null;
  modifier_groups: ModifierGroup[];
}

export interface DiningTable {
  id: string;
  zone_id: string;
  code: string;
  name: string;
  seats_count: number;
  pos_x: number;
  pos_y: number;
  shape: 'square' | 'round' | 'rect';
  visual_status: 'free' | 'open' | 'cooking' | 'ready';
  open_order_id: string | null;
  order_number: string | null;
  order_status: string | null;
  waiter_name: string | null;
  guests_count: number | null;
  opened_at: string | null;
  elapsed_minutes: number | null;
  open_total: string | null;
  ready_lines_count: number;
  queued_lines_count: number;
}

export interface DiningZone {
  id: string;
  code: string;
  name: string;
  sort_order: number;
  tables: DiningTable[];
}

export interface RestaurantOrderLineModifier {
  modifier_id: string | null;
  group_name: string;
  name: string;
  price_delta: string;
}

export interface RestaurantOrderLine {
  id: string;
  product_id: string;
  variant_id: string;
  product_name: string;
  variant_name: string;
  sku: string;
  product_type: string;
  qty: string;
  settled_qty: string;
  remaining_qty: string;
  unit_base_price: string;
  modifiers_price_delta: string;
  unit_price: string;
  line_total: string;
  unpaid_amount: string;
  guest_no: number;
  course_no: number;
  prep_station: string;
  kds_status: KdsStatus;
  notes: string;
  void_reason: string;
  bom_deducted: boolean;
  modifiers: RestaurantOrderLineModifier[];
  bom_total_cost?: string;
}

export interface RestaurantOrder {
  id: string;
  branch_id: string;
  register_id: string;
  shift_id: string;
  table_id: string | null;
  table_name: string | null;
  table_code: string | null;
  order_type: OrderType;
  queue_number: number;
  number: string;
  status: 'open' | 'in_kitchen' | 'ready' | 'partially_paid' | 'closed' | 'cancelled';
  guests_count: number;
  waiter_id: string;
  waiter_name: string;
  notes: string;
  total_amount: string;
  unpaid_amount: string;
  lines: RestaurantOrderLine[];
  opened_at: string;
  closed_at: string | null;
}

export interface KdsTicketLine {
  line_id: string;
  product_name: string;
  qty: string;
  course_no: number;
  prep_station: string;
  kds_status: KdsStatus;
  notes: string;
  modifiers: string[];
  sent_at: string | null;
}

export interface KdsTicket {
  order_id: string;
  order_number: string;
  order_type: OrderType;
  queue_number: number;
  label: string;
  waiter_name: string;
  sent_at: string;
  elapsed_seconds: number;
  lines: KdsTicketLine[];
}

export interface SkewerBatch {
  id: string;
  branch_id: string;
  number: string;
  status: 'active' | 'closed';
  raw_variant_id: string;
  raw_name: string;
  cooked_variant_id: string;
  cooked_name: string;
  raw_weight_kg: string;
  expected_yield_pct: string;
  expected_cooked_kg: string;
  remaining_kg: string;
  estimated_portions_100g: number;
  actual_leftover_kg: string | null;
  scrap_kg: string | null;
  theoretical_leftover_kg: string | null;
  variance_kg: string | null;
  mounted_by_name: string;
  closed_by_name: string | null;
  mounted_at: string;
  closed_at: string | null;
  notes: string;
  raw_cost_total?: string;
  effective_unit_cost?: string;
  variance_value?: string | null;
}

export interface SkewerCandidate {
  variant_id: string;
  product_name: string;
  sku: string;
  product_type: 'ingredient' | 'semi_finished';
  uom_symbol: string;
  on_hand_qty: string;
}

export interface RecipeItem {
  id: string;
  product_id: string;
  product_name: string;
  retail_price: string;
  version: number;
  output_qty: string;
  prep_station: string;
  prep_time_sec: number;
  notes: string;
  estimated_food_cost?: string;
  estimated_margin_percent?: string | null;
  lines: {
    id: string;
    ingredient_variant_id: string;
    ingredient_name: string;
    ingredient_sku: string;
    uom_symbol: string;
    qty: string;
    applies_on_order_type: OrderType | null;
    est_unit_cost?: string;
    est_line_cost?: string;
  }[];
}

export interface UpsellItem {
  variant_id: string;
  product_id: string;
  name: string;
  sku: string;
  retail_price: string;
  reason: string;
}

export interface RadarAlert {
  kind: 'void_after_prep' | 'skewer_variance' | 'bom_shortfall' | 'cash_discrepancy' | 'price_spike';
  severity: 'high' | 'medium';
  title: string;
  detail: string;
  route: string;
  count?: number;
  amount?: string;
  variance_kg?: string;
  variance_value?: string;
}

export interface MenuMatrixItem {
  product_id: string;
  product_name: string;
  sku: string;
  qty_sold: string;
  revenue: string;
  cogs: string;
  gross_profit: string;
  unit_margin: string;
  margin_percent: string | null;
  quadrant: 'star' | 'plowhorse' | 'puzzle' | 'dog';
}

export interface ForecastItem {
  variant_id: string;
  product_id: string;
  product_name: string;
  sku: string;
  uom_symbol: string;
  available_qty: string;
  daily_usage_est: string;
  target_qty: string;
  suggested_order_qty: string;
  supplier_id: string | null;
  supplier_name: string | null;
  est_unit_cost?: string;
  est_total_cost?: string;
}

export interface VoiceOrderResponse {
  is_stub: boolean;
  provider: string;
  transcript: string;
  order_type: OrderType;
  table_id: string | null;
  table_name: string | null;
  lines: {
    variant_id: string;
    product_id: string;
    product_name: string;
    sku: string;
    qty: string;
    unit_price: string;
    modifier_ids: string[];
    modifier_names: string[];
  }[];
  note: string;
}

export interface ScanInvoiceResponse {
  is_stub: boolean;
  provider: string;
  filename: string;
  invoice_number: string;
  supplier_id: string | null;
  supplier_name: string;
  lines: {
    variant_id: string;
    product_id: string;
    product_name: string;
    sku: string;
    uom_symbol: string;
    qty: string;
    previous_unit_cost: string;
    unit_cost: string;
    line_total: string;
    price_spike_percent: string | null;
    confidence: string;
  }[];
  price_alerts: {
    sku: string;
    product_name: string;
    previous_price: string;
    scanned_price: string;
    spike_percent: string;
  }[];
  note: string;
}

export interface CopilotResponse {
  is_stub: boolean;
  provider: string;
  question: string;
  answer: string;
  links: { label: string; route: string }[];
  metrics_snapshot: {
    sales_count: number;
    net_sales: string;
    total_alerts: number;
    active_skewers: number;
  };
  note: string;
}

export interface TerminalSseEvent {
  type: 'table_updated' | 'kds_ticket_new' | 'kds_line_status' | 'kds_line_ready' | 'skewer_updated' | 'bom_shortfall';
  branch_id: string;
  ts: string;
  data: Record<string, unknown>;
}
