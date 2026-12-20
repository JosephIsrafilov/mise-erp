# Mise · Sprint 03.3 · Индекс скриншотов (до / после)

База сравнения «до»: [`../sprint03/`](../sprint03/) (коммит `29f0b77`).  
Новые снимки «после»: эта папка (ветка `feat/mise-design-system`, сняты через [`scripts/capture_sprint03_3_review.py`](../../../scripts/capture_sprint03_3_review.py) на реальном стенде `mise-core` — 57 демо-товаров, без фиктивных данных).

## Пары до / после

| Экран / разрешение | До (`sprint03`) | После (`sprint03-3`) | Что изменилось |
| --- | --- | --- | --- |
| Вход (`1440×900`) | [01_login.png](../sprint03/desktop/01_login.png) | [01_login.png](desktop/01_login.png) | Короткий заголовок, без Odoo/PostgreSQL/`.env`/бейджей; демо-подсказки только при явном `demoMode` |
| Ошибка входа (`1440×900`) | [02_login_validation_error.png](../sprint03/desktop/02_login_validation_error.png) | [02_login_validation_error.png](desktop/02_login_validation_error.png) | Введённый email сохраняется; понятный текст ошибки |
| Сводка владельца (`1440×900`) | [dashboard.png](../sprint03/laptop/dashboard.png) | [03_dashboard_owner.png](desktop/03_dashboard_owner.png) | Стоимость запасов вынесена в основной ряд (`11 995,84 ₼`), убраны 4 пустые ячейки продаж, добавлено «До минимума» и 60/40 |
| Сводка кассира (`1440×900`) | [05_dashboard_cashier.png](../sprint03/desktop/05_dashboard_cashier.png) | [04_dashboard_cashier.png](desktop/04_dashboard_cashier.png) | Убран баннер про RBAC и коды прав; сетка перестроена под доступные действия |
| Каталог (`1440×900`) | [catalog_products.png](../sprint03/laptop/catalog_products.png) | [05_catalog_products.png](desktop/05_catalog_products.png) | Контекст и счётчик строк без «серверной пагинации», меню «Колонки», кнопка «Фильтры» со счётчиком, `stock_scope` |
| Карточка товара (`1440×900`) | [18_product_drawer](../sprint03/laptop/product_card_drawer.png) | [06_product_drawer.png](desktop/06_product_drawer.png) | Чёткое деление: Основное, Цены и остатки, Варианты и штрихкоды, Характеристики |
| Перемещение товара (`1440×900`) | [33_transfer_creation.png](../sprint03/desktop/33_transfer_creation.png) | [07_transfer_creation_picker.png](desktop/07_transfer_creation_picker.png) | Заголовок «Перемещение товара», русские подписи, поиск варианта с реальными остатками без UUID |
| Остатки (`1440×900`) | [27_stock_balances.png](../sprint03/desktop/27_stock_balances.png) | [09_inventory_balances.png](desktop/09_inventory_balances.png) | Локализованные числа (`formatQty`/`formatMoney`), подтверждение списания |
| Заказы поставщикам (`1440×900`) | [39_purchase_orders.png](../sprint03/desktop/39_purchase_orders.png) | [12_purchasing_orders.png](desktop/12_purchasing_orders.png) | Единые шрифты и табличные цифры, выбор варианта через `VariantPicker` |
| Профиль бизнеса (`1024×768`) | [navigation_and_profile.png](../sprint03/tablet/navigation_and_profile.png) | [business_profile.png](tablet/business_profile.png) | Сетка режимов `2 × 2`, режим «Смешанный», предпросмотр изменений, свёрнутая боковая панель `64px` |
| Сводка (`1024×768`) | [dashboard.png](../sprint03/tablet/dashboard.png) | [dashboard.png](tablet/dashboard.png) | Узкое меню `64px` с `title`/`aria-label`, KPI `2 × 2`, без обрезания кнопок |
| Каталог (`1024×768`) | [catalog_products.png](../sprint03/tablet/catalog_products.png) | [catalog_products.png](tablet/catalog_products.png) | Без горизонтальной прокрутки документа |
| Остатки (`1024×768`) | [inventory_balances.png](../sprint03/tablet/inventory_balances.png) | [inventory_balances.png](tablet/inventory_balances.png) | Без горизонтальной прокрутки документа |
| Заказы (`1024×768`) | [purchasing_orders.png](../sprint03/tablet/purchasing_orders.png) | [purchasing_orders.png](tablet/purchasing_orders.png) | Без горизонтальной прокрутки документа |
| Сводка (`390×844`) | [dashboard.png](../sprint03/mobile/dashboard.png) | [dashboard_fold.png](mobile/dashboard_fold.png) / [dashboard_full.png](mobile/dashboard_full.png) | Меню закрыто и не занимает первый экран; в первом окне шапка `56px`, KPI (дефицит и стоимость первыми) и первые позиции |
| Каталог (`390×844`) | [catalog_products.png](../sprint03/mobile/catalog_products.png) | [catalog_products_fold.png](mobile/catalog_products_fold.png) / [catalog_products_full.png](mobile/catalog_products_full.png) | Компактные карточки (цена и количество без боковой прокрутки), единая кнопка «Фильтры» |
| Остатки (`390×844`) | [inventory_balances.png](../sprint03/mobile/inventory_balances.png) | [inventory_balances_fold.png](mobile/inventory_balances_fold.png) / [inventory_balances_full.png](mobile/inventory_balances_full.png) | Компактные карточки с раскрытием деталей по нажатию |
| Заказы (`390×844`) | [purchasing_orders.png](../sprint03/mobile/purchasing_orders.png) | [purchasing_orders_fold.png](mobile/purchasing_orders_fold.png) | Компактные карточки с раскрытием склада и действия |
| Карточка товара (`390×844`) | [product_card_drawer.png](../sprint03/mobile/product_card_drawer.png) | [product_drawer.png](mobile/product_drawer.png) | Полноэкранная форма `100dvh` с закреплённой шапкой и кнопками |

