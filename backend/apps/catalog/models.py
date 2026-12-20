"""Universal multi-tenant product catalog models (zero Odoo dependency)."""

from __future__ import annotations

import re
from decimal import Decimal

from django.core.exceptions import ValidationError
from django.core.validators import MinValueValidator
from django.db import models
from django.db.models import Q

from apps.common.models import TimeStampedUUIDModel
from apps.profiles.templates_registry import MODE_CHOICES


class ProductType(models.TextChoices):
    GOODS = "goods", "Goods"
    SERVICE = "service", "Service"
    INGREDIENT = "ingredient", "Ingredient"
    DISH = "dish", "Dish"
    SEMI_FINISHED = "semi_finished", "Semi-Finished"
    BUNDLE = "bundle", "Bundle"


class AttributeDataType(models.TextChoices):
    TEXT = "text", "Text"
    NUMBER = "number", "Integer"
    DECIMAL = "decimal", "Decimal"
    SELECT = "select", "Select"
    BOOLEAN = "boolean", "Boolean"
    DATE = "date", "Date"


class BarcodeType(models.TextChoices):
    EAN13 = "ean13", "EAN-13"
    EAN8 = "ean8", "EAN-8"
    UPC = "upc", "UPC"
    CODE128 = "code128", "Code 128"
    INTERNAL = "internal", "Internal"
    QR = "qr", "QR"


class _CompanyScopedModel(TimeStampedUUIDModel):
    organization = models.ForeignKey(
        "tenancy.Organization",
        on_delete=models.CASCADE,
        related_name="%(app_label)s_%(class)s_set",
    )
    company = models.ForeignKey(
        "tenancy.Company",
        on_delete=models.CASCADE,
        related_name="%(app_label)s_%(class)s_set",
    )

    class Meta:
        abstract = True

    def _sync_org_from_company(self) -> None:
        if self.company_id and not self.organization_id:
            self.organization_id = self.company.organization_id
        if self.company_id and self.organization_id != self.company.organization_id:
            raise ValidationError("Organization must match company organization.")


class UnitOfMeasure(_CompanyScopedModel):
    code = models.CharField(max_length=24)
    name_i18n = models.JSONField(default=dict)
    symbol = models.CharField(max_length=16)
    precision = models.PositiveSmallIntegerField(default=0)
    is_active = models.BooleanField(default=True)

    class Meta:
        db_table = "mise_uoms"
        ordering = ["code"]
        constraints = [
            models.UniqueConstraint(fields=["company", "code"], name="uniq_uom_code_per_company"),
            models.CheckConstraint(condition=Q(precision__lte=4), name="chk_uom_precision_lte_4"),
        ]

    def clean(self) -> None:
        self._sync_org_from_company()

    def save(self, *args, **kwargs):
        self._sync_org_from_company()
        self.full_clean()
        super().save(*args, **kwargs)

    def __str__(self) -> str:
        return f"{self.symbol} ({self.code})"


class UnitConversion(_CompanyScopedModel):
    from_uom = models.ForeignKey(UnitOfMeasure, on_delete=models.CASCADE, related_name="conversions_from")
    to_uom = models.ForeignKey(UnitOfMeasure, on_delete=models.CASCADE, related_name="conversions_to")
    factor = models.DecimalField(
        max_digits=18,
        decimal_places=6,
        validators=[MinValueValidator(Decimal("0.000001"))],
    )
    is_active = models.BooleanField(default=True)

    class Meta:
        db_table = "mise_uom_conversions"
        ordering = ["from_uom__code", "to_uom__code"]
        constraints = [
            models.UniqueConstraint(
                fields=["company", "from_uom", "to_uom"],
                name="uniq_uom_conversion_pair",
            ),
            models.CheckConstraint(condition=Q(factor__gt=0), name="chk_uom_factor_positive"),
            models.CheckConstraint(condition=~Q(from_uom=models.F("to_uom")), name="chk_uom_conversion_distinct"),
        ]

    def clean(self) -> None:
        self._sync_org_from_company()
        if self.from_uom_id == self.to_uom_id:
            raise ValidationError("Source and target units must be different.")
        if self.from_uom_id and self.from_uom.company_id != self.company_id:
            raise ValidationError("Source unit must belong to the same company.")
        if self.to_uom_id and self.to_uom.company_id != self.company_id:
            raise ValidationError("Target unit must belong to the same company.")

    def save(self, *args, **kwargs):
        self._sync_org_from_company()
        self.full_clean()
        super().save(*args, **kwargs)


