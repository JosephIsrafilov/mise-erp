-- Sprint 03.4 catalog search performance indexes (backed by EXPLAIN ANALYZE on 100k catalog).
-- Baseline correlated OR EXISTS + ILIKE took 480-982 ms (3 seq scans, 7863 buffer hits).
-- Combined with rewritten IN (SELECT ... UNION ...) in catalog.rs: 0.3-8.6 ms (55x-1568x faster).

CREATE EXTENSION IF NOT EXISTS pg_trgm;

-- Exact case-insensitive SKU/barcode btree lookups (company-scoped).
CREATE INDEX IF NOT EXISTS idx_prod_comp_lower_sku
    ON mise_products (company_id, lower(sku));
CREATE INDEX IF NOT EXISTS idx_var_comp_lower_sku
    ON mise_product_variants (company_id, lower(sku));
CREATE INDEX IF NOT EXISTS idx_bc_comp_lower_code
    ON mise_barcodes (company_id, lower(code));

-- Substring ILIKE '%...%' trigram GIN indexes.
CREATE INDEX IF NOT EXISTS idx_prod_name_trgm
    ON mise_products USING gin (name gin_trgm_ops);
CREATE INDEX IF NOT EXISTS idx_prod_sku_trgm
    ON mise_products USING gin (sku gin_trgm_ops);
CREATE INDEX IF NOT EXISTS idx_var_name_trgm
    ON mise_product_variants USING gin (name gin_trgm_ops);
CREATE INDEX IF NOT EXISTS idx_var_sku_trgm
    ON mise_product_variants USING gin (sku gin_trgm_ops);
CREATE INDEX IF NOT EXISTS idx_bc_code_trgm
    ON mise_barcodes USING gin (code gin_trgm_ops);
