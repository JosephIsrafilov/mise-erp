from rest_framework import serializers

from .models import BusinessProfile, CategoryConfig
from .templates_registry import INDUSTRY_TEMPLATES, MODE_CHOICES, TEMPLATE_CHOICES


class BusinessProfileSummarySerializer(serializers.ModelSerializer):
    template_labels = serializers.SerializerMethodField()

    class Meta:
        model = BusinessProfile
        fields = ("id", "mode", "enabled_modes", "template_code", "template_labels", "feature_flags")

    def get_template_labels(self, obj) -> dict:
        tmpl = INDUSTRY_TEMPLATES.get(obj.template_code)
        return tmpl["labels"] if tmpl else {"ru": obj.template_code, "az": obj.template_code, "en": obj.template_code}


class BusinessProfileSerializer(BusinessProfileSummarySerializer):
    branch_name = serializers.CharField(source="branch.name", read_only=True)
    updated_by_email = serializers.EmailField(source="updated_by.email", read_only=True, default=None)

    class Meta:
        model = BusinessProfile
        fields = (
            "id",
            "organization",
            "company",
            "branch",
            "branch_name",
            "mode",
            "enabled_modes",
            "template_code",
            "template_labels",
            "feature_flags",
            "catalog_attribute_schema",
            "receipt_settings",
            "updated_by_email",
            "updated_at",
        )


class BusinessProfileUpdateSerializer(serializers.Serializer):
    mode = serializers.ChoiceField(choices=MODE_CHOICES, required=False)
    enabled_modes = serializers.ListField(
        child=serializers.ChoiceField(choices=[("retail", "retail"), ("restaurant", "restaurant"), ("services", "services")]),
        required=False,
    )
    template_code = serializers.ChoiceField(choices=TEMPLATE_CHOICES, required=False)
    feature_flags = serializers.DictField(child=serializers.BooleanField(), required=False)
    catalog_attribute_schema = serializers.ListField(child=serializers.DictField(), required=False)
    receipt_settings = serializers.DictField(required=False)
    apply_template_defaults = serializers.BooleanField(required=False, default=False)


class CategoryConfigSerializer(serializers.ModelSerializer):
    class Meta:
        model = CategoryConfig
        fields = (
            "id",
            "organization",
            "company",
            "branch",
            "code",
            "name_i18n",
            "applies_to_mode",
            "attribute_definitions",
            "sort_order",
            "is_active",
            "created_at",
            "updated_at",
        )
        read_only_fields = ("id", "organization", "company", "created_at", "updated_at")


class CategoryConfigCreateSerializer(serializers.ModelSerializer):
    class Meta:
        model = CategoryConfig
        fields = (
            "branch",
            "code",
            "name_i18n",
            "applies_to_mode",
            "attribute_definitions",
            "sort_order",
            "is_active",
        )

    def validate_name_i18n(self, value: dict) -> dict:
        if not isinstance(value, dict) or not any(str(v).strip() for v in value.values()):
            raise serializers.ValidationError("Provide at least one localized name (ru, az, or en).")
        return value
