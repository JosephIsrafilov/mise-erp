use chrono::Utc;
use serde_json::{Map, Value};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::error::AppResult;

const REDACTED_KEYS: &[&str] = &[
    "password",
    "current_password",
    "new_password",
    "access",
    "refresh",
    "token",
    "secret",
];

pub fn sanitize_metadata(meta: Value) -> Value {
    match meta {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                if REDACTED_KEYS.contains(&k.to_ascii_lowercase().as_str()) {
                    out.insert(k, Value::String("***".into()));
                } else {
                    out.insert(k, sanitize_metadata(v));
                }
            }
            Value::Object(out)
        }
        other => other,
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn record_audit_event_tx(
    tx: &mut Transaction<'_, Postgres>,
    action: &str,
    resource_type: &str,
    resource_id: &str,
    actor_id: Option<Uuid>,
    actor_email: &str,
    organization_id: Option<Uuid>,
    company_id: Option<Uuid>,
    branch_id: Option<Uuid>,
    metadata: Value,
) -> AppResult<()> {
    let now = Utc::now();
    let id = Uuid::new_v4();
    let clean = sanitize_metadata(metadata);
    sqlx::query(
        "INSERT INTO mise_audit_logs
         (id, created_at, organization_id, company_id, branch_id, actor_id, actor_email, action, resource_type, resource_id, metadata, ip_address)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, NULL)",
    )
    .bind(id)
    .bind(now)
    .bind(organization_id)
    .bind(company_id)
    .bind(branch_id)
    .bind(actor_id)
    .bind(actor_email)
    .bind(action)
    .bind(resource_type)
    .bind(resource_id)
    .bind(clean)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn record_audit_event(
    pool: &PgPool,
    action: &str,
    resource_type: &str,
    resource_id: &str,
    actor_id: Option<Uuid>,
    actor_email: &str,
    organization_id: Option<Uuid>,
    company_id: Option<Uuid>,
    branch_id: Option<Uuid>,
    metadata: Value,
) -> AppResult<()> {
    let now = Utc::now();
    let id = Uuid::new_v4();
    let clean = sanitize_metadata(metadata);
    sqlx::query(
        "INSERT INTO mise_audit_logs
         (id, created_at, organization_id, company_id, branch_id, actor_id, actor_email, action, resource_type, resource_id, metadata, ip_address)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, NULL)",
    )
    .bind(id)
    .bind(now)
    .bind(organization_id)
    .bind(company_id)
    .bind(branch_id)
    .bind(actor_id)
    .bind(actor_email)
    .bind(action)
    .bind(resource_type)
    .bind(resource_id)
    .bind(clean)
    .execute(pool)
    .await?;
    Ok(())
}
