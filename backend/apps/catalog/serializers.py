"""DRF serializers for Mise Product Catalog with strict cost-price redaction."""

from __future__ import annotations

from decimal import Decimal

from rest_framework import serializers

from .models import (
    AttributeDefinition,
    AttributeValue,
    Barcode,
    Brand,
    Category,
    PriceList,
    PriceListItem,
    Product,
    ProductImage,
    ProductVariant,
    UnitConversion,
    UnitOfMeasure,
)


class _CostMaskMixin:
    """Omits purchase_price completely from API responses unless caller holds finance.view_cost."""

    cost_fields: tuple[str, ...] = ("purchase_price",)

    def to_representation(self, instance):
        data = super().to_representation(instance)
        if not self.context.get("include_cost", False):
            for field in self.cost_fields:
                data.pop(field, None)
        return data


class UnitOfMeasureSerializer(serializers.ModelSerializer):
    class Meta:
        model = UnitOfMeasure
        fields = ("id", "organization", "company", "code", "name_i18n", "symbol", "precision", "is_active", "created_at")
        read_only_fields = ("id", "organization", "created_at")


class UnitConversionSerializer(serializers.ModelSerializer):
    from_uom_symbol = serializers.CharField(source="from_uom.symbol", read_only=True)
    to_uom_symbol = serializers.CharField(source="to_uom.symbol", read_only=True)

    class Meta:
        model = UnitConversion
        fields = (
            "id",
            "organization",
            "company",
            "from_uom",
            "from_uom_symbol",
            "to_uom",
            "to_uom_symbol",
            "factor",
            "is_active",
        )
        read_only_fields = ("id", "organization")


class BrandSerializer(serializers.ModelSerializer):
    products_count = serializers.IntegerField(source="products.count", read_only=True)

    class Meta:
        model = Brand
        fields = ("id", "organization", "company", "code", "name", "description", "is_active", "products_count", "created_at")
        read_only_fields = ("id", "organization", "created_at")


class CategorySerializer(serializers.ModelSerializer):
    parent_code = serializers.CharField(source="parent.code", read_only=True, default=None)
    products_count = serializers.IntegerField(source="products.count", read_only=True)

    class Meta:
        model = Category
        fields = (
            "id",
            "organization",
            "company",
            "parent",
            "parent_code",
            "code",
            "name_i18n",
            "applies_to_mode",
            "sort_order",
            "is_active",
            "products_count",
        )
        read_only_fields = ("id", "organization")


class AttributeDefinitionSerializer(serializers.ModelSerializer):
    class Meta:
        model = AttributeDefinition
        fields = (
            "id",
            "organization",
            "company",
            "code",
            "name_i18n",
            "data_type",
            "unit_label",
            "options",
            "validation_rules",
            "is_variant_axis",
            "is_batch_level",
            "sort_order",
            "is_active",
            "created_at",
        )
        read_only_fields = ("id", "organization", "created_at")


class AttributeValueSerializer(serializers.ModelSerializer):
    attribute_code = serializers.CharField(source="attribute.code", read_only=True)
    attribute_name_i18n = serializers.JSONField(source="attribute.name_i18n", read_only=True)
    data_type = serializers.CharField(source="attribute.data_type", read_only=True)
    unit_label = serializers.CharField(source="attribute.unit_label", read_only=True)

    class Meta:
        model = AttributeValue
        fields = (
            "id",
            "product",
            "variant",
            "attribute",
            "attribute_code",
            "attribute_name_i18n",
            "data_type",
            "unit_label",
            "value_text",
            "value_decimal",
            "value_boolean",
            "value_date",
            "value_option",
            "display_value",
        )
        read_only_fields = ("id", "display_value")


class BarcodeSerializer(serializers.ModelSerializer):
    class Meta:
        model = Barcode
        fields = ("id", "organization", "company", "product", "variant", "code", "barcode_type", "is_primary", "is_active")
        read_only_fields = ("id", "organization")


