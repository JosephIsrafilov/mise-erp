"""Idempotent management command to seed Mise Independent Core roles, tenants, and demo users."""

from __future__ import annotations

import os

from django.core.management.base import BaseCommand, CommandError
from django.db import transaction

from apps.accounts.models import User
from apps.audit.services import record_audit_event
from apps.profiles.models import BusinessProfile, CategoryConfig
from apps.profiles.templates_registry import INDUSTRY_TEMPLATES
from apps.rbac.constants import PERMISSION_DEFINITIONS, ROLE_DEFINITIONS
from apps.rbac.models import Membership, Permission, Role
from apps.tenancy.models import Branch, Company, Organization, Warehouse


def _upsert_user(email: str, full_name: str, password: str, lang: str = "ru") -> User:
    user, created = User.objects.get_or_create(
        email=email.lower(),
        defaults={"full_name": full_name, "preferred_language": lang, "is_active": True},
    )
    if created:
        user.set_password(password)
        user.save(update_fields=["password"])
    elif not user.check_password(password):
        user.set_password(password)
        user.save(update_fields=["password"])
    return user


def _ensure_profile_and_categories(branch: Branch, template_code: str, mode: str) -> None:
    tmpl = INDUSTRY_TEMPLATES[template_code]
    profile, created = BusinessProfile.objects.get_or_create(
        branch=branch,
        defaults={
            "organization": branch.organization,
            "company": branch.company,
            "mode": mode,
            "enabled_modes": list(tmpl["enabled_modes"]),
            "template_code": template_code,
            "feature_flags": dict(tmpl["feature_flags"]),
            "catalog_attribute_schema": list(tmpl["attributes"]),
            "receipt_settings": {"show_tax_line": False, "currency": branch.company.currency},
        },
    )
    if created:
        for idx, cat in enumerate(tmpl["default_categories"], start=1):
            CategoryConfig.objects.get_or_create(
                company=branch.company,
                branch=branch,
                code=cat["code"],
                defaults={
                    "organization": branch.organization,
                    "name_i18n": cat["name_i18n"],
                    "applies_to_mode": mode,
                    "attribute_definitions": list(tmpl["attributes"]),
                    "sort_order": idx * 10,
                    "is_active": True,
                },
            )


