# Mise

**Mise** is an independent, multi-tenant, modular ERP and POS platform built for retail, hospitality, service, and hybrid businesses. The sole backend runtime is **Rust (Axum + Tokio + SQLx + PostgreSQL 16)** paired with **Angular 22 + TypeScript 6.0**, with zero Odoo or Django code in the active repository.

> **Status:** Local development & demonstration only — real payment acquiring, fiscal e-kassa, ESC/POS thermal printing, offline Service Worker queueing, and live LLM API calls are not yet connected (Tier-2 AI runs in explicit `mock` stub mode).

## Current Status (Consolidated on `main`)

| Sprint | Scope | Status |
| --- | --- | --- |
| **01–03.1** | Baseline reference, multi-tenant core, universal catalog, FIFO ledger, purchasing, CI | Completed (legacy Odoo/Django removed from active tree; preserved in Git history) |
| **03.2–03.5** | Pure Rust backend (`backend/`), design system, snapshot inventory counts (`0004`), Django retired | Completed |
| **04** | POS register, shifts, simulated split payments, exact-cost FIFO refunds, live owner dashboard (`+48 AZN`) | Completed |
| **05** | Flagship Döner mobile-first PWA `/terminal` (PIN switch, modifiers, split check), dark price-free `/kds` (SSE), FIFO skewer yield/shrinkage (`0006`), Tier-1 Intelligence (upsell, anti-fraud radar, BCG menu matrix, procurement forecast), Tier-2 AI stub gateway (`MISE_AI_PROVIDER=mock`) | Completed |

## Architecture

Mise is a **Modular Monolith** backed by a single PostgreSQL 16 database (`Organization → Company → Branch → Warehouse`).

```text
Browser / Waiter Phone / Kitchen Display
    └──► Angular 22 + Nginx (127.0.0.1:4300)
              │ /api/* & SSE (/api/v1/terminal/events/)
              ▼
          Rust Axum + Tokio + SQLx (backend/, 127.0.0.1:8100)
              │
              ▼
          PostgreSQL 16 (mise_rust, internal Docker network only)
```

- **OpenAPI schema:** `http://127.0.0.1:8100/api/schema/` · Swagger UI: `/api/docs/`
- **Health / Readiness:** `/api/v1/health/` · `/api/v1/ready/`
- **Terminal / KDS routes:** `/terminal` (mobile PWA & counter POS), `/kds` (price-free kitchen display), `/restaurant/skewers`, `/intelligence`

## Technology Stack

| Layer | Technology |
| --- | --- |
| Backend | Rust (Axum, Tokio, SQLx, `rust_decimal`, PBKDF2-SHA256 password/PIN hashing, `clap` `mise-admin` CLI) |
| Frontend | Angular 22 (standalone, zoneless, signals), TypeScript 6.0, `@ngx-translate/core` v18 (`AZ/RU/EN`), Nginx 1.27 Alpine |
| Database | PostgreSQL 16 (`numeric(18,4)`, `pg_trgm`, SQLx migrations `0001..0006`, zero `float` for money/qty) |
| Verification & CI | `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test --workspace` (PG16), standalone API contract script, `npm test`, Playwright Chromium E2E, Gitleaks, `cargo audit`, `npm audit` |

## Supported Business Profiles

Four modes (`retail`, `restaurant`, `services`, `hybrid`) and 12 industry templates:
- **Retail:** `general_store`, `grocery`, `clothing`, `electronics`, `cosmetics`, `auto_parts`
- **Hospitality:** `cafe`, `restaurant`, `doner_fast_casual`
- **Services & Hybrid:** `tire_shop`, `beauty_salon`, `repair_service`

## Quick Start (Pure Rust + Angular, Root `compose.yaml`)

Normal server startup does **not** automatically seed demo data into a database.

```powershell
# 1. Create local .env from template and fill in strong passwords
Copy-Item .env.example .env

# 2. Start PostgreSQL 16 and build images
docker compose up -d --build mise-rust-db
docker compose build

# 3. Apply SQLx migrations (0001..0006)
docker compose run --rm mise-rust-backend mise-admin migrate

# 4. OPTIONAL — ONLY for demo/dev databases (idempotent, safe to re-run)
docker compose run --rm mise-rust-backend mise-admin seed-demo
docker compose run --rm mise-rust-backend mise-admin seed-catalog
docker compose run --rm mise-rust-backend mise-admin seed-pos
docker compose run --rm mise-rust-backend mise-admin seed-doner

# 5. Verify ledger invariants and start backend + frontend
docker compose run --rm mise-rust-backend mise-admin verify
docker compose run --rm mise-rust-backend mise-admin transit-exceptions
docker compose up -d mise-rust-backend mise-rust-frontend
```

- Web UI / Back-office: `http://127.0.0.1:4300`
- Mobile / Counter Terminal: `http://127.0.0.1:4300/terminal`
- Kitchen Display (KDS): `http://127.0.0.1:4300/kds`
- API Health / Ready: `http://127.0.0.1:8100/api/v1/health/` · `http://127.0.0.1:8100/api/v1/ready/`
- API Docs: `http://127.0.0.1:8100/api/docs/`

Synthetic demo staff PINs (after `mise-admin seed-doner`):
- `waiter@mise.az` — **`1111`**
- `kitchen@mise.az` — **`2222`**
- `cashier@mise.az` — **`3333`**
- `manager@mise.az` — **`9999`**

Tier-2 AI defaults to local deterministic stubs (`MISE_AI_PROVIDER=mock`, `is_stub: true`). To test a live provider later, configure `MISE_AI_PROVIDER=gemini`, `MISE_AI_API_KEY`, and `MISE_AI_MODEL=gemini-2.5-flash` in `.env`.

## Testing

```powershell
# Frontend type check & unit tests (node --test)
npm --prefix frontend exec -- tsc --noEmit -p frontend/tsconfig.app.json
npm --prefix frontend test

# Standalone API contract, RBAC, FIFO 1600/600, concurrency & zero-Odoo check
python scripts/test_api_contract_rust.py --base-url http://127.0.0.1:8100

# Playwright Chromium E2E suites
python scripts/test_browser_e2e.py --base-url http://127.0.0.1:4300
python scripts/test_sprint03_e2e.py --base-url http://127.0.0.1:4300
python scripts/test_sprint03_4_e2e.py --base-url http://127.0.0.1:4300 --api-url http://127.0.0.1:8100
python scripts/test_sprint04_pos_e2e.py --base-url http://127.0.0.1:4300 --api-url http://127.0.0.1:8100
python scripts/test_sprint05_doner_e2e.py --base-url http://127.0.0.1:4300
```

Rust workspace tests (`cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` with `MISE_TEST_DATABASE_URL` pointing to a live PostgreSQL 16 database) run in CI and in Docker.

## Project Structure

```text
mise-erp/
├── backend/              # Rust Cargo workspace (mise-core, mise-modules, mise-server, mise-admin, migrations 0001..0006)
├── frontend/             # Angular 22 + TypeScript 6.0 PWA/SPA (AZ / RU / EN) + Nginx config
├── docs/                 # Architecture, FIFO, sprint reports, design review screenshots
├── scripts/              # Standalone API contract & Playwright E2E suites
├── compose.yaml          # Root Docker Compose stack (PostgreSQL 16 + Rust backend + Angular/Nginx)
├── .env.example          # Environment template (no secrets)
└── AGENTS.md             # Engineering rules & architecture boundaries
```
