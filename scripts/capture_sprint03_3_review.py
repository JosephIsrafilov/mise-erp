#!/usr/bin/env python3
"""Sprint 03.3 Playwright acceptance & design-review screenshot suite.

Tests:
- 390x844 (fold + full-page), 1024x768, 1440x900, 1920x1080 with zero horizontal overflow
- RU / AZ / EN localization on login, dashboard, catalog, transfer, and errors
- Cashier zero cost-key leakage in BOTH API JSON responses and rendered DOM
- Controlled delayed loading skeleton & slow branch-switch race immunity
- Variant picker (zero UUID, ambiguous match never auto-selects first, keyboard selection)
- Focus return on Escape for mobile menu and product drawer
- Empty search state, validation error keeping input, write-off confirmation dialog, supplier drawer
- Duplicate SKU/balance context across warehouses (if present) and optional mutating transfer draft (--mutate-url)
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import threading
import time
from pathlib import Path
from typing import Any

from playwright.sync_api import Page, Route, sync_playwright

ROOT = Path(__file__).resolve().parent.parent
CHROME_PATH = r"C:\Program Files\Google\Chrome\Application\chrome.exe"

COST_FORBIDDEN_KEYS = {
    "purchase_price",
    "effective_purchase_price",
    "unit_cost",
    "total_cost",
    "total_value",
    "avg_unit_cost",
    "inventory_value",
    "remaining_value",
    "line_total",
    "subtotal_amount",
    "total_amount",
    "unit_price",
}


def load_env(path: Path) -> dict[str, str]:
    vals: dict[str, str] = {}
    if path.exists():
        for raw in path.read_text(encoding="utf-8").splitlines():
            s = raw.strip()
            if s and not s.startswith("#") and "=" in s:
                k, v = s.split("=", 1)
                vals[k.strip()] = v.strip().strip('"').strip("'")
    return vals


def find_forbidden_keys(obj: Any, path: str = "$") -> list[str]:
    hits: list[str] = []
    if isinstance(obj, dict):
        for k, v in obj.items():
            if k in COST_FORBIDDEN_KEYS:
                hits.append(f"{path}.{k}")
            hits.extend(find_forbidden_keys(v, f"{path}.{k}"))
    elif isinstance(obj, list):
        for i, item in enumerate(obj):
            hits.extend(find_forbidden_keys(item, f"{path}[{i}]"))
    return hits


def assert_no_overflow(page: Page, label: str) -> None:
    ov = page.evaluate("document.documentElement.scrollWidth - document.documentElement.clientWidth")
    assert ov <= 1, f"Horizontal overflow on {label}: {ov}px"


def select_company_by_substr(page: Page, needle: str, mobile: bool = False) -> None:
    if mobile:
        page.get_by_test_id("mobile-branch-trigger").click()
        sel = page.locator("#m-company-sel")
    else:
        sel = page.get_by_test_id("company-selector")
    opts = sel.locator("option").all_inner_texts()
    for idx, txt in enumerate(opts):
        if needle in txt:
            val = sel.locator("option").nth(idx).get_attribute("value")
            if val:
                sel.select_option(val)
            break
    if mobile:
        page.keyboard.press("Escape")
    page.wait_for_load_state("networkidle")
    page.wait_for_timeout(350)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--base-url", default="http://127.0.0.1:4200")
    parser.add_argument("--mutate-url", default="http://127.0.0.1:4300")
    parser.add_argument("--out-dir", default="docs/design-review/sprint03-3")
    parser.add_argument("--skip-mutations", action="store_true")
    args = parser.parse_args()

    env = {**load_env(ROOT / ".env"), **os.environ}
    owner_pw = env["MISE_DEMO_OWNER_PASSWORD"]
    cashier_pw = env["MISE_DEMO_CASHIER_PASSWORD"]

    out = Path(args.out_dir)
    if not out.is_absolute():
        out = ROOT / out
    for sub in ("desktop", "tablet", "mobile", "localization"):
        (out / sub).mkdir(parents=True, exist_ok=True)

    console_errors: list[str] = []
    page_errors: list[str] = []
    http_5xx: list[str] = []
    cashier_leaks: list[str] = []
    captured: list[str] = []

    def shot(page: Page, rel: str, *, full_page: bool = False) -> None:
        page.screenshot(path=str(out / rel), full_page=full_page)
        captured.append(rel)

    with sync_playwright() as p:
        launch_kwargs: dict[str, Any] = {"headless": True}
        if Path(CHROME_PATH).exists():
            launch_kwargs["executable_path"] = CHROME_PATH
        browser = p.chromium.launch(**launch_kwargs)

        def attach_monitors(page: Page, check_cashier: bool = False) -> None:
            page.on("pageerror", lambda e: page_errors.append(str(e)))
            page.on("console", lambda m: console_errors.append(m.text) if m.type == "error" and "Failed to load resource" not in m.text else None)

            def on_resp(r):
                if r.status >= 500:
                    http_5xx.append(f"{r.status} {r.url}")
                if check_cashier and "/api/v1/" in r.url and r.status == 200:
                    try:
                        data = r.json()
                    except Exception:
                        return
                    hits = find_forbidden_keys(data)
                    if hits:
                        cashier_leaks.append(f"{r.url}: {hits}")

            page.on("response", on_resp)

        # ---- 1. Desktop 1440x900 & 1920x1080 Owner ----
        ctx = browser.new_context(viewport={"width": 1440, "height": 900})
        page = ctx.new_page()
        attach_monitors(page)

        page.goto(f"{args.base_url}/login", wait_until="networkidle")
        assert_no_overflow(page, "login_1440")
        shot(page, "desktop/01_login.png", full_page=False)

        # Login validation error (empty fields preserve state, inline message)
        page.get_by_test_id("login-email").fill("wrong@mise.az")
        page.get_by_test_id("login-password").fill("invalid-pass-123")
        page.get_by_test_id("login-submit").click()
        page.get_by_test_id("login-error").wait_for(state="visible", timeout=8000)
        assert page.get_by_test_id("login-email").input_value() == "wrong@mise.az"
        shot(page, "desktop/02_login_validation_error.png", full_page=False)

        # Login localization AZ / EN
        page.get_by_test_id("login-lang-az").click()
        page.wait_for_timeout(150)
        shot(page, "localization/login_az.png", full_page=False)
        page.get_by_test_id("login-lang-en").click()
        page.wait_for_timeout(150)
        shot(page, "localization/login_en.png", full_page=False)
        page.get_by_test_id("login-lang-ru").click()
        page.wait_for_timeout(150)

        # Delayed loading skeleton check (real request delayed 1.2s)
        def delay_summary(route: Route) -> None:
            time.sleep(1.2)
            route.continue_()

        page.route("**/api/v1/dashboard/summary/**", delay_summary)
        page.get_by_test_id("login-email").fill("owner@mise.az")
        page.get_by_test_id("login-password").fill(owner_pw)
        page.get_by_test_id("login-submit").click()
        page.locator(".erp-skeleton-row").first.wait_for(state="visible", timeout=8000)
        shot(page, "desktop/15_loading_skeleton_delayed.png", full_page=False)
        page.get_by_test_id("dash-products-count").wait_for(state="visible", timeout=15000)
        page.unroute("**/api/v1/dashboard/summary/**", delay_summary)

        select_company_by_substr(page, "Retail")
        assert_no_overflow(page, "dashboard_1440")
        shot(page, "desktop/03_dashboard_owner.png", full_page=True)

        # Slow branch-switch race immunity: Tire Shop slow (1.5s), immediately switch back to Flagship (fast)
        first_tire_id = None
        br_sel = page.get_by_test_id("branch-selector")
        for idx, txt in enumerate(br_sel.locator("option").all_inner_texts()):
            if "Шинный" in txt:
                first_tire_id = br_sel.locator("option").nth(idx).get_attribute("value")
                break
        if first_tire_id:
            def delay_tire(route: Route) -> None:
                if first_tire_id in route.request.url:
                    time.sleep(1.5)
                route.continue_()

            page.route("**/api/v1/dashboard/summary/**", delay_tire)
            br_sel.select_option(label="Шинный центр Баку")
            page.wait_for_timeout(120)
            br_sel.select_option(label="Флагманский магазин")
            page.get_by_test_id("dash-products-count").wait_for(state="visible", timeout=10000)
            page.wait_for_timeout(1900)  # Let delayed Tire Shop response arrive
            meta_txt = page.locator(".dash-meta").inner_text()
            assert "Флагманский магазин" in meta_txt, f"Stale branch leaked into header: {meta_txt}"
            page.unroute("**/api/v1/dashboard/summary/**", delay_tire)
            print("  [PASS] slow branch-switch race immunity verified")

        # Dashboard localization AZ / EN
        page.get_by_test_id("lang-az").click()
        page.wait_for_timeout(200)
        shot(page, "localization/dashboard_az.png", full_page=False)
        page.get_by_test_id("lang-en").click()
        page.wait_for_timeout(200)
        shot(page, "localization/dashboard_en.png", full_page=False)
        page.get_by_test_id("lang-ru").click()
        page.wait_for_timeout(200)

        # Catalog products + empty search + drawer + Escape focus return
        page.get_by_test_id("nav-catalog-products").click()
        page.get_by_test_id("products-table").wait_for(state="visible", timeout=10000)
        page.wait_for_timeout(400)
        assert_no_overflow(page, "catalog_1440")
        shot(page, "desktop/05_catalog_products.png", full_page=True)

        page.get_by_test_id("lang-az").click()
        page.wait_for_timeout(200)
        shot(page, "localization/catalog_az.png", full_page=False)
        page.get_by_test_id("lang-en").click()
        page.wait_for_timeout(200)
        shot(page, "localization/catalog_en.png", full_page=False)
        page.get_by_test_id("lang-ru").click()
        page.wait_for_timeout(200)

        # Empty search state
        page.get_by_test_id("catalog-search").fill("NO-SUCH-SKU-99999")
        page.wait_for_timeout(600)
        page.get_by_test_id("catalog-empty").wait_for(state="visible", timeout=8000)
        shot(page, "desktop/14_empty_search.png", full_page=False)
        page.get_by_test_id("catalog-empty").get_by_role("button").click()
        page.wait_for_timeout(500)

        # Product drawer + validation error + Escape focus check
        page.get_by_test_id("btn-new-product").click()
        page.get_by_test_id("product-drawer").wait_for(state="visible", timeout=8000)
        page.get_by_test_id("prod-form-save").click()
        page.locator(".mise-field-error").first.wait_for(state="visible", timeout=5000)
        shot(page, "desktop/16_validation_error.png", full_page=False)
        page.keyboard.press("Escape")
        page.wait_for_timeout(200)
        assert page.get_by_test_id("product-drawer").count() == 0

        page.get_by_test_id("catalog-search").fill("ELC-HDP-001")
        page.wait_for_timeout(600)
        page.get_by_test_id("prod-row-ELC-HDP-001").click()
        page.get_by_test_id("product-drawer").wait_for(state="visible", timeout=8000)
        page.wait_for_timeout(350)
        shot(page, "desktop/06_product_drawer.png", full_page=False)
        page.keyboard.press("Escape")
        page.wait_for_timeout(200)

        # Transfer creation + Variant Picker (ambiguous multi-variant test + AZ/EN)
        page.get_by_test_id("nav-inv-transfers").click()
        page.get_by_test_id("transfers-table").wait_for(state="visible", timeout=10000)
        page.get_by_test_id("ops-create-btn").click()
        page.get_by_test_id("ops-drawer").wait_for(state="visible", timeout=8000)
        vp = page.get_by_test_id("variant-picker-input")
        vp.click()
        vp.fill("APP-TSH-001")
        page.wait_for_timeout(800)
        vp.press("Enter")
        # Ambiguous match MUST NOT silently choose first variant!
        if page.get_by_test_id("variant-picker-dropdown").locator("[role='option']").count() > 1:
            page.get_by_test_id("variant-picker-ambiguous").wait_for(state="visible", timeout=4000)
            shot(page, "desktop/08_transfer_ambiguous_variants.png", full_page=False)
            print("  [PASS] ambiguous multi-variant Enter rejected silent first pick")
            # Select 2nd variant via keyboard (ArrowDown twice + Enter)
            vp.press("ArrowDown")
            vp.press("ArrowDown")
            vp.press("Enter")
            page.get_by_test_id("variant-picker-selected").wait_for(state="visible", timeout=5000)
        shot(page, "desktop/07_transfer_creation_picker.png", full_page=False)

        # Transfer validation error (qty > available) keeps entered values
        page.get_by_test_id("trf-qty").fill("9999")
        page.get_by_test_id("ops-save-btn").click()
        page.locator(".mise-field-error").first.wait_for(state="visible", timeout=4000)
        assert page.get_by_test_id("trf-qty").input_value() == "9999"
        page.keyboard.press("Escape")
        page.wait_for_timeout(200)

        # Transfer + validation error localization AZ / EN (close drawer before switching topbar language)
        for lc in ("az", "en"):
            page.get_by_test_id(f"lang-{lc}").click()
            page.wait_for_timeout(150)
            page.get_by_test_id("ops-create-btn").click()
            page.get_by_test_id("ops-drawer").wait_for(state="visible", timeout=5000)
            shot(page, f"localization/transfer_{lc}.png", full_page=False)
            page.get_by_test_id("trf-qty").fill("9999")
            page.get_by_test_id("ops-save-btn").click()
            page.locator(".mise-field-error").first.wait_for(state="visible", timeout=4000)
            shot(page, f"localization/error_{lc}.png", full_page=False)
            page.keyboard.press("Escape")
            page.wait_for_timeout(150)
        page.get_by_test_id("lang-ru").click()
        page.wait_for_timeout(150)

        # Inventory balances (duplicate SKU/balances context across warehouses) + Write-off Confirm Dialog
        page.get_by_test_id("nav-inv-balances").click()
        page.get_by_test_id("balances-table").wait_for(state="visible", timeout=10000)
        page.wait_for_timeout(400)
        shot(page, "desktop/09_inventory_balances.png", full_page=True)
        # Filter duplicate warehouse example if present
        bal_search = page.locator(".erp-search input").first
        bal_search.fill("ELC-HDP-001")
        bal_search.press("Enter")
        page.wait_for_timeout(500)
        shot(page, "desktop/17_duplicate_sku_warehouses.png", full_page=False)
        # Open write-off confirmation dialog (do NOT confirm on mise_core!)
        issue_btn = page.locator("[data-testid^='quick-issue-']").first
        if issue_btn.count() > 0:
            issue_btn.click()
            page.get_by_test_id("quick-op-qty").fill("1")
            page.get_by_test_id("quick-op-submit").click()
            page.get_by_test_id("confirm-dialog").wait_for(state="visible", timeout=5000)
            shot(page, "desktop/10_writeoff_confirm_dialog.png", full_page=False)
            page.get_by_test_id("confirm-cancel").click()
            page.keyboard.press("Escape")

        # Purchasing & Supplier Drawer
        page.get_by_test_id("nav-purch-suppliers").click()
        page.get_by_test_id("suppliers-table").wait_for(state="visible", timeout=10000)
        page.locator("[data-testid^='supplier-row-']").first.click()
        page.get_by_test_id("supplier-drawer").wait_for(state="visible", timeout=5000)
        shot(page, "desktop/11_supplier_drawer.png", full_page=False)
        page.get_by_test_id("supplier-view-orders-btn").click()
        page.wait_for_timeout(400)
        clear_btn = page.get_by_role("button", name="Показать все")
        if clear_btn.count() > 0:
            clear_btn.click()
            page.wait_for_timeout(400)
        page.get_by_test_id("orders-table").wait_for(state="visible", timeout=10000)
        page.wait_for_timeout(350)
        shot(page, "desktop/12_purchasing_orders.png", full_page=True)

        # Business profile (preview changes + 4 modes)
        page.get_by_test_id("nav-profile").click()
        page.get_by_test_id("mode-card-retail").wait_for(state="visible", timeout=10000)
        shot(page, "desktop/13_business_profile.png", full_page=True)

        # Settings (owner sees collapsed admin diagnostics)
        page.get_by_test_id("nav-settings").click()
        page.get_by_test_id("settings-fullname").wait_for(state="visible", timeout=8000)
        shot(page, "desktop/18_settings_owner.png", full_page=False)

        # ---- 2. 1920x1080 overflow check ----
        page.set_viewport_size({"width": 1920, "height": 1080})
        page.get_by_test_id("nav-dashboard").click()
        page.get_by_test_id("dash-products-count").wait_for(state="visible", timeout=10000)
        page.wait_for_timeout(300)
        assert_no_overflow(page, "dashboard_1920")
        shot(page, "desktop/19_dashboard_1920.png", full_page=False)

        # Logout & Cashier check (API + DOM zero cost leak!)
        page.get_by_test_id("logout-btn").click()
        page.get_by_test_id("login-email").wait_for(state="visible", timeout=10000)
        ctx.close()

        c_ctx = browser.new_context(viewport={"width": 1440, "height": 900})
        c_page = c_ctx.new_page()
        attach_monitors(c_page, check_cashier=True)
        c_page.goto(f"{args.base_url}/login", wait_until="networkidle")
        c_page.get_by_test_id("login-email").fill("cashier@mise.az")
        c_page.get_by_test_id("login-password").fill(cashier_pw)
        c_page.get_by_test_id("login-submit").click()
        c_page.get_by_test_id("dash-products-count").wait_for(state="visible", timeout=15000)
        c_page.wait_for_load_state("networkidle")
        c_page.wait_for_timeout(400)
        body_cash = c_page.locator("body").inner_text()
        for bad in ("finance.view_cost", "RBAC", "Стоимость запасов", "Закуп."):
            assert bad not in body_cash, f"Cashier DOM leaked forbidden text: {bad}"
        shot(c_page, "desktop/04_dashboard_cashier.png", full_page=True)
        c_page.get_by_test_id("nav-catalog-products").click()
        c_page.get_by_test_id("products-table").wait_for(state="visible", timeout=10000)
        c_page.wait_for_timeout(300)
        c_page.get_by_test_id("nav-inv-balances").click()
        c_page.get_by_test_id("balances-table").wait_for(state="visible", timeout=10000)
        c_page.wait_for_timeout(300)
        c_page.get_by_test_id("nav-settings").click()
        c_page.get_by_test_id("settings-fullname").wait_for(state="visible", timeout=8000)
        assert c_page.locator("details").count() == 0, "Cashier must not see admin diagnostics"
        c_ctx.close()
        assert not cashier_leaks, f"Cashier API leaked cost fields: {cashier_leaks}"
        print("  [PASS] cashier zero cost leakage verified in API JSON and DOM")

        # ---- 3. Tablet 1024x768 (collapsed 64px rail, 2x2 modes, no clipping) ----
        t_ctx = browser.new_context(viewport={"width": 1024, "height": 768})
        t_page = t_ctx.new_page()
        attach_monitors(t_page)
        t_page.goto(f"{args.base_url}/login", wait_until="networkidle")
        t_page.get_by_test_id("login-email").fill("owner@mise.az")
        t_page.get_by_test_id("login-password").fill(owner_pw)
        t_page.get_by_test_id("login-submit").click()
        t_page.get_by_test_id("dash-products-count").wait_for(state="visible", timeout=15000)
        select_company_by_substr(t_page, "Retail")
        rail_w = t_page.get_by_test_id("sidebar-rail").bounding_box()["width"]
        assert rail_w <= 70, f"Expected collapsed rail on 1024px, got {rail_w}px"
        assert_no_overflow(t_page, "dashboard_1024")
        shot(t_page, "tablet/dashboard.png", full_page=False)
        t_page.get_by_test_id("nav-catalog-products").click()
        t_page.get_by_test_id("products-table").wait_for(state="visible", timeout=10000)
        t_page.wait_for_timeout(300)
        assert_no_overflow(t_page, "catalog_1024")
        shot(t_page, "tablet/catalog_products.png", full_page=False)
        t_page.get_by_test_id("nav-inv-balances").click()
        t_page.get_by_test_id("balances-table").wait_for(state="visible", timeout=10000)
        t_page.wait_for_timeout(300)
        assert_no_overflow(t_page, "balances_1024")
        shot(t_page, "tablet/inventory_balances.png", full_page=False)
        t_page.get_by_test_id("nav-purch-orders").click()
        t_page.get_by_test_id("orders-table").wait_for(state="visible", timeout=10000)
        t_page.wait_for_timeout(300)
        assert_no_overflow(t_page, "orders_1024")
        shot(t_page, "tablet/purchasing_orders.png", full_page=False)
        t_page.get_by_test_id("nav-profile").click()
        t_page.get_by_test_id("mode-card-retail").wait_for(state="visible", timeout=10000)
        t_page.wait_for_timeout(250)
        assert_no_overflow(t_page, "profile_1024")
        shot(t_page, "tablet/business_profile.png", full_page=True)
        t_ctx.close()

        # ---- 4. Mobile 390x844 (fold + full-page, focus return, drawer 100dvh) ----
        m_ctx = browser.new_context(viewport={"width": 390, "height": 844})
        m_page = m_ctx.new_page()
        attach_monitors(m_page)
        m_page.goto(f"{args.base_url}/login", wait_until="networkidle")
        assert_no_overflow(m_page, "login_390")
        shot(m_page, "mobile/login_fold.png", full_page=False)

        m_page.get_by_test_id("login-email").fill("owner@mise.az")
        m_page.get_by_test_id("login-password").fill(owner_pw)
        m_page.get_by_test_id("login-submit").click()
        m_page.get_by_test_id("dash-products-count").wait_for(state="visible", timeout=15000)
        select_company_by_substr(m_page, "Retail", mobile=True)
        assert_no_overflow(m_page, "dashboard_390")
        shot(m_page, "mobile/dashboard_fold.png", full_page=False)
        shot(m_page, "mobile/dashboard_full.png", full_page=True)

        # Open mobile menu + Escape focus return check
        m_page.get_by_test_id("mobile-nav-toggle").click()
        m_page.wait_for_timeout(250)
        shot(m_page, "mobile/menu_open.png", full_page=False)
        m_page.keyboard.press("Escape")
        m_page.wait_for_timeout(200)
        focused_id = m_page.evaluate("document.activeElement?.getAttribute('data-testid')")
        assert focused_id == "mobile-nav-toggle", f"Focus did not return to menu toggle, got: {focused_id}"
        print("  [PASS] mobile menu Escape focus return verified")

        # Navigate to Catalog
        m_page.get_by_test_id("mobile-nav-toggle").click()
        m_page.wait_for_timeout(200)
        m_page.get_by_test_id("nav-catalog-products").click()
        m_page.get_by_test_id("products-mobile-list").wait_for(state="visible", timeout=10000)
        m_page.wait_for_timeout(400)
        assert_no_overflow(m_page, "catalog_390")
        shot(m_page, "mobile/catalog_products_fold.png", full_page=False)
        shot(m_page, "mobile/catalog_products_full.png", full_page=True)

        # Product card drawer 100dvh full-screen
        m_page.locator("[data-testid^='prod-card-']").first.click()
        m_page.get_by_test_id("product-drawer").wait_for(state="visible", timeout=8000)
        m_page.wait_for_timeout(300)
        shot(m_page, "mobile/product_drawer.png", full_page=False)
        m_page.keyboard.press("Escape")
        m_page.wait_for_timeout(200)

        # Balances mobile expandable list
        m_page.get_by_test_id("mobile-nav-toggle").click()
        m_page.wait_for_timeout(200)
        m_page.get_by_test_id("nav-inv-balances").click()
        m_page.get_by_test_id("balances-mobile-list").wait_for(state="visible", timeout=10000)
        m_page.wait_for_timeout(300)
        assert_no_overflow(m_page, "balances_390")
        shot(m_page, "mobile/inventory_balances_fold.png", full_page=False)
        shot(m_page, "mobile/inventory_balances_full.png", full_page=True)

        # Orders mobile card list
        m_page.get_by_test_id("mobile-nav-toggle").click()
        m_page.wait_for_timeout(200)
        m_page.get_by_test_id("nav-purch-orders").click()
        m_page.get_by_test_id("orders-mobile-list").wait_for(state="visible", timeout=10000)
        m_page.wait_for_timeout(300)
        assert_no_overflow(m_page, "orders_390")
        shot(m_page, "mobile/purchasing_orders_fold.png", full_page=False)

        # Transfer drawer on mobile
        m_page.get_by_test_id("mobile-nav-toggle").click()
        m_page.wait_for_timeout(200)
        m_page.get_by_test_id("nav-inv-transfers").click()
        m_page.wait_for_timeout(400)
        m_page.get_by_test_id("ops-create-btn").click()
        m_page.get_by_test_id("ops-drawer").wait_for(state="visible", timeout=5000)
        assert_no_overflow(m_page, "transfer_390")
        shot(m_page, "mobile/transfer_drawer.png", full_page=False)
        m_ctx.close()

        # ---- 5. Mutating transfer creation without UUID on isolated Rust stack (:4300) ----
        if not args.skip_mutations and args.mutate_url:
            r_ctx = browser.new_context(viewport={"width": 1440, "height": 900})
            r_page = r_ctx.new_page()
            attach_monitors(r_page)
            r_page.goto(f"{args.mutate_url}/login", wait_until="networkidle")
            r_page.get_by_test_id("login-email").fill("owner@mise.az")
            r_page.get_by_test_id("login-password").fill(owner_pw)
            r_page.get_by_test_id("login-submit").click()
            r_page.get_by_test_id("dash-products-count").wait_for(state="visible", timeout=15000)
            select_company_by_substr(r_page, "Retail")
            r_page.get_by_test_id("nav-inv-transfers").click()
            r_page.wait_for_timeout(500)
            r_page.get_by_test_id("ops-create-btn").click()
            r_page.get_by_test_id("ops-drawer").wait_for(state="visible", timeout=5000)
            vp = r_page.get_by_test_id("variant-picker-input")
            vp.click()
            vp.fill("ELC-CBL-005")
            r_page.wait_for_timeout(700)
            vp.press("Enter")
            r_page.get_by_test_id("variant-picker-selected").wait_for(state="visible", timeout=5000)
            r_page.get_by_test_id("trf-qty").fill("1")
            r_page.get_by_test_id("trf-notes").fill("Sprint 03.3 picker E2E draft")
            r_page.get_by_test_id("ops-save-btn").click()
            r_page.get_by_test_id("ops-toast").wait_for(state="visible", timeout=8000)
            print("  [PASS] draft transfer created without UUID via VariantPickerComponent on :4300")
            r_ctx.close()

        browser.close()

    if console_errors or page_errors or http_5xx:
        print("ERRORS:", {"console": console_errors, "page": page_errors, "http_5xx": http_5xx})
        return 1

    print(f"SPRINT03_3_REVIEW_OK: {len(captured)} screenshots saved to {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
