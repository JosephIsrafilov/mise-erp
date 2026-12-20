use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::Json;
use chrono::{DateTime, Utc};
use mise_core::rbac::serialize_user_memberships;
use mise_core::tenancy::{
    assert_branch_access, assert_company_access, assert_org_access, get_accessible_branch_ids,
    get_accessible_company_ids, get_accessible_org_ids, parse_uuid_param,
};
use mise_core::AppResult;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::profiles::template_labels;
use crate::state::AppState;

#[derive(Debug, Serialize)]
pub struct OrgDto {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub default_currency: String,
    pub default_language: String,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct CompanyDto {
    pub id: Uuid,
    pub organization: Uuid,
    pub organization_name: String,
    pub name: String,
    pub code: String,
    pub legal_name: String,
    pub tax_id: String,
    pub currency: String,
    pub timezone: String,
    pub is_active: bool,
}

#[derive(Debug, Serialize)]
pub struct WarehouseDto {
    pub id: Uuid,
    pub organization: Uuid,
    pub company: Uuid,
    pub branch: Uuid,
    pub branch_name: String,
    pub name: String,
    pub code: String,
    pub is_default: bool,
    pub is_active: bool,
}

#[derive(Debug, Serialize)]
pub struct ProfileSummaryDto {
    pub id: Uuid,
    pub mode: String,
    pub enabled_modes: Value,
    pub template_code: String,
    pub template_labels: Value,
    pub feature_flags: Value,
}

#[derive(Debug, Serialize)]
pub struct BranchDto {
    pub id: Uuid,
    pub organization: Uuid,
    pub organization_name: String,
    pub company: Uuid,
    pub company_name: String,
    pub name: String,
    pub code: String,
    pub address: String,
    pub phone: String,
    pub is_active: bool,
    pub business_profile: Option<ProfileSummaryDto>,
    pub warehouses: Vec<WarehouseDto>,
}

pub async fn fetch_orgs(state: &AppState, org_ids: &[Uuid]) -> AppResult<Vec<OrgDto>> {
    if org_ids.is_empty() {
        return Ok(vec![]);
    }
    type OrgRow = (Uuid, String, String, String, String, bool, DateTime<Utc>);
    let rows: Vec<OrgRow> = sqlx::query_as(
        "SELECT id, name, slug, default_currency, default_language, is_active, created_at
         FROM mise_organizations WHERE id = ANY($1) AND is_active = true ORDER BY name",
    )
    .bind(org_ids)
    .fetch_all(&state.pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| OrgDto {
            id: r.0,
            name: r.1,
            slug: r.2,
            default_currency: r.3,
            default_language: r.4,
            is_active: r.5,
            created_at: r.6,
        })
        .collect())
}

pub async fn fetch_companies(state: &AppState, company_ids: &[Uuid]) -> AppResult<Vec<CompanyDto>> {
    if company_ids.is_empty() {
        return Ok(vec![]);
    }
    type CompanyRow = (
        Uuid,
        Uuid,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        bool,
    );
    let rows: Vec<CompanyRow> = sqlx::query_as(
        "SELECT c.id, c.organization_id, o.name, c.name, c.code, c.legal_name, c.tax_id, c.currency, c.timezone, c.is_active
         FROM mise_companies c
         JOIN mise_organizations o ON o.id = c.organization_id
         WHERE c.id = ANY($1) AND c.is_active = true
         ORDER BY o.name, c.name",
    )
    .bind(company_ids)
    .fetch_all(&state.pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| CompanyDto {
            id: r.0,
            organization: r.1,
            organization_name: r.2,
            name: r.3,
            code: r.4,
            legal_name: r.5,
            tax_id: r.6,
            currency: r.7,
            timezone: r.8,
            is_active: r.9,
        })
        .collect())
}

pub async fn fetch_warehouses_for_branches(
    state: &AppState,
    branch_ids: &[Uuid],
) -> AppResult<Vec<WarehouseDto>> {
    if branch_ids.is_empty() {
        return Ok(vec![]);
    }
    type WhRow = (Uuid, Uuid, Uuid, Uuid, String, String, String, bool, bool);
    let rows: Vec<WhRow> = sqlx::query_as(
        "SELECT w.id, w.organization_id, w.company_id, w.branch_id, b.name, w.name, w.code, w.is_default, w.is_active
         FROM mise_warehouses w
         JOIN mise_branches b ON b.id = w.branch_id
         WHERE w.branch_id = ANY($1) AND w.is_active = true
         ORDER BY b.name, w.name",
    )
    .bind(branch_ids)
    .fetch_all(&state.pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| WarehouseDto {
            id: r.0,
            organization: r.1,
            company: r.2,
            branch: r.3,
            branch_name: r.4,
            name: r.5,
            code: r.6,
            is_default: r.7,
            is_active: r.8,
        })
        .collect())
}

