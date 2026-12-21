"""REST API views for Mise Inventory & FIFO engine with atomic concurrency safety."""

from __future__ import annotations

import uuid
from decimal import Decimal

from django.db import transaction
from django.db.models import F, Q
from django.shortcuts import get_object_or_404
from django.utils import timezone
from rest_framework import status
from rest_framework.exceptions import PermissionDenied, ValidationError
from rest_framework.permissions import IsAuthenticated
from rest_framework.response import Response
from rest_framework.views import APIView

from apps.audit.services import record_audit_event
from apps.catalog.models import ProductVariant
from apps.common.pagination import StandardPagination
from apps.rbac.services import user_has_permission
from apps.tenancy.access import (
    assert_branch_access,
    assert_warehouse_access,
    get_accessible_branches,
    get_accessible_warehouses,
)

from .models import (
    DocumentStatus,
    InventoryCount,
    InventoryCountLine,
    LocationType,
    StockAdjustment,
    StockAdjustmentLine,
    StockBalance,
    StockBatch,
    StockLocation,
    StockMovement,
    StockReservation,
    StockTransfer,
    StockTransferLine,
)
from .serializers import (
    InventoryCountSerializer,
    StockAdjustmentSerializer,
    StockBalanceSerializer,
    StockBatchSerializer,
    StockLocationSerializer,
    StockMovementSerializer,
    StockReservationSerializer,
    StockTransferSerializer,
)
from .services import (
    DocumentStateError,
    InsufficientStockError,
    InventoryError,
    ensure_warehouse_locations,
    get_default_location,
    issue_stock_fifo,
    post_adjustment,
    post_inventory_count,
    post_transfer,
    rebuild_stock_balances,
    receive_in_transit_transfer,
    receive_stock,
    release_reservation,
    reserve_stock,
)


def _require_wh_perm(user, warehouse_id, perm_code: str, *, request=None):
    wh = assert_warehouse_access(user, warehouse_id, request=request)
    if not user_has_permission(user, perm_code, organization_id=wh.organization_id, branch_id=wh.branch_id):
        record_audit_event(
            action="access.denied",
            actor=user,
            branch=wh.branch,
            resource_type="inventory",
            resource_id=str(wh.id),
            metadata={"missing_permission": perm_code},
            request=request,
        )
        raise PermissionDenied(f"Permission '{perm_code}' is required.")
    return wh


def _scoped_warehouses(user, perm_code: str, *, branch_id=None, warehouse_id=None, request=None):
    if warehouse_id:
        return [_require_wh_perm(user, warehouse_id, perm_code, request=request)]
    if branch_id:
        assert_branch_access(user, branch_id, request=request)
    qs = get_accessible_warehouses(user, branch_id=branch_id)
    warehouses = list(qs)
    allowed = [
        w for w in warehouses
        if user_has_permission(user, perm_code, organization_id=w.organization_id, branch_id=w.branch_id)
    ]
    if warehouses and not allowed:
        raise PermissionDenied(f"Permission '{perm_code}' is required.")
    return allowed


def _can_view_cost(user, warehouses) -> bool:
    if not warehouses:
        return False
    return all(
        user_has_permission(user, "finance.view_cost", organization_id=w.organization_id, branch_id=w.branch_id)
        for w in warehouses
    )


def _gen_doc_number(prefix: str) -> str:
    return f"{prefix}-{timezone.now().strftime('%Y%m%d')}-{uuid.uuid4().hex[:5].upper()}"


def _domain_error_response(exc: InventoryError):
    code = status.HTTP_409_CONFLICT if isinstance(exc, (InsufficientStockError, DocumentStateError)) else status.HTTP_400_BAD_REQUEST
    return Response({"detail": str(exc)}, status=code)


class StockLocationListView(APIView):
    permission_classes = [IsAuthenticated]

    def get(self, request):
        warehouses = _scoped_warehouses(
            request.user,
            "inventory.view",
            branch_id=request.query_params.get("branch_id"),
            warehouse_id=request.query_params.get("warehouse_id"),
            request=request,
        )
        for wh in warehouses:
            ensure_warehouse_locations(wh)
        qs = StockLocation.objects.filter(warehouse__in=warehouses, is_active=True).select_related("warehouse", "branch")
        return Response(StockLocationSerializer(qs, many=True).data)


