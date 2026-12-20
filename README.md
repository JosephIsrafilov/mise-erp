# Mise

Самостоятельная универсальная ERP/POS-платформа для розницы, общепита и услуг. Начиная со **Спринта 02**, ядро **Mise Independent Core** развивается независимо на стеке **Django 5.2 LTS + DRF + Angular 22 + PostgreSQL 16** (модульный монолит без зависимости от Odoo). Стенд **Odoo 19 Community (Sprint 01)** полностью сохранён как эталонное демо и источник проверенных сценариев.

> **Статус:** завершены [Спринт 01 (Odoo Baseline)](docs/BASELINE_RESULTS.md), [Спринт 02 (Mise Independent Core)](docs/SPRINT_02_RESULTS.md) и [Спринт 03 (Product Catalog & Inventory Core)](docs/SPRINT_03_RESULTS.md). **Стенды предназначены для локальной разработки и демонстрации — не для реальных продаж.**

## Требования

- Docker Desktop / Docker Engine с Compose v2+ (проверено на `29.3.1` / `v5.1.1`).
- Python 3.10+ (для скриптов проверок; проверено на `3.12.7`).
- Свободные локальные порты: `127.0.0.1:4200` (Mise UI), `127.0.0.1:8000` (Mise API), и опционально `127.0.0.1:8069` (Sprint 01 Odoo Baseline).

## Запуск Mise Independent Core (основная платформа, без Odoo)

1. Скопируйте шаблон окружения и заполните пароли (файл `.env` исключён из Git):

   ```powershell
   Copy-Item .env.example .env   # PowerShell (Windows)
   # cp .env.example .env        # Bash (Linux/macOS)
   ```

   Обязательные переменные в `.env` для `mise-core`:
   - `MISE_SECRET_KEY`, `MISE_DB_PASSWORD`
   - `MISE_DEMO_OWNER_PASSWORD`, `MISE_DEMO_MANAGER_PASSWORD`, `MISE_DEMO_CASHIER_PASSWORD`, `MISE_DEMO_ACCOUNTANT_PASSWORD`, `MISE_DEMO_OTHER_ORG_PASSWORD`

2. Соберите и запустите стек (используйте `-p mise-core`, чтобы не пересекаться со стендом Odoo):

   ```bash
   docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env up -d --build
   ```

   Backend автоматически применяет миграции Django и идемпотентно запускает `seed_mise_demo` и `seed_mise_catalog` (57 тестовых товаров, 8 поставщиков, несколько складов, FIFO-партии и позиции с низким остатком), если `MISE_AUTO_SEED=true`.

3. Откройте в браузере:
   - **Веб-интерфейс Mise (Angular 22):** `http://127.0.0.1:4200`
   - **Интерактивная документация API (Swagger / OpenAPI):** `http://127.0.0.1:8000/api/docs/`
   - **ReDoc / OpenAPI JSON:** `http://127.0.0.1:8000/api/redoc/`, `http://127.0.0.1:8000/api/schema/`
   - **Healthcheck API:** `http://127.0.0.1:8000/api/v1/health/`

   PostgreSQL (`mise_core`) остаётся строго внутри сети Docker Compose и не публикуется наружу.

   Демо-пользователи (пароли берутся из вашего локального `.env`):
   - `owner@mise.az` — **Владелец** (`Mise Holding`: 3 компании, 4 филиала, финансы, админ-настройки)
   - `manager@mise.az` — **Управляющий** (только филиалы `Mise Retail Group`, без админ-настроек)
   - `cashier@mise.az` — **Кассир** (только «Флагманский магазин», **без** себестоимости/маржи/прибыли/админ-настроек)
   - `accountant@mise.az` — **Бухгалтер** (`Mise Holding`, финансы и аудит)
   - `other@caspian.az` — **Владелец** отдельной организации `Caspian Motors` (проверка мультитенантной изоляции)

### Остановка, перезапуск и полный сброс `mise-core`

