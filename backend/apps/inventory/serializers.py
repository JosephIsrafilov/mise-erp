"""DRF serializers for Mise Inventory with strict cost-field omission when finance.view_cost is missing."""

from __future__ import annotations

from rest_framework import serializers

from .models import (
    InventoryCount,
    InventoryCountLine,
    StockAdjustment,
    StockAdjustmentLine,
    StockBalance,
    StockBatch,
    StockLocation,
    StockMovement,
    StockMovementBatchAllocation,
    StockReservation,
    StockTransfer,
    StockTransferLine,
)


class _CostRedactMixin:
    cost_fields: tuple[str, ...] = ()

    def to_representation(self, instance):
        data = super().to_representation(instance)
        if not self.context.get("include_cost", False):
            for field in self.cost_fields:
                data.pop(field, None)
        return data


class StockLocationSerializer(serializers.ModelSerializer):
    warehouse_name = serializers.CharField(source="warehouse.name", read_only=True)
    warehouse_code = serializers.CharField(source="warehouse.code", read_only=True)
    branch_name = serializers.CharField(source="branch.name", read_only=True)

    class Meta:
        model = StockLocation
        fields = (
            "id",
            "organization",
            "company",
            "branch",
            "branch_name",
            "warehouse",
            "warehouse_name",
            "warehouse_code",
            "code",
            "name",
            "location_type",
            "is_sellable",
            "is_default",
            "is_active",
        )
        read_only_fields = ("id", "organization", "company", "branch")


class StockBatchSerializer(_CostRedactMixin, serializers.ModelSerializer):
    cost_fields = ("unit_cost", "remaining_value")
    warehouse_name = serializers.CharField(source="warehouse.name", read_only=True)
    location_code = serializers.CharField(source="location.code", read_only=True)
    location_type = serializers.CharField(source="location.location_type", read_only=True)
    product_name = serializers.CharField(source="product.name", read_only=True)
    variant_sku = serializers.CharField(source="variant.sku", read_only=True)
    variant_name = serializers.CharField(source="variant.name", read_only=True)
    remaining_value = serializers.SerializerMethodField()

    class Meta:
        model = StockBatch
        fields = (
            "id",
            "warehouse",
            "warehouse_name",
            "location",
            "location_code",
            "location_type",
            "product",
            "product_name",
            "variant",
            "variant_sku",
            "variant_name",
            "batch_number",
            "received_at",
            "expiry_date",
            "unit_cost",
            "initial_qty",
            "remaining_qty",
            "remaining_value",
            "source_doc_type",
            "source_doc_id",
            "is_quarantined",
            "is_damaged",
        )

    def get_remaining_value(self, obj) -> str:
        return str((obj.remaining_qty * obj.unit_cost).quantize(obj.unit_cost))


class StockMovementAllocationSerializer(_CostRedactMixin, serializers.ModelSerializer):
    cost_fields = ("unit_cost", "total_cost")
    batch_number = serializers.CharField(source="batch.batch_number", read_only=True)
    expiry_date = serializers.DateField(source="batch.expiry_date", read_only=True)

    class Meta:
        model = StockMovementBatchAllocation
        fields = ("id", "batch", "batch_number", "expiry_date", "qty", "unit_cost", "total_cost")


class StockMovementSerializer(_CostRedactMixin, serializers.ModelSerializer):
    cost_fields = ("unit_cost", "total_cost")
    warehouse_name = serializers.CharField(source="warehouse.name", read_only=True)
    location_code = serializers.CharField(source="location.code", read_only=True)
    product_name = serializers.CharField(source="product.name", read_only=True)
    variant_sku = serializers.CharField(source="variant.sku", read_only=True)
    variant_name = serializers.CharField(source="variant.name", read_only=True)
    created_by_email = serializers.CharField(source="created_by.email", read_only=True, default=None)
    batch_allocations = StockMovementAllocationSerializer(many=True, read_only=True)

    class Meta:
        model = StockMovement
        fields = (
            "id",
            "branch",
            "warehouse",
            "warehouse_name",
            "location",
            "location_code",
            "product",
            "product_name",
            "variant",
            "variant_sku",
            "variant_name",
            "movement_type",
            "direction",
            "qty",
            "unit_cost",
            "total_cost",
            "reference_type",
            "reference_id",
            "reference_code",
            "reversal_of",
            "notes",
            "posted_at",
            "created_by_email",
            "batch_allocations",
        )


class StockBalanceSerializer(_CostRedactMixin, serializers.ModelSerializer):
    cost_fields = ("total_value", "avg_unit_cost")
    warehouse_name = serializers.CharField(source="warehouse.name", read_only=True)
    warehouse_code = serializers.CharField(source="warehouse.code", read_only=True)
    location_code = serializers.CharField(source="location.code", read_only=True)
    location_type = serializers.CharField(source="location.location_type", read_only=True)
    product_name = serializers.CharField(source="product.name", read_only=True)
    product_sku = serializers.CharField(source="product.sku", read_only=True)
    variant_sku = serializers.CharField(source="variant.sku", read_only=True)
    variant_name = serializers.CharField(source="variant.name", read_only=True)
    uom_symbol = serializers.CharField(source="product.base_uom.symbol", read_only=True)
    min_stock_qty = serializers.DecimalField(source="variant.effective_min_stock_qty", max_digits=18, decimal_places=4, read_only=True)
    available_qty = serializers.DecimalField(max_digits=18, decimal_places=4, read_only=True)
    is_low_stock = serializers.SerializerMethodField()

    class Meta:
        model = StockBalance
        fields = (
            "id",
            "branch",
            "warehouse",
            "warehouse_name",
            "warehouse_code",
            "location",
            "location_code",
            "location_type",
            "product",
            "product_name",
            "product_sku",
            "variant",
            "variant_sku",
            "variant_name",
            "uom_symbol",
            "on_hand_qty",
            "reserved_qty",
            "available_qty",
            "min_stock_qty",
            "is_low_stock",
            "total_value",
            "avg_unit_cost",
            "updated_at",
        )

    def get_is_low_stock(self, obj) -> bool:
        min_q = obj.variant.effective_min_stock_qty
        return obj.location.location_type == "main" and min_q > 0 and obj.on_hand_qty < min_q