class Brand(_CompanyScopedModel):
    code = models.SlugField(max_length=48)
    name = models.CharField(max_length=120)
    description = models.TextField(blank=True, default="")
    is_active = models.BooleanField(default=True)

    class Meta:
        db_table = "mise_brands"
        ordering = ["name"]
        constraints = [
            models.UniqueConstraint(fields=["company", "code"], name="uniq_brand_code_per_company"),
        ]

    def clean(self) -> None:
        self._sync_org_from_company()

    def save(self, *args, **kwargs):
        self._sync_org_from_company()
        self.full_clean()
        super().save(*args, **kwargs)

    def __str__(self) -> str:
        return self.name


class Category(_CompanyScopedModel):
    """Hierarchical product category supporting parent/subcategories."""

    parent = models.ForeignKey(
        "self",
        on_delete=models.PROTECT,
        null=True,
        blank=True,
        related_name="children",
    )
    code = models.SlugField(max_length=64)
    name_i18n = models.JSONField(default=dict)
    applies_to_mode = models.CharField(max_length=20, choices=MODE_CHOICES, default="retail")
    sort_order = models.PositiveIntegerField(default=100)
    is_active = models.BooleanField(default=True)

    class Meta:
        db_table = "mise_catalog_categories"
        ordering = ["sort_order", "code"]
        constraints = [
            models.UniqueConstraint(fields=["company", "code"], name="uniq_catalog_cat_code_per_company"),
        ]

    def clean(self) -> None:
        self._sync_org_from_company()
        if self.parent_id:
            if self.parent_id == self.id:
                raise ValidationError("Category cannot be its own parent.")
            if self.parent.company_id != self.company_id:
                raise ValidationError("Parent category must belong to the same company.")
            cursor = self.parent
            visited = {self.id} if self.id else set()
            while cursor is not None:
                if cursor.id in visited:
                    raise ValidationError("Circular category hierarchy is not allowed.")
                visited.add(cursor.id)
                cursor = cursor.parent

    def save(self, *args, **kwargs):
        self._sync_org_from_company()
        self.full_clean()
        super().save(*args, **kwargs)

    def __str__(self) -> str:
        return self.name_i18n.get("ru") or self.name_i18n.get("en") or self.code


class AttributeDefinition(_CompanyScopedModel):
    """Dynamic typed attribute schema configurable by admins without code changes."""

    code = models.SlugField(max_length=64)
    name_i18n = models.JSONField(default=dict)
    data_type = models.CharField(max_length=16, choices=AttributeDataType.choices, default=AttributeDataType.TEXT)
    unit_label = models.CharField(max_length=24, blank=True, default="")
    # For select: [{"value": "winter", "label_i18n": {"ru": "Зима", "az": "Qış", "en": "Winter"}}]
    options = models.JSONField(default=list, blank=True)
    # Optional rules: {"min": 0, "max": 9999, "pattern": "^[A-Z0-9]+$", "required": false}
    validation_rules = models.JSONField(default=dict, blank=True)
    is_variant_axis = models.BooleanField(default=False)
    is_batch_level = models.BooleanField(default=False)
    sort_order = models.PositiveIntegerField(default=100)
    is_active = models.BooleanField(default=True)

    class Meta:
        db_table = "mise_attribute_definitions"
        ordering = ["sort_order", "code"]
        constraints = [
            models.UniqueConstraint(fields=["company", "code"], name="uniq_attr_def_code_per_company"),
        ]

    def clean(self) -> None:
        self._sync_org_from_company()
        if self.data_type == AttributeDataType.SELECT and self.options:
            if not isinstance(self.options, list):
                raise ValidationError({"options": "Select options must be a list."})
            for opt in self.options:
                if not isinstance(opt, dict) or not opt.get("value"):
                    raise ValidationError({"options": "Each option must be an object with a non-empty 'value'."})
        rules = self.validation_rules or {}
        if rules.get("pattern"):
            try:
                re.compile(str(rules["pattern"]))
            except re.error as exc:
                raise ValidationError({"validation_rules": f"Invalid regex pattern: {exc}"})

    def save(self, *args, **kwargs):
        self._sync_org_from_company()
        self.full_clean()
        super().save(*args, **kwargs)

    def __str__(self) -> str:
        return f"{self.code} ({self.data_type})"