```bash
# Обычный перезапуск (сохраняет PostgreSQL том mise_core_pgdata)
docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env down
docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env up -d

# Полный сброс тестовой БД (УДАЛЯЕТ том mise_core_pgdata!)
docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env down -v
```

### Автопроверки Mise Independent Core

```bash
# Unit / integration / isolation / RBAC / zero-Odoo-import тесты на PostgreSQL 16
docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env exec -T mise-backend pytest -v

# Повторный запуск seed (идемпотентность)
docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env exec -T mise-backend python manage.py seed_mise_demo
docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env exec -T mise-backend python manage.py seed_mise_catalog

# Реальные браузерные E2E-тесты (Playwright + headless Chrome)
python scripts/test_browser_e2e.py --base-url http://127.0.0.1:4200
python scripts/test_sprint03_e2e.py --base-url http://127.0.0.1:4200
```

## Сохранённый стенд Sprint 01 — Odoo 19 Baseline (опционально)

Исходный стенд Odoo 19 Community сохранён без изменений и может запускаться параллельно с `mise-core` (`127.0.0.1:8069`):

```bash
# Запуск и инициализация (использует переменные ODOO_* / POSTGRES_* из .env)
python scripts/bootstrap.py

# Автопроверка основного стенда (без изменения заказов)
python scripts/verify_baseline.py

# Одноразовый прогон контрольной смены +48 AZN и перезапуска
python scripts/verify_baseline.py --full-disposable
```

## Структура проекта

| Путь | Назначение |
| --- | --- |
| `backend/` | Django 5.2 LTS + DRF модульный монолит (`common`, `accounts`, `tenancy`, `rbac`, `profiles`, `audit`, `catalog`, `inventory`, `purchasing`) и pytest-набор. |
| `frontend/` | Собственный SPA-клиент на Angular 22 + TypeScript 6.0 с локализацией `AZ / RU / EN`. |
| `infra/compose.mise.yaml` | Независимый Docker Compose стек (`mise-db`, `mise-backend`, `mise-frontend`). |
| `integrations/odoo_adapter/` | Опциональный, выключенный по умолчанию read-only адаптер к Odoo (без двойной записи). |
| `compose.yaml`, `config/`, `addons/`, `scripts/` | Сохранённый стенд Sprint 01 (Odoo 19 Baseline) и скрипты проверок. |

## Документация

- [docs/SPRINT_03_RESULTS.md](docs/SPRINT_03_RESULTS.md) — отчёт о приёмке, тестах, конкурентной блокировке, скриншотах и ограничениях Спринта 03.
- [docs/CATALOG_ARCHITECTURE.md](docs/CATALOG_ARCHITECTURE.md) — архитектура универсального каталога и динамических атрибутов.
- [docs/INVENTORY_ARCHITECTURE.md](docs/INVENTORY_ARCHITECTURE.md) — неизменяемый журнал движений, блокировки, закупки и изоляция.
- [docs/FIFO_COSTING.md](docs/FIFO_COSTING.md) — методика FIFO-себестоимости и контрольный пример (`1600 / 600 AZN`).
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — архитектура модульного монолита, RBAC, мультитенантность, библиотеки и лицензии.
- [docs/ODOO_EXIT_STRATEGY.md](docs/ODOO_EXIT_STRATEGY.md) — стратегия независимости от Odoo и правила границ.
- [docs/SPRINT_02_RESULTS.md](docs/SPRINT_02_RESULTS.md) — отчёт о приёмке, тестах, браузерном E2E и ограничениях Спринта 02.
- [docs/ROADMAP.md](docs/ROADMAP.md) — актуальная дорожная карта после смены стратегии.
- [docs/BASELINE_RESULTS.md](docs/BASELINE_RESULTS.md) — результаты проверки Odoo 19 Community (Спринт 01).
- [docs/PLAN_RU.md](docs/PLAN_RU.md) ([PDF](docs/ERP_Master_Plan_RU.pdf)) — исходный продуктовый план.
