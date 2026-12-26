-- Sprint 05: Restaurant (Döner/Fast-Casual) Terminal, PIN device pairing, floor plan, modifiers,
-- versioned recipes (BOM), skewer yield/shrinkage tracking, KDS, and graceful BOM shortfalls.
-- Strictly additive & idempotent; preserves 100% compatibility with Sprint 04 retail/services POS.

-- 1. Permissions & role assignments
INSERT INTO mise_permissions (id, created_at, updated_at, code, name, category, description)
VALUES
    (gen_random_uuid(), now(), now(), 'pos.void_after_prep', 'Void after kitchen prep', 'pos', 'Authorize voiding order lines after cooking has started'),
    (gen_random_uuid(), now(), now(), 'kitchen.manage', 'Manage kitchen queue & skewers', 'restaurant', 'Advance KDS line statuses and mount/close skewers'),
    (gen_random_uuid(), now(), now(), 'recipes.manage', 'Manage recipes, modifiers & tables', 'restaurant', 'Configure dining zones, tables, modifiers, and versioned recipes'),
    (gen_random_uuid(), now(), now(), 'intelligence.view', 'View radar & forecasts', 'intelligence', 'Read anti-fraud alerts, procurement forecasts, and menu matrix')
ON CONFLICT (code) DO NOTHING;

INSERT INTO mise_roles_permissions (role_id, permission_id)
SELECT r.id, p.id
FROM mise_roles r
JOIN mise_permissions p ON p.code IN ('pos.void_after_prep', 'kitchen.manage', 'recipes.manage', 'intelligence.view')
WHERE r.code IN ('owner', 'administrator', 'manager')
ON CONFLICT DO NOTHING;

INSERT INTO mise_roles_permissions (role_id, permission_id)
SELECT r.id, p.id
FROM mise_roles r
JOIN mise_permissions p ON p.code = 'kitchen.manage'
WHERE r.code = 'kitchen_staff'
ON CONFLICT DO NOTHING;

INSERT INTO mise_roles_permissions (role_id, permission_id)
SELECT r.id, p.id
FROM mise_roles r
JOIN mise_permissions p ON p.code = 'intelligence.view'
WHERE r.code = 'accountant'
ON CONFLICT DO NOTHING;

-- 2. Staff PIN & Terminal Device Pairing
ALTER TABLE mise_users
    ADD COLUMN IF NOT EXISTS pin_hash varchar(255) NULL;

CREATE TABLE IF NOT EXISTS mise_terminal_devices (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    organization_id uuid NOT NULL REFERENCES mise_organizations(id) ON DELETE CASCADE,
    company_id uuid NOT NULL REFERENCES mise_companies(id) ON DELETE CASCADE,
    branch_id uuid NOT NULL REFERENCES mise_branches(id) ON DELETE CASCADE,
    register_id uuid NULL REFERENCES mise_pos_registers(id) ON DELETE SET NULL,
    device_name varchar(120) NOT NULL,
    device_kind varchar(24) NOT NULL DEFAULT 'waiter_phone',
    token_hash varchar(128) NOT NULL UNIQUE,
    is_active boolean NOT NULL DEFAULT true,
    last_seen_at timestamptz NULL,
    created_by_id uuid NULL REFERENCES mise_users(id) ON DELETE SET NULL,
    CONSTRAINT chk_term_device_kind CHECK (device_kind IN ('waiter_phone', 'counter_pos', 'kds_screen'))
);

CREATE INDEX IF NOT EXISTS idx_term_devices_branch
    ON mise_terminal_devices (branch_id, is_active);

CREATE TABLE IF NOT EXISTS mise_pin_attempts (
    id uuid PRIMARY KEY,
    device_id uuid NOT NULL REFERENCES mise_terminal_devices(id) ON DELETE CASCADE,
    attempted_at timestamptz NOT NULL DEFAULT now(),
    success boolean NOT NULL DEFAULT false
);

CREATE INDEX IF NOT EXISTS idx_pin_attempts_device_time
    ON mise_pin_attempts (device_id, attempted_at DESC);

-- 3. Dining Zones & Tables
CREATE TABLE IF NOT EXISTS mise_dining_zones (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    organization_id uuid NOT NULL REFERENCES mise_organizations(id) ON DELETE CASCADE,
    company_id uuid NOT NULL REFERENCES mise_companies(id) ON DELETE CASCADE,
    branch_id uuid NOT NULL REFERENCES mise_branches(id) ON DELETE CASCADE,
    code varchar(48) NOT NULL,
    name varchar(120) NOT NULL,
    sort_order integer NOT NULL DEFAULT 0,
    is_active boolean NOT NULL DEFAULT true,
    CONSTRAINT uniq_dining_zone_code_per_branch UNIQUE (branch_id, code)
);

