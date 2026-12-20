"""Atomic, concurrency-safe FIFO inventory service layer (Decimal-only, zero floats)."""

from __future__ import annotations

import uuid
from decimal import ROUND_HALF_UP, Decimal

from django.db import IntegrityError, transaction
from django.db.models import Case, F, Sum, Value, When
from django.utils import timezone

from apps.audit.services import record_audit_event
from apps.catalog.models import Product, ProductVariant
from apps.tenancy.models import Warehouse

from .models import (
    AdjustmentReason,
    DocumentStatus,
    InventoryCount,
    LocationType,
    MovementDirection,
    MovementType,
    ReservationStatus,
    StockAdjustment,
    StockBalance,
    StockBatch,
    StockLocation,
    StockMovement,
    StockMovementBatchAllocation,
    StockReservation,
    StockTransfer,
)

QUANT_4 = Decimal("0.0001")
ZERO = Decimal("0.0000")


def q4(value: Decimal | int | str) -> Decimal:
    return Decimal(str(value)).quantize(QUANT_4, rounding=ROUND_HALF_UP)


class InventoryError(Exception):
    """Base domain error for inventory operations."""


class InsufficientStockError(InventoryError):
    """Raised when available or on-hand stock is insufficient."""


class DocumentStateError(InventoryError):
    """Raised when attempting to edit or double-post a non-draft document."""


class IdempotencyConflictError(DocumentStateError):
    """Raised when an idempotency_key is reused with different parameters or document."""


DEFAULT_LOCATIONS = (
    ("MAIN", "Основной", LocationType.MAIN, True, True),
    ("QUARANTINE", "Карантин", LocationType.QUARANTINE, False, False),
    ("DAMAGED", "Брак", LocationType.DAMAGED, False, False),
    ("IN_TRANSIT", "В пути", LocationType.IN_TRANSIT, False, False),
)


def ensure_warehouse_locations(warehouse: Warehouse) -> dict[str, StockLocation]:
    result: dict[str, StockLocation] = {}
    for code, name, loc_type, sellable, is_default in DEFAULT_LOCATIONS:
        loc, _ = StockLocation.objects.get_or_create(
            warehouse=warehouse,
            code=code,
            defaults={
                "organization": warehouse.organization,
                "company": warehouse.company,
                "branch": warehouse.branch,
                "name": name,
                "location_type": loc_type,
                "is_sellable": sellable,
                "is_default": is_default,
                "is_active": True,
            },
        )
        result[code] = loc
    return result


def get_default_location(warehouse: Warehouse, location_type: str = LocationType.MAIN) -> StockLocation:
    loc = StockLocation.objects.filter(
        warehouse=warehouse, location_type=location_type, is_active=True
    ).order_by("-is_default", "code").first()
    if loc is None:
        loc = ensure_warehouse_locations(warehouse).get(location_type.upper())
    if loc is None:
        loc = StockLocation.objects.filter(warehouse=warehouse, is_active=True).first()
    return loc


def _lock_or_create_balance(
    location: StockLocation, product: Product, variant: ProductVariant
) -> StockBalance:
    """Safely acquire a row-level FOR UPDATE lock on StockBalance even under concurrent first insert."""
    bal = (
        StockBalance.objects.select_for_update()
        .filter(location=location, variant=variant)
        .first()
    )
    if bal is not None:
        return bal

    try:
        with transaction.atomic():
            StockBalance.objects.create(
                organization=location.organization,
                company=location.company,
                branch=location.branch,
                warehouse=location.warehouse,
                location=location,
                product=product,
                variant=variant,
                on_hand_qty=ZERO,
                reserved_qty=ZERO,
                total_value=ZERO,
                avg_unit_cost=ZERO,
            )
    except IntegrityError:
        pass

    return StockBalance.objects.select_for_update().get(location=location, variant=variant)


def _refresh_avg_cost(balance: StockBalance) -> None:
    if balance.on_hand_qty > ZERO:
        balance.avg_unit_cost = q4(balance.total_value / balance.on_hand_qty)
    else:
        balance.total_value = ZERO
        balance.avg_unit_cost = ZERO


def _validate_variant_inventory_allowed(product: Product, variant: ProductVariant) -> None:
    if variant.product_id != product.id:
        raise InventoryError("Variant does not belong to product.")
    if not product.track_inventory:
        raise InventoryError(f"Product {product.sku} ({product.product_type}) does not track inventory.")


def _gen_batch_number(prefix: str = "LOT") -> str:
    return f"{prefix}-{timezone.now().strftime('%Y%m%d')}-{uuid.uuid4().hex[:6].upper()}"


