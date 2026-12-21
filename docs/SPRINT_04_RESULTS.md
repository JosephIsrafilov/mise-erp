# Sprint 04 — Retail/Services POS, Shifts & Owner Live Dashboard

**Branch:** `feat/pos-control-shift` (based on Sprint 03.5 `fix/rust-only-cutover` @ `8e92503`)
**Scope:** Retail, Services, and Hybrid POS module inside the existing Rust/Axum/SQLx/PostgreSQL 16 monolith (`backend-rust/`), Angular 22 UI (`frontend/`), and mandatory `+48.00 AZN` control shift. No restaurant tables, kitchen queue, modifiers, or recipes (reserved for Sprint 05). No real bank payments, e-kassa/fiscalization, or cloud deployment.

## What Was Built

- **Schema (`backend-rust/migrations/0005_pos_shifts_sales.sql`):**
  - `mise_pos_registers`, `mise_pos_shifts` (PostgreSQL partial unique index `uniq_pos_one_open_shift_per_register`), `mise_pos_sales`, `mise_pos_sale_lines` (immutable item/variant/SKU/type/price snapshots + `refunded_qty` & `refunded_amount` bounds), `mise_pos_refunds`, `mise_pos_refund_lines`, `mise_pos_refund_allocations`, `mise_pos_payments`.
  - New `pos.refund.approve` permission assigned to `owner`, `administrator`, `manager` (and synced in `mise-admin seed-demo`).
- **Rust POS Module (`backend-rust/crates/mise-modules/src/pos.rs`):**
  - Registers, live cost-free POS catalog search (`GET /api/v1/pos/catalog/`), open/close shift with single-active-shift enforcement, unsettled-sale & pending-refund close guards, required explanation when cash discrepancy ≠ 0.
  - Draft sales reserve tracked items atomically in ascending `variant_id` order (`mise_stock_reservations`); services (`track_inventory = false`) create zero reservations and zero stock movements.
  - Split/partial **simulated** payments (`cash` + `card`): blocks card overpayment, computes cash change separately, reverses confirmed partial payments + releases reservations on cancel, never counts draft/partially-paid/cancelled sales in revenue.
  - Atomic completion in one PostgreSQL transaction: verifies open shift + paid == total, marks reservations `consumed`, reuses `inventory::issue_stock_fifo_tx(..., from_reserved: true, movement_type: "sale")`, writes `mise_stock_movement_allocations`, and writes `record_audit_event_tx(...)?`. Failure in any step (including audit) rolls back everything.
  - Idempotency on shift open/close, sale create/complete/cancel, payment add, and refund create/approve; payload mismatch returns `409 Conflict`; `GET /api/v1/pos/sales/by-key/{key}/` is tenant-scoped for uncertain-network recovery.
  - Partial & full refunds against original completed receipts: locks `mise_pos_sale_lines FOR UPDATE`, blocks over-refund, restores exact FIFO cost slices from `mise_stock_movement_allocations` in deterministic consumption order `(batch.received_at, batch.created_at, batch.id, alloc.id)` via `receive_stock_with_source_tx(..., movement_type: "sale_return")`, links `mise_pos_refund_allocations`, and books cash/card out in the caller's open shift (late refunds never mutate closed shifts).
  - Final-unit money rounding policy: `line_amount = line_total - refunded_amount` on the last remaining units, guaranteeing zero rounding drift across partial refunds.
  - Strict server-side RBAC & cost redaction: Cashier receives `403` on `/api/v1/pos/analytics/` and `/api/v1/pos/refunds/{id}/approve/`; cost/COGS/profit keys are stripped from all POS/dashboard responses without `finance.view_cost`.
  - Shared `fetch_branch_pos_analytics` enriches `/api/v1/dashboard/summary/` and `/api/v1/finance/metrics/` using the company's IANA timezone (`Asia/Baku`) via PostgreSQL `AT TIME ZONE`. `gross_profit` is explicitly distinguished from `net_profit: null`.
- **CLI (`mise-admin`):**
  - `mise-admin seed-pos` (idempotent, manual-only, never auto-run on server start): creates hybrid branch `POS-HYB`, `WH-POS-1`, `REG-POS-1`, retail register `REG-RET-1` (`RET-MAIN`), services register `REG-SRV-1` (`SRV-MAIN`), grants `cashier@mise.az` access to `POS-HYB`, and seeds exact opening balances (`POS-TSH-M=10`, `POS-TSH-L=8`, `POS-COFFEE-01=10`, `POS-TIRE-01=6`, `POS-MNT-01` service, `SRV-DIAG-01` service).
  - `mise-admin verify` extended to verify max 1 open shift/register, completed sale totals == confirmed `in` payments, zero confirmed `in` payments on cancelled sales, and refund `total_cost_restored` == sum of `mise_pos_refund_allocations.total_cost`.