class StockBalanceListView(APIView):
    permission_classes = [IsAuthenticated]

    def get(self, request):
        warehouses = _scoped_warehouses(
            request.user,
            "inventory.view",
            branch_id=request.query_params.get("branch_id"),
            warehouse_id=request.query_params.get("warehouse_id"),
            request=request,
        )
        include_cost = _can_view_cost(request.user, warehouses)
        qs = StockBalance.objects.filter(warehouse__in=warehouses).select_related(
            "warehouse", "location", "product", "product__base_uom", "variant"
        )
        loc_type = request.query_params.get("location_type")
        if loc_type:
            qs = qs.filter(location__location_type=loc_type)
        raw_vids = request.query_params.get("variant_ids", "").strip()
        if raw_vids:
            parts = [p.strip() for p in raw_vids.split(",") if p.strip()][:100]
            try:
                parsed_vids = [uuid.UUID(p) for p in parts]
            except ValueError as exc:
                raise ValidationError({"variant_ids": "All variant_ids must be valid UUIDs."}) from exc
            if parsed_vids:
                qs = qs.filter(variant_id__in=parsed_vids)
        search = request.query_params.get("search", "").strip()
        if search:
            qs = qs.filter(
                Q(product__name__icontains=search)
                | Q(product__sku__icontains=search)
                | Q(variant__sku__icontains=search)
                | Q(variant__name__icontains=search)
            )
        if request.query_params.get("low_stock") == "true":
            qs = qs.filter(
                location__location_type=LocationType.MAIN,
            ).filter(
                Q(variant__min_stock_qty__gt=0, on_hand_qty__lt=F("variant__min_stock_qty"))
                | Q(variant__min_stock_qty__isnull=True, product__min_stock_qty__gt=0, on_hand_qty__lt=F("product__min_stock_qty"))
            )
        paginator = StandardPagination()
        page = paginator.paginate_queryset(qs, request)
        return paginator.get_paginated_response(
            StockBalanceSerializer(page, many=True, context={"include_cost": include_cost}).data
        )


class StockBatchListView(APIView):
    permission_classes = [IsAuthenticated]

    def get(self, request):
        warehouses = _scoped_warehouses(
            request.user,
            "inventory.view",
            branch_id=request.query_params.get("branch_id"),
            warehouse_id=request.query_params.get("warehouse_id"),
            request=request,
        )
        include_cost = _can_view_cost(request.user, warehouses)
        qs = StockBatch.objects.filter(warehouse__in=warehouses).select_related(
            "warehouse", "location", "product", "variant"
        )
        variant_id = request.query_params.get("variant_id")
        if variant_id:
            qs = qs.filter(variant_id=variant_id)
        if request.query_params.get("only_available") == "true":
            qs = qs.filter(remaining_qty__gt=0)
        paginator = StandardPagination()
        page = paginator.paginate_queryset(qs, request)
        return paginator.get_paginated_response(
            StockBatchSerializer(page, many=True, context={"include_cost": include_cost}).data
        )


class StockMovementListView(APIView):
    permission_classes = [IsAuthenticated]

    def get(self, request):
        warehouses = _scoped_warehouses(
            request.user,
            "inventory.view",
            branch_id=request.query_params.get("branch_id"),
            warehouse_id=request.query_params.get("warehouse_id"),
            request=request,
        )
        include_cost = _can_view_cost(request.user, warehouses)
        qs = StockMovement.objects.filter(warehouse__in=warehouses).select_related(
            "warehouse", "location", "product", "variant", "created_by"
        ).prefetch_related("batch_allocations__batch")
        mtype = request.query_params.get("movement_type")
        if mtype:
            qs = qs.filter(movement_type=mtype)
        variant_id = request.query_params.get("variant_id")
        if variant_id:
            qs = qs.filter(variant_id=variant_id)
        search = request.query_params.get("search", "").strip()
        if search:
            qs = qs.filter(
                Q(product__name__icontains=search)
                | Q(variant__sku__icontains=search)
                | Q(reference_code__icontains=search)
            )
        paginator = StandardPagination()
        page = paginator.paginate_queryset(qs, request)
        return paginator.get_paginated_response(
            StockMovementSerializer(page, many=True, context={"include_cost": include_cost}).data
        )


