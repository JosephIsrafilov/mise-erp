use std::collections::HashSet;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use chrono::{DateTime, NaiveDate, Utc};
use mise_core::audit::record_audit_event;
use mise_core::auth::AuthUser;
use mise_core::decimal::{fmt2, fmt4, parse_decimal_field, q4, ZERO};
use mise_core::rbac::user_has_permission;
use mise_core::tenancy::{
    assert_branch_access, assert_company_access, get_accessible_company_ids, parse_uuid_param,
};
use mise_core::{AppError, AppResult};
use regex::Regex;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::{Postgres, QueryBuilder};
use uuid::Uuid;

use crate::state::AppState;

const PRODUCT_TYPES: &[(&str, &str)] = &[
    ("goods", "Goods"),
    ("service", "Service"),
    ("ingredient", "Ingredient"),
    ("dish", "Dish"),
    ("semi_finished", "Semi-Finished"),
    ("bundle", "Bundle"),
];

pub fn fmt_opt4(v: Option<Decimal>) -> Value {
    match v {
        Some(d) => json!(fmt4(d)),
        None => Value::Null,
    }
}

pub fn fmt_opt6(v: Option<Decimal>) -> Value {
    match v {
        Some(d) => json!(format!("{d:.6}")),
        None => Value::Null,
    }
}

fn page_params(page: Option<i64>, page_size: Option<i64>) -> (i64, i64, i64) {
    let p = page.unwrap_or(1).max(1);
    let ps = page_size.unwrap_or(20).clamp(1, 100);
    let offset = (p - 1) * ps;
    (p, ps, offset)
}

pub fn paginated_response(
    count: i64,
    page: i64,
    page_size: i64,
    results: Vec<Value>,
    base_path: &str,
) -> Value {
    let total_pages = if count == 0 {
        1
    } else {
        (count + page_size - 1) / page_size
    };
    let next = if page < total_pages {
        json!(format!(
            "{base_path}?page={}&page_size={page_size}",
            page + 1
        ))
    } else {
        Value::Null
    };
    let previous = if page > 1 && page <= total_pages + 1 {
        json!(format!(
            "{base_path}?page={}&page_size={page_size}",
            page - 1
        ))
    } else {
        Value::Null
    };
    json!({
        "count": count,
        "next": next,
        "previous": previous,
        "results": results,
    })
}

async fn require_company_perm(
    state: &AppState,
    user: &AuthUser,
    company_id: Uuid,
    perm_code: &str,
) -> AppResult<Uuid> {
    let org_id = assert_company_access(&state.pool, user, company_id).await?;
    if !user_has_permission(&state.pool, user.id, perm_code, Some(org_id), None).await? {
        let _ = record_audit_event(
            &state.pool,
            "access.denied",
            "catalog",
            &company_id.to_string(),
            Some(user.id),
            &user.email,
            Some(org_id),
            Some(company_id),
            None,
            json!({"missing_permission": perm_code}),
        )
        .await;
        return Err(AppError::Forbidden(format!(
            "Permission '{perm_code}' is required."
        )));
    }
    Ok(org_id)
}

async fn resolve_scope_companies(
    state: &AppState,
    user: &AuthUser,
    raw_company_id: Option<&str>,
    perm_code: &str,
) -> AppResult<Vec<(Uuid, Uuid)>> {
    if let Some(raw) = raw_company_id {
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

async fn can_view_cost_all(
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

fn opt_uuid_field(body: &Value, key: &str) -> AppResult<Option<Option<Uuid>>> {
    match body.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(Some(None)),
        Some(Value::String(s)) => Ok(Some(Some(parse_uuid_param(s.trim(), key)?))),
        _ => Err(AppError::field_error(key, "Invalid UUID format.")),
    }
}

fn opt_dec_field(body: &Value, key: &str) -> AppResult<Option<Option<Decimal>>> {
    match body.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(Some(None)),
        Some(v) => {
            let d = parse_decimal_field(v, key).map_err(|m| AppError::field_error(key, &m))?;
            Ok(Some(Some(q4(d))))
        }
    }
}

fn opt_date_field(body: &Value, key: &str) -> AppResult<Option<Option<NaiveDate>>> {
    match body.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(Some(None)),
        Some(Value::String(s)) => {
            let d = NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d")
                .map_err(|_| AppError::field_error(key, "Date must be YYYY-MM-DD."))?;
            Ok(Some(Some(d)))
        }
        _ => Err(AppError::field_error(key, "Date must be YYYY-MM-DD.")),
    }
}

fn req_str(body: &Value, key: &str) -> AppResult<String> {
    let s = body.get(key).and_then(|v| v.as_str()).unwrap_or("").trim();
    if s.is_empty() {
        return Err(AppError::field_error(key, "This field is required."));
    }
    Ok(s.to_string())
}

fn strip_keys(obj: &mut Value, keys: &[&str]) {
    if let Value::Object(map) = obj {
        for k in keys {
            map.remove(*k);
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    pub company_id: Option<String>,
    pub search: Option<String>,
    pub include_inactive: Option<String>,
}

pub async fn product_types(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    let _ = state.require_user(&headers).await?;
    let items: Vec<Value> = PRODUCT_TYPES
        .iter()
        .map(|(code, label)| json!({ "code": code, "label": label }))
        .collect();
    Ok(Json(Value::Array(items)))
}

// ---------- Units of Measure ----------

async fn fetch_uom_dto(state: &AppState, id: Uuid) -> AppResult<Value> {
    let r: (Uuid, Uuid, Uuid, String, Value, String, i16, bool, DateTime<Utc>) = sqlx::query_as(
        "SELECT id, organization_id, company_id, code, name_i18n, symbol, \"precision\", is_active, created_at
         FROM mise_uoms WHERE id = $1",
    )
    .bind(id)
    .fetch_one(&state.pool)
    .await?;
    Ok(json!({
        "id": r.0, "organization": r.1, "company": r.2, "code": r.3,
        "name_i18n": r.4, "symbol": r.5, "precision": r.6, "is_active": r.7, "created_at": r.8,
    }))
}

pub async fn uoms_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> AppResult<Json<Vec<Value>>> {
    let user = state.require_user(&headers).await?;
    let companies =
        resolve_scope_companies(&state, &user, q.company_id.as_deref(), "catalog.view").await?;
    let comp_ids: Vec<Uuid> = companies.into_iter().map(|(c, _)| c).collect();
    if comp_ids.is_empty() {
        return Ok(Json(vec![]));
    }
    let include_inactive = q.include_inactive.as_deref() == Some("true");
    type UomRow = (
        Uuid,
        Uuid,
        Uuid,
        String,
        Value,
        String,
        i16,
        bool,
        DateTime<Utc>,
    );
    let rows: Vec<UomRow> = sqlx::query_as(
        "SELECT id, organization_id, company_id, code, name_i18n, symbol, \"precision\", is_active, created_at
         FROM mise_uoms
         WHERE company_id = ANY($1) AND ($2 = true OR is_active = true)
         ORDER BY code",
    )
    .bind(&comp_ids)
    .bind(include_inactive)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows.into_iter().map(|r| json!({
        "id": r.0, "organization": r.1, "company": r.2, "code": r.3,
        "name_i18n": r.4, "symbol": r.5, "precision": r.6, "is_active": r.7, "created_at": r.8,
    })).collect()))
}

pub async fn uoms_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let cid = parse_uuid_param(&req_str(&body, "company")?, "company")?;
    let oid = require_company_perm(&state, &user, cid, "catalog.manage").await?;
    let code = req_str(&body, "code")?;
    let symbol = req_str(&body, "symbol")?;
    let name_i18n = body
        .get("name_i18n")
        .cloned()
        .unwrap_or_else(|| json!({"ru": code, "az": code, "en": code}));
    let precision = body.get("precision").and_then(|v| v.as_i64()).unwrap_or(0);
    if !(0..=4).contains(&precision) {
        return Err(AppError::field_error(
            "precision",
            "Precision must be between 0 and 4.",
        ));
    }
    let is_active = body
        .get("is_active")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_uoms (id, created_at, updated_at, organization_id, company_id, code, name_i18n, symbol, \"precision\", is_active)
         VALUES ($1, $2, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(id).bind(now).bind(oid).bind(cid).bind(&code).bind(&name_i18n).bind(&symbol).bind(precision as i16).bind(is_active)
    .execute(&state.pool).await?;
    let _ = record_audit_event(
        &state.pool,
        "catalog.uom_created",
        "unitofmeasure",
        &id.to_string(),
        Some(user.id),
        &user.email,
        Some(oid),
        Some(cid),
        None,
        json!({}),
    )
    .await;
    Ok((StatusCode::CREATED, Json(fetch_uom_dto(&state, id).await?)))
}

pub async fn uoms_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let uid = parse_uuid_param(&id, "id")?;
    let cid: Option<Uuid> = sqlx::query_scalar("SELECT company_id FROM mise_uoms WHERE id = $1")
        .bind(uid)
        .fetch_optional(&state.pool)
        .await?;
    let cid = cid.ok_or_else(|| AppError::NotFound("Unit of measure not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.view").await?;
    Ok(Json(fetch_uom_dto(&state, uid).await?))
}

pub async fn uoms_patch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let uid = parse_uuid_param(&id, "id")?;
    let row: Option<(Uuid, Uuid, String, Value, String, i16, bool)> = sqlx::query_as(
        "SELECT company_id, organization_id, code, name_i18n, symbol, \"precision\", is_active FROM mise_uoms WHERE id = $1",
    ).bind(uid).fetch_optional(&state.pool).await?;
    let (cid, oid, mut code, mut name_i18n, mut symbol, mut prec, mut active) =
        row.ok_or_else(|| AppError::NotFound("Unit of measure not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.manage").await?;
    if let Some(v) = body.get("code").and_then(|x| x.as_str()) {
        code = v.trim().to_string();
    }
    if let Some(v) = body.get("name_i18n") {
        name_i18n = v.clone();
    }
    if let Some(v) = body.get("symbol").and_then(|x| x.as_str()) {
        symbol = v.trim().to_string();
    }
    if let Some(v) = body.get("precision").and_then(|x| x.as_i64()) {
        if !(0..=4).contains(&v) {
            return Err(AppError::field_error(
                "precision",
                "Precision must be between 0 and 4.",
            ));
        }
        prec = v as i16;
    }
    if let Some(v) = body.get("is_active").and_then(|x| x.as_bool()) {
        active = v;
    }
    sqlx::query("UPDATE mise_uoms SET code=$1, name_i18n=$2, symbol=$3, \"precision\"=$4, is_active=$5, updated_at=$6 WHERE id=$7")
        .bind(&code).bind(&name_i18n).bind(&symbol).bind(prec).bind(active).bind(Utc::now()).bind(uid)
        .execute(&state.pool).await?;
    let _ = record_audit_event(
        &state.pool,
        "catalog.uom_updated",
        "unitofmeasure",
        &uid.to_string(),
        Some(user.id),
        &user.email,
        Some(oid),
        Some(cid),
        None,
        json!({}),
    )
    .await;
    Ok(Json(fetch_uom_dto(&state, uid).await?))
}

pub async fn uoms_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    let user = state.require_user(&headers).await?;
    let uid = parse_uuid_param(&id, "id")?;
    let row: Option<(Uuid, Uuid)> =
        sqlx::query_as("SELECT company_id, organization_id FROM mise_uoms WHERE id = $1")
            .bind(uid)
            .fetch_optional(&state.pool)
            .await?;
    let (cid, oid) = row.ok_or_else(|| AppError::NotFound("Unit of measure not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.manage").await?;
    sqlx::query("UPDATE mise_uoms SET is_active=false, updated_at=$1 WHERE id=$2")
        .bind(Utc::now())
        .bind(uid)
        .execute(&state.pool)
        .await?;
    let _ = record_audit_event(
        &state.pool,
        "catalog.uom_deactivated",
        "unitofmeasure",
        &uid.to_string(),
        Some(user.id),
        &user.email,
        Some(oid),
        Some(cid),
        None,
        json!({}),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn uom_conversions_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> AppResult<Json<Vec<Value>>> {
    let user = state.require_user(&headers).await?;
    let companies =
        resolve_scope_companies(&state, &user, q.company_id.as_deref(), "catalog.view").await?;
    let comp_ids: Vec<Uuid> = companies.into_iter().map(|(c, _)| c).collect();
    if comp_ids.is_empty() {
        return Ok(Json(vec![]));
    }
    let include_inactive = q.include_inactive.as_deref() == Some("true");
    type UomConvRow = (Uuid, Uuid, Uuid, Uuid, String, Uuid, String, Decimal, bool);
    let rows: Vec<UomConvRow> = sqlx::query_as(
        "SELECT uc.id, uc.organization_id, uc.company_id, uc.from_uom_id, uf.symbol, uc.to_uom_id, ut.symbol, uc.factor, uc.is_active
         FROM mise_uom_conversions uc
         JOIN mise_uoms uf ON uf.id = uc.from_uom_id
         JOIN mise_uoms ut ON ut.id = uc.to_uom_id
         WHERE uc.company_id = ANY($1) AND ($2 = true OR uc.is_active = true)
         ORDER BY uf.code, ut.code",
    ).bind(&comp_ids).bind(include_inactive).fetch_all(&state.pool).await?;
    Ok(Json(rows.into_iter().map(|r| json!({
        "id": r.0, "organization": r.1, "company": r.2, "from_uom": r.3, "from_uom_symbol": r.4,
        "to_uom": r.5, "to_uom_symbol": r.6, "factor": format!("{:.6}", r.7), "is_active": r.8,
    })).collect()))
}

pub async fn uom_conversions_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let cid = parse_uuid_param(&req_str(&body, "company")?, "company")?;
    let oid = require_company_perm(&state, &user, cid, "catalog.manage").await?;
    let from_uom = parse_uuid_param(&req_str(&body, "from_uom")?, "from_uom")?;
    let to_uom = parse_uuid_param(&req_str(&body, "to_uom")?, "to_uom")?;
    if from_uom == to_uom {
        return Err(AppError::BadRequest(
            "Source and target units must be different.".into(),
        ));
    }
    let factor = parse_decimal_field(body.get("factor").unwrap_or(&Value::Null), "factor")
        .map_err(|m| AppError::field_error("factor", &m))?;
    if factor <= ZERO {
        return Err(AppError::field_error(
            "factor",
            "Factor must be greater than zero.",
        ));
    }
    let check: Vec<(Uuid, String)> =
        sqlx::query_as("SELECT id, symbol FROM mise_uoms WHERE id = ANY($1) AND company_id = $2")
            .bind(vec![from_uom, to_uom])
            .bind(cid)
            .fetch_all(&state.pool)
            .await?;
    if check.len() != 2 {
        return Err(AppError::BadRequest(
            "Both units must belong to the same company.".into(),
        ));
    }
    let from_sym = check
        .iter()
        .find(|(i, _)| *i == from_uom)
        .map(|(_, s)| s.clone())
        .unwrap_or_default();
    let to_sym = check
        .iter()
        .find(|(i, _)| *i == to_uom)
        .map(|(_, s)| s.clone())
        .unwrap_or_default();
    let id = Uuid::new_v4();
    let now = Utc::now();
    let is_active = body
        .get("is_active")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    sqlx::query(
        "INSERT INTO mise_uom_conversions (id, created_at, updated_at, organization_id, company_id, from_uom_id, to_uom_id, factor, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8)",
    ).bind(id).bind(now).bind(oid).bind(cid).bind(from_uom).bind(to_uom).bind(factor.round_dp(6)).bind(is_active).execute(&state.pool).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": id, "organization": oid, "company": cid, "from_uom": from_uom, "from_uom_symbol": from_sym,
            "to_uom": to_uom, "to_uom_symbol": to_sym, "factor": format!("{:.6}", factor.round_dp(6)), "is_active": is_active,
        })),
    ))
}

