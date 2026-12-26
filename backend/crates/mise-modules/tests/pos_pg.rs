use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::Json;
use chrono::{Duration, Utc};
use mise_core::auth::mint_token_pair;
use mise_core::db::create_pool;
use mise_core::{AppConfig, AppError};
use mise_modules::inventory::{
    ensure_warehouse_locations_tx, get_default_location_tx, load_location_ctx_tx, receive_stock_tx,
};
use mise_modules::pos::{
    analytics, refunds_approve, sales_add_payment, sales_by_key, sales_cancel, sales_complete,
    sales_create, sales_get, sales_refund_create, shifts_close, shifts_open, AnalyticsQuery,
};
use mise_modules::state::AppState;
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

fn make_headers(state: &AppState, uid: Uuid, _email: &str) -> HeaderMap {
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

struct PosFixture {
    state: AppState,
    org_id: Uuid,
    comp_id: Uuid,
    branch_id: Uuid,
    wh_id: Uuid,
    reg_id: Uuid,
    owner_id: Uuid,
    owner_h: HeaderMap,
    cashier_id: Uuid,
    cashier_h: HeaderMap,
    other_h: HeaderMap,
    tsh_m_vid: Uuid,
    tsh_l_vid: Uuid,
    coffee_vid: Uuid,
    mnt_vid: Uuid,
    tire_vid: Uuid,
}

async fn ensure_perm(pool: &PgPool, role_id: Uuid, code: &str) {
    sqlx::query(
        "INSERT INTO mise_permissions (id, created_at, updated_at, code, name, category, description)
         VALUES ($1,now(),now(),$2,$2,'pos','') ON CONFLICT (code) DO NOTHING",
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

async fn setup_pos_fixture(pool: PgPool) -> PosFixture {
    let config = AppConfig {
        database_url: String::new(),
        secret_key: "test-secret-pos-pg".into(),
        host: "127.0.0.1".into(),
        port: 8000,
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
    let state = AppState::new(pool, config);
    let now = Utc::now();
    let tag = &Uuid::new_v4().simple().to_string()[..8];

    let owner_id = Uuid::new_v4();
    let cashier_id = Uuid::new_v4();
    let other_id = Uuid::new_v4();
    for (uid, mail, name) in [
        (owner_id, format!("pos-own-{tag}@mise.test"), "Owner"),
        (cashier_id, format!("pos-csh-{tag}@mise.test"), "Cashier"),
        (other_id, format!("pos-oth-{tag}@other.test"), "Other"),
    ] {
        sqlx::query(
            "INSERT INTO mise_users (id, password, last_login, is_superuser, is_staff, is_active, created_at, updated_at, email, full_name, preferred_language)
             VALUES ($1,'pbkdf2_sha256$1$s$h',NULL,false,false,true,$2,$2,$3,$4,'ru')",
        )
        .bind(uid)
        .bind(now)
        .bind(mail)
        .bind(name)
        .execute(&state.pool)
        .await
        .unwrap();
    }

    let org_id = Uuid::new_v4();
    let other_org_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mise_organizations (id, created_at, updated_at, name, slug, default_currency, default_language, is_active, owner_id)
         VALUES ($1,$2,$2,'POS Org',$3,'AZN','ru',true,$4)",
    )
    .bind(org_id).bind(now).bind(format!("pos-org-{tag}")).bind(owner_id)
    .execute(&state.pool).await.unwrap();
    sqlx::query(
        "INSERT INTO mise_organizations (id, created_at, updated_at, name, slug, default_currency, default_language, is_active, owner_id)
         VALUES ($1,$2,$2,'Other Org',$3,'AZN','ru',true,$4)",
    )
    .bind(other_org_id).bind(now).bind(format!("oth-org-{tag}")).bind(other_id)
    .execute(&state.pool).await.unwrap();

    let own_role = Uuid::new_v4();
    let csh_role = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mise_roles (id, created_at, updated_at, code, name, description, is_system)
         VALUES ($1,$2,$2,$3,'POS Owner','',false)",
    )
    .bind(own_role)
    .bind(now)
    .bind(format!("t-pos-own-{tag}"))
    .execute(&state.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO mise_roles (id, created_at, updated_at, code, name, description, is_system)
         VALUES ($1,$2,$2,$3,'POS Cashier','',false)",
    )
    .bind(csh_role)
    .bind(now)
    .bind(format!("t-pos-csh-{tag}"))
    .execute(&state.pool)
    .await
    .unwrap();

    for p in [
        "branch.view",
        "branch.manage",
        "catalog.view",
        "inventory.view",
        "inventory.manage",
        "pos.sell",
        "pos.refund",
        "pos.refund.approve",
        "finance.view_cost",
        "finance.view_margin",
        "finance.view_profit",
        "finance.view_reports",
    ] {
        ensure_perm(&state.pool, own_role, p).await;
    }
    for p in [
        "branch.view",
        "catalog.view",
        "inventory.view",
        "pos.sell",
        "pos.refund",
    ] {
        ensure_perm(&state.pool, csh_role, p).await;
    }

    let comp_id = Uuid::new_v4();
    let branch_id = Uuid::new_v4();
    let wh_id = Uuid::new_v4();
    let reg_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mise_companies (id, created_at, updated_at, organization_id, code, name, legal_name, tax_id, currency, timezone, is_active)
         VALUES ($1,$2,$2,$3,$4,'POS Co','POS LLC','','AZN','Asia/Baku',true)",
    )
    .bind(comp_id).bind(now).bind(org_id).bind(format!("PC-{tag}"))
    .execute(&state.pool).await.unwrap();
    sqlx::query(
        "INSERT INTO mise_branches (id, created_at, updated_at, organization_id, company_id, code, name, address, phone, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,'POS Branch','Baku','',true)",
    )
    .bind(branch_id).bind(now).bind(org_id).bind(comp_id).bind(format!("PB-{tag}"))
    .execute(&state.pool).await.unwrap();
    sqlx::query(
        "INSERT INTO mise_warehouses (id, created_at, updated_at, organization_id, company_id, branch_id, code, name, is_default, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,$6,'POS WH',true,true)",
    )
    .bind(wh_id).bind(now).bind(org_id).bind(comp_id).bind(branch_id).bind(format!("PW-{tag}"))
    .execute(&state.pool).await.unwrap();
    sqlx::query(
        "INSERT INTO mise_pos_registers (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, code, name, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,$6,'REG-1','Cashier 1',true)",
    )
    .bind(reg_id).bind(now).bind(org_id).bind(comp_id).bind(branch_id).bind(wh_id)
    .execute(&state.pool).await.unwrap();

    // Memberships
    for (uid, oid, rid, all_b) in [
        (owner_id, org_id, own_role, true),
        (cashier_id, org_id, csh_role, false),
        (other_id, other_org_id, own_role, true),
    ] {
        let mid = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO mise_memberships (id, created_at, updated_at, user_id, organization_id, role_id, all_companies, all_branches, is_active)
             VALUES ($1,$2,$2,$3,$4,$5,$6,$6,true)",
        )
        .bind(mid).bind(now).bind(uid).bind(oid).bind(rid).bind(all_b)
        .execute(&state.pool).await.unwrap();
        if !all_b {
            sqlx::query(
                "INSERT INTO mise_memberships_companies (membership_id, company_id) VALUES ($1,$2)",
            )
            .bind(mid)
            .bind(comp_id)
            .execute(&state.pool)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO mise_memberships_branches (membership_id, branch_id) VALUES ($1,$2)",
            )
            .bind(mid)
            .bind(branch_id)
            .execute(&state.pool)
            .await
            .unwrap();
        }
    }

    let uom_pcs = Uuid::new_v4();
    let uom_svc = Uuid::new_v4();
    for (id, code, sym) in [(uom_pcs, "pcs", "шт"), (uom_svc, "svc", "усл")] {
        sqlx::query(
            "INSERT INTO mise_uoms (id, created_at, updated_at, organization_id, company_id, code, name_i18n, symbol, \"precision\", is_active)
             VALUES ($1,$2,$2,$3,$4,$5,'{\"ru\":\"u\"}'::jsonb,$6,0,true)",
        )
        .bind(id).bind(now).bind(org_id).bind(comp_id).bind(code).bind(sym)
        .execute(&state.pool).await.unwrap();
    }

    let mut tx = state.pool.begin().await.unwrap();
    ensure_warehouse_locations_tx(&mut tx, wh_id).await.unwrap();
    let main_loc_id = get_default_location_tx(&mut tx, wh_id, "main")
        .await
        .unwrap();
    let loc = load_location_ctx_tx(&mut tx, main_loc_id).await.unwrap();

    #[allow(clippy::too_many_arguments)]
    async fn mk_item(
        tx_r: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        org_id: Uuid,
        comp_id: Uuid,
        loc: &mise_modules::inventory::LocationCtx,
        now: chrono::DateTime<Utc>,
        sku: &str,
        name: &str,
        ptype: &str,
        uom: Uuid,
        buy: &str,
        sell: &str,
        qty: Option<&str>,
    ) -> (Uuid, Uuid) {
        let pid = Uuid::new_v4();
        let vid = Uuid::new_v4();
        let track = ptype != "service";
        sqlx::query(
            "INSERT INTO mise_products (id, created_at, updated_at, organization_id, company_id, name, name_i18n, sku, product_type, base_uom_id, purchase_price, retail_price, min_price, track_inventory, track_batches, track_expiry, min_stock_qty, description, extension_metadata, is_archived, is_active)
             VALUES ($1,$2,$2,$3,$4,$5,'{}'::jsonb,$6,$7,$8,$9,$10,$10,$11,$11,false,0,'','{}'::jsonb,false,true)",
        )
        .bind(pid).bind(now).bind(org_id).bind(comp_id).bind(name).bind(sku).bind(ptype).bind(uom)
        .bind(buy.parse::<Decimal>().unwrap()).bind(sell.parse::<Decimal>().unwrap()).bind(track)
        .execute(&mut **tx_r).await.unwrap();
        sqlx::query(
            "INSERT INTO mise_product_variants (id, created_at, updated_at, organization_id, company_id, product_id, name, sku, is_default, is_archived, is_active)
             VALUES ($1,$2,$2,$3,$4,$5,$6,$7,true,false,true)",
        )
        .bind(vid).bind(now).bind(org_id).bind(comp_id).bind(pid).bind(name).bind(sku)
        .execute(&mut **tx_r).await.unwrap();
        if let Some(q) = qty {
            receive_stock_tx(
                tx_r,
                loc,
                pid,
                vid,
                q.parse().unwrap(),
                buy.parse().unwrap(),
                "opening",
                &format!("LOT-{sku}"),
                None,
                None,
                None,
                "test",
                "",
                "TST",
                "",
                "",
                None,
            )
            .await
            .unwrap();
        }
        (pid, vid)
    }

    let (_, tsh_m_vid) = mk_item(
        &mut tx,
        org_id,
        comp_id,
        &loc,
        now,
        &format!("TSH-M-{tag}"),
        "T-Shirt M",
        "goods",
        uom_pcs,
        "14.00",
        "25.00",
        Some("10"),
    )
    .await;
    let (_, tsh_l_vid) = mk_item(
        &mut tx,
        org_id,
        comp_id,
        &loc,
        now,
        &format!("TSH-L-{tag}"),
        "T-Shirt L",
        "goods",
        uom_pcs,
        "14.00",
        "25.00",
        Some("8"),
    )
    .await;
    let (_, coffee_vid) = mk_item(
        &mut tx,
        org_id,
        comp_id,
        &loc,
        now,
        &format!("COF-{tag}"),
        "Coffee",
        "goods",
        uom_pcs,
        "1.50",
        "4.00",
        Some("10"),
    )
    .await;
    let (_, mnt_vid) = mk_item(
        &mut tx,
        org_id,
        comp_id,
        &loc,
        now,
        &format!("MNT-{tag}"),
        "Mounting",
        "service",
        uom_svc,
        "0.00",
        "40.00",
        None,
    )
    .await;
    let (_, tire_vid) = mk_item(
        &mut tx,
        org_id,
        comp_id,
        &loc,
        now,
        &format!("TIR-{tag}"),
        "Tire",
        "goods",
        uom_pcs,
        "90.00",
        "135.00",
        Some("1"),
    )
    .await;
    tx.commit().await.unwrap();

    let owner_h = make_headers(&state, owner_id, &format!("pos-own-{tag}@mise.test"));
    let cashier_h = make_headers(&state, cashier_id, &format!("pos-csh-{tag}@mise.test"));
    let other_h = make_headers(&state, other_id, &format!("pos-oth-{tag}@other.test"));

    PosFixture {
        state,
        org_id,
        comp_id,
        branch_id,
        wh_id,
        reg_id,
        owner_id,
        owner_h,
        cashier_id,
        cashier_h,
        other_h,
        tsh_m_vid,
        tsh_l_vid,
        coffee_vid,
        mnt_vid,
        tire_vid,
    }
}

