# Результаты Спринта 03 — Product Catalog & Inventory Core

> **Историческая справка (Sprint 03.5):** отчёт описывает раннюю реализацию на Django 5.2 (код сохранён в Git до `797dc16`). Актуальный сервер — **Rust (`backend-rust/`)**, см. [SPRINT_03_5_RESULTS.md](SPRINT_03_5_RESULTS.md).

Дата: `2026-12-21`  
Ветка: `feat/mise-catalog-inventory` (от коммита `5f7b2ac`, `feat/mise-independent-core`)  
Связанные документы: [CATALOG_ARCHITECTURE.md](CATALOG_ARCHITECTURE.md), [INVENTORY_ARCHITECTURE.md](INVENTORY_ARCHITECTURE.md), [FIFO_COSTING.md](FIFO_COSTING.md), [ROADMAP.md](ROADMAP.md), [ARCHITECTURE.md](ARCHITECTURE.md), [SPRINT_02_RESULTS.md](SPRINT_02_RESULTS.md)

## 1. Что реализовано

### Backend (`backend/`, Django 5.2 LTS + DRF + PostgreSQL 16, API `v0.3.0`)
- **`apps.catalog`:** 12 моделей (`UnitOfMeasure`, `UnitConversion`, `Brand`, `Category` с иерархией и защитой от циклов, `AttributeDefinition` с типизацией и `min`/`max`/`pattern`/вариантными осями/партионными атрибутами, `Product` для 6 типов позиций: товар/услуга/ингредиент/блюдо/полуфабрикат/комплект, `ProductVariant`, `AttributeValue`, `Barcode`, `PriceList`, `PriceListItem`, `ProductImage`). Поиск, фильтрация, сортировка, серверная пагинация, массовое обновление (`bulk-update`) и архивация.
- **`apps.inventory`:** 12 моделей (`StockLocation` `main`/`quarantine`/`damaged`/`in_transit`, `StockBatch`, неизменяемые `StockMovement` и `StockMovementBatchAllocation`, материализованный `StockBalance`, `StockReservation`, `StockTransfer`/`StockTransferLine`, `StockAdjustment`/`StockAdjustmentLine`, `InventoryCount`/`InventoryCountLine`). Движок FIFO на `Decimal` (`ROUND_HALF_UP`, без `float`), `select_for_update(of=("self",))`, защита от отрицательных остатков, двойного резервирования и повторного проведения (`409 Conflict`), `rebuild_stock_balances()`.
- **`apps.purchasing`:** 6 моделей (`Supplier`, `SupplierContact`, `PurchaseOrder`/`PurchaseOrderLine`, `GoodsReceipt`/`GoodsReceiptLine`). Частичная и полная приёмка, блокировка перепоставки и повторного проведения, история закупочных цен из проведённых `GoodsReceiptLine`.
- **RBAC и изоляция:** добавлены 6 разрешений (`catalog.view`, `catalog.manage`, `inventory.view`, `inventory.manage`, `purchasing.view`, `purchasing.manage`; всего `28` разрешений и `8` системных ролей). Кассир не видит закупочные цены, себестоимость, стоимость склада и раздел закупок (полное исключение ключей из JSON + `403` на `/api/v1/purchasing/*`). Проверка `assert_branch_access` / `assert_warehouse_access` возвращает `403` при обращении к чужой организации/филиалу.
- **Реальные данные на Dashboard:** `DashboardSummaryView` возвращает живые показатели из PostgreSQL (`catalog_products_count`, `low_stock_count`, `low_stock_items`, `recent_receipts`, `recent_movements`, `inventory_value` для ролей с `finance.view_cost`). Выдуманные продажи удалены: `net_sales`, `cost_basis`, `gross_profit`, `gross_margin_percent` явно возвращаются как `null` с `sales_data_available: false` и `is_synthetic_demo_data: false`.
- **Идемпотентный demo seed (`seed_mise_catalog`):** `57` тестовых товаров, `64` варианта, `8` поставщиков, `6` складов, `46` FIFO-партий (включая многослойную партию `LOT-HP-A @ 100 AZN` / `LOT-HP-B @ 120 AZN` и сроки годности), `45` балансов, `49` движений, `8` проведённых приёмок (включая частичную приёмку `PO-TIRE-001`), позиции с низким остатком, перемещение, списание брака, резерв и инвентаризацию.

### Frontend (`frontend/`, Angular 22 + TypeScript 6.0)
- Новая сгруппированная навигация (Каталог, Склад, Закупки — скрывается при отсутствии прав).
- Новые B2B-экраны в стиле Mise (*Caspian Ledger Modern*, ориентиры Linear / Stripe Dashboard / Shopify Admin):
  - Каталог: `/catalog/products` (таблица, фильтры, сортировка, пагинация, массовые действия, боковая панель редактирования с вариантами/штрихкодами/атрибутами), `/catalog/categories`, `/catalog/attributes`, `/catalog/brands`, `/catalog/uoms`, `/catalog/price-lists`.
  - Склад: `/inventory/balances` (остатки + партии FIFO + резервы + быстрое списание/резерв + пересчёт остатков), `/inventory/movements`, `/inventory/receipts`, `/inventory/transfers`, `/inventory/adjustments`, `/inventory/counts`.
  - Закупки: `/purchasing/suppliers`, `/purchasing/orders` (в т. ч. частичная/полная приёмка), `/purchasing/history`.
- Обновлённый `/dashboard` с реальными показателями PostgreSQL и явной пометкой недоступных продаж.
- Полная локализация **AZ / RU / EN** для всех новых разделов.
- Форматирование чисел `DecimalPipe` (`1.2-2` для AZN, `1.0-4` для количеств) и `white-space: nowrap` для числовых колонок и бейджей.