// ---------- Brands ----------

type BrandRow = (
    Uuid,
    Uuid,
    Uuid,
    String,
    String,
    String,
    bool,
    i64,
    DateTime<Utc>,
);

async fn fetch_brand_dto(state: &AppState, id: Uuid) -> AppResult<Value> {
    let r: BrandRow = sqlx::query_as(
        "SELECT b.id, b.organization_id, b.company_id, b.code, b.name, b.description, b.is_active,
                (SELECT COUNT(*) FROM mise_products p WHERE p.brand_id = b.id), b.created_at
         FROM mise_brands b WHERE b.id = $1",
    )
    .bind(id)
    .fetch_one(&state.pool)
    .await?;
    Ok(json!({
        "id": r.0, "organization": r.1, "company": r.2, "code": r.3, "name": r.4,
        "description": r.5, "is_active": r.6, "products_count": r.7, "created_at": r.8,
    }))
}

pub async fn brands_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> AppResult<Json<Vec<Value>>> {
    let user = state.require_user(&headers).await?;
    let companies =
        resolve_scope_companies(&state, &user, q.company_id.as_deref(), "catalog.view").await?;
    let comp_ids: Vec<Uuid> = companies.into_iter().map(|(c, _)| c).collect();
    if comp_ids.is_empty() {
        return Ok(Json(vec![]));
    }
    let include_inactive = q.include_inactive.as_deref() == Some("true");
    let search = q.search.as_deref().unwrap_or("").trim().to_string();
    let pattern = if search.is_empty() {
        None
    } else {
        Some(format!("%{search}%"))
    };
    let rows: Vec<BrandRow> = sqlx::query_as(
        "SELECT b.id, b.organization_id, b.company_id, b.code, b.name, b.description, b.is_active,
                (SELECT COUNT(*) FROM mise_products p WHERE p.brand_id = b.id), b.created_at
         FROM mise_brands b
         WHERE b.company_id = ANY($1) AND ($2 = true OR b.is_active = true)
           AND ($3::text IS NULL OR b.name ILIKE $3)
         ORDER BY b.name",
    )
    .bind(&comp_ids)
    .bind(include_inactive)
    .bind(pattern)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.0, "organization": r.1, "company": r.2, "code": r.3, "name": r.4,
                    "description": r.5, "is_active": r.6, "products_count": r.7, "created_at": r.8,
                })
            })
            .collect(),
    ))
}

pub async fn brands_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let cid = parse_uuid_param(&req_str(&body, "company")?, "company")?;
    let oid = require_company_perm(&state, &user, cid, "catalog.manage").await?;
    let code = req_str(&body, "code")?;
    let name = req_str(&body, "name")?;
    let desc = body
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let active = body
        .get("is_active")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query("INSERT INTO mise_brands (id, created_at, updated_at, organization_id, company_id, code, name, description, is_active) VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8)")
        .bind(id).bind(now).bind(oid).bind(cid).bind(&code).bind(&name).bind(&desc).bind(active).execute(&state.pool).await?;
    let _ = record_audit_event(
        &state.pool,
        "catalog.brand_created",
        "brand",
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
        Json(fetch_brand_dto(&state, id).await?),
    ))
}

pub async fn brands_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let bid = parse_uuid_param(&id, "id")?;
    let cid: Option<Uuid> = sqlx::query_scalar("SELECT company_id FROM mise_brands WHERE id=$1")
        .bind(bid)
        .fetch_optional(&state.pool)
        .await?;
    let cid = cid.ok_or_else(|| AppError::NotFound("Brand not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.view").await?;
    Ok(Json(fetch_brand_dto(&state, bid).await?))
}

pub async fn brands_patch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let bid = parse_uuid_param(&id, "id")?;
    let row: Option<(Uuid, Uuid, String, String, String, bool)> = sqlx::query_as(
        "SELECT company_id, organization_id, code, name, description, is_active FROM mise_brands WHERE id=$1",
    ).bind(bid).fetch_optional(&state.pool).await?;
    let (cid, oid, mut code, mut name, mut desc, mut active) =
        row.ok_or_else(|| AppError::NotFound("Brand not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.manage").await?;
    if let Some(v) = body.get("code").and_then(|x| x.as_str()) {
        code = v.trim().to_string();
    }
    if let Some(v) = body.get("name").and_then(|x| x.as_str()) {
        name = v.trim().to_string();
    }
    if let Some(v) = body.get("description").and_then(|x| x.as_str()) {
        desc = v.to_string();
    }
    if let Some(v) = body.get("is_active").and_then(|x| x.as_bool()) {
        active = v;
    }
    sqlx::query("UPDATE mise_brands SET code=$1, name=$2, description=$3, is_active=$4, updated_at=$5 WHERE id=$6")
        .bind(&code).bind(&name).bind(&desc).bind(active).bind(Utc::now()).bind(bid).execute(&state.pool).await?;
    let _ = record_audit_event(
        &state.pool,
        "catalog.brand_updated",
        "brand",
        &bid.to_string(),
        Some(user.id),
        &user.email,
        Some(oid),
        Some(cid),
        None,
        json!({}),
    )
    .await;
    Ok(Json(fetch_brand_dto(&state, bid).await?))
}

pub async fn brands_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    let user = state.require_user(&headers).await?;
    let bid = parse_uuid_param(&id, "id")?;
    let row: Option<(Uuid, Uuid)> =
        sqlx::query_as("SELECT company_id, organization_id FROM mise_brands WHERE id=$1")
            .bind(bid)
            .fetch_optional(&state.pool)
            .await?;
    let (cid, oid) = row.ok_or_else(|| AppError::NotFound("Brand not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.manage").await?;
    sqlx::query("UPDATE mise_brands SET is_active=false, updated_at=$1 WHERE id=$2")
        .bind(Utc::now())
        .bind(bid)
        .execute(&state.pool)
        .await?;
    let _ = record_audit_event(
        &state.pool,
        "catalog.brand_deactivated",
        "brand",
        &bid.to_string(),
        Some(user.id),
        &user.email,
        Some(oid),
        Some(cid),
        None,
        json!({}),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

// ---------- Categories ----------

async fn assert_no_category_cycle(
    state: &AppState,
    cat_id: Option<Uuid>,
    company_id: Uuid,
    parent_id: Option<Uuid>,
) -> AppResult<()> {
    let Some(mut cursor) = parent_id else {
        return Ok(());
    };
    let mut visited = HashSet::new();
    if let Some(id) = cat_id {
        if cursor == id {
            return Err(AppError::BadRequest(
                "Category cannot be its own parent.".into(),
            ));
        }
        visited.insert(id);
    }
    loop {
        if visited.contains(&cursor) {
            return Err(AppError::BadRequest(
                "Circular category hierarchy is not allowed.".into(),
            ));
        }
        visited.insert(cursor);
        let row: Option<(Uuid, Option<Uuid>)> = sqlx::query_as(
            "SELECT company_id, parent_id FROM mise_catalog_categories WHERE id = $1",
        )
        .bind(cursor)
        .fetch_optional(&state.pool)
        .await?;
        let Some((p_comp, next)) = row else {
            return Err(AppError::BadRequest("Parent category not found.".into()));
        };
        if p_comp != company_id {
            return Err(AppError::BadRequest(
                "Parent category must belong to the same company.".into(),
            ));
        }
        match next {
            Some(n) => cursor = n,
            None => break,
        }
    }
    Ok(())
}

type CatDtoRow = (
    Uuid,
    Uuid,
    Uuid,
    Option<Uuid>,
    Option<String>,
    String,
    Value,
    String,
    i32,
    bool,
    i64,
);

async fn fetch_category_dto(state: &AppState, id: Uuid) -> AppResult<Value> {
    let r: CatDtoRow = sqlx::query_as(
        "SELECT c.id, c.organization_id, c.company_id, c.parent_id, p.code, c.code, c.name_i18n, c.applies_to_mode, c.sort_order, c.is_active,
                (SELECT COUNT(*) FROM mise_products pr WHERE pr.category_id = c.id)
         FROM mise_catalog_categories c
         LEFT JOIN mise_catalog_categories p ON p.id = c.parent_id
         WHERE c.id = $1",
    ).bind(id).fetch_one(&state.pool).await?;
    Ok(json!({
        "id": r.0, "organization": r.1, "company": r.2, "parent": r.3, "parent_code": r.4,
        "code": r.5, "name_i18n": r.6, "applies_to_mode": r.7, "sort_order": r.8,
        "is_active": r.9, "products_count": r.10,
    }))
}

pub async fn categories_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> AppResult<Json<Vec<Value>>> {
    let user = state.require_user(&headers).await?;
    let companies =
        resolve_scope_companies(&state, &user, q.company_id.as_deref(), "catalog.view").await?;
    let comp_ids: Vec<Uuid> = companies.into_iter().map(|(c, _)| c).collect();
    if comp_ids.is_empty() {
        return Ok(Json(vec![]));
    }
    let include_inactive = q.include_inactive.as_deref() == Some("true");
    let rows: Vec<CatDtoRow> = sqlx::query_as(
        "SELECT c.id, c.organization_id, c.company_id, c.parent_id, p.code, c.code, c.name_i18n, c.applies_to_mode, c.sort_order, c.is_active,
                (SELECT COUNT(*) FROM mise_products pr WHERE pr.category_id = c.id)
         FROM mise_catalog_categories c
         LEFT JOIN mise_catalog_categories p ON p.id = c.parent_id
         WHERE c.company_id = ANY($1) AND ($2 = true OR c.is_active = true)
         ORDER BY c.sort_order, c.code",
    ).bind(&comp_ids).bind(include_inactive).fetch_all(&state.pool).await?;
    Ok(Json(rows.into_iter().map(|r| json!({
        "id": r.0, "organization": r.1, "company": r.2, "parent": r.3, "parent_code": r.4,
        "code": r.5, "name_i18n": r.6, "applies_to_mode": r.7, "sort_order": r.8,
        "is_active": r.9, "products_count": r.10,
    })).collect()))
}

pub async fn categories_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let cid = parse_uuid_param(&req_str(&body, "company")?, "company")?;
    let oid = require_company_perm(&state, &user, cid, "catalog.manage").await?;
    let parent = opt_uuid_field(&body, "parent")?.flatten();
    assert_no_category_cycle(&state, None, cid, parent).await?;
    let code = req_str(&body, "code")?;
    let name_i18n = body
        .get("name_i18n")
        .cloned()
        .unwrap_or_else(|| json!({"ru": code, "az": code, "en": code}));
    let mode = body
        .get("applies_to_mode")
        .and_then(|v| v.as_str())
        .unwrap_or("retail")
        .to_string();
    let sort_order = body
        .get("sort_order")
        .and_then(|v| v.as_i64())
        .unwrap_or(100)
        .max(0) as i32;
    let active = body
        .get("is_active")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_catalog_categories (id, created_at, updated_at, organization_id, company_id, parent_id, code, name_i18n, applies_to_mode, sort_order, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
    ).bind(id).bind(now).bind(oid).bind(cid).bind(parent).bind(&code).bind(&name_i18n).bind(&mode).bind(sort_order).bind(active).execute(&state.pool).await?;
    let _ = record_audit_event(
        &state.pool,
        "catalog.category_created",
        "category",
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
        Json(fetch_category_dto(&state, id).await?),
    ))
}

pub async fn categories_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let cat_id = parse_uuid_param(&id, "id")?;
    let cid: Option<Uuid> =
        sqlx::query_scalar("SELECT company_id FROM mise_catalog_categories WHERE id=$1")
            .bind(cat_id)
            .fetch_optional(&state.pool)
            .await?;
    let cid = cid.ok_or_else(|| AppError::NotFound("Category not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.view").await?;
    Ok(Json(fetch_category_dto(&state, cat_id).await?))
}

