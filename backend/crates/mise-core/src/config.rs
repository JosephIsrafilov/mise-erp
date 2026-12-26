use std::env;

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub database_url: String,
    pub secret_key: String,
    pub host: String,
    pub port: u16,
    pub jwt_access_minutes: i64,
    pub jwt_refresh_days: i64,
    pub cors_origins: Vec<String>,
    pub max_db_connections: u32,
    pub odoo_adapter_enabled: bool,
    pub debug: bool,
    pub ai_provider: String,
    pub ai_api_key: String,
    pub ai_model: String,
}

impl AppConfig {
    pub fn from_env() -> anyhow::Result<Self> {
        let _ = dotenvy::dotenv();
        let debug = env_bool("MISE_DEBUG", false);

        let database_url = if let Ok(url) = env::var("MISE_DATABASE_URL") {
            url
        } else {
            let db_name = env::var("MISE_DB_NAME").unwrap_or_else(|_| "mise_rust".into());
            let db_user = env::var("MISE_DB_USER").unwrap_or_else(|_| "mise".into());
            let db_pass = env::var("MISE_DB_PASSWORD").unwrap_or_default();
            let db_host = env::var("MISE_DB_HOST").unwrap_or_else(|_| "127.0.0.1".into());
            let db_port = env::var("MISE_DB_PORT").unwrap_or_else(|_| "5432".into());
            format!("postgres://{db_user}:{db_pass}@{db_host}:{db_port}/{db_name}")
        };

        let secret_key = env::var("MISE_SECRET_KEY").unwrap_or_default();
        if secret_key.is_empty() {
            if debug {
                tracing::warn!(
                    "MISE_SECRET_KEY not set; using dev-only fallback because MISE_DEBUG=true"
                );
            } else {
                anyhow::bail!("MISE_SECRET_KEY must be set when MISE_DEBUG is false");
            }
        }
        let secret_key = if secret_key.is_empty() {
            "dev-only-rust-secret-key".into()
        } else {
            secret_key
        };

        let host = env::var("MISE_RUST_HOST").unwrap_or_else(|_| "0.0.0.0".into());
        let port = env::var("MISE_RUST_PORT")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(8000);
        let jwt_access_minutes = env::var("MISE_JWT_ACCESS_MINUTES")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(30);
        let jwt_refresh_days = env::var("MISE_JWT_REFRESH_DAYS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(7);
        let max_db_connections = env::var("MISE_DB_MAX_CONNECTIONS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(16);
        let cors_origins = env::var("MISE_CORS_ALLOWED_ORIGINS")
            .unwrap_or_else(|_| {
                "http://127.0.0.1:4200,http://localhost:4200,http://127.0.0.1:4300,http://localhost:4300".into()
            })
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let odoo_adapter_enabled = env_bool("MISE_ODOO_ADAPTER_ENABLED", false);
        let ai_provider = env::var("MISE_AI_PROVIDER")
            .unwrap_or_else(|_| "mock".into())
            .trim()
            .to_ascii_lowercase();
        let ai_api_key = env::var("MISE_AI_API_KEY").unwrap_or_default();
        let ai_model = env::var("MISE_AI_MODEL")
            .unwrap_or_else(|_| "gemini-2.5-flash".into())
            .trim()
            .to_string();

        Ok(Self {
            database_url,
            secret_key,
            host,
            port,
            jwt_access_minutes,
            jwt_refresh_days,
            cors_origins,
            max_db_connections,
            odoo_adapter_enabled,
            debug,
            ai_provider,
            ai_api_key,
            ai_model,
        })
    }
}

pub fn env_bool(key: &str, default: bool) -> bool {
    match env::var(key) {
        Ok(v) => matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Err(_) => default,
    }
}
