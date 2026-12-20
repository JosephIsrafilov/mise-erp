# Mise — Rust Cutover & Rollback Plan

> Status: Prepared during Sprint 03.2 (`feat/rust-backend-migration`).  
> Do **not** cut over production traffic until parity tests, DB adoption verification, Playwright E2E, and PR review are complete.

## Core Rule: Single Schema Owner at Any Time

Django (`backend/`) and Rust (`backend-rust/`) must **never** simultaneously apply DDL migrations or write concurrent business operations against the same PostgreSQL database.

At every moment, exactly **one** backend owns a database instance:

- **Before cutover:** Django owns `mise_core` (`mise_core_pgdata`); Rust owns isolated `mise_rust` (`mise_rust_pgdata`).
- **During cutover:** Django stops accepting writes, a final backup is taken, Rust adopts the schema via `mise-admin adopt-django-schema`, and Rust becomes the sole owner.
- **After cutover:** Django remains available as a cold rollback target on its frozen backup or separate copy.

---

## Pre-Cutover Checklist

1. All parity tests pass (`python scripts/test_parity_django_rust.py`) against identical seeded DB copies.
2. Copy-of-existing-Django-DB adoption verified cleanly on a disposable DB:
   - `pg_dump` -> `pg_restore`/`psql` into disposable DB
   - `mise-admin adopt-django-schema`
   - `mise-admin verify` (0 negative stock, 0 FIFO drift, 0 balance drift)
   - Login succeeds with existing Django `pbkdf2_sha256` user hashes.
3. Sprint 02 & Sprint 03 Playwright E2E pass sequentially against both Django (`:4200`) and Rust (`:4300`).
4. `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `cargo build --release` succeed in CI.
5. `docs/PERFORMANCE_COMPARISON.md` reviewed for any latency/memory regressions.

---

## Cutover Procedure (Zero-Data-Loss Sequence)

1. **Freeze writes** on Django (`mise-backend` stopped or placed behind maintenance response):
   ```powershell
   docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env stop mise-backend
   ```
2. **Create verified backup** (keep outside Git — never commit dumps!):
   ```powershell
   docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env exec -T mise-db `
     pg_dump -U mise -d mise_core --format=custom > backup_pre_rust_cutover.dump
   ```
3. **Restore backup into target Rust PostgreSQL database** (or adopt in-place only if approved and verified):
   ```powershell
   docker compose -p mise-rust -f infra/compose.rust.yaml --env-file .env exec -T mise-rust-db `
     pg_restore -U mise -d mise_rust --clean --if-exists < backup_pre_rust_cutover.dump
   ```
4. **Transfer schema ownership to SQLx** (records baseline migration version `1` without re-running DDL):
   ```powershell
   docker compose -p mise-rust -f infra/compose.rust.yaml --env-file .env run --rm mise-rust-backend `
     mise-admin adopt-django-schema
   ```
5. **Run integrity checks**:
   ```powershell
   docker compose -p mise-rust -f infra/compose.rust.yaml --env-file .env run --rm mise-rust-backend `
     mise-admin verify
   ```
6. **Start Rust backend & frontend** and verify `/api/v1/health/` and `/api/v1/ready/`:
   ```powershell
   docker compose -p mise-rust -f infra/compose.rust.yaml --env-file .env up -d
   ```
7. **Smoke-test critical flows**: login with existing password, tenant/branch switch, catalog B1/B2 stock scope, dashboard summary, read-only inventory balance check.
8. **Switch reverse proxy / DNS** (in future deployed environments) from Django upstream to Rust upstream. Keep `mise-backend` stopped and `backup_pre_rust_cutover.dump` retained.

---

## Rollback Procedure

### Case A — Immediate Rollback (No New Business Writes on Rust)

1. Stop `mise-rust-backend`.
2. Restart Django `mise-backend` pointing at the untouched `mise_core` database (and switch proxy back to `:8000` / `:4200`).
3. Verify `/api/v1/health/` and confirm counts/balances match `backup_pre_rust_cutover.dump`.

### Case B — Rollback AFTER New Business Writes Occurred on Rust

> **WARNING:** Do **not** blindly switch Django back to the pre-cutover snapshot — that would silently lose orders, receipts, movements, reservations, and audit events recorded on Rust after cutover.

Choose one of:

1. **Compatible in-place return (only if zero new SQLx DDL migrations ran beyond `0001_baseline_schema.sql`):**
   - Stop `mise-rust-backend`.
   - Take a fresh `pg_dump` of `mise_rust`.
   - Restore into a verified staging DB first and run Django `python manage.py check` + `python manage.py migrate --check` + `pytest`.
   - Verify password hashes (`mise_core::password` emits Django-compatible `pbkdf2_sha256` format) and stock ledger parity.
   - Only after verification, start Django against that database and keep Rust stopped.
2. **If new SQLx DDL migrations already ran:**
   - Do **not** attach Django to the evolved schema without a dedicated reverse migration plan.
   - Fix forward in Rust, or export/reconcile post-cutover delta documents explicitly before reverting.

---

## What Remains Untouched

- Odoo 19 Baseline (`infra/compose.baseline.yaml`, `mise-baseline`) is completely isolated and unaffected by cutover or rollback.
- Django codebase (`backend/`) remains in the repository for comparison and emergency rollback until a future release formally retires it.