pub async fn categories_patch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let cat_id = parse_uuid_param(&id, "id")?;
    type CatPatchRow = (Uuid, Uuid, Option<Uuid>, String, Value, String, i32, bool);
    let row: Option<CatPatchRow> = sqlx::query_as(
        "SELECT company_id, organization_id, parent_id, code, name_i18n, applies_to_mode, sort_order, is_active FROM mise_catalog_categories WHERE id=$1",
    ).bind(cat_id).fetch_optional(&state.pool).await?;
    let (cid, oid, mut parent, mut code, mut name_i18n, mut mode, mut sort_order, mut active) =
        row.ok_or_else(|| AppError::NotFound("Category not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.manage").await?;
    if let Some(p) = opt_uuid_field(&body, "parent")? {
        assert_no_category_cycle(&state, Some(cat_id), cid, p).await?;
        parent = p;
    }
    if let Some(v) = body.get("code").and_then(|x| x.as_str()) {
        code = v.trim().to_string();
    }
    if let Some(v) = body.get("name_i18n") {
        name_i18n = v.clone();
    }
    if let Some(v) = body.get("applies_to_mode").and_then(|x| x.as_str()) {
        mode = v.to_string();
    }
    if let Some(v) = body.get("sort_order").and_then(|x| x.as_i64()) {
        sort_order = v.max(0) as i32;
    }
    if let Some(v) = body.get("is_active").and_then(|x| x.as_bool()) {
        active = v;
    }
    sqlx::query("UPDATE mise_catalog_categories SET parent_id=$1, code=$2, name_i18n=$3, applies_to_mode=$4, sort_order=$5, is_active=$6, updated_at=$7 WHERE id=$8")
        .bind(parent).bind(&code).bind(&name_i18n).bind(&mode).bind(sort_order).bind(active).bind(Utc::now()).bind(cat_id).execute(&state.pool).await?;
    let _ = record_audit_event(
        &state.pool,
        "catalog.category_updated",
        "category",
        &cat_id.to_string(),
        Some(user.id),
        &user.email,
        Some(oid),
        Some(cid),
        None,
        json!({}),
    )
    .await;
    Ok(Json(fetch_category_dto(&state, cat_id).await?))
}

pub async fn categories_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    let user = state.require_user(&headers).await?;
    let cat_id = parse_uuid_param(&id, "id")?;
    let row: Option<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT company_id, organization_id FROM mise_catalog_categories WHERE id=$1",
    )
    .bind(cat_id)
    .fetch_optional(&state.pool)
    .await?;
    let (cid, oid) = row.ok_or_else(|| AppError::NotFound("Category not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.manage").await?;
    sqlx::query("UPDATE mise_catalog_categories SET is_active=false, updated_at=$1 WHERE id=$2")
        .bind(Utc::now())
        .bind(cat_id)
        .execute(&state.pool)
        .await?;
    let _ = record_audit_event(
        &state.pool,
        "catalog.category_deactivated",
        "category",
        &cat_id.to_string(),
        Some(user.id),
        &user.email,
        Some(oid),
        Some(cid),
        None,
        json!({}),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

// ---------- Attribute Definitions ----------

fn validate_attr_definition(data_type: &str, options: &Value, rules: &Value) -> AppResult<()> {
    if !matches!(
        data_type,
        "text" | "number" | "decimal" | "select" | "boolean" | "date"
    ) {
        return Err(AppError::field_error(
            "data_type",
            "Invalid attribute data_type.",
        ));
    }
    if data_type == "select" {
        if let Some(arr) = options.as_array() {
            for opt in arr {
                let valid = opt
                    .get("value")
                    .and_then(|v| v.as_str())
                    .map(|s| !s.is_empty())
                    .unwrap_or(false);
                if !valid {
                    return Err(AppError::field_error(
                        "options",
                        "Each option must be an object with a non-empty 'value'.",
                    ));
                }
            }
        } else if !options.is_null() {
            return Err(AppError::field_error(
                "options",
                "Select options must be a list.",
            ));
        }
    }
    if let Some(pat) = rules
        .get("pattern")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        Regex::new(pat).map_err(|e| {
            AppError::field_error("validation_rules", &format!("Invalid regex pattern: {e}"))
        })?;
    }
    Ok(())
}

#[allow(clippy::type_complexity)]
async fn fetch_attr_def_dto(state: &AppState, id: Uuid) -> AppResult<Value> {
    let r: (Uuid, Uuid, Uuid, String, Value, String, String, Value, Value, bool, bool, i32, bool, DateTime<Utc>) = sqlx::query_as(
        "SELECT id, organization_id, company_id, code, name_i18n, data_type, unit_label, options, validation_rules,
                is_variant_axis, is_batch_level, sort_order, is_active, created_at
         FROM mise_attribute_definitions WHERE id=$1",
    ).bind(id).fetch_one(&state.pool).await?;
    Ok(json!({
        "id": r.0, "organization": r.1, "company": r.2, "code": r.3, "name_i18n": r.4,
        "data_type": r.5, "unit_label": r.6, "options": r.7, "validation_rules": r.8,
        "is_variant_axis": r.9, "is_batch_level": r.10, "sort_order": r.11, "is_active": r.12, "created_at": r.13,
    }))
}

pub async fn attributes_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> AppResult<Json<Vec<Value>>> {
    let user = state.require_user(&headers).await?;
    let companies =
        resolve_scope_companies(&state, &user, q.company_id.as_deref(), "catalog.view").await?;
    let comp_ids: Vec<Uuid> = companies.into_iter().map(|(c, _)| c).collect();
    if comp_ids.is_empty() {
        return Ok(Json(vec![]));
    }
    let include_inactive = q.include_inactive.as_deref() == Some("true");
    #[allow(clippy::type_complexity)]
    let rows: Vec<(Uuid, Uuid, Uuid, String, Value, String, String, Value, Value, bool, bool, i32, bool, DateTime<Utc>)> = sqlx::query_as(
        "SELECT id, organization_id, company_id, code, name_i18n, data_type, unit_label, options, validation_rules,
                is_variant_axis, is_batch_level, sort_order, is_active, created_at
         FROM mise_attribute_definitions
         WHERE company_id = ANY($1) AND ($2 = true OR is_active = true)
         ORDER BY sort_order, code",
    ).bind(&comp_ids).bind(include_inactive).fetch_all(&state.pool).await?;
    Ok(Json(rows.into_iter().map(|r| json!({
        "id": r.0, "organization": r.1, "company": r.2, "code": r.3, "name_i18n": r.4,
        "data_type": r.5, "unit_label": r.6, "options": r.7, "validation_rules": r.8,
        "is_variant_axis": r.9, "is_batch_level": r.10, "sort_order": r.11, "is_active": r.12, "created_at": r.13,
    })).collect()))
}

pub async fn attributes_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let cid = parse_uuid_param(&req_str(&body, "company")?, "company")?;
    let oid = require_company_perm(&state, &user, cid, "catalog.manage").await?;
    let code = req_str(&body, "code")?;
    let name_i18n = body
        .get("name_i18n")
        .cloned()
        .unwrap_or_else(|| json!({"ru": code, "az": code, "en": code}));
    let data_type = body
        .get("data_type")
        .and_then(|v| v.as_str())
        .unwrap_or("text")
        .to_string();
    let unit_label = body
        .get("unit_label")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let options = body.get("options").cloned().unwrap_or_else(|| json!([]));
    let rules = body
        .get("validation_rules")
        .cloned()
        .unwrap_or_else(|| json!({}));
    validate_attr_definition(&data_type, &options, &rules)?;
    let is_axis = body
        .get("is_variant_axis")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let is_batch = body
        .get("is_batch_level")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let sort_order = body
        .get("sort_order")
        .and_then(|v| v.as_i64())
        .unwrap_or(100)
        .max(0) as i32;
    let active = body
        .get("is_active")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_attribute_definitions
         (id, created_at, updated_at, organization_id, company_id, code, name_i18n, data_type, unit_label, options, validation_rules, is_variant_axis, is_batch_level, sort_order, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)",
    ).bind(id).bind(now).bind(oid).bind(cid).bind(&code).bind(&name_i18n).bind(&data_type)
     .bind(&unit_label).bind(&options).bind(&rules).bind(is_axis).bind(is_batch).bind(sort_order).bind(active)
     .execute(&state.pool).await?;
    let _ = record_audit_event(
        &state.pool,
        "catalog.attribute_created",
        "attributedefinition",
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
        Json(fetch_attr_def_dto(&state, id).await?),
    ))
}

pub async fn attributes_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let aid = parse_uuid_param(&id, "id")?;
    let cid: Option<Uuid> =
        sqlx::query_scalar("SELECT company_id FROM mise_attribute_definitions WHERE id=$1")
            .bind(aid)
            .fetch_optional(&state.pool)
            .await?;
    let cid = cid.ok_or_else(|| AppError::NotFound("Attribute definition not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.view").await?;
    Ok(Json(fetch_attr_def_dto(&state, aid).await?))
}

pub async fn attributes_patch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let aid = parse_uuid_param(&id, "id")?;
    #[allow(clippy::type_complexity)]
    let row: Option<(Uuid, Uuid, String, Value, String, String, Value, Value, bool, bool, i32, bool)> = sqlx::query_as(
        "SELECT company_id, organization_id, code, name_i18n, data_type, unit_label, options, validation_rules, is_variant_axis, is_batch_level, sort_order, is_active
         FROM mise_attribute_definitions WHERE id=$1",
    ).bind(aid).fetch_optional(&state.pool).await?;
    let (
        cid,
        oid,
        mut code,
        mut name_i18n,
        mut dt,
        mut unit,
        mut opts,
        mut rules,
        mut axis,
        mut batch,
        mut sort,
        mut active,
    ) = row.ok_or_else(|| AppError::NotFound("Attribute definition not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.manage").await?;
    if let Some(v) = body.get("code").and_then(|x| x.as_str()) {
        code = v.trim().to_string();
    }
    if let Some(v) = body.get("name_i18n") {
        name_i18n = v.clone();
    }
    if let Some(v) = body.get("data_type").and_then(|x| x.as_str()) {
        dt = v.to_string();
    }
    if let Some(v) = body.get("unit_label").and_then(|x| x.as_str()) {
        unit = v.to_string();
    }
    if let Some(v) = body.get("options") {
        opts = v.clone();
    }
    if let Some(v) = body.get("validation_rules") {
        rules = v.clone();
    }
    if let Some(v) = body.get("is_variant_axis").and_then(|x| x.as_bool()) {
        axis = v;
    }
    if let Some(v) = body.get("is_batch_level").and_then(|x| x.as_bool()) {
        batch = v;
    }
    if let Some(v) = body.get("sort_order").and_then(|x| x.as_i64()) {
        sort = v.max(0) as i32;
    }
    if let Some(v) = body.get("is_active").and_then(|x| x.as_bool()) {
        active = v;
    }
    validate_attr_definition(&dt, &opts, &rules)?;
    sqlx::query(
        "UPDATE mise_attribute_definitions SET code=$1, name_i18n=$2, data_type=$3, unit_label=$4, options=$5, validation_rules=$6,
                is_variant_axis=$7, is_batch_level=$8, sort_order=$9, is_active=$10, updated_at=$11 WHERE id=$12",
    ).bind(&code).bind(&name_i18n).bind(&dt).bind(&unit).bind(&opts).bind(&rules)
     .bind(axis).bind(batch).bind(sort).bind(active).bind(Utc::now()).bind(aid).execute(&state.pool).await?;
    let _ = record_audit_event(
        &state.pool,
        "catalog.attribute_updated",
        "attributedefinition",
        &aid.to_string(),
        Some(user.id),
        &user.email,
        Some(oid),
        Some(cid),
        None,
        json!({}),
    )
    .await;
    Ok(Json(fetch_attr_def_dto(&state, aid).await?))
}

pub async fn attributes_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    let user = state.require_user(&headers).await?;
    let aid = parse_uuid_param(&id, "id")?;
    let row: Option<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT company_id, organization_id FROM mise_attribute_definitions WHERE id=$1",
    )
    .bind(aid)
    .fetch_optional(&state.pool)
    .await?;
    let (cid, oid) =
        row.ok_or_else(|| AppError::NotFound("Attribute definition not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.manage").await?;
    sqlx::query("UPDATE mise_attribute_definitions SET is_active=false, updated_at=$1 WHERE id=$2")
        .bind(Utc::now())
        .bind(aid)
        .execute(&state.pool)
        .await?;
    let _ = record_audit_event(
        &state.pool,
        "catalog.attribute_deactivated",
        "attributedefinition",
        &aid.to_string(),
        Some(user.id),
        &user.email,
        Some(oid),
        Some(cid),
        None,
        json!({}),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

// ---------- Price Lists ----------

async fn fetch_price_list_dto(state: &AppState, id: Uuid) -> AppResult<Value> {
    #[allow(clippy::type_complexity)]
    let r: (Uuid, Uuid, Uuid, Option<Uuid>, Option<String>, String, String, String, bool, Option<NaiveDate>, Option<NaiveDate>, bool, i64, DateTime<Utc>) = sqlx::query_as(
        "SELECT pl.id, pl.organization_id, pl.company_id, pl.branch_id, b.name, pl.code, pl.name, pl.currency, pl.is_default,
                pl.valid_from, pl.valid_to, pl.is_active,
                (SELECT COUNT(*) FROM mise_price_list_items i WHERE i.price_list_id = pl.id), pl.created_at
         FROM mise_price_lists pl LEFT JOIN mise_branches b ON b.id = pl.branch_id WHERE pl.id=$1",
    ).bind(id).fetch_one(&state.pool).await?;
    Ok(json!({
        "id": r.0, "organization": r.1, "company": r.2, "branch": r.3, "branch_name": r.4,
        "code": r.5, "name": r.6, "currency": r.7, "is_default": r.8,
        "valid_from": r.9, "valid_to": r.10, "is_active": r.11, "items_count": r.12, "created_at": r.13,
    }))
}

pub async fn price_lists_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> AppResult<Json<Vec<Value>>> {
    let user = state.require_user(&headers).await?;
    let companies =
        resolve_scope_companies(&state, &user, q.company_id.as_deref(), "catalog.view").await?;
    let comp_ids: Vec<Uuid> = companies.into_iter().map(|(c, _)| c).collect();
    if comp_ids.is_empty() {
        return Ok(Json(vec![]));
    }
    let include_inactive = q.include_inactive.as_deref() == Some("true");
    #[allow(clippy::type_complexity)]
    let rows: Vec<(Uuid, Uuid, Uuid, Option<Uuid>, Option<String>, String, String, String, bool, Option<NaiveDate>, Option<NaiveDate>, bool, i64, DateTime<Utc>)> = sqlx::query_as(
        "SELECT pl.id, pl.organization_id, pl.company_id, pl.branch_id, b.name, pl.code, pl.name, pl.currency, pl.is_default,
                pl.valid_from, pl.valid_to, pl.is_active,
                (SELECT COUNT(*) FROM mise_price_list_items i WHERE i.price_list_id = pl.id), pl.created_at
         FROM mise_price_lists pl LEFT JOIN mise_branches b ON b.id = pl.branch_id
         WHERE pl.company_id = ANY($1) AND ($2 = true OR pl.is_active = true)
         ORDER BY pl.is_default DESC, pl.name",
    ).bind(&comp_ids).bind(include_inactive).fetch_all(&state.pool).await?;
    Ok(Json(rows.into_iter().map(|r| json!({
        "id": r.0, "organization": r.1, "company": r.2, "branch": r.3, "branch_name": r.4,
        "code": r.5, "name": r.6, "currency": r.7, "is_default": r.8,
        "valid_from": r.9, "valid_to": r.10, "is_active": r.11, "items_count": r.12, "created_at": r.13,
    })).collect()))
}

pub async fn price_lists_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let cid = parse_uuid_param(&req_str(&body, "company")?, "company")?;
    let oid = require_company_perm(&state, &user, cid, "catalog.manage").await?;
    let branch = opt_uuid_field(&body, "branch")?.flatten();
    if let Some(bid) = branch {
        let b_comp: Option<Uuid> =
            sqlx::query_scalar("SELECT company_id FROM mise_branches WHERE id=$1")
                .bind(bid)
                .fetch_optional(&state.pool)
                .await?;
        if b_comp != Some(cid) {
            return Err(AppError::BadRequest(
                "Price list branch must belong to the same company.".into(),
            ));
        }
    }
    let code = req_str(&body, "code")?;
    let name = req_str(&body, "name")?;
    let currency = body
        .get("currency")
        .and_then(|v| v.as_str())
        .unwrap_or("AZN")
        .to_string();
    let is_default = body
        .get("is_default")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let valid_from = opt_date_field(&body, "valid_from")?.flatten();
    let valid_to = opt_date_field(&body, "valid_to")?.flatten();
    if let (Some(vf), Some(vt)) = (valid_from, valid_to) {
        if vt < vf {
            return Err(AppError::BadRequest(
                "valid_to cannot precede valid_from.".into(),
            ));
        }
    }
    let active = body
        .get("is_active")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_price_lists (id, created_at, updated_at, organization_id, company_id, branch_id, code, name, currency, is_default, valid_from, valid_to, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)",
    ).bind(id).bind(now).bind(oid).bind(cid).bind(branch).bind(&code).bind(&name).bind(&currency)
     .bind(is_default).bind(valid_from).bind(valid_to).bind(active).execute(&state.pool).await?;
    Ok((
        StatusCode::CREATED,
        Json(fetch_price_list_dto(&state, id).await?),
    ))
}

