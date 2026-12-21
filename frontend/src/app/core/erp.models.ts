import { LocalizedText } from './models';

export interface VariantSearchItem {
  id: string;
  product: string;
  product_name: string;
  product_sku: string;
  variant_name: string;
  sku: string;
  barcodes: string[];
  uom_symbol: string;
  track_inventory: boolean;
}

export interface PaginatedResponse<T> {
  count: number;
  next: string | null;
  previous: string | null;
  results: T[];
}

export type ProductType = 'goods' | 'service' | 'ingredient' | 'dish' | 'semi_finished' | 'bundle';
export type AttributeDataType = 'text' | 'number' | 'decimal' | 'select' | 'boolean' | 'date';

export interface UnitOfMeasure {
  id: string;
  company: string;
  code: string;
  name_i18n: LocalizedText;
  symbol: string;
  precision: number;
  is_active: boolean;
}

export interface UnitConversion {
  id: string;
  company: string;
  from_uom: string;
  from_uom_symbol: string;
  to_uom: string;
  to_uom_symbol: string;
  factor: string;
  is_active: boolean;
}

export interface Brand {
  id: string;
  company: string;
  code: string;
  name: string;
  description: string;
  is_active: boolean;
  products_count: number;
}

export interface CatalogCategory {
  id: string;
  company: string;
  parent: string | null;
  parent_code: string | null;
  code: string;
  name_i18n: LocalizedText;
  applies_to_mode: string;
  sort_order: number;
  is_active: boolean;
  products_count: number;
}

export interface AttributeOption {
  value: string;
  label_i18n: LocalizedText;
}

export interface AttributeDefinition {
  id: string;
  company: string;
  code: string;
  name_i18n: LocalizedText;
  data_type: AttributeDataType;
  unit_label: string;
  options: AttributeOption[];
  validation_rules: Record<string, unknown>;
  is_variant_axis: boolean;
  is_batch_level: boolean;
  sort_order: number;
  is_active: boolean;
}

export interface AttributeValue {
  id: string;
  product: string;
  variant: string | null;
  attribute: string;
  attribute_code: string;
  attribute_name_i18n: LocalizedText;
  data_type: AttributeDataType;
  unit_label: string;
  value_text: string;
  value_decimal: string | null;
  value_boolean: boolean | null;
  value_date: string | null;
  value_option: string;
  display_value: string;
}

export interface Barcode {
  id: string;
  product: string;
  variant: string | null;
  code: string;
  barcode_type: string;
  is_primary: boolean;
  is_active: boolean;
}

export interface ProductVariant {
  id: string;
  product: string;
  name: string;
  sku: string;
  purchase_price?: string | null;
  effective_purchase_price?: string;
  retail_price: string | null;
  effective_retail_price: string;
  min_price: string | null;
  effective_min_price: string;
  min_stock_qty: string | null;
  effective_min_stock_qty: string;
  is_default: boolean;
  is_archived: boolean;
  is_active: boolean;
  barcodes: Barcode[];
  attribute_values: AttributeValue[];
}

export interface ProductImage {
  id: string;
  product: string;
  variant: string | null;
  image_url: string;
  alt_text: string;
  sort_order: number;
  is_primary: boolean;
}

export interface ProductListItem {
  id: string;
  company: string;
  name: string;
  name_i18n: LocalizedText;
  sku: string;
  product_type: ProductType;
  category: string | null;
  category_name_i18n: LocalizedText | null;
  brand: string | null;
  brand_name: string | null;
  base_uom: string;
  base_uom_symbol: string;
  purchase_price?: string;
  retail_price: string;
  min_price: string;
  track_inventory: boolean;
  track_batches: boolean;
  track_expiry: boolean;
  min_stock_qty: string;
  is_archived: boolean;
  is_active: boolean;
  variants_count: number;
  stock_scope: 'branch_main' | 'unspecified';
  stock_branch_id: string | null;
  stock_on_hand: string | null;
  stock_reserved: string | null;
  stock_available: string | null;
  primary_barcode: string;
  default_variant_id: string | null;
  updated_at: string;
}

export interface ProductDetail extends ProductListItem {
  organization: string;
  base_uom_code: string;
  description: string;
  extension_metadata: Record<string, unknown>;
  variants: ProductVariant[];
  barcodes: Barcode[];
  images: ProductImage[];
  attribute_values: AttributeValue[];
  created_at: string;
}

export interface PriceList {
  id: string;
  company: string;
  branch: string | null;
  branch_name: string | null;
  code: string;
  name: string;
  currency: string;
  is_default: boolean;
  valid_from: string | null;
  valid_to: string | null;
  is_active: boolean;
  items_count: number;
}

export interface PriceListItem {
  id: string;
  price_list: string;
  product: string;
  product_name: string;
  product_sku: string;
  variant: string | null;
  variant_sku: string | null;
  price: string;
  min_qty: string;
  valid_from: string | null;
  valid_to: string | null;
}

export interface StockLocation {
  id: string;
  warehouse: string;
  warehouse_name: string;
  warehouse_code: string;
  branch: string;
  branch_name: string;
  code: string;
  name: string;
  location_type: 'main' | 'quarantine' | 'damaged' | 'in_transit';
  is_sellable: boolean;
  is_default: boolean;
}

