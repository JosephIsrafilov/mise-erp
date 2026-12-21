use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::Json;
use chrono::{DateTime, Utc};
use mise_core::audit::record_audit_event;
use mise_core::decimal::{fmt2, fmt4, ZERO};
use mise_core::rbac::{
    get_user_permissions, get_user_role_codes, has_full_finance_access, user_has_permission,
};
use mise_core::tenancy::{
    assert_branch_access, assert_org_access, get_accessible_branch_ids, get_accessible_org_ids,
    parse_uuid_param,
};
use mise_core::{AppError, AppResult};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::profiles::fetch_branch_profile_dto;
use crate::state::AppState;

#[derive(Debug, Serialize)]
pub struct RoleDto {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub description: String,
    pub is_system: bool,
    pub permissions: Vec<String>,
}

pub async fn roles_list(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Vec<RoleDto>>> {
    let _ = state.require_user(&headers).await?;
    let rows: Vec<(Uuid, String, String, String, bool)> = sqlx::query_as(
        "SELECT id, code, name, description, is_system FROM mise_roles ORDER BY code",
    )
    .fetch_all(&state.pool)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for (id, code, name, description, is_system) in rows {
        let permissions: Vec<String> = sqlx::query_scalar(
            "SELECT p.code FROM mise_roles_permissions rp
             JOIN mise_permissions p ON p.id = rp.permission_id
             WHERE rp.role_id = $1 ORDER BY p.code",
        )
        .bind(id)
        .fetch_all(&state.pool)
        .await?;
        out.push(RoleDto {
            id,
            code,
            name,
            description,
            is_system,
            permissions,
        });
    }
    Ok(Json(out))
}

#[derive(Debug, Deserialize)]
pub struct OrgFilter {
    pub organization_id: Option<String>,
}

pub async fn memberships_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<OrgFilter>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let target_orgs = if let Some(ref raw) = q.organization_id {
        vec![
            assert_org_access(
                &state.pool,
                &user,
                parse_uuid_param(raw, "organization_id")?,
            )
            .await?,
        ]
    } else {
        get_accessible_org_ids(&state.pool, user.id).await?
    };

    let mut can_manage = false;
    for oid in &target_orgs {
        if user_has_permission(&state.pool, user.id, "users.manage", Some(*oid), None).await? {
            can_manage = true;
            break;
        }
    }

    #[derive(sqlx::FromRow)]
    struct MembershipListRow {
        id: Uuid,
        user_id: Uuid,
        user_email: String,
        user_full_name: String,
        organization_id: Uuid,
        organization_name: String,
        role_id: Uuid,
        role_code: String,
        role_name: String,
        all_companies: bool,
        all_branches: bool,
        is_active: bool,
    }

    let rows: Vec<MembershipListRow> = sqlx::query_as(
        "SELECT m.id, m.user_id, u.email AS user_email, u.full_name AS user_full_name,
                m.organization_id, o.name AS organization_name, m.role_id, r.code AS role_code, r.name AS role_name,
                m.all_companies, m.all_branches, m.is_active
         FROM mise_memberships m
         JOIN mise_users u ON u.id = m.user_id
         JOIN mise_organizations o ON o.id = m.organization_id
         JOIN mise_roles r ON r.id = m.role_id
         WHERE m.organization_id = ANY($1) AND m.is_active = true
           AND ($2 = true OR m.user_id = $3)
         ORDER BY o.name, u.email",
    )
    .bind(&target_orgs)
    .bind(can_manage)
    .bind(user.id)
    .fetch_all(&state.pool)
    .await?;

    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        let companies: Vec<Uuid> = sqlx::query_scalar(
            "SELECT company_id FROM mise_memberships_companies WHERE membership_id = $1",
        )
        .bind(row.id)
        .fetch_all(&state.pool)
        .await?;
        let branches: Vec<Uuid> = sqlx::query_scalar(
            "SELECT branch_id FROM mise_memberships_branches WHERE membership_id = $1",
        )
        .bind(row.id)
        .fetch_all(&state.pool)
        .await?;
        items.push(json!({
            "id": row.id, "user": row.user_id, "user_email": row.user_email, "user_full_name": row.user_full_name,
            "organization": row.organization_id, "organization_name": row.organization_name,
            "role": row.role_id, "role_code": row.role_code, "role_name": row.role_name,
            "all_companies": row.all_companies, "companies": companies,
            "all_branches": row.all_branches, "branches": branches,
            "is_active": row.is_active,
        }));
    }
    Ok(Json(Value::Array(items)))
}

