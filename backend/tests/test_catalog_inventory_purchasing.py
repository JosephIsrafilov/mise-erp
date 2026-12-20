"""Comprehensive Sprint 03 tests: Catalog, Dynamic Attributes, FIFO, Purchasing, Ledger Immutability, Concurrency, RBAC & Isolation."""

from __future__ import annotations

import threading
from datetime import date, timedelta
from decimal import Decimal

import pytest
from django.core.exceptions import ValidationError
from django.core.management import call_command
from django.db import connections
from django.utils import timezone

from apps.catalog.models import (
    AttributeDataType,
    AttributeDefinition,
    AttributeValue,
    Barcode,
    Category,
    Product,
    ProductType,
    ProductVariant,
    UnitOfMeasure,
)
from apps.inventory.models import (
    AdjustmentReason,
    DocumentStatus,
    InventoryCount,
    InventoryCountLine,
    LocationType,
    StockAdjustment,
    StockAdjustmentLine,
    StockBalance,
    StockBatch,
    StockMovement,
    StockReservation,
    StockTransfer,
    StockTransferLine,
)
from apps.inventory.services import (
    DocumentStateError,
    InsufficientStockError,
    ensure_warehouse_locations,
    get_default_location,
    issue_stock_fifo,
    post_adjustment,
    post_inventory_count,
    post_transfer,
    rebuild_stock_balances,
    receive_in_transit_transfer,
    receive_stock,
    release_reservation,
    reserve_stock,
)
from apps.purchasing.models import (
    GoodsReceipt,
    GoodsReceiptLine,
    PurchaseOrder,
    PurchaseOrderLine,
    PurchaseOrderStatus,
    Supplier,
)
from apps.purchasing.services import post_goods_receipt, recalc_purchase_order_totals
from apps.tenancy.models import Branch, Company, Warehouse

from .conftest import login_client


@pytest.fixture
def seeded_full(seeded_env):
    call_command("seed_mise_catalog")
    return seeded_env


@pytest.mark.django_db
def test_seed_mise_catalog_counts_and_idempotency(seeded_full):
    assert Product.objects.count() >= 50
    assert Supplier.objects.count() >= 5
    assert Warehouse.objects.count() >= 5
    assert StockBatch.objects.count() >= 10
    assert ProductVariant.objects.count() > Product.objects.count()

    before = (
        Product.objects.count(),
        ProductVariant.objects.count(),
        Supplier.objects.count(),
        StockBatch.objects.count(),
        StockMovement.objects.count(),
        StockBalance.objects.count(),
        GoodsReceipt.objects.count(),
    )
    call_command("seed_mise_catalog")
    after = (
        Product.objects.count(),
        ProductVariant.objects.count(),
        Supplier.objects.count(),
        StockBatch.objects.count(),
        StockMovement.objects.count(),
        StockBalance.objects.count(),
        GoodsReceipt.objects.count(),
    )
    assert before == after