@transaction.atomic
def receive_stock(
    *,
    location: StockLocation,
    product: Product,
    variant: ProductVariant,
    qty: Decimal,
    unit_cost: Decimal,
    movement_type: str = MovementType.RECEIPT,
    batch_number: str = "",
    expiry_date=None,
    received_at=None,
    supplier_id=None,
    reference_type: str = "",
    reference_id: str = "",
    reference_code: str = "",
    reversal_of: StockMovement | None = None,
    idempotency_key: str = "",
    is_quarantined: bool | None = None,
    is_damaged: bool | None = None,
    notes: str = "",
    actor=None,
    request=None,
) -> tuple[StockMovement, StockBatch]:
    _validate_variant_inventory_allowed(product, variant)
    if location.company_id != product.company_id:
        raise InventoryError("Location and product must belong to the same company.")

    qty_d = q4(qty)
    cost_d = q4(unit_cost)
    if qty_d <= ZERO:
        raise InventoryError("Receipt quantity must be greater than zero.")
    if cost_d < ZERO:
        raise InventoryError("Unit cost cannot be negative.")

    if idempotency_key:
        existing_mov = StockMovement.objects.filter(
            organization=location.organization, idempotency_key=idempotency_key
        ).first()
        if existing_mov is not None:
            if (
                existing_mov.direction != MovementDirection.IN
                or existing_mov.movement_type != movement_type
                or existing_mov.location_id != location.id
                or existing_mov.product_id != product.id
                or existing_mov.variant_id != variant.id
                or existing_mov.qty != qty_d
                or existing_mov.unit_cost != cost_d
            ):
                raise IdempotencyConflictError(
                    f"Idempotency key '{idempotency_key}' was already used for a different receipt operation."
                )
            existing_alloc = existing_mov.batch_allocations.select_related("batch").first()
            return existing_mov, existing_alloc.batch if existing_alloc else None

    now = received_at or timezone.now()
    total_cost = q4(qty_d * cost_d)
    quarantined = (
        is_quarantined
        if is_quarantined is not None
        else (location.location_type == LocationType.QUARANTINE)
    )
    damaged = (
        is_damaged
        if is_damaged is not None
        else (location.location_type == LocationType.DAMAGED)
    )

    balance = _lock_or_create_balance(location, product, variant)

    batch = StockBatch.objects.create(
        organization=location.organization,
        company=location.company,
        branch=location.branch,
        warehouse=location.warehouse,
        location=location,
        product=product,
        variant=variant,
        batch_number=batch_number or _gen_batch_number(),
        received_at=now,
        expiry_date=expiry_date,
        unit_cost=cost_d,
        initial_qty=qty_d,
        remaining_qty=qty_d,
        supplier_id=supplier_id,
        source_doc_type=reference_type,
        source_doc_id=str(reference_id or ""),
        is_quarantined=quarantined,
        is_damaged=damaged,
        idempotency_key=f"{idempotency_key}:batch" if idempotency_key else "",
    )

    movement = StockMovement.objects.create(
        organization=location.organization,
        company=location.company,
        branch=location.branch,
        warehouse=location.warehouse,
        location=location,
        product=product,
        variant=variant,
        movement_type=movement_type,
        direction=MovementDirection.IN,
        qty=qty_d,
        unit_cost=cost_d,
        total_cost=total_cost,
        reference_type=reference_type,
        reference_id=str(reference_id or ""),
        reference_code=reference_code,
        reversal_of=reversal_of,
        idempotency_key=idempotency_key,
        notes=notes,
        posted_at=now,
        created_by=actor if getattr(actor, "is_authenticated", False) else None,
    )

    StockMovementBatchAllocation.objects.create(
        movement=movement,
        batch=batch,
        qty=qty_d,
        unit_cost=cost_d,
        total_cost=total_cost,
    )

    balance.on_hand_qty = q4(balance.on_hand_qty + qty_d)
    balance.total_value = q4(balance.total_value + total_cost)
    _refresh_avg_cost(balance)
    balance.save(update_fields=["on_hand_qty", "total_value", "avg_unit_cost", "updated_at"])

    record_audit_event(
        action=f"inventory.{movement_type}",
        actor=actor,
        branch=location.branch,
        resource_type="stock_movement",
        resource_id=str(movement.id),
        metadata={
            "warehouse": location.warehouse.code,
            "location": location.code,
            "sku": variant.sku,
            "qty": str(qty_d),
            "batch_number": batch.batch_number,
        },
        request=request,
    )
    return movement, batch


