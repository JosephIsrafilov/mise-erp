from django.db.models import Q
from drf_spectacular.utils import OpenApiParameter, extend_schema
from rest_framework import status
from rest_framework.exceptions import NotFound, PermissionDenied
from rest_framework.permissions import IsAuthenticated
from rest_framework.response import Response
from rest_framework.views import APIView

from apps.audit.services import record_audit_event
from apps.rbac.services import user_has_permission
from apps.tenancy.access import assert_branch_access, assert_company_access, get_accessible_branches

from .models import BusinessProfile, CategoryConfig
from .serializers import (
    BusinessProfileSerializer,
    BusinessProfileUpdateSerializer,
    CategoryConfigCreateSerializer,
    CategoryConfigSerializer,
)
from .templates_registry import BUSINESS_MODES, INDUSTRY_TEMPLATES


class TemplateRegistryView(APIView):
    """Returns Mise's 4 business modes and 11 extensible industry templates."""

    permission_classes = [IsAuthenticated]

    @extend_schema(responses={200: dict})
    def get(self, request):
        return Response(
            {
                "modes": BUSINESS_MODES,
                "templates": list(INDUSTRY_TEMPLATES.values()),
            }
        )


class BranchProfileView(APIView):
    """Read or update a branch's BusinessProfile (PATCH requires `profile.manage`)."""

    permission_classes = [IsAuthenticated]

    @extend_schema(responses={200: BusinessProfileSerializer, 403: dict})
    def get(self, request, branch_id):
        branch = assert_branch_access(request.user, branch_id, request=request)
        if not user_has_permission(
            request.user,
            "profile.view",
            organization_id=branch.organization_id,
            branch_id=branch.id,
        ):
            raise PermissionDenied("Missing profile.view permission.")
        profile, _ = BusinessProfile.objects.get_or_create(
            branch=branch,
            defaults={
                "organization": branch.organization,
                "company": branch.company,
                "mode": "retail",
                "enabled_modes": ["retail"],
                "template_code": "general_store",
                "feature_flags": INDUSTRY_TEMPLATES["general_store"]["feature_flags"],
                "catalog_attribute_schema": INDUSTRY_TEMPLATES["general_store"]["attributes"],
            },
        )
        return Response(BusinessProfileSerializer(profile).data)

    @extend_schema(request=BusinessProfileUpdateSerializer, responses={200: BusinessProfileSerializer, 403: dict})
    def patch(self, request, branch_id):
        branch = assert_branch_access(request.user, branch_id, request=request)
        if not user_has_permission(
            request.user,
            "profile.manage",
            organization_id=branch.organization_id,
            branch_id=branch.id,
        ):
            record_audit_event(
                action="access.denied",
                actor=request.user,
                branch=branch,
                resource_type="business_profile",
                resource_id=str(branch.id),
                metadata={"reason": "missing_profile_manage_permission"},
                request=request,
            )
            raise PermissionDenied("You do not have permission to modify business profile settings.")

        serializer = BusinessProfileUpdateSerializer(data=request.data)
        serializer.is_valid(raise_exception=True)
        data = serializer.validated_data

        profile, _ = BusinessProfile.objects.get_or_create(
            branch=branch,
            defaults={
                "organization": branch.organization,
                "company": branch.company,
            },
        )
        prev_mode = profile.mode
        prev_template = profile.template_code

        if data.get("template_code"):
            profile.template_code = data["template_code"]
            if data.get("apply_template_defaults"):
                tmpl = INDUSTRY_TEMPLATES[data["template_code"]]
                profile.mode = data.get("mode", tmpl["recommended_mode"])
                profile.enabled_modes = data.get("enabled_modes", list(tmpl["enabled_modes"]))
                profile.feature_flags = {**dict(tmpl["feature_flags"]), **data.get("feature_flags", {})}
                profile.catalog_attribute_schema = data.get(
                    "catalog_attribute_schema", list(tmpl["attributes"])
                )
        if "mode" in data and not data.get("apply_template_defaults"):
            profile.mode = data["mode"]
        if "enabled_modes" in data and not data.get("apply_template_defaults"):
            profile.enabled_modes = data["enabled_modes"]
        elif "mode" in data and not data.get("apply_template_defaults"):
            if profile.mode == "hybrid" and len(profile.enabled_modes) < 2:
                profile.enabled_modes = ["retail", "services"]
            elif profile.mode != "hybrid":
                profile.enabled_modes = [profile.mode]
        if "feature_flags" in data and not data.get("apply_template_defaults"):
            profile.feature_flags = {**(profile.feature_flags or {}), **data["feature_flags"]}
        if "catalog_attribute_schema" in data and not data.get("apply_template_defaults"):
            profile.catalog_attribute_schema = data["catalog_attribute_schema"]
        if "receipt_settings" in data:
            profile.receipt_settings = {**(profile.receipt_settings or {}), **data["receipt_settings"]}

        profile.updated_by = request.user
        profile.save()

        record_audit_event(
            action="profile.updated",
            actor=request.user,
            branch=branch,
            resource_type="business_profile",
            resource_id=str(profile.id),
            metadata={
                "previous_mode": prev_mode,
                "new_mode": profile.mode,
                "previous_template": prev_template,
                "new_template": profile.template_code,
            },
            request=request,
        )
        return Response(BusinessProfileSerializer(profile).data)


