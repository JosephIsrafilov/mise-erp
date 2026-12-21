# Mise `/api/v1/` Parity Matrix (Historical Reference — Pre-03.5)

> **Historical note (Sprint 03.5):** Django was retired from the active repository at `797dc16` / PR #1 `6ca46a3`. Mise now runs exclusively on Rust (`backend-rust/`). Active contract tests live in [scripts/test_api_contract_rust.py](../scripts/test_api_contract_rust.py) and `backend-rust/crates/mise-modules/tests/`. See [SPRINT_03_5_RESULTS.md](SPRINT_03_5_RESULTS.md) for the intentional `0004` inventory-count snapshot contract change.

**Baseline commit:** `29f0b77` (`main`, Django `5.2.20`, DRF `3.18.2`, PostgreSQL `16.16`, API `v0.3.0`)  
**Note:** Section B contract fixes are applied first in Django so both servers implement the exact same corrected semantics.

## Endpoint Matrix

| Method | URL | Auth / Permission | Request / Query | Response | Errors | Django | Rust |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `GET` | `/api/v1/health/` | Public | — | `{status, service, database, odoo_dependency, version}` | `503` | ✅ | ✅ |
| `GET` | `/api/v1/ready/` | Public (new readiness probe) | — | `{status, schema, odoo_dependency}` | `503` | N/A | ✅ |
| `POST` | `/api/v1/auth/login/` | Public | `{email, password}` | `{access, refresh, user}` | `401` | ✅ | ✅ |
| `POST` | `/api/v1/auth/refresh/` | Public | `{refresh}` | `{access, refresh}` | `401` | ✅ | ✅ |
| `POST` | `/api/v1/auth/logout/` | Auth | `{refresh}` | `{status: "logged_out"}` | `400/401` | ✅ | ✅ |
| `GET/PATCH` | `/api/v1/auth/me/` | Auth | `{full_name?, preferred_language?}` | `{user, memberships}` | `400/401` | ✅ | ✅ |
| `POST` | `/api/v1/auth/change-password/` | Auth | `{current_password, new_password}` | `{status: "password_updated"}` | `400/401` | ✅ | ✅ |
| `GET` | `/api/v1/tenancy/context/` | Auth | — | `{organizations, companies, branches, memberships}` | `401` | ✅ | ✅ |
| `GET` | `/api/v1/tenancy/organizations/` | Auth | — | `Organization[]` | `401` | ✅ | ✅ |
| `GET` | `/api/v1/tenancy/companies/` | Auth | `organization_id?` | `Company[]` | `403` | ✅ | ✅ |
| `GET` | `/api/v1/tenancy/branches/` | Auth | `organization_id?, company_id?` | `Branch[]` | `403` | ✅ | ✅ |
| `GET` | `/api/v1/tenancy/branches/:id/` | Auth + scope | — | `Branch` | `403/404` | ✅ | ✅ |
| `GET` | `/api/v1/tenancy/warehouses/` | Auth | `branch_id?` | `Warehouse[]` | `403` | ✅ | ✅ |
| `GET` | `/api/v1/profiles/templates/` | Auth | — | `{modes, templates}` | `401` | ✅ | ✅ |
| `GET/PATCH` | `/api/v1/profiles/branches/:id/` | `profile.view` / `profile.manage` | `BusinessProfileUpdate` | `BusinessProfile` | `403/400` | ✅ | ✅ |
| `GET/POST` | `/api/v1/profiles/categories/` | Auth / `category.manage` | `branch_id?, company_id?` | `CategoryConfig[]` / item | `403/400` | ✅ | ✅ |
| `PATCH/DELETE` | `/api/v1/profiles/categories/:id/` | `category.manage` | partial update | item / `204` | `403/404` | ✅ | ✅ |
| `GET` | `/api/v1/rbac/roles/` | Auth | — | `Role[]` | `401` | ✅ | ✅ |
| `GET` | `/api/v1/rbac/memberships/` | Auth (`users.manage` for others) | `organization_id?` | `Membership[]` | `403` | ✅ | ✅ |
| `GET` | `/api/v1/audit/logs/` | `audit.view` | `organization_id?, branch_id?, action?, limit?` | `AuditLog[]` | `403` | ✅ | ✅ |
| `GET` | `/api/v1/dashboard/summary/` | Auth + branch scope | `branch_id?` | Summary + real `low_stock_items` (`row_key`, `warehouse_id`), omitted cost if no perm, `null` sales | `403` | ✅ (B3 fixed) | ✅ |
| `GET` | `/api/v1/finance/metrics/` | `finance.view_{cost,margin,profit}` | `branch_id?` | Real `inventory_value`, `sales_data_available: false`, `null` sales | `403` | ✅ | ✅ |
| `GET/PATCH` | `/api/v1/admin/settings/` | `admin.settings` | `organization_id?, ...` | `Organization` | `403` | ✅ | ✅ |
| `GET` | `/api/v1/catalog/product-types/` | Auth | — | `[{code, label}]` | `401` | ✅ | ✅ |
| `GET/POST` | `/api/v1/catalog/uoms/` & `/:id/` | `catalog.view` / `catalog.manage` | `company_id?` | `UnitOfMeasure` | `403/400` | ✅ | ✅ |
| `GET/POST` | `/api/v1/catalog/uom-conversions/` | `catalog.view` / `catalog.manage` | `company_id?` | `UnitConversion` | `403/400` | ✅ | ✅ |
| `GET/POST/PATCH/DEL` | `/api/v1/catalog/brands/` & `/:id/` | `catalog.view` / `catalog.manage` | `company_id?` | `Brand` | `403/400` | ✅ | ✅ |
| `GET/POST/PATCH/DEL` | `/api/v1/catalog/categories/` & `/:id/` | `catalog.view` / `catalog.manage` | `company_id?` | `Category` | `403/400` | ✅ | ✅ |
| `GET/POST/PATCH/DEL` | `/api/v1/catalog/attributes/` & `/:id/` | `catalog.view` / `catalog.manage` | `company_id?` | `AttributeDefinition` | `403/400` | ✅ | ✅ |
| `GET/POST/PATCH/DEL` | `/api/v1/catalog/price-lists/` & `/:id/` & `/items/` | `catalog.view` / `catalog.manage` | `company_id?` | `PriceList` / items | `403/400` | ✅ | ✅ |
| `GET/POST` | `/api/v1/catalog/products/` | `catalog.view` / `catalog.manage` | `company_id?, branch_id?, search?, product_type?, category_id?, brand_id?, is_archived?, low_stock?, ordering?, page?, page_size?` | Paginated `ProductListItem` (cost stripped w/o `finance.view_cost`, explicit `stock_scope`) | `400/403` | ✅ (B1/B2 fixed) | ✅ |
| `POST` | `/api/v1/catalog/products/bulk-update/` | `catalog.manage` | `{company_id, product_ids, ...}` | `{updated_count}` | `400/403` | ✅ | ✅ |
| `GET/PATCH/DEL` | `/api/v1/catalog/products/:id/` | `catalog.view` / `catalog.manage` | `branch_id?` | `ProductDetail` (cost stripped, explicit `stock_scope`) | `400/403/404` | ✅ (B1 fixed) | ✅ |
| `GET/POST` | `/api/v1/catalog/products/:id/variants/` | `catalog.view` / `catalog.manage` | variant payload | `ProductVariant` (cost stripped) | `403/400` | ✅ | ✅ |
| `POST` | `/api/v1/catalog/products/:id/barcodes/` | `catalog.manage` | barcode payload | `Barcode` | `403/400` | ✅ | ✅ |
| `POST` | `/api/v1/catalog/products/:id/images/` | `catalog.manage` | image payload | `ProductImage` | `403/400` | ✅ | ✅ |
| `POST` | `/api/v1/catalog/products/:id/attributes/` | `catalog.manage` | typed attribute value | `AttributeValue` | `403/400` | ✅ | ✅ |
| `GET` | `/api/v1/inventory/locations/` | `inventory.view` | `branch_id?, warehouse_id?` | `StockLocation[]` | `403` | ✅ | ✅ |
| `GET` | `/api/v1/inventory/balances/` | `inventory.view` | `branch_id?, warehouse_id?, location_type?, search?, low_stock?, page?, page_size?` | Paginated `StockBalance` (cost stripped) | `403` | ✅ | ✅ |
| `GET` | `/api/v1/inventory/batches/` | `inventory.view` | `branch_id?, warehouse_id?, variant_id?, only_available?, page?` | Paginated `StockBatch` (cost stripped) | `403` | ✅ | ✅ |
| `GET` | `/api/v1/inventory/movements/` | `inventory.view` | `branch_id?, warehouse_id?, movement_type?, variant_id?, search?, page?` | Paginated `StockMovement` + allocations | `403` | ✅ | ✅ |
| `GET/PATCH/DEL` | `/api/v1/inventory/movements/:id/` | `inventory.view` | — | item / `409 Conflict` on PATCH/DELETE | `403/409` | ✅ | ✅ |
| `POST` | `/api/v1/inventory/receive/` | `inventory.manage` | `{warehouse, location?, variant, qty, unit_cost, idempotency_key?, ...}` | `{movement, batch}` | `400/403/409` | ✅ (B4 fixed) | ✅ |
| `POST` | `/api/v1/inventory/issue/` | `inventory.manage` | `{warehouse, location?, variant, qty, idempotency_key?, ...}` | `StockMovement` + FIFO allocations | `400/403/409` | ✅ (B4 fixed) | ✅ |
| `GET/POST` | `/api/v1/inventory/reservations/` | `inventory.view` / `inventory.manage` | `branch_id?, warehouse_id?, status?` | `StockReservation` | `400/403/409` | ✅ (B4 fixed) | ✅ |
| `POST` | `/api/v1/inventory/reservations/:id/release/` | `inventory.manage` | — | `StockReservation` | `403/409` | ✅ | ✅ |
| `GET/POST` | `/api/v1/inventory/transfers/` & `/:id/post/` & `/:id/receive/` | `inventory.view` / `inventory.manage` | transfer payload | `StockTransfer` | `400/403/409` | ✅ (B4 fixed) | ✅ |
| `GET/POST` | `/api/v1/inventory/adjustments/` & `/:id/post/` | `inventory.view` / `inventory.manage` | adjustment payload | `StockAdjustment` | `400/403/409` | ✅ (B4 fixed) | ✅ |
| `GET/POST` | `/api/v1/inventory/counts/` & `/:id/post/` | `inventory.view` / `inventory.manage` | count payload | `InventoryCount` | `400/403/409` | ✅ (B4 fixed) | ✅ |
| `POST` | `/api/v1/inventory/rebuild-balances/` | `inventory.manage` | — | `{rebuilt_balances}` | `403` | ✅ | ✅ |
| `GET/POST/PATCH` | `/api/v1/purchasing/suppliers/` & `/:id/` & `/contacts/` | `purchasing.view` / `purchasing.manage` | supplier payload | `Supplier` | `403/400` | ✅ | ✅ |
| `GET/POST` | `/api/v1/purchasing/purchase-orders/` & `/:id/` | `purchasing.view` / `purchasing.manage` | PO payload | Paginated `PurchaseOrder` | `403/400` | ✅ | ✅ |
| `GET/POST` | `/api/v1/purchasing/goods-receipts/` & `/:id/post/` | `purchasing.view` / `purchasing.manage` | GRN payload | `GoodsReceipt` | `400/403/409` | ✅ (B4 fixed) | ✅ |
| `GET` | `/api/v1/purchasing/price-history/` | `purchasing.view` + `finance.view_cost` | `company_id?, variant_id?, supplier_id?, search?, page?` | Paginated `PriceHistoryItem` | `403` | ✅ | ✅ |
| `GET` | `/api/schema/`, `/api/docs/` | Public | — | OpenAPI JSON & Swagger UI | — | ✅ | ✅ |