class Product(_CompanyScopedModel):
    """Master catalog item supporting goods, services, ingredients, dishes, semi-finished, and bundles."""

    name = models.CharField(max_length=200)
    name_i18n = models.JSONField(default=dict, blank=True)
    sku = models.CharField(max_length=64)
    product_type = models.CharField(max_length=20, choices=ProductType.choices, default=ProductType.GOODS)
    category = models.ForeignKey(Category, on_delete=models.SET_NULL, null=True, blank=True, related_name="products")
    brand = models.ForeignKey(Brand, on_delete=models.SET_NULL, null=True, blank=True, related_name="products")
    base_uom = models.ForeignKey(UnitOfMeasure, on_delete=models.PROTECT, related_name="products")

    purchase_price = models.DecimalField(
        max_digits=18, decimal_places=4, default=Decimal("0.0000"), validators=[MinValueValidator(Decimal("0"))]
    )
    retail_price = models.DecimalField(
        max_digits=18, decimal_places=4, default=Decimal("0.0000"), validators=[MinValueValidator(Decimal("0"))]
    )
    min_price = models.DecimalField(
        max_digits=18, decimal_places=4, default=Decimal("0.0000"), validators=[MinValueValidator(Decimal("0"))]
    )

    track_inventory = models.BooleanField(default=True)
    track_batches = models.BooleanField(default=True)
    track_expiry = models.BooleanField(default=False)
    min_stock_qty = models.DecimalField(
        max_digits=18, decimal_places=4, default=Decimal("0.0000"), validators=[MinValueValidator(Decimal("0"))]
    )

    description = models.TextField(blank=True, default="")
    # Reserved extension point for future Sprint 04 recipes/BOM, modifiers, and bundle components.
    extension_metadata = models.JSONField(default=dict, blank=True)
    is_archived = models.BooleanField(default=False)
    is_active = models.BooleanField(default=True)

    class Meta:
        db_table = "mise_products"
        ordering = ["name"]
        indexes = [
            models.Index(fields=["company", "is_archived", "product_type"], name="idx_prod_comp_arch_type"),
            models.Index(fields=["company", "name"], name="idx_prod_comp_name"),
        ]
        constraints = [
            models.UniqueConstraint(fields=["company", "sku"], name="uniq_product_sku_per_company"),
            models.CheckConstraint(condition=Q(purchase_price__gte=0), name="chk_prod_purchase_gte_0"),
            models.CheckConstraint(condition=Q(retail_price__gte=0), name="chk_prod_retail_gte_0"),
            models.CheckConstraint(condition=Q(min_price__gte=0), name="chk_prod_min_gte_0"),
            models.CheckConstraint(condition=Q(min_stock_qty__gte=0), name="chk_prod_min_stock_gte_0"),
        ]

    def clean(self) -> None:
        self._sync_org_from_company()
        if self.category_id and self.category.company_id != self.company_id:
            raise ValidationError("Category must belong to the same company.")
        if self.brand_id and self.brand.company_id != self.company_id:
            raise ValidationError("Brand must belong to the same company.")
        if self.base_uom_id and self.base_uom.company_id != self.company_id:
            raise ValidationError("Unit of measure must belong to the same company.")
        if self.retail_price > 0 and self.min_price > self.retail_price:
            raise ValidationError({"min_price": "Minimum price cannot exceed retail price."})
        if self.product_type == ProductType.SERVICE:
            self.track_inventory = False
            self.track_batches = False
            self.track_expiry = False

    def save(self, *args, **kwargs):
        self._sync_org_from_company()
        if not self.name_i18n:
            self.name_i18n = {"ru": self.name, "az": self.name, "en": self.name}
        self.full_clean()
        super().save(*args, **kwargs)

    def __str__(self) -> str:
        return f"{self.sku} — {self.name}"


