from django.conf import settings
from django.core.exceptions import ValidationError
from django.db import models

from apps.common.models import TimeStampedUUIDModel

from .templates_registry import MODE_CHOICES, TEMPLATE_CHOICES


class BusinessProfile(TimeStampedUUIDModel):
    """Per-branch business mode and industry template configuration."""

    organization = models.ForeignKey(
        "tenancy.Organization",
        on_delete=models.CASCADE,
        related_name="business_profiles",
    )
    company = models.ForeignKey(
        "tenancy.Company",
        on_delete=models.CASCADE,
        related_name="business_profiles",
    )
    branch = models.OneToOneField(
        "tenancy.Branch",
        on_delete=models.CASCADE,
        related_name="business_profile",
    )
    mode = models.CharField(max_length=20, choices=MODE_CHOICES, default="retail")
    enabled_modes = models.JSONField(default=list, blank=True)
    template_code = models.CharField(max_length=32, choices=TEMPLATE_CHOICES, default="general_store")
    feature_flags = models.JSONField(default=dict, blank=True)
    catalog_attribute_schema = models.JSONField(default=list, blank=True)
    receipt_settings = models.JSONField(default=dict, blank=True)
    updated_by = models.ForeignKey(
        settings.AUTH_USER_MODEL,
        on_delete=models.SET_NULL,
        null=True,
        blank=True,
        related_name="updated_profiles",
    )

    class Meta:
        db_table = "mise_business_profiles"
        ordering = ["branch__name"]

    def save(self, *args, **kwargs):
        if self.branch_id:
            self.company_id = self.branch.company_id
            self.organization_id = self.branch.organization_id
        if not self.enabled_modes:
            self.enabled_modes = [self.mode] if self.mode != "hybrid" else ["retail", "services"]
        super().save(*args, **kwargs)

    def __str__(self) -> str:
        return f"{self.branch.name}: {self.mode} / {self.template_code}"


class CategoryConfig(TimeStampedUUIDModel):
    """Extensible catalog category configuration added without changing sales core code."""

    organization = models.ForeignKey(
        "tenancy.Organization",
        on_delete=models.CASCADE,
        related_name="categories",
    )
    company = models.ForeignKey(
        "tenancy.Company",
        on_delete=models.CASCADE,
        related_name="categories",
    )
    branch = models.ForeignKey(
        "tenancy.Branch",
        on_delete=models.CASCADE,
        null=True,
        blank=True,
        related_name="categories",
    )
    code = models.SlugField(max_length=64)
    name_i18n = models.JSONField(default=dict)
    applies_to_mode = models.CharField(max_length=20, choices=MODE_CHOICES, default="retail")
    attribute_definitions = models.JSONField(default=list, blank=True)
    sort_order = models.PositiveIntegerField(default=100)
    is_active = models.BooleanField(default=True)

    class Meta:
        db_table = "mise_category_configs"
        ordering = ["sort_order", "code"]
        constraints = [
            models.UniqueConstraint(
                fields=["company", "branch", "code"],
                name="uniq_category_code_per_branch_scope",
            )
        ]

    def clean(self) -> None:
        if self.branch_id and self.branch.company_id != self.company_id:
            raise ValidationError("Category branch must belong to the same company.")
        if self.company_id and self.organization_id != self.company.organization_id:
            raise ValidationError("Category organization must match company organization.")

    def save(self, *args, **kwargs):
        if self.branch_id and not self.company_id:
            self.company_id = self.branch.company_id
        if self.company_id and not self.organization_id:
            self.organization_id = self.company.organization_id
        self.full_clean()
        super().save(*args, **kwargs)

    def __str__(self) -> str:
        label = self.name_i18n.get("ru") or self.name_i18n.get("en") or self.code
        return f"{label} ({self.code})"