async fn real_branch_inventory_value(state: &AppState, branch_id: Uuid) -> AppResult<Decimal> {
    let val: Option<Decimal> = sqlx::query_scalar(
        "SELECT COALESCE(SUM(total_value), 0)::numeric(18,4) FROM mise_stock_balances WHERE branch_id = $1",
    )
    .bind(branch_id)
    .fetch_one(&state.pool)
    .await?;
    Ok(val.unwrap_or(ZERO))
}

#[derive(Debug, Deserialize)]
pub struct BranchFilter {
    pub branch_id: Option<String>,
    pub period: Option<String>,
}

pub async fn dashboard_summary(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BranchFilter>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_id = if let Some(ref raw) = q.branch_id {
        parse_uuid_param(raw, "branch_id")?
    } else {
        let ids = get_accessible_branch_ids(&state.pool, user.id, None, None).await?;
        *ids.first().ok_or_else(|| {
            AppError::Forbidden("No accessible branch assigned to this user.".into())
        })?
    };
    let scope = assert_branch_access(&state.pool, &user, branch_id).await?;

    let (org_name, org_cur, comp_name, comp_code, comp_cur, br_name, br_code, br_addr): (
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
    ) = sqlx::query_as(
        "SELECT o.name, o.default_currency, c.name, c.code, c.currency, b.name, b.code, b.address
             FROM mise_branches b
             JOIN mise_companies c ON c.id = b.company_id
             JOIN mise_organizations o ON o.id = b.organization_id
             WHERE b.id = $1",
    )
    .bind(branch_id)
    .fetch_one(&state.pool)
    .await?;

    let perms = get_user_permissions(
        &state.pool,
        user.id,
        Some(scope.organization_id),
        Some(branch_id),
    )
    .await?;
    let role_codes =
        get_user_role_codes(&state.pool, user.id, scope.organization_id, Some(branch_id)).await?;
    let profile = fetch_branch_profile_dto(&state, branch_id).await?;

    let wh_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_warehouses WHERE branch_id = $1 AND is_active = true",
    )
    .bind(branch_id)
    .fetch_one(&state.pool)
    .await?;

    let cat_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_category_configs
         WHERE company_id = $1 AND is_active = true AND (branch_id = $2 OR branch_id IS NULL)",
    )
    .bind(scope.company_id)
    .bind(branch_id)
    .fetch_one(&state.pool)
    .await?;

    let catalog_products_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_products WHERE company_id = $1 AND is_archived = false AND is_active = true",
    ).bind(scope.company_id).fetch_one(&state.pool).await?;

    let low_stock_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)
         FROM mise_stock_balances sb
         JOIN mise_stock_locations sl ON sl.id = sb.location_id
         JOIN mise_product_variants pv ON pv.id = sb.variant_id
         JOIN mise_products p ON p.id = sb.product_id
         WHERE sb.branch_id = $1 AND sl.location_type = 'main'
           AND COALESCE(pv.min_stock_qty, p.min_stock_qty) > 0
           AND sb.on_hand_qty < COALESCE(pv.min_stock_qty, p.min_stock_qty)",
    )
    .bind(branch_id)
    .fetch_one(&state.pool)
    .await?;

    let low_stock_products_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT sb.product_id)
         FROM mise_stock_balances sb
         JOIN mise_stock_locations sl ON sl.id = sb.location_id
         JOIN mise_product_variants pv ON pv.id = sb.variant_id
         JOIN mise_products p ON p.id = sb.product_id
         WHERE sb.branch_id = $1 AND sl.location_type = 'main'
           AND COALESCE(pv.min_stock_qty, p.min_stock_qty) > 0
           AND sb.on_hand_qty < COALESCE(pv.min_stock_qty, p.min_stock_qty)",
    )
    .bind(branch_id)
    .fetch_one(&state.pool)
    .await?;

    type LowStockRow = (
        Uuid,
        Uuid,
        Uuid,
        Uuid,
        String,
        String,
        String,
        Decimal,
        Decimal,
        String,
    );
    let low_rows: Vec<LowStockRow> = sqlx::query_as(
        "SELECT sb.id, sb.warehouse_id, sb.location_id, sb.variant_id, p.name, pv.sku, w.name,
                sb.on_hand_qty, COALESCE(pv.min_stock_qty, p.min_stock_qty), u.symbol
         FROM mise_stock_balances sb
         JOIN mise_stock_locations sl ON sl.id = sb.location_id
         JOIN mise_warehouses w ON w.id = sb.warehouse_id
         JOIN mise_product_variants pv ON pv.id = sb.variant_id
         JOIN mise_products p ON p.id = sb.product_id
         JOIN mise_uoms u ON u.id = p.base_uom_id
         WHERE sb.branch_id = $1 AND sl.location_type = 'main'
           AND COALESCE(pv.min_stock_qty, p.min_stock_qty) > 0
           AND sb.on_hand_qty < COALESCE(pv.min_stock_qty, p.min_stock_qty)
         ORDER BY w.name, pv.sku
         LIMIT 8",
    )
    .bind(branch_id)
    .fetch_all(&state.pool)
    .await?;

    let low_stock_items: Vec<Value> = low_rows
        .into_iter()
        .map(
            |(bal_id, wh_id, loc_id, var_id, pname, sku, wh_name, oh, min_q, sym)| {
                json!({
                    "row_key": format!("{wh_id}:{loc_id}:{var_id}"),
                    "balance_id": bal_id,
                    "warehouse_id": wh_id,
                    "location_id": loc_id,
                    "variant_id": var_id,
                    "product_name": pname,
                    "sku": sku,
                    "warehouse_name": wh_name,
                    "on_hand_qty": fmt4(oh),
                    "min_stock_qty": fmt4(min_q),
                    "uom_symbol": sym,
                })
            },
        )
        .collect();

    let can_view_cost = perms.contains("finance.view_cost");
    let financial_access = has_full_finance_access(&perms);

    let mut recent_receipts = Vec::new();
    if perms.contains("purchasing.view") {
        let rows: Vec<(Uuid, String, String, String, DateTime<Utc>, Decimal)> = sqlx::query_as(
            "SELECT gr.id, gr.number, s.name, w.name, gr.received_at, gr.total_amount
             FROM mise_goods_receipts gr
             JOIN mise_suppliers s ON s.id = gr.supplier_id
             JOIN mise_warehouses w ON w.id = gr.warehouse_id
             WHERE gr.branch_id = $1 AND gr.status = 'posted'
             ORDER BY gr.posted_at DESC NULLS LAST, gr.received_at DESC
             LIMIT 6",
        )
        .bind(branch_id)
        .fetch_all(&state.pool)
        .await?;
        for (id, num, sup_name, wh_name, rec_at, total) in rows {
            let mut obj = json!({
                "id": id,
                "number": num,
                "supplier_name": sup_name,
                "warehouse_name": wh_name,
                "received_at": rec_at.to_rfc3339(),
            });
            if can_view_cost {
                obj["total_amount"] = json!(fmt2(total));
            }
            recent_receipts.push(obj);
        }
    }

    let mut recent_movements = Vec::new();
    if perms.contains("inventory.view") {
        type RecentMovRow = (
            Uuid,
            String,
            String,
            String,
            String,
            String,
            Decimal,
            String,
            DateTime<Utc>,
            Decimal,
        );
        let rows: Vec<RecentMovRow> = sqlx::query_as(
            "SELECT m.id, m.movement_type, m.direction, p.name, pv.sku, w.name, m.qty, m.reference_code, m.posted_at, m.total_cost
             FROM mise_stock_movements m
             JOIN mise_products p ON p.id = m.product_id
             JOIN mise_product_variants pv ON pv.id = m.variant_id
             JOIN mise_warehouses w ON w.id = m.warehouse_id
             WHERE m.branch_id = $1
             ORDER BY m.posted_at DESC, m.created_at DESC
             LIMIT 8",
        ).bind(branch_id).fetch_all(&state.pool).await?;
        for (id, mt, dir, pname, sku, wh_name, qty, ref_code, posted_at, tcost) in rows {
            let mut obj = json!({
                "id": id,
                "movement_type": mt,
                "direction": dir,
                "product_name": pname,
                "sku": sku,
                "warehouse_name": wh_name,
                "qty": fmt4(qty),
                "reference_code": ref_code,
                "posted_at": posted_at.to_rfc3339(),
            });
            if can_view_cost {
                obj["total_cost"] = json!(fmt2(tcost));
            }
            recent_movements.push(obj);
        }
    }

    let pos_period = q.period.as_deref().unwrap_or("today");
    let can_view_pos_reports = perms.contains("finance.view_reports") || perms.contains("pos.sell");
    let pos_summary = if can_view_pos_reports {
        let include_profit = financial_access;
        Some(
            crate::pos::fetch_branch_pos_analytics(
                &state.pool,
                branch_id,
                pos_period,
                include_profit,
            )
            .await?,
        )
    } else {
        None
    };

    let mut sorted_perms: Vec<String> = perms.into_iter().collect();
    sorted_perms.sort();

    let mut payload = json!({
        "organization": { "id": scope.organization_id, "name": org_name, "default_currency": org_cur },
        "company": { "id": scope.company_id, "name": comp_name, "code": comp_code, "currency": comp_cur },
        "branch": { "id": branch_id, "name": br_name, "code": br_code, "address": br_addr },
        "business_profile": profile,
        "warehouses_count": wh_count,
        "categories_count": cat_count,
        "catalog_products_count": catalog_products_count,
        "low_stock_count": low_stock_count,
        "low_stock_products_count": low_stock_products_count,
        "low_stock_items": low_stock_items,
        "recent_receipts": recent_receipts,
        "recent_movements": recent_movements,
        "active_roles": role_codes,
        "permissions": sorted_perms,
        "financial_access_granted": financial_access,
        "odoo_dependency": false,
    });

    if let Some(ref ps) = pos_summary {
        payload["pos_summary"] = ps.clone();
    }

    if can_view_cost {
        let inv_val = real_branch_inventory_value(&state, branch_id).await?;
        payload["inventory_value"] = json!(fmt2(inv_val));
        if financial_access {
            if let Some(ref ps) = pos_summary {
                let mut fm = json!({
                    "currency": comp_cur,
                    "timezone": ps["timezone"],
                    "period": ps["period"],
                    "updated_at": ps["updated_at"],
                    "is_synthetic_demo_data": false,
                    "sales_data_available": true,
                    "inventory_value": fmt2(inv_val),
                    "sales_count": ps["sales_count"],
                    "gross_sales": ps["gross_sales"],
                    "refunds_count": ps["refunds_count"],
                    "refunds_total": ps["refunds_total"],
                    "net_sales": ps["net_sales"],
                    "cost_basis": ps["cost_basis"],
                    "gross_profit": ps["gross_profit"],
                    "gross_margin_percent": ps["gross_margin_percent"],
                    "net_profit": null,
                    "open_shifts_count": ps["open_shifts_count"],
                    "cash_discrepancies_total": ps["cash_discrepancies_total"],
                    "pending_refunds_count": ps["pending_refunds_count"],
                });
                if let Some(shifts) = ps.get("shifts") {
                    fm["shifts"] = shifts.clone();
                }
                payload["financial_metrics"] = fm;
            }
        }
    }
    Ok(Json(payload))
}

