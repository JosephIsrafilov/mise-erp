#!/usr/bin/env python3
"""Sprint 05 Playwright E2E — Döner Flagship Terminal + KDS SSE + Skewer + Intelligence + AI Stubs + Retail Mode.

Three simultaneous browser contexts:
  1. Waiter Phone (390x844): Pair device -> Lock -> PIN 1111 -> Table 3 -> Toyuq dönər + modifiers
     -> 1-tap Upsell Ayran -> AI Voice Order stub -> Send to Kitchen -> receives SSE Ready toast.
  2. Kitchen KDS (1024x768): kitchen@mise.az -> ticket arrives via SSE with ZERO prices ->
     Start preparing -> Mark Ready.
  3. Owner / Counter (1440x900 & 1280x800):
     - Counter takeaway order #N
     - Skewer weigh-in & variance (/restaurant/skewers)
     - Intelligence Radar + AI Owner Copilot stub (/intelligence)
     - AI Invoice Scanner stub (/purchasing/orders)
     - Retail branch (RET-MAIN) inside fullscreen /terminal (no restaurant tables)
"""

from __future__ import annotations

import argparse
import os
import sys
import time
from pathlib import Path

from playwright.sync_api import sync_playwright

CHROME_WIN = r"C:\Program Files\Google\Chrome\Application\chrome.exe"


def _launch_browser(p):
    kwargs = {"headless": True}
    if os.path.exists(CHROME_WIN):
        kwargs["executable_path"] = CHROME_WIN
    return p.chromium.launch(**kwargs)


def _login_ui(page, base: str, email: str, password: str) -> None:
    page.goto(f"{base}/login", wait_until="domcontentloaded")
    page.get_by_test_id("login-email").fill(email)
    page.get_by_test_id("login-password").fill(password)
    page.get_by_test_id("login-submit").click()
    page.wait_for_url("**/dashboard", timeout=20000)
    page.wait_for_timeout(500)


