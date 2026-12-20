"""Idempotent management command to seed Mise Sprint 03 Catalog, Inventory (FIFO batches), and Purchasing demo data."""

from __future__ import annotations

from datetime import date, timedelta
from decimal import Decimal

from django.core.management.base import BaseCommand
from django.db import transaction
from django.utils import timezone

from apps.accounts.models import User
from apps.catalog.models import (
    AttributeDataType,
    AttributeDefinition,
    AttributeValue,
    Barcode,
    BarcodeType,
    Brand,
    Category,
    PriceList,
    PriceListItem,
    Product,
    ProductType,
    ProductVariant,
    UnitConversion,
    UnitOfMeasure,
)
from apps.inventory.models import (
    AdjustmentReason,
    DocumentStatus,
    InventoryCount,
    InventoryCountLine,
    LocationType,
    StockAdjustment,
    StockAdjustmentLine,
    StockBalance,
    StockBatch,
    StockTransfer,
    StockTransferLine,
)
from apps.inventory.services import (
    ensure_warehouse_locations,
    get_default_location,
    post_adjustment,
    post_inventory_count,
    post_transfer,
    reserve_stock,
)
from apps.purchasing.models import (
    GoodsReceipt,
    GoodsReceiptLine,
    GoodsReceiptStatus,
    PurchaseOrder,
    PurchaseOrderLine,
    PurchaseOrderStatus,
    Supplier,
    SupplierContact,
)
from apps.purchasing.services import post_goods_receipt, recalc_purchase_order_totals
from apps.tenancy.models import Branch, Company, Warehouse


def _uom(company: Company, code: str, ru: str, az: str, en: str, symbol: str, precision: int = 0) -> UnitOfMeasure:
    obj, _ = UnitOfMeasure.objects.get_or_create(
        company=company,
        code=code,
        defaults={
            "organization": company.organization,
            "name_i18n": {"ru": ru, "az": az, "en": en},
            "symbol": symbol,
            "precision": precision,
        },
    )
    return obj


def _brand(company: Company, code: str, name: str, desc: str = "") -> Brand:
    obj, _ = Brand.objects.get_or_create(
        company=company,
        code=code,
        defaults={"organization": company.organization, "name": name, "description": desc},
    )
    return obj


def _cat(company: Company, code: str, ru: str, az: str, en: str, mode: str = "retail", parent=None, order: int = 100) -> Category:
    obj, _ = Category.objects.get_or_create(
        company=company,
        code=code,
        defaults={
            "organization": company.organization,
            "parent": parent,
            "name_i18n": {"ru": ru, "az": az, "en": en},
            "applies_to_mode": mode,
            "sort_order": order,
        },
    )
    return obj


def _attr(
    company: Company,
    code: str,
    ru: str,
    az: str,
    en: str,
    data_type: str,
    *,
    unit_label: str = "",
    options=None,
    rules=None,
    is_variant_axis: bool = False,
    is_batch_level: bool = False,
    sort_order: int = 100,
) -> AttributeDefinition:
    obj, _ = AttributeDefinition.objects.get_or_create(
        company=company,
        code=code,
        defaults={
            "organization": company.organization,
            "name_i18n": {"ru": ru, "az": az, "en": en},
            "data_type": data_type,
            "unit_label": unit_label,
            "options": options or [],
            "validation_rules": rules or {},
            "is_variant_axis": is_variant_axis,
            "is_batch_level": is_batch_level,
            "sort_order": sort_order,
        },
    )
    return obj


def _ensure_product(
    company: Company,
    sku: str,
    name: str,
    *,
    name_az: str = "",
    name_en: str = "",
    ptype: str = ProductType.GOODS,
    category: Category | None = None,
    brand: Brand | None = None,
    uom: UnitOfMeasure,
    purchase: str,
    retail: str,
    min_price: str,
    min_stock: str = "0",
    track_expiry: bool = False,
    barcode: str = "",
    desc: str = "",
) -> tuple[Product, ProductVariant]:
    prod, _ = Product.objects.get_or_create(
        company=company,
        sku=sku,
        defaults={
            "organization": company.organization,
            "name": name,
            "name_i18n": {"ru": name, "az": name_az or name, "en": name_en or name},
            "product_type": ptype,
            "category": category,
            "brand": brand,
            "base_uom": uom,
            "purchase_price": Decimal(purchase),
            "retail_price": Decimal(retail),
            "min_price": Decimal(min_price),
            "track_inventory": ptype != ProductType.SERVICE,
            "track_batches": ptype != ProductType.SERVICE,
            "track_expiry": track_expiry,
            "min_stock_qty": Decimal(min_stock),
            "description": desc,
        },
    )
    default_var, _ = ProductVariant.objects.get_or_create(
        company=company,
        sku=sku,
        defaults={
            "organization": company.organization,
            "product": prod,
            "name": name,
            "is_default": True,
        },
    )
    if barcode:
        Barcode.objects.get_or_create(
            company=company,
            code=barcode,
            defaults={
                "organization": company.organization,
                "product": prod,
                "variant": default_var,
                "barcode_type": BarcodeType.EAN13 if barcode.isdigit() and len(barcode) == 13 else BarcodeType.INTERNAL,
                "is_primary": True,
            },
        )
    return prod, default_var


def _ensure_variant(
    product: Product, sku: str, name: str, *, barcode: str = "", purchase: str | None = None, retail: str | None = None, min_stock: str | None = None
) -> ProductVariant:
    var, _ = ProductVariant.objects.get_or_create(
        company=product.company,
        sku=sku,
        defaults={
            "organization": product.organization,
            "product": product,
            "name": name,
            "purchase_price": Decimal(purchase) if purchase is not None else None,
            "retail_price": Decimal(retail) if retail is not None else None,
            "min_stock_qty": Decimal(min_stock) if min_stock is not None else None,
            "is_default": False,
        },
    )
    if barcode:
        Barcode.objects.get_or_create(
            company=product.company,
            code=barcode,
            defaults={
                "organization": product.organization,
                "product": product,
                "variant": var,
                "barcode_type": BarcodeType.EAN13 if barcode.isdigit() and len(barcode) == 13 else BarcodeType.CODE128,
                "is_primary": True,
            },
        )
    return var


