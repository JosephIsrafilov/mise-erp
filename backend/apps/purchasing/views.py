"""REST API views for Suppliers, Purchase Orders, Goods Receipts, and Purchase Price History."""

from __future__ import annotations

import uuid
from decimal import Decimal

from django.db import transaction
from django.db.models import Q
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
from apps.inventory.models import LocationType, StockLocation
from apps.inventory.services import (
    DocumentStateError,
    InventoryError,
    get_default_location,
)
from apps.rbac.services import user_has_permission
from apps.tenancy.access import (
    assert_branch_access,
    assert_company_access,
    assert_warehouse_access,
    get_accessible_companies,
    get_accessible_warehouses,
)

from .models import (
    GoodsReceipt,
    GoodsReceiptLine,
    GoodsReceiptStatus,
    PurchaseOrder,
    PurchaseOrderLine,
    PurchaseOrderStatus,
    Supplier,
    SupplierContact,
)
from .serializers import (
    GoodsReceiptSerializer,
    PriceHistoryItemSerializer,
    PurchaseOrderSerializer,
    SupplierContactSerializer,
    SupplierSerializer,
)
from .services import post_goods_receipt, recalc_purchase_order_totals


def _require_company_perm(user, company_id, perm_code: str, *, request=None):
    company = assert_company_access(user, company_id, request=request)
    if not user_has_permission(user, perm_code, organization_id=company.organization_id):
        record_audit_event(
            action="access.denied",
            actor=user,
            company=company,
            resource_type="purchasing",
            resource_id=str(company.id),
            metadata={"missing_permission": perm_code},
            request=request,
        )
        raise PermissionDenied(f"Permission '{perm_code}' is required.")
    return company


def _scoped_companies(user, company_id, perm_code: str, *, request=None):
    if company_id:
        return [_require_company_perm(user, company_id, perm_code, request=request)]
    companies = list(get_accessible_companies(user))
    allowed = [c for c in companies if user_has_permission(user, perm_code, organization_id=c.organization_id)]
    if companies and not allowed:
        raise PermissionDenied(f"Permission '{perm_code}' is required.")
    return allowed


def _require_wh_perm(user, warehouse_id, perm_code: str, *, request=None):
    wh = assert_warehouse_access(user, warehouse_id, request=request)
    if not user_has_permission(user, perm_code, organization_id=wh.organization_id, branch_id=wh.branch_id):
        record_audit_event(
            action="access.denied",
            actor=user,
            branch=wh.branch,
            resource_type="purchasing",
            resource_id=str(wh.id),
            metadata={"missing_permission": perm_code},
            request=request,
        )
        raise PermissionDenied(f"Permission '{perm_code}' is required.")
    return wh


def _gen_num(prefix: str) -> str:
    return f"{prefix}-{timezone.now().strftime('%Y%m%d')}-{uuid.uuid4().hex[:5].upper()}"


class SupplierListCreateView(APIView):
    permission_classes = [IsAuthenticated]

    def get(self, request):
        companies = _scoped_companies(request.user, request.query_params.get("company_id"), "purchasing.view", request=request)
        qs = Supplier.objects.filter(company__in=companies).prefetch_related("contacts")
        search = request.query_params.get("search", "").strip()
        if search:
            qs = qs.filter(Q(name__icontains=search) | Q(code__icontains=search) | Q(email__icontains=search))
        return Response(SupplierSerializer(qs, many=True).data)

    def post(self, request):
        company = _require_company_perm(request.user, request.data.get("company"), "purchasing.manage", request=request)
        serializer = SupplierSerializer(data=request.data)
        serializer.is_valid(raise_exception=True)
        supplier = serializer.save(company=company, organization=company.organization)
        record_audit_event(
            action="purchasing.supplier_created",
            actor=request.user,
            company=company,
            resource_type="supplier",
            resource_id=str(supplier.id),
            request=request,
        )
        return Response(SupplierSerializer(supplier).data, status=status.HTTP_201_CREATED)


