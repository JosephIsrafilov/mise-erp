import pytest

from apps.tenancy.models import Branch, Company, Organization

from .conftest import login_client


@pytest.mark.django_db
def test_owner_switches_own_companies_and_cannot_access_foreign_org(seeded_env):
    client, _ = login_client("owner@mise.az", seeded_env["MISE_DEMO_OWNER_PASSWORD"])

    ctx = client.get("/api/v1/tenancy/context/")
    assert ctx.status_code == 200
    org_slugs = [o["slug"] for o in ctx.data["organizations"]]
    assert org_slugs == ["mise-holding"]
    assert len(ctx.data["companies"]) == 3
    assert len(ctx.data["branches"]) == 4

    caspian = Organization.objects.get(slug="caspian-motors")
    caspian_company = Company.objects.get(organization=caspian)
    caspian_branch = Branch.objects.get(company=caspian_company)

    assert client.get(f"/api/v1/tenancy/companies/?organization_id={caspian.id}").status_code == 403
    assert client.get(f"/api/v1/tenancy/branches/?company_id={caspian_company.id}").status_code == 403
    assert client.get(f"/api/v1/tenancy/branches/{caspian_branch.id}/").status_code == 403
    assert client.get(f"/api/v1/tenancy/warehouses/?branch_id={caspian_branch.id}").status_code == 403
    assert client.get(f"/api/v1/profiles/branches/{caspian_branch.id}/").status_code == 403
    assert client.patch(
        f"/api/v1/profiles/branches/{caspian_branch.id}/",
        {"mode": "services"},
        format="json",
    ).status_code == 403
    assert client.get(f"/api/v1/dashboard/summary/?branch_id={caspian_branch.id}").status_code == 403
    assert client.get(f"/api/v1/audit/logs/?organization_id={caspian.id}").status_code == 403

    # Also test reverse direction: Caspian owner cannot read Mise Holding
    other_client, _ = login_client("other@caspian.az", seeded_env["MISE_DEMO_OTHER_ORG_PASSWORD"])
    mise_org = Organization.objects.get(slug="mise-holding")
    mise_branch = Branch.objects.get(code="RET-MAIN")
    assert other_client.get(f"/api/v1/tenancy/branches/{mise_branch.id}/").status_code == 403
    assert other_client.get(f"/api/v1/audit/logs/?organization_id={mise_org.id}").status_code == 403
    other_ctx = other_client.get("/api/v1/tenancy/context/")
    assert [o["slug"] for o in other_ctx.data["organizations"]] == ["caspian-motors"]
