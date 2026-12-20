import pytest

from apps.audit.models import AuditLog
from apps.profiles.templates_registry import INDUSTRY_TEMPLATES
from apps.tenancy.models import Branch

from .conftest import login_client


@pytest.mark.django_db
def test_templates_registry_has_all_four_modes_and_eleven_templates(seeded_env):
    client, _ = login_client("owner@mise.az", seeded_env["MISE_DEMO_OWNER_PASSWORD"])
    resp = client.get("/api/v1/profiles/templates/")
    assert resp.status_code == 200
    mode_codes = {m["code"] for m in resp.data["modes"]}
    assert mode_codes == {"retail", "restaurant", "services", "hybrid"}

    expected_templates = {
        "general_store",
        "grocery",
        "clothing",
        "electronics",
        "cosmetics",
        "auto_parts",
        "tire_shop",
        "cafe",
        "restaurant",
        "beauty_salon",
        "repair_service",
    }
    assert {t["code"] for t in resp.data["templates"]} == expected_templates
    assert set(INDUSTRY_TEMPLATES.keys()) == expected_templates


@pytest.mark.django_db
def test_profile_update_and_dynamic_category_creation_without_code_changes(seeded_env):
    client, _ = login_client("owner@mise.az", seeded_env["MISE_DEMO_OWNER_PASSWORD"])
    branch = Branch.objects.get(code="RET-MAIN")

    # Update profile to hybrid + electronics applying defaults
    upd = client.patch(
        f"/api/v1/profiles/branches/{branch.id}/",
        {
            "mode": "hybrid",
            "template_code": "electronics",
            "apply_template_defaults": True,
            "feature_flags": {"serial_numbers": True},
        },
        format="json",
    )
    assert upd.status_code == 200
    assert upd.data["mode"] == "hybrid"
    assert upd.data["template_code"] == "electronics"
    assert upd.data["feature_flags"]["serial_numbers"] is True
    assert AuditLog.objects.filter(action="profile.updated", branch=branch).exists()

    # Add brand new category "Товары для дома" dynamically
    cat = client.post(
        "/api/v1/profiles/categories/",
        {
            "branch": str(branch.id),
            "code": "home_goods",
            "name_i18n": {"ru": "Товары для дома", "az": "Ev malları", "en": "Home Goods"},
            "applies_to_mode": "retail",
            "attribute_definitions": [
                {"key": "material", "label": {"ru": "Материал", "az": "Material", "en": "Material"}, "type": "text"}
            ],
        },
        format="json",
    )
    assert cat.status_code == 201
    assert cat.data["code"] == "home_goods"

    listing = client.get(f"/api/v1/profiles/categories/?branch_id={branch.id}")
    assert listing.status_code == 200
    assert any(item["code"] == "home_goods" for item in listing.data)
    assert AuditLog.objects.filter(action="category.created", branch=branch).exists()
