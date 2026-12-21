# Mise — Отчёт выполнения Sprint 03.4

> **Статус PR:** оба PR остаются **OPEN / NOT merged** (ожидают повторного независимого ревью и отдельного решения владельца). Sprint 04 не начинался. Odoo Baseline не изменялся. Пользовательские тома `mise_core_pgdata` и `mise_rust_pgdata` не затрагивались.

## 1. Стартовые и итоговые SHA / ветки

| Ветка / PR | Стартовый SHA | Итоговый SHA | База | Статус |
| --- | --- | --- | --- | --- |
| PR #1 — `feat/rust-backend-migration` | `87e2f85` | `451ab28` | `main` (`29f0b77`) | OPEN |
| PR #2 — `feat/mise-design-system` | `2c2e7d5` | *(актуализируется перед финальным push)* | `feat/rust-backend-migration` | OPEN |

### Отдельные коммиты на ветке PR #1 (`feat/rust-backend-migration`)
1. `3f6620c` — `fix(integrity): transit batch traceability, stale count versioning, transactional audit, full verify, and batched variant search`
2. `d8be5fb` — `test(parity): unified minimal business fixture and strict full-row Decimal comparator`
3. `ac693ad` — `perf(catalog): add pg_trgm/btree search indexes and rewrite EXISTS to UNION`
4. `453565f` — `ci: isolate Rust PG test DB, build final Docker image once with BuildKit cache`
5. `c45cd95` — `test(parity): separate demo-seed price-lists delta and test price-list CRUD in unified fixture`
6. `451ab28` — `fix(catalog): validate barcode_type enum in Rust to match Django 400 parity`

### Коммиты на ветке PR #2 (`feat/mise-design-system`)
1. `4fbaff2` — `merge: integrate Sprint 03.4 server integrity, parity, search, and CI fixes from PR #1` (`--no-ff`)
2. `ab16712` — `feat(frontend): Sprint 03.4 q2 rounding, batched VariantPicker, stock error guard, single-WH transfer UX, and audit states`
3. `894c5f1` — `merge: sync parity price-list fix from PR #1` (`--no-ff`)
4. `8047711` — `fix(frontend): cancel VariantPicker blur timer and fix dashboard 390/1024/1440 overflow`
5. `--no-ff` merge `451ab28` (`barcode_type` parity fix)
6. Отдельный коммит с `scripts/bench_sprint03_4.py`, `docs/PERFORMANCE_COMPARISON.md`, `docs/design-review/sprint03-4/` (артефакты замеров, скриншоты, отчёт).

---

## 2. Матрица закрытия замечаний (исходный провал → причина → исправление → повторный тест)

### 2.1. Блокирует слияние · Прослеживаемость транзита
- **Исходный провал:** `transfer_receive` выполнял обычный FIFO по `(location_in_transit, variant_id)` без фильтра по конкретному документу/строке перемещения — при приёмке `T2` раньше `T1` забиралась чужая партия `LOT-A` (100 AZN) вместо `LOT-B` (120 AZN).
- **Исправление (`3f6620c`):**
  - Миграция [0002_sprint_03_4_integrity.sql](../../../backend-rust/migrations/0002_sprint_03_4_integrity.sql): частичный индекс `idx_batch_source_doc_active` для активных транзитных партий.
  - [inventory.rs](../../../backend-rust/crates/mise-modules/src/inventory.rs): `receive_stock_with_source_tx` записывает `source_doc_type='stock_transfer'`, `source_doc_id`, `source_line_id`; `issue_transit_batches_tx` выбирает **только** партии конкретной отгрузки и строки; однозначный legacy-fallback допускается только при единственной открытой строке, иначе возвращается `409 ambiguous_transit_batches` без подмены по SKU.
  - Добавлена read-only команда `mise-admin transit-exceptions` ([main.rs](../../../backend-rust/crates/mise-admin/src/main.rs)) для отчёта по неоднозначным открытым транзитным документам.
  - Поддержка `idempotency_key` на `transfer_receive` с проверкой через `mise_audit_logs`.
