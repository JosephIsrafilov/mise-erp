use axum::extract::State;
use axum::http::HeaderMap;
use axum::Json;
use chrono::{DateTime, Utc};
use mise_core::audit::record_audit_event;
use mise_core::auth::{
    blacklist_refresh_token, decode_token, is_token_blacklisted, mint_token_pair,
    record_refresh_token,
};
use mise_core::password::{hash_password_django_pbkdf2, verify_password_django};
use mise_core::rbac::serialize_user_memberships;
use mise_core::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::state::AppState;

#[derive(Debug, Serialize)]
pub struct UserDto {
    pub id: Uuid,
    pub email: String,
    pub full_name: String,
    pub preferred_language: String,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

async fn fetch_user_dto(state: &AppState, user_id: Uuid) -> AppResult<UserDto> {
    let r: (
        Uuid,
        String,
        String,
        String,
        bool,
        DateTime<Utc>,
        DateTime<Utc>,
    ) = sqlx::query_as(
        "SELECT id, email, full_name, preferred_language, is_active, created_at, updated_at
         FROM mise_users WHERE id = $1",
    )
    .bind(user_id)
    .fetch_one(&state.pool)
    .await?;
    Ok(UserDto {
        id: r.0,
        email: r.1,
        full_name: r.2,
        preferred_language: r.3,
        is_active: r.4,
        created_at: r.5,
        updated_at: r.6,
    })
}

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

pub async fn login(
    State(state): State<AppState>,
    Json(body): Json<LoginRequest>,
) -> AppResult<Json<Value>> {
    let email = body.email.trim().to_ascii_lowercase();
    let row: Option<(Uuid, String, String, bool)> = sqlx::query_as(
        "SELECT id, email, password, is_active FROM mise_users WHERE lower(email) = $1 LIMIT 1",
    )
    .bind(&email)
    .fetch_optional(&state.pool)
    .await?;

    let Some((user_id, db_email, pw_hash, is_active)) = row else {
        return Err(AppError::Unauthorized(
            "No active account found with the given credentials".into(),
        ));
    };
    if !is_active {
        return Err(AppError::Unauthorized(
            "No active account found with the given credentials".into(),
        ));
    }

    let pw = body.password.clone();
    let valid = tokio::task::spawn_blocking(move || verify_password_django(&pw, &pw_hash))
        .await
        .map_err(|e| AppError::Internal(anyhow::anyhow!("verify join error: {e}")))?;
    if !valid {
        return Err(AppError::Unauthorized(
            "No active account found with the given credentials".into(),
        ));
    }

    let (access, refresh, refresh_jti, refresh_exp) = mint_token_pair(
        &state.config.secret_key,
        user_id,
        state.config.jwt_access_minutes,
        state.config.jwt_refresh_days,
    )?;
    record_refresh_token(&state.pool, &refresh_jti, &refresh, user_id, refresh_exp).await?;

    let user = fetch_user_dto(&state, user_id).await?;

    let _ = record_audit_event(
        &state.pool,
        "auth.login",
        "user",
        &user_id.to_string(),
        None,
        &db_email,
        None,
        None,
        None,
        json!({}),
    )
    .await;

    Ok(Json(json!({
        "access": access,
        "refresh": refresh,
        "user": user,
    })))
}

#[derive(Debug, Deserialize)]
pub struct RefreshRequest {
    pub refresh: String,
}

pub async fn refresh(
    State(state): State<AppState>,
    Json(body): Json<RefreshRequest>,
) -> AppResult<Json<Value>> {
    let claims = decode_token(&state.config.secret_key, &body.refresh, "refresh")?;
    if is_token_blacklisted(&state.pool, &claims.jti).await? {
        return Err(AppError::Unauthorized("Token is blacklisted.".into()));
    }
    let user_id = Uuid::parse_str(&claims.user_id)
        .map_err(|_| AppError::Unauthorized("Invalid user_id claim.".into()))?;
    let old_exp = DateTime::<Utc>::from_timestamp(claims.exp, 0).unwrap_or_else(Utc::now);
    // Rotate & blacklist previous refresh token (SimpleJWT parity)
    blacklist_refresh_token(&state.pool, &claims.jti, &body.refresh, user_id, old_exp).await?;

    let (access, new_refresh, new_jti, new_exp) = mint_token_pair(
        &state.config.secret_key,
        user_id,
        state.config.jwt_access_minutes,
        state.config.jwt_refresh_days,
    )?;
    record_refresh_token(&state.pool, &new_jti, &new_refresh, user_id, new_exp).await?;

    Ok(Json(json!({
        "access": access,
        "refresh": new_refresh,
    })))
}

pub async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RefreshRequest>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let claims = decode_token(&state.config.secret_key, &body.refresh, "refresh")
        .map_err(|_| AppError::BadRequest("Invalid or expired refresh token.".into()))?;
    let token_user_id = Uuid::parse_str(&claims.user_id)
        .map_err(|_| AppError::BadRequest("Invalid or expired refresh token.".into()))?;
    let exp = DateTime::<Utc>::from_timestamp(claims.exp, 0).unwrap_or_else(Utc::now);
    blacklist_refresh_token(&state.pool, &claims.jti, &body.refresh, token_user_id, exp).await?;

