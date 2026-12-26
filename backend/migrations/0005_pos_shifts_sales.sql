-- Sprint 04: Retail/Services POS registers, shifts, sales, split simulated payments, and FIFO-linked refunds.
-- Strictly retail/services/hybrid POS (no restaurant tables/KDS/recipes — reserved for Sprint 05).

-- Seed separate approval permission for refunds (Owner, Administrator, Manager).
INSERT INTO mise_permissions (id, created_at, updated_at, code, name, category, description)
VALUES (
    gen_random_uuid(),
    now(),
    now(),
    'pos.refund.approve',
    'Approve POS refunds',
    'pos',
    'Approve and finalize customer refunds against completed sales'
)
ON CONFLICT (code) DO NOTHING;

INSERT INTO mise_roles_permissions (role_id, permission_id)
SELECT r.id, p.id
FROM mise_roles r
JOIN mise_permissions p ON p.code = 'pos.refund.approve'
WHERE r.code IN ('owner', 'administrator', 'manager')
ON CONFLICT DO NOTHING;

CREATE TABLE IF NOT EXISTS mise_pos_registers (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    organization_id uuid NOT NULL REFERENCES mise_organizations(id) ON DELETE CASCADE,
    company_id uuid NOT NULL REFERENCES mise_companies(id) ON DELETE CASCADE,
    branch_id uuid NOT NULL REFERENCES mise_branches(id) ON DELETE CASCADE,
    warehouse_id uuid NOT NULL REFERENCES mise_warehouses(id) ON DELETE RESTRICT,
    code varchar(48) NOT NULL,
    name varchar(120) NOT NULL,
    is_active boolean NOT NULL DEFAULT true,
    CONSTRAINT uniq_pos_register_code_per_branch UNIQUE (branch_id, code)
);

CREATE TABLE IF NOT EXISTS mise_pos_shifts (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    organization_id uuid NOT NULL REFERENCES mise_organizations(id) ON DELETE CASCADE,
    company_id uuid NOT NULL REFERENCES mise_companies(id) ON DELETE CASCADE,
    branch_id uuid NOT NULL REFERENCES mise_branches(id) ON DELETE CASCADE,
    warehouse_id uuid NOT NULL REFERENCES mise_warehouses(id) ON DELETE RESTRICT,
    register_id uuid NOT NULL REFERENCES mise_pos_registers(id) ON DELETE RESTRICT,
    opened_by_id uuid NOT NULL REFERENCES mise_users(id) ON DELETE RESTRICT,
    closed_by_id uuid NULL REFERENCES mise_users(id) ON DELETE RESTRICT,
    number varchar(64) NOT NULL,
    status varchar(20) NOT NULL DEFAULT 'open',
    currency varchar(3) NOT NULL DEFAULT 'AZN',
    opening_float numeric(18,4) NOT NULL DEFAULT 0,
    expected_cash numeric(18,4) NULL,
    counted_cash numeric(18,4) NULL,
    cash_discrepancy numeric(18,4) NULL,
    discrepancy_note text NOT NULL DEFAULT '',
    open_idempotency_key varchar(128) NOT NULL DEFAULT '',
    close_idempotency_key varchar(128) NOT NULL DEFAULT '',
    opened_at timestamptz NOT NULL DEFAULT now(),
    closed_at timestamptz NULL,
    CONSTRAINT chk_pos_shift_status CHECK (status IN ('open', 'closed')),
    CONSTRAINT chk_pos_shift_float_gte_0 CHECK (opening_float >= 0),
    CONSTRAINT chk_pos_shift_counted_gte_0 CHECK (counted_cash IS NULL OR counted_cash >= 0)
);

-- Guarantees at PostgreSQL level that two active shifts cannot exist on one register.
CREATE UNIQUE INDEX IF NOT EXISTS uniq_pos_one_open_shift_per_register
    ON mise_pos_shifts (register_id)
    WHERE status = 'open';

CREATE UNIQUE INDEX IF NOT EXISTS uniq_pos_shift_open_idem
    ON mise_pos_shifts (organization_id, open_idempotency_key)
    WHERE open_idempotency_key <> '';

CREATE UNIQUE INDEX IF NOT EXISTS uniq_pos_shift_close_idem
    ON mise_pos_shifts (organization_id, close_idempotency_key)
    WHERE close_idempotency_key <> '';

