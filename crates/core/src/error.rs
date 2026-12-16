use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("not found: {0}")]
    NotFound(String),

    #[error("validation error: {0}")]
    Validation(String),

    #[error("conflict: {0}")]
    Conflict(String),

    #[error("cycle detected: {0}")]
    CycleDetected(String),

    #[error("queue full: {0}")]
    QueueFull(String),

    #[error("insufficient disk headroom: {0}")]
    DiskLow(String),

    #[error("attempt fenced out: {0}")]
    Fenced(String),

    #[error("payload purged: {0}")]
    PayloadPurged(String),

    #[error("unauthorized: {0}")]
    Unauthorized(String),

    #[error("system is in restored_paused mode; run `auto resume` after verification")]
    RestoredPaused,

    #[error("vault error: {0}")]
    Vault(String),

    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("internal error: {0}")]
    Internal(String),
}

pub type CoreResult<T> = Result<T, CoreError>;

impl CoreError {
    pub fn code(&self) -> &'static str {
        match self {
            CoreError::NotFound(_) => "not_found",
            CoreError::Validation(_) => "validation_error",
            CoreError::Conflict(_) => "conflict",
            CoreError::CycleDetected(_) => "cycle_detected",
            CoreError::QueueFull(_) => "queue_full",
            CoreError::DiskLow(_) => "disk_low",
            CoreError::Fenced(_) => "fenced",
            CoreError::PayloadPurged(_) => "payload_purged",
            CoreError::Unauthorized(_) => "unauthorized",
            CoreError::RestoredPaused => "restored_paused",
            CoreError::Vault(_) => "vault_error",
            CoreError::Db(_) => "db_error",
            CoreError::Io(_) => "io_error",
            CoreError::Json(_) => "json_error",
            CoreError::Internal(_) => "internal_error",
        }
    }
}
