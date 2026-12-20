from django.conf import settings
from django.db import models

from apps.common.models import TimeStampedUUIDModel


class Permission(TimeStampedUUIDModel):
    code = models.CharField(max_length=64, unique=True)
    name = models.CharField(max_length=120)
    category = models.CharField(max_length=40, default="general")
    description = models.TextField(blank=True, default="")

    class Meta:
        db_table = "mise_permissions"
        ordering = ["category", "code"]

    def __str__(self) -> str:
        return self.code


class Role(TimeStampedUUIDModel):
    code = models.CharField(max_length=40, unique=True)
    name = models.CharField(max_length=100)
    description = models.TextField(blank=True, default="")
    permissions = models.ManyToManyField(Permission, related_name="roles", blank=True)
    is_system = models.BooleanField(default=True)

    class Meta:
        db_table = "mise_roles"
        ordering = ["code"]

    def __str__(self) -> str:
        return f"{self.name} ({self.code})"


class Membership(TimeStampedUUIDModel):
    """Links a User to an Organization and Role with explicit company/branch scopes."""

    user = models.ForeignKey(
        settings.AUTH_USER_MODEL,
        on_delete=models.CASCADE,
        related_name="memberships",
    )
    organization = models.ForeignKey(
        "tenancy.Organization",
        on_delete=models.CASCADE,
        related_name="memberships",
    )
    role = models.ForeignKey(
        Role,
        on_delete=models.PROTECT,
        related_name="memberships",
    )
    all_companies = models.BooleanField(default=False)
    companies = models.ManyToManyField("tenancy.Company", related_name="memberships", blank=True)
    all_branches = models.BooleanField(default=False)
    branches = models.ManyToManyField("tenancy.Branch", related_name="memberships", blank=True)
    is_active = models.BooleanField(default=True)

    class Meta:
        db_table = "mise_memberships"
        ordering = ["organization__name", "user__email", "role__code"]
        constraints = [
            models.UniqueConstraint(
                fields=["user", "organization", "role"],
                name="uniq_membership_user_org_role",
            )
        ]

    def __str__(self) -> str:
        return f"{self.user.email} -> {self.organization.slug} [{self.role.code}]"
