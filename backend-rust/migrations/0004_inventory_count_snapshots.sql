-- Sprint 03.5: Server-captured inventory count snapshots.
-- Eliminates client-supplied backdated counted_at bypass by binding every draft count
-- to an immutable server snapshot captured BEFORE physical counting begins.

CREATE TABLE IF NOT EXISTS mise_inventory_count_snapshots (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    organization_id uuid NOT NULL REFERENCES mise_organizations(id) ON DELETE CASCADE,
    company_id uuid NOT NULL REFERENCES mise_companies(id) ON DELETE CASCADE,
    branch_id uuid NOT NULL REFERENCES mise_branches(id) ON DELETE CASCADE,
    warehouse_id uuid NOT NULL REFERENCES mise_warehouses(id) ON DELETE CASCADE,
    location_id uuid NOT NULL REFERENCES mise_stock_locations(id) ON DELETE RESTRICT,
    captured_at timestamptz NOT NULL DEFAULT now(),
    captured_by_id uuid NOT NULL REFERENCES mise_users(id) ON DELETE RESTRICT,
    status varchar(20) NOT NULL DEFAULT 'open',
    consumed_by_count_id uuid NULL,
    notes text NOT NULL DEFAULT '',
    CONSTRAINT chk_cnt_snap_status CHECK (status IN ('open', 'consumed', 'cancelled'))
);

CREATE INDEX IF NOT EXISTS idx_cnt_snap_wh_status
    ON mise_inventory_count_snapshots (warehouse_id, status, captured_at DESC);

CREATE TABLE IF NOT EXISTS mise_inventory_count_snapshot_lines (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now(),
    snapshot_id uuid NOT NULL REFERENCES mise_inventory_count_snapshots(id) ON DELETE CASCADE,
    product_id uuid NOT NULL REFERENCES mise_products(id) ON DELETE RESTRICT,
    variant_id uuid NOT NULL REFERENCES mise_product_variants(id) ON DELETE RESTRICT,
    system_qty numeric(18,4) NOT NULL DEFAULT 0,
    movement_version bigint NOT NULL DEFAULT 0,
    CONSTRAINT uniq_cnt_snap_line_variant UNIQUE (snapshot_id, variant_id),
    CONSTRAINT chk_cnt_snap_line_qty_gte_0 CHECK (system_qty >= 0),
    CONSTRAINT chk_cnt_snap_line_ver_gte_0 CHECK (movement_version >= 0)
);

CREATE INDEX IF NOT EXISTS idx_cnt_snap_lines_snap
    ON mise_inventory_count_snapshot_lines (snapshot_id);

ALTER TABLE mise_inventory_counts
    ADD COLUMN IF NOT EXISTS snapshot_id uuid NULL
    REFERENCES mise_inventory_count_snapshots(id) ON DELETE RESTRICT;

CREATE INDEX IF NOT EXISTS idx_cnt_snapshot_id
    ON mise_inventory_counts (snapshot_id)
    WHERE snapshot_id IS NOT NULL;
