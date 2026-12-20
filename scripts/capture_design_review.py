#!/usr/bin/env python3
"""Capture comprehensive multi-viewport UI/UX design review package for Mise Sprint 03.

Captures real rendered screenshots only (never fabricates unimplemented screens).
Read-only / non-mutating: opens create/edit drawers and triggers validation errors without altering DB state.
"""

from __future__ import annotations

import json
import os
import sys
import time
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


def _settle(page, ms: int = 500) -> None:
    try:
        page.wait_for_load_state("networkidle", timeout=8000)
    except Exception:
        pass
    page.evaluate("() => document.fonts ? document.fonts.ready : Promise.resolve()")
    page.mouse.move(0, 0)
    page.wait_for_timeout(ms)


def _shot(page, out_path: Path, *, full_page: bool = True, clip: dict | None = None, captured: list[dict] = None, meta: dict = None) -> None:
    out_path.parent.mkdir(parents=True, exist_ok=True)
    kwargs: dict = {"path": str(out_path), "full_page": full_page, "animations": "allow"}
    if clip is not None:
        kwargs["clip"] = clip
        kwargs["full_page"] = False
    page.screenshot(**kwargs)
    if captured is not None:
        captured.append({"file": str(out_path.relative_to(out_path.parent.parent)).replace("\\", "/"), **(meta or {})})


def _login(page, base_url: str, email: str, password: str) -> None:
    page.goto(f"{base_url}/login", wait_until="networkidle")
    page.get_by_test_id("login-email").fill(email)
    page.get_by_test_id("login-password").fill(password)
    page.get_by_test_id("login-submit").click()
    page.get_by_test_id("nav-dashboard").wait_for(state="visible", timeout=15000)
    _settle(page, 600)


def _logout(page) -> None:
    page.get_by_test_id("logout-btn").click()
    page.get_by_test_id("login-email").wait_for(state="visible", timeout=10000)
    _settle(page, 300)


def _select_company(page, substr: str) -> None:
    sel = page.get_by_test_id("company-selector")
    opts = sel.locator("option").all_inner_texts()
    for idx, txt in enumerate(opts):
        if substr.lower() in txt.lower():
            val = sel.locator("option").nth(idx).get_attribute("value")
            if val:
                sel.select_option(val)
                _settle(page, 600)
            return


def _select_branch(page, substr: str) -> None:
    sel = page.get_by_test_id("branch-selector")
    opts = sel.locator("option").all_inner_texts()
    for idx, txt in enumerate(opts):
        if substr.lower() in txt.lower():
            val = sel.locator("option").nth(idx).get_attribute("value")
            if val:
                sel.select_option(val)
                _settle(page, 600)
            return


def _close_drawer_if_open(page) -> None:
    head_close = page.locator(".erp-drawer-head button")
    if head_close.count() > 0:
        head_close.first.click()
        page.wait_for_timeout(200)
    elif page.locator(".erp-drawer-backdrop").count() > 0:
        page.locator(".erp-drawer-backdrop").click(position={"x": 4, "y": 4})
        page.wait_for_timeout(200)


