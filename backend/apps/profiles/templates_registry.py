"""Declarative registry of Mise's 4 business modes and 11 extensible industry templates."""

from __future__ import annotations

BUSINESS_MODES = [
    {
        "code": "retail",
        "labels": {"ru": "Розница", "az": "Pərakəndə", "en": "Retail"},
        "description": {
            "ru": "Поиск, штрихкоды, варианты, остатки и возвраты по чеку",
            "az": "Axtarış, ştrix-kodlar, variantlar, qalıqlar və çek üzrə qaytarma",
            "en": "Search, barcodes, variants, stock tracking, and receipt returns",
        },
    },
    {
        "code": "restaurant",
        "labels": {"ru": "Общепит", "az": "Restoran və Kafe", "en": "Restaurant"},
        "description": {
            "ru": "Столы, зал, состав заказа, модификаторы и кухня",
            "az": "Masalar, zal, sifariş tərkibi, modifikatorlar və mətbəx",
            "en": "Tables, floor plan, order modifiers, and kitchen workflow",
        },
    },
    {
        "code": "services",
        "labels": {"ru": "Услуги", "az": "Xidmətlər", "en": "Services"},
        "description": {
            "ru": "Работы без списания склада, мастера, запись и ресурсы",
            "az": "Anbar silinməsi olmadan işlər, ustalar, yazı və resurslar",
            "en": "Non-stock services, staff assignment, scheduling, and resources",
        },
    },
    {
        "code": "hybrid",
        "labels": {"ru": "Гибрид", "az": "Hibrid", "en": "Hybrid"},
        "description": {
            "ru": "Товары, блюда и услуги в одном чеке и единой смене",
            "az": "Mallar, yeməklər və xidmətlər tək çekdə və vahid növbədə",
            "en": "Combine retail goods, dining, and services in one operation",
        },
    },
]

