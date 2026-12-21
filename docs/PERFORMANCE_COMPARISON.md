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

---

## Sprint 03.4 — Search Root-Cause Fix, CI Image Caching & Reproducible 100k Benchmark

### 1. Root-Cause `EXPLAIN (ANALYZE, BUFFERS)` Progression (100,038 products, `mise_bench_s034`)

Before adding indexes, we ran `EXPLAIN (ANALYZE, BUFFERS)` on the exact catalog search query across 100k rows:

| Query Plan Variant | Exact SKU (`BENCH-050000`) | Exact Barcode | Multi (`BENCH-0500`, 100 rows) | Empty (`ZZZ-NO-MATCH`) | UTF-8 (`Şəhər 42`, 1,031 rows) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Baseline (`OR EXISTS`, no `pg_trgm`) | `981.651 ms` (330 ms JIT, 7,863 hits) | `496.193 ms` | `479.562 ms` | `494.039 ms` | — |
| Exact btree `(company_id, lower(sku/code))` + `IN (UNION)` | **`0.292 ms`** | **`0.172 ms`** | — | — | — |
| `IN (UNION)` `ILIKE`, **no** `pg_trgm` | — | — | `121.413 ms` | — | — |
| `pg_trgm` GIN **with old `OR EXISTS`** | `301.331 ms` | — | — | — | `415.340 ms` (234 ms JIT) |
| **`0003` (`pg_trgm` + btree + `IN (UNION)`)** | **`8.278 ms`** | **`1.778 ms`** | **`8.619 ms`** | **`0.315 ms`** (161 hits) | **`41.237 ms`** |

**Conclusion:** `pg_trgm` alone was **not** enough — correlated `OR EXISTS` subqueries forced a full `Seq Scan` and `234–330 ms` JIT compilation. Rewriting the predicate to `p.id IN (UNION ...)` alongside migration `0003_catalog_search_indexes.sql` eliminated the bottleneck while preserving exact search semantics and `company_id` tenant isolation.

### 2. Alternating-Order 100k API & Browser Benchmark (Equal Limits)

- **Raw JSON artifact:** [bench_100k_raw.json](design-review/sprint03-4/bench_100k_raw.json) (includes `raw_latencies_ms`, `cold_first_ms`, `pg_delta_per_req`, `docker_stats`, and `browser_click_to_result_ms`)
- **Limits:** `--cpus=1.0 --memory=512m` on both `mise-bench-dj` (Gunicorn 2 sync workers) and `mise-bench-rs` (`mise-server` release, `MISE_DB_MAX_CONNECTIONS=8`), shared PostgreSQL 16 DB `mise_bench_s034` (`100,033` products in `MISE-RET`, `shm_size=256m`, `0002` + `0003` applied, `VACUUM ANALYZE`).
- **Command:**
  ```bash
  python scripts/bench_sprint03_4.py --django-api http://127.0.0.1:8011 --rust-api http://127.0.0.1:8111 --django-ui http://127.0.0.1:4211 --rust-ui http://127.0.0.1:4311 --requests 100 --concurrency 6 --warmup 10 --rounds 2 --out docs/design-review/sprint03-4/bench_100k_raw.json
  ```
- **Alternating order:** Round 1 `django → rust`, Round 2 `rust → django`. `err = 0.0%` on every scenario and exact `result_count` equality asserted programmatically across servers.
- **Post-run container footprint (`docker stats --no-stream`):** Django `144.4 MiB / 512 MiB` (CPU `0.02%` idle; `68.85%` active during load), Rust `7.34 MiB / 512 MiB` (CPU `0.00%` idle; **~19.7× less RAM**).

