use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use chrono::{DateTime, NaiveDate, Utc};
use mise_core::audit::record_audit_event;
use mise_core::auth::AuthUser;
use mise_core::decimal::{fmt4, parse_decimal_field, q4, ZERO};
use mise_core::rbac::user_has_permission;
use mise_core::tenancy::{
    assert_branch_access, assert_company_access, assert_warehouse_access,
    get_accessible_branch_ids, get_accessible_company_ids, parse_uuid_param,
};
use mise_core::{AppError, AppResult};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::catalog::paginated_response;
use crate::inventory::{
    gen_doc_number, get_default_location_tx, load_location_ctx_tx, receive_stock_tx,
};
use crate::state::AppState;

fn strip_keys(obj: &mut Value, keys: &[&str]) {
    if let Value::Object(map) = obj {
        for k in keys {
            map.remove(*k);
        }
    }
}

async fn require_company_perm(
    state: &AppState,
    user: &AuthUser,
    company_id: Uuid,
    perm_code: &str,
) -> AppResult<Uuid> {
    let oid = assert_company_access(&state.pool, user, company_id).await?;
    if !user_has_permission(&state.pool, user.id, perm_code, Some(oid), None).await? {
        let _ = record_audit_event(
            &state.pool,
            "access.denied",
            "purchasing",
            &company_id.to_string(),
            Some(user.id),
            &user.email,
            Some(oid),
            Some(company_id),
            None,
            json!({"missing_permission": perm_code}),
        )
        .await;
        return Err(AppError::Forbidden(format!(
            "Permission '{perm_code}' is required."
        )));
    }
    Ok(oid)
}

async fn scoped_companies(
    state: &AppState,
    user: &AuthUser,
    raw_cid: Option<&str>,
    perm_code: &str,
) -> AppResult<Vec<(Uuid, Uuid)>> {
    if let Some(raw) = raw_cid.filter(|s| !s.is_empty()) {
        let cid = parse_uuid_param(raw, "company_id")?;
        let oid = require_company_perm(state, user, cid, perm_code).await?;
        return Ok(vec![(cid, oid)]);
    }
    let comp_ids = get_accessible_company_ids(&state.pool, user.id, None).await?;
    if comp_ids.is_empty() {
        return Ok(vec![]);
    }
    let rows: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT id, organization_id FROM mise_companies WHERE id = ANY($1) ORDER BY name",
    )
    .bind(&comp_ids)
    .fetch_all(&state.pool)
    .await?;
    let mut allowed = Vec::new();
    for (cid, oid) in rows {
        if user_has_permission(&state.pool, user.id, perm_code, Some(oid), None).await? {
            allowed.push((cid, oid));
        }
    }
    if allowed.is_empty() {
        return Err(AppError::Forbidden(format!(
            "Permission '{perm_code}' is required."
        )));
    }
    Ok(allowed)
}

async fn require_wh_perm(
    state: &AppState,
    user: &AuthUser,
    wh_id: Uuid,
    perm_code: &str,
) -> AppResult<mise_core::tenancy::WarehouseScope> {
    let scope = assert_warehouse_access(&state.pool, user, wh_id).await?;
    if !user_has_permission(
        &state.pool,
        user.id,
        perm_code,
        Some(scope.organization_id),
        Some(scope.branch_id),
    )
    .await?
    {
        let _ = record_audit_event(
            &state.pool,
            "access.denied",
            "purchasing",
            &wh_id.to_string(),
            Some(user.id),
            &user.email,
            Some(scope.organization_id),
            Some(scope.company_id),
            Some(scope.branch_id),
            json!({"missing_permission": perm_code}),
        )
        .await;
        return Err(AppError::Forbidden(format!(
            "Permission '{perm_code}' is required."
        )));
    }
    Ok(scope)
}

async fn can_view_cost_companies(
    state: &AppState,
    user_id: Uuid,
    companies: &[(Uuid, Uuid)],
) -> AppResult<bool> {
    if companies.is_empty() {
        return Ok(false);
    }
    for (_, oid) in companies {
        if !user_has_permission(&state.pool, user_id, "finance.view_cost", Some(*oid), None).await?
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn opt_date(body: &Value, key: &str) -> AppResult<Option<NaiveDate>> {
    match body
        .get(key)
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
    {
        Some(s) => Ok(Some(
            NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d")
                .map_err(|_| AppError::field_error(key, "Date must be YYYY-MM-DD."))?,
        )),
        None => Ok(None),
    }
}

#[derive(Debug, Deserialize)]
pub struct PurchQuery {
    pub company_id: Option<String>,
    pub branch_id: Option<String>,
    pub supplier_id: Option<String>,
    pub purchase_order_id: Option<String>,
    pub variant_id: Option<String>,
    pub status: Option<String>,
    pub search: Option<String>,
    pub page: Option<i64>,
    pub page_size: Option<i64>,
}

// ---------- Suppliers ----------

async fn fetch_supplier_dto(state: &AppState, id: Uuid) -> AppResult<Value> {
    #[allow(clippy::type_complexity)]
    let r: (Uuid, Uuid, Uuid, String, String, String, String, String, String, String, i16, String, bool, i64, i64, DateTime<Utc>) = sqlx::query_as(
        "SELECT s.id, s.organization_id, s.company_id, s.code, s.name, s.legal_name, s.tax_id, s.phone, s.email, s.address,
                s.payment_terms_days, s.notes, s.is_active,
                (SELECT COUNT(*) FROM mise_purchase_orders po WHERE po.supplier_id = s.id),
                (SELECT COUNT(*) FROM mise_goods_receipts gr WHERE gr.supplier_id = s.id),
                s.created_at
         FROM mise_suppliers s WHERE s.id = $1",
    ).bind(id).fetch_one(&state.pool).await?;
    let contacts_rows: Vec<(Uuid, Uuid, String, String, String, String, bool)> = sqlx::query_as(
        "SELECT id, supplier_id, full_name, role_title, phone, email, is_primary FROM mise_supplier_contacts WHERE supplier_id=$1 ORDER BY is_primary DESC, full_name",
    ).bind(id).fetch_all(&state.pool).await?;
    let contacts: Vec<Value> = contacts_rows.into_iter().map(|c| json!({
        "id": c.0, "supplier": c.1, "full_name": c.2, "role_title": c.3, "phone": c.4, "email": c.5, "is_primary": c.6,
    })).collect();
    Ok(json!({
        "id": r.0, "organization": r.1, "company": r.2, "code": r.3, "name": r.4, "legal_name": r.5,
        "tax_id": r.6, "phone": r.7, "email": r.8, "address": r.9, "payment_terms_days": r.10,
        "notes": r.11, "is_active": r.12, "contacts": contacts, "orders_count": r.13, "receipts_count": r.14, "created_at": r.15,
    }))
}

pub async fn suppliers_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PurchQuery>,
) -> AppResult<Json<Vec<Value>>> {
    let user = state.require_user(&headers).await?;
    let companies =
        scoped_companies(&state, &user, q.company_id.as_deref(), "purchasing.view").await?;
    let comp_ids: Vec<Uuid> = companies.into_iter().map(|(c, _)| c).collect();
    if comp_ids.is_empty() {
        return Ok(Json(vec![]));
    }
    let pat = q
        .search
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{s}%"));
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM mise_suppliers WHERE company_id = ANY($1)
           AND ($2::text IS NULL OR name ILIKE $2 OR code ILIKE $2 OR email ILIKE $2)
         ORDER BY name",
    )
    .bind(&comp_ids)
    .bind(pat)
    .fetch_all(&state.pool)
    .await?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        out.push(fetch_supplier_dto(&state, id).await?);
    }
    Ok(Json(out))
}

