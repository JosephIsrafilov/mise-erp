use std::collections::BTreeSet;

use serde::Serialize;
use sqlx::PgPool;
use uuid::Uuid;

use crate::error::AppResult;

pub const FINANCE_SENSITIVE_PERMS: &[&str] = &[
    "finance.view_cost",
    "finance.view_margin",
    "finance.view_profit",
];

#[derive(Debug, Serialize, Clone)]
pub struct MembershipSummary {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub organization_name: String,
    pub role_code: String,
    pub role_name: String,
    pub all_companies: bool,
    pub company_ids: Vec<Uuid>,
    pub all_branches: bool,
    pub branch_ids: Vec<Uuid>,
    pub permissions: Vec<String>,
}

pub async fn get_user_permissions(
    pool: &PgPool,
    user_id: Uuid,
    organization_id: Option<Uuid>,
    branch_id: Option<Uuid>,
) -> AppResult<BTreeSet<String>> {
    let branch_info: Option<(Uuid, Uuid)> = if let Some(bid) = branch_id {
        sqlx::query_as(
            "SELECT organization_id, company_id FROM mise_branches WHERE id = $1 AND is_active = true",
        )
        .bind(bid)
        .fetch_optional(pool)
        .await?
    } else {
        None
    };

    if branch_id.is_some() && branch_info.is_none() {
        return Ok(BTreeSet::new());
    }

    let rows: Vec<String> = if let (Some(bid), Some((b_org, b_comp))) = (branch_id, branch_info) {
        if let Some(oid) = organization_id {
            if oid != b_org {
                return Ok(BTreeSet::new());
            }
        }
        sqlx::query_scalar(
            "SELECT DISTINCT p.code
             FROM mise_memberships m
             JOIN mise_organizations o ON o.id = m.organization_id AND o.is_active = true
             JOIN mise_roles r ON r.id = m.role_id
             JOIN mise_roles_permissions rp ON rp.role_id = r.id
             JOIN mise_permissions p ON p.id = rp.permission_id
             WHERE m.user_id = $1
               AND m.is_active = true
               AND m.organization_id = $2
               AND (
                    (m.all_branches = true AND (m.all_companies = true OR EXISTS (
                        SELECT 1 FROM mise_memberships_companies mc WHERE mc.membership_id = m.id AND mc.company_id = $3
                    )))
                    OR (m.all_branches = false AND EXISTS (
                        SELECT 1 FROM mise_memberships_branches mb WHERE mb.membership_id = m.id AND mb.branch_id = $4
                    ))
               )",
        )
        .bind(user_id)
        .bind(b_org)
        .bind(b_comp)
        .bind(bid)
        .fetch_all(pool)
        .await?
    } else if let Some(oid) = organization_id {
        sqlx::query_scalar(
            "SELECT DISTINCT p.code
             FROM mise_memberships m
             JOIN mise_organizations o ON o.id = m.organization_id AND o.is_active = true
             JOIN mise_roles r ON r.id = m.role_id
             JOIN mise_roles_permissions rp ON rp.role_id = r.id
             JOIN mise_permissions p ON p.id = rp.permission_id
             WHERE m.user_id = $1 AND m.is_active = true AND m.organization_id = $2",
        )
        .bind(user_id)
        .bind(oid)
        .fetch_all(pool)
        .await?
    } else {
        sqlx::query_scalar(
            "SELECT DISTINCT p.code
             FROM mise_memberships m
             JOIN mise_organizations o ON o.id = m.organization_id AND o.is_active = true
             JOIN mise_roles r ON r.id = m.role_id
             JOIN mise_roles_permissions rp ON rp.role_id = r.id
             JOIN mise_permissions p ON p.id = rp.permission_id
             WHERE m.user_id = $1 AND m.is_active = true",
        )
        .bind(user_id)
        .fetch_all(pool)
        .await?
    };

    Ok(rows.into_iter().collect())
}