CREATE TABLE IF NOT EXISTS mise_dining_tables (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    organization_id uuid NOT NULL REFERENCES mise_organizations(id) ON DELETE CASCADE,
    company_id uuid NOT NULL REFERENCES mise_companies(id) ON DELETE CASCADE,
    branch_id uuid NOT NULL REFERENCES mise_branches(id) ON DELETE CASCADE,
    zone_id uuid NOT NULL REFERENCES mise_dining_zones(id) ON DELETE CASCADE,
    code varchar(32) NOT NULL,
    name varchar(80) NOT NULL,
    seats_count integer NOT NULL DEFAULT 4,
    pos_x integer NOT NULL DEFAULT 0,
    pos_y integer NOT NULL DEFAULT 0,
    shape varchar(16) NOT NULL DEFAULT 'square',
    sort_order integer NOT NULL DEFAULT 0,
    is_active boolean NOT NULL DEFAULT true,
    CONSTRAINT chk_dining_table_seats CHECK (seats_count > 0),
    CONSTRAINT chk_dining_table_shape CHECK (shape IN ('square', 'round', 'rect')),
    CONSTRAINT uniq_dining_table_code_per_branch UNIQUE (branch_id, code)
);

CREATE INDEX IF NOT EXISTS idx_dining_tables_zone
    ON mise_dining_tables (zone_id, sort_order);

-- 4. Modifiers (price + ingredient delta)
CREATE TABLE IF NOT EXISTS mise_modifier_groups (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    organization_id uuid NOT NULL REFERENCES mise_organizations(id) ON DELETE CASCADE,
    company_id uuid NOT NULL REFERENCES mise_companies(id) ON DELETE CASCADE,
    code varchar(48) NOT NULL,
    name_i18n jsonb NOT NULL DEFAULT '{}'::jsonb,
    selection_mode varchar(24) NOT NULL DEFAULT 'multi',
    min_select integer NOT NULL DEFAULT 0,
    max_select integer NOT NULL DEFAULT 10,
    sort_order integer NOT NULL DEFAULT 0,
    is_active boolean NOT NULL DEFAULT true,
    CONSTRAINT chk_mod_group_mode CHECK (selection_mode IN ('single_required', 'single_optional', 'multi')),
    CONSTRAINT chk_mod_group_bounds CHECK (min_select >= 0 AND max_select >= min_select),
    CONSTRAINT uniq_mod_group_code_per_company UNIQUE (company_id, code)
);

CREATE TABLE IF NOT EXISTS mise_modifiers (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    group_id uuid NOT NULL REFERENCES mise_modifier_groups(id) ON DELETE CASCADE,
    code varchar(48) NOT NULL,
    name_i18n jsonb NOT NULL DEFAULT '{}'::jsonb,
    price_delta numeric(18,4) NOT NULL DEFAULT 0,
    ingredient_variant_id uuid NULL REFERENCES mise_product_variants(id) ON DELETE SET NULL,
    ingredient_qty_delta numeric(18,4) NOT NULL DEFAULT 0,
    is_default boolean NOT NULL DEFAULT false,
    sort_order integer NOT NULL DEFAULT 0,
    is_active boolean NOT NULL DEFAULT true,
    CONSTRAINT uniq_mod_code_per_group UNIQUE (group_id, code)
);

CREATE TABLE IF NOT EXISTS mise_product_modifier_groups (
    id uuid PRIMARY KEY,
    product_id uuid NOT NULL REFERENCES mise_products(id) ON DELETE CASCADE,
    modifier_group_id uuid NOT NULL REFERENCES mise_modifier_groups(id) ON DELETE CASCADE,
    sort_order integer NOT NULL DEFAULT 0,
    CONSTRAINT uniq_prod_mod_group UNIQUE (product_id, modifier_group_id)
);

CREATE INDEX IF NOT EXISTS idx_prod_mod_groups_prod
    ON mise_product_modifier_groups (product_id, sort_order);

