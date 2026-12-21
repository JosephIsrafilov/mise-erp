# Mise

**Mise** is an independent, multi-tenant, modular ERP and POS platform built for retail, hospitality, service, and hybrid businesses. Starting in **Sprint 02**, the platform core runs completely independently on **Django 5.2 LTS + DRF + Angular 22 + PostgreSQL 16** with zero runtime dependency on Odoo.

> **Status:** Local development & demonstration only — **not yet ready for live sales, real payments, or production deployment.**

## Current Development Status

| Sprint | Scope | Status |
| --- | --- | --- |
| **01 · Odoo Baseline** | Reproducible Odoo 19 Community reference demo, control shift (`+48 AZN`), access gap audit | **Completed** (`7642f37`) |
| **02 · Independent Core** | Multi-tenant core, 8 RBAC roles, 4 business modes, 11 templates, Angular 22 UI (AZ/RU/EN), zero Odoo imports | **Completed** (`5f7b2ac`) |
| **03 · Catalog & Inventory Core** | Universal catalog, dynamic attributes, immutable FIFO inventory ledger, purchasing, real dashboard data | **Completed** (`59a39e9`) |
| **03.1 · GitHub & Design Review** | Private GitHub repository, CI workflow, English README, full multi-viewport UI audit package | **Completed** (`29f0b77`) |
| **03.2 · Rust Backend Migration** | Independent Rust/Axum/SQLx backend (`backend-rust/`) + `mise-admin` CLI, Django parity & rollback | **In progress** (`feat/rust-backend-migration`) |
| **03.3 · UI/UX Redesign** | Responsive mobile nav, table polish, SKU selectors, modals (separate design task) | Planned |
| **04 · Retail/Services POS** | Register UI, shifts, receipts, exact-cost returns via `StockMovementBatchAllocation`, `+48 AZN` test | Planned |
| **05 · Restaurant & Hybrid** | Floor plan, tables, modifiers, recipes/BOM, kitchen queue (KDS) | Planned |
| **06 · Owner Analytics & Cloud Demo** | Live sales/margin reporting, supplier payables, user/role management UI, GCP demo & backups | Planned |
| **07 · Azerbaijan Pilot** | e-kassa fiscalization, bank acquiring, `ə/ğ/ı/ş` receipt printing, accountant exports | Planned |

## Architecture

Mise follows a **Modular Monolith** architecture inside a single PostgreSQL 16 database with strict tenant isolation (`Organization → Company → Branch → Warehouse`).

```text
Browser ──► Angular 22 + Nginx (127.0.0.1:4200)
                │ /api/* proxy
                ▼
            Django 5.2 LTS + DRF + Gunicorn (127.0.0.1:8000)
                │
                ▼
            PostgreSQL 16 (mise_core, internal Docker network only)
```

- **Backend docs:** [ARCHITECTURE.md](docs/ARCHITECTURE.md), [CATALOG_ARCHITECTURE.md](docs/CATALOG_ARCHITECTURE.md), [INVENTORY_ARCHITECTURE.md](docs/INVENTORY_ARCHITECTURE.md), [FIFO_COSTING.md](docs/FIFO_COSTING.md)
- **API OpenAPI schema:** `http://127.0.0.1:8000/api/schema/` · Swagger UI: `/api/docs/` · ReDoc: `/api/redoc/`

## Technology Stack

| Layer | Technology |
| --- | --- |
| Backend | Python 3.12, Django 5.2 LTS, Django REST Framework, SimpleJWT (rotation + blacklist), `drf-spectacular`, `django-cors-headers`, `django-filter`, Gunicorn, WhiteNoise |
| Frontend | Angular 22 (standalone, zoneless, signals), TypeScript 6.0, `@ngx-translate/core` v18 (`AZ/RU/EN`), `@lucide/angular` |
| Database | PostgreSQL 16 (`numeric(18,4)` / Python `Decimal` only — zero `float` for money or quantities) |
| Runtime | Docker Compose v2+, Nginx 1.27 Alpine, Node 24 Alpine (frontend build) |
| Testing & CI | `pytest`, `pytest-django`, Playwright + Chromium, GitHub Actions, Gitleaks, `pip-audit`, `npm audit` |

## Supported Business Profiles

Four operating modes (`retail`, `restaurant`, `services`, `hybrid`) and 11 extensible industry templates:

- **Retail:** `general_store`, `grocery`, `clothing`, `electronics`, `cosmetics`, `auto_parts`
- **Hospitality:** `cafe`, `restaurant`
- **Services & Hybrid:** `tire_shop`, `beauty_salon`, `repair_service`

New categories and typed product attributes are added purely through configuration without changing core code.

## Implemented Modules vs Planned

