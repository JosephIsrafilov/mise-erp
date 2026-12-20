"""Idempotent baseline seed script for Mise on Odoo 19 Community.

Runs inside `odoo shell -d <db> --no-http` with `env` in globals.
Uses `ir.model.data` under module `mise_baseline` (noupdate=True) so repeated runs
do not create duplicate records or alter stock of posted orders.
"""

from __future__ import annotations

import json
import os
import sys

MODULE = "mise_baseline"


def get_xmlid_record(xmlid: str):
    return env.ref(f"{MODULE}.{xmlid}", raise_if_not_found=False)


def register_xmlid(xmlid: str, record) -> None:
    existing = env["ir.model.data"].sudo().search(
        [("module", "=", MODULE), ("name", "=", xmlid)], limit=1
    )
    if existing:
        if existing.res_id != record.id or existing.model != record._name:
            existing.write({"model": record._name, "res_id": record.id, "noupdate": True})
        return
    env["ir.model.data"].sudo().create(
        {
            "module": MODULE,
            "name": xmlid,
            "model": record._name,
            "res_id": record.id,
            "noupdate": True,
        }
    )


def ensure_record(
    xmlid: str,
    model_name: str,
    vals: dict,
    *,
    lookup_domain: list | None = None,
    update_vals: dict | None = None,
    translations: dict[str, dict[str, str]] | None = None,
    active_langs: set[str] | None = None,
):
    rec = get_xmlid_record(xmlid)
    created = False
    if not rec and lookup_domain:
        rec = env[model_name].sudo().with_context(active_test=False).search(lookup_domain, limit=1)
        if rec:
            register_xmlid(xmlid, rec)
    if not rec:
        rec = env[model_name].sudo().with_context(lang="ru_RU").create(vals)
        register_xmlid(xmlid, rec)
        created = True
    elif update_vals is not None:
        rec.sudo().with_context(lang="ru_RU").write(update_vals)

    if translations and active_langs:
        for lang_code, field_map in translations.items():
            if lang_code in active_langs and field_map:
                rec.sudo().with_context(lang=lang_code).write(field_map)
    return rec, created


def ensure_language(code: str) -> bool:
    lang = env["res.lang"].sudo().with_context(active_test=False).search([("code", "=", code)], limit=1)
    if not lang:
        return False
    if not lang.active:
        wizard = env["base.language.install"].sudo().create({"lang_ids": [(6, 0, [lang.id])]})
        wizard.lang_install()
        env.registry.clear_cache()
        lang = env["res.lang"].sudo().with_context(active_test=False).search([("code", "=", code)], limit=1)
    return bool(lang and lang.active)


def ensure_company_azn():
    company = env.ref("base.main_company").sudo()
    azn = env.ref("base.AZN").sudo()
    if not azn.active:
        azn.write({"active": True})

    if not company.chart_template:
        env["account.chart.template"].sudo().try_loading(
            "generic_coa", company=company, install_demo=False
        )

    vals = {
        "name": "Mise Demo",
        "account_sale_tax_id": False,
        "account_purchase_tax_id": False,
    }
    has_aml = env["account.move.line"].sudo().search_count([("company_id", "=", company.id)]) > 0
    if not has_aml and company.currency_id != azn:
        vals["currency_id"] = azn.id
    company.write(vals)
    return company, azn, has_aml


def ensure_training_payment_method(company):
    # Dedicated bank-type journal without payment terminal or cash counting.
    journal, j_created = ensure_record(
        "journal_training",
        "account.journal",
        {
            "name": "Учебная оплата (тест)",
            "code": "TRN1",
            "type": "bank",
            "company_id": company.id,
        },
        lookup_domain=[("code", "=", "TRN1"), ("company_id", "=", company.id)],
        update_vals={"name": "Учебная оплата (тест)"},
    )
    pm, pm_created = ensure_record(
        "payment_method_training",
        "pos.payment.method",
        {
            "name": "Учебная оплата (тест)",
            "journal_id": journal.id,
            "company_id": company.id,
            "use_payment_terminal": False,
            "split_transactions": False,
        },
        lookup_domain=[("name", "=", "Учебная оплата (тест)"), ("company_id", "=", company.id)],
        update_vals={
            "journal_id": journal.id,
            "use_payment_terminal": False,
            "split_transactions": False,
            "active": True,
        },
    )
    return journal, pm, (j_created or pm_created)


