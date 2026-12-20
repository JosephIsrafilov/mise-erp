import pytest

from apps.rbac.constants import ROLE_DEFINITIONS
from apps.rbac.models import Role
from apps.tenancy.models import Branch

from .conftest import login_client


@pytest.mark.django_db
def test_all_eight_roles_seeded(seeded_env):
    expected = {
        "owner",
        "administrator",
        "manager",
        "cashier",
        "accountant",
        "warehouse_manager",
        "waiter",
        "kitchen_staff",
    }
    assert set(Role.objects.values_list("code", flat=True)) == expected
    cashier_perms = set(Role.objects.get(code="cashier").permissions.values_list("code", flat=True))
    for forbidden in (
        "finance.view_cost",
        "finance.view_margin",
        "finance.view_profit",
        "finance.view_reports",
        "admin.settings",
        "profile.manage",
        "category.manage",
        "audit.view",
    ):
        assert forbidden not in cashier_perms


@pytest.mark.django_db
def test_cashier_strictly_restricted_on_server(seeded_env):
    cashier_client, _ = login_client("cashier@mise.az", seeded_env["MISE_DEMO_CASHIER_PASSWORD"])
    ret_main = Branch.objects.get(code="RET-MAIN")
    ret_tire = Branch.objects.get(code="RET-TIRE")
    cafe = Branch.objects.get(code="HOSP-CAFE")

    # Sees ONLY assigned branch
    ctx = cashier_client.get("/api/v1/tenancy/context/")
    assert ctx.status_code == 200
    assert [b["code"] for b in ctx.data["branches"]] == ["RET-MAIN"]

    # Unassigned branches rejected
    assert cashier_client.get(f"/api/v1/tenancy/branches/{ret_tire.id}/").status_code == 403
    assert cashier_client.get(f"/api/v1/tenancy/branches/{cafe.id}/").status_code == 403
    assert cashier_client.get(f"/api/v1/dashboard/summary/?branch_id={cafe.id}").status_code == 403

    # Financial metrics completely omitted from dashboard summary
    dash = cashier_client.get(f"/api/v1/dashboard/summary/?branch_id={ret_main.id}")
    assert dash.status_code == 200
    assert dash.data["financial_access_granted"] is False
    assert "financial_metrics" not in dash.data

    # Direct endpoints return 403
    assert cashier_client.get(f"/api/v1/finance/metrics/?branch_id={ret_main.id}").status_code == 403
    assert cashier_client.get("/api/v1/admin/settings/").status_code == 403
    assert cashier_client.patch("/api/v1/admin/settings/", {"name": "Hacked"}, format="json").status_code == 403
    assert cashier_client.get("/api/v1/audit/logs/").status_code == 403
    assert cashier_client.patch(
        f"/api/v1/profiles/branches/{ret_main.id}/",
        {"mode": "restaurant"},
        format="json",
    ).status_code == 403
    assert cashier_client.post(
        "/api/v1/profiles/categories/",
        {"branch": str(ret_main.id), "code": "unauth_cat", "name_i18n": {"ru": "Запрещено"}},
        format="json",
    ).status_code == 403


@pytest.mark.django_db
def test_owner_and_manager_permission_boundaries(seeded_env):
    owner_client, _ = login_client("owner@mise.az", seeded_env["MISE_DEMO_OWNER_PASSWORD"])
    ret_main = Branch.objects.get(code="RET-MAIN")
    cafe = Branch.objects.get(code="HOSP-CAFE")

    owner_dash = owner_client.get(f"/api/v1/dashboard/summary/?branch_id={ret_main.id}")
    assert owner_dash.status_code == 200
    assert owner_dash.data["financial_access_granted"] is True
    assert "cost_basis" in owner_dash.data["financial_metrics"]
    assert "gross_margin_percent" in owner_dash.data["financial_metrics"]
    assert "gross_profit" in owner_dash.data["financial_metrics"]
    assert owner_client.get("/api/v1/admin/settings/").status_code == 200
    assert owner_client.get("/api/v1/audit/logs/").status_code == 200

    # Manager: full finance on assigned retail branches, NO cafe, NO admin.settings
    mgr_client, _ = login_client("manager@mise.az", seeded_env["MISE_DEMO_MANAGER_PASSWORD"])
    assert mgr_client.get(f"/api/v1/finance/metrics/?branch_id={ret_main.id}").status_code == 200
    assert mgr_client.get(f"/api/v1/tenancy/branches/{cafe.id}/").status_code == 403
    assert mgr_client.get("/api/v1/admin/settings/").status_code == 403