class StockMovementDetailView(APIView):
    permission_classes = [IsAuthenticated]

    def _get(self, request, pk):
        mov = get_object_or_404(StockMovement.objects.select_related("warehouse"), pk=pk)
        _require_wh_perm(request.user, mov.warehouse_id, "inventory.view", request=request)
        return mov

    def get(self, request, pk):
        mov = self._get(request, pk)
        include_cost = _can_view_cost(request.user, [mov.warehouse])
        return Response(StockMovementSerializer(mov, context={"include_cost": include_cost}).data)

    def patch(self, request, pk):
        self._get(request, pk)
        return Response(
            {"detail": "Posted stock movements are immutable. Create a linked adjustment instead."},
            status=status.HTTP_409_CONFLICT,
        )

    def delete(self, request, pk):
        self._get(request, pk)
        return Response(
            {"detail": "Posted stock movements cannot be deleted."},
            status=status.HTTP_409_CONFLICT,
        )


class DirectReceiveView(APIView):
    permission_classes = [IsAuthenticated]

    def post(self, request):
        wh = _require_wh_perm(request.user, request.data.get("warehouse"), "inventory.manage", request=request)
        loc_id = request.data.get("location")
        loc = get_object_or_404(StockLocation, pk=loc_id, warehouse=wh) if loc_id else get_default_location(wh, LocationType.MAIN)
        variant = get_object_or_404(ProductVariant.objects.select_related("product"), pk=request.data.get("variant"))
        try:
            mov, batch = receive_stock(
                location=loc,
                product=variant.product,
                variant=variant,
                qty=Decimal(str(request.data.get("qty", "0"))),
                unit_cost=Decimal(str(request.data.get("unit_cost", variant.effective_purchase_price))),
                batch_number=str(request.data.get("batch_number", "")),
                expiry_date=request.data.get("expiry_date") or None,
                idempotency_key=str(request.data.get("idempotency_key", "")),
                notes=str(request.data.get("notes", "")),
                actor=request.user,
                request=request,
            )
        except InventoryError as exc:
            return _domain_error_response(exc)
        include_cost = _can_view_cost(request.user, [wh])
        return Response(
            {
                "movement": StockMovementSerializer(mov, context={"include_cost": include_cost}).data,
                "batch": StockBatchSerializer(batch, context={"include_cost": include_cost}).data if batch else None,
            },
            status=status.HTTP_201_CREATED,
        )


class DirectIssueView(APIView):
    permission_classes = [IsAuthenticated]

    def post(self, request):
        wh = _require_wh_perm(request.user, request.data.get("warehouse"), "inventory.manage", request=request)
        loc_id = request.data.get("location")
        loc = get_object_or_404(StockLocation, pk=loc_id, warehouse=wh) if loc_id else get_default_location(wh, LocationType.MAIN)
        variant = get_object_or_404(ProductVariant.objects.select_related("product"), pk=request.data.get("variant"))
        try:
            mov, _ = issue_stock_fifo(
                location=loc,
                product=variant.product,
                variant=variant,
                qty=Decimal(str(request.data.get("qty", "0"))),
                idempotency_key=str(request.data.get("idempotency_key", "")),
                notes=str(request.data.get("notes", "")),
                actor=request.user,
                request=request,
            )
        except InventoryError as exc:
            return _domain_error_response(exc)
        include_cost = _can_view_cost(request.user, [wh])
        return Response(
            StockMovementSerializer(mov, context={"include_cost": include_cost}).data,
            status=status.HTTP_201_CREATED,
        )