pub async fn price_lists_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let pid = parse_uuid_param(&id, "id")?;
    let cid: Option<Uuid> =
        sqlx::query_scalar("SELECT company_id FROM mise_price_lists WHERE id=$1")
            .bind(pid)
            .fetch_optional(&state.pool)
            .await?;
    let cid = cid.ok_or_else(|| AppError::NotFound("Price list not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.view").await?;
    Ok(Json(fetch_price_list_dto(&state, pid).await?))
}

pub async fn price_lists_patch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let pid = parse_uuid_param(&id, "id")?;
    type PriceListPatchRow = (
        Uuid,
        Uuid,
        Option<Uuid>,
        String,
        String,
        String,
        bool,
        Option<NaiveDate>,
        Option<NaiveDate>,
        bool,
    );
    let row: Option<PriceListPatchRow> = sqlx::query_as(
        "SELECT company_id, organization_id, branch_id, code, name, currency, is_default, valid_from, valid_to, is_active FROM mise_price_lists WHERE id=$1",
    ).bind(pid).fetch_optional(&state.pool).await?;
    let (cid, oid, mut branch, mut code, mut name, mut cur, mut is_def, mut vf, mut vt, mut active) =
        row.ok_or_else(|| AppError::NotFound("Price list not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.manage").await?;
    if let Some(b) = opt_uuid_field(&body, "branch")? {
        branch = b;
    }
    if let Some(v) = body.get("code").and_then(|x| x.as_str()) {
        code = v.trim().to_string();
    }
    if let Some(v) = body.get("name").and_then(|x| x.as_str()) {
        name = v.trim().to_string();
    }
    if let Some(v) = body.get("currency").and_then(|x| x.as_str()) {
        cur = v.to_string();
    }
    if let Some(v) = body.get("is_default").and_then(|x| x.as_bool()) {
        is_def = v;
    }
    if let Some(v) = opt_date_field(&body, "valid_from")? {
        vf = v;
    }
    if let Some(v) = opt_date_field(&body, "valid_to")? {
        vt = v;
    }
    if let Some(v) = body.get("is_active").and_then(|x| x.as_bool()) {
        active = v;
    }
    if let (Some(a), Some(b)) = (vf, vt) {
        if b < a {
            return Err(AppError::BadRequest(
                "valid_to cannot precede valid_from.".into(),
            ));
        }
    }
    sqlx::query("UPDATE mise_price_lists SET branch_id=$1, code=$2, name=$3, currency=$4, is_default=$5, valid_from=$6, valid_to=$7, is_active=$8, updated_at=$9 WHERE id=$10")
        .bind(branch).bind(&code).bind(&name).bind(&cur).bind(is_def).bind(vf).bind(vt).bind(active).bind(Utc::now()).bind(pid).execute(&state.pool).await?;
    let _ = record_audit_event(
        &state.pool,
        "catalog.price_list_updated",
        "pricelist",
        &pid.to_string(),
        Some(user.id),
        &user.email,
        Some(oid),
        Some(cid),
        None,
        json!({}),
    )
    .await;
    Ok(Json(fetch_price_list_dto(&state, pid).await?))
}

pub async fn price_lists_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    let user = state.require_user(&headers).await?;
    let pid = parse_uuid_param(&id, "id")?;
    let row: Option<(Uuid, Uuid)> =
        sqlx::query_as("SELECT company_id, organization_id FROM mise_price_lists WHERE id=$1")
            .bind(pid)
            .fetch_optional(&state.pool)
            .await?;
    let (cid, oid) = row.ok_or_else(|| AppError::NotFound("Price list not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.manage").await?;
    sqlx::query("UPDATE mise_price_lists SET is_active=false, updated_at=$1 WHERE id=$2")
        .bind(Utc::now())
        .bind(pid)
        .execute(&state.pool)
        .await?;
    let _ = record_audit_event(
        &state.pool,
        "catalog.price_list_deactivated",
        "pricelist",
        &pid.to_string(),
        Some(user.id),
        &user.email,
        Some(oid),
        Some(cid),
        None,
        json!({}),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn price_list_items_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(price_list_id): Path<String>,
) -> AppResult<Json<Vec<Value>>> {
    let user = state.require_user(&headers).await?;
    let pl_id = parse_uuid_param(&price_list_id, "price_list_id")?;
    let cid: Option<Uuid> =
        sqlx::query_scalar("SELECT company_id FROM mise_price_lists WHERE id=$1")
            .bind(pl_id)
            .fetch_optional(&state.pool)
            .await?;
    let cid = cid.ok_or_else(|| AppError::NotFound("Price list not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.view").await?;
    type PriceListItemRow = (
        Uuid,
        Uuid,
        Uuid,
        String,
        String,
        Option<Uuid>,
        Option<String>,
        Decimal,
        Decimal,
        Option<NaiveDate>,
        Option<NaiveDate>,
    );
    let rows: Vec<PriceListItemRow> = sqlx::query_as(
        "SELECT i.id, i.price_list_id, i.product_id, p.name, p.sku, i.variant_id, v.sku, i.price, i.min_qty, i.valid_from, i.valid_to
         FROM mise_price_list_items i
         JOIN mise_products p ON p.id = i.product_id
         LEFT JOIN mise_product_variants v ON v.id = i.variant_id
         WHERE i.price_list_id = $1
         ORDER BY p.name, i.min_qty",
    ).bind(pl_id).fetch_all(&state.pool).await?;
    Ok(Json(rows.into_iter().map(|r| json!({
        "id": r.0, "price_list": r.1, "product": r.2, "product_name": r.3, "product_sku": r.4,
        "variant": r.5, "variant_sku": r.6, "price": fmt4(r.7), "min_qty": fmt4(r.8),
        "valid_from": r.9, "valid_to": r.10,
    })).collect()))
}

pub async fn price_list_items_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(price_list_id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let pl_id = parse_uuid_param(&price_list_id, "price_list_id")?;
    let pl: Option<(Uuid, Uuid)> =
        sqlx::query_as("SELECT company_id, organization_id FROM mise_price_lists WHERE id=$1")
            .bind(pl_id)
            .fetch_optional(&state.pool)
            .await?;
    let (cid, oid) = pl.ok_or_else(|| AppError::NotFound("Price list not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.manage").await?;
    let prod_id = parse_uuid_param(&req_str(&body, "product")?, "product")?;
    let var_id = opt_uuid_field(&body, "variant")?.flatten();
    let price = q4(
        parse_decimal_field(body.get("price").unwrap_or(&Value::Null), "price")
            .map_err(|m| AppError::field_error("price", &m))?,
    );
    if price < ZERO {
        return Err(AppError::field_error("price", "Price cannot be negative."));
    }
    let min_qty =
        match body.get("min_qty") {
            Some(v) => q4(parse_decimal_field(v, "min_qty")
                .map_err(|m| AppError::field_error("min_qty", &m))?),
            None => Decimal::ONE,
        };
    let vf = opt_date_field(&body, "valid_from")?.flatten();
    let vt = opt_date_field(&body, "valid_to")?.flatten();
    let prod_row: Option<(Uuid, String, String)> =
        sqlx::query_as("SELECT company_id, name, sku FROM mise_products WHERE id=$1")
            .bind(prod_id)
            .fetch_optional(&state.pool)
            .await?;
    let (p_comp, p_name, p_sku) =
        prod_row.ok_or_else(|| AppError::BadRequest("Product not found.".into()))?;
    if p_comp != cid {
        return Err(AppError::BadRequest(
            "Product must belong to the price list company.".into(),
        ));
    }
    let var_sku = if let Some(vid) = var_id {
        let vr: Option<(Uuid, String)> =
            sqlx::query_as("SELECT product_id, sku FROM mise_product_variants WHERE id=$1")
                .bind(vid)
                .fetch_optional(&state.pool)
                .await?;
        match vr {
            Some((vp, vs)) if vp == prod_id => Some(vs),
            _ => {
                return Err(AppError::BadRequest(
                    "Variant must belong to the selected product.".into(),
                ))
            }
        }
    } else {
        None
    };
    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_price_list_items (id, created_at, updated_at, organization_id, company_id, price_list_id, product_id, variant_id, price, min_qty, valid_from, valid_to)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
    ).bind(id).bind(now).bind(oid).bind(cid).bind(pl_id).bind(prod_id).bind(var_id).bind(price).bind(min_qty).bind(vf).bind(vt).execute(&state.pool).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": id, "price_list": pl_id, "product": prod_id, "product_name": p_name, "product_sku": p_sku,
            "variant": var_id, "variant_sku": var_sku, "price": fmt4(price), "min_qty": fmt4(min_qty),
            "valid_from": vf, "valid_to": vt,
        })),
    ))
}

// ---------- Products & Nested Resources ----------

async fn fetch_barcodes_for_product(
    state: &AppState,
    product_id: Uuid,
    variant_id: Option<Uuid>,
) -> AppResult<Vec<Value>> {
    type BarcodeRow = (
        Uuid,
        Uuid,
        Uuid,
        Uuid,
        Option<Uuid>,
        String,
        String,
        bool,
        bool,
    );
    let rows: Vec<BarcodeRow> = if let Some(vid) = variant_id {
        sqlx::query_as(
            "SELECT id, organization_id, company_id, product_id, variant_id, code, barcode_type, is_primary, is_active
             FROM mise_barcodes WHERE variant_id=$1 ORDER BY is_primary DESC, code",
        ).bind(vid).fetch_all(&state.pool).await?
    } else {
        sqlx::query_as(
            "SELECT id, organization_id, company_id, product_id, variant_id, code, barcode_type, is_primary, is_active
             FROM mise_barcodes WHERE product_id=$1 ORDER BY is_primary DESC, code",
        ).bind(product_id).fetch_all(&state.pool).await?
    };
    Ok(rows
        .into_iter()
        .map(|r| {
            json!({
                "id": r.0, "organization": r.1, "company": r.2, "product": r.3, "variant": r.4,
                "code": r.5, "barcode_type": r.6, "is_primary": r.7, "is_active": r.8,
            })
        })
        .collect())
}

async fn fetch_attr_values(
    state: &AppState,
    product_id: Uuid,
    variant_id: Option<Uuid>,
) -> AppResult<Vec<Value>> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(Uuid, Uuid, Option<Uuid>, Uuid, String, Value, String, String, String, Option<Decimal>, Option<bool>, Option<NaiveDate>, String, String)> = sqlx::query_as(
        "SELECT av.id, av.product_id, av.variant_id, av.attribute_id, ad.code, ad.name_i18n, ad.data_type, ad.unit_label,
                av.value_text, av.value_decimal, av.value_boolean, av.value_date, av.value_option, av.display_value
         FROM mise_attribute_values av
         JOIN mise_attribute_definitions ad ON ad.id = av.attribute_id
         WHERE av.product_id = $1 AND (($2::uuid IS NULL) OR av.variant_id = $2)
         ORDER BY ad.sort_order, ad.code",
    ).bind(product_id).bind(variant_id).fetch_all(&state.pool).await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            json!({
                "id": r.0, "product": r.1, "variant": r.2, "attribute": r.3, "attribute_code": r.4,
                "attribute_name_i18n": r.5, "data_type": r.6, "unit_label": r.7,
                "value_text": r.8, "value_decimal": fmt_opt4(r.9), "value_boolean": r.10,
                "value_date": r.11, "value_option": r.12, "display_value": r.13,
            })
        })
        .collect())
}

