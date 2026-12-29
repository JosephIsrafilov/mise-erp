//! Sprint 05: Restaurant / Döner Fast-Casual module.
//!
//! Includes: dining zones & tables (with live status), modifiers (price + ingredient delta),
//! versioned recipes (BOM), skewer yield/shrinkage cycle on top of Rust FIFO ledger,
//! order lifecycle (`open -> in_kitchen -> ready -> partially_paid -> closed`),
//! split check settlement into standard Sprint 04 `mise_pos_sales`, KDS (zero price/cost exposure),
//! void-after-prep manager override governance, and graceful BOM shortfall logging.

use std::collections::{BTreeMap, HashMap};

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use chrono::{DateTime, NaiveDate, Utc};
use mise_core::audit::record_audit_event_tx;
use mise_core::auth::AuthUser;
use mise_core::decimal::{fmt2, fmt4, parse_decimal_field, q2, q4, ZERO};
use mise_core::rbac::user_has_permission;
use mise_core::tenancy::{assert_branch_access, parse_uuid_param};
use mise_core::{AppError, AppResult};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::inventory::{
    gen_doc_number, get_default_location_tx, issue_stock_fifo_tx, load_location_ctx_tx,
    receive_stock_with_source_tx,
};
use crate::pos::{
    can_view_cost, is_unique_violation, opt_str, parse_money_ge0, parse_qty_gt0,
    require_branch_perm,
};
use crate::state::AppState;
use crate::terminal_auth::verify_manager_override_token;

#[derive(Debug, Deserialize)]
pub struct BranchQuery {
    pub branch_id: Option<String>,
    pub status: Option<String>,
    pub station: Option<String>,
}

async fn branch_business_day(pool: &PgPool, branch_id: Uuid) -> AppResult<(NaiveDate, String)> {
    let tz: String = sqlx::query_scalar(
        "SELECT c.timezone FROM mise_branches b JOIN mise_companies c ON c.id = b.company_id WHERE b.id = $1",
    )
    .bind(branch_id)
    .fetch_one(pool)
    .await?;
    let day: NaiveDate = sqlx::query_scalar("SELECT (now() AT TIME ZONE $1)::date")
        .bind(&tz)
        .fetch_one(pool)
        .await?;
    Ok((day, tz))
}

async fn allow_recipe_shortfall_tx(
    tx: &mut Transaction<'_, Postgres>,
    branch_id: Uuid,
) -> AppResult<bool> {
    let row: Option<(String, Value)> = sqlx::query_as(
        "SELECT mode, feature_flags FROM mise_business_profiles WHERE branch_id = $1 LIMIT 1",
    )
    .bind(branch_id)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(match row {
        Some((mode, flags)) => flags
            .get("allow_recipe_shortfall")
            .and_then(|v| v.as_bool())
            .unwrap_or(mode == "restaurant" || mode == "hybrid"),
        None => true,
    })
}

async fn require_recipe_perm(
    state: &AppState,
    user: &AuthUser,
    branch_id: Uuid,
) -> AppResult<mise_core::tenancy::BranchScope> {
    let scope = assert_branch_access(&state.pool, user, branch_id).await?;
    let ok = user_has_permission(
        &state.pool,
        user.id,
        "recipes.manage",
        Some(scope.organization_id),
        Some(branch_id),
    )
    .await?
        || user_has_permission(
            &state.pool,
            user.id,
            "branch.manage",
            Some(scope.organization_id),
            Some(branch_id),
        )
        .await?;
    if !ok {
        return Err(AppError::Forbidden(
            "Permission 'recipes.manage' or 'branch.manage' is required.".into(),
        ));
    }
    Ok(scope)
}

async fn require_kitchen_manage_perm(
    state: &AppState,
    user: &AuthUser,
    branch_id: Uuid,
) -> AppResult<mise_core::tenancy::BranchScope> {
    let scope = assert_branch_access(&state.pool, user, branch_id).await?;
    let ok = user_has_permission(
        &state.pool,
        user.id,
        "kitchen.manage",
        Some(scope.organization_id),
        Some(branch_id),
    )
    .await?
        || user_has_permission(
            &state.pool,
            user.id,
            "inventory.manage",
            Some(scope.organization_id),
            Some(branch_id),
        )
        .await?;
    if !ok {
        return Err(AppError::Forbidden(
            "Permission 'kitchen.manage' or 'inventory.manage' is required.".into(),
        ));
    }
    Ok(scope)
}

async fn require_kitchen_view_perm(
    state: &AppState,
    user: &AuthUser,
    branch_id: Uuid,
) -> AppResult<mise_core::tenancy::BranchScope> {
    let scope = assert_branch_access(&state.pool, user, branch_id).await?;
    let ok = user_has_permission(
        &state.pool,
        user.id,
        "kitchen.view",
        Some(scope.organization_id),
        Some(branch_id),
    )
    .await?
        || user_has_permission(
            &state.pool,
            user.id,
            "kitchen.manage",
            Some(scope.organization_id),
            Some(branch_id),
        )
        .await?
        || user_has_permission(
            &state.pool,
            user.id,
            "tables.manage",
            Some(scope.organization_id),
            Some(branch_id),
        )
        .await?;
    if !ok {
        return Err(AppError::Forbidden(
            "Permission 'kitchen.view' is required.".into(),
        ));
    }
    Ok(scope)
}

// ---------- Dining Zones & Tables ----------

pub async fn tables_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BranchQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(q.branch_id.as_deref().unwrap_or(""), "branch_id")?;
    let scope = assert_branch_access(&state.pool, &user, branch_id).await?;
    let can_view = user_has_permission(
        &state.pool,
        user.id,
        "pos.sell",
        Some(scope.organization_id),
        Some(branch_id),
    )
    .await?
        || user_has_permission(
            &state.pool,
            user.id,
            "tables.manage",
            Some(scope.organization_id),
            Some(branch_id),
        )
        .await?
        || user_has_permission(
            &state.pool,
            user.id,
            "branch.view",
            Some(scope.organization_id),
            Some(branch_id),
        )
        .await?;
    if !can_view {
        return Err(AppError::Forbidden("No access to branch tables.".into()));
    }

    #[derive(sqlx::FromRow)]
    struct ZoneRow {
        id: Uuid,
        code: String,
        name: String,
        sort_order: i32,
    }
    let zones: Vec<ZoneRow> = sqlx::query_as(
        "SELECT id, code, name, sort_order FROM mise_dining_zones
         WHERE branch_id=$1 AND is_active=true ORDER BY sort_order ASC, name ASC",
    )
    .bind(branch_id)
    .fetch_all(&state.pool)
    .await?;

    #[derive(sqlx::FromRow)]
    struct TableRow {
        id: Uuid,
        zone_id: Uuid,
        code: String,
        name: String,
        seats_count: i32,
        pos_x: i32,
        pos_y: i32,
        shape: String,
        order_id: Option<Uuid>,
        order_number: Option<String>,
        order_status: Option<String>,
        waiter_name: Option<String>,
        guests_count: Option<i32>,
        opened_at: Option<DateTime<Utc>>,
        open_total: Option<Decimal>,
        ready_lines: Option<i64>,
        queued_lines: Option<i64>,
    }
    let tables: Vec<TableRow> = sqlx::query_as(
        "SELECT t.id, t.zone_id, t.code, t.name, t.seats_count, t.pos_x, t.pos_y, t.shape,
                o.id AS order_id, o.number AS order_number, o.status AS order_status,
                u.full_name AS waiter_name, o.guests_count, o.opened_at,
                (SELECT COALESCE(SUM(l.line_total * (l.qty - l.settled_qty) / l.qty), 0)::numeric(18,4)
                 FROM mise_restaurant_order_lines l
                 WHERE l.order_id = o.id AND l.kds_status <> 'voided') AS open_total,
                (SELECT COUNT(*)::bigint FROM mise_restaurant_order_lines l
                 WHERE l.order_id = o.id AND l.kds_status = 'ready') AS ready_lines,
                (SELECT COUNT(*)::bigint FROM mise_restaurant_order_lines l
                 WHERE l.order_id = o.id AND l.kds_status IN ('queued', 'preparing')) AS queued_lines
         FROM mise_dining_tables t
         LEFT JOIN LATERAL (
             SELECT * FROM mise_restaurant_orders ro
             WHERE ro.table_id = t.id AND ro.status NOT IN ('closed', 'cancelled')
             ORDER BY ro.opened_at DESC LIMIT 1
         ) o ON true
         LEFT JOIN mise_users u ON u.id = o.waiter_id
         WHERE t.branch_id=$1 AND t.is_active=true
         ORDER BY t.sort_order ASC, t.code ASC",
    )
    .bind(branch_id)
    .fetch_all(&state.pool)
    .await?;

    let now = Utc::now();
    let mut by_zone: HashMap<Uuid, Vec<Value>> = HashMap::new();
    for t in tables {
        let elapsed_min = t.opened_at.map(|d| (now - d).num_minutes().max(0));
        let visual_status = if t.order_id.is_none() {
            "free"
        } else if t.ready_lines.unwrap_or(0) > 0 {
            "ready"
        } else if t.queued_lines.unwrap_or(0) > 0 {
            "cooking"
        } else {
            "open"
        };
        by_zone.entry(t.zone_id).or_default().push(json!({
            "id": t.id,
            "zone_id": t.zone_id,
            "code": t.code,
            "name": t.name,
            "seats_count": t.seats_count,
            "pos_x": t.pos_x,
            "pos_y": t.pos_y,
            "shape": t.shape,
            "visual_status": visual_status,
            "open_order_id": t.order_id,
            "order_number": t.order_number,
            "order_status": t.order_status,
            "waiter_name": t.waiter_name,
            "guests_count": t.guests_count,
            "opened_at": t.opened_at.map(|d| d.to_rfc3339()),
            "elapsed_minutes": elapsed_min,
            "open_total": t.open_total.map(|v| fmt2(q2(v))),
            "ready_lines_count": t.ready_lines.unwrap_or(0),
            "queued_lines_count": t.queued_lines.unwrap_or(0),
        }));
    }

    let zone_dtos: Vec<Value> = zones
        .into_iter()
        .map(|z| {
            let tbls = by_zone.remove(&z.id).unwrap_or_default();
            json!({
                "id": z.id,
                "code": z.code,
                "name": z.name,
                "sort_order": z.sort_order,
                "tables": tbls,
            })
        })
        .collect();

    Ok(Json(json!({ "branch_id": branch_id, "zones": zone_dtos })))
}

pub async fn zones_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(&opt_str(&body, "branch_id"), "branch_id")?;
    let scope = require_recipe_perm(&state, &user, branch_id).await?;
    let code = opt_str(&body, "code").to_ascii_uppercase();
    let name = opt_str(&body, "name");
    if code.is_empty() || name.is_empty() {
        return Err(AppError::BadRequest("code and name are required.".into()));
    }
    let sort_order = body.get("sort_order").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mise_dining_zones (id, organization_id, company_id, branch_id, code, name, sort_order)
         VALUES ($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(id)
    .bind(scope.organization_id)
    .bind(scope.company_id)
    .bind(branch_id)
    .bind(&code)
    .bind(&name)
    .bind(sort_order)
    .execute(&state.pool)
    .await
    .map_err(|e| AppError::from_sqlx_with_conflict(e, "Zone code already exists in branch."))?;
    Ok((
        StatusCode::CREATED,
        Json(
            json!({ "id": id, "branch_id": branch_id, "code": code, "name": name, "sort_order": sort_order }),
        ),
    ))
}

pub async fn tables_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(&opt_str(&body, "branch_id"), "branch_id")?;
    let zone_id = parse_uuid_param(&opt_str(&body, "zone_id"), "zone_id")?;
    let scope = require_recipe_perm(&state, &user, branch_id).await?;
    let code = opt_str(&body, "code").to_ascii_uppercase();
    let name = opt_str(&body, "name");
    if code.is_empty() || name.is_empty() {
        return Err(AppError::BadRequest("code and name are required.".into()));
    }
    let seats = body
        .get("seats_count")
        .and_then(|v| v.as_i64())
        .unwrap_or(4)
        .max(1) as i32;
    let shape = {
        let s = opt_str(&body, "shape");
        match s.as_str() {
            "square" | "round" | "rect" => s,
            _ => "square".to_string(),
        }
    };
    let pos_x = body.get("pos_x").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    let pos_y = body.get("pos_y").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mise_dining_tables
         (id, organization_id, company_id, branch_id, zone_id, code, name, seats_count, pos_x, pos_y, shape)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
    )
    .bind(id)
    .bind(scope.organization_id)
    .bind(scope.company_id)
    .bind(branch_id)
    .bind(zone_id)
    .bind(&code)
    .bind(&name)
    .bind(seats)
    .bind(pos_x)
    .bind(pos_y)
    .bind(&shape)
    .execute(&state.pool)
    .await
    .map_err(|e| AppError::from_sqlx_with_conflict(e, "Table code already exists in branch."))?;
    Ok((
        StatusCode::CREATED,
        Json(
            json!({ "id": id, "branch_id": branch_id, "zone_id": zone_id, "code": code, "name": name, "seats_count": seats, "shape": shape }),
        ),
    ))
}

