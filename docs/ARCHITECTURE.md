# Архитектура Mise (Independent Core)

**Статус:** актуально для Спринта 02 (`feat/mise-independent-core`, API `v0.2.0`)  
**Стиль архитектуры:** модульный монолит (Modular Monolith)  
**Зависимость от Odoo:** отсутствует (0 импортов, своя БД PostgreSQL 16, опциональный отключённый read-only адаптер).

## 1. Общая схема системы

```mermaid
flowchart LR
  U["Пользователь (браузер)"] --> FE["Angular 22 + Nginx (127.0.0.1:4200)"]
  FE -->|"/api/* proxy"| BE["Django 5.2 + DRF + Gunicorn (127.0.0.1:8000)"]
  BE --> DB[("PostgreSQL 16 (mise_core, внутренняя сеть)")]
  BE -.->|"НЕ используется (по умолчанию выключен)"| AD["integrations/odoo_adapter (read-only)"]
  AD -.->|"Только при явном включении"| OD["Odoo 19 Baseline (Sprint 01 demo)"]
```

## 2. Структура репозитория

| Каталог | Назначение |
| --- | --- |
| `backend/` | Самостоятельное Django 5.2 LTS + DRF ядро (модульный монолит, миграции, seed, pytest). |
| `frontend/` | Собственный SPA-клиент на Angular 22 + TypeScript 6.0 (бренд Mise, AZ/RU/EN). |
| `infra/` | Docker Compose (`infra/compose.mise.yaml`) для запуска Mise независимо от Odoo. |
| `integrations/odoo_adapter/` | Отключаемый read-only контракт/адаптер к стенду Sprint 01 (без двойной записи). |
| `docs/` | Архитектура, стратегия выхода из Odoo, дорожная карта и отчёты спринтов. |
| `compose.yaml`, `config/`, `addons/`, `scripts/` | Сохранённый стенд Odoo 19 Baseline (Sprint 01) и скрипты проверок. |

## 3. Модули backend (`backend/apps/`)

| Модуль | Ответственность и таблицы |
| --- | --- |
| `apps.common` | Базовая модель `TimeStampedUUIDModel` (`UUID` PK, `created_at`, `updated_at`), `GET /api/v1/health/`. |
| `apps.accounts` | Кастомная модель `User` (`mise_users`, вход по email, `preferred_language`: `ru`/`az`/`en`), JWT login/refresh/logout (с blacklist), `/me/`, смена пароля. |
| `apps.tenancy` | Иерархия арендаторов: `Organization` (`mise_organizations`), `Company` (`mise_companies`), `Branch` (`mise_branches`), `Warehouse` (`mise_warehouses`). Центральные хелперы серверной изоляции в `apps/tenancy/access.py`. |
| `apps.rbac` | `Permission` (`mise_permissions`, 22 разрешения), `Role` (`mise_roles`, 8 системных ролей), `Membership` (`mise_memberships`, явная привязка к организациям/компаниям/филиалам). Эндпоинты `dashboard/summary/`, `finance/metrics/`, `admin/settings/`. |
| `apps.profiles` | `BusinessProfile` (`mise_business_profiles`, 1:1 с `Branch`), `CategoryConfig` (`mise_category_configs`), реестр 4 режимов и 11 отраслевых шаблонов (`templates_registry.py`). |
| `apps.audit` | Append-only `AuditLog` (`mise_audit_logs`) для событий входа/выхода, отказов доступа (`access.denied`), смены настроек, профилей и категорий. Чувствительные ключи (`password`, `token`, `secret`) редактируются автоматически. |

## 4. Мультитенантность и серверная изоляция

- **Модель:** одна БД PostgreSQL 16 с логической изоляцией по `organization_id` → `company_id` → `branch_id` и строгими проверками согласованности в `clean()`/`save()`.
- **Один владелец — несколько компаний и филиалов:** `Membership` поддерживает флаги `all_companies`, `all_branches` и явные списки `companies`/`branches`.
- **Единая точка проверки:** все API-представления используют `get_accessible_*` и `assert_*_access` из `apps/tenancy/access.py`. При попытке обращения к чужой организации или не назначенному филиалу сервер возвращает `403 Forbidden` и фиксирует `access.denied` в `AuditLog`.
- **Фронтенд не является границей безопасности:** скрытие элементов в Angular лишь улучшает UX; фактический запрет выполняется на сервере (вплоть до полного исключения ключей `financial_metrics` из JSON-ответа `dashboard/summary/`).

## 5. Модель RBAC (8 системных ролей)