### Implemented (`apps.*`)
- `apps.common` — UUID base model, pagination, healthcheck (`/api/v1/health/`)
- `apps.accounts` — custom email-login user, `preferred_language` (`az`/`ru`/`en`), JWT auth + logout blacklist
- `apps.tenancy` — `Organization`, `Company`, `Branch`, `Warehouse`, central server-side isolation helpers (`assert_*_access`)
- `apps.rbac` — 28 permissions, 8 system roles (`owner`, `administrator`, `manager`, `cashier`, `accountant`, `warehouse_manager`, `waiter`, `kitchen_staff`), `Membership`, real dashboard summary
- `apps.profiles` — `BusinessProfile`, `CategoryConfig`, 4 modes & 11 templates registry
- `apps.audit` — append-only `AuditLog` with automatic secret redaction
- `apps.catalog` — products (6 types: `goods`, `service`, `ingredient`, `dish`, `semi_finished`, `bundle`), variants, typed dynamic attributes, barcodes, brands, hierarchical categories, UoM & conversions, price lists, images, bulk updates, search, filters, server pagination
- `apps.inventory` — typed warehouse locations (`main`, `quarantine`, `damaged`, `in_transit`), FIFO batches, immutable `StockMovement` + `StockMovementBatchAllocation` ledger, materialized `StockBalance` with `rebuild_stock_balances()`, atomic `FOR UPDATE` reservations, direct/in-transit transfers, adjustments, inventory counts
- `apps.purchasing` — suppliers, contacts, purchase orders, partial & full goods receipts with over-receipt/double-post guards, historical purchase price ledger

### Not Yet Implemented (Planned)
- POS register screen, sales orders, shifts, receipt printing, refunds (Sprint 04)
- Restaurant floor plan, table management, recipes/BOM, kitchen display queue (Sprint 05)
- Sales revenue/margin/profit calculations (currently returned honestly as `null` / `sales_data_available: false`), supplier payables accounting, user/role CRUD UI, Google Cloud deployment (Sprint 06)
- Azerbaijan e-kassa operator API, bank terminal integration, fiscal receipts (Sprint 07)

## Screenshots

Selected screens from Sprint 03 ([full gallery in `docs/screenshots/sprint03/`](docs/screenshots/sprint03/)):

| Owner Dashboard (live PostgreSQL data) | Product Catalog |
| --- | --- |
| ![Owner Dashboard](docs/screenshots/sprint03/01_dashboard_owner.png) | ![Product Catalog](docs/screenshots/sprint03/02_catalog_products.png) |

| Stock Balances & Low Stock | Cashier Dashboard (cost/finance redacted) |
| --- | --- |
| ![Stock Balances](docs/screenshots/sprint03/05_inventory_balances.png) | ![Cashier Dashboard](docs/screenshots/sprint03/11_dashboard_cashier.png) |

## Local Installation

### Prerequisites
- Docker Desktop / Docker Engine with Compose v2+
- Python 3.10+ (for E2E and verification scripts)
- Free local ports: `127.0.0.1:4200` (UI), `127.0.0.1:8000` (API), optional `127.0.0.1:8069` (Odoo baseline)

### Quick Start (Independent Mise Core — no Odoo)

```bash
# 1. Copy environment template and fill in strong local passwords
cp .env.example .env            # PowerShell: Copy-Item .env.example .env

# 2. Build and start Mise Core (always use -p mise-core)
docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env up -d --build
```

When `MISE_AUTO_SEED=true`, startup automatically runs Django migrations plus idempotent `seed_mise_demo` and `seed_mise_catalog` (57 products, 64 variants, 8 suppliers, 6 warehouses, 46 FIFO batches, low-stock items).

- Web UI: `http://127.0.0.1:4200`
- API Health: `http://127.0.0.1:8000/api/v1/health/`
- Swagger Docs: `http://127.0.0.1:8000/api/docs/`

Demo accounts (passwords are read from your local `.env`):
- `owner@mise.az` — Owner (`Mise Holding`: 3 companies, 4 branches)
- `manager@mise.az` — Manager (`Mise Retail Group` only, no `admin.settings`)
- `cashier@mise.az` — Cashier (`RET-MAIN` only; no purchase costs, stock value, or purchasing access)
- `accountant@mise.az` — Accountant (`Mise Holding`: finance & audit)
- `other@caspian.az` — Owner of separate tenant `Caspian Motors`

## Environment Variables

See [.env.example](.env.example). Required keys for `mise-core`:

