from django.conf import settings
from django.core.exceptions import ValidationError
from django.db import models

from apps.accounts.models import LanguageChoices
from apps.common.models import TimeStampedUUIDModel


class Organization(TimeStampedUUIDModel):
    """Top-level tenant boundary (one owner can own multiple organizations and companies)."""

    name = models.CharField(max_length=150)
    slug = models.SlugField(max_length=80, unique=True)
    owner = models.ForeignKey(
        settings.AUTH_USER_MODEL,
        on_delete=models.PROTECT,
        related_name="owned_organizations",
    )
    default_currency = models.CharField(max_length=3, default="AZN")
    default_language = models.CharField(
        max_length=5,
        choices=LanguageChoices.choices,
        default=LanguageChoices.RU,
    )
    is_active = models.BooleanField(default=True)

    class Meta:
        db_table = "mise_organizations"
        ordering = ["name"]

    def __str__(self) -> str:
        return self.name


class Company(TimeStampedUUIDModel):
    """Legal entity / business unit inside an Organization."""

    organization = models.ForeignKey(
        Organization,
        on_delete=models.CASCADE,
        related_name="companies",
    )
    name = models.CharField(max_length=150)
    code = models.CharField(max_length=32)
    legal_name = models.CharField(max_length=200, blank=True, default="")
    tax_id = models.CharField(max_length=64, blank=True, default="")
    currency = models.CharField(max_length=3, default="AZN")
    timezone = models.CharField(max_length=64, default="Asia/Baku")
    is_active = models.BooleanField(default=True)

    class Meta:
        db_table = "mise_companies"
        ordering = ["organization__name", "name"]
        constraints = [
            models.UniqueConstraint(
                fields=["organization", "code"],
                name="uniq_company_code_per_org",
            )
        ]

    def __str__(self) -> str:
        return f"{self.name} ({self.code})"


class Branch(TimeStampedUUIDModel):
    """Physical location / sales point belonging to a Company."""

    organization = models.ForeignKey(
        Organization,
        on_delete=models.CASCADE,
        related_name="branches",
    )
    company = models.ForeignKey(
        Company,
        on_delete=models.CASCADE,
        related_name="branches",
    )
    name = models.CharField(max_length=150)
    code = models.CharField(max_length=32)
    address = models.CharField(max_length=255, blank=True, default="")
    phone = models.CharField(max_length=40, blank=True, default="")
    is_active = models.BooleanField(default=True)

    class Meta:
        db_table = "mise_branches"
        ordering = ["company__name", "name"]
        constraints = [
            models.UniqueConstraint(
                fields=["company", "code"],
                name="uniq_branch_code_per_company",
            )
        ]

    def clean(self) -> None:
        if self.company_id and self.organization_id != self.company.organization_id:
            raise ValidationError("Branch organization must match company organization.")

    def save(self, *args, **kwargs):
        if self.company_id and not self.organization_id:
            self.organization_id = self.company.organization_id
        self.full_clean()
        super().save(*args, **kwargs)

    def __str__(self) -> str:
        return f"{self.name} ({self.code})"


class Warehouse(TimeStampedUUIDModel):
    """Stock location bound to a Branch, Company, and Organization."""

    organization = models.ForeignKey(
        Organization,
        on_delete=models.CASCADE,
        related_name="warehouses",
    )
    company = models.ForeignKey(
        Company,
        on_delete=models.CASCADE,
        related_name="warehouses",
    )
    branch = models.ForeignKey(
        Branch,
        on_delete=models.CASCADE,
        related_name="warehouses",
    )
    name = models.CharField(max_length=150)
    code = models.CharField(max_length=32)
    is_default = models.BooleanField(default=False)
    is_active = models.BooleanField(default=True)

    class Meta:
        db_table = "mise_warehouses"
        ordering = ["branch__name", "name"]
        constraints = [
            models.UniqueConstraint(
                fields=["company", "code"],
                name="uniq_warehouse_code_per_company",
            )
        ]

    def clean(self) -> None:
        if self.branch_id:
            if self.company_id and self.company_id != self.branch.company_id:
                raise ValidationError("Warehouse company must match branch company.")
            if self.organization_id and self.organization_id != self.branch.organization_id:
                raise ValidationError("Warehouse organization must match branch organization.")

    def save(self, *args, **kwargs):
        if self.branch_id:
            if not self.company_id:
                self.company_id = self.branch.company_id
            if not self.organization_id:
                self.organization_id = self.branch.organization_id
        self.full_clean()
        super().save(*args, **kwargs)

    def __str__(self) -> str:
        return f"{self.name} ({self.code})"
