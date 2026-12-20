# Optional Odoo Adapter (`integrations/odoo_adapter`)

Этот каталог содержит **необязательный, отключённый по умолчанию** read-only адаптер к стенду Sprint 01 (Odoo 19 Community).

## Архитектурные ограничения

- По умолчанию `MISE_ODOO_ADAPTER_ENABLED=false`. При попытке вызова адаптера выбрасывается `AdapterDisabledError`.
- Ни один модуль в `backend/` или `frontend/` **не импортирует** `odoo` или `integrations.odoo_adapter` (автоматически проверяется тестом `backend/tests/test_architecture_independence.py`).
- Адаптер использует только стандартную библиотеку Python (`urllib`, `json`) и не тянет пакеты Odoo.
- **Запрещена двойная запись:** контракт `ExternalERPAdapter` намеренно не содержит методов записи продаж, платежей или складских движений. Допускаются только проверка доступности и разовый импорт справочников при явном включении.
