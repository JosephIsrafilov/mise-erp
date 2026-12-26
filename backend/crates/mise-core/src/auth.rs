use chrono::{Duration, Utc};
use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::error::{AppError, AppResult};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct TokenClaims {
    pub token_type: String,
    pub exp: i64,
    pub iat: i64,
    pub jti: String,
    pub user_id: String,
}

#[derive(Debug, Clone)]
pub struct AuthUser {
    pub id: Uuid,
    pub email: String,
    pub full_name: String,
    pub preferred_language: String,
    pub is_active: bool,
}

pub fn mint_token_pair(
    secret: &str,
    user_id: Uuid,
    access_minutes: i64,
    refresh_days: i64,
) -> AppResult<(String, String, String, chrono::DateTime<Utc>)> {
    let now = Utc::now();
    let access_exp = now + Duration::minutes(access_minutes);
    let refresh_exp = now + Duration::days(refresh_days);
    let access_jti = Uuid::new_v4().simple().to_string();
    let refresh_jti = Uuid::new_v4().simple().to_string();

    let access_claims = TokenClaims {
        token_type: "access".into(),
        exp: access_exp.timestamp(),
        iat: now.timestamp(),
        jti: access_jti,
        user_id: user_id.to_string(),
    };
    let refresh_claims = TokenClaims {
        token_type: "refresh".into(),
        exp: refresh_exp.timestamp(),
        iat: now.timestamp(),
        jti: refresh_jti.clone(),
        user_id: user_id.to_string(),
    };
    let key = EncodingKey::from_secret(secret.as_bytes());
    let access = encode(&Header::new(Algorithm::HS256), &access_claims, &key)
        .map_err(|e| AppError::Internal(anyhow::anyhow!("jwt encode error: {e}")))?;
    let refresh = encode(&Header::new(Algorithm::HS256), &refresh_claims, &key)
        .map_err(|e| AppError::Internal(anyhow::anyhow!("jwt encode error: {e}")))?;
    Ok((access, refresh, refresh_jti, refresh_exp))
}

pub fn decode_token(secret: &str, token: &str, expected_type: &str) -> AppResult<TokenClaims> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.validate_exp = true;
    let data = decode::<TokenClaims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &validation,
    )
    .map_err(|_| AppError::Unauthorized("Invalid or expired token.".into()))?;
    if data.claims.token_type != expected_type {
        return Err(AppError::Unauthorized("Invalid token type.".into()));
    }
    Ok(data.claims)
}

/// Store issued refresh token in SimpleJWT-compatible `token_blacklist_outstandingtoken`.
pub async fn record_refresh_token(
    pool: &PgPool,
    jti: &str,
    token: &str,
    user_id: Uuid,
    expires_at: chrono::DateTime<Utc>,
) -> AppResult<()> {
    let now = Utc::now();
    // SimpleJWT uses integer user_id column on legacy tables OR uuid FK in Mise (migrations/0001).
    sqlx::query(
        "INSERT INTO token_blacklist_outstandingtoken (jti, token, created_at, expires_at, user_id)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (jti) DO NOTHING",
    )
    .bind(jti)
    .bind(token)
    .bind(now)
    .bind(expires_at)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn is_token_blacklisted(pool: &PgPool, jti: &str) -> AppResult<bool> {
    let exists: Option<i64> = sqlx::query_scalar(
        "SELECT 1::bigint
         FROM token_blacklist_blacklistedtoken bt
         JOIN token_blacklist_outstandingtoken ot ON ot.id = bt.token_id
         WHERE ot.jti = $1
         LIMIT 1",
    )
    .bind(jti)
    .fetch_optional(pool)
    .await?;
    Ok(exists.is_some())
}

pub async fn blacklist_refresh_token(
    pool: &PgPool,
    jti: &str,
    token: &str,
    user_id: Uuid,
    expires_at: chrono::DateTime<Utc>,
) -> AppResult<()> {
    let now = Utc::now();
    let row_id: i64 = sqlx::query_scalar(
        "INSERT INTO token_blacklist_outstandingtoken (jti, token, created_at, expires_at, user_id)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (jti) DO UPDATE SET token = EXCLUDED.token
         RETURNING id",
    )
    .bind(jti)
    .bind(token)
    .bind(now)
    .bind(expires_at)
    .bind(user_id)
    .fetch_one(pool)
    .await?;

    sqlx::query(
        "INSERT INTO token_blacklist_blacklistedtoken (blacklisted_at, token_id)
         VALUES ($1, $2)
         ON CONFLICT (token_id) DO NOTHING",
    )
    .bind(now)
    .bind(row_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn load_active_user(pool: &PgPool, user_id: Uuid) -> AppResult<AuthUser> {
    let row = sqlx::query_as::<_, (Uuid, String, String, String, bool)>(
        "SELECT id, email, full_name, preferred_language, is_active
         FROM mise_users WHERE id = $1 LIMIT 1",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| AppError::Unauthorized("User not found.".into()))?;
    if !row.4 {
        return Err(AppError::Unauthorized("User is inactive.".into()));
    }
    Ok(AuthUser {
        id: row.0,
        email: row.1,
        full_name: row.2,
        preferred_language: row.3,
        is_active: row.4,
    })
}

pub fn extract_bearer_token(headers: &axum::http::HeaderMap) -> AppResult<&str> {
    let raw = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| {
            AppError::Unauthorized("Authentication credentials were not provided.".into())
        })?;
    raw.strip_prefix("Bearer ")
        .ok_or_else(|| AppError::Unauthorized("Invalid Authorization header.".into()))
}