pub async fn suppliers_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let cid = parse_uuid_param(
        body.get("company").and_then(|v| v.as_str()).unwrap_or(""),
        "company",
    )?;
    let oid = require_company_perm(&state, &user, cid, "purchasing.manage").await?;
    let code = body
        .get("code")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let name = body
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if code.is_empty() || name.is_empty() {
        return Err(AppError::BadRequest("code and name are required.".into()));
    }
    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_suppliers
         (id, created_at, updated_at, organization_id, company_id, code, name, legal_name, tax_id, phone, email, address, payment_terms_days, notes, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)",
    ).bind(id).bind(now).bind(oid).bind(cid).bind(&code).bind(&name)
     .bind(body.get("legal_name").and_then(|v| v.as_str()).unwrap_or(""))
     .bind(body.get("tax_id").and_then(|v| v.as_str()).unwrap_or(""))
     .bind(body.get("phone").and_then(|v| v.as_str()).unwrap_or(""))
     .bind(body.get("email").and_then(|v| v.as_str()).unwrap_or(""))
     .bind(body.get("address").and_then(|v| v.as_str()).unwrap_or(""))
     .bind(body.get("payment_terms_days").and_then(|v| v.as_i64()).unwrap_or(0).max(0) as i16)
     .bind(body.get("notes").and_then(|v| v.as_str()).unwrap_or(""))
     .bind(body.get("is_active").and_then(|v| v.as_bool()).unwrap_or(true))
     .execute(&state.pool).await?;
    let _ = record_audit_event(
        &state.pool,
        "purchasing.supplier_created",
        "supplier",
        &id.to_string(),
        Some(user.id),
        &user.email,
        Some(oid),
        Some(cid),
        None,
        json!({}),
    )
    .await;
    Ok((
        StatusCode::CREATED,
        Json(fetch_supplier_dto(&state, id).await?),
    ))
}

pub async fn suppliers_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let sid = parse_uuid_param(&id, "id")?;
    let cid: Option<Uuid> = sqlx::query_scalar("SELECT company_id FROM mise_suppliers WHERE id=$1")
        .bind(sid)
        .fetch_optional(&state.pool)
        .await?;
    let cid = cid.ok_or_else(|| AppError::NotFound("Supplier not found.".into()))?;
    require_company_perm(&state, &user, cid, "purchasing.view").await?;
    Ok(Json(fetch_supplier_dto(&state, sid).await?))
}

pub async fn suppliers_patch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let sid = parse_uuid_param(&id, "id")?;
    #[allow(clippy::type_complexity)]
    let row: Option<(Uuid, String, String, String, String, String, String, String, i16, String, bool)> = sqlx::query_as(
        "SELECT company_id, code, name, legal_name, tax_id, phone, email, address, payment_terms_days, notes, is_active FROM mise_suppliers WHERE id=$1",
    ).bind(sid).fetch_optional(&state.pool).await?;
    let (
        cid,
        mut code,
        mut name,
        mut legal,
        mut tax,
        mut phone,
        mut email,
        mut addr,
        mut terms,
        mut notes,
        mut active,
    ) = row.ok_or_else(|| AppError::NotFound("Supplier not found.".into()))?;
    require_company_perm(&state, &user, cid, "purchasing.manage").await?;
    if let Some(v) = body.get("code").and_then(|x| x.as_str()) {
        code = v.trim().to_string();
    }
    if let Some(v) = body.get("name").and_then(|x| x.as_str()) {
        name = v.trim().to_string();
    }
    if let Some(v) = body.get("legal_name").and_then(|x| x.as_str()) {
        legal = v.to_string();
    }
    if let Some(v) = body.get("tax_id").and_then(|x| x.as_str()) {
        tax = v.to_string();
    }
    if let Some(v) = body.get("phone").and_then(|x| x.as_str()) {
        phone = v.to_string();
    }
    if let Some(v) = body.get("email").and_then(|x| x.as_str()) {
        email = v.to_string();
    }
    if let Some(v) = body.get("address").and_then(|x| x.as_str()) {
        addr = v.to_string();
    }
    if let Some(v) = body.get("payment_terms_days").and_then(|x| x.as_i64()) {
        terms = v.max(0) as i16;
    }
    if let Some(v) = body.get("notes").and_then(|x| x.as_str()) {
        notes = v.to_string();
    }
    if let Some(v) = body.get("is_active").and_then(|x| x.as_bool()) {
        active = v;
    }
    sqlx::query("UPDATE mise_suppliers SET code=$1, name=$2, legal_name=$3, tax_id=$4, phone=$5, email=$6, address=$7, payment_terms_days=$8, notes=$9, is_active=$10, updated_at=$11 WHERE id=$12")
        .bind(&code).bind(&name).bind(&legal).bind(&tax).bind(&phone).bind(&email).bind(&addr).bind(terms).bind(&notes).bind(active).bind(Utc::now()).bind(sid).execute(&state.pool).await?;
    Ok(Json(fetch_supplier_dto(&state, sid).await?))
}

