# Дорожная карта Mise

Исходный продуктовый замысел сохранён в [PLAN_RU.md](PLAN_RU.md). Начиная со **Sprint 03.5**, единственным сервером Mise является **Rust (Axum + Tokio + SQLx + PostgreSQL 16)** + **Angular 22**.

| Спринт | Цель | Статус | Ключевой результат |
| --- | --- | --- | --- |
| **01 · Odoo Baseline** | Проверить сценарии Mise на Odoo 19 Community | **Завершён** (`7642f37`) | Изолированный стенд, контрольная смена `+48 AZN`, аудит доступа ([BASELINE_RESULTS.md](BASELINE_RESULTS.md)). |
| **02 · Independent Core** | Независимый каркас SaaS без Odoo | **Завершён** (`5f7b2ac`) | Modular monolith, мультитенантность, 8 ролей RBAC, 4 режима и 11 шаблонов, Angular 22 UI (AZ/RU/EN). |
| **03 · Catalog & Inventory Core** | Каталог, склад, FIFO и закупки | **Завершён** (`59a39e9`) | Универсальный каталог, append-only FIFO ledger + `FOR UPDATE` + rebuild, закупки. |
| **03.1 · GitHub & Design Review** | Приватный GitHub, CI, аудит UI | **Завершён** (`29f0b77`) | `JosephIsrafilov/mise-erp` (PRIVATE), CI, пакет UI-ревью. |
| **03.2–03.4 · Rust Migration & Design** | Порт на Rust, дизайн-система, фиксы целостности | **В ревью** (`#1`, `#2`) | `backend-rust/`, `mise-admin`, прослеживаемость транзита, транзакционный аудит, `pg_trgm`, `format.ts` / `VariantPicker`. |
| **03.5 · Rust-Only Cutover** | Полный переход на Rust и удаление Django | **В ревью** (`fix/rust-only-cutover`) | `0004` серверные снимки инвентаризации, проверка 3 путей БД и backup/restore, автономные тесты и CI без Django ([SPRINT_03_5_RESULTS.md](SPRINT_03_5_RESULTS.md)). |
| **04 · Retail/Services POS & Control Shift** | Касса, смены, чеки, возвраты и сводка владельца | **Следующая ветка** (`feat/pos-control-shift`) | Открытие/закрытие смен, смешанная корзина и оплата, резервы, идемпотентность, возврат по `StockMovementBatchAllocation`, живая сводка владельца, контрольная смена `+48 AZN`. |
| **05 · Restaurant & Hybrid** | Общепит, зал, столы, рецептуры и кухня | Запланирован | Карта столов, разделение счёта, идентификация официанта, модификаторы, версии техкарт, очередь кухни (KDS). |
| **06 · Payables, Admin UI & Cloud Demo** | Взаиморасчёты, управление ролями и стенд GCP | Запланирован | Кредиторская задолженность, UI пользователей/ролей, тестовый контур Google Cloud, бэкапы RPO/RTO. |
| **07 · Azerbaijan Pilot** | Готовность к реальной точке | Отдельная оценка | e-kassa, банковский эквайринг, офлайн/сверка после обрыва, 10 закрытых смен подряд без необъяснённых расхождений. |
