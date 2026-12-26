# Sprint 05 Results — Flagship Döner Terminal, KDS (SSE), Skewer Yield & Pure Rust Consolidation

Consolidated on **`main`** (clean pure Rust layout: `backend/`, `frontend/`, root `compose.yaml`).  
Architecture plan: [SPRINT_05_PLAN.md](file:///C:/Users/YUSIF/Desktop/mise-erp/docs/SPRINT_05_PLAN.md).

## 1. Delivered Scope

- **Pure Rust Repository Layout**:
  - `backend/` (renamed from `backend-rust/`): Cargo workspace (`mise-core`, `mise-modules`, `mise-server`, `mise-admin`, SQLx migrations `0001..0006`).
  - `frontend/`: Angular 22 + TypeScript 6.0 PWA/SPA + Nginx (`nginx.conf`, duplicate `nginx.rust.conf` removed).
  - Root `compose.yaml` (moved from `infra/compose.rust.yaml`, keeping project name `mise-rust` and volume `mise_rust_pgdata` compatible).
  - Removed legacy Odoo/Django leftovers (`addons/`, `config/`, `integrations/`, old Odoo `compose.yaml`, `START_HERE.md`, `scripts/archive/`, legacy non-E2E Python scripts, ignored Django `backend/` cache, `.patch`, `.zip`).
  - `scripts/` now contains only the 6 standalone test suites (`test_api_contract_rust.py`, `test_browser_e2e.py`, `test_sprint03_e2e.py`, `test_sprint03_4_e2e.py`, `test_sprint04_pos_e2e.py`, `test_sprint05_doner_e2e.py`).
- **Fullscreen Mobile-First PWA `/terminal`** (lazy chunk `79.96 kB` / `16.72 kB` transfer):
  - Smartphone thumb UI (`390×844`, bottom tabs `Столы / Меню / Чек / Голос`), Counter POS at `1024px+`.
  - Device pairing + 4-digit PIN switch (`5` failed attempts → `60s` `429` lockout).
  - Universal `business_profile.mode`: `restaurant`/`hybrid` shows Counter/Tables toggle, dining zones, modifiers, courses, guests, split check; `retail` shows clean barcode/tile checkout without restaurant clutter.
  - Single-ledger settlement into Sprint 04 `mise_pos_sales` / `mise_pos_payments` / `mise_pos_shifts`.
- **Standalone Dark Price-Free `/kds` (SSE)**:
  - Real-time SSE ticket sync (`/api/v1/terminal/events/` with single-use `30s` ticket, Nginx `proxy_buffering off`), station filters, SLA timers, modifier badges, reverse `ready` toast to waiter phone.
  - Strictly **zero prices, totals, or FIFO costs** exposed.
- **Skewer Yield / Shrinkage & Versioned Recipes (`0006_restaurant_terminal_bom.sql`)**:
  - Mount/close skewers on Rust FIFO (`25.0000 kg` raw @ `72.00%` = `18.0000 kg` cooked @ `10.0000 ₼/kg`).
  - Idempotent BOM + modifier + `takeaway` packaging deduction with graceful `mise_bom_shortfalls` logging (never negative stock).
- **Tier-1 Intelligence (Real, Rust + PostgreSQL, `$0`)**: upsell strip, Anti-Fraud & Leakage Radar, BCG menu matrix on FIFO COGS, procurement forecast.
- **Tier-2 AI Gateway (STUBS ONLY — `MISE_AI_PROVIDER=mock`, `is_stub: true`)**: voice order parser, invoice OCR scanner (+14% price alert simulation), owner copilot reading live PostgreSQL metrics behind `finance.view_reports` RBAC. Live LLM API (e.g. Gemini Flash) is **not connected yet**.
- **Not Yet Implemented (Honest Boundaries)**: real payment acquiring, fiscal e-kassa, ESC/POS thermal printing, offline PWA Service Worker/IndexedDB queueing, drag-and-drop floor-plan editor, browser UI checkout/skewer-close E2E coverage (currently covered in `restaurant_pg`).

## 2. Key Bugs Found & Fixed

1. **PIN PBKDF2 bottleneck (real perf bug caught during honest re-verification):** short 4-digit PINs were hashed with `1_000_000` PBKDF2 iterations, causing `pin_switch` across branch staff to hang >3 min in debug tests. Added `hash_pin_pbkdf2` (`10_000` iterations, backed by device pairing + 5-attempt/60s `429` lockout) in [password.rs](file:///C:/Users/YUSIF/Desktop/mise-erp/backend/crates/mise-core/src/password.rs), wired into `terminal_auth.rs`, `mise-admin/src/main.rs`, and `restaurant_pg.rs`. Test suite dropped from >3 min hang to **`3.52s`**.
2. **Test env var mismatch caught:** earlier single-test runs passed `TEST_DATABASE_URL` instead of `MISE_TEST_DATABASE_URL`. Now verified strictly with `MISE_TEST_DATABASE_URL` (all PG suites confirmed real runtime `> 2s`).
3. **Empty-string staff password fallback** in `mise-admin` and `test_sprint05_doner_e2e.py`.
4. **Template count contract** updated `11 → 12` (`doner_fast_casual`) in `test_api_contract_rust.py`.
5. **Angular `NG5002` BigInt literals (`0n`)** moved out of templates into boolean helper methods.
6. **`seed_doner` org slug typo** fixed (`mise-group` → `mise-holding`).
7. **Reactive `deviceToken` signal** in `restaurant-api.service.ts` + live read in `lockTerminal()`.
8. **`stripQty` integer zero truncation** fixed (`60.0000` → `60`, not `6`).
9. **Dark-mode heading contrast** fixed (`color: #f8fafc;` on `.kds-top h1`, `.sg-card h2`, `.mp-card h3`, `.vo-head h3`).
10. **Mobile E2E branch selector** updated to resolve `DONER-MAIN` via `/api/v1/tenancy/context/`.

## 3. Verified Commands & Results (Pure Rust Layout, Zero Skipped Tests)

| Check | Exact Result |
| --- | --- |
| `npm --prefix frontend exec -- tsc --noEmit -p frontend/tsconfig.app.json` | EXIT 0 (0 errors) |
| `npm --prefix frontend test` | **13/13 PASS** |
| `cargo fmt --check` (Docker `rust:1-slim-bookworm`) | PASS (0 diffs) |
| `cargo clippy --workspace --all-targets -- -D warnings` | PASS (0 warnings, 0 errors) |
| `cargo test --workspace -- --test-threads=1` (`MISE_TEST_DATABASE_URL`, live PG16) | `mise-core` **4/4** (`0.39s`), `erp_core_pg` **2/2** (`3.77s`), `integrity_pg` **5/5** (`2.13s`), `pos_pg` **5/5** (`2.34s`), `restaurant_pg` **2/2** (`3.52s`) |
| `docker compose -p mise-clean-verify -f compose.yaml --env-file .env build` | EXIT 0 — Angular initial total **`533.76 kB` raw / `100.09 kB` transfer** (budget `750 kB`) |
| Idempotent double-run `migrate`, `seed-demo`, `seed-catalog`, `seed-pos`, `seed-doner` | PASS (all executed twice) |
| `python scripts/test_api_contract_rust.py --base-url http://127.0.0.1:8115` | **ALL 9 PASSED** + zero Odoo imports in `backend/` and `frontend/src/` |
| `python scripts/test_sprint04_pos_e2e.py --base-url http://127.0.0.1:4315 --api-url http://127.0.0.1:8115` | **PASSED** (`+48.00 AZN` control shift, `M=10/L=8/Coffee=8/service=0`) |
| `python scripts/test_sprint05_doner_e2e.py --base-url http://127.0.0.1:4315 --shot-dir docs/design-review/sprint05` | **ALL CHECKS PASSED** (KDS SSE ticket received in **5 ms**, zero prices, Ready toast, skewer/intelligence/AI-stub/retail verified) |
| Post-E2E `mise-admin verify` & `transit-exceptions` | **VERIFY OK** & **TRANSIT_EXCEPTIONS OK** |
| Disposable stack teardown | `mise-clean-verify` removed; `mise-baseline_*`, `mise-core_mise_core_pgdata`, `mise-rust_mise_rust_pgdata` untouched |

## 4. Screenshots (`docs/design-review/sprint05/`)

- [01_pin_390.png](file:///C:/Users/YUSIF/Desktop/mise-erp/docs/design-review/sprint05/01_pin_390.png)
- [02_tables_390.png](file:///C:/Users/YUSIF/Desktop/mise-erp/docs/design-review/sprint05/02_tables_390.png)
- [03_menu_modifiers_390.png](file:///C:/Users/YUSIF/Desktop/mise-erp/docs/design-review/sprint05/03_menu_modifiers_390.png)
- [04_kds_1024.png](file:///C:/Users/YUSIF/Desktop/mise-erp/docs/design-review/sprint05/04_kds_1024.png)
- [05_counter_terminal_1440.png](file:///C:/Users/YUSIF/Desktop/mise-erp/docs/design-review/sprint05/05_counter_terminal_1440.png)
- [06_skewers_1440.png](file:///C:/Users/YUSIF/Desktop/mise-erp/docs/design-review/sprint05/06_skewers_1440.png)
- [07_intelligence_copilot_1440.png](file:///C:/Users/YUSIF/Desktop/mise-erp/docs/design-review/sprint05/07_intelligence_copilot_1440.png)
- [08_retail_terminal_1280.png](file:///C:/Users/YUSIF/Desktop/mise-erp/docs/design-review/sprint05/08_retail_terminal_1280.png)
