//! Sprint 05: Terminal device pairing, 4-6 digit PIN switching (with lockout),
//! manager PIN override tokens (HMAC-SHA256, 60s TTL), and single-use ticket SSE stream.

use std::convert::Infallible;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::Json;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::Utc;
use hmac::{Hmac, Mac};
use mise_core::audit::record_audit_event;
use mise_core::auth::{mint_token_pair, record_refresh_token};
use mise_core::password::{hash_pin_pbkdf2, verify_password_django};
use mise_core::rbac::{get_user_permissions, get_user_role_codes, user_has_permission};
use mise_core::tenancy::{assert_branch_access, parse_uuid_param};
use mise_core::{AppError, AppResult};
use rand::RngCore;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio_stream::wrappers::ReceiverStream;
use tokio_stream::StreamExt;
use uuid::Uuid;

use crate::pos::opt_str;
use crate::profiles::fetch_branch_profile_dto;
use crate::state::AppState;

type HmacSha256 = Hmac<Sha256>;

fn sha256_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    let mut s = String::with_capacity(64);
    for b in digest {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn generate_device_token() -> String {
    let mut buf = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut buf);
    URL_SAFE_NO_PAD.encode(buf)
}

fn validate_pin_format(pin: &str) -> AppResult<&str> {
    let p = pin.trim();
    if !(4..=6).contains(&p.len()) || !p.bytes().all(|b| b.is_ascii_digit()) {
        return Err(AppError::field_error(
            "pin",
            "PIN must be 4 to 6 ASCII digits.",
        ));
    }
    Ok(p)
}

pub fn sign_manager_override_token(
    secret: &str,
    approver_id: Uuid,
    approver_name: &str,
    branch_id: Uuid,
    action: &str,
) -> AppResult<String> {
    let exp = Utc::now().timestamp() + 60;
    let payload = json!({
        "approver_id": approver_id,
        "approver_name": approver_name,
        "branch_id": branch_id,
        "action": action,
        "exp": exp,
    });
    let payload_b64 = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).unwrap_or_default());
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
        .map_err(|e| AppError::Internal(anyhow::anyhow!("hmac init: {e}")))?;
    mac.update(payload_b64.as_bytes());
    let sig_b64 = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
    Ok(format!("{payload_b64}.{sig_b64}"))
}

pub fn verify_manager_override_token(
    secret: &str,
    token: &str,
    expected_branch_id: Uuid,
    expected_action: &str,
) -> AppResult<(Uuid, String)> {
    let mut parts = token.split('.');
    let (Some(payload_b64), Some(sig_b64), None) = (parts.next(), parts.next(), parts.next())
    else {
        return Err(AppError::Forbidden(
            "Invalid manager override token.".into(),
        ));
    };
    let sig_bytes = URL_SAFE_NO_PAD
        .decode(sig_b64)
        .map_err(|_| AppError::Forbidden("Invalid manager override signature.".into()))?;
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
        .map_err(|e| AppError::Internal(anyhow::anyhow!("hmac init: {e}")))?;
    mac.update(payload_b64.as_bytes());
    mac.verify_slice(&sig_bytes)
        .map_err(|_| AppError::Forbidden("Manager override signature mismatch.".into()))?;
    let raw = URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|_| AppError::Forbidden("Invalid manager override payload.".into()))?;
    let val: Value = serde_json::from_slice(&raw)
        .map_err(|_| AppError::Forbidden("Invalid manager override JSON.".into()))?;
    let exp = val.get("exp").and_then(|v| v.as_i64()).unwrap_or(0);
    if Utc::now().timestamp() > exp {
        return Err(AppError::Forbidden(
            "Manager override token has expired. Ask manager to enter PIN again.".into(),
        ));
    }
    let bid_str = val.get("branch_id").and_then(|v| v.as_str()).unwrap_or("");
    let bid = Uuid::parse_str(bid_str)
        .map_err(|_| AppError::Forbidden("Invalid override branch.".into()))?;
    if bid != expected_branch_id {
        return Err(AppError::Forbidden(
            "Manager override token is scoped to a different branch.".into(),
        ));
    }
    let act = val.get("action").and_then(|v| v.as_str()).unwrap_or("");
    if act != expected_action {
        return Err(AppError::Forbidden(
            "Manager override token does not authorize this action.".into(),
        ));
    }
    let aid = val
        .get("approver_id")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| AppError::Forbidden("Invalid override approver.".into()))?;
    let aname = val
        .get("approver_name")
        .and_then(|v| v.as_str())
        .unwrap_or("Manager")
        .to_string();
    Ok((aid, aname))
}

