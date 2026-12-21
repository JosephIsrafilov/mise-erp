# Mise Sprint 03.2 — Migration Progress Log

| Stage | Status | Notes / Verification |
| --- | --- | --- |
| **A.1** Git audit & branch `feat/rust-backend-migration` | ✅ Done | Branched from `main = 29f0b77be15f068c8e4c88bb1b3762dab9a25fb1`; `rustc 1.100.1` / `cargo 1.100.1`, Docker `29.3.1` (`8 CPU / 4 GB RAM`). |
| **A.2** Update `AGENTS.md`, `README.md`, `ROADMAP.md` (1st commit) | ✅ Done | Commit `80a442c`. Historical Sprint 01/initial docs preserved with notices. |
| **A.3 & B** Parity matrix + fix 4 Section B bugs in Django/Angular | ✅ Done | Commit `3152db7` (`22 passed` pytest on PG 16); `docs/RUST_PARITY.md` updated for all Rust routes. |
| **C.1** Scaffold `backend-rust/` Cargo workspace + Docker + compose | ✅ Done | 4 crates (`mise-core`, `mise-modules`, `mise-server`, `mise-admin`), `debian:bookworm-slim` runtime (`ZERO_PYTHON_CONFIRMED`), `infra/compose.rust.yaml` (`:8100` / `:4300`, `shm_size: 256m`). |
| **C.2** Port `accounts`, `tenancy`, `rbac`, `profiles`, `audit` | ✅ Done | Django PBKDF2-SHA256 verification & hashing, JWT rotation + `token_blacklist_*` parity, zero key diffs (`TOTAL DIFFS: 0`). |
| **C.3** Port `catalog` + RU/AZ/EN Unicode verification | ✅ Done | Full CRUD, variants, barcodes, images, typed attributes, UoM conversions, category cycle check, price lists, bulk-update, B1/B2 stock scope, `ə/ğ/ı/ş` & Cyrillic verified. |
| **C.4** Port `inventory` (FIFO, concurrency, immutability), `purchasing`, `dashboard` | ✅ Done | FIFO `1600/600`, `10x` concurrent reserve (`1×201 + 9×409`), `409` immutability & B4 strict idempotency, PO partial `10→4→7(400)→6`, in-transit transfers, adjustments, counts, rebuild-balances. |
| **C.5** Port `mise-admin` CLI | ✅ Done | `migrate`, `adopt-django-schema`, `seed-demo` (exact parity: 28 perms, 8 roles, 5 users), `seed-catalog` (compact 38 products vs Django's 57 — noted explicitly), `verify`, `rebuild-stock`, `bench-seed`. |
| **C.6** Migration ownership, adopt/restore verification, rollback guide | ✅ Done | Tested on `pg_dump` copy of `mise_core` (`33` tables, `172` FKs, `289` indexes, `533` checks, `VERIFY OK`, Rust login with Django hash `200 OK`); [RUST_CUTOVER_AND_ROLLBACK.md](RUST_CUTOVER_AND_ROLLBACK.md). |
| **D** Contract diff, E2E (both stacks), CI, benchmarks (57/10k/100k), PR to `main` | 🔄 In progress | Parity `8/8`, `diff_all_endpoints` `0` diffs, Playwright Sprint 02+03 passed on both `:4200` and `:4300`, `docs/PERFORMANCE_COMPARISON.md` written; committing, pushing & opening unmerged PR next. |