pub async fn supplier_contacts_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(supplier_id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let sid = parse_uuid_param(&supplier_id, "supplier_id")?;
    let row: Option<(Uuid, Uuid)> =
        sqlx::query_as("SELECT company_id, organization_id FROM mise_suppliers WHERE id=$1")
            .bind(sid)
            .fetch_optional(&state.pool)
            .await?;
    let (cid, oid) = row.ok_or_else(|| AppError::NotFound("Supplier not found.".into()))?;
    require_company_perm(&state, &user, cid, "purchasing.manage").await?;
    let full_name = body
        .get("full_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if full_name.is_empty() {
        return Err(AppError::field_error(
            "full_name",
            "This field is required.",
        ));
    }
    let id = Uuid::new_v4();
    let now = Utc::now();
    let role_title = body
        .get("role_title")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let phone = body.get("phone").and_then(|v| v.as_str()).unwrap_or("");
    let email = body.get("email").and_then(|v| v.as_str()).unwrap_or("");
    let is_primary = body
        .get("is_primary")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    sqlx::query("INSERT INTO mise_supplier_contacts (id, created_at, updated_at, organization_id, company_id, supplier_id, full_name, role_title, phone, email, is_primary) VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10)")
        .bind(id).bind(now).bind(oid).bind(cid).bind(sid).bind(&full_name).bind(role_title).bind(phone).bind(email).bind(is_primary).execute(&state.pool).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": id, "supplier": sid, "full_name": full_name, "role_title": role_title, "phone": phone, "email": email, "is_primary": is_primary,
        })),
    ))
}

// ---------- Purchase Orders ----------

async fn fetch_po_dto(state: &AppState, id: Uuid, include_cost: bool) -> AppResult<Value> {
    #[allow(clippy::type_complexity)]
    let r: (Uuid, Uuid, String, Uuid, String, Uuid, String, String, String, String, Option<NaiveDate>, Decimal, String, Option<DateTime<Utc>>, DateTime<Utc>) = sqlx::query_as(
        "SELECT po.id, po.company_id, b.name, po.warehouse_id, w.name, po.supplier_id, s.name, po.number, po.status, po.currency,
                po.expected_date, po.subtotal_amount, po.notes, po.ordered_at, po.created_at
         FROM mise_purchase_orders po
         JOIN mise_branches b ON b.id = po.branch_id JOIN mise_warehouses w ON w.id = po.warehouse_id JOIN mise_suppliers s ON s.id = po.supplier_id
         WHERE po.id=$1",
    ).bind(id).fetch_one(&state.pool).await?;
    let branch_id: Uuid =
        sqlx::query_scalar("SELECT branch_id FROM mise_purchase_orders WHERE id=$1")
            .bind(id)
            .fetch_one(&state.pool)
            .await?;
    #[allow(clippy::type_complexity)]
    let line_rows: Vec<(Uuid, Uuid, String, Uuid, String, String, Option<Uuid>, Decimal, Decimal, Decimal, Decimal)> = sqlx::query_as(
        "SELECT l.id, l.product_id, p.name, l.variant_id, v.sku, v.name, l.uom_id, l.ordered_qty, l.received_qty, l.unit_price, l.line_total
         FROM mise_purchase_order_lines l JOIN mise_products p ON p.id = l.product_id JOIN mise_product_variants v ON v.id = l.variant_id
         WHERE l.purchase_order_id=$1 ORDER BY l.id",
    ).bind(id).fetch_all(&state.pool).await?;
    let lines: Vec<Value> = line_rows.into_iter().map(|l| {
        let mut lo = json!({
            "id": l.0, "product": l.1, "product_name": l.2, "variant": l.3, "variant_sku": l.4, "variant_name": l.5,
            "uom": l.6, "ordered_qty": fmt4(l.7), "received_qty": fmt4(l.8), "remaining_qty": fmt4(l.7 - l.8),
            "unit_price": fmt4(l.9), "line_total": fmt4(l.10),
        });
        if !include_cost { strip_keys(&mut lo, &["unit_price", "line_total"]); }
        lo
    }).collect();
    let mut obj = json!({
        "id": r.0, "company": r.1, "branch": branch_id, "branch_name": r.2, "warehouse": r.3, "warehouse_name": r.4,
        "supplier": r.5, "supplier_name": r.6, "number": r.7, "status": r.8, "currency": r.9,
        "expected_date": r.10, "subtotal_amount": fmt4(r.11), "notes": r.12, "ordered_at": r.13, "lines": lines, "created_at": r.14,
    });
    if !include_cost {
        strip_keys(&mut obj, &["subtotal_amount"]);
    }
    Ok(obj)
}