class ProductImageSerializer(serializers.ModelSerializer):
    class Meta:
        model = ProductImage
        fields = ("id", "product", "variant", "image_url", "alt_text", "sort_order", "is_primary")
        read_only_fields = ("id",)


class ProductVariantSerializer(_CostMaskMixin, serializers.ModelSerializer):
    cost_fields = ("purchase_price", "effective_purchase_price")
    effective_purchase_price = serializers.DecimalField(max_digits=18, decimal_places=4, read_only=True)
    effective_retail_price = serializers.DecimalField(max_digits=18, decimal_places=4, read_only=True)
    effective_min_price = serializers.DecimalField(max_digits=18, decimal_places=4, read_only=True)
    effective_min_stock_qty = serializers.DecimalField(max_digits=18, decimal_places=4, read_only=True)
    barcodes = BarcodeSerializer(many=True, read_only=True)
    attribute_values = AttributeValueSerializer(many=True, read_only=True)

    class Meta:
        model = ProductVariant
        fields = (
            "id",
            "product",
            "name",
            "sku",
            "purchase_price",
            "effective_purchase_price",
            "retail_price",
            "effective_retail_price",
            "min_price",
            "effective_min_price",
            "min_stock_qty",
            "effective_min_stock_qty",
            "is_default",
            "is_archived",
            "is_active",
            "barcodes",
            "attribute_values",
        )
        read_only_fields = ("id",)


class ProductSerializer(_CostMaskMixin, serializers.ModelSerializer):
    cost_fields = ("purchase_price",)
    category_name_i18n = serializers.JSONField(source="category.name_i18n", read_only=True, default=None)
    brand_name = serializers.CharField(source="brand.name", read_only=True, default=None)
    base_uom_symbol = serializers.CharField(source="base_uom.symbol", read_only=True)
    base_uom_code = serializers.CharField(source="base_uom.code", read_only=True)
    variants = ProductVariantSerializer(many=True, read_only=True)
    barcodes = BarcodeSerializer(many=True, read_only=True)
    images = ProductImageSerializer(many=True, read_only=True)
    attribute_values = AttributeValueSerializer(many=True, read_only=True)
    variants_count = serializers.IntegerField(read_only=True, default=0)
    stock_scope = serializers.CharField(read_only=True, default="unspecified")
    stock_branch_id = serializers.CharField(read_only=True, allow_null=True, default=None)
    stock_on_hand = serializers.DecimalField(max_digits=18, decimal_places=4, read_only=True, allow_null=True, default=None)
    stock_reserved = serializers.DecimalField(max_digits=18, decimal_places=4, read_only=True, allow_null=True, default=None)
    stock_available = serializers.DecimalField(max_digits=18, decimal_places=4, read_only=True, allow_null=True, default=None)

    class Meta:
        model = Product
        fields = (
            "id",
            "organization",
            "company",
            "name",
            "name_i18n",
            "sku",
            "product_type",
            "category",
            "category_name_i18n",
            "brand",
            "brand_name",
            "base_uom",
            "base_uom_symbol",
            "base_uom_code",
            "purchase_price",
            "retail_price",
            "min_price",
            "track_inventory",
            "track_batches",
            "track_expiry",
            "min_stock_qty",
            "description",
            "extension_metadata",
            "is_archived",
            "is_active",
            "variants_count",
            "stock_scope",
            "stock_branch_id",
            "stock_on_hand",
            "stock_reserved",
            "stock_available",
            "variants",
            "barcodes",
            "images",
            "attribute_values",
            "created_at",
            "updated_at",
        )
        read_only_fields = ("id", "organization", "created_at", "updated_at")

    def validate(self, attrs):
        retail = attrs.get("retail_price", getattr(self.instance, "retail_price", Decimal("0")))
        min_p = attrs.get("min_price", getattr(self.instance, "min_price", Decimal("0")))
        if retail > 0 and min_p > retail:
            raise serializers.ValidationError({"min_price": "Minimum price cannot exceed retail price."})
        return attrs


