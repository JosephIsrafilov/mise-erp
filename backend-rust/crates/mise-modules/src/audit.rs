use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::Json;
use chrono::{DateTime, Utc};
use mise_core::rbac::user_has_permission;
use mise_core::tenancy::{
    assert_branch_access, assert_org_access, get_accessible_branch_ids, get_accessible_org_ids,
    parse_uuid_param,
};
use mise_core::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct AuditQuery {
    pub organization_id: Option<String>,
    pub branch_id: Option<String>,
    pub action: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct AuditLogDto {
    pub id: Uuid,
    pub organization: Option<Uuid>,
    pub organization_name: Option<String>,
    pub company: Option<Uuid>,
    pub company_name: Option<String>,
    pub branch: Option<Uuid>,
    pub branch_name: Option<String>,
    pub actor: Option<Uuid>,
    pub actor_email: String,
    pub action: String,
    pub resource_type: String,
    pub resource_id: String,
    pub metadata: Value,
    pub created_at: DateTime<Utc>,
}

pub async fn logs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<AuditQuery>,
) -> AppResult<Json<Vec<AuditLogDto>>> {
    let user = state.require_user(&headers).await?;
    let limit = q.limit.unwrap_or(50).clamp(1, 200);

    type AuditRow = (
        Uuid,
        Option<Uuid>,
        Option<String>,
        Option<Uuid>,
        Option<String>,
        Option<Uuid>,
        Option<String>,
        Option<Uuid>,
        String,
        String,
        String,
        String,
        Value,
        DateTime<Utc>,
    );
    let rows: Vec<AuditRow> = if let Some(ref raw_bid) = q.branch_id {
        let bid = parse_uuid_param(raw_bid, "branch_id")?;
        let scope = assert_branch_access(&state.pool, &user, bid).await?;
        if !user_has_permission(
            &state.pool,
            user.id,
            "audit.view",
            Some(scope.organization_id),
            Some(bid),
        )
        .await?
        {
            return Err(AppError::Forbidden(
                "Missing audit.view permission for this branch.".into(),
            ));
        }
        sqlx::query_as(
                "SELECT a.id, a.organization_id, o.name, a.company_id, c.name, a.branch_id, b.name, a.actor_id, a.actor_email, a.action, a.resource_type, a.resource_id, a.metadata, a.created_at
                 FROM mise_audit_logs a
                 LEFT JOIN mise_organizations o ON o.id = a.organization_id
                 LEFT JOIN mise_companies c ON c.id = a.company_id
                 LEFT JOIN mise_branches b ON b.id = a.branch_id
                 WHERE a.organization_id = $1 AND (a.branch_id = $2 OR a.branch_id IS NULL)
                   AND ($3::text IS NULL OR a.action = $3)
                 ORDER BY a.created_at DESC LIMIT $4",
            )
            .bind(scope.organization_id)
            .bind(bid)
            .bind(q.action.as_deref())
            .bind(limit)
            .fetch_all(&state.pool)
            .await?
    } else if let Some(ref raw_oid) = q.organization_id {
        let oid = parse_uuid_param(raw_oid, "organization_id")?;
        assert_org_access(&state.pool, &user, oid).await?;
        if !user_has_permission(&state.pool, user.id, "audit.view", Some(oid), None).await? {
            return Err(AppError::Forbidden(
                "Missing audit.view permission for this organization.".into(),
            ));
        }
        sqlx::query_as(
                "SELECT a.id, a.organization_id, o.name, a.company_id, c.name, a.branch_id, b.name, a.actor_id, a.actor_email, a.action, a.resource_type, a.resource_id, a.metadata, a.created_at
                 FROM mise_audit_logs a
                 LEFT JOIN mise_organizations o ON o.id = a.organization_id
                 LEFT JOIN mise_companies c ON c.id = a.company_id
                 LEFT JOIN mise_branches b ON b.id = a.branch_id
                 WHERE a.organization_id = $1 AND ($2::text IS NULL OR a.action = $2)
                 ORDER BY a.created_at DESC LIMIT $3",
            )
            .bind(oid)
            .bind(q.action.as_deref())
            .bind(limit)
            .fetch_all(&state.pool)
            .await?
    } else {
        let org_ids = get_accessible_org_ids(&state.pool, user.id).await?;
        let mut permitted = Vec::new();
        for oid in org_ids {
            if user_has_permission(&state.pool, user.id, "audit.view", Some(oid), None).await? {
                permitted.push(oid);
            }
        }
        if permitted.is_empty() {
            return Err(AppError::Forbidden("Missing audit.view permission.".into()));
        }
        let branch_ids = get_accessible_branch_ids(&state.pool, user.id, None, None).await?;
        sqlx::query_as(
                "SELECT a.id, a.organization_id, o.name, a.company_id, c.name, a.branch_id, b.name, a.actor_id, a.actor_email, a.action, a.resource_type, a.resource_id, a.metadata, a.created_at
                 FROM mise_audit_logs a
                 LEFT JOIN mise_organizations o ON o.id = a.organization_id
                 LEFT JOIN mise_companies c ON c.id = a.company_id
                 LEFT JOIN mise_branches b ON b.id = a.branch_id
                 WHERE a.organization_id = ANY($1) AND (a.branch_id = ANY($2) OR a.branch_id IS NULL)
                   AND ($3::text IS NULL OR a.action = $3)
                 ORDER BY a.created_at DESC LIMIT $4",
            )
            .bind(&permitted)
            .bind(&branch_ids)
            .bind(q.action.as_deref())
            .bind(limit)
            .fetch_all(&state.pool)
            .await?
    };

    Ok(Json(
        rows.into_iter()
            .map(|r| AuditLogDto {
                id: r.0,
                organization: r.1,
                organization_name: r.2,
                company: r.3,
                company_name: r.4,
                branch: r.5,
                branch_name: r.6,
                actor: r.7,
                actor_email: r.8,
                action: r.9,
                resource_type: r.10,
                resource_id: r.11,
                metadata: r.12,
                created_at: r.13,
            })
            .collect(),
    ))
}