// ---------- Modifier Groups ----------

pub async fn modifier_groups_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BranchQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(q.branch_id.as_deref().unwrap_or(""), "branch_id")?;
    let scope = assert_branch_access(&state.pool, &user, branch_id).await?;
    #[derive(sqlx::FromRow)]
    struct GRow {
        id: Uuid,
        code: String,
        name_i18n: Value,
        selection_mode: String,
        min_select: i32,
        max_select: i32,
    }
    let groups: Vec<GRow> = sqlx::query_as(
        "SELECT id, code, name_i18n, selection_mode, min_select, max_select
         FROM mise_modifier_groups WHERE company_id=$1 AND is_active=true ORDER BY sort_order ASC, code ASC",
    )
    .bind(scope.company_id)
    .fetch_all(&state.pool)
    .await?;
    let mut out = Vec::with_capacity(groups.len());
    for g in groups {
        #[derive(sqlx::FromRow)]
        struct MRow {
            id: Uuid,
            code: String,
            name_i18n: Value,
            price_delta: Decimal,
            ingredient_variant_id: Option<Uuid>,
            ingredient_qty_delta: Decimal,
            is_default: bool,
        }
        let mods: Vec<MRow> = sqlx::query_as(
            "SELECT id, code, name_i18n, price_delta, ingredient_variant_id, ingredient_qty_delta, is_default
             FROM mise_modifiers WHERE group_id=$1 AND is_active=true ORDER BY sort_order ASC, code ASC",
        )
        .bind(g.id)
        .fetch_all(&state.pool)
        .await?;
        out.push(json!({
            "id": g.id,
            "code": g.code,
            "name_i18n": g.name_i18n,
            "selection_mode": g.selection_mode,
            "min_select": g.min_select,
            "max_select": g.max_select,
            "modifiers": mods.into_iter().map(|m| json!({
                "id": m.id,
                "code": m.code,
                "name_i18n": m.name_i18n,
                "price_delta": fmt2(m.price_delta),
                "ingredient_variant_id": m.ingredient_variant_id,
                "ingredient_qty_delta": fmt4(m.ingredient_qty_delta),
                "is_default": m.is_default,
            })).collect::<Vec<_>>(),
        }));
    }
    Ok(Json(Value::Array(out)))
}

// ---------- Versioned Recipes (BOM) ----------

pub async fn recipes_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BranchQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(q.branch_id.as_deref().unwrap_or(""), "branch_id")?;
    let scope = assert_branch_access(&state.pool, &user, branch_id).await?;
    let include_cost = can_view_cost(&state, user.id, &scope).await?;

    let wh_id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM mise_warehouses WHERE branch_id=$1 AND is_active=true ORDER BY is_default DESC LIMIT 1",
    )
    .bind(branch_id)
    .fetch_optional(&state.pool)
    .await?;
    let main_loc: Option<Uuid> = if let Some(wid) = wh_id {
        sqlx::query_scalar(
            "SELECT id FROM mise_stock_locations WHERE warehouse_id=$1 AND location_type='main' AND is_active=true ORDER BY is_default DESC LIMIT 1",
        )
        .bind(wid)
        .fetch_optional(&state.pool)
        .await?
    } else {
        None
    };

    #[derive(sqlx::FromRow)]
    struct RRow {
        id: Uuid,
        product_id: Uuid,
        product_name: String,
        variant_id: Option<Uuid>,
        retail_price: Decimal,
        version: i32,
        output_qty: Decimal,
        prep_station: String,
        prep_time_sec: i32,
        notes: String,
    }
    let recs: Vec<RRow> = sqlx::query_as(
        "SELECT r.id, r.product_id, p.name AS product_name, r.variant_id, p.retail_price,
                r.version, r.output_qty, r.prep_station, r.prep_time_sec, r.notes
         FROM mise_recipes r
         JOIN mise_products p ON p.id = r.product_id
         WHERE r.company_id=$1 AND r.is_active=true
         ORDER BY p.name ASC, r.version DESC",
    )
    .bind(scope.company_id)
    .fetch_all(&state.pool)
    .await?;

    let mut out = Vec::with_capacity(recs.len());
    for r in recs {
        #[derive(sqlx::FromRow)]
        struct LRow {
            id: Uuid,
            ingredient_variant_id: Uuid,
            ingredient_name: String,
            ingredient_sku: String,
            uom_symbol: String,
            qty: Decimal,
            applies_on_order_type: Option<String>,
            est_unit_cost: Decimal,
        }
        let lines: Vec<LRow> = sqlx::query_as(
            "SELECT rl.id, rl.ingredient_variant_id, ip.name AS ingredient_name, iv.sku AS ingredient_sku,
                    u.symbol AS uom_symbol, rl.qty, rl.applies_on_order_type,
                    COALESCE(NULLIF(sb.avg_unit_cost, 0), iv.purchase_price, ip.purchase_price, 0)::numeric(18,4) AS est_unit_cost
             FROM mise_recipe_lines rl
             JOIN mise_product_variants iv ON iv.id = rl.ingredient_variant_id
             JOIN mise_products ip ON ip.id = iv.product_id
             JOIN mise_uoms u ON u.id = ip.base_uom_id
             LEFT JOIN mise_stock_balances sb ON sb.variant_id = rl.ingredient_variant_id AND sb.location_id = $2
             WHERE rl.recipe_id = $1
             ORDER BY ip.name ASC",
        )
        .bind(r.id)
        .bind(main_loc)
        .fetch_all(&state.pool)
        .await?;

        let mut base_cost = ZERO;
        let line_dtos: Vec<Value> = lines
            .into_iter()
            .map(|l| {
                let lcost = q4(l.qty * l.est_unit_cost);
                if l.applies_on_order_type.is_none() {
                    base_cost = q4(base_cost + lcost);
                }
                let mut obj = json!({
                    "id": l.id,
                    "ingredient_variant_id": l.ingredient_variant_id,
                    "ingredient_name": l.ingredient_name,
                    "ingredient_sku": l.ingredient_sku,
                    "uom_symbol": l.uom_symbol,
                    "qty": fmt4(l.qty),
                    "applies_on_order_type": l.applies_on_order_type,
                });
                if include_cost {
                    obj["est_unit_cost"] = json!(fmt4(l.est_unit_cost));
                    obj["est_line_cost"] = json!(fmt2(q2(lcost)));
                }
                obj
            })
            .collect();

        let mut obj = json!({
            "id": r.id,
            "product_id": r.product_id,
            "product_name": r.product_name,
            "variant_id": r.variant_id,
            "retail_price": fmt2(r.retail_price),
            "version": r.version,
            "output_qty": fmt4(r.output_qty),
            "prep_station": r.prep_station,
            "prep_time_sec": r.prep_time_sec,
            "notes": r.notes,
            "lines": line_dtos,
        });
        if include_cost {
            let cost_per_portion = if r.output_qty > ZERO {
                q2(base_cost / r.output_qty)
            } else {
                q2(base_cost)
            };
            let margin_pct = if r.retail_price > ZERO {
                Some(fmt2(q2(((r.retail_price - cost_per_portion)
                    / r.retail_price)
                    * Decimal::from(100))))
            } else {
                None
            };
            obj["estimated_food_cost"] = json!(fmt2(cost_per_portion));
            obj["estimated_margin_percent"] = json!(margin_pct);
        }
        out.push(obj);
    }
    Ok(Json(Value::Array(out)))
}

pub async fn recipes_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(&opt_str(&body, "branch_id"), "branch_id")?;
    let scope = require_recipe_perm(&state, &user, branch_id).await?;
    let product_id = parse_uuid_param(&opt_str(&body, "product_id"), "product_id")?;
    let variant_id = {
        let raw = opt_str(&body, "variant_id");
        if raw.is_empty() {
            None
        } else {
            Some(parse_uuid_param(&raw, "variant_id")?)
        }
    };
    let prep_station = {
        let s = opt_str(&body, "prep_station");
        if s.is_empty() {
            "doner".to_string()
        } else {
            s
        }
    };
    let prep_time_sec = body
        .get("prep_time_sec")
        .and_then(|v| v.as_i64())
        .unwrap_or(180)
        .max(10) as i32;
    let lines = body
        .get("lines")
        .and_then(|v| v.as_array())
        .ok_or_else(|| AppError::field_error("lines", "Recipe lines array is required."))?;
    if lines.is_empty() {
        return Err(AppError::field_error(
            "lines",
            "Recipe must contain at least one ingredient.",
        ));
    }

    let mut tx = state.pool.begin().await?;
    let max_ver: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(version), 0) FROM mise_recipes
         WHERE product_id=$1 AND variant_id IS NOT DISTINCT FROM $2",
    )
    .bind(product_id)
    .bind(variant_id)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE mise_recipes SET is_active=false, updated_at=now()
         WHERE product_id=$1 AND variant_id IS NOT DISTINCT FROM $2 AND is_active=true",
    )
    .bind(product_id)
    .bind(variant_id)
    .execute(&mut *tx)
    .await?;

    let rid = Uuid::new_v4();
    let new_ver = max_ver + 1;
    sqlx::query(
        "INSERT INTO mise_recipes
         (id, organization_id, company_id, product_id, variant_id, version, is_active, output_qty, prep_station, prep_time_sec, notes, created_by_id)
         VALUES ($1,$2,$3,$4,$5,$6,true,1,$7,$8,$9,$10)",
    )
    .bind(rid)
    .bind(scope.organization_id)
    .bind(scope.company_id)
    .bind(product_id)
    .bind(variant_id)
    .bind(new_ver)
    .bind(&prep_station)
    .bind(prep_time_sec)
    .bind(opt_str(&body, "notes"))
    .bind(user.id)
    .execute(&mut *tx)
    .await?;

    for l in lines {
        let iv_id = parse_uuid_param(
            &opt_str(l, "ingredient_variant_id"),
            "ingredient_variant_id",
        )?;
        let qty = parse_qty_gt0(l.get("qty").unwrap_or(&json!("0")), "qty")?;
        let applies_on = {
            let s = opt_str(l, "applies_on_order_type");
            if s.is_empty() {
                None
            } else {
                Some(s)
            }
        };
        sqlx::query(
            "INSERT INTO mise_recipe_lines (id, recipe_id, ingredient_variant_id, qty, applies_on_order_type)
             VALUES ($1,$2,$3,$4,$5)",
        )
        .bind(Uuid::new_v4())
        .bind(rid)
        .bind(iv_id)
        .bind(qty)
        .bind(applies_on)
        .execute(&mut *tx)
        .await?;
    }

    record_audit_event_tx(
        &mut tx,
        "restaurant.recipe_created",
        "recipe",
        &rid.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(branch_id),
        json!({ "product_id": product_id, "version": new_ver, "prep_station": prep_station }),
    )
    .await?;

    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(
            json!({ "id": rid, "product_id": product_id, "version": new_ver, "prep_station": prep_station }),
        ),
    ))
}

// ---------- Skewer Yield / Batch Production Cycle ----------