async fn load_branch_staff_with_pin(
    state: &AppState,
    org_id: Uuid,
    comp_id: Uuid,
    branch_id: Uuid,
) -> AppResult<Vec<(Uuid, String, String, String, String)>> {
    // Returns (user_id, email, full_name, pin_hash, role_code)
    let rows: Vec<(Uuid, String, String, String, String)> = sqlx::query_as(
        "SELECT DISTINCT ON (u.id) u.id, u.email, u.full_name, u.pin_hash, r.code
         FROM mise_users u
         JOIN mise_memberships m ON m.user_id = u.id AND m.is_active = true AND m.organization_id = $1
         JOIN mise_roles r ON r.id = m.role_id
         LEFT JOIN mise_memberships_companies mc ON mc.membership_id = m.id AND mc.company_id = $2
         LEFT JOIN mise_memberships_branches mb ON mb.membership_id = m.id AND mb.branch_id = $3
         WHERE u.is_active = true
           AND u.pin_hash IS NOT NULL
           AND (
               (m.all_companies = true AND m.all_branches = true)
               OR (m.all_companies = false AND mc.company_id IS NOT NULL AND m.all_branches = true)
               OR (mb.branch_id IS NOT NULL)
           )
         ORDER BY u.id, r.code",
    )
    .bind(org_id)
    .bind(comp_id)
    .bind(branch_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(rows)
}

pub async fn devices_pair(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(&opt_str(&body, "branch_id"), "branch_id")?;
    let scope = assert_branch_access(&state.pool, &user, branch_id).await?;

    let allowed = user_has_permission(
        &state.pool,
        user.id,
        "branch.manage",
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
            "kitchen.view",
            Some(scope.organization_id),
            Some(branch_id),
        )
        .await?;
    if !allowed {
        return Err(AppError::Forbidden(
            "Insufficient permissions to pair a terminal device for this branch.".into(),
        ));
    }

    let device_name = {
        let s = opt_str(&body, "device_name");
        if s.is_empty() {
            "Terminal Device".to_string()
        } else {
            s
        }
    };
    let device_kind = {
        let k = opt_str(&body, "device_kind");
        match k.as_str() {
            "waiter_phone" | "counter_pos" | "kds_screen" => k,
            "" => "waiter_phone".to_string(),
            _ => {
                return Err(AppError::field_error(
                    "device_kind",
                    "Must be waiter_phone, counter_pos, or kds_screen.",
                ))
            }
        }
    };

    let register_id = {
        let raw = opt_str(&body, "register_id");
        if raw.is_empty() {
            sqlx::query_scalar::<_, Uuid>(
                "SELECT id FROM mise_pos_registers WHERE branch_id=$1 AND is_active=true ORDER BY code ASC LIMIT 1",
            )
            .bind(branch_id)
            .fetch_optional(&state.pool)
            .await?
        } else {
            let rid = parse_uuid_param(&raw, "register_id")?;
            let ok: Option<Uuid> = sqlx::query_scalar(
                "SELECT id FROM mise_pos_registers WHERE id=$1 AND branch_id=$2 AND is_active=true",
            )
            .bind(rid)
            .bind(branch_id)
            .fetch_optional(&state.pool)
            .await?;
            if ok.is_none() {
                return Err(AppError::BadRequest(
                    "Register does not belong to this branch.".into(),
                ));
            }
            Some(rid)
        }
    };

    let device_token = generate_device_token();
    let token_hash = sha256_hex(&device_token);
    let device_id = Uuid::new_v4();
    let now = Utc::now();

    sqlx::query(
        "INSERT INTO mise_terminal_devices
         (id, created_at, updated_at, organization_id, company_id, branch_id, register_id,
          device_name, device_kind, token_hash, is_active, last_seen_at, created_by_id)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,true,$2,$10)",
    )
    .bind(device_id)
    .bind(now)
    .bind(scope.organization_id)
    .bind(scope.company_id)
    .bind(branch_id)
    .bind(register_id)
    .bind(&device_name)
    .bind(&device_kind)
    .bind(&token_hash)
    .bind(user.id)
    .execute(&state.pool)
    .await?;

    let _ = record_audit_event(
        &state.pool,
        "terminal.device_paired",
        "terminal_device",
        &device_id.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(branch_id),
        json!({ "device_name": device_name, "device_kind": device_kind }),
    )
    .await;

    let staff =
        load_branch_staff_with_pin(&state, scope.organization_id, scope.company_id, branch_id)
            .await?;
    let staff_preview: Vec<Value> = staff
        .into_iter()
        .map(|(uid, _email, full_name, _hash, role_code)| {
            json!({ "id": uid, "full_name": full_name, "role_code": role_code })
        })
        .collect();

    let (branch_name, comp_name): (String, String) = sqlx::query_as(
        "SELECT b.name, c.name FROM mise_branches b JOIN mise_companies c ON c.id = b.company_id WHERE b.id=$1",
    )
    .bind(branch_id)
    .fetch_one(&state.pool)
    .await?;

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "device_id": device_id,
            "device_token": device_token,
            "device_name": device_name,
            "device_kind": device_kind,
            "branch_id": branch_id,
            "branch_name": branch_name,
            "company_id": scope.company_id,
            "company_name": comp_name,
            "register_id": register_id,
            "staff_preview": staff_preview,
        })),
    ))
}