| Scenario (`n=100`, `conc=6`, `warmup=10`) | Round (Order) | Count | Django `cold` / `p50` / `p95` / `p99` (ms) | Django RPS | Rust `cold` / `p50` / `p95` / `p99` (ms) | Rust RPS | Ratio (p50) |
| --- | --- | ---: | --- | ---: | --- | ---: | ---: |
| `products_list` | R1 (dj→rs) | `100,033` | `158.28 / 550.98 / 856.34 / 914.30` | `9.55` | `118.98 / 120.92 / 141.97 / 147.37` | `48.10` | **4.6×** |
| `products_list` | R2 (rs→dj) | `100,033` | `128.87 / 481.47 / 581.90 / 645.33` | `12.22` | `134.58 / 111.94 / 136.24 / 141.57` | `50.39` | **4.3×** |
| `search_exact_sku` | R1 (dj→rs) | `1` | `430.13 / 1303.70 / 1423.47 / 1462.82` | `4.54` | `29.95 / 30.97 / 42.65 / 49.11` | `180.56` | **42.1×** |
| `search_exact_sku` | R2 (rs→dj) | `1` | `405.21 / 1375.26 / 1486.88 / 1523.98` | `4.36` | `51.57 / 26.45 / 41.89 / 48.72` | `199.05` | **52.0×** |
| `search_exact_barcode` | R1 (dj→rs) | `1` | `453.06 / 1261.90 / 1363.48 / 1400.01` | `4.74` | `15.66 / 14.39 / 25.42 / 29.81` | `368.63` | **87.7×** |
| `search_exact_barcode` | R2 (rs→dj) | `1` | `485.05 / 1396.82 / 1505.74 / 1538.88` | `4.23` | `14.87 / 15.17 / 19.21 / 27.46` | `364.85` | **92.1×** |
| `search_partial_utf8` (`Şəhər 42`) | R1 (dj→rs) | `1,031` | `457.85 / 1122.88 / 1295.11 / 1357.69` | `5.21` | `97.65 / 78.95 / 96.82 / 102.69` | `72.34` | **14.2×** |
| `search_partial_utf8` (`Şəhər 42`) | R2 (rs→dj) | `1,031` | `431.09 / 1299.18 / 1432.09 / 1447.99` | `4.65` | `100.58 / 88.11 / 102.24 / 105.86` | `65.03` | **14.7×** |
| `search_multi_100` (`BENCH-0500`) | R1 (dj→rs) | `100` | `353.56 / 1050.39 / 1134.15 / 1190.68` | `5.61` | `34.43 / 28.70 / 47.36 / 52.62` | `181.23` | **36.6×** |
| `search_multi_100` (`BENCH-0500`) | R2 (rs→dj) | `100` | `383.05 / 1150.23 / 1222.74 / 1271.54` | `5.16` | `43.98 / 28.81 / 41.09 / 45.49` | `192.24` | **39.9×** |
| `search_empty` | R1 (dj→rs) | `0` | `168.69 / 490.64 / 531.09 / 555.34` | `12.12` | `14.79 / 11.60 / 13.93 / 23.70` | `474.03` | **42.3×** |
| `search_empty` | R2 (rs→dj) | `0` | `173.38 / 495.98 / 535.86 / 544.39` | `11.89` | `21.58 / 12.48 / 15.65 / 21.46` | `448.72` | **39.7×** |
| `dashboard_summary` | R1 (dj→rs) | — | `620.06 / 1783.30 / 1840.62 / 1849.68` | `3.36` | `518.78 / 830.40 / 933.43 / 964.81` | `7.14` | **2.1×** |
| `dashboard_summary` | R2 (rs→dj) | — | `617.04 / 1873.11 / 2048.70 / 2094.38` | `3.17` | `587.92 / 870.70 / 977.09 / 1028.26` | `6.81` | **2.2×** |

#### PostgreSQL Activity Deltas (`pg_stat_database` delta/req, R1 / R2)

| Scenario | Django `blks_hit` / `tup_returned` | Rust `blks_hit` / `tup_returned` |
| --- | --- | --- |
| `search_exact_sku` | `819,902.83 / 656,168.05` (R2: `808,396.61 / 599,776.01`) | **`1,229.82 / 253.87`** (R2: `1,596.17 / 329.70`) |
| `search_exact_barcode` | `816,018.86 / 601,052.62` (R2: `814,533.85 / 600,839.31`) | **`2.47 / 1.21`** (R2: `2.47 / 1.21`) |
| `search_partial_utf8` | `61,131.12 / 621,225.60` (R2: `63,660.43 / 678,133.71`) | **`1,414.91 / 21,487.65`** (R2: `10,271.26 / 156,539.11`) |
| `search_empty` | `9,754.88 / 304,474.74` (R2: `9,316.39 / 301,743.68`) | **`2.47 / 1.21`** (R2: `2.47 / 1.21`) |

#### Playwright Click-to-Result Latency on 100k Catalog (3 runs each, `1440×900`, `Mise Retail Group`)

| Search Action | Django samples (ms) | Django median | Rust samples (ms) | Rust median | Ratio |
| --- | --- | ---: | --- | ---: | ---: |
| Exact SKU (`BENCH-050000`) | `855.63, 842.49, 857.01` | `855.63 ms` | **`121.71, 117.85, 103.83`** | **`117.85 ms`** | **7.3×** |
| Exact Barcode (`9900000050000`) | `853.78, 842.49, 839.39` | `842.49 ms` | **`50.20, 67.02, 67.86`** | **`67.02 ms`** | **12.6×** |

### 3. CI Build-Once Docker Image & BuildKit Cache Measurements

| CI Run | Strategy / Cache State | `Build Rust Docker Image` | `Backend (Rust)` | `Backend (Django)` | `Frontend` | `Security` | `E2E & Parity` |
| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |
| `50700706370` (`2c2e7d5`) | Old: rebuild inside E2E | `302s` inside E2E | `~2m` | `~1m45s` | `~45s` | `~35s` | Passed (rebuilt release!) |
| `50782028320` (`453565f`) | Build once + GHA BuildKit (**cold**) | `5m30s` | `2m28s` | `1m42s` | `42s` | `44s` | `2m8s` (caught `price-lists` seed diff) |
| `50862231109` (`c45cd95`) | Build once + GHA BuildKit (**warm**) | **`23s`** (**14.3×**) | `2m20s` | `1m45s` | `46s` | `29s` | `2m7s` (caught `barcode_type` parity gap) |

No binary is copied across incompatible host/container environments — `rust-image` builds the final container image once via BuildKit (`type=gha,mode=max`), uploads it as an artifact, and `e2e` loads the exact image directly.

> **Note:** Earlier unpersisted 3-round × 120-req stdout run (`task-2030`) showed consistent magnitudes (`search_exact_sku` Rust `p50=25.45–29.42 ms`, `search_exact_barcode` Rust `p50=14.25–14.71 ms`, `dashboard_summary` Rust `p50=817.93–1011.66 ms`). Note that `dashboard_summary` on 100k remains ~`830–871 ms` in Rust vs `1783–1873 ms` in Django — combining its multi-pass scans remains a worthwhile future optimization.