async fn fetch_skewer_dto(pool: &PgPool, id: Uuid, include_cost: bool) -> AppResult<Value> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        branch_id: Uuid,
        number: String,
        status: String,
        raw_variant_id: Uuid,
        raw_name: String,
        cooked_variant_id: Uuid,
        cooked_name: String,
        raw_weight_kg: Decimal,
        expected_yield_pct: Decimal,
        expected_cooked_kg: Decimal,
        raw_cost_total: Decimal,
        effective_unit_cost: Decimal,
        output_batch_id: Option<Uuid>,
        batch_remaining_qty: Option<Decimal>,
        actual_leftover_kg: Option<Decimal>,
        scrap_kg: Option<Decimal>,
        theoretical_leftover_kg: Option<Decimal>,
        variance_kg: Option<Decimal>,
        variance_value: Option<Decimal>,
        mounted_by_name: String,
        closed_by_name: Option<String>,
        mounted_at: DateTime<Utc>,
        closed_at: Option<DateTime<Utc>>,
        notes: String,
    }
    let r: Row = sqlx::query_as(
        "SELECT s.id, s.branch_id, s.number, s.status,
                s.raw_variant_id, rp.name AS raw_name,
                s.cooked_variant_id, cp.name AS cooked_name,
                s.raw_weight_kg, s.expected_yield_pct, s.expected_cooked_kg,
                s.raw_cost_total, s.effective_unit_cost,
                s.output_batch_id, b.remaining_qty AS batch_remaining_qty,
                s.actual_leftover_kg, s.scrap_kg, s.theoretical_leftover_kg,
                s.variance_kg, s.variance_value,
                mu.full_name AS mounted_by_name, cu.full_name AS closed_by_name,
                s.mounted_at, s.closed_at, s.notes
         FROM mise_skewer_batches s
         JOIN mise_product_variants rv ON rv.id = s.raw_variant_id
         JOIN mise_products rp ON rp.id = rv.product_id
         JOIN mise_product_variants cv ON cv.id = s.cooked_variant_id
         JOIN mise_products cp ON cp.id = cv.product_id
         LEFT JOIN mise_stock_batches b ON b.id = s.output_batch_id
         JOIN mise_users mu ON mu.id = s.mounted_by_id
         LEFT JOIN mise_users cu ON cu.id = s.closed_by_id
         WHERE s.id = $1",
    )
    .bind(id)
    .fetch_one(pool)
    .await?;

    let rem_kg = r.batch_remaining_qty.unwrap_or(ZERO);
    let est_portions_100g = (rem_kg / Decimal::new(1, 1))
        .floor()
        .to_string()
        .parse::<i64>()
        .unwrap_or(0);
    let mut obj = json!({
        "id": r.id,
        "branch_id": r.branch_id,
        "number": r.number,
        "status": r.status,
        "raw_variant_id": r.raw_variant_id,
        "raw_name": r.raw_name,
        "cooked_variant_id": r.cooked_variant_id,
        "cooked_name": r.cooked_name,
        "raw_weight_kg": fmt4(r.raw_weight_kg),
        "expected_yield_pct": fmt2(r.expected_yield_pct),
        "expected_cooked_kg": fmt4(r.expected_cooked_kg),
        "remaining_kg": fmt4(rem_kg),
        "estimated_portions_100g": est_portions_100g,
        "output_batch_id": r.output_batch_id,
        "actual_leftover_kg": r.actual_leftover_kg.map(fmt4),
        "scrap_kg": r.scrap_kg.map(fmt4),
        "theoretical_leftover_kg": r.theoretical_leftover_kg.map(fmt4),
        "variance_kg": r.variance_kg.map(fmt4),
        "mounted_by_name": r.mounted_by_name,
        "closed_by_name": r.closed_by_name,
        "mounted_at": r.mounted_at.to_rfc3339(),
        "closed_at": r.closed_at.map(|d| d.to_rfc3339()),
        "notes": r.notes,
    });
    if include_cost {
        obj["raw_cost_total"] = json!(fmt2(q2(r.raw_cost_total)));
        obj["effective_unit_cost"] = json!(fmt4(r.effective_unit_cost));
        obj["variance_value"] = json!(r.variance_value.map(|v| fmt2(q2(v))));
    }
    Ok(obj)
}

pub async fn skewers_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BranchQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(q.branch_id.as_deref().unwrap_or(""), "branch_id")?;
    let scope = assert_branch_access(&state.pool, &user, branch_id).await?;
    let include_cost = can_view_cost(&state, user.id, &scope).await?;
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM mise_skewer_batches WHERE branch_id=$1 ORDER BY (status='active') DESC, mounted_at DESC LIMIT 30",
    )
    .bind(branch_id)
    .fetch_all(&state.pool)
    .await?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        out.push(fetch_skewer_dto(&state.pool, id, include_cost).await?);
    }
    Ok(Json(Value::Array(out)))
}

pub async fn skewer_candidates(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BranchQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(q.branch_id.as_deref().unwrap_or(""), "branch_id")?;
    let scope = assert_branch_access(&state.pool, &user, branch_id).await?;
    let wh_id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM mise_warehouses WHERE branch_id=$1 AND is_active=true ORDER BY is_default DESC LIMIT 1",
    )
    .bind(branch_id)
    .fetch_optional(&state.pool)
    .await?;
    let main_loc: Option<Uuid> = if let Some(wid) = wh_id {
        sqlx::query_scalar(
            "SELECT id FROM mise_stock_locations WHERE warehouse_id=$1 AND location_type='main' AND is_active=true ORDER BY is_default DESC LIMIT 1",
        )
        .bind(wid)
        .fetch_optional(&state.pool)
        .await?
    } else {
        None
    };

    #[derive(sqlx::FromRow)]
    struct Row {
        variant_id: Uuid,
        product_name: String,
        sku: String,
        product_type: String,
        uom_symbol: String,
        on_hand_qty: Decimal,
    }
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT v.id AS variant_id, p.name AS product_name, v.sku, p.product_type, u.symbol AS uom_symbol,
                COALESCE(sb.on_hand_qty, 0)::numeric(18,4) AS on_hand_qty
         FROM mise_product_variants v
         JOIN mise_products p ON p.id = v.product_id
         JOIN mise_uoms u ON u.id = p.base_uom_id
         LEFT JOIN mise_stock_balances sb ON sb.variant_id = v.id AND sb.location_id = $2
         WHERE v.company_id=$1 AND p.product_type IN ('ingredient', 'semi_finished')
           AND p.is_active=true AND p.is_archived=false
         ORDER BY p.product_type ASC, p.name ASC",
    )
    .bind(scope.company_id)
    .bind(main_loc)
    .fetch_all(&state.pool)
    .await?;
    let out: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            json!({
                "variant_id": r.variant_id,
                "product_name": r.product_name,
                "sku": r.sku,
                "product_type": r.product_type,
                "uom_symbol": r.uom_symbol,
                "on_hand_qty": fmt4(r.on_hand_qty),
            })
        })
        .collect();
    Ok(Json(Value::Array(out)))
}

pub async fn skewer_mount(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(&opt_str(&body, "branch_id"), "branch_id")?;
    let scope = require_kitchen_manage_perm(&state, &user, branch_id).await?;
    let raw_vid = parse_uuid_param(&opt_str(&body, "raw_variant_id"), "raw_variant_id")?;
    let cooked_vid = parse_uuid_param(&opt_str(&body, "cooked_variant_id"), "cooked_variant_id")?;
    let raw_weight_kg = parse_qty_gt0(
        body.get("raw_weight_kg").unwrap_or(&json!("0")),
        "raw_weight_kg",
    )?;
    let yield_raw = body
        .get("expected_yield_pct")
        .ok_or_else(|| AppError::field_error("expected_yield_pct", "Required."))?;
    let expected_yield_pct = q2(parse_decimal_field(yield_raw, "expected_yield_pct")
        .map_err(|m| AppError::field_error("expected_yield_pct", &m))?);
    if expected_yield_pct <= ZERO || expected_yield_pct > Decimal::from(100) {
        return Err(AppError::field_error(
            "expected_yield_pct",
            "Yield must be between 0.01 and 100.",
        ));
    }
    let expected_cooked_kg = q4(raw_weight_kg * expected_yield_pct / Decimal::from(100));
    if expected_cooked_kg <= ZERO {
        return Err(AppError::BadRequest(
            "Expected cooked weight must be > 0.".into(),
        ));
    }

    let mut tx = state.pool.begin().await?;
    let wh_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM mise_warehouses WHERE branch_id=$1 AND is_active=true ORDER BY is_default DESC LIMIT 1",
    )
    .bind(branch_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::BadRequest("No active warehouse in branch.".into()))?;
    let main_loc_id = get_default_location_tx(&mut tx, wh_id, "main").await?;
    let loc = load_location_ctx_tx(&mut tx, main_loc_id).await?;

    let (raw_prod_id, raw_sku): (Uuid, String) = sqlx::query_as(
        "SELECT product_id, sku FROM mise_product_variants WHERE id=$1 AND company_id=$2",
    )
    .bind(raw_vid)
    .bind(scope.company_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Raw ingredient variant not found.".into()))?;
    let cooked_prod_id: Uuid = sqlx::query_scalar(
        "SELECT product_id FROM mise_product_variants WHERE id=$1 AND company_id=$2",
    )
    .bind(cooked_vid)
    .bind(scope.company_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Cooked semi-finished variant not found.".into()))?;

    let skewer_id = Uuid::new_v4();
    let skewer_num = gen_doc_number("SKW");
    let now = Utc::now();
    let mut raw_cost_total = ZERO;

    let (_, _, raw_cost, _) = issue_stock_fifo_tx(
        &mut tx,
        &loc,
        raw_prod_id,
        raw_vid,
        &raw_sku,
        raw_weight_kg,
        "production_out",
        "skewer_batch",
        &skewer_id.to_string(),
        &skewer_num,
        &format!("skewer-mount:{skewer_id}:raw"),
        false,
        false,
        Some(now),
        &format!("Mount skewer {skewer_num}"),
        Some(user.id),
    )
    .await?;
    raw_cost_total = q4(raw_cost_total + raw_cost);

    if let Some(extras) = body.get("extra_ingredients").and_then(|v| v.as_array()) {
        for ex in extras {
            let ev_id = parse_uuid_param(&opt_str(ex, "variant_id"), "variant_id")?;
            let eqty = parse_qty_gt0(ex.get("qty").unwrap_or(&json!("0")), "qty")?;
            let (ep_id, esku): (Uuid, String) = sqlx::query_as(
                "SELECT product_id, sku FROM mise_product_variants WHERE id=$1 AND company_id=$2",
            )
            .bind(ev_id)
            .bind(scope.company_id)
            .fetch_one(&mut *tx)
            .await?;
            let (_, _, ec, _) = issue_stock_fifo_tx(
                &mut tx,
                &loc,
                ep_id,
                ev_id,
                &esku,
                eqty,
                "production_out",
                "skewer_batch",
                &skewer_id.to_string(),
                &skewer_num,
                &format!("skewer-mount:{skewer_id}:ext:{ev_id}"),
                false,
                false,
                Some(now),
                &format!("Skewer marinade/extra {skewer_num}"),
                Some(user.id),
            )
            .await?;
            raw_cost_total = q4(raw_cost_total + ec);
        }
    }

    let effective_unit_cost = q4(raw_cost_total / expected_cooked_kg);
    let (_, output_batch_id, _, _) = receive_stock_with_source_tx(
        &mut tx,
        &loc,
        cooked_prod_id,
        cooked_vid,
        expected_cooked_kg,
        effective_unit_cost,
        "production_in",
        &skewer_num,
        None,
        Some(now),
        None,
        "skewer_batch",
        &skewer_id.to_string(),
        "",
        &skewer_num,
        &format!("skewer-mount:{skewer_id}:cooked"),
        &format!("Cooked yield {expected_yield_pct}% from {raw_weight_kg} kg"),
        Some(user.id),
    )
    .await?;

    let active_shift: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM mise_pos_shifts WHERE branch_id=$1 AND status='open' ORDER BY opened_at DESC LIMIT 1",
    )
    .bind(branch_id)
    .fetch_optional(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO mise_skewer_batches
         (id, organization_id, company_id, branch_id, warehouse_id, shift_id, number, status,
          raw_variant_id, cooked_variant_id, raw_weight_kg, expected_yield_pct, expected_cooked_kg,
          raw_cost_total, effective_unit_cost, output_batch_id, mounted_by_id, mounted_at, notes)
         VALUES ($1,$2,$3,$4,$5,$6,$7,'active',$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18)",
    )
    .bind(skewer_id)
    .bind(scope.organization_id)
    .bind(scope.company_id)
    .bind(branch_id)
    .bind(wh_id)
    .bind(active_shift)
    .bind(&skewer_num)
    .bind(raw_vid)
    .bind(cooked_vid)
    .bind(raw_weight_kg)
    .bind(expected_yield_pct)
    .bind(expected_cooked_kg)
    .bind(raw_cost_total)
    .bind(effective_unit_cost)
    .bind(output_batch_id)
    .bind(user.id)
    .bind(now)
    .bind(opt_str(&body, "notes"))
    .execute(&mut *tx)
    .await?;

    record_audit_event_tx(
        &mut tx,
        "restaurant.skewer_mounted",
        "skewer_batch",
        &skewer_id.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(branch_id),
        json!({
            "number": skewer_num,
            "raw_weight_kg": fmt4(raw_weight_kg),
            "expected_yield_pct": fmt2(expected_yield_pct),
            "expected_cooked_kg": fmt4(expected_cooked_kg),
        }),
    )
    .await?;

    tx.commit().await?;
    let include_cost = can_view_cost(&state, user.id, &scope).await?;
    state
        .publish_branch_event(
            branch_id,
            "skewer_updated",
            json!({ "skewer_id": skewer_id }),
        )
        .await;
    Ok((
        StatusCode::CREATED,
        Json(fetch_skewer_dto(&state.pool, skewer_id, include_cost).await?),
    ))
}