def ensure_template_with_variants(
    *,
    xmlid_tmpl: str,
    name_ru: str,
    name_az: str,
    prod_type: str,
    is_storable: bool,
    list_price: float,
    standard_price: float,
    pos_categ_id: int,
    default_code: str | None = None,
    barcode: str | None = None,
    attribute_line_spec: list[tuple[object, list[object]]] | None = None,
    variant_specs: list[dict] | None = None,
    active_langs: set[str],
):
    tmpl_vals = {
        "name": name_ru,
        "type": prod_type,
        "is_storable": is_storable,
        "list_price": list_price,
        "available_in_pos": True,
        "pos_categ_ids": [(6, 0, [pos_categ_id])],
        "taxes_id": [(5, 0, 0)],
        "supplier_taxes_id": [(5, 0, 0)],
    }
    if default_code and not attribute_line_spec:
        tmpl_vals["default_code"] = default_code
    if barcode and not attribute_line_spec:
        tmpl_vals["barcode"] = barcode

    tmpl = get_xmlid_record(xmlid_tmpl)
    created = False
    if not tmpl:
        create_vals = dict(tmpl_vals)
        if attribute_line_spec:
            create_vals["attribute_line_ids"] = [
                (0, 0, {"attribute_id": attr.id, "value_ids": [(6, 0, [v.id for v in values])]})
                for attr, values in attribute_line_spec
            ]
        tmpl = env["product.template"].sudo().with_context(lang="ru_RU").create(create_vals)
        register_xmlid(xmlid_tmpl, tmpl)
        created = True
    else:
        tmpl.sudo().with_context(lang="ru_RU").write(tmpl_vals)

    if "az_AZ" in active_langs:
        tmpl.sudo().with_context(lang="az_AZ").write({"name": name_az})

    variants_out = {}
    if variant_specs:
        for spec in variant_specs:
            target_val_ids = {v.id for v in spec["attr_values"]}
            matched = None
            for variant in tmpl.product_variant_ids:
                v_ids = set(variant.product_template_attribute_value_ids.mapped("product_attribute_value_id").ids)
                if v_ids == target_val_ids:
                    matched = variant
                    break
            if not matched:
                raise RuntimeError(f"Не найден вариант {spec['xmlid']} для шаблона {name_ru}")
            register_xmlid(spec["xmlid"], matched)
            v_update = {
                "standard_price": spec["standard_price"],
            }
            if spec.get("default_code"):
                v_update["default_code"] = spec["default_code"]
            if spec.get("barcode"):
                v_update["barcode"] = spec["barcode"]
            matched.sudo().write(v_update)
            variants_out[spec["xmlid"]] = matched
    else:
        variant = tmpl.product_variant_id
        single_xmlid = xmlid_tmpl.replace("tmpl_", "prod_", 1)
        register_xmlid(single_xmlid, variant)
        variant.sudo().write({"standard_price": standard_price})
        variants_out[single_xmlid] = variant

    return tmpl, variants_out, created


def seed_initial_stock(warehouse, product_quantities: list[tuple[str, object, float]]) -> dict[str, dict]:
    icp = env["ir.config_parameter"].sudo()
    quant_model = env["stock.quant"].sudo().with_context(inventory_mode=True)
    results = {}
    for xmlid, product, target_qty in product_quantities:
        param_key = f"{MODULE}.stock_seeded.{xmlid}"
        already_flagged = bool(icp.get_param(param_key))
        move_count = env["stock.move"].sudo().search_count([("product_id", "=", product.id)])
        current_qty = float(product.with_context(warehouse_id=warehouse.id).qty_available)
        if already_flagged or move_count > 0:
            results[xmlid] = {
                "action": "skipped",
                "reason": "already_seeded" if already_flagged else "has_stock_moves",
                "qty_available": current_qty,
                "move_count": move_count,
            }
            if not already_flagged and move_count > 0:
                icp.set_param(param_key, "1")
            continue

        quant = quant_model.search(
            [("product_id", "=", product.id), ("location_id", "=", warehouse.lot_stock_id.id)],
            limit=1,
        )
        if quant:
            quant.write({"inventory_quantity": target_qty})
        else:
            quant = quant_model.create(
                {
                    "product_id": product.id,
                    "location_id": warehouse.lot_stock_id.id,
                    "inventory_quantity": target_qty,
                }
            )
        quant.action_apply_inventory()
        icp.set_param(param_key, "1")
        new_qty = float(product.with_context(warehouse_id=warehouse.id).qty_available)
        results[xmlid] = {"action": "seeded", "target_qty": target_qty, "qty_available": new_qty}
    return results


