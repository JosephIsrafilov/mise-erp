"""RBAC permission evaluation helpers."""

from __future__ import annotations

import uuid

from .models import Membership


def _to_uuid(val) -> uuid.UUID | None:
    if val is None:
        return None
    if isinstance(val, uuid.UUID):
        return val
    return uuid.UUID(str(val))


def _matching_memberships(user, *, organization_id=None, branch_id=None):
    if not user or not getattr(user, "is_authenticated", False):
        return []
    org_uuid = _to_uuid(organization_id)
    branch_uuid = _to_uuid(branch_id)

    qs = (
        Membership.objects.filter(
            user=user,
            is_active=True,
            organization__is_active=True,
        )
        .select_related("organization", "role")
        .prefetch_related("role__permissions", "companies", "branches")
    )
    if org_uuid:
        qs = qs.filter(organization_id=org_uuid)

    matched = []
    branch_company_id = None
    if branch_uuid:
        from apps.tenancy.models import Branch

        branch_obj = Branch.objects.filter(id=branch_uuid, is_active=True).only("id", "organization_id", "company_id").first()
        if not branch_obj:
            return []
        branch_company_id = branch_obj.company_id
        for m in qs:
            if m.organization_id != branch_obj.organization_id:
                continue
            if m.all_branches:
                if m.all_companies or m.companies.filter(id=branch_company_id).exists():
                    matched.append(m)
            elif m.branches.filter(id=branch_obj.id).exists():
                matched.append(m)
        return matched

    return list(qs)


def get_user_permissions(user, *, organization_id=None, branch_id=None) -> set[str]:
    perms: set[str] = set()
    for membership in _matching_memberships(
        user, organization_id=organization_id, branch_id=branch_id
    ):
        perms.update(membership.role.permissions.values_list("code", flat=True))
    return perms


def get_user_role_codes(user, *, organization_id=None, branch_id=None) -> list[str]:
    return sorted(
        {
            m.role.code
            for m in _matching_memberships(
                user, organization_id=organization_id, branch_id=branch_id
            )
        }
    )


def user_has_permission(user, perm_code: str, *, organization_id=None, branch_id=None) -> bool:
    return perm_code in get_user_permissions(
        user, organization_id=organization_id, branch_id=branch_id
    )


def serialize_user_memberships(user) -> list[dict]:
    qs = (
        Membership.objects.filter(
            user=user,
            is_active=True,
            organization__is_active=True,
        )
        .select_related("organization", "role")
        .prefetch_related("role__permissions", "companies", "branches")
    )
    items = []
    for m in qs:
        items.append(
            {
                "id": str(m.id),
                "organization_id": str(m.organization_id),
                "organization_name": m.organization.name,
                "role_code": m.role.code,
                "role_name": m.role.name,
                "all_companies": m.all_companies,
                "company_ids": [str(c.id) for c in m.companies.all()],
                "all_branches": m.all_branches,
                "branch_ids": [str(b.id) for b in m.branches.all()],
                "permissions": sorted(m.role.permissions.values_list("code", flat=True)),
            }
        )
    return items
