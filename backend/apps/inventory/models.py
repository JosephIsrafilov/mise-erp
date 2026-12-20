"""Immutable inventory ledger, FIFO batches, balances, reservations, transfers, and counts."""

from __future__ import annotations

from decimal import Decimal

from django.conf import settings
from django.core.exceptions import ValidationError
from django.core.validators import MinValueValidator
from django.db import models
from django.db.models import Q
from django.utils import timezone

from apps.common.models import TimeStampedUUIDModel


class LocationType(models.TextChoices):
    MAIN = "main", "Main Storage"
    QUARANTINE = "quarantine", "Quarantine"
    DAMAGED = "damaged", "Damaged / Defective"
    IN_TRANSIT = "in_transit", "In Transit"


class MovementType(models.TextChoices):
    RECEIPT = "receipt", "Receipt"
    ISSUE = "issue", "Issue"
    TRANSFER_OUT = "transfer_out", "Transfer Out"
    TRANSFER_IN = "transfer_in", "Transfer In"
    ADJUSTMENT_IN = "adjustment_in", "Adjustment In"
    ADJUSTMENT_OUT = "adjustment_out", "Adjustment Out"
    DAMAGE_OUT = "damage_out", "Damage Write-Off"
    QUARANTINE_IN = "quarantine_in", "Quarantine In"
    QUARANTINE_OUT = "quarantine_out", "Quarantine Out"
    RETURN_IN = "return_in", "Return In"
    COUNT_GAIN = "count_gain", "Inventory Count Gain"
    COUNT_LOSS = "count_loss", "Inventory Count Loss"


class MovementDirection(models.TextChoices):
    IN = "in", "In"
    OUT = "out", "Out"


class ReservationStatus(models.TextChoices):
    ACTIVE = "active", "Active"
    RELEASED = "released", "Released"
    CONSUMED = "consumed", "Consumed"


class DocumentStatus(models.TextChoices):
    DRAFT = "draft", "Draft"
    IN_TRANSIT = "in_transit", "In Transit"
    IN_PROGRESS = "in_progress", "In Progress"
    POSTED = "posted", "Posted"
    CANCELLED = "cancelled", "Cancelled"


class AdjustmentReason(models.TextChoices):
    WRITE_OFF = "write_off", "Write-Off"
    DAMAGE = "damage", "Damage"
    QUARANTINE = "quarantine", "Move to Quarantine"
    QUARANTINE_RELEASE = "quarantine_release", "Release from Quarantine"
    CORRECTION_IN = "correction_in", "Correction In"
    CORRECTION_OUT = "correction_out", "Correction Out"
    OPENING_BALANCE = "opening_balance", "Opening Balance"
    OTHER = "other", "Other"


class StockLocation(TimeStampedUUIDModel):
    """Typed storage zone inside a Warehouse (main, quarantine, damaged, in_transit)."""

    organization = models.ForeignKey("tenancy.Organization", on_delete=models.CASCADE, related_name="stock_locations")
    company = models.ForeignKey("tenancy.Company", on_delete=models.CASCADE, related_name="stock_locations")
    branch = models.ForeignKey("tenancy.Branch", on_delete=models.CASCADE, related_name="stock_locations")
    warehouse = models.ForeignKey("tenancy.Warehouse", on_delete=models.CASCADE, related_name="stock_locations")
    code = models.CharField(max_length=32)
    name = models.CharField(max_length=120)
    location_type = models.CharField(max_length=20, choices=LocationType.choices, default=LocationType.MAIN)
    is_sellable = models.BooleanField(default=True)
    is_default = models.BooleanField(default=False)
    is_active = models.BooleanField(default=True)

    class Meta:
        db_table = "mise_stock_locations"
        ordering = ["warehouse__name", "-is_default", "code"]
        constraints = [
            models.UniqueConstraint(fields=["warehouse", "code"], name="uniq_stock_location_code_per_wh"),
        ]

    def clean(self) -> None:
        if self.warehouse_id:
            if not self.branch_id:
                self.branch_id = self.warehouse.branch_id
            if not self.company_id:
                self.company_id = self.warehouse.company_id
            if not self.organization_id:
                self.organization_id = self.warehouse.organization_id
            if (
                self.branch_id != self.warehouse.branch_id
                or self.company_id != self.warehouse.company_id
                or self.organization_id != self.warehouse.organization_id
            ):
                raise ValidationError("StockLocation tenant fields must match warehouse.")

    def save(self, *args, **kwargs):
        if self.warehouse_id:
            self.branch_id = self.warehouse.branch_id
            self.company_id = self.warehouse.company_id
            self.organization_id = self.warehouse.organization_id
        self.full_clean()
        super().save(*args, **kwargs)

    def __str__(self) -> str:
        return f"{self.warehouse.code}:{self.code}"


