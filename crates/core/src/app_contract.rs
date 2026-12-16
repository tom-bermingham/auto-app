use crate::fs_store::{FileStore, StagedFile, StagingArea};
use crate::model::{
    AssetDraft, CapabilityKind, CapabilitySlotTarget, EdgeKind, FileRecord, ResourceClass,
    TriggerCause,
};
use crate::vault::SecretRedactor;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortDef {
    pub name: String,
    pub kind: EdgeKind,
    pub required: bool,
    pub min_edges: usize,
    pub max_edges: Option<usize>,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortSpec {
    pub inputs: Vec<PortDef>,
    pub outputs: Vec<PortDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppMeta {
    pub id: String,
    pub name: String,
    pub version: u32,
    pub description: String,
    pub resource_class: ResourceClass,
    pub ports: PortSpec,
    pub config_schema: serde_json::Value,
    pub default_config: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InputFileHandle {
    pub edge_id: String,
    pub edge_alias: String,
    pub port_alias: String,
    pub source_generation_id: String,
    pub file: FileRecord,
    pub abs_path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriggerMeta {
    pub trigger_id: String,
    pub cause: TriggerCause,
    pub trace_id: String,
    pub payload: Option<serde_json::Value>,
    pub scheduled_at_ms: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum StreamChunkKind {
    LogLine = 0,
    TokenDelta = 1,
    SearchQuery = 2,
    SearchUrl = 3,
    Progress = 4,
    Status = 5,
}

#[derive(Debug, Clone)]
pub struct StreamEvent {
    pub kind: StreamChunkKind,
    pub text: String,
    pub progress: Option<f32>,
}

#[derive(Clone)]
pub struct AttemptStreamTx {
    tx: mpsc::Sender<StreamEvent>,
}

impl AttemptStreamTx {
    pub fn new(tx: mpsc::Sender<StreamEvent>) -> Self {
        Self { tx }
    }

    pub async fn emit(&self, kind: StreamChunkKind, text: impl Into<String>) {
        let _ = self
            .tx
            .try_send(StreamEvent {
                kind,
                text: text.into(),
                progress: None,
            });
    }

    pub async fn progress(&self, progress: f32, status: impl Into<String>) {
        let _ = self
            .tx
            .try_send(StreamEvent {
                kind: StreamChunkKind::Progress,
                text: status.into(),
                progress: Some(progress.clamp(0.0, 1.0)),
            });
    }
}

#[async_trait]
pub trait SecretResolver: Send + Sync {
    async fn resolve(&self, name: &str) -> Result<String, AppError>;
}

#[derive(Debug, Clone)]
pub struct ProvisionedCapability {
    pub capability_id: String,
    pub token_plaintext: String,
    pub public_base_url: String,
}

#[async_trait]
pub trait CapabilityProvider: Send + Sync {
    async fn ensure_active_publish_capability(
        &self,
        kind: CapabilityKind,
        expires_at: Option<i64>,
        max_uses: Option<i64>,
    ) -> Result<ProvisionedCapability, AppError>;
}

#[derive(Debug, Clone, Default)]
pub struct AiTelemetry {
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub search_calls: u64,
    pub cost_microusd: u64,
    pub cache_hit: bool,
}

#[derive(Debug, Clone)]
pub struct PublicationIntent {
    pub capability_id: String,
    pub kind: CapabilityKind,
    pub slots: HashMap<String, CapabilitySlotTarget>,
    pub expires_at: Option<i64>,
    pub max_uses: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct AppOutput {
    pub staged_files: Vec<StagedFile>,
    pub ai: AiTelemetry,
    pub publication: Option<PublicationIntent>,
    pub clear_asset_drafts: bool,
    pub cache_write: Option<(String, i64)>, // (cache_key, ttl_secs)
}

impl AppOutput {
    pub fn empty() -> Self {
        Self {
            staged_files: Vec::new(),
            ai: AiTelemetry::default(),
            publication: None,
            clear_asset_drafts: false,
            cache_write: None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum RetryDecision {
    NoRetry,
    RetryAfterMs(u64),
    UncertainOutcome,
}

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("validation error: {0}")]
    Validation(String),

    #[error("transient error ({code}): {message}")]
    Transient {
        code: String,
        message: String,
        retry_after_ms: Option<u64>,
    },

    #[error("uncertain external outcome ({code}): {message}")]
    Uncertain { code: String, message: String },

    #[error("permanent error ({code}): {message}")]
    Permanent { code: String, message: String },

    #[error("cancelled")]
    Cancelled,
}

impl AppError {
    pub fn code(&self) -> &str {
        match self {
            AppError::Validation(_) => "validation_error",
            AppError::Transient { code, .. } => code,
            AppError::Uncertain { code, .. } => code,
            AppError::Permanent { code, .. } => code,
            AppError::Cancelled => "cancelled",
        }
    }
}

pub struct ExecutionContext<'a> {
    pub project_id: &'a str,
    pub box_id: &'a str,
    pub execution_id: &'a str,
    pub attempt_id: &'a str,
    pub config: &'a serde_json::Value,
    pub inputs: &'a [InputFileHandle],
    pub previous_generation_files: &'a [(FileRecord, PathBuf)],
    pub asset_drafts: &'a [AssetDraft],
    pub trigger: &'a TriggerMeta,
    pub secrets: Arc<dyn SecretResolver>,
    pub redactor: Arc<SecretRedactor>,
    pub capabilities: Arc<dyn CapabilityProvider>,
    pub file_store: Arc<FileStore>,
    pub staging: &'a mut StagingArea,
    pub stream: AttemptStreamTx,
    pub cancel: CancellationToken,
    pub public_url: &'a str,
    pub http_allowlist: &'a [String],
    pub core_config: &'a crate::CoreConfig,
    /// Optional cache lookup: given cache_key returns (generation_id, files with abs_paths)
    pub cache_lookup: Arc<dyn Fn(&str) -> Option<Vec<(FileRecord, PathBuf)>> + Send + Sync>,
}

#[async_trait]
pub trait BoxApp: Send + Sync {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn version(&self) -> u32 {
        1
    }
    fn description(&self) -> &'static str;
    fn resource_class(&self) -> ResourceClass;
    fn ports(&self) -> PortSpec;
    fn config_schema(&self) -> serde_json::Value;
    fn default_config(&self) -> serde_json::Value;

    fn validate_config(&self, raw: &serde_json::Value) -> Result<serde_json::Value, AppError> {
        if !raw.is_object() {
            return Err(AppError::Validation("config must be a JSON object".into()));
        }
        Ok(raw.clone())
    }

    fn retry_policy(&self, _config: &serde_json::Value, err: &AppError) -> RetryDecision {
        match err {
            AppError::Transient { retry_after_ms, .. } => {
                RetryDecision::RetryAfterMs(retry_after_ms.unwrap_or(1000))
            }
            AppError::Uncertain { .. } => RetryDecision::UncertainOutcome,
            _ => RetryDecision::NoRetry,
        }
    }

    fn meta(&self) -> AppMeta {
        AppMeta {
            id: self.id().to_string(),
            name: self.name().to_string(),
            version: self.version(),
            description: self.description().to_string(),
            resource_class: self.resource_class(),
            ports: self.ports(),
            config_schema: self.config_schema(),
            default_config: self.default_config(),
        }
    }

    async fn execute(&self, ctx: &mut ExecutionContext<'_>) -> Result<AppOutput, AppError>;
}

pub struct AppRegistry {
    apps: HashMap<String, Arc<dyn BoxApp>>,
}

impl AppRegistry {
    pub fn new() -> Self {
        Self {
            apps: HashMap::new(),
        }
    }

    pub fn register(&mut self, app: Arc<dyn BoxApp>) {
        self.apps.insert(app.id().to_string(), app);
    }

    pub fn get(&self, id: &str) -> Option<Arc<dyn BoxApp>> {
        self.apps.get(id).cloned()
    }

    pub fn list_meta(&self) -> Vec<AppMeta> {
        let mut out: Vec<_> = self.apps.values().map(|a| a.meta()).collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }
}

impl Default for AppRegistry {
    fn default() -> Self {
        Self::new()
    }
}
