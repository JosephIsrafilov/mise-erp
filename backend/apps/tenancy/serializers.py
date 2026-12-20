from rest_framework import serializers

from apps.profiles.serializers import BusinessProfileSummarySerializer

from .models import Branch, Company, Organization, Warehouse


class OrganizationSerializer(serializers.ModelSerializer):
    class Meta:
        model = Organization
        fields = ("id", "name", "slug", "default_currency", "default_language", "is_active", "created_at")


class CompanySerializer(serializers.ModelSerializer):
    organization_name = serializers.CharField(source="organization.name", read_only=True)

    class Meta:
        model = Company
        fields = (
            "id",
            "organization",
            "organization_name",
            "name",
            "code",
            "legal_name",
            "tax_id",
            "currency",
            "timezone",
            "is_active",
        )


class WarehouseSerializer(serializers.ModelSerializer):
    branch_name = serializers.CharField(source="branch.name", read_only=True)

    class Meta:
        model = Warehouse
        fields = ("id", "organization", "company", "branch", "branch_name", "name", "code", "is_default", "is_active")


class BranchSerializer(serializers.ModelSerializer):
    organization_name = serializers.CharField(source="organization.name", read_only=True)
    company_name = serializers.CharField(source="company.name", read_only=True)
    business_profile = BusinessProfileSummarySerializer(read_only=True)
    warehouses = WarehouseSerializer(many=True, read_only=True)

    class Meta:
        model = Branch
        fields = (
            "id",
            "organization",
            "organization_name",
            "company",
            "company_name",
            "name",
            "code",
            "address",
            "phone",
            "is_active",
            "business_profile",
            "warehouses",
        )