pub async fn skewer_close(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let sid = parse_uuid_param(&id, "id")?;
    let actual_leftover_kg = q4(parse_decimal_field(
        body.get("actual_leftover_kg").unwrap_or(&json!("0")),
        "actual_leftover_kg",
    )
    .map_err(|m| AppError::field_error("actual_leftover_kg", &m))?);
    let scrap_kg = q4(
        parse_decimal_field(body.get("scrap_kg").unwrap_or(&json!("0")), "scrap_kg")
            .map_err(|m| AppError::field_error("scrap_kg", &m))?,
    );
    if actual_leftover_kg < ZERO || scrap_kg < ZERO {
        return Err(AppError::BadRequest("Weights cannot be negative.".into()));
    }

    let mut tx = state.pool.begin().await?;
    #[derive(sqlx::FromRow)]
    struct LockRow {
        organization_id: Uuid,
        company_id: Uuid,
        branch_id: Uuid,
        warehouse_id: Uuid,
        number: String,
        status: String,
        cooked_variant_id: Uuid,
        effective_unit_cost: Decimal,
        output_batch_id: Option<Uuid>,
    }
    let row: LockRow = sqlx::query_as(
        "SELECT organization_id, company_id, branch_id, warehouse_id, number, status,
                cooked_variant_id, effective_unit_cost, output_batch_id
         FROM mise_skewer_batches WHERE id=$1 FOR UPDATE",
    )
    .bind(sid)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Skewer batch not found.".into()))?;
    if row.status != "active" {
        return Err(AppError::Conflict("Skewer batch is already closed.".into()));
    }
    let scope = require_kitchen_manage_perm(&state, &user, row.branch_id).await?;

    let theoretical_leftover_kg: Decimal = if let Some(bid) = row.output_batch_id {
        sqlx::query_scalar("SELECT remaining_qty FROM mise_stock_batches WHERE id=$1 FOR UPDATE")
            .bind(bid)
            .fetch_one(&mut *tx)
            .await?
    } else {
        ZERO
    };

    let physical_total = q4(actual_leftover_kg + scrap_kg);
    let variance_kg = q4(physical_total - theoretical_leftover_kg);
    let variance_value = q2(variance_kg * row.effective_unit_cost);

    let main_loc_id = get_default_location_tx(&mut tx, row.warehouse_id, "main").await?;
    let loc = load_location_ctx_tx(&mut tx, main_loc_id).await?;
    let (cooked_prod_id, cooked_sku): (Uuid, String) =
        sqlx::query_as("SELECT product_id, sku FROM mise_product_variants WHERE id=$1")
            .bind(row.cooked_variant_id)
            .fetch_one(&mut *tx)
            .await?;

    let now = Utc::now();
    // Reconcile warehouse stock so balance matches actual_leftover_kg.
    let to_remove = q4(theoretical_leftover_kg - actual_leftover_kg);
    if to_remove > ZERO {
        let waste_issue = scrap_kg.min(to_remove);
        if waste_issue > ZERO {
            issue_stock_fifo_tx(
                &mut tx,
                &loc,
                cooked_prod_id,
                row.cooked_variant_id,
                &cooked_sku,
                waste_issue,
                "waste",
                "skewer_batch",
                &sid.to_string(),
                &row.number,
                &format!("skewer-close:{sid}:waste"),
                false,
                false,
                Some(now),
                &format!("Skewer end-of-cone scrap {}", row.number),
                Some(user.id),
            )
            .await?;
        }
        let shortage_issue = q4(to_remove - waste_issue);
        if shortage_issue > ZERO {
            issue_stock_fifo_tx(
                &mut tx,
                &loc,
                cooked_prod_id,
                row.cooked_variant_id,
                &cooked_sku,
                shortage_issue,
                "skewer_variance",
                "skewer_batch",
                &sid.to_string(),
                &row.number,
                &format!("skewer-close:{sid}:shortage"),
                false,
                false,
                Some(now),
                &format!("Skewer variance shortage {}", row.number),
                Some(user.id),
            )
            .await?;
        }
    } else if actual_leftover_kg > theoretical_leftover_kg {
        let surplus = q4(actual_leftover_kg - theoretical_leftover_kg);
        receive_stock_with_source_tx(
            &mut tx,
            &loc,
            cooked_prod_id,
            row.cooked_variant_id,
            surplus,
            row.effective_unit_cost,
            "skewer_variance",
            &format!("{}-SURP", row.number),
            None,
            Some(now),
            None,
            "skewer_batch",
            &sid.to_string(),
            "",
            &row.number,
            &format!("skewer-close:{sid}:surplus"),
            &format!("Skewer variance surplus {}", row.number),
            Some(user.id),
        )
        .await?;
    }

    sqlx::query(
        "UPDATE mise_skewer_batches
         SET status='closed', actual_leftover_kg=$1, scrap_kg=$2, theoretical_leftover_kg=$3,
             variance_kg=$4, variance_value=$5, closed_by_id=$6, closed_at=$7, notes=$8, updated_at=$7
         WHERE id=$9",
    )
    .bind(actual_leftover_kg)
    .bind(scrap_kg)
    .bind(theoretical_leftover_kg)
    .bind(variance_kg)
    .bind(variance_value)
    .bind(user.id)
    .bind(now)
    .bind(opt_str(&body, "notes"))
    .bind(sid)
    .execute(&mut *tx)
    .await?;

    record_audit_event_tx(
        &mut tx,
        "restaurant.skewer_closed",
        "skewer_batch",
        &sid.to_string(),
        Some(user.id),
        &user.email,
        Some(row.organization_id),
        Some(row.company_id),
        Some(row.branch_id),
        json!({
            "number": row.number,
            "theoretical_leftover_kg": fmt4(theoretical_leftover_kg),
            "actual_leftover_kg": fmt4(actual_leftover_kg),
            "scrap_kg": fmt4(scrap_kg),
            "variance_kg": fmt4(variance_kg),
        }),
    )
    .await?;

    tx.commit().await?;
    let include_cost = can_view_cost(&state, user.id, &scope).await?;
    state
        .publish_branch_event(row.branch_id, "skewer_updated", json!({ "skewer_id": sid }))
        .await;
    Ok(Json(
        fetch_skewer_dto(&state.pool, sid, include_cost).await?,
    ))
}

// ---------- Idempotent BOM Deduction (Graceful Shortfall) ----------

async fn deduct_order_line_bom_tx(
    tx: &mut Transaction<'_, Postgres>,
    order_line_id: Uuid,
    actor_id: Uuid,
) -> AppResult<(bool, Decimal)> {
    // Returns (has_recipe, total_bom_cost)
    #[derive(sqlx::FromRow)]
    struct LineCtx {
        order_id: Uuid,
        product_id: Uuid,
        variant_id: Uuid,
        qty: Decimal,
        bom_deducted_at: Option<DateTime<Utc>>,
        bom_total_cost: Decimal,
        recipe_id: Option<Uuid>,
        order_type: String,
        order_number: String,
        org_id: Uuid,
        comp_id: Uuid,
        branch_id: Uuid,
        wh_id: Uuid,
    }
    let lc: LineCtx = sqlx::query_as(
        "SELECT l.order_id, l.product_id, l.variant_id, l.qty, l.bom_deducted_at, l.bom_total_cost, l.recipe_id,
                o.order_type, o.number AS order_number, o.organization_id AS org_id,
                o.company_id AS comp_id, o.branch_id, o.warehouse_id AS wh_id
         FROM mise_restaurant_order_lines l
         JOIN mise_restaurant_orders o ON o.id = l.order_id
         WHERE l.id = $1 FOR UPDATE",
    )
    .bind(order_line_id)
    .fetch_one(&mut **tx)
    .await?;

    if lc.bom_deducted_at.is_some() {
        return Ok((lc.recipe_id.is_some(), lc.bom_total_cost));
    }

    let recipe_id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM mise_recipes
         WHERE product_id=$1 AND is_active=true AND (variant_id=$2 OR variant_id IS NULL)
         ORDER BY (variant_id IS NOT NULL) DESC, version DESC LIMIT 1",
    )
    .bind(lc.product_id)
    .bind(lc.variant_id)
    .fetch_optional(&mut **tx)
    .await?;

    let Some(rid) = recipe_id else {
        return Ok((false, ZERO));
    };

    let mut req_map: BTreeMap<Uuid, Decimal> = BTreeMap::new();
    let rec_lines: Vec<(Uuid, Decimal)> = sqlx::query_as(
        "SELECT ingredient_variant_id, qty FROM mise_recipe_lines
         WHERE recipe_id=$1 AND (applies_on_order_type IS NULL OR applies_on_order_type=$2)",
    )
    .bind(rid)
    .bind(&lc.order_type)
    .fetch_all(&mut **tx)
    .await?;
    for (iv_id, qty) in rec_lines {
        *req_map.entry(iv_id).or_insert(ZERO) =
            q4(*req_map.get(&iv_id).unwrap_or(&ZERO) + qty * lc.qty);
    }

    let mod_deltas: Vec<(Uuid, Decimal)> = sqlx::query_as(
        "SELECT ingredient_variant_id, ingredient_qty_delta
         FROM mise_restaurant_order_line_modifiers
         WHERE order_line_id=$1 AND ingredient_variant_id IS NOT NULL AND ingredient_qty_delta <> 0",
    )
    .bind(order_line_id)
    .fetch_all(&mut **tx)
    .await?;
    for (iv_id, delta) in mod_deltas {
        let cur = *req_map.get(&iv_id).unwrap_or(&ZERO);
        req_map.insert(iv_id, q4(cur + delta * lc.qty).max(ZERO));
    }

    let allow_shortfall = allow_recipe_shortfall_tx(tx, lc.branch_id).await?;
    let main_loc_id = get_default_location_tx(tx, lc.wh_id, "main").await?;
    let loc = load_location_ctx_tx(tx, main_loc_id).await?;
    let now = Utc::now();
    let mut total_cost = ZERO;

    for (iv_id, req_qty) in req_map {
        if req_qty <= ZERO {
            continue;
        }
        let (ip_id, isku, track_inv, est_cost): (Uuid, String, bool, Decimal) = sqlx::query_as(
            "SELECT v.product_id, v.sku, p.track_inventory, COALESCE(v.purchase_price, p.purchase_price, 0)::numeric(18,4)
             FROM mise_product_variants v JOIN mise_products p ON p.id = v.product_id WHERE v.id=$1",
        )
        .bind(iv_id)
        .fetch_one(&mut **tx)
        .await?;
        if !track_inv {
            continue;
        }
        let avail_row: Option<(Decimal, Decimal)> = sqlx::query_as(
            "SELECT on_hand_qty, reserved_qty FROM mise_stock_balances
             WHERE location_id=$1 AND variant_id=$2 FOR UPDATE",
        )
        .bind(main_loc_id)
        .bind(iv_id)
        .fetch_optional(&mut **tx)
        .await?;
        let avail = avail_row
            .map(|(oh, res)| q4((oh - res).max(ZERO)))
            .unwrap_or(ZERO);

        let deduct_qty = if allow_shortfall {
            req_qty.min(avail)
        } else {
            req_qty
        };

        if deduct_qty > ZERO {
            let mov_idem = format!("bom:{order_line_id}:{iv_id}");
            let (mov_id, _uc, tc, _) = issue_stock_fifo_tx(
                tx,
                &loc,
                ip_id,
                iv_id,
                &isku,
                deduct_qty,
                "kitchen_consume",
                "restaurant_order_line",
                &order_line_id.to_string(),
                &lc.order_number,
                &mov_idem,
                false,
                false,
                Some(now),
                &format!("Kitchen BOM {}", lc.order_number),
                Some(actor_id),
            )
            .await?;
            total_cost = q4(total_cost + tc);
            sqlx::query(
                "INSERT INTO mise_kitchen_line_consumptions
                 (id, order_line_id, ingredient_variant_id, stock_movement_id, qty, total_cost)
                 VALUES ($1,$2,$3,$4,$5,$6)",
            )
            .bind(Uuid::new_v4())
            .bind(order_line_id)
            .bind(iv_id)
            .bind(mov_id)
            .bind(deduct_qty)
            .bind(tc)
            .execute(&mut **tx)
            .await?;
        }

        let shortfall = q4(req_qty - deduct_qty);
        if shortfall > ZERO {
            sqlx::query(
                "INSERT INTO mise_bom_shortfalls
                 (id, organization_id, company_id, branch_id, warehouse_id, order_line_id,
                  ingredient_variant_id, shortfall_qty, estimated_unit_cost, notes)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
            )
            .bind(Uuid::new_v4())
            .bind(lc.org_id)
            .bind(lc.comp_id)
            .bind(lc.branch_id)
            .bind(lc.wh_id)
            .bind(order_line_id)
            .bind(iv_id)
            .bind(shortfall)
            .bind(est_cost)
            .bind(format!(
                "Shortfall on order {} (line {})",
                lc.order_number, order_line_id
            ))
            .execute(&mut **tx)
            .await?;
        }
    }

    sqlx::query(
        "UPDATE mise_restaurant_order_lines
         SET recipe_id=$1, bom_deducted_at=$2, bom_total_cost=$3, updated_at=$2
         WHERE id=$4",
    )
    .bind(rid)
    .bind(now)
    .bind(q4(total_cost))
    .bind(order_line_id)
    .execute(&mut **tx)
    .await?;

    let _ = lc.order_id;
    Ok((true, q4(total_cost)))
}

// ---------- Order DTO & Lifecycle ----------

