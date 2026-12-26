use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue};
use axum::Json;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use mise_core::auth::mint_token_pair;
use mise_core::db::create_pool;
use mise_core::decimal::q4;
use mise_core::{AppConfig, AppError};
use mise_modules::audit::{logs as audit_logs_handler, AuditQuery};
use mise_modules::inventory::{
    count_post, counts_create, counts_snapshot_create, direct_issue, direct_receive,
    ensure_warehouse_locations_tx, get_default_location_tx, load_location_ctx_tx, receive_stock_tx,
    transfer_post, transfer_receive, transfers_create,
};
use mise_modules::state::AppState;
use rust_decimal::Decimal;
use serde_json::json;
use sqlx::{PgPool, Postgres};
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

fn test_state(pool: PgPool) -> AppState {
    let config = AppConfig {
        database_url: String::new(),
        secret_key: "test-secret-key-sprint-03-4-integrity".into(),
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
    AppState::new(pool, config)
}

fn auth_headers(state: &AppState, user_id: Uuid) -> HeaderMap {
    let (access, _, _, _) = mint_token_pair(
        &state.config.secret_key,
        user_id,
        state.config.jwt_access_minutes,
        state.config.jwt_refresh_days,
    )
    .expect("mint jwt");
    let mut h = HeaderMap::new();
    h.insert(
        header::AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {access}")).unwrap(),
    );
    h
}

#[allow(dead_code)]
struct Fixture {
    state: AppState,
    owner_id: Uuid,
    owner_headers: HeaderMap,
    cashier_headers: HeaderMap,
    org_id: Uuid,
    comp_id: Uuid,
    branch_1: Uuid,
    branch_2: Uuid,
    wh_src: Uuid,
    wh_dst: Uuid,
    loc_src_main: Uuid,
    loc_dst_main: Uuid,
    loc_dst_transit: Uuid,
    prod_id: Uuid,
    var_id: Uuid,
    sku: String,
    sup_a: Uuid,
    sup_b: Uuid,
}

async fn ensure_perm(pool: &PgPool, code: &str) -> Uuid {
    if let Some(id) = sqlx::query_scalar::<_, Uuid>("SELECT id FROM mise_permissions WHERE code=$1")
        .bind(code)
        .fetch_optional(pool)
        .await
        .unwrap()
    {
        return id;
    }
    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_permissions (id, created_at, updated_at, code, name, category, description)
         VALUES ($1,$2,$2,$3,$3,'test','')
         ON CONFLICT (code) DO NOTHING",
    )
    .bind(id)
    .bind(now)
    .bind(code)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query_scalar("SELECT id FROM mise_permissions WHERE code=$1")
        .bind(code)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn ensure_role(pool: &PgPool, code: &str, perms: &[&str]) -> Uuid {
    let rid = if let Some(id) =
        sqlx::query_scalar::<_, Uuid>("SELECT id FROM mise_roles WHERE code=$1")
            .bind(code)
            .fetch_optional(pool)
            .await
            .unwrap()
    {
        id
    } else {
        let id = Uuid::new_v4();
        let now = Utc::now();
        sqlx::query(
            "INSERT INTO mise_roles (id, created_at, updated_at, code, name, description, is_system)
             VALUES ($1,$2,$2,$3,$3,'',false)
             ON CONFLICT (code) DO NOTHING",
        )
        .bind(id)
        .bind(now)
        .bind(code)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query_scalar("SELECT id FROM mise_roles WHERE code=$1")
            .bind(code)
            .fetch_one(pool)
            .await
            .unwrap()
    };
    for p in perms {
        let pid = ensure_perm(pool, p).await;
        sqlx::query(
            "INSERT INTO mise_roles_permissions (role_id, permission_id) VALUES ($1,$2) ON CONFLICT DO NOTHING",
        )
        .bind(rid)
        .bind(pid)
        .execute(pool)
        .await
        .unwrap();
    }
    rid
}

async fn setup_fixture(pool: PgPool) -> Fixture {
    let state = test_state(pool.clone());
    let tag = &Uuid::new_v4().simple().to_string()[..8];
    let now = Utc::now();

    let owner_id = Uuid::new_v4();
    let owner_email = format!("owner-{tag}@mise.test");
    sqlx::query(
        "INSERT INTO mise_users (id, password, last_login, is_superuser, is_staff, is_active, created_at, updated_at, email, full_name, preferred_language)
         VALUES ($1,'x',NULL,false,false,true,$2,$2,$3,'Owner Test','ru')",
    )
    .bind(owner_id).bind(now).bind(&owner_email)
    .execute(&pool).await.unwrap();

    let cashier_id = Uuid::new_v4();
    let cashier_email = format!("cashier-{tag}@mise.test");
    sqlx::query(
        "INSERT INTO mise_users (id, password, last_login, is_superuser, is_staff, is_active, created_at, updated_at, email, full_name, preferred_language)
         VALUES ($1,'x',NULL,false,false,true,$2,$2,$3,'Cashier Test','ru')",
    )
    .bind(cashier_id).bind(now).bind(&cashier_email)
    .execute(&pool).await.unwrap();

    let org_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mise_organizations (id, created_at, updated_at, name, slug, default_currency, default_language, is_active, owner_id)
         VALUES ($1,$2,$2,$3,$4,'AZN','ru',true,$5)",
    )
    .bind(org_id).bind(now).bind(format!("Org {tag}")).bind(format!("org-{tag}")).bind(owner_id)
    .execute(&pool).await.unwrap();

    let owner_role = ensure_role(
        &pool,
        &format!("t-owner-{tag}"),
        &[
            "inventory.view",
            "inventory.manage",
            "catalog.view",
            "finance.view_cost",
            "audit.view",
        ],
    )
    .await;
    let cashier_role = ensure_role(&pool, &format!("t-cashier-{tag}"), &["inventory.view"]).await;

    sqlx::query(
        "INSERT INTO mise_memberships (id, created_at, updated_at, user_id, organization_id, role_id, all_companies, all_branches, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,true,true,true)",
    )
    .bind(Uuid::new_v4()).bind(now).bind(owner_id).bind(org_id).bind(owner_role)
    .execute(&pool).await.unwrap();

    let comp_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mise_companies (id, created_at, updated_at, organization_id, code, name, legal_name, tax_id, currency, timezone, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,$5,'','AZN','Asia/Baku',true)",
    )
    .bind(comp_id).bind(now).bind(org_id).bind(format!("C-{tag}")).bind(format!("Comp {tag}"))
    .execute(&pool).await.unwrap();

    let branch_1 = Uuid::new_v4();
    let branch_2 = Uuid::new_v4();
    for (bid, code, name) in [(branch_1, "B1", "Branch 1"), (branch_2, "B2", "Branch 2")] {
        sqlx::query(
            "INSERT INTO mise_branches (id, created_at, updated_at, organization_id, company_id, code, name, address, phone, is_active)
             VALUES ($1,$2,$2,$3,$4,$5,$6,'','',true)",
        )
        .bind(bid).bind(now).bind(org_id).bind(comp_id).bind(code).bind(name)
        .execute(&pool).await.unwrap();
    }

    let c_mem_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mise_memberships (id, created_at, updated_at, user_id, organization_id, role_id, all_companies, all_branches, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,false,false,true)",
    )
    .bind(c_mem_id).bind(now).bind(cashier_id).bind(org_id).bind(cashier_role)
    .execute(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO mise_memberships_companies (membership_id, company_id) VALUES ($1,$2)",
    )
    .bind(c_mem_id)
    .bind(comp_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO mise_memberships_branches (membership_id, branch_id) VALUES ($1,$2)")
        .bind(c_mem_id)
        .bind(branch_1)
        .execute(&pool)
        .await
        .unwrap();

    let wh_src = Uuid::new_v4();
    let wh_dst = Uuid::new_v4();
    for (wid, bid, code, name) in [
        (wh_src, branch_1, "WH1", "Source WH"),
        (wh_dst, branch_2, "WH2", "Dest WH"),
    ] {
        sqlx::query(
            "INSERT INTO mise_warehouses (id, created_at, updated_at, organization_id, company_id, branch_id, code, name, is_default, is_active)
             VALUES ($1,$2,$2,$3,$4,$5,$6,$7,true,true)",
        )
        .bind(wid).bind(now).bind(org_id).bind(comp_id).bind(bid).bind(code).bind(name)
        .execute(&pool).await.unwrap();
    }

    let mut tx = pool.begin().await.unwrap();
    ensure_warehouse_locations_tx(&mut tx, wh_src)
        .await
        .unwrap();
    ensure_warehouse_locations_tx(&mut tx, wh_dst)
        .await
        .unwrap();
    let loc_src_main = get_default_location_tx(&mut tx, wh_src, "main")
        .await
        .unwrap();
    let loc_dst_main = get_default_location_tx(&mut tx, wh_dst, "main")
        .await
        .unwrap();
    let loc_dst_transit = get_default_location_tx(&mut tx, wh_dst, "in_transit")
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let uom_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mise_uoms (id, created_at, updated_at, organization_id, company_id, code, name_i18n, symbol, \"precision\", is_active)
         VALUES ($1,$2,$2,$3,$4,'pcs','{\"ru\":\"шт\"}','шт',0,true)",
    )
    .bind(uom_id).bind(now).bind(org_id).bind(comp_id)
    .execute(&pool).await.unwrap();

    let sku = format!("INT-{tag}");
    let prod_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mise_products (id, created_at, updated_at, organization_id, company_id, name, name_i18n, sku, product_type, base_uom_id, purchase_price, retail_price, min_price, track_inventory, track_batches, track_expiry, min_stock_qty, description, extension_metadata, is_archived, is_active)
         VALUES ($1,$2,$2,$3,$4,'Test Product','{}',$5,'goods',$6,100,150,120,true,true,true,0,'','{}',false,true)",
    )
    .bind(prod_id).bind(now).bind(org_id).bind(comp_id).bind(&sku).bind(uom_id)
    .execute(&pool).await.unwrap();

    let var_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mise_product_variants (id, created_at, updated_at, organization_id, company_id, product_id, name, sku, is_default, is_archived, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,'Default',$6,true,false,true)",
    )
    .bind(var_id).bind(now).bind(org_id).bind(comp_id).bind(prod_id).bind(&sku)
    .execute(&pool).await.unwrap();

    let sup_a = Uuid::new_v4();
    let sup_b = Uuid::new_v4();
    for (sid, code, name) in [
        (sup_a, "SUP-A", "Supplier A"),
        (sup_b, "SUP-B", "Supplier B"),
    ] {
        sqlx::query(
            "INSERT INTO mise_suppliers (id, created_at, updated_at, organization_id, company_id, code, name, legal_name, tax_id, phone, email, address, payment_terms_days, notes, is_active)
             VALUES ($1,$2,$2,$3,$4,$5,$6,'','','','','',0,'',true)",
        )
        .bind(sid).bind(now).bind(org_id).bind(comp_id).bind(code).bind(name)
        .execute(&pool).await.unwrap();
    }

    let owner_headers = auth_headers(&state, owner_id);
    let cashier_headers = auth_headers(&state, cashier_id);
    Fixture {
        state,
        owner_id,
        owner_headers,
        cashier_headers,
        org_id,
        comp_id,
        branch_1,
        branch_2,
        wh_src,
        wh_dst,
        loc_src_main,
        loc_dst_main,
        loc_dst_transit,
        prod_id,
        var_id,
        sku,
        sup_a,
        sup_b,
    }
}