pub async fn po_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PurchQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let companies =
        scoped_companies(&state, &user, q.company_id.as_deref(), "purchasing.view").await?;
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(20).clamp(1, 100);
    let offset = (page - 1) * page_size;
    let br_ids = if let Some(ref raw_b) = q.branch_id.as_deref().filter(|s| !s.is_empty()) {
        let bid = parse_uuid_param(raw_b, "branch_id")?;
        assert_branch_access(&state.pool, &user, bid).await?;
        vec![bid]
    } else {
        get_accessible_branch_ids(&state.pool, user.id, None, None).await?
    };
    if companies.is_empty() || br_ids.is_empty() {
        return Ok(Json(paginated_response(
            0,
            page,
            page_size,
            vec![],
            "/api/v1/purchasing/purchase-orders/",
        )));
    }
    let include_cost = can_view_cost_companies(&state, user.id, &companies).await?;
    let comp_ids: Vec<Uuid> = companies.into_iter().map(|(c, _)| c).collect();
    let st = q
        .status
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let sup_id = match q.supplier_id.as_deref().filter(|s| !s.is_empty()) {
        Some(s) => Some(parse_uuid_param(s, "supplier_id")?),
        None => None,
    };
    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_purchase_orders WHERE company_id = ANY($1) AND branch_id = ANY($2) AND ($3::text IS NULL OR status=$3) AND ($4::uuid IS NULL OR supplier_id=$4)",
    ).bind(&comp_ids).bind(&br_ids).bind(&st).bind(sup_id).fetch_one(&state.pool).await?;
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM mise_purchase_orders WHERE company_id = ANY($1) AND branch_id = ANY($2) AND ($3::text IS NULL OR status=$3) AND ($4::uuid IS NULL OR supplier_id=$4) ORDER BY created_at DESC LIMIT $5 OFFSET $6",
    ).bind(&comp_ids).bind(&br_ids).bind(&st).bind(sup_id).bind(page_size).bind(offset).fetch_all(&state.pool).await?;
    let mut results = Vec::with_capacity(ids.len());
    for id in ids {
        results.push(fetch_po_dto(&state, id, include_cost).await?);
    }
    Ok(Json(paginated_response(
        total,
        page,
        page_size,
        results,
        "/api/v1/purchasing/purchase-orders/",
    )))
}

pub async fn po_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let wh_id = parse_uuid_param(
        body.get("warehouse").and_then(|v| v.as_str()).unwrap_or(""),
        "warehouse",
    )?;
    let scope = require_wh_perm(&state, &user, wh_id, "purchasing.manage").await?;
    let sup_id = parse_uuid_param(
        body.get("supplier").and_then(|v| v.as_str()).unwrap_or(""),
        "supplier",
    )?;
    let lines = body
        .get("lines")
        .and_then(|v| v.as_array())
        .filter(|a| !a.is_empty())
        .ok_or_else(|| {
            AppError::field_error("lines", "At least one purchase order line is required.")
        })?;
    let expected = opt_date(&body, "expected_date")?;
    let confirm = body
        .get("confirm_immediately")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let now = Utc::now();

    let mut tx = state.pool.begin().await?;
    let sup_row: Option<(Uuid, String)> =
        sqlx::query_as("SELECT company_id, name FROM mise_suppliers WHERE id=$1")
            .bind(sup_id)
            .fetch_optional(&mut *tx)
            .await?;
    let (sc, sup_name) = sup_row.ok_or_else(|| AppError::NotFound("Supplier not found.".into()))?;
    if sc != scope.company_id {
        return Err(AppError::BadRequest(
            "Supplier must belong to the same company.".into(),
        ));
    }
    let currency: String = sqlx::query_scalar("SELECT currency FROM mise_companies WHERE id=$1")
        .bind(scope.company_id)
        .fetch_one(&mut *tx)
        .await?;
    let po_id = Uuid::new_v4();
    let number = body
        .get("number")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| gen_doc_number("PO"));
    let status = if confirm { "ordered" } else { "draft" };
    let ordered_at = if confirm { Some(now) } else { None };
    let notes = body.get("notes").and_then(|v| v.as_str()).unwrap_or("");
    sqlx::query(
        "INSERT INTO mise_purchase_orders
         (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, supplier_id, number, status, currency, expected_date, subtotal_amount, notes, ordered_at, created_by_id)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,0,$12,$13,$14)",
    ).bind(po_id).bind(now).bind(scope.organization_id).bind(scope.company_id).bind(scope.branch_id).bind(wh_id)
     .bind(sup_id).bind(&number).bind(status).bind(&currency).bind(expected).bind(notes).bind(ordered_at).bind(user.id)
     .execute(&mut *tx).await?;

    let mut total = ZERO;
    for item in lines {
        let vid = parse_uuid_param(
            item.get("variant").and_then(|v| v.as_str()).unwrap_or(""),
            "variant",
        )?;
        let vr: Option<(Uuid, Uuid, Uuid, Decimal)> = sqlx::query_as(
            "SELECT v.product_id, v.company_id, p.base_uom_id, COALESCE(v.purchase_price, p.purchase_price)
             FROM mise_product_variants v JOIN mise_products p ON p.id = v.product_id WHERE v.id=$1",
        ).bind(vid).fetch_optional(&mut *tx).await?;
        let (pid, vc, uom_id, eff_price) =
            vr.ok_or_else(|| AppError::NotFound("Variant not found.".into()))?;
        if vc != scope.company_id {
            return Err(AppError::BadRequest(
                "Variant must belong to the same company.".into(),
            ));
        }
        let qty = q4(parse_decimal_field(
            item.get("ordered_qty").unwrap_or(&Value::Null),
            "ordered_qty",
        )
        .map_err(AppError::BadRequest)?);
        let price = match item.get("unit_price") {
            Some(v) => q4(parse_decimal_field(v, "unit_price").map_err(AppError::BadRequest)?),
            None => q4(eff_price),
        };
        let line_total = q4(qty * price);
        sqlx::query(
            "INSERT INTO mise_purchase_order_lines (id, created_at, updated_at, purchase_order_id, product_id, variant_id, uom_id, ordered_qty, received_qty, unit_price, line_total)
             VALUES ($1,$2,$2,$3,$4,$5,$6,$7,0,$8,$9)",
        ).bind(Uuid::new_v4()).bind(now).bind(po_id).bind(pid).bind(vid).bind(uom_id).bind(qty).bind(price).bind(line_total)
         .execute(&mut *tx).await?;
        total = q4(total + line_total);
    }
    sqlx::query("UPDATE mise_purchase_orders SET subtotal_amount=$1 WHERE id=$2")
        .bind(total)
        .bind(po_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    let _ = record_audit_event(
        &state.pool,
        "purchasing.po_created",
        "purchase_order",
        &po_id.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(scope.branch_id),
        json!({"number": number, "supplier": sup_name}),
    )
    .await;
    let include_cost = user_has_permission(
        &state.pool,
        user.id,
        "finance.view_cost",
        Some(scope.organization_id),
        Some(scope.branch_id),
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(fetch_po_dto(&state, po_id, include_cost).await?),
    ))
}