def ensure_users(company):
    admin_pw = os.environ.get("ODOO_ADMIN_PASSWORD", "")
    manager_pw = os.environ.get("MISE_MANAGER_PASSWORD", "")
    cashier_pw = os.environ.get("MISE_CASHIER_PASSWORD", "")
    if not (admin_pw and manager_pw and cashier_pw):
        raise RuntimeError(
            "Переменные окружения ODOO_ADMIN_PASSWORD, MISE_MANAGER_PASSWORD, MISE_CASHIER_PASSWORD обязательны."
        )

    g_internal = env.ref("base.group_user")
    g_pos_user = env.ref("point_of_sale.group_pos_user")
    g_pos_manager = env.ref("point_of_sale.group_pos_manager")
    g_stock_manager = env.ref("stock.group_stock_manager")

    admin = env.ref("base.user_admin").sudo()
    admin.write({"password": admin_pw, "lang": "ru_RU", "company_id": company.id})

    manager, mgr_created = ensure_record(
        "user_manager",
        "res.users",
        {
            "name": "Управляющий Mise",
            "login": "manager@mise.local",
            "email": "manager@mise.local",
            "password": manager_pw,
            "lang": "ru_RU",
            "company_id": company.id,
            "company_ids": [(6, 0, [company.id])],
            "group_ids": [(6, 0, [g_internal.id, g_pos_manager.id, g_stock_manager.id])],
        },
        lookup_domain=[("login", "=", "manager@mise.local")],
        update_vals={
            "name": "Управляющий Mise",
            "password": manager_pw,
            "lang": "ru_RU",
            "company_id": company.id,
            "company_ids": [(6, 0, [company.id])],
            "group_ids": [(6, 0, [g_internal.id, g_pos_manager.id, g_stock_manager.id])],
            "active": True,
        },
    )

    cashier, cash_created = ensure_record(
        "user_cashier",
        "res.users",
        {
            "name": "Кассир Магазина",
            "login": "cashier@mise.local",
            "email": "cashier@mise.local",
            "password": cashier_pw,
            "lang": "ru_RU",
            "company_id": company.id,
            "company_ids": [(6, 0, [company.id])],
            "group_ids": [(6, 0, [g_internal.id, g_pos_user.id])],
        },
        lookup_domain=[("login", "=", "cashier@mise.local")],
        update_vals={
            "name": "Кассир Магазина",
            "password": cashier_pw,
            "lang": "ru_RU",
            "company_id": company.id,
            "company_ids": [(6, 0, [company.id])],
            "group_ids": [(6, 0, [g_internal.id, g_pos_user.id])],
            "active": True,
        },
    )
    return {
        "admin": {"id": admin.id, "login": admin.login},
        "manager": {"id": manager.id, "login": manager.login, "created": mgr_created},
        "cashier": {"id": cashier.id, "login": cashier.login, "created": cash_created},
    }


