use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue};
use axum::Json;
use mise_core::auth::mint_token_pair;
use mise_core::db::create_pool;
use mise_core::password::{hash_password_with_iterations, hash_pin_pbkdf2};
use mise_core::{AppConfig, AppError};
use mise_modules::ai_gateway::{owner_copilot, scan_invoice, voice_order};
use mise_modules::intelligence::{
    alerts, menu_matrix, procurement_forecast, upsell, IntelQuery, UpsellQuery,
};
use mise_modules::inventory::{
    ensure_warehouse_locations_tx, get_default_location_tx, load_location_ctx_tx, receive_stock_tx,
};
use mise_modules::pos::shifts_open;
use mise_modules::restaurant::{
    kds_line_status, kds_tickets, orders_checkout, orders_create, orders_send_to_kitchen,
    orders_void_line, skewer_close, skewer_mount, tables_list, BranchQuery,
};
use mise_modules::state::AppState;
use mise_modules::terminal_auth::{devices_pair, manager_override, pin_switch};
use rust_decimal::Decimal;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations");

async fn test_pool() -> Option<PgPool> {
    let url = std::env::var("MISE_TEST_DATABASE_URL")
        .or_else(|_| std::env::var("MISE_DATABASE_URL"))
        .ok()?;
    let pool = create_pool(&url, 16).await.expect("connect test postgres");
    MIGRATOR.run(&pool).await.expect("run migrations");
    Some(pool)
}

fn make_headers(state: &AppState, uid: Uuid) -> HeaderMap {
    let (access, _, _, _) = mint_token_pair(
        &state.config.secret_key,
        uid,
        state.config.jwt_access_minutes,
        state.config.jwt_refresh_days,
    )
    .expect("mint jwt");
    let mut headers = HeaderMap::new();
    headers.insert(
        header::AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {access}")).unwrap(),
    );
    headers
}

struct DonerFixture {
    state: AppState,
    branch_id: Uuid,
    wh_id: Uuid,
    reg_id: Uuid,
    table_id: Uuid,
    owner_h: HeaderMap,
    waiter_h: HeaderMap,
    kitchen_h: HeaderMap,
    cashier_h: HeaderMap,
    raw_chick_vid: Uuid,
    cook_chick_vid: Uuid,
    lavash_vid: Uuid,
    bag_vid: Uuid,
    doner_vid: Uuid,
    ayran_vid: Uuid,
    mod_extra_meat_id: Uuid,
    mod_no_onion_id: Uuid,
}

async fn ensure_perm(pool: &PgPool, role_id: Uuid, code: &str) {
    sqlx::query(
        "INSERT INTO mise_permissions (id, created_at, updated_at, code, name, category, description)
         VALUES ($1,now(),now(),$2,$2,'restaurant','') ON CONFLICT (code) DO NOTHING",
    )
    .bind(Uuid::new_v4())
    .bind(code)
    .execute(pool)
    .await
    .unwrap();
    let pid: Uuid = sqlx::query_scalar("SELECT id FROM mise_permissions WHERE code=$1")
        .bind(code)
        .fetch_one(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO mise_roles_permissions (role_id, permission_id) VALUES ($1,$2) ON CONFLICT DO NOTHING",
    )
    .bind(role_id)
    .bind(pid)
    .execute(pool)
    .await
    .unwrap();
}

