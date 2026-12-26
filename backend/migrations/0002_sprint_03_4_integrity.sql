-- Sprint 03.4 integrity migration:
-- 1. Monotonic per-(location, variant) movement version for stale inventory count detection.
-- 2. Explicit count snapshot timestamp (counted_at) preserved across posts/conflicts.
-- 3. Partial index for exact in-transit batch linkage by (source_doc_type, source_doc_id, source_line_id).

ALTER TABLE mise_stock_balances
    ADD COLUMN IF NOT EXISTS movement_version bigint NOT NULL DEFAULT 0;

UPDATE mise_stock_balances b
SET movement_version = sub.cnt
FROM (
    SELECT location_id, variant_id, COUNT(*)::bigint AS cnt
    FROM mise_stock_movements
    GROUP BY location_id, variant_id
) sub
WHERE b.location_id = sub.location_id
  AND b.variant_id = sub.variant_id
  AND b.movement_version = 0;

ALTER TABLE mise_inventory_counts
    ADD COLUMN IF NOT EXISTS counted_at timestamp with time zone;

UPDATE mise_inventory_counts
SET counted_at = created_at
WHERE counted_at IS NULL;

ALTER TABLE mise_inventory_counts
    ALTER COLUMN counted_at SET NOT NULL;

ALTER TABLE mise_inventory_count_lines
    ADD COLUMN IF NOT EXISTS baseline_movement_version bigint NOT NULL DEFAULT 0;

UPDATE mise_inventory_count_lines l
SET baseline_movement_version = COALESCE((
    SELECT COUNT(*)::bigint
    FROM mise_stock_movements m
    JOIN mise_inventory_counts c ON c.id = l.inventory_count_id
    WHERE m.location_id = c.location_id
      AND m.variant_id = l.variant_id
      AND m.created_at <= c.counted_at
), 0)
WHERE l.baseline_movement_version = 0;

CREATE INDEX IF NOT EXISTS idx_batch_source_doc_active
    ON mise_stock_batches (location_id, variant_id, source_doc_type, source_doc_id, source_line_id)
    WHERE remaining_qty > 0;
