#!/usr/bin/env python3
"""Real headless Chrome Playwright E2E verification for Mise Independent Core UI."""

from __future__ import annotations

import argparse
import os
import sys
from pathlib import Path

from playwright.sync_api import sync_playwright

ROOT_DIR = Path(__file__).resolve().parent.parent
CHROME_DEFAULT = r"C:\Program Files\Google\Chrome\Application\chrome.exe"


def load_env(path: Path) -> dict[str, str]:
    vals: dict[str, str] = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        s = line.strip()
        if not s or s.startswith("#") or "=" not in s:
            continue
        k, v = s.split("=", 1)
        vals[k.strip()] = v.strip().strip('"').strip("'")
    return vals


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--base-url", default="http://127.0.0.1:4200")
    parser.add_argument("--env-file", default=".env")
    parser.add_argument("--screenshots-dir", default=".")
    args = parser.parse_args()

    env_vars = {**load_env(ROOT_DIR / args.env_file), **os.environ} if (ROOT_DIR / args.env_file).exists() else dict(os.environ)
    owner_pw = env_vars["MISE_DEMO_OWNER_PASSWORD"]
    cashier_pw = env_vars["MISE_DEMO_CASHIER_PASSWORD"]
    shots = Path(args.screenshots_dir)
    shots.mkdir(parents=True, exist_ok=True)

    console_errors: list[str] = []
    page_errors: list[str] = []
    http_5xx: list[str] = []

    chrome_exe = os.environ.get("CHROME_EXECUTABLE") or (
        CHROME_DEFAULT if Path(CHROME_DEFAULT).exists() else None
    )

    with sync_playwright() as p:
        launch_kwargs = {"headless": True}
        if chrome_exe:
            launch_kwargs["executable_path"] = chrome_exe
        browser = p.chromium.launch(**launch_kwargs)
        context = browser.new_context(viewport={"width": 1440, "height": 900})
        page = context.new_page()

        page.on(
            "console",
            lambda msg: console_errors.append(msg.text) if msg.type == "error" else None,
        )
        page.on("pageerror", lambda err: page_errors.append(str(err)))
        page.on(
            "response",
            lambda resp: http_5xx.append(f"{resp.status} {resp.url}") if resp.status >= 500 else None,
        )

        # 1. Login page (assert Russian translations loaded cleanly with zero raw keys or jargon)
        page.goto(args.base_url, wait_until="networkidle")
        page.wait_for_selector("[data-testid='login-email']")
        page.get_by_text("Управляйте всеми точками в Mise").first.wait_for(timeout=8000)
        login_text = page.locator("body").inner_text()
        for raw_prefix in ("LOGIN.", "BRAND.", "DASHBOARD.", "PROFILE."):
            assert raw_prefix not in login_text, f"Raw translation key leaked on login: {raw_prefix}"
        assert "Odoo" not in login_text and "PostgreSQL" not in login_text
        page.screenshot(path=str(shots / "01_login.png"), full_page=True)

        # 2. Sign in as owner@mise.az
        page.fill("[data-testid='login-email']", "owner@mise.az")
        page.fill("[data-testid='login-password']", owner_pw)
        page.click("[data-testid='login-submit']")
        page.wait_for_selector("[data-testid='finance-metrics-panel']", timeout=15000)
        page.wait_for_load_state("networkidle")
        page.get_by_test_id("dashboard-title").get_by_text("Сводка").wait_for(timeout=8000)
        dash_text = page.locator("body").inner_text()
        for raw_prefix in ("LOGIN.", "BRAND.", "DASHBOARD.", "PROFILE.", "NAV.", "MODES."):
            assert raw_prefix not in dash_text, f"Raw translation key leaked on dashboard: {raw_prefix}"
        page.screenshot(path=str(shots / "02_dashboard_owner.png"), full_page=True)

        # Verify owner sees all 3 companies
        company_options = page.locator("[data-testid='company-selector'] option").all_inner_texts()
        assert len(company_options) == 3, f"Expected 3 companies, got {company_options}"

        # 3. Language switching RU -> AZ -> EN -> RU
        page.click("[data-testid='lang-az']")
        page.get_by_test_id("dashboard-title").get_by_text("Xülasə").wait_for(timeout=8000)
        page.click("[data-testid='lang-en']")
        page.get_by_test_id("dashboard-title").get_by_text("Summary").wait_for(timeout=8000)
        page.click("[data-testid='lang-ru']")
        page.get_by_test_id("dashboard-title").get_by_text("Сводка").wait_for(timeout=8000)

        # 4. Switch company & branch dynamically
        page.locator("[data-testid='company-selector']").select_option(label="Mise Hospitality")
        page.wait_for_load_state("networkidle")
        page.wait_for_timeout(300)
        assert "Кофейня Низами" in page.locator("[data-testid='branch-selector']").inner_text()

        page.locator("[data-testid='company-selector']").select_option(label="Mise Retail Group")
        page.wait_for_load_state("networkidle")
        page.wait_for_timeout(300)
        branch_options = page.locator("[data-testid='branch-selector'] option").all_inner_texts()
        assert "Флагманский магазин" in branch_options and "Шинный центр Баку" in branch_options, branch_options

        # Switch to Tire Shop branch ("Смешанный") and back to Flagship Store
        page.locator("[data-testid='branch-selector']").select_option(label="Шинный центр Баку")
        page.wait_for_load_state("networkidle")
        page.wait_for_timeout(300)
        assert "Смешанный" in page.locator("[data-testid='profile-badge']").inner_text()
        page.locator("[data-testid='branch-selector']").select_option(label="Флагманский магазин")
        page.wait_for_load_state("networkidle")
        page.wait_for_timeout(300)

        # 5. Business Profile: update & persist across reload
        page.click("[data-testid='nav-profile']")
        page.wait_for_selector("[data-testid='mode-card-hybrid']")
        page.click("[data-testid='mode-card-hybrid']")
        page.click("[data-testid='tmpl-card-electronics']")
        page.wait_for_selector("[data-testid='profile-preview-changes']")
        page.click("[data-testid='save-profile-btn']")
        page.wait_for_selector("[data-testid='profile-saved-toast']", timeout=10000)
        page.screenshot(path=str(shots / "03_profile_owner.png"), full_page=True)

        page.reload(wait_until="networkidle")
        page.wait_for_selector("[data-testid='mode-card-hybrid']")
        badge_after = page.locator("[data-testid='profile-badge']").inner_text()
        assert "Смешанный" in badge_after, f"Expected Mixed persisted after reload, got: {badge_after}"

        # 6. Dynamic category creation ("Товары для дома")
        if page.locator("[data-testid='category-item-home_goods']").count() == 0:
            page.fill("[data-testid='cat-code-input']", "home_goods")
            page.fill("[data-testid='cat-ru-input']", "Товары для дома")
            page.fill("[data-testid='cat-az-input']", "Ev malları")
            page.fill("[data-testid='cat-en-input']", "Home Goods")
            page.click("[data-testid='cat-add-btn']")
            page.wait_for_selector("[data-testid='category-item-home_goods']", timeout=10000)
        page.reload(wait_until="networkidle")
        page.wait_for_selector("[data-testid='category-item-home_goods']", timeout=10000)

        # 7. User Settings save & reload
        page.click("[data-testid='nav-settings']")
        page.wait_for_selector("[data-testid='settings-fullname']")
        page.fill("[data-testid='settings-fullname']", "Анар Алиев")
        page.locator("[data-testid='settings-lang']").select_option("ru")
        page.click("[data-testid='settings-save-btn']")
        page.wait_for_selector("[data-testid='settings-saved-toast']", timeout=10000)

        # Restore flagship profile cleanly to retail/clothing
        page.click("[data-testid='nav-profile']")
        page.wait_for_selector("[data-testid='mode-card-retail']")
        page.click("[data-testid='mode-card-retail']")
        page.click("[data-testid='tmpl-card-clothing']")
        page.click("[data-testid='save-profile-btn']")
        page.wait_for_selector("[data-testid='profile-saved-toast']", timeout=10000)

        # 8. Logout & sign in as cashier@mise.az
        page.click("[data-testid='logout-btn']")
        page.wait_for_selector("[data-testid='login-email']", timeout=10000)
        page.fill("[data-testid='login-email']", "cashier@mise.az")
        page.fill("[data-testid='login-password']", cashier_pw)
        page.click("[data-testid='login-submit']")
        page.get_by_test_id("dash-products-count").wait_for(state="visible", timeout=15000)
        page.wait_for_load_state("networkidle")
        page.screenshot(path=str(shots / "04_dashboard_cashier.png"), full_page=True)

        # Verify strict cashier restrictions in UI (no finance panel, no RBAC permission dump)
        assert page.locator("[data-testid='finance-metrics-panel']").count() == 0
        assert page.locator("[data-testid='finance-restricted-notice']").count() == 0
        body_cash = page.locator("body").inner_text()
        assert "finance.view_cost" not in body_cash and "RBAC" not in body_cash
        cashier_branches = page.locator("[data-testid='branch-selector'] option").all_inner_texts()
        assert cashier_branches == ["Флагманский магазин"], f"Cashier sees unexpected branches: {cashier_branches}"
        page.click("[data-testid='nav-profile']")
        page.wait_for_selector("[data-testid='profile-readonly-notice']", timeout=10000)
        assert page.locator("[data-testid='save-profile-btn']").is_disabled()

        browser.close()

    assert not http_5xx, f"HTTP 5xx errors encountered: {http_5xx}"
    assert not page_errors, f"Uncaught page errors: {page_errors}"
    assert not console_errors, f"Browser console errors: {console_errors}"
    print("PLAYWRIGHT_E2E_OK: All browser flows passed with zero console/page/5xx errors!")
    return 0


if __name__ == "__main__":
    sys.exit(main())