async fn fetch_variant_dto(
    state: &AppState,
    variant_id: Uuid,
    include_cost: bool,
) -> AppResult<Value> {
    #[allow(clippy::type_complexity)]
    let r: (Uuid, Uuid, String, String, Option<Decimal>, Option<Decimal>, Option<Decimal>, Option<Decimal>, bool, bool, bool, Decimal, Decimal, Decimal, Decimal) = sqlx::query_as(
        "SELECT v.id, v.product_id, v.name, v.sku, v.purchase_price, v.retail_price, v.min_price, v.min_stock_qty,
                v.is_default, v.is_archived, v.is_active,
                COALESCE(v.purchase_price, p.purchase_price),
                COALESCE(v.retail_price, p.retail_price),
                COALESCE(v.min_price, p.min_price),
                COALESCE(v.min_stock_qty, p.min_stock_qty)
         FROM mise_product_variants v
         JOIN mise_products p ON p.id = v.product_id
         WHERE v.id = $1",
    ).bind(variant_id).fetch_one(&state.pool).await?;
    let barcodes = fetch_barcodes_for_product(state, r.1, Some(r.0)).await?;
    let attrs = fetch_attr_values(state, r.1, Some(r.0)).await?;
    let mut obj = json!({
        "id": r.0, "product": r.1, "name": r.2, "sku": r.3,
        "purchase_price": fmt_opt4(r.4),
        "effective_purchase_price": fmt4(r.11),
        "retail_price": fmt_opt4(r.5),
        "effective_retail_price": fmt4(r.12),
        "min_price": fmt_opt4(r.6),
        "effective_min_price": fmt4(r.13),
        "min_stock_qty": fmt_opt4(r.7),
        "effective_min_stock_qty": fmt4(r.14),
        "is_default": r.8, "is_archived": r.9, "is_active": r.10,
        "barcodes": barcodes, "attribute_values": attrs,
    });
    if !include_cost {
        strip_keys(&mut obj, &["purchase_price", "effective_purchase_price"]);
    }
    Ok(obj)
}

#[derive(sqlx::FromRow)]
struct ProductDetailRow {
    id: Uuid,
    organization_id: Uuid,
    company_id: Uuid,
    name: String,
    name_i18n: Value,
    sku: String,
    product_type: String,
    category_id: Option<Uuid>,
    category_name_i18n: Option<Value>,
    brand_id: Option<Uuid>,
    brand_name: Option<String>,
    base_uom_id: Uuid,
    base_uom_symbol: String,
    base_uom_code: String,
    purchase_price: Decimal,
    retail_price: Decimal,
    min_price: Decimal,
    track_inventory: bool,
    track_batches: bool,
    track_expiry: bool,
    min_stock_qty: Decimal,
    description: String,
    extension_metadata: Value,
    is_archived: bool,
    is_active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

async fn fetch_product_detail_dto(
    state: &AppState,
    product_id: Uuid,
    branch_id: Option<Uuid>,
    include_cost: bool,
) -> AppResult<Value> {
    let r: ProductDetailRow = sqlx::query_as(
        "SELECT p.id, p.organization_id, p.company_id, p.name, p.name_i18n, p.sku, p.product_type,
                p.category_id, c.name_i18n AS category_name_i18n, p.brand_id, b.name AS brand_name,
                p.base_uom_id, u.symbol AS base_uom_symbol, u.code AS base_uom_code,
                p.purchase_price, p.retail_price, p.min_price, p.track_inventory, p.track_batches, p.track_expiry,
                p.min_stock_qty, p.description, p.extension_metadata, p.is_archived, p.is_active, p.created_at, p.updated_at
         FROM mise_products p
         LEFT JOIN mise_catalog_categories c ON c.id = p.category_id
         LEFT JOIN mise_brands b ON b.id = p.brand_id
         JOIN mise_uoms u ON u.id = p.base_uom_id
         WHERE p.id = $1",
    ).bind(product_id).fetch_one(&state.pool).await?;

    let var_ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM mise_product_variants WHERE product_id=$1 ORDER BY is_default DESC, sku",
    )
    .bind(product_id)
    .fetch_all(&state.pool)
    .await?;
    let mut variants = Vec::with_capacity(var_ids.len());
    for vid in &var_ids {
        variants.push(fetch_variant_dto(state, *vid, include_cost).await?);
    }
    let barcodes = fetch_barcodes_for_product(state, product_id, None).await?;
    type ImgRow = (Uuid, Uuid, Option<Uuid>, String, String, i32, bool);
    let img_rows: Vec<ImgRow> = sqlx::query_as(
        "SELECT id, product_id, variant_id, image_url, alt_text, sort_order, is_primary
         FROM mise_product_images WHERE product_id=$1 ORDER BY is_primary DESC, sort_order, created_at",
    ).bind(product_id).fetch_all(&state.pool).await?;
    let images: Vec<Value> = img_rows.into_iter().map(|i| json!({
        "id": i.0, "product": i.1, "variant": i.2, "image_url": i.3, "alt_text": i.4, "sort_order": i.5, "is_primary": i.6,
    })).collect();
    let attrs = fetch_attr_values(state, product_id, None).await?;

    let (stock_scope, stock_branch_id, stock_on_hand, stock_reserved, stock_available) =
        if let Some(bid) = branch_id {
            let (oh, res): (Decimal, Decimal) = sqlx::query_as(
            "SELECT COALESCE(SUM(sb.on_hand_qty), 0)::numeric(18,4), COALESCE(SUM(sb.reserved_qty), 0)::numeric(18,4)
             FROM mise_stock_balances sb
             JOIN mise_stock_locations sl ON sl.id = sb.location_id
             WHERE sb.product_id = $1 AND sb.branch_id = $2 AND sl.location_type = 'main'",
        ).bind(product_id).bind(bid).fetch_one(&state.pool).await?;
            (
                "branch_main",
                json!(bid.to_string()),
                json!(fmt4(oh)),
                json!(fmt4(res)),
                json!(fmt4(oh - res)),
            )
        } else {
            (
                "unspecified",
                Value::Null,
                Value::Null,
                Value::Null,
                Value::Null,
            )
        };

    let mut obj = json!({
        "id": r.id, "organization": r.organization_id, "company": r.company_id, "name": r.name, "name_i18n": r.name_i18n,
        "sku": r.sku, "product_type": r.product_type, "category": r.category_id, "category_name_i18n": r.category_name_i18n,
        "brand": r.brand_id, "brand_name": r.brand_name, "base_uom": r.base_uom_id, "base_uom_symbol": r.base_uom_symbol, "base_uom_code": r.base_uom_code,
        "purchase_price": fmt4(r.purchase_price), "retail_price": fmt4(r.retail_price), "min_price": fmt4(r.min_price),
        "track_inventory": r.track_inventory, "track_batches": r.track_batches, "track_expiry": r.track_expiry,
        "min_stock_qty": fmt4(r.min_stock_qty), "description": r.description, "extension_metadata": r.extension_metadata,
        "is_archived": r.is_archived, "is_active": r.is_active,
        "variants_count": var_ids.len(),
        "stock_scope": stock_scope, "stock_branch_id": stock_branch_id,
        "stock_on_hand": stock_on_hand, "stock_reserved": stock_reserved, "stock_available": stock_available,
        "variants": variants, "barcodes": barcodes, "images": images, "attribute_values": attrs,
        "created_at": r.created_at, "updated_at": r.updated_at,
    });
    if !include_cost {
        strip_keys(&mut obj, &["purchase_price"]);
    }
    Ok(obj)
}

#[derive(Debug, Deserialize)]
pub struct ProductListQuery {
    pub company_id: Option<String>,
    pub branch_id: Option<String>,
    pub search: Option<String>,
    pub product_type: Option<String>,
    pub category_id: Option<String>,
    pub brand_id: Option<String>,
    pub is_archived: Option<String>,
    pub low_stock: Option<String>,
    pub ordering: Option<String>,
    pub page: Option<i64>,
    pub page_size: Option<i64>,
}

pub async fn products_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ProductListQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_id = if let Some(ref raw_bid) = q.branch_id {
        let bid = parse_uuid_param(raw_bid, "branch_id")?;
        let scope = assert_branch_access(&state.pool, &user, bid).await?;
        if let Some(ref raw_cid) = q.company_id {
            let cid = parse_uuid_param(raw_cid, "company_id")?;
            if scope.company_id != cid {
                return Err(AppError::field_error(
                    "branch_id",
                    "Branch does not belong to the specified company.",
                ));
            }
        }
        require_company_perm(&state, &user, scope.company_id, "catalog.view").await?;
        Some((bid, scope.company_id, scope.organization_id))
    } else {
        None
    };

    let companies = if let Some((_, cid, oid)) = branch_id {
        vec![(cid, oid)]
    } else {
        resolve_scope_companies(&state, &user, q.company_id.as_deref(), "catalog.view").await?
    };

    let (page, page_size, offset) = page_params(q.page, q.page_size);
    if companies.is_empty() {
        return Ok(Json(paginated_response(
            0,
            page,
            page_size,
            vec![],
            "/api/v1/catalog/products/",
        )));
    }

    if q.low_stock.as_deref() == Some("true") && branch_id.is_none() {
        return Err(AppError::field_error(
            "branch_id",
            "branch_id is required when filtering by low_stock=true.",
        ));
    }

    let include_cost = can_view_cost_all(&state, user.id, &companies).await?;
    let comp_ids: Vec<Uuid> = companies.iter().map(|(c, _)| *c).collect();
    let branch_uuid = branch_id.map(|(b, _, _)| b);

    let search = q.search.as_deref().unwrap_or("").trim().to_string();
    let category_uuid = if let Some(ref s) = q.category_id {
        if !s.is_empty() {
            Some(parse_uuid_param(s, "category_id")?)
        } else {
            None
        }
    } else {
        None
    };
    let brand_uuid = if let Some(ref s) = q.brand_id {
        if !s.is_empty() {
            Some(parse_uuid_param(s, "brand_id")?)
        } else {
            None
        }
    } else {
        None
    };
    let product_type = q
        .product_type
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let archived = q.is_archived.as_deref().unwrap_or("false");
    let low_stock = q.low_stock.as_deref() == Some("true");

    let push_filters = |qb: &mut QueryBuilder<'_, Postgres>| {
        qb.push(" WHERE p.company_id = ANY(")
            .push_bind(comp_ids.clone())
            .push(")");
        match archived {
            "true" => {
                qb.push(" AND p.is_archived = true");
            }
            "all" => {}
            _ => {
                qb.push(" AND p.is_archived = false");
            }
        }
        if let Some(ref pt) = product_type {
            qb.push(" AND p.product_type = ").push_bind(pt.clone());
        }
        if let Some(cat_id) = category_uuid {
            qb.push(" AND (p.category_id = ")
                .push_bind(cat_id)
                .push(" OR c.parent_id = ")
                .push_bind(cat_id)
                .push(")");
        }
        if let Some(br_id) = brand_uuid {
            qb.push(" AND p.brand_id = ").push_bind(br_id);
        }
        if !search.is_empty() {
            let pat = format!("%{search}%");
            qb.push(" AND p.id IN (")
                .push("SELECT p2.id FROM mise_products p2 WHERE p2.company_id = ANY(")
                .push_bind(comp_ids.clone())
                .push(") AND (p2.name ILIKE ")
                .push_bind(pat.clone())
                .push(" OR p2.sku ILIKE ")
                .push_bind(pat.clone())
                .push(") UNION SELECT pv.product_id FROM mise_product_variants pv WHERE pv.company_id = ANY(")
                .push_bind(comp_ids.clone())
                .push(") AND (pv.sku ILIKE ")
                .push_bind(pat.clone())
                .push(" OR pv.name ILIKE ")
                .push_bind(pat.clone())
                .push(") UNION SELECT bc.product_id FROM mise_barcodes bc WHERE bc.company_id = ANY(")
                .push_bind(comp_ids.clone())
                .push(") AND bc.code ILIKE ")
                .push_bind(pat)
                .push(")");
        }
        if low_stock {
            if let Some(bid) = branch_uuid {
                qb.push(" AND p.track_inventory = true AND EXISTS (")
                  .push("SELECT 1 FROM mise_stock_balances sb ")
                  .push("JOIN mise_stock_locations sl ON sl.id = sb.location_id ")
                  .push("JOIN mise_product_variants pv ON pv.id = sb.variant_id ")
                  .push("WHERE sb.product_id = p.id AND sb.branch_id = ").push_bind(bid)
                  .push(" AND sl.location_type = 'main' ")
                  .push("AND ((pv.min_stock_qty IS NOT NULL AND pv.min_stock_qty > 0 AND sb.on_hand_qty < pv.min_stock_qty) ")
                  .push("OR (pv.min_stock_qty IS NULL AND p.min_stock_qty > 0 AND sb.on_hand_qty < p.min_stock_qty)))");
            }
        }
    };

    let mut count_qb = QueryBuilder::<Postgres>::new(
        "SELECT COUNT(*) FROM mise_products p LEFT JOIN mise_catalog_categories c ON c.id = p.category_id",
    );
    push_filters(&mut count_qb);
    let total: i64 = count_qb.build_query_scalar().fetch_one(&state.pool).await?;

    let order_sql = match (
        q.ordering.as_deref().unwrap_or("name"),
        branch_uuid.is_some(),
    ) {
        ("-name", _) => "p.name DESC",
        ("sku", _) => "p.sku ASC",
        ("-sku", _) => "p.sku DESC",
        ("retail_price", _) => "p.retail_price ASC",
        ("-retail_price", _) => "p.retail_price DESC",
        ("updated_at", _) => "p.updated_at ASC",
        ("-updated_at", _) => "p.updated_at DESC",
        ("stock_on_hand", true) => "stock_on_hand ASC",
        ("-stock_on_hand", true) => "stock_on_hand DESC",
        ("stock_available", true) => "stock_available ASC",
        ("-stock_available", true) => "stock_available DESC",
        _ => "p.name ASC",
    };

    #[derive(sqlx::FromRow)]
    struct ProductListRow {
        id: Uuid,
        company_id: Uuid,
        name: String,
        name_i18n: Value,
        sku: String,
        product_type: String,
        category_id: Option<Uuid>,
        category_name_i18n: Option<Value>,
        brand_id: Option<Uuid>,
        brand_name: Option<String>,
        base_uom_id: Uuid,
        base_uom_symbol: String,
        purchase_price: Decimal,
        retail_price: Decimal,
        min_price: Decimal,
        track_inventory: bool,
        track_batches: bool,
        track_expiry: bool,
        min_stock_qty: Decimal,
        is_archived: bool,
        is_active: bool,
        variants_count: i64,
        primary_barcode: String,
        default_variant_id: Option<Uuid>,
        stock_on_hand: Option<Decimal>,
        stock_reserved: Option<Decimal>,
        stock_available: Option<Decimal>,
        updated_at: DateTime<Utc>,
    }

    let mut qb = QueryBuilder::<Postgres>::new(
        "SELECT p.id, p.company_id, p.name, p.name_i18n, p.sku, p.product_type, p.category_id, c.name_i18n AS category_name_i18n,
                p.brand_id, b.name AS brand_name, p.base_uom_id, u.symbol AS base_uom_symbol, p.purchase_price, p.retail_price, p.min_price,
                p.track_inventory, p.track_batches, p.track_expiry, p.min_stock_qty, p.is_archived, p.is_active,
                (SELECT COUNT(*) FROM mise_product_variants pv WHERE pv.product_id = p.id) AS variants_count,
                COALESCE((SELECT bc.code FROM mise_barcodes bc WHERE bc.product_id = p.id AND bc.is_active = true ORDER BY bc.is_primary DESC, bc.code ASC LIMIT 1), '') AS primary_barcode,
                (SELECT pv.id FROM mise_product_variants pv WHERE pv.product_id = p.id AND pv.is_active = true ORDER BY pv.is_default DESC, pv.sku ASC LIMIT 1) AS default_variant_id, ",
    );
    if let Some(bid) = branch_uuid {
        qb.push("COALESCE((SELECT SUM(sb.on_hand_qty) FROM mise_stock_balances sb JOIN mise_stock_locations sl ON sl.id = sb.location_id WHERE sb.product_id = p.id AND sb.branch_id = ")
          .push_bind(bid).push(" AND sl.location_type = 'main'), 0)::numeric(18,4) AS stock_on_hand, ")
          .push("COALESCE((SELECT SUM(sb.reserved_qty) FROM mise_stock_balances sb JOIN mise_stock_locations sl ON sl.id = sb.location_id WHERE sb.product_id = p.id AND sb.branch_id = ")
          .push_bind(bid).push(" AND sl.location_type = 'main'), 0)::numeric(18,4) AS stock_reserved, ")
          .push("(COALESCE((SELECT SUM(sb.on_hand_qty) FROM mise_stock_balances sb JOIN mise_stock_locations sl ON sl.id = sb.location_id WHERE sb.product_id = p.id AND sb.branch_id = ")
          .push_bind(bid).push(" AND sl.location_type = 'main'), 0) - COALESCE((SELECT SUM(sb.reserved_qty) FROM mise_stock_balances sb JOIN mise_stock_locations sl ON sl.id = sb.location_id WHERE sb.product_id = p.id AND sb.branch_id = ")
          .push_bind(bid).push(" AND sl.location_type = 'main'), 0))::numeric(18,4) AS stock_available, ");
    } else {
        qb.push("NULL::numeric(18,4) AS stock_on_hand, NULL::numeric(18,4) AS stock_reserved, NULL::numeric(18,4) AS stock_available, ");
    }
    qb.push("p.updated_at FROM mise_products p ")
        .push("LEFT JOIN mise_catalog_categories c ON c.id = p.category_id ")
        .push("LEFT JOIN mise_brands b ON b.id = p.brand_id ")
        .push("JOIN mise_uoms u ON u.id = p.base_uom_id");
    push_filters(&mut qb);
    qb.push(" ORDER BY ")
        .push(order_sql)
        .push(" LIMIT ")
        .push_bind(page_size)
        .push(" OFFSET ")
        .push_bind(offset);

    let rows: Vec<ProductListRow> = qb.build_query_as().fetch_all(&state.pool).await?;

    let results: Vec<Value> = rows.into_iter().map(|r| {
        let mut obj = json!({
            "id": r.id, "company": r.company_id, "name": r.name, "name_i18n": r.name_i18n, "sku": r.sku,
            "product_type": r.product_type, "category": r.category_id, "category_name_i18n": r.category_name_i18n,
            "brand": r.brand_id, "brand_name": r.brand_name, "base_uom": r.base_uom_id, "base_uom_symbol": r.base_uom_symbol,
            "purchase_price": fmt4(r.purchase_price), "retail_price": fmt4(r.retail_price), "min_price": fmt4(r.min_price),
            "track_inventory": r.track_inventory, "track_batches": r.track_batches, "track_expiry": r.track_expiry,
            "min_stock_qty": fmt4(r.min_stock_qty), "is_archived": r.is_archived, "is_active": r.is_active,
            "variants_count": r.variants_count,
            "stock_scope": if branch_uuid.is_some() { "branch_main" } else { "unspecified" },
            "stock_branch_id": branch_uuid.map(|b| b.to_string()),
            "stock_on_hand": fmt_opt4(r.stock_on_hand),
            "stock_reserved": fmt_opt4(r.stock_reserved),
            "stock_available": fmt_opt4(r.stock_available),
            "primary_barcode": r.primary_barcode,
            "default_variant_id": r.default_variant_id,
            "updated_at": r.updated_at,
        });
        if !include_cost {
            strip_keys(&mut obj, &["purchase_price"]);
        }
        obj
    }).collect();

    Ok(Json(paginated_response(
        total,
        page,
        page_size,
        results,
        "/api/v1/catalog/products/",
    )))
}

