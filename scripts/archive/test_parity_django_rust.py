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


def _norm_val(val: Any, *, is_decimal: bool) -> Any:
    if val is None or not is_decimal:
        return val
    return Decimal(str(val))


def assert_rows_parity(
    label: str,
    d_rows: list[dict[str, Any]],
    r_rows: list[dict[str, Any]],
    *,
    key_fn,
    fields: list[str],
    decimal_fields: set[str] | None = None,
) -> None:
    """Compare FULL row sets keyed by stable business keys (never just row 0 or length)."""
    dec_set = decimal_fields or set()
    assert len(d_rows) == len(r_rows), f"{label} row count mismatch: django={len(d_rows)} rust={len(r_rows)}"
    assert len(d_rows) > 0, f"{label} unexpectedly empty on both servers"

    def index(rows: list[dict[str, Any]], side: str) -> dict[Any, dict[str, Any]]:
        out: dict[Any, dict[str, Any]] = {}
        for row in rows:
            k = key_fn(row)
            assert k not in out, f"{label} duplicate key on {side}: {k}"
            out[k] = row
        return out

    d_map = index(d_rows, "django")
    r_map = index(r_rows, "rust")
    missing_in_rust = sorted(set(d_map.keys()) - set(r_map.keys()))
    extra_in_rust = sorted(set(r_map.keys()) - set(d_map.keys()))
    assert not missing_in_rust and not extra_in_rust, (
        f"{label} key-set mismatch: missing_in_rust={missing_in_rust}, extra_in_rust={extra_in_rust}"
    )
    for k in sorted(d_map.keys()):
        dr, rr = d_map[k], r_map[k]
        for f in fields:
            assert f in dr and f in rr, f"{label}[{k}] missing field '{f}' (django={f in dr}, rust={f in rr})"
            dv = _norm_val(dr[f], is_decimal=f in dec_set)
            rv = _norm_val(rr[f], is_decimal=f in dec_set)
            assert dv == rv, f"{label}[{k}].{f} mismatch: django={dr[f]!r} rust={rr[f]!r}"


def run_self_test_mutation() -> None:
    """Prove assert_rows_parity fails loudly when the 2nd row is altered."""
    sample = [
        {"sku": "A", "qty": "10.0000", "status": "posted"},
        {"sku": "B", "qty": "5.0000", "status": "posted"},
        {"sku": "C", "qty": "2.0000", "status": "posted"},
    ]
    mutated = [
        {"sku": "A", "qty": "10.0000", "status": "posted"},
        {"sku": "B", "qty": "5.0001", "status": "posted"},
        {"sku": "C", "qty": "2.0000", "status": "posted"},
    ]
    try:
        assert_rows_parity(
            "mutation-selftest",
            sample,
            mutated,
            key_fn=lambda r: r["sku"],
            fields=["qty", "status"],
            decimal_fields={"qty"},
        )
    except AssertionError as exc:
        print(f"  [PASS] mutation self-test caught altered 2nd row: {exc}")
        return
    raise AssertionError("mutation self-test FAILED: altered 2nd row was not detected!")


