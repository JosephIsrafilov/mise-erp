# Архитектура Mise (Rust-Only Modular Monolith)

**Статус:** актуально для **Sprint 03.5** (`fix/rust-only-cutover`, API `v0.3.5`)  
**Стиль архитектуры:** модульный монолит (Modular Monolith)  
**Зависимость от Odoo и Django:** отсутствует (0 импортов; старый Django удалён из активного дерева в Sprint 03.5 и доступен в Git до `797dc16`).

## 1. Общая схема системы

```mermaid
flowchart LR
  U["Пользователь (браузер)"] --> FE["Angular 22 + Nginx (127.0.0.1:4300)"]
  FE -->|"/api/* proxy"| BE["Rust Axum + Tokio + SQLx (mise-server, 127.0.0.1:8100)"]
  CLI["mise-admin CLI (migrate / seed / verify / transit-exceptions)"] --> DB
  BE --> DB[("PostgreSQL 16 (mise_rust, внутренняя сеть)")]
  BE -.->|"По умолчанию выключен"| AD["integrations/odoo_adapter (read-only)"]
  AD -.->|"Только справочно"| OD["Odoo 19 Baseline (Sprint 01)"]
```

## 2. Структура репозитория

| Каталог | Назначение |
| --- | --- |
| `backend-rust/crates/mise-core/` | Конфигурация, пул PostgreSQL, JWT, проверка Django-совместимых `pbkdf2_sha256` хешей, `rust_decimal` (`q2`/`q4`), аудит (`record_audit_event_tx`), RBAC, tenancy helpers. |
| `backend-rust/crates/mise-modules/` | Доменные модули (`accounts`, `audit`, `catalog`, `inventory`, `profiles`, `purchasing`, `rbac`, `tenancy`). |
| `backend-rust/crates/mise-server/` | HTTP-маршрутизатор Axum (`/api/v1/`), CORS, OpenAPI (`/api/schema/`, `/api/docs/`), graceful shutdown. |
| `backend-rust/crates/mise-admin/` | CLI: `migrate`, `adopt-django-schema`, `seed-demo`, `seed-catalog`, `verify`, `transit-exceptions`, `rebuild-stock`, `bench-seed`. |
| `backend-rust/migrations/` | SQLx-миграции `0001_baseline_schema.sql` .. `0004_inventory_count_snapshots.sql`. |
| `frontend/` | Angular 22 (standalone, zoneless, signals), TypeScript 6.0, Nginx 1.27 Alpine (`AZ/RU/EN`). |
| `infra/compose.rust.yaml` | Единый Compose-стек Mise (не зависит от Odoo). |
| `scripts/` | Автономный API-тест (`test_api_contract_rust.py`) и Playwright E2E (`test_browser_e2e.py`, `test_sprint03_e2e.py`, `test_sprint03_4_e2e.py`). |
| `scripts/archive/` | Исторические скрипты сравнения с Django (последний dual-stack SHA: `797dc16`). |

## 3. Ключевые инварианты целостности

- **Десятичная точность:** деньги и количества — только `rust_decimal` и PostgreSQL `numeric(18,4)`; в Angular — десятичные строки и `BigInt` (`roundDecimalString`).
- **Append-only складской журнал и FIFO:** проведённые `mise_stock_movements` неизменяемы (`409` на `PATCH`/`DELETE`). Списания сохраняют привязку к партиям в `mise_stock_movement_allocations`.
- **Прослеживаемость транзита:** транзитные партии привязаны к `(source_doc_type='stock_transfer', source_doc_id, source_line_id)`; неоднозначные legacy-партии возвращают `409 ambiguous_transit_batches` и диагностируются через `mise-admin transit-exceptions`.
- **Инвентаризация по серверному снимку (`0004`):** перед пересчётом вызывается `POST /api/v1/inventory/counts/snapshot/`. Клиентский `counted_at` / `baseline_movement_version` и отсутствие `snapshot_id` отклоняются (`400`). При проведении проверяются `movement_version` и `on_hand_qty` по всем строкам под блокировкой `FOR UPDATE` (`409 stale_inventory_count` без частичного проведения).
- **Транзакционный аудит:** критические складские, закупочные и (в 04) кассовые операции пишут событие через `record_audit_event_tx(&mut tx, ...)?` в одной транзакции PostgreSQL.
- **Серверный RBAC и изоляция:** сокрытие закупочных цен/себестоимости/прибыли выполняется на сервере (полное удаление ключей без `finance.view_cost`).
- **Двусторонняя сверка `mise-admin verify`:** сверяет `ledger ↔ balances` (qty, value, `movement_version`), активные резервы ↔ `reserved_qty`, слои партий FIFO (`ROUND(remaining_qty * unit_cost, 4)`) и незавершённый транзит.

Подробности миграции, резервного копирования и отката — в [RUST_CUTOVER_AND_ROLLBACK.md](RUST_CUTOVER_AND_ROLLBACK.md).
