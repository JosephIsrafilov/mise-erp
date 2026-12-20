"""Central server-side multi-tenant isolation helpers.

All API views querying Organization, Company, Branch, Warehouse, BusinessProfile,
CategoryConfig, or AuditLog MUST route access checks through these functions.
"""

from __future__ import annotations

import uuid

from django.db.models import Q
from rest_framework.exceptions import PermissionDenied, ValidationError

from apps.audit.services import record_audit_event

from .models import Branch, Company, Organization, Warehouse


def _parse_uuid(raw_id, field_name: str) -> uuid.UUID:
    if isinstance(raw_id, uuid.UUID):
        return raw_id
    try:
        return uuid.UUID(str(raw_id))
    except (ValueError, TypeError, AttributeError):
        raise ValidationError({field_name: "Invalid UUID format."})


def _active_memberships(user):
    if not user or not getattr(user, "is_authenticated", False):
        return None
    from apps.rbac.models import Membership

    return Membership.objects.filter(
        user=user,
        is_active=True,
        organization__is_active=True,
    ).select_related("organization", "role").prefetch_related("companies", "branches")


def get_accessible_organizations(user):
    memberships = _active_memberships(user)
    if memberships is None:
        return Organization.objects.none()
    org_ids = memberships.values_list("organization_id", flat=True).distinct()
    return Organization.objects.filter(id__in=org_ids, is_active=True).order_by("name")


def get_accessible_companies(user, organization_id=None):
    memberships = _active_memberships(user)
    if memberships is None:
        return Company.objects.none()

    org_uuid = _parse_uuid(organization_id, "organization_id") if organization_id else None
    all_company_org_ids: set[uuid.UUID] = set()
    explicit_company_ids: set[uuid.UUID] = set()

    for m in memberships:
        if org_uuid and m.organization_id != org_uuid:
            continue
        if m.all_companies:
            all_company_org_ids.add(m.organization_id)
        else:
            explicit_company_ids.update(m.companies.values_list("id", flat=True))
            # If membership grants explicit branches without explicit companies, include parent companies.
            if not m.all_branches:
                explicit_company_ids.update(m.branches.values_list("company_id", flat=True))

    if not all_company_org_ids and not explicit_company_ids:
        return Company.objects.none()

    query = Q()
    if all_company_org_ids:
        query |= Q(organization_id__in=all_company_org_ids)
    if explicit_company_ids:
        query |= Q(id__in=explicit_company_ids)

    qs = Company.objects.filter(query, is_active=True, organization__is_active=True)
    if org_uuid:
        qs = qs.filter(organization_id=org_uuid)
    return qs.select_related("organization").distinct().order_by("organization__name", "name")


def get_accessible_branches(user, organization_id=None, company_id=None):
    memberships = _active_memberships(user)
    if memberships is None:
        return Branch.objects.none()

    org_uuid = _parse_uuid(organization_id, "organization_id") if organization_id else None
    company_uuid = _parse_uuid(company_id, "company_id") if company_id else None

    all_branch_org_ids: set[uuid.UUID] = set()
    all_branch_company_ids: set[uuid.UUID] = set()
    explicit_branch_ids: set[uuid.UUID] = set()

    for m in memberships:
        if org_uuid and m.organization_id != org_uuid:
            continue
        if m.all_branches:
            if m.all_companies:
                all_branch_org_ids.add(m.organization_id)
            else:
                all_branch_company_ids.update(m.companies.values_list("id", flat=True))
        else:
            explicit_branch_ids.update(m.branches.values_list("id", flat=True))

    if not (all_branch_org_ids or all_branch_company_ids or explicit_branch_ids):
        return Branch.objects.none()

    query = Q()
    if all_branch_org_ids:
        query |= Q(organization_id__in=all_branch_org_ids)
    if all_branch_company_ids:
        query |= Q(company_id__in=all_branch_company_ids)
    if explicit_branch_ids:
        query |= Q(id__in=explicit_branch_ids)

    qs = Branch.objects.filter(
        query,
        is_active=True,
        company__is_active=True,
        organization__is_active=True,
    )
    if org_uuid:
        qs = qs.filter(organization_id=org_uuid)
    if company_uuid:
        qs = qs.filter(company_id=company_uuid)
    return qs.select_related("organization", "company").distinct().order_by("company__name", "name")


def get_accessible_warehouses(user, branch_id=None):
    branches = get_accessible_branches(user)
    qs = Warehouse.objects.filter(branch__in=branches, is_active=True)
    if branch_id:
        branch_uuid = _parse_uuid(branch_id, "branch_id")
        qs = qs.filter(branch_id=branch_uuid)
    return qs.select_related("organization", "company", "branch").order_by("branch__name", "name")


def assert_org_access(user, organization_id, *, request=None) -> Organization:
    org_uuid = _parse_uuid(organization_id, "organization_id")
    org = get_accessible_organizations(user).filter(id=org_uuid).first()
    if org is None:
        record_audit_event(
            action="access.denied",
            actor=user,
            resource_type="organization",
            resource_id=str(org_uuid),
            metadata={"reason": "organization_out_of_scope"},
            request=request,
        )
        raise PermissionDenied("You do not have access to this organization.")
    return org


def assert_company_access(user, company_id, *, request=None) -> Company:
    company_uuid = _parse_uuid(company_id, "company_id")
    company = get_accessible_companies(user).filter(id=company_uuid).first()
    if company is None:
        record_audit_event(
            action="access.denied",
            actor=user,
            resource_type="company",
            resource_id=str(company_uuid),
            metadata={"reason": "company_out_of_scope"},
            request=request,
        )
        raise PermissionDenied("You do not have access to this company.")
    return company


def assert_branch_access(user, branch_id, *, request=None) -> Branch:
    branch_uuid = _parse_uuid(branch_id, "branch_id")
    branch = get_accessible_branches(user).filter(id=branch_uuid).first()
    if branch is None:
        record_audit_event(
            action="access.denied",
            actor=user,
            resource_type="branch",
            resource_id=str(branch_uuid),
            metadata={"reason": "branch_out_of_scope"},
            request=request,
        )
        raise PermissionDenied("You do not have access to this branch.")
    return branch


def assert_warehouse_access(user, warehouse_id, *, request=None) -> Warehouse:
    wh_uuid = _parse_uuid(warehouse_id, "warehouse_id")
    warehouse = get_accessible_warehouses(user).filter(id=wh_uuid).first()
    if warehouse is None:
        record_audit_event(
            action="access.denied",
            actor=user,
            resource_type="warehouse",
            resource_id=str(wh_uuid),
            metadata={"reason": "warehouse_out_of_scope"},
            request=request,
        )
        raise PermissionDenied("You do not have access to this warehouse.")
    return warehouse