async fn seed_batch(
    f: &Fixture,
    lot: &str,
    qty: &str,
    cost: &str,
    sup: Uuid,
    exp: NaiveDate,
    rec_at: DateTime<Utc>,
) {
    let mut tx = f.state.pool.begin().await.unwrap();
    let loc = load_location_ctx_tx(&mut tx, f.loc_src_main).await.unwrap();
    receive_stock_tx(
        &mut tx,
        &loc,
        f.prod_id,
        f.var_id,
        qty.parse::<Decimal>().unwrap(),
        cost.parse::<Decimal>().unwrap(),
        "receipt",
        lot,
        Some(exp),
        Some(rec_at),
        Some(sup),
        "test_seed",
        &Uuid::new_v4().to_string(),
        lot,
        &format!("seed:{lot}:{}", Uuid::new_v4()),
        "",
        Some(f.owner_id),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

async fn create_and_dispatch_transit(f: &Fixture, qty: &str, number: &str) -> (Uuid, Uuid) {
    let (_, Json(trf)) = transfers_create(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Json(json!({
            "number": number,
            "source_warehouse": f.wh_src.to_string(),
            "dest_warehouse": f.wh_dst.to_string(),
            "use_in_transit": true,
            "lines": [{ "variant": f.var_id.to_string(), "qty": qty }],
        })),
    )
    .await
    .expect("create transit transfer");
    let trf_id = Uuid::parse_str(trf["id"].as_str().unwrap()).unwrap();
    let line_id = Uuid::parse_str(trf["lines"][0]["id"].as_str().unwrap()).unwrap();
    let _ = transfer_post(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Path(trf_id.to_string()),
        None,
    )
    .await
    .expect("post transit transfer");
    (trf_id, line_id)
}

#[tokio::test]
async fn transit_receive_t2_first_preserves_exact_batch_provenance() {
    let Some(pool) = test_pool().await else {
        return;
    };
    let f = setup_fixture(pool).await;
    let d1 = Utc::now() - Duration::days(10);
    let d2 = Utc::now() - Duration::days(2);
    let exp1 = NaiveDate::from_ymd_opt(2027, 3, 1).unwrap();
    let exp2 = NaiveDate::from_ymd_opt(2028, 9, 15).unwrap();

    // T1 gets LOT-A (100, older, sup_a, exp1); T2 gets LOT-B (120, newer, sup_b, exp2).
    seed_batch(&f, "LOT-A", "1", "100.0000", f.sup_a, exp1, d1).await;
    let (t1, _) = create_and_dispatch_transit(&f, "1", "TRF-T1").await;

    seed_batch(&f, "LOT-B", "1", "120.0000", f.sup_b, exp2, d2).await;
    let (t2, t2_line) = create_and_dispatch_transit(&f, "1", "TRF-T2").await;

    // Receive T2 FIRST!
    let Json(rec) = transfer_receive(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Path(t2.to_string()),
        Some(Json(json!({ "idempotency_key": "recv-t2-key" }))),
    )
    .await
    .expect("receive T2");
    assert_eq!(rec["status"], "posted");

    // Dest MAIN must contain ONLY LOT-B at 120 with sup_b, exp2, and d2!
    #[allow(clippy::type_complexity)]
    let dst_batches: Vec<(String, Decimal, Option<Uuid>, Option<NaiveDate>, DateTime<Utc>, String, String)> = sqlx::query_as(
        "SELECT batch_number, unit_cost, supplier_id, expiry_date, received_at, source_doc_id, source_line_id
         FROM mise_stock_batches WHERE location_id=$1 AND variant_id=$2 AND remaining_qty > 0",
    )
    .bind(f.loc_dst_main)
    .bind(f.var_id)
    .fetch_all(&f.state.pool)
    .await
    .unwrap();
    assert_eq!(dst_batches.len(), 1);
    assert_eq!(dst_batches[0].0, "LOT-B");
    assert_eq!(q4(dst_batches[0].1), q4("120.0000".parse().unwrap()));
    assert_eq!(dst_batches[0].2, Some(f.sup_b));
    assert_eq!(dst_batches[0].3, Some(exp2));
    assert_eq!(dst_batches[0].4.timestamp(), d2.timestamp());
    assert_eq!(dst_batches[0].5, t2.to_string());
    assert_eq!(dst_batches[0].6, t2_line.to_string());

    // Transit must retain ONLY LOT-A at 100 linked to T1!
    #[allow(clippy::type_complexity)]
    let tr_batches: Vec<(String, Decimal, Option<Uuid>, Option<NaiveDate>, String)> =
        sqlx::query_as(
            "SELECT batch_number, unit_cost, supplier_id, expiry_date, source_doc_id
         FROM mise_stock_batches WHERE location_id=$1 AND variant_id=$2 AND remaining_qty > 0",
        )
        .bind(f.loc_dst_transit)
        .bind(f.var_id)
        .fetch_all(&f.state.pool)
        .await
        .unwrap();
    assert_eq!(tr_batches.len(), 1);
    assert_eq!(tr_batches[0].0, "LOT-A");
    assert_eq!(q4(tr_batches[0].1), q4("100.0000".parse().unwrap()));
    assert_eq!(tr_batches[0].2, Some(f.sup_a));
    assert_eq!(tr_batches[0].3, Some(exp1));
    assert_eq!(tr_batches[0].4, t1.to_string());

    // Allocation row on T2 transit_out movement must reference T2's LOT-B batch.
    let alloc_lot: String = sqlx::query_scalar(
        "SELECT b.batch_number FROM mise_stock_movement_allocations a
         JOIN mise_stock_movements m ON m.id = a.movement_id
         JOIN mise_stock_batches b ON b.id = a.batch_id
         WHERE m.reference_type='stock_transfer_receive' AND m.reference_id=$1 AND m.direction='out'",
    )
    .bind(t2.to_string())
    .fetch_one(&f.state.pool)
    .await
    .unwrap();
    assert_eq!(alloc_lot, "LOT-B");

    // Duplicate receive with same idempotency_key succeeds idempotently without extra movements.
    let mov_count_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM mise_stock_movements WHERE reference_id=$1")
            .bind(t2.to_string())
            .fetch_one(&f.state.pool)
            .await
            .unwrap();
    let _ = transfer_receive(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Path(t2.to_string()),
        Some(Json(json!({ "idempotency_key": "recv-t2-key" }))),
    )
    .await
    .expect("idempotent receive replay");
    let mov_count_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM mise_stock_movements WHERE reference_id=$1")
            .bind(t2.to_string())
            .fetch_one(&f.state.pool)
            .await
            .unwrap();
    assert_eq!(mov_count_before, mov_count_after);

    // Duplicate receive without key returns 409 Conflict.
    let err = transfer_receive(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Path(t2.to_string()),
        None,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, AppError::Conflict(_)));

    // Receive T1 now; dest MAIN has both LOT-A (100) and LOT-B (120).
    let _ = transfer_receive(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Path(t1.to_string()),
        None,
    )
    .await
    .expect("receive T1");
    let rem_transit: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_stock_batches WHERE location_id=$1 AND variant_id=$2 AND remaining_qty > 0",
    )
    .bind(f.loc_dst_transit)
    .bind(f.var_id)
    .fetch_one(&f.state.pool)
    .await
    .unwrap();
    assert_eq!(rem_transit, 0);
}

