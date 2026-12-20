from rest_framework.permissions import BasePermission

from .services import user_has_permission


class HasMisePermission(BasePermission):
    """DRF permission checking `view.required_permission` against active memberships."""

    def has_permission(self, request, view) -> bool:
        code = getattr(view, "required_permission", None)
        if not code:
            return bool(request.user and request.user.is_authenticated)
        org_id = request.query_params.get("organization_id") or request.data.get("organization_id")
        branch_id = view.kwargs.get("branch_id") or request.query_params.get("branch_id")
        return user_has_permission(request.user, code, organization_id=org_id, branch_id=branch_id)