async fn fetch_order_dto(pool: &PgPool, order_id: Uuid, include_cost: bool) -> AppResult<Value> {
    #[derive(sqlx::FromRow)]
    struct ORow {
        id: Uuid,
        branch_id: Uuid,
        register_id: Uuid,
        shift_id: Uuid,
        table_id: Option<Uuid>,
        table_name: Option<String>,
        table_code: Option<String>,
        order_type: String,
        queue_number: i32,
        number: String,
        status: String,
        guests_count: i32,
        waiter_id: Uuid,
        waiter_name: String,
        notes: String,
        opened_at: DateTime<Utc>,
        closed_at: Option<DateTime<Utc>>,
    }
    let o: ORow = sqlx::query_as(
        "SELECT o.id, o.branch_id, o.register_id, o.shift_id, o.table_id,
                t.name AS table_name, t.code AS table_code,
                o.order_type, o.queue_number, o.number, o.status, o.guests_count,
                o.waiter_id, u.full_name AS waiter_name, o.notes, o.opened_at, o.closed_at
         FROM mise_restaurant_orders o
         LEFT JOIN mise_dining_tables t ON t.id = o.table_id
         JOIN mise_users u ON u.id = o.waiter_id
         WHERE o.id = $1",
    )
    .bind(order_id)
    .fetch_one(pool)
    .await?;

    #[derive(sqlx::FromRow)]
    struct LRow {
        id: Uuid,
        product_id: Uuid,
        variant_id: Uuid,
        product_name_snap: String,
        variant_name_snap: String,
        sku_snap: String,
        product_type_snap: String,
        qty: Decimal,
        settled_qty: Decimal,
        unit_base_price: Decimal,
        modifiers_price_delta: Decimal,
        unit_price: Decimal,
        line_total: Decimal,
        guest_no: i32,
        course_no: i32,
        prep_station: String,
        kds_status: String,
        notes: String,
        bom_total_cost: Decimal,
        bom_deducted_at: Option<DateTime<Utc>>,
        void_reason: String,
    }
    let lines: Vec<LRow> = sqlx::query_as(
        "SELECT id, product_id, variant_id, product_name_snap, variant_name_snap, sku_snap, product_type_snap,
                qty, settled_qty, unit_base_price, modifiers_price_delta, unit_price, line_total,
                guest_no, course_no, prep_station, kds_status, notes, bom_total_cost, bom_deducted_at, void_reason
         FROM mise_restaurant_order_lines WHERE order_id=$1 ORDER BY created_at ASC, id ASC",
    )
    .bind(order_id)
    .fetch_all(pool)
    .await?;

    let mut total = ZERO;
    let mut unpaid_total = ZERO;
    let mut line_dtos = Vec::with_capacity(lines.len());
    for l in lines {
        let mods: Vec<(Option<Uuid>, String, String, Decimal)> = sqlx::query_as(
            "SELECT modifier_id, group_name_snap, modifier_name_snap, price_delta
             FROM mise_restaurant_order_line_modifiers WHERE order_line_id=$1 ORDER BY id ASC",
        )
        .bind(l.id)
        .fetch_all(pool)
        .await?;
        let remaining_qty = q4(l.qty - l.settled_qty);
        let remaining_amt = if l.kds_status == "voided" {
            ZERO
        } else if l.qty > ZERO {
            q2(l.line_total * remaining_qty / l.qty)
        } else {
            ZERO
        };
        if l.kds_status != "voided" {
            total = q2(total + l.line_total);
            unpaid_total = q2(unpaid_total + remaining_amt);
        }
        let mut obj = json!({
            "id": l.id,
            "product_id": l.product_id,
            "variant_id": l.variant_id,
            "product_name": l.product_name_snap,
            "variant_name": l.variant_name_snap,
            "sku": l.sku_snap,
            "product_type": l.product_type_snap,
            "qty": fmt4(l.qty),
            "settled_qty": fmt4(l.settled_qty),
            "remaining_qty": fmt4(remaining_qty),
            "unit_base_price": fmt2(l.unit_base_price),
            "modifiers_price_delta": fmt2(l.modifiers_price_delta),
            "unit_price": fmt2(l.unit_price),
            "line_total": fmt2(l.line_total),
            "unpaid_amount": fmt2(remaining_amt),
            "guest_no": l.guest_no,
            "course_no": l.course_no,
            "prep_station": l.prep_station,
            "kds_status": l.kds_status,
            "notes": l.notes,
            "void_reason": l.void_reason,
            "bom_deducted": l.bom_deducted_at.is_some(),
            "modifiers": mods.into_iter().map(|(mid, gn, mn, pd)| json!({
                "modifier_id": mid,
                "group_name": gn,
                "name": mn,
                "price_delta": fmt2(pd),
            })).collect::<Vec<_>>(),
        });
        if include_cost {
            obj["bom_total_cost"] = json!(fmt2(q2(l.bom_total_cost)));
        }
        line_dtos.push(obj);
    }

    Ok(json!({
        "id": o.id,
        "branch_id": o.branch_id,
        "register_id": o.register_id,
        "shift_id": o.shift_id,
        "table_id": o.table_id,
        "table_name": o.table_name,
        "table_code": o.table_code,
        "order_type": o.order_type,
        "queue_number": o.queue_number,
        "number": o.number,
        "status": o.status,
        "guests_count": o.guests_count,
        "waiter_id": o.waiter_id,
        "waiter_name": o.waiter_name,
        "notes": o.notes,
        "total_amount": fmt2(total),
        "unpaid_amount": fmt2(unpaid_total),
        "lines": line_dtos,
        "opened_at": o.opened_at.to_rfc3339(),
        "closed_at": o.closed_at.map(|d| d.to_rfc3339()),
    }))
}

async fn insert_order_lines_tx(
    tx: &mut Transaction<'_, Postgres>,
    order_id: Uuid,
    company_id: Uuid,
    raw_lines: &[Value],
) -> AppResult<usize> {
    let mut added = 0usize;
    for item in raw_lines {
        let vid = parse_uuid_param(&opt_str(item, "variant_id"), "variant_id")?;
        let qty = parse_qty_gt0(item.get("qty").unwrap_or(&json!("1")), "qty")?;
        let guest_no = item
            .get("guest_no")
            .and_then(|v| v.as_i64())
            .unwrap_or(1)
            .max(1) as i32;
        let course_no = item
            .get("course_no")
            .and_then(|v| v.as_i64())
            .unwrap_or(1)
            .max(1) as i32;
        let notes = opt_str(item, "notes");

        #[derive(sqlx::FromRow)]
        struct VInfo {
            product_id: Uuid,
            product_name: String,
            variant_name: String,
            sku: String,
            product_type: String,
            retail_price: Decimal,
        }
        let v: VInfo = sqlx::query_as(
            "SELECT v.product_id, p.name AS product_name, v.name AS variant_name, v.sku,
                    p.product_type, COALESCE(v.retail_price, p.retail_price)::numeric(18,4) AS retail_price
             FROM mise_product_variants v JOIN mise_products p ON p.id = v.product_id
             WHERE v.id=$1 AND v.company_id=$2",
        )
        .bind(vid)
        .bind(company_id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| AppError::NotFound("Menu item variant not found.".into()))?;

        let prep_station: String = sqlx::query_scalar(
            "SELECT prep_station FROM mise_recipes
             WHERE product_id=$1 AND is_active=true AND (variant_id=$2 OR variant_id IS NULL)
             ORDER BY (variant_id IS NOT NULL) DESC, version DESC LIMIT 1",
        )
        .bind(v.product_id)
        .bind(vid)
        .fetch_optional(&mut **tx)
        .await?
        .unwrap_or_else(|| {
            if v.product_type == "dish" {
                "doner".to_string()
            } else {
                "bar".to_string()
            }
        });

        let mut mod_ids: Vec<Uuid> = Vec::new();
        if let Some(arr) = item.get("modifier_ids").and_then(|x| x.as_array()) {
            for m in arr {
                if let Some(s) = m.as_str() {
                    if !s.is_empty() {
                        mod_ids.push(parse_uuid_param(s, "modifier_id")?);
                    }
                }
            }
        }

        let mut mod_rows: Vec<(Uuid, Value, Value, Decimal, Option<Uuid>, Decimal)> = Vec::new();
        let mut mods_delta = ZERO;
        if !mod_ids.is_empty() {
            mod_rows = sqlx::query_as(
                "SELECT m.id, g.name_i18n, m.name_i18n, m.price_delta, m.ingredient_variant_id, m.ingredient_qty_delta
                 FROM mise_modifiers m
                 JOIN mise_modifier_groups g ON g.id = m.group_id
                 WHERE m.id = ANY($1) AND g.company_id = $2",
            )
            .bind(&mod_ids)
            .bind(company_id)
            .fetch_all(&mut **tx)
            .await?;
            for r in &mod_rows {
                mods_delta = q2(mods_delta + r.3);
            }
        }

        let unit_base = q2(v.retail_price);
        let unit_price = q2((unit_base + mods_delta).max(ZERO));
        let line_total = q2(unit_price * qty);
        let line_id = Uuid::new_v4();

        sqlx::query(
            "INSERT INTO mise_restaurant_order_lines
             (id, order_id, product_id, variant_id, product_name_snap, variant_name_snap, sku_snap, product_type_snap,
              qty, settled_qty, unit_base_price, modifiers_price_delta, unit_price, line_total,
              guest_no, course_no, prep_station, kds_status, notes)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,0,$10,$11,$12,$13,$14,$15,$16,'draft',$17)",
        )
        .bind(line_id)
        .bind(order_id)
        .bind(v.product_id)
        .bind(vid)
        .bind(&v.product_name)
        .bind(&v.variant_name)
        .bind(&v.sku)
        .bind(&v.product_type)
        .bind(qty)
        .bind(unit_base)
        .bind(mods_delta)
        .bind(unit_price)
        .bind(line_total)
        .bind(guest_no)
        .bind(course_no)
        .bind(&prep_station)
        .bind(&notes)
        .execute(&mut **tx)
        .await?;

        for (mid, g_i18n, m_i18n, pd, iv_id, iq_delta) in mod_rows {
            let gn = g_i18n
                .get("ru")
                .or_else(|| g_i18n.get("az"))
                .or_else(|| g_i18n.get("en"))
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let mn = m_i18n
                .get("ru")
                .or_else(|| m_i18n.get("az"))
                .or_else(|| m_i18n.get("en"))
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            sqlx::query(
                "INSERT INTO mise_restaurant_order_line_modifiers
                 (id, order_line_id, modifier_id, group_name_snap, modifier_name_snap, price_delta, ingredient_variant_id, ingredient_qty_delta)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
            )
            .bind(Uuid::new_v4())
            .bind(line_id)
            .bind(mid)
            .bind(&gn)
            .bind(&mn)
            .bind(pd)
            .bind(iv_id)
            .bind(iq_delta)
            .execute(&mut **tx)
            .await?;
        }
        added += 1;
    }
    Ok(added)
}

pub async fn orders_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BranchQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(q.branch_id.as_deref().unwrap_or(""), "branch_id")?;
    let scope = require_branch_perm(&state, &user, branch_id, "pos.sell").await?;
    let include_cost = can_view_cost(&state, user.id, &scope).await?;
    let active_only = q.status.as_deref().unwrap_or("active") != "all";

    let ids: Vec<Uuid> = if active_only {
        sqlx::query_scalar(
            "SELECT id FROM mise_restaurant_orders
             WHERE branch_id=$1 AND status NOT IN ('closed', 'cancelled')
             ORDER BY opened_at DESC LIMIT 60",
        )
        .bind(branch_id)
        .fetch_all(&state.pool)
        .await?
    } else {
        sqlx::query_scalar(
            "SELECT id FROM mise_restaurant_orders
             WHERE branch_id=$1 ORDER BY opened_at DESC LIMIT 60",
        )
        .bind(branch_id)
        .fetch_all(&state.pool)
        .await?
    };

    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        out.push(fetch_order_dto(&state.pool, id, include_cost).await?);
    }
    Ok(Json(Value::Array(out)))
}

pub async fn orders_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let oid = parse_uuid_param(&id, "id")?;
    let bid: Uuid = sqlx::query_scalar("SELECT branch_id FROM mise_restaurant_orders WHERE id=$1")
        .bind(oid)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("Order not found.".into()))?;
    let scope = require_branch_perm(&state, &user, bid, "pos.sell").await?;
    let include_cost = can_view_cost(&state, user.id, &scope).await?;
    Ok(Json(fetch_order_dto(&state.pool, oid, include_cost).await?))
}

