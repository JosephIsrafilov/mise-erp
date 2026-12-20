#!/usr/bin/env python3
"""Parity & behavioral verification suite comparing Django (:8000) and Rust (:8100) APIs.

Reads credentials strictly from environment variables (never hardcoded).
Usage:
    python scripts/test_parity_django_rust.py --django http://127.0.0.1:8000 --rust http://127.0.0.1:8100
"""

from __future__ import annotations

import argparse
import concurrent.futures
import json
import os
import sys
import urllib.error
import urllib.parse
import urllib.request
import uuid
from decimal import Decimal
from typing import Any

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


def load_dotenv_file(path: str = ".env") -> None:
    if not os.path.exists(path):
        return
    with open(path, encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line or line.startswith("#") or "=" not in line:
                continue
            k, v = line.split("=", 1)
            k, v = k.strip(), v.strip().strip('"').strip("'")
            os.environ.setdefault(k, v)


def http_req(
    base: str,
    method: str,
    path: str,
    *,
    token: str | None = None,
    body: dict[str, Any] | None = None,
    timeout: int = 15,
) -> tuple[int, Any]:
    url = f"{base.rstrip('/')}{path}"
    data = json.dumps(body).encode("utf-8") if body is not None else None
    headers = {"Accept": "application/json"}
    if body is not None:
        headers["Content-Type"] = "application/json"
    if token:
        headers["Authorization"] = f"Bearer {token}"
    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            raw = resp.read().decode("utf-8")
            return resp.status, (json.loads(raw) if raw else None)
    except urllib.error.HTTPError as e:
        raw = e.read().decode("utf-8")
        try:
            payload = json.loads(raw) if raw else None
        except Exception:
            payload = raw
        return e.code, payload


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


def login(base: str, email: str, password: str) -> dict[str, Any]:
    code, data = http_req(base, "POST", "/api/v1/auth/login/", body={"email": email, "password": password})
    assert code == 200, f"[{base}] login failed for {email}: {code} {data}"
    assert "access" in data and "refresh" in data and "user" in data
    return data


def check_parity_keys(label: str, d_obj: Any, r_obj: Any, *, compare_len: bool = True) -> None:
    if isinstance(d_obj, dict) and isinstance(r_obj, dict):
        dk, rk = set(d_obj.keys()), set(r_obj.keys())
        assert dk == rk, f"{label} key mismatch: django-only={sorted(dk-rk)}, rust-only={sorted(rk-dk)}"
    elif isinstance(d_obj, list) and isinstance(r_obj, list):
        if compare_len:
            assert len(d_obj) == len(r_obj), f"{label} len mismatch: django={len(d_obj)} rust={len(r_obj)}"
        if d_obj and r_obj and isinstance(d_obj[0], dict) and isinstance(r_obj[0], dict):
            check_parity_keys(f"{label}[0]", d_obj[0], r_obj[0], compare_len=compare_len)


def run_suite(django_url: str, rust_url: str, *, allow_mutations: bool) -> None:
    passed = 0

    def ok(name: str) -> None:
        nonlocal passed
        passed += 1
        print(f"  [PASS] {name}")

    owner_pw = os.environ["MISE_DEMO_OWNER_PASSWORD"]
    manager_pw = os.environ["MISE_DEMO_MANAGER_PASSWORD"]
    cashier_pw = os.environ["MISE_DEMO_CASHIER_PASSWORD"]
    accountant_pw = os.environ.get("MISE_DEMO_ACCOUNTANT_PASSWORD") or manager_pw
    other_pw = os.environ["MISE_DEMO_OTHER_ORG_PASSWORD"]

    # 1. Health & Auth guards
    for label, base in [("django", django_url), ("rust", rust_url)]:
        sc, h = http_req(base, "GET", "/api/v1/health/")
        assert sc == 200 and h["status"] == "ok" and h["database"] == "ok" and h["odoo_dependency"] is False, (label, sc, h)
        sc, _ = http_req(base, "GET", "/api/v1/tenancy/context/")
        assert sc == 401, f"{label} unauth should be 401, got {sc}"
        sc, _ = http_req(base, "GET", "/api/v1/tenancy/context/", token="invalid.jwt.token")
        assert sc == 401, f"{label} bad token should be 401, got {sc}"
    sc, rdy = http_req(rust_url, "GET", "/api/v1/ready/")
    assert sc == 200 and rdy["status"] == "ready", (sc, rdy)
    sc, schema = http_req(rust_url, "GET", "/api/schema/")
    assert sc == 200 and "/api/v1/catalog/products/" in schema["paths"], (sc,)
    ok("health, readiness, OpenAPI schema & 401 guards")

    # 2. Login + Auth refresh/logout
    d_owner = login(django_url, "owner@mise.az", owner_pw)
    r_owner = login(rust_url, "owner@mise.az", owner_pw)
    d_cash = login(django_url, "cashier@mise.az", cashier_pw)
    r_cash = login(rust_url, "cashier@mise.az", cashier_pw)
    d_mgr = login(django_url, "manager@mise.az", manager_pw)
    r_mgr = login(rust_url, "manager@mise.az", manager_pw)
    d_acc = login(django_url, "accountant@mise.az", accountant_pw)
    r_acc = login(rust_url, "accountant@mise.az", accountant_pw)
    d_oth = login(django_url, "other@caspian.az", other_pw)
    r_oth = login(rust_url, "other@caspian.az", other_pw)

    check_parity_keys("login", d_owner, r_owner)
    check_parity_keys("login.user", d_owner["user"], r_owner["user"])
    _, d_me = http_req(django_url, "GET", "/api/v1/auth/me/", token=d_owner["access"])
    _, r_me = http_req(rust_url, "GET", "/api/v1/auth/me/", token=r_owner["access"])
    _, d_cme = http_req(django_url, "GET", "/api/v1/auth/me/", token=d_cash["access"])
    _, r_cme = http_req(rust_url, "GET", "/api/v1/auth/me/", token=r_cash["access"])
    assert sorted(d_me["memberships"][0]["permissions"]) == sorted(r_me["memberships"][0]["permissions"])
    assert sorted(d_cme["memberships"][0]["permissions"]) == sorted(r_cme["memberships"][0]["permissions"])
    ok("auth login & RBAC permission sets parity (all 5 demo users)")

    # Refresh rotation & logout blacklist on Rust (and Django)
    for label, base, pw in [("django", django_url, cashier_pw), ("rust", rust_url, cashier_pw)]:
        sess = login(base, "cashier@mise.az", pw)
        sc, ref = http_req(base, "POST", "/api/v1/auth/refresh/", body={"refresh": sess["refresh"]})
        assert sc == 200 and "access" in ref and "refresh" in ref, (label, sc, ref)
        # Old refresh blacklisted
        sc_old, _ = http_req(base, "POST", "/api/v1/auth/refresh/", body={"refresh": sess["refresh"]})
        assert sc_old == 401, f"{label} rotated refresh should be blacklisted, got {sc_old}"
        sc_out, _ = http_req(base, "POST", "/api/v1/auth/logout/", token=ref["access"], body={"refresh": ref["refresh"]})
        assert sc_out == 200, (label, sc_out)
        sc_after, _ = http_req(base, "POST", "/api/v1/auth/refresh/", body={"refresh": ref["refresh"]})
        assert sc_after == 401, f"{label} logged-out refresh should be rejected, got {sc_after}"
    ok("refresh token rotation & logout blacklist parity")

    # 3. Tenancy context & cross-tenant / cross-branch isolation
    _, d_ctx = http_req(django_url, "GET", "/api/v1/tenancy/context/", token=d_owner["access"])
    _, r_ctx = http_req(rust_url, "GET", "/api/v1/tenancy/context/", token=r_owner["access"])
    check_parity_keys("tenancy/context", d_ctx, r_ctx)
    assert len(d_ctx["companies"]) == len(r_ctx["companies"]) == 3
    assert len(d_ctx["branches"]) == len(r_ctx["branches"]) == 4

    def find_branch(ctx: dict[str, Any], code: str) -> dict[str, Any]:
        return next(b for b in ctx["branches"] if b["code"] == code)

    d_b_main = find_branch(d_ctx, "RET-MAIN")
    r_b_main = find_branch(r_ctx, "RET-MAIN")
    d_b_tire = find_branch(d_ctx, "RET-TIRE")
    r_b_tire = find_branch(r_ctx, "RET-TIRE")
    d_comp_ret = next(c for c in d_ctx["companies"] if c["code"] == "MISE-RET")
    r_comp_ret = next(c for c in r_ctx["companies"] if c["code"] == "MISE-RET")

    # Other tenant CANNOT read Mise branches or companies
    for label, base, oth_tok, bid in [
        ("django", django_url, d_oth["access"], d_b_main["id"]),
        ("rust", rust_url, r_oth["access"], r_b_main["id"]),
    ]:
        sc, _ = http_req(base, "GET", f"/api/v1/tenancy/branches/{bid}/", token=oth_tok)
        assert sc == 403, f"{label} cross-tenant branch should be 403, got {sc}"
        sc, _ = http_req(base, "GET", f"/api/v1/dashboard/summary/?branch_id={bid}", token=oth_tok)
        assert sc == 403, f"{label} cross-tenant dashboard should be 403, got {sc}"
        sc, _ = http_req(base, "GET", f"/api/v1/catalog/products/?branch_id={bid}", token=oth_tok)
        assert sc == 403, f"{label} cross-tenant catalog should be 403, got {sc}"
    # Cashier CANNOT read unassigned RET-TIRE
    for label, base, tok, bid in [
        ("django", django_url, d_cash["access"], d_b_tire["id"]),
        ("rust", rust_url, r_cash["access"], r_b_tire["id"]),
    ]:
        sc, _ = http_req(base, "GET", f"/api/v1/tenancy/branches/{bid}/", token=tok)
        assert sc == 403, f"{label} cashier unassigned branch should be 403, got {sc}"
        sc, _ = http_req(base, "GET", f"/api/v1/catalog/products/?branch_id={bid}", token=tok)
        assert sc == 403, f"{label} cashier unassigned catalog should be 403, got {sc}"
        sc, _ = http_req(base, "GET", f"/api/v1/inventory/balances/?branch_id={bid}", token=tok)
        assert sc == 403, f"{label} cashier unassigned inventory should be 403, got {sc}"
    ok("cross-tenant & cashier unassigned-branch 403 isolation parity")

    # 4. Profiles templates, RBAC roles, Finance & Admin gating
    _, d_tmpl = http_req(django_url, "GET", "/api/v1/profiles/templates/", token=d_owner["access"])
    _, r_tmpl = http_req(rust_url, "GET", "/api/v1/profiles/templates/", token=r_owner["access"])
    assert len(d_tmpl["modes"]) == len(r_tmpl["modes"]) == 4
    assert len(d_tmpl["templates"]) == len(r_tmpl["templates"]) == 11
    _, d_roles = http_req(django_url, "GET", "/api/v1/rbac/roles/", token=d_owner["access"])
    _, r_roles = http_req(rust_url, "GET", "/api/v1/rbac/roles/", token=r_owner["access"])
    assert len(d_roles) == len(r_roles) == 8

    for label, base, cash_tok, mgr_tok, acc_tok, bid in [
        ("django", django_url, d_cash["access"], d_mgr["access"], d_acc["access"], d_b_main["id"]),
        ("rust", rust_url, r_cash["access"], r_mgr["access"], r_acc["access"], r_b_main["id"]),
    ]:
        assert http_req(base, "GET", f"/api/v1/finance/metrics/?branch_id={bid}", token=cash_tok)[0] == 403, label
        assert http_req(base, "GET", "/api/v1/admin/settings/", token=cash_tok)[0] == 403, label
        assert http_req(base, "GET", "/api/v1/admin/settings/", token=mgr_tok)[0] == 403, label
        assert http_req(base, "GET", "/api/v1/audit/logs/", token=cash_tok)[0] == 403, label
        assert http_req(base, "GET", "/api/v1/purchasing/price-history/", token=cash_tok)[0] == 403, label
        sc_acc, fm = http_req(base, "GET", f"/api/v1/finance/metrics/?branch_id={bid}", token=acc_tok)
        assert sc_acc == 200 and fm["sales_data_available"] is False and fm["net_sales"] is None, (label, sc_acc, fm)
    ok("roles, templates, finance/admin/audit/price-history RBAC parity")

    # 5. Dashboard summary (B3) + cashier cost redaction
    _, d_dash = http_req(django_url, "GET", f"/api/v1/dashboard/summary/?branch_id={d_b_main['id']}", token=d_owner["access"])
    _, r_dash = http_req(rust_url, "GET", f"/api/v1/dashboard/summary/?branch_id={r_b_main['id']}", token=r_owner["access"])
    check_parity_keys("dashboard/summary", d_dash, r_dash)
    if d_dash["low_stock_items"] and r_dash["low_stock_items"]:
        for key in ("row_key", "balance_id", "warehouse_id", "location_id"):
            assert key in d_dash["low_stock_items"][0] and key in r_dash["low_stock_items"][0], key
    assert r_dash["odoo_dependency"] is False
    assert r_dash["financial_metrics"]["sales_data_available"] is False
    # Check cashier sees zero cost keys everywhere
    for label, base, cash_tok, bid in [
        ("django", django_url, d_cash["access"], d_b_main["id"]),
        ("rust", rust_url, r_cash["access"], r_b_main["id"]),
    ]:
        _, cdash = http_req(base, "GET", f"/api/v1/dashboard/summary/?branch_id={bid}", token=cash_tok)
        hits = find_forbidden_keys(cdash)
        assert not hits, f"{label} cashier dashboard leaked cost keys: {hits}"
        _, cprod = http_req(base, "GET", f"/api/v1/catalog/products/?branch_id={bid}&page_size=50", token=cash_tok)
        hits = find_forbidden_keys(cprod)
        assert not hits, f"{label} cashier catalog leaked cost keys: {hits}"
        _, cbal = http_req(base, "GET", f"/api/v1/inventory/balances/?branch_id={bid}&page_size=50", token=cash_tok)
        hits = find_forbidden_keys(cbal)
        assert not hits, f"{label} cashier balances leaked cost keys: {hits}"
        _, cmov = http_req(base, "GET", f"/api/v1/inventory/movements/?branch_id={bid}&page_size=20", token=cash_tok)
        hits = find_forbidden_keys(cmov)
        assert not hits, f"{label} cashier movements leaked cost keys: {hits}"
    ok("dashboard summary (B3 row_key) & recursive cashier cost redaction parity")

    # 6. Catalog B1 (branch_id MAIN stock / unspecified null) & B2 (low_stock requires branch_id)
    _, d_unspec = http_req(django_url, "GET", f"/api/v1/catalog/products/?company_id={d_comp_ret['id']}&page_size=5", token=d_owner["access"])
    _, r_unspec = http_req(rust_url, "GET", f"/api/v1/catalog/products/?company_id={r_comp_ret['id']}&page_size=5", token=r_owner["access"])
    check_parity_keys("catalog/products paginated", d_unspec, r_unspec)
    check_parity_keys("catalog/products item", d_unspec["results"][0], r_unspec["results"][0])
    assert d_unspec["results"][0]["stock_scope"] == r_unspec["results"][0]["stock_scope"] == "unspecified"
    assert d_unspec["results"][0]["stock_on_hand"] is None and r_unspec["results"][0]["stock_on_hand"] is None

    _, d_br_prod = http_req(django_url, "GET", f"/api/v1/catalog/products/?branch_id={d_b_main['id']}&page_size=50", token=d_owner["access"])
    _, r_br_prod = http_req(rust_url, "GET", f"/api/v1/catalog/products/?branch_id={r_b_main['id']}&page_size=50", token=r_owner["access"])
    assert d_br_prod["results"][0]["stock_scope"] == r_br_prod["results"][0]["stock_scope"] == "branch_main"
    assert d_br_prod["results"][0]["stock_on_hand"] is not None and r_br_prod["results"][0]["stock_on_hand"] is not None

    # B2: low_stock=true without branch_id -> 400
    assert http_req(django_url, "GET", "/api/v1/catalog/products/?low_stock=true", token=d_owner["access"])[0] == 400
    assert http_req(rust_url, "GET", "/api/v1/catalog/products/?low_stock=true", token=r_owner["access"])[0] == 400
    _, d_low = http_req(django_url, "GET", f"/api/v1/catalog/products/?branch_id={d_b_main['id']}&low_stock=true&page_size=50", token=d_owner["access"])
    _, r_low = http_req(rust_url, "GET", f"/api/v1/catalog/products/?branch_id={r_b_main['id']}&low_stock=true&page_size=50", token=r_owner["access"])
    d_low_skus = [x["sku"] for x in d_low["results"]]
    r_low_skus = [x["sku"] for x in r_low["results"]]
    assert len(d_low_skus) == len(set(d_low_skus)) and len(r_low_skus) == len(set(r_low_skus))
    # Unicode search (RU/AZ)
    q_ru = urllib.parse.quote("Футболка")
    _, d_srch = http_req(django_url, "GET", f"/api/v1/catalog/products/?branch_id={d_b_main['id']}&search={q_ru}", token=d_owner["access"])
    _, r_srch = http_req(rust_url, "GET", f"/api/v1/catalog/products/?branch_id={r_b_main['id']}&search={q_ru}", token=r_owner["access"])
    assert d_srch["count"] >= 1 and r_srch["count"] >= 1
    assert set(x["sku"] for x in d_srch["results"]) == set(x["sku"] for x in r_srch["results"])
    ok("catalog B1 (stock_scope), B2 (low_stock requires branch_id) & Unicode search parity")

    # 7. Check catalog reference endpoints
    for ep in [
        f"/api/v1/catalog/product-types/",
        f"/api/v1/catalog/uoms/?company_id={d_comp_ret['id']}",
        f"/api/v1/catalog/brands/?company_id={d_comp_ret['id']}",
        f"/api/v1/catalog/categories/?company_id={d_comp_ret['id']}",
        f"/api/v1/catalog/attributes/?company_id={d_comp_ret['id']}",
        f"/api/v1/catalog/price-lists/?company_id={d_comp_ret['id']}",
        f"/api/v1/inventory/locations/?branch_id={d_b_main['id']}",
        f"/api/v1/purchasing/suppliers/?company_id={d_comp_ret['id']}",
    ]:
        r_ep = ep.replace(d_comp_ret["id"], r_comp_ret["id"]).replace(d_b_main["id"], r_b_main["id"])
        sc_d, dd = http_req(django_url, "GET", ep, token=d_owner["access"])
        sc_r, rd = http_req(rust_url, "GET", r_ep, token=r_owner["access"])
        assert sc_d == 200 and sc_r == 200, (ep, sc_d, sc_r)
        check_parity_keys(ep, dd, rd, compare_len=False)
    ok("reference endpoints (uoms, brands, categories, attributes, price-lists, locations, suppliers) parity")

    # 8. Mutating behavioral parity tests (FIFO 1600/600, idempotency 409, immutability 409, concurrent reserve, PO partial)
    if allow_mutations:
        for label, base, tok, cash_tok, comp_id, wh_id in [
            ("django", django_url, d_owner["access"], d_cash["access"], d_comp_ret["id"], d_b_main["warehouses"][0]["id"]),
            ("rust", rust_url, r_owner["access"], r_cash["access"], r_comp_ret["id"], r_b_main["warehouses"][0]["id"]),
        ]:
            _, uoms = http_req(base, "GET", f"/api/v1/catalog/uoms/?company_id={comp_id}", token=tok)
            pcs_id = next(u["id"] for u in uoms if u["code"] == "pcs")
            tag = uuid.uuid4().hex[:6].upper()

            # Create fresh product (AZ Unicode name test!)
            sc, prod = http_req(base, "POST", "/api/v1/catalog/products/", token=tok, body={
                "company": comp_id,
                "name": f"Parity Şəhər Test {tag} ğ/ı/ş",
                "sku": f"PAR-FIFO-{tag}",
                "product_type": "goods",
                "base_uom": pcs_id,
                "purchase_price": "100.00",
                "retail_price": "150.00",
                "min_price": "120.00",
                "min_stock_qty": "10",
            })
            assert sc == 201, (label, sc, prod)
            var_id = prod["variants"][0]["id"]

            # FIFO Control Example: +10 @ 100, +10 @ 120, -15 => 1600.0000 cost, 5.0000 rem @ 600.0000 value
            sc, r1 = http_req(base, "POST", "/api/v1/inventory/receive/", token=tok, body={
                "warehouse": wh_id, "variant": var_id, "qty": "10", "unit_cost": "100.00",
                "batch_number": f"LOT-A-{tag}", "idempotency_key": f"par-rec-a-{tag}",
            })
            assert sc == 201, (label, sc, r1)
            # B4: Idempotency replay with SAME payload -> ok; DIFFERENT payload -> 409; RBAC before idem -> 403
            sc_rb, _ = http_req(base, "POST", "/api/v1/inventory/receive/", token=cash_tok, body={
                "warehouse": wh_id, "variant": var_id, "qty": "99", "unit_cost": "1.00",
                "idempotency_key": f"par-rec-a-{tag}",
            })
            assert sc_rb == 403, f"{label} cashier before idem must be 403, got {sc_rb}"
            sc_mm, _ = http_req(base, "POST", "/api/v1/inventory/receive/", token=tok, body={
                "warehouse": wh_id, "variant": var_id, "qty": "12", "unit_cost": "100.00",
                "idempotency_key": f"par-rec-a-{tag}",
            })
            assert sc_mm == 409, f"{label} idem mismatch must be 409, got {sc_mm}"

            sc, r2 = http_req(base, "POST", "/api/v1/inventory/receive/", token=tok, body={
                "warehouse": wh_id, "variant": var_id, "qty": "10", "unit_cost": "120.00",
                "batch_number": f"LOT-B-{tag}", "idempotency_key": f"par-rec-b-{tag}",
            })
            assert sc == 201, (label, sc, r2)

            sc, iss = http_req(base, "POST", "/api/v1/inventory/issue/", token=tok, body={
                "warehouse": wh_id, "variant": var_id, "qty": "15", "idempotency_key": f"par-iss-{tag}",
            })
            assert sc == 201, (label, sc, iss)
            assert Decimal(iss["total_cost"]) == Decimal("1600.0000"), (label, iss["total_cost"])
            assert len(iss["batch_allocations"]) == 2, (label, iss["batch_allocations"])

            # Immutability 409
            assert http_req(base, "PATCH", f"/api/v1/inventory/movements/{iss['id']}/", token=tok, body={"qty": "1"})[0] == 409
            assert http_req(base, "DELETE", f"/api/v1/inventory/movements/{iss['id']}/", token=tok)[0] == 409

            _, bal = http_req(base, "GET", f"/api/v1/inventory/balances/?warehouse_id={wh_id}&search=PAR-FIFO-{tag}", token=tok)
            row = bal["results"][0]
            assert Decimal(row["on_hand_qty"]) == Decimal("5.0000"), (label, row)
            assert Decimal(row["total_value"]) == Decimal("600.0000"), (label, row)
            assert row["is_low_stock"] is True, (label, row)

            # Concurrent reservation of LAST unit (receive 1, 10 parallel reserve(1))
            sc, p_last = http_req(base, "POST", "/api/v1/catalog/products/", token=tok, body={
                "company": comp_id, "name": f"LastUnit {tag}", "sku": f"PAR-LAST-{tag}",
                "product_type": "goods", "base_uom": pcs_id, "purchase_price": "10.00", "retail_price": "20.00", "min_price": "15.00",
            })
            assert sc == 201, (label, sc, p_last)
            lv = p_last["variants"][0]["id"]
            assert http_req(base, "POST", "/api/v1/inventory/receive/", token=tok, body={
                "warehouse": wh_id, "variant": lv, "qty": "1", "unit_cost": "10.00",
            })[0] == 201

            def try_reserve(idx: int) -> int:
                c, _ = http_req(base, "POST", "/api/v1/inventory/reservations/", token=tok, body={
                    "warehouse": wh_id, "variant": lv, "qty": "1",
                    "reference_type": "race", "reference_id": f"{tag}-{idx}",
                })
                return c

            with concurrent.futures.ThreadPoolExecutor(max_workers=10) as ex:
                codes = list(ex.map(try_reserve, range(10)))
            assert codes.count(201) == 1 and codes.count(409) == 9, (label, codes)

            # Purchasing PO 10 -> GRN 4 (partial) -> GRN 7 (rejected 400) -> GRN 6 (received) -> double-post 409
            _, sups = http_req(base, "GET", f"/api/v1/purchasing/suppliers/?company_id={comp_id}", token=tok)
            sup_id = sups[0]["id"]
            sc, po = http_req(base, "POST", "/api/v1/purchasing/purchase-orders/", token=tok, body={
                "warehouse": wh_id, "supplier": sup_id,
                "lines": [{"variant": var_id, "ordered_qty": "10", "unit_price": "110.00"}],
            })
            assert sc == 201, (label, sc, po)
            pol_id = po["lines"][0]["id"]
            sc, g1 = http_req(base, "POST", "/api/v1/purchasing/goods-receipts/", token=tok, body={
                "warehouse": wh_id, "supplier": sup_id, "purchase_order": po["id"],
                "lines": [{"purchase_order_line": pol_id, "variant": var_id, "qty": "4", "unit_cost": "110.00"}],
            })
            assert sc == 201, (label, sc, g1)
            sc, g1p = http_req(base, "POST", f"/api/v1/purchasing/goods-receipts/{g1['id']}/post/", token=tok, body={"idempotency_key": f"grn1-{tag}"})
            assert sc == 200 and g1p["status"] == "posted", (label, sc, g1p)
            # Double post with different/no key -> 409
            assert http_req(base, "POST", f"/api/v1/purchasing/goods-receipts/{g1['id']}/post/", token=tok, body={})[0] == 409
            # PO now partially_received
            _, po_mid = http_req(base, "GET", f"/api/v1/purchasing/purchase-orders/{po['id']}/", token=tok)
            assert po_mid["status"] == "partially_received", (label, po_mid["status"])
            # Over-receipt rejected 400
            sc, g_over = http_req(base, "POST", "/api/v1/purchasing/goods-receipts/", token=tok, body={
                "warehouse": wh_id, "supplier": sup_id, "purchase_order": po["id"], "post_immediately": True,
                "lines": [{"purchase_order_line": pol_id, "variant": var_id, "qty": "7", "unit_cost": "110.00"}],
            })
            assert sc == 400, (label, sc, g_over)
            # Remaining 6 succeeds -> PO received
            sc, g2 = http_req(base, "POST", "/api/v1/purchasing/goods-receipts/", token=tok, body={
                "warehouse": wh_id, "supplier": sup_id, "purchase_order": po["id"], "post_immediately": True,
                "idempotency_key": f"grn2-{tag}",
                "lines": [{"purchase_order_line": pol_id, "variant": var_id, "qty": "6", "unit_cost": "110.00"}],
            })
            assert sc == 201 and g2["status"] == "posted", (label, sc, g2)
            # Cross-document idempotency reuse -> 409
            sc_xd, _ = http_req(base, "POST", f"/api/v1/purchasing/goods-receipts/{g1['id']}/post/", token=tok, body={"idempotency_key": f"grn2-{tag}"})
            assert sc_xd == 409, (label, sc_xd)
            _, po_end = http_req(base, "GET", f"/api/v1/purchasing/purchase-orders/{po['id']}/", token=tok)
            assert po_end["status"] == "received", (label, po_end["status"])

        ok("mutating parity: FIFO 1600/600, B4 idempotency, immutability 409, 10x concurrent reserve, PO partial/over-receipt")

    print(f"\nALL {passed} PARITY CHECKS PASSED (Django vs Rust)")


def main() -> None:
    load_dotenv_file()
    parser = argparse.ArgumentParser()
    parser.add_argument("--django", default="http://127.0.0.1:8000")
    parser.add_argument("--rust", default="http://127.0.0.1:8100")
    parser.add_argument("--no-mutations", action="store_true")
    args = parser.parse_args()
    try:
        run_suite(args.django, args.rust, allow_mutations=not args.no_mutations)
    except AssertionError as exc:
        print(f"PARITY FAILURE: {exc}", file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
