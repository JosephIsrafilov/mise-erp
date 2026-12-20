# Архитектура товарного каталога (`apps.catalog`)

**Статус:** реализовано в Спринте 03 (`feat/mise-catalog-inventory`)  
**Зависимость от Odoo:** отсутствует.

## 1. Назначение и границы

`apps.catalog` — универсальный мультитенантный каталог Mise для розницы, общепита, услуг и гибридных точек. Размер шин, цвет одежды, модель устройства, вес продуктов и прочие параметры реализуются как **типизированные динамические атрибуты**, а не как отдельные таблицы или ветки кода.

Все сущности каталога принадлежат `(organization, company)` с автоматической синхронизацией и проверкой инвариантов в `clean()`/`save()`.

## 2. Основные модели (`backend/apps/catalog/models.py`)

| Модель | Таблица | Роль и ключевые ограничения |
| --- | --- | --- |
| `UnitOfMeasure` | `mise_uoms` | Единицы измерения (`pcs`, `kg`, `g`, `l`, `srv`, `box`, `set`), точность `0..4`. Уникальность `(company, code)`. |
| `UnitConversion` | `mise_uom_conversions` | Коэффициенты пересчёта (`factor > 0`, `from_uom != to_uom`, точность `Decimal(18,6)`). |
| `Brand` | `mise_brands` | Бренды в разрезе компании. |
| `Category` | `mise_catalog_categories` | Иерархия категорий и подкатегорий (`parent` FK на себя) с защитой от циклов в `clean()`. |
| `AttributeDefinition` | `mise_attribute_definitions` | Метаданные настраиваемых характеристик: `text`, `number`, `decimal`, `select`, `boolean`, `date`, `unit_label`, `options`, `validation_rules` (`min`/`max`/`pattern`/`required`), флаги `is_variant_axis` и `is_batch_level`. |
| `Product` | `mise_products` | Базовая позиция. Типы: `goods`, `service`, `ingredient`, `dish`, `semi_finished`, `bundle`. Для `service` автоматически отключается складской учёт (`track_inventory=False`). Поле `extension_metadata` зарезервировано для рецептур/техкарт и составов комплектов в Спринте 04. |
| `ProductVariant` | `mise_product_variants` | Конкретный SKU-вариант с возможностью переопределения цен и `min_stock_qty`. Простые товары автоматически получают вариант по умолчанию (`is_default=True`) для единообразной работы склада. |
| `AttributeValue` | `mise_attribute_values` | Типизированные значения характеристик на уровне товара или варианта со строгой валидацией по `AttributeDefinition`. |
| `Barcode` | `mise_barcodes` | Несколько штрихкодов на товар/вариант (`ean13`, `ean8`, `upc`, `code128`, `internal`, `qr`). Уникальность `(company, code)`. |
| `PriceList` / `PriceListItem` | `mise_price_lists` / `mise_price_list_items` | Прайс-листы компании или филиала (`AZN`, даты действия, минимальное количество). |
| `ProductImage` | `mise_product_images` | Изображения товаров и вариантов с порядком сортировки и признаком основного фото. |

## 3. API, фильтрация и безопасность

- **Базовый префикс:** `/api/v1/catalog/` (см. OpenAPI `/api/docs/`).
- **Поиск и пагинация:** серверная пагинация (`StandardPagination`, `page_size=20`, макс. `100`), поиск по названию, SKU и штрихкодам; фильтры по типу, категории (включая подкатегории), бренду, архиву; сортировка.
- **Массовые операции:** `POST /api/v1/catalog/products/bulk-update/` (архивация/восстановление, смена категории/бренда, `min_stock_qty`, изменение розничной цены в `%` через `Decimal` + `ROUND_HALF_UP`).
- **Агрегация остатков без декартова умножения:** `stock_on_hand` и `variants_count` считаются отдельными `Subquery`, исключая завышение сумм при нескольких вариантах и складах.
- **Скрытие закупочных цен:** поля `purchase_price` и `effective_purchase_price` **полностью исключаются** из JSON-ответа сервером, если у роли нет `finance.view_cost` (в т. ч. для кассира).