class StockReservationListCreateView(APIView):
    permission_classes = [IsAuthenticated]

    def get(self, request):
        warehouses = _scoped_warehouses(
            request.user,
            "inventory.view",
            branch_id=request.query_params.get("branch_id"),
            warehouse_id=request.query_params.get("warehouse_id"),
            request=request,
        )
        qs = StockReservation.objects.filter(warehouse__in=warehouses).select_related(
            "warehouse", "location", "product", "variant"
        )
        st = request.query_params.get("status")
        if st:
            qs = qs.filter(status=st)
        return Response(StockReservationSerializer(qs, many=True).data)

    def post(self, request):
        wh = _require_wh_perm(request.user, request.data.get("warehouse"), "inventory.manage", request=request)
        loc_id = request.data.get("location")
        loc = get_object_or_404(StockLocation, pk=loc_id, warehouse=wh) if loc_id else get_default_location(wh, LocationType.MAIN)
        variant = get_object_or_404(ProductVariant.objects.select_related("product"), pk=request.data.get("variant"))
        try:
            res = reserve_stock(
                location=loc,
                product=variant.product,
                variant=variant,
                qty=Decimal(str(request.data.get("qty", "0"))),
                reference_type=str(request.data.get("reference_type", "")),
                reference_id=str(request.data.get("reference_id", "")),
                idempotency_key=str(request.data.get("idempotency_key", "")),
                notes=str(request.data.get("notes", "")),
                actor=request.user,
                request=request,
            )
        except InventoryError as exc:
            return _domain_error_response(exc)
        return Response(StockReservationSerializer(res).data, status=status.HTTP_201_CREATED)


class StockReservationReleaseView(APIView):
    permission_classes = [IsAuthenticated]

    def post(self, request, pk):
        res = get_object_or_404(StockReservation, pk=pk)
        _require_wh_perm(request.user, res.warehouse_id, "inventory.manage", request=request)
        try:
            res = release_reservation(res, actor=request.user, request=request)
        except InventoryError as exc:
            return _domain_error_response(exc)
        return Response(StockReservationSerializer(res).data)


class StockTransferListCreateView(APIView):
    permission_classes = [IsAuthenticated]

    def get(self, request):
        warehouses = _scoped_warehouses(
            request.user,
            "inventory.view",
            branch_id=request.query_params.get("branch_id"),
            request=request,
        )
        include_cost = _can_view_cost(request.user, warehouses)
        qs = (
            StockTransfer.objects.filter(Q(source_warehouse__in=warehouses) | Q(dest_warehouse__in=warehouses))
            .distinct()
            .select_related("source_warehouse", "dest_warehouse", "source_location", "dest_location")
            .prefetch_related("lines__product", "lines__variant")
        )
        return Response(StockTransferSerializer(qs, many=True, context={"include_cost": include_cost}).data)

    @transaction.atomic
    def post(self, request):
        src_wh = _require_wh_perm(request.user, request.data.get("source_warehouse"), "inventory.manage", request=request)
        dst_wh = _require_wh_perm(request.user, request.data.get("dest_warehouse"), "inventory.manage", request=request)
        if src_wh.company_id != dst_wh.company_id:
            raise ValidationError("Source and destination warehouses must belong to the same company.")
        src_loc = (
            get_object_or_404(StockLocation, pk=request.data["source_location"], warehouse=src_wh)
            if request.data.get("source_location")
            else get_default_location(src_wh, LocationType.MAIN)
        )
        dst_loc = (
            get_object_or_404(StockLocation, pk=request.data["dest_location"], warehouse=dst_wh)
            if request.data.get("dest_location")
            else get_default_location(dst_wh, LocationType.MAIN)
        )
        lines_data = request.data.get("lines") or []
        if not lines_data:
            raise ValidationError({"lines": "At least one transfer line is required."})

        trf = StockTransfer.objects.create(
            organization=src_wh.organization,
            company=src_wh.company,
            number=request.data.get("number") or _gen_doc_number("TRF"),
            source_warehouse=src_wh,
            source_location=src_loc,
            dest_warehouse=dst_wh,
            dest_location=dst_loc,
            use_in_transit=bool(request.data.get("use_in_transit", False)),
            notes=str(request.data.get("notes", "")),
            created_by=request.user,
        )
        for item in lines_data:
            variant = get_object_or_404(ProductVariant.objects.select_related("product"), pk=item["variant"], company=src_wh.company)
            StockTransferLine.objects.create(
                transfer=trf,
                product=variant.product,
                variant=variant,
                qty=Decimal(str(item["qty"])),
            )
        include_cost = _can_view_cost(request.user, [src_wh, dst_wh])
        return Response(
            StockTransferSerializer(trf, context={"include_cost": include_cost}).data,
            status=status.HTTP_201_CREATED,
        )