@transaction.atomic
def issue_stock_fifo(
    *,
    location: StockLocation,
    product: Product,
    variant: ProductVariant,
    qty: Decimal,
    movement_type: str = MovementType.ISSUE,
    reference_type: str = "",
    reference_id: str = "",
    reference_code: str = "",
    reversal_of: StockMovement | None = None,
    idempotency_key: str = "",
    from_reserved: bool = False,
    allow_non_sellable: bool = False,
    posted_at=None,
    notes: str = "",
    actor=None,
    request=None,
) -> tuple[StockMovement, list[StockMovementBatchAllocation]]:
    """Atomically issue stock using strict FIFO cost layers, storing per-batch allocations."""
    _validate_variant_inventory_allowed(product, variant)
    if location.company_id != product.company_id:
        raise InventoryError("Location and product must belong to the same company.")

    qty_d = q4(qty)
    if qty_d <= ZERO:
        raise InventoryError("Issue quantity must be greater than zero.")

    if idempotency_key:
        existing_mov = StockMovement.objects.filter(
            organization=location.organization, idempotency_key=idempotency_key
        ).first()
        if existing_mov is not None:
            if (
                existing_mov.direction != MovementDirection.OUT
                or existing_mov.movement_type != movement_type
                or existing_mov.location_id != location.id
                or existing_mov.product_id != product.id
                or existing_mov.variant_id != variant.id
                or existing_mov.qty != qty_d
            ):
                raise IdempotencyConflictError(
                    f"Idempotency key '{idempotency_key}' was already used for a different issue operation."
                )
            return existing_mov, list(existing_mov.batch_allocations.select_related("batch"))

    balance = _lock_or_create_balance(location, product, variant)
    max_allowed = balance.on_hand_qty if from_reserved else (balance.on_hand_qty - balance.reserved_qty)
    if max_allowed < qty_d:
        raise InsufficientStockError(
            f"Insufficient stock for {variant.sku} at {location.warehouse.code}:{location.code}. "
            f"Requested={qty_d}, allowed={max_allowed}."
        )

    batch_qs = StockBatch.objects.select_for_update().filter(
        location=location,
        variant=variant,
        remaining_qty__gt=ZERO,
    )
    if not allow_non_sellable and location.location_type == LocationType.MAIN:
        batch_qs = batch_qs.filter(is_quarantined=False, is_damaged=False)
    batches = list(batch_qs.order_by("received_at", "created_at", "id"))

    remaining_to_issue = qty_d
    slices: list[tuple[StockBatch, Decimal, Decimal]] = []
    total_cost = ZERO

    for batch in batches:
        if remaining_to_issue <= ZERO:
            break
        take = min(batch.remaining_qty, remaining_to_issue)
        slice_cost = q4(take * batch.unit_cost)
        batch.remaining_qty = q4(batch.remaining_qty - take)
        batch.save(update_fields=["remaining_qty", "updated_at"])
        slices.append((batch, take, slice_cost))
        total_cost = q4(total_cost + slice_cost)
        remaining_to_issue = q4(remaining_to_issue - take)

    if remaining_to_issue > ZERO:
        raise InsufficientStockError(
            f"Insufficient eligible FIFO batches for {variant.sku}. Shortfall={remaining_to_issue}."
        )

    unit_cost = q4(total_cost / qty_d)
    now = posted_at or timezone.now()

    movement = StockMovement.objects.create(
        organization=location.organization,
        company=location.company,
        branch=location.branch,
        warehouse=location.warehouse,
        location=location,
        product=product,
        variant=variant,
        movement_type=movement_type,
        direction=MovementDirection.OUT,
        qty=qty_d,
        unit_cost=unit_cost,
        total_cost=total_cost,
        reference_type=reference_type,
        reference_id=str(reference_id or ""),
        reference_code=reference_code,
        reversal_of=reversal_of,
        idempotency_key=idempotency_key,
        notes=notes,
        posted_at=now,
        created_by=actor if getattr(actor, "is_authenticated", False) else None,
    )

    allocations: list[StockMovementBatchAllocation] = []
    for batch, take, slice_cost in slices:
        allocations.append(
            StockMovementBatchAllocation.objects.create(
                movement=movement,
                batch=batch,
                qty=take,
                unit_cost=batch.unit_cost,
                total_cost=slice_cost,
            )
        )

    balance.on_hand_qty = q4(balance.on_hand_qty - qty_d)
    if from_reserved:
        balance.reserved_qty = q4(max(ZERO, balance.reserved_qty - qty_d))
    balance.total_value = q4(max(ZERO, balance.total_value - total_cost))
    _refresh_avg_cost(balance)
    balance.save(update_fields=["on_hand_qty", "reserved_qty", "total_value", "avg_unit_cost", "updated_at"])

    record_audit_event(
        action=f"inventory.{movement_type}",
        actor=actor,
        branch=location.branch,
        resource_type="stock_movement",
        resource_id=str(movement.id),
        metadata={
            "warehouse": location.warehouse.code,
            "location": location.code,
            "sku": variant.sku,
            "qty": str(qty_d),
            "batches_used": len(allocations),
        },
        request=request,
    )
    return movement, allocations