#[derive(Debug, Deserialize)]
pub struct BranchQuery {
    pub branch_id: Option<String>,
}

pub async fn devices_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BranchQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(q.branch_id.as_deref().unwrap_or(""), "branch_id")?;
    let scope = assert_branch_access(&state.pool, &user, branch_id).await?;
    let can_manage = user_has_permission(
        &state.pool,
        user.id,
        "branch.manage",
        Some(scope.organization_id),
        Some(branch_id),
    )
    .await?
        || user_has_permission(
            &state.pool,
            user.id,
            "admin.settings",
            Some(scope.organization_id),
            None,
        )
        .await?;
    if !can_manage {
        return Err(AppError::Forbidden(
            "branch.manage permission is required.".into(),
        ));
    }
    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        branch_id: Uuid,
        register_id: Option<Uuid>,
        device_name: String,
        device_kind: String,
        is_active: bool,
        last_seen_at: Option<chrono::DateTime<Utc>>,
        created_at: chrono::DateTime<Utc>,
    }
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, branch_id, register_id, device_name, device_kind, is_active, last_seen_at, created_at
         FROM mise_terminal_devices WHERE branch_id=$1 ORDER BY created_at DESC",
    )
    .bind(branch_id)
    .fetch_all(&state.pool)
    .await?;
    let out: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            json!({
                "id": r.id,
                "branch_id": r.branch_id,
                "register_id": r.register_id,
                "device_name": r.device_name,
                "device_kind": r.device_kind,
                "is_active": r.is_active,
                "last_seen_at": r.last_seen_at.map(|d| d.to_rfc3339()),
                "created_at": r.created_at.to_rfc3339(),
            })
        })
        .collect();
    Ok(Json(Value::Array(out)))
}

