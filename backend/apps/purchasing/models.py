"""Suppliers, Purchase Orders, and Goods Receipts (partial/full receiving into FIFO inventory)."""

from __future__ import annotations

from decimal import Decimal

from django.conf import settings
from django.core.exceptions import ValidationError
from django.core.validators import MinValueValidator
from django.db import models
from django.db.models import Q
from django.utils import timezone

from apps.common.models import TimeStampedUUIDModel


class PurchaseOrderStatus(models.TextChoices):
    DRAFT = "draft", "Draft"
    ORDERED = "ordered", "Ordered"
    PARTIALLY_RECEIVED = "partially_received", "Partially Received"
    RECEIVED = "received", "Received"
    CANCELLED = "cancelled", "Cancelled"


class GoodsReceiptStatus(models.TextChoices):
    DRAFT = "draft", "Draft"
    POSTED = "posted", "Posted"
    CANCELLED = "cancelled", "Cancelled"


class Supplier(TimeStampedUUIDModel):
    organization = models.ForeignKey("tenancy.Organization", on_delete=models.CASCADE, related_name="suppliers")
    company = models.ForeignKey("tenancy.Company", on_delete=models.CASCADE, related_name="suppliers")
    code = models.SlugField(max_length=48)
    name = models.CharField(max_length=160)
    legal_name = models.CharField(max_length=200, blank=True, default="")
    tax_id = models.CharField(max_length=64, blank=True, default="")
    phone = models.CharField(max_length=40, blank=True, default="")
    email = models.EmailField(blank=True, default="")
    address = models.CharField(max_length=255, blank=True, default="")
    payment_terms_days = models.PositiveSmallIntegerField(default=0)
    notes = models.TextField(blank=True, default="")
    is_active = models.BooleanField(default=True)

    class Meta:
        db_table = "mise_suppliers"
        ordering = ["name"]
        constraints = [
            models.UniqueConstraint(fields=["company", "code"], name="uniq_supplier_code_per_company"),
        ]

    def save(self, *args, **kwargs):
        if self.company_id and not self.organization_id:
            self.organization_id = self.company.organization_id
        self.full_clean()
        super().save(*args, **kwargs)

    def __str__(self) -> str:
        return f"{self.name} ({self.code})"


class SupplierContact(TimeStampedUUIDModel):
    organization = models.ForeignKey("tenancy.Organization", on_delete=models.CASCADE, related_name="supplier_contacts")
    company = models.ForeignKey("tenancy.Company", on_delete=models.CASCADE, related_name="supplier_contacts")
    supplier = models.ForeignKey(Supplier, on_delete=models.CASCADE, related_name="contacts")
    full_name = models.CharField(max_length=140)
    role_title = models.CharField(max_length=100, blank=True, default="")
    phone = models.CharField(max_length=40, blank=True, default="")
    email = models.EmailField(blank=True, default="")
    is_primary = models.BooleanField(default=False)

    class Meta:
        db_table = "mise_supplier_contacts"
        ordering = ["-is_primary", "full_name"]

    def save(self, *args, **kwargs):
        if self.supplier_id:
            self.company_id = self.supplier.company_id
            self.organization_id = self.supplier.organization_id
        super().save(*args, **kwargs)


class PurchaseOrder(TimeStampedUUIDModel):
    organization = models.ForeignKey("tenancy.Organization", on_delete=models.CASCADE, related_name="purchase_orders")
    company = models.ForeignKey("tenancy.Company", on_delete=models.CASCADE, related_name="purchase_orders")
    branch = models.ForeignKey("tenancy.Branch", on_delete=models.CASCADE, related_name="purchase_orders")
    warehouse = models.ForeignKey("tenancy.Warehouse", on_delete=models.PROTECT, related_name="purchase_orders")
    supplier = models.ForeignKey(Supplier, on_delete=models.PROTECT, related_name="purchase_orders")

    number = models.CharField(max_length=48)
    status = models.CharField(max_length=24, choices=PurchaseOrderStatus.choices, default=PurchaseOrderStatus.DRAFT)
    currency = models.CharField(max_length=3, default="AZN")
    expected_date = models.DateField(null=True, blank=True)
    subtotal_amount = models.DecimalField(max_digits=18, decimal_places=4, default=Decimal("0.0000"))
    notes = models.TextField(blank=True, default="")
    ordered_at = models.DateTimeField(null=True, blank=True)
    created_by = models.ForeignKey(
        settings.AUTH_USER_MODEL, on_delete=models.SET_NULL, null=True, blank=True, related_name="created_purchase_orders"
    )

    class Meta:
        db_table = "mise_purchase_orders"
        ordering = ["-created_at"]
        constraints = [
            models.UniqueConstraint(fields=["company", "number"], name="uniq_po_number_per_company"),
        ]

    def clean(self) -> None:
        if self.warehouse_id:
            self.branch_id = self.warehouse.branch_id
            self.company_id = self.warehouse.company_id
            self.organization_id = self.warehouse.organization_id
        if self.supplier_id and self.supplier.company_id != self.company_id:
            raise ValidationError("Supplier must belong to the same company.")

    def save(self, *args, **kwargs):
        if self.warehouse_id:
            self.branch_id = self.warehouse.branch_id
            self.company_id = self.warehouse.company_id
            self.organization_id = self.warehouse.organization_id
        self.full_clean()
        super().save(*args, **kwargs)


