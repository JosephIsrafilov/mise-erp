"""Section B contract tests: branch-scoped sellable stock, low_stock semantics, row_key uniqueness, and strict idempotency."""

from __future__ import annotations

import threading
from decimal import Decimal

import pytest
from django.db import connections

from apps.catalog.models import Product, ProductVariant, UnitOfMeasure
from apps.inventory.models import LocationType, StockBalance, StockMovement, StockReservation
from apps.inventory.services import (
    IdempotencyConflictError,
    InsufficientStockError,
    ensure_warehouse_locations,
    get_default_location,
    issue_stock_fifo,
    receive_stock,
    reserve_stock,
)
from apps.purchasing.models import GoodsReceipt, Supplier
from apps.rbac.models import Membership, Role
from apps.tenancy.models import Branch, Company, Warehouse
from apps.accounts.models import User

from .conftest import login_client


def _mk_item(company, sku, *, min_stock="0"):
    uom, _ = UnitOfMeasure.objects.get_or_create(
        company=company, code="secb-pc", defaults={"organization": company.organization, "name_i18n": {"ru": "шт"}, "symbol": "шт"}
    )
    prod = Product.objects.create(
        organization=company.organization,
        company=company,
        name=f"Item {sku}",
        sku=sku,
        base_uom=uom,
        purchase_price=Decimal("10.00"),
        retail_price=Decimal("25.00"),
        min_price=Decimal("20.00"),
        min_stock_qty=Decimal(min_stock),
    )
    var = ProductVariant.objects.create(
        organization=company.organization, company=company, product=prod, name=prod.name, sku=sku, is_default=True
    )
    return prod, var


@pytest.mark.django_db
def test_branch_scoped_stock_excludes_quarantine_and_respects_reservations(seeded_env):
    company = Company.objects.get(code="MISE-RET")
    b_a = Branch.objects.get(code="RET-MAIN")
    b_b = Branch.objects.get(code="RET-TIRE")
    wh_a = Warehouse.objects.get(branch=b_a, code="WH-RET-1")
    wh_b = Warehouse.objects.get(branch=b_b, code="WH-TIRE-1")
    ensure_warehouse_locations(wh_a)
    ensure_warehouse_locations(wh_b)
    loc_a_main = get_default_location(wh_a, LocationType.MAIN)
    loc_a_quar = get_default_location(wh_a, LocationType.QUARANTINE)
    loc_b_main = get_default_location(wh_b, LocationType.MAIN)

    prod, var = _mk_item(company, "SECB-SCOPE-1")
    receive_stock(location=loc_a_main, product=prod, variant=var, qty=Decimal("4"), unit_cost=Decimal("10"))
    reserve_stock(location=loc_a_main, product=prod, variant=var, qty=Decimal("1"))
    receive_stock(location=loc_a_quar, product=prod, variant=var, qty=Decimal("2"), unit_cost=Decimal("10"))
    receive_stock(location=loc_b_main, product=prod, variant=var, qty=Decimal("20"), unit_cost=Decimal("10"))

    owner, _ = login_client("owner@mise.az", seeded_env["MISE_DEMO_OWNER_PASSWORD"])
    cashier, _ = login_client("cashier@mise.az", seeded_env["MISE_DEMO_CASHIER_PASSWORD"])

    # Branch A: 4 on hand in MAIN, 1 reserved, 3 available (quarantine 2 excluded, branch B 20 excluded)
    lst_a = owner.get(f"/api/v1/catalog/products/?company_id={company.id}&branch_id={b_a.id}&search=SECB-SCOPE-1")
    assert lst_a.status_code == 200
    row_a = lst_a.data["results"][0]
    assert row_a["stock_scope"] == "branch_main"
    assert row_a["stock_on_hand"] == "4.0000"
    assert row_a["stock_reserved"] == "1.0000"
    assert row_a["stock_available"] == "3.0000"

    det_a = owner.get(f"/api/v1/catalog/products/{prod.id}/?branch_id={b_a.id}")
    assert det_a.status_code == 200
    assert det_a.data["stock_on_hand"] == "4.0000"
    assert det_a.data["stock_available"] == "3.0000"

    # Branch B: 20 on hand, 20 available
    det_b = owner.get(f"/api/v1/catalog/products/{prod.id}/?branch_id={b_b.id}")
    assert det_b.status_code == 200
    assert det_b.data["stock_on_hand"] == "20.0000"
    assert det_b.data["stock_available"] == "20.0000"

    # Without branch_id: safe unspecified mode (no cross-branch leak)
    no_br = owner.get(f"/api/v1/catalog/products/?company_id={company.id}&search=SECB-SCOPE-1")
    assert no_br.status_code == 200
    assert no_br.data["results"][0]["stock_scope"] == "unspecified"
    assert no_br.data["results"][0]["stock_on_hand"] is None
    assert no_br.data["results"][0]["stock_available"] is None

    # Cashier restricted to A cannot query B
    assert cashier.get(f"/api/v1/catalog/products/?company_id={company.id}&branch_id={b_b.id}").status_code == 403
    assert cashier.get(f"/api/v1/catalog/products/{prod.id}/?branch_id={b_b.id}").status_code == 403


