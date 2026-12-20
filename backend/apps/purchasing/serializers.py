from __future__ import annotations

from rest_framework import serializers

from .models import (
    GoodsReceipt,
    GoodsReceiptLine,
    PurchaseOrder,
    PurchaseOrderLine,
    Supplier,
    SupplierContact,
)


class _CostRedactMixin:
    cost_fields: tuple[str, ...] = ()

    def to_representation(self, instance):
        data = super().to_representation(instance)
        if not self.context.get("include_cost", False):
            for field in self.cost_fields:
                data.pop(field, None)
        return data


class SupplierContactSerializer(serializers.ModelSerializer):
    class Meta:
        model = SupplierContact
        fields = ("id", "supplier", "full_name", "role_title", "phone", "email", "is_primary")
        read_only_fields = ("id",)


class SupplierSerializer(serializers.ModelSerializer):
    contacts = SupplierContactSerializer(many=True, read_only=True)
    orders_count = serializers.IntegerField(source="purchase_orders.count", read_only=True)
    receipts_count = serializers.IntegerField(source="goods_receipts.count", read_only=True)

    class Meta:
        model = Supplier
        fields = (
            "id",
            "organization",
            "company",
            "code",
            "name",
            "legal_name",
            "tax_id",
            "phone",
            "email",
            "address",
            "payment_terms_days",
            "notes",
            "is_active",
            "contacts",
            "orders_count",
            "receipts_count",
            "created_at",
        )
        read_only_fields = ("id", "organization", "created_at")


class PurchaseOrderLineSerializer(_CostRedactMixin, serializers.ModelSerializer):
    cost_fields = ("unit_price", "line_total")
    product_name = serializers.CharField(source="product.name", read_only=True)
    variant_sku = serializers.CharField(source="variant.sku", read_only=True)
    variant_name = serializers.CharField(source="variant.name", read_only=True)
    remaining_qty = serializers.SerializerMethodField()

    class Meta:
        model = PurchaseOrderLine
        fields = (
            "id",
            "product",
            "product_name",
            "variant",
            "variant_sku",
            "variant_name",
            "uom",
            "ordered_qty",
            "received_qty",
            "remaining_qty",
            "unit_price",
            "line_total",
        )
        read_only_fields = ("id", "received_qty", "line_total")

    def get_remaining_qty(self, obj) -> str:
        return str(obj.ordered_qty - obj.received_qty)


class PurchaseOrderSerializer(_CostRedactMixin, serializers.ModelSerializer):
    cost_fields = ("subtotal_amount",)
    supplier_name = serializers.CharField(source="supplier.name", read_only=True)
    warehouse_name = serializers.CharField(source="warehouse.name", read_only=True)
    branch_name = serializers.CharField(source="branch.name", read_only=True)
    lines = PurchaseOrderLineSerializer(many=True, read_only=True)

    class Meta:
        model = PurchaseOrder
        fields = (
            "id",
            "company",
            "branch",
            "branch_name",
            "warehouse",
            "warehouse_name",
            "supplier",
            "supplier_name",
            "number",
            "status",
            "currency",
            "expected_date",
            "subtotal_amount",
            "notes",
            "ordered_at",
            "lines",
            "created_at",
        )
        read_only_fields = ("id", "company", "branch", "subtotal_amount", "ordered_at", "created_at")


class GoodsReceiptLineSerializer(_CostRedactMixin, serializers.ModelSerializer):
    cost_fields = ("unit_cost", "line_total")
    product_name = serializers.CharField(source="product.name", read_only=True)
    variant_sku = serializers.CharField(source="variant.sku", read_only=True)
    variant_name = serializers.CharField(source="variant.name", read_only=True)

    class Meta:
        model = GoodsReceiptLine
        fields = (
            "id",
            "purchase_order_line",
            "product",
            "product_name",
            "variant",
            "variant_sku",
            "variant_name",
            "qty",
            "unit_cost",
            "line_total",
            "batch_number",
            "expiry_date",
            "stock_batch_id",
        )
        read_only_fields = ("id", "line_total", "stock_batch_id")


class GoodsReceiptSerializer(_CostRedactMixin, serializers.ModelSerializer):
    cost_fields = ("total_amount",)
    supplier_name = serializers.CharField(source="supplier.name", read_only=True)
    warehouse_name = serializers.CharField(source="warehouse.name", read_only=True)
    location_code = serializers.CharField(source="location.code", read_only=True)
    po_number = serializers.CharField(source="purchase_order.number", read_only=True, default=None)
    lines = GoodsReceiptLineSerializer(many=True, read_only=True)

    class Meta:
        model = GoodsReceipt
        fields = (
            "id",
            "company",
            "branch",
            "warehouse",
            "warehouse_name",
            "location",
            "location_code",
            "supplier",
            "supplier_name",
            "purchase_order",
            "po_number",
            "number",
            "status",
            "total_amount",
            "received_at",
            "posted_at",
            "notes",
            "lines",
            "created_at",
        )
        read_only_fields = ("id", "company", "branch", "status", "total_amount", "posted_at", "created_at")


class PriceHistoryItemSerializer(serializers.ModelSerializer):
    supplier_name = serializers.CharField(source="goods_receipt.supplier.name", read_only=True)
    receipt_number = serializers.CharField(source="goods_receipt.number", read_only=True)
    received_at = serializers.DateTimeField(source="goods_receipt.received_at", read_only=True)
    product_name = serializers.CharField(source="product.name", read_only=True)
    variant_sku = serializers.CharField(source="variant.sku", read_only=True)
    currency = serializers.CharField(source="goods_receipt.company.currency", read_only=True)

    class Meta:
        model = GoodsReceiptLine
        fields = (
            "id",
            "receipt_number",
            "received_at",
            "supplier_name",
            "product",
            "product_name",
            "variant",
            "variant_sku",
            "qty",
            "unit_cost",
            "line_total",
            "batch_number",
            "currency",
        )
