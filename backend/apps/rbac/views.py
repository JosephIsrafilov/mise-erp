from decimal import Decimal, ROUND_HALF_UP

from django.db.models import DecimalField, F, Q, Sum, Value
from django.db.models.functions import Coalesce
from drf_spectacular.utils import OpenApiParameter, extend_schema
from rest_framework.exceptions import PermissionDenied
from rest_framework.permissions import IsAuthenticated
from rest_framework.response import Response
from rest_framework.views import APIView

from apps.audit.services import record_audit_event
from apps.catalog.models import Product
from apps.inventory.models import LocationType, StockBalance, StockMovement
from apps.profiles.models import CategoryConfig
from apps.profiles.serializers import BusinessProfileSerializer
from apps.purchasing.models import GoodsReceipt, GoodsReceiptStatus
from apps.tenancy.access import (
    assert_branch_access,
    assert_org_access,
    get_accessible_branches,
    get_accessible_organizations,
)
from apps.tenancy.serializers import OrganizationSerializer

from .constants import FINANCE_SENSITIVE_PERMS
from .models import Membership, Role
from .serializers import AdminSettingsUpdateSerializer, MembershipSerializer, RoleSerializer
from .services import get_user_permissions, get_user_role_codes, user_has_permission


def _real_branch_inventory_value(branch) -> Decimal:
    total = StockBalance.objects.filter(branch=branch).aggregate(
        val=Coalesce(
            Sum("total_value"),
            Value(Decimal("0.0000")),
            output_field=DecimalField(max_digits=18, decimal_places=4),
        )
    )["val"]
    return total.quantize(Decimal("0.01"), rounding=ROUND_HALF_UP)


def _real_financial_metrics_for_branch(branch) -> dict:
    """Real PostgreSQL inventory valuation; unavailable sales metrics explicitly null (no fabricated values)."""
    inv_value = _real_branch_inventory_value(branch)
    return {
        "currency": branch.company.currency,
        "is_synthetic_demo_data": False,
        "sales_data_available": False,
        "inventory_value": str(inv_value),
        "net_sales": None,
        "cost_basis": None,
        "gross_profit": None,
        "gross_margin_percent": None,
    }


def _has_full_finance_access(perms: set[str]) -> bool:
    return all(code in perms for code in FINANCE_SENSITIVE_PERMS)


class RoleListView(APIView):
    permission_classes = [IsAuthenticated]

    @extend_schema(responses={200: RoleSerializer(many=True)})
    def get(self, request):
        roles = Role.objects.prefetch_related("permissions").all()
        return Response(RoleSerializer(roles, many=True).data)


class MembershipListView(APIView):
    permission_classes = [IsAuthenticated]

    @extend_schema(
        parameters=[OpenApiParameter("organization_id", str, required=False)],
        responses={200: MembershipSerializer(many=True)},
    )
    def get(self, request):
        org_id = request.query_params.get("organization_id")
        if org_id:
            org = assert_org_access(request.user, org_id, request=request)
            target_org_ids = [org.id]
        else:
            target_org_ids = list(get_accessible_organizations(request.user).values_list("id", flat=True))

        can_manage = any(
            user_has_permission(request.user, "users.manage", organization_id=oid)
            for oid in target_org_ids
        )
        qs = Membership.objects.filter(organization_id__in=target_org_ids, is_active=True).select_related(
            "user", "organization", "role"
        )
        if not can_manage:
            # Non-managers can inspect only their own memberships.
            qs = qs.filter(user=request.user)
        return Response(MembershipSerializer(qs, many=True).data)