class StockBatch(TimeStampedUUIDModel):
    """FIFO cost layer representing a specific received lot."""

    organization = models.ForeignKey("tenancy.Organization", on_delete=models.CASCADE, related_name="stock_batches")
    company = models.ForeignKey("tenancy.Company", on_delete=models.CASCADE, related_name="stock_batches")
    branch = models.ForeignKey("tenancy.Branch", on_delete=models.CASCADE, related_name="stock_batches")
    warehouse = models.ForeignKey("tenancy.Warehouse", on_delete=models.CASCADE, related_name="stock_batches")
    location = models.ForeignKey(StockLocation, on_delete=models.PROTECT, related_name="batches")
    product = models.ForeignKey("catalog.Product", on_delete=models.PROTECT, related_name="stock_batches")
    variant = models.ForeignKey("catalog.ProductVariant", on_delete=models.PROTECT, related_name="stock_batches")

    batch_number = models.CharField(max_length=80)
    received_at = models.DateTimeField(default=timezone.now)
    expiry_date = models.DateField(null=True, blank=True)
    unit_cost = models.DecimalField(
        max_digits=18, decimal_places=4, validators=[MinValueValidator(Decimal("0"))]
    )
    initial_qty = models.DecimalField(
        max_digits=18, decimal_places=4, validators=[MinValueValidator(Decimal("0.0001"))]
    )
    remaining_qty = models.DecimalField(
        max_digits=18, decimal_places=4, validators=[MinValueValidator(Decimal("0"))]
    )
    supplier_id = models.UUIDField(null=True, blank=True)
    source_doc_type = models.CharField(max_length=48, blank=True, default="")
    source_doc_id = models.CharField(max_length=64, blank=True, default="")
    source_line_id = models.CharField(max_length=64, blank=True, default="")
    is_quarantined = models.BooleanField(default=False)
    is_damaged = models.BooleanField(default=False)
    idempotency_key = models.CharField(max_length=120, blank=True, default="")

    class Meta:
        db_table = "mise_stock_batches"
        ordering = ["received_at", "created_at", "id"]
        indexes = [
            models.Index(
                fields=["location", "variant", "remaining_qty", "received_at", "created_at"],
                name="idx_batch_fifo_lookup",
            ),
            models.Index(fields=["company", "expiry_date"], name="idx_batch_expiry"),
        ]
        constraints = [
            models.CheckConstraint(condition=Q(initial_qty__gt=0), name="chk_batch_init_gt_0"),
            models.CheckConstraint(condition=Q(remaining_qty__gte=0), name="chk_batch_rem_gte_0"),
            models.CheckConstraint(condition=Q(remaining_qty__lte=models.F("initial_qty")), name="chk_batch_rem_lte_init"),
            models.CheckConstraint(condition=Q(unit_cost__gte=0), name="chk_batch_cost_gte_0"),
            models.UniqueConstraint(
                fields=["organization", "idempotency_key"],
                condition=~Q(idempotency_key=""),
                name="uniq_batch_idempotency_key",
            ),
        ]

    def __str__(self) -> str:
        return f"{self.batch_number} ({self.variant.sku}: {self.remaining_qty}/{self.initial_qty} @ {self.unit_cost})"


