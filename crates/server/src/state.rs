use crate::ws::WsHub;
use auto_core::app_contract::AppRegistry;
use auto_core::db::Database;
use auto_core::engine::Engine;
use auto_core::fs_store::FileStore;
use auto_core::vault::Vault;
use auto_core::CoreConfig;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone)]
pub struct AppState {
    pub config: CoreConfig,
    pub db: Database,
    pub fs_store: Arc<FileStore>,
    pub vault: Vault,
    pub apps: Arc<AppRegistry>,
    pub engine: Arc<Engine>,
    pub ws_hub: Arc<WsHub>,
    pub no_auth_local: bool,
    pub headless: bool,
    pub loopback: bool,
    pub started_at: Instant,
}

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: String,
    pub message: String,
}

impl ApiError {
    pub fn new(status: StatusCode, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status,
            code: code.into(),
            message: message.into(),
        }
    }
    pub fn bad_request(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "bad_request", msg)
    }
    pub fn unauthorized(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "unauthorized", msg)
    }
    pub fn forbidden(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", msg)
    }
    pub fn not_found(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", msg)
    }
    pub fn conflict(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, "conflict", msg)
    }
    pub fn internal(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", msg)
    }
}

impl From<auto_core::error::CoreError> for ApiError {
    fn from(e: auto_core::error::CoreError) -> Self {
        use auto_core::error::CoreError;
        match e {
            CoreError::NotFound(m) => Self::not_found(m),
            CoreError::Validation(m) if m.starts_with("That time") => {
                Self::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_moment", m)
            }
            CoreError::Validation(m) => Self::bad_request(m),
            CoreError::Conflict(m)
                if matches!(
                    m.as_str(),
                    "proposal_stale"
                        | "idempotency_conflict"
                        | "review_baseline_changed"
                        | "review_closed"
                        | "stale_head"
                        | "slot_version_changed"
                        | "authority_changed"
                        | "review_required"
                ) =>
            {
                Self::new(StatusCode::CONFLICT, m.clone(), m)
            }
            CoreError::Conflict(m) => Self::conflict(m),
            CoreError::PayloadPurged(m) => Self::new(StatusCode::GONE, "payload_purged", m),
            CoreError::Fenced(m) => Self::new(StatusCode::CONFLICT, "fenced", m),
            CoreError::Unauthorized(m) if m.starts_with("reviewer") => Self::forbidden(m),
            CoreError::Unauthorized(m) => Self::unauthorized(m),
            CoreError::CycleDetected(m) => {
                Self::new(StatusCode::UNPROCESSABLE_ENTITY, "cycle_detected", m)
            }
            CoreError::RestoredPaused => Self::new(
                StatusCode::CONFLICT,
                "restored_paused",
                "host is in restored_paused mode; run `auto resume` to re-enable execution",
            ),
            CoreError::DiskLow(m) => Self::new(StatusCode::INSUFFICIENT_STORAGE, "disk_low", m),
            CoreError::QueueFull(m) if m.contains("match_queue_full") => {
                Self::new(StatusCode::TOO_MANY_REQUESTS, "match_queue_full", m)
            }
            CoreError::QueueFull(m) => Self::new(StatusCode::TOO_MANY_REQUESTS, "queue_full", m),
            other => Self::internal(other.to_string()),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({
                "error": self.code,
                "request_id":auto_core::new_ulid(),
                "retryable":matches!(self.status,StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE),
                "message": self.message,
            })),
        )
            .into_response()
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

pub fn slugify_name(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        format!("project-{}", &auto_core::new_ulid()[20..].to_lowercase())
    } else {
        trimmed
    }
}
