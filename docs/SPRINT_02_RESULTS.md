# Результаты Спринта 02 — Mise Independent Core

> **Историческая справка (Sprint 03.5):** отчёт описывает раннюю реализацию на Django 5.2 (код сохранён в Git до `797dc16`). Актуальный сервер — **Rust (`backend-rust/`)**, см. [SPRINT_03_5_RESULTS.md](SPRINT_03_5_RESULTS.md).

Дата: `2026-12-21`  
Ветка: `feat/mise-independent-core` (от коммита `7642f37`, `feat/odoo-baseline`)  
Связанные документы: [ARCHITECTURE.md](ARCHITECTURE.md), [ODOO_EXIT_STRATEGY.md](ODOO_EXIT_STRATEGY.md), [ROADMAP.md](ROADMAP.md), [BASELINE_RESULTS.md](BASELINE_RESULTS.md)

## 1. Зафиксированные версии стека

| Компонент | Версия / образ |
| --- | --- |
| Backend | `Python 3.12.16` (`python:3.12-slim`), `Django 5.2.20` (LTS), `djangorestframework`, `simplejwt`, `drf-spectacular`, `gunicorn`, `whitenoise` |
| Frontend | `Angular 22.3.4` (zoneless + signals), `TypeScript 6.0`, `@ngx-translate/core 18.2.0`, `@ngx-translate/http-loader 18.2.0`, `@lucide/angular 1.94.0` |
| Сборка / раздача UI | `node:24-alpine` (bundle: `491.95 kB` raw / `109.17 kB` transfer) → `nginx:1.27-alpine` |
| Database | `postgres:16` (`PostgreSQL 16.16`, отдельный том `mise_core_pgdata`) |
| Docker / Compose | `29.3.1` / `v5.1.1` |

## 2. Проверка критериев приёмки

| Критерий | Статус | Фактическое подтверждение |
| --- | --- | --- |
| Mise запускается без контейнера Odoo | **Пройдено** | При остановленных `mise-baseline-odoo-1` и `mise-baseline-db-1` стек `mise-core` стартовал, все 3 контейнера (`mise-db`, `mise-backend`, `mise-frontend`) вышли в `healthy`. `/api/v1/health/` вернул `{"status":"ok","service":"mise-backend","database":"ok","odoo_dependency":false,"version":"0.2.0"}`. |
| Авторизация работает (JWT login/refresh/logout blacklist) | **Пройдено** | `test_auth_login_refresh_me_and_logout_blacklist` + реальный вход в браузере под `owner@mise.az` и `cashier@mise.az`. |
| Владелец переключается между компаниями и филиалами | **Пройдено** | `owner@mise.az` видит 3 компании (`Mise Retail Group`, `Mise Hospitality`, `Mise Studio`) и 4 филиала; проверено переключение в API и через topbar selector в Chrome. |
| Настройки профиля и новые категории сохраняются | **Пройдено** | Обновление `BusinessProfile` (`hybrid`/`electronics`), создание динамической категории `home_goods` («Товары для дома») и обновление настроек пользователя проверены после перезагрузки страницы и после перезапуска контейнеров. |
| Пользователь не получает данные чужой организации | **Пройдено** | `test_owner_switches_own_companies_and_cannot_access_foreign_org`: двусторонние запросы между `Mise Holding` и `Caspian Motors` возвращают `403 Forbidden`. |
| Ограничения ролей проверяются на сервере | **Пройдено** | Все 8 ролей заведены; `cashier@mise.az` видит только `RET-MAIN`, получает `403` на чужие филиалы, `finance/metrics/`, `admin/settings/`, `audit/logs/`, `PATCH profile`, `POST category`; в `dashboard/summary/` ключи `financial_metrics` полностью отсутствуют. |
| Данные сохраняются после перезапуска | **Пройдено** | После `docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env down` (без `-v`) + `up -d` категория `home_goods` и настройки профиля `RET-MAIN` остались без изменений. |
| Существующий Odoo baseline остаётся работоспособным | **Пройдено** | Файлы Sprint 01 не изменялись; `docker compose up -d` + `python scripts/verify_baseline.py` завершился с кодом `0` при одновременно работающем `mise-core` (`8069` vs `4200`/`8000`). |
| Реальный браузерный тест нового интерфейса | **Пройдено** | `scripts/test_browser_e2e.py` (headless Google Chrome через Playwright) прошёл все 8 сценариев с **0 console errors, 0 page errors, 0 HTTP 5xx**; проверены визуальные скриншоты логина, дашборда владельца, профиля бизнеса и дашборда кассира. |