class StockMovement(TimeStampedUUIDModel):
    """Immutable append-only stock ledger entry. Posted movements cannot be edited or deleted."""

    organization = models.ForeignKey("tenancy.Organization", on_delete=models.CASCADE, related_name="stock_movements")
    company = models.ForeignKey("tenancy.Company", on_delete=models.CASCADE, related_name="stock_movements")
    branch = models.ForeignKey("tenancy.Branch", on_delete=models.CASCADE, related_name="stock_movements")
    warehouse = models.ForeignKey("tenancy.Warehouse", on_delete=models.CASCADE, related_name="stock_movements")
    location = models.ForeignKey(StockLocation, on_delete=models.PROTECT, related_name="movements")
    product = models.ForeignKey("catalog.Product", on_delete=models.PROTECT, related_name="stock_movements")
    variant = models.ForeignKey("catalog.ProductVariant", on_delete=models.PROTECT, related_name="stock_movements")

    movement_type = models.CharField(max_length=24, choices=MovementType.choices)
    direction = models.CharField(max_length=4, choices=MovementDirection.choices)
    qty = models.DecimalField(
        max_digits=18, decimal_places=4, validators=[MinValueValidator(Decimal("0.0001"))]
    )
    unit_cost = models.DecimalField(
        max_digits=18, decimal_places=4, default=Decimal("0.0000"), validators=[MinValueValidator(Decimal("0"))]
    )
    total_cost = models.DecimalField(
        max_digits=18, decimal_places=4, default=Decimal("0.0000"), validators=[MinValueValidator(Decimal("0"))]
    )

    reference_type = models.CharField(max_length=48, blank=True, default="")
    reference_id = models.CharField(max_length=64, blank=True, default="")
    reference_code = models.CharField(max_length=64, blank=True, default="")
    reversal_of = models.ForeignKey(
        "self", on_delete=models.PROTECT, null=True, blank=True, related_name="reversals"
    )
    idempotency_key = models.CharField(max_length=120, blank=True, default="")
    notes = models.TextField(blank=True, default="")
    posted_at = models.DateTimeField(default=timezone.now)
    created_by = models.ForeignKey(
        settings.AUTH_USER_MODEL, on_delete=models.SET_NULL, null=True, blank=True, related_name="stock_movements"
    )

    class Meta:
        db_table = "mise_stock_movements"
        ordering = ["-posted_at", "-created_at"]
        indexes = [
            models.Index(fields=["location", "variant", "posted_at"], name="idx_mov_loc_var_posted"),
            models.Index(fields=["branch", "posted_at"], name="idx_mov_branch_posted"),
            models.Index(fields=["company", "movement_type"], name="idx_mov_comp_type"),
        ]
        constraints = [
            models.CheckConstraint(condition=Q(qty__gt=0), name="chk_mov_qty_gt_0"),
            models.CheckConstraint(condition=Q(unit_cost__gte=0), name="chk_mov_unit_cost_gte_0"),
            models.CheckConstraint(condition=Q(total_cost__gte=0), name="chk_mov_total_cost_gte_0"),
            models.UniqueConstraint(
                fields=["organization", "idempotency_key"],
                condition=~Q(idempotency_key=""),
                name="uniq_movement_idempotency_key",
            ),
        ]

    def save(self, *args, **kwargs):
        if not self._state.adding:
            raise ValidationError("Posted stock movements are immutable. Create a linked reversal or adjustment instead.")
        super().save(*args, **kwargs)

    def delete(self, *args, **kwargs):
        raise ValidationError("Posted stock movements cannot be deleted.")