CREATE INDEX IF NOT EXISTS idx_pos_shifts_branch_status
    ON mise_pos_shifts (branch_id, status, opened_at DESC);

CREATE TABLE IF NOT EXISTS mise_pos_sales (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    organization_id uuid NOT NULL REFERENCES mise_organizations(id) ON DELETE CASCADE,
    company_id uuid NOT NULL REFERENCES mise_companies(id) ON DELETE CASCADE,
    branch_id uuid NOT NULL REFERENCES mise_branches(id) ON DELETE CASCADE,
    warehouse_id uuid NOT NULL REFERENCES mise_warehouses(id) ON DELETE RESTRICT,
    register_id uuid NOT NULL REFERENCES mise_pos_registers(id) ON DELETE RESTRICT,
    shift_id uuid NOT NULL REFERENCES mise_pos_shifts(id) ON DELETE RESTRICT,
    cashier_id uuid NOT NULL REFERENCES mise_users(id) ON DELETE RESTRICT,
    number varchar(64) NOT NULL,
    status varchar(24) NOT NULL DEFAULT 'draft',
    currency varchar(3) NOT NULL DEFAULT 'AZN',
    subtotal numeric(18,4) NOT NULL DEFAULT 0,
    total_amount numeric(18,4) NOT NULL DEFAULT 0,
    paid_cash numeric(18,4) NOT NULL DEFAULT 0,
    paid_card numeric(18,4) NOT NULL DEFAULT 0,
    cash_tendered numeric(18,4) NOT NULL DEFAULT 0,
    cash_change numeric(18,4) NOT NULL DEFAULT 0,
    total_cost numeric(18,4) NOT NULL DEFAULT 0,
    is_simulated_payment boolean NOT NULL DEFAULT true,
    idempotency_key varchar(128) NOT NULL DEFAULT '',
    complete_idempotency_key varchar(128) NOT NULL DEFAULT '',
    cancel_idempotency_key varchar(128) NOT NULL DEFAULT '',
    cancel_reason text NOT NULL DEFAULT '',
    notes text NOT NULL DEFAULT '',
    completed_at timestamptz NULL,
    cancelled_at timestamptz NULL,
    cancelled_by_id uuid NULL REFERENCES mise_users(id) ON DELETE RESTRICT,
    CONSTRAINT chk_pos_sale_status CHECK (status IN ('draft', 'partially_paid', 'completed', 'cancelled')),
    CONSTRAINT chk_pos_sale_totals_gte_0 CHECK (subtotal >= 0 AND total_amount >= 0 AND paid_cash >= 0 AND paid_card >= 0 AND cash_change >= 0 AND total_cost >= 0)
);

CREATE UNIQUE INDEX IF NOT EXISTS uniq_pos_sale_number_per_org
    ON mise_pos_sales (organization_id, number);

CREATE UNIQUE INDEX IF NOT EXISTS uniq_pos_sale_idem
    ON mise_pos_sales (organization_id, idempotency_key)
    WHERE idempotency_key <> '';

CREATE UNIQUE INDEX IF NOT EXISTS uniq_pos_sale_complete_idem
    ON mise_pos_sales (organization_id, complete_idempotency_key)
    WHERE complete_idempotency_key <> '';

CREATE UNIQUE INDEX IF NOT EXISTS uniq_pos_sale_cancel_idem
    ON mise_pos_sales (organization_id, cancel_idempotency_key)
    WHERE cancel_idempotency_key <> '';

CREATE INDEX IF NOT EXISTS idx_pos_sales_branch_completed
    ON mise_pos_sales (branch_id, status, completed_at DESC);

CREATE INDEX IF NOT EXISTS idx_pos_sales_shift
    ON mise_pos_sales (shift_id, status);