## 3. Сводка автотестов

### Backend (`pytest -v` в контейнере `mise-backend` на PostgreSQL 16)

Команда: `docker compose -p mise-core -f infra/compose.mise.yaml --env-file .env exec -T mise-backend pytest -v`  
Результат: **`11 passed in 16.83s`**
- `tests/test_auth_and_seed.py` (3/3): health, OpenAPI `/api/schema/` и `/api/docs/`, идемпотентность `seed_mise_demo`, JWT login/refresh/logout blacklist, `PATCH /auth/me/`.
- `tests/test_multitenancy_isolation.py` (1/1): двусторонняя изоляция `Mise Holding` ↔ `Caspian Motors` по всем эндпоинтам (`403`).
- `tests/test_profiles_and_categories.py` (2/2): реестр 4 режимов и 11 шаблонов, обновление профиля и динамическое создание `home_goods` с записью в `AuditLog`.
- `tests/test_rbac_permissions.py` (3/3): наличие всех 8 ролей, строгие ограничения кассира (`403` + отсутствие себестоимости/маржи/прибыли), границы менеджера и владельца.
- `tests/test_architecture_independence.py` (2/2): AST-проверка всего `backend/` на отсутствие импортов `odoo`/`odoo_adapter`; проверка выключенного по умолчанию адаптера.

### Идемпотентность `seed_mise_demo` (живой PostgreSQL 16)

Двойной последовательный запуск:
`Mise demo seed complete: perms=22, roles=8, orgs=2, companies=4, branches=5, users=5` (без дублей).

### Отключаемый адаптер (`integrations/odoo_adapter/`)

Проверка на хосте: `OdooReadOnlyAdapter()` стартует с `enabled=False`, бросает `AdapterDisabledError` при вызове `health_check()`, методов двойной записи (`write_sale`/`sync_order`) не содержит.

### Реальный браузерный E2E (Playwright + Google Chrome headless)

Проверены и исправлены в ходе E2E три реальных дефекта:
1. **`NG0200` circular DI в `@ngx-translate/http-loader` v18:** `authInterceptor → AuthService → I18nService → TranslateService → HttpClient`. Исправлено добавлением `useHttpBackend: true` в `provideTranslateHttpLoader`.
2. **Сброс уведомления об успехе в `BusinessProfileComponent`:** `effect()` сбрасывал `toastKey` сразу после `tenant.patchBranchProfileLocal()`. Исправлено проверкой `branch.id === this.lastLoadedBranchId`.
3. **Утечка старого филиала в памяти при смене пользователя (Owner → Cashier):** без перезагрузки страницы дашборд кассира успевал запросить прошлый филиал владельца (сервер верно отвечал `403`). Исправлено добавлением `TenantService.reset()` в `AuthService.clearSession()`.

Финальный прогон `scripts/test_browser_e2e.py`:
`PLAYWRIGHT_E2E_OK: All browser flows passed with zero console/page/5xx errors!`

## 4. Известные ограничения Спринта 02

- Финансовые карточки на дашборде показывают **синтетические демонстрационные показатели** (пока нет реальных таблиц продаж/закупок/складских движений — это объём Спринтов 03–04).
- UI-управление пользователями, приглашениями и ролями (CRUD `Membership`) пока доступно через Django Admin / API и seed; полноценный экран появится в Спринте 05.
- На локальном хосте установлена Node `v24.11.1`, а `@angular/cli@22.3.2` требует `>=24.15.0` — сборка фронтенда выполняется внутри Docker (`node:24-alpine`), без необходимости обновлять Node на хосте.
- `OdooReadOnlyAdapter.fetch_catalog_snapshot()` остаётся заглушкой до явного подключения JSON-2 Bearer токена (разовый импорт справочников).
- **Стенд предназначен только для локальной разработки и демонстрации** (не для реальных продаж и не размещён в Google Cloud).

## 5. Команды запуска

См. обновлённый [README.md](../README.md).
