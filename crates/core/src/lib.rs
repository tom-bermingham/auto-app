pub mod app_contract;
pub mod calendar;
pub mod db;
pub mod engine;
pub mod error;
pub mod fs_store;
pub mod history;
pub mod model;
pub mod portable;
pub mod prune;
pub mod recovery;
pub mod telemetry;
pub mod timer;
pub mod vault;
pub mod views;

// Only instrument explicitly opted-in debug binaries used by subprocess tests.
#[inline(always)]
fn crash_point(_point: &str) {
    #[cfg(all(feature = "crash-tests", debug_assertions, unix))]
    if std::env::var("AUTO_TEST_CRASH_POINT").as_deref() == Ok(_point) {
        // SAFETY: target this process only; no pointers or shared state.
        unsafe {
            libc::kill(libc::getpid(), libc::SIGKILL);
        }
    }
}

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DurabilityMode {
    Strict,
    Balanced,
}

impl Default for DurabilityMode {
    fn default() -> Self {
        Self::Strict
    }
}

impl std::fmt::Display for DurabilityMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DurabilityMode::Strict => write!(f, "strict"),
            DurabilityMode::Balanced => write!(f, "balanced"),
        }
    }
}

impl std::str::FromStr for DurabilityMode {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "strict" => Ok(DurabilityMode::Strict),
            "balanced" => Ok(DurabilityMode::Balanced),
            other => Err(format!(
                "invalid durability mode '{}', expected 'strict' or 'balanced'",
                other
            )),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelPrice {
    /// USD per 1M input tokens
    pub input_per_million_usd: f64,
    /// USD per 1M output tokens
    pub output_per_million_usd: f64,
    /// USD per web search call
    pub search_call_usd: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoreConfig {
    pub data_dir: PathBuf,
    pub public_url: String,
    pub durability: DurabilityMode,
    pub master_key_hex: Option<String>,
    pub master_key_file: Option<PathBuf>,
    pub http_allowlist: Vec<String>,
    pub max_upload_bytes: u64,
    pub io_concurrency: usize,
    pub io_per_origin_concurrency: usize,
    pub ai_concurrency: usize,
    pub ai_per_provider_concurrency: usize,
    pub cpu_concurrency: usize,
    pub fs_concurrency: usize,
    pub per_box_queue_cap: usize,
    pub wait_deadline_ms: u64,
    pub global_trigger_watermark: usize,
    pub disk_reserve_bytes: u64,
    pub disk_reserve_pct: f64,
    pub lease_duration_ms: i64,
    pub heartbeat_interval_ms: u64,
    pub group_commit_max_batch: usize,
    pub group_commit_window_us: u64,
    pub pricing: HashMap<String, ModelPrice>,
}

impl Default for CoreConfig {
    fn default() -> Self {
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        let mut pricing = HashMap::new();
        pricing.insert(
            "gpt-4o".into(),
            ModelPrice {
                input_per_million_usd: 2.5,
                output_per_million_usd: 10.0,
                search_call_usd: 0.01,
            },
        );
        pricing.insert(
            "gpt-4o-mini".into(),
            ModelPrice {
                input_per_million_usd: 0.15,
                output_per_million_usd: 0.60,
                search_call_usd: 0.01,
            },
        );
        pricing.insert(
            "gpt-5".into(),
            ModelPrice {
                input_per_million_usd: 2.5,
                output_per_million_usd: 10.0,
                search_call_usd: 0.01,
            },
        );
        pricing.insert(
            "grok-3".into(),
            ModelPrice {
                input_per_million_usd: 3.0,
                output_per_million_usd: 15.0,
                search_call_usd: 0.025,
            },
        );
        pricing.insert(
            "grok-4".into(),
            ModelPrice {
                input_per_million_usd: 3.0,
                output_per_million_usd: 15.0,
                search_call_usd: 0.025,
            },
        );
        pricing.insert(
            "claude-sonnet-4-20250514".into(),
            ModelPrice {
                input_per_million_usd: 3.0,
                output_per_million_usd: 15.0,
                search_call_usd: 0.01,
            },
        );
        pricing.insert(
            "claude-3-5-sonnet-latest".into(),
            ModelPrice {
                input_per_million_usd: 3.0,
                output_per_million_usd: 15.0,
                search_call_usd: 0.01,
            },
        );
        pricing.insert(
            "sonar".into(),
            ModelPrice {
                input_per_million_usd: 1.0,
                output_per_million_usd: 1.0,
                search_call_usd: 0.005,
            },
        );
        pricing.insert(
            "sonar-pro".into(),
            ModelPrice {
                input_per_million_usd: 3.0,
                output_per_million_usd: 15.0,
                search_call_usd: 0.005,
            },
        );

        Self {
            data_dir: PathBuf::from("./.auto-data"),
            public_url: "http://127.0.0.1:4200".into(),
            durability: DurabilityMode::Strict,
            master_key_hex: None,
            master_key_file: None,
            http_allowlist: Vec::new(),
            max_upload_bytes: 256 * 1024 * 1024,
            io_concurrency: 32,
            io_per_origin_concurrency: 4,
            ai_concurrency: 16,
            ai_per_provider_concurrency: 6,
            cpu_concurrency: cores.saturating_sub(2).max(1),
            fs_concurrency: 8,
            per_box_queue_cap: 64,
            wait_deadline_ms: 3_600_000,
            global_trigger_watermark: 512,
            disk_reserve_bytes: 1024 * 1024 * 1024, // 1 GB
            disk_reserve_pct: 5.0,
            lease_duration_ms: 30_000,
            heartbeat_interval_ms: 10_000,
            group_commit_max_batch: 64,
            group_commit_window_us: 500,
            pricing,
        }
    }
}

impl CoreConfig {
    pub fn estimate_cost_microusd(
        &self,
        model: &str,
        tokens_in: u64,
        tokens_out: u64,
        search_calls: u64,
    ) -> u64 {
        let price = self.pricing.get(model).or_else(|| {
            self.pricing
                .iter()
                .find(|(k, _)| model.starts_with(k.as_str()))
                .map(|(_, v)| v)
        });
        let Some(p) = price else {
            return 0;
        };
        let usd = (tokens_in as f64 / 1_000_000.0) * p.input_per_million_usd
            + (tokens_out as f64 / 1_000_000.0) * p.output_per_million_usd
            + (search_calls as f64) * p.search_call_usd;
        (usd * 1_000_000.0).round() as u64
    }
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn new_ulid() -> String {
    ulid::Ulid::new().to_string()
}

pub mod assistant_mode;
pub mod moment;
pub mod predicate;
pub mod review;