class StockReservationSerializer(serializers.ModelSerializer):
    warehouse_name = serializers.CharField(source="warehouse.name", read_only=True)
    location_code = serializers.CharField(source="location.code", read_only=True)
    product_name = serializers.CharField(source="product.name", read_only=True)
    variant_sku = serializers.CharField(source="variant.sku", read_only=True)

    class Meta:
        model = StockReservation
        fields = (
            "id",
            "warehouse",
            "warehouse_name",
            "location",
            "location_code",
            "product",
            "product_name",
            "variant",
            "variant_sku",
            "qty",
            "status",
            "reference_type",
            "reference_id",
            "idempotency_key",
            "notes",
            "expires_at",
            "created_at",
            "released_at",
        )
        read_only_fields = ("id", "status", "created_at", "released_at")


class StockTransferLineSerializer(_CostRedactMixin, serializers.ModelSerializer):
    cost_fields = ("unit_cost", "total_cost")
    product_name = serializers.CharField(source="product.name", read_only=True)
    variant_sku = serializers.CharField(source="variant.sku", read_only=True)
    variant_name = serializers.CharField(source="variant.name", read_only=True)

    class Meta:
        model = StockTransferLine
        fields = ("id", "product", "product_name", "variant", "variant_sku", "variant_name", "qty", "unit_cost", "total_cost")
        read_only_fields = ("id", "unit_cost", "total_cost")


class StockTransferSerializer(serializers.ModelSerializer):
    source_warehouse_name = serializers.CharField(source="source_warehouse.name", read_only=True)
    dest_warehouse_name = serializers.CharField(source="dest_warehouse.name", read_only=True)
    source_location_code = serializers.CharField(source="source_location.code", read_only=True)
    dest_location_code = serializers.CharField(source="dest_location.code", read_only=True)
    lines = StockTransferLineSerializer(many=True, read_only=True)

    class Meta:
        model = StockTransfer
        fields = (
            "id",
            "company",
            "number",
            "source_warehouse",
            "source_warehouse_name",
            "source_location",
            "source_location_code",
            "dest_warehouse",
            "dest_warehouse_name",
            "dest_location",
            "dest_location_code",
            "transit_location",
            "use_in_transit",
            "status",
            "notes",
            "dispatched_at",
            "received_at",
            "lines",
            "created_at",
        )
        read_only_fields = ("id", "company", "status", "transit_location", "dispatched_at", "received_at", "created_at")


class StockAdjustmentLineSerializer(_CostRedactMixin, serializers.ModelSerializer):
    cost_fields = ("unit_cost", "total_cost")
    product_name = serializers.CharField(source="product.name", read_only=True)
    variant_sku = serializers.CharField(source="variant.sku", read_only=True)

    class Meta:
        model = StockAdjustmentLine
        fields = (
            "id",
            "product",
            "product_name",
            "variant",
            "variant_sku",
            "qty",
            "unit_cost",
            "total_cost",
            "batch_number",
            "expiry_date",
        )
        read_only_fields = ("id", "total_cost")


class StockAdjustmentSerializer(_CostRedactMixin, serializers.ModelSerializer):
    cost_fields = ("total_cost",)
    warehouse_name = serializers.CharField(source="warehouse.name", read_only=True)
    location_code = serializers.CharField(source="location.code", read_only=True)
    lines = StockAdjustmentLineSerializer(many=True, read_only=True)

    class Meta:
        model = StockAdjustment
        fields = (
            "id",
            "company",
            "branch",
            "warehouse",
            "warehouse_name",
            "location",
            "location_code",
            "number",
            "reason",
            "status",
            "reversal_of",
            "notes",
            "total_cost",
            "posted_at",
            "lines",
            "created_at",
        )
        read_only_fields = ("id", "company", "branch", "status", "total_cost", "posted_at", "created_at")


class InventoryCountLineSerializer(_CostRedactMixin, serializers.ModelSerializer):
    cost_fields = ("unit_cost", "total_cost_impact")
    product_name = serializers.CharField(source="product.name", read_only=True)
    variant_sku = serializers.CharField(source="variant.sku", read_only=True)

    class Meta:
        model = InventoryCountLine
        fields = (
            "id",
            "product",
            "product_name",
            "variant",
            "variant_sku",
            "system_qty",
            "counted_qty",
            "variance_qty",
            "unit_cost",
            "total_cost_impact",
            "notes",
        )
        read_only_fields = ("id", "system_qty", "variance_qty", "total_cost_impact")


class InventoryCountSerializer(serializers.ModelSerializer):
    warehouse_name = serializers.CharField(source="warehouse.name", read_only=True)
    location_code = serializers.CharField(source="location.code", read_only=True)
    lines = InventoryCountLineSerializer(many=True, read_only=True)

    class Meta:
        model = InventoryCount
        fields = (
            "id",
            "company",
            "branch",
            "warehouse",
            "warehouse_name",
            "location",
            "location_code",
            "number",
            "status",
            "notes",
            "posted_at",
            "lines",
            "created_at",
        )
        read_only_fields = ("id", "company", "branch", "status", "posted_at", "created_at")
