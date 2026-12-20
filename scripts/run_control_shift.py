"""Execute the Sprint 01 control shift (+48 AZN) on a disposable Odoo 19 database.

Runs inside `odoo shell -d <db> --no-http` with `env` in globals.
Creates an attachment on the retail order so filestore persistence across container
restarts can be verified independently of PostgreSQL data.
"""

from __future__ import annotations

import base64
import json
import uuid

MODULE = "mise_baseline"


def ref(xmlid: str):
    rec = env.ref(f"{MODULE}.{xmlid}", raise_if_not_found=False)
    if not rec:
        raise RuntimeError(f"Не найден обязательный XML ID: {MODULE}.{xmlid}")
    return rec


def open_session(cfg, user):
    existing = env["pos.session"].sudo().search(
        [("config_id", "=", cfg.id), ("state", "!=", "closed")], limit=1
    )
    if existing:
        if existing.state == "opening_control":
            existing.set_opening_control(0, "Mise control shift")
        return existing
    session = env["pos.session"].sudo().create({"config_id": cfg.id, "user_id": user.id})
    if session.state == "opening_control":
        session.set_opening_control(0, "Mise control shift")
    return session


def make_paid_order(session, cfg, user, product, qty: float, price_unit: float, pm, table=None):
    subtotal = round(qty * price_unit, 2)
    vals = {
        "session_id": session.id,
        "company_id": cfg.company_id.id,
        "user_id": user.id,
        "pricelist_id": cfg.pricelist_id.id if cfg.pricelist_id else False,
        "pos_reference": f"MISE-{cfg.id}-{uuid.uuid4().hex[:8].upper()}",
        "uuid": str(uuid.uuid4()),
        "amount_tax": 0.0,
        "amount_total": subtotal,
        "amount_paid": 0.0,
        "amount_return": 0.0,
        "lines": [
            (
                0,
                0,
                {
                    "product_id": product.id,
                    "full_product_name": product.display_name,
                    "qty": qty,
                    "price_unit": price_unit,
                    "price_subtotal": subtotal,
                    "price_subtotal_incl": subtotal,
                    "tax_ids": [(5, 0, 0)],
                    "uuid": str(uuid.uuid4()),
                },
            )
        ],
    }
    if table is not None:
        vals["table_id"] = table.id

    order = env["pos.order"].sudo().create(vals)
    order.add_payment(
        {
            "pos_order_id": order.id,
            "payment_method_id": pm.id,
            "amount": subtotal,
        }
    )
    order._process_saved_order(draft=False)
    return order


def snapshot_pickings(order):
    return [
        {
            "id": p.id,
            "name": p.name,
            "state": p.state,
            "origin": p.origin,
            "moves": [
                {
                    "id": m.id,
                    "product": m.product_id.default_code,
                    "qty": float(m.product_uom_qty),
                    "state": m.state,
                }
                for m in p.move_ids
            ],
        }
        for p in order.picking_ids
    ]