def _set_attr_val(product: Product, attr: AttributeDefinition, *, variant: ProductVariant | None = None, text: str = "", dec: str | None = None, opt: str = "", b: bool | None = None):
    AttributeValue.objects.get_or_create(
        product=product,
        variant=variant,
        attribute=attr,
        defaults={
            "organization": product.organization,
            "company": product.company,
            "value_text": text,
            "value_decimal": Decimal(dec) if dec is not None else None,
            "value_option": opt,
            "value_boolean": b,
        },
    )


def _ensure_supplier(company: Company, code: str, name: str, phone: str, email: str, contact_name: str, terms: int = 14) -> Supplier:
    sup, _ = Supplier.objects.get_or_create(
        company=company,
        code=code,
        defaults={
            "organization": company.organization,
            "name": name,
            "legal_name": f"{name} MMC",
            "phone": phone,
            "email": email,
            "address": "Bakı, Azərbaycan",
            "payment_terms_days": terms,
        },
    )
    SupplierContact.objects.get_or_create(
        supplier=sup,
        full_name=contact_name,
        defaults={
            "organization": company.organization,
            "company": company,
            "role_title": "Sales Manager",
            "phone": phone,
            "email": email,
            "is_primary": True,
        },
    )
    return sup


def _post_demo_po_receipt(
    *,
    po_number: str,
    grn_number: str,
    warehouse: Warehouse,
    supplier: Supplier,
    items: list[tuple[ProductVariant, str, str, str, date | None]],
    received_at,
    partial_qty_overrides: dict[str, str] | None = None,
    actor=None,
) -> tuple[PurchaseOrder, GoodsReceipt]:
    """Idempotently create and post a PO + GRN (supporting partial receipts)."""
    existing_po = PurchaseOrder.objects.filter(company=warehouse.company, number=po_number).first()
    if existing_po is None:
        existing_po = PurchaseOrder.objects.create(
            organization=warehouse.organization,
            company=warehouse.company,
            branch=warehouse.branch,
            warehouse=warehouse,
            supplier=supplier,
            number=po_number,
            status=PurchaseOrderStatus.ORDERED,
            currency=warehouse.company.currency,
            ordered_at=received_at,
            expected_date=received_at.date() + timedelta(days=3),
            created_by=actor,
        )
        for var, ord_qty, cost, _, _ in items:
            PurchaseOrderLine.objects.create(
                purchase_order=existing_po,
                product=var.product,
                variant=var,
                uom=var.product.base_uom,
                ordered_qty=Decimal(ord_qty),
                unit_price=Decimal(cost),
                line_total=Decimal(ord_qty) * Decimal(cost),
            )
        recalc_purchase_order_totals(existing_po)

    existing_grn = GoodsReceipt.objects.filter(company=warehouse.company, number=grn_number).first()
    if existing_grn is None:
        loc = get_default_location(warehouse, LocationType.MAIN)
        existing_grn = GoodsReceipt.objects.create(
            organization=warehouse.organization,
            company=warehouse.company,
            branch=warehouse.branch,
            warehouse=warehouse,
            location=loc,
            supplier=supplier,
            purchase_order=existing_po,
            number=grn_number,
            status=GoodsReceiptStatus.DRAFT,
            received_at=received_at,
            created_by=actor,
        )
        pol_map = {pol.variant_id: pol for pol in existing_po.lines.all()}
        for var, ord_qty, cost, batch_no, exp in items:
            rec_qty = (partial_qty_overrides or {}).get(var.sku, ord_qty)
            if Decimal(rec_qty) <= 0:
                continue
            GoodsReceiptLine.objects.create(
                goods_receipt=existing_grn,
                purchase_order_line=pol_map[var.id],
                product=var.product,
                variant=var,
                qty=Decimal(rec_qty),
                unit_cost=Decimal(cost),
                line_total=Decimal(rec_qty) * Decimal(cost),
                batch_number=batch_no,
                expiry_date=exp,
            )
        existing_grn = post_goods_receipt(
            existing_grn, actor=actor, idempotency_key=f"seed:{grn_number}"
        )
    return existing_po, existing_grn