## 2. Найденные и исправленные в ходе разработки ошибки

1. **PostgreSQL `NotSupportedError: FOR UPDATE cannot be applied to the nullable side of an outer join`** — в `post_goods_receipt`, `post_transfer`, `receive_in_transit_transfer`, `post_adjustment`, `post_inventory_count`. Исправлено на `select_for_update(of=("self",))`.
2. **Потенциальное декартово умножение при `Count` + `Sum`** в `ProductListCreateView` / `ProductDetailView`. Заменено на независимые `Subquery`.
3. **Утечка пустого `200 []` вместо `403`** при передаче чужого `branch_id` в `/api/v1/inventory/balances/` (поймано тестом `test_cashier_cost_redaction_and_tenant_isolation`). Исправлено вызовом `assert_branch_access()` в `apps/inventory/views.py` и `apps/purchasing/views.py`.
4. **Несовместимость типов union `Observable`** при сборке Angular 22 в `catalog-refs`, `inventory-ops`, `purchasing`. Типизировано явно.
5. **Ревью скриншотов и регрессии Sprint 02:** исправлен перенос `₼` и бейджей (`white-space: nowrap`), добавлен `DecimalPipe`, растянуты карточки на `/dashboard` у кассира (`auto-fit`), восстановлен заголовок `Operational Overview` в `en.json`.

## 3. Результаты проверок

| Проверка | Команда / способ | Результат |
| --- | --- | --- |
| Автотесты backend на PostgreSQL 16 | `docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env exec -T mise-backend pytest -v` | **`18 passed in 55.33s`** |
| Контрольный пример FIFO (`10@100 + 10@120 − 15`) | `test_fifo_control_example_and_batch_allocations` | `COGS = 1600.0000`, `rem = 5.0000`, `value = 600.0000`, 2 строки `StockMovementBatchAllocation` |
| Конкурентный резерв последней единицы (2 независимые транзакции PG + `Barrier`) | `test_concurrent_reservation_of_last_unit` | Ровно `1 ok` и `1 insufficient`, `reserved=1`, `available=0` |
| Частичная/полная приёмка и защита от повторного проведения | `test_purchasing_partial_full_receipt_and_double_post_protection` | `partially_received → received`, повтор без ключа `409`, перепоставка `400`, идемпотентный ключ `200` |
| Скрытие закупочных цен у кассира и изоляция арендаторов | `test_cashier_cost_redaction_and_tenant_isolation` | 0 закупочных полей у кассира, `403` на `/purchasing/*` и чужие компании/филиалы |
| Независимость от Odoo | `test_architecture_independence.py` | 0 импортов `odoo`/`odoo_adapter` в `backend/` |
| Идемпотентность `seed_mise_catalog` (двойной запуск) | `python manage.py seed_mise_catalog` ×2 | `products=57, variants=64, suppliers=8, batches=46, balances=45, receipts=8` (идентично) |
| Сборка Angular 22 (production) | `docker compose ... up -d --build mise-frontend` | `667.05 kB` raw / `130.37 kB` transfer, 0 ошибок, 0 предупреждений |
| Реальный E2E Sprint 03 (headless Chrome + Playwright) | `python scripts/test_sprint03_e2e.py` | **`SPRINT03_E2E_OK`** (0 console/page/5xx errors) |
| Регрессия E2E Sprint 02 (headless Chrome + Playwright) | `python scripts/test_browser_e2e.py` | **`PLAYWRIGHT_E2E_OK`** (0 console/page/5xx errors) |
| Перезапуск `mise-core` + `rebuild_stock_balances()` | `down` (без `-v`) + `up -d` + rebuild check | **`PERSISTENCE_AND_REBUILD_OK`** (`45` балансов, `19406.3400 == 19406.3400 AZN`) |
| Регрессия Odoo 19 Baseline | `python scripts/verify_baseline.py` | Код выхода `0`, файлы Sprint 01 без изменений |

## 4. Скриншоты интерфейса (`docs/screenshots/sprint03/`)

- `01_dashboard_owner.png` — сводка владельца с реальными данными PostgreSQL и недоступными продажами.
- `02_catalog_products.png` — каталог товаров с фильтрами, поиском и пагинацией.
- `03_product_drawer.png` — боковая панель редактирования товара с вариантами.
- `04_catalog_attributes.png` — динамические типизированные характеристики.
- `05_inventory_balances.png` — складские остатки с зонами `Основной` / `Брак` и резервами.
- `06_inventory_batches.png` — FIFO-партии (`LOT-HP-A`, `LOT-HP-B` и др.).
- `07_inventory_movements.png` — неизменяемый журнал движений с привязкой к партиям.
- `08_inventory_transfers.png` — перемещения между складами.
- `09_purchasing_orders.png` — заказы поставщикам.
- `10_purchasing_history.png` — история закупочных цен.
- `11_dashboard_cashier.png` — сводка кассира (скрыты закупочные цены, оценка склада, закупки и аудит).
- `12_catalog_cashier.png` — каталог глазами кассира (колонка закупочной цены отсутствует).

## 5. Известные ограничения

- В формах создания перемещения, корректировки и инвентаризации (`inventory-ops.component.ts`) пока вводится UUID варианта — выпадающий поиск/селектор SKU по аналогии с PO добавим в следующем спринте при доработке POS/складского UX.
- Полноценные продажи, касса, возвраты, рецептуры блюд, кредиторская задолженность поставщиков, реальные платежи, e-kassa и облачный деплой сознательно вынесены за рамки Спринта 03.
- На хосте Node `v24.11.1`, поэтому продакшен-сборка Angular выполняется в Docker (`node:24-alpine`).
- **Стенд предназначен только для локальной разработки и демонстрации.**