pub async fn orders_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(&opt_str(&body, "branch_id"), "branch_id")?;
    let scope = require_branch_perm(&state, &user, branch_id, "pos.sell").await?;
    let idem = opt_str(&body, "idempotency_key");

    if !idem.is_empty() {
        if let Some(existing_id) = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM mise_restaurant_orders WHERE organization_id=$1 AND idempotency_key=$2",
        )
        .bind(scope.organization_id)
        .bind(&idem)
        .fetch_optional(&state.pool)
        .await?
        {
            let include_cost = can_view_cost(&state, user.id, &scope).await?;
            return Ok((
                StatusCode::OK,
                Json(fetch_order_dto(&state.pool, existing_id, include_cost).await?),
            ));
        }
    }

    let order_type = {
        let t = opt_str(&body, "order_type");
        match t.as_str() {
            "dine_in" | "takeaway" | "delivery" => t,
            "" => "dine_in".to_string(),
            _ => {
                return Err(AppError::field_error(
                    "order_type",
                    "Must be dine_in, takeaway, or delivery.",
                ))
            }
        }
    };
    let table_id = {
        let raw = opt_str(&body, "table_id");
        if raw.is_empty() {
            None
        } else {
            Some(parse_uuid_param(&raw, "table_id")?)
        }
    };
    let guests_count = body
        .get("guests_count")
        .and_then(|v| v.as_i64())
        .unwrap_or(1)
        .max(1) as i32;

    let (business_day, _tz) = branch_business_day(&state.pool, branch_id).await?;
    let mut tx = state.pool.begin().await?;

    let (register_id, wh_id): (Uuid, Uuid) = {
        let raw_reg = opt_str(&body, "register_id");
        if !raw_reg.is_empty() {
            let rid = parse_uuid_param(&raw_reg, "register_id")?;
            sqlx::query_as(
                "SELECT id, warehouse_id FROM mise_pos_registers WHERE id=$1 AND branch_id=$2 AND is_active=true",
            )
            .bind(rid)
            .bind(branch_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| AppError::BadRequest("Register not found in branch.".into()))?
        } else {
            sqlx::query_as(
                "SELECT id, warehouse_id FROM mise_pos_registers WHERE branch_id=$1 AND is_active=true ORDER BY code ASC LIMIT 1",
            )
            .bind(branch_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| AppError::BadRequest("No active POS register in branch.".into()))?
        }
    };

    let shift_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM mise_pos_shifts WHERE register_id=$1 AND status='open' LIMIT 1",
    )
    .bind(register_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::Conflict("Open a POS shift on this register first.".into()))?;

    if let Some(tid) = table_id {
        if let Some(open_oid) = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM mise_restaurant_orders WHERE table_id=$1 AND status NOT IN ('closed','cancelled') LIMIT 1",
        )
        .bind(tid)
        .fetch_optional(&mut *tx)
        .await?
        {
            let mut sent_now = false;
            let mut added = false;
            if let Some(lines) = body.get("lines").and_then(|v| v.as_array()) {
                if !lines.is_empty() {
                    insert_order_lines_tx(&mut tx, open_oid, scope.company_id, lines).await?;
                    added = true;
                }
            }
            if body
                .get("send_to_kitchen")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                let updated = sqlx::query(
                    "UPDATE mise_restaurant_order_lines
                     SET kds_status='queued', sent_to_kitchen_at=now(), updated_at=now()
                     WHERE order_id=$1 AND kds_status='draft'",
                )
                .bind(open_oid)
                .execute(&mut *tx)
                .await?
                .rows_affected();
                if updated > 0 {
                    sqlx::query(
                        "UPDATE mise_restaurant_orders SET status='in_kitchen', updated_at=now() WHERE id=$1",
                    )
                    .bind(open_oid)
                    .execute(&mut *tx)
                    .await?;
                    sent_now = true;
                }
            }
            tx.commit().await?;
            if sent_now || added {
                state
                    .publish_branch_event(
                        branch_id,
                        if sent_now {
                            "kds_ticket_new"
                        } else {
                            "table_updated"
                        },
                        json!({ "order_id": open_oid, "table_id": tid }),
                    )
                    .await;
            }
            let include_cost = can_view_cost(&state, user.id, &scope).await?;
            return Ok((
                StatusCode::OK,
                Json(fetch_order_dto(&state.pool, open_oid, include_cost).await?),
            ));
        }
    }

    let next_queue: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(queue_number), 0)::int + 1 FROM mise_restaurant_orders
         WHERE branch_id=$1 AND business_day=$2",
    )
    .bind(branch_id)
    .bind(business_day)
    .fetch_one(&mut *tx)
    .await?;

    let order_id = Uuid::new_v4();
    let order_num = gen_doc_number("ORD");
    let ins = sqlx::query(
        "INSERT INTO mise_restaurant_orders
         (id, organization_id, company_id, branch_id, warehouse_id, register_id, shift_id,
          table_id, order_type, queue_number, business_day, number, status, guests_count,
          waiter_id, idempotency_key, notes)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,'open',$13,$14,$15,$16)",
    )
    .bind(order_id)
    .bind(scope.organization_id)
    .bind(scope.company_id)
    .bind(branch_id)
    .bind(wh_id)
    .bind(register_id)
    .bind(shift_id)
    .bind(table_id)
    .bind(&order_type)
    .bind(next_queue)
    .bind(business_day)
    .bind(&order_num)
    .bind(guests_count)
    .bind(user.id)
    .bind(&idem)
    .bind(opt_str(&body, "notes"))
    .execute(&mut *tx)
    .await;
    if let Err(e) = ins {
        if is_unique_violation(&e) && !idem.is_empty() {
            return Err(AppError::Conflict("Duplicate idempotency_key.".into()));
        }
        return Err(e.into());
    }

    if let Some(lines) = body.get("lines").and_then(|v| v.as_array()) {
        if !lines.is_empty() {
            insert_order_lines_tx(&mut tx, order_id, scope.company_id, lines).await?;
        }
    }

    let send_now = body
        .get("send_to_kitchen")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if send_now {
        let updated = sqlx::query(
            "UPDATE mise_restaurant_order_lines
             SET kds_status='queued', sent_to_kitchen_at=now(), updated_at=now()
             WHERE order_id=$1 AND kds_status='draft'",
        )
        .bind(order_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if updated > 0 {
            sqlx::query("UPDATE mise_restaurant_orders SET status='in_kitchen', updated_at=now() WHERE id=$1")
                .bind(order_id)
                .execute(&mut *tx)
                .await?;
        }
    }

    record_audit_event_tx(
        &mut tx,
        "restaurant.order_opened",
        "restaurant_order",
        &order_id.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(branch_id),
        json!({ "number": order_num, "order_type": order_type, "queue_number": next_queue, "table_id": table_id }),
    )
    .await?;

    tx.commit().await?;
    let include_cost = can_view_cost(&state, user.id, &scope).await?;
    state
        .publish_branch_event(
            branch_id,
            if send_now {
                "kds_ticket_new"
            } else {
                "table_updated"
            },
            json!({ "order_id": order_id, "table_id": table_id, "queue_number": next_queue }),
        )
        .await;
    Ok((
        StatusCode::CREATED,
        Json(fetch_order_dto(&state.pool, order_id, include_cost).await?),
    ))
}

pub async fn orders_add_lines(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let oid = parse_uuid_param(&id, "id")?;
    let raw_lines = body
        .get("lines")
        .and_then(|v| v.as_array())
        .ok_or_else(|| AppError::field_error("lines", "lines array is required."))?;
    if raw_lines.is_empty() {
        return Err(AppError::BadRequest("lines array cannot be empty.".into()));
    }

    let mut tx = state.pool.begin().await?;
    let (branch_id, company_id, status): (Uuid, Uuid, String) = sqlx::query_as(
        "SELECT branch_id, company_id, status FROM mise_restaurant_orders WHERE id=$1 FOR UPDATE",
    )
    .bind(oid)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Order not found.".into()))?;
    let scope = require_branch_perm(&state, &user, branch_id, "pos.sell").await?;
    if status == "closed" || status == "cancelled" {
        return Err(AppError::Conflict(
            "Cannot add lines to a closed order.".into(),
        ));
    }
    insert_order_lines_tx(&mut tx, oid, company_id, raw_lines).await?;
    tx.commit().await?;

    let include_cost = can_view_cost(&state, user.id, &scope).await?;
    state
        .publish_branch_event(branch_id, "table_updated", json!({ "order_id": oid }))
        .await;
    Ok(Json(fetch_order_dto(&state.pool, oid, include_cost).await?))
}

pub async fn orders_send_to_kitchen(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let oid = parse_uuid_param(&id, "id")?;

    let mut tx = state.pool.begin().await?;
    let (branch_id, table_id, queue_number, status): (Uuid, Option<Uuid>, i32, String) =
        sqlx::query_as(
            "SELECT branch_id, table_id, queue_number, status FROM mise_restaurant_orders WHERE id=$1 FOR UPDATE",
        )
        .bind(oid)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| AppError::NotFound("Order not found.".into()))?;
    let scope = require_branch_perm(&state, &user, branch_id, "pos.sell").await?;
    if status == "closed" || status == "cancelled" {
        return Err(AppError::Conflict("Order is already closed.".into()));
    }

    let moved = sqlx::query(
        "UPDATE mise_restaurant_order_lines
         SET kds_status='queued', sent_to_kitchen_at=now(), updated_at=now()
         WHERE order_id=$1 AND kds_status='draft'",
    )
    .bind(oid)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if moved > 0 {
        sqlx::query(
            "UPDATE mise_restaurant_orders SET status='in_kitchen', updated_at=now() WHERE id=$1",
        )
        .bind(oid)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;

    let include_cost = can_view_cost(&state, user.id, &scope).await?;
    if moved > 0 {
        state
            .publish_branch_event(
                branch_id,
                "kds_ticket_new",
                json!({ "order_id": oid, "table_id": table_id, "queue_number": queue_number, "sent_lines": moved }),
            )
            .await;
    }
    Ok(Json(fetch_order_dto(&state.pool, oid, include_cost).await?))
}

pub async fn orders_void_line(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((order_id_raw, line_id_raw)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let oid = parse_uuid_param(&order_id_raw, "id")?;
    let lid = parse_uuid_param(&line_id_raw, "line_id")?;
    let reason = opt_str(&body, "reason");
    let override_token = opt_str(&body, "manager_override_token");

    let mut tx = state.pool.begin().await?;
    let (org_id, comp_id, branch_id, order_num): (Uuid, Uuid, Uuid, String) = sqlx::query_as(
        "SELECT organization_id, company_id, branch_id, number FROM mise_restaurant_orders WHERE id=$1 FOR UPDATE",
    )
    .bind(oid)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Order not found.".into()))?;
    let scope = require_branch_perm(&state, &user, branch_id, "pos.sell").await?;

    let (kds_status, settled_qty, line_total, prod_name): (String, Decimal, Decimal, String) =
        sqlx::query_as(
            "SELECT kds_status, settled_qty, line_total, product_name_snap
             FROM mise_restaurant_order_lines WHERE id=$1 AND order_id=$2 FOR UPDATE",
        )
        .bind(lid)
        .bind(oid)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| AppError::NotFound("Order line not found.".into()))?;
    if kds_status == "voided" {
        return Err(AppError::Conflict("Line is already voided.".into()));
    }
    if settled_qty > ZERO {
        return Err(AppError::Conflict(
            "Cannot void a paid line; process a POS refund instead.".into(),
        ));
    }

    let after_prep = matches!(kds_status.as_str(), "preparing" | "ready" | "served");
    let mut approved_by: Option<Uuid> = None;
    if after_prep {
        if reason.is_empty() {
            return Err(AppError::field_error(
                "reason",
                "Reason is required when voiding after kitchen preparation started.",
            ));
        }
        if !override_token.is_empty() {
            let (aid, _) = verify_manager_override_token(
                &state.config.secret_key,
                &override_token,
                branch_id,
                "void_after_prep",
            )?;
            approved_by = Some(aid);
        } else if user_has_permission(
            &state.pool,
            user.id,
            "pos.void_after_prep",
            Some(org_id),
            Some(branch_id),
        )
        .await?
        {
            approved_by = Some(user.id);
        } else {
            return Err(AppError::Forbidden(
                "Manager PIN override required to void after preparation started.".into(),
            ));
        }
    }

    sqlx::query(
        "UPDATE mise_restaurant_order_lines
         SET kds_status='voided', voided_at=now(), voided_by_id=$1, void_approved_by_id=$2,
             void_reason=$3, updated_at=now()
         WHERE id=$4",
    )
    .bind(user.id)
    .bind(approved_by)
    .bind(&reason)
    .bind(lid)
    .execute(&mut *tx)
    .await?;

    let remaining_active: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_restaurant_order_lines WHERE order_id=$1 AND kds_status <> 'voided'",
    )
    .bind(oid)
    .fetch_one(&mut *tx)
    .await?;
    let mut table_released = false;
    if remaining_active == 0 {
        let settled_cnt: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM mise_restaurant_order_lines WHERE order_id=$1 AND settled_qty > 0",
        )
        .bind(oid)
        .fetch_one(&mut *tx)
        .await?;
        let next_ord_status = if settled_cnt > 0 {
            "closed"
        } else {
            "cancelled"
        };
        sqlx::query(
            "UPDATE mise_restaurant_orders SET status=$1, closed_at=now(), updated_at=now() WHERE id=$2",
        )
        .bind(next_ord_status)
        .bind(oid)
        .execute(&mut *tx)
        .await?;
        table_released = true;
    }

    let action = if after_prep {
        "restaurant.line_voided_after_prep"
    } else {
        "restaurant.line_voided"
    };
    record_audit_event_tx(
        &mut tx,
        action,
        "restaurant_order_line",
        &lid.to_string(),
        Some(user.id),
        &user.email,
        Some(org_id),
        Some(comp_id),
        Some(branch_id),
        json!({
            "order_id": oid,
            "order_number": order_num,
            "product_name": prod_name,
            "previous_kds_status": kds_status,
            "line_total": fmt2(line_total),
            "reason": reason,
            "approved_by": approved_by,
        }),
    )
    .await?;

    tx.commit().await?;
    let include_cost = can_view_cost(&state, user.id, &scope).await?;
    state
        .publish_branch_event(
            branch_id,
            "kds_line_status",
            json!({ "order_id": oid, "line_id": lid, "kds_status": "voided" }),
        )
        .await;
    if table_released {
        state
            .publish_branch_event(branch_id, "table_updated", json!({ "order_id": oid }))
            .await;
    }
    Ok(Json(fetch_order_dto(&state.pool, oid, include_cost).await?))
}