pub async fn devices_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let did = parse_uuid_param(&id, "id")?;
    let row: Option<(Uuid, Uuid, Uuid)> = sqlx::query_as(
        "SELECT organization_id, company_id, branch_id FROM mise_terminal_devices WHERE id=$1",
    )
    .bind(did)
    .fetch_optional(&state.pool)
    .await?;
    let Some((oid, cid, bid)) = row else {
        return Err(AppError::NotFound("Device not found.".into()));
    };
    let can_manage =
        user_has_permission(&state.pool, user.id, "branch.manage", Some(oid), Some(bid)).await?
            || user_has_permission(&state.pool, user.id, "admin.settings", Some(oid), None).await?;
    if !can_manage {
        return Err(AppError::Forbidden(
            "branch.manage permission is required.".into(),
        ));
    }
    sqlx::query("UPDATE mise_terminal_devices SET is_active=false, updated_at=now() WHERE id=$1")
        .bind(did)
        .execute(&state.pool)
        .await?;
    let _ = record_audit_event(
        &state.pool,
        "terminal.device_revoked",
        "terminal_device",
        &did.to_string(),
        Some(user.id),
        &user.email,
        Some(oid),
        Some(cid),
        Some(bid),
        json!({}),
    )
    .await;
    Ok(Json(json!({ "status": "revoked", "id": did })))
}

pub async fn staff_pin_set(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let caller = state.require_user(&headers).await?;
    let target_id = {
        let raw = opt_str(&body, "user_id");
        if raw.is_empty() {
            caller.id
        } else {
            parse_uuid_param(&raw, "user_id")?
        }
    };
    let pin = validate_pin_format(&opt_str(&body, "pin"))?.to_string();

    if target_id != caller.id {
        let bid_raw = opt_str(&body, "branch_id");
        let oid = if !bid_raw.is_empty() {
            let scope = assert_branch_access(
                &state.pool,
                &caller,
                parse_uuid_param(&bid_raw, "branch_id")?,
            )
            .await?;
            scope.organization_id
        } else {
            sqlx::query_scalar::<_, Uuid>(
                "SELECT organization_id FROM mise_memberships WHERE user_id=$1 AND is_active=true LIMIT 1",
            )
            .bind(caller.id)
            .fetch_optional(&state.pool)
            .await?
            .ok_or_else(|| AppError::Forbidden("No organization scope.".into()))?
        };
        let allowed = user_has_permission(&state.pool, caller.id, "users.manage", Some(oid), None)
            .await?
            || user_has_permission(&state.pool, caller.id, "admin.settings", Some(oid), None)
                .await?
            || user_has_permission(&state.pool, caller.id, "branch.manage", Some(oid), None)
                .await?;
        if !allowed {
            return Err(AppError::Forbidden(
                "Permission required to update another user's PIN.".into(),
            ));
        }
    }

    let hash = tokio::task::spawn_blocking(move || hash_pin_pbkdf2(&pin))
        .await
        .map_err(|e| AppError::Internal(anyhow::anyhow!("pin hash join: {e}")))??;
    let updated = sqlx::query("UPDATE mise_users SET pin_hash=$1, updated_at=now() WHERE id=$2")
        .bind(&hash)
        .bind(target_id)
        .execute(&state.pool)
        .await?
        .rows_affected();
    if updated == 0 {
        return Err(AppError::NotFound("User not found.".into()));
    }
    Ok(Json(json!({ "status": "updated", "user_id": target_id })))
}

