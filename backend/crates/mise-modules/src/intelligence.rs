//! Sprint 05 Tier-1 Local Intelligence (pure Rust + PostgreSQL, $0 inference cost).
//!
//! Endpoints:
//! - 1-tap Upsell recommendations (co-occurrence + complementary category fallback)
//! - Anti-fraud & leakage radar (void_after_prep, skewer_variance, bom_shortfall, cash_discrepancy, price_spike)
//! - BCG Menu Engineering Matrix on real FIFO COGS
//! - Procurement Forecast (28-day usage rate minus stock & open POs)

use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::Json;
use chrono::{DateTime, Utc};
use mise_core::decimal::{fmt2, fmt4, q2, q4, ZERO};
use mise_core::rbac::user_has_permission;
use mise_core::tenancy::{assert_branch_access, parse_uuid_param};
use mise_core::{AppError, AppResult};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::PgPool;
use uuid::Uuid;

use crate::pos::{can_view_cost, require_branch_perm};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct UpsellQuery {
    pub branch_id: Option<String>,
    pub variant_ids: Option<String>,
}

pub async fn upsell(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<UpsellQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(q.branch_id.as_deref().unwrap_or(""), "branch_id")?;
    let scope = require_branch_perm(&state, &user, branch_id, "pos.sell").await?;

    let cart_vids: Vec<Uuid> = q
        .variant_ids
        .as_deref()
        .unwrap_or("")
        .split(',')
        .filter_map(|s| Uuid::parse_str(s.trim()).ok())
        .collect();

    let mut recs: Vec<(Uuid, Uuid, String, String, Decimal, String)> = Vec::new();
    // 1. Historical co-occurrence from completed POS sales (last 60 days)
    if !cart_vids.is_empty() {
        recs = sqlx::query_as(
            "SELECT v.id, p.id, p.name, v.sku, COALESCE(v.retail_price, p.retail_price)::numeric(18,4), 'co_occurrence'::text
             FROM mise_pos_sale_lines a
             JOIN mise_pos_sale_lines b ON b.sale_id = a.sale_id AND b.variant_id <> a.variant_id
             JOIN mise_pos_sales s ON s.id = a.sale_id
             JOIN mise_product_variants v ON v.id = b.variant_id
             JOIN mise_products p ON p.id = v.product_id
             WHERE s.branch_id = $1 AND s.status = 'completed'
               AND s.completed_at >= now() - interval '60 days'
               AND a.variant_id = ANY($2)
               AND NOT (b.variant_id = ANY($2))
               AND p.is_active = true AND p.is_archived = false
               AND p.product_type NOT IN ('ingredient', 'semi_finished')
             GROUP BY v.id, p.id, p.name, v.sku, v.retail_price, p.retail_price
             ORDER BY COUNT(*) DESC, p.retail_price DESC
             LIMIT 4",
        )
        .bind(branch_id)
        .bind(&cart_vids)
        .fetch_all(&state.pool)
        .await?;
    }

    // 2. Smart complementary fallback for fresh branches (e.g. Döner -> Ayran / Fries / Soup)
    if recs.len() < 4 {
        let mut exclude = cart_vids.clone();
        for r in &recs {
            exclude.push(r.0);
        }
        let need = (4 - recs.len()) as i64;
        let fallback: Vec<(Uuid, Uuid, String, String, Decimal, String)> = sqlx::query_as(
            "SELECT v.id, p.id, p.name, v.sku, COALESCE(v.retail_price, p.retail_price)::numeric(18,4), 'recommended'::text
             FROM mise_product_variants v
             JOIN mise_products p ON p.id = v.product_id
             LEFT JOIN mise_catalog_categories c ON c.id = p.category_id
             WHERE v.company_id = $1
               AND p.is_active = true AND p.is_archived = false
               AND p.product_type IN ('goods', 'dish')
               AND NOT (v.id = ANY($2))
             ORDER BY
               CASE WHEN c.code IN ('drinks', 'sides') THEN 0 ELSE 1 END ASC,
               p.retail_price ASC
             LIMIT $3",
        )
        .bind(scope.company_id)
        .bind(&exclude)
        .bind(need)
        .fetch_all(&state.pool)
        .await?;
        recs.extend(fallback);
    }

    let items: Vec<Value> = recs
        .into_iter()
        .map(|(vid, pid, name, sku, price, reason)| {
            json!({
                "variant_id": vid,
                "product_id": pid,
                "name": name,
                "sku": sku,
                "retail_price": fmt2(price),
                "reason": reason,
            })
        })
        .collect();
    Ok(Json(json!({ "items": items })))
}

