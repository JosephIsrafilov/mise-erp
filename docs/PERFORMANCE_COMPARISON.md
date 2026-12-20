# Mise — Django vs Rust Performance Comparison (Sprint 03.2)

> **Important:** All measurements below were captured locally on one machine under equal container limits. Do **not** compare these absolute latencies directly against GitHub Actions CI runners or future Google Cloud deployments.

## Test Environment & Methodology

- **Host:** Intel Core i7-12700H (12th Gen), 15.7 GB RAM, Windows 11 + Docker Desktop `29.3.1` (`8 vCPU`, `4,106,452,992 bytes` / `~3.82 GiB` Docker VM)
- **Database:** PostgreSQL `16.16` (shared isolated benchmark DB `mise_bench` / `mise_bench_100k`, copied from Django `mise_core` via `pg_dump`, adopted via `mise-admin adopt-django-schema`, `VACUUM ANALYZE` after each `bench-seed` step)
- **Equal backend container limits:** `--cpus=1.0 --memory=512m` on **both** `mise-bench-dj` and `mise-bench-rs`
  - **Django (`mise-core-mise-backend:latest`):** Gunicorn `--workers 2` (default `entrypoint.sh` config, DDL bypassed via `--entrypoint gunicorn`)
  - **Rust (`mise-rust-mise-rust-backend:latest`):** `mise-server` release binary (`MISE_DB_MAX_CONNECTIONS=8`)
- **Methodology:** sequential execution per target (Django finishes before Rust starts, no CPU/DB contention between backends), warmup requests before timing, **3 measured runs** per scenario; table reports **median** `p50` / `p95` / `p99` (ms), median throughput (`RPS`), and max error rate across the 3 runs.
- **Scripts:** [bench_django_vs_rust.py](../scripts/bench_django_vs_rust.py) (reusable CLI), plus isolated equal-limit runner used for the tables below.

## Memory Footprint (`docker stats --no-stream`)

| Dataset | Django (Gunicorn 2w / 512 MiB cap) | Rust (`mise-server` / 512 MiB cap) | Ratio (Django / Rust) |
| --- | ---: | ---: | ---: |
| `demo_57` (57 products) | `144.1 MiB` | `5.59 MiB` | **~25.8× less RAM** |
| `synthetic_10k` (10,063 products) | `144.1 MiB` | `5.72 MiB` | **~25.2× less RAM** |
| `synthetic_100k` (100,069 products) | `144.1 MiB` | `6.45 MiB` | **~22.3× less RAM** |

Idle CPU was `0.00%–0.01%` for both containers after runs completed.

## Baseline — `demo_57` (57 products, 48 req/run, concurrency=8, warmup=6, 3 runs)

| Scenario | Django p50 / p95 / p99 (ms) | Django RPS | Rust p50 / p95 / p99 (ms) | Rust RPS | Max Err | Notes |
| --- | --- | ---: | --- | ---: | ---: | --- |
| `products_list` | `701.03 / 792.07 / 802.75` | `11.3` | **`13.73 / 30.11 / 38.60`** | **`451.4`** | `0.0%` | ~51× lower p50, ~40× RPS |
| `products_search` (`Футболка`) | `348.99 / 378.27 / 394.32` | `22.8` | **`11.21 / 27.04 / 33.95`** | **`535.6`** | `0.0%` | ~31× lower p50, ~23.5× RPS |
| `dashboard_summary` | `368.67 / 388.87 / 390.24` | `22.1` | **`20.35 / 40.15 / 45.25`** | **`344.1`** | `0.0%` | ~18× lower p50, ~15.6× RPS |
| `concurrent_reserve_10x_last_unit` | `87.96 / 171.08 / 171.08` | — | **`10.98 / 28.81 / 28.81`** | — | `0.0%` | Both: `1×201 + 9×409` on all 3 runs (`batch_ms`: `177.8` vs `34.3`) |

## Scale — `synthetic_10k` (10,063 products, seeded in `4.1s`, 36 req/run, concurrency=6, warmup=6/4, 3 runs)

| Scenario | Django p50 / p95 / p99 (ms) | Django RPS | Rust p50 / p95 / p99 (ms) | Rust RPS | Max Err | Notes |
| --- | --- | ---: | --- | ---: | ---: | --- |
| `products_list` | `502.19 / 587.21 / 588.83` | `11.6` | **`23.17 / 43.32 / 45.87`** | **`205.8`** | `0.0%` | ~21.7× lower p50, ~17.7× RPS |
| `products_search` (`BENCH-005000`) | `383.51 / 401.49 / 402.42` | `15.5` | **`156.11 / 184.45 / 192.01`** | **`35.2`** | `0.0%` | ~2.5× lower p50, ~2.3× RPS |
| `dashboard_summary` | `314.20 / 334.74 / 335.39` | `18.7` | **`49.54 / 67.33 / 69.51`** | **`106.9`** | `0.0%` | ~6.3× lower p50, ~5.7× RPS |
| `concurrent_reserve_10x_last_unit` | `85.48 / 168.24 / 168.24` | — | **`10.17 / 14.10 / 14.10`** | — | `0.0%` | Both: `1×201 + 9×409` on all 3 runs (`batch_ms`: `176.3` vs `15.9`) |