CREATE TABLE IF NOT EXISTS mise_pos_sale_lines (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    sale_id uuid NOT NULL REFERENCES mise_pos_sales(id) ON DELETE CASCADE,
    product_id uuid NOT NULL REFERENCES mise_products(id) ON DELETE RESTRICT,
    variant_id uuid NOT NULL REFERENCES mise_product_variants(id) ON DELETE RESTRICT,
    product_name_snap varchar(200) NOT NULL,
    variant_name_snap varchar(200) NOT NULL,
    sku_snap varchar(64) NOT NULL,
    product_type_snap varchar(24) NOT NULL,
    track_inventory_snap boolean NOT NULL DEFAULT true,
    uom_symbol_snap varchar(32) NOT NULL DEFAULT '',
    qty numeric(18,4) NOT NULL,
    unit_price numeric(18,4) NOT NULL,
    line_total numeric(18,4) NOT NULL,
    unit_cost numeric(18,4) NOT NULL DEFAULT 0,
    line_cost numeric(18,4) NOT NULL DEFAULT 0,
    refunded_qty numeric(18,4) NOT NULL DEFAULT 0,
    refunded_amount numeric(18,4) NOT NULL DEFAULT 0,
    stock_movement_id uuid NULL REFERENCES mise_stock_movements(id) ON DELETE RESTRICT,
    reservation_id uuid NULL REFERENCES mise_stock_reservations(id) ON DELETE SET NULL,
    CONSTRAINT chk_pos_sale_line_qty_gt_0 CHECK (qty > 0),
    CONSTRAINT chk_pos_sale_line_prices_gte_0 CHECK (unit_price >= 0 AND line_total >= 0 AND unit_cost >= 0 AND line_cost >= 0),
    CONSTRAINT chk_pos_sale_line_refunded CHECK (refunded_qty >= 0 AND refunded_qty <= qty),
    CONSTRAINT chk_pos_sale_line_refunded_amt CHECK (refunded_amount >= 0 AND refunded_amount <= line_total)
);

CREATE INDEX IF NOT EXISTS idx_pos_sale_lines_sale ON mise_pos_sale_lines (sale_id);

CREATE TABLE IF NOT EXISTS mise_pos_refunds (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    organization_id uuid NOT NULL REFERENCES mise_organizations(id) ON DELETE CASCADE,
    company_id uuid NOT NULL REFERENCES mise_companies(id) ON DELETE CASCADE,
    branch_id uuid NOT NULL REFERENCES mise_branches(id) ON DELETE CASCADE,
    warehouse_id uuid NOT NULL REFERENCES mise_warehouses(id) ON DELETE RESTRICT,
    shift_id uuid NOT NULL REFERENCES mise_pos_shifts(id) ON DELETE RESTRICT,
    original_sale_id uuid NOT NULL REFERENCES mise_pos_sales(id) ON DELETE RESTRICT,
    number varchar(64) NOT NULL,
    status varchar(24) NOT NULL DEFAULT 'pending_approval',
    currency varchar(3) NOT NULL DEFAULT 'AZN',
    refund_method varchar(16) NOT NULL DEFAULT 'cash',
    reason text NOT NULL DEFAULT '',
    requested_by_id uuid NOT NULL REFERENCES mise_users(id) ON DELETE RESTRICT,
    approved_by_id uuid NULL REFERENCES mise_users(id) ON DELETE RESTRICT,
    total_amount numeric(18,4) NOT NULL DEFAULT 0,
    total_cost_restored numeric(18,4) NOT NULL DEFAULT 0,
    is_simulated_payment boolean NOT NULL DEFAULT true,
    idempotency_key varchar(128) NOT NULL DEFAULT '',
    approve_idempotency_key varchar(128) NOT NULL DEFAULT '',
    completed_at timestamptz NULL,
    CONSTRAINT chk_pos_refund_status CHECK (status IN ('pending_approval', 'completed', 'rejected')),
    CONSTRAINT chk_pos_refund_method CHECK (refund_method IN ('cash', 'card')),
    CONSTRAINT chk_pos_refund_totals_gte_0 CHECK (total_amount >= 0 AND total_cost_restored >= 0)
);

CREATE UNIQUE INDEX IF NOT EXISTS uniq_pos_refund_number_per_org
    ON mise_pos_refunds (organization_id, number);

CREATE UNIQUE INDEX IF NOT EXISTS uniq_pos_refund_idem
    ON mise_pos_refunds (organization_id, idempotency_key)
    WHERE idempotency_key <> '';

CREATE UNIQUE INDEX IF NOT EXISTS uniq_pos_refund_approve_idem
    ON mise_pos_refunds (organization_id, approve_idempotency_key)
    WHERE approve_idempotency_key <> '';

CREATE INDEX IF NOT EXISTS idx_pos_refunds_branch_completed
    ON mise_pos_refunds (branch_id, status, completed_at DESC);