class DashboardSummaryView(APIView):
    """Branch-scoped dashboard summary; strips all cost/margin/profit fields server-side for restricted roles."""

    permission_classes = [IsAuthenticated]

    @extend_schema(
        parameters=[OpenApiParameter("branch_id", str, required=False)],
        responses={200: dict},
    )
    def get(self, request):
        branch_id = request.query_params.get("branch_id")
        if branch_id:
            branch = assert_branch_access(request.user, branch_id, request=request)
        else:
            branch = get_accessible_branches(request.user).select_related("organization", "company").first()
            if not branch:
                raise PermissionDenied("No accessible branch assigned to this user.")

        perms = get_user_permissions(
            request.user, organization_id=branch.organization_id, branch_id=branch.id
        )
        role_codes = get_user_role_codes(
            request.user, organization_id=branch.organization_id, branch_id=branch.id
        )
        profile = getattr(branch, "business_profile", None)
        categories_count = CategoryConfig.objects.filter(
            company_id=branch.company_id,
            is_active=True,
        ).filter(branch_id__in=[branch.id]).count() + CategoryConfig.objects.filter(
            company_id=branch.company_id,
            branch__isnull=True,
            is_active=True,
        ).count()

        financial_access = _has_full_finance_access(perms)
        can_view_cost = "finance.view_cost" in perms

        catalog_products_count = Product.objects.filter(
            company_id=branch.company_id, is_archived=False, is_active=True
        ).count()

        low_stock_qs = (
            StockBalance.objects.filter(
                branch=branch,
                location__location_type=LocationType.MAIN,
            )
            .filter(
                Q(variant__min_stock_qty__gt=0, on_hand_qty__lt=F("variant__min_stock_qty"))
                | Q(
                    variant__min_stock_qty__isnull=True,
                    product__min_stock_qty__gt=0,
                    on_hand_qty__lt=F("product__min_stock_qty"),
                )
            )
            .select_related("product", "variant", "warehouse", "product__base_uom")
        )
        low_stock_count = low_stock_qs.count()
        low_stock_products_count = low_stock_qs.values("product_id").distinct().count()
        low_stock_items = [
            {
                "row_key": f"{b.warehouse_id}:{b.location_id}:{b.variant_id}",
                "balance_id": str(b.id),
                "warehouse_id": str(b.warehouse_id),
                "location_id": str(b.location_id),
                "variant_id": str(b.variant_id),
                "product_name": b.product.name,
                "sku": b.variant.sku,
                "warehouse_name": b.warehouse.name,
                "on_hand_qty": str(b.on_hand_qty),
                "min_stock_qty": str(b.variant.effective_min_stock_qty),
                "uom_symbol": b.product.base_uom.symbol,
            }
            for b in low_stock_qs[:8]
        ]

        recent_receipts = []
        if "purchasing.view" in perms:
            for r in (
                GoodsReceipt.objects.filter(branch=branch, status=GoodsReceiptStatus.POSTED)
                .select_related("supplier", "warehouse")
                .order_by("-posted_at", "-received_at")[:6]
            ):
                row = {
                    "id": str(r.id),
                    "number": r.number,
                    "supplier_name": r.supplier.name,
                    "warehouse_name": r.warehouse.name,
                    "received_at": r.received_at.isoformat(),
                }
                if can_view_cost:
                    row["total_amount"] = str(r.total_amount.quantize(Decimal("0.01"), rounding=ROUND_HALF_UP))
                recent_receipts.append(row)

        recent_movements = []
        if "inventory.view" in perms:
            for m in (
                StockMovement.objects.filter(branch=branch)
                .select_related("product", "variant", "warehouse")
                .order_by("-posted_at", "-created_at")[:8]
            ):
                row = {
                    "id": str(m.id),
                    "movement_type": m.movement_type,
                    "direction": m.direction,
                    "product_name": m.product.name,
                    "sku": m.variant.sku,
                    "warehouse_name": m.warehouse.name,
                    "qty": str(m.qty),
                    "reference_code": m.reference_code,
                    "posted_at": m.posted_at.isoformat(),
                }
                if can_view_cost:
                    row["total_cost"] = str(m.total_cost.quantize(Decimal("0.01"), rounding=ROUND_HALF_UP))
                recent_movements.append(row)

        payload = {
            "organization": {
                "id": str(branch.organization_id),
                "name": branch.organization.name,
                "default_currency": branch.organization.default_currency,
            },
            "company": {
                "id": str(branch.company_id),
                "name": branch.company.name,
                "code": branch.company.code,
                "currency": branch.company.currency,
            },
            "branch": {
                "id": str(branch.id),
                "name": branch.name,
                "code": branch.code,
                "address": branch.address,
            },
            "business_profile": BusinessProfileSerializer(profile).data if profile else None,
            "warehouses_count": branch.warehouses.filter(is_active=True).count(),
            "categories_count": categories_count,
            "catalog_products_count": catalog_products_count,
            "low_stock_count": low_stock_count,
            "low_stock_products_count": low_stock_products_count,
            "low_stock_items": low_stock_items,
            "recent_receipts": recent_receipts,
            "recent_movements": recent_movements,
            "active_roles": role_codes,
            "permissions": sorted(perms),
            "financial_access_granted": financial_access,
            "odoo_dependency": False,
        }
        if can_view_cost:
            payload["inventory_value"] = str(_real_branch_inventory_value(branch))
        # Server-side omission: restricted roles never receive cost/margin/profit keys at all.
        if financial_access:
            payload["financial_metrics"] = _real_financial_metrics_for_branch(branch)
        return Response(payload)


