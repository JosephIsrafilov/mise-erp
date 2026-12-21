# Mise

**Mise** is an independent, multi-tenant, modular ERP and POS platform built for retail, hospitality, service, and hybrid businesses. As of **Sprint 03.5**, the sole backend runtime is **Rust (Axum + Tokio + SQLx + PostgreSQL 16)** paired with **Angular 22 + TypeScript 6.0**, with zero runtime dependency on Odoo or Django.

> **Status:** Local development & demonstration only — **not yet ready for live sales, real payments, or production deployment.**  
> Legacy Django code was retired from the active tree in Sprint 03.5 and remains accessible in Git history (last dual-stack commit: `797dc16` / PR #1 `6ca46a3`).

## Current Development Status

| Sprint | Scope | Status |
| --- | --- | --- |
| **01 · Odoo Baseline** | Reproducible Odoo 19 Community reference demo, control shift (`+48 AZN`), access gap audit | **Completed** (`7642f37`) |
| **02 · Independent Core** | Multi-tenant core, 8 RBAC roles, 4 business modes, 11 templates, Angular 22 UI (AZ/RU/EN) | **Completed** (`5f7b2ac`) |
| **03 · Catalog & Inventory Core** | Universal catalog, dynamic attributes, immutable FIFO inventory ledger, purchasing | **Completed** (`59a39e9`) |
| **03.1 · GitHub & Design Review** | Private GitHub repo, CI workflow, multi-viewport UI audit package | **Completed** (`29f0b77`) |
| **03.2–03.4 · Rust Migration & Design** | Rust/Axum/SQLx backend (`backend-rust/`), `mise-admin` CLI, design system, transit/audit/search/rounding fixes | **Open PRs** (`#1`, `#2`) |
| **03.5 · Rust-Only Cutover** | `adopt → migrate → verify`, snapshot-based inventory counts (`0004`), Django retired, standalone Rust/API CI | **In review** (`fix/rust-only-cutover`) |
| **04 · Retail/Services POS & Control Shift** | Register UI, shifts, split payments, FIFO exact-cost returns, owner dashboard, `+48 AZN` shift | Next branch (`feat/pos-control-shift`) |
| **05 · Restaurant & Hybrid** | Floor plan, tables, modifiers, recipes/BOM, kitchen display queue (KDS) | Planned |

## Architecture

Mise is a **Modular Monolith** backed by a single PostgreSQL 16 database (`Organization → Company → Branch → Warehouse`).

```text
Browser ──► Angular 22 + Nginx (127.0.0.1:4300)
                │ /api/* proxy
                ▼
            Rust Axum + Tokio + SQLx (mise-server, 127.0.0.1:8100)
                │
                ▼
            PostgreSQL 16 (mise_rust, internal Docker network only)
```

- **Backend docs:** [ARCHITECTURE.md](docs/ARCHITECTURE.md), [CATALOG_ARCHITECTURE.md](docs/CATALOG_ARCHITECTURE.md), [INVENTORY_ARCHITECTURE.md](docs/INVENTORY_ARCHITECTURE.md), [FIFO_COSTING.md](docs/FIFO_COSTING.md), [RUST_CUTOVER_AND_ROLLBACK.md](docs/RUST_CUTOVER_AND_ROLLBACK.md)
- **OpenAPI schema:** `http://127.0.0.1:8100/api/schema/` · Swagger UI: `/api/docs/`
- **Readiness / Health:** `/api/v1/health/` · `/api/v1/ready/`

## Technology Stack

| Layer | Technology |
| --- | --- |
| Backend | Rust (Axum, Tokio, SQLx, `rust_decimal`, `argon2`/Django-compatible `pbkdf2_sha256` verifier, `clap` `mise-admin` CLI) |
| Frontend | Angular 22 (standalone, zoneless, signals), TypeScript 6.0, `@ngx-translate/core` v18 (`AZ/RU/EN`), `@lucide/angular`, Nginx 1.27 Alpine |
| Database | PostgreSQL 16 (`numeric(18,4)`, `pg_trgm`, SQLx migrations `0001..0004`, zero `float` for money/qty) |
| Testing & CI | `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test --workspace` (PG16), standalone API contract script, `npm test`, Playwright Chromium, Gitleaks, `cargo audit`, `npm audit` |

## Supported Business Profiles

Four modes (`retail`, `restaurant`, `services`, `hybrid`) and 11 extensible industry templates:
- **Retail:** `general_store`, `grocery`, `clothing`, `electronics`, `cosmetics`, `auto_parts`
- **Hospitality:** `cafe`, `restaurant`
- **Services & Hybrid:** `tire_shop`, `beauty_salon`, `repair_service`

## Clean-Clone Quick Start (Rust-Only, No Django, No Odoo)

Normal server startup does **not** automatically seed demo data into a database.

```powershell
# 1. Create local .env from template and fill in strong passwords
Copy-Item .env.example .env

# 2. Start PostgreSQL 16 and build images (always use a dedicated project name)
docker compose -p mise-rust -f infra/compose.rust.yaml --env-file .env up -d mise-rust-db
docker compose -p mise-rust -f infra/compose.rust.yaml --env-file .env build

# 3. Apply SQLx migrations (0001..0004)
docker compose -p mise-rust -f infra/compose.rust.yaml --env-file .env run --rm mise-rust-backend mise-admin migrate

# 4. OPTIONAL — ONLY for demo/dev databases (idempotent, safe to re-run)
docker compose -p mise-rust -f infra/compose.rust.yaml --env-file .env run --rm mise-rust-backend mise-admin seed-demo
docker compose -p mise-rust -f infra/compose.rust.yaml --env-file .env run --rm mise-rust-backend mise-admin seed-catalog

# 5. Verify ledger invariants and start backend + frontend
docker compose -p mise-rust -f infra/compose.rust.yaml --env-file .env run --rm mise-rust-backend mise-admin verify
docker compose -p mise-rust -f infra/compose.rust.yaml --env-file .env run --rm mise-rust-backend mise-admin transit-exceptions
docker compose -p mise-rust -f infra/compose.rust.yaml --env-file .env up -d mise-rust-backend mise-rust-frontend
```

- Web UI: `http://127.0.0.1:4300`
- API Health / Ready: `http://127.0.0.1:8100/api/v1/health/` · `http://127.0.0.1:8100/api/v1/ready/`
- API Docs: `http://127.0.0.1:8100/api/docs/`

Synthetic demo accounts (passwords read from local `.env`):
- `owner@mise.az` (`MISE_DEMO_OWNER_PASSWORD`)
- `manager@mise.az` (`MISE_DEMO_MANAGER_PASSWORD`)
- `cashier@mise.az` (`MISE_DEMO_CASHIER_PASSWORD`)
- `accountant@mise.az` (`MISE_DEMO_ACCOUNTANT_PASSWORD`)
- `other@caspian.az` (`MISE_DEMO_OTHER_ORG_PASSWORD`)

> Upgrading an older Django DB (`0001`) instead of a clean install? Follow [docs/RUST_CUTOVER_AND_ROLLBACK.md](docs/RUST_CUTOVER_AND_ROLLBACK.md): `pg_dump -Fc` → restore → `adopt-django-schema` → **`migrate`** → `verify` → `transit-exceptions`. Never run `adopt-django-schema` on an empty DB.

## Testing

```powershell
# Standalone Rust API contract, RBAC, FIFO 1600/600, idempotency, snapshot count, 10x race & zero-Odoo check
python scripts/test_api_contract_rust.py --base-url http://127.0.0.1:8100

# Browser E2E (Playwright Chromium)
python scripts/test_browser_e2e.py --base-url http://127.0.0.1:4300
python scripts/test_sprint03_e2e.py --base-url http://127.0.0.1:4300
python scripts/test_sprint03_4_e2e.py --base-url http://127.0.0.1:4300 --api-url http://127.0.0.1:8100

# Frontend logic unit tests (node --test) & type check
npm --prefix frontend test
npm --prefix frontend exec -- tsc --noEmit -p frontend/tsconfig.app.json
```

Rust unit + PostgreSQL 16 integration tests (`cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`) run automatically in CI and in Docker against a disposable PostgreSQL 16 database.

## Project Structure

```text
mise-erp/
├── backend-rust/         # Rust Cargo workspace (mise-core, mise-modules, mise-server, mise-admin, SQLx migrations)
├── frontend/             # Angular 22 + TypeScript 6.0 SPA (AZ / RU / EN) + Nginx config
├── infra/                # Rust-only Docker Compose stack (compose.rust.yaml)
├── integrations/         # Optional disabled-by-default read-only Odoo adapter
├── docs/                 # Architecture, FIFO, cutover/rollback, sprint reports, screenshots
├── scripts/              # Standalone API contract tests, Playwright E2E, preserved Sprint 01 Odoo scripts
│   └── archive/          # Retired dual-stack comparison scripts (last dual-stack SHA: 797dc16)
├── .github/workflows/    # GitHub Actions CI (Rust, image cache, frontend, security, E2E)
└── compose.yaml          # Preserved Sprint 01 Odoo 19 Community baseline (isolated)
```

## Security & Odoo Independence

- Tenant isolation, RBAC, and cost redaction are enforced strictly on the server (purchase prices, unit costs, batch values, margins, profits omitted without `finance.view_cost`).
- Posted stock movements are immutable (`409 Conflict` on `PATCH`/`DELETE`). Inventory counts bind strictly to a server snapshot (`snapshot_id`) captured before physical counting.
- Audit writes occur inside the same PostgreSQL transaction (`record_audit_event_tx`) — an audit write failure rolls back the stock operation.
- Zero Odoo imports or runtime dependency in `backend-rust/` or `frontend/src/` (enforced in CI by `test_api_contract_rust.py`).
- Full Git history scanned with Gitleaks; Rust (`cargo audit`) and frontend (`npm audit --audit-level=high`) dependencies audited in CI.