class ProductVariant(_CompanyScopedModel):
    """Sellable/stockable SKU variant of a Product."""

    product = models.ForeignKey(Product, on_delete=models.CASCADE, related_name="variants")
    name = models.CharField(max_length=200)
    sku = models.CharField(max_length=64)
    purchase_price = models.DecimalField(
        max_digits=18, decimal_places=4, null=True, blank=True, validators=[MinValueValidator(Decimal("0"))]
    )
    retail_price = models.DecimalField(
        max_digits=18, decimal_places=4, null=True, blank=True, validators=[MinValueValidator(Decimal("0"))]
    )
    min_price = models.DecimalField(
        max_digits=18, decimal_places=4, null=True, blank=True, validators=[MinValueValidator(Decimal("0"))]
    )
    min_stock_qty = models.DecimalField(
        max_digits=18, decimal_places=4, null=True, blank=True, validators=[MinValueValidator(Decimal("0"))]
    )
    is_default = models.BooleanField(default=False)
    is_archived = models.BooleanField(default=False)
    is_active = models.BooleanField(default=True)

    class Meta:
        db_table = "mise_product_variants"
        ordering = ["-is_default", "sku"]
        constraints = [
            models.UniqueConstraint(fields=["company", "sku"], name="uniq_variant_sku_per_company"),
            models.CheckConstraint(
                condition=Q(purchase_price__isnull=True) | Q(purchase_price__gte=0),
                name="chk_var_purchase_gte_0",
            ),
            models.CheckConstraint(
                condition=Q(retail_price__isnull=True) | Q(retail_price__gte=0),
                name="chk_var_retail_gte_0",
            ),
            models.CheckConstraint(
                condition=Q(min_price__isnull=True) | Q(min_price__gte=0),
                name="chk_var_min_gte_0",
            ),
            models.CheckConstraint(
                condition=Q(min_stock_qty__isnull=True) | Q(min_stock_qty__gte=0),
                name="chk_var_min_stock_gte_0",
            ),
        ]

    @property
    def effective_purchase_price(self) -> Decimal:
        return self.purchase_price if self.purchase_price is not None else self.product.purchase_price

    @property
    def effective_retail_price(self) -> Decimal:
        return self.retail_price if self.retail_price is not None else self.product.retail_price

    @property
    def effective_min_price(self) -> Decimal:
        return self.min_price if self.min_price is not None else self.product.min_price

    @property
    def effective_min_stock_qty(self) -> Decimal:
        return self.min_stock_qty if self.min_stock_qty is not None else self.product.min_stock_qty

    def clean(self) -> None:
        if self.product_id:
            if not self.company_id:
                self.company_id = self.product.company_id
            if not self.organization_id:
                self.organization_id = self.product.organization_id
            if self.company_id != self.product.company_id:
                raise ValidationError("Variant company must match product company.")
        self._sync_org_from_company()
        retail = self.retail_price if self.retail_price is not None else (self.product.retail_price if self.product_id else Decimal("0"))
        min_p = self.min_price if self.min_price is not None else (self.product.min_price if self.product_id else Decimal("0"))
        if retail > 0 and min_p > retail:
            raise ValidationError({"min_price": "Minimum price cannot exceed retail price."})

    def save(self, *args, **kwargs):
        if self.product_id:
            if not self.company_id:
                self.company_id = self.product.company_id
            if not self.organization_id:
                self.organization_id = self.product.organization_id
        self.full_clean()
        super().save(*args, **kwargs)

    def __str__(self) -> str:
        return f"{self.sku} — {self.name}"