class FinanceMetricsView(APIView):
    """Strict server-side finance endpoint (cost, margin, profit). Returns 403 for cashiers."""

    permission_classes = [IsAuthenticated]

    @extend_schema(
        parameters=[OpenApiParameter("branch_id", str, required=True)],
        responses={200: dict, 403: dict},
    )
    def get(self, request):
        branch_id = request.query_params.get("branch_id")
        if branch_id:
            branch = assert_branch_access(request.user, branch_id, request=request)
        else:
            branch = get_accessible_branches(request.user).select_related("organization", "company").first()
            if not branch:
                raise PermissionDenied("No accessible branch.")

        perms = get_user_permissions(
            request.user, organization_id=branch.organization_id, branch_id=branch.id
        )
        if not _has_full_finance_access(perms):
            record_audit_event(
                action="access.denied",
                actor=request.user,
                branch=branch,
                resource_type="finance_metrics",
                resource_id=str(branch.id),
                metadata={"reason": "missing_finance_permissions"},
                request=request,
            )
            raise PermissionDenied("You do not have permission to view cost, margin, or profit metrics.")

        return Response(
            {
                "branch_id": str(branch.id),
                "branch_name": branch.name,
                **_real_financial_metrics_for_branch(branch),
            }
        )


class AdminSettingsView(APIView):
    """Organization administrative settings endpoint (requires `admin.settings`)."""

    permission_classes = [IsAuthenticated]

    def _resolve_org(self, request):
        org_id = request.query_params.get("organization_id") or request.data.get("organization_id")
        if org_id:
            org = assert_org_access(request.user, org_id, request=request)
        else:
            org = get_accessible_organizations(request.user).first()
            if not org:
                raise PermissionDenied("No accessible organization.")
        if not user_has_permission(request.user, "admin.settings", organization_id=org.id):
            record_audit_event(
                action="access.denied",
                actor=request.user,
                organization=org,
                resource_type="admin_settings",
                resource_id=str(org.id),
                metadata={"reason": "missing_admin_settings_permission"},
                request=request,
            )
            raise PermissionDenied("Administrative settings require admin.settings permission.")
        return org

    @extend_schema(
        parameters=[OpenApiParameter("organization_id", str, required=False)],
        responses={200: OrganizationSerializer, 403: dict},
    )
    def get(self, request):
        org = self._resolve_org(request)
        return Response(OrganizationSerializer(org).data)

    @extend_schema(request=AdminSettingsUpdateSerializer, responses={200: OrganizationSerializer, 403: dict})
    def patch(self, request):
        org = self._resolve_org(request)
        serializer = AdminSettingsUpdateSerializer(data=request.data)
        serializer.is_valid(raise_exception=True)
        for field, value in serializer.validated_data.items():
            setattr(org, field, value)
        org.save()
        record_audit_event(
            action="admin.settings_updated",
            actor=request.user,
            organization=org,
            resource_type="organization",
            resource_id=str(org.id),
            metadata={"fields": sorted(serializer.validated_data.keys())},
            request=request,
        )
        return Response(OrganizationSerializer(org).data)
