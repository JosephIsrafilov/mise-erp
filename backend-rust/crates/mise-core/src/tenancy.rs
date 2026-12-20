use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use crate::audit::record_audit_event;
use crate::auth::AuthUser;
use crate::error::{AppError, AppResult};

pub fn parse_uuid_param(raw: &str, field_name: &str) -> AppResult<Uuid> {
    Uuid::parse_str(raw).map_err(|_| AppError::field_error(field_name, "Invalid UUID format."))
}

pub async fn get_accessible_org_ids(pool: &PgPool, user_id: Uuid) -> AppResult<Vec<Uuid>> {
    let ids = sqlx::query_scalar(
        "SELECT DISTINCT m.organization_id
         FROM mise_memberships m
         JOIN mise_organizations o ON o.id = m.organization_id AND o.is_active = true
         WHERE m.user_id = $1 AND m.is_active = true",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    Ok(ids)
}

pub async fn get_accessible_company_ids(
    pool: &PgPool,
    user_id: Uuid,
    org_id: Option<Uuid>,
) -> AppResult<Vec<Uuid>> {
    let ids = sqlx::query_scalar(
        "SELECT DISTINCT c.id
         FROM mise_companies c
         JOIN mise_organizations o ON o.id = c.organization_id AND o.is_active = true
         WHERE c.is_active = true
           AND ($2::uuid IS NULL OR c.organization_id = $2)
           AND EXISTS (
                SELECT 1 FROM mise_memberships m
                WHERE m.user_id = $1 AND m.is_active = true AND m.organization_id = c.organization_id
                  AND (
                       m.all_companies = true
                       OR EXISTS (SELECT 1 FROM mise_memberships_companies mc WHERE mc.membership_id = m.id AND mc.company_id = c.id)
                       OR (m.all_branches = false AND EXISTS (
                           SELECT 1 FROM mise_memberships_branches mb
                           JOIN mise_branches b ON b.id = mb.branch_id
                           WHERE mb.membership_id = m.id AND b.company_id = c.id
                       ))
                  )
           )",
    )
    .bind(user_id)
    .bind(org_id)
    .fetch_all(pool)
    .await?;
    Ok(ids)
}

pub async fn get_accessible_branch_ids(
    pool: &PgPool,
    user_id: Uuid,
    org_id: Option<Uuid>,
    company_id: Option<Uuid>,
) -> AppResult<Vec<Uuid>> {
    let ids = sqlx::query_scalar(
        "SELECT DISTINCT b.id
         FROM mise_branches b
         JOIN mise_companies c ON c.id = b.company_id AND c.is_active = true
         JOIN mise_organizations o ON o.id = b.organization_id AND o.is_active = true
         WHERE b.is_active = true
           AND ($2::uuid IS NULL OR b.organization_id = $2)
           AND ($3::uuid IS NULL OR b.company_id = $3)
           AND EXISTS (
                SELECT 1 FROM mise_memberships m
                WHERE m.user_id = $1 AND m.is_active = true AND m.organization_id = b.organization_id
                  AND (
                       (m.all_branches = true AND (m.all_companies = true OR EXISTS (
                           SELECT 1 FROM mise_memberships_companies mc WHERE mc.membership_id = m.id AND mc.company_id = b.company_id
                       )))
                       OR (m.all_branches = false AND EXISTS (
                           SELECT 1 FROM mise_memberships_branches mb WHERE mb.membership_id = m.id AND mb.branch_id = b.id
                       ))
                  )
           )",
    )
    .bind(user_id)
    .bind(org_id)
    .bind(company_id)
    .fetch_all(pool)
    .await?;
    Ok(ids)
}

pub async fn assert_org_access(pool: &PgPool, user: &AuthUser, org_id: Uuid) -> AppResult<Uuid> {
    let ids = get_accessible_org_ids(pool, user.id).await?;
    if !ids.contains(&org_id) {
        let _ = record_audit_event(
            pool,
            "access.denied",
            "organization",
            &org_id.to_string(),
            Some(user.id),
            &user.email,
            None,
            None,
            None,
            json!({"reason": "organization_out_of_scope"}),
        )
        .await;
        return Err(AppError::Forbidden(
            "You do not have access to this organization.".into(),
        ));
    }
    Ok(org_id)
}

pub async fn assert_company_access(
    pool: &PgPool,
    user: &AuthUser,
    company_id: Uuid,
) -> AppResult<Uuid> {
    let ids = get_accessible_company_ids(pool, user.id, None).await?;
    if !ids.contains(&company_id) {
        let _ = record_audit_event(
            pool,
            "access.denied",
            "company",
            &company_id.to_string(),
            Some(user.id),
            &user.email,
            None,
            None,
            None,
            json!({"reason": "company_out_of_scope"}),
        )
        .await;
        return Err(AppError::Forbidden(
            "You do not have access to this company.".into(),
        ));
    }
    sqlx::query_scalar("SELECT organization_id FROM mise_companies WHERE id = $1")
        .bind(company_id)
        .fetch_one(pool)
        .await
        .map_err(Into::into)
}

#[derive(Debug, Clone)]
pub struct BranchScope {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub company_id: Uuid,
}

pub async fn assert_branch_access(
    pool: &PgPool,
    user: &AuthUser,
    branch_id: Uuid,
) -> AppResult<BranchScope> {
    let ids = get_accessible_branch_ids(pool, user.id, None, None).await?;
    if !ids.contains(&branch_id) {
        let _ = record_audit_event(
            pool,
            "access.denied",
            "branch",
            &branch_id.to_string(),
            Some(user.id),
            &user.email,
            None,
            None,
            None,
            json!({"reason": "branch_out_of_scope"}),
        )
        .await;
        return Err(AppError::Forbidden(
            "You do not have access to this branch.".into(),
        ));
    }
    let row: (Uuid, Uuid, Uuid) =
        sqlx::query_as("SELECT id, organization_id, company_id FROM mise_branches WHERE id = $1")
            .bind(branch_id)
            .fetch_one(pool)
            .await?;
    Ok(BranchScope {
        id: row.0,
        organization_id: row.1,
        company_id: row.2,
    })
}

#[derive(Debug, Clone)]
pub struct WarehouseScope {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub company_id: Uuid,
    pub branch_id: Uuid,
}

pub async fn assert_warehouse_access(
    pool: &PgPool,
    user: &AuthUser,
    warehouse_id: Uuid,
) -> AppResult<WarehouseScope> {
    let row: Option<(Uuid, Uuid, Uuid, Uuid)> = sqlx::query_as(
        "SELECT w.id, w.organization_id, w.company_id, w.branch_id
         FROM mise_warehouses w
         WHERE w.id = $1 AND w.is_active = true",
    )
    .bind(warehouse_id)
    .fetch_optional(pool)
    .await?;
    let Some((id, org_id, comp_id, br_id)) = row else {
        let _ = record_audit_event(
            pool,
            "access.denied",
            "warehouse",
            &warehouse_id.to_string(),
            Some(user.id),
            &user.email,
            None,
            None,
            None,
            json!({"reason": "warehouse_out_of_scope"}),
        )
        .await;
        return Err(AppError::Forbidden(
            "You do not have access to this warehouse.".into(),
        ));
    };
    let accessible = get_accessible_branch_ids(pool, user.id, None, None).await?;
    if !accessible.contains(&br_id) {
        let _ = record_audit_event(
            pool,
            "access.denied",
            "warehouse",
            &warehouse_id.to_string(),
            Some(user.id),
            &user.email,
            None,
            None,
            None,
            json!({"reason": "warehouse_out_of_scope"}),
        )
        .await;
        return Err(AppError::Forbidden(
            "You do not have access to this warehouse.".into(),
        ));
    }
    Ok(WarehouseScope {
        id,
        organization_id: org_id,
        company_id: comp_id,
        branch_id: br_id,
    })
}
