#!/usr/bin/env python3
"""Sprint 03.4 Playwright E2E + comparable 390/1024/1440 screenshot verification.

Runs against an isolated backend/frontend (recommended: disposable DB).
Tests:
  - Identical company/branch/role/dataset & exact inventory value across 390, 1024, 1440 px
  - VariantPicker max 2 HTTP requests/page (no N+1)
  - >50 variants pagination, two identical product names (no silent Enter), exact barcode
  - Slow old warehouse response does NOT overwrite newer warehouse stock
  - Unavailable stock endpoint shows explicit error + Retry + blocks save until recovered
  - Single-warehouse transfer UX shows explanation + /organization link + disables save
  - Dashboard audit panel states: populated, error+retry, hidden for cashier
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import urllib.error
import urllib.request
import uuid
from decimal import Decimal, ROUND_HALF_UP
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


def _api(base: str, method: str, path: str, token: str | None = None, body: dict | None = None):
    headers = {"Accept": "application/json"}
    data = None
    if body is not None:
        headers["Content-Type"] = "application/json"
        data = json.dumps(body).encode("utf-8")
    if token:
        headers["Authorization"] = f"Bearer {token}"
    req = urllib.request.Request(f"{base.rstrip('/')}{path}", data=data, headers=headers, method=method)
    with urllib.request.urlopen(req, timeout=20) as resp:
        raw = resp.read().decode("utf-8")
        return json.loads(raw) if raw else None


def _fmt_ru_money(raw: str) -> str:
    d = Decimal(raw).quantize(Decimal("0.01"), rounding=ROUND_HALF_UP)
    s = f"{d:.2f}"
    neg = s.startswith("-")
    abs_s = s[1:] if neg else s
    ip, fp = abs_s.split(".")
    grp = f"{int(ip):,}".replace(",", "\u00A0")
    sign = "−" if neg and d != 0 else ""
    return f"{sign}{grp},{fp}\u00A0₼"


def _seed_picker_fixtures(api_url: str, owner_pw: str) -> dict:
    tok = _api(api_url, "POST", "/api/v1/auth/login/", body={"email": "owner@mise.az", "password": owner_pw})["access"]
    ctx = _api(api_url, "GET", "/api/v1/tenancy/context/", token=tok)
    comp = next(c for c in ctx["companies"] if c["code"] == "MISE-RET")
    b_main = next(b for b in ctx["branches"] if b["code"] == "RET-MAIN")
    wh1, wh2 = b_main["warehouses"][0]["id"], b_main["warehouses"][1]["id"]
    uoms = _api(api_url, "GET", f"/api/v1/catalog/uoms/?company_id={comp['id']}", token=tok)
    pcs = next(u["id"] for u in uoms if u["code"] == "pcs")

    tag = uuid.uuid4().hex[:5].upper()
    # 1. Product with 55 variants (>50 variants pagination check)
    bulk_name = f"MultiVar55 {tag}"
    p55 = _api(api_url, "POST", "/api/v1/catalog/products/", token=tok, body={
        "company": comp["id"], "name": bulk_name, "sku": f"MV55-{tag}",
        "product_type": "goods", "base_uom": pcs,
        "purchase_price": "10.00", "retail_price": "20.00", "min_price": "15.00",
    })
    first_var = p55["variants"][0]["id"]
    for i in range(1, 55):
        _api(api_url, "POST", f"/api/v1/catalog/products/{p55['id']}/variants/", token=tok, body={
            "name": f"V{i:02d}", "sku": f"MV55-{tag}-{i:02d}",
        })
    # Give first variant stock 11 in WH1 and 3 in WH2 for slow-warehouse race check.
    _api(api_url, "POST", "/api/v1/inventory/receive/", token=tok, body={
        "warehouse": wh1, "variant": first_var, "qty": "11", "unit_cost": "10.00",
    })
    _api(api_url, "POST", "/api/v1/inventory/receive/", token=tok, body={
        "warehouse": wh2, "variant": first_var, "qty": "3", "unit_cost": "10.00",
    })

    # 2. Two distinct products with the exact same name (duplicate name check)
    dup_name = f"DupName {tag}"
    dp1 = _api(api_url, "POST", "/api/v1/catalog/products/", token=tok, body={
        "company": comp["id"], "name": dup_name, "sku": f"DUPA-{tag}",
        "product_type": "goods", "base_uom": pcs,
        "purchase_price": "5.00", "retail_price": "12.00", "min_price": "10.00",
    })
    dp2 = _api(api_url, "POST", "/api/v1/catalog/products/", token=tok, body={
        "company": comp["id"], "name": dup_name, "sku": f"DUPB-{tag}",
        "product_type": "goods", "base_uom": pcs,
        "purchase_price": "6.00", "retail_price": "14.00", "min_price": "11.00",
    })
    bc_exact = f"2888{tag}77"
    _api(api_url, "POST", f"/api/v1/catalog/products/{dp2['id']}/barcodes/", token=tok, body={
        "variant": dp2["variants"][0]["id"], "code": bc_exact, "barcode_type": "internal", "is_primary": True,
    })
    return {
        "bulk_name": bulk_name, "first_sku": p55["variants"][0]["sku"], "first_var_id": first_var,
        "dup_name": dup_name, "dup_sku_a": dp1["variants"][0]["sku"], "dup_sku_b": dp2["variants"][0]["sku"],
        "exact_barcode": bc_exact, "wh1": wh1, "wh2": wh2, "b_main_id": b_main["id"],
        "token": tok,
    }


def _select_retail_main(page) -> None:
    comp_sel = page.get_by_test_id("company-selector")
    opts = comp_sel.locator("option").all_inner_texts()
    for idx, txt in enumerate(opts):
        if "Retail" in txt:
            val = comp_sel.locator("option").nth(idx).get_attribute("value")
            if val:
                comp_sel.select_option(val)
            break
    page.wait_for_timeout(400)
    br_sel = page.get_by_test_id("branch-selector")
    bopts = br_sel.locator("option").all_inner_texts()
    for idx, txt in enumerate(bopts):
        if "Флагманский" in txt or "Flagship" in txt:
            val = br_sel.locator("option").nth(idx).get_attribute("value")
            if val:
                br_sel.select_option(val)
            break
    page.wait_for_timeout(500)


def _select_mobile_retail_main(page) -> None:
    page.get_by_test_id("mobile-branch-trigger").click()
    page.locator("#m-company-sel").wait_for(state="visible", timeout=5000)
    opts = page.locator("#m-company-sel option").all_inner_texts()
    for idx, txt in enumerate(opts):
        if "Retail" in txt:
            val = page.locator("#m-company-sel option").nth(idx).get_attribute("value")
            if val:
                page.locator("#m-company-sel").select_option(val)
            break
    page.wait_for_timeout(400)
    bopts = page.locator("#m-branch-sel option").all_inner_texts()
    for idx, txt in enumerate(bopts):
        if "Флагманский" in txt or "Flagship" in txt:
            val = page.locator("#m-branch-sel option").nth(idx).get_attribute("value")
            if val:
                page.locator("#m-branch-sel").select_option(val)
            break
    page.wait_for_timeout(400)
    if page.get_by_test_id("mobile-scope-popover").count() > 0:
        page.locator(".popover-backdrop").click(force=True)
    page.wait_for_timeout(300)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--base-url", default="http://127.0.0.1:4300")
    parser.add_argument("--api-url", default="http://127.0.0.1:8100")
    parser.add_argument("--screenshots-dir", default="docs/design-review/sprint03-4")
    args = parser.parse_args()

    repo_root = Path(__file__).resolve().parent.parent
    env_vals = {**_load_env(repo_root / ".env"), **os.environ}
    owner_pw = env_vals["MISE_DEMO_OWNER_PASSWORD"]
    cashier_pw = env_vals["MISE_DEMO_CASHIER_PASSWORD"]

    shot_dir = Path(args.screenshots_dir)
    if not shot_dir.is_absolute():
        shot_dir = repo_root / shot_dir
    shot_dir.mkdir(parents=True, exist_ok=True)

    fx = _seed_picker_fixtures(args.api_url, owner_pw)
    summary = _api(args.api_url, "GET", f"/api/v1/dashboard/summary/?branch_id={fx['b_main_id']}", token=fx["token"])
    expected_inv_str = _fmt_ru_money(summary["financial_metrics"]["inventory_value"])
    print(f"Expected RET-MAIN inventory value: {expected_inv_str}")

    console_errors: list[str] = []
    page_errors: list[str] = []
    server_errors: list[str] = []
    suppress_5xx = False

    with sync_playwright() as p:
        launch_kwargs: dict = {"headless": True}
        if Path(CHROME_PATH).exists():
            launch_kwargs["executable_path"] = CHROME_PATH
        browser = p.chromium.launch(**launch_kwargs)
        ctx = browser.new_context(viewport={"width": 1440, "height": 900})
        page = ctx.new_page()
        page.on("console", lambda m: console_errors.append(m.text) if m.type == "error" and not suppress_5xx else None)
        page.on("pageerror", lambda e: page_errors.append(str(e)))
        page.on("response", lambda r: server_errors.append(f"{r.status} {r.url}") if r.status >= 500 and not suppress_5xx else None)

        # 1. Desktop 1440x900: Login, RET-MAIN, exact inventory value & audit panel populated
        page.goto(f"{args.base_url}/login", wait_until="networkidle")
        page.get_by_test_id("login-email").fill("owner@mise.az")
        page.get_by_test_id("login-password").fill(owner_pw)
        page.get_by_test_id("login-submit").click()
        page.get_by_test_id("dash-inventory-value").wait_for(state="visible", timeout=15000)
        _select_retail_main(page)
        page.get_by_test_id("audit-panel").wait_for(state="visible", timeout=10000)
        page.get_by_test_id("audit-table").wait_for(state="visible", timeout=10000)
        v_1440 = page.get_by_test_id("dash-inventory-value").inner_text().strip()
        assert v_1440 == expected_inv_str, f"1440 value mismatch: got {v_1440!r}, expected {expected_inv_str!r}"
        assert page.evaluate("document.documentElement.scrollWidth <= window.innerWidth")
        page.screenshot(path=str(shot_dir / "dashboard_1440_ret_main.png"), full_page=True)
        print("  [PASS] 1440 dashboard exact value + populated audit panel")

        # 2. Audit error + Retry recovery check
        suppress_5xx = True
        audit_fail = {"on": True}
        def audit_route(route):
            if audit_fail["on"]:
                route.fulfill(status=500, content_type="application/json", body='{"detail":"Simulated audit outage"}')
            else:
                route.continue_()
        page.route("**/api/v1/audit/logs/**", audit_route)
        page.reload(wait_until="networkidle")
        _select_retail_main(page)
        page.get_by_test_id("audit-error").wait_for(state="visible", timeout=10000)
        audit_fail["on"] = False
        suppress_5xx = False
        page.get_by_test_id("audit-retry-btn").click()
        page.get_by_test_id("audit-table").wait_for(state="visible", timeout=10000)
        page.unroute("**/api/v1/audit/logs/**", audit_route)
        print("  [PASS] Audit panel error + retry recovery")

        # 3. VariantPicker checks on Transfers drawer
        page.get_by_test_id("nav-inv-transfers").click()
        page.get_by_test_id("ops-create-btn").wait_for(state="visible", timeout=10000)
        page.get_by_test_id("ops-create-btn").click()
        page.get_by_test_id("variant-picker-input").wait_for(state="visible", timeout=10000)

        # 3a. >50 variants pagination + <= 2 requests per page!
        picker_reqs: list[str] = []
        def track_req(req):
            if "/api/v1/catalog/variants/search/" in req.url or "/api/v1/inventory/balances/" in req.url:
                picker_reqs.append(req.url)
        page.on("request", track_req)
        page.get_by_test_id("variant-picker-input").fill(fx["bulk_name"])
        page.get_by_test_id("variant-picker-load-more").wait_for(state="visible", timeout=10000)
        assert len(picker_reqs) <= 2, f"Expected <=2 requests for page 1, got {len(picker_reqs)}: {picker_reqs}"
        picker_reqs.clear()
        page.get_by_test_id("variant-picker-load-more").click()
        page.wait_for_timeout(600)
        assert len(picker_reqs) <= 2, f"Expected <=2 requests for page 2, got {len(picker_reqs)}: {picker_reqs}"
        assert page.locator(".vp-opt").count() >= 40
        page.get_by_test_id("variant-picker-load-more").click()
        page.wait_for_timeout(600)
        assert page.locator(".vp-opt").count() >= 55
        page.remove_listener("request", track_req)
        print("  [PASS] VariantPicker >50 variants pagination with <=2 requests/page")

        # 3b. Two identical product names: Enter MUST NOT silently pick first!
        page.get_by_test_id("variant-picker-input").fill(fx["dup_name"])
        page.get_by_test_id(f"variant-option-{fx['dup_sku_a']}").wait_for(state="visible", timeout=10000)
        page.get_by_test_id(f"variant-option-{fx['dup_sku_b']}").wait_for(state="visible", timeout=10000)
        page.get_by_test_id("variant-picker-input").press("Enter")
        page.get_by_test_id("variant-picker-ambiguous").wait_for(state="visible", timeout=5000)
        assert page.get_by_test_id("variant-picker-selected").count() == 0
        print("  [PASS] VariantPicker duplicate product names reject silent Enter")

        # 3c. Exact barcode selects cleanly
        page.get_by_test_id("variant-picker-input").fill(fx["exact_barcode"])
        page.get_by_test_id(f"variant-option-{fx['dup_sku_b']}").wait_for(state="visible", timeout=10000)
        page.get_by_test_id("variant-picker-input").press("Enter")
        page.get_by_test_id("variant-picker-selected").wait_for(state="visible", timeout=5000)
        assert fx["dup_sku_b"] in page.get_by_test_id("variant-picker-selected").inner_text()
        page.get_by_test_id("variant-picker-clear").click()
        print("  [PASS] VariantPicker exact barcode selection")

        # 3d. Unavailable stock endpoint shows error + blocks save until Retry recovers!
        suppress_5xx = True
        bal_fail = {"on": True}
        def bal_err_route(route):
            if bal_fail["on"] and "variant_ids=" in route.request.url:
                print(f"    [route] failing balance req: {route.request.url}")
                route.fulfill(status=500, content_type="application/json", body='{"detail":"Simulated stock outage"}')
            else:
                route.continue_()
        page.route("**/api/v1/inventory/balances/*", bal_err_route)
        page.route("**/api/v1/inventory/balances/?*", bal_err_route)
        page.get_by_test_id("variant-picker-input").fill(fx["first_sku"])
        page.get_by_test_id("variant-picker-stock-banner").wait_for(state="visible", timeout=10000)
        page.get_by_test_id(f"variant-option-{fx['first_sku']}").click()
        page.get_by_test_id("variant-picker-stock-error").wait_for(state="visible", timeout=10000)
        page.screenshot(path=str(shot_dir / "picker_stock_error_1440.png"), full_page=False)
        page.get_by_test_id("ops-save-btn").click()
        page.wait_for_timeout(300)
        # Drawer must remain open and show stock-check error
        assert page.get_by_test_id("ops-drawer").count() == 1
        bal_fail["on"] = False
        suppress_5xx = False
        page.get_by_test_id("variant-picker-stock-retry").click()
        page.wait_for_timeout(600)
        assert page.get_by_test_id("variant-picker-stock-error").count() == 0
        assert "11" in page.get_by_test_id("variant-picker-selected").inner_text()
        page.unroute("**/api/v1/inventory/balances/*", bal_err_route)
        page.unroute("**/api/v1/inventory/balances/?*", bal_err_route)
        print("  [PASS] VariantPicker stock outage banner + blocked save + retry recovery")

        # 3e. Slow old warehouse response (WH1=11) arriving AFTER WH2=3 must NOT overwrite WH2 stock!
        held_wh1: list = []
        def hold_wh1_route(route):
            if f"warehouse_id={fx['wh1']}" in route.request.url and "variant_ids=" in route.request.url:
                held_wh1.append(route)
            else:
                route.continue_()
        page.route("**/api/v1/inventory/balances/?*", hold_wh1_route)
        # Re-select while WH1 is already selected -> triggers refreshSelectedStock for WH1 (held!).
        page.get_by_test_id("variant-picker-clear").click()
        page.get_by_test_id("variant-picker-input").fill(fx["first_sku"])
        page.wait_for_timeout(450)
        # Switch to WH2 (returns 3 immediately) while WH1's response is still held!
        page.get_by_test_id("trf-source-wh").select_option(fx["wh2"])
        page.get_by_test_id(f"variant-option-{fx['first_sku']}").wait_for(state="visible", timeout=10000)
        page.get_by_test_id(f"variant-option-{fx['first_sku']}").click()
        page.get_by_test_id("variant-picker-selected").wait_for(state="visible", timeout=5000)
        page.wait_for_timeout(400)
        sel_txt_wh2 = page.get_by_test_id("variant-picker-selected").inner_text()
        assert "3" in sel_txt_wh2, f"Expected WH2 stock 3, got {sel_txt_wh2!r}"
        # Now release any stale delayed WH1 responses (stock=11) and verify WH2=3 is NOT overwritten!
        assert len(held_wh1) >= 1, "Expected at least one held WH1 balance request"
        for r in held_wh1:
            try:
                r.continue_()
            except Exception:
                pass
        page.wait_for_timeout(500)
        sel_txt_after = page.get_by_test_id("variant-picker-selected").inner_text()
        assert "3" in sel_txt_after and "11" not in sel_txt_after, f"Stale WH1 overwrote WH2: {sel_txt_after!r}"
        page.unroute("**/api/v1/inventory/balances/?*", hold_wh1_route)
        page.keyboard.press("Escape")
        print("  [PASS] VariantPicker slow old warehouse response discarded (kept WH2=3, ignored late WH1=11)")

        # 4. Single-warehouse transfer UX on Mise Hospitality (1 warehouse)
        comp_sel = page.get_by_test_id("company-selector")
        opts = comp_sel.locator("option").all_inner_texts()
        for idx, txt in enumerate(opts):
            if "Hospitality" in txt:
                val = comp_sel.locator("option").nth(idx).get_attribute("value")
                if val:
                    comp_sel.select_option(val)
                break
        page.wait_for_timeout(500)
        page.get_by_test_id("ops-create-btn").click()
        page.get_by_test_id("trf-single-wh-notice").wait_for(state="visible", timeout=5000)
        assert page.get_by_test_id("ops-save-btn").is_disabled()
        assert page.locator("a[href='/organization']").count() >= 1
        page.screenshot(path=str(shot_dir / "transfer_single_wh_1440.png"), full_page=False)
        page.keyboard.press("Escape")
        print("  [PASS] Single-warehouse transfer explanation + /organization link + disabled Save")

        # 5. Comparable tablet 1024x768 screenshot (EXACT same RET-MAIN + Owner!)
        page.set_viewport_size({"width": 1024, "height": 768})
        page.get_by_test_id("nav-dashboard").click()
        page.get_by_test_id("dash-inventory-value").wait_for(state="visible", timeout=10000)
        _select_retail_main(page)
        v_1024 = page.get_by_test_id("dash-inventory-value").inner_text().strip()
        assert v_1024 == expected_inv_str, f"1024 value mismatch: {v_1024!r} != {expected_inv_str!r}"
        assert page.evaluate("document.documentElement.scrollWidth <= window.innerWidth")
        page.screenshot(path=str(shot_dir / "dashboard_1024_ret_main.png"), full_page=True)
        print("  [PASS] 1024 tablet dashboard exact same company/branch/value")

        # 6. Comparable mobile 390x844 screenshot (EXACT same RET-MAIN + Owner!)
        page.set_viewport_size({"width": 390, "height": 844})
        _select_mobile_retail_main(page)
        page.get_by_test_id("dash-inventory-value").wait_for(state="visible", timeout=10000)
        v_390 = page.get_by_test_id("dash-inventory-value").inner_text().strip()
        assert v_390 == expected_inv_str, f"390 value mismatch: {v_390!r} != {expected_inv_str!r}"
        assert page.evaluate("document.documentElement.scrollWidth <= window.innerWidth")
        page.screenshot(path=str(shot_dir / "dashboard_390_ret_main.png"), full_page=True)
        print("  [PASS] 390 mobile dashboard exact same company/branch/value")

        # 7. Snapshot-based inventory count browser workflow (03.5):
        #    Capture snapshot (10) -> sell/issue 2 while drawer open (now 8) -> submit 10 -> post -> 409 stale banner, stock stays 8!
        page.set_viewport_size({"width": 1440, "height": 900})
        page.get_by_test_id("nav-inv-counts").click()
        page.get_by_test_id("ops-create-btn").wait_for(state="visible", timeout=10000)
        page.get_by_test_id("ops-create-btn").click()
        page.get_by_test_id("cnt-snapshot-ready").wait_for(state="visible", timeout=10000)
        # Issue 2 units of first_sku (stock 11 -> 9) while the count form is open after snapshot!
        _api(args.api_url, "POST", "/api/v1/inventory/issue/", token=fx["token"], body={
            "warehouse": fx["wh1"], "variant": fx["first_var_id"], "qty": "2",
        })
        page.get_by_test_id("variant-picker-input").fill(fx["first_sku"])
        page.get_by_test_id(f"variant-option-{fx['first_sku']}").wait_for(state="visible", timeout=10000)
        page.get_by_test_id(f"variant-option-{fx['first_sku']}").click()
        page.locator("#cnt-qty").fill("11")
        page.locator("#cnt-notes").fill("Stale browser test")
        suppress_5xx = False
        page.get_by_test_id("ops-save-btn").click()
        page.get_by_test_id("counts-table").wait_for(state="visible", timeout=10000)
        stale_row = page.locator("tr", has_text="Stale browser test").first
        stale_row.wait_for(state="visible", timeout=10000)
        stale_row.locator("button").first.click()
        suppress_5xx = True
        page.locator("[data-testid='confirm-modal'] button.mise-btn-primary, .mise-modal-foot button.mise-btn-primary, button:has-text('Провести сверку')").first.click()
        page.locator(".mise-alert-danger").wait_for(state="visible", timeout=10000)
        suppress_5xx = False
        bal_chk = _api(args.api_url, "GET", f"/api/v1/inventory/balances/?warehouse_id={fx['wh1']}&location_type=main&variant_ids={fx['first_var_id']}", token=fx["token"])
        assert Decimal(bal_chk["results"][0]["on_hand_qty"]) == Decimal("9.0000"), bal_chk
        print("  [PASS] Snapshot inventory count rejects stale movement in browser (stock stayed 9, not 11)")

        # 8. Cashier must NOT see audit-panel
        page.set_viewport_size({"width": 1440, "height": 900})
        page.get_by_test_id("logout-btn").click()
        page.get_by_test_id("login-email").wait_for(state="visible", timeout=10000)
        page.get_by_test_id("login-email").fill("cashier@mise.az")
        page.get_by_test_id("login-password").fill(cashier_pw)
        page.get_by_test_id("login-submit").click()
        page.get_by_test_id("dash-products-count").wait_for(state="visible", timeout=15000)
        assert page.get_by_test_id("audit-panel").count() == 0
        print("  [PASS] Cashier does not see audit panel")

        browser.close()

    if console_errors or page_errors or server_errors:
        print("E2E_ERRORS:", {"console": console_errors, "page": page_errors, "http_5xx": server_errors})
        return 1

    print(f"SPRINT03_4_E2E_OK: All checks passed; comparable screenshots saved to {shot_dir}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
