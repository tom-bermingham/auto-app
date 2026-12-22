pub mod dag;
mod effects;
mod fan_in;
pub(crate) use effects::pending as effect_pending;
pub use effects::{reconcile_effect, DispatchGuard};
pub use fan_in::{init, validate_inputs};

use crate::app_contract::*;
use crate::db::{queries, Database};
use crate::error::{CoreError, CoreResult};
use crate::fs_store::FileStore;
use crate::model::*;
use crate::telemetry::HostMetrics;
use crate::vault::{generate_capability_token, sha256_hex, SecretRedactor, Vault};
use crate::{new_ulid, now_ms, CoreConfig};
use async_trait::async_trait;
use dashmap::DashMap;
use futures::FutureExt;
use parking_lot::Mutex;
use rusqlite::{params, OptionalExtension};
use std::collections::VecDeque;
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, mpsc, Notify, Semaphore};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub enum EngineEvent {
    BoxState {
        project_id: String,
        box_id: String,
        state: u8,
        app_flags: u8,
        progress: f32,
        gen_seq: u32,
        file_count: u32,
        last_duration_us: u32,
        cost_microusd: u32,
    },
    EdgePulse {
        project_id: String,
        edge_id: String,
        kind: u8,
        intensity: f32,
    },
    StreamChunk {
        project_id: String,
        box_id: String,
        kind: u8,
        text: String,
    },
    EventAppended {
        project_id: String,
        event: EventRecord,
    },
}

/// 64 KB bounded ring buffer storing recent live stream chunks for an active attempt
/// so `0x84 FOCUS_BOX` immediately replays prior AI queries/tokens mid-run.
pub struct StreamRing {
    chunks: VecDeque<(u8, String)>,
    total_bytes: usize,
    max_bytes: usize,
}

impl StreamRing {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            chunks: VecDeque::new(),
            total_bytes: 0,
            max_bytes,
        }
    }

    pub fn push(&mut self, kind: u8, text: String) {
        let len = text.len();
        self.chunks.push_back((kind, text));
        self.total_bytes += len;
        while self.total_bytes > self.max_bytes {
            if let Some((_, old)) = self.chunks.pop_front() {
                self.total_bytes = self.total_bytes.saturating_sub(old.len());
            } else {
                break;
            }
        }
    }

    pub fn snapshot(&self) -> Vec<(u8, String)> {
        self.chunks.iter().cloned().collect()
    }
}

struct BoxActorHandle {
    notify: Arc<Notify>,
    active_cancel: Arc<Mutex<Option<(String, CancellationToken)>>>, // (execution_id, token)
}

#[derive(Debug, Clone)]
pub struct RunRequest {
    pub box_id: String,
    pub actor_user_id: Option<String>,
    pub idempotency_key: Option<String>,
    pub expected_config_rev: Option<i64>,
    pub cause: TriggerCause,
    pub form_payload: Option<serde_json::Value>,
}

/// Preconditions captured together with the Transform draft preview.
/// Every active alias must be present, including absent optional inputs.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SaveRun {
    pub expected_head: String,
    pub expected_inputs: std::collections::BTreeMap<String, Option<String>>,
    pub config: serde_json::Value,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct RunAccepted {
    pub execution_id: String,
    pub trigger_id: String,
    pub trace_id: String,
    pub queue_position: usize,
    pub deduplicated: bool,
}

pub struct Engine {
    pub config: CoreConfig,
    pub boot_id: String,
    pub db: Database,
    pub fs_store: Arc<FileStore>,
    pub vault: Vault,
    pub apps: Arc<AppRegistry>,
    pub metrics: Arc<HostMetrics>,
    pub events_tx: broadcast::Sender<EngineEvent>,
    actors: DashMap<String, BoxActorHandle>,
    stream_rings: DashMap<String, Arc<Mutex<StreamRing>>>,
    io_sem: Arc<Semaphore>,
    ai_sem: Arc<Semaphore>,
    cpu_sem: Arc<Semaphore>,
    fs_sem: Arc<Semaphore>,
    shutting_down: AtomicBool,
    gc_barrier: Arc<tokio::sync::RwLock<()>>,
    timer_wake: Arc<Notify>,
    shutdown_token: CancellationToken,
}

// Called only inside the same writer savepoint as the accepted trigger or
// review transition. Check the hash again in case the link rotated mid-upload.
fn consume_form_link(conn: &rusqlite::Connection, hash: &str, box_id: &str) -> CoreResult<()> {
    let used = conn.execute(
        "UPDATE capabilities SET use_count=use_count+1
         WHERE token_hash=?1 AND box_id=?2 AND kind='public_form' AND revoked_at IS NULL
         AND (expires_at IS NULL OR expires_at>?3) AND (max_uses IS NULL OR use_count<max_uses)
         AND EXISTS (SELECT 1 FROM boxes WHERE id=?2 AND deleted_at IS NULL AND enabled=1 AND app_id='input_form')",
        params![hash,box_id,now_ms()])?;
    if used != 1 {
        return Err(CoreError::NotFound("form link no longer available".into()));
    }
    Ok(())
}

impl Engine {
    pub fn new(
        config: CoreConfig,
        db: Database,
        fs_store: Arc<FileStore>,
        vault: Vault,
        apps: Arc<AppRegistry>,
    ) -> Arc<Self> {
        let (events_tx, _) = broadcast::channel(4096);
        let boot_id = new_ulid();
        Arc::new(Self {
            io_sem: Arc::new(Semaphore::new(config.io_concurrency.max(1))),
            ai_sem: Arc::new(Semaphore::new(config.ai_concurrency.max(1))),
            cpu_sem: Arc::new(Semaphore::new(config.cpu_concurrency.max(1))),
            fs_sem: Arc::new(Semaphore::new(config.fs_concurrency.max(1))),
            config,
            boot_id,
            db,
            fs_store,
            vault,
            apps,
            metrics: Arc::new(HostMetrics::new()),
            events_tx,
            actors: DashMap::new(),
            stream_rings: DashMap::new(),
            shutting_down: AtomicBool::new(false),
            gc_barrier: Arc::new(tokio::sync::RwLock::new(())),
            timer_wake: Arc::new(Notify::new()),
            shutdown_token: CancellationToken::new(),
        })
    }

    pub fn subscribe(&self) -> broadcast::Receiver<EngineEvent> {
        self.events_tx.subscribe()
    }

    pub fn stream_snapshot(&self, box_id: &str) -> Vec<(u8, String)> {
        self.stream_rings
            .get(box_id)
            .map(|r| r.lock().snapshot())
            .unwrap_or_default()
    }

    pub fn wake_timers(&self) {
        self.timer_wake.notify_one();
    }

    pub fn gc_barrier(&self) -> Arc<tokio::sync::RwLock<()>> {
        self.gc_barrier.clone()
    }

    pub fn is_restored_paused(&self) -> CoreResult<bool> {
        self.db.read(queries::is_restored_paused)
    }