-- 5. Versioned Recipes (BOM), Skewer Batches & Graceful Shortfalls
CREATE TABLE IF NOT EXISTS mise_recipes (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    organization_id uuid NOT NULL REFERENCES mise_organizations(id) ON DELETE CASCADE,
    company_id uuid NOT NULL REFERENCES mise_companies(id) ON DELETE CASCADE,
    product_id uuid NOT NULL REFERENCES mise_products(id) ON DELETE CASCADE,
    variant_id uuid NULL REFERENCES mise_product_variants(id) ON DELETE CASCADE,
    version integer NOT NULL DEFAULT 1,
    is_active boolean NOT NULL DEFAULT true,
    output_qty numeric(18,4) NOT NULL DEFAULT 1,
    prep_station varchar(32) NOT NULL DEFAULT 'doner',
    prep_time_sec integer NOT NULL DEFAULT 180,
    notes text NOT NULL DEFAULT '',
    created_by_id uuid NULL REFERENCES mise_users(id) ON DELETE SET NULL,
    CONSTRAINT chk_recipe_output_gt_0 CHECK (output_qty > 0),
    CONSTRAINT chk_recipe_version_gt_0 CHECK (version > 0)
);

CREATE INDEX IF NOT EXISTS idx_recipes_product_active
    ON mise_recipes (product_id, variant_id, is_active, version DESC);

CREATE TABLE IF NOT EXISTS mise_recipe_lines (
    id uuid PRIMARY KEY,
    recipe_id uuid NOT NULL REFERENCES mise_recipes(id) ON DELETE CASCADE,
    ingredient_variant_id uuid NOT NULL REFERENCES mise_product_variants(id) ON DELETE RESTRICT,
    qty numeric(18,4) NOT NULL,
    applies_on_order_type varchar(16) NULL,
    CONSTRAINT chk_recipe_line_qty_gt_0 CHECK (qty > 0),
    CONSTRAINT chk_recipe_line_order_type CHECK (applies_on_order_type IS NULL OR applies_on_order_type IN ('dine_in', 'takeaway', 'delivery'))
);

CREATE INDEX IF NOT EXISTS idx_recipe_lines_recipe
    ON mise_recipe_lines (recipe_id);

CREATE TABLE IF NOT EXISTS mise_skewer_batches (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    organization_id uuid NOT NULL REFERENCES mise_organizations(id) ON DELETE CASCADE,
    company_id uuid NOT NULL REFERENCES mise_companies(id) ON DELETE CASCADE,
    branch_id uuid NOT NULL REFERENCES mise_branches(id) ON DELETE CASCADE,
    warehouse_id uuid NOT NULL REFERENCES mise_warehouses(id) ON DELETE RESTRICT,
    shift_id uuid NULL REFERENCES mise_pos_shifts(id) ON DELETE SET NULL,
    number varchar(64) NOT NULL,
    status varchar(16) NOT NULL DEFAULT 'active',
    raw_variant_id uuid NOT NULL REFERENCES mise_product_variants(id) ON DELETE RESTRICT,
    cooked_variant_id uuid NOT NULL REFERENCES mise_product_variants(id) ON DELETE RESTRICT,
    raw_weight_kg numeric(18,4) NOT NULL,
    expected_yield_pct numeric(6,2) NOT NULL,
    expected_cooked_kg numeric(18,4) NOT NULL,
    raw_cost_total numeric(18,4) NOT NULL DEFAULT 0,
    effective_unit_cost numeric(18,4) NOT NULL DEFAULT 0,
    output_batch_id uuid NULL REFERENCES mise_stock_batches(id) ON DELETE RESTRICT,
    actual_leftover_kg numeric(18,4) NULL,
    scrap_kg numeric(18,4) NULL,
    theoretical_leftover_kg numeric(18,4) NULL,
    variance_kg numeric(18,4) NULL,
    variance_value numeric(18,4) NULL,
    mounted_by_id uuid NOT NULL REFERENCES mise_users(id) ON DELETE RESTRICT,
    closed_by_id uuid NULL REFERENCES mise_users(id) ON DELETE RESTRICT,
    mounted_at timestamptz NOT NULL DEFAULT now(),
    closed_at timestamptz NULL,
    notes text NOT NULL DEFAULT '',
    CONSTRAINT chk_skewer_status CHECK (status IN ('active', 'closed')),
    CONSTRAINT chk_skewer_raw_gt_0 CHECK (raw_weight_kg > 0),
    CONSTRAINT chk_skewer_yield CHECK (expected_yield_pct > 0 AND expected_yield_pct <= 100),
    CONSTRAINT chk_skewer_cooked_gt_0 CHECK (expected_cooked_kg > 0),
    CONSTRAINT uniq_skewer_number_per_org UNIQUE (organization_id, number)
);

CREATE INDEX IF NOT EXISTS idx_skewers_branch_status
    ON mise_skewer_batches (branch_id, status, mounted_at DESC);