#[derive(Debug, Deserialize)]
pub struct IntelQuery {
    pub branch_id: Option<String>,
    pub period: Option<String>,
    pub days: Option<i64>,
}

pub async fn compute_alerts(
    pool: &PgPool,
    branch_id: Uuid,
    include_cost: bool,
) -> AppResult<Value> {
    let mut alerts: Vec<Value> = Vec::new();

    // 1. Voids after kitchen preparation started
    let void_rows: Vec<(String, i64, Decimal)> = sqlx::query_as(
        "SELECT COALESCE(u.full_name, 'Staff'), COUNT(*)::bigint, COALESCE(SUM(l.line_total), 0)::numeric(18,4)
         FROM mise_restaurant_order_lines l
         JOIN mise_restaurant_orders o ON o.id = l.order_id
         LEFT JOIN mise_users u ON u.id = l.voided_by_id
         WHERE o.branch_id=$1 AND l.kds_status='voided' AND l.prep_started_at IS NOT NULL
           AND l.voided_at >= now() - interval '30 days'
         GROUP BY u.full_name",
    )
    .bind(branch_id)
    .fetch_all(pool)
    .await?;
    for (staff, cnt, amt) in void_rows {
        alerts.push(json!({
            "kind": "void_after_prep",
            "severity": if cnt >= 2 { "high" } else { "medium" },
            "title": format!("Отмены после старта готовки: {staff}"),
            "detail": format!("{cnt} поз. на сумму {} ₼ (сырьё списано)", fmt2(amt)),
            "count": cnt,
            "amount": fmt2(amt),
            "route": "/restaurant/skewers",
        }));
    }

    // 2. Skewer yield variance (> 5% or > 0.3 kg shortage)
    type SkewerAlertRow = (String, Decimal, Decimal, Option<Decimal>, DateTime<Utc>);
    let skewer_rows: Vec<SkewerAlertRow> = sqlx::query_as(
        "SELECT number, expected_cooked_kg, COALESCE(variance_kg, 0)::numeric(18,4), variance_value, COALESCE(closed_at, mounted_at)
         FROM mise_skewer_batches
         WHERE branch_id=$1 AND status='closed'
           AND (ABS(COALESCE(variance_kg, 0)) > 0.3 OR (expected_cooked_kg > 0 AND ABS(COALESCE(variance_kg, 0)) / expected_cooked_kg > 0.05))
         ORDER BY closed_at DESC LIMIT 10",
    )
    .bind(branch_id)
    .fetch_all(pool)
    .await?;
    for (num, exp_kg, var_kg, var_val, _ts) in skewer_rows {
        let mut obj = json!({
            "kind": "skewer_variance",
            "severity": if var_kg < Decimal::new(-5, 1) { "high" } else { "medium" },
            "title": format!("Отклонение вертела {num}"),
            "detail": format!("{} кг от расчётных {} кг", fmt4(var_kg), fmt4(exp_kg)),
            "variance_kg": fmt4(var_kg),
            "route": "/restaurant/skewers",
        });
        if include_cost {
            obj["variance_value"] = json!(var_val.map(|v| fmt2(q2(v))));
        }
        alerts.push(obj);
    }

    // 3. Unresolved BOM shortfalls
    let sf_rows: Vec<(String, Decimal, i64)> = sqlx::query_as(
        "SELECT p.name, COALESCE(SUM(sf.shortfall_qty), 0)::numeric(18,4), COUNT(*)::bigint
         FROM mise_bom_shortfalls sf
         JOIN mise_product_variants v ON v.id = sf.ingredient_variant_id
         JOIN mise_products p ON p.id = v.product_id
         WHERE sf.branch_id=$1 AND sf.resolved=false
         GROUP BY p.name",
    )
    .bind(branch_id)
    .fetch_all(pool)
    .await?;
    for (pname, qty, cnt) in sf_rows {
        alerts.push(json!({
            "kind": "bom_shortfall",
            "severity": "medium",
            "title": format!("Нехватка остатка по техкарте: {pname}"),
            "detail": format!("Не списано {} ({cnt} заказ.)", fmt4(qty)),
            "count": cnt,
            "route": "/inventory/balances",
        }));
    }

    // 4. Cash shift discrepancies
    let disc_rows: Vec<(String, Decimal)> = sqlx::query_as(
        "SELECT number, cash_discrepancy FROM mise_pos_shifts
         WHERE branch_id=$1 AND status='closed' AND cash_discrepancy IS NOT NULL AND cash_discrepancy <> 0
         ORDER BY closed_at DESC LIMIT 10",
    )
    .bind(branch_id)
    .fetch_all(pool)
    .await?;
    for (num, disc) in disc_rows {
        alerts.push(json!({
            "kind": "cash_discrepancy",
            "severity": if disc.abs() >= Decimal::from(5) { "high" } else { "medium" },
            "title": format!("Расхождение кассы: {num}"),
            "detail": format!("{} ₼", fmt2(disc)),
            "amount": fmt2(disc),
            "route": "/pos/shifts",
        }));
    }

    // 5. Supplier purchase price spikes (> 10%)
    let spikes: Vec<(String, Decimal, Decimal)> = sqlx::query_as(
        "WITH ranked AS (
             SELECT p.name, grl.unit_cost,
                    LAG(grl.unit_cost) OVER (PARTITION BY grl.variant_id ORDER BY gr.received_at ASC, grl.id ASC) AS prev_cost
             FROM mise_goods_receipt_lines grl
             JOIN mise_goods_receipts gr ON gr.id = grl.goods_receipt_id
             JOIN mise_product_variants v ON v.id = grl.variant_id
             JOIN mise_products p ON p.id = v.product_id
             WHERE gr.branch_id=$1 AND gr.status='posted'
         )
         SELECT name, unit_cost, prev_cost FROM ranked
         WHERE prev_cost IS NOT NULL AND prev_cost > 0 AND unit_cost > prev_cost * 1.10
         LIMIT 10",
    )
    .bind(branch_id)
    .fetch_all(pool)
    .await?;
    if include_cost {
        for (name, cur, prev) in spikes {
            let pct = q2(((cur - prev) / prev) * Decimal::from(100));
            alerts.push(json!({
                "kind": "price_spike",
                "severity": "medium",
                "title": format!("Подорожание закупки: {name} (+{}%)", fmt2(pct)),
                "detail": format!("{} → {} ₼", fmt2(prev), fmt2(cur)),
                "route": "/purchasing/history",
            }));
        }
    }

    let high_count = alerts
        .iter()
        .filter(|a| a.get("severity").and_then(|v| v.as_str()) == Some("high"))
        .count();
    Ok(json!({
        "branch_id": branch_id,
        "total_alerts": alerts.len(),
        "high_severity_count": high_count,
        "alerts": alerts,
    }))
}