class StockMovementBatchAllocation(TimeStampedUUIDModel):
    """Exact batch-to-movement allocation for FIFO auditability and future exact-cost returns."""

    movement = models.ForeignKey(StockMovement, on_delete=models.PROTECT, related_name="batch_allocations")
    batch = models.ForeignKey(StockBatch, on_delete=models.PROTECT, related_name="movement_allocations")
    qty = models.DecimalField(
        max_digits=18, decimal_places=4, validators=[MinValueValidator(Decimal("0.0001"))]
    )
    unit_cost = models.DecimalField(
        max_digits=18, decimal_places=4, validators=[MinValueValidator(Decimal("0"))]
    )
    total_cost = models.DecimalField(
        max_digits=18, decimal_places=4, validators=[MinValueValidator(Decimal("0"))]
    )

    class Meta:
        db_table = "mise_stock_movement_allocations"
        ordering = ["created_at", "id"]
        constraints = [
            models.CheckConstraint(condition=Q(qty__gt=0), name="chk_alloc_qty_gt_0"),
            models.CheckConstraint(condition=Q(unit_cost__gte=0), name="chk_alloc_unit_cost_gte_0"),
            models.CheckConstraint(condition=Q(total_cost__gte=0), name="chk_alloc_total_cost_gte_0"),
        ]

    def save(self, *args, **kwargs):
        if not self._state.adding:
            raise ValidationError("Batch allocations are immutable.")
        super().save(*args, **kwargs)

    def delete(self, *args, **kwargs):
        raise ValidationError("Batch allocations cannot be deleted.")


class StockBalance(TimeStampedUUIDModel):
    """Materialized balance snapshot per (location, variant); always reconstructable from ledger."""

    organization = models.ForeignKey("tenancy.Organization", on_delete=models.CASCADE, related_name="stock_balances")
    company = models.ForeignKey("tenancy.Company", on_delete=models.CASCADE, related_name="stock_balances")
    branch = models.ForeignKey("tenancy.Branch", on_delete=models.CASCADE, related_name="stock_balances")
    warehouse = models.ForeignKey("tenancy.Warehouse", on_delete=models.CASCADE, related_name="stock_balances")
    location = models.ForeignKey(StockLocation, on_delete=models.PROTECT, related_name="balances")
    product = models.ForeignKey("catalog.Product", on_delete=models.PROTECT, related_name="stock_balances")
    variant = models.ForeignKey("catalog.ProductVariant", on_delete=models.PROTECT, related_name="stock_balances")

    on_hand_qty = models.DecimalField(
        max_digits=18, decimal_places=4, default=Decimal("0.0000"), validators=[MinValueValidator(Decimal("0"))]
    )
    reserved_qty = models.DecimalField(
        max_digits=18, decimal_places=4, default=Decimal("0.0000"), validators=[MinValueValidator(Decimal("0"))]
    )
    total_value = models.DecimalField(
        max_digits=18, decimal_places=4, default=Decimal("0.0000"), validators=[MinValueValidator(Decimal("0"))]
    )
    avg_unit_cost = models.DecimalField(
        max_digits=18, decimal_places=4, default=Decimal("0.0000"), validators=[MinValueValidator(Decimal("0"))]
    )

    class Meta:
        db_table = "mise_stock_balances"
        ordering = ["warehouse__name", "variant__sku"]
        constraints = [
            models.UniqueConstraint(fields=["location", "variant"], name="uniq_stock_balance_loc_variant"),
            models.CheckConstraint(condition=Q(on_hand_qty__gte=0), name="chk_bal_on_hand_gte_0"),
            models.CheckConstraint(condition=Q(reserved_qty__gte=0), name="chk_bal_reserved_gte_0"),
            models.CheckConstraint(condition=Q(reserved_qty__lte=models.F("on_hand_qty")), name="chk_bal_res_lte_oh"),
            models.CheckConstraint(condition=Q(total_value__gte=0), name="chk_bal_value_gte_0"),
        ]

    @property
    def available_qty(self) -> Decimal:
        return self.on_hand_qty - self.reserved_qty


