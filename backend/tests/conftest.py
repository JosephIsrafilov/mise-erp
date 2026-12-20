import pytest
from django.core.management import call_command
from rest_framework.test import APIClient

TEST_PASSWORDS = {
    "MISE_DEMO_OWNER_PASSWORD": "TestOwner!Pass2026",
    "MISE_DEMO_MANAGER_PASSWORD": "TestManager!Pass2026",
    "MISE_DEMO_CASHIER_PASSWORD": "TestCashier!Pass2026",
    "MISE_DEMO_ACCOUNTANT_PASSWORD": "TestAccountant!Pass2026",
    "MISE_DEMO_OTHER_ORG_PASSWORD": "TestOtherOrg!Pass2026",
}


@pytest.fixture
def demo_passwords(monkeypatch):
    for key, val in TEST_PASSWORDS.items():
        monkeypatch.setenv(key, val)
    return TEST_PASSWORDS


@pytest.fixture
def seeded_env(db, demo_passwords):
    call_command("seed_mise_demo")
    return demo_passwords


def login_client(email: str, password: str) -> tuple[APIClient, dict]:
    client = APIClient()
    resp = client.post(
        "/api/v1/auth/login/",
        {"email": email, "password": password},
        format="json",
    )
    assert resp.status_code == 200, resp.data
    client.credentials(HTTP_AUTHORIZATION=f"Bearer {resp.data['access']}")
    return client, resp.data
