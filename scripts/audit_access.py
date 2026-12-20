"""Server-side role/access, catalog search, and AZN/az_AZ audit for Mise on Odoo 19.

Runs inside `odoo shell -d <db> --no-http` with `env` in globals.
Does NOT permanently mutate any business data (writes tested inside savepoints and rolled back).
"""

from __future__ import annotations

import json

from odoo.exceptions import AccessError

MODULE = "mise_baseline"


def ref(xmlid: str):
    return env.ref(f"{MODULE}.{xmlid}", raise_if_not_found=False)


def main():
    manager = ref("user_manager")
    cashier = ref("user_cashier")
    cfg_retail = ref("pos_config_retail")
    cfg_cafe = ref("pos_config_cafe")
    cfg_services = ref("pos_config_services")
    prod_m = ref("prod_tshirt_m")
    company = env.ref("base.main_company").sudo()

    c_env = env(user=cashier)
    m_env = env(user=manager)

    audit = {
        "cashier_groups": cashier.group_ids.mapped("name"),
        "manager_groups": manager.group_ids.mapped("name"),
        "cashier_checks": {},
        "manager_checks": {},
        "catalog_search": {},
        "localization": {},
    }

    # 1. Cashier reading standard_price (purchase cost) on product.product & product.template
    for model_name, rec_id in (
        ("product.product", prod_m.id),
        ("product.template", prod_m.product_tmpl_id.id),
    ):
        key = f"read_standard_price_{model_name}"
        try:
            rec = c_env[model_name].browse(rec_id)
            val = rec.read(["standard_price"])[0]["standard_price"]
            audit["cashier_checks"][key] = {"allowed": True, "value": float(val)}
        except AccessError as exc:
            audit["cashier_checks"][key] = {"allowed": False, "error": str(exc)}

    # 2. Cashier reading pos.config records (including Cafe & Services)
    try:
        visible_cfgs = c_env["pos.config"].search([]).mapped("name")
        audit["cashier_checks"]["visible_pos_configs"] = {
            "allowed": True,
            "configs": visible_cfgs,
            "sees_cafe": cfg_cafe.name in visible_cfgs,
            "sees_services": cfg_services.name in visible_cfgs,
        }
    except AccessError as exc:
        audit["cashier_checks"]["visible_pos_configs"] = {"allowed": False, "error": str(exc)}

    # 3. Cashier attempting to write pos.config (tested inside savepoint and rolled back!)
    try:
        with env.cr.savepoint():
            c_env["pos.config"].browse(cfg_cafe.id).write({"name": cfg_cafe.name})
            raise RuntimeError("__ROLLBACK_ALLOWED__")
    except AccessError as exc:
        audit["cashier_checks"]["write_other_pos_config"] = {"allowed": False, "error": str(exc)}
    except RuntimeError as exc:
        if str(exc) == "__ROLLBACK_ALLOWED__":
            audit["cashier_checks"]["write_other_pos_config"] = {"allowed": True}
        else:
            raise

    # 4. Cashier reading pos.order & pos.session from other POS configs
    other_cfg_ids = [cfg_cafe.id, cfg_services.id]
    try:
        other_orders = c_env["pos.order"].search([("config_id", "in", other_cfg_ids)])
        total_other_orders_sudo = env["pos.order"].sudo().search_count(
            [("config_id", "in", other_cfg_ids)]
        )
        audit["cashier_checks"]["read_other_pos_orders"] = {
            "allowed": True,
            "visible_count": len(other_orders),
            "actual_count_sudo": total_other_orders_sudo,
            "order_names": other_orders.mapped("name"),
        }
    except AccessError as exc:
        audit["cashier_checks"]["read_other_pos_orders"] = {"allowed": False, "error": str(exc)}

    try:
        other_sessions = c_env["pos.session"].search([("config_id", "in", other_cfg_ids)])
        total_other_sessions_sudo = env["pos.session"].sudo().search_count(
            [("config_id", "in", other_cfg_ids)]
        )
        audit["cashier_checks"]["read_other_pos_sessions"] = {
            "allowed": True,
            "visible_count": len(other_sessions),
            "actual_count_sudo": total_other_sessions_sudo,
        }
    except AccessError as exc:
        audit["cashier_checks"]["read_other_pos_sessions"] = {"allowed": False, "error": str(exc)}

    # 5. Cashier reading pos.order.line margin / total_cost if orders exist
    any_line = env["pos.order.line"].sudo().search([], limit=1)
    if any_line:
        try:
            vals = c_env["pos.order.line"].browse(any_line.id).read(["total_cost", "margin"])[0]
            audit["cashier_checks"]["read_order_line_cost_margin"] = {
                "allowed": True,
                "total_cost": float(vals["total_cost"]),
                "margin": float(vals["margin"]),
            }
        except AccessError as exc:
            audit["cashier_checks"]["read_order_line_cost_margin"] = {
                "allowed": False,
                "error": str(exc),
            }
    else:
        audit["cashier_checks"]["read_order_line_cost_margin"] = {
            "allowed": None,
            "note": "no_orders_in_db",
        }

    # 6. Cashier reading stock.quant & report.pos.order
    try:
        quants = c_env["stock.quant"].search([], limit=5)
        audit["cashier_checks"]["read_stock_quant"] = {"allowed": True, "count": len(quants)}
    except AccessError as exc:
        audit["cashier_checks"]["read_stock_quant"] = {"allowed": False, "error": str(exc)}

    try:
        reports = c_env["report.pos.order"].search([])
        audit["cashier_checks"]["read_report_pos_order"] = {"allowed": True, "count": len(reports)}
    except AccessError as exc:
        audit["cashier_checks"]["read_report_pos_order"] = {"allowed": False, "error": str(exc)}

    # Manager checks
    audit["manager_checks"] = {
        "standard_price_tshirt_m": float(
            m_env["product.product"].browse(prod_m.id).read(["standard_price"])[0]["standard_price"]
        ),
        "visible_pos_configs": m_env["pos.config"].search([]).mapped("name"),
        "visible_orders_count": m_env["pos.order"].search_count([]),
        "stock_quant_count": m_env["stock.quant"].search_count([]),
    }

    # Catalog search as cashier
    for label, term in (
        ("headphones", "наушник"),
        ("tire_size", "205/55 R16"),
        ("tshirt_m", "MISE-TSHIRT-M"),
    ):
        found = c_env["product.product"].search(
            [
                "|",
                "|",
                ("name", "ilike", term),
                ("default_code", "ilike", term),
                ("product_template_attribute_value_ids.name", "ilike", term),
            ]
        )
        audit["catalog_search"][label] = {
            "term": term,
            "count": len(found),
            "matches": [
                {
                    "id": p.id,
                    "display_name": p.display_name,
                    "default_code": p.default_code,
                    "price": float(p.lst_price),
                    "qty_available": float(p.qty_available),
                }
                for p in found
            ],
        }

    # Localization (AZN + ru_RU / az_AZ)
    azn = company.currency_id
    tmpl_ru = prod_m.product_tmpl_id.sudo().with_context(lang="ru_RU").name
    tmpl_az = prod_m.product_tmpl_id.sudo().with_context(lang="az_AZ").name
    tire_az = ref("tmpl_tire").sudo().with_context(lang="az_AZ").name
    audit["localization"] = {
        "currency": azn.name,
        "symbol": azn.symbol,
        "rounding": azn.rounding,
        "round_test_25_005": float(azn.round(25.005)),
        "round_test_48_00": float(azn.round(48.0)),
        "tshirt_ru": tmpl_ru,
        "tshirt_az": tmpl_az,
        "tire_az": tire_az,
        "az_chars_present": all(ch in tire_az for ch in ("ə",)),
        "active_langs": env["res.lang"].sudo().search([("active", "=", True)]).mapped("code"),
    }

    print("MISE_AUDIT_RESULT:" + json.dumps(audit, ensure_ascii=False))


main()