| Роль (`code`) | Ключевые разрешения | Себестоимость / маржа / прибыль | `admin.settings` | Профиль / категории |
| --- | --- | :---: | :---: | :---: |
| `owner` | Все 22 разрешения в рамках организации | Да | Да | Управление |
| `administrator` | Все 22 разрешения в рамках организации | Да | Да | Управление |
| `manager` | Операции, профили, категории, аудит и финансы своих филиалов | Да | Нет | Управление |
| `cashier` | `branch.view`, `profile.view`, `category.view`, `pos.sell`, `pos.refund` | **Нет (403)** | **Нет (403)** | Только чтение |
| `accountant` | Компании/филиалы, финансы, отчёты, аудит | Да | Нет | Нет |
| `warehouse_manager` | Склады, категории, `finance.view_cost` | Только `cost` | Нет | Просмотр |
| `waiter` | Филиал, профиль, категории, `pos.sell`, `tables.manage` | **Нет (403)** | **Нет (403)** | Только чтение |
| `kitchen_staff` | Филиал, профиль, `kitchen.view` | **Нет (403)** | **Нет (403)** | Нет |

## 6. Профили бизнеса и расширяемый каталог

- **4 базовых режима:** `retail`, `restaurant`, `services`, `hybrid` (поддерживает `enabled_modes`, например `["retail", "services"]`).
- **11 отраслевых шаблонов:** `general_store`, `grocery`, `clothing`, `electronics`, `cosmetics`, `auto_parts`, `tire_shop`, `cafe`, `restaurant`, `beauty_salon`, `repair_service`.
- **Расширяемость без правки кода:** новые категории (например, `home_goods` / «Товары для дома») создаются через `POST /api/v1/profiles/categories/` с мультиязычными названиями (`ru`/`az`/`en`) и JSON-схемой дополнительных атрибутов.

## 7. Архитектура фронтенда (`frontend/`)

- **Технологии:** Angular 22 (standalone-компоненты, signals, `provideZonelessChangeDetection()`), TypeScript 6.0, Nginx 1.27 Alpine (SPA fallback + прокси `/api/` на `mise-backend:8000`).
- **Дизайн-система:** собственная идентичность **Mise** (*Caspian Ledger Modern*) — тёплый нейтральный фон `#F7F5F0`, тёмная навигационная панель `#121923`, изумрудный акцент `#0E7C66`, терракотовый вторичный `#C86428`, шрифты `Space Grotesk` / `IBM Plex Sans` / `IBM Plex Mono`.
- **Локализация AZ/RU/EN:** `@ngx-translate/core` v18 + `@ngx-translate/http-loader` v18 с `useHttpBackend: true` (предотвращает циклическую DI-зависимость с `authInterceptor`). Словари хранятся в `frontend/public/i18n/{az,ru,en}.json`; динамические данные шаблонов/категорий используют JSON-поля `{ru, az, en}`.
- **Сброс состояния сессии:** при выходе `AuthService.clearSession()` вызывает `TenantService.reset()`, очищая сигналы компаний/филиалов в памяти и `localStorage`.

## 8. Переиспользуемые open-source библиотеки и лицензии

| Слой | Библиотека | Версия (фактическая) | Лицензия |
| --- | --- | --- | --- |
| Backend | `Django` | `5.2.20` (LTS) | BSD-3-Clause |
| Backend | `djangorestframework` | `3.15–3.16` | BSD-3-Clause |
| Backend | `djangorestframework-simplejwt` | `5.5+` | MIT |
| Backend | `drf-spectacular` | `0.28–0.29` | BSD-3-Clause |
| Backend | `django-cors-headers` | `4.6+` | MIT |
| Backend | `django-filter` | `24.3–25.x` | BSD-3-Clause |
| Backend | `psycopg[binary]` | `3.2–3.3` | LGPL-3.0 |
| Backend | `gunicorn` / `whitenoise` | `23.x` / `6.8+` | MIT |
| Tests | `pytest` / `pytest-django` | `8.4.2` / `4.14.0` | MIT / BSD-3-Clause |
| Frontend | `@angular/*` | `22.3.x` | MIT |
| Frontend | `@ngx-translate/core` + `http-loader` | `18.2.0` | MIT |
| Frontend | `@lucide/angular` | `1.94.0` | ISC |
| DB | `PostgreSQL` | `16` | PostgreSQL License |

## 9. Подготовка к размещению в Google Cloud (будущий этап)

- Контейнеры уже stateless (`mise-backend` + `mise-frontend`), миграции выполняются в entrypoint, секреты передаются исключительно через переменные окружения.
- Целевой вариант: **Cloud Run** (frontend + backend) и **Cloud SQL for PostgreSQL 16** (либо одна VM Compute Engine для раннего демо). В этом спринте облачные ресурсы **не создавались**.