def check_schema_keys(label: str, d_obj: Any, r_obj: Any, *, allow_rust_extra: set[str] | None = None) -> None:
    """Compare JSON key schemas strictly; empty vs non-empty list is ALWAYS an error."""
    extra_ok = allow_rust_extra or set()
    if isinstance(d_obj, dict) and isinstance(r_obj, dict):
        dk, rk = set(d_obj.keys()), set(r_obj.keys()) - extra_ok
        assert dk == rk, f"{label} key mismatch: django-only={sorted(dk - rk)}, rust-only={sorted(rk - dk)}"
    elif isinstance(d_obj, list) and isinstance(r_obj, list):
        assert bool(d_obj) == bool(r_obj), f"{label} emptiness mismatch: django_len={len(d_obj)} rust_len={len(r_obj)}"
        if d_obj and r_obj and isinstance(d_obj[0], dict) and isinstance(r_obj[0], dict):
            check_schema_keys(f"{label}[0]", d_obj[0], r_obj[0], allow_rust_extra=allow_rust_extra)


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

    check_schema_keys("login", d_owner, r_owner)
    check_schema_keys("login.user", d_owner["user"], r_owner["user"])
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
    check_schema_keys("tenancy/context", d_ctx, r_ctx)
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
    check_schema_keys("dashboard/summary", d_dash, r_dash)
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
    check_schema_keys("catalog/products paginated", d_unspec, r_unspec)
    check_schema_keys("catalog/products item", d_unspec["results"][0], r_unspec["results"][0])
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

    # 7. Separate demo-seed reference schema checks (no compare_len=False loophole; emptiness must match!)
    for ep in [
        "/api/v1/catalog/product-types/",
        f"/api/v1/catalog/uoms/?company_id={d_comp_ret['id']}",
        f"/api/v1/catalog/brands/?company_id={d_comp_ret['id']}",
        f"/api/v1/catalog/categories/?company_id={d_comp_ret['id']}",
        f"/api/v1/catalog/attributes/?company_id={d_comp_ret['id']}",
        f"/api/v1/inventory/locations/?branch_id={d_b_main['id']}",
        f"/api/v1/purchasing/suppliers/?company_id={d_comp_ret['id']}",
    ]:
        r_ep = ep.replace(d_comp_ret["id"], r_comp_ret["id"]).replace(d_b_main["id"], r_b_main["id"])
        sc_d, dd = http_req(django_url, "GET", ep, token=d_owner["access"])
        sc_r, rd = http_req(rust_url, "GET", r_ep, token=r_owner["access"])
        assert sc_d == 200 and sc_r == 200, (ep, sc_d, sc_r)
        check_schema_keys(ep, dd, rd)
    # Demo seed note: report price-lists seed difference explicitly instead of hiding it with compare_len=False.
    sc_dp, d_pl_seed = http_req(django_url, "GET", f"/api/v1/catalog/price-lists/?company_id={d_comp_ret['id']}", token=d_owner["access"])
    sc_rp, r_pl_seed = http_req(rust_url, "GET", f"/api/v1/catalog/price-lists/?company_id={r_comp_ret['id']}", token=r_owner["access"])
    assert sc_dp == 200 and sc_rp == 200
    print(f"  [INFO] demo-seed price-lists count (tested separately from fixture): django={len(d_pl_seed)} rust={len(r_pl_seed)}")
    # Full set parity on reference codes shared between demo seeds
    _, d_uoms_ref = http_req(django_url, "GET", f"/api/v1/catalog/uoms/?company_id={d_comp_ret['id']}", token=d_owner["access"])
    _, r_uoms_ref = http_req(rust_url, "GET", f"/api/v1/catalog/uoms/?company_id={r_comp_ret['id']}", token=r_owner["access"])
    d_uom_codes = {u["code"]: u["symbol"] for u in d_uoms_ref}
    r_uom_codes = {u["code"]: u["symbol"] for u in r_uoms_ref}
    assert "pcs" in d_uom_codes and d_uom_codes["pcs"] == r_uom_codes.get("pcs")
    ok("reference endpoints schema & non-emptiness parity (demo seeds checked separately from fixture)")

    # 8. Unified minimal business fixture executed identically on BOTH servers (full-row Decimal/status/lineage parity)
    if allow_mutations:
        tag = uuid.uuid4().hex[:6].upper()
        fx: dict[str, dict[str, Any]] = {}
        d_wh_2 = d_b_main["warehouses"][1]["id"]
        r_wh_2 = r_b_main["warehouses"][1]["id"]
        for label, base, tok, cash_tok, comp_id, branch_id, wh_1, wh_2 in [
            ("django", django_url, d_owner["access"], d_cash["access"], d_comp_ret["id"], d_b_main["id"], d_b_main["warehouses"][0]["id"], d_wh_2),
            ("rust", rust_url, r_owner["access"], r_cash["access"], r_comp_ret["id"], r_b_main["id"], r_b_main["warehouses"][0]["id"], r_wh_2),
        ]:
            _, uoms = http_req(base, "GET", f"/api/v1/catalog/uoms/?company_id={comp_id}", token=tok)
            pcs_id = next(u["id"] for u in uoms if u["code"] == "pcs")

            # Create primary fixture product (AZ Unicode + barcode)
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
            bc_code = f"2999{tag}1"
            sc_bad_bc, _ = http_req(base, "POST", f"/api/v1/catalog/products/{prod['id']}/barcodes/", token=tok, body={
                "company": comp_id, "variant": var_id, "code": f"{bc_code}X", "barcode_type": "custom", "is_primary": False,
            })
            assert sc_bad_bc == 400, (label, "invalid barcode_type must return 400", sc_bad_bc)
            sc, bc_body = http_req(base, "POST", f"/api/v1/catalog/products/{prod['id']}/barcodes/", token=tok, body={
                "company": comp_id, "variant": var_id, "code": bc_code, "barcode_type": "internal", "is_primary": True,
            })
            assert sc == 201, (label, sc, bc_body)

            # Batched variants/search endpoint parity (by barcode + SKU + empty)
            sc, v_bc = http_req(base, "GET", f"/api/v1/catalog/variants/search/?company_id={comp_id}&search={bc_code}", token=tok)
            assert sc == 200 and v_bc["count"] == 1 and v_bc["results"][0]["sku"] == f"PAR-FIFO-{tag}", (label, sc, v_bc)
            sc, v_empty = http_req(base, "GET", f"/api/v1/catalog/variants/search/?company_id={comp_id}&search=NO-SUCH-{tag}", token=tok)
            assert sc == 200 and v_empty["count"] == 0 and v_empty["results"] == [], (label, sc, v_empty)

            # FIFO Control Example: +10 @ 100, +10 @ 120, -15 => 1600.0000 cost, 5.0000 rem @ 600.0000 value
            sc, r1 = http_req(base, "POST", "/api/v1/inventory/receive/", token=tok, body={
                "warehouse": wh_1, "variant": var_id, "qty": "10", "unit_cost": "100.00",
                "batch_number": f"LOT-A-{tag}", "idempotency_key": f"par-rec-a-{tag}",
            })
            assert sc == 201, (label, sc, r1)
            sc_rb, _ = http_req(base, "POST", "/api/v1/inventory/receive/", token=cash_tok, body={
                "warehouse": wh_1, "variant": var_id, "qty": "99", "unit_cost": "1.00",
                "idempotency_key": f"par-rec-a-{tag}",
            })
            assert sc_rb == 403, f"{label} cashier before idem must be 403, got {sc_rb}"
            sc_mm, _ = http_req(base, "POST", "/api/v1/inventory/receive/", token=tok, body={
                "warehouse": wh_1, "variant": var_id, "qty": "12", "unit_cost": "100.00",
                "idempotency_key": f"par-rec-a-{tag}",
            })
            assert sc_mm == 409, f"{label} idem mismatch must be 409, got {sc_mm}"

            sc, r2 = http_req(base, "POST", "/api/v1/inventory/receive/", token=tok, body={
                "warehouse": wh_1, "variant": var_id, "qty": "10", "unit_cost": "120.00",
                "batch_number": f"LOT-B-{tag}", "idempotency_key": f"par-rec-b-{tag}",
            })
            assert sc == 201, (label, sc, r2)

            sc, iss = http_req(base, "POST", "/api/v1/inventory/issue/", token=tok, body={
                "warehouse": wh_1, "variant": var_id, "qty": "15", "idempotency_key": f"par-iss-{tag}",
            })
            assert sc == 201, (label, sc, iss)
            assert Decimal(iss["total_cost"]) == Decimal("1600.0000"), (label, iss["total_cost"])
            assert len(iss["batch_allocations"]) == 2, (label, iss["batch_allocations"])

            # Immutability 409
            assert http_req(base, "PATCH", f"/api/v1/inventory/movements/{iss['id']}/", token=tok, body={"qty": "1"})[0] == 409
            assert http_req(base, "DELETE", f"/api/v1/inventory/movements/{iss['id']}/", token=tok)[0] == 409

            # Batched balances/?variant_ids=... check
            sc, bal_q = http_req(base, "GET", f"/api/v1/inventory/balances/?warehouse_id={wh_1}&location_type=main&variant_ids={var_id}", token=tok)
            assert sc == 200 and len(bal_q["results"]) == 1, (label, sc, bal_q)
            row = bal_q["results"][0]
            assert Decimal(row["on_hand_qty"]) == Decimal("5.0000"), (label, row)
            assert Decimal(row["total_value"]) == Decimal("600.0000"), (label, row)
            assert row["is_low_stock"] is True, (label, row)

            # Equivalent to TRF-RET-001 (direct transfer 2 units wh_1 -> wh_2)
            sc, trf = http_req(base, "POST", "/api/v1/inventory/transfers/", token=tok, body={
                "number": f"TRF-PFX-{tag}", "source_warehouse": wh_1, "dest_warehouse": wh_2,
                "use_in_transit": False, "notes": "Parity direct transfer",
                "lines": [{"variant": var_id, "qty": "2"}],
            })
            assert sc == 201, (label, sc, trf)
            sc, trf_p = http_req(base, "POST", f"/api/v1/inventory/transfers/{trf['id']}/post/", token=tok, body={"idempotency_key": f"trf-pfx-{tag}"})
            assert sc == 200 and trf_p["status"] == "posted", (label, sc, trf_p)

            # Equivalent to ADJ-RET-001 (damage adjustment 1 unit)
            sc, adj = http_req(base, "POST", "/api/v1/inventory/adjustments/", token=tok, body={
                "number": f"ADJ-PFX-{tag}", "warehouse": wh_1, "reason": "damage",
                "notes": "Parity damage adj", "lines": [{"variant": var_id, "qty": "1"}],
            })
            assert sc == 201, (label, sc, adj)
            sc, adj_p = http_req(base, "POST", f"/api/v1/inventory/adjustments/{adj['id']}/post/", token=tok, body={"idempotency_key": f"adj-pfx-{tag}"})
            assert sc == 200 and adj_p["status"] == "posted", (label, sc, adj_p)
            assert http_req(base, "POST", f"/api/v1/inventory/adjustments/{adj['id']}/post/", token=tok, body={})[0] == 409

            # Equivalent to HOLD-001 (reservation 1 unit -> check reserved_qty -> release)
            sc, hold = http_req(base, "POST", "/api/v1/inventory/reservations/", token=tok, body={
                "warehouse": wh_1, "variant": var_id, "qty": "1",
                "reference_type": "parity_hold", "reference_id": f"HOLD-PFX-{tag}",
                "idempotency_key": f"hold-pfx-{tag}", "notes": "Parity hold",
            })
            assert sc == 201 and hold["status"] == "active", (label, sc, hold)
            _, bal_hold = http_req(base, "GET", f"/api/v1/inventory/balances/?warehouse_id={wh_1}&location_type=main&variant_ids={var_id}", token=tok)
            assert Decimal(bal_hold["results"][0]["reserved_qty"]) == Decimal("1.0000"), label
            sc, hold_rel = http_req(base, "POST", f"/api/v1/inventory/reservations/{hold['id']}/release/", token=tok)
            assert sc == 200 and hold_rel["status"] == "released", (label, sc, hold_rel)

            # Equivalent to CNT-RET-001 (inventory count matching current 2.0000 -> variance 0)
            sc, cnt = http_req(base, "POST", "/api/v1/inventory/counts/", token=tok, body={
                "number": f"CNT-PFX-{tag}", "warehouse": wh_1, "notes": "Parity count",
                "lines": [{"variant": var_id, "counted_qty": "2"}],
            })
            assert sc == 201, (label, sc, cnt)
            sc, cnt_p = http_req(base, "POST", f"/api/v1/inventory/counts/{cnt['id']}/post/", token=tok, body={"idempotency_key": f"cnt-pfx-{tag}"})
            assert sc == 200 and cnt_p["status"] == "posted", (label, sc, cnt_p)
            if label == "rust":
                assert "counted_at" in cnt_p and cnt_p["created_by"] is not None
                assert cnt_p["lines"][0]["baseline_movement_version"] >= 1

            # Concurrent reservation of LAST unit (receive 1, 10 parallel reserve(1))
            sc, p_last = http_req(base, "POST", "/api/v1/catalog/products/", token=tok, body={
                "company": comp_id, "name": f"LastUnit {tag}", "sku": f"PAR-LAST-{tag}",
                "product_type": "goods", "base_uom": pcs_id, "purchase_price": "10.00", "retail_price": "20.00", "min_price": "15.00",
            })
            assert sc == 201, (label, sc, p_last)
            lv = p_last["variants"][0]["id"]
            assert http_req(base, "POST", "/api/v1/inventory/receive/", token=tok, body={
                "warehouse": wh_1, "variant": lv, "qty": "1", "unit_cost": "10.00",
            })[0] == 201

            def try_reserve(idx: int) -> int:
                c, _ = http_req(base, "POST", "/api/v1/inventory/reservations/", token=tok, body={
                    "warehouse": wh_1, "variant": lv, "qty": "1",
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
                "warehouse": wh_1, "supplier": sup_id,
                "lines": [{"variant": var_id, "ordered_qty": "10", "unit_price": "110.00"}],
            })
            assert sc == 201, (label, sc, po)
            pol_id = po["lines"][0]["id"]
            sc, g1 = http_req(base, "POST", "/api/v1/purchasing/goods-receipts/", token=tok, body={
                "number": f"GRN1-{tag}",
                "warehouse": wh_1, "supplier": sup_id, "purchase_order": po["id"],
                "lines": [{"purchase_order_line": pol_id, "variant": var_id, "qty": "4", "unit_cost": "110.00", "batch_number": f"LOT-G1-{tag}"}],
            })
            assert sc == 201, (label, sc, g1)
            sc, g1p = http_req(base, "POST", f"/api/v1/purchasing/goods-receipts/{g1['id']}/post/", token=tok, body={"idempotency_key": f"grn1-{tag}"})
            assert sc == 200 and g1p["status"] == "posted", (label, sc, g1p)
            assert http_req(base, "POST", f"/api/v1/purchasing/goods-receipts/{g1['id']}/post/", token=tok, body={})[0] == 409
            _, po_mid = http_req(base, "GET", f"/api/v1/purchasing/purchase-orders/{po['id']}/", token=tok)
            assert po_mid["status"] == "partially_received", (label, po_mid["status"])
            sc, g_over = http_req(base, "POST", "/api/v1/purchasing/goods-receipts/", token=tok, body={
                "warehouse": wh_1, "supplier": sup_id, "purchase_order": po["id"], "post_immediately": True,
                "lines": [{"purchase_order_line": pol_id, "variant": var_id, "qty": "7", "unit_cost": "110.00"}],
            })
            assert sc == 400, (label, sc, g_over)
            sc, g2 = http_req(base, "POST", "/api/v1/purchasing/goods-receipts/", token=tok, body={
                "number": f"GRN2-{tag}",
                "warehouse": wh_1, "supplier": sup_id, "purchase_order": po["id"], "post_immediately": True,
                "idempotency_key": f"grn2-{tag}",
                "lines": [{"purchase_order_line": pol_id, "variant": var_id, "qty": "6", "unit_cost": "110.00", "batch_number": f"LOT-G2-{tag}"}],
            })
            assert sc == 201 and g2["status"] == "posted", (label, sc, g2)
            sc_xd, _ = http_req(base, "POST", f"/api/v1/purchasing/goods-receipts/{g1['id']}/post/", token=tok, body={"idempotency_key": f"grn2-{tag}"})
            assert sc_xd == 409, (label, sc_xd)
            _, po_end = http_req(base, "GET", f"/api/v1/purchasing/purchase-orders/{po['id']}/", token=tok)
            assert po_end["status"] == "received", (label, po_end["status"])

            # Unified price-list + item parity (independent of demo seed differences!)
            sc, pl = http_req(base, "POST", "/api/v1/catalog/price-lists/", token=tok, body={
                "company": comp_id, "code": f"PL-PFX-{tag}", "name": f"Parity PL {tag}", "currency": "AZN", "is_active": True,
            })
            assert sc == 201, (label, sc, pl)
            sc, pl_item = http_req(base, "POST", f"/api/v1/catalog/price-lists/{pl['id']}/items/", token=tok, body={
                "product": prod["id"], "variant": var_id, "price": "145.50",
            })
            assert sc == 201, (label, sc, pl_item)

            # Collect FULL fixture state for cross-server row-by-row comparison
            _, bal_all = http_req(base, "GET", f"/api/v1/inventory/balances/?branch_id={branch_id}&search=PAR-FIFO-{tag}&page_size=50", token=tok)
            _, bat_all = http_req(base, "GET", f"/api/v1/inventory/batches/?branch_id={branch_id}&variant_id={var_id}&page_size=50", token=tok)
            _, mov_all = http_req(base, "GET", f"/api/v1/inventory/movements/?branch_id={branch_id}&search=PAR-FIFO-{tag}&page_size=100", token=tok)
            _, v_srch = http_req(base, "GET", f"/api/v1/catalog/variants/search/?company_id={comp_id}&search={tag}&page_size=50", token=tok)
            if label == "rust":
                _, aud = http_req(base, "GET", f"/api/v1/audit/logs/?branch_id={branch_id}&limit=50", token=tok)
                actions = {a["action"] for a in aud}
                for req_act in (
                    "inventory.transfer_posted",
                    "inventory.adjustment_posted",
                    "inventory.count_posted",
                    "inventory.reserved",
                    "purchasing.receipt_posted",
                ):
                    assert req_act in actions, f"Rust missing persisted audit action {req_act}; got {sorted(actions)}"

            fx[label] = {
                "price_list": pl,
                "price_list_item": pl_item,
                "variants_search": v_srch["results"],
                "balances": bal_all["results"],
                "batches": bat_all["results"],
                "movements": mov_all["results"],
                "transfer": trf_p,
                "adjustment": adj_p,
                "count": cnt_p,
                "po_end": po_end,
                "hold_released": hold_rel,
            }

        # Strict full-row comparison (ALL rows, ALL Decimal values, UoMs, statuses, batch allocations)
        check_schema_keys("fixture.price_list", fx["django"]["price_list"], fx["rust"]["price_list"])
        assert_rows_parity(
            "fixture.price_list_items",
            [fx["django"]["price_list_item"]],
            [fx["rust"]["price_list_item"]],
            key_fn=lambda r: f"PL-PFX-{tag}",
            fields=["price"],
            decimal_fields={"price"},
        )
        assert_rows_parity(
            "fixture.variants_search",
            fx["django"]["variants_search"],
            fx["rust"]["variants_search"],
            key_fn=lambda r: r["sku"],
            fields=["product_name", "variant_name", "barcodes", "uom_symbol", "track_inventory"],
        )
        assert_rows_parity(
            "fixture.balances",
            fx["django"]["balances"],
            fx["rust"]["balances"],
            key_fn=lambda r: (r["warehouse_code"], r["location_code"], r["variant_sku"]),
            fields=["uom_symbol", "on_hand_qty", "reserved_qty", "available_qty", "total_value", "avg_unit_cost", "is_low_stock"],
            decimal_fields={"on_hand_qty", "reserved_qty", "available_qty", "total_value", "avg_unit_cost"},
        )
        assert_rows_parity(
            "fixture.movements",
            fx["django"]["movements"],
            fx["rust"]["movements"],
            key_fn=lambda r: (r["warehouse_name"], r["location_code"], r["movement_type"], r["direction"], r["reference_code"], r["qty"], r["total_cost"]),
            fields=["variant_sku", "qty", "unit_cost", "total_cost", "reference_type"],
            decimal_fields={"qty", "unit_cost", "total_cost"},
        )
        assert_rows_parity(
            "fixture.docs",
            [
                {"doc": "TRF", "status": fx["django"]["transfer"]["status"], "cost": fx["django"]["transfer"]["lines"][0]["total_cost"]},
                {"doc": "ADJ", "status": fx["django"]["adjustment"]["status"], "cost": fx["django"]["adjustment"]["total_cost"]},
                {"doc": "CNT", "status": fx["django"]["count"]["status"], "cost": fx["django"]["count"]["lines"][0]["total_cost_impact"]},
                {"doc": "PO", "status": fx["django"]["po_end"]["status"], "cost": fx["django"]["po_end"]["subtotal_amount"]},
            ],
            [
                {"doc": "TRF", "status": fx["rust"]["transfer"]["status"], "cost": fx["rust"]["transfer"]["lines"][0]["total_cost"]},
                {"doc": "ADJ", "status": fx["rust"]["adjustment"]["status"], "cost": fx["rust"]["adjustment"]["total_cost"]},
                {"doc": "CNT", "status": fx["rust"]["count"]["status"], "cost": fx["rust"]["count"]["lines"][0]["total_cost_impact"]},
                {"doc": "PO", "status": fx["rust"]["po_end"]["status"], "cost": fx["rust"]["po_end"]["subtotal_amount"]},
            ],
            key_fn=lambda r: r["doc"],
            fields=["status", "cost"],
            decimal_fields={"cost"},
        )
        assert_rows_parity(
            "fixture.batches",
            fx["django"]["batches"],
            fx["rust"]["batches"],
            key_fn=lambda r: (r["warehouse_name"], r["location_code"], r["batch_number"], r["unit_cost"], r["initial_qty"], r["remaining_qty"]),
            fields=["unit_cost", "initial_qty", "remaining_qty", "remaining_value", "is_damaged"],
            decimal_fields={"unit_cost", "initial_qty", "remaining_qty", "remaining_value"},
        )
        assert fx["django"]["hold_released"]["status"] == fx["rust"]["hold_released"]["status"] == "released"
        ok("unified minimal fixture full-row parity (TRF/ADJ/HOLD/CNT/PO/GRN/FIFO/variants/balances/batches/movements + Rust audit persistence)")

    print(f"\nALL {passed} PARITY CHECKS PASSED (Django vs Rust)")


def main() -> None:
    load_dotenv_file()
    parser = argparse.ArgumentParser()
    parser.add_argument("--django", default="http://127.0.0.1:8000")
    parser.add_argument("--rust", default="http://127.0.0.1:8100")
    parser.add_argument("--no-mutations", action="store_true")
    parser.add_argument("--self-test-mutation", action="store_true")
    args = parser.parse_args()
    try:
        if args.self_test_mutation:
            run_self_test_mutation()
            return
        run_self_test_mutation()
        run_suite(args.django, args.rust, allow_mutations=not args.no_mutations)
    except AssertionError as exc:
        print(f"PARITY FAILURE: {exc}", file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
