# Mise — правила разработки

## Актуальный стек (чистый Rust-only на `main`)

Единственный сервер Mise — **Rust (`backend/`), Cargo workspace, Axum, Tokio, SQLx, PostgreSQL 16**, контракт `/api/v1/` и CLI `mise-admin`. Фронтенд — **Angular 22 + TypeScript 6.0 + Nginx (`frontend/`)**. Оркестрация — корневой **`compose.yaml`**.
Legacy-код Django и Odoo (`addons/`, `config/`, `integrations/`, старый `compose.yaml`, `scripts/*baseline*`, `scripts/archive/`) полностью удалён из активного дерева и доступен только в истории Git. Python используется исключительно в автономных тестах `scripts/test_*.py` (API-контракт и Playwright Chromium E2E, без Django и Odoo).

## Актуальные документы

- `README.md`, `docs/ROADMAP.md`, `docs/ARCHITECTURE.md`
- `docs/SPRINT_05_PLAN.md`, `docs/SPRINT_05_RESULTS.md`
- `docs/SPRINT_03_5_RESULTS.md`, `docs/RUST_CUTOVER_AND_ROLLBACK.md`, `docs/PERFORMANCE_COMPARISON.md`
- `docs/CATALOG_ARCHITECTURE.md`, `docs/INVENTORY_ARCHITECTURE.md`, `docs/FIFO_COSTING.md`

## Последовательность этапов

- **Sprint 01–03.1** — базовый ориентир Odoo, независимое ядро, каталог, FIFO-склад, закупки, CI (завершены; код Odoo/Django в истории Git).
- **Sprint 03.2–03.5** — миграция на Rust (`backend/`), дизайн-система, серверные снимки инвентаризации (`0004`), отказ от Django.
- **Sprint 04** — POS-касса, смены, смешанная оплата, возвраты по партиям FIFO, сводка владельца (`+48 AZN`).
- **Sprint 05** — флагманский терминал донерной `/terminal` (mobile-first PWA, PIN-вход, модификаторы, раздельный чек), тёмный `/kds` без цен (SSE), учёт вертела и техкарт на FIFO (`0006`), Tier-1 аналитика (апселл, антифрод-радар, BCG-матрица, прогноз закупок) и Tier-2 AI-шлюз с заглушками (`MISE_AI_PROVIDER=mock`).

## Правила разработки и безопасности

- Одна платформа для розницы, общепита, услуг и гибридного режима (`business_profile.mode`, 12 шаблонов).
- **Один владелец схемы БД — Rust / SQLx (`backend/migrations/0001..0006`).** Обычный запуск сервера не заполняет рабочую БД демоданными.
- **Точность и безопасность:** деньги и количества — только `rust_decimal` и PostgreSQL `numeric(18,4)` (без `float`). RBAC, изоляция арендаторов/филиалов и сокрытие себестоимости проверяются на сервере. KDS никогда не отдаёт цены/себестоимость. Короткие PIN-коды (`hash_pin_pbkdf2`, `10_000` итераций) защищены привязкой устройства и блокировкой 5 попыток / 60с (`429`); пароли используют `1_000_000` итераций.
- **Тесты без ложных пропусков:** Rust PG-тесты читают `MISE_TEST_DATABASE_URL` — при запуске убедитесь, что тесты реально выполнились против PostgreSQL 16 (а не пропустились за `0.00s`).
- **Локализация:** AZ / RU / EN, валюта AZN (`₼`), символы `ə, ğ, ı, ş` и кириллица.
- **Данные и Git:** никаких секретов, дампов, `.env`, filestore, ключей, `.patch` или `.zip` в Git. Не трогайте пользовательские тома Docker (`mise-core_mise_core_pgdata`, `mise-rust_mise_rust_pgdata`).
- **Честная отчётность:** разделяйте проверенные факты, измерения и заглушки (Tier-2 AI `mock`).