pub async fn fetch_branches(state: &AppState, branch_ids: &[Uuid]) -> AppResult<Vec<BranchDto>> {
    if branch_ids.is_empty() {
        return Ok(vec![]);
    }
    type BranchRow = (
        Uuid,
        Uuid,
        String,
        Uuid,
        String,
        String,
        String,
        String,
        String,
        bool,
    );
    let rows: Vec<BranchRow> = sqlx::query_as(
        "SELECT b.id, b.organization_id, o.name, b.company_id, c.name, b.name, b.code, b.address, b.phone, b.is_active
         FROM mise_branches b
         JOIN mise_organizations o ON o.id = b.organization_id
         JOIN mise_companies c ON c.id = b.company_id
         WHERE b.id = ANY($1) AND b.is_active = true
         ORDER BY c.name, b.name",
    )
    .bind(branch_ids)
    .fetch_all(&state.pool)
    .await?;

    let all_wh = fetch_warehouses_for_branches(state, branch_ids).await?;
    let bp_rows: Vec<(Uuid, Uuid, String, Value, String, Value)> = sqlx::query_as(
        "SELECT id, branch_id, mode, enabled_modes, template_code, feature_flags
         FROM mise_business_profiles WHERE branch_id = ANY($1)",
    )
    .bind(branch_ids)
    .fetch_all(&state.pool)
    .await?;

    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let bp = bp_rows
            .iter()
            .find(|p| p.1 == r.0)
            .map(|p| ProfileSummaryDto {
                id: p.0,
                mode: p.2.clone(),
                enabled_modes: p.3.clone(),
                template_code: p.4.clone(),
                template_labels: template_labels(&p.4),
                feature_flags: p.5.clone(),
            });
        let warehouses = all_wh
            .iter()
            .filter(|w| w.branch == r.0)
            .map(|w| WarehouseDto {
                id: w.id,
                organization: w.organization,
                company: w.company,
                branch: w.branch,
                branch_name: w.branch_name.clone(),
                name: w.name.clone(),
                code: w.code.clone(),
                is_default: w.is_default,
                is_active: w.is_active,
            })
            .collect();
        out.push(BranchDto {
            id: r.0,
            organization: r.1,
            organization_name: r.2,
            company: r.3,
            company_name: r.4,
            name: r.5,
            code: r.6,
            address: r.7,
            phone: r.8,
            is_active: r.9,
            business_profile: bp,
            warehouses,
        });
    }
    Ok(out)
}

pub async fn context(State(state): State<AppState>, headers: HeaderMap) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let org_ids = get_accessible_org_ids(&state.pool, user.id).await?;
    let comp_ids = get_accessible_company_ids(&state.pool, user.id, None).await?;
    let br_ids = get_accessible_branch_ids(&state.pool, user.id, None, None).await?;

    let organizations = fetch_orgs(&state, &org_ids).await?;
    let companies = fetch_companies(&state, &comp_ids).await?;
    let branches = fetch_branches(&state, &br_ids).await?;
    let memberships = serialize_user_memberships(&state.pool, user.id).await?;
    Ok(Json(json!({
        "organizations": organizations,
        "companies": companies,
        "branches": branches,
        "memberships": memberships,
    })))
}

pub async fn organizations(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Vec<OrgDto>>> {
    let user = state.require_user(&headers).await?;
    let org_ids = get_accessible_org_ids(&state.pool, user.id).await?;
    Ok(Json(fetch_orgs(&state, &org_ids).await?))
}

#[derive(Debug, Deserialize)]
pub struct OrgQuery {
    pub organization_id: Option<String>,
}

pub async fn companies(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<OrgQuery>,
) -> AppResult<Json<Vec<CompanyDto>>> {
    let user = state.require_user(&headers).await?;
    let org_uuid = if let Some(ref raw) = q.organization_id {
        Some(
            assert_org_access(
                &state.pool,
                &user,
                parse_uuid_param(raw, "organization_id")?,
            )
            .await?,
        )
    } else {
        None
    };
    let ids = get_accessible_company_ids(&state.pool, user.id, org_uuid).await?;
    Ok(Json(fetch_companies(&state, &ids).await?))
}

#[derive(Debug, Deserialize)]
pub struct BranchQuery {
    pub organization_id: Option<String>,
    pub company_id: Option<String>,
}

pub async fn branches(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BranchQuery>,
) -> AppResult<Json<Vec<BranchDto>>> {
    let user = state.require_user(&headers).await?;
    let org_uuid = if let Some(ref raw) = q.organization_id {
        Some(
            assert_org_access(
                &state.pool,
                &user,
                parse_uuid_param(raw, "organization_id")?,
            )
            .await?,
        )
    } else {
        None
    };
    let comp_uuid = if let Some(ref raw) = q.company_id {
        let cid = parse_uuid_param(raw, "company_id")?;
        assert_company_access(&state.pool, &user, cid).await?;
        Some(cid)
    } else {
        None
    };
    let ids = get_accessible_branch_ids(&state.pool, user.id, org_uuid, comp_uuid).await?;
    Ok(Json(fetch_branches(&state, &ids).await?))
}

pub async fn branch_detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(branch_id): Path<String>,
) -> AppResult<Json<BranchDto>> {
    let user = state.require_user(&headers).await?;
    let bid = parse_uuid_param(&branch_id, "branch_id")?;
    assert_branch_access(&state.pool, &user, bid).await?;
    let mut items = fetch_branches(&state, &[bid]).await?;
    items
        .pop()
        .map(Json)
        .ok_or_else(|| mise_core::AppError::NotFound("Branch not found.".into()))
}

#[derive(Debug, Deserialize)]
pub struct WhQuery {
    pub branch_id: Option<String>,
}

pub async fn warehouses(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<WhQuery>,
) -> AppResult<Json<Vec<WarehouseDto>>> {
    let user = state.require_user(&headers).await?;
    let ids = if let Some(ref raw) = q.branch_id {
        let bid = parse_uuid_param(raw, "branch_id")?;
        assert_branch_access(&state.pool, &user, bid).await?;
        vec![bid]
    } else {
        get_accessible_branch_ids(&state.pool, user.id, None, None).await?
    };
    Ok(Json(fetch_warehouses_for_branches(&state, &ids).await?))
}