pub async fn orders_checkout(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let oid = parse_uuid_param(&id, "id")?;
    let idem = opt_str(&body, "idempotency_key");

    if !idem.is_empty() {
        if let Some(existing_sale_id) = sqlx::query_scalar::<_, Uuid>(
            "SELECT s.id FROM mise_pos_sales s
             JOIN mise_restaurant_orders o ON o.id = s.restaurant_order_id
             WHERE o.id=$1 AND s.idempotency_key=$2 LIMIT 1",
        )
        .bind(oid)
        .bind(&idem)
        .fetch_optional(&state.pool)
        .await?
        {
            return Ok(Json(json!({
                "sale_id": existing_sale_id,
                "order_id": oid,
                "replayed": true,
            })));
        }
    }

    let mut tx = state.pool.begin().await?;
    #[derive(sqlx::FromRow)]
    struct OrdLock {
        organization_id: Uuid,
        company_id: Uuid,
        branch_id: Uuid,
        warehouse_id: Uuid,
        register_id: Uuid,
        shift_id: Uuid,
        table_id: Option<Uuid>,
        order_type: String,
        queue_number: i32,
        number: String,
        status: String,
    }
    let ord: OrdLock = sqlx::query_as(
        "SELECT organization_id, company_id, branch_id, warehouse_id, register_id, shift_id,
                table_id, order_type, queue_number, number, status
         FROM mise_restaurant_orders WHERE id=$1 FOR UPDATE",
    )
    .bind(oid)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Order not found.".into()))?;
    let scope = require_branch_perm(&state, &user, ord.branch_id, "pos.sell").await?;
    if ord.status == "closed" || ord.status == "cancelled" {
        return Err(AppError::Conflict("Order is already closed.".into()));
    }

    // Active shift check on register (allow paying in current open shift if order spanned shift)
    let active_shift_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM mise_pos_shifts WHERE register_id=$1 AND status='open' LIMIT 1",
    )
    .bind(ord.register_id)
    .fetch_optional(&mut *tx)
    .await?
    .unwrap_or(ord.shift_id);

    let mode = {
        let m = opt_str(&body, "mode");
        if m.is_empty() {
            "full".to_string()
        } else {
            m
        }
    };

    #[derive(sqlx::FromRow)]
    struct OLine {
        id: Uuid,
        product_id: Uuid,
        variant_id: Uuid,
        product_name_snap: String,
        variant_name_snap: String,
        sku_snap: String,
        product_type_snap: String,
        qty: Decimal,
        settled_qty: Decimal,
        unit_price: Decimal,
        line_total: Decimal,
        guest_no: i32,
        kds_status: String,
    }
    let all_lines: Vec<OLine> = sqlx::query_as(
        "SELECT id, product_id, variant_id, product_name_snap, variant_name_snap, sku_snap, product_type_snap,
                qty, settled_qty, unit_price, line_total, guest_no, kds_status
         FROM mise_restaurant_order_lines
         WHERE order_id=$1 AND kds_status <> 'voided'
         ORDER BY variant_id ASC, id ASC FOR UPDATE",
    )
    .bind(oid)
    .fetch_all(&mut *tx)
    .await?;

    let mut targets: Vec<(Uuid, Decimal)> = Vec::new();
    match mode.as_str() {
        "by_guest" => {
            let gno = body.get("guest_no").and_then(|v| v.as_i64()).unwrap_or(1) as i32;
            for l in &all_lines {
                let rem = q4(l.qty - l.settled_qty);
                if l.guest_no == gno && rem > ZERO {
                    targets.push((l.id, rem));
                }
            }
        }
        "by_lines" => {
            let arr = body
                .get("lines")
                .and_then(|v| v.as_array())
                .ok_or_else(|| AppError::field_error("lines", "Expected lines array."))?;
            for it in arr {
                let lid = parse_uuid_param(&opt_str(it, "order_line_id"), "order_line_id")?;
                let qty = parse_qty_gt0(it.get("qty").unwrap_or(&json!("0")), "qty")?;
                targets.push((lid, qty));
            }
        }
        _ => {
            for l in &all_lines {
                let rem = q4(l.qty - l.settled_qty);
                if rem > ZERO {
                    targets.push((l.id, rem));
                }
            }
        }
    }
    if targets.is_empty() {
        return Err(AppError::BadRequest(
            "No unsettled order lines to pay.".into(),
        ));
    }

    let line_map: HashMap<Uuid, &OLine> = all_lines.iter().map(|l| (l.id, l)).collect();
    let mut sale_total = ZERO;
    let mut target_items = Vec::with_capacity(targets.len());
    for (lid, settle_qty) in targets {
        let l = line_map
            .get(&lid)
            .ok_or_else(|| AppError::BadRequest("Invalid order line id.".into()))?;
        let rem = q4(l.qty - l.settled_qty);
        if settle_qty > rem {
            return Err(AppError::BadRequest(format!(
                "Cannot settle {settle_qty} for {}; only {rem} remaining.",
                l.product_name_snap
            )));
        }
        // Final-unit penny-exact rounding policy
        let already_settled_amt: Decimal = sqlx::query_scalar(
            "SELECT COALESCE(SUM(line_total), 0)::numeric(18,4) FROM mise_pos_sale_lines WHERE restaurant_order_line_id=$1",
        )
        .bind(lid)
        .fetch_one(&mut *tx)
        .await?;
        let line_amt = if settle_qty == rem {
            q2((l.line_total - already_settled_amt).max(ZERO))
        } else {
            q2(l.unit_price * settle_qty)
        };
        sale_total = q2(sale_total + line_amt);
        target_items.push((l.id, settle_qty, line_amt));
    }

    // Validate payments
    let payments_arr = body
        .get("payments")
        .and_then(|v| v.as_array())
        .ok_or_else(|| AppError::field_error("payments", "Payments array is required."))?;
    let mut paid_cash = ZERO;
    let mut paid_card = ZERO;
    let mut total_tendered_cash = ZERO;
    let mut total_change = ZERO;
    let mut parsed_payments: Vec<(String, Decimal, Decimal, Decimal)> = Vec::new();
    for p in payments_arr {
        let method = opt_str(p, "method");
        if method != "cash" && method != "card" {
            return Err(AppError::field_error("method", "Must be cash or card."));
        }
        let amount = parse_money_ge0(p, "amount", false)?;
        if amount <= ZERO {
            return Err(AppError::field_error("amount", "Payment must be > 0."));
        }
        let tendered = if method == "cash" {
            parse_money_ge0(p, "tendered_amount", true)?.max(amount)
        } else {
            amount
        };
        let change = if method == "cash" {
            q2((tendered - amount).max(ZERO))
        } else {
            ZERO
        };
        if method == "cash" {
            paid_cash = q2(paid_cash + amount);
            total_tendered_cash = q2(total_tendered_cash + tendered);
            total_change = q2(total_change + change);
        } else {
            paid_card = q2(paid_card + amount);
        }
        parsed_payments.push((method, amount, tendered, change));
    }
    let paid_sum = q2(paid_cash + paid_card);
    if paid_sum != sale_total {
        return Err(AppError::BadRequest(format!(
            "Payment total ({paid_sum}) must equal check amount ({sale_total})."
        )));
    }

    let currency: String = sqlx::query_scalar("SELECT currency FROM mise_companies WHERE id=$1")
        .bind(ord.company_id)
        .fetch_one(&mut *tx)
        .await?;
    let sale_id = Uuid::new_v4();
    let sale_num = gen_doc_number("CHK");
    let now = Utc::now();

    sqlx::query(
        "INSERT INTO mise_pos_sales
         (id, organization_id, company_id, branch_id, warehouse_id, register_id, shift_id, cashier_id,
          number, status, currency, subtotal, total_amount, paid_cash, paid_card, cash_tendered, cash_change,
          total_cost, is_simulated_payment, idempotency_key, restaurant_order_id, order_type, queue_number, completed_at)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,'completed',$10,$11,$11,$12,$13,$14,$15,0,true,$16,$17,$18,$19,$20)",
    )
    .bind(sale_id)
    .bind(ord.organization_id)
    .bind(ord.company_id)
    .bind(ord.branch_id)
    .bind(ord.warehouse_id)
    .bind(ord.register_id)
    .bind(active_shift_id)
    .bind(user.id)
    .bind(&sale_num)
    .bind(&currency)
    .bind(sale_total)
    .bind(paid_cash)
    .bind(paid_card)
    .bind(total_tendered_cash)
    .bind(total_change)
    .bind(&idem)
    .bind(oid)
    .bind(&ord.order_type)
    .bind(ord.queue_number)
    .bind(now)
    .execute(&mut *tx)
    .await?;

    let main_loc_id = get_default_location_tx(&mut tx, ord.warehouse_id, "main").await?;
    let loc = load_location_ctx_tx(&mut tx, main_loc_id).await?;
    let mut sale_total_cost = ZERO;
    let mut queued_for_kds = 0usize;

    for (lid, settle_qty, line_amt) in target_items {
        let l = line_map[&lid];
        let (has_recipe, full_bom_cost) = deduct_order_line_bom_tx(&mut tx, lid, user.id).await?;
        let (track_inv, uom_sym): (bool, String) = sqlx::query_as(
            "SELECT p.track_inventory, u.symbol FROM mise_products p JOIN mise_uoms u ON u.id = p.base_uom_id WHERE p.id=$1",
        )
        .bind(l.product_id)
        .fetch_one(&mut *tx)
        .await?;

        let mods_names: Vec<String> = sqlx::query_scalar(
            "SELECT modifier_name_snap FROM mise_restaurant_order_line_modifiers WHERE order_line_id=$1 ORDER BY id ASC",
        )
        .bind(lid)
        .fetch_all(&mut *tx)
        .await?;
        let mods_summary = mods_names.join(", ");

        let sale_line_id = Uuid::new_v4();
        let (line_unit_cost, line_cost, mov_id, bom_pre_deducted) = if has_recipe {
            let pro_rata = if l.qty > ZERO {
                q4(full_bom_cost * settle_qty / l.qty)
            } else {
                ZERO
            };
            let uc = if settle_qty > ZERO {
                q4(pro_rata / settle_qty)
            } else {
                ZERO
            };
            (uc, pro_rata, None, true)
        } else if track_inv {
            let (mid, uc, tc, _) = issue_stock_fifo_tx(
                &mut tx,
                &loc,
                l.product_id,
                l.variant_id,
                &l.sku_snap,
                settle_qty,
                "sale",
                "pos_sale",
                &sale_id.to_string(),
                &sale_num,
                &format!("rest-sale:{sale_line_id}:out"),
                false,
                false,
                Some(now),
                &format!("Restaurant sale {sale_num}"),
                Some(user.id),
            )
            .await?;
            (uc, tc, Some(mid), false)
        } else {
            (ZERO, ZERO, None, false)
        };

        sale_total_cost = q4(sale_total_cost + line_cost);
        sqlx::query(
            "INSERT INTO mise_pos_sale_lines
             (id, sale_id, product_id, variant_id, product_name_snap, variant_name_snap, sku_snap, product_type_snap,
              track_inventory_snap, uom_symbol_snap, qty, unit_price, line_total, unit_cost, line_cost,
              stock_movement_id, restaurant_order_line_id, modifiers_summary, bom_pre_deducted)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19)",
        )
        .bind(sale_line_id)
        .bind(sale_id)
        .bind(l.product_id)
        .bind(l.variant_id)
        .bind(&l.product_name_snap)
        .bind(&l.variant_name_snap)
        .bind(&l.sku_snap)
        .bind(&l.product_type_snap)
        .bind(track_inv && !has_recipe)
        .bind(&uom_sym)
        .bind(settle_qty)
        .bind(l.unit_price)
        .bind(line_amt)
        .bind(line_unit_cost)
        .bind(line_cost)
        .bind(mov_id)
        .bind(lid)
        .bind(&mods_summary)
        .bind(bom_pre_deducted)
        .execute(&mut *tx)
        .await?;

        if l.kds_status == "draft" && (has_recipe || l.product_type_snap == "dish") {
            sqlx::query(
                "UPDATE mise_restaurant_order_lines
                 SET settled_qty = settled_qty + $1, kds_status = 'queued',
                     sent_to_kitchen_at = COALESCE(sent_to_kitchen_at, $2), updated_at = $2
                 WHERE id = $3",
            )
            .bind(settle_qty)
            .bind(now)
            .bind(lid)
            .execute(&mut *tx)
            .await?;
            queued_for_kds += 1;
        } else {
            sqlx::query(
                "UPDATE mise_restaurant_order_lines SET settled_qty = settled_qty + $1, updated_at=$2 WHERE id=$3",
            )
            .bind(settle_qty)
            .bind(now)
            .bind(lid)
            .execute(&mut *tx)
            .await?;
        }
    }

    sqlx::query("UPDATE mise_pos_sales SET total_cost=$1 WHERE id=$2")
        .bind(q4(sale_total_cost))
        .bind(sale_id)
        .execute(&mut *tx)
        .await?;

    for (idx, (method, amount, tendered, change)) in parsed_payments.into_iter().enumerate() {
        sqlx::query(
            "INSERT INTO mise_pos_payments
             (id, organization_id, company_id, branch_id, shift_id, sale_id, method, direction,
              amount, tendered_amount, change_amount, is_simulated, status, actor_id, idempotency_key)
             VALUES ($1,$2,$3,$4,$5,$6,$7,'in',$8,$9,$10,true,'confirmed',$11,$12)",
        )
        .bind(Uuid::new_v4())
        .bind(ord.organization_id)
        .bind(ord.company_id)
        .bind(ord.branch_id)
        .bind(active_shift_id)
        .bind(sale_id)
        .bind(&method)
        .bind(amount)
        .bind(tendered)
        .bind(change)
        .bind(user.id)
        .bind(format!("rest-pay:{sale_id}:{idx}"))
        .execute(&mut *tx)
        .await?;
    }

    // Close order if all non-voided lines are fully settled
    let remaining_lines: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_restaurant_order_lines
         WHERE order_id=$1 AND kds_status <> 'voided' AND settled_qty < qty",
    )
    .bind(oid)
    .fetch_one(&mut *tx)
    .await?;
    let next_status = if remaining_lines == 0 {
        "closed"
    } else {
        "partially_paid"
    };
    sqlx::query(
        "UPDATE mise_restaurant_orders SET status=$1, closed_at=CASE WHEN $1='closed' THEN now() ELSE closed_at END, updated_at=now() WHERE id=$2",
    )
    .bind(next_status)
    .bind(oid)
    .execute(&mut *tx)
    .await?;

    record_audit_event_tx(
        &mut tx,
        "restaurant.order_checked_out",
        "pos_sale",
        &sale_id.to_string(),
        Some(user.id),
        &user.email,
        Some(ord.organization_id),
        Some(ord.company_id),
        Some(ord.branch_id),
        json!({
            "order_id": oid,
            "order_number": ord.number,
            "sale_number": sale_num,
            "queue_number": ord.queue_number,
            "order_type": ord.order_type,
            "mode": mode,
            "total_amount": fmt2(sale_total),
        }),
    )
    .await?;

    tx.commit().await?;
    if queued_for_kds > 0 {
        state
            .publish_branch_event(
                ord.branch_id,
                "kds_ticket_new",
                json!({ "order_id": oid, "table_id": ord.table_id, "queue_number": ord.queue_number, "sent_lines": queued_for_kds }),
            )
            .await;
    }
    state
        .publish_branch_event(
            ord.branch_id,
            "table_updated",
            json!({ "order_id": oid, "table_id": ord.table_id, "status": next_status }),
        )
        .await;
    let include_cost = can_view_cost(&state, user.id, &scope).await?;
    Ok(Json(json!({
        "sale_id": sale_id,
        "sale_number": sale_num,
        "queue_number": ord.queue_number,
        "order_type": ord.order_type,
        "order_status": next_status,
        "total_amount": fmt2(sale_total),
        "paid_cash": fmt2(paid_cash),
        "paid_card": fmt2(paid_card),
        "cash_change": fmt2(total_change),
        "order": fetch_order_dto(&state.pool, oid, include_cost).await?,
    })))
}