class StockReservation(TimeStampedUUIDModel):
    organization = models.ForeignKey("tenancy.Organization", on_delete=models.CASCADE, related_name="stock_reservations")
    company = models.ForeignKey("tenancy.Company", on_delete=models.CASCADE, related_name="stock_reservations")
    branch = models.ForeignKey("tenancy.Branch", on_delete=models.CASCADE, related_name="stock_reservations")
    warehouse = models.ForeignKey("tenancy.Warehouse", on_delete=models.CASCADE, related_name="stock_reservations")
    location = models.ForeignKey(StockLocation, on_delete=models.PROTECT, related_name="reservations")
    product = models.ForeignKey("catalog.Product", on_delete=models.PROTECT, related_name="stock_reservations")
    variant = models.ForeignKey("catalog.ProductVariant", on_delete=models.PROTECT, related_name="stock_reservations")

    qty = models.DecimalField(
        max_digits=18, decimal_places=4, validators=[MinValueValidator(Decimal("0.0001"))]
    )
    status = models.CharField(max_length=16, choices=ReservationStatus.choices, default=ReservationStatus.ACTIVE)
    reference_type = models.CharField(max_length=48, blank=True, default="")
    reference_id = models.CharField(max_length=64, blank=True, default="")
    idempotency_key = models.CharField(max_length=120, blank=True, default="")
    notes = models.TextField(blank=True, default="")
    expires_at = models.DateTimeField(null=True, blank=True)
    created_by = models.ForeignKey(
        settings.AUTH_USER_MODEL, on_delete=models.SET_NULL, null=True, blank=True, related_name="created_reservations"
    )
    released_at = models.DateTimeField(null=True, blank=True)
    released_by = models.ForeignKey(
        settings.AUTH_USER_MODEL, on_delete=models.SET_NULL, null=True, blank=True, related_name="released_reservations"
    )

    class Meta:
        db_table = "mise_stock_reservations"
        ordering = ["-created_at"]
        constraints = [
            models.CheckConstraint(condition=Q(qty__gt=0), name="chk_res_qty_gt_0"),
            models.UniqueConstraint(
                fields=["organization", "idempotency_key"],
                condition=~Q(idempotency_key=""),
                name="uniq_reservation_idempotency_key",
            ),
        ]


class StockTransfer(TimeStampedUUIDModel):
    organization = models.ForeignKey("tenancy.Organization", on_delete=models.CASCADE, related_name="stock_transfers")
    company = models.ForeignKey("tenancy.Company", on_delete=models.CASCADE, related_name="stock_transfers")
    number = models.CharField(max_length=48)
    source_warehouse = models.ForeignKey(
        "tenancy.Warehouse", on_delete=models.PROTECT, related_name="outgoing_transfers"
    )
    source_location = models.ForeignKey(
        StockLocation, on_delete=models.PROTECT, related_name="outgoing_transfers"
    )
    dest_warehouse = models.ForeignKey(
        "tenancy.Warehouse", on_delete=models.PROTECT, related_name="incoming_transfers"
    )
    dest_location = models.ForeignKey(
        StockLocation, on_delete=models.PROTECT, related_name="incoming_transfers"
    )
    transit_location = models.ForeignKey(
        StockLocation, on_delete=models.PROTECT, null=True, blank=True, related_name="transit_transfers"
    )
    use_in_transit = models.BooleanField(default=False)
    status = models.CharField(max_length=20, choices=DocumentStatus.choices, default=DocumentStatus.DRAFT)
    idempotency_key = models.CharField(max_length=120, blank=True, default="")
    notes = models.TextField(blank=True, default="")
    dispatched_at = models.DateTimeField(null=True, blank=True)
    received_at = models.DateTimeField(null=True, blank=True)
    posted_by = models.ForeignKey(
        settings.AUTH_USER_MODEL, on_delete=models.SET_NULL, null=True, blank=True, related_name="posted_transfers"
    )
    created_by = models.ForeignKey(
        settings.AUTH_USER_MODEL, on_delete=models.SET_NULL, null=True, blank=True, related_name="created_transfers"
    )

    class Meta:
        db_table = "mise_stock_transfers"
        ordering = ["-created_at"]
        constraints = [
            models.UniqueConstraint(fields=["company", "number"], name="uniq_transfer_num_per_company"),
            models.UniqueConstraint(
                fields=["organization", "idempotency_key"],
                condition=~Q(idempotency_key=""),
                name="uniq_transfer_idempotency_key",
            ),
        ]