    let _ = record_audit_event(
        &state.pool,
        "auth.logout",
        "user",
        &user.id.to_string(),
        Some(user.id),
        &user.email,
        None,
        None,
        None,
        json!({}),
    )
    .await;

    Ok(Json(json!({ "status": "logged_out" })))
}

pub async fn me_get(State(state): State<AppState>, headers: HeaderMap) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let dto = fetch_user_dto(&state, user.id).await?;
    let memberships = serialize_user_memberships(&state.pool, user.id).await?;
    Ok(Json(json!({ "user": dto, "memberships": memberships })))
}

#[derive(Debug, Deserialize)]
pub struct MePatchRequest {
    pub full_name: Option<String>,
    pub preferred_language: Option<String>,
}

pub async fn me_patch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<MePatchRequest>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let mut changed_fields: Vec<&str> = Vec::new();
    let new_name = if let Some(ref name) = body.full_name {
        changed_fields.push("full_name");
        name.trim().to_string()
    } else {
        user.full_name.clone()
    };
    let new_lang = if let Some(ref lang) = body.preferred_language {
        if !matches!(lang.as_str(), "ru" | "az" | "en") {
            return Err(AppError::field_error(
                "preferred_language",
                "Must be one of: ru, az, en.",
            ));
        }
        changed_fields.push("preferred_language");
        lang.clone()
    } else {
        user.preferred_language.clone()
    };

    sqlx::query(
        "UPDATE mise_users SET full_name = $1, preferred_language = $2, updated_at = $3 WHERE id = $4",
    )
    .bind(&new_name)
    .bind(&new_lang)
    .bind(Utc::now())
    .bind(user.id)
    .execute(&state.pool)
    .await?;

    changed_fields.sort();
    let _ = record_audit_event(
        &state.pool,
        "user.settings_updated",
        "user",
        &user.id.to_string(),
        Some(user.id),
        &user.email,
        None,
        None,
        None,
        json!({ "fields": changed_fields }),
    )
    .await;

    let dto = fetch_user_dto(&state, user.id).await?;
    let memberships = serialize_user_memberships(&state.pool, user.id).await?;
    Ok(Json(json!({ "user": dto, "memberships": memberships })))
}

#[derive(Debug, Deserialize)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

pub async fn change_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ChangePasswordRequest>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    if body.new_password.len() < 8 {
        return Err(AppError::field_error(
            "new_password",
            "Ensure this field has at least 8 characters.",
        ));
    }
    let current_hash: String = sqlx::query_scalar("SELECT password FROM mise_users WHERE id = $1")
        .bind(user.id)
        .fetch_one(&state.pool)
        .await?;
    let cur = body.current_password.clone();
    let ok = tokio::task::spawn_blocking(move || verify_password_django(&cur, &current_hash))
        .await
        .map_err(|e| AppError::Internal(anyhow::anyhow!("{e}")))?;
    if !ok {
        return Err(AppError::BadRequest(
            "Current password is incorrect.".into(),
        ));
    }
    let new_pw = body.new_password.clone();
    let new_hash = tokio::task::spawn_blocking(move || hash_password_django_pbkdf2(&new_pw))
        .await
        .map_err(|e| AppError::Internal(anyhow::anyhow!("{e}")))??;
    sqlx::query("UPDATE mise_users SET password = $1, updated_at = $2 WHERE id = $3")
        .bind(&new_hash)
        .bind(Utc::now())
        .bind(user.id)
        .execute(&state.pool)
        .await?;

    let _ = record_audit_event(
        &state.pool,
        "user.password_changed",
        "user",
        &user.id.to_string(),
        Some(user.id),
        &user.email,
        None,
        None,
        None,
        json!({}),
    )
    .await;

    Ok(Json(json!({ "status": "password_updated" })))
}
