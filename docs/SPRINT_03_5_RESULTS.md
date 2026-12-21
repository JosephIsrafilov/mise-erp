# Mise — Отчёт выполнения Sprint 03.5 (Rust-Only Cutover)

> **Ветка:** `fix/rust-only-cutover` (база: `feat/mise-design-system` @ `797dc16`)  
> **Последний dual-stack SHA (Django + Rust):** `797dc16` (PR #2) / `6ca46a3` (PR #1)  
> **Статус:** PR открыт для ревью; рабочие тома `mise_core_pgdata`, `mise_rust_pgdata` и стенд Odoo Baseline не затрагивались.

## 1. Дефект №1 — Переход со старой БД (`adopt-django-schema → migrate → verify`)

### Воспроизведение исходной ошибки
На изолированной базе `rs_from_0001` (загружен `0001_baseline_schema.sql`) выполнена команда `mise-admin adopt-django-schema` **без** `mise-admin migrate`, затем `mise-admin verify`:

```text
Adopted Django schema as SQLx migration version=1 (baseline schema) — tables=33, fks=172, indexes=289, checks=533
Error: error returned from database: column b.movement_version does not exist
```

### Проверка трёх путей (изолированный `mise-s035-pg`, PostgreSQL 16)

| Путь | Выполнено | Итог |
| --- | --- | --- |
| **1. Пустая БД (`rs_empty`)** | `migrate` → `seed-demo` × 2 → `seed-catalog` × 2 → `verify` → `transit-exceptions` | `_sqlx_migrations`: `1..4` (`t`), `pg_trgm` установлен, `mise_price_lists = 2`, дублей нет (`perms=28, roles=8, orgs=2, companies=4, branches=5, users=5, products=38, balances=23, suppliers=8`), `VERIFY OK`, `TRANSIT_EXCEPTIONS OK`. |
| **2. Обновление Rust с `0001` (`rs_from_0001`)** | `adopt-django-schema` → `verify` (ожидаемый сбой) → `migrate` × 2 → `verify` → `transit-exceptions` | Повторный `migrate` — no-op, `VERIFY OK`, `TRANSIT_EXCEPTIONS OK`. |
| **3. Перенос с Django (`dj_legacy` → `rs_adopted`)** | Бинарный `pg_dump -Fc -f` + `docker cp` + `pg_restore` → `adopt-django-schema` → `migrate` × 2 → `verify` → `transit-exceptions` | `Django dump = 1,399 ms`, `restore = 2,148 ms`. Все **13/13** сверок совпали: `users=5, orgs=2, companies=4, branches=5, warehouses=6, roles=8, balances=45, batches=46, reservations=1, transfers=1, counts=1, audit_logs=62, fifo_value_sum=19406`. Вход `owner@mise.az` со старым `pbkdf2_sha256` хешем Django: `200 OK`. Все объекты `0002/0003/0004` (`pg_trgm`, `movement_version`, `snapshot_id`, `mise_inventory_count_snapshots`, `idx_batch_source_doc_active`, `idx_bc_comp_lower_code`, `idx_prod_name_trgm`) на месте. |

### Восстановление уже обновлённой Rust-БД (`rs_adopted` → `rs_restored`)
- Бинарный `pg_dump -Fc`: **`515 ms`**, `pg_restore`: **`2,603 ms`**.
- После восстановления: `migrate` (no-op) → `VERIFY OK` → `TRANSIT_EXCEPTIONS OK` (`users=5, products=57, variants=64, batches=46, balances=45, movements=49, suppliers=8, receipts=8`).

Инструкция с проверенными PowerShell-командами (`docker cp` вместо повреждающего бинарные потоки `<`/`>`), описанием всех причин `transit-exceptions` и политикой отката обновлена в [RUST_CUTOVER_AND_ROLLBACK.md](RUST_CUTOVER_AND_ROLLBACK.md).

---

## 2. Дефект №2 — Серверный снимок инвентаризации (`0004_inventory_count_snapshots.sql`)

- Добавлены таблицы `mise_inventory_count_snapshots`, `mise_inventory_count_snapshot_lines` и колонка `mise_inventory_counts.snapshot_id`.
- Новый контракт:
  1. `POST /api/v1/inventory/counts/snapshot/` — фиксирует неизменяемый снимок до физического пересчёта (серверное время `captured_at`, автор, остатки и `movement_version` по зоне).
  2. `POST /api/v1/inventory/counts/` — **требует `snapshot_id`** (`400` при отсутствии), **запрещает** клиентский `counted_at`, `system_qty`, `baseline_movement_version` (`400`).
  3. `POST /api/v1/inventory/counts/{id}/post/` — отклоняет legacy-черновики с `snapshot_id IS NULL` (`409 legacy_draft_no_snapshot`), блокирует все строки под `FOR UPDATE` в порядке `variant_id`, при любом изменении (включая контрольный пример `10:00 → 10:05 −2 → 10:10 ввод 10`, отсутствие строки, `+5/−5`, конфликт в одной строке многострочного документа) возвращает `409 stale_inventory_count` и не проводит **ни одной** строки.
- **Обнаруженный и исправленный баг UI:** в `inventory-ops.component.ts` вызов `this.reload()` после `409 stale_inventory_count` затирал `errorMsg` — исправлено через `reload(preserveError = true)` и подтверждено в Playwright (`test_sprint03_4_e2e.py`).
- **Намеренное расхождение с прежним Django:** Django принимал черновик инвентаризации без `snapshot_id`; старое поведение не возвращалось ради совпадения.

---

## 3. Финальное сравнение перед удалением Django

Выполнено на `dj_legacy` (`:8025`) vs `rs_adopted` (`:8125`) — `--no-mutations`:
- `mutation self-test`: PASS (поймана изменённая 2-я строка).
- `demo-seed price-lists`: **`django=2`, `rust=2`** (пробел Rust-сида закрыт добавлением `retail-azn` и `wholesale-azn`).
- `ALL 8 PARITY CHECKS PASSED (Django vs Rust)`.

---

## 4. Таблица замены прежних Django-тестов и 9 групп паритета

| Прежний источник (удалён из активного дерева; доступен в `797dc16`) | Замена в Rust / автономных тестах |
| --- | --- |
| `test_architecture_independence.py` (AST no-Odoo) | `test_api_contract_rust.py::run_zero_odoo_check` |
| `test_auth_and_seed.py` (login, refresh, logout blacklist, idempotent seeds) | `test_api_contract_rust.py` (группы 2–3), CI double `seed-demo` / `seed-catalog`, `mise-core` `password::tests` |
| `test_multitenancy_isolation.py` | `test_api_contract_rust.py` (группа 4: чужая организация, чужой филиал) |
| `test_rbac_permissions.py` (8 ролей, кассир без себестоимости/аудита) | `test_api_contract_rust.py` (группы 2, 5, 6: рекурсивное удаление cost-ключей) |
| `test_profiles_and_categories.py` (4 режима, 11 шаблонов, категории) | `test_api_contract_rust.py` (группа 5) + `test_browser_e2e.py` |
| `test_section_b_contract.py` (B1/B2/B3/B4, строгая идемпотентность, гонка) | `test_api_contract_rust.py` (группы 6, 7, 9) + `erp_core_pg.rs::strict_idempotency_and_concurrent_same_key_reserve` |
| `test_catalog_inventory_purchasing.py` (FIFO `1600/600`, rebuild, негатив, транзит, инвентаризация, закупки) | `erp_core_pg.rs::fifo_control_example_rebuild_and_negative_guard`, `integrity_pg.rs` (5 PG16-тестов), `test_api_contract_rust.py` (группа 9: `10×` гонка, `PO/GRN`, `TRF/ADJ/HOLD/snapshot-CNT`, аудит) |
| `scripts/test_parity_django_rust.py` (архивирован в `scripts/archive/`) | `scripts/test_api_contract_rust.py` (фиксированные правила учёта + `--self-test-mutation`) |
| `mise-core` unit tests | `q2` rounding, `q4` precision, decimal parser, Django `pbkdf2_sha256` roundtrip (4 теста) |

---

## 5. Результаты локальных проверок 03.5

- `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`: **0 предупреждений**.
- `cargo test --workspace` (PG16 `mise_rust_test`): **11/11 PASS** (`4` `mise-core`, `2` `erp_core_pg`, `5` `integrity_pg`).
- `python scripts/test_api_contract_rust.py`: **ALL 9 CHECKS PASSED** (+ mutation self-test + zero Odoo check).
- `npm --prefix frontend test`: **10/10 PASS**, `tsc --noEmit -p frontend/tsconfig.app.json`: **0 ошибок**.
- `python scripts/test_sprint03_4_e2e.py`: **12/12 шагов PASS**, включая браузерный сценарий устаревшего снимка инвентаризации (`9`, не `11`).
- Удалены: `backend/`, `infra/compose.mise.yaml`. Архивированы: `scripts/archive/{test_parity_django_rust.py,bench_django_vs_rust.py}`.
- CI (`.github/workflows/ci.yml`): исправлены фильтры веток (`main`, `feat/**`, `fix/**`) для зависимых PR, убран Django, добавлены `cargo audit`, двойной `migrate`/`seed`, автономный API-тест и 3 прогона Playwright (`02`, `03`, `03.4/03.5`) на чистом Rust-стеке без Django и Odoo.

## 6. Оставшиеся ограничения
- Реальные устройства iOS/Android, физические сканеры, офлайн-работа, Google Cloud и реальные платежи/e-kassa не проверялись.
- Начальный бандл Angular: `804.94 kB` raw (`146.31 kB` gzip; предупреждение `+54.94 kB` над бюджетом `750 kB`).
- Далее: отдельная ветка `feat/pos-control-shift` (**Sprint 04**).