#[tokio::test]
async fn transit_multi_price_line_and_concurrent_receive() {
    let Some(pool) = test_pool().await else {
        return;
    };
    let f = setup_fixture(pool).await;
    let d1 = Utc::now() - Duration::days(12);
    let d2 = Utc::now() - Duration::days(6);
    let d3 = Utc::now() - Duration::days(1);
    let exp = NaiveDate::from_ymd_opt(2028, 1, 1).unwrap();

    // T1 crosses two cost layers in a single line (1@100 + 1@120 = 220).
    seed_batch(&f, "MP-100", "1", "100.0000", f.sup_a, exp, d1).await;
    seed_batch(&f, "MP-120", "1", "120.0000", f.sup_b, exp, d2).await;
    let (t1, _) = create_and_dispatch_transit(&f, "2", "TRF-MP1").await;

    seed_batch(&f, "MP-150", "1", "150.0000", f.sup_b, exp, d3).await;
    let (t2, _) = create_and_dispatch_transit(&f, "1", "TRF-MP2").await;

    // Receive T1 and T2 concurrently.
    let (r1, r2) = tokio::join!(
        transfer_receive(
            State(f.state.clone()),
            f.owner_headers.clone(),
            Path(t1.to_string()),
            None,
        ),
        transfer_receive(
            State(f.state.clone()),
            f.owner_headers.clone(),
            Path(t2.to_string()),
            None,
        )
    );
    assert!(r1.is_ok() && r2.is_ok());

    let mut costs: Vec<(String, Decimal)> = sqlx::query_as(
        "SELECT batch_number, unit_cost FROM mise_stock_batches WHERE location_id=$1 AND variant_id=$2 AND remaining_qty > 0 ORDER BY batch_number",
    )
    .bind(f.loc_dst_main)
    .bind(f.var_id)
    .fetch_all(&f.state.pool)
    .await
    .unwrap();
    costs.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(costs.len(), 3);
    assert_eq!(costs[0].0, "MP-100");
    assert_eq!(costs[1].0, "MP-120");
    assert_eq!(costs[2].0, "MP-150");

    // Two concurrent receives of the same T3 must yield 1 success and 1 Conflict.
    seed_batch(&f, "RACE-1", "1", "50.0000", f.sup_a, exp, Utc::now()).await;
    let (t3, _) = create_and_dispatch_transit(&f, "1", "TRF-RACE").await;
    let (c1, c2) = tokio::join!(
        transfer_receive(
            State(f.state.clone()),
            f.owner_headers.clone(),
            Path(t3.to_string()),
            None,
        ),
        transfer_receive(
            State(f.state.clone()),
            f.owner_headers.clone(),
            Path(t3.to_string()),
            None,
        )
    );
    let ok_cnt = [c1.is_ok(), c2.is_ok()].into_iter().filter(|b| *b).count();
    assert_eq!(ok_cnt, 1, "exactly one concurrent receive may succeed");
}