def main():
    company = env.ref("base.main_company").sudo()
    warehouse = env["stock.warehouse"].sudo().search([("company_id", "=", company.id)], limit=1)
    manager = ref("user_manager")
    cashier = ref("user_cashier")
    pm = ref("payment_method_training")

    cfg_retail = ref("pos_config_retail")
    cfg_cafe = ref("pos_config_cafe")
    cfg_services = ref("pos_config_services")
    table_1 = ref("table_1")

    prod_m = ref("prod_tshirt_m")
    prod_l = ref("prod_tshirt_l")
    prod_coffee = ref("prod_coffee")
    prod_mounting = ref("prod_mounting")

    def qty(p):
        p.invalidate_recordset(["qty_available", "free_qty"])
        return float(p.with_context(warehouse_id=warehouse.id).qty_available)

    def net_sales():
        orders = env["pos.order"].sudo().search([("state", "in", ["paid", "done"])])
        return round(sum(orders.mapped("amount_total")), 2)

    baseline = {
        "net_sales": net_sales(),
        "qty_tshirt_m": qty(prod_m),
        "qty_tshirt_l": qty(prod_l),
        "update_stock_mode": company.point_of_sale_update_stock_quantities,
        "currency": company.currency_id.name,
        "currency_symbol": company.currency_id.symbol,
    }

    # Stage 1: Retail sale - 1x T-shirt M for 25 AZN
    sess_retail = open_session(cfg_retail, cashier)
    ord_retail = make_paid_order(sess_retail, cfg_retail, cashier, prod_m, 1.0, 25.0, pm)
    stage1 = {
        "session_id": sess_retail.id,
        "session_name": sess_retail.name,
        "order_id": ord_retail.id,
        "order_name": ord_retail.name,
        "pos_reference": ord_retail.pos_reference,
        "state": ord_retail.state,
        "amount_total": float(ord_retail.amount_total),
        "amount_tax": float(ord_retail.amount_tax),
        "payment_ids": ord_retail.payment_ids.ids,
        "payment_amounts": [float(p.amount) for p in ord_retail.payment_ids],
        "net_sales_delta": round(net_sales() - baseline["net_sales"], 2),
        "qty_m_after_order": qty(prod_m),
        "qty_l_after_order": qty(prod_l),
        "line_total_cost": float(ord_retail.lines[0].total_cost),
        "line_margin": float(ord_retail.lines[0].margin),
        "pickings_after_order": snapshot_pickings(ord_retail),
    }

    # Create attachment for filestore persistence verification across container restart.
    att_payload = f"mise-filestore-check:{ord_retail.name}:{ord_retail.pos_reference}".encode("utf-8")
    att = env["ir.attachment"].sudo().create(
        {
            "name": "mise_control_shift_receipt.txt",
            "res_model": "pos.order",
            "res_id": ord_retail.id,
            "type": "binary",
            "datas": base64.b64encode(att_payload),
            "mimetype": "text/plain",
        }
    )

    # Stage 2: Cafe sale - Table 1, 2x Coffee at 4 AZN = 8 AZN
    sess_cafe = open_session(cfg_cafe, manager)
    ord_cafe = make_paid_order(sess_cafe, cfg_cafe, manager, prod_coffee, 2.0, 4.0, pm, table=table_1)
    stage2 = {
        "session_id": sess_cafe.id,
        "session_name": sess_cafe.name,
        "order_id": ord_cafe.id,
        "order_name": ord_cafe.name,
        "pos_reference": ord_cafe.pos_reference,
        "table_number": ord_cafe.table_id.table_number if ord_cafe.table_id else None,
        "state": ord_cafe.state,
        "amount_total": float(ord_cafe.amount_total),
        "amount_tax": float(ord_cafe.amount_tax),
        "payment_ids": ord_cafe.payment_ids.ids,
        "net_sales_delta": round(net_sales() - baseline["net_sales"], 2),
        "pickings_after_order": snapshot_pickings(ord_cafe),
    }

    # Stage 3: Services sale - 1x Tire Mounting for 40 AZN (no stock movement)
    sess_services = open_session(cfg_services, manager)
    moves_before_srv = env["stock.move"].sudo().search_count([("product_id", "=", prod_mounting.id)])
    ord_services = make_paid_order(sess_services, cfg_services, manager, prod_mounting, 1.0, 40.0, pm)
    moves_after_srv = env["stock.move"].sudo().search_count([("product_id", "=", prod_mounting.id)])
    stage3 = {
        "session_id": sess_services.id,
        "session_name": sess_services.name,
        "order_id": ord_services.id,
        "order_name": ord_services.name,
        "pos_reference": ord_services.pos_reference,
        "state": ord_services.state,
        "amount_total": float(ord_services.amount_total),
        "amount_tax": float(ord_services.amount_tax),
        "payment_ids": ord_services.payment_ids.ids,
        "net_sales_delta": round(net_sales() - baseline["net_sales"], 2),
        "picking_count": len(ord_services.picking_ids),
        "service_stock_moves_created": moves_after_srv - moves_before_srv,
    }

    # Stage 4: Refund T-shirt M against original retail receipt (-25 AZN)
    refund_action = ord_retail.refund()
    ord_refund = env["pos.order"].sudo().browse(refund_action["res_id"])
    ord_refund.add_payment(
        {
            "pos_order_id": ord_refund.id,
            "payment_method_id": pm.id,
            "amount": float(ord_refund.amount_total),
        }
    )
    ord_refund._process_saved_order(draft=False)
    stage4 = {
        "session_id": ord_refund.session_id.id,
        "session_name": ord_refund.session_id.name,
        "order_id": ord_refund.id,
        "order_name": ord_refund.name,
        "pos_reference": ord_refund.pos_reference,
        "state": ord_refund.state,
        "is_refund": bool(ord_refund.is_refund),
        "refunded_order_id": ord_refund.refunded_order_id.id if ord_refund.refunded_order_id else None,
        "refunded_orderline_ids": [
            l.refunded_orderline_id.id for l in ord_refund.lines if l.refunded_orderline_id
        ],
        "amount_total": float(ord_refund.amount_total),
        "amount_tax": float(ord_refund.amount_tax),
        "payment_ids": ord_refund.payment_ids.ids,
        "payment_amounts": [float(p.amount) for p in ord_refund.payment_ids],
        "net_sales_delta": round(net_sales() - baseline["net_sales"], 2),
        "qty_m_after_refund_before_close": qty(prod_m),
        "qty_l_after_refund_before_close": qty(prod_l),
        "line_total_cost": float(ord_refund.lines[0].total_cost),
        "line_margin": float(ord_refund.lines[0].margin),
        "pickings_after_refund": snapshot_pickings(ord_refund),
    }

    # Stage 5: Close all three sessions and verify final ledger + stock
    for sess in (sess_retail, sess_cafe, sess_services):
        sess.action_pos_session_closing_control()

    # Re-read state after session close
    all_orders = env["pos.order"].sudo().browse(
        [ord_retail.id, ord_cafe.id, ord_services.id, ord_refund.id]
    )
    report_rows = env["report.pos.order"].sudo().read_group(
        [("order_id", "in", all_orders.ids)],
        ["price_total:sum", "margin:sum"],
        [],
    ) if "order_id" in env["report.pos.order"]._fields else env["report.pos.order"].sudo().read_group(
        [("session_id", "in", [sess_retail.id, sess_cafe.id, sess_services.id])],
        ["price_total:sum", "margin:sum"],
        [],
    )

    final = {
        "sessions": [
            {
                "id": s.id,
                "name": s.name,
                "config": s.config_id.name,
                "state": s.state,
                "update_stock_at_closing": bool(s.update_stock_at_closing),
                "account_move": s.move_id.name if s.move_id else None,
                "picking_count": len(s.picking_ids),
            }
            for s in (sess_retail, sess_cafe, sess_services)
        ],
        "orders_state_after_close": {o.name: o.state for o in all_orders},
        "retail_pickings_after_close": snapshot_pickings(ord_retail),
        "refund_pickings_after_close": snapshot_pickings(ord_refund),
        "net_sales_total": net_sales(),
        "net_sales_delta": round(net_sales() - baseline["net_sales"], 2),
        "total_tax": round(sum(all_orders.mapped("amount_tax")), 2),
        "qty_tshirt_m_final": qty(prod_m),
        "qty_tshirt_l_final": qty(prod_l),
        "service_stock_moves_total": env["stock.move"].sudo().search_count(
            [("product_id", "=", prod_mounting.id)]
        ),
        "report_pos_order": report_rows,
        "attachment": {"id": att.id, "name": att.name, "expected_text": att_payload.decode("utf-8")},
    }

    env.cr.commit()
    print(
        "MISE_SHIFT_RESULT:"
        + json.dumps(
            {
                "baseline": baseline,
                "stage1_retail": stage1,
                "stage2_cafe": stage2,
                "stage3_services": stage3,
                "stage4_refund": stage4,
                "final": final,
            },
            ensure_ascii=False,
            default=str,
        )
    )


main()
