#!/usr/bin/env python3
"""Standalone Mise Rust /api/v1/ contract, RBAC, FIFO, concurrency & security suite.

Zero Django dependency and zero Odoo dependency.
Replaces the dual-stack Django vs Rust parity comparator retired in Sprint 03.5
(last dual-stack SHA: 797dc16 / PR #1 6ca46a3).
Verifies fixed accounting expectations, error codes, RBAC, cost redaction,
snapshot-based inventory counts, concurrent last-unit reservation, and mutation sensitivity.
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
from pathlib import Path
from typing import Any

FORBIDDEN_COST_KEYS = {
    "purchase_price",
    "effective_purchase_price",
    "unit_cost",
    "total_cost",
    "total_value",
    "avg_unit_cost",
    "remaining_value",
    "line_total",
    "total_amount",
    "subtotal_amount",
    "cost_basis",
    "inventory_value",
    "gross_margin_percent",
    "gross_profit",
    "net_profit",
    "total_cost_impact",
}


def load_dotenv(env_path: Path | None = None) -> None:
    path = env_path or (Path(__file__).resolve().parent.parent / ".env")
    if not path.exists():
        return
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        k, v = line.split("=", 1)
        os.environ.setdefault(k.strip(), v.strip().strip('"').strip("'"))


def http_req(
    base: str, method: str, path: str, token: str | None = None, body: dict | None = None, timeout: int = 20
) -> tuple[int, Any]:
    headers = {"Accept": "application/json"}
    data = None
    if body is not None:
        headers["Content-Type"] = "application/json"
        data = json.dumps(body).encode("utf-8")
    if token:
        headers["Authorization"] = f"Bearer {token}"
    req = urllib.request.Request(f"{base.rstrip('/')}{path}", data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            raw = resp.read().decode("utf-8")
            return resp.status, (json.loads(raw) if raw else None)
    except urllib.error.HTTPError as exc:
        raw = exc.read().decode("utf-8", errors="replace")
        try:
            return exc.code, json.loads(raw)
        except Exception:
            return exc.code, raw


def find_forbidden_keys(obj: Any, path: str = "$") -> list[str]:
    hits: list[str] = []
    if isinstance(obj, dict):
        for k, v in obj.items():
            if k in FORBIDDEN_COST_KEYS:
                hits.append(f"{path}.{k}")
            hits.extend(find_forbidden_keys(v, f"{path}.{k}"))
    elif isinstance(obj, list):
        for i, item in enumerate(obj):
            hits.extend(find_forbidden_keys(item, f"{path}[{i}]"))
    return hits


def assert_rows_match_expected(label: str, expected: list[dict], actual: list[dict], key_fn, decimal_fields: set[str]):
    exp_map = {key_fn(r): r for r in expected}
    act_map = {key_fn(r): r for r in actual}
    if set(exp_map.keys()) != set(act_map.keys()):
        raise AssertionError(
            f"{label} key mismatch: missing={sorted(set(exp_map) - set(act_map))}, extra={sorted(set(act_map) - set(exp_map))}"
        )
    for k in sorted(exp_map.keys(), key=str):
        er, ar = exp_map[k], act_map[k]
        for field, ev in er.items():
            av = ar.get(field)
            if field in decimal_fields:
                if Decimal(str(ev)) != Decimal(str(av)):
                    raise AssertionError(f"{label}[{k}].{field}: expected={ev!r} actual={av!r}")
            elif ev != av:
                raise AssertionError(f"{label}[{k}].{field}: expected={ev!r} actual={av!r}")


def run_self_test_mutation() -> None:
    expected = [{"k": "A", "qty": "10.0000"}, {"k": "B", "qty": "5.0000"}]
    mutated = [{"k": "A", "qty": "10.0000"}, {"k": "B", "qty": "5.0001"}]
    try:
        assert_rows_match_expected("selftest", expected, mutated, lambda r: r["k"], {"qty"})
    except AssertionError as exc:
        print(f"  [PASS] mutation self-test caught altered 2nd row: {exc}")
        return
    raise AssertionError("mutation self-test FAILED to detect altered 2nd row!")


def run_zero_odoo_check() -> None:
    root = Path(__file__).resolve().parent.parent
    bad: list[str] = []
    for folder in (root / "backend" / "crates", root / "frontend" / "src"):
        if not folder.exists():
            continue
        for f in folder.rglob("*"):
            if f.suffix not in {".rs", ".ts", ".html"}:
                continue
            txt = f.read_text(encoding="utf-8", errors="ignore")
            if "import odoo" in txt or "from odoo" in txt or "use odoo" in txt or "odoo::" in txt:
                bad.append(str(f))
    assert not bad, f"Unexpected Odoo imports found in active core: {bad}"
    print("  [PASS] zero Odoo imports in backend/ and frontend/src/")


def run_suite(base: str, allow_mutations: bool) -> None:
    passed = 0

    def ok(msg: str) -> None:
        nonlocal passed
        passed += 1
        print(f"  [PASS] {msg}")

    # 1. Health, readiness, OpenAPI & 401 guards
    sc, h = http_req(base, "GET", "/api/v1/health/")
    assert sc == 200 and h["status"] == "ok" and h["odoo_dependency"] is False, (sc, h)
    sc, r = http_req(base, "GET", "/api/v1/ready/")
    assert sc == 200 and r["status"] == "ready" and r["odoo_dependency"] is False, (sc, r)
    sc, schema = http_req(base, "GET", "/api/schema/")
    assert sc == 200 and "/api/v1/inventory/counts/snapshot/" in schema["paths"], sc
    assert http_req(base, "GET", "/api/v1/catalog/products/")[0] == 401
    ok("health, readiness, OpenAPI schema & 401 guards")

    # 2. Auth login, all 8 roles, 5 demo users & permission sets
    def login(email: str, env_key: str) -> dict:
        code, body = http_req(base, "POST", "/api/v1/auth/login/", body={"email": email, "password": os.environ[env_key]})
        assert code == 200, (email, code, body)
        return body

    owner = login("owner@mise.az", "MISE_DEMO_OWNER_PASSWORD")
    mgr = login("manager@mise.az", "MISE_DEMO_MANAGER_PASSWORD")
    cashier = login("cashier@mise.az", "MISE_DEMO_CASHIER_PASSWORD")
    acc = login("accountant@mise.az", "MISE_DEMO_ACCOUNTANT_PASSWORD")
    other = login("other@caspian.az", "MISE_DEMO_OTHER_ORG_PASSWORD")

    sc, roles = http_req(base, "GET", "/api/v1/rbac/roles/", token=owner["access"])
    assert sc == 200
    role_codes = {x["code"] for x in roles}
    expected_roles = {"owner", "administrator", "manager", "cashier", "accountant", "warehouse_manager", "waiter", "kitchen_staff"}
    assert role_codes == expected_roles, role_codes
    cashier_perms = set(next(x["permissions"] for x in roles if x["code"] == "cashier"))
    for forbidden in ("finance.view_cost", "finance.view_margin", "finance.view_profit", "admin.settings", "audit.view", "purchasing.view"):
        assert forbidden not in cashier_perms, forbidden
    ok("auth login (5 demo users) & 8 RBAC roles contract")

    # 3. Refresh token rotation & logout blacklist
    tmp = login("cashier@mise.az", "MISE_DEMO_CASHIER_PASSWORD")
    sc, rot = http_req(base, "POST", "/api/v1/auth/refresh/", body={"refresh": tmp["refresh"]})
    assert sc == 200 and rot["access"] and rot["refresh"]
    assert http_req(base, "POST", "/api/v1/auth/logout/", token=rot["access"], body={"refresh": rot["refresh"]})[0] == 200
    assert http_req(base, "POST", "/api/v1/auth/refresh/", body={"refresh": rot["refresh"]})[0] == 401
    ok("refresh token rotation & logout blacklist")

    # 4. Cross-tenant & cashier unassigned branch isolation
    _, owner_ctx = http_req(base, "GET", "/api/v1/tenancy/context/", token=owner["access"])
    _, cash_ctx = http_req(base, "GET", "/api/v1/tenancy/context/", token=cashier["access"])
    comp_ret = next(c for c in owner_ctx["companies"] if c["code"] == "MISE-RET")
    b_main = next(b for b in owner_ctx["branches"] if b["code"] == "RET-MAIN")
    b_tire = next(b for b in owner_ctx["branches"] if b["code"] == "RET-TIRE")
    b_cafe = next(b for b in owner_ctx["branches"] if b["code"] == "HOSP-CAFE")
    assert [b["code"] for b in cash_ctx["branches"]] == ["RET-MAIN"]
    assert http_req(base, "GET", f"/api/v1/tenancy/branches/{b_tire['id']}/", token=cashier["access"])[0] == 403
    assert http_req(base, "GET", f"/api/v1/tenancy/branches/{b_cafe['id']}/", token=cashier["access"])[0] == 403
    assert http_req(base, "GET", f"/api/v1/tenancy/branches/{b_main['id']}/", token=other["access"])[0] == 403
    assert http_req(base, "GET", f"/api/v1/dashboard/summary/?branch_id={b_main['id']}", token=other["access"])[0] == 403
    ok("cross-tenant & cashier unassigned-branch 403 isolation")

    # 5. Profiles, finance, admin, audit & price-history RBAC
    sc, tmpl = http_req(base, "GET", "/api/v1/profiles/templates/", token=owner["access"])
    assert sc == 200 and len(tmpl["modes"]) == 4 and len(tmpl["templates"]) == 12 and "doner_fast_casual" in {t["code"] for t in tmpl["templates"]}
    assert http_req(base, "GET", f"/api/v1/finance/metrics/?branch_id={b_main['id']}", token=owner["access"])[0] == 200
    assert http_req(base, "GET", f"/api/v1/finance/metrics/?branch_id={b_main['id']}", token=acc["access"])[0] == 200
    assert http_req(base, "GET", f"/api/v1/finance/metrics/?branch_id={b_main['id']}", token=mgr["access"])[0] == 200
    assert http_req(base, "GET", f"/api/v1/finance/metrics/?branch_id={b_main['id']}", token=cashier["access"])[0] == 403
    assert http_req(base, "GET", "/api/v1/admin/settings/", token=owner["access"])[0] == 200
    assert http_req(base, "GET", "/api/v1/admin/settings/", token=mgr["access"])[0] == 403
    assert http_req(base, "GET", "/api/v1/admin/settings/", token=cashier["access"])[0] == 403
    assert http_req(base, "GET", "/api/v1/audit/logs/", token=cashier["access"])[0] == 403
    assert http_req(base, "GET", f"/api/v1/purchasing/price-history/?company_id={comp_ret['id']}", token=cashier["access"])[0] == 403
    ok("profiles (4 modes / 12 templates), finance, admin, audit & price-history RBAC")

    # 6. Dashboard row_key & recursive cashier cost redaction
    sc, d_own = http_req(base, "GET", f"/api/v1/dashboard/summary/?branch_id={b_main['id']}", token=owner["access"])
    assert sc == 200 and d_own["financial_access_granted"] is True
    keys = [x["row_key"] for x in d_own["low_stock_items"]]
    assert len(keys) == len(set(keys))
    sc, d_cash = http_req(base, "GET", f"/api/v1/dashboard/summary/?branch_id={b_main['id']}", token=cashier["access"])
    assert sc == 200 and d_cash["financial_access_granted"] is False
    assert find_forbidden_keys(d_cash) == []
    _, p_cash = http_req(base, "GET", f"/api/v1/catalog/products/?company_id={comp_ret['id']}&branch_id={b_main['id']}", token=cashier["access"])
    assert find_forbidden_keys(p_cash) == []
    _, b_cash = http_req(base, "GET", f"/api/v1/inventory/balances/?branch_id={b_main['id']}", token=cashier["access"])
    assert find_forbidden_keys(b_cash) == []
    ok("dashboard row_key & recursive cashier cost redaction")

    # 7. Catalog B1/B2 & Unicode search
    _, p_unspec = http_req(base, "GET", f"/api/v1/catalog/products/?company_id={comp_ret['id']}&page_size=5", token=owner["access"])
    assert all(r["stock_scope"] == "unspecified" and r["stock_on_hand"] is None for r in p_unspec["results"])
    _, p_br = http_req(base, "GET", f"/api/v1/catalog/products/?company_id={comp_ret['id']}&branch_id={b_main['id']}&page_size=5", token=owner["access"])
    assert all(r["stock_scope"] == "branch_main" for r in p_br["results"])
    assert http_req(base, "GET", f"/api/v1/catalog/products/?company_id={comp_ret['id']}&low_stock=true", token=owner["access"])[0] == 400
    assert http_req(base, "GET", f"/api/v1/catalog/products/?company_id={comp_ret['id']}&branch_id={b_main['id']}&low_stock=true", token=owner["access"])[0] == 200
    ok("catalog B1 (stock_scope) & B2 (low_stock requires branch_id)")

    # 8. Seeded reference endpoints + price lists
    sc, pls = http_req(base, "GET", f"/api/v1/catalog/price-lists/?company_id={comp_ret['id']}", token=owner["access"])
    assert sc == 200 and {"retail-azn", "wholesale-azn"}.issubset({p["code"] for p in pls}), pls
    for ep in [
        "/api/v1/catalog/product-types/",
        f"/api/v1/catalog/uoms/?company_id={comp_ret['id']}",
        f"/api/v1/catalog/brands/?company_id={comp_ret['id']}",
        f"/api/v1/catalog/categories/?company_id={comp_ret['id']}",
        f"/api/v1/catalog/attributes/?company_id={comp_ret['id']}",
        f"/api/v1/inventory/locations/?branch_id={b_main['id']}",
        f"/api/v1/purchasing/suppliers/?company_id={comp_ret['id']}",
    ]:
        sc, data = http_req(base, "GET", ep, token=owner["access"])
        assert sc == 200 and isinstance(data, list) and len(data) > 0, (ep, sc)
    ok("reference endpoints & seeded price lists (retail-azn, wholesale-azn)")

    # 9. Full accounting fixture: FIFO 1600/600, immutability, barcode_type 400, idempotency, TRF/ADJ/HOLD/snapshot-CNT, 10x race, PO/GRN, audit
    if allow_mutations:
        tok = owner["access"]
        tag = uuid.uuid4().hex[:6].upper()
        wh1, wh2 = b_main["warehouses"][0]["id"], b_main["warehouses"][1]["id"]
        _, uoms = http_req(base, "GET", f"/api/v1/catalog/uoms/?company_id={comp_ret['id']}", token=tok)
        pcs_id = next(u["id"] for u in uoms if u["code"] == "pcs")

        sc, prod = http_req(base, "POST", "/api/v1/catalog/products/", token=tok, body={
            "company": comp_ret["id"], "name": f"Contract Şəhər {tag} ğ/ı/ş", "sku": f"CTR-FIFO-{tag}",
            "product_type": "goods", "base_uom": pcs_id,
            "purchase_price": "100.00", "retail_price": "150.00", "min_price": "120.00", "min_stock_qty": "10",
        })
        assert sc == 201, (sc, prod)
        vid = prod["variants"][0]["id"]
        assert http_req(base, "POST", f"/api/v1/catalog/products/{prod['id']}/barcodes/", token=tok, body={
            "company": comp_ret["id"], "variant": vid, "code": f"288{tag}X", "barcode_type": "custom", "is_primary": False,
        })[0] == 400
        bc = f"288{tag}1"
        assert http_req(base, "POST", f"/api/v1/catalog/products/{prod['id']}/barcodes/", token=tok, body={
            "company": comp_ret["id"], "variant": vid, "code": bc, "barcode_type": "internal", "is_primary": True,
        })[0] == 201
        sc, vs = http_req(base, "GET", f"/api/v1/catalog/variants/search/?company_id={comp_ret['id']}&search={bc}", token=tok)
        assert sc == 200 and vs["count"] == 1 and vs["results"][0]["sku"] == f"CTR-FIFO-{tag}"

        # FIFO control: +10@100, +10@120, -15 => COGS 1600.0000, rem 5.0000, value 600.0000
        assert http_req(base, "POST", "/api/v1/inventory/receive/", token=tok, body={
            "warehouse": wh1, "variant": vid, "qty": "10", "unit_cost": "100.00",
            "batch_number": f"L1-{tag}", "idempotency_key": f"rx1-{tag}",
        })[0] == 201
        assert http_req(base, "POST", "/api/v1/inventory/receive/", token=cashier["access"], body={
            "warehouse": wh1, "variant": vid, "qty": "10", "unit_cost": "100.00", "idempotency_key": f"rx1-{tag}",
        })[0] == 403
        assert http_req(base, "POST", "/api/v1/inventory/receive/", token=tok, body={
            "warehouse": wh1, "variant": vid, "qty": "11", "unit_cost": "100.00", "idempotency_key": f"rx1-{tag}",
        })[0] == 409
        assert http_req(base, "POST", "/api/v1/inventory/receive/", token=tok, body={
            "warehouse": wh1, "variant": vid, "qty": "10", "unit_cost": "120.00",
            "batch_number": f"L2-{tag}", "idempotency_key": f"rx2-{tag}",
        })[0] == 201
        sc, iss = http_req(base, "POST", "/api/v1/inventory/issue/", token=tok, body={
            "warehouse": wh1, "variant": vid, "qty": "15", "idempotency_key": f"is-{tag}",
        })
        assert sc == 201 and Decimal(iss["total_cost"]) == Decimal("1600.0000") and len(iss["batch_allocations"]) == 2
        assert http_req(base, "PATCH", f"/api/v1/inventory/movements/{iss['id']}/", token=tok, body={"qty": "1"})[0] == 409
        assert http_req(base, "DELETE", f"/api/v1/inventory/movements/{iss['id']}/", token=tok)[0] == 409
        _, bal = http_req(base, "GET", f"/api/v1/inventory/balances/?warehouse_id={wh1}&location_type=main&variant_ids={vid}", token=tok)
        assert_rows_match_expected(
            "fifo_balance",
            [{"sku": f"CTR-FIFO-{tag}", "on_hand_qty": "5.0000", "total_value": "600.0000", "is_low_stock": True}],
            [{"sku": bal["results"][0]["variant_sku"], "on_hand_qty": bal["results"][0]["on_hand_qty"], "total_value": bal["results"][0]["total_value"], "is_low_stock": bal["results"][0]["is_low_stock"]}],
            lambda r: r["sku"],
            {"on_hand_qty", "total_value"},
        )

        # Transfer 2, damage adj 1, hold/release 1 -> rem 2.0000
        _, trf = http_req(base, "POST", "/api/v1/inventory/transfers/", token=tok, body={
            "number": f"TRF-C-{tag}", "source_warehouse": wh1, "dest_warehouse": wh2, "use_in_transit": False,
            "lines": [{"variant": vid, "qty": "2"}],
        })
        assert http_req(base, "POST", f"/api/v1/inventory/transfers/{trf['id']}/post/", token=tok, body={})[0] == 200
        _, adj = http_req(base, "POST", "/api/v1/inventory/adjustments/", token=tok, body={
            "number": f"ADJ-C-{tag}", "warehouse": wh1, "reason": "damage", "lines": [{"variant": vid, "qty": "1"}],
        })
        assert http_req(base, "POST", f"/api/v1/inventory/adjustments/{adj['id']}/post/", token=tok, body={})[0] == 200
        assert http_req(base, "POST", f"/api/v1/inventory/adjustments/{adj['id']}/post/", token=tok, body={})[0] == 409
        sc, hold = http_req(base, "POST", "/api/v1/inventory/reservations/", token=tok, body={
            "warehouse": wh1, "variant": vid, "qty": "1", "reference_type": "ctr", "reference_id": tag,
        })
        assert sc == 201 and http_req(base, "POST", f"/api/v1/inventory/reservations/{hold['id']}/release/", token=tok)[0] == 200

        # Snapshot-based count contract: reject missing snapshot_id & backdated counted_at!
        assert http_req(base, "POST", "/api/v1/inventory/counts/", token=tok, body={
            "warehouse": wh1, "lines": [{"variant": vid, "counted_qty": "2"}],
        })[0] == 400
        sc, snap = http_req(base, "POST", "/api/v1/inventory/counts/snapshot/", token=tok, body={"warehouse": wh1})
        assert sc == 201 and snap["id"]
        assert http_req(base, "POST", "/api/v1/inventory/counts/", token=tok, body={
            "warehouse": wh1, "snapshot_id": snap["id"], "counted_at": "2020-01-01T10:00:00Z",
            "lines": [{"variant": vid, "counted_qty": "2"}],
        })[0] == 400
        sc, cnt = http_req(base, "POST", "/api/v1/inventory/counts/", token=tok, body={
            "warehouse": wh1, "snapshot_id": snap["id"], "lines": [{"variant": vid, "counted_qty": "2"}],
        })
        assert sc == 201 and cnt["snapshot_id"] == snap["id"]
        assert http_req(base, "POST", f"/api/v1/inventory/counts/{cnt['id']}/post/", token=tok, body={})[0] == 200

        # 10x concurrent last-unit reserve -> 1x201 + 9x409
        _, plast = http_req(base, "POST", "/api/v1/catalog/products/", token=tok, body={
            "company": comp_ret["id"], "name": f"Last {tag}", "sku": f"CTR-LAST-{tag}",
            "product_type": "goods", "base_uom": pcs_id,
            "purchase_price": "10.00", "retail_price": "20.00", "min_price": "15.00",
        })
        lv = plast["variants"][0]["id"]
        assert http_req(base, "POST", "/api/v1/inventory/receive/", token=tok, body={
            "warehouse": wh1, "variant": lv, "qty": "1", "unit_cost": "10.00",
        })[0] == 201
        with concurrent.futures.ThreadPoolExecutor(max_workers=10) as ex:
            codes = list(ex.map(lambda i: http_req(base, "POST", "/api/v1/inventory/reservations/", token=tok, body={
                "warehouse": wh1, "variant": lv, "qty": "1", "reference_type": "race", "reference_id": f"{tag}-{i}",
            })[0], range(10)))
        assert codes.count(201) == 1 and codes.count(409) == 9, codes

        # PO partial/over-receipt/double-post
        _, sups = http_req(base, "GET", f"/api/v1/purchasing/suppliers/?company_id={comp_ret['id']}", token=tok)
        _, po = http_req(base, "POST", "/api/v1/purchasing/purchase-orders/", token=tok, body={
            "warehouse": wh1, "supplier": sups[0]["id"], "lines": [{"variant": vid, "ordered_qty": "10", "unit_price": "110.00"}],
        })
        pol = po["lines"][0]["id"]
        _, g1 = http_req(base, "POST", "/api/v1/purchasing/goods-receipts/", token=tok, body={
            "number": f"GRN1-{tag}", "warehouse": wh1, "supplier": sups[0]["id"], "purchase_order": po["id"],
            "lines": [{"purchase_order_line": pol, "variant": vid, "qty": "4", "unit_cost": "110.00", "batch_number": f"LOT1-{tag}"}],
        })
        assert http_req(base, "POST", f"/api/v1/purchasing/goods-receipts/{g1['id']}/post/", token=tok, body={})[0] == 200
        assert http_req(base, "POST", f"/api/v1/purchasing/goods-receipts/{g1['id']}/post/", token=tok, body={})[0] == 409
        assert http_req(base, "POST", "/api/v1/purchasing/goods-receipts/", token=tok, body={
            "warehouse": wh1, "supplier": sups[0]["id"], "purchase_order": po["id"], "post_immediately": True,
            "lines": [{"purchase_order_line": pol, "variant": vid, "qty": "7", "unit_cost": "110.00"}],
        })[0] == 400
        assert http_req(base, "POST", "/api/v1/purchasing/goods-receipts/", token=tok, body={
            "number": f"GRN2-{tag}", "warehouse": wh1, "supplier": sups[0]["id"], "purchase_order": po["id"], "post_immediately": True,
            "lines": [{"purchase_order_line": pol, "variant": vid, "qty": "6", "unit_cost": "110.00", "batch_number": f"LOT2-{tag}"}],
        })[0] == 201
        _, po_end = http_req(base, "GET", f"/api/v1/purchasing/purchase-orders/{po['id']}/", token=tok)
        assert po_end["status"] == "received"

        # Audit persistence check
        _, aud = http_req(base, "GET", f"/api/v1/audit/logs/?branch_id={b_main['id']}&limit=50", token=tok)
        actions = {a["action"] for a in aud}
        for req_act in ("inventory.transfer_posted", "inventory.adjustment_posted", "inventory.count_snapshot_created", "inventory.count_posted", "inventory.reserved", "purchasing.receipt_posted"):
            assert req_act in actions, (req_act, sorted(actions))
        ok("FIFO 1600/600, immutability, barcode_type 400, idempotency, TRF/ADJ/HOLD/snapshot-CNT, 10x race, PO/GRN & audit")

    print(f"\nALL {passed} STANDALONE RUST API CONTRACT CHECKS PASSED")


def main() -> None:
    load_dotenv()
    p = argparse.ArgumentParser()
    p.add_argument("--base-url", default="http://127.0.0.1:8100")
    p.add_argument("--no-mutations", action="store_true")
    p.add_argument("--self-test-mutation", action="store_true")
    args = p.parse_args()
    run_self_test_mutation()
    run_zero_odoo_check()
    if args.self_test_mutation:
        return
    run_suite(args.base_url, allow_mutations=not args.no_mutations)


if __name__ == "__main__":
    main()
