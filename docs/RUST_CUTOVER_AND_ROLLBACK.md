# Mise — Rust Cutover, Migration, Backup & Rollback Guide

> **Sprint 03.5 Update:** Mise now runs exclusively on **Rust (Axum + Tokio + SQLx + PostgreSQL 16)**. Django (`backend/`) has been retired from active code, containers, and CI (preserved in Git history up to `797dc16` / `6ca46a3`). Never attach Django to a database migrated beyond `0001_baseline_schema.sql`.

## Core Rule: Single Schema Owner at Any Time

At any point in time, **exactly one** runtime/migrator owns a PostgreSQL database. Before starting `mise-rust-backend` after a fresh install or upgrade, always run `mise-admin migrate`.

## Three Supported Database Paths

| Path | Starting State | Required Command Sequence | Notes |
| --- | --- | --- | --- |
| **1. Fresh empty DB** | Empty PostgreSQL 16 DB | `mise-admin migrate` → *(optional dev/demo: `seed-demo` + `seed-catalog`)* → `mise-admin verify` | Do **not** run `adopt-django-schema`. Normal server startup never auto-seeds demo data. |
| **2. Existing Rust DB upgrade (`0001` → latest)** | DB with `_sqlx_migrations` at version `1` | Binary backup → `mise-admin migrate` → `mise-admin verify` → `mise-admin transit-exceptions` | Applies `0002` (`movement_version`, `counted_at`, `source_line_id` index), `0003` (`pg_trgm` + btree search indexes), `0004` (`mise_inventory_count_snapshots`). Re-running `migrate` is a no-op. |
| **3. Legacy Django DB cutover** | Frozen Django `mise_core` DB (`59a39e9`/`29f0b77`) | Binary `pg_dump` → restore into target empty DB → **`mise-admin adopt-django-schema` → `mise-admin migrate` → `mise-admin verify` → `mise-admin transit-exceptions`** | `adopt-django-schema` records **only** version `1` (`0001_baseline_schema.sql`). **`mise-admin migrate` is mandatory** to create `0002`, `0003`, `0004` columns, tables, `pg_trgm`, and indexes. |

### Meaning of `mise-admin transit-exceptions`

Reports open `in_transit` transfer lines whose transit batches cannot be matched unambiguously to `(source_doc_type='stock_transfer', source_doc_id, source_line_id)`:
- `missing_transit_location` — transfer has no `transit_location_id`.
- `exact_line_qty_mismatch` — linked transit batches do not sum to the transfer line quantity.
- `ambiguous_legacy_multi_line_same_variant` — legacy pre-`0002` transfer has multiple lines for the same variant without `source_line_id`; **must be resolved manually**, never auto-substituted by SKU.
- `legacy_qty_mismatch` — single-line legacy transfer exists but total unlinked qty differs.
- `missing_transit_batches` — no remaining batches found in the transit zone.

---

## Verified PowerShell Binary Dump & Restore Procedure (Windows 5.1+ Safe)

> **IMPORTANT:** Do **not** use `<` or `>` shell redirection for binary `.dump` files in PowerShell 5.1 — PowerShell corrupts binary streams (encoding/CRLF). Always write inside the container and copy with `docker cp`.

### A. Cutover from a Legacy Django DB (use isolated project/DB names to test first!)

```powershell
# 1. Freeze Django writes (if legacy stack is still running)
docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env stop mise-backend

# 2. Binary custom-format dump inside DB container, then copy out (NEVER commit .dump files!)
docker exec mise-core-mise-db-1 pg_dump -U mise -d mise_core -Fc -f /tmp/mise_pre_rust.dump
docker cp mise-core-mise-db-1:/tmp/mise_pre_rust.dump .\mise_pre_rust.dump
docker exec mise-core-mise-db-1 rm -f /tmp/mise_pre_rust.dump

# 3. Copy dump into target Rust DB container and restore into an EMPTY target database
docker cp .\mise_pre_rust.dump mise-rust-mise-rust-db-1:/tmp/mise_pre_rust.dump
docker exec mise-rust-mise-rust-db-1 pg_restore -U mise -d mise_rust --no-owner --no-privileges /tmp/mise_pre_rust.dump
docker exec mise-rust-mise-rust-db-1 rm -f /tmp/mise_pre_rust.dump

# 4. Transfer ownership -> apply 0002/0003/0004 -> verify ledger & transit!
docker compose -p mise-rust -f infra/compose.rust.yaml --env-file .env run --rm mise-rust-backend mise-admin adopt-django-schema
docker compose -p mise-rust -f infra/compose.rust.yaml --env-file .env run --rm mise-rust-backend mise-admin migrate
docker compose -p mise-rust -f infra/compose.rust.yaml --env-file .env run --rm mise-rust-backend mise-admin verify
docker compose -p mise-rust -f infra/compose.rust.yaml --env-file .env run --rm mise-rust-backend mise-admin transit-exceptions

# 5. Start Rust backend & frontend, verify /api/v1/health/ and /api/v1/ready/
docker compose -p mise-rust -f infra/compose.rust.yaml --env-file .env up -d
```