pub async fn po_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let po_id = parse_uuid_param(&id, "id")?;
    let wh_id: Option<Uuid> =
        sqlx::query_scalar("SELECT warehouse_id FROM mise_purchase_orders WHERE id=$1")
            .bind(po_id)
            .fetch_optional(&state.pool)
            .await?;
    let wh_id = wh_id.ok_or_else(|| AppError::NotFound("Purchase order not found.".into()))?;
    let scope = require_wh_perm(&state, &user, wh_id, "purchasing.view").await?;
    let include_cost = user_has_permission(
        &state.pool,
        user.id,
        "finance.view_cost",
        Some(scope.organization_id),
        Some(scope.branch_id),
    )
    .await?;
    Ok(Json(fetch_po_dto(&state, po_id, include_cost).await?))
}

// ---------- Goods Receipts ----------

#[derive(sqlx::FromRow)]
struct GrnDtoRow {
    id: Uuid,
    company_id: Uuid,
    branch_id: Uuid,
    warehouse_id: Uuid,
    warehouse_name: String,
    location_id: Uuid,
    location_code: String,
    supplier_id: Uuid,
    supplier_name: String,
    purchase_order_id: Option<Uuid>,
    po_number: Option<String>,
    number: String,
    status: String,
    total_amount: Decimal,
    received_at: DateTime<Utc>,
    posted_at: Option<DateTime<Utc>>,
    notes: String,
    created_at: DateTime<Utc>,
}

async fn fetch_grn_dto(state: &AppState, id: Uuid, include_cost: bool) -> AppResult<Value> {
    let r: GrnDtoRow = sqlx::query_as(
        "SELECT g.id, g.company_id, g.branch_id, g.warehouse_id, w.name AS warehouse_name,
                g.location_id, l.code AS location_code, g.supplier_id, s.name AS supplier_name,
                g.purchase_order_id, po.number AS po_number, g.number, g.status, g.total_amount,
                g.received_at, g.posted_at, g.notes, g.created_at
         FROM mise_goods_receipts g
         JOIN mise_warehouses w ON w.id = g.warehouse_id JOIN mise_stock_locations l ON l.id = g.location_id
         JOIN mise_suppliers s ON s.id = g.supplier_id LEFT JOIN mise_purchase_orders po ON po.id = g.purchase_order_id
         WHERE g.id=$1",
    ).bind(id).fetch_one(&state.pool).await?;
    #[allow(clippy::type_complexity)]
    let line_rows: Vec<(Uuid, Option<Uuid>, Uuid, String, Uuid, String, String, Decimal, Decimal, Decimal, String, Option<NaiveDate>, Option<Uuid>)> = sqlx::query_as(
        "SELECT l.id, l.purchase_order_line_id, l.product_id, p.name, l.variant_id, v.sku, v.name, l.qty, l.unit_cost, l.line_total, l.batch_number, l.expiry_date, l.stock_batch_id
         FROM mise_goods_receipt_lines l JOIN mise_products p ON p.id = l.product_id JOIN mise_product_variants v ON v.id = l.variant_id
         WHERE l.goods_receipt_id=$1 ORDER BY l.id",
    ).bind(id).fetch_all(&state.pool).await?;
    let lines: Vec<Value> = line_rows.into_iter().map(|l| {
        let mut lo = json!({
            "id": l.0, "purchase_order_line": l.1, "product": l.2, "product_name": l.3, "variant": l.4,
            "variant_sku": l.5, "variant_name": l.6, "qty": fmt4(l.7), "unit_cost": fmt4(l.8), "line_total": fmt4(l.9),
            "batch_number": l.10, "expiry_date": l.11, "stock_batch_id": l.12,
        });
        if !include_cost { strip_keys(&mut lo, &["unit_cost", "line_total"]); }
        lo
    }).collect();
    let mut obj = json!({
        "id": r.id, "company": r.company_id, "branch": r.branch_id, "warehouse": r.warehouse_id, "warehouse_name": r.warehouse_name,
        "location": r.location_id, "location_code": r.location_code, "supplier": r.supplier_id, "supplier_name": r.supplier_name,
        "purchase_order": r.purchase_order_id, "po_number": r.po_number, "number": r.number,
        "status": r.status, "total_amount": fmt4(r.total_amount), "received_at": r.received_at, "posted_at": r.posted_at, "notes": r.notes, "lines": lines, "created_at": r.created_at,
    });
    if !include_cost {
        strip_keys(&mut obj, &["total_amount"]);
    }
    Ok(obj)
}

