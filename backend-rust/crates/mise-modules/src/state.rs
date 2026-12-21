use axum::http::HeaderMap;
use mise_core::auth::{decode_token, extract_bearer_token, load_active_user, AuthUser};
use mise_core::{AppConfig, AppResult};
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub config: AppConfig,
}

impl AppState {
    pub async fn require_user(&self, headers: &HeaderMap) -> AppResult<AuthUser> {
        let token = extract_bearer_token(headers)?;
        let claims = decode_token(&self.config.secret_key, token, "access")?;
        let user_id = Uuid::parse_str(&claims.user_id)
            .map_err(|_| mise_core::AppError::Unauthorized("Invalid user_id claim.".into()))?;
        load_active_user(&self.pool, user_id).await
    }
}