## Scale — `synthetic_100k` (100,069 products, seeded in `23.2s`, 24 req/run, concurrency=4, warmup=6/4, 3 runs)

| Scenario | Django p50 / p95 / p99 (ms) | Django RPS | Rust p50 / p95 / p99 (ms) | Rust RPS | Max Err | Notes |
| --- | --- | ---: | --- | ---: | ---: | --- |
| `products_list` | `322.98 / 396.22 / 402.93` | `11.8` | **`110.95 / 128.59 / 128.78`** | **`34.2`** | `0.0%` | ~2.9× lower p50, ~2.9× RPS |
| `products_search` (`BENCH-050000`) | **`827.37 / 879.31 / 911.16`** | **`4.8`** | `1719.98 / 1739.11 / 1751.33` | `2.3` | `0.0%` | **Rust ~2.1× slower** — unindexed correlated `EXISTS (... ILIKE ...)` subqueries (see below) |
| `dashboard_summary` (`shm_size=256m`*) | `1155.63 / 1213.75 / 1223.74` | `3.4` | **`663.26 / 790.40 / 861.68`** | **`5.6`** | `0.0%` | ~1.74× lower p50, ~1.65× RPS |
| `concurrent_reserve_10x_last_unit` | `90.16 / 179.62 / 179.62` | — | **`9.68 / 23.99 / 23.99`** | — | `0.0%` | Both: `1×201 + 9×409` on all 3 runs (`batch_ms`: `186.2` vs `25.8`) |

### PostgreSQL Activity Deltas (`pg_stat_database` delta per request)

| Dataset / Scenario | Django `xact` / `blks_hit` / `tup_ret` | Rust `xact` / `blks_hit` / `tup_ret` |
| --- | --- | --- |
| `demo_57` / `products_list` | `63.6 / 760.2 / 13,296.3` | `0.47 / 34.3 / 439.1` |
| `synthetic_10k` / `products_search` | `24.6 / 1,977.6 / 58,540.9` | `7.65 / 1,384.4 / 50,759.0` |
| `synthetic_100k` / `products_list` | `58.2 / 1,389.5 / 94,280.2` | `5.72 / 3,119.5 / 126,805.0` |
| `synthetic_100k` / `products_search` | `32.7 / 814,987.0 / 600,055.4` | `8.94 / 15,537.0 / 588,130.5` |

## Real Findings & Recommended Follow-Up Optimizations

1. **`*` Initial `100k dashboard_summary` failure caught & fixed:** On the first `100k` run with Docker's default `64 MiB` `/dev/shm`, Rust returned `87.5%` HTTP `500` errors while Django returned `0.0%`. Reproduction captured the exact PostgreSQL 16 log:
   `could not resize shared memory segment "/PostgreSQL.<id>" to 8388608 bytes: No space left on device`.
   Because Rust concurrently drove all 4 requests into PG 16 parallel hash-join workers (vs Gunicorn's 2 synchronous workers), `/dev/shm` exhausted. Adding `shm_size: 256m` to `mise-rust-db` in [compose.rust.yaml](../infra/compose.rust.yaml) eliminated the errors (`0.0%` across all 3 rerun iterations: `663.26 ms` vs `1155.63 ms` p50).
2. **`100k products_search` regression in Rust (`1719.98 ms` vs `827.37 ms`):** Correlated `EXISTS` + `ILIKE '%...%'` subqueries across `mise_barcodes` and `mise_product_variants` executed sequentially inside both `COUNT(*)` and page queries without `pg_trgm` GIN indexes. Adding `pg_trgm` indexes (or a single search vector) is a separate, focused schema migration PR — intentionally not bundled into Sprint 03.2 parity work.
3. **`mise_stock_balances` branch index & dashboard aggregation:** At `100k` balances, `dashboard_summary` executes two separate `COUNT` / `COUNT(DISTINCT)` scans plus a `SUM(total_value)` scan; combining them into one SQL aggregation query would reduce `100k` latency further for both stacks.
4. **`pg_stat_database` caveat:** `xact_commit` is DB-wide and includes brief periodic healthcheck/background activity, which is why small `demo_57` averages show fractional deltas (`0.01–0.47`). Relative orders of magnitude accurately show Django opening far more transactions/queries per request than Rust's single-pool queries.
