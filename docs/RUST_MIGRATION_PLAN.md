# Mise Sprint 03.2 — Rust Backend Migration Plan & ADRs

**Status:** In progress (`feat/rust-backend-migration`, baseline `main = 29f0b77`)  
**Goal:** Build an independent Rust backend (`backend-rust/`) compatible with the existing Angular 22 `/api/v1/` contract and PostgreSQL 16 schema, preserving Django (`backend/`) for parity verification and rollback.

## 1. Architecture & Technology Choices

- **Architecture:** Modular monolith inside a single Cargo workspace (`backend-rust/`), zero microservices.
- **Binaries:**
  1. `mise-server` — Axum + Tokio HTTP server serving `/api/v1/`, `/api/schema/`, `/api/docs/` (OpenAPI via `utoipa`).
  2. `mise-admin` — Clap CLI replacing Django management commands (`seed-demo`, `seed-catalog`, `verify`, `rebuild-stock`, `migrate`, `bench-seed`).
- **Workspace crates (`backend-rust/crates/`):**
  - `mise-core` — shared config, DB pool, error types, Decimal/rounding helpers (`rust_decimal`), JWT & Django PBKDF2-SHA256 password verification, audit redaction, RBAC & tenant access guards.
  - `mise-modules` — domain modules (`accounts`, `tenancy`, `rbac`, `profiles`, `audit`, `catalog`, `inventory`, `purchasing`) with SQLx queries and FIFO transaction engine.
  - `mise-server` — Axum router, middleware, request tracing (`tracing`), graceful shutdown, OpenAPI schema.
  - `mise-admin` — operational CLI using shared `mise-core` + `mise-modules` logic (zero Python in runtime).

## 2. Architecture Decision Records (ADRs)

### ADR-01: Single Schema Owner & Migration Transition (Django → SQLx)
- **Rule:** At any point in time, **exactly one** system owns schema migrations for a given database.
- **Django DB (`mise_core` on port `8000`):** remains owned by Django migrations (`0001_initial` in each app).
- **Rust DB (`mise_rust` on port `8100` in `infra/compose.rust.yaml`):** uses SQLx migrations (`backend-rust/migrations/0001_baseline_schema.sql` mirroring the exact Django PostgreSQL schema: UUID PKs, `numeric(18,4)`, partial unique indexes, `CHECK` constraints, FIFO index).
- **Upgrading an existing Django-populated DB copy:** SQLx baseline migration must NOT be blindly re-executed on a populated DB. `mise-admin adopt-django-schema` (or documented `_sqlx_migrations` checksum adoption) verifies required tables/constraints exist before registering baseline version `1`.

### ADR-02: Missing `StockBalance` Row Semantics for `low_stock=true`
- **Problem:** A newly created catalog product with `min_stock_qty = 5` and zero `StockBalance` row in a branch could flood the low-stock alert list for every unstocked item across the company.
- **Decision:** Only existing `StockBalance` rows in `location_type = 'main'` for the requested `branch_id` participate in `low_stock=true` and `DashboardSummary.low_stock_items`. Equality (`on_hand == effective_min`) does NOT trigger low stock; explicit `min_stock_qty = 0` disables the alert; `variant.min_stock_qty` overrides `product.min_stock_qty` when non-null.

### ADR-03: Branch-Scoped Sellable Stock vs Asset Valuation
- **Decision:** Catalog list and detail endpoints accept `branch_id`. When provided, stock fields report strictly `location_type = 'main'` sums (`stock_on_hand`, `stock_reserved`, `stock_available = on_hand - reserved`, `stock_scope = "branch_main"`). Quarantine, damaged, and in-transit zones are excluded from sellable stock. When `branch_id` is omitted, stock fields return `null` with `stock_scope = "unspecified"` (never silently summing inaccessible branches). Total `inventory_value` on the dashboard remains unchanged (total valuation across all zones of the branch).

### ADR-04: Password & Session Transition Strategy
- **Passwords:** Rust verifies existing Django `pbkdf2_sha256$<iterations>$<salt>$<hash>` hashes directly (using `pbkdf2`, `sha2`, `hmac`, `subtle` constant-time compare, `base64`) and hashes new passwords in the exact compatible format so rollback to Django works without breaking user logins!
- **JWT Sessions:** Rust issues HS256 JWT access/refresh tokens (`user_id`, `token_type`, `jti`, `exp`) signed with `MISE_SECRET_KEY`, storing refresh JTIs in PostgreSQL (`token_blacklist_*` tables compatible with SimpleJWT rotation & logout blacklist!). On cutover between Django and Rust, existing sessions may require a clean re-login if signing claims differ; invalid/expired/revoked tokens are strictly rejected (`401`).

### ADR-05: Strict Idempotency Contract
- Reusing an `idempotency_key` with **identical** core operation parameters returns the prior result cleanly. Reusing it with **different** `qty`, `variant`, `location`, `unit_cost`, `movement_type`, or document returns `409 Conflict` with zero side effects. RBAC & tenant access checks execute **before** looking up any stored idempotent response.

## 3. Isolated Environments (Zero Shared DB Writes)

| Stack | Compose Project | Compose File | API Port | Web Port | DB Volume |
| --- | --- | --- | ---: | ---: | --- |
| Odoo 19 Baseline (historical) | `mise-baseline` | `compose.yaml` | `8069` | `8069` | `mise-baseline_pgdata` |
| Django Reference | `mise-core` | `infra/compose.mise.yaml` | `8000` | `4200` | `mise_core_pgdata` |
| Rust Migration | `mise-rust` | `infra/compose.rust.yaml` | `8100` | `4300` | `mise_rust_pgdata` |