pub async fn products_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let cid = parse_uuid_param(&req_str(&body, "company")?, "company")?;
    let oid = require_company_perm(&state, &user, cid, "catalog.manage").await?;
    let name = req_str(&body, "name")?;
    let sku = req_str(&body, "sku")?;
    let ptype = body
        .get("product_type")
        .and_then(|v| v.as_str())
        .unwrap_or("goods")
        .to_string();
    if !PRODUCT_TYPES.iter().any(|(c, _)| *c == ptype) {
        return Err(AppError::field_error(
            "product_type",
            "Invalid product_type.",
        ));
    }
    let base_uom = parse_uuid_param(&req_str(&body, "base_uom")?, "base_uom")?;
    let category = opt_uuid_field(&body, "category")?.flatten();
    let brand = opt_uuid_field(&body, "brand")?.flatten();
    let purchase_price = match body.get("purchase_price") {
        Some(v) => q4(parse_decimal_field(v, "purchase_price")
            .map_err(|m| AppError::field_error("purchase_price", &m))?),
        None => ZERO,
    };
    let retail_price = match body.get("retail_price") {
        Some(v) => q4(parse_decimal_field(v, "retail_price")
            .map_err(|m| AppError::field_error("retail_price", &m))?),
        None => ZERO,
    };
    let min_price = match body.get("min_price") {
        Some(v) => q4(parse_decimal_field(v, "min_price")
            .map_err(|m| AppError::field_error("min_price", &m))?),
        None => ZERO,
    };
    if retail_price > ZERO && min_price > retail_price {
        return Err(AppError::field_error(
            "min_price",
            "Minimum price cannot exceed retail price.",
        ));
    }
    let min_stock_qty = match body.get("min_stock_qty") {
        Some(v) => q4(parse_decimal_field(v, "min_stock_qty")
            .map_err(|m| AppError::field_error("min_stock_qty", &m))?),
        None => ZERO,
    };
    let (track_inv, track_batches, track_expiry) = if ptype == "service" {
        (false, false, false)
    } else {
        (
            body.get("track_inventory")
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            body.get("track_batches")
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            body.get("track_expiry")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        )
    };
    let name_i18n = body
        .get("name_i18n")
        .filter(|v| v.is_object())
        .cloned()
        .unwrap_or_else(|| json!({"ru": name, "az": name, "en": name}));
    let desc = body
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let ext = body
        .get("extension_metadata")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let archived = body
        .get("is_archived")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let active = body
        .get("is_active")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    let mut tx = state.pool.begin().await?;
    let uom_comp: Option<Uuid> = sqlx::query_scalar("SELECT company_id FROM mise_uoms WHERE id=$1")
        .bind(base_uom)
        .fetch_optional(&mut *tx)
        .await?;
    if uom_comp != Some(cid) {
        return Err(AppError::BadRequest(
            "Unit of measure must belong to the same company.".into(),
        ));
    }
    if let Some(cat_id) = category {
        let cc: Option<Uuid> =
            sqlx::query_scalar("SELECT company_id FROM mise_catalog_categories WHERE id=$1")
                .bind(cat_id)
                .fetch_optional(&mut *tx)
                .await?;
        if cc != Some(cid) {
            return Err(AppError::BadRequest(
                "Category must belong to the same company.".into(),
            ));
        }
    }
    if let Some(br_id) = brand {
        let bc: Option<Uuid> = sqlx::query_scalar("SELECT company_id FROM mise_brands WHERE id=$1")
            .bind(br_id)
            .fetch_optional(&mut *tx)
            .await?;
        if bc != Some(cid) {
            return Err(AppError::BadRequest(
                "Brand must belong to the same company.".into(),
            ));
        }
    }

    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_products
         (id, created_at, updated_at, organization_id, company_id, name, name_i18n, sku, product_type,
          category_id, brand_id, base_uom_id, purchase_price, retail_price, min_price,
          track_inventory, track_batches, track_expiry, min_stock_qty, description, extension_metadata, is_archived, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22)",
    )
    .bind(id).bind(now).bind(oid).bind(cid).bind(&name).bind(&name_i18n).bind(&sku).bind(&ptype)
    .bind(category).bind(brand).bind(base_uom).bind(purchase_price).bind(retail_price).bind(min_price)
    .bind(track_inv).bind(track_batches).bind(track_expiry).bind(min_stock_qty).bind(&desc).bind(&ext).bind(archived).bind(active)
    .execute(&mut *tx).await?;

    let var_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mise_product_variants
         (id, created_at, updated_at, organization_id, company_id, product_id, name, sku, is_default, is_archived, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,true,false,true)",
    )
    .bind(var_id).bind(now).bind(oid).bind(cid).bind(id).bind(&name).bind(&sku)
    .execute(&mut *tx).await?;

    if let Some(bc_raw) = body
        .get("barcode")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        sqlx::query(
            "INSERT INTO mise_barcodes
             (id, created_at, updated_at, organization_id, company_id, product_id, variant_id, code, barcode_type, is_primary, is_active)
             VALUES ($1,$2,$2,$3,$4,$5,$6,$7,'ean13',true,true)",
        ).bind(Uuid::new_v4()).bind(now).bind(oid).bind(cid).bind(id).bind(var_id).bind(bc_raw)
         .execute(&mut *tx).await?;
    }
    tx.commit().await?;

    let _ = record_audit_event(
        &state.pool,
        "catalog.product_created",
        "product",
        &id.to_string(),
        Some(user.id),
        &user.email,
        Some(oid),
        Some(cid),
        None,
        json!({"sku": sku, "product_type": ptype}),
    )
    .await;
    let include_cost =
        user_has_permission(&state.pool, user.id, "finance.view_cost", Some(oid), None).await?;
    Ok((
        StatusCode::CREATED,
        Json(fetch_product_detail_dto(&state, id, None, include_cost).await?),
    ))
}

#[derive(Debug, Deserialize)]
pub struct BranchOptQuery {
    pub branch_id: Option<String>,
}

pub async fn products_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<BranchOptQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let pid = parse_uuid_param(&id, "id")?;
    let branch_scope = if let Some(ref raw_bid) = q.branch_id {
        let bid = parse_uuid_param(raw_bid, "branch_id")?;
        Some(assert_branch_access(&state.pool, &user, bid).await?)
    } else {
        None
    };
    let row: Option<(Uuid, Uuid)> =
        sqlx::query_as("SELECT company_id, organization_id FROM mise_products WHERE id=$1")
            .bind(pid)
            .fetch_optional(&state.pool)
            .await?;
    let (cid, oid) = row.ok_or_else(|| AppError::NotFound("Product not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.view").await?;
    if let Some(ref bs) = branch_scope {
        if bs.company_id != cid {
            return Err(AppError::field_error(
                "branch_id",
                "Branch does not belong to the product's company.",
            ));
        }
    }
    let include_cost =
        user_has_permission(&state.pool, user.id, "finance.view_cost", Some(oid), None).await?;
    Ok(Json(
        fetch_product_detail_dto(&state, pid, branch_scope.map(|b| b.id), include_cost).await?,
    ))
}

