from rest_framework import serializers

from apps.accounts.models import LanguageChoices

from .models import Membership, Permission, Role


class PermissionSerializer(serializers.ModelSerializer):
    class Meta:
        model = Permission
        fields = ("code", "name", "category", "description")


class RoleSerializer(serializers.ModelSerializer):
    permissions = serializers.SlugRelatedField(many=True, read_only=True, slug_field="code")

    class Meta:
        model = Role
        fields = ("id", "code", "name", "description", "is_system", "permissions")


class MembershipSerializer(serializers.ModelSerializer):
    user_email = serializers.EmailField(source="user.email", read_only=True)
    user_full_name = serializers.CharField(source="user.full_name", read_only=True)
    organization_name = serializers.CharField(source="organization.name", read_only=True)
    role_code = serializers.CharField(source="role.code", read_only=True)
    role_name = serializers.CharField(source="role.name", read_only=True)

    class Meta:
        model = Membership
        fields = (
            "id",
            "user",
            "user_email",
            "user_full_name",
            "organization",
            "organization_name",
            "role",
            "role_code",
            "role_name",
            "all_companies",
            "companies",
            "all_branches",
            "branches",
            "is_active",
        )


class AdminSettingsUpdateSerializer(serializers.Serializer):
    name = serializers.CharField(max_length=150, required=False)
    default_currency = serializers.CharField(max_length=3, required=False)
    default_language = serializers.ChoiceField(choices=LanguageChoices.choices, required=False)