- `MISE_SECRET_KEY`, `MISE_DB_NAME`, `MISE_DB_USER`, `MISE_DB_PASSWORD`, `MISE_AUTO_SEED`
- `MISE_DEMO_OWNER_PASSWORD`, `MISE_DEMO_MANAGER_PASSWORD`, `MISE_DEMO_CASHIER_PASSWORD`, `MISE_DEMO_ACCOUNTANT_PASSWORD`, `MISE_DEMO_OTHER_ORG_PASSWORD`
- `MISE_ODOO_ADAPTER_ENABLED=false` (default; read-only optional adapter)

Never commit `.env`, credentials, dumps, or private keys.

## Docker Commands

```bash
# Start / rebuild
docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env up -d --build

# Restart preserving PostgreSQL volume (mise_core_pgdata)
docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env down
docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env up -d

# Logs
docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env logs -f mise-backend

# Full disposable reset (DESTROYS local mise_core_pgdata volume)
docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env down -v
```

## Testing

```bash
# Backend unit, FIFO, concurrency, RBAC, isolation & zero-Odoo-import tests (PostgreSQL 16)
docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env exec -T mise-backend pytest -v

# Re-run idempotent seeds
docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env exec -T mise-backend python manage.py seed_mise_demo
docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env exec -T mise-backend python manage.py seed_mise_catalog

# Browser E2E tests (Playwright + headless Chrome/Chromium)
python scripts/test_sprint03_e2e.py --base-url http://127.0.0.1:4200
python scripts/test_browser_e2e.py --base-url http://127.0.0.1:4200
```

Verified in Sprint 03: `18 passed` on PostgreSQL 16 (including 2-thread `Barrier` concurrent reservation of the last unit and FIFO `10@100 + 10@120 − 15 = 1600 / 600 AZN`), `SPRINT03_E2E_OK`, and `PLAYWRIGHT_E2E_OK`.

## Project Structure

```text
mise-erp/
├── backend/              # Django 5.2 LTS + DRF modular monolith, migrations, seeds, pytest
├── frontend/             # Angular 22 + TypeScript 6.0 SPA (AZ / RU / EN)
├── infra/                # Independent Docker Compose stack (compose.mise.yaml)
├── integrations/         # Optional disabled-by-default read-only Odoo adapter
├── docs/                 # Architecture, FIFO, sprint reports, screenshots, design review
├── scripts/              # Browser E2E tests & preserved Sprint 01 Odoo scripts
├── .github/workflows/    # GitHub Actions CI (backend, frontend, security, E2E)
└── compose.yaml          # Preserved Sprint 01 Odoo 19 Community baseline
```

## Security Considerations

- All tenant isolation and RBAC checks are enforced server-side in Django/DRF.
- Purchase prices, unit costs, FIFO batch costs, stock valuation, and financial fields are **completely omitted** from serialized JSON responses when the caller lacks `finance.view_cost`.
- Posted stock movements are immutable (`409 Conflict` on `PATCH`/`DELETE`, `ValidationError` on model `save()`/`delete()`).
- PostgreSQL is never published to the host network by default.
- Full Git history is scanned with Gitleaks in CI; dependencies are checked via `pip-audit` and `npm audit`.

## Odoo Independence

Mise's business core (`backend/` and `frontend/`) has **zero imports or runtime dependency on Odoo** — enforced by an AST test (`backend/tests/test_architecture_independence.py`). The Sprint 01 Odoo 19 Community stack (`compose.yaml`, `config/`, `scripts/bootstrap.py`, `scripts/verify_baseline.py`) is preserved untouched strictly as a reference demo and scenario baseline (`docs/ODOO_EXIT_STRATEGY.md`). An optional adapter in `integrations/odoo_adapter/` is disabled by default and strictly read-only (no dual-write).

## Documentation & Roadmap

Document priority: follow [AGENTS.md](AGENTS.md) first. Historical Sprint 01/initial docs ([PLAN_RU.md](docs/PLAN_RU.md), [SPRINT_01.md](docs/SPRINT_01.md), [BASELINE_RESULTS.md](docs/BASELINE_RESULTS.md)) are preserved for reference only.

- [docs/ROADMAP.md](docs/ROADMAP.md)
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- [docs/ODOO_EXIT_STRATEGY.md](docs/ODOO_EXIT_STRATEGY.md)
- [docs/CATALOG_ARCHITECTURE.md](docs/CATALOG_ARCHITECTURE.md)
- [docs/INVENTORY_ARCHITECTURE.md](docs/INVENTORY_ARCHITECTURE.md)
- [docs/FIFO_COSTING.md](docs/FIFO_COSTING.md)
- [docs/SPRINT_02_RESULTS.md](docs/SPRINT_02_RESULTS.md)
- [docs/SPRINT_03_RESULTS.md](docs/SPRINT_03_RESULTS.md)
- [docs/BASELINE_RESULTS.md](docs/BASELINE_RESULTS.md)