async fn build_fixture(pool: PgPool) -> DonerFixture {
    let tag = Uuid::new_v4().simple().to_string()[..8].to_string();
    let config = AppConfig {
        database_url: String::new(),
        secret_key: format!("test-secret-{tag}"),
        host: "127.0.0.1".into(),
        port: 0,
        jwt_access_minutes: 30,
        jwt_refresh_days: 7,
        cors_origins: vec![],
        max_db_connections: 16,
        odoo_adapter_enabled: false,
        debug: true,
        ai_provider: "mock".into(),
        ai_api_key: String::new(),
        ai_model: "gemini-2.5-flash".into(),
    };
    let state = AppState::new(pool.clone(), config);

    let shared_pw = hash_password_with_iterations("TestPass123!", 10_000).unwrap();
    let mk_user = |role_code: &str, pin: &str| {
        let pool = pool.clone();
        let tag = tag.clone();
        let role_code = role_code.to_string();
        let pin = pin.to_string();
        let pw = shared_pw.clone();
        async move {
            let uid = Uuid::new_v4();
            let pin_h = hash_pin_pbkdf2(&pin).unwrap();
            sqlx::query(
                "INSERT INTO mise_users (id, password, pin_hash, is_superuser, is_staff, is_active, created_at, updated_at, email, full_name, preferred_language)
                 VALUES ($1,$2,$3,false,false,true,now(),now(),$4,$5,'ru')",
            )
            .bind(uid)
            .bind(pw)
            .bind(pin_h)
            .bind(format!("{role_code}-{tag}@mise.test"))
            .bind(format!("Test {role_code}"))
            .execute(&pool)
            .await
            .unwrap();
            uid
        }
    };

    let owner_id = mk_user("owner", "9999").await;
    let waiter_id = mk_user("waiter", "1111").await;
    let kitchen_id = mk_user("kitchen", "2222").await;
    let cashier_id = mk_user("cashier", "3333").await;

    let org_id = Uuid::new_v4();
    let comp_id = Uuid::new_v4();
    let branch_id = Uuid::new_v4();
    let wh_id = Uuid::new_v4();
    let reg_id = Uuid::new_v4();
    sqlx::query("INSERT INTO mise_organizations (id, created_at, updated_at, name, slug, default_currency, default_language, is_active, owner_id) VALUES ($1,now(),now(),'Org',$2,'AZN','ru',true,$3)")
        .bind(org_id).bind(format!("org-{tag}")).bind(owner_id).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO mise_companies (id, created_at, updated_at, organization_id, name, code, legal_name, tax_id, currency, timezone, is_active) VALUES ($1,now(),now(),$2,'Doner Co',$3,'Doner LLC','','AZN','Asia/Baku',true)")
        .bind(comp_id).bind(org_id).bind(format!("DC-{tag}")).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO mise_branches (id, created_at, updated_at, organization_id, company_id, name, code, address, phone, is_active) VALUES ($1,now(),now(),$2,$3,'Doner Main',$4,'Baku','',true)")
        .bind(branch_id).bind(org_id).bind(comp_id).bind(format!("DM-{tag}")).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO mise_warehouses (id, created_at, updated_at, organization_id, company_id, branch_id, name, code, is_default, is_active) VALUES ($1,now(),now(),$2,$3,$4,'WH','WH1',true,true)")
        .bind(wh_id).bind(org_id).bind(comp_id).bind(branch_id).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO mise_business_profiles (id, created_at, updated_at, organization_id, company_id, branch_id, mode, enabled_modes, template_code, feature_flags, catalog_attribute_schema, receipt_settings) VALUES ($1,now(),now(),$2,$3,$4,'restaurant','[\"restaurant\"]'::jsonb,'doner_fast_casual','{\"tables\":true,\"kds\":true,\"allow_recipe_shortfall\":true}'::jsonb,'{}'::jsonb,'{}'::jsonb)")
        .bind(Uuid::new_v4()).bind(org_id).bind(comp_id).bind(branch_id).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO mise_pos_registers (id, organization_id, company_id, branch_id, warehouse_id, code, name, is_active) VALUES ($1,$2,$3,$4,$5,'REG1','Counter',true)")
        .bind(reg_id).bind(org_id).bind(comp_id).bind(branch_id).bind(wh_id).execute(&pool).await.unwrap();

    // Roles + memberships
    let mk_role = |code: &str, perms: &'static [&'static str]| {
        let pool = pool.clone();
        let code = code.to_string();
        async move {
            let rid: Uuid = if let Some(id) =
                sqlx::query_scalar::<_, Uuid>("SELECT id FROM mise_roles WHERE code=$1")
                    .bind(&code)
                    .fetch_optional(&pool)
                    .await
                    .unwrap()
            {
                id
            } else {
                let id = Uuid::new_v4();
                sqlx::query("INSERT INTO mise_roles (id, created_at, updated_at, code, name, description, is_system) VALUES ($1,now(),now(),$2,$2,'',true)")
                    .bind(id).bind(&code).execute(&pool).await.unwrap();
                id
            };
            for p in perms {
                ensure_perm(&pool, rid, p).await;
            }
            rid
        }
    };
    let r_owner = mk_role(
        "owner",
        &[
            "branch.view",
            "branch.manage",
            "pos.sell",
            "pos.void_after_prep",
            "tables.manage",
            "kitchen.view",
            "kitchen.manage",
            "recipes.manage",
            "intelligence.view",
            "finance.view_cost",
            "finance.view_profit",
            "finance.view_reports",
            "inventory.manage",
            "purchasing.view",
            "purchasing.manage",
        ],
    )
    .await;
    let r_waiter = mk_role("waiter", &["branch.view", "pos.sell", "tables.manage"]).await;
    let r_kitchen = mk_role(
        "kitchen_staff",
        &["branch.view", "kitchen.view", "kitchen.manage"],
    )
    .await;
    let r_cashier = mk_role("cashier", &["branch.view", "pos.sell", "pos.refund"]).await;

    for (uid, rid) in [
        (owner_id, r_owner),
        (waiter_id, r_waiter),
        (kitchen_id, r_kitchen),
        (cashier_id, r_cashier),
    ] {
        let mid = Uuid::new_v4();
        sqlx::query("INSERT INTO mise_memberships (id, created_at, updated_at, user_id, organization_id, role_id, all_companies, all_branches, is_active) VALUES ($1,now(),now(),$2,$3,$4,true,true,true)")
            .bind(mid).bind(uid).bind(org_id).bind(rid).execute(&pool).await.unwrap();
    }

    // Zone + Table 3
    let zone_id = Uuid::new_v4();
    let table_id = Uuid::new_v4();
    sqlx::query("INSERT INTO mise_dining_zones (id, organization_id, company_id, branch_id, code, name, sort_order) VALUES ($1,$2,$3,$4,'HALL','Hall',1)")
        .bind(zone_id).bind(org_id).bind(comp_id).bind(branch_id).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO mise_dining_tables (id, organization_id, company_id, branch_id, zone_id, code, name, seats_count, shape) VALUES ($1,$2,$3,$4,$5,'T3','Table 3',4,'square')")
        .bind(table_id).bind(org_id).bind(comp_id).bind(branch_id).bind(zone_id).execute(&pool).await.unwrap();

    // UOMs + products
    let uom_kg = Uuid::new_v4();
    let uom_pcs = Uuid::new_v4();
    sqlx::query("INSERT INTO mise_uoms (id, created_at, updated_at, organization_id, company_id, code, name_i18n, symbol, \"precision\", is_active) VALUES ($1,now(),now(),$2,$3,'kg','{}'::jsonb,'kg',4,true)")
        .bind(uom_kg).bind(org_id).bind(comp_id).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO mise_uoms (id, created_at, updated_at, organization_id, company_id, code, name_i18n, symbol, \"precision\", is_active) VALUES ($1,now(),now(),$2,$3,'pcs','{}'::jsonb,'pcs',0,true)")
        .bind(uom_pcs).bind(org_id).bind(comp_id).execute(&pool).await.unwrap();

    let mk_prod = |sku: &str,
                   name: &str,
                   ptype: &str,
                   uom: Uuid,
                   track: bool,
                   buy: &str,
                   sell: &str| {
        let pool = pool.clone();
        let sku = sku.to_string();
        let name = name.to_string();
        let ptype = ptype.to_string();
        let buy = buy.to_string();
        let sell = sell.to_string();
        async move {
            let pid = Uuid::new_v4();
            let vid = Uuid::new_v4();
            sqlx::query("INSERT INTO mise_products (id, created_at, updated_at, organization_id, company_id, name, name_i18n, sku, product_type, base_uom_id, purchase_price, retail_price, min_price, track_inventory, track_batches, track_expiry, min_stock_qty, description, extension_metadata, is_archived, is_active) VALUES ($1,now(),now(),$2,$3,$4,'{}'::jsonb,$5,$6,$7,$8,$9,0,$10,$10,false,0,'','{}'::jsonb,false,true)")
                .bind(pid).bind(org_id).bind(comp_id).bind(&name).bind(&sku).bind(&ptype).bind(uom)
                .bind(buy.parse::<Decimal>().unwrap()).bind(sell.parse::<Decimal>().unwrap()).bind(track)
                .execute(&pool).await.unwrap();
            sqlx::query("INSERT INTO mise_product_variants (id, created_at, updated_at, organization_id, company_id, product_id, name, sku, is_default, is_archived, is_active) VALUES ($1,now(),now(),$2,$3,$4,$5,$6,true,false,true)")
                .bind(vid).bind(org_id).bind(comp_id).bind(pid).bind(&name).bind(&sku)
                .execute(&pool).await.unwrap();
            (pid, vid)
        }
    };

    let (raw_p, raw_chick_vid) = mk_prod(
        "ING-CHICK-RAW",
        "Raw Chicken",
        "ingredient",
        uom_kg,
        true,
        "7.20",
        "0.00",
    )
    .await;
    let (_, cook_chick_vid) = mk_prod(
        "SEMI-CHICK-SKW",
        "Cooked Chicken Skewer",
        "semi_finished",
        uom_kg,
        true,
        "10.00",
        "0.00",
    )
    .await;
    let (lav_p, lavash_vid) = mk_prod(
        "ING-LAVASH",
        "Lavash",
        "ingredient",
        uom_pcs,
        true,
        "0.25",
        "0.00",
    )
    .await;
    let (bag_p, bag_vid) = mk_prod(
        "ING-BAG",
        "Takeaway Bag",
        "ingredient",
        uom_pcs,
        true,
        "0.15",
        "0.00",
    )
    .await;
    let (doner_p, doner_vid) = mk_prod(
        "DONER-CHICK",
        "Toyuq dönər",
        "dish",
        uom_pcs,
        false,
        "1.60",
        "4.50",
    )
    .await;
    let (ayr_p, ayran_vid) =
        mk_prod("DRK-AYRAN", "Ayran", "goods", uom_pcs, true, "0.40", "1.00").await;

    // Opening FIFO balances
    let mut tx = pool.begin().await.unwrap();
    ensure_warehouse_locations_tx(&mut tx, wh_id).await.unwrap();
    let loc_id = get_default_location_tx(&mut tx, wh_id, "main")
        .await
        .unwrap();
    let loc = load_location_ctx_tx(&mut tx, loc_id).await.unwrap();
    receive_stock_tx(
        &mut tx,
        &loc,
        raw_p,
        raw_chick_vid,
        "25".parse().unwrap(),
        "7.20".parse().unwrap(),
        "opening",
        "B1",
        None,
        None,
        None,
        "test",
        "",
        "T",
        &format!("t-raw-{tag}"),
        "",
        None,
    )
    .await
    .unwrap();
    receive_stock_tx(
        &mut tx,
        &loc,
        lav_p,
        lavash_vid,
        "50".parse().unwrap(),
        "0.25".parse().unwrap(),
        "opening",
        "B2",
        None,
        None,
        None,
        "test",
        "",
        "T",
        &format!("t-lav-{tag}"),
        "",
        None,
    )
    .await
    .unwrap();
    receive_stock_tx(
        &mut tx,
        &loc,
        bag_p,
        bag_vid,
        "20".parse().unwrap(),
        "0.15".parse().unwrap(),
        "opening",
        "B3",
        None,
        None,
        None,
        "test",
        "",
        "T",
        &format!("t-bag-{tag}"),
        "",
        None,
    )
    .await
    .unwrap();
    receive_stock_tx(
        &mut tx,
        &loc,
        ayr_p,
        ayran_vid,
        "20".parse().unwrap(),
        "0.40".parse().unwrap(),
        "opening",
        "B4",
        None,
        None,
        None,
        "test",
        "",
        "T",
        &format!("t-ayr-{tag}"),
        "",
        None,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    // Modifier group with +50g meat & no-onion
    let mg_id = Uuid::new_v4();
    let mod_extra_meat_id = Uuid::new_v4();
    let mod_no_onion_id = Uuid::new_v4();
    sqlx::query("INSERT INTO mise_modifier_groups (id, organization_id, company_id, code, name_i18n, selection_mode, min_select, max_select) VALUES ($1,$2,$3,'EXT','{\"ru\":\"Добавки\"}'::jsonb,'multi',0,5)")
        .bind(mg_id).bind(org_id).bind(comp_id).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO mise_modifiers (id, group_id, code, name_i18n, price_delta, ingredient_variant_id, ingredient_qty_delta) VALUES ($1,$2,'EXTRA_MEAT','{\"ru\":\"+Мясо\"}'::jsonb,2.00,$3,0.0500)")
        .bind(mod_extra_meat_id).bind(mg_id).bind(cook_chick_vid).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO mise_modifiers (id, group_id, code, name_i18n, price_delta) VALUES ($1,$2,'NO_ONION','{\"ru\":\"Без лука\"}'::jsonb,0.00)")
        .bind(mod_no_onion_id).bind(mg_id).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO mise_product_modifier_groups (id, product_id, modifier_group_id) VALUES ($1,$2,$3)")
        .bind(Uuid::new_v4()).bind(doner_p).bind(mg_id).execute(&pool).await.unwrap();

    // Recipe: 0.100 kg cooked chicken + 1 lavash + 1 bag (takeaway only)
    let rec_id = Uuid::new_v4();
    sqlx::query("INSERT INTO mise_recipes (id, organization_id, company_id, product_id, version, is_active, output_qty, prep_station, prep_time_sec) VALUES ($1,$2,$3,$4,1,true,1,'doner',180)")
        .bind(rec_id).bind(org_id).bind(comp_id).bind(doner_p).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO mise_recipe_lines (id, recipe_id, ingredient_variant_id, qty, applies_on_order_type) VALUES ($1,$2,$3,0.1000,NULL),($4,$2,$5,1.0000,NULL),($6,$2,$7,1.0000,'takeaway')")
        .bind(Uuid::new_v4()).bind(rec_id).bind(cook_chick_vid)
        .bind(Uuid::new_v4()).bind(lavash_vid)
        .bind(Uuid::new_v4()).bind(bag_vid)
        .execute(&pool).await.unwrap();

    // Open POS shift
    let owner_h = make_headers(&state, owner_id);
    let _ = shifts_open(
        State(state.clone()),
        owner_h.clone(),
        Json(json!({ "register_id": reg_id, "opening_float": "50.00", "idempotency_key": format!("open-{tag}") })),
    )
    .await
    .unwrap();

    DonerFixture {
        waiter_h: make_headers(&state, waiter_id),
        kitchen_h: make_headers(&state, kitchen_id),
        cashier_h: make_headers(&state, cashier_id),
        owner_h,
        state,
        branch_id,
        wh_id,
        reg_id,
        table_id,
        raw_chick_vid,
        cook_chick_vid,
        lavash_vid,
        bag_vid,
        doner_vid,
        ayran_vid,
        mod_extra_meat_id,
        mod_no_onion_id,
    }
}