    /// Spawn background services (timer scheduler, outbox sweeper, WAL checkpoint).
    pub fn start_background_services(self: &Arc<Self>) {
        // 1. Timer Scheduler loop
        let eng = self.clone();
        tokio::spawn(async move {
            eng.timer_loop().await;
        });

        // 2. Outbox delivery sweeper (catches any delayed/recovered outbox rows)
        let eng = self.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(2));
            loop {
                tokio::select! {
                    _ = eng.shutdown_token.cancelled() => break,
                    _ = interval.tick() => {
                        if eng.is_restored_paused().unwrap_or(true) {

                            continue;
                        }
                        // Delivery and enqueue commit together, but a crash can lose
                        // the in-memory notification after that commit.
                        {
                            match eng.db.read(|conn| {
                                let mut stmt = conn.prepare("SELECT DISTINCT e.box_id FROM executions e JOIN boxes b ON b.id=e.box_id WHERE e.state='queued' AND b.enabled=1 AND b.deleted_at IS NULL AND NOT EXISTS(SELECT 1 FROM project_state ps WHERE ps.project_id=e.project_id AND ps.paused=1)")?;
                                let ids = stmt.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
                                Ok(ids)
                            }) {
                                Ok(ids) => {
                                    for id in ids { eng.wake_box_actor(&id); }

                                }
                                Err(e) => tracing::error!("Could not recover queued executions: {e}"),
                            }
                        }
                        let _ = eng.deliver_pending_outbox().await;
                        if let Err(e) = eng.sweep_waiting_inputs().await {
                            tracing::error!("Could not reevaluate waiting inputs: {e}");
                        }
                    }
                }
            }
        });

        // 3. WAL checkpoint loop
        let eng = self.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(60));
            loop {
                tokio::select! {
                    _ = eng.shutdown_token.cancelled() => break,
                    _ = interval.tick() => {
                        // Retain history until explicit pruning.
                        let _ = eng.db.checkpoint_wal().await;
                    }
                }
            }
        });
    }

    pub async fn shutdown(&self, grace: Duration) {
        self.shutting_down.store(true, Ordering::SeqCst);
        self.shutdown_token.cancel();

        // Cancel active workers after brief grace wait
        let deadline = Instant::now() + grace;
        while self.metrics.active_workers.load(Ordering::Relaxed) > 0 && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        for entry in self.actors.iter() {
            if let Some((_, tok)) = entry.active_cancel.lock().as_ref() {
                tok.cancel();
            }
        }
        let _ = self.db.checkpoint_wal().await;
        self.db.shutdown();
    }

    /// Accept a manual (or public form) run durably and wake the box's coordinator actor.
    pub async fn run_box(self: &Arc<Self>, req: RunRequest) -> CoreResult<RunAccepted> {
        self.run_box_with_form_link(req, None).await
    }

    pub async fn run_box_with_form_link(
        self: &Arc<Self>,
        req: RunRequest,
        token_hash: Option<String>,
    ) -> CoreResult<RunAccepted> {
        self.admit(req, token_hash, None).await
    }

    /// Save local Transform settings and admit against the exact previewed inputs.
    /// Any admission error also rolls back the edit, revision and audit entry.
    pub async fn save_and_run(
        self: &Arc<Self>,
        req: RunRequest,
        edit: SaveRun,
    ) -> CoreResult<RunAccepted> {
        if !matches!(req.cause, TriggerCause::Manual)
            || req.expected_config_rev.is_none()
            || req
                .idempotency_key
                .as_deref()
                .unwrap_or("")
                .trim()
                .is_empty()
            || req.form_payload.is_some()
        {
            return Err(CoreError::Validation(
                "Save & run requires a manual request, config revision and idempotency key".into(),
            ));
        }
        self.admit(req, None, Some(edit)).await
    }

    async fn admit(
        self: &Arc<Self>,
        req: RunRequest,
        token_hash: Option<String>,
        edit: Option<SaveRun>,
    ) -> CoreResult<RunAccepted> {
        let t0 = Instant::now();
        if self.shutting_down.load(Ordering::Relaxed) {
            return Err(CoreError::Conflict("server is shutting down".into()));
        }
        if self.is_restored_paused()? {
            return Err(CoreError::RestoredPaused);
        }
        self.fs_store
            .check_disk_headroom(self.config.disk_reserve_bytes, self.config.disk_reserve_pct)?;

        let apps = self.apps.clone();
        let per_box_cap = self.config.per_box_queue_cap as i64;
        let global_cap = self.config.global_trigger_watermark as i64;
        let fingerprint = sha256_hex(&serde_json::to_vec(&(
            &req.actor_user_id,
            req.cause,
            &req.form_payload,
            req.expected_config_rev,
        ))?);
        let fingerprint = match &edit {
            Some(change) => {
                sha256_hex(&serde_json::to_vec(&("save_and_run", fingerprint, change))?)
            }
            None => fingerprint,
        };
        let keys = self
            .db
            .read(|c| fan_in::manual_keys(c, &self.fs_store, &req.box_id))?;
        let req_clone = req.clone();
        let store = self.fs_store.clone();

        let (accepted, project_id, event_opt, app_id, box_id_ret) = self
            .db
            .write(move |conn| {
                let mut b = queries::get_box(conn, &req_clone.box_id)?
                    .ok_or_else(|| CoreError::NotFound(format!("box '{}'", req_clone.box_id)))?;
                if let Some(hash) = token_hash {
                    consume_form_link(conn,&hash,&b.id)?;
                    if !queries::incoming_data_edges(conn,&b.id)?.is_empty() {
                        return Err(CoreError::Conflict("form now requires review".into()));
                    }
                }
                // Scoped idempotency check
                if let Some(ref ikey) = req_clone.idempotency_key {
                    let existing: Option<(String, String, String)> = conn
                        .query_row(
                            "SELECT e.id, e.trigger_id, e.trace_id
                             FROM executions e
                             JOIN triggers t ON t.id = e.trigger_id
                             WHERE t.box_id = ?1 AND t.idempotency_key = ?2
                             LIMIT 1",
                            params![b.id, ikey],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                        )
                        .optional()?;
                    if let Some((eid, tid, trace)) = existing {
                        let prior = conn.query_row(
                            "SELECT fingerprint FROM run_keys WHERE trigger_id=?1",
                            [&tid], |r| r.get::<_, String>(0),
                        ).optional()?;
                        if prior.is_some_and(|f| f != fingerprint) {
                            return Err(CoreError::Conflict("idempotency_conflict".into()));
                        }

                        return Ok((
                            RunAccepted {
                                execution_id: eid,
                                trigger_id: tid,
                                trace_id: trace,
                                queue_position: 0,
                                deduplicated: true,
                            },
                            b.project_id,
                            None,
                            b.app_id,
                            b.id,
                        ));
                    }
                }

                if !b.enabled {
                    return Err(CoreError::Validation(format!(
                        "box '{}' is disabled",
                        b.name
                    )));
                }
                if let Some(exp) = req_clone.expected_config_rev {
                    if b.config_rev != exp {
                        return Err(CoreError::Conflict(format!(
                            "box config revision mismatch: expected {}, actual {}",
                            exp, b.config_rev
                        )));
                    }
                }

                fan_in::check_active(conn,&b.project_id)?; // Queue & global watermarks
                let box_queued: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM executions WHERE box_id = ?1 AND state IN ('queued', 'running','waiting_human','waiting_inputs')",
                    params![b.id],
                    |r| r.get(0),
                )?;
                if box_queued >= per_box_cap {
                    return Err(CoreError::QueueFull(format!(
                        "box '{}' queue limit ({}) reached",
                        b.name, per_box_cap
                    )));
                }
                let global_queued: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM executions WHERE state IN ('queued', 'running','waiting_human','waiting_inputs')",
                    [],
                    |r| r.get(0),
                )?;
                if global_queued >= global_cap {
                    return Err(CoreError::QueueFull(format!(
                        "host global trigger watermark ({}) reached",
                        global_cap
                    )));
                }

                if let Some(change) = &edit {
                    if b.app_id != "transform_data" || !change.config.is_object() {
                        return Err(CoreError::Validation("Save & run expects a Transform configuration".into()));
                    }
                    let head: String = conn.query_row(
                        "SELECT head FROM history_branches WHERE project_id=?1 AND name='main'",
                        [&b.project_id], |r| r.get(0),
                    )?;
                    if head != change.expected_head {
                        return Err(CoreError::Conflict("stale_head".into()));
                    }
                    if b.config["inputs"] != change.config["inputs"] || b.config["matching"] != change.config["matching"] {
                        return Err(CoreError::Validation("Edit input policies separately before preview".into()));
                    }
                    let mut inputs = std::collections::BTreeMap::new();
                    for edge in queries::incoming_data_edges(conn, &b.id)? {
                        let generation = queries::get_box(conn, &edge.source_box_id)?
                            .and_then(|source| source.current_generation_id);
                        inputs.insert(edge.alias, generation);
                    }
                    if inputs != change.expected_inputs {
                        return Err(CoreError::Conflict("stale_inputs".into()));
                    }
                }
                let app = apps
                    .get(&b.app_id)
                    .ok_or_else(|| CoreError::Internal(format!("unknown app '{}'", b.app_id)))?;
                app.validate_config(edit.as_ref().map_or(&b.config, |change| &change.config))
                    .map_err(|e| CoreError::Validation(e.to_string()))?;

                // Pin current committed upstream inputs from all enabled incoming data edges
                let in_edges = queries::incoming_data_edges(conn, &b.id)?;
                let data_port_required = app
                    .ports()
                    .inputs
                    .iter()
                    .any(|p| p.kind == EdgeKind::Data && p.required);
                if data_port_required && in_edges.is_empty() {
                    return Err(CoreError::Validation(format!(
                        "box '{}' requires at least one connected data input edge",
                        b.name
                    )));
                }

                let mut pinned_inputs: Vec<(String, String, String, String, String, i64)> =
                    Vec::new(); // (edge_id, edge_alias, port_alias, gen_id, file_id, ordinal)
                let mut missing_sources = Vec::new();
                let mut ord: i64 = 0;

                let mut chosen = None;
                for edge in &in_edges {
                    let before = ord;
                    let src_box = queries::get_box(conn, &edge.source_box_id)?;
                    let Some(src_box) = src_box else {
                        if fan_in::required(&b.config, edge) {
                            missing_sources.push(edge.alias.clone());
                        }
                        continue;
                    };
                    let Some(src_gen_id) = src_box.current_generation_id else {
                        if fan_in::required(&b.config, edge) {
                            missing_sources.push(src_box.name.clone());
                        }
                        continue;
                    };
                    let gen_rec = queries::get_generation(conn, &src_gen_id)?;
                    if gen_rec.as_ref().map(|g| g.lifecycle.as_str()) != Some("committed") {
                        if fan_in::required(&b.config, edge) {
                            missing_sources.push(src_box.name.clone());
                        }
                        continue;
                    }
                    fan_in::check_key(&b, edge, &src_gen_id, &keys, &mut chosen)?;
                    let files = queries::list_generation_files(conn, &src_gen_id)?;
                    for f in files {
                        if dag::file_matches_edge_filter(
                            &f,
                            edge.filename_filter.as_deref(),
                            edge.media_type_filter.as_deref(),
                        ) {
                            pinned_inputs.push((
                                edge.id.clone(),
                                edge.alias.clone(),
                                edge.dest_port.clone(),
                                src_gen_id.clone(),
                                f.id.clone(),
                                ord,
                            ));
                            ord += 1;
                        }
                    }
                    if ((ord - before) as u64) < fan_in::minimum(&b.config, edge) {
                        return Err(CoreError::Validation(format!("input_empty: {}", edge.alias)));
                    }
                }

                if !missing_sources.is_empty() {
                    return Err(CoreError::Validation(format!(
                        "Run {} first. This needs what comes out of it.",
                        missing_sources.join(" and ")
                    )));
                }

                // Manual matching keys were pre-read against the old config ID.
                // Keep that exact ID through validation, then pin the new revision.
                if let Some(change) = edit {
                    b = queries::update_box_config(
                        conn, &b.id, req_clone.expected_config_rev, &change.config, None, None, None,
                    )?.0;
                    queries::append_event(
                        conn, &b.project_id, Some(&b.id), None, None,
                        req_clone.actor_user_id.as_deref(), "box.saved", None, None,
                        &serde_json::json!({"config_rev": b.config_rev, "cause": "save_and_run"}),
                    )?;
                }

                let now = now_ms();
                let trigger_id = new_ulid();
                let exec_id = new_ulid();
                let trace_id = new_ulid();
                let payload_str = req_clone
                    .form_payload
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?;

                conn.execute(
                    "INSERT INTO triggers (id, project_id, box_id, cause, idempotency_key, trace_id, payload_json, state, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'accepted', ?8)",
                    params![
                        trigger_id,
                        b.project_id,
                        b.id,
                        req_clone.cause.as_str(),
                        req_clone.idempotency_key,
                        trace_id,
                        payload_str,
                        now
                    ],
                )?;

                conn.execute(
                    "INSERT INTO executions (id, project_id, box_id, trigger_id, config_version_id, state, trace_id, queued_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'queued', ?6, ?7)",
                    params![
                        exec_id,
                        b.project_id,
                        b.id,
                        trigger_id,
                        b.current_config_id,
                        trace_id,
                        now
                    ],
                )?;

                fan_in::snapshot_assets(conn,&b,&exec_id)?;
                if let Some(payload)=&req_clone.form_payload {
                    if b.app_id=="input_form" {fan_in::pin_uploads(conn,&store,&b.id,payload)?;}
                }
                if req_clone.idempotency_key.is_some() {
                    conn.execute("INSERT INTO run_keys VALUES (?1,?2)", params![trigger_id, fingerprint])?;
                }
                let mut pinned_gens = std::collections::HashSet::new();
                for (eid, ealias, palias, gid, fid, o) in &pinned_inputs {
                    conn.execute(
                        "INSERT INTO execution_inputs (execution_id, edge_id, edge_alias, port_alias, source_generation_id, file_id, ordinal)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                        params![exec_id, eid, ealias, palias, gid, fid, o],
                    )?;
                    if pinned_gens.insert(gid.clone()) {
                        conn.execute(
                            "INSERT OR IGNORE INTO file_pins (generation_id, holder_kind, holder_id, created_at)
                             VALUES (?1, 'execution', ?2, ?3)",
                            params![gid, exec_id, now],
                        )?;
                    }
                }

                let seq = queries::append_event(
                    conn,
                    &b.project_id,
                    Some(&b.id),
                    Some(&exec_id),
                    None,
                    req_clone.actor_user_id.as_deref(),
                    "run.requested",
                    Some(&trace_id),
                    None,
                    &serde_json::json!({ "cause": req_clone.cause.as_str(), "input_files": pinned_inputs.len() }),
                )?;

                let ev = EventRecord {
                    seq,
                    project_id: b.project_id.clone(),
                    box_id: Some(b.id.clone()),
                    execution_id: Some(exec_id.clone()),
                    attempt_id: None,
                    actor_user_id: req_clone.actor_user_id,
                    event_type: "run.requested".into(),
                    trace_id: Some(trace_id.clone()),
                    causation_id: None,
                    detail: serde_json::json!({ "cause": req_clone.cause.as_str() }),
                    created_at_ms: now,
                };

                Ok((
                    RunAccepted {
                        execution_id: exec_id,
                        trigger_id,
                        trace_id,
                        queue_position: box_queued as usize,
                        deduplicated: false,
                    },
                    b.project_id,
                    Some(ev),
                    b.app_id,
                    b.id,
                ))
            })
            .await?;

        self.metrics
            .run_ack_us
            .record(t0.elapsed().as_micros() as u64);

        if let Some(ev) = event_opt {
            self.metrics.queued_triggers.fetch_add(1, Ordering::Relaxed);
            let _ = self.events_tx.send(EngineEvent::EventAppended {
                project_id: project_id.clone(),
                event: ev,
            });
            let _ = self.events_tx.send(EngineEvent::BoxState {
                project_id,
                box_id: box_id_ret.clone(),
                state: ExecutionState::Queued.to_wire_u8(),
                app_flags: app_id_to_kind_u8(&app_id),
                progress: 0.0,
                gen_seq: 0,
                file_count: 0,
                last_duration_us: 0,
                cost_microusd: 0,
            });
            self.wake_box_actor(&box_id_ret);
        }

        Ok(accepted)
    }

    /// Retry a prior execution using its exact retained inputs and config version.
    /// Fails with `CoreError::PayloadPurged` if any referenced input generation was GC'd.
    pub async fn retry_exact_inputs(
        self: &Arc<Self>,
        prior_execution_id: &str,
        actor_user_id: Option<String>,
    ) -> CoreResult<RunAccepted> {
        if self.is_restored_paused()? {
            return Err(CoreError::RestoredPaused);
        }
        let prior_id = prior_execution_id.to_string();
        let box_cap = self.config.per_box_queue_cap as i64;
        let host_cap = self.config.global_trigger_watermark as i64;
        let store = self.fs_store.clone();
        let (accepted, box_id, project_id) = self
            .db
            .write(move |conn| {
                let prior = queries::get_execution(conn, &prior_id)?
                    .ok_or_else(|| CoreError::NotFound(format!("execution '{prior_id}'")))?;
                if !prior.state.is_terminal() {
                    return Err(CoreError::Conflict("Cannot retry active work".into()));
                }
                if !queries::get_box(conn, &prior.box_id)?.is_some_and(|b| b.enabled) {
                    return Err(CoreError::Conflict("box is disabled or deleted".into()));
                }
                if conn.query_row("SELECT EXISTS(SELECT 1 FROM external_effects WHERE execution_id=?1)",[&prior_id],|r|r.get::<_,bool>(0))? {
                    return Err(CoreError::Conflict("External operation already attempted. Inspect its receipt and explicitly request a new operation.".into()));
                }
                let (local, host): (i64, i64) = conn.query_row(
                    "SELECT COUNT(*) FILTER (WHERE box_id=?1), COUNT(*) FROM executions
                     WHERE state IN ('queued','running','waiting_inputs','waiting_human')",
                     [&prior.box_id], |r| Ok((r.get(0)?, r.get(1)?))
                )?;
                if local >= box_cap || host >= host_cap {
                    return Err(CoreError::QueueFull("retry queue saturated".into()));
                }
                let prior_inputs = queries::list_execution_inputs(conn, &prior_id)?;
                fan_in::check_active(conn, &prior.project_id)?;
                let prior_trigger = queries::get_trigger(conn, &prior.trigger_id)?;

                // Verify every pinned generation is still committed on disk
                for inp in &prior_inputs {
                    let g = queries::get_generation(conn, &inp.source_generation_id)?;
                    if g.as_ref().map(|x| x.lifecycle.as_str()) != Some("committed")
                        || !queries::get_file_record(conn,&inp.file_id)?
                            .is_some_and(|f| store.resolve_rel(&f.rel_path).is_file()) {
                        return Err(CoreError::PayloadPurged(format!(
                            "input generation '{}' has expired and cannot be retried",
                            inp.source_generation_id
                        )));
                    }
                }

                let now = now_ms();
                let trigger_id = new_ulid();
                let exec_id = new_ulid();
                let trace_id = new_ulid();
                let payload_str = prior_trigger
                    .and_then(|t| t.payload_json)
                    .map(|v| serde_json::to_string(&v))
                    .transpose()?;

                conn.execute(
                    "INSERT INTO triggers (id, project_id, box_id, cause, trace_id, causation_id, payload_json, state, created_at)
                     VALUES (?1, ?2, ?3, 'manual', ?4, ?5, ?6, 'accepted', ?7)",
                    params![trigger_id, prior.project_id, prior.box_id, trace_id, prior.id, payload_str, now],
                )?;
                conn.execute(
                    "INSERT INTO executions (id, project_id, box_id, trigger_id, config_version_id, state, trace_id, causation_id, queued_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'queued', ?6, ?7, ?8)",
                    params![
                        exec_id,
                        prior.project_id,
                        prior.box_id,
                        trigger_id,
                        prior.config_version_id,
                        trace_id,
                        prior.id,
                        now
                    ],
                )?;

                conn.execute("INSERT INTO asset_snapshots SELECT ?1,generation_id,drafts_json FROM asset_snapshots WHERE owner=?2",params![exec_id, prior.id])?;
                let mut pinned = std::collections::HashSet::new();
                for inp in &prior_inputs {
                    conn.execute(
                        "INSERT INTO execution_inputs (execution_id, edge_id, edge_alias, port_alias, source_generation_id, file_id, ordinal)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                        params![
                            exec_id,
                            inp.edge_id,
                            inp.edge_alias,
                            inp.port_alias,
                            inp.source_generation_id,
                            inp.file_id,
                            inp.ordinal
                        ],
                    )?;
                    if pinned.insert(inp.source_generation_id.clone()) {
                        conn.execute(
                            "INSERT OR IGNORE INTO file_pins (generation_id, holder_kind, holder_id, created_at)
                             VALUES (?1, 'execution', ?2, ?3)",
                            params![inp.source_generation_id, exec_id, now],
                        )?;
                    }
                }

                queries::append_event(
                    conn,
                    &prior.project_id,
                    Some(&prior.box_id),
                    Some(&exec_id),
                    None,
                    actor_user_id.as_deref(),
                    "execution.retried_exact",
                    Some(&trace_id),
                    Some(&prior.id),
                    &serde_json::json!({ "prior_execution_id": prior.id }),
                )?;

                Ok((
                    RunAccepted {
                        execution_id: exec_id,
                        trigger_id,
                        trace_id,
                        queue_position: 0,
                        deduplicated: false,
                    },
                    prior.box_id,
                    prior.project_id,
                ))
            })
            .await?;

        let _ = project_id;
        self.wake_box_actor(&box_id);
        Ok(accepted)
    }

    /// Durable cancellation + monotonic fence increment + immediate worker abort signal.
    pub async fn cancel_execution(
        self: &Arc<Self>,
        execution_id: &str,
        actor_user_id: Option<String>,
    ) -> CoreResult<String> {
        self.cancel_inner(execution_id, actor_user_id, None).await
    }

    pub async fn reject_public_review(
        self: &Arc<Self>,
        execution_id: &str,
        token_hash: String,
    ) -> CoreResult<String> {
        if self.is_restored_paused()? {
            return Err(CoreError::RestoredPaused);
        }
        self.cancel_inner(execution_id, None, Some(token_hash))
            .await
    }

    async fn cancel_inner(
        self: &Arc<Self>,
        execution_id: &str,
        actor_user_id: Option<String>,
        review_token: Option<String>,
    ) -> CoreResult<String> {
        let eid = execution_id.to_string();
        let (box_id, project_id, outcome) = self
            .db
            .write(move |conn| {
                let ex = queries::get_execution(conn, &eid)?
                    .ok_or_else(|| CoreError::NotFound(format!("execution '{eid}'")))?;
                if let Some(hash) = review_token {
                    fan_in::check_active(conn,&ex.project_id)?; if ex.state != ExecutionState::WaitingHuman {
                        return Err(CoreError::Conflict("review no longer pending".into()));
                    }
                    consume_form_link(conn, &hash, &ex.box_id)?;
                }
                if ex.state == ExecutionState::Succeeded {
                    return Ok((ex.box_id, ex.project_id, "already_completed".to_string()));
                }
                if ex.state.is_terminal() {
                    return Ok((ex.box_id, ex.project_id, ex.state.as_str().to_string()));
                }
                let now = now_ms();
                // Only the running execution owns the box fence. Cancelling a
                // queued sibling must not invalidate an unrelated in-flight commit.
                if ex.state == ExecutionState::Running {
                    conn.execute(
                        "UPDATE boxes SET fence = fence + 1 WHERE id = ?1",
                        params![ex.box_id],
                    )?;
                }
                conn.execute("UPDATE triggers SET state='cancelled' WHERE id=?1",[&ex.trigger_id])?;
                conn.execute(
                    "UPDATE executions SET state = 'cancelled', finished_at = ?1, error_code = CASE WHEN EXISTS(SELECT 1 FROM external_effects WHERE execution_id=?2 AND state='intent') THEN 'outcome_uncertain' ELSE 'cancelled' END WHERE id = ?2",
                    params![now, ex.id],
                )?;
                conn.execute(
                    "UPDATE attempts SET state = 'cancelled', finished_at = ?1 WHERE execution_id = ?2 AND state = 'running'",
                    params![now, ex.id],
                )?;
                conn.execute(
                    "DELETE FROM file_pins WHERE holder_kind = 'execution' AND holder_id = ?1",
                    params![ex.id],
                )?;
                queries::append_event(
                    conn,
                    &ex.project_id,
                    Some(&ex.box_id),
                    Some(&ex.id),
                    None,
                    actor_user_id.as_deref(),
                    "execution.cancelled",
                    Some(&ex.trace_id),
                    None,
                    &serde_json::json!({}),
                )?;
                Ok((ex.box_id, ex.project_id, "cancelled".to_string()))
            })
            .await?;

        if outcome == "cancelled" {
            if let Some(actor) = self.actors.get(&box_id) {
                if let Some((active_eid, tok)) = actor.active_cancel.lock().as_ref() {
                    if active_eid == execution_id {
                        tok.cancel();
                    }
                }
            }
            let _ = self.events_tx.send(EngineEvent::BoxState {
                project_id,
                box_id: box_id.clone(),
                state: ExecutionState::Cancelled.to_wire_u8(),
                app_flags: 0,
                progress: 0.0,
                gen_seq: 0,
                file_count: 0,
                last_duration_us: 0,
                cost_microusd: 0,
            });
            self.wake_box_actor(&box_id);
        }

        Ok(outcome)
    }

    /// Submit a human-in-the-loop (`waiting_human`) `input_form` execution.
    pub async fn submit_hitl_execution(
        self: &Arc<Self>,
        execution_id: &str,
        form_payload: serde_json::Value,
        actor_user_id: Option<String>,
    ) -> CoreResult<()> {
        self.submit_hitl_with_form_link(execution_id, form_payload, actor_user_id, None)
            .await
    }

    pub async fn submit_hitl_with_form_link(
        self: &Arc<Self>,
        execution_id: &str,
        form_payload: serde_json::Value,
        actor_user_id: Option<String>,
        token_hash: Option<String>,
    ) -> CoreResult<()> {
        if self.is_restored_paused()? {
            return Err(CoreError::RestoredPaused);
        }
        let eid = execution_id.to_string();
        let payload_str = serde_json::to_string(&form_payload)?;
        let store = self.fs_store.clone();
        let box_id = self
            .db
            .write(move |conn| {
                let ex = queries::get_execution(conn, &eid)?
                    .ok_or_else(|| CoreError::NotFound(format!("execution '{eid}'")))?;
                if let Some(ref hash) = token_hash {
                    consume_form_link(conn, hash, &ex.box_id)?;
                }
                fan_in::check_active(conn, &ex.project_id)?;
                fan_in::pin_uploads(conn, &store, &ex.box_id, &form_payload)?;
                if ex.state != ExecutionState::WaitingHuman {
                    return Err(CoreError::Conflict(format!(
                        "execution '{}' is in state '{}', expected 'waiting_human'",
                        eid,
                        ex.state.as_str()
                    )));
                }
                if crate::review::decide(
                    conn,
                    &ex,
                    actor_user_id.as_deref(),
                    token_hash.as_deref(),
                    &form_payload,
                )? {
                    return Ok(ex.box_id);
                }
                conn.execute(
                    "UPDATE triggers SET payload_json = ?1 WHERE id = ?2",
                    params![payload_str, ex.trigger_id],
                )?;
                conn.execute(
                    "UPDATE executions SET state = 'queued' WHERE id = ?1",
                    params![eid],
                )?;
                queries::append_event(
                    conn,
                    &ex.project_id,
                    Some(&ex.box_id),
                    Some(&ex.id),
                    None,
                    actor_user_id.as_deref(),
                    "hitl.submitted",
                    Some(&ex.trace_id),
                    None,
                    &serde_json::json!({}),
                )?;
                Ok(ex.box_id)
            })
            .await?;

        self.wake_box_actor(&box_id);
        Ok(())
    }

    /// Wake or lazily spawn the supervised coordinator actor for a box.
    pub fn wake_box_actor(self: &Arc<Self>, box_id: &str) {
        use dashmap::mapref::entry::Entry;
        let slot = match self.actors.entry(box_id.to_string()) {
            Entry::Occupied(handle) => {
                handle.get().notify.notify_one();
                return;
            }
            Entry::Vacant(slot) => slot,
        };
        let notify = Arc::new(Notify::new());
        let active_cancel = Arc::new(Mutex::new(None));
        let handle = BoxActorHandle {
            notify: notify.clone(),
            active_cancel: active_cancel.clone(),
        };
        drop(slot.insert(handle));
        let eng = self.clone();
        let bid = box_id.to_string();
        tokio::spawn(async move {
            eng.box_coordinator_loop(bid, notify, active_cancel).await;
        });
    }

    async fn box_coordinator_loop(
        self: Arc<Self>,
        box_id: String,
        notify: Arc<Notify>,
        active_cancel: Arc<Mutex<Option<(String, CancellationToken)>>>,
    ) {
        loop {
            if self.shutdown_token.is_cancelled() {
                break;
            }
            // Pull next queued execution for this box (FIFO order)
            let next_exec: Option<Execution> = self
                .db
                .read(|conn| {
                    let row = conn
                        .query_row(
                            "SELECT id FROM executions WHERE box_id = ?1 AND state = 'queued' AND EXISTS(SELECT 1 FROM boxes WHERE id=?1 AND enabled=1 AND deleted_at IS NULL) AND NOT EXISTS (SELECT 1 FROM project_state s WHERE s.project_id=executions.project_id AND s.paused=1) ORDER BY queued_at ASC, rowid ASC LIMIT 1",
                            params![box_id],
                            |r| r.get::<_, String>(0),
                        )
                        .optional()?;
                    match row {
                        Some(id) => queries::get_execution(conn, &id),
                        None => Ok(None),
                    }
                })
                .unwrap_or(None);

            let Some(exec) = next_exec else {
                // Wait for next trigger or periodic idle wakeup
                tokio::select! {
                    _ = self.shutdown_token.cancelled() => break,
                    _ = notify.notified() => continue,
                    _ = tokio::time::sleep(Duration::from_secs(30)) => {
                        // Still idle: continue listening
                    }
                }
                continue;
            };

            // Register before claiming work and retain the token across backoff.
            // A cancellation before registration is caught by the SQL claim guard.
            let cancel = CancellationToken::new();
            *active_cancel.lock() = Some((exec.id.clone(), cancel.clone()));
            self.run_single_execution(exec, cancel).await;
            *active_cancel.lock() = None;
            self.stream_rings.remove(&box_id);
        }
    }

    async fn run_single_execution(
        self: &Arc<Self>,
        exec: Execution,
        cancel_tok: CancellationToken,
    ) {
        let Some(box_node) = self
            .db
            .read(|c| queries::get_box(c, &exec.box_id))
            .ok()
            .flatten()
        else {
            return;
        };
        let Some(app) = self.apps.get(&box_node.app_id) else {
            return;
        };

        // Check if this is a HITL `input_form` waiting for human submission:
        // If box is `input_form`, has incoming data edges, and trigger has no form payload yet -> transition to `waiting_human`!
        let trigger = match self.db.read(|c| queries::get_trigger(c, &exec.trigger_id)) {
            Ok(Some(t)) => t,
            _ => return,
        };
        if box_node.app_id == "input_form" {
            let has_in_data = self
                .db
                .read(|c| {
                    Ok(c.query_row(
                        "SELECT EXISTS(SELECT 1 FROM execution_inputs WHERE execution_id=?1)
                 OR EXISTS(SELECT 1 FROM delivery_plan WHERE execution_id=?1 AND edges_json!='[]')",
                        [&exec.id],
                        |r| r.get::<_, bool>(0),
                    )?)
                })
                .unwrap_or(true);
            // Manual payloads and retries cannot create an approval.
            let requires_review = self
                .db
                .read(|c| {
                    Ok(queries::get_config_version(c, &exec.config_version_id)?["review"] == true)
                })
                .unwrap_or(true);
            let has_submission = if requires_review {
                self.db.read(|c| Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM review_decisions WHERE execution_id=? AND decision='approve')",[&exec.id],|r|r.get(0))?)).unwrap_or(false)
            } else {
                trigger
                    .payload_json
                    .as_ref()
                    .is_some_and(|v| v.get("values").is_some())
            };
            if (requires_review || has_in_data) && !has_submission {
                let eid = exec.id.clone();
                let pid = exec.project_id.clone();
                let bid = exec.box_id.clone();
                let trace = exec.trace_id.clone();
                let _ = self
                    .db
                    .write(move |conn| {
                        conn.execute(
                            "UPDATE executions SET state = 'waiting_human' WHERE id = ?1 AND state = 'queued'",
                            params![eid],
                        )?;
                        crate::review::prepare(conn,&eid)?;
                        queries::append_event(
                            conn,
                            &pid,
                            Some(&bid),
                            Some(&eid),
                            None,
                            None,
                            "hitl.waiting",
                            Some(&trace),
                            None,
                            &serde_json::json!({}),
                        )?;
                        Ok(())
                    })
                    .await;
                let _ = self.events_tx.send(EngineEvent::BoxState {
                    project_id: exec.project_id.clone(),
                    box_id: exec.box_id.clone(),
                    state: ExecutionState::WaitingHuman.to_wire_u8(),
                    app_flags: app_id_to_kind_u8(&box_node.app_id) | 0x40,
                    progress: 0.0,
                    gen_seq: 0,
                    file_count: 0,
                    last_duration_us: 0,
                    cost_microusd: 0,
                });
                return;
            }
        }

        let resources = match app.resource_class() {
            ResourceClass::Io => Some(&self.io_sem),
            ResourceClass::Ai => Some(&self.ai_sem),
            ResourceClass::Cpu => Some(&self.cpu_sem),
            ResourceClass::Fs => Some(&self.fs_sem),
            ResourceClass::Signal => None,
        };

        let mut attempt_no: i64 = self
            .db
            .read(|c| {
                Ok(c.query_row(
                    "SELECT COALESCE(MAX(attempt_no), 0) FROM attempts WHERE execution_id = ?1",
                    params![exec.id],
                    |r| r.get::<_, i64>(0),
                )?)
            })
            .unwrap_or(0);

        let max_attempts: i64 = 3;

        loop {
            let permit = match resources {
                Some(pool) => tokio::select! {
                    _ = cancel_tok.cancelled() => return,
                    acquired = pool.acquire() => acquired.ok(),
                },
                None => None,
            };
            attempt_no += 1;
            let attempt_id = new_ulid();
            let boot_id = self.boot_id.clone();

            let eid = exec.id.clone();
            let bid = exec.box_id.clone();
            let pid = exec.project_id.clone();
            let trace_id = exec.trace_id.clone();
            let aid_clone = attempt_id.clone();

            // Step 7: Atomically claim fence, clear `current_generation_id`, mark running
            let claim_res = self
                .db
                .write(move |conn| {
                    fan_in::check_active(conn, &pid)?;
                    let cur_state: Option<String> = conn
                        .query_row(
                            "SELECT state FROM executions WHERE id = ?1",
                            params![eid],
                            |r| r.get(0),
                        )
                        .optional()?;
                    if cur_state.as_deref() != Some("queued") {
                        return Err(CoreError::Conflict("execution no longer queued".into()));
                    }
                    let now = now_ms();
                    conn.execute(
                        "UPDATE boxes SET fence = fence + 1, current_generation_id = NULL WHERE id = ?1",
                        params![bid],
                    )?;
                    let fence: i64 = conn.query_row(
                        "SELECT fence FROM boxes WHERE id = ?1",
                        params![bid],
                        |r| r.get(0),
                    )?;
                    conn.execute(
                        "UPDATE executions SET state = 'running', started_at = COALESCE(started_at, ?1) WHERE id = ?2",
                        params![now, eid],
                    )?;
                    conn.execute(
                        "INSERT INTO attempts (id, execution_id, attempt_no, boot_id, fence, lease_expires_at, started_at, state)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'running')",
                        params![aid_clone, eid, attempt_no, boot_id, fence, 0, now],
                    )?;
                    queries::append_event(
                        conn,
                        &pid,
                        Some(&bid),
                        Some(&eid),
                        Some(&aid_clone),
                        None,
                        "attempt.started",
                        Some(&trace_id),
                        None,
                        &serde_json::json!({ "attempt_no": attempt_no, "fence": fence }),
                    )?;
                    Ok(fence)
                })
                .await;

            let fence = match claim_res {
                Ok(f) => f,
                Err(_) => return,
            };

            let dispatch_lag_us = (now_ms() - exec.queued_at).max(0) as u64 * 1000;
            self.metrics.dispatch_us.record(dispatch_lag_us);
            self.metrics.active_workers.fetch_add(1, Ordering::Relaxed);
            self.metrics
                .executions_total
                .fetch_add(1, Ordering::Relaxed);

            // Reset 64 KB active stream ring buffer for this box
            let ring = Arc::new(Mutex::new(StreamRing::new(64 * 1024)));
            self.stream_rings.insert(exec.box_id.clone(), ring.clone());

            let _ = self.events_tx.send(EngineEvent::BoxState {
                project_id: exec.project_id.clone(),
                box_id: exec.box_id.clone(),
                state: ExecutionState::Running.to_wire_u8(),
                app_flags: app_id_to_kind_u8(&box_node.app_id),
                progress: -1.0, // indeterminate scanline until progress reported
                gen_seq: 0,
                file_count: 0,
                last_duration_us: 0,
                cost_microusd: 0,
            });

            // Live stream forwarder task -> ring buffer + WS broadcast
            let (stream_tx, mut stream_rx) = mpsc::channel::<StreamEvent>(256);
            let st_events = self.events_tx.clone();
            let st_pid = exec.project_id.clone();
            let st_bid = exec.box_id.clone();
            let st_app_flags = app_id_to_kind_u8(&box_node.app_id);
            let st_ring = ring.clone();
            let stream_task = tokio::spawn(async move {
                while let Some(ev) = stream_rx.recv().await {
                    if let Some(p) = ev.progress {
                        let _ = st_events.send(EngineEvent::BoxState {
                            project_id: st_pid.clone(),
                            box_id: st_bid.clone(),
                            state: ExecutionState::Running.to_wire_u8(),
                            app_flags: st_app_flags,
                            progress: p,
                            gen_seq: 0,
                            file_count: 0,
                            last_duration_us: 0,
                            cost_microusd: 0,
                        });
                    }
                    if !ev.text.is_empty() {
                        st_ring.lock().push(ev.kind as u8, ev.text.clone());
                        let _ = st_events.send(EngineEvent::StreamChunk {
                            project_id: st_pid.clone(),
                            box_id: st_bid.clone(),
                            kind: ev.kind as u8,
                            text: ev.text,
                        });
                    }
                }
            });

            // Load pinned config, inputs, previous generation files, and asset_drafts
            let t_start = Instant::now();
            let exec_res = self
                .execute_attempt_inner(
                    &exec,
                    &box_node,
                    &attempt_id,
                    &trigger,
                    app.clone(),
                    stream_tx,
                    cancel_tok.clone(),
                )
                .await;
            let duration_us = t_start.elapsed().as_micros() as i64;
            // Neither disk barriers nor retry backoff should monopolize app slots.
            drop(permit);

            let _ = stream_task.await;
            self.metrics.active_workers.fetch_sub(1, Ordering::Relaxed);

            match exec_res {
                Ok((staging, mut output, drafts)) => {
                    let generation_id = new_ulid();
                    let store = self.fs_store.clone();
                    let pid = exec.project_id.clone();
                    let bid = exec.box_id.clone();
                    let eid = exec.id.clone();
                    let aid = attempt_id.clone();
                    let gid = generation_id.clone();
                    let files = std::mem::take(&mut output.staged_files);

                    let _gc_reader = self.gc_barrier.read().await;
                    let fs_slot = self.fs_sem.clone().acquire_owned().await.ok();
                    let promoted = tokio::task::spawn_blocking(move || {
                        let _slot = fs_slot;
                        let dir = staging.dir().to_owned();
                        let result = store
                            .promote_staging(staging, &pid, &bid, &eid, &aid, &gid, fence, files);
                        if result.is_err() {
                            let _ = std::fs::remove_dir_all(dir);
                        }
                        result
                    })
                    .await
                    .unwrap_or_else(|err| Err(CoreError::Internal(err.to_string())));

                    match promoted {
                        Ok(prom) => {
                            let total_bytes: i64 =
                                prom.files.iter().map(|(f, _)| f.byte_size as i64).sum();
                            let file_count = prom.files.len() as i64;
                            let ai = output.ai.clone();
                            let pub_intent = output.publication.clone();
                            let cache_write = output.cache_write.clone();
                            let eid = exec.id.clone();
                            let bid = exec.box_id.clone();
                            let pid = exec.project_id.clone();
                            let aid = attempt_id.clone();
                            let trace_id = exec.trace_id.clone();
                            let prom_rel = prom.rel_path.clone();
                            let prom_sha = prom.manifest_sha256.clone();
                            let prom_files = prom.files.clone();
                            let gid = generation_id.clone();
                            let is_timer = box_node.app_id == "timer";
                            let is_asset_table = box_node.app_id == "asset_table";

                            let commit_res = self
                                .db
                                .write(move |conn| {
                                    // Verify fence + running state atomically!
                                    let (cur_fence, cur_exec_state): (i64, String) = conn.query_row(
                                        "SELECT b.fence, e.state FROM boxes b JOIN executions e ON e.box_id = b.id WHERE b.id = ?1 AND e.id = ?2",
                                        params![bid, eid],
                                        |r| Ok((r.get(0)?, r.get(1)?)),
                                    )?;
                                    if cur_fence != fence || cur_exec_state != "running" {
                                        return Err(CoreError::Fenced(format!(
                                            "stale attempt fence {} != {} (state={})",
                                            fence, cur_fence, cur_exec_state
                                        )));
                                    }

                                    let now = now_ms();
                                    // Admission reserves the instant via the trigger dedupe key.
                                    // Only a fenced commit may mark it fired. Manual runs and
                                    // pre-upgrade jobs without a schedule version are excluded.
                                    if is_timer {
                                        conn.execute(
                                            "INSERT INTO timer_ticks (box_id,schedule_version,scheduled_at_ms,actual_at_ms,missed_count,disposition)
                                             SELECT t.box_id,json_extract(t.payload_json,'$.schedule_version'),
                                               json_extract(t.payload_json,'$.scheduled_at_ms'),t.created_at,
                                               json_extract(t.payload_json,'$.missed_count'),'fired'
                                             FROM executions e JOIN triggers t ON e.trigger_id=t.id
                                             WHERE e.id=?1 AND t.cause='timer' AND t.dedupe_key LIKE 'timer:%'",
                                            [&eid],
                                        )?;
                                    }
                                    let next_seq: i64 = conn.query_row(
                                        "SELECT COALESCE(MAX(gen_seq), 0) + 1 FROM generations WHERE box_id = ?1",
                                        params![bid],
                                        |r| r.get(0),
                                    )?;

                                    conn.execute(
                                        "INSERT INTO generations (id, project_id, box_id, execution_id, gen_seq, file_count, total_bytes, rel_path, manifest_sha256, lifecycle, created_at)
                                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'committed', ?10)",
                                        params![gid, pid, bid, eid, next_seq, file_count, total_bytes, prom_rel, prom_sha, now],
                                    )?;

                                    for (ord, (sf, rel)) in prom_files.iter().enumerate() {
                                        let meta_s = sf.meta_json.as_ref().map(serde_json::to_string).transpose()?;
                                        conn.execute(
                                            "INSERT INTO files (id, generation_id, box_id, ordinal, display_name, media_type, byte_size, sha256, rel_path, meta_json)
                                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                                            params![
                                                sf.file_id,
                                                gid,
                                                bid,
                                                ord as i64,
                                                sf.display_name,
                                                sf.media_type,
                                                sf.byte_size as i64,
                                                sf.sha256,
                                                rel,
                                                meta_s
                                            ],
                                        )?;
                                    }

                                    conn.execute(
                                        "UPDATE boxes SET current_generation_id = ?1, last_success_generation_id = ?1 WHERE id = ?2",
                                        params![gid, bid],
                                    )?;
                                    conn.execute(
                                        "UPDATE executions SET state = 'succeeded', finished_at = ?1, error_code = NULL, error_detail = NULL WHERE id = ?2",
                                        params![now, eid],
                                    )?;
                                    conn.execute(
                                        "UPDATE attempts SET state = 'succeeded', finished_at = ?1, duration_us = ?2,
                                           tokens_in = ?3, tokens_out = ?4, search_calls = ?5, cost_microusd = ?6, cache_hit = ?7
                                         WHERE id = ?8",
                                        params![
                                            now,
                                            duration_us,
                                            ai.tokens_in as i64,
                                            ai.tokens_out as i64,
                                            ai.search_calls as i64,
                                            ai.cost_microusd as i64,
                                            if ai.cache_hit { 1 } else { 0 },
                                            aid
                                        ],
                                    )?;
                                    // Release input pins now that execution completed
                                    conn.execute(
                                        "DELETE FROM file_pins WHERE holder_kind = 'execution' AND holder_id = ?1",
                                        params![eid],
                                    )?;

                                    // Atomic publication slot update for `publish_files`
                                    if let Some(ref pi) = pub_intent {
                                        let mut resolved_slots = pi.slots.clone();
                                        for target in resolved_slots.values_mut() {
                                            target.generation_id = gid.clone();
                                        }
                                        crate::review::publish(conn,&eid,&resolved_slots)?;
                                        queries::update_capability_slots(
                                            conn,
                                            &pi.capability_id,
                                            &resolved_slots,
                                            pi.expires_at,
                                            pi.max_uses,
                                        )?;
                                    }

                                    // A concurrent upsert changes the draft ID. Never consume a
                                    // replacement or a new upload outside this attempt's snapshot.
                                    let mut draft_rels = Vec::new();
                                    if !drafts.is_empty() {
                                        let mut remove=conn.prepare_cached("DELETE FROM asset_drafts WHERE box_id=?1 AND id=?2")?;
                                        for draft in drafts {
                                            if remove.execute(params![bid,draft.id])?==1 && !draft.rel_path.is_empty() && !conn.query_row("SELECT EXISTS(SELECT 1 FROM asset_evidence WHERE rel_path=?1)",[&draft.rel_path],|r|r.get::<_,bool>(0))? {
                                                draft_rels.push(draft.rel_path);
                                            }
                                        }
                                    }

                                    // Write AI TTL cache if requested
                                    if let Some((ref ckey, ttl)) = cache_write {
                                        if ttl > 0 {
                                            queries::write_ai_cache(conn, ckey, &bid, &gid, ttl)?;
                                        }
                                    }

                                    let ev_seq = queries::append_event(
                                        conn,
                                        &pid,
                                        Some(&bid),
                                        Some(&eid),
                                        Some(&aid),
                                        None,
                                        "execution.succeeded",
                                        Some(&trace_id),
                                        None,
                                        &serde_json::json!({
                                            "generation_id": gid,
                                            "gen_seq": next_seq,
                                            "file_count": file_count,
                                            "total_bytes": total_bytes,
                                            "duration_us": duration_us,
                                            "cache_hit": ai.cache_hit,
                                            "cost_microusd": ai.cost_microusd,
                                        }),
                                    )?;

                                    // Insert transactional outbox rows for every enabled outgoing edge
                                    // (except asset_table: uploading/editing input files saves immediately
                                    // without surprising downstream auto-runs).
                                    fan_in::offer(conn, &bid, &gid)?;
                                    let mut edge_ids = Vec::new();
                                    if !is_asset_table {
                                        let out_edges = queries::outgoing_enabled_edges(conn, &bid)?;
                                        edge_ids.reserve(out_edges.len());
                                        for oe in out_edges {
                                            let ob_id = new_ulid();
                                            let dedupe = format!("{}:{}:{}", ev_seq, oe.id, oe.dest_box_id);
                                            conn.execute(
                                                "INSERT OR IGNORE INTO outbox (id, project_id, source_event_id, source_box_id, source_generation_id, edge_id, dest_box_id, dedupe_key, state, attempts, next_attempt_at, created_at)
                                                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'pending', 0, ?9, ?9)",
                                                params![ob_id, pid, ev_seq, bid, gid, oe.id, oe.dest_box_id, dedupe, now],
                                            )?;
                                            fan_in::plan(conn, &ob_id, &oe, &gid)?;
                                            edge_ids.push((oe.id, oe.kind));
                                        }
                                    }

                                    Ok((next_seq, edge_ids, draft_rels, ev_seq))
                                })
                                .await;

                            match commit_res {
                                Ok((gen_seq, out_edges, draft_rels, ev_seq)) => {
                                    crate::crash_point("committed");
                                    for rel in draft_rels {
                                        self.fs_store.remove_draft_file(&rel);
                                    }
                                    self.metrics
                                        .executions_succeeded
                                        .fetch_add(1, Ordering::Relaxed);
                                    self.metrics
                                        .bytes_written_total
                                        .fetch_add(total_bytes as u64, Ordering::Relaxed);
                                    self.metrics
                                        .ai_tokens_in_total
                                        .fetch_add(output.ai.tokens_in, Ordering::Relaxed);
                                    self.metrics
                                        .ai_tokens_out_total
                                        .fetch_add(output.ai.tokens_out, Ordering::Relaxed);
                                    self.metrics
                                        .ai_cost_microusd_total
                                        .fetch_add(output.ai.cost_microusd, Ordering::Relaxed);
                                    if output.ai.cache_hit {
                                        self.metrics.ai_cache_hits.fetch_add(1, Ordering::Relaxed);
                                    }

                                    let _ = self.events_tx.send(EngineEvent::BoxState {
                                        project_id: exec.project_id.clone(),
                                        box_id: exec.box_id.clone(),
                                        state: ExecutionState::Succeeded.to_wire_u8(),
                                        app_flags: app_id_to_kind_u8(&box_node.app_id)
                                            | if output.ai.cache_hit { 0x80 } else { 0 },
                                        progress: 1.0,
                                        gen_seq: gen_seq as u32,
                                        file_count: file_count as u32,
                                        last_duration_us: duration_us.clamp(0, u32::MAX as i64)
                                            as u32,
                                        cost_microusd: output.ai.cost_microusd.min(u32::MAX as u64)
                                            as u32,
                                    });
                                    let _ = self.events_tx.send(EngineEvent::EventAppended {
                                        project_id: exec.project_id.clone(),
                                        event: EventRecord {
                                            seq: ev_seq,
                                            project_id: exec.project_id.clone(),
                                            box_id: Some(exec.box_id.clone()),
                                            execution_id: Some(exec.id.clone()),
                                            attempt_id: Some(attempt_id.clone()),
                                            actor_user_id: None,
                                            event_type: "execution.succeeded".into(),
                                            trace_id: Some(exec.trace_id.clone()),
                                            causation_id: exec.causation_id.clone(),
                                            detail: serde_json::json!({ "gen_seq": gen_seq, "file_count": file_count, "duration_us": duration_us }),
                                            created_at_ms: now_ms(),
                                        },
                                    });

                                    let has_successors = !out_edges.is_empty();
                                    for (edge_id, ekind) in out_edges {
                                        let _ = self.events_tx.send(EngineEvent::EdgePulse {
                                            project_id: exec.project_id.clone(),
                                            edge_id,
                                            kind: if ekind == EdgeKind::Trigger { 1 } else { 0 },
                                            intensity: 1.0,
                                        });
                                    }

                                    if has_successors {
                                        let _ = self.deliver_pending_outbox().await;
                                    }
                                }
                                Err(CoreError::Fenced(msg)) => {
                                    tracing::warn!("Attempt fenced out on commit: {msg}");
                                    let _ = self.fs_store.remove_generation_dir(&prom.rel_path);
                                }
                                Err(e) => {
                                    tracing::error!("Generation commit DB error: {e}");
                                    let _ = self.fs_store.remove_generation_dir(&prom.rel_path);
                                    self.record_attempt_failure(
                                        &exec,
                                        &box_node,
                                        &attempt_id,
                                        fence,
                                        duration_us,
                                        "generation_commit_error",
                                        &e.to_string(),
                                        true,
                                    )
                                    .await;
                                }
                            }
                        }
                        Err(e) => {
                            self.record_attempt_failure(
                                &exec,
                                &box_node,
                                &attempt_id,
                                fence,
                                duration_us,
                                "fs_promote_error",
                                &e.to_string(),
                                true,
                            )
                            .await;
                        }
                    }
                    return;
                }
                Err((staging_opt, app_err)) => {
                    if let Some(st) = staging_opt {
                        st.cleanup();
                    }
                    if matches!(app_err, AppError::Cancelled) {
                        return;
                    }
                    let cfg = self
                        .db
                        .read(|c| queries::get_config_version(c, &exec.config_version_id))
                        .unwrap_or(serde_json::json!({}));
                    let decision = app.retry_policy(&cfg, &app_err);
                    let uncertain = self
                        .db
                        .read(|c| effects::pending(c, &attempt_id))
                        .unwrap_or(true);
                    let can_retry = !uncertain
                        && matches!(decision, RetryDecision::RetryAfterMs(_))
                        && attempt_no < max_attempts
                        && !cancel_tok.is_cancelled();

                    let code = app_err.code().to_string();
                    let msg = app_err.to_string();

                    self.record_attempt_failure(
                        &exec,
                        &box_node,
                        &attempt_id,
                        fence,
                        duration_us,
                        &code,
                        &msg,
                        !can_retry,
                    )
                    .await;

                    if can_retry {
                        let base_ms = match decision {
                            RetryDecision::RetryAfterMs(ms) => ms,
                            _ => 1000,
                        };
                        let backoff_ms =
                            (base_ms * (1u64 << ((attempt_no - 1) * 2).min(6))).min(60_000);
                        tokio::select! {
                            _ = self.shutdown_token.cancelled() => return,
                            _ = cancel_tok.cancelled() => return,
                            _ = tokio::time::sleep(Duration::from_millis(backoff_ms)) => continue,
                        }
                    } else {
                        return;
                    }
                }
            }
        }
    }

    async fn execute_attempt_inner(
        self: &Arc<Self>,
        exec: &Execution,
        box_node: &BoxNode,
        attempt_id: &str,
        trigger: &TriggerRecord,
        app: Arc<dyn BoxApp>,
        stream_tx: mpsc::Sender<StreamEvent>,
        cancel: CancellationToken,
    ) -> Result<
        (
            crate::fs_store::StagingArea,
            AppOutput,
            Vec<crate::model::AssetDraft>,
        ),
        (Option<crate::fs_store::StagingArea>, AppError),
    > {
        let config = self
            .db
            .read(|c| queries::get_config_version(c, &exec.config_version_id))
            .map_err(|e| {
                (
                    None,
                    AppError::Permanent {
                        code: "config_missing".into(),
                        message: e.to_string(),
                    },
                )
            })?;

        let raw_inputs = self
            .db
            .read(|c| queries::list_execution_inputs(c, &exec.id))
            .map_err(|e| {
                (
                    None,
                    AppError::Permanent {
                        code: "inputs_error".into(),
                        message: e.to_string(),
                    },
                )
            })?;

        let required = app
            .ports()
            .inputs
            .iter()
            .any(|p| p.kind == EdgeKind::Data && p.required);
        let min_files = config["min_files"].as_u64().unwrap_or(u64::from(required));
        if (raw_inputs.len() as u64) < min_files {
            return Err((
                None,
                AppError::Validation(format!(
                    "input requires at least {min_files} file(s), got {}",
                    raw_inputs.len()
                )),
            ));
        }
        let mut input_handles = Vec::with_capacity(raw_inputs.len());
        for ri in raw_inputs {
            let f = self
                .db
                .read(|c| {
                    if !queries::get_generation(c, &ri.source_generation_id)?
                        .is_some_and(|g| g.lifecycle == "committed")
                    {
                        return Err(CoreError::PayloadPurged(
                            "input generation unavailable".into(),
                        ));
                    }
                    queries::get_file_record(c, &ri.file_id)
                })
                .map_err(|e| {
                    (
                        None,
                        AppError::Permanent {
                            code: "file_lookup".into(),
                            message: e.to_string(),
                        },
                    )
                })?
                .ok_or_else(|| {
                    (
                        None,
                        AppError::Permanent {
                            code: "input_file_missing".into(),
                            message: format!("pinned file '{}' not found", ri.file_id),
                        },
                    )
                })?;
            let abs_path = self.fs_store.resolve_rel(&f.rel_path);
            if !abs_path.exists() {
                return Err((
                    None,
                    AppError::Permanent {
                        code: "corrupt_input_file".into(),
                        message: format!("committed file '{}' missing on disk", f.display_name),
                    },
                ));
            }
            input_handles.push(InputFileHandle {
                edge_id: ri.edge_id,
                edge_alias: ri.edge_alias,
                port_alias: ri.port_alias,
                source_generation_id: ri.source_generation_id,
                file: f,
                abs_path,
            });
        }

        let snapshot = self.db.read(|c| fan_in::assets(c, &exec.id)).map_err(|e| {
            (
                None,
                AppError::Permanent {
                    code: "asset_snapshot".into(),
                    message: e.to_string(),
                },
            )
        })?;
        let last_gid = snapshot
            .as_ref()
            .map_or(box_node.last_success_generation_id.as_ref(), |(last, _)| {
                last.as_ref()
            });
        // Previous generation files (used by `asset_table` for zero-copy reflink retention)
        let prev_gen_files: Vec<(FileRecord, PathBuf)> = if let Some(last_gid) = last_gid {
            self.db
                .read(|c| queries::list_generation_files(c, last_gid))
                .map_err(|e| {
                    (
                        None,
                        AppError::Permanent {
                            code: "generation_read".into(),
                            message: e.to_string(),
                        },
                    )
                })?
                .into_iter()
                .map(|f| {
                    let p = self.fs_store.resolve_rel(&f.rel_path);
                    (f, p)
                })
                .collect()
        } else {
            Vec::new()
        };

        let drafts = if let Some((_, d)) = snapshot {
            d
        } else if box_node.app_id == "asset_table" {
            self.db
                .read(|c| queries::list_asset_drafts(c, &box_node.id))
                .map_err(|e| {
                    (
                        None,
                        AppError::Permanent {
                            code: "draft_read".into(),
                            message: e.to_string(),
                        },
                    )
                })?
        } else {
            Vec::new()
        };

        let mut staging = self.fs_store.create_staging(attempt_id).map_err(|e| {
            (
                None,
                AppError::Permanent {
                    code: "staging_error".into(),
                    message: e.to_string(),
                },
            )
        })?;

        let redactor = Arc::new(SecretRedactor::new());
        let secrets = Arc::new(DbSecretResolver {
            provider_tool: matches!(box_node.app_id.as_str(), "ai_prompt" | "ai_search"),
            db: self.db.clone(),
            vault: self.vault.clone(),
            project_id: exec.project_id.clone(),
            redactor: redactor.clone(),
        });
        let capabilities = Arc::new(DbCapabilityProvider {
            db: self.db.clone(),
            vault: self.vault.clone(),
            project_id: exec.project_id.clone(),
            box_id: exec.box_id.clone(),
            public_url: self.config.public_url.clone(),
        });
        let db_for_cache = self.db.clone();
        let fs_for_cache = self.fs_store.clone();
        let cache_lookup: Arc<dyn Fn(&str) -> Option<Vec<(FileRecord, PathBuf)>> + Send + Sync> =
            Arc::new(move |key: &str| {
                let gid = db_for_cache
                    .read(|c| queries::lookup_ai_cache(c, key))
                    .ok()??;
                let files = db_for_cache
                    .read(|c| queries::list_generation_files(c, &gid))
                    .ok()?;
                let mapped: Vec<_> = files
                    .into_iter()
                    .map(|f| {
                        let p = fs_for_cache.resolve_rel(&f.rel_path);
                        (f, p)
                    })
                    .collect();
                if mapped.iter().all(|(_, p)| p.exists()) {
                    Some(mapped)
                } else {
                    None
                }
            });

        let fixture_index = if config["url"] == "fixture:readings" {
            Some(
                self.db
                    .read(|c| {
                        Ok(c.query_row(
                            "SELECT COUNT(*) FROM generations WHERE box_id=?",
                            [&exec.box_id],
                            |r| r.get::<_, i64>(0),
                        )?)
                    })
                    .unwrap_or_default(),
            )
        } else {
            None
        };
        let trig_meta = TriggerMeta {
            trigger_id: trigger.id.clone(),
            cause: trigger.cause,
            trace_id: trigger.trace_id.clone(),
            payload: fixture_index
                .map(|idx| serde_json::json!({"index":idx}))
                .or_else(|| trigger.payload_json.clone()),
            scheduled_at_ms: trigger
                .payload_json
                .as_ref()
                .and_then(|v| v.get("scheduled_at_ms"))
                .and_then(|v| v.as_i64()),
        };

        let mut ctx = ExecutionContext {
            dispatch: Some(DispatchGuard(self.db.clone())),
            project_id: &exec.project_id,
            box_id: &exec.box_id,
            execution_id: &exec.id,
            attempt_id,
            config: &config,
            inputs: &input_handles,
            previous_generation_files: &prev_gen_files,
            asset_drafts: &drafts,
            trigger: &trig_meta,
            secrets,
            redactor: redactor.clone(),
            capabilities,
            file_store: self.fs_store.clone(),
            staging: &mut staging,
            stream: AttemptStreamTx::new(stream_tx),
            cancel,
            public_url: &self.config.public_url,
            http_allowlist: &self.config.http_allowlist,
            core_config: &self.config,
            cache_lookup,
        };

        let run_result = AssertUnwindSafe(app.execute(&mut ctx)).catch_unwind().await;

        match run_result {
            Ok(Ok(output)) => {
                let consumed = if output.clear_asset_drafts {
                    drafts
                } else {
                    Vec::new()
                };
                Ok((staging, output, consumed))
            }
            Ok(Err(err)) => {
                // Redact any resolved secrets from error message before returning
                let redacted_err = match err {
                    AppError::Validation(m) => AppError::Validation(redactor.redact(&m)),
                    AppError::Transient {
                        code,
                        message,
                        retry_after_ms,
                    } => AppError::Transient {
                        code,
                        message: redactor.redact(&message),
                        retry_after_ms,
                    },
                    AppError::Uncertain { code, message } => AppError::Uncertain {
                        code,
                        message: redactor.redact(&message),
                    },
                    AppError::Permanent { code, message } => AppError::Permanent {
                        code,
                        message: redactor.redact(&message),
                    },
                    AppError::Cancelled => AppError::Cancelled,
                };
                Err((Some(staging), redacted_err))
            }
            Err(_) => Err((
                Some(staging),
                AppError::Permanent {
                    code: "internal_panic".into(),
                    message: "box app panicked during execution (isolated cleanly)".into(),
                },
            )),
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn record_attempt_failure(
        &self,
        exec: &Execution,
        box_node: &BoxNode,
        attempt_id: &str,
        fence: i64,
        duration_us: i64,
        code: &str,
        detail: &str,
        terminal: bool,
    ) {
        let eid = exec.id.clone();
        let bid = exec.box_id.clone();
        let pid = exec.project_id.clone();
        let aid = attempt_id.to_string();
        let trace_id = exec.trace_id.clone();
        let code_s = code.to_string();
        let detail_s = detail.to_string();

        let recorded = self
            .db
            .write(move |conn| {
                let now = now_ms();
                let code_s=if effects::pending(conn,&aid)?{"outcome_uncertain".to_owned()}else{code_s};
                let changed=conn.execute(
                    "UPDATE attempts SET state = 'failed', finished_at = ?1, duration_us = ?2, error_code = ?3, error_detail = ?4
                     WHERE id = ?5 AND fence = ?6 AND state='running'
                       AND EXISTS (SELECT 1 FROM boxes WHERE id=?7 AND fence=?6)",
                    params![now, duration_us, code_s, detail_s, aid, fence,bid],
                )?;
                if changed==0 {return Ok(false);}
                if terminal {
                    conn.execute(
                        "UPDATE executions SET state = 'failed', finished_at = ?1, error_code = ?2, error_detail = ?3
                         WHERE id = ?4 AND state = 'running'",
                        params![now, code_s, detail_s, eid],
                    )?;
                    conn.execute(
                        "DELETE FROM file_pins WHERE holder_kind = 'execution' AND holder_id = ?1",
                        params![eid],
                    )?;
                } else {
                    // Do not leave a running execution without a running attempt
                    // if the process dies between failure and retry admission.
                    conn.execute("UPDATE executions SET state='queued' WHERE id=?1 AND state='running'",[&eid])?;
                }
                queries::append_event(
                    conn,
                    &pid,
                    Some(&bid),
                    Some(&eid),
                    Some(&aid),
                    None,
                    if terminal { "execution.failed" } else { "attempt.failed" },
                    Some(&trace_id),
                    None,
                    &serde_json::json!({ "code": code_s, "detail": detail_s }),
                )?;
                Ok(true)
            })
            .await;

        if terminal && matches!(recorded, Ok(true)) {
            self.metrics
                .executions_failed
                .fetch_add(1, Ordering::Relaxed);
            let _ = self.events_tx.send(EngineEvent::BoxState {
                project_id: exec.project_id.clone(),
                box_id: exec.box_id.clone(),
                state: ExecutionState::Failed.to_wire_u8(),
                app_flags: app_id_to_kind_u8(&box_node.app_id),
                progress: 0.0,
                gen_seq: 0,
                file_count: 0,
                last_duration_us: duration_us.clamp(0, u32::MAX as i64) as u32,
                cost_microusd: 0,
            });
        }
    }

    /// Deliver all due `outbox` rows into downstream triggers/executions (at-least-once with dedupe_key).
    pub async fn deliver_pending_outbox(self: &Arc<Self>) -> CoreResult<usize> {
        if self.is_restored_paused()? {
            return Ok(0);
        }
        let pending: Vec<OutboxEntry> = self.db.read(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, project_id, source_event_id, source_box_id, source_generation_id,
                        edge_id, dest_box_id, dedupe_key, state, attempts, next_attempt_at, created_at
                 FROM outbox WHERE state = 'pending' AND next_attempt_at <= ?1
                 AND EXISTS (SELECT 1 FROM boxes b WHERE b.id=outbox.dest_box_id AND b.enabled=1 AND b.deleted_at IS NULL)
 AND NOT EXISTS(SELECT 1 FROM project_state p WHERE p.project_id=outbox.project_id AND p.paused=1) ORDER BY rowid LIMIT 128",
            )?;
            let rows = stmt.query_map(params![now_ms()], |r| {
                Ok(OutboxEntry {
                    id: r.get(0)?,
                    project_id: r.get(1)?,
                    source_event_id: r.get(2)?,
                    source_box_id: r.get(3)?,
                    source_generation_id: r.get(4)?,
                    edge_id: r.get(5)?,
                    dest_box_id: r.get(6)?,
                    dedupe_key: r.get(7)?,
                    state: r.get(8)?,
                    attempts: r.get(9)?,
                    next_attempt_at: r.get(10)?,
                    created_at: r.get(11)?,
                })
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })?;

        if pending.is_empty() {
            return Ok(0);
        }

        let mut woken_boxes = Vec::new();
        let mut delivered_count = 0;

        // Submit a bounded page in order before awaiting individual replies.
        // Each destination still has its own writer savepoint on failure.
        let wait_ms = self.config.wait_deadline_ms.min(i64::MAX as u64) as i64;
        let box_cap = self.config.per_box_queue_cap as i64;
        let host_cap = self.config.global_trigger_watermark as i64;
        let deliveries = pending.into_iter().map(|ob| {
            let k = self.db.read(|c| fan_in::match_key(c, &self.fs_store, &ob));
            self.db.write(move |conn| {
                let ready = fan_in::deliver(conn, &ob, k?, now_ms(), wait_ms, box_cap, host_cap)?;
                Ok(ready.then_some(ob.dest_box_id))
            })
        });
        for res in futures::future::join_all(deliveries).await {
            match res {
                Ok(maybe_wake) => {
                    delivered_count += 1;
                    if let Some(bid) = maybe_wake {
                        crate::crash_point("delivered");
                        woken_boxes.push(bid);
                    }
                }
                Err(e) => tracing::error!("Outbox delivery failed, pending retry: {e}"),
            }
        }

        for bid in woken_boxes {
            self.wake_box_actor(&bid);
        }

        Ok(delivered_count)
    }

    /// Deadlines must fire even when no upstream ever commits again.
    async fn sweep_waiting_inputs(self: &Arc<Self>) -> CoreResult<()> {
        let boxes = self.db.read(|conn| {
            let mut stmt = conn
                .prepare("SELECT DISTINCT box_id FROM executions WHERE state='waiting_inputs' UNION SELECT box_id FROM match_buckets WHERE state='open'")?;
            let ids = stmt
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(ids)
        })?;
        for bid in boxes {
            let id = bid.clone();
            let ready = self
                .db
                .write(move |conn| fan_in::reconsider(conn, &id, now_ms()))
                .await?;
            if ready {
                self.wake_box_actor(&bid);
            }
        }
        Ok(())
    }

    async fn timer_loop(self: Arc<Self>) {
        loop {
            if self.shutdown_token.is_cancelled() {
                break;
            }
            if self.is_restored_paused().unwrap_or(true) {
                tokio::select! {
                    _ = self.shutdown_token.cancelled() => break,
                    _ = self.timer_wake.notified() => continue,
                    _ = tokio::time::sleep(Duration::from_secs(5)) => continue,
                }
            }

            let now = now_ms();
            let due = self
                .db
                .read(|c| queries::list_due_timers(c, now))
                .unwrap_or_default();
            for ts in due {
                let ts_clone = ts.clone();
                let global_cap = self.config.global_trigger_watermark as i64;
                let box_cap = self.config.per_box_queue_cap as i64;

                let fired: CoreResult<Vec<(String, String, i64)>> = self
                    .db
                    .write(move |conn| {
                        // Pause may have committed between polling and admission.
                        if queries::is_restored_paused(conn)? || conn.query_row("SELECT EXISTS(SELECT 1 FROM boxes b JOIN project_state ps ON ps.project_id=b.project_id WHERE b.id=? AND ps.paused=1)",[&ts_clone.box_id],|r|r.get::<_,bool>(0))? {return Ok(Vec::new())}
                        let plan=crate::calendar::plan(conn,&ts_clone,now)?;
                        let fire_list=plan.fire_instants;
                        let new_next=plan.new_next_due_ms;
                        let except=conn.execute("INSERT OR IGNORE INTO timer_ticks SELECT box_id,version,instant,?4,0,'skipped' FROM exceptions WHERE box_id=?1 AND version=?2 AND instant BETWEEN ?3 AND ?4",params![ts_clone.box_id,ts_clone.schedule_version,ts_clone.next_due_ms,now])?;
                        let _ = except;
                        let (global, local):(i64,i64) = conn.query_row(
                            "SELECT count(*),count(*) FILTER (WHERE box_id=?1) FROM executions WHERE state IN ('queued','running')",
                            [&ts_clone.box_id], |r| Ok((r.get(0)?,r.get(1)?)))?;
                        let capacity=(global_cap-global).min(box_cap-local).max(0) as usize;
                        // Keep the first unadmitted replay instant due under backpressure.
                        let cursor=fire_list.get(capacity).map_or(new_next,|tick|tick.0);
                        if !fire_list.is_empty() && capacity == 0 {
                            return Ok(Vec::new());
                        }
                        let changed=conn.execute(
                            "UPDATE timer_schedules SET next_due_ms = ?1 WHERE box_id = ?2 AND schedule_version = ?3
                             AND next_due_ms=?4 AND enabled=1 AND EXISTS (
                               SELECT 1 FROM boxes b JOIN projects p ON p.id=b.project_id
                               WHERE b.id=?2 AND b.enabled=1 AND b.deleted_at IS NULL AND p.archived_at IS NULL)",
                            params![cursor, ts_clone.box_id, ts_clone.schedule_version,ts_clone.next_due_ms],
                        )?;
                        if changed == 0 {return Ok(Vec::new());}
                        let Some(b) = queries::get_box(conn, &ts_clone.box_id)? else {
                            return Ok(Vec::new());
                        };
                        let mut emitted = Vec::new();
                        for (sched_ms, missed) in fire_list.into_iter().take(capacity) {
                            let dedupe=format!("timer:{}:{}:{sched_ms}",b.id,ts_clone.schedule_version);
                            let trigger_id = new_ulid();
                            let exec_id = new_ulid();
                            let trace_id = new_ulid();
                            let payload = serde_json::json!({
                                "schedule_version": ts_clone.schedule_version,
                                "scheduled_at_ms": sched_ms,
                                "actual_at_ms": now,
                                "lateness_ms": now.saturating_sub(sched_ms).max(0),
                                "missed_count": missed,
                            });
                            let inserted=conn.execute(
                                "INSERT INTO triggers (id, project_id, box_id, cause, trace_id, payload_json, state, created_at,dedupe_key)
                                 SELECT ?1, ?2, ?3, 'timer', ?4, ?5, 'accepted', ?6,?7
                                 WHERE NOT EXISTS (SELECT 1 FROM timer_ticks WHERE box_id=?3 AND schedule_version=?8 AND scheduled_at_ms=?9)
                                 ON CONFLICT(dedupe_key) DO NOTHING",
                                params![trigger_id, b.project_id, b.id, trace_id, payload.to_string(), now,dedupe,ts_clone.schedule_version,sched_ms],
                            )?;
                            if inserted == 0 {continue;}
                            conn.execute(
                                "INSERT INTO executions (id, project_id, box_id, trigger_id, config_version_id, state, trace_id, queued_at)
                                 VALUES (?1, ?2, ?3, ?4, ?5, 'queued', ?6, ?7)",
                                params![exec_id, b.project_id, b.id, trigger_id, b.current_config_id, trace_id, now],
                            )?;
                            emitted.push((b.project_id.clone(), b.id.clone(), sched_ms));
                        }
                        Ok(emitted)
                    })
                    .await;

                match fired {
                    Ok(list) if !list.is_empty() => self.wake_box_actor(&ts.box_id),
                    Ok(_) => (),
                    Err(e) => tracing::error!("timer admission failed: {e}"),
                }
            }

            // Sleep monotonically until next due timer (or max 5s)
            let next_due = self.db.read(queries::next_timer_due_ms).ok().flatten();
            let sleep_ms = match next_due {
                Some(t) => (t - now_ms()).clamp(10, 5_000) as u64,
                None => 5_000,
            };
            tokio::select! {
                _ = self.shutdown_token.cancelled() => break,
                _ = self.timer_wake.notified() => continue,
                _ = tokio::time::sleep(Duration::from_millis(sleep_ms)) => {}
            }
        }
    }

    /// Pin-safe garbage collection pass: claims expired unreferenced generations transactionally,
    /// removes their immutable directories from disk, and marks them `purged`.
    pub async fn run_gc_pass(&self) -> CoreResult<usize> {
        let batch = crate::prune::apply(self, None, None).await?;
        Ok(batch["generations"].as_array().map_or(0, Vec::len))
    }
}

struct DbSecretResolver {
    provider_tool: bool,
    db: Database,
    vault: Vault,
    project_id: String,
    redactor: Arc<SecretRedactor>,
}

#[async_trait]
impl SecretResolver for DbSecretResolver {
    async fn resolve(&self, name: &str) -> Result<String, AppError> {
        if name == "OPENROUTER_API_KEY" && !self.provider_tool {
            return Err(AppError::Validation(
                "The OpenRouter key is reserved for the assistant.".into(),
            ));
        }
        let row = self
            .db
            .read(|c| queries::get_secret_encrypted(c, &self.project_id, name))
            .map_err(|e| AppError::Permanent {
                code: "secret_db_error".into(),
                message: e.to_string(),
            })?
            .ok_or_else(|| AppError::Validation(format!("secret '{}' not found in vault", name)))?;

        let plaintext =
            self.vault
                .decrypt_string(&row.0, &row.1)
                .map_err(|e| AppError::Permanent {
                    code: "secret_decrypt_error".into(),
                    message: e.to_string(),
                })?;
        self.redactor.register(name, plaintext.clone());
        Ok(plaintext)
    }
}

struct DbCapabilityProvider {
    db: Database,
    vault: Vault,
    project_id: String,
    box_id: String,
    public_url: String,
}

#[async_trait]
impl CapabilityProvider for DbCapabilityProvider {
    async fn ensure_active_publish_capability(
        &self,
        kind: CapabilityKind,
        expires_at: Option<i64>,
        max_uses: Option<i64>,
    ) -> Result<ProvisionedCapability, AppError> {
        // For `versioned`, always allocate a fresh immutable capability token.
        // For `stable` / `directory`, reuse the active capability of matching kind if present.
        if kind != CapabilityKind::PublishVersioned {
            let existing = self
                .db
                .read(|c| queries::list_box_capabilities(c, &self.box_id))
                .map_err(|e| AppError::Permanent {
                    code: "capability_lookup".into(),
                    message: e.to_string(),
                })?;
            if let Some(cap) = existing.into_iter().find(|c| c.kind == kind) {
                let token_plain = self
                    .vault
                    .decrypt_string(&cap.token_ciphertext, &cap.token_nonce)
                    .map_err(|e| AppError::Permanent {
                        code: "capability_decrypt".into(),
                        message: e.to_string(),
                    })?;
                let base = format!(
                    "{}/p/{}",
                    self.public_url.trim_end_matches('/'),
                    token_plain
                );
                return Ok(ProvisionedCapability {
                    capability_id: cap.id,
                    token_plaintext: token_plain,
                    public_base_url: base,
                });
            }
        }

        let token_plain = generate_capability_token();
        let token_hash = sha256_hex(token_plain.as_bytes());
        let (ct, nonce) =
            self.vault
                .encrypt_string(&token_plain)
                .map_err(|e| AppError::Permanent {
                    code: "capability_encrypt".into(),
                    message: e.to_string(),
                })?;
        let kv = self.vault.key_version();
        let pid = self.project_id.clone();
        let bid = self.box_id.clone();

        let cap = self
            .db
            .write(move |conn| {
                queries::create_capability(
                    conn,
                    &pid,
                    &bid,
                    kind,
                    &token_hash,
                    &ct,
                    &nonce,
                    kv,
                    expires_at,
                    max_uses,
                )
            })
            .await
            .map_err(|e| AppError::Permanent {
                code: "capability_create".into(),
                message: e.to_string(),
            })?;

        let base = format!(
            "{}/p/{}",
            self.public_url.trim_end_matches('/'),
            token_plain
        );
        Ok(ProvisionedCapability {
            capability_id: cap.id,
            token_plaintext: token_plain,
            public_base_url: base,
        })
    }
}