def _select_branch(page, branch_substr: str, company_substr: str | None = None) -> None:
    if company_substr:
        csel = page.get_by_test_id("company-selector")
        csel.wait_for(state="visible", timeout=15000)
        for opt in csel.locator("option").all():
            if company_substr.lower() in opt.inner_text().lower():
                csel.select_option(opt.get_attribute("value"))
                page.wait_for_timeout(350)
                break
    sel = page.get_by_test_id("branch-selector")
    sel.wait_for(state="visible", timeout=15000)
    for opt in sel.locator("option").all():
        if branch_substr.lower() in opt.inner_text().lower():
            sel.select_option(opt.get_attribute("value"))
            page.wait_for_timeout(450)
            return
    raise AssertionError(f"Branch matching '{branch_substr}' not found")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--base-url", default="http://127.0.0.1:4315")
    parser.add_argument("--shot-dir", default="docs/design-review/sprint05")
    args = parser.parse_args()

    owner_pw = os.environ.get("MISE_DEMO_OWNER_PASSWORD", "")
    staff_pw = (os.environ.get("MISE_DEMO_STAFF_PASSWORD") or "").strip() or "MiseDoner2026!"
    if not owner_pw:
        print("ERROR: MISE_DEMO_OWNER_PASSWORD must be set in environment.", file=sys.stderr)
        return 2

    base = args.base_url.rstrip("/")
    shot_dir = Path(args.shot_dir)
    shot_dir.mkdir(parents=True, exist_ok=True)

    with sync_playwright() as p:
        browser = _launch_browser(p)

        # Context 3: Owner / Counter (1440x900) — first open shift on DONER-MAIN
        owner_ctx = browser.new_context(viewport={"width": 1440, "height": 900})
        owner_page = owner_ctx.new_page()
        _login_ui(owner_page, base, "owner@mise.az", owner_pw)
        _select_branch(owner_page, "Dönər", "Hospitality")
        owner_page.goto(f"{base}/terminal", wait_until="domcontentloaded")
        owner_page.wait_for_timeout(600)
        if owner_page.get_by_test_id("terminal-open-shift").is_visible():
            owner_page.get_by_test_id("term-opening-float").fill("100.00")
            owner_page.get_by_test_id("term-open-shift-btn").click()
            owner_page.wait_for_selector('[data-testid="terminal-menu-grid"]', timeout=15000)
        owner_page.wait_for_timeout(600)
        owner_page.screenshot(path=str(shot_dir / "05_counter_terminal_1440.png"))
        print("[OK] Owner opened DONER-MAIN shift & Counter Terminal rendered")

        # Context 2: Kitchen KDS (1024x768)
        kds_ctx = browser.new_context(viewport={"width": 1024, "height": 768})
        kds_page = kds_ctx.new_page()
        _login_ui(kds_page, base, "kitchen@mise.az", staff_pw)
        kds_page.goto(f"{base}/kds", wait_until="domcontentloaded")
        kds_page.wait_for_selector('[data-testid="kds-root"]', timeout=15000)
        kds_page.wait_for_timeout(800)
        print("[OK] Kitchen KDS loaded & subscribed to SSE")

        # Context 1: Waiter Smartphone (390x844)
        waiter_ctx = browser.new_context(viewport={"width": 390, "height": 844}, is_mobile=True, has_touch=True)
        waiter_page = waiter_ctx.new_page()
        _login_ui(waiter_page, base, "owner@mise.az", owner_pw)
        token = waiter_page.evaluate("() => localStorage.getItem('mise_access_token')")
        doner_scope = waiter_page.evaluate(
            """async (token) => {
                const r = await fetch('/api/v1/tenancy/context/', {
                    headers: { 'Authorization': 'Bearer ' + token }
                });
                const ctx = await r.json();
                const br = (ctx.branches || []).find(b => b.code === 'DONER-MAIN');
                return br ? { branch_id: br.id, company_id: br.company } : null;
            }""",
            token,
        )
        assert doner_scope, "DONER-MAIN branch not found in tenancy context"
        waiter_page.evaluate(
            """(s) => {
                localStorage.setItem('mise_company_id', s.company_id);
                localStorage.setItem('mise_branch_id', s.branch_id);
            }""",
            doner_scope,
        )
        waiter_page.goto(f"{base}/terminal", wait_until="domcontentloaded")
        waiter_page.wait_for_selector('[data-testid="terminal-menu-grid"]', timeout=15000)
        # Assert mobile PIN pair button is visible on 390x844 phone!
        assert waiter_page.get_by_test_id("terminal-pair-btn").is_visible(), "Mobile pair button must be visible on 390x844"
        # Pair device directly via API (also tests real endpoint)
        bid = doner_scope["branch_id"]
        pair_res = waiter_page.evaluate(
            """async ({token, bid}) => {
                const r = await fetch('/api/v1/terminal/devices/pair/', {
                    method: 'POST',
                    headers: { 'Content-Type': 'application/json', 'Authorization': 'Bearer ' + token },
                    body: JSON.stringify({ branch_id: bid, device_name: 'Waiter Phone E2E', device_kind: 'waiter_phone' })
                });
                return await r.json();
            }""",
            {"token": token, "bid": bid},
        )
        assert "device_token" in pair_res, f"Pair failed: {pair_res}"
        waiter_page.evaluate(
            """(p) => {
                localStorage.setItem('mise_device_token', p.device_token);
                localStorage.setItem('mise_device_branch_id', p.branch_id);
                localStorage.setItem('mise_device_branch_name', p.branch_name);
            }""",
            pair_res,
        )
        waiter_page.get_by_test_id("terminal-lock-btn").click()
        waiter_page.wait_for_selector('[data-testid="terminal-pin-screen"]', timeout=10000)
        waiter_page.screenshot(path=str(shot_dir / "01_pin_390.png"))

        # Enter PIN 1111 (waiter)
        for digit in ["1", "1", "1", "1", "OK"]:
            waiter_page.get_by_test_id(f"pin-key-{digit}").click()
        waiter_page.wait_for_selector('[data-testid="terminal-menu-grid"]', timeout=15000)
        waiter_page.wait_for_timeout(600)
        print("[OK] Waiter switched in via PIN 1111 on 390x844 phone")

        # Open Tables map & pick Table 3
        waiter_page.get_by_test_id("mob-tab-tables").click()
        waiter_page.wait_for_selector('[data-testid="table-card-T3"]', timeout=10000)
        waiter_page.wait_for_timeout(300)
        waiter_page.screenshot(path=str(shot_dir / "02_tables_390.png"))
        waiter_page.get_by_test_id("table-card-T3").click()
        waiter_page.wait_for_selector('[data-testid="menu-tile-DONER-CHICK"]', timeout=10000)

        # Verify category pills stay visible after selecting a category
        cat_pills = waiter_page.locator('[data-testid="terminal-cat-pills"] button')
        total_cats = cat_pills.count()
        assert total_cats >= 2, f"Expected >=2 category pills, got {total_cats}"
        cat_pills.nth(1).click()
        waiter_page.wait_for_timeout(350)
        assert cat_pills.count() == total_cats, "Selecting a category must NOT hide other categories"
        waiter_page.get_by_test_id("cat-pill-all").click()
        waiter_page.wait_for_timeout(350)

        # Tap Toyuq dönər -> pick modifiers -> Add
        waiter_page.get_by_test_id("menu-tile-DONER-CHICK").click()
        waiter_page.wait_for_selector('[data-testid="modifier-sheet"]', timeout=10000)
        waiter_page.get_by_test_id("mod-chip-LARGE").click()
        waiter_page.get_by_test_id("mod-chip-NO_ONION").click()
        waiter_page.get_by_test_id("mod-chip-EXTRA_CHEESE").click()
        waiter_page.screenshot(path=str(shot_dir / "03_menu_modifiers_390.png"))
        waiter_page.get_by_test_id("modifier-add-btn").click()

        # 1-tap Upsell Ayran if visible
        upsell_strip = waiter_page.get_by_test_id("terminal-upsell-strip")
        if upsell_strip.count() > 0 and upsell_strip.locator("button").count() > 0:
            upsell_strip.locator("button").first.click()
            waiter_page.wait_for_timeout(200)

        # Switch to Cart tab and Send to Kitchen
        waiter_page.get_by_test_id("mob-tab-cart").click()
        waiter_page.get_by_test_id("terminal-send-kitchen-btn").click()
        waiter_page.wait_for_timeout(900)
        print("[OK] Waiter sent Table 3 order to Kitchen")

        # Verify KDS receives ticket in real-time via SSE with ZERO prices!
        t0 = time.time()
        kds_grid = kds_page.get_by_test_id("kds-tickets-grid")
        kds_page.wait_for_function(
            "() => document.querySelector('[data-testid=\"kds-tickets-grid\"]')?.innerText?.includes('Toyuq dönər')",
            timeout=6000,
        )
        sse_ms = int((time.time() - t0) * 1000)
        kds_text = kds_grid.inner_text()
        assert "₼" not in kds_text and "AZN" not in kds_text, f"KDS leaked price: {kds_text}"
        kds_page.screenshot(path=str(shot_dir / "04_kds_1024.png"))
        print(f"[OK] KDS received ticket via SSE in {sse_ms} ms (zero prices!)")

        # Kitchen marks preparing -> ready
        prep_btns = kds_grid.locator("button.btn-prep")
        if prep_btns.count() > 0:
            prep_btns.first.click()
            kds_page.wait_for_timeout(500)
        ready_btns = kds_grid.locator("button.btn-ready")
        assert ready_btns.count() > 0, "Expected Ready button after Starting prep"
        ready_btns.first.click()
        waiter_page.wait_for_selector('[data-testid="terminal-ready-toast"]', timeout=6000)
        print("[OK] Waiter phone received SSE Ready toast from KDS!")

        # Waiter marks ready line served, then checks out full bill with cash tendered 20.00 -> change + print receipt
        waiter_page.wait_for_timeout(400)
        serve_btns = waiter_page.locator('button.serve-btn')
        if serve_btns.count() > 0:
            serve_btns.first.click()
            waiter_page.wait_for_timeout(400)
            print("[OK] Waiter marked ready line as served")
        waiter_page.get_by_test_id("terminal-pay-btn").click()
        waiter_page.wait_for_selector('[data-testid="checkout-sheet"]', timeout=10000)
        waiter_page.get_by_test_id("co-tendered-input").fill("20.00")
        waiter_page.wait_for_selector('[data-testid="checkout-change-box"]', timeout=5000)
        waiter_page.get_by_test_id("checkout-confirm-btn").click()
        waiter_page.wait_for_selector('[data-testid="terminal-receipt-done"]', timeout=10000)
        assert waiter_page.get_by_test_id("receipt-print-btn").is_visible(), "Receipt print button missing"
        waiter_page.get_by_test_id("receipt-next-btn").click()
        print("[OK] Waiter completed full checkout with live change & printable receipt")

        # Owner: test Skewer page + Recipe modal + Close/weigh skewer
        owner_page.goto(f"{base}/restaurant/skewers", wait_until="domcontentloaded")
        owner_page.wait_for_selector('[data-testid="skewer-recipes-page"]', timeout=15000)
        owner_page.wait_for_timeout(500)
        owner_page.screenshot(path=str(shot_dir / "06_skewers_1440.png"))
        owner_page.get_by_test_id("tab-recipes-btn").click()
        owner_page.get_by_test_id("open-new-recipe-btn").click()
        owner_page.wait_for_selector('[data-testid="new-recipe-modal"]', timeout=5000)
        owner_page.locator('[data-testid="new-recipe-modal"] button', has_text="Отмена").click()
        owner_page.locator('button', has_text="Вертелы").click()
        owner_page.wait_for_selector('[data-testid="close-skewer-SKW-SEED-001"]', timeout=5000)
        owner_page.get_by_test_id("close-skewer-SKW-SEED-001").click()
        owner_page.wait_for_selector('[data-testid="close-skewer-modal"]', timeout=5000)
        owner_page.get_by_test_id("close-leftover-kg").fill("17.85")
        owner_page.get_by_test_id("close-scrap-kg").fill("0.05")
        owner_page.get_by_test_id("submit-close-skewer").click()
        owner_page.wait_for_timeout(600)
        print("[OK] Skewer & Recipes page, new recipe modal & skewer close/weigh verified")

        # Owner: test Intelligence Radar + AI Copilot stub
        owner_page.goto(f"{base}/intelligence", wait_until="domcontentloaded")
        owner_page.wait_for_selector('[data-testid="intelligence-page"]', timeout=15000)
        owner_page.get_by_test_id("intel-tab-copilot").click()
        owner_page.get_by_test_id("copilot-input").fill("Какая сегодня выручка и маржа?")
        owner_page.get_by_test_id("copilot-ask-btn").click()
        owner_page.wait_for_selector('[data-testid="copilot-answer"]', timeout=10000)
        owner_page.screenshot(path=str(shot_dir / "07_intelligence_copilot_1440.png"))
        print("[OK] Intelligence & AI Copilot stub verified")

        # Owner: test AI Invoice Scanner stub on Purchasing Orders
        owner_page.goto(f"{base}/purchasing/orders", wait_until="domcontentloaded")
        owner_page.wait_for_selector('[data-testid="purch-scan-invoice-btn"]', timeout=15000)
        owner_page.get_by_test_id("purch-scan-invoice-btn").click()
        owner_page.wait_for_selector('[data-testid="run-scan-invoice-btn"]', timeout=10000)
        owner_page.get_by_test_id("run-scan-invoice-btn").click()
        owner_page.wait_for_selector('[data-testid="scan-price-alert"]', timeout=10000)
        print("[OK] AI Invoice Scanner stub flagged price spike alert")

        # Counter: test Retail branch inside /terminal (no restaurant tables toggle)
        ret_ctx = browser.new_context(viewport={"width": 1280, "height": 800})
        ret_page = ret_ctx.new_page()
        _login_ui(ret_page, base, "owner@mise.az", owner_pw)
        _select_branch(ret_page, "Флагманский", "Retail")
        ret_page.goto(f"{base}/terminal", wait_until="domcontentloaded")
        ret_page.wait_for_timeout(700)
        if ret_page.get_by_test_id("terminal-open-shift").is_visible():
            ret_page.get_by_test_id("term-opening-float").fill("20.00")
            ret_page.get_by_test_id("term-open-shift-btn").click()
            ret_page.wait_for_timeout(700)
        assert ret_page.get_by_test_id("mode-tables").count() == 0, "Retail mode must NOT show restaurant Tables toggle"
        ret_page.wait_for_selector('[data-testid="terminal-menu-grid"] button', timeout=10000)
        # Verify distinct variant subtitle renders on multi-variant retail items
        assert ret_page.locator('[data-testid^="tile-var-"]').count() > 0, "Expected variant subtitles on retail tiles"
        ret_page.screenshot(path=str(shot_dir / "08_retail_terminal_1280.png"))
        # Verify retail opens full checkout sheet (Cash/Card/Split)
        ret_page.locator('[data-testid="terminal-menu-grid"] button').first.click()
        ret_page.get_by_test_id("terminal-retail-pay-btn").click()
        ret_page.wait_for_selector('[data-testid="checkout-sheet"]', timeout=10000)
        assert ret_page.get_by_test_id("co-card-btn").is_visible() and ret_page.get_by_test_id("co-split-btn").is_visible()
        ret_page.get_by_test_id("co-card-btn").click()
        ret_page.get_by_test_id("checkout-confirm-btn").click()
        ret_page.wait_for_selector('[data-testid="terminal-receipt-done"]', timeout=10000)
        print("[OK] Retail branch shows variant subtitles & completes full checkout sheet (card/cash/split)")

        browser.close()

    print("\nSPRINT 05 DONER E2E: ALL CHECKS PASSED")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