pub async fn alerts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<IntelQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(q.branch_id.as_deref().unwrap_or(""), "branch_id")?;
    let scope = assert_branch_access(&state.pool, &user, branch_id).await?;
    let ok = user_has_permission(
        &state.pool,
        user.id,
        "intelligence.view",
        Some(scope.organization_id),
        Some(branch_id),
    )
    .await?
        || user_has_permission(
            &state.pool,
            user.id,
            "finance.view_reports",
            Some(scope.organization_id),
            Some(branch_id),
        )
        .await?;
    if !ok {
        return Err(AppError::Forbidden(
            "Permission 'intelligence.view' or 'finance.view_reports' is required.".into(),
        ));
    }
    let include_cost = can_view_cost(&state, user.id, &scope).await?;
    Ok(Json(
        compute_alerts(&state.pool, branch_id, include_cost).await?,
    ))
}

pub async fn compute_menu_matrix(pool: &PgPool, branch_id: Uuid) -> AppResult<Value> {
    let rows: Vec<(Uuid, String, String, Decimal, Decimal, Decimal)> = sqlx::query_as(
        "SELECT l.product_id, l.product_name_snap, l.sku_snap,
                COALESCE(SUM(l.qty - l.refunded_qty), 0)::numeric(18,4),
                COALESCE(SUM(l.line_total - l.refunded_amount), 0)::numeric(18,4),
                COALESCE(SUM(l.line_cost), 0)::numeric(18,4)
         FROM mise_pos_sale_lines l
         JOIN mise_pos_sales s ON s.id = l.sale_id
         WHERE s.branch_id=$1 AND s.status='completed'
           AND s.completed_at >= now() - interval '30 days'
         GROUP BY l.product_id, l.product_name_snap, l.sku_snap
         HAVING SUM(l.qty - l.refunded_qty) > 0
         ORDER BY SUM(l.qty - l.refunded_qty) DESC",
    )
    .bind(branch_id)
    .fetch_all(pool)
    .await?;

    if rows.is_empty() {
        return Ok(json!({ "branch_id": branch_id, "items": [] }));
    }

    let mut qtys: Vec<Decimal> = rows.iter().map(|r| r.3).collect();
    qtys.sort();
    let median_qty = qtys[qtys.len() / 2];

    let mut margins: Vec<Decimal> = rows
        .iter()
        .map(|r| {
            if r.3 > ZERO {
                q2((r.4 - r.5) / r.3)
            } else {
                ZERO
            }
        })
        .collect();
    margins.sort();
    let median_margin = margins[margins.len() / 2];

    let items: Vec<Value> = rows
        .into_iter()
        .map(|(pid, name, sku, qty, rev, cogs)| {
            let profit = q2(rev - cogs);
            let unit_margin = if qty > ZERO { q2(profit / qty) } else { ZERO };
            let margin_pct = if rev > ZERO {
                Some(fmt2(q2((profit / rev) * Decimal::from(100))))
            } else {
                None
            };
            let high_pop = qty >= median_qty;
            let high_mar = unit_margin >= median_margin;
            let quadrant = match (high_pop, high_mar) {
                (true, true) => "star",
                (true, false) => "plowhorse",
                (false, true) => "puzzle",
                (false, false) => "dog",
            };
            json!({
                "product_id": pid,
                "product_name": name,
                "sku": sku,
                "qty_sold": fmt4(qty),
                "revenue": fmt2(rev),
                "cogs": fmt2(cogs),
                "gross_profit": fmt2(profit),
                "unit_margin": fmt2(unit_margin),
                "margin_percent": margin_pct,
                "quadrant": quadrant,
            })
        })
        .collect();

    Ok(json!({
        "branch_id": branch_id,
        "median_qty": fmt4(median_qty),
        "median_unit_margin": fmt2(median_margin),
        "items": items,
    }))
}