INDUSTRY_TEMPLATES: dict[str, dict[str, object]] = {
    "general_store": {
        "code": "general_store",
        "recommended_mode": "retail",
        "enabled_modes": ["retail"],
        "labels": {"ru": "Универсальный магазин", "az": "Universal mağaza", "en": "General Store"},
        "feature_flags": {"barcodes": True, "variants": False, "tables": False, "appointments": False, "serial_numbers": False, "expiry_dates": False},
        "attributes": [
            {"key": "sku", "label": {"ru": "Артикул", "az": "Artikul", "en": "SKU"}, "type": "text"},
            {"key": "brand", "label": {"ru": "Бренд", "az": "Brend", "en": "Brand"}, "type": "text"},
        ],
        "default_categories": [
            {"code": "general_goods", "name_i18n": {"ru": "Основные товары", "az": "Əsas mallar", "en": "General Goods"}},
        ],
    },
    "grocery": {
        "code": "grocery",
        "recommended_mode": "retail",
        "enabled_modes": ["retail"],
        "labels": {"ru": "Продуктовый магазин", "az": "Ərzaq mağazası", "en": "Grocery"},
        "feature_flags": {"barcodes": True, "variants": False, "tables": False, "appointments": False, "serial_numbers": False, "expiry_dates": True},
        "attributes": [
            {"key": "unit", "label": {"ru": "Единица", "az": "Ölçü vahidi", "en": "Unit"}, "type": "select"},
            {"key": "expiry_date", "label": {"ru": "Срок годности", "az": "Yararlılıq müddəti", "en": "Expiry Date"}, "type": "date"},
        ],
        "default_categories": [
            {"code": "fresh_food", "name_i18n": {"ru": "Свежие продукты", "az": "Təzə məhsullar", "en": "Fresh Food"}},
            {"code": "beverages", "name_i18n": {"ru": "Напитки", "az": "İçkilər", "en": "Beverages"}},
        ],
    },
    "clothing": {
        "code": "clothing",
        "recommended_mode": "retail",
        "enabled_modes": ["retail"],
        "labels": {"ru": "Одежда и обувь", "az": "Geyim və ayaqqabı", "en": "Clothing"},
        "feature_flags": {"barcodes": True, "variants": True, "tables": False, "appointments": False, "serial_numbers": False, "expiry_dates": False},
        "attributes": [
            {"key": "size", "label": {"ru": "Размер", "az": "Ölçü", "en": "Size"}, "type": "select"},
            {"key": "color", "label": {"ru": "Цвет", "az": "Rəng", "en": "Color"}, "type": "text"},
            {"key": "season", "label": {"ru": "Сезон", "az": "Mövsüm", "en": "Season"}, "type": "select"},
        ],
        "default_categories": [
            {"code": "apparel", "name_i18n": {"ru": "Одежда", "az": "Geyim", "en": "Apparel"}},
            {"code": "footwear", "name_i18n": {"ru": "Обувь", "az": "Ayaqqabı", "en": "Footwear"}},
        ],
    },
    "electronics": {
        "code": "electronics",
        "recommended_mode": "retail",
        "enabled_modes": ["retail"],
        "labels": {"ru": "Электроника", "az": "Elektronika", "en": "Electronics"},
        "feature_flags": {"barcodes": True, "variants": True, "tables": False, "appointments": False, "serial_numbers": True, "expiry_dates": False},
        "attributes": [
            {"key": "brand", "label": {"ru": "Бренд", "az": "Brend", "en": "Brand"}, "type": "text"},
            {"key": "model", "label": {"ru": "Модель", "az": "Model", "en": "Model"}, "type": "text"},
            {"key": "storage", "label": {"ru": "Память", "az": "Yaddaş", "en": "Storage"}, "type": "select"},
            {"key": "warranty_months", "label": {"ru": "Гарантия (мес.)", "az": "Zəmanət (ay)", "en": "Warranty (mo)"}, "type": "number"},
        ],
        "default_categories": [
            {"code": "audio", "name_i18n": {"ru": "Аудио и наушники", "az": "Audio və qulaqlıqlar", "en": "Audio"}},
            {"code": "devices", "name_i18n": {"ru": "Устройства", "az": "Cihazlar", "en": "Devices"}},
        ],
    },
    "cosmetics": {
        "code": "cosmetics",
        "recommended_mode": "retail",
        "enabled_modes": ["retail"],
        "labels": {"ru": "Косметика", "az": "Kosmetika", "en": "Cosmetics"},
        "feature_flags": {"barcodes": True, "variants": True, "tables": False, "appointments": False, "serial_numbers": False, "expiry_dates": True},
        "attributes": [
            {"key": "volume", "label": {"ru": "Объём", "az": "Həcm", "en": "Volume"}, "type": "text"},
            {"key": "shade", "label": {"ru": "Оттенок", "az": "Çalar", "en": "Shade"}, "type": "text"},
            {"key": "batch", "label": {"ru": "Серия / партия", "az": "Partiya", "en": "Batch"}, "type": "text"},
        ],
        "default_categories": [
            {"code": "skincare", "name_i18n": {"ru": "Уход за кожей", "az": "Dəri baxımı", "en": "Skincare"}},
            {"code": "makeup", "name_i18n": {"ru": "Макияж", "az": "Makiyaj", "en": "Makeup"}},
        ],
    },
    "auto_parts": {
        "code": "auto_parts",
        "recommended_mode": "retail",
        "enabled_modes": ["retail"],
        "labels": {"ru": "Автозапчасти", "az": "Avto ehtiyat hissələri", "en": "Auto Parts"},
        "feature_flags": {"barcodes": True, "variants": True, "tables": False, "appointments": False, "serial_numbers": False, "expiry_dates": False},
        "attributes": [
            {"key": "oem_code", "label": {"ru": "OEM-код", "az": "OEM kodu", "en": "OEM Code"}, "type": "text"},
            {"key": "brand", "label": {"ru": "Бренд", "az": "Brend", "en": "Brand"}, "type": "text"},
            {"key": "fitment", "label": {"ru": "Совместимость", "az": "Uyğunluq", "en": "Fitment"}, "type": "text"},
        ],
        "default_categories": [
            {"code": "auto_parts", "name_i18n": {"ru": "Запчасти", "az": "Ehtiyat hissələri", "en": "Parts"}},
            {"code": "fluids", "name_i18n": {"ru": "Масла и жидкости", "az": "Yağlar və mayelər", "en": "Fluids"}},
        ],
    },
    "tire_shop": {
        "code": "tire_shop",
        "recommended_mode": "hybrid",
        "enabled_modes": ["retail", "services"],
        "labels": {"ru": "Магазин шин и монтаж", "az": "Təkər mağazası və montaj", "en": "Tire Shop"},
        "feature_flags": {"barcodes": True, "variants": True, "tables": False, "appointments": True, "serial_numbers": False, "expiry_dates": False},
        "attributes": [
            {"key": "tire_size", "label": {"ru": "Размер шины", "az": "Təkər ölçüsü", "en": "Tire Size"}, "type": "text"},
            {"key": "season", "label": {"ru": "Сезон", "az": "Mövsüm", "en": "Season"}, "type": "select"},
            {"key": "load_speed_index", "label": {"ru": "Индекс нагрузки/скорости", "az": "Yük/sürət indeksi", "en": "Load/Speed Index"}, "type": "text"},
        ],
        "default_categories": [
            {"code": "tires", "name_i18n": {"ru": "Шины", "az": "Təkərlər", "en": "Tires"}},
            {"code": "tire_services", "name_i18n": {"ru": "Шиномонтаж", "az": "Təkər montajı", "en": "Tire Mounting"}},
        ],
    },
    "cafe": {
        "code": "cafe",
        "recommended_mode": "restaurant",
        "enabled_modes": ["restaurant"],
        "labels": {"ru": "Кофейня / Кафе", "az": "Kafe / Qəhvəxana", "en": "Cafe"},
        "feature_flags": {"barcodes": False, "variants": True, "tables": True, "appointments": False, "serial_numbers": False, "expiry_dates": False},
        "attributes": [
            {"key": "volume_ml", "label": {"ru": "Объём (мл)", "az": "Həcm (ml)", "en": "Volume (ml)"}, "type": "select"},
            {"key": "milk_type", "label": {"ru": "Молоко", "az": "Süd növü", "en": "Milk"}, "type": "select"},
        ],
        "default_categories": [
            {"code": "coffee", "name_i18n": {"ru": "Кофе и чай", "az": "Qəhvə və çay", "en": "Coffee & Tea"}},
            {"code": "pastry", "name_i18n": {"ru": "Выпечка", "az": "Şirniyyat", "en": "Pastry"}},
        ],
    },
    "restaurant": {
        "code": "restaurant",
        "recommended_mode": "restaurant",
        "enabled_modes": ["restaurant"],
        "labels": {"ru": "Ресторан", "az": "Restoran", "en": "Restaurant"},
        "feature_flags": {"barcodes": False, "variants": True, "tables": True, "appointments": True, "serial_numbers": False, "expiry_dates": False},
        "attributes": [
            {"key": "kitchen_station", "label": {"ru": "Цех кухни", "az": "Mətbəx bölməsi", "en": "Kitchen Station"}, "type": "select"},
            {"key": "modifiers", "label": {"ru": "Модификаторы", "az": "Modifikatorlar", "en": "Modifiers"}, "type": "text"},
        ],
        "default_categories": [
            {"code": "mains", "name_i18n": {"ru": "Горячие блюда", "az": "İsti yeməklər", "en": "Mains"}},
            {"code": "drinks", "name_i18n": {"ru": "Напитки", "az": "İçkilər", "en": "Drinks"}},
        ],
    },
    "beauty_salon": {
        "code": "beauty_salon",
        "recommended_mode": "hybrid",
        "enabled_modes": ["services", "retail"],
        "labels": {"ru": "Салон красоты", "az": "Gözəllik salonu", "en": "Beauty Salon"},
        "feature_flags": {"barcodes": True, "variants": False, "tables": False, "appointments": True, "serial_numbers": False, "expiry_dates": True},
        "attributes": [
            {"key": "duration_min", "label": {"ru": "Длительность (мин.)", "az": "Müddət (dəq.)", "en": "Duration (min)"}, "type": "number"},
            {"key": "specialist", "label": {"ru": "Мастер", "az": "Usta", "en": "Specialist"}, "type": "text"},
        ],
        "default_categories": [
            {"code": "salon_services", "name_i18n": {"ru": "Процедуры", "az": "Prosedurlar", "en": "Treatments"}},
            {"code": "care_products", "name_i18n": {"ru": "Косметика на продажу", "az": "Satış kosmetikası", "en": "Care Retail"}},
        ],
    },
    "repair_service": {
        "code": "repair_service",
        "recommended_mode": "services",
        "enabled_modes": ["services", "retail"],
        "labels": {"ru": "Сервис и ремонт", "az": "Təmir və servis", "en": "Repair Service"},
        "feature_flags": {"barcodes": True, "variants": False, "tables": False, "appointments": True, "serial_numbers": True, "expiry_dates": False},
        "attributes": [
            {"key": "device_model", "label": {"ru": "Модель устройства", "az": "Cihaz modeli", "en": "Device Model"}, "type": "text"},
            {"key": "serial_number", "label": {"ru": "Серийный номер", "az": "Seriya nömrəsi", "en": "Serial Number"}, "type": "text"},
            {"key": "duration_min", "label": {"ru": "Нормо-часы (мин.)", "az": "Müddət (dəq.)", "en": "Duration (min)"}, "type": "number"},
        ],
        "default_categories": [
            {"code": "diagnostics", "name_i18n": {"ru": "Диагностика и ремонт", "az": "Diaqnostika və təmir", "en": "Diagnostics & Repair"}},
            {"code": "spare_parts", "name_i18n": {"ru": "Комплектующие", "az": "Ehtiyat hissələri", "en": "Spare Parts"}},
        ],
    },
}

TEMPLATE_CHOICES = [(k, v["labels"]["en"]) for k, v in INDUSTRY_TEMPLATES.items()]
MODE_CHOICES = [(m["code"], m["labels"]["en"]) for m in BUSINESS_MODES]
