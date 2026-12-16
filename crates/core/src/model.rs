use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionState {
    WaitingInputs,
    Queued,
    WaitingHuman,
    Running,
    Succeeded,
    Failed,
    Cancelled,
    Expired,
}

impl ExecutionState {
    pub fn as_str(&self) -> &'static str {
        match self {
            ExecutionState::WaitingInputs => "waiting_inputs",
            ExecutionState::Queued => "queued",
            ExecutionState::WaitingHuman => "waiting_human",
            ExecutionState::Running => "running",
            ExecutionState::Succeeded => "succeeded",
            ExecutionState::Failed => "failed",
            ExecutionState::Cancelled => "cancelled",
            ExecutionState::Expired => "expired",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "waiting_inputs" => ExecutionState::WaitingInputs,
            "queued" => ExecutionState::Queued,
            "waiting_human" => ExecutionState::WaitingHuman,
            "running" => ExecutionState::Running,
            "succeeded" => ExecutionState::Succeeded,
            "failed" => ExecutionState::Failed,
            "cancelled" => ExecutionState::Cancelled,
            "expired" => ExecutionState::Expired,
            _ => ExecutionState::Failed,
        }
    }

    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            ExecutionState::Succeeded
                | ExecutionState::Failed
                | ExecutionState::Cancelled
                | ExecutionState::Expired
        )
    }

    /// Compact u8 code for binary WebGL2 NODE_STATE_BATCH frames
    pub fn to_wire_u8(&self) -> u8 {
        match self {
            ExecutionState::WaitingInputs => 1,
            ExecutionState::Queued => 2,
            ExecutionState::WaitingHuman => 3,
            ExecutionState::Running => 4,
            ExecutionState::Succeeded => 5,
            ExecutionState::Failed => 6,
            ExecutionState::Cancelled => 7,
            ExecutionState::Expired => 6,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    Data,
    Trigger,
}

impl EdgeKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            EdgeKind::Data => "data",
            EdgeKind::Trigger => "trigger",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "trigger" => EdgeKind::Trigger,
            _ => EdgeKind::Data,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FanInPolicy {
    Fifo,
    Coalesce,
}

impl Default for FanInPolicy {
    fn default() -> Self {
        Self::Fifo
    }
}

impl FanInPolicy {
    pub fn as_str(&self) -> &'static str {
        match self {
            FanInPolicy::Fifo => "fifo",
            FanInPolicy::Coalesce => "coalesce",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "coalesce" => FanInPolicy::Coalesce,
            _ => FanInPolicy::Fifo,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerCause {
    Manual,
    Upstream,
    Timer,
    FormSubmit,
}

impl TriggerCause {
    pub fn as_str(&self) -> &'static str {
        match self {
            TriggerCause::Manual => "manual",
            TriggerCause::Upstream => "upstream",
            TriggerCause::Timer => "timer",
            TriggerCause::FormSubmit => "form_submit",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "upstream" => TriggerCause::Upstream,
            "timer" => TriggerCause::Timer,
            "form_submit" => TriggerCause::FormSubmit,
            _ => TriggerCause::Manual,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MisfirePolicy {
    Coalesce,
    Skip,
    BoundedReplay,
}

impl Default for MisfirePolicy {
    fn default() -> Self {
        Self::Coalesce
    }
}

impl MisfirePolicy {
    pub fn as_str(&self) -> &'static str {
        match self {
            MisfirePolicy::Coalesce => "coalesce",
            MisfirePolicy::Skip => "skip",
            MisfirePolicy::BoundedReplay => "bounded_replay",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "skip" => MisfirePolicy::Skip,
            "bounded_replay" => MisfirePolicy::BoundedReplay,
            _ => MisfirePolicy::Coalesce,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityKind {
    PublishVersioned,
    PublishStable,
    PublishDirectory,
    PublicForm,
}

impl CapabilityKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            CapabilityKind::PublishVersioned => "publish_versioned",
            CapabilityKind::PublishStable => "publish_stable",
            CapabilityKind::PublishDirectory => "publish_directory",
            CapabilityKind::PublicForm => "public_form",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "publish_versioned" => CapabilityKind::PublishVersioned,
            "publish_stable" => CapabilityKind::PublishStable,
            "publish_directory" => CapabilityKind::PublishDirectory,
            _ => CapabilityKind::PublicForm,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceClass {
    Io,
    Cpu,
    Ai,
    Fs,
    Signal,
}

pub fn app_id_to_kind_u8(app_id: &str) -> u8 {
    match app_id {
        "input_form" => 0,
        "asset_table" => 1,
        "ai_search" => 2,
        "ai_prompt" => 3,
        "fetch_data" => 4,
        "transform_data" => 5,
        "publish_files" => 6,
        "timer" => 7,
        _ => 0,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: String,
    pub username: String,
    pub created_at: i64,
    pub disabled_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub token_hash: String,
    pub user_id: String,
    pub username: String,
    pub kind: String,
    pub label: Option<String>,
    pub expires_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub graph_rev: i64,
    pub durability_override: Option<String>,
    pub retention_days: i64,
    pub disk_quota_bytes: i64,
    pub created_at: i64,
    pub archived_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoxNode {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub app_id: String,
    pub app_version: i64,
    pub config_rev: i64,
    pub current_config_id: String,
    pub config: serde_json::Value,
    pub pos_x: f64,
    pub pos_y: f64,
    pub enabled: bool,
    pub fan_in_policy: FanInPolicy,
    pub current_generation_id: Option<String>,
    pub last_success_generation_id: Option<String>,
    pub fence: i64,
    pub deleted_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoxRuntimeSummary {
    pub state: u8, // 0 = idle, 1..7 = ExecutionState::to_wire_u8
    #[serde(default)]
    pub app_flags: u8, // app kind in low bits, cache hit in bit 7
    pub progress: f32,
    pub gen_seq: u32,
    pub file_count: u32,
    pub last_duration_us: u32,
    pub cost_microusd: u32,
    pub pending_hitl: u32,
    pub draft_asset_count: u32,
    pub active_execution_id: Option<String>,
    pub last_error: Option<String>,
}

impl Default for BoxRuntimeSummary {
    fn default() -> Self {
        Self {
            state: 0,
            app_flags: 0,
            progress: 0.0,
            gen_seq: 0,
            file_count: 0,
            last_duration_us: 0,
            cost_microusd: 0,
            pending_hitl: 0,
            draft_asset_count: 0,
            active_execution_id: None,
            last_error: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Edge {
    pub id: String,
    pub project_id: String,
    pub source_box_id: String,
    pub source_port: String,
    pub dest_box_id: String,
    pub dest_port: String,
    pub alias: String,
    pub kind: EdgeKind,
    pub ordinal: i64,
    pub filename_filter: Option<String>,
    pub media_type_filter: Option<String>,
    pub enabled: bool,
    pub deleted_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetDraft {
    pub id: String,
    pub box_id: String,
    pub display_name: String,
    pub op: String, // "upsert" | "delete"
    pub media_type: String,
    pub byte_size: i64,
    pub sha256: String,
    pub rel_path: String,
    pub meta_json: Option<serde_json::Value>,
    pub uploaded_by: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriggerRecord {
    pub id: String,
    pub project_id: String,
    pub box_id: String,
    pub cause: TriggerCause,
    pub source_event_id: Option<i64>,
    pub edge_id: Option<String>,
    pub source_generation_id: Option<String>,
    pub dedupe_key: Option<String>,
    pub idempotency_key: Option<String>,
    pub trace_id: String,
    pub causation_id: Option<String>,
    pub payload_json: Option<serde_json::Value>,
    pub state: String,
    pub wait_deadline_at: Option<i64>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Execution {
    pub id: String,
    pub project_id: String,
    pub box_id: String,
    pub trigger_id: String,
    pub config_version_id: String,
    pub state: ExecutionState,
    pub trace_id: String,
    pub causation_id: Option<String>,
    pub queued_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    pub error_code: Option<String>,
    pub error_detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionInput {
    pub execution_id: String,
    pub edge_id: String,
    pub edge_alias: String,
    pub port_alias: String,
    pub source_generation_id: String,
    pub file_id: String,
    pub ordinal: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Attempt {
    pub id: String,
    pub execution_id: String,
    pub attempt_no: i64,
    pub boot_id: String,
    pub fence: i64,
    pub lease_expires_at: i64,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub duration_us: Option<i64>,
    pub state: String,
    pub error_code: Option<String>,
    pub error_detail: Option<String>,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub search_calls: i64,
    pub cost_microusd: i64,
    pub cache_hit: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Generation {
    pub id: String,
    pub project_id: String,
    pub box_id: String,
    pub execution_id: String,
    pub gen_seq: i64,
    pub file_count: i64,
    pub total_bytes: i64,
    pub rel_path: String,
    pub manifest_sha256: String,
    pub lifecycle: String, // committed | deleting | purged | corrupt
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileRecord {
    pub id: String,
    pub generation_id: String,
    pub box_id: String,
    pub ordinal: i64,
    pub display_name: String,
    pub media_type: String,
    pub byte_size: i64,
    pub sha256: String,
    pub rel_path: String,
    pub meta_json: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboxEntry {
    pub id: String,
    pub project_id: String,
    pub source_event_id: i64,
    pub source_box_id: String,
    pub source_generation_id: String,
    pub edge_id: String,
    pub dest_box_id: String,
    pub dedupe_key: String,
    pub state: String,
    pub attempts: i64,
    pub next_attempt_at: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimerSchedule {
    pub box_id: String,
    pub schedule_version: i64,
    pub interval_ms: i64,
    pub offset_ms: i64,
    pub anchor_utc_ms: i64,
    pub misfire_policy: MisfirePolicy,
    pub max_replay: i64,
    pub next_due_ms: i64,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapabilitySlotTarget {
    pub generation_id: String,
    pub file_id: String,
    pub display_name: String,
    pub media_type: String,
    pub byte_size: i64,
    pub sha256: String,
    pub content_disposition: String, // "auto" | "inline" | "attachment"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapabilityRecord {
    pub id: String,
    pub project_id: String,
    pub box_id: String,
    pub kind: CapabilityKind,
    pub token_hash: String,
    pub token_ciphertext: Vec<u8>,
    pub token_nonce: Vec<u8>,
    pub key_version: i64,
    pub slots: HashMap<String, CapabilitySlotTarget>,
    pub max_uses: Option<i64>,
    pub use_count: i64,
    pub expires_at: Option<i64>,
    pub revoked_at: Option<i64>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecretMeta {
    pub id: String,
    pub project_id: Option<String>,
    pub name: String,
    pub key_version: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventRecord {
    pub seq: i64,
    pub project_id: String,
    pub box_id: Option<String>,
    pub execution_id: Option<String>,
    pub attempt_id: Option<String>,
    pub actor_user_id: Option<String>,
    pub event_type: String,
    pub trace_id: Option<String>,
    pub causation_id: Option<String>,
    pub detail: serde_json::Value,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenerationWithDetails {
    pub generation: Generation,
    pub files: Vec<FileRecord>,
    pub execution: Option<Execution>,
    pub attempt: Option<Attempt>,
    pub inputs: Vec<ExecutionInput>,
}