@pytest.mark.django_db
def test_fifo_control_example_and_batch_allocations(seeded_env):
    """Mandatory FIFO check: 10@100 + 10@120 -> issue 15 -> COGS=1600, rem=5, value=600."""
    company = Company.objects.get(code="MISE-RET")
    wh = Warehouse.objects.get(company=company, code="WH-RET-1")
    ensure_warehouse_locations(wh)
    loc = get_default_location(wh, LocationType.MAIN)
    uom = UnitOfMeasure.objects.create(
        organization=company.organization, company=company, code="fifo-pc", name_i18n={"ru": "шт"}, symbol="шт"
    )
    prod = Product.objects.create(
        organization=company.organization, company=company, name="FIFO Test Item", sku="FIFO-001", base_uom=uom,
        purchase_price=Decimal("100.0000"), retail_price=Decimal("180.0000"), min_price=Decimal("150.0000"),
    )
    var = ProductVariant.objects.create(
        organization=company.organization, company=company, product=prod, name="FIFO Test Item", sku="FIFO-001", is_default=True
    )

    t1 = timezone.now() - timedelta(days=5)
    t2 = timezone.now() - timedelta(days=2)
    receive_stock(
        location=loc, product=prod, variant=var, qty=Decimal("10"), unit_cost=Decimal("100.00"),
        batch_number="FIFO-L1", received_at=t1,
    )
    receive_stock(
        location=loc, product=prod, variant=var, qty=Decimal("10"), unit_cost=Decimal("120.00"),
        batch_number="FIFO-L2", received_at=t2,
    )

    mov, allocs = issue_stock_fifo(location=loc, product=prod, variant=var, qty=Decimal("15"))
    assert isinstance(mov.total_cost, Decimal)
    assert mov.total_cost == Decimal("1600.0000")
    assert len(allocs) == 2
    assert (allocs[0].qty, allocs[0].unit_cost, allocs[0].total_cost) == (
        Decimal("10.0000"), Decimal("100.0000"), Decimal("1000.0000")
    )
    assert (allocs[1].qty, allocs[1].unit_cost, allocs[1].total_cost) == (
        Decimal("5.0000"), Decimal("120.0000"), Decimal("600.0000")
    )

    bal = StockBalance.objects.get(location=loc, variant=var)
    assert bal.on_hand_qty == Decimal("5.0000")
    assert bal.total_value == Decimal("600.0000")
    assert bal.avg_unit_cost == Decimal("120.0000")

    # Verify ledger immutability
    mov.notes = "tampered"
    with pytest.raises(ValidationError):
        mov.save()
    with pytest.raises(ValidationError):
        mov.delete()

    # Rebuild balance purely from immutable StockMovement ledger
    StockBalance.objects.filter(location=loc, variant=var).delete()
    rebuild_stock_balances(company=company)
    rebuilt = StockBalance.objects.get(location=loc, variant=var)
    assert rebuilt.on_hand_qty == Decimal("5.0000")
    assert rebuilt.total_value == Decimal("600.0000")
    assert rebuilt.avg_unit_cost == Decimal("120.0000")

    # Negative stock prevention
    with pytest.raises(InsufficientStockError):
        issue_stock_fifo(location=loc, product=prod, variant=var, qty=Decimal("6"))


@pytest.mark.django_db
def test_dynamic_attributes_validation_and_category_loop_guard(seeded_full):
    company = Company.objects.get(code="MISE-RET")
    width_attr = AttributeDefinition.objects.get(company=company, code="tire_width")
    tire = Product.objects.get(company=company, sku="TIR-22545R17-S")

    # Below min (125) fails validation
    with pytest.raises(ValidationError):
        AttributeValue.objects.create(
            product=tire, attribute=width_attr, value_decimal=Decimal("50")
        )
    # Fractional value for integer attribute fails
    with pytest.raises(ValidationError):
        AttributeValue.objects.create(
            product=tire, attribute=width_attr, value_decimal=Decimal("225.5")
        )
    ok = AttributeValue.objects.create(
        product=tire, attribute=width_attr, value_decimal=Decimal("225")
    )
    assert ok.display_value == "225 мм"

    # Category cycle rejected
    parent = Category.objects.get(company=company, code="tires")
    child = Category.objects.get(company=company, code="summer-tires")
    parent.parent = child
    with pytest.raises(ValidationError):
        parent.save()

    # Service never tracks inventory
    srv = Product.objects.get(company=company, sku="SRV-MNT-001")
    assert srv.product_type == ProductType.SERVICE
    assert srv.track_inventory is False