class PurchaseOrderLine(TimeStampedUUIDModel):
    purchase_order = models.ForeignKey(PurchaseOrder, on_delete=models.CASCADE, related_name="lines")
    product = models.ForeignKey("catalog.Product", on_delete=models.PROTECT)
    variant = models.ForeignKey("catalog.ProductVariant", on_delete=models.PROTECT)
    uom = models.ForeignKey("catalog.UnitOfMeasure", on_delete=models.PROTECT, null=True, blank=True)
    ordered_qty = models.DecimalField(
        max_digits=18, decimal_places=4, validators=[MinValueValidator(Decimal("0.0001"))]
    )
    received_qty = models.DecimalField(
        max_digits=18, decimal_places=4, default=Decimal("0.0000"), validators=[MinValueValidator(Decimal("0"))]
    )
    unit_price = models.DecimalField(
        max_digits=18, decimal_places=4, validators=[MinValueValidator(Decimal("0"))]
    )
    line_total = models.DecimalField(
        max_digits=18, decimal_places=4, default=Decimal("0.0000"), validators=[MinValueValidator(Decimal("0"))]
    )

    class Meta:
        db_table = "mise_purchase_order_lines"
        constraints = [
            models.CheckConstraint(condition=Q(ordered_qty__gt=0), name="chk_po_line_ord_gt_0"),
            models.CheckConstraint(condition=Q(received_qty__gte=0), name="chk_po_line_rec_gte_0"),
            models.CheckConstraint(condition=Q(received_qty__lte=models.F("ordered_qty")), name="chk_po_line_rec_lte_ord"),
            models.CheckConstraint(condition=Q(unit_price__gte=0), name="chk_po_line_price_gte_0"),
        ]


class GoodsReceipt(TimeStampedUUIDModel):
    organization = models.ForeignKey("tenancy.Organization", on_delete=models.CASCADE, related_name="goods_receipts")
    company = models.ForeignKey("tenancy.Company", on_delete=models.CASCADE, related_name="goods_receipts")
    branch = models.ForeignKey("tenancy.Branch", on_delete=models.CASCADE, related_name="goods_receipts")
    warehouse = models.ForeignKey("tenancy.Warehouse", on_delete=models.PROTECT, related_name="goods_receipts")
    location = models.ForeignKey("inventory.StockLocation", on_delete=models.PROTECT, related_name="goods_receipts")
    supplier = models.ForeignKey(Supplier, on_delete=models.PROTECT, related_name="goods_receipts")
    purchase_order = models.ForeignKey(
        PurchaseOrder, on_delete=models.PROTECT, null=True, blank=True, related_name="goods_receipts"
    )

    number = models.CharField(max_length=48)
    status = models.CharField(max_length=20, choices=GoodsReceiptStatus.choices, default=GoodsReceiptStatus.DRAFT)
    idempotency_key = models.CharField(max_length=120, blank=True, default="")
    total_amount = models.DecimalField(max_digits=18, decimal_places=4, default=Decimal("0.0000"))
    received_at = models.DateTimeField(default=timezone.now)
    posted_at = models.DateTimeField(null=True, blank=True)
    posted_by = models.ForeignKey(
        settings.AUTH_USER_MODEL, on_delete=models.SET_NULL, null=True, blank=True, related_name="posted_receipts"
    )
    created_by = models.ForeignKey(
        settings.AUTH_USER_MODEL, on_delete=models.SET_NULL, null=True, blank=True, related_name="created_receipts"
    )
    notes = models.TextField(blank=True, default="")

    class Meta:
        db_table = "mise_goods_receipts"
        ordering = ["-received_at", "-created_at"]
        constraints = [
            models.UniqueConstraint(fields=["company", "number"], name="uniq_grn_number_per_company"),
            models.UniqueConstraint(
                fields=["organization", "idempotency_key"],
                condition=~Q(idempotency_key=""),
                name="uniq_grn_idempotency_key",
            ),
        ]

    def clean(self) -> None:
        if self.warehouse_id:
            self.branch_id = self.warehouse.branch_id
            self.company_id = self.warehouse.company_id
            self.organization_id = self.warehouse.organization_id
        if self.supplier_id and self.supplier.company_id != self.company_id:
            raise ValidationError("Supplier must belong to the same company.")
        if self.purchase_order_id and self.purchase_order.company_id != self.company_id:
            raise ValidationError("Purchase order must belong to the same company.")

    def save(self, *args, **kwargs):
        if self.warehouse_id:
            self.branch_id = self.warehouse.branch_id
            self.company_id = self.warehouse.company_id
            self.organization_id = self.warehouse.organization_id
        self.full_clean()
        super().save(*args, **kwargs)


class GoodsReceiptLine(TimeStampedUUIDModel):
    goods_receipt = models.ForeignKey(GoodsReceipt, on_delete=models.CASCADE, related_name="lines")
    purchase_order_line = models.ForeignKey(
        PurchaseOrderLine, on_delete=models.PROTECT, null=True, blank=True, related_name="receipt_lines"
    )
    product = models.ForeignKey("catalog.Product", on_delete=models.PROTECT)
    variant = models.ForeignKey("catalog.ProductVariant", on_delete=models.PROTECT)
    qty = models.DecimalField(
        max_digits=18, decimal_places=4, validators=[MinValueValidator(Decimal("0.0001"))]
    )
    unit_cost = models.DecimalField(
        max_digits=18, decimal_places=4, validators=[MinValueValidator(Decimal("0"))]
    )
    line_total = models.DecimalField(
        max_digits=18, decimal_places=4, default=Decimal("0.0000"), validators=[MinValueValidator(Decimal("0"))]
    )
    batch_number = models.CharField(max_length=80, blank=True, default="")
    expiry_date = models.DateField(null=True, blank=True)
    stock_batch_id = models.UUIDField(null=True, blank=True)

    class Meta:
        db_table = "mise_goods_receipt_lines"
        constraints = [
            models.CheckConstraint(condition=Q(qty__gt=0), name="chk_grn_line_qty_gt_0"),
            models.CheckConstraint(condition=Q(unit_cost__gte=0), name="chk_grn_line_cost_gte_0"),
        ]
