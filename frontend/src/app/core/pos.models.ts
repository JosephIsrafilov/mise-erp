export type PosPeriod = 'today' | 'week' | 'month' | 'all';

export interface PosRegister {
  id: string;
  organization: string;
  company: string;
  company_name: string;
  currency: string;
  timezone: string;
  branch: string;
  branch_name: string;
  branch_code: string;
  warehouse: string;
  warehouse_name: string;
  business_mode: string;
  code: string;
  name: string;
  is_active: boolean;
  active_shift_id: string | null;
  active_shift_number: string | null;
  active_shift_opened_at: string | null;
  active_shift_cashier_name: string | null;
}

export interface PosCatalogItem {
  variant_id: string;
  product_id: string;
  product_name: string;
  variant_name: string;
  sku: string;
  barcodes: string[];
  exact_match: boolean;
  product_type: string;
  track_inventory: boolean;
  uom_symbol: string;
  retail_price: string;
  on_hand_qty: string | null;
  available_qty: string | null;
}

export interface PosShift {
  id: string;
  organization: string;
  company: string;
  branch: string;
  branch_name: string;
  warehouse: string;
  register: string;
  register_code: string;
  register_name: string;
  opened_by: string;
  opened_by_name: string;
  closed_by: string | null;
  closed_by_name: string | null;
  number: string;
  status: 'open' | 'closed';
  currency: string;
  opening_float: string;
  cash_in: string;
  cash_out: string;
  card_in: string;
  card_out: string;
  card_net: string;
  expected_cash: string;
  counted_cash: string | null;
  cash_discrepancy: string | null;
  discrepancy_note: string;
  sales_count: number;
  gross_sales: string;
  refunds_count: number;
  refunds_total: string;
  net_sales: string;
  open_draft_sales_count?: number;
  unsettled_sales_count: number;
  pending_refunds_count: number;
  opened_at: string;
  closed_at: string | null;
}

export interface PosSaleLine {
  id: string;
  product: string;
  variant: string;
  product_name: string;
  variant_name: string;
  sku: string;
  product_type: string;
  track_inventory: boolean;
  uom_symbol: string;
  qty: string;
  unit_price: string;
  line_total: string;
  refunded_qty: string;
  refunded_amount: string;
  refundable_qty: string;
  stock_movement_id: string | null;
  reservation_id: string | null;
  unit_cost?: string;
  line_cost?: string;
}

export interface PosPayment {
  id: string;
  shift_id: string;
  method: 'cash' | 'card';
  direction: 'in' | 'out';
  amount: string;
  tendered_amount: string;
  change_amount: string;
  is_simulated: boolean;
  status: 'confirmed' | 'reversed';
  actor_name: string;
  idempotency_key: string;
  created_at: string;
  reversed_at: string | null;
}

export interface PosSale {
  id: string;
  organization: string;
  company: string;
  branch: string;
  branch_name: string;
  warehouse: string;
  register: string;
  register_code: string;
  register_name: string;
  shift: string;
  shift_number: string;
  cashier: string;
  cashier_name: string;
  number: string;
  status: 'draft' | 'partially_paid' | 'completed' | 'cancelled';
  currency: string;
  subtotal: string;
  total_amount: string;
  paid_cash: string;
  paid_card: string;
  paid_total: string;
  balance_due: string;
  cash_tendered: string;
  cash_change: string;
  refunded_total: string;
  is_simulated_payment: boolean;
  idempotency_key: string;
  cancel_reason: string;
  notes: string;
  lines: PosSaleLine[];
  payments: PosPayment[];
  created_at: string;
  completed_at: string | null;
  cancelled_at: string | null;
  total_cost?: string;
}

export interface PosRefundLine {
  id: string;
  sale_line_id: string;
  product: string;
  variant: string;
  sku: string;
  product_name: string;
  qty: string;
  unit_price: string;
  line_amount: string;
  stock_movement_id: string | null;
  cost_restored?: string;
}

export interface PosRefund {
  id: string;
  organization: string;
  company: string;
  branch: string;
  branch_name: string;
  warehouse: string;
  shift: string;
  shift_number: string;
  original_sale: string;
  original_sale_number: string;
  number: string;
  status: 'pending_approval' | 'completed' | 'rejected';
  currency: string;
  refund_method: 'cash' | 'card';
  reason: string;
  requested_by: string;
  requested_by_name: string;
  approved_by: string | null;
  approved_by_name: string | null;
  total_amount: string;
  is_simulated_payment: boolean;
  idempotency_key: string;
  lines: PosRefundLine[];
  created_at: string;
  completed_at: string | null;
  total_cost_restored?: string;
}

export interface PosShiftMini {
  id: string;
  number: string;
  register_name: string;
  status: 'open' | 'closed';
  opened_by_name: string;
  expected_cash: string | null;
  counted_cash: string | null;
  cash_discrepancy: string | null;
  opened_at: string;
  closed_at: string | null;
}

export interface PosAnalyticsSummary {
  branch_id: string;
  currency: string;
  timezone: string;
  period: PosPeriod;
  period_start: string | null;
  updated_at: string;
  sales_data_available: boolean;
  sales_count: number;
  gross_sales: string;
  refunds_count: number;
  refunds_total: string;
  net_sales: string;
  open_shifts_count: number;
  pending_refunds_count: number;
  cash_discrepancies_total: string;
  cost_basis?: string;
  gross_profit?: string;
  gross_margin_percent?: string | null;
  net_profit?: null;
  shifts: PosShiftMini[];
}