class SupplierDetailView(APIView):
    permission_classes = [IsAuthenticated]

    def _get(self, request, pk, perm: str):
        obj = get_object_or_404(Supplier.objects.prefetch_related("contacts"), pk=pk)
        _require_company_perm(request.user, obj.company_id, perm, request=request)
        return obj

    def get(self, request, pk):
        return Response(SupplierSerializer(self._get(request, pk, "purchasing.view")).data)

    def patch(self, request, pk):
        obj = self._get(request, pk, "purchasing.manage")
        serializer = SupplierSerializer(obj, data=request.data, partial=True)
        serializer.is_valid(raise_exception=True)
        obj = serializer.save()
        return Response(SupplierSerializer(obj).data)


class SupplierContactCreateView(APIView):
    permission_classes = [IsAuthenticated]

    def post(self, request, supplier_id):
        sup = get_object_or_404(Supplier, pk=supplier_id)
        _require_company_perm(request.user, sup.company_id, "purchasing.manage", request=request)
        serializer = SupplierContactSerializer(data={**request.data, "supplier": str(sup.id)})
        serializer.is_valid(raise_exception=True)
        contact = serializer.save()
        return Response(SupplierContactSerializer(contact).data, status=status.HTTP_201_CREATED)


class PurchaseOrderListCreateView(APIView):
    permission_classes = [IsAuthenticated]

    def get(self, request):
        companies = _scoped_companies(request.user, request.query_params.get("company_id"), "purchasing.view", request=request)
        branch_id = request.query_params.get("branch_id")
        if branch_id:
            assert_branch_access(request.user, branch_id, request=request)
        warehouses = list(get_accessible_warehouses(request.user, branch_id=branch_id))
        qs = (
            PurchaseOrder.objects.filter(company__in=companies, warehouse__in=warehouses)
            .select_related("supplier", "warehouse", "branch")
            .prefetch_related("lines__product", "lines__variant")
        )
        st = request.query_params.get("status")
        if st:
            qs = qs.filter(status=st)
        sup_id = request.query_params.get("supplier_id")
        if sup_id:
            qs = qs.filter(supplier_id=sup_id)
        include_cost = all(user_has_permission(request.user, "finance.view_cost", organization_id=c.organization_id) for c in companies) if companies else False
        paginator = StandardPagination()
        page = paginator.paginate_queryset(qs, request)
        return paginator.get_paginated_response(
            PurchaseOrderSerializer(page, many=True, context={"include_cost": include_cost}).data
        )

    @transaction.atomic
    def post(self, request):
        wh = _require_wh_perm(request.user, request.data.get("warehouse"), "purchasing.manage", request=request)
        sup = get_object_or_404(Supplier, pk=request.data.get("supplier"), company=wh.company)
        lines_data = request.data.get("lines") or []
        if not lines_data:
            raise ValidationError({"lines": "At least one purchase order line is required."})
        po = PurchaseOrder.objects.create(
            organization=wh.organization,
            company=wh.company,
            branch=wh.branch,
            warehouse=wh,
            supplier=sup,
            number=request.data.get("number") or _gen_num("PO"),
            status=PurchaseOrderStatus.ORDERED if request.data.get("confirm_immediately", True) else PurchaseOrderStatus.DRAFT,
            currency=wh.company.currency,
            expected_date=request.data.get("expected_date") or None,
            notes=str(request.data.get("notes", "")),
            ordered_at=timezone.now() if request.data.get("confirm_immediately", True) else None,
            created_by=request.user,
        )
        for item in lines_data:
            variant = get_object_or_404(ProductVariant.objects.select_related("product"), pk=item["variant"], company=wh.company)
            qty = Decimal(str(item["ordered_qty"]))
            price = Decimal(str(item.get("unit_price", variant.effective_purchase_price)))
            PurchaseOrderLine.objects.create(
                purchase_order=po,
                product=variant.product,
                variant=variant,
                uom=variant.product.base_uom,
                ordered_qty=qty,
                unit_price=price,
                line_total=(qty * price),
            )
        recalc_purchase_order_totals(po)
        record_audit_event(
            action="purchasing.po_created",
            actor=request.user,
            branch=wh.branch,
            resource_type="purchase_order",
            resource_id=str(po.id),
            metadata={"number": po.number, "supplier": sup.name},
            request=request,
        )
        include_cost = user_has_permission(request.user, "finance.view_cost", organization_id=wh.organization_id, branch_id=wh.branch_id)
        return Response(
            PurchaseOrderSerializer(po, context={"include_cost": include_cost}).data,
            status=status.HTTP_201_CREATED,
        )