// ---------- KDS (strictly ZERO prices, costs, or payments!) ----------

pub async fn kds_tickets(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BranchQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(q.branch_id.as_deref().unwrap_or(""), "branch_id")?;
    let _ = require_kitchen_view_perm(&state, &user, branch_id).await?;
    let station_filter = q
        .station
        .as_deref()
        .filter(|s| !s.is_empty() && *s != "all")
        .map(str::to_string);

    #[derive(sqlx::FromRow)]
    struct KLine {
        order_id: Uuid,
        order_number: String,
        order_type: String,
        queue_number: i32,
        table_name: Option<String>,
        waiter_name: String,
        line_id: Uuid,
        product_name: String,
        qty: Decimal,
        course_no: i32,
        prep_station: String,
        kds_status: String,
        notes: String,
        sent_to_kitchen_at: Option<DateTime<Utc>>,
    }
    let rows: Vec<KLine> = sqlx::query_as(
        "SELECT o.id AS order_id, o.number AS order_number, o.order_type, o.queue_number,
                t.name AS table_name, u.full_name AS waiter_name,
                l.id AS line_id, l.product_name_snap AS product_name, l.qty,
                l.course_no, l.prep_station, l.kds_status, l.notes, l.sent_to_kitchen_at
         FROM mise_restaurant_order_lines l
         JOIN mise_restaurant_orders o ON o.id = l.order_id
         LEFT JOIN mise_dining_tables t ON t.id = o.table_id
         JOIN mise_users u ON u.id = o.waiter_id
         WHERE o.branch_id = $1
           AND l.kds_status IN ('queued', 'preparing', 'ready')
           AND ($2::text IS NULL OR l.prep_station = $2)
         ORDER BY COALESCE(l.sent_to_kitchen_at, l.created_at) ASC, l.id ASC",
    )
    .bind(branch_id)
    .bind(&station_filter)
    .fetch_all(&state.pool)
    .await?;

    let line_ids: Vec<Uuid> = rows.iter().map(|r| r.line_id).collect();
    let mut mods_by_line: HashMap<Uuid, Vec<String>> = HashMap::new();
    if !line_ids.is_empty() {
        let mrows: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT order_line_id, modifier_name_snap FROM mise_restaurant_order_line_modifiers
             WHERE order_line_id = ANY($1) ORDER BY id ASC",
        )
        .bind(&line_ids)
        .fetch_all(&state.pool)
        .await?;
        for (lid, mname) in mrows {
            mods_by_line.entry(lid).or_default().push(mname);
        }
    }

    let now = Utc::now();
    let mut order_pos: Vec<Uuid> = Vec::new();
    let mut tickets: HashMap<Uuid, Value> = HashMap::new();
    for r in rows {
        let entry = tickets.entry(r.order_id).or_insert_with(|| {
            order_pos.push(r.order_id);
            let sent = r.sent_to_kitchen_at.unwrap_or(now);
            let label = match (&r.table_name, r.order_type.as_str()) {
                (Some(tn), _) => tn.clone(),
                (None, "takeaway") => format!("#{}", r.queue_number),
                _ => format!("#{}", r.queue_number),
            };
            json!({
                "order_id": r.order_id,
                "order_number": r.order_number,
                "order_type": r.order_type,
                "queue_number": r.queue_number,
                "label": label,
                "waiter_name": r.waiter_name,
                "sent_at": sent.to_rfc3339(),
                "elapsed_seconds": (now - sent).num_seconds().max(0),
                "lines": [],
            })
        });
        if let Some(arr) = entry.get_mut("lines").and_then(|v| v.as_array_mut()) {
            arr.push(json!({
                "line_id": r.line_id,
                "product_name": r.product_name,
                "qty": fmt4(r.qty),
                "course_no": r.course_no,
                "prep_station": r.prep_station,
                "kds_status": r.kds_status,
                "notes": r.notes,
                "modifiers": mods_by_line.remove(&r.line_id).unwrap_or_default(),
                "sent_at": r.sent_to_kitchen_at.map(|d| d.to_rfc3339()),
            }));
        }
    }
    let out: Vec<Value> = order_pos
        .into_iter()
        .filter_map(|id| tickets.remove(&id))
        .collect();
    Ok(Json(json!({ "branch_id": branch_id, "tickets": out })))
}

pub async fn kds_line_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(line_id_raw): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let lid = parse_uuid_param(&line_id_raw, "line_id")?;
    let next = opt_str(&body, "status");
    if !matches!(next.as_str(), "preparing" | "ready" | "served") {
        return Err(AppError::field_error(
            "status",
            "Must be preparing, ready, or served.",
        ));
    }

    let mut tx = state.pool.begin().await?;
    let (oid, branch_id, table_id, queue_number, prod_name, cur_status): (
        Uuid,
        Uuid,
        Option<Uuid>,
        i32,
        String,
        String,
    ) = sqlx::query_as(
        "SELECT o.id, o.branch_id, o.table_id, o.queue_number, l.product_name_snap, l.kds_status
         FROM mise_restaurant_order_lines l
         JOIN mise_restaurant_orders o ON o.id = l.order_id
         WHERE l.id = $1 FOR UPDATE",
    )
    .bind(lid)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Order line not found.".into()))?;
    if next == "served" {
        let scope = assert_branch_access(&state.pool, &user, branch_id).await?;
        let ok = user_has_permission(
            &state.pool,
            user.id,
            "kitchen.manage",
            Some(scope.organization_id),
            Some(branch_id),
        )
        .await?
            || user_has_permission(
                &state.pool,
                user.id,
                "inventory.manage",
                Some(scope.organization_id),
                Some(branch_id),
            )
            .await?
            || user_has_permission(
                &state.pool,
                user.id,
                "pos.sell",
                Some(scope.organization_id),
                Some(branch_id),
            )
            .await?
            || user_has_permission(
                &state.pool,
                user.id,
                "tables.manage",
                Some(scope.organization_id),
                Some(branch_id),
            )
            .await?;
        if !ok {
            return Err(AppError::Forbidden(
                "Permission 'kitchen.manage', 'pos.sell', or 'tables.manage' is required to mark served.".into(),
            ));
        }
    } else {
        let _ = require_kitchen_manage_perm(&state, &user, branch_id).await?;
    }
    if cur_status == "voided" {
        return Err(AppError::Conflict("Line has been voided.".into()));
    }

    let mut bom_shortfall = false;
    if next == "preparing" || (next == "ready" && cur_status == "queued") {
        let _ = deduct_order_line_bom_tx(&mut tx, lid, user.id).await?;
        let sf: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM mise_bom_shortfalls WHERE order_line_id=$1 AND resolved=false",
        )
        .bind(lid)
        .fetch_one(&mut *tx)
        .await?;
        bom_shortfall = sf > 0;
    }

    let now = Utc::now();
    match next.as_str() {
        "preparing" => {
            sqlx::query("UPDATE mise_restaurant_order_lines SET kds_status='preparing', prep_started_at=COALESCE(prep_started_at,$1), updated_at=$1 WHERE id=$2")
                .bind(now).bind(lid).execute(&mut *tx).await?;
        }
        "ready" => {
            sqlx::query("UPDATE mise_restaurant_order_lines SET kds_status='ready', prep_started_at=COALESCE(prep_started_at,$1), ready_at=COALESCE(ready_at,$1), updated_at=$1 WHERE id=$2")
                .bind(now).bind(lid).execute(&mut *tx).await?;
            let remaining_cooking: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM mise_restaurant_order_lines
                 WHERE order_id=$1 AND kds_status IN ('draft','queued','preparing')",
            )
            .bind(oid)
            .fetch_one(&mut *tx)
            .await?;
            if remaining_cooking == 0 {
                sqlx::query(
                    "UPDATE mise_restaurant_orders SET status='ready', updated_at=now()
                     WHERE id=$1 AND status NOT IN ('closed','cancelled','partially_paid')",
                )
                .bind(oid)
                .execute(&mut *tx)
                .await?;
            }
        }
        "served" => {
            sqlx::query("UPDATE mise_restaurant_order_lines SET kds_status='served', served_at=COALESCE(served_at,$1), updated_at=$1 WHERE id=$2")
                .bind(now).bind(lid).execute(&mut *tx).await?;
        }
        _ => {}
    }

    tx.commit().await?;

    let ev_type = if next == "ready" {
        "kds_line_ready"
    } else {
        "kds_line_status"
    };
    state
        .publish_branch_event(
            branch_id,
            ev_type,
            json!({
                "order_id": oid,
                "line_id": lid,
                "table_id": table_id,
                "queue_number": queue_number,
                "product_name": prod_name,
                "kds_status": next,
            }),
        )
        .await;
    if bom_shortfall {
        state
            .publish_branch_event(branch_id, "bom_shortfall", json!({ "order_line_id": lid }))
            .await;
    }

    Ok(Json(json!({
        "line_id": lid,
        "order_id": oid,
        "kds_status": next,
        "bom_shortfall": bom_shortfall,
    })))
}