async fn post_grn_tx(
    tx: &mut Transaction<'_, Postgres>,
    grn_id: Uuid,
    actor_id: Uuid,
    idem: &str,
) -> AppResult<(String, String, Option<String>, usize)> {
    #[allow(clippy::type_complexity)]
    let (org_id, loc_id, sup_id, po_id, number, status, cur_idem, received_at, notes): (Uuid, Uuid, Uuid, Option<Uuid>, String, String, String, DateTime<Utc>, String) = sqlx::query_as(
        "SELECT organization_id, location_id, supplier_id, purchase_order_id, number, status, idempotency_key, received_at, notes
         FROM mise_goods_receipts WHERE id=$1 FOR UPDATE",
    ).bind(grn_id).fetch_one(&mut **tx).await?;
    let sup_name: String = sqlx::query_scalar("SELECT name FROM mise_suppliers WHERE id=$1")
        .bind(sup_id)
        .fetch_one(&mut **tx)
        .await?;

    if !idem.is_empty() {
        let holder: Option<String> = sqlx::query_scalar(
            "SELECT number FROM mise_goods_receipts WHERE organization_id=$1 AND idempotency_key=$2 AND id <> $3 LIMIT 1",
        ).bind(org_id).bind(idem).bind(grn_id).fetch_optional(&mut **tx).await?;
        if let Some(h) = holder {
            return Err(AppError::Conflict(format!(
                "Idempotency key '{idem}' was already used by goods receipt {h}."
            )));
        }
    }
    if !idem.is_empty() && cur_idem == idem && status == "posted" {
        return Ok((number, sup_name, None, 0));
    }
    if status != "draft" {
        return Err(AppError::Conflict(format!(
            "Goods receipt {number} is already {status} and cannot be posted again."
        )));
    }

    #[allow(clippy::type_complexity)]
    let lines: Vec<(Uuid, Option<Uuid>, Uuid, Uuid, String, Decimal, Decimal, String, Option<NaiveDate>)> = sqlx::query_as(
        "SELECT l.id, l.purchase_order_line_id, l.product_id, l.variant_id, v.sku, l.qty, l.unit_cost, l.batch_number, l.expiry_date
         FROM mise_goods_receipt_lines l JOIN mise_product_variants v ON v.id = l.variant_id
         WHERE l.goods_receipt_id=$1 ORDER BY l.id",
    ).bind(grn_id).fetch_all(&mut **tx).await?;
    if lines.is_empty() {
        return Err(AppError::BadRequest(
            "Goods receipt must contain at least one line.".into(),
        ));
    }

    let mut po_number: Option<String> = None;
    let mut po_lines: Vec<(Uuid, Decimal, Decimal)> = Vec::new();
    if let Some(poid) = po_id {
        let (pnum, pstatus): (String, String) = sqlx::query_as(
            "SELECT number, status FROM mise_purchase_orders WHERE id=$1 FOR UPDATE",
        )
        .bind(poid)
        .fetch_one(&mut **tx)
        .await?;
        if pstatus == "cancelled" {
            return Err(AppError::Conflict(
                "Cannot receive against a cancelled purchase order.".into(),
            ));
        }
        po_number = Some(pnum);
        po_lines = sqlx::query_as(
            "SELECT id, ordered_qty, received_qty FROM mise_purchase_order_lines WHERE purchase_order_id=$1 FOR UPDATE",
        ).bind(poid).fetch_all(&mut **tx).await?;
    }

    let loc = load_location_ctx_tx(tx, loc_id).await?;
    let now = Utc::now();
    let mut total_amount = ZERO;
    let note_str = if notes.is_empty() {
        format!("Goods receipt {number}")
    } else {
        notes.clone()
    };

    for (lid, pol_id_opt, prod_id, var_id, sku, qty, ucost, bnum, exp) in &lines {
        let line_total = q4(*qty * *ucost);
        if let Some(pol_id) = pol_id_opt {
            let Some(entry) = po_lines.iter_mut().find(|(id, _, _)| id == pol_id) else {
                return Err(AppError::BadRequest(
                    "Receipt line references a purchase order line from another order.".into(),
                ));
            };
            let remaining = q4(entry.1 - entry.2);
            if *qty > remaining {
                return Err(AppError::BadRequest(format!(
                    "Over-receipt rejected for {sku}: remaining={remaining}, attempted={qty}."
                )));
            }
            entry.2 = q4(entry.2 + *qty);
            sqlx::query(
                "UPDATE mise_purchase_order_lines SET received_qty=$1, updated_at=$2 WHERE id=$3",
            )
            .bind(entry.2)
            .bind(now)
            .bind(*pol_id)
            .execute(&mut **tx)
            .await?;
        }
        let lot = if bnum.is_empty() {
            let prefix = sku.chars().take(12).collect::<String>();
            format!("{number}-{prefix}")
        } else {
            bnum.clone()
        };
        let (_, batch_id, _, _) = receive_stock_tx(
            tx,
            &loc,
            *prod_id,
            *var_id,
            *qty,
            *ucost,
            "receipt",
            &lot,
            *exp,
            Some(received_at),
            Some(sup_id),
            "goods_receipt",
            &grn_id.to_string(),
            &number,
            &format!("grn:{grn_id}:{lid}"),
            &note_str,
            Some(actor_id),
        )
        .await?;
        sqlx::query("UPDATE mise_goods_receipt_lines SET line_total=$1, stock_batch_id=$2, batch_number=$3, updated_at=$4 WHERE id=$5")
            .bind(line_total).bind(batch_id).bind(&lot).bind(now).bind(lid).execute(&mut **tx).await?;
        total_amount = q4(total_amount + line_total);
    }

    if let Some(poid) = po_id {
        let new_po_status = if po_lines.iter().all(|(_, ord, rec)| *rec >= *ord) {
            "received"
        } else if po_lines.iter().any(|(_, _, rec)| *rec > ZERO) {
            "partially_received"
        } else {
            "ordered"
        };
        sqlx::query("UPDATE mise_purchase_orders SET status=$1, ordered_at=COALESCE(ordered_at, $2), updated_at=$3 WHERE id=$4")
            .bind(new_po_status).bind(received_at).bind(now).bind(poid).execute(&mut **tx).await?;
    }

    let final_idem = if !idem.is_empty() && cur_idem.is_empty() {
        idem
    } else {
        &cur_idem
    };
    sqlx::query("UPDATE mise_goods_receipts SET status='posted', total_amount=$1, posted_at=$2, posted_by_id=$3, idempotency_key=$4, updated_at=$2 WHERE id=$5")
        .bind(total_amount).bind(now).bind(actor_id).bind(final_idem).bind(grn_id).execute(&mut **tx).await?;

    Ok((number, sup_name, po_number, lines.len()))
}

