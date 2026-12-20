# Mise Sprint 03.2 — Migration Progress Log

| Stage | Status | Notes / Verification |
| --- | --- | --- |
| **A.1** Git audit & branch `feat/rust-backend-migration` | ✅ Done | Branched from `main = 29f0b77be15f068c8e4c88bb1b3762dab9a25fb1`; `rustc 1.100.1` / `cargo 1.100.1`, Docker `29.3.1` (`8 CPU / 4 GB RAM`). |
| **A.2** Update `AGENTS.md`, `README.md`, `ROADMAP.md` (1st commit) | ✅ Done | Commit `80a442c`. Historical Sprint 01/initial docs preserved with notices. |
| **A.3 & B** Parity matrix + fix 4 Section B bugs in Django/Angular | 🔄 In progress | `docs/RUST_PARITY.md`, `docs/RUST_MIGRATION_PLAN.md`, `backend/tests/test_section_b_contract.py`. |
| **C.1** Scaffold `backend-rust/` Cargo workspace + Docker + Angular vertical slice | ⏳ Pending | Axum, Tokio, SQLx, `rust_decimal`, `tracing`, `clap`, `utoipa`. |
| **C.2** Port `accounts`, `tenancy`, `rbac`, `profiles`, `audit` | ⏳ Pending | Django PBKDF2-SHA256 verification + JWT rotation/blacklist. |
| **C.3** Port `catalog` + RU/AZ/EN Unicode verification | ⏳ Pending | Full CRUD, variants, barcodes, attributes, UoM, price lists, bulk-update. |
| **C.4** Port `inventory` (FIFO, concurrency, immutability), `purchasing`, `dashboard` | ⏳ Pending | Exact Decimal parity, `FOR UPDATE` locks, strict idempotency. |
| **C.5** Port `mise-admin` CLI | ⏳ Pending | `seed-demo`, `seed-catalog`, `verify`, `rebuild-stock`, `migrate`, `bench-seed`. |
| **C.6** Migration ownership, adopt/restore verification, rollback guide | ⏳ Pending | `docs/RUST_CUTOVER_AND_ROLLBACK.md`. |
| **D** Contract diff, CI updates, benchmarks (10k/100k), PR to `main` | ⏳ Pending | `docs/PERFORMANCE_COMPARISON.md`, PR left unmerged. |