#[tokio::test]
async fn skewer_bom_split_check_void_and_ai_stubs_end_to_end() {
    let Some(pool) = test_pool().await else {
        return;
    };
    let fx = build_fixture(pool.clone()).await;

    // 1. Mount 25 kg chicken skewer @ 7.20 AZN (raw cost 180.00), 72% yield => 18 kg @ 10.00 AZN/kg
    let (_, Json(skw)) = skewer_mount(
        State(fx.state.clone()),
        fx.kitchen_h.clone(),
        Json(json!({
            "branch_id": fx.branch_id,
            "raw_variant_id": fx.raw_chick_vid,
            "cooked_variant_id": fx.cook_chick_vid,
            "raw_weight_kg": "25.0000",
            "expected_yield_pct": "72.00"
        })),
    )
    .await
    .unwrap();
    let skw_id = skw["id"].as_str().unwrap().to_string();
    assert_eq!(skw["expected_cooked_kg"], "18.0000");
    assert_eq!(skw["remaining_kg"], "18.0000");
    assert!(
        skw.get("effective_unit_cost").is_none(),
        "kitchen_staff must not see cost"
    );

    // 2. Waiter creates Table 3 order with 2 guests: G1 Toyuq döner (+extra meat 50g = 6.50 AZN), G2 Ayran (1.00 AZN)
    let (_, Json(ord)) = orders_create(
        State(fx.state.clone()),
        fx.waiter_h.clone(),
        Json(json!({
            "branch_id": fx.branch_id,
            "register_id": fx.reg_id,
            "table_id": fx.table_id,
            "order_type": "dine_in",
            "lines": [
                { "variant_id": fx.doner_vid, "qty": "1", "guest_no": 1, "modifier_ids": [fx.mod_extra_meat_id, fx.mod_no_onion_id] },
                { "variant_id": fx.ayran_vid, "qty": "1", "guest_no": 2 }
            ]
        })),
    )
    .await
    .unwrap();
    let ord_id = ord["id"].as_str().unwrap().to_string();
    let lines_arr = ord["lines"].as_array().unwrap();
    let doner_line = lines_arr
        .iter()
        .find(|l| l["sku"] == "DONER-CHICK")
        .expect("DONER-CHICK line");
    let ayran_line = lines_arr
        .iter()
        .find(|l| l["sku"] == "DRK-AYRAN")
        .expect("DRK-AYRAN line");
    let doner_line_id = doner_line["id"].as_str().unwrap().to_string();
    let ayran_line_id = ayran_line["id"].as_str().unwrap().to_string();
    assert_eq!(ord["total_amount"], "7.50");
    assert!(
        doner_line.get("bom_total_cost").is_none(),
        "waiter must not see cost"
    );

    // Send to kitchen -> verify KDS returns zero prices/costs
    let Json(_) = orders_send_to_kitchen(
        State(fx.state.clone()),
        fx.waiter_h.clone(),
        Path(ord_id.clone()),
    )
    .await
    .unwrap();
    let Json(kds) = kds_tickets(
        State(fx.state.clone()),
        fx.kitchen_h.clone(),
        Query(BranchQuery {
            branch_id: Some(fx.branch_id.to_string()),
            status: None,
            station: None,
        }),
    )
    .await
    .unwrap();
    let kds_str = kds.to_string();
    assert!(!kds_str.contains("price") && !kds_str.contains("cost") && !kds_str.contains("6.50"));

    // Kitchen marks preparing -> BOM deducts 0.150 kg cooked chicken (0.100 base + 0.050 extra) + 1 lavash (NO bag since dine_in)
    let _ = kds_line_status(
        State(fx.state.clone()),
        fx.kitchen_h.clone(),
        Path(doner_line_id.clone()),
        Json(json!({ "status": "preparing" })),
    )
    .await
    .unwrap();
    let rem_after_prep: Decimal = sqlx::query_scalar(
        "SELECT on_hand_qty FROM mise_stock_balances WHERE variant_id=$1 AND warehouse_id=$2",
    )
    .bind(fx.cook_chick_vid)
    .bind(fx.wh_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(rem_after_prep, "17.8500".parse::<Decimal>().unwrap());
    let bags_after_dine_in: Decimal = sqlx::query_scalar(
        "SELECT on_hand_qty FROM mise_stock_balances WHERE variant_id=$1 AND warehouse_id=$2",
    )
    .bind(fx.bag_vid)
    .bind(fx.wh_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(bags_after_dine_in, "20.0000".parse::<Decimal>().unwrap());

    // Split checkout Guest 1 (cash) & Guest 2 (card) -> BOM must NOT double deduct!
    let Json(chk1) = orders_checkout(
        State(fx.state.clone()),
        fx.waiter_h.clone(),
        Path(ord_id.clone()),
        Json(json!({ "mode": "by_guest", "guest_no": 1, "payments": [{ "method": "cash", "amount": "6.50" }], "idempotency_key": "split-g1" })),
    ).await.unwrap();
    assert_eq!(chk1["order_status"], "partially_paid");
    let sale1_cost: Decimal =
        sqlx::query_scalar("SELECT total_cost FROM mise_pos_sales WHERE id=$1")
            .bind(Uuid::parse_str(chk1["sale_id"].as_str().unwrap()).unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    // 0.150 kg * 10.00 + 1 * 0.25 = 1.7500 AZN
    assert_eq!(sale1_cost, "1.7500".parse::<Decimal>().unwrap());

    let Json(chk2) = orders_checkout(
        State(fx.state.clone()),
        fx.waiter_h.clone(),
        Path(ord_id.clone()),
        Json(json!({ "mode": "by_guest", "guest_no": 2, "payments": [{ "method": "card", "amount": "1.00" }], "idempotency_key": "split-g2" })),
    ).await.unwrap();
    assert_eq!(chk2["order_status"], "closed");
    let _ = ayran_line_id;
    let rem_after_checkout: Decimal = sqlx::query_scalar(
        "SELECT on_hand_qty FROM mise_stock_balances WHERE variant_id=$1 AND warehouse_id=$2",
    )
    .bind(fx.cook_chick_vid)
    .bind(fx.wh_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        rem_after_checkout,
        "17.8500".parse::<Decimal>().unwrap(),
        "BOM must deduct exactly once!"
    );

    // 3. Fast-counter takeaway pay-first order deducts bag + transitions draft -> queued for KDS
    let (_, Json(tk)) = orders_create(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Json(json!({ "branch_id": fx.branch_id, "register_id": fx.reg_id, "order_type": "takeaway", "lines": [{ "variant_id": fx.doner_vid, "qty": "1" }] })),
    ).await.unwrap();
    let tk_id = tk["id"].as_str().unwrap().to_string();
    let _ = orders_checkout(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Path(tk_id.clone()),
        Json(json!({ "mode": "full", "payments": [{ "method": "cash", "amount": "4.50" }], "idempotency_key": "tk-pay" })),
    ).await.unwrap();
    let bags_after_tk: Decimal = sqlx::query_scalar(
        "SELECT on_hand_qty FROM mise_stock_balances WHERE variant_id=$1 AND warehouse_id=$2",
    )
    .bind(fx.bag_vid)
    .bind(fx.wh_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(bags_after_tk, "19.0000".parse::<Decimal>().unwrap());
    let tk_line_status: String =
        sqlx::query_scalar("SELECT kds_status FROM mise_restaurant_order_lines WHERE order_id=$1")
            .bind(Uuid::parse_str(&tk_id).unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(tk_line_status, "queued");

    // 4. Void after prep requires manager PIN override
    let (_, Json(vord)) = orders_create(
        State(fx.state.clone()),
        fx.waiter_h.clone(),
        Json(json!({ "branch_id": fx.branch_id, "register_id": fx.reg_id, "order_type": "dine_in", "send_to_kitchen": true, "lines": [{ "variant_id": fx.doner_vid, "qty": "1" }] })),
    ).await.unwrap();
    let vord_id = vord["id"].as_str().unwrap().to_string();
    let vline_id = vord["lines"][0]["id"].as_str().unwrap().to_string();
    let _ = kds_line_status(
        State(fx.state.clone()),
        fx.kitchen_h.clone(),
        Path(vline_id.clone()),
        Json(json!({ "status": "preparing" })),
    )
    .await
    .unwrap();

    let denied = orders_void_line(
        State(fx.state.clone()),
        fx.waiter_h.clone(),
        Path((vord_id.clone(), vline_id.clone())),
        Json(json!({ "reason": "Guest left" })),
    )
    .await;
    assert!(matches!(denied, Err(AppError::Forbidden(_))));

    let Json(ov) = manager_override(
        State(fx.state.clone()),
        fx.waiter_h.clone(),
        Json(json!({ "branch_id": fx.branch_id, "pin": "9999", "action": "void_after_prep" })),
    )
    .await
    .unwrap();
    let _ = orders_void_line(
        State(fx.state.clone()),
        fx.waiter_h.clone(),
        Path((vord_id, vline_id)),
        Json(json!({ "reason": "Guest left", "manager_override_token": ov["override_token"] })),
    )
    .await
    .unwrap();

    // 5. Close skewer with -0.900 kg shortage
    let Json(closed_skw) = skewer_close(
        State(fx.state.clone()),
        fx.owner_h.clone(),
        Path(skw_id),
        Json(json!({ "actual_leftover_kg": "16.5500", "scrap_kg": "0.2000" })),
    )
    .await
    .unwrap();
    // theoretical was 18 - 0.15 - 0.10 - 0.10 = 17.65; physical = 16.55 + 0.20 = 16.75 -> variance -0.9000 kg (-9.00 AZN)
    assert_eq!(closed_skw["variance_kg"], "-0.9000");
    assert_eq!(closed_skw["variance_value"], "-9.00");

    // 6. Tier-1 Alerts, Upsell, Menu Matrix, Forecast & Tier-2 AI Stubs
    let Json(al) = alerts(
        State(fx.state.clone()),
        fx.owner_h.clone(),
        Query(IntelQuery {
            branch_id: Some(fx.branch_id.to_string()),
            period: None,
            days: None,
        }),
    )
    .await
    .unwrap();
    let kinds: Vec<&str> = al["alerts"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| a["kind"].as_str())
        .collect();
    assert!(kinds.contains(&"void_after_prep"));
    assert!(kinds.contains(&"skewer_variance"));

    let Json(up) = upsell(
        State(fx.state.clone()),
        fx.waiter_h.clone(),
        Query(UpsellQuery {
            branch_id: Some(fx.branch_id.to_string()),
            variant_ids: Some(fx.doner_vid.to_string()),
        }),
    )
    .await
    .unwrap();
    assert!(!up["items"].as_array().unwrap().is_empty());

    let Json(mm) = menu_matrix(
        State(fx.state.clone()),
        fx.owner_h.clone(),
        Query(IntelQuery {
            branch_id: Some(fx.branch_id.to_string()),
            period: None,
            days: None,
        }),
    )
    .await
    .unwrap();
    assert!(!mm["items"].as_array().unwrap().is_empty());

    let Json(_) = procurement_forecast(
        State(fx.state.clone()),
        fx.owner_h.clone(),
        Query(IntelQuery {
            branch_id: Some(fx.branch_id.to_string()),
            period: None,
            days: Some(3),
        }),
    )
    .await
    .unwrap();

    let Json(vo) = voice_order(
        State(fx.state.clone()),
        fx.waiter_h.clone(),
        Json(json!({ "branch_id": fx.branch_id, "text_hint": "3-cü masa, iki toyuq dönər və ayran" })),
    ).await.unwrap();
    assert_eq!(vo["is_stub"], true);
    assert!(!vo["lines"].as_array().unwrap().is_empty());

    let Json(inv) = scan_invoice(
        State(fx.state.clone()),
        fx.owner_h.clone(),
        Json(json!({ "branch_id": fx.branch_id })),
    )
    .await
    .unwrap();
    assert_eq!(inv["is_stub"], true);
    assert!(!inv["price_alerts"].as_array().unwrap().is_empty());

    let cop_denied = owner_copilot(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Json(json!({ "branch_id": fx.branch_id, "question": "margin?" })),
    )
    .await;
    assert!(matches!(cop_denied, Err(AppError::Forbidden(_))));

    let Json(cop) = owner_copilot(
        State(fx.state.clone()),
        fx.owner_h.clone(),
        Json(json!({ "branch_id": fx.branch_id, "question": "Какие отмены и алерты?" })),
    )
    .await
    .unwrap();
    assert_eq!(cop["is_stub"], true);

    // 7. Device pairing + PIN switch + 5-fail lockout (429)
    let (_, Json(pair)) = devices_pair(
        State(fx.state.clone()),
        fx.owner_h.clone(),
        Json(json!({ "branch_id": fx.branch_id, "device_name": "Phone 1", "device_kind": "waiter_phone" })),
    ).await.unwrap();
    let dtok = pair["device_token"].as_str().unwrap().to_string();
    let Json(sw) = pin_switch(
        State(fx.state.clone()),
        Json(json!({ "device_token": dtok, "pin": "1111" })),
    )
    .await
    .unwrap();
    assert!(sw["access"].as_str().is_some());

    for _ in 0..5 {
        let bad = pin_switch(
            State(fx.state.clone()),
            Json(json!({ "device_token": dtok, "pin": "0000" })),
        )
        .await;
        assert!(matches!(bad, Err(AppError::Unauthorized(_))));
    }
    let locked = pin_switch(
        State(fx.state.clone()),
        Json(json!({ "device_token": dtok, "pin": "1111" })),
    )
    .await;
    assert!(matches!(locked, Err(AppError::TooManyRequests(_))));

    // 8. Verify waiter can mark ready -> served (but NOT preparing), and voiding sole line releases table
    let (_, Json(sord)) = orders_create(
        State(fx.state.clone()),
        fx.waiter_h.clone(),
        Json(json!({ "branch_id": fx.branch_id, "register_id": fx.reg_id, "table_id": fx.table_id, "order_type": "dine_in", "send_to_kitchen": true, "lines": [{ "variant_id": fx.ayran_vid, "qty": "1" }] })),
    )
    .await
    .unwrap();
    let sord_id = sord["id"].as_str().unwrap().to_string();
    let sline_id = sord["lines"][0]["id"].as_str().unwrap().to_string();

    // Waiter must still be forbidden from starting kitchen prep
    let prep_denied = kds_line_status(
        State(fx.state.clone()),
        fx.waiter_h.clone(),
        Path(sline_id.clone()),
        Json(json!({ "status": "preparing" })),
    )
    .await;
    assert!(matches!(prep_denied, Err(AppError::Forbidden(_))));

    // Re-calling orders_create on same open table with new line appends instead of dropping
    let (re_st, Json(sord2)) = orders_create(
        State(fx.state.clone()),
        fx.waiter_h.clone(),
        Json(json!({ "branch_id": fx.branch_id, "register_id": fx.reg_id, "table_id": fx.table_id, "order_type": "dine_in", "lines": [{ "variant_id": fx.ayran_vid, "qty": "1" }] })),
    )
    .await
    .unwrap();
    assert_eq!(re_st, axum::http::StatusCode::OK);
    assert_eq!(sord2["lines"].as_array().unwrap().len(), 2);
    let sline2_id = sord2["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["id"].as_str().unwrap() != sline_id)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Kitchen marks ready -> waiter marks served OK
    let _ = kds_line_status(
        State(fx.state.clone()),
        fx.kitchen_h.clone(),
        Path(sline_id.clone()),
        Json(json!({ "status": "ready" })),
    )
    .await
    .unwrap();
    let Json(srv_res) = kds_line_status(
        State(fx.state.clone()),
        fx.waiter_h.clone(),
        Path(sline_id.clone()),
        Json(json!({ "status": "served" })),
    )
    .await
    .unwrap();
    assert_eq!(srv_res["kds_status"], "served");

    // Void both lines (first needs manager override since served; second is draft) -> order cancelled & table freed
    let Json(ov2) = manager_override(
        State(fx.state.clone()),
        fx.waiter_h.clone(),
        Json(json!({ "branch_id": fx.branch_id, "pin": "9999", "action": "void_after_prep" })),
    )
    .await
    .unwrap();
    let _ = orders_void_line(
        State(fx.state.clone()),
        fx.waiter_h.clone(),
        Path((sord_id.clone(), sline_id)),
        Json(
            json!({ "reason": "Test release 1", "manager_override_token": ov2["override_token"] }),
        ),
    )
    .await
    .unwrap();
    let Json(after_void) = orders_void_line(
        State(fx.state.clone()),
        fx.waiter_h.clone(),
        Path((sord_id, sline2_id)),
        Json(json!({ "reason": "Test release 2" })),
    )
    .await
    .unwrap();
    assert_eq!(after_void["status"], "cancelled");

    // 9. Verify tables_list shows table freed again
    let Json(tbls) = tables_list(
        State(fx.state.clone()),
        fx.waiter_h.clone(),
        Query(BranchQuery {
            branch_id: Some(fx.branch_id.to_string()),
            status: None,
            station: None,
        }),
    )
    .await
    .unwrap();
    assert_eq!(tbls["zones"].as_array().unwrap().len(), 1);
    assert_eq!(
        tbls["zones"][0]["tables"][0]["visual_status"], "free",
        "Voiding last line must free the table!"
    );
    let _ = fx.lavash_vid;
}

#[tokio::test]
async fn graceful_bom_shortfall_never_drives_negative_stock() {
    let Some(pool) = test_pool().await else {
        return;
    };
    let fx = build_fixture(pool.clone()).await;

    // Cooked chicken starts at 0 kg (no skewer mounted). Ordering a dish must succeed and record shortfall.
    let (_, Json(ord)) = orders_create(
        State(fx.state.clone()),
        fx.waiter_h.clone(),
        Json(json!({
            "branch_id": fx.branch_id,
            "register_id": fx.reg_id,
            "order_type": "dine_in",
            "send_to_kitchen": true,
            "lines": [{ "variant_id": fx.doner_vid, "qty": "1" }]
        })),
    )
    .await
    .unwrap();
    let line_id = ord["lines"][0]["id"].as_str().unwrap().to_string();
    let Json(kres) = kds_line_status(
        State(fx.state.clone()),
        fx.kitchen_h.clone(),
        Path(line_id),
        Json(json!({ "status": "preparing" })),
    )
    .await
    .unwrap();
    assert_eq!(kres["bom_shortfall"], true);

    let sf_cnt: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_bom_shortfalls WHERE branch_id=$1 AND ingredient_variant_id=$2",
    )
    .bind(fx.branch_id)
    .bind(fx.cook_chick_vid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(sf_cnt, 1);

    let neg_bal: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_stock_balances WHERE branch_id=$1 AND on_hand_qty < 0",
    )
    .bind(fx.branch_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(neg_bal, 0);
}