class StockTransferPostView(APIView):
    permission_classes = [IsAuthenticated]

    def post(self, request, pk):
        trf = get_object_or_404(StockTransfer, pk=pk)
        _require_wh_perm(request.user, trf.source_warehouse_id, "inventory.manage", request=request)
        try:
            trf = post_transfer(trf, actor=request.user, request=request, idempotency_key=str(request.data.get("idempotency_key", "")))
        except InventoryError as exc:
            return _domain_error_response(exc)
        include_cost = _can_view_cost(request.user, [trf.source_warehouse, trf.dest_warehouse])
        return Response(StockTransferSerializer(trf, context={"include_cost": include_cost}).data)


class StockTransferReceiveView(APIView):
    permission_classes = [IsAuthenticated]

    def post(self, request, pk):
        trf = get_object_or_404(StockTransfer, pk=pk)
        _require_wh_perm(request.user, trf.dest_warehouse_id, "inventory.manage", request=request)
        try:
            trf = receive_in_transit_transfer(trf, actor=request.user, request=request)
        except InventoryError as exc:
            return _domain_error_response(exc)
        include_cost = _can_view_cost(request.user, [trf.source_warehouse, trf.dest_warehouse])
        return Response(StockTransferSerializer(trf, context={"include_cost": include_cost}).data)


class StockAdjustmentListCreateView(APIView):
    permission_classes = [IsAuthenticated]

    def get(self, request):
        warehouses = _scoped_warehouses(
            request.user,
            "inventory.view",
            branch_id=request.query_params.get("branch_id"),
            warehouse_id=request.query_params.get("warehouse_id"),
            request=request,
        )
        include_cost = _can_view_cost(request.user, warehouses)
        qs = (
            StockAdjustment.objects.filter(warehouse__in=warehouses)
            .select_related("warehouse", "location")
            .prefetch_related("lines__product", "lines__variant")
        )
        return Response(StockAdjustmentSerializer(qs, many=True, context={"include_cost": include_cost}).data)

    @transaction.atomic
    def post(self, request):
        wh = _require_wh_perm(request.user, request.data.get("warehouse"), "inventory.manage", request=request)
        loc = (
            get_object_or_404(StockLocation, pk=request.data["location"], warehouse=wh)
            if request.data.get("location")
            else get_default_location(wh, LocationType.MAIN)
        )
        lines_data = request.data.get("lines") or []
        if not lines_data:
            raise ValidationError({"lines": "At least one adjustment line is required."})
        adj = StockAdjustment.objects.create(
            organization=wh.organization,
            company=wh.company,
            branch=wh.branch,
            warehouse=wh,
            location=loc,
            number=request.data.get("number") or _gen_doc_number("ADJ"),
            reason=request.data.get("reason", "write_off"),
            reversal_of_id=request.data.get("reversal_of") or None,
            notes=str(request.data.get("notes", "")),
            created_by=request.user,
        )
        for item in lines_data:
            variant = get_object_or_404(ProductVariant.objects.select_related("product"), pk=item["variant"], company=wh.company)
            StockAdjustmentLine.objects.create(
                adjustment=adj,
                product=variant.product,
                variant=variant,
                qty=Decimal(str(item["qty"])),
                unit_cost=Decimal(str(item.get("unit_cost", "0"))),
                batch_number=str(item.get("batch_number", "")),
                expiry_date=item.get("expiry_date") or None,
            )
        include_cost = _can_view_cost(request.user, [wh])
        return Response(
            StockAdjustmentSerializer(adj, context={"include_cost": include_cost}).data,
            status=status.HTTP_201_CREATED,
        )