#[tokio::test]
async fn transit_legacy_ambiguous_batch_returns_conflict_not_wrong_sku() {
    let Some(pool) = test_pool().await else {
        return;
    };
    let f = setup_fixture(pool).await;
    let exp = NaiveDate::from_ymd_opt(2028, 1, 1).unwrap();
    seed_batch(&f, "LEG-1", "2", "100.0000", f.sup_a, exp, Utc::now()).await;

    // Transfer with two lines of the same variant (1 + 1), simulating legacy blank source_line_id.
    let (_, Json(trf)) = transfers_create(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Json(json!({
            "number": "TRF-LEG-AMB",
            "source_warehouse": f.wh_src.to_string(),
            "dest_warehouse": f.wh_dst.to_string(),
            "use_in_transit": true,
            "lines": [
                { "variant": f.var_id.to_string(), "qty": "1" },
                { "variant": f.var_id.to_string(), "qty": "1" },
            ],
        })),
    )
    .await
    .unwrap();
    let trf_id = Uuid::parse_str(trf["id"].as_str().unwrap()).unwrap();
    let _ = transfer_post(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Path(trf_id.to_string()),
        None,
    )
    .await
    .unwrap();
    // Wipe source_line_id to simulate legacy pre-03.4 in-transit batches.
    sqlx::query("UPDATE mise_stock_batches SET source_line_id='' WHERE source_doc_id=$1")
        .bind(trf_id.to_string())
        .execute(&f.state.pool)
        .await
        .unwrap();

    let err = transfer_receive(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Path(trf_id.to_string()),
        None,
    )
    .await
    .unwrap_err();
    match err {
        AppError::ConflictJson(v) => assert_eq!(v["code"], "ambiguous_transit_batches"),
        other => panic!("expected ConflictJson, got {other:?}"),
    }
}