#[tokio::test]
async fn control_shift_plus_48_azn_and_mixed_cart() {
    let Some(pool) = test_pool().await else {
        return;
    };
    let fx = setup_pos_fixture(pool).await;

    // 1. Open shift with 50 AZN float
    let (_, Json(sh)) = shifts_open(
        State(fx.state.clone()), fx.cashier_h.clone(),
        Json(json!({ "register_id": fx.reg_id, "opening_float": "50.00", "idempotency_key": format!("open-{}", fx.reg_id) })),
    ).await.unwrap();
    let shift_id = sh["id"].as_str().unwrap().to_string();
    assert_eq!(sh["expected_cash"], "50.00");

    // Second open shift on same register must fail 409
    let err = shifts_open(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Json(json!({ "register_id": fx.reg_id, "opening_float": "10.00" })),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, AppError::ConflictJson(_)));

    // 2. Sell T-shirt M (cash 25)
    let (_, Json(s1)) = sales_create(
        State(fx.state.clone()), fx.cashier_h.clone(),
        Json(json!({ "shift_id": shift_id, "lines": [{ "variant_id": fx.tsh_m_vid, "qty": "1" }], "idempotency_key": format!("s1-{}", fx.reg_id) })),
    ).await.unwrap();
    let s1_id = s1["id"].as_str().unwrap().to_string();
    assert!(
        s1.get("total_cost").is_none(),
        "cashier must not see total_cost"
    );
    assert!(
        s1["lines"][0].get("unit_cost").is_none(),
        "cashier must not see unit_cost"
    );

    let (_, Json(s1p)) = sales_add_payment(
        State(fx.state.clone()), fx.cashier_h.clone(), Path(s1_id.clone()),
        Json(json!({ "method": "cash", "amount": "25.00", "tendered_amount": "50.00", "auto_complete": true, "idempotency_key": format!("p1-{}", fx.reg_id) })),
    ).await.unwrap();
    assert_eq!(s1p["status"], "completed");
    assert_eq!(s1p["cash_change"], "25.00");
    let s1_line_id = s1p["lines"][0]["id"].as_str().unwrap().to_string();

    // 3. Sell 2 coffees (card 8)
    let (_, Json(s2)) = sales_create(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Json(
            json!({ "shift_id": shift_id, "lines": [{ "variant_id": fx.coffee_vid, "qty": "2" }] }),
        ),
    )
    .await
    .unwrap();
    let s2_id = s2["id"].as_str().unwrap().to_string();
    let (_, Json(s2p)) = sales_add_payment(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Path(s2_id),
        Json(json!({ "method": "card", "amount": "8.00", "auto_complete": true })),
    )
    .await
    .unwrap();
    assert_eq!(s2p["status"], "completed");

    // 4. Sell mounting service (cash 10 + card 30) — zero stock movement!
    let (_, Json(s3)) = sales_create(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Json(json!({ "shift_id": shift_id, "lines": [{ "variant_id": fx.mnt_vid, "qty": "1" }] })),
    )
    .await
    .unwrap();
    let s3_id = s3["id"].as_str().unwrap().to_string();
    let (_, Json(s3a)) = sales_add_payment(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Path(s3_id.clone()),
        Json(json!({ "method": "cash", "amount": "10.00", "auto_complete": false })),
    )
    .await
    .unwrap();
    assert_eq!(s3a["status"], "partially_paid");
    let (_, Json(s3b)) = sales_add_payment(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Path(s3_id),
        Json(json!({ "method": "card", "amount": "30.00", "auto_complete": true })),
    )
    .await
    .unwrap();
    assert_eq!(s3b["status"], "completed");
    let mnt_movs: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM mise_stock_movements WHERE variant_id=$1")
            .bind(fx.mnt_vid)
            .fetch_one(&fx.state.pool)
            .await
            .unwrap();
    assert_eq!(mnt_movs, 0);

    // 5. Refund T-shirt M (cash -25) as owner (auto-approved)
    let (_, Json(rf)) = sales_refund_create(
        State(fx.state.clone()), fx.owner_h.clone(), Path(s1_id),
        Json(json!({ "shift_id": shift_id, "refund_method": "cash", "reason": "Wrong size", "lines": [{ "sale_line_id": s1_line_id, "qty": "1" }] })),
    ).await.unwrap();
    assert_eq!(rf["status"], "completed");
    assert_eq!(rf["total_amount"], "25.00");
    assert_eq!(rf["total_cost_restored"], "14.00");

    // 6. Close shift with counted cash 60 -> discrepancy 0
    let Json(closed) = shifts_close(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Path(shift_id.clone()),
        Json(json!({ "counted_cash": "60.00" })),
    )
    .await
    .unwrap();
    assert_eq!(closed["status"], "closed");
    assert_eq!(closed["expected_cash"], "60.00");
    assert_eq!(closed["card_net"], "38.00");
    assert_eq!(closed["cash_discrepancy"], "0.00");
    assert_eq!(closed["net_sales"], "48.00");

    // Stock checks: M=10, L=8, Coffee=8
    let qty_of = |vid: Uuid| {
        let pool = fx.state.pool.clone();
        async move {
            sqlx::query_scalar::<_, Decimal>(
                "SELECT on_hand_qty FROM mise_stock_balances WHERE variant_id=$1",
            )
            .bind(vid)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    assert_eq!(qty_of(fx.tsh_m_vid).await, "10".parse::<Decimal>().unwrap());
    assert_eq!(qty_of(fx.tsh_l_vid).await, "8".parse::<Decimal>().unwrap());
    assert_eq!(qty_of(fx.coffee_vid).await, "8".parse::<Decimal>().unwrap());

    // Owner analytics matches +48 AZN control shift
    let Json(an) = analytics(
        State(fx.state.clone()),
        fx.owner_h.clone(),
        Query(AnalyticsQuery {
            branch_id: Some(fx.branch_id.to_string()),
            period: Some("today".into()),
        }),
    )
    .await
    .unwrap();
    assert_eq!(an["sales_count"], 3);
    assert_eq!(an["gross_sales"], "73.00");
    assert_eq!(an["refunds_total"], "25.00");
    assert_eq!(an["net_sales"], "48.00");
    assert_eq!(an["cost_basis"], "3.00");
    assert_eq!(an["gross_profit"], "45.00");
    assert!(an["net_profit"].is_null());

    // Mixed cart check: 1 tire + 1 mounting in a new shift
    let (_, Json(sh2)) = shifts_open(
        State(fx.state.clone()),
        fx.owner_h.clone(),
        Json(json!({ "register_id": fx.reg_id, "opening_float": "0" })),
    )
    .await
    .unwrap();
    let sh2_id = sh2["id"].as_str().unwrap();
    let (_, Json(mix)) = sales_create(
        State(fx.state.clone()), fx.owner_h.clone(),
        Json(json!({ "shift_id": sh2_id, "lines": [{ "variant_id": fx.tire_vid, "qty": "1" }, { "variant_id": fx.mnt_vid, "qty": "1" }] })),
    ).await.unwrap();
    assert_eq!(mix["total_amount"], "175.00");
    let (_, Json(mix_done)) = sales_add_payment(
        State(fx.state.clone()),
        fx.owner_h.clone(),
        Path(mix["id"].as_str().unwrap().to_string()),
        Json(json!({ "method": "card", "amount": "175.00", "auto_complete": true })),
    )
    .await
    .unwrap();
    assert_eq!(mix_done["status"], "completed");
    assert_eq!(qty_of(fx.tire_vid).await, "0".parse::<Decimal>().unwrap());
    let mnt_movs2: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM mise_stock_movements WHERE variant_id=$1")
            .bind(fx.mnt_vid)
            .fetch_one(&fx.state.pool)
            .await
            .unwrap();
    assert_eq!(mnt_movs2, 0);
}

#[tokio::test]
async fn race_for_last_unit_idempotency_and_audit_rollback() {
    let Some(pool) = test_pool().await else {
        return;
    };
    let fx = setup_pos_fixture(pool).await;
    let (_, Json(sh)) = shifts_open(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Json(json!({ "register_id": fx.reg_id, "opening_float": "0" })),
    )
    .await
    .unwrap();
    let sh_id = sh["id"].as_str().unwrap().to_string();

    // Concurrent race on last 1 tire unit
    let f1 = sales_create(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Json(
            json!({ "shift_id": sh_id, "lines": [{ "variant_id": fx.tire_vid, "qty": "1" }], "idempotency_key": format!("race-a-{}", fx.reg_id) }),
        ),
    );
    let f2 = sales_create(
        State(fx.state.clone()),
        fx.owner_h.clone(),
        Json(
            json!({ "shift_id": sh_id, "lines": [{ "variant_id": fx.tire_vid, "qty": "1" }], "idempotency_key": format!("race-b-{}", fx.reg_id) }),
        ),
    );
    let (r1, r2) = tokio::join!(f1, f2);
    let ok_sale = match (r1, r2) {
        (Ok((_, Json(s))), Err(AppError::ConflictJson(_)))
        | (Err(AppError::ConflictJson(_)), Ok((_, Json(s)))) => s,
        other => panic!("expected exactly one winner and one ConflictJson, got {other:?}"),
    };
    let ok_id = ok_sale["id"].as_str().unwrap().to_string();
    let ok_key = ok_sale["idempotency_key"].as_str().unwrap().to_string();

    // Idempotency replay & sales_by_key reconciliation
    let (code, Json(replay)) = sales_create(
        State(fx.state.clone()), fx.cashier_h.clone(),
        Json(json!({ "shift_id": sh_id, "lines": [{ "variant_id": fx.tire_vid, "qty": "1" }], "idempotency_key": ok_key })),
    ).await.unwrap();
    assert_eq!(code, StatusCode::OK);
    assert_eq!(replay["id"], ok_id);
    let Json(by_k) = sales_by_key(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Path(ok_key.clone()),
    )
    .await
    .unwrap();
    assert_eq!(by_k["id"], ok_id);

    // Payload mismatch on same idempotency key -> 409
    let err = sales_create(
        State(fx.state.clone()), fx.cashier_h.clone(),
        Json(json!({ "shift_id": sh_id, "lines": [{ "variant_id": fx.coffee_vid, "qty": "1" }], "idempotency_key": ok_key })),
    ).await.unwrap_err();
    assert!(matches!(err, AppError::Conflict(_)));

    // Cross-tenant access blocked on sales_by_key and sales_get
    let err = sales_by_key(State(fx.state.clone()), fx.other_h.clone(), Path(ok_key))
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        AppError::NotFound(_) | AppError::Forbidden(_)
    ));
    let err = sales_get(
        State(fx.state.clone()),
        fx.other_h.clone(),
        Path(ok_id.clone()),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, AppError::Forbidden(_)));

    // Card overpayment blocked
    let err = sales_add_payment(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Path(ok_id.clone()),
        Json(json!({ "method": "card", "amount": "135.00", "tendered_amount": "150.00" })),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, AppError::ConflictJson(_)));

    // Pay exact amount without completing, then simulate audit failure on complete -> FULL rollback
    let _ = sales_add_payment(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Path(ok_id.clone()),
        Json(json!({ "method": "card", "amount": "135.00", "auto_complete": false })),
    )
    .await
    .unwrap();

    let trig_name = format!(
        "trg_fail_audit_{}",
        &Uuid::new_v4().simple().to_string()[..8]
    );
    let fn_name = format!(
        "fn_fail_audit_{}",
        &Uuid::new_v4().simple().to_string()[..8]
    );
    sqlx::query(&format!(
        "CREATE OR REPLACE FUNCTION {fn_name}() RETURNS trigger AS $$
         BEGIN
             IF NEW.action = 'pos.sale_completed' AND NEW.resource_id = '{ok_id}' THEN
                 RAISE EXCEPTION 'simulated audit outage';
             END IF;
             RETURN NEW;
         END; $$ LANGUAGE plpgsql;"
    ))
    .execute(&fx.state.pool)
    .await
    .unwrap();
    sqlx::query(&format!(
        "CREATE TRIGGER {trig_name} BEFORE INSERT ON mise_audit_logs FOR EACH ROW EXECUTE FUNCTION {fn_name}();"
    )).execute(&fx.state.pool).await.unwrap();

    let fail = sales_complete(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Path(ok_id.clone()),
        None,
    )
    .await;
    assert!(fail.is_err(), "audit outage must abort completion");

    // Verify zero partial state committed
    let st_after: String = sqlx::query_scalar("SELECT status FROM mise_pos_sales WHERE id=$1")
        .bind(Uuid::parse_str(&ok_id).unwrap())
        .fetch_one(&fx.state.pool)
        .await
        .unwrap();
    assert_eq!(st_after, "partially_paid");
    let oh_after: Decimal =
        sqlx::query_scalar("SELECT on_hand_qty FROM mise_stock_balances WHERE variant_id=$1")
            .bind(fx.tire_vid)
            .fetch_one(&fx.state.pool)
            .await
            .unwrap();
    assert_eq!(oh_after, "1".parse::<Decimal>().unwrap());

    // Cleanup trigger and complete successfully
    sqlx::query(&format!(
        "DROP TRIGGER IF EXISTS {trig_name} ON mise_audit_logs"
    ))
    .execute(&fx.state.pool)
    .await
    .unwrap();
    sqlx::query(&format!("DROP FUNCTION IF EXISTS {fn_name}()"))
        .execute(&fx.state.pool)
        .await
        .unwrap();
    let Json(done) = sales_complete(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Path(ok_id),
        None,
    )
    .await
    .unwrap();
    assert_eq!(done["status"], "completed");
}