pub async fn pin_switch(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let device_token = opt_str(&body, "device_token");
    if device_token.is_empty() {
        return Err(AppError::field_error(
            "device_token",
            "Device token is required.",
        ));
    }
    let pin = validate_pin_format(&opt_str(&body, "pin"))?.to_string();
    let token_hash = sha256_hex(&device_token);

    #[derive(sqlx::FromRow)]
    struct DeviceRow {
        id: Uuid,
        organization_id: Uuid,
        company_id: Uuid,
        branch_id: Uuid,
        register_id: Option<Uuid>,
        device_kind: String,
        is_active: bool,
    }
    let dev: Option<DeviceRow> = sqlx::query_as(
        "SELECT id, organization_id, company_id, branch_id, register_id, device_kind, is_active
         FROM mise_terminal_devices WHERE token_hash=$1",
    )
    .bind(&token_hash)
    .fetch_optional(&state.pool)
    .await?;
    let Some(DeviceRow {
        id: dev_id,
        organization_id: org_id,
        company_id: comp_id,
        branch_id,
        register_id,
        device_kind,
        is_active,
    }) = dev
    else {
        return Err(AppError::Unauthorized(
            "Unknown terminal device token.".into(),
        ));
    };
    if !is_active {
        return Err(AppError::Unauthorized(
            "This terminal device has been revoked.".into(),
        ));
    }

    let failed_recent: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_pin_attempts
         WHERE device_id=$1 AND success=false AND attempted_at > now() - interval '60 seconds'",
    )
    .bind(dev_id)
    .fetch_one(&state.pool)
    .await?;
    if failed_recent >= 5 {
        let _ = record_audit_event(
            &state.pool,
            "terminal.pin_locked",
            "terminal_device",
            &dev_id.to_string(),
            None,
            "terminal-pin",
            Some(org_id),
            Some(comp_id),
            Some(branch_id),
            json!({ "failed_attempts": failed_recent }),
        )
        .await;
        return Err(AppError::TooManyRequests(
            "Too many failed PIN attempts. Wait 60 seconds and try again.".into(),
        ));
    }

    let candidates = load_branch_staff_with_pin(&state, org_id, comp_id, branch_id).await?;
    let mut matched: Option<(Uuid, String, String, String)> = None;
    for (uid, email, full_name, pin_hash, role_code) in candidates {
        let pin_try = pin.clone();
        let ok = tokio::task::spawn_blocking(move || verify_password_django(&pin_try, &pin_hash))
            .await
            .map_err(|e| AppError::Internal(anyhow::anyhow!("pin verify join: {e}")))?;
        if ok {
            matched = Some((uid, email, full_name, role_code));
            break;
        }
    }

    sqlx::query(
        "INSERT INTO mise_pin_attempts (id, device_id, attempted_at, success) VALUES ($1,$2,now(),$3)",
    )
    .bind(Uuid::new_v4())
    .bind(dev_id)
    .bind(matched.is_some())
    .execute(&state.pool)
    .await?;

    let Some((user_id, email, full_name, _role_code)) = matched else {
        return Err(AppError::Unauthorized(
            "Invalid PIN for this branch.".into(),
        ));
    };

    sqlx::query(
        "UPDATE mise_terminal_devices SET last_seen_at=now(), updated_at=now() WHERE id=$1",
    )
    .bind(dev_id)
    .execute(&state.pool)
    .await?;

    let (access, refresh, refresh_jti, refresh_exp) = mint_token_pair(
        &state.config.secret_key,
        user_id,
        state.config.jwt_access_minutes,
        state.config.jwt_refresh_days,
    )?;
    record_refresh_token(&state.pool, &refresh_jti, &refresh, user_id, refresh_exp).await?;

    let (preferred_language, created_at, updated_at): (
        String,
        chrono::DateTime<Utc>,
        chrono::DateTime<Utc>,
    ) = sqlx::query_as(
        "SELECT preferred_language, created_at, updated_at FROM mise_users WHERE id=$1",
    )
    .bind(user_id)
    .fetch_one(&state.pool)
    .await?;
    let perms = get_user_permissions(&state.pool, user_id, Some(org_id), Some(branch_id)).await?;
    let mut sorted_perms: Vec<String> = perms.into_iter().collect();
    sorted_perms.sort();
    let roles = get_user_role_codes(&state.pool, user_id, org_id, Some(branch_id)).await?;
    let profile = fetch_branch_profile_dto(&state, branch_id).await?;
    let (branch_name, comp_name, currency): (String, String, String) = sqlx::query_as(
        "SELECT b.name, c.name, c.currency FROM mise_branches b JOIN mise_companies c ON c.id = b.company_id WHERE b.id=$1",
    )
    .bind(branch_id)
    .fetch_one(&state.pool)
    .await?;

    let _ = record_audit_event(
        &state.pool,
        "terminal.pin_switch",
        "terminal_device",
        &dev_id.to_string(),
        Some(user_id),
        &email,
        Some(org_id),
        Some(comp_id),
        Some(branch_id),
        json!({ "device_kind": device_kind }),
    )
    .await;

    Ok(Json(json!({
        "access": access,
        "refresh": refresh,
        "user": {
            "id": user_id,
            "email": email,
            "full_name": full_name,
            "preferred_language": preferred_language,
            "is_active": true,
            "created_at": created_at,
            "updated_at": updated_at,
        },
        "device_id": dev_id,
        "device_kind": device_kind,
        "organization_id": org_id,
        "company_id": comp_id,
        "company_name": comp_name,
        "currency": currency,
        "branch_id": branch_id,
        "branch_name": branch_name,
        "register_id": register_id,
        "business_profile": profile,
        "role_codes": roles,
        "permissions": sorted_perms,
    })))
}