async fn take_snap(f: &Fixture, wh_id: Uuid) -> serde_json::Value {
    let (_, Json(snap)) = counts_snapshot_create(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Json(json!({ "warehouse": wh_id.to_string() })),
    )
    .await
    .expect("capture snapshot");
    snap
}

#[tokio::test]
async fn stale_inventory_count_blocks_receipt_issue_missing_row_and_plus_minus() {
    let Some(pool) = test_pool().await else {
        return;
    };
    let f = setup_fixture(pool).await;

    // 0. Client bypass guards: missing snapshot_id, backdated counted_at, spoofed version all 400.
    assert!(matches!(
        counts_create(
            State(f.state.clone()),
            f.owner_headers.clone(),
            Json(json!({
                "warehouse": f.wh_src.to_string(),
                "lines": [{ "variant": f.var_id.to_string(), "counted_qty": "10" }],
            })),
        )
        .await,
        Err(AppError::BadRequest(_))
    ));
    let snap_guard = take_snap(&f, f.wh_src).await;
    assert!(matches!(
        counts_create(
            State(f.state.clone()),
            f.owner_headers.clone(),
            Json(json!({
                "warehouse": f.wh_src.to_string(),
                "snapshot_id": snap_guard["id"],
                "counted_at": "2020-01-01T10:00:00Z",
                "lines": [{ "variant": f.var_id.to_string(), "counted_qty": "10" }],
            })),
        )
        .await,
        Err(AppError::BadRequest(_))
    ));
    assert!(matches!(
        counts_create(
            State(f.state.clone()),
            f.owner_headers.clone(),
            Json(json!({
                "warehouse": f.wh_src.to_string(),
                "snapshot_id": snap_guard["id"],
                "lines": [{ "variant": f.var_id.to_string(), "counted_qty": "10", "baseline_movement_version": 99 }],
            })),
        )
        .await,
        Err(AppError::BadRequest(_))
    ));

    // 1. Missing balance row at snapshot time -> later receipt +10 must conflict.
    let (_, Json(c_empty)) = counts_create(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Json(json!({
            "warehouse": f.wh_src.to_string(),
            "snapshot_id": snap_guard["id"],
            "lines": [{ "variant": f.var_id.to_string(), "counted_qty": "0" }],
        })),
    )
    .await
    .unwrap();
    let c_empty_id = c_empty["id"].as_str().unwrap().to_string();
    let orig_counted_at = c_empty["counted_at"].as_str().unwrap().to_string();
    assert_eq!(c_empty["lines"][0]["system_qty"], "0.0000");
    assert_eq!(c_empty["lines"][0]["baseline_movement_version"], 0);

    let _ = direct_receive(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Json(json!({
            "warehouse": f.wh_src.to_string(),
            "variant": f.var_id.to_string(),
            "qty": "10",
            "unit_cost": "50.00",
        })),
    )
    .await
    .unwrap();

    let err = count_post(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Path(c_empty_id.clone()),
        None,
    )
    .await
    .unwrap_err();
    match err {
        AppError::ConflictJson(v) => {
            assert_eq!(v["code"], "stale_inventory_count");
            assert_eq!(v["action_required"], "recount");
        }
        other => panic!("expected ConflictJson, got {other:?}"),
    }
    // Original snapshot, counted_at, and author must stay untouched!
    let (sys_q, saved_at, author): (Decimal, DateTime<Utc>, Option<Uuid>) = sqlx::query_as(
        "SELECT l.system_qty, c.counted_at, c.created_by_id
         FROM mise_inventory_counts c JOIN mise_inventory_count_lines l ON l.inventory_count_id=c.id
         WHERE c.id=$1",
    )
    .bind(Uuid::parse_str(&c_empty_id).unwrap())
    .fetch_one(&f.state.pool)
    .await
    .unwrap();
    assert_eq!(q4(sys_q), q4("0".parse().unwrap()));
    assert_eq!(
        saved_at.timestamp_millis(),
        DateTime::parse_from_rfc3339(&orig_counted_at)
            .unwrap()
            .timestamp_millis()
    );
    assert_eq!(author, Some(f.owner_id));

    // 1b. Control example (03.5): 10:00 snapshot sees 10 -> 10:05 issue 2 (stock=8) -> 10:10 enter counted 10.
    // MUST return 409 stale_inventory_count and MUST NOT return the 2 sold units!
    let snap_10 = take_snap(&f, f.wh_src).await;
    let _ = direct_issue(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Json(json!({
            "warehouse": f.wh_src.to_string(),
            "variant": f.var_id.to_string(),
            "qty": "2",
        })),
    )
    .await
    .unwrap();
    let (_, Json(c_10_late)) = counts_create(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Json(json!({
            "warehouse": f.wh_src.to_string(),
            "snapshot_id": snap_10["id"],
            "lines": [{ "variant": f.var_id.to_string(), "counted_qty": "10" }],
        })),
    )
    .await
    .unwrap();
    assert_eq!(c_10_late["lines"][0]["system_qty"], "10.0000");
    assert!(matches!(
        count_post(
            State(f.state.clone()),
            f.owner_headers.clone(),
            Path(c_10_late["id"].as_str().unwrap().to_string()),
            None,
        )
        .await,
        Err(AppError::ConflictJson(ref v)) if v["code"] == "stale_inventory_count"
    ));
    let still_8: Decimal = sqlx::query_scalar(
        "SELECT on_hand_qty FROM mise_stock_balances WHERE location_id=$1 AND variant_id=$2",
    )
    .bind(f.loc_src_main)
    .bind(f.var_id)
    .fetch_one(&f.state.pool)
    .await
    .unwrap();
    assert_eq!(q4(still_8), q4("8".parse().unwrap()));
    // Re-receive 2 so remaining sub-tests start from 10.
    let _ = direct_receive(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Json(json!({
            "warehouse": f.wh_src.to_string(),
            "variant": f.var_id.to_string(),
            "qty": "2",
            "unit_cost": "50.00",
        })),
    )
    .await
    .unwrap();

    // 1c. Legacy draft without snapshot_id -> MUST reject with 409 legacy_draft_no_snapshot.
    sqlx::query("UPDATE mise_inventory_counts SET snapshot_id=NULL WHERE id=$1")
        .bind(Uuid::parse_str(&c_empty_id).unwrap())
        .execute(&f.state.pool)
        .await
        .unwrap();
    match count_post(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Path(c_empty_id),
        None,
    )
    .await
    .unwrap_err()
    {
        AppError::ConflictJson(v) => {
            assert_eq!(v["code"], "stale_inventory_count");
            assert_eq!(v["reason"], "legacy_draft_no_snapshot");
        }
        other => panic!("expected legacy_draft_no_snapshot, got {other:?}"),
    }

    // 2. +5 then -5 returns on_hand_qty to 10, but movement_version changed -> MUST still conflict!
    let snap_pm = take_snap(&f, f.wh_src).await;
    let (_, Json(c_pm)) = counts_create(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Json(json!({
            "warehouse": f.wh_src.to_string(),
            "snapshot_id": snap_pm["id"],
            "lines": [{ "variant": f.var_id.to_string(), "counted_qty": "9" }],
        })),
    )
    .await
    .unwrap();
    let _ = direct_receive(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Json(json!({
            "warehouse": f.wh_src.to_string(),
            "variant": f.var_id.to_string(),
            "qty": "5",
            "unit_cost": "50.00",
        })),
    )
    .await
    .unwrap();
    let _ = direct_issue(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Json(json!({
            "warehouse": f.wh_src.to_string(),
            "variant": f.var_id.to_string(),
            "qty": "5",
        })),
    )
    .await
    .unwrap();
    let cur_qty: Decimal = sqlx::query_scalar(
        "SELECT on_hand_qty FROM mise_stock_balances WHERE location_id=$1 AND variant_id=$2",
    )
    .bind(f.loc_src_main)
    .bind(f.var_id)
    .fetch_one(&f.state.pool)
    .await
    .unwrap();
    assert_eq!(q4(cur_qty), q4("10".parse().unwrap()));

    let err_pm = count_post(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Path(c_pm["id"].as_str().unwrap().to_string()),
        None,
    )
    .await
    .unwrap_err();
    match err_pm {
        AppError::ConflictJson(v) => assert_eq!(v["code"], "stale_inventory_count"),
        other => panic!("expected ConflictJson after +5/-5, got {other:?}"),
    }

    // 2b. Multi-line count where only 1 line changed -> ZERO lines posted!
    let v2_id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_product_variants (id, created_at, updated_at, organization_id, company_id, product_id, name, sku, is_default, is_archived, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,'Second','MULTI-2',false,false,true)",
    )
    .bind(v2_id)
    .bind(now)
    .bind(f.org_id)
    .bind(f.comp_id)
    .bind(f.prod_id)
    .execute(&f.state.pool)
    .await
    .unwrap();
    let _ = direct_receive(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Json(json!({
            "warehouse": f.wh_src.to_string(),
            "variant": v2_id.to_string(),
            "qty": "6",
            "unit_cost": "20.00",
        })),
    )
    .await
    .unwrap();
    let snap_multi = take_snap(&f, f.wh_src).await;
    let (_, Json(c_multi)) = counts_create(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Json(json!({
            "warehouse": f.wh_src.to_string(),
            "snapshot_id": snap_multi["id"],
            "lines": [
                { "variant": f.var_id.to_string(), "counted_qty": "7" },
                { "variant": v2_id.to_string(), "counted_qty": "6" },
            ],
        })),
    )
    .await
    .unwrap();
    // Move only v2_id by 1 unit -> whole document MUST abort without touching f.var_id!
    let _ = direct_issue(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Json(json!({
            "warehouse": f.wh_src.to_string(),
            "variant": v2_id.to_string(),
            "qty": "1",
        })),
    )
    .await
    .unwrap();
    assert!(matches!(
        count_post(
            State(f.state.clone()),
            f.owner_headers.clone(),
            Path(c_multi["id"].as_str().unwrap().to_string()),
            None,
        )
        .await,
        Err(AppError::ConflictJson(ref v)) if v["code"] == "stale_inventory_count" && v["conflicts"].as_array().unwrap().len() == 1
    ));
    let v1_unchanged: Decimal = sqlx::query_scalar(
        "SELECT on_hand_qty FROM mise_stock_balances WHERE location_id=$1 AND variant_id=$2",
    )
    .bind(f.loc_src_main)
    .bind(f.var_id)
    .fetch_one(&f.state.pool)
    .await
    .unwrap();
    assert_eq!(q4(v1_unchanged), q4("10".parse().unwrap()));

    // 3. Overlapping counts posted concurrently: exactly 1 succeeds, 1 conflicts.
    let snap_c1 = take_snap(&f, f.wh_src).await;
    let snap_c2 = take_snap(&f, f.wh_src).await;
    let (_, Json(c1)) = counts_create(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Json(json!({
            "warehouse": f.wh_src.to_string(),
            "snapshot_id": snap_c1["id"],
            "lines": [{ "variant": f.var_id.to_string(), "counted_qty": "8" }],
        })),
    )
    .await
    .unwrap();
    let (_, Json(c2)) = counts_create(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Json(json!({
            "warehouse": f.wh_src.to_string(),
            "snapshot_id": snap_c2["id"],
            "lines": [{ "variant": f.var_id.to_string(), "counted_qty": "12" }],
        })),
    )
    .await
    .unwrap();
    let (p1, p2) = tokio::join!(
        count_post(
            State(f.state.clone()),
            f.owner_headers.clone(),
            Path(c1["id"].as_str().unwrap().to_string()),
            None,
        ),
        count_post(
            State(f.state.clone()),
            f.owner_headers.clone(),
            Path(c2["id"].as_str().unwrap().to_string()),
            None,
        )
    );
    let ok_cnt = [p1.is_ok(), p2.is_ok()].into_iter().filter(|b| *b).count();
    let conflict_cnt = [p1, p2]
        .into_iter()
        .filter(|r| matches!(r, Err(AppError::ConflictJson(_))))
        .count();
    assert_eq!(ok_cnt, 1);
    assert_eq!(conflict_cnt, 1);
}