@transaction.atomic
def reserve_stock(
    *,
    location: StockLocation,
    product: Product,
    variant: ProductVariant,
    qty: Decimal,
    reference_type: str = "",
    reference_id: str = "",
    idempotency_key: str = "",
    notes: str = "",
    expires_at=None,
    actor=None,
    request=None,
) -> StockReservation:
    """Atomically reserve available stock under a PostgreSQL FOR UPDATE lock."""
    _validate_variant_inventory_allowed(product, variant)
    qty_d = q4(qty)
    if qty_d <= ZERO:
        raise InventoryError("Reservation quantity must be greater than zero.")

    if idempotency_key:
        existing = StockReservation.objects.filter(
            organization=location.organization, idempotency_key=idempotency_key
        ).first()
        if existing is not None:
            if (
                existing.location_id != location.id
                or existing.product_id != product.id
                or existing.variant_id != variant.id
                or existing.qty != qty_d
                or existing.reference_type != reference_type
                or existing.reference_id != str(reference_id or "")
            ):
                raise IdempotencyConflictError(
                    f"Idempotency key '{idempotency_key}' was already used for a different reservation."
                )
            return existing

    balance = _lock_or_create_balance(location, product, variant)
    available = q4(balance.on_hand_qty - balance.reserved_qty)
    if available < qty_d:
        raise InsufficientStockError(
            f"Cannot reserve {qty_d} of {variant.sku}; available={available}."
        )

    balance.reserved_qty = q4(balance.reserved_qty + qty_d)
    balance.save(update_fields=["reserved_qty", "updated_at"])

    reservation = StockReservation.objects.create(
        organization=location.organization,
        company=location.company,
        branch=location.branch,
        warehouse=location.warehouse,
        location=location,
        product=product,
        variant=variant,
        qty=qty_d,
        status=ReservationStatus.ACTIVE,
        reference_type=reference_type,
        reference_id=str(reference_id or ""),
        idempotency_key=idempotency_key,
        notes=notes,
        expires_at=expires_at,
        created_by=actor if getattr(actor, "is_authenticated", False) else None,
    )

    record_audit_event(
        action="inventory.reserved",
        actor=actor,
        branch=location.branch,
        resource_type="stock_reservation",
        resource_id=str(reservation.id),
        metadata={"sku": variant.sku, "qty": str(qty_d), "location": location.code},
        request=request,
    )
    return reservation


@transaction.atomic
def release_reservation(reservation: StockReservation, *, actor=None, request=None) -> StockReservation:
    res = StockReservation.objects.select_for_update().get(id=reservation.id)
    if res.status == ReservationStatus.RELEASED:
        return res
    if res.status != ReservationStatus.ACTIVE:
        raise DocumentStateError("Only active reservations can be released.")

    balance = _lock_or_create_balance(res.location, res.product, res.variant)
    balance.reserved_qty = q4(max(ZERO, balance.reserved_qty - res.qty))
    balance.save(update_fields=["reserved_qty", "updated_at"])

    res.status = ReservationStatus.RELEASED
    res.released_at = timezone.now()
    res.released_by = actor if getattr(actor, "is_authenticated", False) else None
    res.save(update_fields=["status", "released_at", "released_by", "updated_at"])

    record_audit_event(
        action="inventory.reservation_released",
        actor=actor,
        branch=res.branch,
        resource_type="stock_reservation",
        resource_id=str(res.id),
        metadata={"sku": res.variant.sku, "qty": str(res.qty)},
        request=request,
    )
    return res


@transaction.atomic
def consume_reservation(
    reservation: StockReservation, *, reference_type: str = "", reference_id: str = "", actor=None, request=None
) -> tuple[StockReservation, StockMovement, list[StockMovementBatchAllocation]]:
    res = StockReservation.objects.select_for_update().get(id=reservation.id)
    if res.status != ReservationStatus.ACTIVE:
        raise DocumentStateError("Only active reservations can be consumed.")

    mov, allocs = issue_stock_fifo(
        location=res.location,
        product=res.product,
        variant=res.variant,
        qty=res.qty,
        movement_type=MovementType.ISSUE,
        reference_type=reference_type or res.reference_type,
        reference_id=reference_id or res.reference_id,
        from_reserved=True,
        actor=actor,
        request=request,
    )
    res.status = ReservationStatus.CONSUMED
    res.released_at = timezone.now()
    res.released_by = actor if getattr(actor, "is_authenticated", False) else None
    res.save(update_fields=["status", "released_at", "released_by", "updated_at"])
    return res, mov, allocs