class AttributeValue(_CompanyScopedModel):
    """Typed attribute value attached to a Product or ProductVariant with strict schema validation."""

    product = models.ForeignKey(Product, on_delete=models.CASCADE, related_name="attribute_values")
    variant = models.ForeignKey(
        ProductVariant, on_delete=models.CASCADE, null=True, blank=True, related_name="attribute_values"
    )
    attribute = models.ForeignKey(AttributeDefinition, on_delete=models.PROTECT, related_name="values")

    value_text = models.CharField(max_length=255, blank=True, default="")
    value_decimal = models.DecimalField(max_digits=18, decimal_places=4, null=True, blank=True)
    value_boolean = models.BooleanField(null=True, blank=True)
    value_date = models.DateField(null=True, blank=True)
    value_option = models.CharField(max_length=120, blank=True, default="")
    display_value = models.CharField(max_length=255, blank=True, default="")

    class Meta:
        db_table = "mise_attribute_values"
        constraints = [
            models.UniqueConstraint(
                fields=["variant", "attribute"],
                condition=Q(variant__isnull=False),
                name="uniq_attr_value_per_variant",
            ),
            models.UniqueConstraint(
                fields=["product", "attribute"],
                condition=Q(variant__isnull=True),
                name="uniq_attr_value_per_product",
            ),
        ]

    def clean(self) -> None:
        if self.product_id and not self.company_id:
            self.company_id = self.product.company_id
        if self.product_id and not self.organization_id:
            self.organization_id = self.product.organization_id
        self._sync_org_from_company()
        if self.variant_id and self.variant.product_id != self.product_id:
            raise ValidationError("Variant must belong to the selected product.")
        if self.attribute_id and self.attribute.company_id != self.company_id:
            raise ValidationError("Attribute definition must belong to the same company.")
        if not self.attribute_id:
            return

        dt = self.attribute.data_type
        rules = self.attribute.validation_rules or {}

        if dt == AttributeDataType.TEXT:
            if not self.value_text and rules.get("required"):
                raise ValidationError("Value is required for this text attribute.")
            if rules.get("pattern") and self.value_text:
                if not re.match(str(rules["pattern"]), self.value_text):
                    raise ValidationError(f"Value does not match required pattern: {rules['pattern']}")
            self.display_value = self.value_text
            self.value_decimal = None
            self.value_boolean = None
            self.value_date = None
            self.value_option = ""
        elif dt in (AttributeDataType.NUMBER, AttributeDataType.DECIMAL):
            if self.value_decimal is None:
                raise ValidationError("Numeric value is required for this attribute.")
            if dt == AttributeDataType.NUMBER and self.value_decimal != self.value_decimal.to_integral_value():
                raise ValidationError("Integer attribute cannot contain fractional digits.")
            if "min" in rules and self.value_decimal < Decimal(str(rules["min"])):
                raise ValidationError(f"Value must be >= {rules['min']}.")
            if "max" in rules and self.value_decimal > Decimal(str(rules["max"])):
                raise ValidationError(f"Value must be <= {rules['max']}.")
            unit = f" {self.attribute.unit_label}" if self.attribute.unit_label else ""
            formatted = str(int(self.value_decimal)) if dt == AttributeDataType.NUMBER else str(self.value_decimal.normalize())
            self.display_value = f"{formatted}{unit}"
            self.value_text = ""
            self.value_boolean = None
            self.value_date = None
            self.value_option = ""
        elif dt == AttributeDataType.SELECT:
            allowed = {str(o["value"]) for o in (self.attribute.options or []) if isinstance(o, dict) and "value" in o}
            if not self.value_option:
                raise ValidationError("Option value is required for select attribute.")
            if allowed and self.value_option not in allowed:
                raise ValidationError(f"Invalid option '{self.value_option}'. Allowed: {sorted(allowed)}")
            self.display_value = self.value_option
            self.value_text = ""
            self.value_decimal = None
            self.value_boolean = None
            self.value_date = None
        elif dt == AttributeDataType.BOOLEAN:
            if self.value_boolean is None:
                raise ValidationError("Boolean value is required for boolean attribute.")
            self.display_value = "true" if self.value_boolean else "false"
            self.value_text = ""
            self.value_decimal = None
            self.value_date = None
            self.value_option = ""
        elif dt == AttributeDataType.DATE:
            if self.value_date is None:
                raise ValidationError("Date value is required for date attribute.")
            self.display_value = self.value_date.isoformat()
            self.value_text = ""
            self.value_decimal = None
            self.value_boolean = None
            self.value_option = ""

    def save(self, *args, **kwargs):
        if self.product_id and not self.company_id:
            self.company_id = self.product.company_id
        if self.product_id and not self.organization_id:
            self.organization_id = self.product.organization_id
        self.full_clean()
        super().save(*args, **kwargs)


class Barcode(_CompanyScopedModel):
    product = models.ForeignKey(Product, on_delete=models.CASCADE, related_name="barcodes")
    variant = models.ForeignKey(
        ProductVariant, on_delete=models.CASCADE, null=True, blank=True, related_name="barcodes"
    )
    code = models.CharField(max_length=64)
    barcode_type = models.CharField(max_length=16, choices=BarcodeType.choices, default=BarcodeType.EAN13)
    is_primary = models.BooleanField(default=False)
    is_active = models.BooleanField(default=True)

    class Meta:
        db_table = "mise_barcodes"
        ordering = ["-is_primary", "code"]
        constraints = [
            models.UniqueConstraint(fields=["company", "code"], name="uniq_barcode_per_company"),
        ]

    def clean(self) -> None:
        if self.product_id and not self.company_id:
            self.company_id = self.product.company_id
        if self.product_id and not self.organization_id:
            self.organization_id = self.product.organization_id
        self._sync_org_from_company()
        if self.variant_id and self.variant.product_id != self.product_id:
            raise ValidationError("Barcode variant must belong to the selected product.")

    def save(self, *args, **kwargs):
        if self.product_id and not self.company_id:
            self.company_id = self.product.company_id
        if self.product_id and not self.organization_id:
            self.organization_id = self.product.organization_id
        self.full_clean()
        super().save(*args, **kwargs)

    def __str__(self) -> str:
        return self.code