CREATE TABLE IF NOT EXISTS mise_bom_shortfalls (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now(),
    organization_id uuid NOT NULL REFERENCES mise_organizations(id) ON DELETE CASCADE,
    company_id uuid NOT NULL REFERENCES mise_companies(id) ON DELETE CASCADE,
    branch_id uuid NOT NULL REFERENCES mise_branches(id) ON DELETE CASCADE,
    warehouse_id uuid NOT NULL REFERENCES mise_warehouses(id) ON DELETE RESTRICT,
    order_line_id uuid NULL,
    ingredient_variant_id uuid NOT NULL REFERENCES mise_product_variants(id) ON DELETE RESTRICT,
    shortfall_qty numeric(18,4) NOT NULL,
    estimated_unit_cost numeric(18,4) NOT NULL DEFAULT 0,
    resolved boolean NOT NULL DEFAULT false,
    notes text NOT NULL DEFAULT '',
    CONSTRAINT chk_bom_shortfall_gt_0 CHECK (shortfall_qty > 0)
);

CREATE INDEX IF NOT EXISTS idx_bom_shortfalls_branch
    ON mise_bom_shortfalls (branch_id, resolved, created_at DESC);

-- 6. Restaurant Orders, Lines, Line Modifiers & Kitchen Consumptions
CREATE TABLE IF NOT EXISTS mise_restaurant_orders (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    organization_id uuid NOT NULL REFERENCES mise_organizations(id) ON DELETE CASCADE,
    company_id uuid NOT NULL REFERENCES mise_companies(id) ON DELETE CASCADE,
    branch_id uuid NOT NULL REFERENCES mise_branches(id) ON DELETE CASCADE,
    warehouse_id uuid NOT NULL REFERENCES mise_warehouses(id) ON DELETE RESTRICT,
    register_id uuid NOT NULL REFERENCES mise_pos_registers(id) ON DELETE RESTRICT,
    shift_id uuid NOT NULL REFERENCES mise_pos_shifts(id) ON DELETE RESTRICT,
    table_id uuid NULL REFERENCES mise_dining_tables(id) ON DELETE SET NULL,
    order_type varchar(16) NOT NULL DEFAULT 'dine_in',
    queue_number integer NOT NULL DEFAULT 1,
    business_day date NOT NULL DEFAULT CURRENT_DATE,
    number varchar(64) NOT NULL,
    status varchar(24) NOT NULL DEFAULT 'open',
    guests_count integer NOT NULL DEFAULT 1,
    waiter_id uuid NOT NULL REFERENCES mise_users(id) ON DELETE RESTRICT,
    idempotency_key varchar(128) NOT NULL DEFAULT '',
    notes text NOT NULL DEFAULT '',
    opened_at timestamptz NOT NULL DEFAULT now(),
    closed_at timestamptz NULL,
    CONSTRAINT chk_rest_order_type CHECK (order_type IN ('dine_in', 'takeaway', 'delivery')),
    CONSTRAINT chk_rest_order_status CHECK (status IN ('open', 'in_kitchen', 'ready', 'partially_paid', 'closed', 'cancelled')),
    CONSTRAINT chk_rest_order_guests CHECK (guests_count > 0),
    CONSTRAINT uniq_rest_order_number_per_org UNIQUE (organization_id, number)
);

CREATE UNIQUE INDEX IF NOT EXISTS uniq_rest_order_idem
    ON mise_restaurant_orders (organization_id, idempotency_key)
    WHERE idempotency_key <> '';

CREATE INDEX IF NOT EXISTS idx_rest_orders_branch_status
    ON mise_restaurant_orders (branch_id, status, opened_at DESC);

CREATE INDEX IF NOT EXISTS idx_rest_orders_branch_day_queue
    ON mise_restaurant_orders (branch_id, business_day, queue_number DESC);