@transaction.atomic
def post_transfer(
    transfer: StockTransfer, *, actor=None, request=None, idempotency_key: str = ""
) -> StockTransfer:
    """Post a draft transfer directly or dispatch it to IN_TRANSIT preserving exact FIFO batch costs."""
    trf = (
        StockTransfer.objects.select_for_update(of=("self",))
        .select_related("source_location", "dest_location", "transit_location", "source_warehouse", "dest_warehouse")
        .get(id=transfer.id)
    )
    if idempotency_key:
        holder = StockTransfer.objects.filter(
            organization=trf.organization, idempotency_key=idempotency_key
        ).exclude(id=trf.id).first()
        if holder is not None:
            raise IdempotencyConflictError(
                f"Idempotency key '{idempotency_key}' was already used by transfer {holder.number}."
            )
    if idempotency_key and trf.idempotency_key == idempotency_key and trf.status in (
        DocumentStatus.POSTED,
        DocumentStatus.IN_TRANSIT,
    ):
        return trf
    if trf.status != DocumentStatus.DRAFT:
        raise DocumentStateError(f"Transfer {trf.number} is already {trf.status} and cannot be posted again.")
    if trf.source_location_id == trf.dest_location_id:
        raise InventoryError("Source and destination locations must be different.")

    lines = list(trf.lines.select_related("product", "variant").order_by("id"))
    if not lines:
        raise InventoryError("Transfer must contain at least one line.")

    target_loc = trf.dest_location
    if trf.use_in_transit:
        target_loc = trf.transit_location or get_default_location(trf.dest_warehouse, LocationType.IN_TRANSIT)
        trf.transit_location = target_loc

    now = timezone.now()
    for line in lines:
        out_mov, allocs = issue_stock_fifo(
            location=trf.source_location,
            product=line.product,
            variant=line.variant,
            qty=line.qty,
            movement_type=MovementType.TRANSFER_OUT,
            reference_type="stock_transfer",
            reference_id=str(trf.id),
            reference_code=trf.number,
            allow_non_sellable=True,
            posted_at=now,
            notes=f"Transfer {trf.number} out",
            idempotency_key=f"trf:{trf.id}:{line.id}:out",
            actor=actor,
            request=request,
        )
        # Preserve original FIFO batch layers on receipt into target/transit location.
        for idx, alloc in enumerate(allocs):
            receive_stock(
                location=target_loc,
                product=line.product,
                variant=line.variant,
                qty=alloc.qty,
                unit_cost=alloc.unit_cost,
                movement_type=MovementType.TRANSFER_IN,
                batch_number=f"{alloc.batch.batch_number}",
                expiry_date=alloc.batch.expiry_date,
                received_at=alloc.batch.received_at,
                supplier_id=alloc.batch.supplier_id,
                reference_type="stock_transfer",
                reference_id=str(trf.id),
                reference_code=trf.number,
                idempotency_key=f"trf:{trf.id}:{line.id}:in:{idx}",
                notes=f"Transfer {trf.number} in",
                actor=actor,
                request=request,
            )
        line.unit_cost = out_mov.unit_cost
        line.total_cost = out_mov.total_cost
        line.save(update_fields=["unit_cost", "total_cost", "updated_at"])

    if trf.use_in_transit:
        trf.status = DocumentStatus.IN_TRANSIT
        trf.dispatched_at = now
    else:
        trf.status = DocumentStatus.POSTED
        trf.dispatched_at = now
        trf.received_at = now
    trf.posted_by = actor if getattr(actor, "is_authenticated", False) else None
    if idempotency_key and not trf.idempotency_key:
        trf.idempotency_key = idempotency_key
    trf.save(
        update_fields=[
            "transit_location",
            "status",
            "dispatched_at",
            "received_at",
            "posted_by",
            "idempotency_key",
            "updated_at",
        ]
    )
    record_audit_event(
        action="inventory.transfer_posted",
        actor=actor,
        branch=trf.source_warehouse.branch,
        resource_type="stock_transfer",
        resource_id=str(trf.id),
        metadata={"number": trf.number, "status": trf.status, "lines": len(lines)},
        request=request,
    )
    return trf