class Command(BaseCommand):
    help = "Idempotently seed 50+ catalog products, attributes, suppliers, warehouses, FIFO batches, and low-stock demos."

    @transaction.atomic
    def handle(self, *args, **options):
        c_ret = Company.objects.filter(code="MISE-RET").first()
        c_hosp = Company.objects.filter(code="MISE-HOSP").first()
        c_srv = Company.objects.filter(code="MISE-SRV").first()
        c_casp = Company.objects.filter(code="CASP-AUTO").first()
        if not c_ret:
            self.stdout.write(self.style.WARNING("Run seed_mise_demo before seed_mise_catalog."))
            return

        owner = User.objects.filter(email="owner@mise.az").first()
        b_ret_main = Branch.objects.get(company=c_ret, code="RET-MAIN")
        b_ret_tire = Branch.objects.get(company=c_ret, code="RET-TIRE")
        wh_ret_1 = Warehouse.objects.get(company=c_ret, code="WH-RET-1")
        wh_ret_2, _ = Warehouse.objects.get_or_create(
            company=c_ret,
            code="WH-RET-2",
            defaults={
                "organization": c_ret.organization,
                "branch": b_ret_main,
                "name": "Резервный склад Баку",
                "is_default": False,
            },
        )
        wh_tire = Warehouse.objects.get(company=c_ret, code="WH-TIRE-1")
        wh_cafe = Warehouse.objects.get(company=c_hosp, code="WH-CAFE-1")
        wh_srv = Warehouse.objects.get(company=c_srv, code="WH-SRV-1")
        wh_casp = Warehouse.objects.get(company=c_casp, code="WH-CASP-1")

        for wh in (wh_ret_1, wh_ret_2, wh_tire, wh_cafe, wh_srv, wh_casp):
            ensure_warehouse_locations(wh)

        # ---- 1. Mise Retail Group: UoM, Conversions, Brands, Categories, Dynamic Attributes ----
        u_pcs = _uom(c_ret, "pcs", "Штука", "Ədəd", "Piece", "шт", 0)
        u_set = _uom(c_ret, "set", "Комплект", "Dəst", "Set", "компл", 0)
        u_box = _uom(c_ret, "box", "Коробка", "Qutu", "Box", "кор", 0)
        u_kg = _uom(c_ret, "kg", "Килограмм", "Kiloqram", "Kilogram", "кг", 3)
        u_g = _uom(c_ret, "g", "Грамм", "Qram", "Gram", "г", 0)
        u_l = _uom(c_ret, "l", "Литр", "Litr", "Liter", "л", 3)
        u_srv = _uom(c_ret, "srv", "Услуга", "Xidmət", "Service", "усл", 0)

        UnitConversion.objects.get_or_create(
            company=c_ret, from_uom=u_box, to_uom=u_pcs,
            defaults={"organization": c_ret.organization, "factor": Decimal("12.000000")},
        )
        UnitConversion.objects.get_or_create(
            company=c_ret, from_uom=u_kg, to_uom=u_g,
            defaults={"organization": c_ret.organization, "factor": Decimal("1000.000000")},
        )

        br_nord = _brand(c_ret, "nordline", "Nordline", "Повседневная одежда и обувь")
        br_kura = _brand(c_ret, "kura-tech", "KuraTech", "Аудио и мобильные аксессуары")
        br_absh = _brand(c_ret, "absheron-tire", "Absheron Tire", "Летние и зимние автошины")
        br_azfd = _brand(c_ret, "baku-fresh", "Baku Fresh", "Продукты и напитки")
        br_mise = _brand(c_ret, "mise-essentials", "Mise Essentials", "Собственная линейка")

        cat_apparel = _cat(c_ret, "apparel", "Одежда и обувь", "Geyim və ayaqqabı", "Apparel", "retail", None, 10)
        cat_tshirts = _cat(c_ret, "tshirts", "Футболки и трикотаж", "Köynəklər", "T-Shirts", "retail", cat_apparel, 11)
        cat_outer = _cat(c_ret, "outerwear", "Верхняя одежда", "Üst geyim", "Outerwear", "retail", cat_apparel, 12)
        cat_shoes = _cat(c_ret, "footwear", "Обувь", "Ayaqqabı", "Footwear", "retail", cat_apparel, 13)
        cat_elec = _cat(c_ret, "electronics", "Электроника", "Elektronika", "Electronics", "retail", None, 20)
        cat_audio = _cat(c_ret, "audio", "Аудио и наушники", "Audio və qulaqlıqlar", "Audio", "retail", cat_elec, 21)
        cat_acc = _cat(c_ret, "accessories", "Аксессуары", "Aksesuarlar", "Accessories", "retail", cat_elec, 22)
        cat_tires = _cat(c_ret, "tires", "Шины", "Təkərlər", "Tires", "hybrid", None, 30)
        cat_tires_sum = _cat(c_ret, "summer-tires", "Летние шины", "Yay təkərləri", "Summer Tires", "hybrid", cat_tires, 31)
        cat_tires_win = _cat(c_ret, "winter-tires", "Зимние шины", "Qış təkərləri", "Winter Tires", "hybrid", cat_tires, 32)
        cat_grocery = _cat(c_ret, "grocery", "Продукты", "Ərzaq", "Grocery", "retail", None, 40)
        cat_srv = _cat(c_ret, "tire-services", "Услуги и шиномонтаж", "Xidmətlər və montaj", "Services", "services", None, 50)

        # Dynamic Typed Attributes (Clothing, Electronics, Tires, Grocery)
        a_size = _attr(
            c_ret, "size", "Размер", "Ölçü", "Size", AttributeDataType.SELECT,
            options=[
                {"value": "S", "label_i18n": {"ru": "S", "az": "S", "en": "S"}},
                {"value": "M", "label_i18n": {"ru": "M", "az": "M", "en": "M"}},
                {"value": "L", "label_i18n": {"ru": "L", "az": "L", "en": "L"}},
                {"value": "XL", "label_i18n": {"ru": "XL", "az": "XL", "en": "XL"}},
            ],
            is_variant_axis=True, sort_order=10,
        )
        a_color = _attr(c_ret, "color", "Цвет", "Rəng", "Color", AttributeDataType.TEXT, is_variant_axis=True, sort_order=20)
        a_material = _attr(c_ret, "material", "Материал", "Material", "Material", AttributeDataType.TEXT, sort_order=30)
        a_model = _attr(c_ret, "model", "Модель", "Model", "Model", AttributeDataType.TEXT, sort_order=40)
        a_storage = _attr(
            c_ret, "storage", "Объём памяти", "Yaddaş həcmi", "Storage", AttributeDataType.SELECT,
            options=[
                {"value": "64GB", "label_i18n": {"ru": "64 ГБ", "az": "64 GB", "en": "64GB"}},
                {"value": "128GB", "label_i18n": {"ru": "128 ГБ", "az": "128 GB", "en": "128GB"}},
                {"value": "256GB", "label_i18n": {"ru": "256 ГБ", "az": "256 GB", "en": "256GB"}},
            ],
            is_variant_axis=True, sort_order=50,
        )
        a_tw = _attr(c_ret, "tire_width", "Ширина шины", "Təkər eni", "Tire Width", AttributeDataType.NUMBER, unit_label="мм", rules={"min": 125, "max": 355}, sort_order=60)
        a_tp = _attr(c_ret, "tire_profile", "Профиль", "Profil", "Profile", AttributeDataType.NUMBER, unit_label="%", rules={"min": 25, "max": 90}, sort_order=70)
        a_td = _attr(c_ret, "tire_diameter", "Диаметр", "Diametr", "Diameter", AttributeDataType.NUMBER, unit_label="R", rules={"min": 12, "max": 24}, sort_order=80)
        a_tseason = _attr(
            c_ret, "tire_season", "Сезонность", "Mövsüm", "Seasonality", AttributeDataType.SELECT,
            options=[
                {"value": "summer", "label_i18n": {"ru": "Лето", "az": "Yay", "en": "Summer"}},
                {"value": "winter", "label_i18n": {"ru": "Зима", "az": "Qış", "en": "Winter"}},
                {"value": "all_season", "label_i18n": {"ru": "Всесезон", "az": "Hər mövsüm", "en": "All-Season"}},
            ],
            sort_order=90,
        )
        a_weight = _attr(c_ret, "weight_g", "Вес", "Çəki", "Weight", AttributeDataType.DECIMAL, unit_label="г", rules={"min": 1}, sort_order=100)
        _attr(c_ret, "volume_ml", "Объём", "Həcm", "Volume", AttributeDataType.DECIMAL, unit_label="мл", rules={"min": 1}, sort_order=110)
        _attr(c_ret, "batch_expiry", "Срок годности партии", "Partiya yararlılığı", "Batch Expiry Date", AttributeDataType.DATE, is_batch_level=True, sort_order=120)

        # Price lists
        pl_ret, _ = PriceList.objects.get_or_create(
            company=c_ret, code="retail-azn",
            defaults={"organization": c_ret.organization, "name": "Розничный AZN", "currency": "AZN", "is_default": True},
        )
        pl_whl, _ = PriceList.objects.get_or_create(
            company=c_ret, code="wholesale-azn",
            defaults={"organization": c_ret.organization, "branch": b_ret_main, "name": "Оптовый AZN (от 5 шт)", "currency": "AZN"},
        )

        # ---- 2. 34 Products in Mise Retail Group ----
        p_tshirt, v_tshirt_def = _ensure_product(
            c_ret, "APP-TSH-001", "Футболка базовая Nordline",
            name_az="Nordline baza köynək", name_en="Nordline Basic T-Shirt",
            category=cat_tshirts, brand=br_nord, uom=u_pcs,
            purchase="14.00", retail="25.00", min_price="20.00", min_stock="8",
            barcode="4601000000011", desc="Хлопок 100%, плотность 180 г/м²",
        )
        v_ts_s = _ensure_variant(p_tshirt, "APP-TSH-001-S", "Футболка Nordline / S / Белый", barcode="4601000000110")
        v_ts_m = _ensure_variant(p_tshirt, "APP-TSH-001-M", "Футболка Nordline / M / Чёрный", barcode="4601000000127")
        v_ts_l = _ensure_variant(p_tshirt, "APP-TSH-001-L", "Футболка Nordline / L / Хаки", barcode="4601000000134")
        _set_attr_val(p_tshirt, a_material, text="100% Хлопок")
        _set_attr_val(p_tshirt, a_size, variant=v_ts_s, opt="S")
        _set_attr_val(p_tshirt, a_color, variant=v_ts_s, text="Белый")
        _set_attr_val(p_tshirt, a_size, variant=v_ts_m, opt="M")
        _set_attr_val(p_tshirt, a_color, variant=v_ts_m, text="Чёрный")
        _set_attr_val(p_tshirt, a_size, variant=v_ts_l, opt="L")
        _set_attr_val(p_tshirt, a_color, variant=v_ts_l, text="Хаки")
        Barcode.objects.get_or_create(
            company=c_ret, code="INT-TSH-M-ALT",
            defaults={"organization": c_ret.organization, "product": p_tshirt, "variant": v_ts_m, "barcode_type": BarcodeType.INTERNAL},
        )

        # More Apparel (10 items total)
        apparel_specs = [
            ("APP-TSH-002", "Футболка Oversize Графит", "17.00", "32.00", "26.00", "6", cat_tshirts, "4601000000028"),
            ("APP-POL-003", "Поло пике Синее", "22.00", "42.00", "34.00", "5", cat_tshirts, "4601000000035"),
            ("APP-HOD-004", "Худи флис Nordline", "34.00", "69.00", "55.00", "5", cat_outer, "4601000000042"),
            ("APP-JCK-005", "Куртка ветровка Caspian", "48.00", "95.00", "78.00", "4", cat_outer, "4601000000059"),
            ("APP-JNS-006", "Джинсы Straight Индиго", "38.00", "74.00", "60.00", "5", cat_apparel, "4601000000066"),
            ("APP-SHR-007", "Рубашка оксфорд Белая", "29.00", "54.00", "44.00", "4", cat_apparel, "4601000000073"),
            ("APP-SNK-008", "Кроссовки City Walk", "52.00", "99.00", "82.00", "6", cat_shoes, "4601000000080"),
            ("APP-SNK-009", "Кеды Canvas Белые", "31.00", "62.00", "49.00", "6", cat_shoes, "4601000000097"),
            ("APP-BEL-010", "Ремень кожаный Классик", "16.00", "35.00", "28.00", "8", cat_apparel, "4601000000103"),
        ]
        apparel_vars = {}
        for sku, name, buy, sell, minp, mins, cat, bc in apparel_specs:
            _, v = _ensure_product(c_ret, sku, name, category=cat, brand=br_nord, uom=u_pcs, purchase=buy, retail=sell, min_price=minp, min_stock=mins, barcode=bc)
            apparel_vars[sku] = v

        # Electronics (10 items)
        p_hp, v_hp_def = _ensure_product(
            c_ret, "ELC-HDP-001", "Наушники беспроводные Kura Air",
            name_az="Kura Air simsiz qulaqlıq", name_en="Kura Air Wireless Headphones",
            category=cat_audio, brand=br_kura, uom=u_pcs,
            purchase="100.00", retail="165.00", min_price="140.00", min_stock="6",
            barcode="4602000000018", desc="Bluetooth 5.3, ANC, 32ч работы",
        )
        v_hp_blk = _ensure_variant(p_hp, "ELC-HDP-001-BLK", "Kura Air / Чёрный", barcode="4602000000117")
        v_hp_slv = _ensure_variant(p_hp, "ELC-HDP-001-SLV", "Kura Air / Серебристый", barcode="4602000000124")
        _set_attr_val(p_hp, a_model, text="Kura Air Pro v2")
        _set_attr_val(p_hp, a_color, variant=v_hp_blk, text="Чёрный")
        _set_attr_val(p_hp, a_color, variant=v_hp_slv, text="Серебристый")

        p_ph, _ = _ensure_product(
            c_ret, "ELC-TAB-002", "Планшет Kura Tab 11",
            category=cat_elec, brand=br_kura, uom=u_pcs,
            purchase="290.00", retail="429.00", min_price="380.00", min_stock="4",
            barcode="4602000000025",
        )
        v_tab_128 = _ensure_variant(p_ph, "ELC-TAB-002-128", "Kura Tab 11 / 128GB", barcode="4602000000216")
        _set_attr_val(p_ph, a_storage, variant=v_tab_128, opt="128GB")
        v_tab_256 = _ensure_variant(p_ph, "ELC-TAB-002-256", "Kura Tab 11 / 256GB", purchase="340.00", retail="499.00", barcode="4602000000223")
        _set_attr_val(p_ph, a_storage, variant=v_tab_256, opt="256GB")

        elec_specs = [
            ("ELC-SPK-003", "Колонка портативная Pulse Mini", "45.00", "79.00", "65.00", "5", cat_audio, "4602000000032"),
            ("ELC-CHG-004", "Адаптер питания GaN 65W", "21.00", "39.00", "32.00", "10", cat_acc, "4602000000049"),
            ("ELC-CBL-005", "Кабель USB-C 2м (оплётка)", "5.50", "12.00", "9.00", "20", cat_acc, "4602000000056"),
            ("ELC-PBK-006", "Пауэрбанк 20000 мАч PD", "32.00", "58.00", "48.00", "6", cat_acc, "4602000000063"),
            ("ELC-MSE-007", "Мышь беспроводная Ergo S", "19.00", "36.00", "29.00", "8", cat_acc, "4602000000070"),
            ("ELC-KBD-008", "Клавиатура механическая TKL", "62.00", "109.00", "90.00", "4", cat_acc, "4602000000087"),
            ("ELC-HUB-009", "USB-C хаб 7-в-1 HDMI", "26.00", "49.00", "40.00", "6", cat_acc, "4602000000094"),
            ("ELC-WTC-010", "Смарт-часы Fit Band 4", "41.00", "75.00", "62.00", "5", cat_elec, "4602000000100"),
        ]
        elec_vars = {}
        for sku, name, buy, sell, minp, mins, cat, bc in elec_specs:
            _, v = _ensure_product(c_ret, sku, name, category=cat, brand=br_kura, uom=u_pcs, purchase=buy, retail=sell, min_price=minp, min_stock=mins, barcode=bc)
            elec_vars[sku] = v

        # Tires (6 items) + Tire Services & Bundles (4 items)
        p_tire_205, v_tire_205 = _ensure_product(
            c_ret, "TIR-20555R16-S", "Шина 205/55 R16 Absheron Touring",
            name_az="Təkər 205/55 R16 Absheron Touring", name_en="Tire 205/55 R16 Absheron Touring",
            category=cat_tires_sum, brand=br_absh, uom=u_pcs,
            purchase="92.00", retail="135.00", min_price="120.00", min_stock="8",
            barcode="4603000000015",
        )
        _set_attr_val(p_tire_205, a_tw, dec="205")
        _set_attr_val(p_tire_205, a_tp, dec="55")
        _set_attr_val(p_tire_205, a_td, dec="16")
        _set_attr_val(p_tire_205, a_tseason, opt="summer")

        tire_specs = [
            ("TIR-22545R17-S", "Шина 225/45 R17 Sport Plus", "118.00", "169.00", "150.00", "6", cat_tires_sum, "4603000000022"),
            ("TIR-19565R15-W", "Шина 195/65 R15 Winter Grip", "79.00", "119.00", "105.00", "8", cat_tires_win, "4603000000039"),
            ("TIR-21560R16-W", "Шина 215/60 R16 Ice Pro", "105.00", "155.00", "138.00", "6", cat_tires_win, "4603000000046"),
            ("TIR-23555R18-A", "Шина 235/55 R18 SUV All-Season", "140.00", "205.00", "185.00", "4", cat_tires, "4603000000053"),
            ("TIR-18565R14-S", "Шина 185/65 R14 Eco City", "64.00", "95.00", "84.00", "8", cat_tires_sum, "4603000000060"),
        ]
        tire_vars = {"TIR-20555R16-S": v_tire_205}
        for sku, name, buy, sell, minp, mins, cat, bc in tire_specs:
            _, v = _ensure_product(c_ret, sku, name, category=cat, brand=br_absh, uom=u_pcs, purchase=buy, retail=sell, min_price=minp, min_stock=mins, barcode=bc)
            tire_vars[sku] = v

        # Grocery with batch expiry (4 items)
        grocery_specs = [
            ("GRC-OIL-001", "Масло оливковое Cold Press 500мл", "10.50", "18.00", "15.00", "10", "4604000000012"),
            ("GRC-TEA-002", "Чай азербайджанский чёрный 250г", "4.80", "9.50", "8.00", "12", "4604000000029"),
            ("GRC-HNY-003", "Мёд горный натуральный 500г", "11.00", "22.00", "18.50", "8", "4604000000036"),
            ("GRC-NTR-004", "Вода минеральная Badamlı 1л", "0.60", "1.40", "1.10", "24", "4604000000043"),
        ]
        grocery_vars = {}
        for sku, name, buy, sell, minp, mins, bc in grocery_specs:
            p, v = _ensure_product(
                c_ret, sku, name, category=cat_grocery, brand=br_azfd, uom=u_pcs,
                purchase=buy, retail=sell, min_price=minp, min_stock=mins, track_expiry=True, barcode=bc,
            )
            _set_attr_val(p, a_weight, dec="500")
            grocery_vars[sku] = v

        # Services & Bundle (2 items)
        _ensure_product(c_ret, "SRV-MNT-001", "Шиномонтаж и балансировка (1 колесо)", ptype=ProductType.SERVICE, category=cat_srv, brand=br_mise, uom=u_srv, purchase="0.00", retail="15.00", min_price="12.00")
        _ensure_product(c_ret, "SRV-STR-002", "Сезонное хранение шин (комплект)", ptype=ProductType.SERVICE, category=cat_srv, brand=br_mise, uom=u_srv, purchase="0.00", retail="40.00", min_price="35.00")
        _ensure_product(c_ret, "BND-WIN-001", "Комплект: 4 шины R16 + монтаж", ptype=ProductType.BUNDLE, category=cat_tires, brand=br_absh, uom=u_set, purchase="368.00", retail="560.00", min_price="510.00", min_stock="0")

        # Price list items
        PriceListItem.objects.get_or_create(
            price_list=pl_ret, product=p_tshirt, variant=v_ts_m,
            defaults={"organization": c_ret.organization, "company": c_ret, "price": Decimal("25.00"), "min_qty": Decimal("1")},
        )
        PriceListItem.objects.get_or_create(
            price_list=pl_whl, product=p_tshirt, variant=v_ts_m,
            defaults={"organization": c_ret.organization, "company": c_ret, "price": Decimal("21.00"), "min_qty": Decimal("5")},
        )
        PriceListItem.objects.get_or_create(
            price_list=pl_whl, product=p_hp, variant=v_hp_blk,
            defaults={"organization": c_ret.organization, "company": c_ret, "price": Decimal("145.00"), "min_qty": Decimal("5")},
        )

        # ---- 3. 5 Suppliers in Mise Retail Group ----
        s_textile = _ensure_supplier(c_ret, "sup-textile", "Baku Textile Co.", "+994 12 400 11 01", "orders@bakutextile.az", "Фарид Алиев", 21)
        s_tech = _ensure_supplier(c_ret, "sup-kura-dist", "Caspian Tech Distribution", "+994 12 400 22 02", "b2b@caspiantech.az", "Нигяр Исмаилова", 30)
        s_tires = _ensure_supplier(c_ret, "sup-absh-tire", "Absheron Tire Import", "+994 12 400 33 03", "supply@absherontire.az", "Орхан Мамедов", 14)
        s_food = _ensure_supplier(c_ret, "sup-fresh-az", "Baku Fresh Agro", "+994 12 400 44 04", "sales@bakufresh.az", "Айсель Керимова", 7)
        s_pack = _ensure_supplier(c_ret, "sup-pack-plus", "PackPlus Logistics", "+994 12 400 55 05", "info@packplus.az", "Рустам Гасымов", 15)

        # ---- 4. FIFO Batches via Real PO + GoodsReceipt (different unit costs & partial receipt!) ----
        base_dt = timezone.now() - timedelta(days=20)

        # Headphones Black: 10 @ 100 AZN (batch 1) + 10 @ 120 AZN (batch 2) — real multi-layer FIFO stock!
        _post_demo_po_receipt(
            po_number="PO-RET-001", grn_number="GRN-RET-001", warehouse=wh_ret_1, supplier=s_tech,
            items=[
                (v_hp_blk, "10", "100.00", "LOT-HP-A", None),
                (v_hp_slv, "8", "105.00", "LOT-HPS-A", None),
                (v_tab_128, "5", "285.00", "LOT-TAB-A", None),
                (elec_vars["ELC-SPK-003"], "12", "44.00", "LOT-SPK-A", None),
                (elec_vars["ELC-CHG-004"], "25", "20.50", "LOT-CHG-A", None),
                (elec_vars["ELC-CBL-005"], "40", "5.20", "LOT-CBL-A", None),
                (elec_vars["ELC-PBK-006"], "3", "32.00", "LOT-PBK-LOW", None),  # Low stock! (3 < 6)
                (elec_vars["ELC-MSE-007"], "15", "18.50", "LOT-MSE-A", None),
                (elec_vars["ELC-KBD-008"], "2", "61.00", "LOT-KBD-LOW", None),  # Low stock! (2 < 4)
                (elec_vars["ELC-HUB-009"], "10", "25.50", "LOT-HUB-A", None),
                (elec_vars["ELC-WTC-010"], "9", "40.00", "LOT-WTC-A", None),
            ],
            received_at=base_dt, actor=owner,
        )
        _post_demo_po_receipt(
            po_number="PO-RET-002", grn_number="GRN-RET-002", warehouse=wh_ret_1, supplier=s_tech,
            items=[
                (v_hp_blk, "10", "120.00", "LOT-HP-B", None),  # Second FIFO layer @ 120 AZN!
                (v_tab_256, "6", "345.00", "LOT-TAB256-B", None),
            ],
            received_at=base_dt + timedelta(days=5), actor=owner,
        )
        _post_demo_po_receipt(
            po_number="PO-RET-003", grn_number="GRN-RET-003", warehouse=wh_ret_1, supplier=s_textile,
            items=[
                (v_ts_s, "14", "13.50", "LOT-TSS-1", None),
                (v_ts_m, "18", "14.00", "LOT-TSM-1", None),
                (v_ts_l, "4", "14.50", "LOT-TSL-LOW", None),  # Low stock vs 8
                (apparel_vars["APP-TSH-002"], "12", "16.50", "LOT-TSH2-1", None),
                (apparel_vars["APP-POL-003"], "10", "21.50", "LOT-POL-1", None),
                (apparel_vars["APP-HOD-004"], "8", "33.50", "LOT-HOD-1", None),
                (apparel_vars["APP-JCK-005"], "2", "48.00", "LOT-JCK-LOW", None),  # Low stock! (2 < 4)
                (apparel_vars["APP-JNS-006"], "11", "37.50", "LOT-JNS-1", None),
                (apparel_vars["APP-SHR-007"], "9", "28.50", "LOT-SHR-1", None),
                (apparel_vars["APP-SNK-008"], "7", "51.00", "LOT-SNK8-1", None),
                (apparel_vars["APP-SNK-009"], "4", "31.00", "LOT-SNK9-LOW", None),  # Low stock! (4 < 6)
                (apparel_vars["APP-BEL-010"], "16", "15.50", "LOT-BEL-1", None),
            ],
            received_at=base_dt + timedelta(days=3), actor=owner,
        )
        # Partially received PO for Tires!
        _post_demo_po_receipt(
            po_number="PO-TIRE-001", grn_number="GRN-TIRE-001", warehouse=wh_tire, supplier=s_tires,
            items=[
                (tire_vars["TIR-20555R16-S"], "20", "92.00", "LOT-T205-1", None),
                (tire_vars["TIR-22545R17-S"], "12", "118.00", "LOT-T225-1", None),
                (tire_vars["TIR-19565R15-W"], "16", "79.00", "LOT-T195-1", None),
                (tire_vars["TIR-21560R16-W"], "10", "105.00", "LOT-T215-LOW", None),
                (tire_vars["TIR-23555R18-A"], "8", "140.00", "LOT-T235-1", None),
                (tire_vars["TIR-18565R14-S"], "12", "64.00", "LOT-T185-1", None),
            ],
            partial_qty_overrides={"TIR-20555R16-S": "12", "TIR-21560R16-W": "4"},  # Partial!
            received_at=base_dt + timedelta(days=7), actor=owner,
        )
        # Grocery with expiry dates
        _post_demo_po_receipt(
            po_number="PO-GRC-001", grn_number="GRN-GRC-001", warehouse=wh_ret_1, supplier=s_food,
            items=[
                (grocery_vars["GRC-OIL-001"], "20", "10.20", "LOT-OIL-EXP", date.today() + timedelta(days=180)),
                (grocery_vars["GRC-TEA-002"], "30", "4.70", "LOT-TEA-EXP", date.today() + timedelta(days=365)),
                (grocery_vars["GRC-HNY-003"], "5", "11.00", "LOT-HNY-LOW", date.today() + timedelta(days=240)),  # Low stock!
                (grocery_vars["GRC-NTR-004"], "48", "0.58", "LOT-WTR-EXP", date.today() + timedelta(days=120)),
            ],
            received_at=base_dt + timedelta(days=10), actor=owner,
        )

        # Sample transfer, adjustment, reservation, and inventory count (all idempotent by number!)
        if not StockTransfer.objects.filter(company=c_ret, number="TRF-RET-001").exists():
            trf = StockTransfer.objects.create(
                organization=c_ret.organization, company=c_ret, number="TRF-RET-001",
                source_warehouse=wh_ret_1, source_location=get_default_location(wh_ret_1, LocationType.MAIN),
                dest_warehouse=wh_ret_2, dest_location=get_default_location(wh_ret_2, LocationType.MAIN),
                notes="Пополнение резервного склада Баку", created_by=owner,
            )
            StockTransferLine.objects.create(transfer=trf, product=p_tshirt, variant=v_ts_m, qty=Decimal("4"))
            StockTransferLine.objects.create(transfer=trf, product=p_hp, variant=v_hp_blk, qty=Decimal("3"))
            post_transfer(trf, actor=owner, idempotency_key="seed:TRF-RET-001")

        if not StockAdjustment.objects.filter(company=c_ret, number="ADJ-RET-001").exists():
            adj = StockAdjustment.objects.create(
                organization=c_ret.organization, company=c_ret, branch=b_ret_main,
                warehouse=wh_ret_1, location=get_default_location(wh_ret_1, LocationType.MAIN),
                number="ADJ-RET-001", reason=AdjustmentReason.DAMAGE,
                notes="Выявлена повреждённая упаковка при осмотре", created_by=owner,
            )
            StockAdjustmentLine.objects.create(
                adjustment=adj, product=elec_vars["ELC-CBL-005"].product, variant=elec_vars["ELC-CBL-005"], qty=Decimal("2")
            )
            post_adjustment(adj, actor=owner, idempotency_key="seed:ADJ-RET-001")

        reserve_stock(
            location=get_default_location(wh_ret_1, LocationType.MAIN),
            product=p_tshirt, variant=v_ts_s, qty=Decimal("2"),
            reference_type="demo_hold", reference_id="HOLD-001",
            idempotency_key="seed:RES-001", notes="Демо-резерв клиента", actor=owner,
        )

        if not InventoryCount.objects.filter(company=c_ret, number="CNT-RET-001").exists():
            cnt = InventoryCount.objects.create(
                organization=c_ret.organization, company=c_ret, branch=b_ret_main,
                warehouse=wh_ret_1, location=get_default_location(wh_ret_1, LocationType.MAIN),
                number="CNT-RET-001", status=DocumentStatus.DRAFT,
                notes="Контрольный пересчёт аксессуаров", created_by=owner,
            )
            bal = StockBalance.objects.filter(location=cnt.location, variant=elec_vars["ELC-CHG-004"]).first()
            sys_q = bal.on_hand_qty if bal else Decimal("0")
            InventoryCountLine.objects.create(
                inventory_count=cnt, product=elec_vars["ELC-CHG-004"].product, variant=elec_vars["ELC-CHG-004"],
                system_qty=sys_q, counted_qty=sys_q, notes="Схождение",
            )
            post_inventory_count(cnt, actor=owner, idempotency_key="seed:CNT-RET-001")

        # ---- 5. Mise Hospitality (12 products: Ingredients, Semi-finished, Dishes, Drinks, Services) ----
        uh_pcs = _uom(c_hosp, "pcs", "Штука", "Ədəd", "Piece", "шт", 0)
        uh_kg = _uom(c_hosp, "kg", "Килограмм", "Kiloqram", "Kilogram", "кг", 3)
        uh_l = _uom(c_hosp, "l", "Литр", "Litr", "Liter", "л", 3)
        ch_ing = _cat(c_hosp, "ingredients", "Ингредиенты", "İnqrediyentlər", "Ingredients", "restaurant", None, 10)
        ch_dish = _cat(c_hosp, "dishes", "Блюда и напитки", "Yeməklər və içkilər", "Dishes & Drinks", "restaurant", None, 20)
        ch_semi = _cat(c_hosp, "semi-finished", "Полуфабрикаты", "Yarımfabrikatlar", "Semi-Finished", "restaurant", None, 30)
        s_hosp = _ensure_supplier(c_hosp, "sup-roast-az", "Caspian Coffee Roasters", "+994 12 500 11 01", "hello@caspianroast.az", "Тимур Гаджиев", 10)

        hosp_items = [
            ("CFE-ESP-001", "Эспрессо", ProductType.DISH, ch_dish, uh_pcs, "0.80", "4.00", "3.50", "0", False),
            ("CFE-LAT-002", "Латте классический", ProductType.DISH, ch_dish, uh_pcs, "1.60", "6.50", "5.50", "0", False),
            ("CFE-CAP-003", "Капучино 250мл", ProductType.DISH, ch_dish, uh_pcs, "1.40", "6.00", "5.00", "0", False),
            ("CFE-AME-004", "Американо", ProductType.DISH, ch_dish, uh_pcs, "0.90", "4.50", "4.00", "0", False),
            ("PAS-CRS-005", "Круассан сливочный", ProductType.DISH, ch_dish, uh_pcs, "1.70", "4.80", "4.00", "8", True),
            ("PAS-CHK-006", "Чизкейк Сан-Себастьян", ProductType.DISH, ch_dish, uh_pcs, "3.20", "9.00", "8.00", "6", True),
            ("ING-BNS-007", "Зерно кофе Arabica 1кг", ProductType.INGREDIENT, ch_ing, uh_kg, "28.00", "0.00", "0.00", "5", True),
            ("ING-MLK-008", "Молоко цельное 3.2%", ProductType.INGREDIENT, ch_ing, uh_l, "2.10", "0.00", "0.00", "15", True),
            ("ING-SYR-009", "Сироп ваниль 1л", ProductType.INGREDIENT, ch_ing, uh_l, "12.00", "0.00", "0.00", "4", True),
            ("ING-FLR-010", "Мука пшеничная в/с", ProductType.INGREDIENT, ch_ing, uh_kg, "1.40", "0.00", "0.00", "20", True),
            ("SEM-DGH-011", "Тесто слоёное (заготовка)", ProductType.SEMI_FINISHED, ch_semi, uh_kg, "4.50", "0.00", "0.00", "5", True),
            ("BND-BRK-012", "Комбо завтрак (кофе + круассан)", ProductType.BUNDLE, ch_dish, uh_pcs, "2.50", "8.00", "7.00", "0", False),
        ]
        hosp_vars = {}
        for sku, name, pt, cat, uom, buy, sell, minp, mins, exp in hosp_items:
            _, v = _ensure_product(c_hosp, sku, name, ptype=pt, category=cat, uom=uom, purchase=buy, retail=sell, min_price=minp, min_stock=mins, track_expiry=exp)
            hosp_vars[sku] = v
        _post_demo_po_receipt(
            po_number="PO-CAFE-001", grn_number="GRN-CAFE-001", warehouse=wh_cafe, supplier=s_hosp,
            items=[
                (hosp_vars["ING-BNS-007"], "12", "28.00", "LOT-BNS-1", date.today() + timedelta(days=180)),
                (hosp_vars["ING-MLK-008"], "10", "2.10", "LOT-MLK-LOW", date.today() + timedelta(days=10)),  # Low stock!
                (hosp_vars["ING-SYR-009"], "6", "12.00", "LOT-SYR-1", date.today() + timedelta(days=270)),
            ],
            received_at=base_dt + timedelta(days=12), actor=owner,
        )

        # ---- 6. Mise Studio (7 items: Services & Spare Parts) ----
        us_pcs = _uom(c_srv, "pcs", "Штука", "Ədəd", "Piece", "шт", 0)
        us_srv = _uom(c_srv, "srv", "Услуга", "Xidmət", "Service", "усл", 0)
        cs_srv = _cat(c_srv, "diagnostics", "Диагностика и ремонт", "Diaqnostika və təmir", "Diagnostics", "services", None, 10)
        cs_prt = _cat(c_srv, "spare-parts", "Запчасти", "Ehtiyat hissələri", "Spare Parts", "retail", None, 20)
        s_srv = _ensure_supplier(c_srv, "sup-parts-lab", "MobileParts Baku", "+994 12 600 11 01", "parts@mobileparts.az", "Кямран Велиев", 14)

        srv_items = [
            ("SRV-DGN-001", "Диагностика смартфона", ProductType.SERVICE, cs_srv, us_srv, "0.00", "20.00", "15.00", "0"),
            ("SRV-SCR-002", "Замена дисплейного модуля", ProductType.SERVICE, cs_srv, us_srv, "0.00", "55.00", "45.00", "0"),
            ("SRV-BAT-003", "Замена аккумулятора", ProductType.SERVICE, cs_srv, us_srv, "0.00", "35.00", "28.00", "0"),
            ("PRT-BAT-004", "Аккумулятор Li-Ion 4500mAh", ProductType.GOODS, cs_prt, us_pcs, "18.00", "39.00", "32.00", "6"),
            ("PRT-SCR-005", "Дисплей OLED 6.1\" A-Grade", ProductType.GOODS, cs_prt, us_pcs, "85.00", "149.00", "130.00", "4"),
            ("PRT-GLS-006", "Защитное стекло 9H", ProductType.GOODS, cs_prt, us_pcs, "2.50", "12.00", "8.00", "20"),
            ("PRT-PRT-007", "Разъём питания Type-C", ProductType.GOODS, cs_prt, us_pcs, "4.20", "15.00", "12.00", "10"),
        ]
        srv_vars = {}
        for sku, name, pt, cat, uom, buy, sell, minp, mins in srv_items:
            _, v = _ensure_product(c_srv, sku, name, ptype=pt, category=cat, uom=uom, purchase=buy, retail=sell, min_price=minp, min_stock=mins)
            srv_vars[sku] = v
        _post_demo_po_receipt(
            po_number="PO-SRV-001", grn_number="GRN-SRV-001", warehouse=wh_srv, supplier=s_srv,
            items=[
                (srv_vars["PRT-BAT-004"], "10", "18.00", "LOT-SBAT-1", None),
                (srv_vars["PRT-SCR-005"], "2", "85.00", "LOT-SSCR-LOW", None),  # Low stock!
                (srv_vars["PRT-GLS-006"], "35", "2.50", "LOT-SGLS-1", None),
            ],
            received_at=base_dt + timedelta(days=11), actor=owner,
        )

        # ---- 7. Caspian Motors (Separate Tenant — 5 Auto Parts for strict isolation testing!) ----
        uc_pcs = _uom(c_casp, "pcs", "Штука", "Ədəd", "Piece", "шт", 0)
        cc_auto = _cat(c_casp, "auto-parts", "Автозапчасти", "Avto ehtiyat hissələri", "Auto Parts", "retail", None, 10)
        s_casp = _ensure_supplier(c_casp, "sup-casp-oem", "Ganja OEM Auto Supply", "+994 22 250 11 01", "oem@caspianauto.az", "Самир Набиев", 20)
        other_owner = User.objects.filter(email="other@caspian.az").first()

        casp_items = [
            ("CASP-OIL-001", "Фильтр масляный OEM-1142", "9.00", "19.00", "16.00", "10"),
            ("CASP-BRK-002", "Колодки тормозные передние", "34.00", "68.00", "58.00", "6"),
            ("CASP-SPK-003", "Свеча зажигания Iridium", "11.00", "22.00", "18.00", "16"),
            ("CASP-AIR-004", "Фильтр воздушный двигателя", "13.00", "27.00", "22.00", "8"),
            ("CASP-BLT-005", "Ремень ГРМ усиленный", "48.00", "89.00", "76.00", "4"),
        ]
        casp_vars = {}
        for sku, name, buy, sell, minp, mins in casp_items:
            _, v = _ensure_product(c_casp, sku, name, category=cc_auto, uom=uc_pcs, purchase=buy, retail=sell, min_price=minp, min_stock=mins)
            casp_vars[sku] = v
        _post_demo_po_receipt(
            po_number="PO-CASP-001", grn_number="GRN-CASP-001", warehouse=wh_casp, supplier=s_casp,
            items=[
                (casp_vars["CASP-OIL-001"], "20", "9.00", "LOT-COIL-1", None),
                (casp_vars["CASP-BRK-002"], "8", "34.00", "LOT-CBRK-1", None),
            ],
            received_at=base_dt + timedelta(days=9), actor=other_owner,
        )

        self.stdout.write(
            self.style.SUCCESS(
                f"Mise catalog seed complete: products={Product.objects.count()}, "
                f"variants={ProductVariant.objects.count()}, suppliers={Supplier.objects.count()}, "
                f"batches={StockBatch.objects.count()}, balances={StockBalance.objects.count()}, "
                f"receipts={GoodsReceipt.objects.count()}"
            )
        )