pub async fn manager_override(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let caller = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(&opt_str(&body, "branch_id"), "branch_id")?;
    let scope = assert_branch_access(&state.pool, &caller, branch_id).await?;
    let pin = validate_pin_format(&opt_str(&body, "pin"))?.to_string();
    let action = {
        let a = opt_str(&body, "action");
        if a.is_empty() {
            "void_after_prep".to_string()
        } else {
            a
        }
    };
    let required_perm = match action.as_str() {
        "void_after_prep" => "pos.void_after_prep",
        "refund_approve" => "pos.refund.approve",
        _ => {
            return Err(AppError::field_error(
                "action",
                "Unsupported override action.",
            ))
        }
    };

    let candidates =
        load_branch_staff_with_pin(&state, scope.organization_id, scope.company_id, branch_id)
            .await?;
    for (uid, email, full_name, pin_hash, _role) in candidates {
        let pin_try = pin.clone();
        let ok = tokio::task::spawn_blocking(move || verify_password_django(&pin_try, &pin_hash))
            .await
            .map_err(|e| AppError::Internal(anyhow::anyhow!("override verify: {e}")))?;
        if !ok {
            continue;
        }
        if !user_has_permission(
            &state.pool,
            uid,
            required_perm,
            Some(scope.organization_id),
            Some(branch_id),
        )
        .await?
        {
            return Err(AppError::Forbidden(
                "Entered PIN does not have manager override permission.".into(),
            ));
        }
        let token = sign_manager_override_token(
            &state.config.secret_key,
            uid,
            &full_name,
            branch_id,
            &action,
        )?;
        let _ = record_audit_event(
            &state.pool,
            "terminal.manager_override_granted",
            "branch",
            &branch_id.to_string(),
            Some(uid),
            &email,
            Some(scope.organization_id),
            Some(scope.company_id),
            Some(branch_id),
            json!({ "action": action, "requested_by": caller.email }),
        )
        .await;
        return Ok(Json(json!({
            "override_token": token,
            "approver_id": uid,
            "approver_name": full_name,
            "action": action,
            "expires_in_seconds": 60,
        })));
    }
    Err(AppError::Unauthorized("Invalid manager PIN.".into()))
}

pub async fn events_ticket(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(&opt_str(&body, "branch_id"), "branch_id")?;
    let _ = assert_branch_access(&state.pool, &user, branch_id).await?;
    let ticket = state.issue_sse_ticket(user.id, branch_id).await;
    Ok(Json(json!({
        "ticket": ticket,
        "branch_id": branch_id,
        "expires_in_seconds": 30,
    })))
}

#[derive(Debug, Deserialize)]
pub struct EventsQuery {
    pub ticket: Option<String>,
}

pub async fn events_stream(
    State(state): State<AppState>,
    Query(q): Query<EventsQuery>,
) -> AppResult<Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>>> {
    let raw = q.ticket.unwrap_or_default();
    if raw.is_empty() {
        return Err(AppError::Unauthorized("Missing SSE ticket.".into()));
    }
    let ticket = state
        .consume_sse_ticket(&raw)
        .await
        .ok_or_else(|| AppError::Unauthorized("Invalid or expired SSE ticket.".into()))?;
    let rx = state.subscribe_branch_events(ticket.branch_id).await;
    let stream = ReceiverStream::new(rx).map(|val| Ok(Event::default().data(val.to_string())));
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}