class StockTransferLine(TimeStampedUUIDModel):
    transfer = models.ForeignKey(StockTransfer, on_delete=models.CASCADE, related_name="lines")
    product = models.ForeignKey("catalog.Product", on_delete=models.PROTECT)
    variant = models.ForeignKey("catalog.ProductVariant", on_delete=models.PROTECT)
    qty = models.DecimalField(
        max_digits=18, decimal_places=4, validators=[MinValueValidator(Decimal("0.0001"))]
    )
    unit_cost = models.DecimalField(max_digits=18, decimal_places=4, default=Decimal("0.0000"))
    total_cost = models.DecimalField(max_digits=18, decimal_places=4, default=Decimal("0.0000"))

    class Meta:
        db_table = "mise_stock_transfer_lines"
        constraints = [
            models.CheckConstraint(condition=Q(qty__gt=0), name="chk_trf_line_qty_gt_0"),
        ]


class StockAdjustment(TimeStampedUUIDModel):
    organization = models.ForeignKey("tenancy.Organization", on_delete=models.CASCADE, related_name="stock_adjustments")
    company = models.ForeignKey("tenancy.Company", on_delete=models.CASCADE, related_name="stock_adjustments")
    branch = models.ForeignKey("tenancy.Branch", on_delete=models.CASCADE, related_name="stock_adjustments")
    warehouse = models.ForeignKey("tenancy.Warehouse", on_delete=models.PROTECT, related_name="stock_adjustments")
    location = models.ForeignKey(StockLocation, on_delete=models.PROTECT, related_name="stock_adjustments")

    number = models.CharField(max_length=48)
    reason = models.CharField(max_length=24, choices=AdjustmentReason.choices)
    status = models.CharField(max_length=20, choices=DocumentStatus.choices, default=DocumentStatus.DRAFT)
    reversal_of = models.ForeignKey(
        "self", on_delete=models.PROTECT, null=True, blank=True, related_name="correction_adjustments"
    )
    idempotency_key = models.CharField(max_length=120, blank=True, default="")
    notes = models.TextField(blank=True, default="")
    total_cost = models.DecimalField(max_digits=18, decimal_places=4, default=Decimal("0.0000"))
    posted_at = models.DateTimeField(null=True, blank=True)
    posted_by = models.ForeignKey(
        settings.AUTH_USER_MODEL, on_delete=models.SET_NULL, null=True, blank=True, related_name="posted_adjustments"
    )
    created_by = models.ForeignKey(
        settings.AUTH_USER_MODEL, on_delete=models.SET_NULL, null=True, blank=True, related_name="created_adjustments"
    )

    class Meta:
        db_table = "mise_stock_adjustments"
        ordering = ["-created_at"]
        constraints = [
            models.UniqueConstraint(fields=["company", "number"], name="uniq_adjustment_num_per_company"),
            models.UniqueConstraint(
                fields=["organization", "idempotency_key"],
                condition=~Q(idempotency_key=""),
                name="uniq_adjustment_idempotency_key",
            ),
        ]


