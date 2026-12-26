use std::collections::HashMap;
use std::sync::Arc;

use axum::http::HeaderMap;
use chrono::{DateTime, Duration, Utc};
use mise_core::auth::{decode_token, extract_bearer_token, load_active_user, AuthUser};
use mise_core::{AppConfig, AppResult};
use serde_json::{json, Value};
use sqlx::PgPool;
use tokio::sync::{mpsc, RwLock};
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct SseTicket {
    pub user_id: Uuid,
    pub branch_id: Uuid,
    pub expires_at: DateTime<Utc>,
}

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub config: AppConfig,
    /// Active SSE subscriber senders per branch (pruned automatically when a client disconnects).
    pub events: Arc<RwLock<HashMap<Uuid, Vec<mpsc::Sender<Value>>>>>,
    pub sse_tickets: Arc<RwLock<HashMap<String, SseTicket>>>,
}

impl AppState {
    pub fn new(pool: PgPool, config: AppConfig) -> Self {
        Self {
            pool,
            config,
            events: Arc::new(RwLock::new(HashMap::new())),
            sse_tickets: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub async fn require_user(&self, headers: &HeaderMap) -> AppResult<AuthUser> {
        let token = extract_bearer_token(headers)?;
        let claims = decode_token(&self.config.secret_key, token, "access")?;
        let user_id = Uuid::parse_str(&claims.user_id)
            .map_err(|_| mise_core::AppError::Unauthorized("Invalid user_id claim.".into()))?;
        load_active_user(&self.pool, user_id).await
    }

    pub async fn subscribe_branch_events(&self, branch_id: Uuid) -> mpsc::Receiver<Value> {
        let (tx, rx) = mpsc::channel(128);
        let mut map = self.events.write().await;
        let list = map.entry(branch_id).or_default();
        list.retain(|s| !s.is_closed());
        list.push(tx);
        rx
    }

    pub async fn publish_branch_event(&self, branch_id: Uuid, event_type: &str, payload: Value) {
        let msg = json!({
            "type": event_type,
            "branch_id": branch_id,
            "ts": Utc::now().to_rfc3339(),
            "data": payload,
        });
        let mut map = self.events.write().await;
        if let Some(list) = map.get_mut(&branch_id) {
            list.retain(|sender| sender.try_send(msg.clone()).is_ok());
            if list.is_empty() {
                map.remove(&branch_id);
            }
        }
    }

    pub async fn issue_sse_ticket(&self, user_id: Uuid, branch_id: Uuid) -> String {
        let now = Utc::now();
        let ticket = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let mut map = self.sse_tickets.write().await;
        map.retain(|_, v| v.expires_at > now);
        map.insert(
            ticket.clone(),
            SseTicket {
                user_id,
                branch_id,
                expires_at: now + Duration::seconds(30),
            },
        );
        ticket
    }

    pub async fn consume_sse_ticket(&self, ticket: &str) -> Option<SseTicket> {
        let now = Utc::now();
        let mut map = self.sse_tickets.write().await;
        map.retain(|_, v| v.expires_at > now);
        map.remove(ticket)
    }
}