- **Angular 22 Frontend:**
  - `/pos` (`PosRegisterComponent`): open-shift gate, simulated-payment badge, keyboard-wedge barcode `Enter` scan without modals, side-by-side layout (1440/1024), pinned bottom cart bar (390), split simulated payment panel, uncertain-network key reconciliation banner, receipt view + new sale, shift close dialog with discrepancy note. Zero manual UUID inputs.
  - `/pos/receipts` (`PosReceiptsComponent`): receipt search, refund request/completion drawer, approval/rejection actions for `pos.refund.approve`.
  - `/pos/shifts` (`PosShiftsComponent`): shift history, expected vs counted cash, discrepancies.
  - `/dashboard` (`DashboardComponent`): period selector (`today/week/month/all`), branch timezone, 5-second silent auto-refresh with stale/offline badge, drill-down KPIs to `/pos/receipts` and `/pos/shifts`, manager discrepancy alert, prominent "Открыть кассу" CTA for cashiers.
  - Full RU/AZ/EN localization (including `MOV.opening` and `COMMON.SEARCH` added after visual review).

## Mandatory `+48.00 AZN` Control Shift Verification

Executed end-to-end on clean DB `mise_s04_e2e` (`POS-HYB`, `REG-POS-1`, `AZN`, `Asia/Baku`) via both PostgreSQL integration tests (`pos_pg.rs`) and real two-context Playwright browser E2E (`scripts/test_sprint04_pos_e2e.py`):

| Action | Method | Net Sales | Control State |
|---|---|---:|---|
| Open shift | Opening float `50,00 ₼` | `0,00 ₼` | Cash in drawer `50,00 ₼` |
| Sell T-shirt M (`POS-TSH-M`, cost `14,00 ₼`) | Cash `25,00 ₼` (tendered `50,00`, change `25,00`) | `25,00 ₼` | `M = 9`, `L = 8` |
| Sell 2× Coffee (`POS-COFFEE-01`, cost `2×1,50 = 3,00 ₼`) | Simulated card `8,00 ₼` | `33,00 ₼` | `Coffee = 8` |
| Sell Mounting (`POS-MNT-01`, service) | Cash `10,00 ₼` + simulated card `30,00 ₼` | `73,00 ₼` | Zero stock movements |
| Refund T-shirt M (requested by Cashier, approved by Owner) | Cash `−25,00 ₼` | `48,00 ₼` | `M = 10`, `L = 8`, cost `14,00 ₼` restored (`batch 28→29`) |
| Close shift | Counted `60,00 ₼` | `48,00 ₼` | Expected `60,00 ₼`, card `38,00 ₼`, discrepancy `0,00 ₼` |

Reconciliation totals: **3 sales (`73,00 ₼`), 1 refund (`25,00 ₼`), net sales `48,00 ₼`, net COGS `3,00 ₼`, gross profit `45,00 ₼`, `net_profit: null`, net cash inflow `+10,00 ₼`**. Post-restart `mise-admin verify` passed (`VERIFY OK`, `movements 30 → 33`, `batches 28 → 29`).

Screenshots: [docs/design-review/sprint04/INDEX.md](design-review/sprint04/INDEX.md) (12 real Playwright captures).

## Clean-Clone Launch Instructions (PowerShell)

```powershell
Copy-Item .env.example .env  # set synthetic local secrets
docker compose -p mise-rust-local -f infra/compose.rust.yaml --env-file .env up -d mise-rust-db
docker compose -p mise-rust-local -f infra/compose.rust.yaml --env-file .env build
docker compose -p mise-rust-local -f infra/compose.rust.yaml --env-file .env run --rm mise-rust-backend mise-admin migrate
docker compose -p mise-rust-local -f infra/compose.rust.yaml --env-file .env run --rm mise-rust-backend mise-admin seed-demo
docker compose -p mise-rust-local -f infra/compose.rust.yaml --env-file .env run --rm mise-rust-backend mise-admin seed-catalog
docker compose -p mise-rust-local -f infra/compose.rust.yaml --env-file .env run --rm mise-rust-backend mise-admin seed-pos
docker compose -p mise-rust-local -f infra/compose.rust.yaml --env-file .env run --rm mise-rust-backend mise-admin verify
docker compose -p mise-rust-local -f infra/compose.rust.yaml --env-file .env up -d mise-rust-backend mise-rust-frontend
```

Open `http://127.0.0.1:4300`, log in with your seeded `cashier@mise.az` / `owner@mise.az`, select **Mise Retail Group → Гибридная точка POS**, and open **Касса → Рабочая смена**.

## Demo vs Live-Sales Readiness & Known Limitations

- **Demo-ready:** Multi-branch POS registers (hybrid/retail/services), shifts, split simulated payments, idempotent recovery, FIFO-exact partial/full refunds, role-separated approval, owner live polling dashboard, RU/AZ/EN UI, PostgreSQL invariants.
- **Not yet ready for live commercial sales:** No real bank/acquiring terminal integration, no e-kassa/fiscal printer integration (Azerbaijan fiscalization), no offline IndexedDB queue, no operating expenses (`net_profit` remains `null`), no hardware barcode scanner / physical mobile touch device testing (only Chromium emulation tested).
- **Frontend bundle note:** Angular initial bundle is `888.66 kB` (`138.66 kB` above the `750 kB` advisory warning budget; lazy-loading feature routes is a clean follow-up).
- **Not included by design:** Restaurant floor/tables, waiter PIN switching, kitchen KDS, recipe BOM deduction, modifiers (reserved for Sprint 05).