def main():
    ru_ok = ensure_language("ru_RU")
    az_ok = ensure_language("az_AZ")
    active_langs = {c for c, ok in (("ru_RU", ru_ok), ("az_AZ", az_ok)) if ok}

    company, azn, has_aml = ensure_company_azn()
    warehouse = env["stock.warehouse"].sudo().search([("company_id", "=", company.id)], limit=1)
    if not warehouse:
        raise RuntimeError("Не найден склад компании Mise Demo.")

    journal, pm_training, _ = ensure_training_payment_method(company)

    # POS categories
    categ_specs = [
        ("pos_categ_apparel", "Одежда", "Geyim", 10),
        ("pos_categ_electronics", "Электроника", "Elektronika", 20),
        ("pos_categ_auto", "Автотовары", "Avto mallar", 30),
        ("pos_categ_cafe", "Кафе", "Kafe", 40),
        ("pos_categ_services", "Услуги", "Xidmətlər", 50),
    ]
    categs = {}
    for xmlid, name_ru, name_az, seq in categ_specs:
        rec, _ = ensure_record(
            xmlid,
            "pos.category",
            {"name": name_ru, "sequence": seq},
            update_vals={"name": name_ru, "sequence": seq},
            translations={"az_AZ": {"name": name_az}},
            active_langs=active_langs,
        )
        categs[xmlid] = rec

    # Restaurant floor & tables
    floor_main, _ = ensure_record(
        "floor_main",
        "restaurant.floor",
        {"name": "Основной зал", "sequence": 1},
        update_vals={"name": "Основной зал", "sequence": 1},
        translations={"az_AZ": {"name": "Əsas zal"}},
        active_langs=active_langs,
    )
    table_1, _ = ensure_record(
        "table_1",
        "restaurant.table",
        {
            "table_number": 1,
            "floor_id": floor_main.id,
            "seats": 4,
            "identifier": "MISE-CAFE-T1",
            "position_h": 120.0,
            "position_v": 120.0,
            "width": 100.0,
            "height": 100.0,
        },
        update_vals={"table_number": 1, "floor_id": floor_main.id, "seats": 4, "active": True},
    )
    table_2, _ = ensure_record(
        "table_2",
        "restaurant.table",
        {
            "table_number": 2,
            "floor_id": floor_main.id,
            "seats": 4,
            "identifier": "MISE-CAFE-T2",
            "position_h": 300.0,
            "position_v": 120.0,
            "width": 100.0,
            "height": 100.0,
        },
        update_vals={"table_number": 2, "floor_id": floor_main.id, "seats": 4, "active": True},
    )

    # Three POS configurations in the single company
    pos_specs = [
        (
            "pos_config_retail",
            "Mise — Магазин",
            False,
            [
                categs["pos_categ_apparel"].id,
                categs["pos_categ_electronics"].id,
                categs["pos_categ_auto"].id,
            ],
            [],
        ),
        (
            "pos_config_cafe",
            "Mise — Кафе",
            True,
            [categs["pos_categ_cafe"].id],
            [floor_main.id],
        ),
        (
            "pos_config_services",
            "Mise — Услуги",
            False,
            [categs["pos_categ_services"].id],
            [],
        ),
    ]
    pos_configs = {}
    for xmlid, name, is_restaurant, categ_ids, floor_ids in pos_specs:
        existing = get_xmlid_record(xmlid)
        has_open_session = bool(
            existing
            and env["pos.session"]
            .sudo()
            .search_count([("config_id", "=", existing.id), ("state", "!=", "closed")])
        )
        cfg_vals = {
            "name": name,
            "company_id": company.id,
            "picking_type_id": warehouse.pos_type_id.id,
            "module_pos_restaurant": is_restaurant,
            "limit_categories": True,
            "iface_available_categ_ids": [(6, 0, categ_ids)],
            "payment_method_ids": [(6, 0, [pm_training.id])],
            "iface_tax_included": "total",
            "set_maximum_difference": False,
        }
        if "cash_control" in env["pos.config"]._fields:
            cfg_vals["cash_control"] = False
        if floor_ids:
            cfg_vals["floor_ids"] = [(6, 0, floor_ids)]

        if not existing:
            cfg = env["pos.config"].sudo().create(cfg_vals)
            register_xmlid(xmlid, cfg)
        else:
            cfg = existing.sudo()
            if not has_open_session:
                cfg.write(cfg_vals)
        pos_configs[xmlid] = {
            "id": cfg.id,
            "name": cfg.name,
            "module_pos_restaurant": cfg.module_pos_restaurant,
            "floor_ids": cfg.floor_ids.ids,
            "has_open_session": has_open_session,
        }

    # Attributes & Values
    attr_size, _ = ensure_record(
        "attr_size",
        "product.attribute",
        {"name": "Размер", "create_variant": "always"},
        update_vals={"name": "Размер"},
        translations={"az_AZ": {"name": "Ölçü"}},
        active_langs=active_langs,
    )
    val_m, _ = ensure_record(
        "attr_size_m",
        "product.attribute.value",
        {"name": "M", "attribute_id": attr_size.id},
        update_vals={"name": "M"},
    )
    val_l, _ = ensure_record(
        "attr_size_l",
        "product.attribute.value",
        {"name": "L", "attribute_id": attr_size.id},
        update_vals={"name": "L"},
    )

    attr_tire, _ = ensure_record(
        "attr_tire_size",
        "product.attribute",
        {"name": "Размер шины", "create_variant": "always"},
        update_vals={"name": "Размер шины"},
        translations={"az_AZ": {"name": "Təkər ölçüsü"}},
        active_langs=active_langs,
    )
    val_tire_205, _ = ensure_record(
        "attr_tire_205_55_r16",
        "product.attribute.value",
        {"name": "205/55 R16", "attribute_id": attr_tire.id},
        update_vals={"name": "205/55 R16"},
    )

    # Catalog products
    _, v_tshirt, _ = ensure_template_with_variants(
        xmlid_tmpl="tmpl_tshirt",
        name_ru="Футболка базовая",
        name_az="Baza köynək",
        prod_type="consu",
        is_storable=True,
        list_price=25.0,
        standard_price=14.0,
        pos_categ_id=categs["pos_categ_apparel"].id,
        attribute_line_spec=[(attr_size, [val_m, val_l])],
        variant_specs=[
            {
                "xmlid": "prod_tshirt_m",
                "attr_values": [val_m],
                "default_code": "MISE-TSHIRT-M",
                "barcode": "2000000001011",
                "standard_price": 14.0,
            },
            {
                "xmlid": "prod_tshirt_l",
                "attr_values": [val_l],
                "default_code": "MISE-TSHIRT-L",
                "barcode": "2000000001028",
                "standard_price": 14.0,
            },
        ],
        active_langs=active_langs,
    )
    _, v_headphones, _ = ensure_template_with_variants(
        xmlid_tmpl="tmpl_headphones",
        name_ru="Наушники беспроводные Mise Air",
        name_az="Simsiz qulaqlıq Mise Air",
        prod_type="consu",
        is_storable=True,
        list_price=85.0,
        standard_price=50.0,
        pos_categ_id=categs["pos_categ_electronics"].id,
        default_code="MISE-AUDIO-001",
        barcode="2000000002018",
        active_langs=active_langs,
    )
    _, v_tire, _ = ensure_template_with_variants(
        xmlid_tmpl="tmpl_tire",
        name_ru="Шина летняя",
        name_az="Yay təkəri",
        prod_type="consu",
        is_storable=True,
        list_price=150.0,
        standard_price=110.0,
        pos_categ_id=categs["pos_categ_auto"].id,
        attribute_line_spec=[(attr_tire, [val_tire_205])],
        variant_specs=[
            {
                "xmlid": "prod_tire_205_55_r16",
                "attr_values": [val_tire_205],
                "default_code": "MISE-TIRE-20555R16",
                "barcode": "2000000003015",
                "standard_price": 110.0,
            },
        ],
        active_langs=active_langs,
    )
    _, v_coffee, _ = ensure_template_with_variants(
        xmlid_tmpl="tmpl_coffee",
        name_ru="Кофе Американо",
        name_az="Kofe Amerikano",
        prod_type="consu",
        is_storable=False,
        list_price=4.0,
        standard_price=1.2,
        pos_categ_id=categs["pos_categ_cafe"].id,
        default_code="MISE-CAFE-COFFEE",
        active_langs=active_langs,
    )
    _, v_mounting, _ = ensure_template_with_variants(
        xmlid_tmpl="tmpl_mounting",
        name_ru="Монтаж шин",
        name_az="Təkər montajı",
        prod_type="service",
        is_storable=False,
        list_price=40.0,
        standard_price=15.0,
        pos_categ_id=categs["pos_categ_services"].id,
        default_code="MISE-SRV-MOUNT",
        active_langs=active_langs,
    )

    stock_results = seed_initial_stock(
        warehouse,
        [
            ("prod_tshirt_m", v_tshirt["prod_tshirt_m"], 10.0),
            ("prod_tshirt_l", v_tshirt["prod_tshirt_l"], 8.0),
            ("prod_headphones", v_headphones["prod_headphones"], 5.0),
            ("prod_tire_205_55_r16", v_tire["prod_tire_205_55_r16"], 6.0),
        ],
    )

    users = ensure_users(company)

    # Clear ORM cache after language/config writes and commit.
    env.cr.commit()

    summary = {
        "company": {
            "id": company.id,
            "name": company.name,
            "currency": company.currency_id.name,
            "currency_symbol": company.currency_id.symbol,
            "currency_rounding": company.currency_id.rounding,
            "chart_template": company.chart_template,
            "update_stock_quantities": company.point_of_sale_update_stock_quantities,
            "currency_locked_by_aml": has_aml,
        },
        "languages": sorted(active_langs),
        "payment_method": {"id": pm_training.id, "name": pm_training.name, "journal_code": journal.code},
        "pos_configs": pos_configs,
        "floor": {"id": floor_main.id, "tables": [table_1.table_number, table_2.table_number]},
        "stock": stock_results,
        "users": users,
        "counts": {
            "pos_config": env["pos.config"].sudo().search_count([]),
            "pos_category": env["pos.category"].sudo().search_count([]),
            "product_template_mise": env["ir.model.data"].sudo().search_count(
                [("module", "=", MODULE), ("model", "=", "product.template")]
            ),
            "product_product_mise": env["ir.model.data"].sudo().search_count(
                [("module", "=", MODULE), ("model", "=", "product.product")]
            ),
            "pos_payment_method_mise": env["ir.model.data"].sudo().search_count(
                [("module", "=", MODULE), ("model", "=", "pos.payment.method")]
            ),
        },
    }
    print("MISE_SEED_RESULT:" + json.dumps(summary, ensure_ascii=False))


main()
