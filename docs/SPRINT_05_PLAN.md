# Sprint 05 — Mise Next-Gen Terminal (Döner Flagship + Universal POS + KDS + Skewer BOM + Intelligence)

**Branch:** `feat/sprint05-doner-terminal` (branched from `feat/pos-control-shift` @ `be2c46b`)

## Product Architecture (3 Surfaces on 1 Rust/PostgreSQL Core)

1. **Fullscreen PWA Terminal (`/terminal`)** — Zero ERP sidebar, `100dvh` fixed layout, device pairing + 4–6 digit PIN switch, adaptive Waiter Phone (`390px`, thumb bottom tabs + SSE ready alerts + vibration/chime) ↔ Counter POS (`1024px+`, category pills, large tiles, 1-tap upsell strip, quick cash denominations, takeaway/dine-in queue number) ↔ Retail/Services mode (barcode scanner, no restaurant clutter).
2. **Fullscreen Kitchen Display (`/kds`)** — High-contrast dark display strictly isolated by `kitchen.view` / `kitchen.manage` (zero prices, costs, or payment data), station filters (`doner`, `hot`, `cold`, `bar`), live SSE tickets, color-coded timers, and 1-tap `preparing → ready → served`.
3. **Back-Office ERP & Pulse (`/dashboard`, `/restaurant/skewers`, `/intelligence`, `/purchasing`)** — Active skewer yield & variance tracking, versioned recipes (BOM), Tier-1 local Rust intelligence (anti-fraud radar, procurement forecast, BCG menu matrix, 1-tap upsell), and Tier-2 AI plug-in stubs (`voice_order`, `scan_invoice`, `owner_copilot`) ready for Gemini Flash.

## Core Integrity Rules

- **Single Money & Stock Engine:** Restaurant orders (`mise_restaurant_orders`) settle into standard `mise_pos_sales` and `mise_pos_payments` within active `mise_pos_shifts`. Sprint 04 retail/services POS and the `+48.00 AZN` control shift remain untouched.
- **Skewer Yield & FIFO Conservation:** Mounting a skewer issues raw meat via `production_out` (FIFO) and receives cooked meat via `production_in` at `effective_unit_cost = raw_cost_total / expected_cooked_kg` (`numeric(18,4)`). Closing reconciles reusable leftover and scrap (`waste` / `skewer_variance`) so `mise-admin verify` passes with zero rounding drift.
- **Graceful BOM Shortfall (`allow_recipe_shortfall = true`):** In restaurant mode, deducting a dish never blocks service when stock hits `0`. Only available positive FIFO stock is deducted (`on_hand_qty >= 0`); shortages log to `mise_bom_shortfalls` and trigger manager alerts.
- **Exact Single Deduction:** BOM is deducted idempotently inside `deduct_order_line_bom_tx` either when kitchen marks `preparing` or on immediate counter checkout. Split checks never double-deduct ingredients, and `complete_sale_tx` preserves pre-deducted `line_cost`.
- **PIN Security & Void Governance:** 4–6 digit PINs are PBKDF2-hashed and scoped to a paired `device_token` (`5` failed attempts → `429` for `60s` + audit). Voiding after `preparing` requires `pos.void_after_prep` (or a 60s HMAC manager override token) + reason; consumed ingredients are NOT returned and appear in the anti-fraud radar.
- **Tier-2 AI Stubs:** `AiProvider` trait defaults to `MockAiProvider` (`is_stub: true`), running deterministic RU/AZ/EN keyword parsing, invoice matching with price-spike flags, and real PostgreSQL-backed owner copilot answers without external API keys.