CREATE TABLE IF NOT EXISTS mise_pos_refund_lines (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now(),
    refund_id uuid NOT NULL REFERENCES mise_pos_refunds(id) ON DELETE CASCADE,
    sale_line_id uuid NOT NULL REFERENCES mise_pos_sale_lines(id) ON DELETE RESTRICT,
    product_id uuid NOT NULL REFERENCES mise_products(id) ON DELETE RESTRICT,
    variant_id uuid NOT NULL REFERENCES mise_product_variants(id) ON DELETE RESTRICT,
    sku_snap varchar(64) NOT NULL,
    product_name_snap varchar(200) NOT NULL,
    qty numeric(18,4) NOT NULL,
    unit_price numeric(18,4) NOT NULL,
    line_amount numeric(18,4) NOT NULL,
    cost_restored numeric(18,4) NOT NULL DEFAULT 0,
    stock_movement_id uuid NULL REFERENCES mise_stock_movements(id) ON DELETE RESTRICT,
    CONSTRAINT chk_pos_ref_line_qty_gt_0 CHECK (qty > 0),
    CONSTRAINT chk_pos_ref_line_amt_gte_0 CHECK (unit_price >= 0 AND line_amount >= 0 AND cost_restored >= 0)
);

CREATE INDEX IF NOT EXISTS idx_pos_refund_lines_sale_line
    ON mise_pos_refund_lines (sale_line_id);

CREATE TABLE IF NOT EXISTS mise_pos_refund_allocations (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now(),
    refund_line_id uuid NOT NULL REFERENCES mise_pos_refund_lines(id) ON DELETE CASCADE,
    source_allocation_id uuid NOT NULL REFERENCES mise_stock_movement_allocations(id) ON DELETE RESTRICT,
    source_batch_id uuid NOT NULL REFERENCES mise_stock_batches(id) ON DELETE RESTRICT,
    qty numeric(18,4) NOT NULL,
    unit_cost numeric(18,4) NOT NULL,
    total_cost numeric(18,4) NOT NULL,
    CONSTRAINT chk_pos_ref_alloc_qty_gt_0 CHECK (qty > 0)
);

CREATE INDEX IF NOT EXISTS idx_pos_ref_alloc_src
    ON mise_pos_refund_allocations (source_allocation_id);

CREATE TABLE IF NOT EXISTS mise_pos_payments (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now(),
    organization_id uuid NOT NULL REFERENCES mise_organizations(id) ON DELETE CASCADE,
    company_id uuid NOT NULL REFERENCES mise_companies(id) ON DELETE CASCADE,
    branch_id uuid NOT NULL REFERENCES mise_branches(id) ON DELETE CASCADE,
    shift_id uuid NOT NULL REFERENCES mise_pos_shifts(id) ON DELETE RESTRICT,
    sale_id uuid NULL REFERENCES mise_pos_sales(id) ON DELETE RESTRICT,
    refund_id uuid NULL REFERENCES mise_pos_refunds(id) ON DELETE RESTRICT,
    method varchar(16) NOT NULL,
    direction varchar(8) NOT NULL,
    amount numeric(18,4) NOT NULL,
    tendered_amount numeric(18,4) NOT NULL,
    change_amount numeric(18,4) NOT NULL DEFAULT 0,
    is_simulated boolean NOT NULL DEFAULT true,
    status varchar(16) NOT NULL DEFAULT 'confirmed',
    actor_id uuid NOT NULL REFERENCES mise_users(id) ON DELETE RESTRICT,
    reversed_at timestamptz NULL,
    reversed_by_id uuid NULL REFERENCES mise_users(id) ON DELETE RESTRICT,
    idempotency_key varchar(128) NOT NULL DEFAULT '',
    CONSTRAINT chk_pos_pay_method CHECK (method IN ('cash', 'card')),
    CONSTRAINT chk_pos_pay_dir CHECK (direction IN ('in', 'out')),
    CONSTRAINT chk_pos_pay_status CHECK (status IN ('confirmed', 'reversed')),
    CONSTRAINT chk_pos_pay_amt_gt_0 CHECK (amount > 0 AND tendered_amount >= amount AND change_amount >= 0)
);

CREATE UNIQUE INDEX IF NOT EXISTS uniq_pos_payment_idem
    ON mise_pos_payments (organization_id, idempotency_key)
    WHERE idempotency_key <> '';

CREATE INDEX IF NOT EXISTS idx_pos_payments_shift
    ON mise_pos_payments (shift_id, status, method, direction);