pub async fn grn_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PurchQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let companies =
        scoped_companies(&state, &user, q.company_id.as_deref(), "purchasing.view").await?;
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(20).clamp(1, 100);
    let offset = (page - 1) * page_size;
    let br_ids = if let Some(ref raw_b) = q.branch_id.as_deref().filter(|s| !s.is_empty()) {
        let bid = parse_uuid_param(raw_b, "branch_id")?;
        assert_branch_access(&state.pool, &user, bid).await?;
        vec![bid]
    } else {
        get_accessible_branch_ids(&state.pool, user.id, None, None).await?
    };
    if companies.is_empty() || br_ids.is_empty() {
        return Ok(Json(paginated_response(
            0,
            page,
            page_size,
            vec![],
            "/api/v1/purchasing/goods-receipts/",
        )));
    }
    let include_cost = can_view_cost_companies(&state, user.id, &companies).await?;
    let comp_ids: Vec<Uuid> = companies.into_iter().map(|(c, _)| c).collect();
    let st = q
        .status
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let po_id = match q.purchase_order_id.as_deref().filter(|s| !s.is_empty()) {
        Some(s) => Some(parse_uuid_param(s, "purchase_order_id")?),
        None => None,
    };
    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_goods_receipts WHERE company_id = ANY($1) AND branch_id = ANY($2) AND ($3::text IS NULL OR status=$3) AND ($4::uuid IS NULL OR purchase_order_id=$4)",
    ).bind(&comp_ids).bind(&br_ids).bind(&st).bind(po_id).fetch_one(&state.pool).await?;
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM mise_goods_receipts WHERE company_id = ANY($1) AND branch_id = ANY($2) AND ($3::text IS NULL OR status=$3) AND ($4::uuid IS NULL OR purchase_order_id=$4) ORDER BY created_at DESC LIMIT $5 OFFSET $6",
    ).bind(&comp_ids).bind(&br_ids).bind(&st).bind(po_id).bind(page_size).bind(offset).fetch_all(&state.pool).await?;
    let mut results = Vec::with_capacity(ids.len());
    for id in ids {
        results.push(fetch_grn_dto(&state, id, include_cost).await?);
    }
    Ok(Json(paginated_response(
        total,
        page,
        page_size,
        results,
        "/api/v1/purchasing/goods-receipts/",
    )))
}

pub async fn grn_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let wh_id = parse_uuid_param(
        body.get("warehouse").and_then(|v| v.as_str()).unwrap_or(""),
        "warehouse",
    )?;
    let scope = require_wh_perm(&state, &user, wh_id, "purchasing.manage").await?;
    let sup_id = parse_uuid_param(
        body.get("supplier").and_then(|v| v.as_str()).unwrap_or(""),
        "supplier",
    )?;
    let lines = body
        .get("lines")
        .and_then(|v| v.as_array())
        .filter(|a| !a.is_empty())
        .ok_or_else(|| {
            AppError::field_error("lines", "At least one goods receipt line is required.")
        })?;
    let po_id = match body
        .get("purchase_order")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        Some(s) => Some(parse_uuid_param(s, "purchase_order")?),
        None => None,
    };
    let post_now = body
        .get("post_immediately")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let idem = body
        .get("idempotency_key")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let now = Utc::now();

    let mut tx = state.pool.begin().await?;
    let sup_c: Option<Uuid> =
        sqlx::query_scalar("SELECT company_id FROM mise_suppliers WHERE id=$1")
            .bind(sup_id)
            .fetch_optional(&mut *tx)
            .await?;
    if sup_c != Some(scope.company_id) {
        return Err(AppError::NotFound("Supplier not found.".into()));
    }
    if let Some(poid) = po_id {
        let pc: Option<Uuid> =
            sqlx::query_scalar("SELECT company_id FROM mise_purchase_orders WHERE id=$1")
                .bind(poid)
                .fetch_optional(&mut *tx)
                .await?;
        if pc != Some(scope.company_id) {
            return Err(AppError::NotFound("Purchase order not found.".into()));
        }
    }
    let loc_id = if let Some(s) = body
        .get("location")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        parse_uuid_param(s, "location")?
    } else {
        get_default_location_tx(&mut tx, wh_id, "main").await?
    };

    let grn_id = Uuid::new_v4();
    let number = body
        .get("number")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| gen_doc_number("GRN"));
    let notes = body.get("notes").and_then(|v| v.as_str()).unwrap_or("");
    sqlx::query(
        "INSERT INTO mise_goods_receipts
         (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, location_id, supplier_id, purchase_order_id,
          number, status, idempotency_key, total_amount, received_at, posted_at, notes, created_by_id, posted_by_id)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,'draft','',0,$2,NULL,$11,$12,NULL)",
    ).bind(grn_id).bind(now).bind(scope.organization_id).bind(scope.company_id).bind(scope.branch_id)
     .bind(wh_id).bind(loc_id).bind(sup_id).bind(po_id).bind(&number).bind(notes).bind(user.id)
     .execute(&mut *tx).await?;

    for item in lines {
        let vid = parse_uuid_param(
            item.get("variant").and_then(|v| v.as_str()).unwrap_or(""),
            "variant",
        )?;
        let vr: Option<(Uuid, Uuid, Decimal)> = sqlx::query_as(
            "SELECT v.product_id, v.company_id, COALESCE(v.purchase_price, p.purchase_price)
             FROM mise_product_variants v JOIN mise_products p ON p.id = v.product_id WHERE v.id=$1",
        ).bind(vid).fetch_optional(&mut *tx).await?;
        let (pid, vc, eff_cost) =
            vr.ok_or_else(|| AppError::NotFound("Variant not found.".into()))?;
        if vc != scope.company_id {
            return Err(AppError::BadRequest(
                "Variant must belong to the same company.".into(),
            ));
        }
        let qty = q4(
            parse_decimal_field(item.get("qty").unwrap_or(&Value::Null), "qty")
                .map_err(AppError::BadRequest)?,
        );
        let cost = match item.get("unit_cost") {
            Some(v) => q4(parse_decimal_field(v, "unit_cost").map_err(AppError::BadRequest)?),
            None => q4(eff_cost),
        };
        let pol_id = match item
            .get("purchase_order_line")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            Some(s) => Some(parse_uuid_param(s, "purchase_order_line")?),
            None => None,
        };
        let bnum = item
            .get("batch_number")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let exp = opt_date(item, "expiry_date")?;
        sqlx::query(
            "INSERT INTO mise_goods_receipt_lines
             (id, created_at, updated_at, goods_receipt_id, purchase_order_line_id, product_id, variant_id, qty, unit_cost, line_total, batch_number, expiry_date, stock_batch_id)
             VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,NULL)",
        ).bind(Uuid::new_v4()).bind(now).bind(grn_id).bind(pol_id).bind(pid).bind(vid).bind(qty).bind(cost).bind(q4(qty * cost)).bind(bnum).bind(exp)
         .execute(&mut *tx).await?;
    }

    let posted_audit = if post_now {
        Some(post_grn_tx(&mut tx, grn_id, user.id, idem).await?)
    } else {
        None
    };
    tx.commit().await?;

    if let Some((num, sup_name, po_num, lcount)) = posted_audit {
        let _ = record_audit_event(
            &state.pool,
            "purchasing.receipt_posted",
            "goods_receipt",
            &grn_id.to_string(),
            Some(user.id),
            &user.email,
            Some(scope.organization_id),
            Some(scope.company_id),
            Some(scope.branch_id),
            json!({"number": num, "supplier": sup_name, "lines": lcount, "purchase_order": po_num}),
        )
        .await;
    }
    let include_cost = user_has_permission(
        &state.pool,
        user.id,
        "finance.view_cost",
        Some(scope.organization_id),
        Some(scope.branch_id),
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(fetch_grn_dto(&state, grn_id, include_cost).await?),
    ))
}