pub async fn products_patch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let pid = parse_uuid_param(&id, "id")?;
    #[derive(sqlx::FromRow)]
    struct ProductPatchRow {
        company_id: Uuid,
        organization_id: Uuid,
        name: String,
        name_i18n: Value,
        sku: String,
        product_type: String,
        category_id: Option<Uuid>,
        brand_id: Option<Uuid>,
        base_uom_id: Uuid,
        purchase_price: Decimal,
        retail_price: Decimal,
        min_price: Decimal,
        track_inventory: bool,
        track_batches: bool,
        track_expiry: bool,
        min_stock_qty: Decimal,
        description: String,
        extension_metadata: Value,
        is_archived: bool,
        is_active: bool,
    }
    let row: Option<ProductPatchRow> = sqlx::query_as(
        "SELECT company_id, organization_id, name, name_i18n, sku, product_type, category_id, brand_id, base_uom_id,
                purchase_price, retail_price, min_price, track_inventory, track_batches, track_expiry, min_stock_qty, description, extension_metadata, is_archived, is_active
         FROM mise_products WHERE id=$1",
    ).bind(pid).fetch_optional(&state.pool).await?;
    let ProductPatchRow {
        company_id: cid,
        organization_id: oid,
        mut name,
        mut name_i18n,
        mut sku,
        product_type: mut ptype,
        category_id: mut cat,
        brand_id: mut brand,
        base_uom_id: mut uom,
        purchase_price: mut p_price,
        retail_price: mut r_price,
        min_price: mut m_price,
        track_inventory: mut t_inv,
        track_batches: mut t_bat,
        track_expiry: mut t_exp,
        min_stock_qty: mut min_stk,
        description: mut desc,
        extension_metadata: mut ext,
        is_archived: mut archived,
        is_active: mut active,
    } = row.ok_or_else(|| AppError::NotFound("Product not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.manage").await?;

    if let Some(v) = body.get("name").and_then(|x| x.as_str()) {
        name = v.trim().to_string();
    }
    if let Some(v) = body.get("name_i18n") {
        name_i18n = v.clone();
    }
    if let Some(v) = body.get("sku").and_then(|x| x.as_str()) {
        sku = v.trim().to_string();
    }
    if let Some(v) = body.get("product_type").and_then(|x| x.as_str()) {
        if !PRODUCT_TYPES.iter().any(|(c, _)| *c == v) {
            return Err(AppError::field_error(
                "product_type",
                "Invalid product_type.",
            ));
        }
        ptype = v.to_string();
    }
    if let Some(v) = opt_uuid_field(&body, "category")? {
        cat = v;
    }
    if let Some(v) = opt_uuid_field(&body, "brand")? {
        brand = v;
    }
    if let Some(v) = opt_uuid_field(&body, "base_uom")?.flatten() {
        uom = v;
    }
    if let Some(v) = opt_dec_field(&body, "purchase_price")?.flatten() {
        p_price = v;
    }
    if let Some(v) = opt_dec_field(&body, "retail_price")?.flatten() {
        r_price = v;
    }
    if let Some(v) = opt_dec_field(&body, "min_price")?.flatten() {
        m_price = v;
    }
    if let Some(v) = opt_dec_field(&body, "min_stock_qty")?.flatten() {
        min_stk = v;
    }
    if let Some(v) = body.get("track_inventory").and_then(|x| x.as_bool()) {
        t_inv = v;
    }
    if let Some(v) = body.get("track_batches").and_then(|x| x.as_bool()) {
        t_bat = v;
    }
    if let Some(v) = body.get("track_expiry").and_then(|x| x.as_bool()) {
        t_exp = v;
    }
    if let Some(v) = body.get("description").and_then(|x| x.as_str()) {
        desc = v.to_string();
    }
    if let Some(v) = body.get("extension_metadata") {
        ext = v.clone();
    }
    if let Some(v) = body.get("is_archived").and_then(|x| x.as_bool()) {
        archived = v;
    }
    if let Some(v) = body.get("is_active").and_then(|x| x.as_bool()) {
        active = v;
    }
    if r_price > ZERO && m_price > r_price {
        return Err(AppError::field_error(
            "min_price",
            "Minimum price cannot exceed retail price.",
        ));
    }
    if ptype == "service" {
        t_inv = false;
        t_bat = false;
        t_exp = false;
    }

    sqlx::query(
        "UPDATE mise_products SET name=$1, name_i18n=$2, sku=$3, product_type=$4, category_id=$5, brand_id=$6, base_uom_id=$7,
                purchase_price=$8, retail_price=$9, min_price=$10, track_inventory=$11, track_batches=$12, track_expiry=$13,
                min_stock_qty=$14, description=$15, extension_metadata=$16, is_archived=$17, is_active=$18, updated_at=$19 WHERE id=$20",
    )
    .bind(&name).bind(&name_i18n).bind(&sku).bind(&ptype).bind(cat).bind(brand).bind(uom)
    .bind(p_price).bind(r_price).bind(m_price).bind(t_inv).bind(t_bat).bind(t_exp).bind(min_stk)
    .bind(&desc).bind(&ext).bind(archived).bind(active).bind(Utc::now()).bind(pid)
    .execute(&state.pool).await?;

    let mut fields: Vec<String> = body
        .as_object()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    fields.sort();
    let _ = record_audit_event(
        &state.pool,
        "catalog.product_updated",
        "product",
        &pid.to_string(),
        Some(user.id),
        &user.email,
        Some(oid),
        Some(cid),
        None,
        json!({"sku": sku, "fields": fields}),
    )
    .await;
    let include_cost =
        user_has_permission(&state.pool, user.id, "finance.view_cost", Some(oid), None).await?;
    Ok(Json(
        fetch_product_detail_dto(&state, pid, None, include_cost).await?,
    ))
}

pub async fn products_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    let user = state.require_user(&headers).await?;
    let pid = parse_uuid_param(&id, "id")?;
    let row: Option<(Uuid, Uuid, String)> =
        sqlx::query_as("SELECT company_id, organization_id, sku FROM mise_products WHERE id=$1")
            .bind(pid)
            .fetch_optional(&state.pool)
            .await?;
    let (cid, oid, sku) = row.ok_or_else(|| AppError::NotFound("Product not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.manage").await?;
    sqlx::query("UPDATE mise_products SET is_archived=true, updated_at=$1 WHERE id=$2")
        .bind(Utc::now())
        .bind(pid)
        .execute(&state.pool)
        .await?;
    let _ = record_audit_event(
        &state.pool,
        "catalog.product_archived",
        "product",
        &pid.to_string(),
        Some(user.id),
        &user.email,
        Some(oid),
        Some(cid),
        None,
        json!({"sku": sku}),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn products_bulk_update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let cid = parse_uuid_param(&req_str(&body, "company_id")?, "company_id")?;
    let oid = require_company_perm(&state, &user, cid, "catalog.manage").await?;
    let raw_ids = body
        .get("product_ids")
        .and_then(|v| v.as_array())
        .ok_or_else(|| AppError::field_error("product_ids", "This field is required."))?;
    if raw_ids.is_empty() {
        return Err(AppError::field_error(
            "product_ids",
            "This list may not be empty.",
        ));
    }
    let mut ids = Vec::with_capacity(raw_ids.len());
    for item in raw_ids {
        ids.push(parse_uuid_param(
            item.as_str().unwrap_or(""),
            "product_ids",
        )?);
    }
    let set_archived = body.get("is_archived").and_then(|v| v.as_bool());
    let set_category = opt_uuid_field(&body, "category")?;
    let set_brand = opt_uuid_field(&body, "brand")?;
    let set_min_stock = opt_dec_field(&body, "min_stock_qty")?.flatten();
    let delta_pct = opt_dec_field(&body, "retail_price_delta_percent")?.flatten();

    let mut tx = state.pool.begin().await?;
    type BulkProdRow = (
        Uuid,
        Decimal,
        Decimal,
        Decimal,
        Option<Uuid>,
        Option<Uuid>,
        bool,
    );
    let rows: Vec<BulkProdRow> = sqlx::query_as(
        "SELECT id, retail_price, min_price, min_stock_qty, category_id, brand_id, is_archived
         FROM mise_products WHERE company_id = $1 AND id = ANY($2) FOR UPDATE",
    )
    .bind(cid)
    .bind(&ids)
    .fetch_all(&mut *tx)
    .await?;
    let mut updated = 0usize;
    let now = Utc::now();
    let hundred = Decimal::from(100);
    for (id, mut r_price, mut m_price, mut min_stk, mut cat, mut br, mut arch) in rows {
        if let Some(a) = set_archived {
            arch = a;
        }
        if let Some(c) = set_category {
            cat = c;
        }
        if let Some(b) = set_brand {
            br = b;
        }
        if let Some(ms) = set_min_stock {
            min_stk = ms;
        }
        if let Some(pct) = delta_pct {
            if r_price > ZERO {
                let factor = Decimal::ONE + (pct / hundred);
                r_price = q4(Decimal::from_str_exact(&fmt2(r_price * factor)).unwrap_or(r_price));
                if m_price > r_price {
                    m_price = r_price;
                }
            }
        }
        sqlx::query("UPDATE mise_products SET retail_price=$1, min_price=$2, min_stock_qty=$3, category_id=$4, brand_id=$5, is_archived=$6, updated_at=$7 WHERE id=$8")
            .bind(r_price).bind(m_price).bind(min_stk).bind(cat).bind(br).bind(arch).bind(now).bind(id).execute(&mut *tx).await?;
        updated += 1;
    }
    tx.commit().await?;
    let mut fields: Vec<String> = body
        .as_object()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    fields.sort();
    let _ = record_audit_event(
        &state.pool,
        "catalog.products_bulk_updated",
        "product",
        &cid.to_string(),
        Some(user.id),
        &user.email,
        Some(oid),
        Some(cid),
        None,
        json!({"updated_count": updated, "fields": fields}),
    )
    .await;
    Ok(Json(json!({ "updated_count": updated })))
}

pub async fn variants_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(product_id): Path<String>,
) -> AppResult<Json<Vec<Value>>> {
    let user = state.require_user(&headers).await?;
    let pid = parse_uuid_param(&product_id, "product_id")?;
    let row: Option<(Uuid, Uuid)> =
        sqlx::query_as("SELECT company_id, organization_id FROM mise_products WHERE id=$1")
            .bind(pid)
            .fetch_optional(&state.pool)
            .await?;
    let (cid, oid) = row.ok_or_else(|| AppError::NotFound("Product not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.view").await?;
    let include_cost =
        user_has_permission(&state.pool, user.id, "finance.view_cost", Some(oid), None).await?;
    let var_ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM mise_product_variants WHERE product_id=$1 ORDER BY is_default DESC, sku",
    )
    .bind(pid)
    .fetch_all(&state.pool)
    .await?;
    let mut out = Vec::with_capacity(var_ids.len());
    for vid in var_ids {
        out.push(fetch_variant_dto(&state, vid, include_cost).await?);
    }
    Ok(Json(out))
}

pub async fn variants_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(product_id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let pid = parse_uuid_param(&product_id, "product_id")?;
    let row: Option<(Uuid, Uuid, Decimal, Decimal)> = sqlx::query_as("SELECT company_id, organization_id, retail_price, min_price FROM mise_products WHERE id=$1").bind(pid).fetch_optional(&state.pool).await?;
    let (cid, oid, p_retail, p_min) =
        row.ok_or_else(|| AppError::NotFound("Product not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.manage").await?;
    let name = req_str(&body, "name")?;
    let sku = req_str(&body, "sku")?;
    let p_price = opt_dec_field(&body, "purchase_price")?.flatten();
    let r_price = opt_dec_field(&body, "retail_price")?.flatten();
    let m_price = opt_dec_field(&body, "min_price")?.flatten();
    let min_stk = opt_dec_field(&body, "min_stock_qty")?.flatten();
    let eff_r = r_price.unwrap_or(p_retail);
    let eff_m = m_price.unwrap_or(p_min);
    if eff_r > ZERO && eff_m > eff_r {
        return Err(AppError::field_error(
            "min_price",
            "Minimum price cannot exceed retail price.",
        ));
    }
    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_product_variants
         (id, created_at, updated_at, organization_id, company_id, product_id, name, sku, purchase_price, retail_price, min_price, min_stock_qty, is_default, is_archived, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)",
    ).bind(id).bind(now).bind(oid).bind(cid).bind(pid).bind(&name).bind(&sku)
     .bind(p_price).bind(r_price).bind(m_price).bind(min_stk)
     .bind(body.get("is_default").and_then(|v| v.as_bool()).unwrap_or(false))
     .bind(body.get("is_archived").and_then(|v| v.as_bool()).unwrap_or(false))
     .bind(body.get("is_active").and_then(|v| v.as_bool()).unwrap_or(true))
     .execute(&state.pool).await?;
    let include_cost =
        user_has_permission(&state.pool, user.id, "finance.view_cost", Some(oid), None).await?;
    Ok((
        StatusCode::CREATED,
        Json(fetch_variant_dto(&state, id, include_cost).await?),
    ))
}

pub async fn barcodes_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(product_id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let pid = parse_uuid_param(&product_id, "product_id")?;
    let row: Option<(Uuid, Uuid)> =
        sqlx::query_as("SELECT company_id, organization_id FROM mise_products WHERE id=$1")
            .bind(pid)
            .fetch_optional(&state.pool)
            .await?;
    let (cid, oid) = row.ok_or_else(|| AppError::NotFound("Product not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.manage").await?;
    let var_id = opt_uuid_field(&body, "variant")?.flatten();
    if let Some(vid) = var_id {
        let vp: Option<Uuid> =
            sqlx::query_scalar("SELECT product_id FROM mise_product_variants WHERE id=$1")
                .bind(vid)
                .fetch_optional(&state.pool)
                .await?;
        if vp != Some(pid) {
            return Err(AppError::BadRequest(
                "Barcode variant must belong to the selected product.".into(),
            ));
        }
    }
    let code = req_str(&body, "code")?;
    let bc_type = body
        .get("barcode_type")
        .and_then(|v| v.as_str())
        .unwrap_or("ean13")
        .to_string();
    if !matches!(
        bc_type.as_str(),
        "ean13" | "ean8" | "upc" | "code128" | "internal" | "qr"
    ) {
        return Err(AppError::BadRequest(format!(
            "Invalid barcode_type '{bc_type}'. Allowed: ean13, ean8, upc, code128, internal, qr."
        )));
    }
    let is_primary = body
        .get("is_primary")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let is_active = body
        .get("is_active")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_barcodes (id, created_at, updated_at, organization_id, company_id, product_id, variant_id, code, barcode_type, is_primary, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
    ).bind(id).bind(now).bind(oid).bind(cid).bind(pid).bind(var_id).bind(&code).bind(&bc_type).bind(is_primary).bind(is_active).execute(&state.pool).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": id, "organization": oid, "company": cid, "product": pid, "variant": var_id,
            "code": code, "barcode_type": bc_type, "is_primary": is_primary, "is_active": is_active,
        })),
    ))
}