- **Повторный тест (PG16, `cargo test --workspace` в Docker):**
  - `transit_receive_t2_first_preserves_exact_batch_provenance`
  - `transit_multi_price_line_and_concurrent_receive`
  - `transit_legacy_ambiguous_batch_returns_conflict_not_wrong_sku`
  - Файл: [integrity_pg.rs](../../../backend-rust/crates/mise-modules/tests/integrity_pg.rs) — 5/5 PG16-тестов прошли за `1.56s`.

### 2.2. Блокирует слияние · Устаревшая инвентаризация
- **Исходный провал:** `count_post` сравнивал `counted_qty` с текущим остатком на момент проведения и перезаписывал исходный `system_qty`. Движение `+5` или `+5 / −5` между черновиком и проведением приводило к ложному списанию/искажению истории.
- **Исправление (`3f6620c`):**
  - В `0002_sprint_03_4_integrity.sql` добавлены `mise_stock_balances.movement_version bigint NOT NULL DEFAULT 0`, `mise_inventory_counts.counted_at timestamptz NOT NULL` и `mise_inventory_count_lines.baseline_movement_version bigint NOT NULL DEFAULT 0` (с backfill существующих строк).
  - Момент подсчёта `counted_at` фиксируется при создании черновика (`counts_create`, запрещены отрицательное количество, будущее время `counted_at` и дублирующиеся варианты); исходные `system_qty`, `counted_at`, `created_by_id` сохраняются неизменными.
  - `receive_stock_with_source_tx` и `issue_stock_fifo_tx` атомарно инкрементируют `movement_version`; `rebuild_stock_balances_for_company` восстанавливает `movement_version = COUNT(*)`.
  - `count_post` блокирует балансы в порядке `variant_id`, проверяет `movement_version` до любых мутаций и возвращает `409 stale_inventory_count` при любом изменении (включая отсутствие строки в момент черновика, `+5` и `−5` с прежним итогом и пересекающиеся/одновременные проведения).
- **Повторный тест:** `stale_inventory_count_blocks_receipt_issue_missing_row_and_plus_minus` в [integrity_pg.rs](../../../backend-rust/crates/mise-modules/tests/integrity_pg.rs) — PASS.

### 2.3. Блокирует приёмку интерфейса · Суммы, VariantPicker, перемещение и снимки 390/1024/1440
- **Исходные провалы:**
  1. `format.ts` использовал `slice` вместо `q2` rounding (half away from zero).
  2. `VariantPicker` мог делать до 21 запроса на 10 вариантов; ошибка загрузки остатков превращалась в `0`; при медленном ответе старого склада перезаписывался остаток нового склада; найден дополнительный реальный race в `onBlur()` (`setTimeout(120ms)` закрывал dropdown после повторного фокуса/ввода).
  3. При единственном складе форма перемещения подставляла один и тот же склад в обе колонки.
  4. На визуальной проверке `1024px` таблицы `dashboard` в 2-колоночной сетке обрезались справа; на `390px` блок `Журнал событий` не имел карточного режима; при 8-значной сумме (`71 052 270,84 ₼`) KPI-карточка слегка переполнялась на `1024px`/`390px`.
- **Исправления (`ab16712`, `8047711`, `3f6620c`):**
  - [format.ts](../../../frontend/src/app/core/format.ts): `roundDecimalString` на `BigInt` (`MidpointAwayFromZero`, без двоичного float и без `-0,00`), сохраняя 4 знака в учёте/редактировании.
  - Новый пакетный endpoint `GET /api/v1/catalog/variants/search/` и фильтр `variant_ids` (до 100 UUID) на `GET /api/v1/inventory/balances/` в Rust и Django.
  - [variant-picker.component.ts](../../../frontend/src/app/shared/variant-picker.component.ts): максимум **2 запроса на страницу**, явные статусы `'ok' | 'zero' | 'error' | 'not_tracked' | 'no_warehouse'`, текст `«Остаток не удалось загрузить»` + `Повторить`, блокировка сохранения при `'error'`, `stockSeq` против устаревших ответов склада, отмена `blurTimer` в `onFocus()`/`onQueryChange()`/`ngOnDestroy()`.
  - [inventory-ops.component.ts](../../../frontend/src/app/features/inventory/inventory-ops.component.ts): при единственном складе показывается объяснение, ссылка на `/organization` (по праву `admin.settings`), кнопка `Сохранить` отключена, `dest_warehouse` очищается.
  - [dashboard.component.ts](../../../frontend/src/app/features/dashboard/dashboard.component.ts): состояния `loading` / `error`+`Retry` / `empty` / `table` для `audit-panel` (строго по `audit.view`), карточный список аудита на `<768px`, перестроение split-сетки и KPI на `<=1279px`, пропорция `1.35fr / 1fr` для `.secondary-split`, `overflow-wrap: anywhere` и `clamp` для `.kpi-val`.
  - Паритет i18n (`ru`/`az`/`en`) по всем 7 новым ключам.