class Command(BaseCommand):
    help = "Idempotently seed RBAC permissions/roles, multi-tenant demo organizations, profiles, and users."

    @transaction.atomic
    def handle(self, *args, **options):
        required_envs = (
            "MISE_DEMO_OWNER_PASSWORD",
            "MISE_DEMO_MANAGER_PASSWORD",
            "MISE_DEMO_CASHIER_PASSWORD",
            "MISE_DEMO_OTHER_ORG_PASSWORD",
        )
        missing = [k for k in required_envs if not os.environ.get(k)]
        if missing:
            raise CommandError(
                f"Missing required demo password environment variables: {', '.join(missing)}"
            )

        owner_pw = os.environ["MISE_DEMO_OWNER_PASSWORD"]
        manager_pw = os.environ["MISE_DEMO_MANAGER_PASSWORD"]
        cashier_pw = os.environ["MISE_DEMO_CASHIER_PASSWORD"]
        accountant_pw = os.environ.get("MISE_DEMO_ACCOUNTANT_PASSWORD") or manager_pw
        other_pw = os.environ["MISE_DEMO_OTHER_ORG_PASSWORD"]

        # 1. Permissions
        perm_map: dict[str, Permission] = {}
        for code, name, category, description in PERMISSION_DEFINITIONS:
            perm, _ = Permission.objects.update_or_create(
                code=code,
                defaults={"name": name, "category": category, "description": description},
            )
            perm_map[code] = perm

        # 2. All 8 System Roles
        role_map: dict[str, Role] = {}
        for role_code, spec in ROLE_DEFINITIONS.items():
            role, _ = Role.objects.update_or_create(
                code=role_code,
                defaults={
                    "name": spec["name"],
                    "description": spec["description"],
                    "is_system": True,
                },
            )
            role.permissions.set([perm_map[c] for c in spec["permissions"]])
            role_map[role_code] = role

        # 3. Demo Users
        owner = _upsert_user("owner@mise.az", "Анар Алиев", owner_pw, "ru")
        manager = _upsert_user("manager@mise.az", "Лейла Мамедова", manager_pw, "ru")
        cashier = _upsert_user("cashier@mise.az", "Эльчин Гасанов", cashier_pw, "ru")
        accountant = _upsert_user("accountant@mise.az", "Наргиз Гусейнова", accountant_pw, "az")
        other_owner = _upsert_user("other@caspian.az", "Рашад Керимов", other_pw, "az")

        # 4. Organization 1: Mise Holding (3 companies, 4 branches)
        org_mise, _ = Organization.objects.get_or_create(
            slug="mise-holding",
            defaults={
                "name": "Mise Holding",
                "owner": owner,
                "default_currency": "AZN",
                "default_language": "ru",
            },
        )
        c_retail, _ = Company.objects.get_or_create(
            organization=org_mise,
            code="MISE-RET",
            defaults={
                "name": "Mise Retail Group",
                "legal_name": "Mise Retail MMC",
                "currency": "AZN",
                "timezone": "Asia/Baku",
            },
        )
        c_hosp, _ = Company.objects.get_or_create(
            organization=org_mise,
            code="MISE-HOSP",
            defaults={
                "name": "Mise Hospitality",
                "legal_name": "Mise Hospitality MMC",
                "currency": "AZN",
                "timezone": "Asia/Baku",
            },
        )
        c_srv, _ = Company.objects.get_or_create(
            organization=org_mise,
            code="MISE-SRV",
            defaults={
                "name": "Mise Studio",
                "legal_name": "Mise Studio MMC",
                "currency": "AZN",
                "timezone": "Asia/Baku",
            },
        )

        b_ret_main, _ = Branch.objects.get_or_create(
            company=c_retail,
            code="RET-MAIN",
            defaults={
                "organization": org_mise,
                "name": "Флагманский магазин",
                "address": "Баку, пр. Нефтяников, 12",
            },
        )
        b_ret_tire, _ = Branch.objects.get_or_create(
            company=c_retail,
            code="RET-TIRE",
            defaults={
                "organization": org_mise,
                "name": "Шинный центр Баку",
                "address": "Баку, ул. Бабека, 48",
            },
        )
        b_cafe, _ = Branch.objects.get_or_create(
            company=c_hosp,
            code="HOSP-CAFE",
            defaults={
                "organization": org_mise,
                "name": "Кофейня Низами",
                "address": "Баку, ул. Низами, 74",
            },
        )
        b_srv, _ = Branch.objects.get_or_create(
            company=c_srv,
            code="SRV-MAIN",
            defaults={
                "organization": org_mise,
                "name": "Сервис-центр",
                "address": "Баку, ул. Азадлыг, 29",
            },
        )

        for branch, wh_code, wh_name in (
            (b_ret_main, "WH-RET-1", "Основной склад магазина"),
            (b_ret_tire, "WH-TIRE-1", "Склад шин"),
            (b_cafe, "WH-CAFE-1", "Склад кухни и бара"),
            (b_srv, "WH-SRV-1", "Склад запчастей сервиса"),
        ):
            Warehouse.objects.get_or_create(
                company=branch.company,
                code=wh_code,
                defaults={
                    "organization": org_mise,
                    "branch": branch,
                    "name": wh_name,
                    "is_default": True,
                },
            )

        _ensure_profile_and_categories(b_ret_main, "clothing", "retail")
        _ensure_profile_and_categories(b_ret_tire, "tire_shop", "hybrid")
        _ensure_profile_and_categories(b_cafe, "cafe", "restaurant")
        _ensure_profile_and_categories(b_srv, "repair_service", "services")

        # Memberships for Mise Holding
        m_owner, _ = Membership.objects.update_or_create(
            user=owner,
            organization=org_mise,
            role=role_map["owner"],
            defaults={"all_companies": True, "all_branches": True, "is_active": True},
        )
        m_manager, _ = Membership.objects.update_or_create(
            user=manager,
            organization=org_mise,
            role=role_map["manager"],
            defaults={"all_companies": False, "all_branches": True, "is_active": True},
        )
        m_manager.companies.set([c_retail])
        m_manager.branches.clear()

        m_cashier, _ = Membership.objects.update_or_create(
            user=cashier,
            organization=org_mise,
            role=role_map["cashier"],
            defaults={"all_companies": False, "all_branches": False, "is_active": True},
        )
        m_cashier.companies.set([c_retail])
        m_cashier.branches.set([b_ret_main])

        Membership.objects.update_or_create(
            user=accountant,
            organization=org_mise,
            role=role_map["accountant"],
            defaults={"all_companies": True, "all_branches": True, "is_active": True},
        )

        # 5. Organization 2: Caspian Motors (separate tenant for isolation verification)
        org_caspian, _ = Organization.objects.get_or_create(
            slug="caspian-motors",
            defaults={
                "name": "Caspian Motors",
                "owner": other_owner,
                "default_currency": "AZN",
                "default_language": "az",
            },
        )
        c_casp, _ = Company.objects.get_or_create(
            organization=org_caspian,
            code="CASP-AUTO",
            defaults={
                "name": "Caspian Auto LLC",
                "legal_name": "Caspian Auto MMC",
                "currency": "AZN",
                "timezone": "Asia/Baku",
            },
        )
        b_casp, _ = Branch.objects.get_or_create(
            company=c_casp,
            code="CASP-01",
            defaults={
                "organization": org_caspian,
                "name": "Салон Гянджа",
                "address": "Гянджа, пр. Гейдара Алиева, 10",
            },
        )
        Warehouse.objects.get_or_create(
            company=c_casp,
            code="WH-CASP-1",
            defaults={
                "organization": org_caspian,
                "branch": b_casp,
                "name": "Склад автозапчастей",
                "is_default": True,
            },
        )
        _ensure_profile_and_categories(b_casp, "auto_parts", "retail")

        Membership.objects.update_or_create(
            user=other_owner,
            organization=org_caspian,
            role=role_map["owner"],
            defaults={"all_companies": True, "all_branches": True, "is_active": True},
        )

        if m_owner:
            if not org_mise.audit_logs.filter(action="seed.completed").exists():
                record_audit_event(
                    action="seed.completed",
                    organization=org_mise,
                    actor=None,
                    actor_email="system@mise.local",
                    resource_type="organization",
                    resource_id=str(org_mise.id),
                    metadata={"seed": "seed_mise_demo"},
                )

        self.stdout.write(
            self.style.SUCCESS(
                f"Mise demo seed complete: perms={Permission.objects.count()}, "
                f"roles={Role.objects.count()}, orgs={Organization.objects.count()}, "
                f"companies={Company.objects.count()}, branches={Branch.objects.count()}, "
                f"users={User.objects.count()}"
            )
        )