pub async fn finance_metrics(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BranchFilter>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_id = if let Some(ref raw) = q.branch_id {
        parse_uuid_param(raw, "branch_id")?
    } else {
        let ids = get_accessible_branch_ids(&state.pool, user.id, None, None).await?;
        *ids.first()
            .ok_or_else(|| AppError::Forbidden("No accessible branch.".into()))?
    };
    let scope = assert_branch_access(&state.pool, &user, branch_id).await?;
    let perms = get_user_permissions(
        &state.pool,
        user.id,
        Some(scope.organization_id),
        Some(branch_id),
    )
    .await?;
    if !has_full_finance_access(&perms) {
        let _ = record_audit_event(
            &state.pool,
            "access.denied",
            "finance_metrics",
            &branch_id.to_string(),
            Some(user.id),
            &user.email,
            Some(scope.organization_id),
            Some(scope.company_id),
            Some(branch_id),
            json!({"reason": "missing_finance_permissions"}),
        )
        .await;
        return Err(AppError::Forbidden(
            "You do not have permission to view cost, margin, or profit metrics.".into(),
        ));
    }
    let (br_name, cur): (String, String) = sqlx::query_as(
        "SELECT b.name, c.currency FROM mise_branches b JOIN mise_companies c ON c.id = b.company_id WHERE b.id = $1",
    ).bind(branch_id).fetch_one(&state.pool).await?;
    let inv_val = real_branch_inventory_value(&state, branch_id).await?;
    let period = q.period.as_deref().unwrap_or("today");
    let ps = crate::pos::fetch_branch_pos_analytics(&state.pool, branch_id, period, true).await?;
    Ok(Json(json!({
        "branch_id": branch_id,
        "branch_name": br_name,
        "currency": cur,
        "timezone": ps["timezone"],
        "period": ps["period"],
        "updated_at": ps["updated_at"],
        "is_synthetic_demo_data": false,
        "sales_data_available": true,
        "inventory_value": fmt2(inv_val),
        "sales_count": ps["sales_count"],
        "gross_sales": ps["gross_sales"],
        "refunds_count": ps["refunds_count"],
        "refunds_total": ps["refunds_total"],
        "net_sales": ps["net_sales"],
        "cost_basis": ps["cost_basis"],
        "gross_profit": ps["gross_profit"],
        "gross_margin_percent": ps["gross_margin_percent"],
        "net_profit": null,
        "open_shifts_count": ps["open_shifts_count"],
        "cash_discrepancies_total": ps["cash_discrepancies_total"],
    })))
}

