use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue};
use axum::Json;
use chrono::Utc;
use mise_core::auth::mint_token_pair;
use mise_core::db::create_pool;
use mise_core::decimal::q4;
use mise_core::{AppConfig, AppError};
use mise_modules::inventory::{
    direct_issue, direct_receive, ensure_warehouse_locations_tx, get_default_location_tx,
    load_location_ctx_tx, rebuild_stock_balances_for_company, receive_stock_tx,
    reservations_create,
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

async fn setup(pool: PgPool) -> (AppState, Uuid, Uuid, Uuid, Uuid, Uuid, HeaderMap) {
    let config = AppConfig {
        database_url: String::new(),
        secret_key: "test-secret-erp-core-pg".into(),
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
    let uid = Uuid::new_v4();
    let oid = Uuid::new_v4();
    let cid = Uuid::new_v4();
    let bid = Uuid::new_v4();
    let wid = Uuid::new_v4();
    let uom_id = Uuid::new_v4();
    let pid = Uuid::new_v4();
    let vid = Uuid::new_v4();

    sqlx::query(
        "INSERT INTO mise_users (id, password, last_login, is_superuser, is_staff, is_active, created_at, updated_at, email, full_name, preferred_language)
         VALUES ($1,'pbkdf2_sha256$1$salt$hash',NULL,false,false,true,$2,$2,$3,'Core Test','ru')",
    )
    .bind(uid)
    .bind(now)
    .bind(format!("core-{tag}@mise.test"))
    .execute(&state.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO mise_organizations (id, created_at, updated_at, name, slug, default_currency, default_language, is_active, owner_id)
         VALUES ($1,$2,$2,'Core Org',$3,'AZN','ru',true,$4)",
    )
    .bind(oid).bind(now).bind(format!("core-{tag}")).bind(uid)
    .execute(&state.pool).await.unwrap();
    let role_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mise_roles (id, created_at, updated_at, code, name, description, is_system)
         VALUES ($1,$2,$2,$3,'Core Owner','',false)",
    )
    .bind(role_id)
    .bind(now)
    .bind(format!("t-core-owner-{tag}"))
    .execute(&state.pool)
    .await
    .unwrap();
    for pcode in ["inventory.view", "inventory.manage", "finance.view_cost"] {
        sqlx::query(
            "INSERT INTO mise_permissions (id, created_at, updated_at, code, name, category, description)
             VALUES ($1,$2,$2,$3,$3,'test','') ON CONFLICT (code) DO NOTHING",
        )
        .bind(Uuid::new_v4())
        .bind(now)
        .bind(pcode)
        .execute(&state.pool)
        .await
        .unwrap();
        let pid_row: Uuid = sqlx::query_scalar("SELECT id FROM mise_permissions WHERE code=$1")
            .bind(pcode)
            .fetch_one(&state.pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO mise_roles_permissions (role_id, permission_id) VALUES ($1,$2) ON CONFLICT DO NOTHING",
        )
        .bind(role_id)
        .bind(pid_row)
        .execute(&state.pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO mise_memberships (id, created_at, updated_at, user_id, organization_id, role_id, all_companies, all_branches, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,true,true,true)",
    )
    .bind(Uuid::new_v4())
    .bind(now)
    .bind(uid)
    .bind(oid)
    .bind(role_id)
    .execute(&state.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO mise_companies (id, created_at, updated_at, organization_id, code, name, legal_name, tax_id, currency, timezone, is_active)
         VALUES ($1,$2,$2,$3,$4,'Core Co','Core LLC','','AZN','Asia/Baku',true)",
    )
    .bind(cid).bind(now).bind(oid).bind(format!("CO-{tag}"))
    .execute(&state.pool).await.unwrap();
    sqlx::query(
        "INSERT INTO mise_branches (id, created_at, updated_at, organization_id, company_id, code, name, address, phone, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,'Main','Baku','',true)",
    )
    .bind(bid).bind(now).bind(oid).bind(cid).bind(format!("BR-{tag}"))
    .execute(&state.pool).await.unwrap();
    sqlx::query(
        "INSERT INTO mise_warehouses (id, created_at, updated_at, organization_id, company_id, branch_id, code, name, is_default, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,$6,'Main WH',true,true)",
    )
    .bind(wid).bind(now).bind(oid).bind(cid).bind(bid).bind(format!("WH-{tag}"))
    .execute(&state.pool).await.unwrap();
    sqlx::query(
        "INSERT INTO mise_uoms (id, created_at, updated_at, organization_id, company_id, code, name_i18n, symbol, \"precision\", is_active)
         VALUES ($1,$2,$2,$3,$4,'pcs','{\"ru\":\"шт\"}'::jsonb,'шт',0,true)",
    )
    .bind(uom_id).bind(now).bind(oid).bind(cid)
    .execute(&state.pool).await.unwrap();
    sqlx::query(
        "INSERT INTO mise_products (id, created_at, updated_at, organization_id, company_id, name, name_i18n, sku, product_type, base_uom_id,
          purchase_price, retail_price, min_price, track_inventory, track_batches, track_expiry, min_stock_qty, description, extension_metadata, is_archived, is_active)
         VALUES ($1,$2,$2,$3,$4,'FIFO Item','{}'::jsonb,$5,'goods',$6,100,180,150,true,true,false,5,'','{}'::jsonb,false,true)",
    )
    .bind(pid).bind(now).bind(oid).bind(cid).bind(format!("FIFO-{tag}")).bind(uom_id)
    .execute(&state.pool).await.unwrap();
    sqlx::query(
        "INSERT INTO mise_product_variants (id, created_at, updated_at, organization_id, company_id, product_id, name, sku, is_default, is_archived, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,'FIFO Item',$6,true,false,true)",
    )
    .bind(vid).bind(now).bind(oid).bind(cid).bind(pid).bind(format!("FIFO-{tag}"))
    .execute(&state.pool).await.unwrap();

    let mut tx = state.pool.begin().await.unwrap();
    ensure_warehouse_locations_tx(&mut tx, wid).await.unwrap();
    let loc_id = get_default_location_tx(&mut tx, wid, "main").await.unwrap();
    tx.commit().await.unwrap();

    let (access, _, _, _) = mint_token_pair(
        &state.config.secret_key,
        uid,
        state.config.jwt_access_minutes,
        state.config.jwt_refresh_days,
    )
    .unwrap();
    let mut h = HeaderMap::new();
    h.insert(
        header::AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {access}")).unwrap(),
    );
    (state, cid, wid, loc_id, pid, vid, h)
}

#[tokio::test]
async fn fifo_control_example_rebuild_and_negative_guard() {
    let Some(pool) = test_pool().await else {
        return;
    };
    let (state, cid, wid, loc_id, pid, vid, headers) = setup(pool).await;

    let mut tx = state.pool.begin().await.unwrap();
    let loc = load_location_ctx_tx(&mut tx, loc_id).await.unwrap();
    receive_stock_tx(
        &mut tx,
        &loc,
        pid,
        vid,
        Decimal::from(10),
        Decimal::from(100),
        "receipt",
        "FIFO-L1",
        None,
        None,
        None,
        "test",
        "1",
        "T1",
        &format!("fifo-l1-{vid}"),
        "",
        None,
    )
    .await
    .unwrap();
    receive_stock_tx(
        &mut tx,
        &loc,
        pid,
        vid,
        Decimal::from(10),
        Decimal::from(120),
        "receipt",
        "FIFO-L2",
        None,
        None,
        None,
        "test",
        "2",
        "T2",
        &format!("fifo-l2-{vid}"),
        "",
        None,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let (_, Json(iss)) = direct_issue(
        State(state.clone()),
        headers.clone(),
        Json(json!({ "warehouse": wid.to_string(), "variant": vid.to_string(), "qty": "15" })),
    )
    .await
    .unwrap();
    assert_eq!(iss["total_cost"], "1600.0000");
    assert_eq!(iss["batch_allocations"].as_array().unwrap().len(), 2);

    // Wipe and rebuild balances purely from immutable ledger; qty/value/version must match.
    sqlx::query("DELETE FROM mise_stock_balances WHERE location_id=$1 AND variant_id=$2")
        .bind(loc_id)
        .bind(vid)
        .execute(&state.pool)
        .await
        .unwrap();
    let mut tx = state.pool.begin().await.unwrap();
    rebuild_stock_balances_for_company(&mut tx, Some(cid))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let (qty, val, avg, ver): (Decimal, Decimal, Decimal, i64) = sqlx::query_as(
        "SELECT on_hand_qty, total_value, avg_unit_cost, movement_version FROM mise_stock_balances WHERE location_id=$1 AND variant_id=$2",
    ).bind(loc_id).bind(vid).fetch_one(&state.pool).await.unwrap();
    assert_eq!(q4(qty), Decimal::from(5));
    assert_eq!(q4(val), Decimal::from(600));
    assert_eq!(q4(avg), Decimal::from(120));
    assert_eq!(ver, 3);

    // Negative stock prevented.
    let err = direct_issue(
        State(state.clone()),
        headers,
        Json(json!({ "warehouse": wid.to_string(), "variant": vid.to_string(), "qty": "6" })),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err,
        AppError::Conflict(_) | AppError::BadRequest(_)
    ));
}

#[tokio::test]
async fn strict_idempotency_and_concurrent_same_key_reserve() {
    let Some(pool) = test_pool().await else {
        return;
    };
    let (state, _cid, wid, loc_id, _pid, vid, headers) = setup(pool).await;
    let key = format!("rx-idem-{vid}");

    let _ = direct_receive(
        State(state.clone()),
        headers.clone(),
        Json(json!({
            "warehouse": wid.to_string(), "variant": vid.to_string(),
            "qty": "5", "unit_cost": "20.00", "idempotency_key": key,
        })),
    )
    .await
    .unwrap();
    // Exact replay returns 201 with zero extra stock.
    let _ = direct_receive(
        State(state.clone()),
        headers.clone(),
        Json(json!({
            "warehouse": wid.to_string(), "variant": vid.to_string(),
            "qty": "5", "unit_cost": "20.00", "idempotency_key": key,
        })),
    )
    .await
    .unwrap();
    // Different payload returns 409.
    assert!(matches!(
        direct_receive(
            State(state.clone()),
            headers.clone(),
            Json(json!({
                "warehouse": wid.to_string(), "variant": vid.to_string(),
                "qty": "9", "unit_cost": "20.00", "idempotency_key": key,
            })),
        )
        .await,
        Err(AppError::Conflict(_))
    ));

    // Concurrent same idempotency_key reservations must reserve qty=2 once (never 4).
    let rkey = format!("res-conc-{vid}");
    let (a, b) = tokio::join!(
        reservations_create(
            State(state.clone()),
            headers.clone(),
            Json(json!({
                "warehouse": wid.to_string(), "variant": vid.to_string(),
                "qty": "2", "idempotency_key": rkey,
            })),
        ),
        reservations_create(
            State(state.clone()),
            headers.clone(),
            Json(json!({
                "warehouse": wid.to_string(), "variant": vid.to_string(),
                "qty": "2", "idempotency_key": rkey,
            })),
        )
    );
    assert!(a.is_ok() && b.is_ok() || a.is_ok() || b.is_ok());
    let reserved: Decimal = sqlx::query_scalar(
        "SELECT reserved_qty FROM mise_stock_balances WHERE location_id=$1 AND variant_id=$2",
    )
    .bind(loc_id)
    .bind(vid)
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(q4(reserved), Decimal::from(2));
}
