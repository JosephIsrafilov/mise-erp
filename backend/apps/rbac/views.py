from decimal import Decimal

from drf_spectacular.utils import OpenApiParameter, extend_schema
from rest_framework.exceptions import PermissionDenied
from rest_framework.permissions import IsAuthenticated
from rest_framework.response import Response
from rest_framework.views import APIView

from apps.audit.services import record_audit_event
from apps.profiles.models import CategoryConfig
from apps.profiles.serializers import BusinessProfileSerializer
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

# Deterministic synthetic demo financial indicators (baseline control shift reference).
DEMO_BRANCH_FINANCIALS = {
    "RET-MAIN": {"net_sales_azn": "1240.00", "cost_basis_azn": "710.00", "gross_profit_azn": "530.00", "gross_margin_percent": "42.7"},
    "RET-TIRE": {"net_sales_azn": "3600.00", "cost_basis_azn": "2700.00", "gross_profit_azn": "900.00", "gross_margin_percent": "25.0"},
    "HOSP-CAFE": {"net_sales_azn": "2400.00", "cost_basis_azn": "960.00", "gross_profit_azn": "1440.00", "gross_margin_percent": "60.0"},
    "SRV-MAIN": {"net_sales_azn": "500.00", "cost_basis_azn": "150.00", "gross_profit_azn": "350.00", "gross_margin_percent": "70.0"},
    "CASP-01": {"net_sales_azn": "1850.00", "cost_basis_azn": "1320.00", "gross_profit_azn": "530.00", "gross_margin_percent": "28.6"},
}


def _demo_financials_for_branch(branch_code: str, currency: str) -> dict:
    base = DEMO_BRANCH_FINANCIALS.get(
        branch_code,
        {"net_sales_azn": "0.00", "cost_basis_azn": "0.00", "gross_profit_azn": "0.00", "gross_margin_percent": "0.0"},
    )
    return {
        "currency": currency,
        "is_synthetic_demo_data": True,
        "net_sales": str(Decimal(base["net_sales_azn"])),
        "cost_basis": str(Decimal(base["cost_basis_azn"])),
        "gross_profit": str(Decimal(base["gross_profit_azn"])),
        "gross_margin_percent": str(Decimal(base["gross_margin_percent"])),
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
            "active_roles": role_codes,
            "permissions": sorted(perms),
            "financial_access_granted": financial_access,
            "odoo_dependency": False,
        }
        # Server-side omission: restricted roles never receive cost/margin/profit keys at all.
        if financial_access:
            payload["financial_metrics"] = _demo_financials_for_branch(
                branch.code, branch.company.currency
            )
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
                **_demo_financials_for_branch(branch.code, branch.company.currency),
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