async fn resolve_admin_org(
    state: &AppState,
    user: &mise_core::auth::AuthUser,
    raw_org: Option<&str>,
) -> AppResult<Uuid> {
    let oid = if let Some(raw) = raw_org {
        assert_org_access(&state.pool, user, parse_uuid_param(raw, "organization_id")?).await?
    } else {
        let ids = get_accessible_org_ids(&state.pool, user.id).await?;
        *ids.first()
            .ok_or_else(|| AppError::Forbidden("No accessible organization.".into()))?
    };
    if !user_has_permission(&state.pool, user.id, "admin.settings", Some(oid), None).await? {
        let _ = record_audit_event(
            &state.pool,
            "access.denied",
            "admin_settings",
            &oid.to_string(),
            Some(user.id),
            &user.email,
            Some(oid),
            None,
            None,
            json!({"reason": "missing_admin_settings_permission"}),
        )
        .await;
        return Err(AppError::Forbidden(
            "Administrative settings require admin.settings permission.".into(),
        ));
    }
    Ok(oid)
}

pub async fn admin_settings_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<OrgFilter>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let oid = resolve_admin_org(&state, &user, q.organization_id.as_deref()).await?;
    let r: (Uuid, String, String, String, String, bool, DateTime<Utc>) = sqlx::query_as(
        "SELECT id, name, slug, default_currency, default_language, is_active, created_at FROM mise_organizations WHERE id = $1",
    ).bind(oid).fetch_one(&state.pool).await?;
    Ok(Json(json!({
        "id": r.0, "name": r.1, "slug": r.2, "default_currency": r.3,
        "default_language": r.4, "is_active": r.5, "created_at": r.6
    })))
}