@pytest.mark.django_db
def test_low_stock_filter_and_duplicate_warehouse_row_keys(seeded_env):
    company = Company.objects.get(code="MISE-RET")
    branch = Branch.objects.get(code="RET-MAIN")
    wh1 = Warehouse.objects.get(branch=branch, code="WH-RET-1")
    wh2 = Warehouse.objects.create(
        organization=company.organization, company=company, branch=branch, name=wh1.name, code="WH-DUP-NAME"
    )
    ensure_warehouse_locations(wh1)
    ensure_warehouse_locations(wh2)
    l1 = get_default_location(wh1, LocationType.MAIN)
    l2 = get_default_location(wh2, LocationType.MAIN)

    p_low, v_low = _mk_item(company, "SECB-LOW-4", min_stock="5")
    p_eq, v_eq = _mk_item(company, "SECB-EQ-5", min_stock="5")
    p_ok, v_ok = _mk_item(company, "SECB-OK-8", min_stock="5")
    p_zero, v_zero = _mk_item(company, "SECB-ZERO-0", min_stock="5")
    p_missing, _ = _mk_item(company, "SECB-NO-BAL", min_stock="5")  # no balance row -> must NOT trigger false alert

    # Override variant threshold to 0 (disables alert!)
    v_zero.min_stock_qty = Decimal("0")
    v_zero.save()

    receive_stock(location=l1, product=p_low, variant=v_low, qty=Decimal("4"), unit_cost=Decimal("10"))
    receive_stock(location=l2, product=p_low, variant=v_low, qty=Decimal("3"), unit_cost=Decimal("10"))  # same variant on 2nd warehouse with SAME NAME!
    receive_stock(location=l1, product=p_eq, variant=v_eq, qty=Decimal("5"), unit_cost=Decimal("10"))
    receive_stock(location=l1, product=p_ok, variant=v_ok, qty=Decimal("8"), unit_cost=Decimal("10"))
    receive_stock(location=l1, product=p_zero, variant=v_zero, qty=Decimal("1"), unit_cost=Decimal("10"))

    owner, _ = login_client("owner@mise.az", seeded_env["MISE_DEMO_OWNER_PASSWORD"])

    # low_stock=true without branch_id -> 400
    assert owner.get(f"/api/v1/catalog/products/?company_id={company.id}&low_stock=true").status_code == 400

    # low_stock=true with branch_id returns ONLY p_low (no duplicates despite 2 low warehouses!)
    res = owner.get(f"/api/v1/catalog/products/?company_id={company.id}&branch_id={branch.id}&low_stock=true")
    assert res.status_code == 200
    skus = [r["sku"] for r in res.data["results"]]
    assert skus == ["SECB-LOW-4"], f"Unexpected low stock products: {skus}"

    # Dashboard distinguishes 2 low-stock positions vs 1 distinct product, with UNIQUE row_keys
    dash = owner.get(f"/api/v1/dashboard/summary/?branch_id={branch.id}")
    assert dash.status_code == 200
    assert dash.data["low_stock_count"] == 2
    assert dash.data["low_stock_products_count"] == 1
    keys = [item["row_key"] for item in dash.data["low_stock_items"]]
    assert len(keys) == 2 and len(set(keys)) == 2
    assert len({item["warehouse_id"] for item in dash.data["low_stock_items"]}) == 2


