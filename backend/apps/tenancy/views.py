from drf_spectacular.utils import OpenApiParameter, extend_schema
from rest_framework.permissions import IsAuthenticated
from rest_framework.response import Response
from rest_framework.views import APIView

from apps.rbac.services import serialize_user_memberships

from .access import (
    assert_branch_access,
    assert_company_access,
    assert_org_access,
    get_accessible_branches,
    get_accessible_companies,
    get_accessible_organizations,
    get_accessible_warehouses,
)
from .serializers import (
    BranchSerializer,
    CompanySerializer,
    OrganizationSerializer,
    WarehouseSerializer,
)


class TenantContextView(APIView):
    """Returns the authenticated user's complete accessible tenant hierarchy."""

    permission_classes = [IsAuthenticated]

    @extend_schema(responses={200: dict})
    def get(self, request):
        orgs = get_accessible_organizations(request.user)
        companies = get_accessible_companies(request.user)
        branches = (
            get_accessible_branches(request.user)
            .select_related("business_profile")
            .prefetch_related("warehouses")
        )
        return Response(
            {
                "organizations": OrganizationSerializer(orgs, many=True).data,
                "companies": CompanySerializer(companies, many=True).data,
                "branches": BranchSerializer(branches, many=True).data,
                "memberships": serialize_user_memberships(request.user),
            }
        )


class OrganizationListView(APIView):
    permission_classes = [IsAuthenticated]

    @extend_schema(responses={200: OrganizationSerializer(many=True)})
    def get(self, request):
        return Response(OrganizationSerializer(get_accessible_organizations(request.user), many=True).data)


class CompanyListView(APIView):
    permission_classes = [IsAuthenticated]

    @extend_schema(
        parameters=[OpenApiParameter("organization_id", str, required=False)],
        responses={200: CompanySerializer(many=True)},
    )
    def get(self, request):
        org_id = request.query_params.get("organization_id")
        if org_id:
            assert_org_access(request.user, org_id, request=request)
        qs = get_accessible_companies(request.user, organization_id=org_id)
        return Response(CompanySerializer(qs, many=True).data)


class BranchListView(APIView):
    permission_classes = [IsAuthenticated]

    @extend_schema(
        parameters=[
            OpenApiParameter("organization_id", str, required=False),
            OpenApiParameter("company_id", str, required=False),
        ],
        responses={200: BranchSerializer(many=True)},
    )
    def get(self, request):
        org_id = request.query_params.get("organization_id")
        company_id = request.query_params.get("company_id")
        if org_id:
            assert_org_access(request.user, org_id, request=request)
        if company_id:
            assert_company_access(request.user, company_id, request=request)
        qs = (
            get_accessible_branches(request.user, organization_id=org_id, company_id=company_id)
            .select_related("business_profile")
            .prefetch_related("warehouses")
        )
        return Response(BranchSerializer(qs, many=True).data)


class BranchDetailView(APIView):
    permission_classes = [IsAuthenticated]

    @extend_schema(responses={200: BranchSerializer})
    def get(self, request, branch_id):
        branch = assert_branch_access(request.user, branch_id, request=request)
        return Response(BranchSerializer(branch).data)


class WarehouseListView(APIView):
    permission_classes = [IsAuthenticated]

    @extend_schema(
        parameters=[OpenApiParameter("branch_id", str, required=False)],
        responses={200: WarehouseSerializer(many=True)},
    )
    def get(self, request):
        branch_id = request.query_params.get("branch_id")
        if branch_id:
            assert_branch_access(request.user, branch_id, request=request)
        qs = get_accessible_warehouses(request.user, branch_id=branch_id)
        return Response(WarehouseSerializer(qs, many=True).data)