### B. Backup & Restore of an Evolved Rust Database (`0004+`)

```powershell
# Backup
docker exec <rust-db-container> pg_dump -U mise -d mise_rust -Fc -f /tmp/mise_rust_backup.dump
docker cp <rust-db-container>:/tmp/mise_rust_backup.dump .\mise_rust_backup.dump
docker exec <rust-db-container> rm -f /tmp/mise_rust_backup.dump

# Restore into a brand-new empty DB and verify
docker exec <target-db-container> psql -U mise -d postgres -c "CREATE DATABASE mise_rust_restored;"
docker cp .\mise_rust_backup.dump <target-db-container>:/tmp/mise_rust_backup.dump
docker exec <target-db-container> pg_restore -U mise -d mise_rust_restored --no-owner --no-privileges /tmp/mise_rust_backup.dump
docker exec <target-db-container> rm -f /tmp/mise_rust_backup.dump
# Then run mise-admin migrate (no-op check) -> mise-admin verify -> mise-admin transit-exceptions
```

---

## Verification Checklist After Cutover or Restore

1. Users can log in with existing Django `pbkdf2_sha256` passwords (`mise_core::password` verifies & preserves compatibility).
2. Organizations, companies, branches, warehouses, roles, and memberships match row counts pre- vs post-cutover.
3. `mise_stock_balances`, FIFO `mise_stock_batches`, active `mise_stock_reservations`, open `in_transit` transfers, open `mise_inventory_counts`, and `mise_audit_logs` counts and totals match.
4. Schema check confirms `_sqlx_migrations` versions `1, 2, 3, 4` (`success=true`), `pg_trgm` extension installed, `mise_stock_balances.movement_version`, `mise_inventory_counts.snapshot_id`, `mise_inventory_count_snapshots`, and `idx_batch_source_doc_active` present.
5. Note: pre-`0004` draft `mise_inventory_counts` rows (`snapshot_id IS NULL`) are intentionally rejected on `post` with `409 stale_inventory_count` (`reason: "legacy_draft_no_snapshot"`) so ambiguous drafts must be recounted against a trusted server snapshot.

---

## Rollback Policy & Schema Compatibility

| Target Version | Compatible Schema | Allowed? |
| --- | --- | --- |
| Rust `0.3.5` (this release) | `_sqlx_migrations` `1..4` (runs `migrate` cleanly from `1..3`) | ✅ |
| Rust `0.3.4` (`451ab28` / `6ca46a3`) | `_sqlx_migrations` `1..3` | ⚠️ Only before `0004` runs |
| Legacy Django (`797dc16` / `29f0b77`) | `0001` only (pre-`0002`) | ❌ **Never** attach to `0002+` |

### Safe Rollback Rules

- **Never** silently replace a live DB with an older dump after new business writes occurred — that loses receipts, sales, movements, and audit logs.
- **Stop writes first** (`docker compose ... stop mise-rust-backend`).
- **Preserve the current DB** with a binary `pg_dump -Fc` before touching anything.
- **Reconcile delta operations** (receipts, issues, transfers, adjustments, counts, POS sales/refunds, audit events) created since the backup timestamp.
- **Fix forward in Rust** whenever `_sqlx_migrations` is at `0002+`. Do not start Django against an evolved Rust schema.
- Odoo 19 Baseline (`compose.yaml`, `mise-baseline`) remains completely isolated and unaffected.

## Measured Verification (Sprint 03.5)

See [SPRINT_03_5_RESULTS.md](SPRINT_03_5_RESULTS.md) for the executed three-path verification outputs, backup/restore wall time, and row-count reconciliation.
