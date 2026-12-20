"""Atomic purchasing workflow services: PO recalculation & partial/full GoodsReceipt posting."""

from __future__ import annotations

from django.db import transaction
from django.utils import timezone

from apps.audit.services import record_audit_event
from apps.inventory.services import (
    DocumentStateError,
    IdempotencyConflictError,
    InventoryError,
    ZERO,
    q4,
    receive_stock,
)

from .models import (
    GoodsReceipt,
    GoodsReceiptStatus,
    PurchaseOrder,
    PurchaseOrderLine,
    PurchaseOrderStatus,
)


def recalc_purchase_order_totals(po: PurchaseOrder) -> PurchaseOrder:
    total = ZERO
    for line in po.lines.all():
        line_total = q4(line.ordered_qty * line.unit_price)
        if line.line_total != line_total:
            line.line_total = line_total
            line.save(update_fields=["line_total", "updated_at"])
        total = q4(total + line_total)
    po.subtotal_amount = total
    po.save(update_fields=["subtotal_amount", "updated_at"])
    return po


@transaction.atomic
def post_goods_receipt(
    receipt: GoodsReceipt, *, actor=None, request=None, idempotency_key: str = ""
) -> GoodsReceipt:
    """Atomically post a draft GoodsReceipt into FIFO StockBatches and update linked PO progress."""
    grn = (
        GoodsReceipt.objects.select_for_update(of=("self",))
        .select_related("warehouse", "location", "branch", "supplier", "purchase_order")
        .get(id=receipt.id)
    )
    if idempotency_key:
        holder = GoodsReceipt.objects.filter(
            organization=grn.organization, idempotency_key=idempotency_key
        ).exclude(id=grn.id).first()
        if holder is not None:
            raise IdempotencyConflictError(
                f"Idempotency key '{idempotency_key}' was already used by goods receipt {holder.number}."
            )
    if idempotency_key and grn.idempotency_key == idempotency_key and grn.status == GoodsReceiptStatus.POSTED:
        return grn
    if grn.status != GoodsReceiptStatus.DRAFT:
        raise DocumentStateError(f"Goods receipt {grn.number} is already {grn.status} and cannot be posted again.")

    lines = list(grn.lines.select_related("product", "variant", "purchase_order_line").order_by("id"))
    if not lines:
        raise InventoryError("Goods receipt must contain at least one line.")

    locked_po = None
    po_lines_map: dict = {}
    if grn.purchase_order_id:
        locked_po = PurchaseOrder.objects.select_for_update().get(id=grn.purchase_order_id)
        if locked_po.status == PurchaseOrderStatus.CANCELLED:
            raise DocumentStateError("Cannot receive against a cancelled purchase order.")
        for pol in PurchaseOrderLine.objects.select_for_update().filter(purchase_order=locked_po):
            po_lines_map[pol.id] = pol

    now = grn.received_at or timezone.now()
    total_amount = ZERO

    for line in lines:
        line_total = q4(line.qty * line.unit_cost)
        if line.purchase_order_line_id:
            pol = po_lines_map.get(line.purchase_order_line_id)
            if pol is None:
                raise InventoryError("Receipt line references a purchase order line from another order.")
            remaining = q4(pol.ordered_qty - pol.received_qty)
            if line.qty > remaining:
                raise InventoryError(
                    f"Over-receipt rejected for {line.variant.sku}: remaining={remaining}, attempted={line.qty}."
                )
            pol.received_qty = q4(pol.received_qty + line.qty)
            pol.save(update_fields=["received_qty", "updated_at"])

        _, batch = receive_stock(
            location=grn.location,
            product=line.product,
            variant=line.variant,
            qty=line.qty,
            unit_cost=line.unit_cost,
            batch_number=line.batch_number or f"{grn.number}-{line.variant.sku[:12]}",
            expiry_date=line.expiry_date,
            received_at=now,
            supplier_id=grn.supplier_id,
            reference_type="goods_receipt",
            reference_id=str(grn.id),
            reference_code=grn.number,
            idempotency_key=f"grn:{grn.id}:{line.id}",
            notes=grn.notes or f"Goods receipt {grn.number}",
            actor=actor,
            request=request,
        )
        line.line_total = line_total
        line.stock_batch_id = batch.id
        line.batch_number = batch.batch_number
        line.save(update_fields=["line_total", "stock_batch_id", "batch_number", "updated_at"])
        total_amount = q4(total_amount + line_total)

    if locked_po is not None:
        all_pols = list(po_lines_map.values())
        if all(p.received_qty >= p.ordered_qty for p in all_pols):
            locked_po.status = PurchaseOrderStatus.RECEIVED
        elif any(p.received_qty > ZERO for p in all_pols):
            locked_po.status = PurchaseOrderStatus.PARTIALLY_RECEIVED
        if locked_po.ordered_at is None:
            locked_po.ordered_at = now
        locked_po.save(update_fields=["status", "ordered_at", "updated_at"])

    grn.status = GoodsReceiptStatus.POSTED
    grn.total_amount = total_amount
    grn.posted_at = timezone.now()
    grn.posted_by = actor if getattr(actor, "is_authenticated", False) else None
    if idempotency_key and not grn.idempotency_key:
        grn.idempotency_key = idempotency_key
    grn.save(update_fields=["status", "total_amount", "posted_at", "posted_by", "idempotency_key", "updated_at"])

    record_audit_event(
        action="purchasing.receipt_posted",
        actor=actor,
        branch=grn.branch,
        resource_type="goods_receipt",
        resource_id=str(grn.id),
        metadata={
            "number": grn.number,
            "supplier": grn.supplier.name,
            "lines": len(lines),
            "purchase_order": locked_po.number if locked_po else None,
        },
        request=request,
    )
    return grn