class PriceList(_CompanyScopedModel):
    branch = models.ForeignKey(
        "tenancy.Branch", on_delete=models.CASCADE, null=True, blank=True, related_name="price_lists"
    )
    code = models.SlugField(max_length=48)
    name = models.CharField(max_length=120)
    currency = models.CharField(max_length=3, default="AZN")
    is_default = models.BooleanField(default=False)
    valid_from = models.DateField(null=True, blank=True)
    valid_to = models.DateField(null=True, blank=True)
    is_active = models.BooleanField(default=True)

    class Meta:
        db_table = "mise_price_lists"
        ordering = ["-is_default", "name"]
        constraints = [
            models.UniqueConstraint(fields=["company", "code"], name="uniq_pricelist_code_per_company"),
        ]

    def clean(self) -> None:
        self._sync_org_from_company()
        if self.branch_id and self.branch.company_id != self.company_id:
            raise ValidationError("Price list branch must belong to the same company.")
        if self.valid_from and self.valid_to and self.valid_to < self.valid_from:
            raise ValidationError("valid_to cannot precede valid_from.")

    def save(self, *args, **kwargs):
        self._sync_org_from_company()
        self.full_clean()
        super().save(*args, **kwargs)

    def __str__(self) -> str:
        return f"{self.name} ({self.currency})"


class PriceListItem(_CompanyScopedModel):
    price_list = models.ForeignKey(PriceList, on_delete=models.CASCADE, related_name="items")
    product = models.ForeignKey(Product, on_delete=models.CASCADE, related_name="price_list_items")
    variant = models.ForeignKey(
        ProductVariant, on_delete=models.CASCADE, null=True, blank=True, related_name="price_list_items"
    )
    price = models.DecimalField(
        max_digits=18, decimal_places=4, validators=[MinValueValidator(Decimal("0"))]
    )
    min_qty = models.DecimalField(
        max_digits=18, decimal_places=4, default=Decimal("1.0000"), validators=[MinValueValidator(Decimal("0"))]
    )
    valid_from = models.DateField(null=True, blank=True)
    valid_to = models.DateField(null=True, blank=True)

    class Meta:
        db_table = "mise_price_list_items"
        ordering = ["product__name", "min_qty"]
        constraints = [
            models.CheckConstraint(condition=Q(price__gte=0), name="chk_pli_price_gte_0"),
            models.CheckConstraint(condition=Q(min_qty__gte=0), name="chk_pli_min_qty_gte_0"),
        ]

    def clean(self) -> None:
        if self.price_list_id and not self.company_id:
            self.company_id = self.price_list.company_id
        if self.price_list_id and not self.organization_id:
            self.organization_id = self.price_list.organization_id
        self._sync_org_from_company()
        if self.product_id and self.product.company_id != self.company_id:
            raise ValidationError("Product must belong to the price list company.")
        if self.variant_id and self.variant.product_id != self.product_id:
            raise ValidationError("Variant must belong to the selected product.")

    def save(self, *args, **kwargs):
        if self.price_list_id and not self.company_id:
            self.company_id = self.price_list.company_id
        if self.price_list_id and not self.organization_id:
            self.organization_id = self.price_list.organization_id
        self.full_clean()
        super().save(*args, **kwargs)


class ProductImage(_CompanyScopedModel):
    product = models.ForeignKey(Product, on_delete=models.CASCADE, related_name="images")
    variant = models.ForeignKey(
        ProductVariant, on_delete=models.CASCADE, null=True, blank=True, related_name="images"
    )
    image_url = models.CharField(max_length=500)
    alt_text = models.CharField(max_length=200, blank=True, default="")
    sort_order = models.PositiveIntegerField(default=0)
    is_primary = models.BooleanField(default=False)

    class Meta:
        db_table = "mise_product_images"
        ordering = ["-is_primary", "sort_order", "created_at"]

    def clean(self) -> None:
        if self.product_id and not self.company_id:
            self.company_id = self.product.company_id
        if self.product_id and not self.organization_id:
            self.organization_id = self.product.organization_id
        self._sync_org_from_company()
        if self.variant_id and self.variant.product_id != self.product_id:
            raise ValidationError("Image variant must belong to the selected product.")

    def save(self, *args, **kwargs):
        if self.product_id and not self.company_id:
            self.company_id = self.product.company_id
        if self.product_id and not self.organization_id:
            self.organization_id = self.product.organization_id
        self.full_clean()
        super().save(*args, **kwargs)