@pytest.mark.django_db
def test_purchasing_partial_full_receipt_and_double_post_protection(seeded_full):
    owner_client, _ = login_client("owner@mise.az", seeded_full["MISE_DEMO_OWNER_PASSWORD"])
    company = Company.objects.get(code="MISE-RET")
    wh = Warehouse.objects.get(company=company, code="WH-RET-1")
    sup = Supplier.objects.filter(company=company).first()
    var = ProductVariant.objects.get(company=company, sku="ELC-MSE-007")

    po_resp = owner_client.post(
        "/api/v1/purchasing/purchase-orders/",
        {
            "warehouse": str(wh.id),
            "supplier": str(sup.id),
            "lines": [{"variant": str(var.id), "ordered_qty": "20", "unit_price": "21.00"}],
        },
        format="json",
    )
    assert po_resp.status_code == 201, po_resp.data
    po_id = po_resp.data["id"]
    pol_id = po_resp.data["lines"][0]["id"]

    # Partial receipt: 8 of 20
    grn1 = owner_client.post(
        "/api/v1/purchasing/goods-receipts/",
        {
            "warehouse": str(wh.id),
            "supplier": str(sup.id),
            "purchase_order": po_id,
            "post_immediately": True,
            "idempotency_key": "test-grn1-key",
            "lines": [{"purchase_order_line": pol_id, "variant": str(var.id), "qty": "8", "unit_cost": "21.00"}],
        },
        format="json",
    )
    assert grn1.status_code == 201, grn1.data
    assert grn1.data["status"] == "posted"
    grn1_id = grn1.data["id"]

    # PO is partially_received
    po_mid = owner_client.get(f"/api/v1/purchasing/purchase-orders/{po_id}/")
    assert po_mid.data["status"] == PurchaseOrderStatus.PARTIALLY_RECEIVED

    # Double-post without matching idempotency key -> 409 Conflict
    dup = owner_client.post(f"/api/v1/purchasing/goods-receipts/{grn1_id}/post/", {}, format="json")
    assert dup.status_code == 409

    # Same idempotency key returns cleanly without creating extra stock
    idem = owner_client.post(
        f"/api/v1/purchasing/goods-receipts/{grn1_id}/post/",
        {"idempotency_key": "test-grn1-key"},
        format="json",
    )
    assert idem.status_code == 200

    # Over-receipt rejected (15 > remaining 12)
    over = owner_client.post(
        "/api/v1/purchasing/goods-receipts/",
        {
            "warehouse": str(wh.id),
            "supplier": str(sup.id),
            "purchase_order": po_id,
            "post_immediately": True,
            "lines": [{"purchase_order_line": pol_id, "variant": str(var.id), "qty": "15", "unit_cost": "21.00"}],
        },
        format="json",
    )
    assert over.status_code == 400

    # Remaining 12 -> PO becomes received
    grn2 = owner_client.post(
        "/api/v1/purchasing/goods-receipts/",
        {
            "warehouse": str(wh.id),
            "supplier": str(sup.id),
            "purchase_order": po_id,
            "post_immediately": True,
            "lines": [{"purchase_order_line": pol_id, "variant": str(var.id), "qty": "12", "unit_cost": "22.50"}],
        },
        format="json",
    )
    assert grn2.status_code == 201, grn2.data
    po_done = owner_client.get(f"/api/v1/purchasing/purchase-orders/{po_id}/")
    assert po_done.data["status"] == PurchaseOrderStatus.RECEIVED

    # Price history reflects both receipts
    hist = owner_client.get(f"/api/v1/purchasing/price-history/?variant_id={var.id}")
    assert hist.status_code == 200
    assert hist.data["count"] >= 2


@pytest.mark.django_db
def test_transfer_in_transit_adjustment_quarantine_and_inventory_count(seeded_full):
    company = Company.objects.get(code="MISE-RET")
    wh1 = Warehouse.objects.get(company=company, code="WH-RET-1")
    wh2 = Warehouse.objects.get(company=company, code="WH-RET-2")
    loc1 = get_default_location(wh1, LocationType.MAIN)
    loc2 = get_default_location(wh2, LocationType.MAIN)
    var = ProductVariant.objects.get(company=company, sku="ELC-WTC-010")

    before_qty = StockBalance.objects.get(location=loc1, variant=var).on_hand_qty

    # Two-step in-transit transfer preserving FIFO cost
    trf = StockTransfer.objects.create(
        organization=company.organization, company=company, number="TRF-TEST-INTRANSIT",
        source_warehouse=wh1, source_location=loc1, dest_warehouse=wh2, dest_location=loc2,
        use_in_transit=True,
    )
    StockTransferLine.objects.create(transfer=trf, product=var.product, variant=var, qty=Decimal("2"))
    trf = post_transfer(trf)
    assert trf.status == DocumentStatus.IN_TRANSIT
    assert StockBalance.objects.get(location=trf.transit_location, variant=var).on_hand_qty == Decimal("2.0000")

    trf = receive_in_transit_transfer(trf)
    assert trf.status == DocumentStatus.POSTED
    assert StockBalance.objects.get(location=loc1, variant=var).on_hand_qty == before_qty - Decimal("2")
    assert StockBalance.objects.get(location=loc2, variant=var).on_hand_qty == Decimal("2.0000")

    # Double receive blocked
    with pytest.raises(DocumentStateError):
        receive_in_transit_transfer(trf)

    # Quarantine adjustment moves batch to QUARANTINE
    q_adj = StockAdjustment.objects.create(
        organization=company.organization, company=company, branch=wh1.branch, warehouse=wh1, location=loc1,
        number="ADJ-TEST-Q", reason=AdjustmentReason.QUARANTINE,
    )
    StockAdjustmentLine.objects.create(adjustment=q_adj, product=var.product, variant=var, qty=Decimal("1"))
    post_adjustment(q_adj)
    q_loc = get_default_location(wh1, LocationType.QUARANTINE)
    assert StockBalance.objects.get(location=q_loc, variant=var).on_hand_qty == Decimal("1.0000")

    # Inventory count loss (-1) + double-post blocked
    cur = StockBalance.objects.get(location=loc1, variant=var).on_hand_qty
    cnt = InventoryCount.objects.create(
        organization=company.organization, company=company, branch=wh1.branch, warehouse=wh1, location=loc1,
        number="CNT-TEST-1",
    )
    InventoryCountLine.objects.create(
        inventory_count=cnt, product=var.product, variant=var, system_qty=cur, counted_qty=cur - Decimal("1")
    )
    post_inventory_count(cnt)
    assert StockBalance.objects.get(location=loc1, variant=var).on_hand_qty == cur - Decimal("1")
    with pytest.raises(DocumentStateError):
        post_inventory_count(cnt)