CREATE TABLE IF NOT EXISTS mise_restaurant_order_lines (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    order_id uuid NOT NULL REFERENCES mise_restaurant_orders(id) ON DELETE CASCADE,
    product_id uuid NOT NULL REFERENCES mise_products(id) ON DELETE RESTRICT,
    variant_id uuid NOT NULL REFERENCES mise_product_variants(id) ON DELETE RESTRICT,
    product_name_snap varchar(200) NOT NULL,
    variant_name_snap varchar(200) NOT NULL,
    sku_snap varchar(64) NOT NULL,
    product_type_snap varchar(24) NOT NULL,
    qty numeric(18,4) NOT NULL,
    settled_qty numeric(18,4) NOT NULL DEFAULT 0,
    unit_base_price numeric(18,4) NOT NULL,
    modifiers_price_delta numeric(18,4) NOT NULL DEFAULT 0,
    unit_price numeric(18,4) NOT NULL,
    line_total numeric(18,4) NOT NULL,
    guest_no integer NOT NULL DEFAULT 1,
    course_no integer NOT NULL DEFAULT 1,
    prep_station varchar(32) NOT NULL DEFAULT 'doner',
    kds_status varchar(20) NOT NULL DEFAULT 'draft',
    sent_to_kitchen_at timestamptz NULL,
    prep_started_at timestamptz NULL,
    ready_at timestamptz NULL,
    served_at timestamptz NULL,
    voided_at timestamptz NULL,
    voided_by_id uuid NULL REFERENCES mise_users(id) ON DELETE SET NULL,
    void_approved_by_id uuid NULL REFERENCES mise_users(id) ON DELETE SET NULL,
    void_reason text NOT NULL DEFAULT '',
    recipe_id uuid NULL REFERENCES mise_recipes(id) ON DELETE SET NULL,
    bom_deducted_at timestamptz NULL,
    bom_total_cost numeric(18,4) NOT NULL DEFAULT 0,
    notes text NOT NULL DEFAULT '',
    CONSTRAINT chk_rest_line_qty_gt_0 CHECK (qty > 0),
    CONSTRAINT chk_rest_line_settled CHECK (settled_qty >= 0 AND settled_qty <= qty),
    CONSTRAINT chk_rest_line_kds_status CHECK (kds_status IN ('draft', 'queued', 'preparing', 'ready', 'served', 'voided')),
    CONSTRAINT chk_rest_line_prices_gte_0 CHECK (unit_base_price >= 0 AND unit_price >= 0 AND line_total >= 0 AND bom_total_cost >= 0)
);

CREATE INDEX IF NOT EXISTS idx_rest_order_lines_order
    ON mise_restaurant_order_lines (order_id);

CREATE INDEX IF NOT EXISTS idx_rest_order_lines_kds
    ON mise_restaurant_order_lines (kds_status, prep_station, sent_to_kitchen_at ASC);

CREATE TABLE IF NOT EXISTS mise_restaurant_order_line_modifiers (
    id uuid PRIMARY KEY,
    order_line_id uuid NOT NULL REFERENCES mise_restaurant_order_lines(id) ON DELETE CASCADE,
    modifier_id uuid NULL REFERENCES mise_modifiers(id) ON DELETE SET NULL,
    group_name_snap varchar(120) NOT NULL,
    modifier_name_snap varchar(120) NOT NULL,
    price_delta numeric(18,4) NOT NULL DEFAULT 0,
    ingredient_variant_id uuid NULL REFERENCES mise_product_variants(id) ON DELETE SET NULL,
    ingredient_qty_delta numeric(18,4) NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_rest_line_mods_line
    ON mise_restaurant_order_line_modifiers (order_line_id);

CREATE TABLE IF NOT EXISTS mise_kitchen_line_consumptions (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now(),
    order_line_id uuid NOT NULL REFERENCES mise_restaurant_order_lines(id) ON DELETE CASCADE,
    ingredient_variant_id uuid NOT NULL REFERENCES mise_product_variants(id) ON DELETE RESTRICT,
    stock_movement_id uuid NOT NULL REFERENCES mise_stock_movements(id) ON DELETE RESTRICT,
    qty numeric(18,4) NOT NULL,
    total_cost numeric(18,4) NOT NULL DEFAULT 0,
    CONSTRAINT chk_kitchen_cons_qty_gt_0 CHECK (qty > 0)
);

CREATE INDEX IF NOT EXISTS idx_kitchen_cons_line
    ON mise_kitchen_line_consumptions (order_line_id);

-- 7. Clean nullable extensions on Sprint 04 POS tables (zero regression on retail/services)
ALTER TABLE mise_pos_sales
    ADD COLUMN IF NOT EXISTS restaurant_order_id uuid NULL REFERENCES mise_restaurant_orders(id) ON DELETE RESTRICT,
    ADD COLUMN IF NOT EXISTS order_type varchar(16) NOT NULL DEFAULT 'retail',
    ADD COLUMN IF NOT EXISTS queue_number integer NULL;

ALTER TABLE mise_pos_sale_lines
    ADD COLUMN IF NOT EXISTS restaurant_order_line_id uuid NULL REFERENCES mise_restaurant_order_lines(id) ON DELETE RESTRICT,
    ADD COLUMN IF NOT EXISTS modifiers_summary text NOT NULL DEFAULT '',
    ADD COLUMN IF NOT EXISTS bom_pre_deducted boolean NOT NULL DEFAULT false;

CREATE INDEX IF NOT EXISTS idx_pos_sales_rest_order
    ON mise_pos_sales (restaurant_order_id)
    WHERE restaurant_order_id IS NOT NULL;
