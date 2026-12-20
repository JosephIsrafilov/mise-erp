# Архитектура складского учёта (`apps.inventory` и `apps.purchasing`)

**Статус:** реализовано в Спринте 03 (`feat/mise-catalog-inventory`)  
**Модель учёта:** неизменяемый журнал движений (append-only ledger) + материализованный проекционный баланс + партионные слои FIFO.

## 1. Схема потоков данных

```mermaid
flowchart LR
  PO["PurchaseOrder"] --> GRN["GoodsReceipt (partial / full)"]
  GRN -->|"receive_stock()"| B["StockBatch (FIFO layer)"]
  B --> M["StockMovement (immutable)"]
  M --> A["StockMovementBatchAllocation"]
  M --> BAL["StockBalance (FOR UPDATE lock)"]
  RES["StockReservation"] -->|"reserved_qty"| BAL
  TRF["StockTransfer (direct / in_transit)"] -->|"issue FIFO + receive same cost"| M
  ADJ["StockAdjustment (damage / quarantine / write_off)"] --> M
  CNT["InventoryCount (gain / loss)"] --> M
```

## 2. Ключевые принципы надёжности

1. **Неизменяемость журнала:** `StockMovement` и `StockMovementBatchAllocation` запрещают `UPDATE` и `DELETE` на уровне модели (`ValidationError`) и API (`409 Conflict`). Любые исправления оформляются связанным корректирующим или сторнирующим документом (`reversal_of`).
2. **Восстановимость остатков:** `rebuild_stock_balances()` полностью очищает и детерминированно восстанавливает `StockBalance` исключительно из `StockMovement` (`SUM(in) - SUM(out)`) и активных `StockReservation`.
3. **Атомарность и блокировки PostgreSQL:**
   - Каждая операция выполняется внутри `transaction.atomic()`.
   - Строка `StockBalance` блокируется `SELECT ... FOR UPDATE` (через `_lock_or_create_balance()` с savepoint при первой вставке).
   - Документы с nullable FK блокируются через `select_for_update(of=("self",))`, исключая ошибку PostgreSQL `FOR UPDATE cannot be applied to the nullable side of an outer join`.
   - Партии `StockBatch` блокируются в детерминированном порядке FIFO (`received_at, created_at, id`).
4. **Database constraints:** `on_hand_qty >= 0`, `reserved_qty >= 0`, `reserved_qty <= on_hand_qty`, `total_value >= 0`, `initial_qty > 0`, `0 <= remaining_qty <= initial_qty`, уникальные `idempotency_key` (partial unique index).
5. **Контроль повторного проведения:**
   - Повторный вызов `post_goods_receipt` / `post_transfer` / `post_adjustment` / `post_inventory_count` для уже проведённого документа возвращает `409 Conflict`.
   - При передаче совпадающего `idempotency_key` возвращается уже проведённый документ без создания дублирующих партий или движений.
6. **Зоны склада (`StockLocation`):** для каждого `Warehouse` (существующая модель из `apps.tenancy`) автоматически создаются зоны `MAIN`, `QUARANTINE`, `DAMAGED` и `IN_TRANSIT`.

## 3. Закупки (`apps.purchasing`)

- `Supplier` и `SupplierContact` — карточка поставщика и контакты.
- `PurchaseOrder` и `PurchaseOrderLine` — статусы `draft`, `ordered`, `partially_received`, `received`, `cancelled`.
- `GoodsReceipt` и `GoodsReceiptLine` — поддержка частичной и полной приёмки с блокировкой перепоставки (`qty <= ordered_qty - received_qty`) и обновлением статуса PO.
- История закупочных цен (`/api/v1/purchasing/price-history/`) строится напрямую из проведённых `GoodsReceiptLine` (требует `purchasing.view` и `finance.view_cost`) — без дублирующей таблицы.
- Кредиторская задолженность и полноценная бухгалтерия расчётов вынесены в будущий финансовый спринт.

## 4. Серверная изоляция и маскировка себестоимости

- Все запросы проверяют доступ через `assert_company_access`, `assert_branch_access`, `assert_warehouse_access` (выход за пределы своей организации или филиала → `403 Forbidden` + `AuditLog(action='access.denied')`).
- При отсутствии `finance.view_cost` (например, у роли `cashier`) из ответов полностью удаляются `unit_cost`, `total_cost`, `avg_unit_cost`, `total_value`, `remaining_value`, `total_amount`, `subtotal_amount`, `unit_price`, `line_total`.
- Раздел `/api/v1/purchasing/*` полностью закрыт для `cashier`, `waiter`, `kitchen_staff` (`403 Forbidden`).
