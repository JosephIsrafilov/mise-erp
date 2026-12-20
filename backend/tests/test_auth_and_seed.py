import pytest
from django.core.management import call_command
from rest_framework.test import APIClient

from apps.accounts.models import User
from apps.rbac.models import Membership, Permission, Role
from apps.tenancy.models import Branch, Company, Organization, Warehouse

from .conftest import login_client


@pytest.mark.django_db
def test_health_and_openapi_docs(seeded_env):
    client = APIClient()
    health = client.get("/api/v1/health/")
    assert health.status_code == 200
    assert health.data["status"] == "ok"
    assert health.data["database"] == "ok"
    assert health.data["odoo_dependency"] is False

    schema = client.get("/api/schema/")
    assert schema.status_code == 200

    docs = client.get("/api/docs/")
    assert docs.status_code == 200


@pytest.mark.django_db
def test_seed_is_idempotent(seeded_env):
    before = (
        User.objects.count(),
        Organization.objects.count(),
        Company.objects.count(),
        Branch.objects.count(),
        Warehouse.objects.count(),
        Permission.objects.count(),
        Role.objects.count(),
        Membership.objects.count(),
    )
    call_command("seed_mise_demo")
    after = (
        User.objects.count(),
        Organization.objects.count(),
        Company.objects.count(),
        Branch.objects.count(),
        Warehouse.objects.count(),
        Permission.objects.count(),
        Role.objects.count(),
        Membership.objects.count(),
    )
    assert before == after
    assert Role.objects.count() == 8


@pytest.mark.django_db
def test_auth_login_refresh_me_and_logout_blacklist(seeded_env):
    client, data = login_client("owner@mise.az", seeded_env["MISE_DEMO_OWNER_PASSWORD"])
    assert data["user"]["email"] == "owner@mise.az"

    me = client.get("/api/v1/auth/me/")
    assert me.status_code == 200
    assert me.data["user"]["preferred_language"] == "ru"

    patch_resp = client.patch(
        "/api/v1/auth/me/",
        {"preferred_language": "az", "full_name": "Anar Əliyev"},
        format="json",
    )
    assert patch_resp.status_code == 200
    assert patch_resp.data["user"]["preferred_language"] == "az"
    assert patch_resp.data["user"]["full_name"] == "Anar Əliyev"

    anon = APIClient()
    refresh_resp = anon.post(
        "/api/v1/auth/refresh/",
        {"refresh": data["refresh"]},
        format="json",
    )
    assert refresh_resp.status_code == 200
    new_refresh = refresh_resp.data["refresh"]

    logout = client.post("/api/v1/auth/logout/", {"refresh": new_refresh}, format="json")
    assert logout.status_code == 200

    reused = anon.post("/api/v1/auth/refresh/", {"refresh": new_refresh}, format="json")
    assert reused.status_code == 401