@transaction.atomic
def receive_in_transit_transfer(transfer: StockTransfer, *, actor=None, request=None) -> StockTransfer:
    trf = (
        StockTransfer.objects.select_for_update(of=("self",))
        .select_related("transit_location", "dest_location", "dest_warehouse")
        .get(id=transfer.id)
    )
    if trf.status != DocumentStatus.IN_TRANSIT:
        raise DocumentStateError("Only IN_TRANSIT transfers can be received.")
    now = timezone.now()
    for line in trf.lines.select_related("product", "variant").order_by("id"):
        _, allocs = issue_stock_fifo(
            location=trf.transit_location,
            product=line.product,
            variant=line.variant,
            qty=line.qty,
            movement_type=MovementType.TRANSFER_OUT,
            reference_type="stock_transfer_receive",
            reference_id=str(trf.id),
            reference_code=trf.number,
            allow_non_sellable=True,
            posted_at=now,
            idempotency_key=f"trf:{trf.id}:{line.id}:transit_out",
            actor=actor,
            request=request,
        )
        for idx, alloc in enumerate(allocs):
            receive_stock(
                location=trf.dest_location,
                product=line.product,
                variant=line.variant,
                qty=alloc.qty,
                unit_cost=alloc.unit_cost,
                movement_type=MovementType.TRANSFER_IN,
                batch_number=alloc.batch.batch_number,
                expiry_date=alloc.batch.expiry_date,
                received_at=alloc.batch.received_at,
                supplier_id=alloc.batch.supplier_id,
                reference_type="stock_transfer_receive",
                reference_id=str(trf.id),
                reference_code=trf.number,
                idempotency_key=f"trf:{trf.id}:{line.id}:dest_in:{idx}",
                actor=actor,
                request=request,
            )
    trf.status = DocumentStatus.POSTED
    trf.received_at = now
    trf.save(update_fields=["status", "received_at", "updated_at"])
    record_audit_event(
        action="inventory.transfer_received",
        actor=actor,
        branch=trf.dest_warehouse.branch,
        resource_type="stock_transfer",
        resource_id=str(trf.id),
        metadata={"number": trf.number},
        request=request,
    )
    return trf


INBOUND_REASONS = {AdjustmentReason.CORRECTION_IN, AdjustmentReason.OPENING_BALANCE}
QUARANTINE_MOVE_REASONS = {
    AdjustmentReason.QUARANTINE: LocationType.QUARANTINE,
    AdjustmentReason.DAMAGE: LocationType.DAMAGED,
    AdjustmentReason.QUARANTINE_RELEASE: LocationType.MAIN,
}