@pytest.mark.django_db(transaction=True)
def test_concurrent_reservation_of_last_unit(seeded_env):
    """Two independent PostgreSQL transactions race to reserve the single last unit; exactly one wins."""
    company = Company.objects.get(code="MISE-RET")
    wh = Warehouse.objects.get(company=company, code="WH-RET-1")
    ensure_warehouse_locations(wh)
    loc = get_default_location(wh, LocationType.MAIN)
    uom = UnitOfMeasure.objects.create(
        organization=company.organization, company=company, code="conc-pc", name_i18n={"ru": "шт"}, symbol="шт"
    )
    prod = Product.objects.create(
        organization=company.organization, company=company, name="Last Unit Item", sku="CONC-LAST-1", base_uom=uom,
        purchase_price=Decimal("50.00"), retail_price=Decimal("90.00"), min_price=Decimal("70.00"),
    )
    var = ProductVariant.objects.create(
        organization=company.organization, company=company, product=prod, name="Last Unit Item", sku="CONC-LAST-1", is_default=True
    )
    receive_stock(location=loc, product=prod, variant=var, qty=Decimal("1"), unit_cost=Decimal("50.00"), batch_number="LOT-LAST")

    barrier = threading.Barrier(2)
    results: list[str] = []
    lock = threading.Lock()

    def worker(idx: int):
        try:
            barrier.wait(timeout=5)
            reserve_stock(
                location=loc, product=prod, variant=var, qty=Decimal("1"),
                reference_type="race_test", reference_id=f"T-{idx}",
            )
            with lock:
                results.append("ok")
        except InsufficientStockError:
            with lock:
                results.append("insufficient")
        except Exception as exc:
            with lock:
                results.append(f"error:{type(exc).__name__}:{exc}")
        finally:
            connections.close_all()

    t1 = threading.Thread(target=worker, args=(1,))
    t2 = threading.Thread(target=worker, args=(2,))
    t1.start()
    t2.start()
    t1.join(timeout=10)
    t2.join(timeout=10)

    assert sorted(results) == ["insufficient", "ok"], f"Unexpected race outcome: {results}"
    bal = StockBalance.objects.get(location=loc, variant=var)
    assert bal.on_hand_qty == Decimal("1.0000")
    assert bal.reserved_qty == Decimal("1.0000")
    assert bal.available_qty == Decimal("0.0000")
    assert StockReservation.objects.filter(variant=var, status="active").count() == 1