#[tokio::test]
async fn cancel_partial_sale_close_guards_two_batch_refund_and_rbac() {
    let Some(pool) = test_pool().await else {
        return;
    };
    let fx = setup_pos_fixture(pool).await;

    // Seed two distinct-cost FIFO batches for coffee (clear opening batch first with a new variant).
    let two_vid = Uuid::new_v4();
    let two_pid = Uuid::new_v4();
    let uom_pcs: Uuid =
        sqlx::query_scalar("SELECT id FROM mise_uoms WHERE company_id=$1 AND code='pcs'")
            .bind(fx.comp_id)
            .fetch_one(&fx.state.pool)
            .await
            .unwrap();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_products (id, created_at, updated_at, organization_id, company_id, name, name_i18n, sku, product_type, base_uom_id, purchase_price, retail_price, min_price, track_inventory, track_batches, track_expiry, min_stock_qty, description, extension_metadata, is_archived, is_active)
         VALUES ($1,$2,$2,$3,$4,'Two Batch Item','{}'::jsonb,$5,'goods',$6,100,150,100,true,true,false,0,'','{}'::jsonb,false,true)",
    ).bind(two_pid).bind(now).bind(fx.org_id).bind(fx.comp_id).bind(format!("TB-{}", fx.reg_id)).bind(uom_pcs)
     .execute(&fx.state.pool).await.unwrap();
    sqlx::query(
        "INSERT INTO mise_product_variants (id, created_at, updated_at, organization_id, company_id, product_id, name, sku, is_default, is_archived, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,'Two Batch',$6,true,false,true)",
    ).bind(two_vid).bind(now).bind(fx.org_id).bind(fx.comp_id).bind(two_pid).bind(format!("TB-{}", fx.reg_id))
     .execute(&fx.state.pool).await.unwrap();
    let mut tx = fx.state.pool.begin().await.unwrap();
    let loc_id = get_default_location_tx(&mut tx, fx.wh_id, "main")
        .await
        .unwrap();
    let loc = load_location_ctx_tx(&mut tx, loc_id).await.unwrap();
    receive_stock_tx(
        &mut tx,
        &loc,
        two_pid,
        two_vid,
        "2".parse().unwrap(),
        "100".parse().unwrap(),
        "receipt",
        "B1",
        None,
        Some(now - Duration::hours(2)),
        None,
        "t",
        "",
        "T1",
        "",
        "",
        None,
    )
    .await
    .unwrap();
    receive_stock_tx(
        &mut tx,
        &loc,
        two_pid,
        two_vid,
        "2".parse().unwrap(),
        "120".parse().unwrap(),
        "receipt",
        "B2",
        None,
        Some(now - Duration::hours(1)),
        None,
        "t",
        "",
        "T2",
        "",
        "",
        None,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    // Open Shift 1
    let (_, Json(sh1)) = shifts_open(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Json(json!({ "register_id": fx.reg_id, "opening_float": "0" })),
    )
    .await
    .unwrap();
    let sh1_id = sh1["id"].as_str().unwrap().to_string();

    // Create partially paid sale -> blocks shift close -> cancel releases reserve & reverses payment
    let (_, Json(ps)) = sales_create(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Json(json!({ "shift_id": sh1_id, "lines": [{ "variant_id": fx.tsh_l_vid, "qty": "1" }] })),
    )
    .await
    .unwrap();
    let ps_id = ps["id"].as_str().unwrap().to_string();
    let _ = sales_add_payment(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Path(ps_id.clone()),
        Json(json!({ "method": "cash", "amount": "10.00", "auto_complete": false })),
    )
    .await
    .unwrap();
    let err = shifts_close(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Path(sh1_id.clone()),
        Json(json!({ "counted_cash": "10.00" })),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, AppError::ConflictJson(_)));

    let Json(canc) = sales_cancel(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Path(ps_id),
        Some(Json(json!({ "reason": "Customer changed mind" }))),
    )
    .await
    .unwrap();
    assert_eq!(canc["status"], "cancelled");
    assert_eq!(canc["payments"][0]["status"], "reversed");
    let res_l: Decimal =
        sqlx::query_scalar("SELECT reserved_qty FROM mise_stock_balances WHERE variant_id=$1")
            .bind(fx.tsh_l_vid)
            .fetch_one(&fx.state.pool)
            .await
            .unwrap();
    assert_eq!(res_l, Decimal::ZERO);

    // Sell 3 units of Two Batch (COGS = 2*100 + 1*120 = 320)
    let (_, Json(tb_sale)) = sales_create(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Json(json!({ "shift_id": sh1_id, "lines": [{ "variant_id": two_vid, "qty": "3" }] })),
    )
    .await
    .unwrap();
    let tb_id = tb_sale["id"].as_str().unwrap().to_string();
    let (_, Json(tb_done)) = sales_add_payment(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Path(tb_id.clone()),
        Json(json!({ "method": "card", "amount": "450.00", "auto_complete": true })),
    )
    .await
    .unwrap();
    let tb_line_id = tb_done["lines"][0]["id"].as_str().unwrap().to_string();

    // Discrepancy close guard without note -> 409; with note -> ok
    let err = shifts_close(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Path(sh1_id.clone()),
        Json(json!({ "counted_cash": "5.00" })),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, AppError::ConflictJson(_)));
    let Json(sh1_closed) = shifts_close(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Path(sh1_id),
        Json(json!({ "counted_cash": "5.00", "discrepancy_note": "Found spare 5 AZN coin" })),
    )
    .await
    .unwrap();
    assert_eq!(sh1_closed["cash_discrepancy"], "5.00");

    // Open Shift 2 for late refunds
    let (_, Json(sh2)) = shifts_open(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Json(json!({ "register_id": fx.reg_id, "opening_float": "500.00" })),
    )
    .await
    .unwrap();
    let sh2_id = sh2["id"].as_str().unwrap().to_string();

    // Cashier requests partial refund of 1 unit -> pending_approval + redacted cost
    let (_, Json(rf1_req)) = sales_refund_create(
        State(fx.state.clone()), fx.cashier_h.clone(), Path(tb_id.clone()),
        Json(json!({ "shift_id": sh2_id, "refund_method": "cash", "reason": "Damaged box", "lines": [{ "sale_line_id": tb_line_id, "qty": "1" }] })),
    ).await.unwrap();
    assert_eq!(rf1_req["status"], "pending_approval");
    assert!(rf1_req.get("total_cost_restored").is_none());
    let rf1_id = rf1_req["id"].as_str().unwrap().to_string();

    // Cashier cannot approve refund or view analytics
    assert!(matches!(
        refunds_approve(
            State(fx.state.clone()),
            fx.cashier_h.clone(),
            Path(rf1_id.clone()),
            None
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
    assert!(matches!(
        analytics(
            State(fx.state.clone()),
            fx.cashier_h.clone(),
            Query(AnalyticsQuery {
                branch_id: Some(fx.branch_id.to_string()),
                period: None
            })
        )
        .await,
        Err(AppError::Forbidden(_))
    ));

    // Owner approves refund 1 -> restores 1 @ 100.00 from batch B1; distinct requested_by vs approved_by
    let Json(rf1_ok) = refunds_approve(
        State(fx.state.clone()),
        fx.owner_h.clone(),
        Path(rf1_id),
        None,
    )
    .await
    .unwrap();
    assert_eq!(rf1_ok["status"], "completed");
    assert_eq!(rf1_ok["total_cost_restored"], "100.00");
    assert_eq!(rf1_ok["requested_by"], fx.cashier_id.to_string());
    assert_eq!(rf1_ok["approved_by"], fx.owner_id.to_string());

    // Second partial refund of 2 units -> restores 1 @ 100 (B1) + 1 @ 120 (B2) = 220.00
    let (_, Json(rf2)) = sales_refund_create(
        State(fx.state.clone()), fx.owner_h.clone(), Path(tb_id.clone()),
        Json(json!({ "shift_id": sh2_id, "refund_method": "cash", "reason": "Full remainder", "lines": [{ "sale_line_id": tb_line_id, "qty": "2" }] })),
    ).await.unwrap();
    assert_eq!(rf2["total_cost_restored"], "220.00");
    assert_eq!(rf2["lines"][0]["allocations"].as_array().unwrap().len(), 2);

    // Over-refund attempt -> 409
    let err = sales_refund_create(
        State(fx.state.clone()), fx.owner_h.clone(), Path(tb_id),
        Json(json!({ "shift_id": sh2_id, "refund_method": "cash", "reason": "Duplicate", "lines": [{ "sale_line_id": tb_line_id, "qty": "1" }] })),
    ).await.unwrap_err();
    assert!(matches!(err, AppError::ConflictJson(_)));

    // Shift 2 drawer reflects 500 - 150 - 300 = 50 AZN
    let Json(sh2_closed) = shifts_close(
        State(fx.state.clone()),
        fx.owner_h.clone(),
        Path(sh2_id),
        Json(json!({ "counted_cash": "50.00" })),
    )
    .await
    .unwrap();
    assert_eq!(sh2_closed["expected_cash"], "50.00");
    assert_eq!(sh2_closed["cash_discrepancy"], "0.00");
}

#[tokio::test]
async fn close_shift_blocks_open_draft_releases_reservations_and_rejects_pay_on_closed_shift() {
    let Some(pool) = test_pool().await else {
        return;
    };
    let fx = setup_pos_fixture(pool).await;

    let (_, Json(sh)) = shifts_open(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Json(json!({ "register_id": fx.reg_id, "opening_float": "20.00" })),
    )
    .await
    .unwrap();
    let sh_id = sh["id"].as_str().unwrap().to_string();

    // 1. Create an open draft sale (2 units of coffee) -> holds active stock reservation
    let (st, Json(draft)) = sales_create(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Json(json!({
            "shift_id": sh_id,
            "lines": [{ "variant_id": fx.coffee_vid, "qty": "2" }],
        })),
    )
    .await
    .unwrap();
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(draft["status"], "draft");
    let draft_id = draft["id"].as_str().unwrap().to_string();

    let reserved_before: Decimal =
        sqlx::query_scalar("SELECT reserved_qty FROM mise_stock_balances WHERE variant_id=$1")
            .bind(fx.coffee_vid)
            .fetch_one(&fx.state.pool)
            .await
            .unwrap();
    assert_eq!(reserved_before, "2".parse::<Decimal>().unwrap());

    // 2. Closing shift while draft is open -> 409 with code = open_draft_sales
    let close_err = shifts_close(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Path(sh_id.clone()),
        Json(json!({ "counted_cash": "20.00" })),
    )
    .await
    .unwrap_err();
    match close_err {
        AppError::ConflictJson(v) => {
            assert_eq!(v["code"], "open_draft_sales");
            assert_eq!(v["open_draft_sales_count"], 1);
        }
        other => panic!("expected ConflictJson(open_draft_sales), got {other:?}"),
    }

    // 3. Cancel the draft -> reservations released, reserved_qty back to 0
    let Json(cancelled) = sales_cancel(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Path(draft_id.clone()),
        Some(Json(json!({ "reason": "Customer walked away" }))),
    )
    .await
    .unwrap();
    assert_eq!(cancelled["status"], "cancelled");

    let active_res_cnt: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_stock_reservations WHERE reference_id=$1 AND status='active'",
    )
    .bind(&draft_id)
    .fetch_one(&fx.state.pool)
    .await
    .unwrap();
    assert_eq!(active_res_cnt, 0);

    let reserved_after: Decimal =
        sqlx::query_scalar("SELECT reserved_qty FROM mise_stock_balances WHERE variant_id=$1")
            .bind(fx.coffee_vid)
            .fetch_one(&fx.state.pool)
            .await
            .unwrap();
    assert_eq!(reserved_after, Decimal::ZERO);

    // 4. Now shift closes cleanly
    let Json(closed) = shifts_close(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Path(sh_id.clone()),
        Json(json!({ "counted_cash": "20.00" })),
    )
    .await
    .unwrap();
    assert_eq!(closed["status"], "closed");
    assert_eq!(closed["open_draft_sales_count"], 0);

    // 5. Server guard: even if a legacy draft exists on a closed shift, paying or completing it returns 409
    let legacy_draft_id = Uuid::new_v4();
    let sh_uuid = Uuid::parse_str(&sh_id).unwrap();
    sqlx::query(
        "INSERT INTO mise_pos_sales
         (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, register_id, shift_id,
          cashier_id, number, status, currency, subtotal, total_amount, paid_cash, paid_card, cash_tendered,
          cash_change, total_cost, is_simulated_payment, idempotency_key, notes)
         VALUES ($1,now(),now(),$2,$3,$4,$5,$6,$7,$8,'CHK-LEGACY-DRAFT','draft','AZN',4.00,4.00,0,0,0,0,0,true,'','')",
    )
    .bind(legacy_draft_id)
    .bind(fx.org_id)
    .bind(fx.comp_id)
    .bind(fx.branch_id)
    .bind(fx.wh_id)
    .bind(fx.reg_id)
    .bind(sh_uuid)
    .bind(fx.cashier_id)
    .execute(&fx.state.pool)
    .await
    .unwrap();

    let pay_err = sales_add_payment(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Path(legacy_draft_id.to_string()),
        Json(json!({ "method": "cash", "amount": "4.00" })),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(pay_err, AppError::Conflict(_)),
        "expected 409 on pay_sale for closed shift, got {pay_err:?}"
    );

    let comp_err = sales_complete(
        State(fx.state.clone()),
        fx.cashier_h.clone(),
        Path(legacy_draft_id.to_string()),
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(comp_err, AppError::Conflict(_)),
        "expected 409 on complete_sale for closed shift, got {comp_err:?}"
    );
}

#[tokio::test]
async fn concurrent_idempotency_key_same_and_conflicting_payload_never_500() {
    let Some(pool) = test_pool().await else {
        return;
    };
    let fx = setup_pos_fixture(pool).await;

    // 1. Concurrent shifts_open with same idempotency_key & identical payload -> both Ok (201 + 200), same shift id
    let open_key = format!("conc-open-same-{}", fx.reg_id);
    let (ro1, ro2) = tokio::join!(
        shifts_open(
            State(fx.state.clone()),
            fx.cashier_h.clone(),
            Json(
                json!({ "register_id": fx.reg_id, "opening_float": "10.00", "idempotency_key": open_key })
            ),
        ),
        shifts_open(
            State(fx.state.clone()),
            fx.cashier_h.clone(),
            Json(
                json!({ "register_id": fx.reg_id, "opening_float": "10.00", "idempotency_key": open_key })
            ),
        ),
    );
    let (st_o1, Json(sh1)) = ro1.expect("concurrent open 1 must succeed");
    let (st_o2, Json(sh2)) = ro2.expect("concurrent open 2 must succeed");
    assert_eq!(sh1["id"], sh2["id"]);
    assert!(
        (st_o1 == StatusCode::CREATED && st_o2 == StatusCode::OK)
            || (st_o1 == StatusCode::OK && st_o2 == StatusCode::CREATED)
    );
    let sh_id = sh1["id"].as_str().unwrap().to_string();

    // 2. Concurrent sales_create with same idempotency_key & identical payload -> both Ok (201 + 200), same sale id
    let sale_same_key = format!("conc-sale-same-{}", fx.reg_id);
    let (rs1, rs2) = tokio::join!(
        sales_create(
            State(fx.state.clone()),
            fx.cashier_h.clone(),
            Json(json!({
                "shift_id": sh_id,
                "lines": [{ "variant_id": fx.coffee_vid, "qty": "1" }],
                "idempotency_key": sale_same_key,
            })),
        ),
        sales_create(
            State(fx.state.clone()),
            fx.cashier_h.clone(),
            Json(json!({
                "shift_id": sh_id,
                "lines": [{ "variant_id": fx.coffee_vid, "qty": "1" }],
                "idempotency_key": sale_same_key,
            })),
        ),
    );
    let (st_s1, Json(v_s1)) = rs1.expect("concurrent sale same payload 1 must not 500");
    let (st_s2, Json(v_s2)) = rs2.expect("concurrent sale same payload 2 must not 500");
    assert_eq!(v_s1["id"], v_s2["id"]);
    assert!(
        (st_s1 == StatusCode::CREATED && st_s2 == StatusCode::OK)
            || (st_s1 == StatusCode::OK && st_s2 == StatusCode::CREATED)
    );
    let sale_id = v_s1["id"].as_str().unwrap().to_string();

    // 3. Concurrent sales_create with same idempotency_key & DIFFERENT payload -> 1 Ok + 1 Conflict (409), never 500
    let sale_diff_key = format!("conc-sale-diff-{}", fx.reg_id);
    let (rd1, rd2) = tokio::join!(
        sales_create(
            State(fx.state.clone()),
            fx.cashier_h.clone(),
            Json(json!({
                "shift_id": sh_id,
                "lines": [{ "variant_id": fx.coffee_vid, "qty": "1" }],
                "idempotency_key": sale_diff_key,
            })),
        ),
        sales_create(
            State(fx.state.clone()),
            fx.cashier_h.clone(),
            Json(json!({
                "shift_id": sh_id,
                "lines": [{ "variant_id": fx.coffee_vid, "qty": "2" }],
                "idempotency_key": sale_diff_key,
            })),
        ),
    );
    let mut ok_cnt = 0;
    let mut conflict_cnt = 0;
    for r in [rd1, rd2] {
        match r {
            Ok(_) => ok_cnt += 1,
            Err(AppError::Conflict(_)) => conflict_cnt += 1,
            Err(other) => panic!("expected Ok or Conflict(409), got {other:?}"),
        }
    }
    assert_eq!((ok_cnt, conflict_cnt), (1, 1));

    // 4. Concurrent sales_add_payment with same idempotency_key & identical payload -> both Ok, only 1 payment row
    let pay_same_key = format!("conc-pay-same-{}", fx.reg_id);
    let (rp1, rp2) = tokio::join!(
        sales_add_payment(
            State(fx.state.clone()),
            fx.cashier_h.clone(),
            Path(sale_id.clone()),
            Json(json!({ "method": "cash", "amount": "1.00", "idempotency_key": pay_same_key })),
        ),
        sales_add_payment(
            State(fx.state.clone()),
            fx.cashier_h.clone(),
            Path(sale_id.clone()),
            Json(json!({ "method": "cash", "amount": "1.00", "idempotency_key": pay_same_key })),
        ),
    );
    assert!(rp1.is_ok(), "concurrent payment 1 failed: {rp1:?}");
    assert!(rp2.is_ok(), "concurrent payment 2 failed: {rp2:?}");
    let pay_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_pos_payments WHERE organization_id=$1 AND idempotency_key=$2",
    )
    .bind(fx.org_id)
    .bind(&pay_same_key)
    .fetch_one(&fx.state.pool)
    .await
    .unwrap();
    assert_eq!(pay_rows, 1);

    // 5. Concurrent sales_add_payment with same idempotency_key & DIFFERENT payload -> 1 Ok + 1 Conflict (409)
    let pay_diff_key = format!("conc-pay-diff-{}", fx.reg_id);
    let (rpd1, rpd2) = tokio::join!(
        sales_add_payment(
            State(fx.state.clone()),
            fx.cashier_h.clone(),
            Path(sale_id.clone()),
            Json(json!({ "method": "cash", "amount": "1.00", "idempotency_key": pay_diff_key })),
        ),
        sales_add_payment(
            State(fx.state.clone()),
            fx.cashier_h.clone(),
            Path(sale_id.clone()),
            Json(json!({ "method": "card", "amount": "1.50", "idempotency_key": pay_diff_key })),
        ),
    );
    let mut p_ok = 0;
    let mut p_conflict = 0;
    for r in [rpd1, rpd2] {
        match r {
            Ok(_) => p_ok += 1,
            Err(AppError::Conflict(_)) => p_conflict += 1,
            Err(other) => panic!("expected Ok or Conflict(409), got {other:?}"),
        }
    }
    assert_eq!((p_ok, p_conflict), (1, 1));
}