#[tokio::test]
async fn transactional_audit_rolls_back_inventory_and_checks_permissions() {
    let Some(pool) = test_pool().await else {
        return;
    };
    let f = setup_fixture(pool.clone()).await;
    let exp = NaiveDate::from_ymd_opt(2028, 1, 1).unwrap();
    seed_batch(&f, "AUD-1", "5", "40.0000", f.sup_a, exp, Utc::now()).await;

    let snap_aud = take_snap(&f, f.wh_src).await;
    let (_, Json(cnt)) = counts_create(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Json(json!({
            "warehouse": f.wh_src.to_string(),
            "snapshot_id": snap_aud["id"],
            "lines": [{ "variant": f.var_id.to_string(), "counted_qty": "3" }],
        })),
    )
    .await
    .unwrap();
    let cnt_id = cnt["id"].as_str().unwrap().to_string();

    // Unique per-test failing trigger scoped strictly to this count resource_id!
    let fn_name = format!("fail_audit_{}", &Uuid::new_v4().simple().to_string()[..8]);
    let trg_name = format!("trg_{fn_name}");
    sqlx::query::<Postgres>(&format!(
        "CREATE FUNCTION {fn_name}() RETURNS trigger AS $$
         BEGIN
             IF NEW.action = 'inventory.count_posted' AND NEW.resource_id = '{cnt_id}' THEN
                 RAISE EXCEPTION 'artificial audit failure';
             END IF;
             RETURN NEW;
         END;
         $$ LANGUAGE plpgsql;"
    ))
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query::<Postgres>(&format!(
        "CREATE TRIGGER {trg_name} BEFORE INSERT ON mise_audit_logs FOR EACH ROW EXECUTE FUNCTION {fn_name}();"
    ))
    .execute(&pool)
    .await
    .unwrap();

    let res = count_post(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Path(cnt_id.clone()),
        None,
    )
    .await;
    assert!(res.is_err(), "audit failure must fail count_post");

    // Verify full rollback: balance still 5, count still draft, zero count_loss movement.
    let qty_after_fail: Decimal = sqlx::query_scalar(
        "SELECT on_hand_qty FROM mise_stock_balances WHERE location_id=$1 AND variant_id=$2",
    )
    .bind(f.loc_src_main)
    .bind(f.var_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(q4(qty_after_fail), q4("5".parse().unwrap()));
    let status_after_fail: String =
        sqlx::query_scalar("SELECT status FROM mise_inventory_counts WHERE id=$1")
            .bind(Uuid::parse_str(&cnt_id).unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(status_after_fail, "draft");

    // Drop trigger; retry must succeed and persist audit event atomically.
    sqlx::query::<Postgres>(&format!("DROP TRIGGER {trg_name} ON mise_audit_logs"))
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query::<Postgres>(&format!("DROP FUNCTION {fn_name}()"))
        .execute(&pool)
        .await
        .unwrap();

    let Json(posted) = count_post(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Path(cnt_id.clone()),
        None,
    )
    .await
    .expect("retry after audit restored");
    assert_eq!(posted["status"], "posted");

    // Owner with audit.view sees events in branch_1, sees empty list in branch_2.
    let Json(b1_logs) = audit_logs_handler(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Query(AuditQuery {
            organization_id: None,
            branch_id: Some(f.branch_1.to_string()),
            action: Some("inventory.count_posted".into()),
            limit: Some(10),
        }),
    )
    .await
    .unwrap();
    assert_eq!(b1_logs.len(), 1);
    assert_eq!(b1_logs[0].resource_id, cnt_id);

    let Json(b2_logs) = audit_logs_handler(
        State(f.state.clone()),
        f.owner_headers.clone(),
        Query(AuditQuery {
            organization_id: None,
            branch_id: Some(f.branch_2.to_string()),
            action: None,
            limit: Some(10),
        }),
    )
    .await
    .unwrap();
    assert!(b2_logs.is_empty());

    // Cashier without audit.view gets 403 Forbidden.
    let err = audit_logs_handler(
        State(f.state.clone()),
        f.cashier_headers.clone(),
        Query(AuditQuery {
            organization_id: None,
            branch_id: Some(f.branch_1.to_string()),
            action: None,
            limit: Some(10),
        }),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, AppError::Forbidden(_)));
}
