#!/usr/bin/env python3
"""Real headless Chrome Playwright E2E test for Mise Sprint 03 (Catalog, Inventory FIFO, Purchasing, RBAC)."""

from __future__ import annotations

import argparse
import os
import sys
from pathlib import Path

from playwright.sync_api import sync_playwright

CHROME_PATH = r"C:\Program Files\Google\Chrome\Application\chrome.exe"


def _load_env(env_path: Path) -> dict[str, str]:
    vals: dict[str, str] = {}
    if env_path.exists():
        for raw in env_path.read_text(encoding="utf-8").splitlines():
            line = raw.strip()
            if not line or line.startswith("#") or "=" not in line:
                continue
            k, v = line.split("=", 1)
            vals[k.strip()] = v.strip().strip('"').strip("'")
    return vals


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--base-url", default="http://127.0.0.1:4200")
    parser.add_argument("--screenshots-dir", default="docs/screenshots/sprint03")
    args = parser.parse_args()

    repo_root = Path(__file__).resolve().parent.parent
    env_vals = {**_load_env(repo_root / ".env"), **os.environ}
    owner_pw = env_vals["MISE_DEMO_OWNER_PASSWORD"]
    cashier_pw = env_vals["MISE_DEMO_CASHIER_PASSWORD"]

    shot_dir = Path(args.screenshots_dir)
    if not shot_dir.is_absolute():
        shot_dir = repo_root / shot_dir
    shot_dir.mkdir(parents=True, exist_ok=True)

    console_errors: list[str] = []
    page_errors: list[str] = []
    server_errors: list[str] = []

    with sync_playwright() as p:
        launch_kwargs: dict = {"headless": True}
        if Path(CHROME_PATH).exists():
            launch_kwargs["executable_path"] = CHROME_PATH
        browser = p.chromium.launch(**launch_kwargs)
        context = browser.new_context(viewport={"width": 1440, "height": 900})
        page = context.new_page()

        page.on("console", lambda msg: console_errors.append(msg.text) if msg.type == "error" else None)
        page.on("pageerror", lambda err: page_errors.append(str(err)))
        page.on(
            "response",
            lambda r: server_errors.append(f"{r.status} {r.url}") if r.status >= 500 else None,
        )

        # 1. Login as Owner
        page.goto(f"{args.base_url}/login", wait_until="networkidle")
        page.get_by_test_id("login-email").fill("owner@mise.az")
        page.get_by_test_id("login-password").fill(owner_pw)
        page.get_by_test_id("login-submit").click()
        page.get_by_test_id("dash-products-count").wait_for(state="visible", timeout=15000)
        page.wait_for_timeout(400)

        comp_sel = page.get_by_test_id("company-selector")
        opts = comp_sel.locator("option").all_inner_texts()
        for idx, txt in enumerate(opts):
            if "Retail" in txt:
                val = comp_sel.locator("option").nth(idx).get_attribute("value")
                if val:
                    comp_sel.select_option(val)
                break
        page.wait_for_timeout(700)

        assert int(page.get_by_test_id("dash-products-count").inner_text().strip()) >= 30
        inv_val = page.get_by_test_id("dash-inventory-value").inner_text().strip()
        assert "₼" in inv_val and "0,00" not in inv_val and "0.00" not in inv_val, f"Unexpected inventory value: {inv_val}"
        page.screenshot(path=str(shot_dir / "01_dashboard_owner.png"), full_page=True)

        # 2. Catalog -> All Products + search + open drawer + Escape close
        page.get_by_test_id("nav-catalog-products").click()
        page.get_by_test_id("products-table").wait_for(state="visible", timeout=10000)
        page.wait_for_timeout(400)
        page.screenshot(path=str(shot_dir / "02_catalog_products.png"), full_page=True)

        page.get_by_test_id("catalog-search").fill("ELC-HDP-001")
        page.wait_for_timeout(700)
        page.get_by_test_id("prod-row-ELC-HDP-001").click()
        page.get_by_test_id("product-drawer").wait_for(state="visible", timeout=10000)
        page.wait_for_timeout(400)
        page.screenshot(path=str(shot_dir / "03_product_drawer.png"), full_page=False)
        page.keyboard.press("Escape")
        page.wait_for_timeout(200)
        assert page.get_by_test_id("product-drawer").count() == 0, "Drawer should close on Escape"

        # 3. Catalog -> Dynamic Attributes
        page.get_by_test_id("nav-catalog-attributes").click()
        page.get_by_test_id("attributes-table").wait_for(state="visible", timeout=10000)
        page.wait_for_timeout(300)
        page.screenshot(path=str(shot_dir / "04_catalog_attributes.png"), full_page=True)

        # 4. Inventory -> Balances & FIFO Batches
        page.get_by_test_id("nav-inv-balances").click()
        page.get_by_test_id("balances-table").wait_for(state="visible", timeout=10000)
        page.wait_for_timeout(400)
        page.screenshot(path=str(shot_dir / "05_inventory_balances.png"), full_page=True)

        page.locator(".erp-tab").nth(1).click()
        page.get_by_test_id("batches-table").wait_for(state="visible", timeout=10000)
        page.wait_for_timeout(300)
        assert "LOT-HP-A" in page.content() or "LOT-HP-B" in page.content()
        page.screenshot(path=str(shot_dir / "06_inventory_batches.png"), full_page=True)

        # 5. Inventory -> Movements Ledger
        page.get_by_test_id("nav-inv-movements").click()
        page.get_by_test_id("movements-table").wait_for(state="visible", timeout=10000)
        page.wait_for_timeout(400)
        page.screenshot(path=str(shot_dir / "07_inventory_movements.png"), full_page=True)

        # 6. Inventory -> Transfers
        page.get_by_test_id("nav-inv-transfers").click()
        page.get_by_test_id("transfers-table").wait_for(state="visible", timeout=10000)
        page.wait_for_timeout(300)
        page.screenshot(path=str(shot_dir / "08_inventory_transfers.png"), full_page=True)

        # 7. Purchasing -> Orders & Price History
        page.get_by_test_id("nav-purch-orders").click()
        page.get_by_test_id("orders-table").wait_for(state="visible", timeout=10000)
        page.wait_for_timeout(300)
        page.screenshot(path=str(shot_dir / "09_purchasing_orders.png"), full_page=True)

        page.get_by_test_id("nav-purch-history").click()
        page.get_by_test_id("price-history-table").wait_for(state="visible", timeout=10000)
        page.wait_for_timeout(300)
        page.screenshot(path=str(shot_dir / "10_purchasing_history.png"), full_page=True)

        # 8. Logout & verify AZ toggle works without errors
        page.get_by_test_id("lang-az").click()
        page.wait_for_timeout(250)
        page.get_by_test_id("lang-ru").click()
        page.wait_for_timeout(200)
        page.get_by_test_id("logout-btn").click()
        page.get_by_test_id("login-email").wait_for(state="visible", timeout=10000)

        # 9. Login as Cashier — verify NO purchasing nav, NO inventory_value, NO RBAC dump, NO purchase prices
        page.get_by_test_id("login-email").fill("cashier@mise.az")
        page.get_by_test_id("login-password").fill(cashier_pw)
        page.get_by_test_id("login-submit").click()
        page.get_by_test_id("dash-products-count").wait_for(state="visible", timeout=15000)
        page.wait_for_timeout(500)
        assert page.get_by_test_id("nav-purch-suppliers").count() == 0, "Cashier must not see purchasing nav"
        assert page.get_by_test_id("dash-inventory-value").count() == 0, "Cashier must not see inventory value"
        assert page.get_by_test_id("finance-restricted-notice").count() == 0, "Cashier must not see RBAC notice"
        assert "finance.view_cost" not in page.locator("body").inner_text()
        page.screenshot(path=str(shot_dir / "11_dashboard_cashier.png"), full_page=True)

        page.get_by_test_id("nav-catalog-products").click()
        page.get_by_test_id("products-table").wait_for(state="visible", timeout=10000)
        page.wait_for_timeout(400)
        headers = " | ".join(page.locator("[data-testid='products-table'] thead th").all_inner_texts())
        assert "Закуп" not in headers and "Cost" not in headers, f"Cost column leaked to cashier: {headers}"
        page.screenshot(path=str(shot_dir / "12_catalog_cashier.png"), full_page=True)

        # 10. Rapid user switch back (cashier -> owner) — verify tenant context & finance metrics restore cleanly
        page.get_by_test_id("logout-btn").click()
        page.get_by_test_id("login-email").wait_for(state="visible", timeout=10000)
        page.get_by_test_id("login-email").fill("owner@mise.az")
        page.get_by_test_id("login-password").fill(owner_pw)
        page.get_by_test_id("login-submit").click()
        page.get_by_test_id("dash-products-count").wait_for(state="visible", timeout=15000)
        page.get_by_test_id("dash-inventory-value").wait_for(state="visible", timeout=10000)
        assert page.get_by_test_id("nav-purch-suppliers").count() > 0, "Owner must regain purchasing nav after rapid switch"

        browser.close()

    if console_errors or page_errors or server_errors:
        print("E2E_ERRORS:", {"console": console_errors, "page": page_errors, "http_5xx": server_errors})
        return 1

    print(f"SPRINT03_E2E_OK: All browser flows passed with 0 console/page/5xx errors! Screenshots saved to {shot_dir}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