def main() -> int:
    repo_root = Path(__file__).resolve().parent.parent
    base_url = os.environ.get("MISE_BASE_URL", "http://127.0.0.1:4200")
    out_root = repo_root / "docs" / "design-review" / "sprint03"
    d_desk = out_root / "desktop"
    d_lap = out_root / "laptop"
    d_tab = out_root / "tablet"
    d_mob = out_root / "mobile"
    d_loc = out_root / "localization"

    env_vals = {**_load_env(repo_root / ".env"), **os.environ}
    owner_pw = env_vals["MISE_DEMO_OWNER_PASSWORD"]
    manager_pw = env_vals["MISE_DEMO_MANAGER_PASSWORD"]
    cashier_pw = env_vals["MISE_DEMO_CASHIER_PASSWORD"]
    accountant_pw = env_vals.get("MISE_DEMO_ACCOUNTANT_PASSWORD") or manager_pw

    captured: list[dict] = []
    missing: list[str] = [
        "38. Supplier details drawer (not implemented yet — directory table only)",
        "47. Confirmation dialogs (no modal confirm dialogs implemented yet)",
        "49. Collapsed sidebar (sidebar is fixed-width / stacked on mobile; collapse toggle not implemented yet)",
    ]

    with sync_playwright() as p:
        launch_kwargs: dict = {"headless": True}
        if Path(CHROME_PATH).exists():
            launch_kwargs["executable_path"] = CHROME_PATH
        browser = p.chromium.launch(**launch_kwargs)

        # ================== 1. DESKTOP (1920x1080) ==================
        ctx = browser.new_context(viewport={"width": 1920, "height": 1080})
        page = ctx.new_page()

        # 01. Login
        page.goto(f"{base_url}/login", wait_until="networkidle")
        _settle(page, 600)
        _shot(page, d_desk / "01_login.png", full_page=False, captured=captured, meta={"screen": "01. Login", "viewport": "1920x1080", "lang": "ru"})

        # 02. Login validation error
        page.get_by_test_id("login-email").fill("wrong@mise.az")
        page.get_by_test_id("login-password").fill("invalid-password-check")
        page.get_by_test_id("login-submit").click()
        page.get_by_test_id("login-error").wait_for(state="visible", timeout=8000)
        _settle(page, 300)
        _shot(page, d_desk / "02_login_validation_error.png", full_page=False, captured=captured, meta={"screen": "02. Login validation errors", "viewport": "1920x1080", "lang": "ru"})

        # Login as Owner
        _login(page, base_url, "owner@mise.az", owner_pw)
        _select_company(page, "Retail")
        _select_branch(page, "Флагманский")

        # 03. Owner dashboard
        page.get_by_test_id("dash-products-count").wait_for(state="visible", timeout=10000)
        _settle(page, 600)
        _shot(page, d_desk / "03_dashboard_owner.png", captured=captured, meta={"screen": "03. Owner dashboard", "viewport": "1920x1080", "lang": "ru"})

        # 48. Expanded sidebar (viewport shot showing full sticky sidebar + footer)
        _shot(page, d_desk / "48_expanded_sidebar.png", full_page=False, captured=captured, meta={"screen": "48. Expanded sidebar", "viewport": "1920x1080", "lang": "ru"})

        # 07. Company selector focus/state + 08. Branch selector + 09. Language selector (top bar)
        page.get_by_test_id("company-selector").focus()
        page.wait_for_timeout(150)
        _shot(page, d_desk / "07_company_selector.png", full_page=False, clip={"x": 200, "y": 0, "width": 1720, "height": 180}, captured=captured, meta={"screen": "07. Company selector (topbar state)", "viewport": "1920x1080", "lang": "ru"})

        page.get_by_test_id("branch-selector").focus()
        page.wait_for_timeout(150)
        _shot(page, d_desk / "08_branch_selector.png", full_page=False, clip={"x": 200, "y": 0, "width": 1720, "height": 180}, captured=captured, meta={"screen": "08. Branch selector (topbar state)", "viewport": "1920x1080", "lang": "ru"})

        page.get_by_test_id("lang-az").click()
        _settle(page, 350)
        _shot(page, d_desk / "09_language_selector_az.png", full_page=False, clip={"x": 1200, "y": 0, "width": 720, "height": 160}, captured=captured, meta={"screen": "09. Language selector", "viewport": "1920x1080", "lang": "az"})
        page.get_by_test_id("lang-ru").click()
        _settle(page, 350)

        # 46. Dropdown menus (native select focused state note)
        _shot(page, d_desk / "46_topbar_selectors.png", full_page=False, clip={"x": 200, "y": 0, "width": 1720, "height": 120}, captured=captured, meta={"screen": "46. Dropdown menus (native select controls)", "viewport": "1920x1080", "lang": "ru"})

        # 10. Organization
        page.get_by_test_id("nav-organization").click()
        _settle(page, 500)
        _shot(page, d_desk / "10_organization.png", captured=captured, meta={"screen": "10. Organization", "viewport": "1920x1080", "lang": "ru"})

        # 11. Business Profile + 12. Mode selector + 13. Industry templates + 14. Dynamic category form
        page.get_by_test_id("nav-profile").click()
        _settle(page, 600)
        _shot(page, d_desk / "11_business_profile.png", captured=captured, meta={"screen": "11. Business Profile", "viewport": "1920x1080", "lang": "ru"})
        _shot(page, d_desk / "12_business_mode_selector.png", full_page=False, captured=captured, meta={"screen": "12. Business mode selector", "viewport": "1920x1080", "lang": "ru"})
        if page.locator("text=11").count() > 0 or page.locator(".template-grid").count() > 0:
            page.locator(".template-grid").first.scroll_into_view_if_needed() if page.locator(".template-grid").count() else None
        _shot(page, d_desk / "13_industry_templates.png", full_page=False, captured=captured, meta={"screen": "13. Industry templates", "viewport": "1920x1080", "lang": "ru"})
        page.evaluate("() => window.scrollTo(0, document.body.scrollHeight)")
        page.wait_for_timeout(300)
        _shot(page, d_desk / "14_dynamic_category_creation.png", full_page=False, captured=captured, meta={"screen": "14. Dynamic category creation", "viewport": "1920x1080", "lang": "ru"})

        # 15. User Settings
        page.get_by_test_id("nav-settings").click()
        _settle(page, 500)
        _shot(page, d_desk / "15_user_settings.png", captured=captured, meta={"screen": "15. User Settings", "viewport": "1920x1080", "lang": "ru"})

        # 44. Loading state (real Angular skeleton via delayed route)
        def _delay_products(route):
            time.sleep(1.5)
            route.continue_()
        page.route("**/api/v1/catalog/products/**", _delay_products)
        page.get_by_test_id("nav-catalog-products").click()
        page.wait_for_timeout(350)
        _shot(page, d_desk / "44_loading_state_skeleton.png", full_page=False, captured=captured, meta={"screen": "44. Loading state (real skeleton)", "viewport": "1920x1080", "lang": "ru"})
        page.unroute("**/api/v1/catalog/products/**", _delay_products)

        # 16. Products list
        page.get_by_test_id("products-table").wait_for(state="visible", timeout=15000)
        _settle(page, 500)
        _shot(page, d_desk / "16_catalog_products.png", captured=captured, meta={"screen": "16. Products list", "viewport": "1920x1080", "lang": "ru"})

        # 17. Product creation drawer (not submitted)
        page.get_by_test_id("btn-new-product").click()
        page.get_by_test_id("product-drawer").wait_for(state="visible", timeout=8000)
        _settle(page, 300)
        _shot(page, d_desk / "17_product_creation.png", full_page=False, captured=captured, meta={"screen": "17. Product creation drawer", "viewport": "1920x1080", "lang": "ru"})

        # 45. Validation error (attempt saving empty product)
        page.get_by_test_id("prod-form-save").click()
        _settle(page, 500)
        _shot(page, d_desk / "45_validation_errors.png", full_page=False, captured=captured, meta={"screen": "45. Validation errors (empty product save)", "viewport": "1920x1080", "lang": "ru"})
        _close_drawer_if_open(page)

        # 26. Product search & filters + 43. Empty state
        page.get_by_test_id("catalog-search").fill("NO-SUCH-SKU-99999")
        _settle(page, 700)
        _shot(page, d_desk / "43_empty_state.png", full_page=False, captured=captured, meta={"screen": "43. Empty state", "viewport": "1920x1080", "lang": "ru"})

        page.get_by_test_id("catalog-search").fill("ELC-HDP-001")
        _settle(page, 700)
        _shot(page, d_desk / "26_product_search_filters.png", full_page=False, captured=captured, meta={"screen": "26. Product search and filters", "viewport": "1920x1080", "lang": "ru"})

        # 18. Product editing drawer + 19. Variants + 21. Barcodes
        page.get_by_test_id("prod-row-ELC-HDP-001").click()
        page.get_by_test_id("product-drawer").wait_for(state="visible", timeout=8000)
        _settle(page, 400)
        _shot(page, d_desk / "18_product_editing_drawer.png", full_page=False, captured=captured, meta={"screen": "18. Product editing drawer", "viewport": "1920x1080", "lang": "ru"})
        page.locator(".erp-drawer-body").evaluate("el => el.scrollTop = el.scrollHeight")
        page.wait_for_timeout(300)
        _shot(page, d_desk / "19_product_variants_and_21_barcodes.png", full_page=False, captured=captured, meta={"screen": "19/21. Product variants & barcodes", "viewport": "1920x1080", "lang": "ru"})
        _close_drawer_if_open(page)
        page.get_by_test_id("catalog-search").fill("")

        # 20. Attributes, 22. Categories, 23. Brands, 24. UoMs, 25. Price lists
        page.get_by_test_id("nav-catalog-categories").click()
        _settle(page, 400)
        _shot(page, d_desk / "22_categories.png", captured=captured, meta={"screen": "22. Categories", "viewport": "1920x1080", "lang": "ru"})

        page.get_by_test_id("nav-catalog-attributes").click()
        _settle(page, 400)
        _shot(page, d_desk / "20_product_attributes.png", captured=captured, meta={"screen": "20. Product attributes", "viewport": "1920x1080", "lang": "ru"})

        page.get_by_test_id("nav-catalog-brands").click()
        _settle(page, 400)
        _shot(page, d_desk / "23_brands.png", captured=captured, meta={"screen": "23. Brands", "viewport": "1920x1080", "lang": "ru"})

        page.get_by_test_id("nav-catalog-uoms").click()
        _settle(page, 400)
        _shot(page, d_desk / "24_units_of_measure.png", captured=captured, meta={"screen": "24. Units of measure", "viewport": "1920x1080", "lang": "ru"})

        page.get_by_test_id("nav-catalog-pricelists").click()
        _settle(page, 400)
        if page.locator("[data-testid='pricelists-table'] tbody tr").count() > 0:
            page.locator("[data-testid='pricelists-table'] tbody tr").first.click()
            _settle(page, 300)
        _shot(page, d_desk / "25_price_lists.png", captured=captured, meta={"screen": "25. Price lists", "viewport": "1920x1080", "lang": "ru"})

        # 27. Stock balances, 28. FIFO batches, 29. Reservations
        page.get_by_test_id("nav-inv-balances").click()
        page.get_by_test_id("balances-table").wait_for(state="visible", timeout=10000)
        _settle(page, 500)
        _shot(page, d_desk / "27_stock_balances.png", captured=captured, meta={"screen": "27. Stock balances", "viewport": "1920x1080", "lang": "ru"})

        page.locator(".erp-tab").nth(1).click()
        page.get_by_test_id("batches-table").wait_for(state="visible", timeout=10000)
        _settle(page, 400)
        _shot(page, d_desk / "28_fifo_batches.png", captured=captured, meta={"screen": "28. FIFO batches", "viewport": "1920x1080", "lang": "ru"})

        page.locator(".erp-tab").nth(2).click()
        page.get_by_test_id("reservations-table").wait_for(state="visible", timeout=10000)
        _settle(page, 400)
        _shot(page, d_desk / "29_reservations.png", captured=captured, meta={"screen": "29. Reservations", "viewport": "1920x1080", "lang": "ru"})

        # 30. Stock movements, 31. Goods receipts
        page.get_by_test_id("nav-inv-movements").click()
        page.get_by_test_id("movements-table").wait_for(state="visible", timeout=10000)
        _settle(page, 400)
        _shot(page, d_desk / "30_stock_movements.png", captured=captured, meta={"screen": "30. Stock movements", "viewport": "1920x1080", "lang": "ru"})

        page.get_by_test_id("nav-inv-receipts").click()
        page.get_by_test_id("receipts-table").wait_for(state="visible", timeout=10000)
        _settle(page, 400)
        _shot(page, d_desk / "31_goods_receipts.png", captured=captured, meta={"screen": "31. Goods receipts", "viewport": "1920x1080", "lang": "ru"})

        # 32. Transfers + 33. Transfer creation drawer
        page.get_by_test_id("nav-inv-transfers").click()
        page.get_by_test_id("transfers-table").wait_for(state="visible", timeout=10000)
        _settle(page, 400)
        _shot(page, d_desk / "32_transfers.png", captured=captured, meta={"screen": "32. Transfers", "viewport": "1920x1080", "lang": "ru"})
        page.locator(".erp-header button").click()
        _settle(page, 300)
        _shot(page, d_desk / "33_transfer_creation.png", full_page=False, captured=captured, meta={"screen": "33. Transfer creation", "viewport": "1920x1080", "lang": "ru"})
        _close_drawer_if_open(page)

        # 34. Adjustments
        page.get_by_test_id("nav-inv-adjustments").click()
        page.get_by_test_id("adjustments-table").wait_for(state="visible", timeout=10000)
        _settle(page, 400)
        _shot(page, d_desk / "34_adjustments.png", captured=captured, meta={"screen": "34. Adjustments", "viewport": "1920x1080", "lang": "ru"})

        # 35. Inventory counts + 36. Inventory count creation drawer
        page.get_by_test_id("nav-inv-counts").click()
        page.get_by_test_id("counts-table").wait_for(state="visible", timeout=10000)
        _settle(page, 400)
        _shot(page, d_desk / "35_inventory_counts.png", captured=captured, meta={"screen": "35. Inventory counts", "viewport": "1920x1080", "lang": "ru"})
        page.locator(".erp-header button").click()
        _settle(page, 300)
        _shot(page, d_desk / "36_inventory_count_creation.png", full_page=False, captured=captured, meta={"screen": "36. Inventory count creation", "viewport": "1920x1080", "lang": "ru"})
        _close_drawer_if_open(page)

        # 37. Suppliers
        page.get_by_test_id("nav-purch-suppliers").click()
        page.get_by_test_id("suppliers-table").wait_for(state="visible", timeout=10000)
        _settle(page, 400)
        _shot(page, d_desk / "37_suppliers.png", captured=captured, meta={"screen": "37. Suppliers", "viewport": "1920x1080", "lang": "ru"})

        # 39. Purchase orders + 40. PO creation drawer + 41. Partial receipt (on RET-TIRE PO-TIRE-001!)
        page.get_by_test_id("nav-purch-orders").click()
        page.get_by_test_id("orders-table").wait_for(state="visible", timeout=10000)
        _settle(page, 400)
        _shot(page, d_desk / "39_purchase_orders.png", captured=captured, meta={"screen": "39. Purchase orders", "viewport": "1920x1080", "lang": "ru"})
        page.locator(".erp-header button").click()
        _settle(page, 300)
        _shot(page, d_desk / "40_purchase_order_creation.png", full_page=False, captured=captured, meta={"screen": "40. Purchase order creation", "viewport": "1920x1080", "lang": "ru"})
        _close_drawer_if_open(page)

        _select_branch(page, "Шинный")
        _settle(page, 500)
        if page.locator("[data-testid='orders-table'] button").count() > 0:
            page.locator("[data-testid='orders-table'] button").first.click()
            _settle(page, 300)
        _shot(page, d_desk / "41_partial_receipt.png", full_page=False, captured=captured, meta={"screen": "41. Partial receipt (PO-TIRE-001)", "viewport": "1920x1080", "lang": "ru"})
        _close_drawer_if_open(page)
        _select_branch(page, "Флагманский")

        # 42. Purchase history
        page.get_by_test_id("nav-purch-history").click()
        page.get_by_test_id("price-history-table").wait_for(state="visible", timeout=10000)
        _settle(page, 400)
        _shot(page, d_desk / "42_purchase_history.png", captured=captured, meta={"screen": "42. Purchase history", "viewport": "1920x1080", "lang": "ru"})

        # ================== LOCALIZATION (AZ & EN on 1440x900) ==================
        page.set_viewport_size({"width": 1440, "height": 900})
        for lang_code in ("az", "en"):
            page.get_by_test_id(f"lang-{lang_code}").click()
            page.get_by_test_id("nav-dashboard").click()
            _settle(page, 500)
            _shot(page, d_loc / f"dashboard_{lang_code}.png", captured=captured, meta={"screen": f"Dashboard ({lang_code.upper()})", "viewport": "1440x900", "lang": lang_code})
            page.get_by_test_id("nav-catalog-products").click()
            _settle(page, 450)
            _shot(page, d_loc / f"catalog_products_{lang_code}.png", captured=captured, meta={"screen": f"Catalog ({lang_code.upper()})", "viewport": "1440x900", "lang": lang_code})
            page.get_by_test_id("nav-inv-balances").click()
            _settle(page, 450)
            _shot(page, d_loc / f"inventory_balances_{lang_code}.png", captured=captured, meta={"screen": f"Inventory ({lang_code.upper()})", "viewport": "1440x900", "lang": lang_code})
        page.get_by_test_id("lang-ru").click()
        _settle(page, 300)

        # ================== ROLE DASHBOARDS (Desktop 1920x1080) ==================
        page.set_viewport_size({"width": 1920, "height": 1080})
        _logout(page)

        # 04. Manager dashboard
        _login(page, base_url, "manager@mise.az", manager_pw)
        _settle(page, 600)
        _shot(page, d_desk / "04_dashboard_manager.png", captured=captured, meta={"screen": "04. Manager dashboard", "viewport": "1920x1080", "lang": "ru"})
        _logout(page)

        # 05. Cashier dashboard
        _login(page, base_url, "cashier@mise.az", cashier_pw)
        _settle(page, 600)
        _shot(page, d_desk / "05_dashboard_cashier.png", captured=captured, meta={"screen": "05. Cashier dashboard", "viewport": "1920x1080", "lang": "ru"})
        _logout(page)

        # 06. Accountant dashboard
        _login(page, base_url, "accountant@mise.az", accountant_pw)
        _select_company(page, "Retail")
        _select_branch(page, "Флагманский")
        _settle(page, 600)
        _shot(page, d_desk / "06_dashboard_accountant.png", captured=captured, meta={"screen": "06. Accountant dashboard", "viewport": "1920x1080", "lang": "az/ru"})
        ctx.close()

        # ================== MULTI-VIEWPORT (Laptop / Tablet / Mobile) ==================
        for label, w, h, target in (
            ("laptop", 1440, 900, d_lap),
            ("tablet", 1024, 768, d_tab),
            ("mobile", 390, 844, d_mob),
        ):
            vctx = browser.new_context(viewport={"width": w, "height": h})
            vp = vctx.new_page()
            _login(vp, base_url, "owner@mise.az", owner_pw)
            _select_company(vp, "Retail")
            _select_branch(vp, "Флагманский")
            vp.get_by_test_id("lang-ru").click()
            _settle(vp, 500)

            _shot(vp, target / "dashboard.png", captured=captured, meta={"screen": f"Dashboard ({label})", "viewport": f"{w}x{h}", "lang": "ru"})
            vp.get_by_test_id("nav-catalog-products").click()
            _settle(vp, 500)
            _shot(vp, target / "catalog_products.png", captured=captured, meta={"screen": f"Catalog ({label})", "viewport": f"{w}x{h}", "lang": "ru"})

            vp.get_by_test_id("catalog-search").fill("ELC-HDP-001")
            _settle(vp, 650)
            if vp.get_by_test_id("prod-row-ELC-HDP-001").count() > 0:
                vp.get_by_test_id("prod-row-ELC-HDP-001").click()
                vp.get_by_test_id("product-drawer").wait_for(state="visible", timeout=8000)
                _settle(vp, 400)
                _shot(vp, target / "product_card_drawer.png", full_page=False, captured=captured, meta={"screen": f"Product Drawer ({label})", "viewport": f"{w}x{h}", "lang": "ru"})
                _close_drawer_if_open(vp)
            vp.get_by_test_id("catalog-search").fill("")

            vp.get_by_test_id("nav-inv-balances").click()
            _settle(vp, 500)
            _shot(vp, target / "inventory_balances.png", captured=captured, meta={"screen": f"Inventory ({label})", "viewport": f"{w}x{h}", "lang": "ru"})

            vp.get_by_test_id("nav-purch-orders").click()
            _settle(vp, 500)
            _shot(vp, target / "purchasing_orders.png", captured=captured, meta={"screen": f"Purchasing ({label})", "viewport": f"{w}x{h}", "lang": "ru"})

            vp.get_by_test_id("nav-profile").click()
            _settle(vp, 500)
            _shot(vp, target / "navigation_and_profile.png", full_page=False, captured=captured, meta={"screen": f"Navigation ({label})", "viewport": f"{w}x{h}", "lang": "ru"})
            vctx.close()

        browser.close()

    manifest = {
        "captured_count": len(captured),
        "missing_unimplemented": missing,
        "screenshots": captured,
    }
    (out_root / "manifest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"DESIGN_REVIEW_CAPTURE_OK: captured={len(captured)}, missing={len(missing)}, out={out_root}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