class StockAdjustmentPostView(APIView):
    permission_classes = [IsAuthenticated]

    def post(self, request, pk):
        adj = get_object_or_404(StockAdjustment, pk=pk)
        _require_wh_perm(request.user, adj.warehouse_id, "inventory.manage", request=request)
        try:
            adj = post_adjustment(adj, actor=request.user, request=request, idempotency_key=str(request.data.get("idempotency_key", "")))
        except InventoryError as exc:
            return _domain_error_response(exc)
        include_cost = _can_view_cost(request.user, [adj.warehouse])
        return Response(StockAdjustmentSerializer(adj, context={"include_cost": include_cost}).data)


class InventoryCountListCreateView(APIView):
    permission_classes = [IsAuthenticated]

    def get(self, request):
        warehouses = _scoped_warehouses(
            request.user,
            "inventory.view",
            branch_id=request.query_params.get("branch_id"),
            warehouse_id=request.query_params.get("warehouse_id"),
            request=request,
        )
        include_cost = _can_view_cost(request.user, warehouses)
        qs = (
            InventoryCount.objects.filter(warehouse__in=warehouses)
            .select_related("warehouse", "location")
            .prefetch_related("lines__product", "lines__variant")
        )
        return Response(InventoryCountSerializer(qs, many=True, context={"include_cost": include_cost}).data)

    @transaction.atomic
    def post(self, request):
        wh = _require_wh_perm(request.user, request.data.get("warehouse"), "inventory.manage", request=request)
        loc = (
            get_object_or_404(StockLocation, pk=request.data["location"], warehouse=wh)
            if request.data.get("location")
            else get_default_location(wh, LocationType.MAIN)
        )
        lines_data = request.data.get("lines") or []
        if not lines_data:
            raise ValidationError({"lines": "At least one count line is required."})
        cnt = InventoryCount.objects.create(
            organization=wh.organization,
            company=wh.company,
            branch=wh.branch,
            warehouse=wh,
            location=loc,
            number=request.data.get("number") or _gen_doc_number("CNT"),
            status=DocumentStatus.DRAFT,
            notes=str(request.data.get("notes", "")),
            created_by=request.user,
        )
        for item in lines_data:
            variant = get_object_or_404(ProductVariant.objects.select_related("product"), pk=item["variant"], company=wh.company)
            bal = StockBalance.objects.filter(location=loc, variant=variant).first()
            sys_qty = bal.on_hand_qty if bal else Decimal("0.0000")
            counted_qty = Decimal(str(item["counted_qty"]))
            InventoryCountLine.objects.create(
                inventory_count=cnt,
                product=variant.product,
                variant=variant,
                system_qty=sys_qty,
                counted_qty=counted_qty,
                variance_qty=counted_qty - sys_qty,
                unit_cost=Decimal(str(item.get("unit_cost", "0"))),
                notes=str(item.get("notes", "")),
            )
        include_cost = _can_view_cost(request.user, [wh])
        return Response(
            InventoryCountSerializer(cnt, context={"include_cost": include_cost}).data,
            status=status.HTTP_201_CREATED,
        )


class InventoryCountPostView(APIView):
    permission_classes = [IsAuthenticated]

    def post(self, request, pk):
        cnt = get_object_or_404(InventoryCount, pk=pk)
        _require_wh_perm(request.user, cnt.warehouse_id, "inventory.manage", request=request)
        try:
            cnt = post_inventory_count(cnt, actor=request.user, request=request, idempotency_key=str(request.data.get("idempotency_key", "")))
        except InventoryError as exc:
            return _domain_error_response(exc)
        include_cost = _can_view_cost(request.user, [cnt.warehouse])
        return Response(InventoryCountSerializer(cnt, context={"include_cost": include_cost}).data)


class RebuildBalancesView(APIView):
    """Admin/manager diagnostic endpoint to reconstruct StockBalance from immutable StockMovement ledger."""

    permission_classes = [IsAuthenticated]

    def post(self, request):
        branches = list(get_accessible_branches(request.user))
        if not branches or not any(
            user_has_permission(request.user, "inventory.manage", organization_id=b.organization_id, branch_id=b.id)
            for b in branches
        ):
            raise PermissionDenied("inventory.manage permission is required.")
        companies = {b.company for b in branches}
        rebuilt = sum(rebuild_stock_balances(company=c) for c in companies)
        return Response({"rebuilt_balances": rebuilt})