pub async fn get_user_role_codes(
    pool: &PgPool,
    user_id: Uuid,
    organization_id: Uuid,
    branch_id: Option<Uuid>,
) -> AppResult<Vec<String>> {
    let rows: Vec<String> = if let Some(bid) = branch_id {
        let Some((b_org, b_comp)): Option<(Uuid, Uuid)> = sqlx::query_as(
            "SELECT organization_id, company_id FROM mise_branches WHERE id = $1 AND is_active = true",
        )
        .bind(bid)
        .fetch_optional(pool)
        .await? else {
            return Ok(vec![]);
        };
        if b_org != organization_id {
            return Ok(vec![]);
        }
        sqlx::query_scalar(
            "SELECT DISTINCT r.code
             FROM mise_memberships m
             JOIN mise_organizations o ON o.id = m.organization_id AND o.is_active = true
             JOIN mise_roles r ON r.id = m.role_id
             WHERE m.user_id = $1 AND m.is_active = true AND m.organization_id = $2
               AND (
                    (m.all_branches = true AND (m.all_companies = true OR EXISTS (
                        SELECT 1 FROM mise_memberships_companies mc WHERE mc.membership_id = m.id AND mc.company_id = $3
                    )))
                    OR (m.all_branches = false AND EXISTS (
                        SELECT 1 FROM mise_memberships_branches mb WHERE mb.membership_id = m.id AND mb.branch_id = $4
                    ))
               )
             ORDER BY r.code",
        )
        .bind(user_id)
        .bind(b_org)
        .bind(b_comp)
        .bind(bid)
        .fetch_all(pool)
        .await?
    } else {
        sqlx::query_scalar(
            "SELECT DISTINCT r.code
             FROM mise_memberships m
             JOIN mise_organizations o ON o.id = m.organization_id AND o.is_active = true
             JOIN mise_roles r ON r.id = m.role_id
             WHERE m.user_id = $1 AND m.is_active = true AND m.organization_id = $2
             ORDER BY r.code",
        )
        .bind(user_id)
        .bind(organization_id)
        .fetch_all(pool)
        .await?
    };
    Ok(rows)
}

pub async fn user_has_permission(
    pool: &PgPool,
    user_id: Uuid,
    perm_code: &str,
    organization_id: Option<Uuid>,
    branch_id: Option<Uuid>,
) -> AppResult<bool> {
    Ok(
        get_user_permissions(pool, user_id, organization_id, branch_id)
            .await?
            .contains(perm_code),
    )
}

pub fn has_full_finance_access(perms: &BTreeSet<String>) -> bool {
    FINANCE_SENSITIVE_PERMS.iter().all(|c| perms.contains(*c))
}

#[derive(sqlx::FromRow)]
struct MembershipRow {
    id: Uuid,
    organization_id: Uuid,
    org_name: String,
    role_code: String,
    role_name: String,
    all_companies: bool,
    all_branches: bool,
    role_id: Uuid,
}

pub async fn serialize_user_memberships(
    pool: &PgPool,
    user_id: Uuid,
) -> AppResult<Vec<MembershipSummary>> {
    let rows: Vec<MembershipRow> = sqlx::query_as(
        "SELECT m.id, m.organization_id, o.name AS org_name, r.code AS role_code, r.name AS role_name, m.all_companies, m.all_branches, m.role_id
         FROM mise_memberships m
         JOIN mise_organizations o ON o.id = m.organization_id AND o.is_active = true
         JOIN mise_roles r ON r.id = m.role_id
         WHERE m.user_id = $1 AND m.is_active = true
         ORDER BY o.name, r.code",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;

    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        let company_ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT company_id FROM mise_memberships_companies WHERE membership_id = $1 ORDER BY company_id",
        )
        .bind(row.id)
        .fetch_all(pool)
        .await?;
        let branch_ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT branch_id FROM mise_memberships_branches WHERE membership_id = $1 ORDER BY branch_id",
        )
        .bind(row.id)
        .fetch_all(pool)
        .await?;
        let permissions: Vec<String> = sqlx::query_scalar(
            "SELECT p.code FROM mise_roles_permissions rp
             JOIN mise_permissions p ON p.id = rp.permission_id
             WHERE rp.role_id = $1 ORDER BY p.code",
        )
        .bind(row.role_id)
        .fetch_all(pool)
        .await?;
        items.push(MembershipSummary {
            id: row.id,
            organization_id: row.organization_id,
            organization_name: row.org_name,
            role_code: row.role_code,
            role_name: row.role_name,
            all_companies: row.all_companies,
            company_ids,
            all_branches: row.all_branches,
            branch_ids,
            permissions,
        });
    }
    Ok(items)
}
