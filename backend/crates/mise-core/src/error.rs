use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    BadRequest(String),
    #[error("{0}")]
    BadRequestJson(Value),
    #[error("{0}")]
    Unauthorized(String),
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error("{0}")]
    ConflictJson(Value),
    #[error("{0}")]
    TooManyRequests(String),
    #[error("Service unavailable: {0}")]
    Unavailable(String),
    #[error("Database error")]
    Database(#[from] sqlx::Error),
    #[error("Internal error")]
    Internal(#[from] anyhow::Error),
}

pub type AppResult<T> = Result<T, AppError>;

impl AppError {
    pub fn field_error(field: &str, msg: &str) -> Self {
        Self::BadRequestJson(json!({ field: [msg] }))
    }

    pub fn from_sqlx_with_conflict(err: sqlx::Error, conflict_msg: &str) -> Self {
        if let sqlx::Error::Database(ref db_err) = err {
            match db_err.code().as_deref() {
                Some("23505") => return Self::Conflict(conflict_msg.to_string()),
                Some("23514") | Some("23503") => {
                    return Self::BadRequest(db_err.message().to_string())
                }
                _ => {}
            }
        }
        Self::Database(err)
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        match self {
            AppError::BadRequest(msg) => {
                (StatusCode::BAD_REQUEST, Json(json!({ "detail": msg }))).into_response()
            }
            AppError::BadRequestJson(v) => (StatusCode::BAD_REQUEST, Json(v)).into_response(),
            AppError::Unauthorized(msg) => {
                (StatusCode::UNAUTHORIZED, Json(json!({ "detail": msg }))).into_response()
            }
            AppError::Forbidden(msg) => {
                (StatusCode::FORBIDDEN, Json(json!({ "detail": msg }))).into_response()
            }
            AppError::NotFound(msg) => {
                (StatusCode::NOT_FOUND, Json(json!({ "detail": msg }))).into_response()
            }
            AppError::Conflict(msg) => {
                (StatusCode::CONFLICT, Json(json!({ "detail": msg }))).into_response()
            }
            AppError::ConflictJson(v) => (StatusCode::CONFLICT, Json(v)).into_response(),
            AppError::TooManyRequests(msg) => (
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({ "detail": msg })),
            )
                .into_response(),
            AppError::Unavailable(msg) => (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "detail": msg })),
            )
                .into_response(),
            AppError::Database(err) => {
                if let sqlx::Error::Database(ref db_err) = err {
                    if db_err.code().as_deref() == Some("23505") {
                        return (
                            StatusCode::BAD_REQUEST,
                            Json(json!({ "detail": format!("Unique constraint violation: {}", db_err.constraint().unwrap_or("duplicate")) })),
                        )
                            .into_response();
                    }
                    if db_err.code().as_deref() == Some("23514") {
                        return (
                            StatusCode::BAD_REQUEST,
                            Json(json!({ "detail": format!("Constraint violation: {}", db_err.constraint().unwrap_or("check")) })),
                        )
                            .into_response();
                    }
                }
                tracing::error!(error = %err, "database error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "detail": "Database error." })),
                )
                    .into_response()
            }
            AppError::Internal(err) => {
                tracing::error!(error = %err, "internal error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "detail": "Internal server error." })),
                )
                    .into_response()
            }
        }
    }
}