## Section B Discrepancies (Fixed in Django Before Porting)

| Bug | Baseline Behavior (`29f0b77`) | Corrected Contract | Test |
| --- | --- | --- | --- |
| **B1** Catalog stock scope | Summed physical `on_hand_qty` across all company branches & all zones (including quarantine/damaged/transit); no `available` | Explicit `branch_id` required for `stock_scope="branch_main"` (`MAIN` zone only, `stock_on_hand`, `stock_reserved`, `stock_available`). Omitting `branch_id` returns `null` + `"unspecified"`. | `test_branch_scoped_stock_excludes_quarantine_and_respects_reservations` |
| **B2** `low_stock=true` filter | Checked only `Product.min_stock_qty > 0`, ignoring stock balances & variant overrides | Requires `branch_id`; `EXISTS` check against `MAIN` `StockBalance` where `on_hand < COALESCE(variant.min_stock_qty, product.min_stock_qty)` and effective threshold `> 0`. Missing balance does not alert. | `test_low_stock_filter_and_duplicate_warehouse_row_keys` |
| **B3** Dashboard `low_stock_items` key | Tracked only by `variant_id`, causing Angular duplicate key errors across warehouses | Returns unique `row_key` (`warehouse:location:variant`), `balance_id`, `warehouse_id`, `location_id`; Angular tracks `item.row_key` and preserves `?low_stock=true` link. | `test_low_stock_filter_and_duplicate_warehouse_row_keys` |
| **B4** Strict `idempotency_key` | Reused key returned old movement even if `qty`/`variant`/`location`/`cost` differed | Payload mismatch or cross-document reuse returns `409 Conflict` (`IdempotencyConflictError`) with zero side effects; RBAC runs before idempotency lookup. | `test_strict_idempotency_conflict_and_permission_order` + `test_concurrent_same_idempotency_key_no_duplicate_movement` |