class PurchaseOrderDetailView(APIView):
    permission_classes = [IsAuthenticated]

    def get(self, request, pk):
        po = get_object_or_404(
            PurchaseOrder.objects.select_related("supplier", "warehouse", "branch").prefetch_related("lines__product", "lines__variant"),
            pk=pk,
        )
        _require_wh_perm(request.user, po.warehouse_id, "purchasing.view", request=request)
        include_cost = user_has_permission(request.user, "finance.view_cost", organization_id=po.organization_id, branch_id=po.branch_id)
        return Response(PurchaseOrderSerializer(po, context={"include_cost": include_cost}).data)


class GoodsReceiptListCreateView(APIView):
    permission_classes = [IsAuthenticated]

    def get(self, request):
        companies = _scoped_companies(request.user, request.query_params.get("company_id"), "purchasing.view", request=request)
        branch_id = request.query_params.get("branch_id")
        if branch_id:
            assert_branch_access(request.user, branch_id, request=request)
        warehouses = list(get_accessible_warehouses(request.user, branch_id=branch_id))
        qs = (
            GoodsReceipt.objects.filter(company__in=companies, warehouse__in=warehouses)
            .select_related("supplier", "warehouse", "location", "purchase_order")
            .prefetch_related("lines__product", "lines__variant")
        )
        st = request.query_params.get("status")
        if st:
            qs = qs.filter(status=st)
        po_id = request.query_params.get("purchase_order_id")
        if po_id:
            qs = qs.filter(purchase_order_id=po_id)
        include_cost = all(user_has_permission(request.user, "finance.view_cost", organization_id=c.organization_id) for c in companies) if companies else False
        paginator = StandardPagination()
        page = paginator.paginate_queryset(qs, request)
        return paginator.get_paginated_response(
            GoodsReceiptSerializer(page, many=True, context={"include_cost": include_cost}).data
        )

    @transaction.atomic
    def post(self, request):
        wh = _require_wh_perm(request.user, request.data.get("warehouse"), "purchasing.manage", request=request)
        loc = (
            get_object_or_404(StockLocation, pk=request.data["location"], warehouse=wh)
            if request.data.get("location")
            else get_default_location(wh, LocationType.MAIN)
        )
        sup = get_object_or_404(Supplier, pk=request.data.get("supplier"), company=wh.company)
        po = None
        if request.data.get("purchase_order"):
            po = get_object_or_404(PurchaseOrder, pk=request.data["purchase_order"], company=wh.company)
        lines_data = request.data.get("lines") or []
        if not lines_data:
            raise ValidationError({"lines": "At least one goods receipt line is required."})

        grn = GoodsReceipt.objects.create(
            organization=wh.organization,
            company=wh.company,
            branch=wh.branch,
            warehouse=wh,
            location=loc,
            supplier=sup,
            purchase_order=po,
            number=request.data.get("number") or _gen_num("GRN"),
            status=GoodsReceiptStatus.DRAFT,
            notes=str(request.data.get("notes", "")),
            created_by=request.user,
        )
        for item in lines_data:
            variant = get_object_or_404(ProductVariant.objects.select_related("product"), pk=item["variant"], company=wh.company)
            qty = Decimal(str(item["qty"]))
            cost = Decimal(str(item.get("unit_cost", variant.effective_purchase_price)))
            GoodsReceiptLine.objects.create(
                goods_receipt=grn,
                purchase_order_line_id=item.get("purchase_order_line") or None,
                product=variant.product,
                variant=variant,
                qty=qty,
                unit_cost=cost,
                line_total=(qty * cost),
                batch_number=str(item.get("batch_number", "")),
                expiry_date=item.get("expiry_date") or None,
            )

        if request.data.get("post_immediately"):
            try:
                grn = post_goods_receipt(grn, actor=request.user, request=request, idempotency_key=str(request.data.get("idempotency_key", "")))
            except InventoryError as exc:
                transaction.set_rollback(True)
                code = status.HTTP_409_CONFLICT if isinstance(exc, DocumentStateError) else status.HTTP_400_BAD_REQUEST
                return Response({"detail": str(exc)}, status=code)

        include_cost = user_has_permission(request.user, "finance.view_cost", organization_id=wh.organization_id, branch_id=wh.branch_id)
        return Response(
            GoodsReceiptSerializer(grn, context={"include_cost": include_cost}).data,
            status=status.HTTP_201_CREATED,
        )