pub async fn images_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(product_id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let pid = parse_uuid_param(&product_id, "product_id")?;
    let row: Option<(Uuid, Uuid)> =
        sqlx::query_as("SELECT company_id, organization_id FROM mise_products WHERE id=$1")
            .bind(pid)
            .fetch_optional(&state.pool)
            .await?;
    let (cid, oid) = row.ok_or_else(|| AppError::NotFound("Product not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.manage").await?;
    let var_id = opt_uuid_field(&body, "variant")?.flatten();
    if let Some(vid) = var_id {
        let vp: Option<Uuid> =
            sqlx::query_scalar("SELECT product_id FROM mise_product_variants WHERE id=$1")
                .bind(vid)
                .fetch_optional(&state.pool)
                .await?;
        if vp != Some(pid) {
            return Err(AppError::BadRequest(
                "Image variant must belong to the selected product.".into(),
            ));
        }
    }
    let url = req_str(&body, "image_url")?;
    let alt = body
        .get("alt_text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let sort_order = body
        .get("sort_order")
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
        .max(0) as i32;
    let is_primary = body
        .get("is_primary")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_product_images (id, created_at, updated_at, organization_id, company_id, product_id, variant_id, image_url, alt_text, sort_order, is_primary)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
    ).bind(id).bind(now).bind(oid).bind(cid).bind(pid).bind(var_id).bind(&url).bind(&alt).bind(sort_order).bind(is_primary).execute(&state.pool).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": id, "product": pid, "variant": var_id, "image_url": url, "alt_text": alt,
            "sort_order": sort_order, "is_primary": is_primary,
        })),
    ))
}

pub async fn attribute_values_upsert(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(product_id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let pid = parse_uuid_param(&product_id, "product_id")?;
    let row: Option<(Uuid, Uuid)> =
        sqlx::query_as("SELECT company_id, organization_id FROM mise_products WHERE id=$1")
            .bind(pid)
            .fetch_optional(&state.pool)
            .await?;
    let (cid, oid) = row.ok_or_else(|| AppError::NotFound("Product not found.".into()))?;
    require_company_perm(&state, &user, cid, "catalog.manage").await?;

    let attr_id = parse_uuid_param(&req_str(&body, "attribute")?, "attribute")?;
    let var_id = opt_uuid_field(&body, "variant")?.flatten();
    if let Some(vid) = var_id {
        let vp: Option<Uuid> =
            sqlx::query_scalar("SELECT product_id FROM mise_product_variants WHERE id=$1")
                .bind(vid)
                .fetch_optional(&state.pool)
                .await?;
        if vp != Some(pid) {
            return Err(AppError::BadRequest(
                "Variant must belong to the selected product.".into(),
            ));
        }
    }

    let attr_row: Option<(Uuid, String, Value, String, String, Value, Value)> = sqlx::query_as(
        "SELECT company_id, code, name_i18n, data_type, unit_label, options, validation_rules FROM mise_attribute_definitions WHERE id=$1",
    ).bind(attr_id).fetch_optional(&state.pool).await?;
    let (a_comp, a_code, a_name, dt, unit_label, options, rules) =
        attr_row.ok_or_else(|| AppError::BadRequest("Attribute definition not found.".into()))?;
    if a_comp != cid {
        return Err(AppError::BadRequest(
            "Attribute definition must belong to the same company.".into(),
        ));
    }

    let mut v_text = String::new();
    let mut v_dec: Option<Decimal> = None;
    let mut v_bool: Option<bool> = None;
    let mut v_date: Option<NaiveDate> = None;
    let mut v_opt = String::new();
    let display_value: String;

    match dt.as_str() {
        "text" => {
            v_text = body
                .get("value_text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if v_text.is_empty()
                && rules
                    .get("required")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
            {
                return Err(AppError::BadRequest(
                    "Value is required for this text attribute.".into(),
                ));
            }
            if let Some(pat) = rules
                .get("pattern")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                if !v_text.is_empty() {
                    let re = Regex::new(pat)
                        .map_err(|e| AppError::BadRequest(format!("Invalid regex: {e}")))?;
                    if !re.is_match(&v_text) {
                        return Err(AppError::BadRequest(format!(
                            "Value does not match required pattern: {pat}"
                        )));
                    }
                }
            }
            display_value = v_text.clone();
        }
        "number" | "decimal" => {
            let d = opt_dec_field(&body, "value_decimal")?
                .flatten()
                .ok_or_else(|| {
                    AppError::BadRequest("Numeric value is required for this attribute.".into())
                })?;
            if dt == "number" && d.fract() != ZERO {
                return Err(AppError::BadRequest(
                    "Integer attribute cannot contain fractional digits.".into(),
                ));
            }
            if let Some(min_v) = rules
                .get("min")
                .and_then(|v| parse_decimal_field(v, "min").ok())
            {
                if d < min_v {
                    return Err(AppError::BadRequest(format!("Value must be >= {min_v}.")));
                }
            }
            if let Some(max_v) = rules
                .get("max")
                .and_then(|v| parse_decimal_field(v, "max").ok())
            {
                if d > max_v {
                    return Err(AppError::BadRequest(format!("Value must be <= {max_v}.")));
                }
            }
            let unit = if unit_label.is_empty() {
                String::new()
            } else {
                format!(" {unit_label}")
            };
            let formatted = if dt == "number" {
                format!("{}", d.trunc())
            } else {
                d.normalize().to_string()
            };
            display_value = format!("{formatted}{unit}");
            v_dec = Some(d);
        }
        "select" => {
            v_opt = body
                .get("value_option")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if v_opt.is_empty() {
                return Err(AppError::BadRequest(
                    "Option value is required for select attribute.".into(),
                ));
            }
            if let Some(arr) = options.as_array() {
                let allowed: Vec<String> = arr
                    .iter()
                    .filter_map(|o| o.get("value").and_then(|v| v.as_str()).map(str::to_string))
                    .collect();
                if !allowed.is_empty() && !allowed.contains(&v_opt) {
                    return Err(AppError::BadRequest(format!("Invalid option '{v_opt}'.")));
                }
            }
            display_value = v_opt.clone();
        }
        "boolean" => {
            let b = body
                .get("value_boolean")
                .and_then(|v| v.as_bool())
                .ok_or_else(|| {
                    AppError::BadRequest("Boolean value is required for boolean attribute.".into())
                })?;
            v_bool = Some(b);
            display_value = if b { "true".into() } else { "false".into() };
        }
        "date" => {
            let d = opt_date_field(&body, "value_date")?
                .flatten()
                .ok_or_else(|| {
                    AppError::BadRequest("Date value is required for date attribute.".into())
                })?;
            v_date = Some(d);
            display_value = d.to_string();
        }
        _ => return Err(AppError::BadRequest("Unsupported attribute type.".into())),
    }

    let now = Utc::now();
    let existing: Option<Uuid> = if let Some(vid) = var_id {
        sqlx::query_scalar(
            "SELECT id FROM mise_attribute_values WHERE variant_id=$1 AND attribute_id=$2",
        )
        .bind(vid)
        .bind(attr_id)
        .fetch_optional(&state.pool)
        .await?
    } else {
        sqlx::query_scalar("SELECT id FROM mise_attribute_values WHERE product_id=$1 AND variant_id IS NULL AND attribute_id=$2").bind(pid).bind(attr_id).fetch_optional(&state.pool).await?
    };

    let id = if let Some(eid) = existing {
        sqlx::query(
            "UPDATE mise_attribute_values SET value_text=$1, value_decimal=$2, value_boolean=$3, value_date=$4, value_option=$5, display_value=$6, updated_at=$7 WHERE id=$8",
        ).bind(&v_text).bind(v_dec).bind(v_bool).bind(v_date).bind(&v_opt).bind(&display_value).bind(now).bind(eid).execute(&state.pool).await?;
        eid
    } else {
        let nid = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO mise_attribute_values
             (id, created_at, updated_at, organization_id, company_id, product_id, variant_id, attribute_id, value_text, value_decimal, value_boolean, value_date, value_option, display_value)
             VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)",
        ).bind(nid).bind(now).bind(oid).bind(cid).bind(pid).bind(var_id).bind(attr_id)
         .bind(&v_text).bind(v_dec).bind(v_bool).bind(v_date).bind(&v_opt).bind(&display_value)
         .execute(&state.pool).await?;
        nid
    };

    let _ = Map::new();
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": id, "product": pid, "variant": var_id, "attribute": attr_id,
            "attribute_code": a_code, "attribute_name_i18n": a_name, "data_type": dt, "unit_label": unit_label,
            "value_text": v_text, "value_decimal": fmt_opt4(v_dec), "value_boolean": v_bool,
            "value_date": v_date, "value_option": v_opt, "display_value": display_value,
        })),
    ))
}

#[derive(Debug, Deserialize)]
pub struct VariantSearchQuery {
    pub company_id: Option<String>,
    pub search: Option<String>,
    pub page: Option<i64>,
    pub page_size: Option<i64>,
}

/// Paginated variant search for pickers (name, variant name, SKU, barcode) without N+1 requests.
pub async fn variants_search(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<VariantSearchQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let comp_ids = match q.company_id.as_deref().filter(|s| !s.is_empty()) {
        Some(raw) => {
            let cid = parse_uuid_param(raw, "company_id")?;
            require_company_perm(&state, &user, cid, "catalog.view").await?;
            vec![cid]
        }
        None => {
            let all = get_accessible_company_ids(&state.pool, user.id, None).await?;
            let mut ok = Vec::new();
            for cid in all {
                if let Ok(oid) = assert_company_access(&state.pool, &user, cid).await {
                    if user_has_permission(&state.pool, user.id, "catalog.view", Some(oid), None)
                        .await?
                    {
                        ok.push(cid);
                    }
                }
            }
            ok
        }
    };
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(20).clamp(1, 100);
    let offset = (page - 1) * page_size;
    if comp_ids.is_empty() {
        return Ok(Json(paginated_response(
            0,
            page,
            page_size,
            vec![],
            "/api/v1/catalog/variants/search/",
        )));
    }
    let search = q.search.as_deref().unwrap_or("").trim().to_string();
    let push_filters = |qb: &mut QueryBuilder<'_, Postgres>| {
        qb.push(" WHERE v.company_id = ANY(")
            .push_bind(comp_ids.clone())
            .push(") AND v.is_archived = false AND v.is_active = true AND p.is_archived = false");
        if !search.is_empty() {
            let pat = format!("%{search}%");
            qb.push(" AND v.id IN (")
                .push("SELECT v2.id FROM mise_product_variants v2 WHERE v2.company_id = ANY(")
                .push_bind(comp_ids.clone())
                .push(") AND (v2.sku ILIKE ")
                .push_bind(pat.clone())
                .push(" OR v2.name ILIKE ")
                .push_bind(pat.clone())
                .push(") UNION SELECT v2.id FROM mise_product_variants v2 JOIN mise_products p2 ON p2.id = v2.product_id WHERE p2.company_id = ANY(")
                .push_bind(comp_ids.clone())
                .push(") AND (p2.name ILIKE ")
                .push_bind(pat.clone())
                .push(" OR p2.sku ILIKE ")
                .push_bind(pat.clone())
                .push(") UNION SELECT v2.id FROM mise_product_variants v2 JOIN mise_barcodes bc ON bc.product_id = v2.product_id AND (bc.variant_id = v2.id OR bc.variant_id IS NULL) WHERE bc.company_id = ANY(")
                .push_bind(comp_ids.clone())
                .push(") AND bc.code ILIKE ")
                .push_bind(pat)
                .push(")");
        }
    };

    let mut cqb = QueryBuilder::<Postgres>::new(
        "SELECT COUNT(*) FROM mise_product_variants v JOIN mise_products p ON p.id = v.product_id",
    );
    push_filters(&mut cqb);
    let total: i64 = cqb.build_query_scalar().fetch_one(&state.pool).await?;

    #[derive(sqlx::FromRow)]
    struct VariantSearchRow {
        id: Uuid,
        product_id: Uuid,
        product_name: String,
        product_sku: String,
        variant_name: String,
        sku: String,
        uom_symbol: String,
        track_inventory: bool,
    }
    let mut qb = QueryBuilder::<Postgres>::new(
        "SELECT v.id, v.product_id, p.name AS product_name, p.sku AS product_sku,
                v.name AS variant_name, v.sku, u.symbol AS uom_symbol, p.track_inventory
         FROM mise_product_variants v
         JOIN mise_products p ON p.id = v.product_id
         JOIN mise_uoms u ON u.id = p.base_uom_id",
    );
    push_filters(&mut qb);
    qb.push(" ORDER BY p.name ASC, v.sku ASC LIMIT ")
        .push_bind(page_size)
        .push(" OFFSET ")
        .push_bind(offset);

    let rows: Vec<VariantSearchRow> = qb.build_query_as().fetch_all(&state.pool).await?;
    let var_ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    let prod_ids: Vec<Uuid> = rows.iter().map(|r| r.product_id).collect();
    let mut bc_map: std::collections::HashMap<Uuid, Vec<String>> = std::collections::HashMap::new();
    if !prod_ids.is_empty() {
        let bc_rows: Vec<(Uuid, Option<Uuid>, String)> = sqlx::query_as(
            "SELECT product_id, variant_id, code FROM mise_barcodes
             WHERE is_active = true AND product_id = ANY($1) AND (variant_id = ANY($2) OR variant_id IS NULL)
             ORDER BY is_primary DESC, code ASC",
        )
        .bind(&prod_ids)
        .bind(&var_ids)
        .fetch_all(&state.pool)
        .await?;
        for r in &rows {
            let mut codes: Vec<String> = Vec::new();
            for (pid, vid, code) in &bc_rows {
                if *pid == r.product_id
                    && (vid.is_none() || *vid == Some(r.id))
                    && !codes.contains(code)
                {
                    codes.push(code.clone());
                }
            }
            bc_map.insert(r.id, codes);
        }
    }

    let results: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            let barcodes = bc_map.remove(&r.id).unwrap_or_default();
            json!({
                "id": r.id,
                "product": r.product_id,
                "product_name": r.product_name,
                "product_sku": r.product_sku,
                "variant_name": r.variant_name,
                "sku": r.sku,
                "barcodes": barcodes,
                "uom_symbol": r.uom_symbol,
                "track_inventory": r.track_inventory,
            })
        })
        .collect();
    Ok(Json(paginated_response(
        total,
        page,
        page_size,
        results,
        "/api/v1/catalog/variants/search/",
    )))
}