@transaction.atomic
def post_adjustment(
    adjustment: StockAdjustment, *, actor=None, request=None, idempotency_key: str = ""
) -> StockAdjustment:
    adj = (
        StockAdjustment.objects.select_for_update(of=("self",))
        .select_related("warehouse", "location", "branch")
        .get(id=adjustment.id)
    )
    if idempotency_key:
        holder = StockAdjustment.objects.filter(
            organization=adj.organization, idempotency_key=idempotency_key
        ).exclude(id=adj.id).first()
        if holder is not None:
            raise IdempotencyConflictError(
                f"Idempotency key '{idempotency_key}' was already used by adjustment {holder.number}."
            )
    if idempotency_key and adj.idempotency_key == idempotency_key and adj.status == DocumentStatus.POSTED:
        return adj
    if adj.status != DocumentStatus.DRAFT:
        raise DocumentStateError(f"Adjustment {adj.number} is already {adj.status}.")

    lines = list(adj.lines.select_related("product", "variant").order_by("id"))
    if not lines:
        raise InventoryError("Adjustment must contain at least one line.")

    now = timezone.now()
    total_cost = ZERO
    for line in lines:
        if adj.reason in INBOUND_REASONS:
            cost = line.unit_cost if line.unit_cost > ZERO else line.variant.effective_purchase_price
            mov, _ = receive_stock(
                location=adj.location,
                product=line.product,
                variant=line.variant,
                qty=line.qty,
                unit_cost=cost,
                movement_type=MovementType.ADJUSTMENT_IN,
                batch_number=line.batch_number or _gen_batch_number("ADJ"),
                expiry_date=line.expiry_date,
                received_at=now,
                reference_type="stock_adjustment",
                reference_id=str(adj.id),
                reference_code=adj.number,
                idempotency_key=f"adj:{adj.id}:{line.id}:in",
                notes=adj.notes or adj.reason,
                actor=actor,
                request=request,
            )
            line.unit_cost = mov.unit_cost
            line.total_cost = mov.total_cost
        elif adj.reason in QUARANTINE_MOVE_REASONS:
            target_type = QUARANTINE_MOVE_REASONS[adj.reason]
            target_loc = get_default_location(adj.warehouse, target_type)
            out_mtype = MovementType.QUARANTINE_OUT if adj.reason == AdjustmentReason.QUARANTINE_RELEASE else (
                MovementType.DAMAGE_OUT if adj.reason == AdjustmentReason.DAMAGE else MovementType.TRANSFER_OUT
            )
            in_mtype = MovementType.QUARANTINE_IN if adj.reason == AdjustmentReason.QUARANTINE else MovementType.TRANSFER_IN
            out_mov, allocs = issue_stock_fifo(
                location=adj.location,
                product=line.product,
                variant=line.variant,
                qty=line.qty,
                movement_type=out_mtype,
                reference_type="stock_adjustment",
                reference_id=str(adj.id),
                reference_code=adj.number,
                allow_non_sellable=True,
                posted_at=now,
                idempotency_key=f"adj:{adj.id}:{line.id}:q_out",
                notes=adj.notes or adj.reason,
                actor=actor,
                request=request,
            )
            for idx, alloc in enumerate(allocs):
                receive_stock(
                    location=target_loc,
                    product=line.product,
                    variant=line.variant,
                    qty=alloc.qty,
                    unit_cost=alloc.unit_cost,
                    movement_type=in_mtype,
                    batch_number=alloc.batch.batch_number,
                    expiry_date=alloc.batch.expiry_date,
                    received_at=alloc.batch.received_at,
                    supplier_id=alloc.batch.supplier_id,
                    reference_type="stock_adjustment",
                    reference_id=str(adj.id),
                    reference_code=adj.number,
                    idempotency_key=f"adj:{adj.id}:{line.id}:q_in:{idx}",
                    actor=actor,
                    request=request,
                )
            line.unit_cost = out_mov.unit_cost
            line.total_cost = out_mov.total_cost
        else:
            mov, _ = issue_stock_fifo(
                location=adj.location,
                product=line.product,
                variant=line.variant,
                qty=line.qty,
                movement_type=MovementType.ADJUSTMENT_OUT,
                reference_type="stock_adjustment",
                reference_id=str(adj.id),
                reference_code=adj.number,
                allow_non_sellable=True,
                posted_at=now,
                idempotency_key=f"adj:{adj.id}:{line.id}:out",
                notes=adj.notes or adj.reason,
                actor=actor,
                request=request,
            )
            line.unit_cost = mov.unit_cost
            line.total_cost = mov.total_cost

        line.save(update_fields=["unit_cost", "total_cost", "updated_at"])
        total_cost = q4(total_cost + line.total_cost)

    adj.status = DocumentStatus.POSTED
    adj.total_cost = total_cost
    adj.posted_at = now
    adj.posted_by = actor if getattr(actor, "is_authenticated", False) else None
    if idempotency_key and not adj.idempotency_key:
        adj.idempotency_key = idempotency_key
    adj.save(update_fields=["status", "total_cost", "posted_at", "posted_by", "idempotency_key", "updated_at"])

    record_audit_event(
        action="inventory.adjustment_posted",
        actor=actor,
        branch=adj.branch,
        resource_type="stock_adjustment",
        resource_id=str(adj.id),
        metadata={"number": adj.number, "reason": adj.reason, "lines": len(lines)},
        request=request,
    )
    return adj