class CategoryConfigListCreateView(APIView):
    """List or create configurable categories without modifying sales core code."""

    permission_classes = [IsAuthenticated]

    @extend_schema(
        parameters=[
            OpenApiParameter("branch_id", str, required=False),
            OpenApiParameter("company_id", str, required=False),
        ],
        responses={200: CategoryConfigSerializer(many=True)},
    )
    def get(self, request):
        branch_id = request.query_params.get("branch_id")
        company_id = request.query_params.get("company_id")
        if branch_id:
            branch = assert_branch_access(request.user, branch_id, request=request)
            qs = CategoryConfig.objects.filter(
                company_id=branch.company_id
            ).filter(Q(branch_id=branch.id) | Q(branch__isnull=True))
        elif company_id:
            company = assert_company_access(request.user, company_id, request=request)
            qs = CategoryConfig.objects.filter(company_id=company.id)
        else:
            branches = get_accessible_branches(request.user)
            company_ids = list(branches.values_list("company_id", flat=True).distinct())
            branch_ids = list(branches.values_list("id", flat=True))
            qs = CategoryConfig.objects.filter(company_id__in=company_ids).filter(
                Q(branch_id__in=branch_ids) | Q(branch__isnull=True)
            )
        return Response(CategoryConfigSerializer(qs.order_by("sort_order", "code"), many=True).data)

    @extend_schema(request=CategoryConfigCreateSerializer, responses={201: CategoryConfigSerializer, 403: dict})
    def post(self, request):
        serializer = CategoryConfigCreateSerializer(data=request.data)
        serializer.is_valid(raise_exception=True)
        branch = serializer.validated_data.get("branch")
        if branch is None:
            raise PermissionDenied("A branch must be specified when creating a category.")

        branch = assert_branch_access(request.user, branch.id, request=request)
        if not user_has_permission(
            request.user,
            "category.manage",
            organization_id=branch.organization_id,
            branch_id=branch.id,
        ):
            record_audit_event(
                action="access.denied",
                actor=request.user,
                branch=branch,
                resource_type="category_config",
                metadata={"reason": "missing_category_manage_permission"},
                request=request,
            )
            raise PermissionDenied("You do not have permission to manage categories.")

        category = CategoryConfig.objects.create(
            organization=branch.organization,
            company=branch.company,
            branch=branch,
            **{k: v for k, v in serializer.validated_data.items() if k != "branch"},
        )
        record_audit_event(
            action="category.created",
            actor=request.user,
            branch=branch,
            resource_type="category_config",
            resource_id=str(category.id),
            metadata={"code": category.code, "applies_to_mode": category.applies_to_mode},
            request=request,
        )
        return Response(CategoryConfigSerializer(category).data, status=status.HTTP_201_CREATED)


class CategoryConfigDetailView(APIView):
    """Update or delete a configured category (requires `category.manage`)."""

    permission_classes = [IsAuthenticated]

    def _get_category(self, request, category_id):
        category = CategoryConfig.objects.select_related("branch", "company", "organization").filter(
            id=category_id
        ).first()
        if not category:
            raise NotFound("Category not found.")
        if category.branch_id:
            assert_branch_access(request.user, category.branch_id, request=request)
            allowed = user_has_permission(
                request.user,
                "category.manage",
                organization_id=category.organization_id,
                branch_id=category.branch_id,
            )
        else:
            assert_company_access(request.user, category.company_id, request=request)
            allowed = user_has_permission(
                request.user, "category.manage", organization_id=category.organization_id
            )
        if not allowed:
            raise PermissionDenied("You do not have permission to modify this category.")
        return category

    @extend_schema(request=CategoryConfigCreateSerializer, responses={200: CategoryConfigSerializer, 403: dict})
    def patch(self, request, category_id):
        category = self._get_category(request, category_id)
        serializer = CategoryConfigCreateSerializer(category, data=request.data, partial=True)
        serializer.is_valid(raise_exception=True)
        for field, value in serializer.validated_data.items():
            if field != "branch":
                setattr(category, field, value)
        category.save()
        record_audit_event(
            action="category.updated",
            actor=request.user,
            branch=category.branch,
            company=category.company,
            resource_type="category_config",
            resource_id=str(category.id),
            metadata={"code": category.code},
            request=request,
        )
        return Response(CategoryConfigSerializer(category).data)

    @extend_schema(responses={204: None, 403: dict})
    def delete(self, request, category_id):
        category = self._get_category(request, category_id)
        cat_code = category.code
        branch = category.branch
        company = category.company
        category.delete()
        record_audit_event(
            action="category.deleted",
            actor=request.user,
            branch=branch,
            company=company,
            resource_type="category_config",
            resource_id=str(category_id),
            metadata={"code": cat_code},
            request=request,
        )
        return Response(status=status.HTTP_204_NO_CONTENT)