pub async fn admin_settings_patch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let oid = resolve_admin_org(
        &state,
        &user,
        body.get("organization_id").and_then(|v| v.as_str()),
    )
    .await?;
    let (mut name, mut cur, mut lang): (String, String, String) = sqlx::query_as(
        "SELECT name, default_currency, default_language FROM mise_organizations WHERE id = $1",
    )
    .bind(oid)
    .fetch_one(&state.pool)
    .await?;
    let mut changed = Vec::new();
    if let Some(v) = body.get("name").and_then(|x| x.as_str()) {
        name = v.to_string();
        changed.push("name");
    }
    if let Some(v) = body.get("default_currency").and_then(|x| x.as_str()) {
        cur = v.to_string();
        changed.push("default_currency");
    }
    if let Some(v) = body.get("default_language").and_then(|x| x.as_str()) {
        lang = v.to_string();
        changed.push("default_language");
    }
    sqlx::query("UPDATE mise_organizations SET name = $1, default_currency = $2, default_language = $3, updated_at = $4 WHERE id = $5")
        .bind(&name).bind(&cur).bind(&lang).bind(Utc::now()).bind(oid).execute(&state.pool).await?;
    let _ = record_audit_event(
        &state.pool,
        "admin.settings_updated",
        "organization",
        &oid.to_string(),
        Some(user.id),
        &user.email,
        Some(oid),
        None,
        None,
        json!({"fields": changed}),
    )
    .await;
    let r: (Uuid, String, String, String, String, bool, DateTime<Utc>) = sqlx::query_as(
        "SELECT id, name, slug, default_currency, default_language, is_active, created_at FROM mise_organizations WHERE id = $1",
    ).bind(oid).fetch_one(&state.pool).await?;
    Ok(Json(json!({
        "id": r.0, "name": r.1, "slug": r.2, "default_currency": r.3,
        "default_language": r.4, "is_active": r.5, "created_at": r.6
    })))
}