@transaction.atomic
def post_inventory_count(
    inv_count: InventoryCount, *, actor=None, request=None, idempotency_key: str = ""
) -> InventoryCount:
    cnt = (
        InventoryCount.objects.select_for_update(of=("self",))
        .select_related("warehouse", "location", "branch")
        .get(id=inv_count.id)
    )
    if idempotency_key:
        holder = InventoryCount.objects.filter(
            organization=cnt.organization, idempotency_key=idempotency_key
        ).exclude(id=cnt.id).first()
        if holder is not None:
            raise IdempotencyConflictError(
                f"Idempotency key '{idempotency_key}' was already used by count {holder.number}."
            )
    if idempotency_key and cnt.idempotency_key == idempotency_key and cnt.status == DocumentStatus.POSTED:
        return cnt
    if cnt.status not in (DocumentStatus.DRAFT, DocumentStatus.IN_PROGRESS):
        raise DocumentStateError(f"Inventory count {cnt.number} is already {cnt.status}.")

    lines = list(cnt.lines.select_related("product", "variant").order_by("id"))
    if not lines:
        raise InventoryError("Inventory count must contain at least one line.")

    now = timezone.now()
    for line in lines:
        balance = _lock_or_create_balance(cnt.location, line.product, line.variant)
        system_qty = balance.on_hand_qty
        variance = q4(line.counted_qty - system_qty)
        line.system_qty = system_qty
        line.variance_qty = variance

        if variance > ZERO:
            cost = line.unit_cost if line.unit_cost > ZERO else (
                balance.avg_unit_cost if balance.avg_unit_cost > ZERO else line.variant.effective_purchase_price
            )
            mov, _ = receive_stock(
                location=cnt.location,
                product=line.product,
                variant=line.variant,
                qty=variance,
                unit_cost=cost,
                movement_type=MovementType.COUNT_GAIN,
                batch_number=_gen_batch_number("CNT"),
                received_at=now,
                reference_type="inventory_count",
                reference_id=str(cnt.id),
                reference_code=cnt.number,
                idempotency_key=f"cnt:{cnt.id}:{line.id}:gain",
                notes=line.notes or f"Inventory count gain {cnt.number}",
                actor=actor,
                request=request,
            )
            line.unit_cost = mov.unit_cost
            line.total_cost_impact = mov.total_cost
        elif variance < ZERO:
            mov, _ = issue_stock_fifo(
                location=cnt.location,
                product=line.product,
                variant=line.variant,
                qty=abs(variance),
                movement_type=MovementType.COUNT_LOSS,
                reference_type="inventory_count",
                reference_id=str(cnt.id),
                reference_code=cnt.number,
                allow_non_sellable=True,
                posted_at=now,
                idempotency_key=f"cnt:{cnt.id}:{line.id}:loss",
                notes=line.notes or f"Inventory count loss {cnt.number}",
                actor=actor,
                request=request,
            )
            line.unit_cost = mov.unit_cost
            line.total_cost_impact = q4(-mov.total_cost)
        else:
            line.unit_cost = balance.avg_unit_cost
            line.total_cost_impact = ZERO
        line.save(update_fields=["system_qty", "variance_qty", "unit_cost", "total_cost_impact", "updated_at"])

    cnt.status = DocumentStatus.POSTED
    cnt.posted_at = now
    cnt.posted_by = actor if getattr(actor, "is_authenticated", False) else None
    if idempotency_key and not cnt.idempotency_key:
        cnt.idempotency_key = idempotency_key
    cnt.save(update_fields=["status", "posted_at", "posted_by", "idempotency_key", "updated_at"])

    record_audit_event(
        action="inventory.count_posted",
        actor=actor,
        branch=cnt.branch,
        resource_type="inventory_count",
        resource_id=str(cnt.id),
        metadata={"number": cnt.number, "lines": len(lines)},
        request=request,
    )
    return cnt


@transaction.atomic
def rebuild_stock_balances(*, company=None) -> int:
    """Deterministically reconstruct StockBalance rows purely from immutable StockMovement ledger + active reservations."""
    mov_qs = StockMovement.objects.all()
    res_qs = StockReservation.objects.filter(status=ReservationStatus.ACTIVE)
    bal_qs = StockBalance.objects.all()
    if company is not None:
        mov_qs = mov_qs.filter(company=company)
        res_qs = res_qs.filter(company=company)
        bal_qs = bal_qs.filter(company=company)

    aggregated = mov_qs.values(
        "organization_id", "company_id", "branch_id", "warehouse_id", "location_id", "product_id", "variant_id"
    ).annotate(
        net_qty=Sum(
            Case(
                When(direction=MovementDirection.IN, then=F("qty")),
                default=-F("qty"),
            )
        ),
        net_value=Sum(
            Case(
                When(direction=MovementDirection.IN, then=F("total_cost")),
                default=-F("total_cost"),
            )
        ),
    )

    reserved_map: dict[tuple, Decimal] = {}
    for row in res_qs.values("location_id", "variant_id").annotate(total_res=Sum("qty")):
        reserved_map[(row["location_id"], row["variant_id"])] = q4(row["total_res"] or ZERO)

    bal_qs.delete()
    rebuilt = 0
    for row in aggregated:
        on_hand = q4(row["net_qty"] or ZERO)
        value = q4(max(ZERO, row["net_value"] or ZERO)) if on_hand > ZERO else ZERO
        avg = q4(value / on_hand) if on_hand > ZERO else ZERO
        reserved = reserved_map.get((row["location_id"], row["variant_id"]), ZERO)
        StockBalance.objects.create(
            organization_id=row["organization_id"],
            company_id=row["company_id"],
            branch_id=row["branch_id"],
            warehouse_id=row["warehouse_id"],
            location_id=row["location_id"],
            product_id=row["product_id"],
            variant_id=row["variant_id"],
            on_hand_qty=on_hand,
            reserved_qty=reserved,
            total_value=value,
            avg_unit_cost=avg,
        )
        rebuilt += 1
    return rebuilt