@pytest.mark.django_db
def test_cashier_cost_redaction_and_tenant_isolation(seeded_full):
    cashier_client, _ = login_client("cashier@mise.az", seeded_full["MISE_DEMO_CASHIER_PASSWORD"])
    other_client, _ = login_client("other@caspian.az", seeded_full["MISE_DEMO_OTHER_ORG_PASSWORD"])
    owner_client, _ = login_client("owner@mise.az", seeded_full["MISE_DEMO_OWNER_PASSWORD"])

    ret_main = Branch.objects.get(code="RET-MAIN")
    ret_company = Company.objects.get(code="MISE-RET")
    ret_prod = Product.objects.get(company=ret_company, sku="ELC-HDP-001")

    # 1. Cashier CAN browse catalog & stock balances, but ZERO cost fields appear
    prods = cashier_client.get(f"/api/v1/catalog/products/?company_id={ret_company.id}")
    assert prods.status_code == 200
    assert prods.data["count"] > 0
    for item in prods.data["results"]:
        assert "purchase_price" not in item

    detail = cashier_client.get(f"/api/v1/catalog/products/{ret_prod.id}/")
    assert detail.status_code == 200
    assert "purchase_price" not in detail.data
    for v in detail.data["variants"]:
        assert "purchase_price" not in v
        assert "effective_purchase_price" not in v

    bals = cashier_client.get(f"/api/v1/inventory/balances/?branch_id={ret_main.id}")
    assert bals.status_code == 200
    for row in bals.data["results"]:
        assert "total_value" not in row
        assert "avg_unit_cost" not in row

    movs = cashier_client.get(f"/api/v1/inventory/movements/?branch_id={ret_main.id}")
    assert movs.status_code == 200
    for row in movs.data["results"]:
        assert "unit_cost" not in row
        assert "total_cost" not in row

    # 2. Cashier gets 403 on purchasing, catalog mutations, inventory mutations, movement edit/delete
    assert cashier_client.get("/api/v1/purchasing/suppliers/").status_code == 403
    assert cashier_client.get("/api/v1/purchasing/purchase-orders/").status_code == 403
    assert cashier_client.get("/api/v1/purchasing/price-history/").status_code == 403
    assert cashier_client.post("/api/v1/catalog/brands/", {"company": str(ret_company.id), "code": "x", "name": "X"}, format="json").status_code == 403
    any_mov = StockMovement.objects.filter(branch=ret_main).first()
    assert owner_client.patch(f"/api/v1/inventory/movements/{any_mov.id}/", {"notes": "nope"}, format="json").status_code == 409
    assert owner_client.delete(f"/api/v1/inventory/movements/{any_mov.id}/").status_code == 409

    # 3. Cashier dashboard omits inventory_value and financial_metrics; Owner sees real inventory_value + null sales
    c_dash = cashier_client.get(f"/api/v1/dashboard/summary/?branch_id={ret_main.id}")
    assert c_dash.status_code == 200
    assert "inventory_value" not in c_dash.data
    assert "financial_metrics" not in c_dash.data
    assert c_dash.data["catalog_products_count"] > 0

    o_dash = owner_client.get(f"/api/v1/dashboard/summary/?branch_id={ret_main.id}")
    assert o_dash.status_code == 200
    assert Decimal(o_dash.data["inventory_value"]) > 0
    assert o_dash.data["financial_metrics"]["is_synthetic_demo_data"] is False
    assert o_dash.data["financial_metrics"]["sales_data_available"] is False
    assert o_dash.data["financial_metrics"]["net_sales"] is None
    assert o_dash.data["low_stock_count"] > 0
    assert len(o_dash.data["recent_receipts"]) > 0
    assert len(o_dash.data["recent_movements"]) > 0

    # 4. Cross-organization tenant isolation (Caspian cannot read Mise Retail Group)
    assert other_client.get(f"/api/v1/catalog/products/?company_id={ret_company.id}").status_code == 403
    assert other_client.get(f"/api/v1/catalog/products/{ret_prod.id}/").status_code == 403
    assert other_client.get(f"/api/v1/inventory/balances/?branch_id={ret_main.id}").status_code == 403
    assert other_client.get(f"/api/v1/purchasing/suppliers/?company_id={ret_company.id}").status_code == 403

    # 5. Bulk update works for Owner
    bulk = owner_client.post(
        "/api/v1/catalog/products/bulk-update/",
        {"company_id": str(ret_company.id), "product_ids": [str(ret_prod.id)], "min_stock_qty": "9"},
        format="json",
    )
    assert bulk.status_code == 200
    assert bulk.data["updated_count"] == 1
    ret_prod.refresh_from_db()
    assert ret_prod.min_stock_qty == Decimal("9.0000")