export interface StockBalance {
  id: string;
  branch: string;
  warehouse: string;
  warehouse_name: string;
  warehouse_code: string;
  location: string;
  location_code: string;
  location_type: string;
  product: string;
  product_name: string;
  product_sku: string;
  variant: string;
  variant_sku: string;
  variant_name: string;
  uom_symbol: string;
  on_hand_qty: string;
  reserved_qty: string;
  available_qty: string;
  min_stock_qty: string;
  is_low_stock: boolean;
  total_value?: string;
  avg_unit_cost?: string;
  updated_at: string;
}

export interface BatchAllocation {
  id: string;
  batch: string;
  batch_number: string;
  expiry_date: string | null;
  qty: string;
  unit_cost?: string;
  total_cost?: string;
}

export interface StockMovement {
  id: string;
  warehouse: string;
  warehouse_name: string;
  location_code: string;
  product: string;
  product_name: string;
  variant: string;
  variant_sku: string;
  variant_name: string;
  movement_type: string;
  direction: 'in' | 'out';
  qty: string;
  unit_cost?: string;
  total_cost?: string;
  reference_type: string;
  reference_code: string;
  notes: string;
  posted_at: string;
  created_by_email: string | null;
  batch_allocations: BatchAllocation[];
}

export interface StockBatch {
  id: string;
  warehouse_name: string;
  location_code: string;
  location_type: string;
  product_name: string;
  variant: string;
  variant_sku: string;
  batch_number: string;
  received_at: string;
  expiry_date: string | null;
  unit_cost?: string;
  initial_qty: string;
  remaining_qty: string;
  remaining_value?: string;
  is_quarantined: boolean;
  is_damaged: boolean;
}

export interface StockReservation {
  id: string;
  warehouse_name: string;
  location_code: string;
  product_name: string;
  variant_sku: string;
  qty: string;
  status: 'active' | 'released' | 'consumed';
  reference_type: string;
  reference_id: string;
  notes: string;
  created_at: string;
}

export interface StockTransfer {
  id: string;
  number: string;
  source_warehouse: string;
  source_warehouse_name: string;
  source_location_code: string;
  dest_warehouse: string;
  dest_warehouse_name: string;
  dest_location_code: string;
  use_in_transit: boolean;
  status: string;
  notes: string;
  dispatched_at: string | null;
  received_at: string | null;
  created_at: string;
  lines: Array<{
    id: string;
    product_name: string;
    variant_sku: string;
    qty: string;
    unit_cost?: string;
    total_cost?: string;
  }>;
}

export interface StockAdjustment {
  id: string;
  warehouse_name: string;
  location_code: string;
  number: string;
  reason: string;
  status: string;
  notes: string;
  total_cost?: string;
  posted_at: string | null;
  created_at: string;
  lines: Array<{
    id: string;
    product_name: string;
    variant_sku: string;
    qty: string;
    unit_cost?: string;
    total_cost?: string;
  }>;
}

export interface InventoryCountSnapshot {
  id: string;
  warehouse: string;
  warehouse_name: string;
  location: string;
  location_code: string;
  captured_at: string;
  status: string;
  lines_count: number;
}

export interface InventoryCount {
  id: string;
  warehouse_name: string;
  location_code: string;
  number: string;
  status: string;
  notes: string;
  counted_at?: string;
  snapshot_id?: string | null;
  posted_at: string | null;
  created_at: string;
  lines: Array<{
    id: string;
    product_name: string;
    variant_sku: string;
    system_qty: string;
    counted_qty: string;
    variance_qty: string;
    baseline_movement_version?: number;
    unit_cost?: string;
    total_cost_impact?: string;
  }>;
}

export interface SupplierContact {
  id: string;
  full_name: string;
  role_title: string;
  phone: string;
  email: string;
  is_primary: boolean;
}

export interface Supplier {
  id: string;
  company: string;
  code: string;
  name: string;
  legal_name: string;
  tax_id: string;
  phone: string;
  email: string;
  address: string;
  payment_terms_days: number;
  notes: string;
  is_active: boolean;
  contacts: SupplierContact[];
  orders_count: number;
  receipts_count: number;
}

export interface PurchaseOrderLine {
  id: string;
  product: string;
  product_name: string;
  variant: string;
  variant_sku: string;
  variant_name: string;
  ordered_qty: string;
  received_qty: string;
  remaining_qty: string;
  unit_price?: string;
  line_total?: string;
}

export interface PurchaseOrder {
  id: string;
  company: string;
  branch_name: string;
  warehouse: string;
  warehouse_name: string;
  supplier: string;
  supplier_name: string;
  number: string;
  status: 'draft' | 'ordered' | 'partially_received' | 'received' | 'cancelled';
  currency: string;
  expected_date: string | null;
  subtotal_amount?: string;
  notes: string;
  ordered_at: string | null;
  created_at: string;
  lines: PurchaseOrderLine[];
}

export interface GoodsReceipt {
  id: string;
  warehouse: string;
  warehouse_name: string;
  location_code: string;
  supplier: string;
  supplier_name: string;
  purchase_order: string | null;
  po_number: string | null;
  number: string;
  status: 'draft' | 'posted' | 'cancelled';
  total_amount?: string;
  received_at: string;
  posted_at: string | null;
  notes: string;
  lines: Array<{
    id: string;
    product_name: string;
    variant_sku: string;
    qty: string;
    unit_cost?: string;
    line_total?: string;
    batch_number: string;
    expiry_date: string | null;
  }>;
}

export interface PriceHistoryItem {
  id: string;
  receipt_number: string;
  received_at: string;
  supplier_name: string;
  product: string;
  product_name: string;
  variant: string;
  variant_sku: string;
  qty: string;
  unit_cost: string;
  line_total: string;
  batch_number: string;
  currency: string;
}
