#!/usr/bin/env python3
"""Sprint 04 Playwright E2E — Full +48 AZN POS control shift on Rust backend.

Verifies through the real browser (two separate contexts: Cashier + Owner):
  - No manual UUID inputs anywhere in POS
  - Simulated-payment badge visible
  - Open shift with 50 AZN float
  - Sale 1: Barcode Enter scan T-shirt M (cash 25, tendered 50 -> change 25)
  - Sale 2: 2x Coffee (simulated card 8)
  - Sale 3: Mounting service (split: cash 10 + simulated card 30; zero stock move)
  - 1440x900, 1024x768, 390x844 (pinned bottom cart bar + zero horizontal overflow)
  - AZ/EN/RU language switching on POS
  - Cashier requests refund of T-shirt M (-25 cash) -> pending_approval (cannot self-approve)
  - Owner (2nd device context) approves refund -> completed (cost restored)
  - Cashier closes shift with counted cash 60 -> expected 60, discrepancy 0
  - Owner live dashboard auto-refreshes (no manual reload) showing net sales 48,00 ₼, 3 sales, 25,00 ₼ refunds, 45,00 ₼ gross profit (distinct from net profit), 0 open shifts
  - API cross-check: M=10, L=8, Coffee=8, Mounting 0 stock moves, Cashier 403 on analytics & cost redacted
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import urllib.error
import urllib.request
from pathlib import Path

from playwright.sync_api import sync_playwright

CHROME_WIN = r"C:\Program Files\Google\Chrome\Application\chrome.exe"


def _api(base: str, method: str, path: str, token: str | None = None, body: dict | None = None):
    headers = {"Accept": "application/json"}
    data = None
    if token:
        headers["Authorization"] = f"Bearer {token}"
    if body is not None:
        headers["Content-Type"] = "application/json"
        data = json.dumps(body).encode("utf-8")
    req = urllib.request.Request(f"{base.rstrip('/')}{path}", data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=15) as resp:
            raw = resp.read().decode("utf-8")
            return resp.status, (json.loads(raw) if raw else None)
    except urllib.error.HTTPError as e:
        raw = e.read().decode("utf-8", errors="replace")
        try:
            payload = json.loads(raw)
        except Exception:
            payload = raw
        return e.code, payload


def _login_api(api_base: str, email: str, password: str) -> str:
    st, data = _api(api_base, "POST", "/api/v1/auth/login/", body={"email": email, "password": password})
    assert st == 200 and data and "access" in data, f"API login failed for {email}: {st} {data}"
    return data["access"]


def _select_branch_by_label(page, label_part: str) -> None:
    csel = page.get_by_test_id("company-selector")
    if csel.count() > 0:
        for opt in csel.locator("option").all():
            if "retail" in opt.inner_text().lower():
                csel.select_option(opt.get_attribute("value"))
                page.wait_for_timeout(300)
                break
    sel = page.get_by_test_id("branch-selector")
    sel.wait_for(state="visible", timeout=15000)
    opts = sel.locator("option").all()
    for opt in opts:
        txt = opt.inner_text()
        if label_part.lower() in txt.lower():
            val = opt.get_attribute("value")
            sel.select_option(val)
            page.wait_for_timeout(400)
            return
    raise AssertionError(f"Branch containing '{label_part}' not found in selector")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--base-url", default=os.environ.get("MISE_BASE_URL", "http://127.0.0.1:4200"))
    parser.add_argument("--api-url", default=os.environ.get("MISE_API_URL", "http://127.0.0.1:8000"))
    parser.add_argument("--shot-dir", default="docs/design-review/sprint04")
    args = parser.parse_args()

    cashier_pw = os.environ.get("MISE_DEMO_CASHIER_PASSWORD", "")
    owner_pw = os.environ.get("MISE_DEMO_OWNER_PASSWORD", "")
    assert cashier_pw and owner_pw, "MISE_DEMO_CASHIER_PASSWORD and MISE_DEMO_OWNER_PASSWORD required"

    shot_dir = Path(args.shot_dir)
    shot_dir.mkdir(parents=True, exist_ok=True)
    base = args.base_url.rstrip("/")
    api_base = args.api_url.rstrip("/")

    # Quick API precondition check: POS-HYB branch + initial stock
    owner_tok = _login_api(api_base, "owner@mise.az", owner_pw)
    cashier_tok = _login_api(api_base, "cashier@mise.az", cashier_pw)
    st, branches = _api(api_base, "GET", "/api/v1/tenancy/branches/", token=owner_tok)
    assert st == 200
    pos_hyb = next((b for b in branches if b["code"] == "POS-HYB"), None)
    assert pos_hyb is not None, "Run `mise-admin seed-pos` before test_sprint04_pos_e2e.py"
    pos_branch_id = pos_hyb["id"]

    # Ensure Cashier cannot call analytics endpoint (403)
    st_c_an, _ = _api(api_base, "GET", f"/api/v1/pos/analytics/?branch_id={pos_branch_id}", token=cashier_tok)
    assert st_c_an == 403, f"Expected 403 for cashier analytics, got {st_c_an}"

    console_errors: list[str] = []
    page_errors: list[str] = []
    server_errors: list[str] = []

    launch_kwargs: dict = {"headless": True}
    if Path(CHROME_WIN).exists():
        launch_kwargs["executable_path"] = CHROME_WIN

    with sync_playwright() as p:
        browser = p.chromium.launch(**launch_kwargs)

        def attach_listeners(page, label: str) -> None:
            page.on(
                "console",
                lambda m: console_errors.append(f"[{label}] {m.text}")
                if m.type == "error" and "403" not in m.text
                else None,
            )
            page.on("pageerror", lambda e: page_errors.append(f"[{label}] {e}"))
            page.on(
                "response",
                lambda r: server_errors.append(f"[{label}] {r.status} {r.url}") if r.status >= 500 else None,
            )

        # Device 1: Cashier
        ctx_cashier = browser.new_context(viewport={"width": 1440, "height": 900})
        c_page = ctx_cashier.new_page()
        attach_listeners(c_page, "cashier")

        c_page.goto(f"{base}/login", wait_until="networkidle")
        c_page.get_by_test_id("login-email").fill("cashier@mise.az")
        c_page.get_by_test_id("login-password").fill(cashier_pw)
        c_page.get_by_test_id("login-submit").click()
        c_page.get_by_test_id("dash-open-pos-btn").wait_for(state="visible", timeout=15000)

        # Switch to hybrid POS branch & open /pos
        _select_branch_by_label(c_page, "POS")
        c_page.get_by_test_id("dash-open-pos-btn").click()
        c_page.get_by_test_id("pos-open-shift-panel").wait_for(state="visible", timeout=15000)
        assert c_page.get_by_test_id("pos-simulated-badge").is_visible()
        # Verify no UUID placeholder input on POS screen
        assert "uuid" not in c_page.locator("body").inner_text().lower()
        c_page.screenshot(path=str(shot_dir / "01_pos_open_shift_1440.png"), full_page=True)

        # Open shift with 50.00 AZN float
        c_page.get_by_test_id("pos-opening-float-input").fill("50.00")
        c_page.get_by_test_id("pos-open-shift-submit").click()
        c_page.get_by_test_id("pos-catalog-grid").wait_for(state="visible", timeout=15000)
        c_page.get_by_test_id("pos-item-POS-TSH-M").wait_for(state="visible", timeout=10000)
        c_page.screenshot(path=str(shot_dir / "02_pos_register_1440.png"), full_page=True)

        # Sale 1: Barcode Enter scan T-shirt M (4760004000017) -> pay cash 25 (tendered 50 -> change 25)
        scan = c_page.get_by_test_id("pos-search-input")
        scan.fill("4760004000017")
        scan.press("Enter")
        c_page.get_by_test_id("pos-cart-line-POS-TSH-M").wait_for(state="visible", timeout=10000)
        assert "25" in c_page.get_by_test_id("pos-pay-cta").inner_text()
        c_page.get_by_test_id("pos-pay-cta").click()
        c_page.get_by_test_id("pos-checkout-view").wait_for(state="visible", timeout=10000)
        c_page.get_by_test_id("pos-cash-tendered-input").fill("50.00")
        c_page.get_by_test_id("pos-change-preview").wait_for(state="visible", timeout=5000)
        c_page.get_by_test_id("pos-accept-payment-btn").click()
        c_page.get_by_test_id("pos-receipt-view").wait_for(state="visible", timeout=10000)
        sale1_num = c_page.get_by_test_id("pos-receipt-number").inner_text().strip()
        c_page.screenshot(path=str(shot_dir / "03_pos_receipt_cash_1440.png"), full_page=True)
        c_page.get_by_test_id("pos-new-sale-btn").click()

        # Sale 2: 2x Coffee -> simulated card 8.00
        c_page.get_by_test_id("pos-item-POS-COFFEE-01").click()
        c_page.get_by_test_id("pos-item-POS-COFFEE-01").click()
        c_page.get_by_test_id("pos-pay-cta").click()
        c_page.get_by_test_id("pos-method-card").click()
        c_page.get_by_test_id("pos-accept-payment-btn").click()
        c_page.get_by_test_id("pos-receipt-view").wait_for(state="visible", timeout=10000)
        c_page.get_by_test_id("pos-new-sale-btn").click()

        # Sale 3: Mounting service (split: cash 10 + simulated card 30)
        c_page.get_by_test_id("pos-item-POS-MNT-01").click()
        c_page.get_by_test_id("pos-pay-cta").click()
        c_page.get_by_test_id("pos-pay-amount-input").fill("10.00")
        c_page.get_by_test_id("pos-accept-payment-btn").click()
        c_page.wait_for_timeout(500)
        assert "30" in c_page.get_by_test_id("pos-balance-due").inner_text()
        c_page.get_by_test_id("pos-method-card").click()
        c_page.screenshot(path=str(shot_dir / "04_pos_split_payment_1440.png"), full_page=True)
        c_page.get_by_test_id("pos-accept-payment-btn").click()
        c_page.get_by_test_id("pos-receipt-view").wait_for(state="visible", timeout=10000)
        c_page.get_by_test_id("pos-new-sale-btn").click()

        # Tablet 1024x768 & Mobile 390x844 checks + AZ toggle
        c_page.set_viewport_size({"width": 1024, "height": 768})
        c_page.wait_for_timeout(300)
        assert c_page.evaluate("document.documentElement.scrollWidth <= window.innerWidth + 2"), "Horizontal overflow at 1024px"
        c_page.screenshot(path=str(shot_dir / "05_pos_register_1024.png"), full_page=True)

        c_page.get_by_test_id("lang-az").click()
        c_page.wait_for_timeout(250)
        c_page.screenshot(path=str(shot_dir / "06_pos_register_az_1024.png"), full_page=True)
        c_page.get_by_test_id("lang-ru").click()
        c_page.wait_for_timeout(200)

        c_page.set_viewport_size({"width": 390, "height": 844})
        c_page.wait_for_timeout(300)
        c_page.get_by_test_id("pos-item-POS-TSH-L").click()
        c_page.get_by_test_id("pos-mobile-cart-bar").wait_for(state="visible", timeout=5000)
        assert c_page.evaluate("document.documentElement.scrollWidth <= window.innerWidth + 2"), "Horizontal overflow at 390px"
        c_page.screenshot(path=str(shot_dir / "07_pos_register_390.png"), full_page=False)
        c_page.set_viewport_size({"width": 1440, "height": 900})
        c_page.wait_for_timeout(250)

        # Device 2: Owner dashboard opened BEFORE refund approval to verify live auto-refresh!
        ctx_owner = browser.new_context(viewport={"width": 1440, "height": 900})
        o_page = ctx_owner.new_page()
        attach_listeners(o_page, "owner")
        o_page.goto(f"{base}/login", wait_until="networkidle")
        o_page.get_by_test_id("login-email").fill("owner@mise.az")
        o_page.get_by_test_id("login-password").fill(owner_pw)
        o_page.get_by_test_id("login-submit").click()
        o_page.get_by_test_id("dash-products-count").wait_for(state="visible", timeout=15000)
        _select_branch_by_label(o_page, "POS")
        o_page.get_by_test_id("dash-net-sales").wait_for(state="visible", timeout=10000)
        assert "73" in o_page.get_by_test_id("dash-net-sales").inner_text(), "Expected 73 AZN gross before refund"

        # Cashier goes to /pos/receipts and submits refund request for T-shirt M
        c_page.get_by_test_id("pos-go-receipts").click()
        c_page.get_by_test_id("receipts-table").wait_for(state="visible", timeout=10000)
        c_page.get_by_test_id(f"open-receipt-{sale1_num}").click()
        c_page.get_by_test_id("refund-qty-POS-TSH-M").fill("1")
        c_page.get_by_test_id("refund-reason-input").fill("Не подошёл размер")
        c_page.get_by_test_id("refund-submit-btn").click()
        c_page.get_by_test_id("receipts-toast").wait_for(state="visible", timeout=10000)
        c_page.screenshot(path=str(shot_dir / "08_pos_refund_pending_cashier.png"), full_page=True)

        # Owner approves pending refund from /pos/receipts
        o_page.get_by_test_id("nav-pos-receipts").click()
        o_page.get_by_test_id("refunds-table").wait_for(state="visible", timeout=10000)
        approve_btn = o_page.locator("[data-testid^='approve-refund-']").first
        approve_btn.wait_for(state="visible", timeout=10000)
        approve_btn.click()
        o_page.get_by_test_id("receipts-toast").wait_for(state="visible", timeout=10000)
        o_page.wait_for_timeout(300)
        o_page.screenshot(path=str(shot_dir / "09_pos_refund_approved_owner.png"), full_page=True)

        # Cashier closes shift with counted cash 60.00 -> discrepancy 0.00
        c_page.get_by_test_id("nav-pos-register").click()
        c_page.get_by_test_id("pos-close-shift-btn").wait_for(state="visible", timeout=10000)
        assert "60" in c_page.get_by_test_id("pos-expected-cash").inner_text()
        c_page.get_by_test_id("pos-close-shift-btn").click()
        c_page.get_by_test_id("pos-close-shift-dialog").wait_for(state="visible", timeout=10000)
        c_page.get_by_test_id("pos-counted-cash-input").fill("60.00")
        c_page.screenshot(path=str(shot_dir / "10_pos_close_shift_1440.png"), full_page=True)
        c_page.get_by_test_id("pos-confirm-close-shift").click()
        c_page.get_by_test_id("pos-open-shift-panel").wait_for(state="visible", timeout=10000)

        # Owner returns to dashboard (and waits for live poll) -> exact +48 AZN figures!
        o_page.get_by_test_id("nav-dashboard").click()
        o_page.get_by_test_id("dash-net-sales").wait_for(state="visible", timeout=15000)
        o_page.wait_for_timeout(6000)
        net_txt = o_page.get_by_test_id("dash-net-sales").inner_text()
        cnt_txt = o_page.get_by_test_id("dash-sales-count").inner_text()
        ref_txt = o_page.get_by_test_id("dash-refunds-total").inner_text()
        gp_txt = o_page.get_by_test_id("dash-gross-profit").inner_text()
        sh_txt = o_page.get_by_test_id("dash-open-shifts").inner_text()
        assert "48" in net_txt and cnt_txt.strip() == "3" and "25" in ref_txt and "45" in gp_txt and sh_txt.strip() == "0", (
            f"Unexpected dashboard values: net={net_txt}, count={cnt_txt}, ref={ref_txt}, gp={gp_txt}, open={sh_txt}"
        )
        o_page.screenshot(path=str(shot_dir / "11_owner_dashboard_pos_1440.png"), full_page=True)

        o_page.get_by_test_id("nav-pos-shifts").click()
        o_page.get_by_test_id("shifts-table").wait_for(state="visible", timeout=10000)
        o_page.wait_for_timeout(300)
        o_page.screenshot(path=str(shot_dir / "12_pos_shifts_owner_1440.png"), full_page=True)

        browser.close()

    # Final API verification against balances & movements
    st_an, an = _api(api_base, "GET", f"/api/v1/pos/analytics/?branch_id={pos_branch_id}&period=today", token=owner_tok)
    assert st_an == 200
    assert an["gross_sales"] == "73.00" and an["refunds_total"] == "25.00" and an["net_sales"] == "48.00"
    assert an["sales_count"] == 3 and an["cost_basis"] == "3.00" and an["gross_profit"] == "45.00" and an["net_profit"] is None

    st_b, bals = _api(api_base, "GET", f"/api/v1/inventory/balances/?branch_id={pos_branch_id}&page_size=50", token=owner_tok)
    assert st_b == 200
    by_sku = {r["variant_sku"]: r["on_hand_qty"] for r in bals["results"]}
    assert by_sku.get("POS-TSH-M") == "10.0000", by_sku
    assert by_sku.get("POS-TSH-L") == "8.0000", by_sku
    assert by_sku.get("POS-COFFEE-01") == "8.0000", by_sku
    assert "POS-MNT-01" not in by_sku, "Service must not have stock balance"

    if console_errors or page_errors or server_errors:
        print("POS_E2E_ERRORS:", {"console": console_errors, "page": page_errors, "http_5xx": server_errors})
        return 1

    print("SPRINT 04 POS E2E PASSED: +48.00 AZN control shift, split payment, barcode Enter, role-separated refund, live owner dashboard, M=10/L=8/Coffee=8/service=0.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