- **Повторные тесты:**
  - `npm --prefix frontend test`: **10/10 PASS** (включая `9.9999 → 10.00`, `2.3450 → 2.35`, `−0.0050 → −0.01`, `−0.0001 → 0.00`, `null → —`).
  - `tsc -p frontend/tsconfig.app.json --noEmit`: **0 ошибок**.
  - Playwright [test_sprint03_4_e2e.py](../../../scripts/test_sprint03_4_e2e.py): **11/11 PASS** (в т.ч. `>50` вариантов при `<=2` запроса/страница, два одинаковых названия без тихого `Enter`, точный штрихкод, недоступный сервис остатков + блокировка сохранения + `Повторить`, медленный ответ `WH1=11` отброшен после `WH2=3`, единственный склад + ссылка `/organization`, одинаковая сумма `RET-MAIN` на `390`/`1024`/`1440`, отсутствие `audit-panel` у кассира).
- **Сравнимые скриншоты (`Mise Retail Group` / `Флагманский магазин` / `Owner`):**
  - [dashboard_1440_ret_main.png](dashboard_1440_ret_main.png)
  - [dashboard_1024_ret_main.png](dashboard_1024_ret_main.png)
  - [dashboard_390_ret_main.png](dashboard_390_ret_main.png)
  - [picker_stock_error_1440.png](picker_stock_error_1440.png)
  - [transfer_single_wh_1440.png](transfer_single_wh_1440.png)

### 2.4. Надёжность записи, аудит, `verify` и доказательство паритета
- **Исходный провал №1 (критический баг аудита в Rust):** `mise_audit_logs` не имеет колонки `updated_at`, а `audit.rs` пытался вставлять `updated_at` и молча игнорировал ошибку через `let _ = record_audit_event(...)` — 100% аудит-событий Rust терялись.
  - **Исправление (`3f6620c`):** удалена колонка `updated_at`, добавлена `record_audit_event_tx(&mut tx, ...) -> AppResult<()>` и вызвана с `?` до `tx.commit()` во всех критических операциях `inventory.rs` и `purchasing.rs`.
  - **Повторный тест:** `transactional_audit_rolls_back_inventory_and_checks_permissions` в [integrity_pg.rs](../../../backend-rust/crates/mise-modules/tests/integrity_pg.rs) (искусственный отказ записи аудита откатывает складскую операцию целиком) + проверка персистентного аудита в `test_parity_django_rust.py` и в браузере (заполненная таблица, ошибка+`Retry`, скрытие без `audit.view`).
- **Исходный провал №2 (ловушка `compare_len=False` и пропуск `barcode_type`):**
  - CI run `50782028320` выявил ранее скрытое расхождение demo-seed `price-lists` (`django=2`, `rust=0`). Исправлено в `c45cd95` — расхождение demo-seed логируется отдельно, а паритет CRUD прайс-листов проверяется в единой фикстуре (`PL-PFX-{tag}`).
  - CI run `50862231109` выявил реальный пробел валидации в Rust: Django вернул `400` на `"barcode_type": "custom"`, тогда как Rust принимал произвольную строку. Исправлено в `451ab28` (валидация по `BarcodeType.choices` + негативная проверка `400` на обоих серверах).
  - **Исправление компаратора (`d8be5fb`):** удалён `compare_len=False`, добавлены `assert_rows_parity` (полное множество строк по устойчивому ключу + `Decimal`), `run_self_test_mutation` (`--self-test-mutation` подтверждает падение при изменённой 2-й строке), единая фикстура (`PAR-FIFO`, barcode, `variants/search`, `balances/?variant_ids`, `TRF-PFX`, `ADJ-PFX`, `HOLD-PFX`, `CNT-PFX`, `10×` конкурентный резерв, `PO/GRN` частичная/превышенная приёмка, `PL-PFX`).