class ProductListSerializer(_CostMaskMixin, serializers.ModelSerializer):
    """Compact list serializer for fast paginated catalog tables."""

    cost_fields = ("purchase_price",)
    category_name_i18n = serializers.JSONField(source="category.name_i18n", read_only=True, default=None)
    brand_name = serializers.CharField(source="brand.name", read_only=True, default=None)
    base_uom_symbol = serializers.CharField(source="base_uom.symbol", read_only=True)
    variants_count = serializers.IntegerField(read_only=True, default=0)
    stock_scope = serializers.CharField(read_only=True, default="unspecified")
    stock_branch_id = serializers.CharField(read_only=True, allow_null=True, default=None)
    stock_on_hand = serializers.DecimalField(max_digits=18, decimal_places=4, read_only=True, allow_null=True, default=None)
    stock_reserved = serializers.DecimalField(max_digits=18, decimal_places=4, read_only=True, allow_null=True, default=None)
    stock_available = serializers.DecimalField(max_digits=18, decimal_places=4, read_only=True, allow_null=True, default=None)
    primary_barcode = serializers.SerializerMethodField()
    default_variant_id = serializers.SerializerMethodField()

    class Meta:
        model = Product
        fields = (
            "id",
            "company",
            "name",
            "name_i18n",
            "sku",
            "product_type",
            "category",
            "category_name_i18n",
            "brand",
            "brand_name",
            "base_uom",
            "base_uom_symbol",
            "purchase_price",
            "retail_price",
            "min_price",
            "track_inventory",
            "track_batches",
            "track_expiry",
            "min_stock_qty",
            "is_archived",
            "is_active",
            "variants_count",
            "stock_scope",
            "stock_branch_id",
            "stock_on_hand",
            "stock_reserved",
            "stock_available",
            "primary_barcode",
            "default_variant_id",
            "updated_at",
        )

    def get_primary_barcode(self, obj) -> str:
        bc = obj.barcodes.filter(is_active=True).order_by("-is_primary", "code").first()
        return bc.code if bc else ""

    def get_default_variant_id(self, obj) -> str | None:
        v = obj.variants.filter(is_active=True).order_by("-is_default", "sku").first()
        return str(v.id) if v else None


class ProductBulkUpdateSerializer(serializers.Serializer):
    company_id = serializers.UUIDField()
    product_ids = serializers.ListField(child=serializers.UUIDField(), allow_empty=False)
    is_archived = serializers.BooleanField(required=False)
    category = serializers.UUIDField(required=False, allow_null=True)
    brand = serializers.UUIDField(required=False, allow_null=True)
    min_stock_qty = serializers.DecimalField(max_digits=18, decimal_places=4, required=False, min_value=Decimal("0"))
    retail_price_delta_percent = serializers.DecimalField(max_digits=6, decimal_places=2, required=False)


class PriceListItemSerializer(serializers.ModelSerializer):
    product_name = serializers.CharField(source="product.name", read_only=True)
    product_sku = serializers.CharField(source="product.sku", read_only=True)
    variant_sku = serializers.CharField(source="variant.sku", read_only=True, default=None)

    class Meta:
        model = PriceListItem
        fields = (
            "id",
            "price_list",
            "product",
            "product_name",
            "product_sku",
            "variant",
            "variant_sku",
            "price",
            "min_qty",
            "valid_from",
            "valid_to",
        )
        read_only_fields = ("id",)


class PriceListSerializer(serializers.ModelSerializer):
    items_count = serializers.IntegerField(source="items.count", read_only=True)
    branch_name = serializers.CharField(source="branch.name", read_only=True, default=None)

    class Meta:
        model = PriceList
        fields = (
            "id",
            "organization",
            "company",
            "branch",
            "branch_name",
            "code",
            "name",
            "currency",
            "is_default",
            "valid_from",
            "valid_to",
            "is_active",
            "items_count",
            "created_at",
        )
        read_only_fields = ("id", "organization", "created_at")