pub async fn grn_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let grn_id = parse_uuid_param(&id, "id")?;
    let idem = body
        .as_ref()
        .and_then(|b| b.get("idempotency_key"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let wh_id: Option<Uuid> =
        sqlx::query_scalar("SELECT warehouse_id FROM mise_goods_receipts WHERE id=$1")
            .bind(grn_id)
            .fetch_optional(&state.pool)
            .await?;
    let wh_id = wh_id.ok_or_else(|| AppError::NotFound("Goods receipt not found.".into()))?;
    let scope = require_wh_perm(&state, &user, wh_id, "purchasing.manage").await?;

    let mut tx = state.pool.begin().await?;
    let (num, sup_name, po_num, lcount) = post_grn_tx(&mut tx, grn_id, user.id, idem).await?;
    tx.commit().await?;
    if lcount > 0 {
        let _ = record_audit_event(
            &state.pool,
            "purchasing.receipt_posted",
            "goods_receipt",
            &grn_id.to_string(),
            Some(user.id),
            &user.email,
            Some(scope.organization_id),
            Some(scope.company_id),
            Some(scope.branch_id),
            json!({"number": num, "supplier": sup_name, "lines": lcount, "purchase_order": po_num}),
        )
        .await;
    }
    let include_cost = user_has_permission(
        &state.pool,
        user.id,
        "finance.view_cost",
        Some(scope.organization_id),
        Some(scope.branch_id),
    )
    .await?;
    Ok(Json(fetch_grn_dto(&state, grn_id, include_cost).await?))
}

pub async fn price_history_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PurchQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let companies =
        scoped_companies(&state, &user, q.company_id.as_deref(), "purchasing.view").await?;
    if !can_view_cost_companies(&state, user.id, &companies).await? {
        return Err(AppError::Forbidden(
            "Purchase price history requires finance.view_cost permission.".into(),
        ));
    }
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(20).clamp(1, 100);
    let offset = (page - 1) * page_size;
    let comp_ids: Vec<Uuid> = companies.into_iter().map(|(c, _)| c).collect();
    let var_id = match q.variant_id.as_deref().filter(|s| !s.is_empty()) {
        Some(s) => Some(parse_uuid_param(s, "variant_id")?),
        None => None,
    };
    let sup_id = match q.supplier_id.as_deref().filter(|s| !s.is_empty()) {
        Some(s) => Some(parse_uuid_param(s, "supplier_id")?),
        None => None,
    };
    let pat = q
        .search
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{s}%"));

    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_goods_receipt_lines l
         JOIN mise_goods_receipts g ON g.id = l.goods_receipt_id
         JOIN mise_suppliers s ON s.id = g.supplier_id
         JOIN mise_products p ON p.id = l.product_id JOIN mise_product_variants v ON v.id = l.variant_id
         WHERE g.company_id = ANY($1) AND g.status = 'posted'
           AND ($2::uuid IS NULL OR l.variant_id=$2) AND ($3::uuid IS NULL OR g.supplier_id=$3)
           AND ($4::text IS NULL OR p.name ILIKE $4 OR v.sku ILIKE $4 OR s.name ILIKE $4 OR g.number ILIKE $4)",
    ).bind(&comp_ids).bind(var_id).bind(sup_id).bind(&pat).fetch_one(&state.pool).await?;

    #[allow(clippy::type_complexity)]
    let rows: Vec<(Uuid, String, DateTime<Utc>, String, Uuid, String, Uuid, String, Decimal, Decimal, Decimal, String, String)> = sqlx::query_as(
        "SELECT l.id, g.number, g.received_at, s.name, l.product_id, p.name, l.variant_id, v.sku, l.qty, l.unit_cost, l.line_total, l.batch_number, c.currency
         FROM mise_goods_receipt_lines l
         JOIN mise_goods_receipts g ON g.id = l.goods_receipt_id
         JOIN mise_companies c ON c.id = g.company_id
         JOIN mise_suppliers s ON s.id = g.supplier_id
         JOIN mise_products p ON p.id = l.product_id JOIN mise_product_variants v ON v.id = l.variant_id
         WHERE g.company_id = ANY($1) AND g.status = 'posted'
           AND ($2::uuid IS NULL OR l.variant_id=$2) AND ($3::uuid IS NULL OR g.supplier_id=$3)
           AND ($4::text IS NULL OR p.name ILIKE $4 OR v.sku ILIKE $4 OR s.name ILIKE $4 OR g.number ILIKE $4)
         ORDER BY g.received_at DESC, l.created_at DESC LIMIT $5 OFFSET $6",
    ).bind(&comp_ids).bind(var_id).bind(sup_id).bind(&pat).bind(page_size).bind(offset).fetch_all(&state.pool).await?;

    let results: Vec<Value> = rows.into_iter().map(|r| json!({
        "id": r.0, "receipt_number": r.1, "received_at": r.2, "supplier_name": r.3,
        "product": r.4, "product_name": r.5, "variant": r.6, "variant_sku": r.7,
        "qty": fmt4(r.8), "unit_cost": fmt4(r.9), "line_total": fmt4(r.10), "batch_number": r.11, "currency": r.12,
    })).collect();
    Ok(Json(paginated_response(
        total,
        page,
        page_size,
        results,
        "/api/v1/purchasing/price-history/",
    )))
}