## Дополнительные состояния (Sprint 03.3)

### Desktop (`1440×900` и `1920×1080`)
- [08_transfer_ambiguous_variants.png](desktop/08_transfer_ambiguous_variants.png) — выбор из 4 вариантов `APP-TSH-001` (Enter не выбирает молча первый)
- [10_writeoff_confirm_dialog.png](desktop/10_writeoff_confirm_dialog.png) — диалог подтверждения списания (позиция, склад, количество)
- [11_supplier_drawer.png](desktop/11_supplier_drawer.png) — панель поставщика (контакты, отсрочка, ссылка на заказы без выдуманной задолженности)
- [13_business_profile.png](desktop/13_business_profile.png) — профиль бизнеса с предпросмотром изменений
- [14_empty_search.png](desktop/14_empty_search.png) — пустой результат поиска с действием сброса
- [15_loading_skeleton_delayed.png](desktop/15_loading_skeleton_delayed.png) — состояние загрузки (реальный ответ задержан на `1.2s`)
- [16_validation_error.png](desktop/16_validation_error.png) — ошибки у полей при сохранении пустой карточки товара
- [17_duplicate_sku_warehouses.png](desktop/17_duplicate_sku_warehouses.png) — одинаковые/родственные SKU в контексте остатков
- [18_settings_owner.png](desktop/18_settings_owner.png) — настройки владельца (диагностика прав свёрнута в `details`, у кассира скрыта)
- [19_dashboard_1920.png](desktop/19_dashboard_1920.png) — проверка ширины `1920×1080` (`overflow = 0px`)

### Mobile (`390×844`)
- [login_fold.png](mobile/login_fold.png) — форма входа первой, без дублирования заголовка
- [menu_open.png](mobile/menu_open.png) — открытое боковое меню поверх контента с доступной кнопкой «Выйти»
- [transfer_drawer.png](mobile/transfer_drawer.png) — полноэкранная форма перемещения товара

### Локализация (AZ / EN)
- Вход: [login_az.png](localization/login_az.png), [login_en.png](localization/login_en.png)
- Сводка: [dashboard_az.png](localization/dashboard_az.png), [dashboard_en.png](localization/dashboard_en.png)
- Каталог: [catalog_az.png](localization/catalog_az.png), [catalog_en.png](localization/catalog_en.png)
- Перемещение: [transfer_az.png](localization/transfer_az.png), [transfer_en.png](localization/transfer_en.png)
- Ошибка валидации: [error_az.png](localization/error_az.png), [error_en.png](localization/error_en.png)