pub async fn menu_matrix(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<IntelQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(q.branch_id.as_deref().unwrap_or(""), "branch_id")?;
    let scope = assert_branch_access(&state.pool, &user, branch_id).await?;
    let has_cost = can_view_cost(&state, user.id, &scope).await?;
    let has_rep = user_has_permission(
        &state.pool,
        user.id,
        "finance.view_reports",
        Some(scope.organization_id),
        Some(branch_id),
    )
    .await?;
    if !has_cost || !has_rep {
        return Err(AppError::Forbidden(
            "Both 'finance.view_cost' and 'finance.view_reports' are required.".into(),
        ));
    }
    Ok(Json(compute_menu_matrix(&state.pool, branch_id).await?))
}

pub async fn procurement_forecast(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<IntelQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(q.branch_id.as_deref().unwrap_or(""), "branch_id")?;
    let scope = assert_branch_access(&state.pool, &user, branch_id).await?;
    let ok = user_has_permission(
        &state.pool,
        user.id,
        "purchasing.view",
        Some(scope.organization_id),
        Some(branch_id),
    )
    .await?
        || user_has_permission(
            &state.pool,
            user.id,
            "intelligence.view",
            Some(scope.organization_id),
            Some(branch_id),
        )
        .await?;
    if !ok {
        return Err(AppError::Forbidden(
            "Permission 'purchasing.view' or 'intelligence.view' is required.".into(),
        ));
    }
    let include_cost = can_view_cost(&state, user.id, &scope).await?;
    let days = q.days.unwrap_or(3).clamp(1, 30);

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
        product_id: Uuid,
        product_name: String,
        sku: String,
        uom_symbol: String,
        available_qty: Decimal,
        min_stock_qty: Decimal,
        consumed_28d: Decimal,
        unit_price: Decimal,
    }
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT v.id AS variant_id, p.id AS product_id, p.name AS product_name, v.sku, u.symbol AS uom_symbol,
                GREATEST(COALESCE(sb.on_hand_qty, 0) - COALESCE(sb.reserved_qty, 0), 0)::numeric(18,4) AS available_qty,
                COALESCE(v.min_stock_qty, p.min_stock_qty, 0)::numeric(18,4) AS min_stock_qty,
                COALESCE((
                    SELECT SUM(m.qty) FROM mise_stock_movements m
                    WHERE m.branch_id = $2 AND m.variant_id = v.id
                      AND m.direction = 'out' AND m.movement_type IN ('kitchen_consume', 'production_out', 'sale')
                      AND m.posted_at >= now() - interval '28 days'
                ), 0)::numeric(18,4) AS consumed_28d,
                COALESCE(v.purchase_price, p.purchase_price, 0)::numeric(18,4) AS unit_price
         FROM mise_product_variants v
         JOIN mise_products p ON p.id = v.product_id
         JOIN mise_uoms u ON u.id = p.base_uom_id
         LEFT JOIN mise_stock_balances sb ON sb.variant_id = v.id AND sb.location_id = $3
         WHERE v.company_id = $1 AND p.track_inventory = true
           AND p.is_active = true AND p.is_archived = false
           AND p.product_type IN ('ingredient', 'goods')
         ORDER BY p.name ASC",
    )
    .bind(scope.company_id)
    .bind(branch_id)
    .bind(main_loc)
    .fetch_all(&state.pool)
    .await?;

    let default_supplier: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT id, name FROM mise_suppliers WHERE company_id=$1 AND is_active=true ORDER BY name ASC LIMIT 1",
    )
    .bind(scope.company_id)
    .fetch_optional(&state.pool)
    .await?;

    let mut suggestions = Vec::new();
    for r in rows {
        let daily_rate = q4(r.consumed_28d / Decimal::from(28));
        let needed_for_days = q4(daily_rate * Decimal::from(days));
        let target = needed_for_days.max(r.min_stock_qty);
        let order_qty = q4((target - r.available_qty).max(ZERO));
        if order_qty > ZERO {
            let mut obj = json!({
                "variant_id": r.variant_id,
                "product_id": r.product_id,
                "product_name": r.product_name,
                "sku": r.sku,
                "uom_symbol": r.uom_symbol,
                "available_qty": fmt4(r.available_qty),
                "daily_usage_est": fmt4(daily_rate),
                "target_qty": fmt4(target),
                "suggested_order_qty": fmt4(order_qty),
                "supplier_id": default_supplier.as_ref().map(|s| s.0),
                "supplier_name": default_supplier.as_ref().map(|s| s.1.as_str()),
            });
            if include_cost {
                obj["est_unit_cost"] = json!(fmt2(r.unit_price));
                obj["est_total_cost"] = json!(fmt2(q2(order_qty * r.unit_price)));
            }
            suggestions.push(obj);
        }
    }

    Ok(Json(json!({
        "branch_id": branch_id,
        "horizon_days": days,
        "items": suggestions,
    })))
}