class GoodsReceiptPostView(APIView):
    permission_classes = [IsAuthenticated]

    def post(self, request, pk):
        grn = get_object_or_404(GoodsReceipt, pk=pk)
        _require_wh_perm(request.user, grn.warehouse_id, "purchasing.manage", request=request)
        try:
            grn = post_goods_receipt(
                grn,
                actor=request.user,
                request=request,
                idempotency_key=str(request.data.get("idempotency_key", "")),
            )
        except InventoryError as exc:
            code = status.HTTP_409_CONFLICT if isinstance(exc, DocumentStateError) else status.HTTP_400_BAD_REQUEST
            return Response({"detail": str(exc)}, status=code)
        include_cost = user_has_permission(request.user, "finance.view_cost", organization_id=grn.organization_id, branch_id=grn.branch_id)
        return Response(GoodsReceiptSerializer(grn, context={"include_cost": include_cost}).data)


class PriceHistoryListView(APIView):
    """Historical supplier purchase prices derived strictly from posted GoodsReceiptLine rows."""

    permission_classes = [IsAuthenticated]

    def get(self, request):
        companies = _scoped_companies(request.user, request.query_params.get("company_id"), "purchasing.view", request=request)
        if not companies or not all(
            user_has_permission(request.user, "finance.view_cost", organization_id=c.organization_id)
            for c in companies
        ):
            raise PermissionDenied("Purchase price history requires finance.view_cost permission.")

        qs = (
            GoodsReceiptLine.objects.filter(
                goods_receipt__company__in=companies,
                goods_receipt__status=GoodsReceiptStatus.POSTED,
            )
            .select_related("goods_receipt__supplier", "goods_receipt__company", "product", "variant")
            .order_by("-goods_receipt__received_at", "-created_at")
        )
        variant_id = request.query_params.get("variant_id")
        if variant_id:
            qs = qs.filter(variant_id=variant_id)
        supplier_id = request.query_params.get("supplier_id")
        if supplier_id:
            qs = qs.filter(goods_receipt__supplier_id=supplier_id)
        search = request.query_params.get("search", "").strip()
        if search:
            qs = qs.filter(
                Q(product__name__icontains=search)
                | Q(variant__sku__icontains=search)
                | Q(goods_receipt__supplier__name__icontains=search)
                | Q(goods_receipt__number__icontains=search)
            )
        paginator = StandardPagination()
        page = paginator.paginate_queryset(qs, request)
        return paginator.get_paginated_response(PriceHistoryItemSerializer(page, many=True).data)
