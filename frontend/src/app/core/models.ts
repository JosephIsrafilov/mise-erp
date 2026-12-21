export type LangCode = 'ru' | 'az' | 'en';
export type BusinessMode = 'retail' | 'restaurant' | 'services' | 'hybrid';

export interface LocalizedText {
  ru: string;
  az: string;
  en: string;
  [key: string]: string;
}

export interface UserProfile {
  id: string;
  email: string;
  full_name: string;
  preferred_language: LangCode;
  is_active: boolean;
  created_at: string;
  updated_at: string;
}

export interface Organization {
  id: string;
  name: string;
  slug: string;
  default_currency: string;
  default_language: LangCode;
  is_active: boolean;
}

export interface Company {
  id: string;
  organization: string;
  organization_name: string;
  name: string;
  code: string;
  legal_name: string;
  tax_id: string;
  currency: string;
  timezone: string;
  is_active: boolean;
}

export interface Warehouse {
  id: string;
  organization: string;
  company: string;
  branch: string;
  branch_name: string;
  name: string;
  code: string;
  is_default: boolean;
  is_active: boolean;
}

export interface BusinessProfileSummary {
  id: string;
  mode: BusinessMode;
  enabled_modes: BusinessMode[];
  template_code: string;
  template_labels: LocalizedText;
  feature_flags: Record<string, boolean>;
}

export interface BusinessProfile extends BusinessProfileSummary {
  organization: string;
  company: string;
  branch: string;
  branch_name: string;
  catalog_attribute_schema: Array<{ key: string; label: LocalizedText; type: string }>;
  receipt_settings: Record<string, unknown>;
  updated_by_email: string | null;
  updated_at: string;
}

export interface Branch {
  id: string;
  organization: string;
  organization_name: string;
  company: string;
  company_name: string;
  name: string;
  code: string;
  address: string;
  phone: string;
  is_active: boolean;
  business_profile: BusinessProfileSummary | null;
  warehouses: Warehouse[];
}

export interface MembershipSummary {
  id: string;
  organization_id: string;
  organization_name: string;
  role_code: string;
  role_name: string;
  all_companies: boolean;
  company_ids: string[];
  all_branches: boolean;
  branch_ids: string[];
  permissions: string[];
}

export interface TenantContextResponse {
  organizations: Organization[];
  companies: Company[];
  branches: Branch[];
  memberships: MembershipSummary[];
}

import { PosAnalyticsSummary } from './pos.models';

export interface FinancialMetrics {
  currency: string;
  timezone?: string;
  period?: string;
  updated_at?: string;
  is_synthetic_demo_data: boolean;
  sales_data_available: boolean;
  inventory_value: string;
  sales_count?: number;
  gross_sales?: string;
  refunds_count?: number;
  refunds_total?: string;
  net_sales: string | null;
  cost_basis: string | null;
  gross_profit: string | null;
  gross_margin_percent: string | null;
  net_profit?: null;
  open_shifts_count?: number;
  pending_refunds_count?: number;
  cash_discrepancies_total?: string;
}

export interface LowStockSummaryItem {
  row_key: string;
  balance_id: string;
  warehouse_id: string;
  location_id: string;
  variant_id: string;
  product_name: string;
  sku: string;
  warehouse_name: string;
  on_hand_qty: string;
  min_stock_qty: string;
  uom_symbol: string;
}

export interface RecentReceiptSummary {
  id: string;
  number: string;
  supplier_name: string;
  warehouse_name: string;
  received_at: string;
  total_amount?: string;
}

export interface RecentMovementSummary {
  id: string;
  movement_type: string;
  direction: 'in' | 'out';
  product_name: string;
  sku: string;
  warehouse_name: string;
  qty: string;
  reference_code: string;
  posted_at: string;
  total_cost?: string;
}

export interface DashboardSummary {
  organization: { id: string; name: string; default_currency: string };
  company: { id: string; name: string; code: string; currency: string };
  branch: { id: string; name: string; code: string; address: string };
  business_profile: BusinessProfile | null;
  warehouses_count: number;
  categories_count: number;
  catalog_products_count: number;
  low_stock_count: number;
  low_stock_items: LowStockSummaryItem[];
  recent_receipts: RecentReceiptSummary[];
  recent_movements: RecentMovementSummary[];
  inventory_value?: string;
  active_roles: string[];
  permissions: string[];
  financial_access_granted: boolean;
  financial_metrics?: FinancialMetrics;
  pos_summary?: PosAnalyticsSummary;
  odoo_dependency: boolean;
}

export interface ModeMeta {
  code: BusinessMode;
  labels: LocalizedText;
  description: LocalizedText;
}

export interface IndustryTemplateMeta {
  code: string;
  recommended_mode: BusinessMode;
  enabled_modes: BusinessMode[];
  labels: LocalizedText;
  feature_flags: Record<string, boolean>;
  attributes: Array<{ key: string; label: LocalizedText; type: string }>;
}

export interface TemplateRegistryResponse {
  modes: ModeMeta[];
  templates: IndustryTemplateMeta[];
}

export interface CategoryConfig {
  id: string;
  organization: string;
  company: string;
  branch: string | null;
  code: string;
  name_i18n: LocalizedText;
  applies_to_mode: BusinessMode;
  attribute_definitions: Array<{ key: string; label?: LocalizedText; type?: string }>;
  sort_order: number;
  is_active: boolean;
}

export interface AuditLogItem {
  id: string;
  organization_name: string | null;
  company_name: string | null;
  branch_name: string | null;
  actor_email: string;
  action: string;
  resource_type: string;
  resource_id: string;
  metadata: Record<string, unknown>;
  created_at: string;
}