class StockAdjustmentLine(TimeStampedUUIDModel):
    adjustment = models.ForeignKey(StockAdjustment, on_delete=models.CASCADE, related_name="lines")
    product = models.ForeignKey("catalog.Product", on_delete=models.PROTECT)
    variant = models.ForeignKey("catalog.ProductVariant", on_delete=models.PROTECT)
    qty = models.DecimalField(
        max_digits=18, decimal_places=4, validators=[MinValueValidator(Decimal("0.0001"))]
    )
    unit_cost = models.DecimalField(max_digits=18, decimal_places=4, default=Decimal("0.0000"))
    total_cost = models.DecimalField(max_digits=18, decimal_places=4, default=Decimal("0.0000"))
    batch_number = models.CharField(max_length=80, blank=True, default="")
    expiry_date = models.DateField(null=True, blank=True)

    class Meta:
        db_table = "mise_stock_adjustment_lines"
        constraints = [
            models.CheckConstraint(condition=Q(qty__gt=0), name="chk_adj_line_qty_gt_0"),
        ]


class InventoryCount(TimeStampedUUIDModel):
    organization = models.ForeignKey("tenancy.Organization", on_delete=models.CASCADE, related_name="inventory_counts")
    company = models.ForeignKey("tenancy.Company", on_delete=models.CASCADE, related_name="inventory_counts")
    branch = models.ForeignKey("tenancy.Branch", on_delete=models.CASCADE, related_name="inventory_counts")
    warehouse = models.ForeignKey("tenancy.Warehouse", on_delete=models.PROTECT, related_name="inventory_counts")
    location = models.ForeignKey(StockLocation, on_delete=models.PROTECT, related_name="inventory_counts")

    number = models.CharField(max_length=48)
    status = models.CharField(max_length=20, choices=DocumentStatus.choices, default=DocumentStatus.DRAFT)
    idempotency_key = models.CharField(max_length=120, blank=True, default="")
    notes = models.TextField(blank=True, default="")
    posted_at = models.DateTimeField(null=True, blank=True)
    posted_by = models.ForeignKey(
        settings.AUTH_USER_MODEL, on_delete=models.SET_NULL, null=True, blank=True, related_name="posted_counts"
    )
    created_by = models.ForeignKey(
        settings.AUTH_USER_MODEL, on_delete=models.SET_NULL, null=True, blank=True, related_name="created_counts"
    )

    class Meta:
        db_table = "mise_inventory_counts"
        ordering = ["-created_at"]
        constraints = [
            models.UniqueConstraint(fields=["company", "number"], name="uniq_inv_count_num_per_company"),
            models.UniqueConstraint(
                fields=["organization", "idempotency_key"],
                condition=~Q(idempotency_key=""),
                name="uniq_inv_count_idempotency_key",
            ),
        ]


class InventoryCountLine(TimeStampedUUIDModel):
    inventory_count = models.ForeignKey(InventoryCount, on_delete=models.CASCADE, related_name="lines")
    product = models.ForeignKey("catalog.Product", on_delete=models.PROTECT)
    variant = models.ForeignKey("catalog.ProductVariant", on_delete=models.PROTECT)
    system_qty = models.DecimalField(max_digits=18, decimal_places=4, default=Decimal("0.0000"))
    counted_qty = models.DecimalField(
        max_digits=18, decimal_places=4, validators=[MinValueValidator(Decimal("0"))]
    )
    variance_qty = models.DecimalField(max_digits=18, decimal_places=4, default=Decimal("0.0000"))
    unit_cost = models.DecimalField(max_digits=18, decimal_places=4, default=Decimal("0.0000"))
    total_cost_impact = models.DecimalField(max_digits=18, decimal_places=4, default=Decimal("0.0000"))
    notes = models.CharField(max_length=255, blank=True, default="")

    class Meta:
        db_table = "mise_inventory_count_lines"
        constraints = [
            models.UniqueConstraint(fields=["inventory_count", "variant"], name="uniq_inv_count_line_variant"),
            models.CheckConstraint(condition=Q(counted_qty__gte=0), name="chk_inv_line_counted_gte_0"),
        ]
