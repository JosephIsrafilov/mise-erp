from django.db.models import Q
from drf_spectacular.utils import OpenApiParameter, extend_schema
from rest_framework.exceptions import PermissionDenied
from rest_framework.permissions import IsAuthenticated
from rest_framework.response import Response
from rest_framework.views import APIView

from apps.rbac.services import user_has_permission
from apps.tenancy.access import (
    assert_branch_access,
    assert_org_access,
    get_accessible_branches,
    get_accessible_organizations,
)

from .models import AuditLog
from .serializers import AuditLogSerializer


class AuditLogListView(APIView):
    """Tenant-scoped audit trail list (requires `audit.view`)."""

    permission_classes = [IsAuthenticated]

    @extend_schema(
        parameters=[
            OpenApiParameter("organization_id", str, required=False),
            OpenApiParameter("branch_id", str, required=False),
            OpenApiParameter("action", str, required=False),
            OpenApiParameter("limit", int, required=False),
        ],
        responses={200: AuditLogSerializer(many=True)},
    )
    def get(self, request):
        org_id = request.query_params.get("organization_id")
        branch_id = request.query_params.get("branch_id")
        action = request.query_params.get("action")
        try:
            limit = min(max(int(request.query_params.get("limit", "50")), 1), 200)
        except ValueError:
            limit = 50

        if branch_id:
            branch = assert_branch_access(request.user, branch_id, request=request)
            if not user_has_permission(
                request.user,
                "audit.view",
                organization_id=branch.organization_id,
                branch_id=branch.id,
            ):
                raise PermissionDenied("Missing audit.view permission for this branch.")
            qs = AuditLog.objects.filter(
                organization_id=branch.organization_id
            ).filter(Q(branch_id=branch.id) | Q(branch__isnull=True))
        elif org_id:
            org = assert_org_access(request.user, org_id, request=request)
            if not user_has_permission(request.user, "audit.view", organization_id=org.id):
                raise PermissionDenied("Missing audit.view permission for this organization.")
            qs = AuditLog.objects.filter(organization_id=org.id)
        else:
            orgs = get_accessible_organizations(request.user)
            permitted_org_ids = [
                o.id for o in orgs if user_has_permission(request.user, "audit.view", organization_id=o.id)
            ]
            if not permitted_org_ids:
                raise PermissionDenied("Missing audit.view permission.")
            accessible_branch_ids = list(get_accessible_branches(request.user).values_list("id", flat=True))
            qs = AuditLog.objects.filter(organization_id__in=permitted_org_ids).filter(
                Q(branch_id__in=accessible_branch_ids) | Q(branch__isnull=True)
            )

        if action:
            qs = qs.filter(action=action)

        serializer = AuditLogSerializer(qs.select_related("organization", "company", "branch")[:limit], many=True)
        return Response(serializer.data)