@pytest.mark.django_db
def test_strict_idempotency_conflict_and_permission_order(seeded_env):
    company = Company.objects.get(code="MISE-RET")
    wh = Warehouse.objects.get(code="WH-RET-1")
    ensure_warehouse_locations(wh)
    loc = get_default_location(wh, LocationType.MAIN)
    prod, var = _mk_item(company, "SECB-IDEM-1")
    prod2, var2 = _mk_item(company, "SECB-IDEM-2")

    # Receive with idempotency key
    m1, b1 = receive_stock(
        location=loc, product=prod, variant=var, qty=Decimal("10"), unit_cost=Decimal("50"), idempotency_key="idem-rx-1"
    )
    # Exact replay succeeds and returns same movement
    m1_replay, b1_replay = receive_stock(
        location=loc, product=prod, variant=var, qty=Decimal("10"), unit_cost=Decimal("50"), idempotency_key="idem-rx-1"
    )
    assert m1.id == m1_replay.id and b1.id == b1_replay.id

    # Same key, different qty -> 409 IdempotencyConflictError!
    with pytest.raises(IdempotencyConflictError):
        receive_stock(
            location=loc, product=prod, variant=var, qty=Decimal("11"), unit_cost=Decimal("50"), idempotency_key="idem-rx-1"
        )
    # Same key, different variant -> 409!
    with pytest.raises(IdempotencyConflictError):
        receive_stock(
            location=loc, product=prod2, variant=var2, qty=Decimal("10"), unit_cost=Decimal("50"), idempotency_key="idem-rx-1"
        )
    assert StockMovement.objects.filter(variant=var).count() == 1

    # API test: unauthorized cashier gets 403 BEFORE idempotent replay is checked!
    cashier, _ = login_client("cashier@mise.az", seeded_env["MISE_DEMO_CASHIER_PASSWORD"])
    denied = cashier.post(
        "/api/v1/inventory/receive/",
        {"warehouse": str(wh.id), "variant": str(var.id), "qty": "10", "unit_cost": "50", "idempotency_key": "idem-rx-1"},
        format="json",
    )
    assert denied.status_code == 403

    # Owner API mismatch -> 409 Conflict with zero side effects
    owner, _ = login_client("owner@mise.az", seeded_env["MISE_DEMO_OWNER_PASSWORD"])
    conflict = owner.post(
        "/api/v1/inventory/receive/",
        {"warehouse": str(wh.id), "variant": str(var.id), "qty": "99", "unit_cost": "50", "idempotency_key": "idem-rx-1"},
        format="json",
    )
    assert conflict.status_code == 409
    assert StockBalance.objects.get(location=loc, variant=var).on_hand_qty == Decimal("10.0000")

    # Reserve conflict check
    reserve_stock(location=loc, product=prod, variant=var, qty=Decimal("2"), idempotency_key="idem-res-1")
    with pytest.raises(IdempotencyConflictError):
        reserve_stock(location=loc, product=prod, variant=var, qty=Decimal("3"), idempotency_key="idem-res-1")

    # Issue conflict check
    issue_stock_fifo(location=loc, product=prod, variant=var, qty=Decimal("1"), idempotency_key="idem-iss-1")
    with pytest.raises(IdempotencyConflictError):
        issue_stock_fifo(location=loc, product=prod, variant=var, qty=Decimal("2"), idempotency_key="idem-iss-1")


@pytest.mark.django_db(transaction=True)
def test_concurrent_same_idempotency_key_no_duplicate_movement(seeded_env):
    company = Company.objects.get(code="MISE-RET")
    wh = Warehouse.objects.get(code="WH-RET-1")
    ensure_warehouse_locations(wh)
    loc = get_default_location(wh, LocationType.MAIN)
    prod, var = _mk_item(company, "SECB-CONC-IDEM")
    receive_stock(location=loc, product=prod, variant=var, qty=Decimal("5"), unit_cost=Decimal("20"))

    barrier = threading.Barrier(2)
    outcomes = []
    lock = threading.Lock()

    def worker():
        try:
            barrier.wait(timeout=5)
            r = reserve_stock(location=loc, product=prod, variant=var, qty=Decimal("2"), idempotency_key="idem-conc-2")
            with lock:
                outcomes.append(("ok", str(r.id)))
        except Exception as exc:
            with lock:
                outcomes.append((type(exc).__name__, str(exc)))
        finally:
            connections.close_all()

    t1 = threading.Thread(target=worker)
    t2 = threading.Thread(target=worker)
    t1.start(); t2.start()
    t1.join(timeout=10); t2.join(timeout=10)

    # Exactly 1 reservation created and reserved_qty == 2 (never 4!)
    assert StockReservation.objects.filter(variant=var, status="active").count() == 1
    assert StockBalance.objects.get(location=loc, variant=var).reserved_qty == Decimal("2.0000")