- **Исходный провал №3 (узкая сверка `mise-admin verify`):**
  - **Исправление (`3f6620c`):** двусторонняя проверка `ledger ↔ balances` (qty, value, `movement_version`), активных резервов ↔ `reserved_qty`, партий FIFO (`remaining_qty` и `ROUND(remaining_qty * unit_cost, 4)` vs `total_value`) и незавершённого транзита.
  - **Негативные доказательства (на одноразовой БД):** порча `total_value + 1` при верном `on_hand_qty` → `INVARIANT VIOLATION: 1 ledger rows drift...`; лишний ненулевой баланс (qty 7 без движений) → `INVARIANT VIOLATION: 1 StockBalance rows drift...`; чистый seed → `VERIFY OK` + `TRANSIT_EXCEPTIONS OK`.
- **Rust unit/integration тесты:** `4/4` unit-теста (`mise-core`: `decimal` + `password`) и `5/5` PG16-интеграционных теста (`integrity_pg.rs`) зелёные; `cargo fmt --check` и `cargo clippy --workspace --all-targets -- -D warnings` — 0 замечаний.

### 2.5. Производительность и CI (отдельные коммиты `ac693ad`, `453565f`)
- Подробные таблицы `EXPLAIN (ANALYZE, BUFFERS)`, холодного/тёплого кэша BuildKit (`5m30s` → **`23s`**, `14.3×`), чередующегося 100k-бенчмарка (`p50/p95/p99`, `RPS`, `pg_stat_database` delta, RAM/CPU), браузерных замеров click-to-result (`855.63 → 117.85 ms` SKU, `842.49 → 67.02 ms` barcode) и полной команды находятся в [PERFORMANCE_COMPARISON.md](../../PERFORMANCE_COMPARISON.md) и [bench_100k_raw.json](bench_100k_raw.json).

---

## 3. Статус CI

| Run | Ветка / Коммит | Назначение / Кэш | Итог |
| --- | --- | --- | --- |
| `50782028320` | PR #1 `453565f` | Холодный BuildKit (`5m30s`) | 5/6 (выявлен `price-lists` demo-seed diff) |
| `50862231109` | PR #1 `c45cd95` | Тёплый BuildKit (`23s`) | 5/6 (выявлен пробел `barcode_type` в Rust) |
| `50868304640` | PR #1 `451ab28` | Финальный PR #1 | *(обновляется после завершения)* |
| *(pending)* | PR #2 `HEAD` | Финальный PR #2 | *(обновляется после push)* |

---

## 4. Оставшиеся риски и ограничения

1. **Начальный бандл Angular:** `801.99 kB` raw (`145.81 kB` gzip), предупреждение бюджета `+51.99 kB` относительно лимита `750 kB` (не блокирует сборку; вынесение маршрутов в lazy chunks остаётся отдельной задачей).
2. **`dashboard_summary` на `100k` товаров:** Rust `830–871 ms` vs Django `1783–1873 ms` (`~2.1–2.2×` быстрее), но многопроходные SQL-агрегации можно дополнительно объединить в один запрос.
3. **Разница demo-seed `price-lists` (`django=2`, `rust=0`):** явно зафиксирована в логе `test_parity_django_rust.py`, CRUD-паритет доказан через единую фикстуру `PL-PFX-{tag}`.
4. **Django как эталон/откат:** алгоритмы транзита и инвентаризации в Django намеренно не переписывались (Django сохранён как резервный эталон, при переключении владельцем БД остаётся один движок).
5. **Не проверено физически:** реальные мобильные устройства iOS/Android, сканеры штрихкодов, автономная работа без сети, восстановление бэкапов с измерением RPO/RTO, тестовый контур Google Cloud.
6. **Следующий шаг после повторного ревью и разрешения владельца:** сначала интегрировать PR #1 в `main` с сохранением истории, сменить базу PR #2 на `main`, заново прогнать CI и только потом приступать к **Sprint 04** (POS-касса и контрольная смена `+48 AZN`).
