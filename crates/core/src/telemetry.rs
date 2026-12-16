use parking_lot::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// Server -> Client binary frame message types (SPEC.md Section 7.4)
pub mod ws_s2c {
    pub const NODE_STATE_BATCH: u8 = 0x01;
    pub const EDGE_PULSE: u8 = 0x02;
    pub const STREAM_CHUNK: u8 = 0x03;
    pub const HOST_TELEMETRY: u8 = 0x04;
    pub const GRAPH_DELTA: u8 = 0x05;
    pub const PEER_ROSTER: u8 = 0x10;
    pub const PEER_CURSORS: u8 = 0x11;
    pub const PEER_ACTION_PREVIEW: u8 = 0x12;
    pub const CMD_ACK: u8 = 0x1F;
}

/// Client -> Server binary frame message types (SPEC.md Section 7.4)
pub mod ws_c2s {
    pub const HELLO: u8 = 0x80;
    pub const CURSOR_MOVE: u8 = 0x81;
    pub const ACTION_PREVIEW: u8 = 0x82;
    pub const GRAPH_CMD: u8 = 0x83;
    pub const FOCUS_BOX: u8 = 0x84;
}

#[derive(Debug, Clone, Copy)]
pub struct NodeStateWire {
    pub box_slot: u32,
    pub state: u8,
    pub app_flags: u8,
    pub progress: f32,
    pub gen_seq: u32,
    pub file_count: u32,
    pub last_duration_us: u32,
    pub cost_microusd: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct EdgePulseWire {
    pub edge_slot: u32,
    pub kind: u8, // 0 = data, 1 = trigger, 2 = ai_stream
    pub intensity: f32,
}

#[derive(Debug, Clone)]
pub struct PeerInfoWire {
    pub peer_id: u16,
    pub color_idx: u8,
    pub handle: String,
}

#[derive(Debug, Clone, Copy)]
pub struct PeerCursorWire {
    pub peer_id: u16,
    pub tool_state: u8,
    pub world_x: f32,
    pub world_y: f32,
}

/// Encode `0x01 NODE_STATE_BATCH` (4B header + count * 28B)
pub fn encode_node_state_batch(items: &[NodeStateWire]) -> Vec<u8> {
    let count = items.len().min(u16::MAX as usize);
    let mut buf = Vec::with_capacity(4 + count * 28);
    buf.push(ws_s2c::NODE_STATE_BATCH);
    buf.push(0);
    buf.extend_from_slice(&(count as u16).to_le_bytes());
    for it in &items[..count] {
        buf.extend_from_slice(&it.box_slot.to_le_bytes());
        buf.push(it.state);
        buf.push(it.app_flags);
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&it.progress.to_le_bytes());
        buf.extend_from_slice(&it.gen_seq.to_le_bytes());
        buf.extend_from_slice(&it.file_count.to_le_bytes());
        buf.extend_from_slice(&it.last_duration_us.to_le_bytes());
        buf.extend_from_slice(&it.cost_microusd.to_le_bytes());
    }
    buf
}

/// Encode `0x02 EDGE_PULSE` (4B header + count * 12B)
pub fn encode_edge_pulse(items: &[EdgePulseWire]) -> Vec<u8> {
    let count = items.len().min(u16::MAX as usize);
    let mut buf = Vec::with_capacity(4 + count * 12);
    buf.push(ws_s2c::EDGE_PULSE);
    buf.push(0);
    buf.extend_from_slice(&(count as u16).to_le_bytes());
    for it in &items[..count] {
        buf.extend_from_slice(&it.edge_slot.to_le_bytes());
        buf.push(it.kind);
        buf.extend_from_slice(&[0u8; 3]);
        buf.extend_from_slice(&it.intensity.to_le_bytes());
    }
    buf
}

/// Encode `0x03 STREAM_CHUNK` (4B header + 8B + utf8 payload)
pub fn encode_stream_chunk(box_slot: u32, stream_kind: u8, text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let len = bytes.len().min(u16::MAX as usize);
    let mut buf = Vec::with_capacity(12 + len);
    buf.push(ws_s2c::STREAM_CHUNK);
    buf.push(0);
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&box_slot.to_le_bytes());
    buf.push(stream_kind);
    buf.push(0);
    buf.extend_from_slice(&(len as u16).to_le_bytes());
    buf.extend_from_slice(&bytes[..len]);
    buf
}

/// Encode `0x04 HOST_TELEMETRY` (4B header + 24B)
pub fn encode_host_telemetry(
    dispatch_p95_us: u32,
    active_workers: u16,
    queue_depth: u16,
    wal_kb: u32,
    rss_mb: u32,
    bytes_per_sec: u64,
) -> Vec<u8> {
    let mut buf = Vec::with_capacity(28);
    buf.push(ws_s2c::HOST_TELEMETRY);
    buf.push(0);
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&dispatch_p95_us.to_le_bytes());
    buf.extend_from_slice(&active_workers.to_le_bytes());
    buf.extend_from_slice(&queue_depth.to_le_bytes());
    buf.extend_from_slice(&wal_kb.to_le_bytes());
    buf.extend_from_slice(&rss_mb.to_le_bytes());
    buf.extend_from_slice(&bytes_per_sec.to_le_bytes());
    buf
}

/// Encode `0x05 GRAPH_DELTA` (4B header + 8B rev + 4B peer + 4B json_len + utf8 json)
pub fn encode_graph_delta(graph_rev: u64, actor_peer_id: u32, delta_json: &str) -> Vec<u8> {
    let bytes = delta_json.as_bytes();
    let mut buf = Vec::with_capacity(20 + bytes.len());
    buf.push(ws_s2c::GRAPH_DELTA);
    buf.push(0);
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&graph_rev.to_le_bytes());
    buf.extend_from_slice(&actor_peer_id.to_le_bytes());
    buf.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    buf.extend_from_slice(bytes);
    buf
}

/// Encode `0x10 PEER_ROSTER`
pub fn encode_peer_roster(peers: &[PeerInfoWire]) -> Vec<u8> {
    let count = peers.len().min(u16::MAX as usize);
    let mut buf = Vec::with_capacity(4 + count * 20);
    buf.push(ws_s2c::PEER_ROSTER);
    buf.push(0);
    buf.extend_from_slice(&(count as u16).to_le_bytes());
    for p in &peers[..count] {
        let h = p.handle.as_bytes();
        let hlen = h.len().min(255);
        buf.extend_from_slice(&p.peer_id.to_le_bytes());
        buf.push(p.color_idx);
        buf.push(hlen as u8);
        buf.extend_from_slice(&h[..hlen]);
    }
    buf
}

/// Encode `0x11 PEER_CURSORS` (4B header + count * 12B)
pub fn encode_peer_cursors(cursors: &[PeerCursorWire]) -> Vec<u8> {
    let count = cursors.len().min(u16::MAX as usize);
    let mut buf = Vec::with_capacity(4 + count * 12);
    buf.push(ws_s2c::PEER_CURSORS);
    buf.push(0);
    buf.extend_from_slice(&(count as u16).to_le_bytes());
    for c in &cursors[..count] {
        buf.extend_from_slice(&c.peer_id.to_le_bytes());
        buf.push(c.tool_state);
        buf.push(0);
        buf.extend_from_slice(&c.world_x.to_le_bytes());
        buf.extend_from_slice(&c.world_y.to_le_bytes());
    }
    buf
}

/// Encode `0x12 PEER_ACTION_PREVIEW`
pub fn encode_peer_action_preview(peer_id: u16, raw_preview_payload: &[u8]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(6 + raw_preview_payload.len());
    buf.push(ws_s2c::PEER_ACTION_PREVIEW);
    buf.push(0);
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&peer_id.to_le_bytes());
    buf.extend_from_slice(raw_preview_payload);
    buf
}

/// Encode `0x1F CMD_ACK`
pub fn encode_cmd_ack(client_req_id: u32, status: u8, detail: &str) -> Vec<u8> {
    let bytes = detail.as_bytes();
    let len = bytes.len().min(u16::MAX as usize);
    let mut buf = Vec::with_capacity(11 + len);
    buf.push(ws_s2c::CMD_ACK);
    buf.push(0);
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&client_req_id.to_le_bytes());
    buf.push(status);
    buf.extend_from_slice(&(len as u16).to_le_bytes());
    buf.extend_from_slice(&bytes[..len]);
    buf
}

/// Rolling latency ring for lock-free-friendly p50/p95/p99 calculation.
pub struct LatencyRing {
    samples: Mutex<Vec<u64>>,
    cap: usize,
    cursor: AtomicU64,
}

impl LatencyRing {
    pub fn new(cap: usize) -> Self {
        Self {
            samples: Mutex::new(Vec::with_capacity(cap)),
            cap,
            cursor: AtomicU64::new(0),
        }
    }

    pub fn record(&self, us: u64) {
        let mut s = self.samples.lock();
        if s.len() < self.cap {
            s.push(us);
        } else {
            let idx = (self.cursor.fetch_add(1, Ordering::Relaxed) as usize) % self.cap;
            s[idx] = us;
        }
    }

    pub fn percentiles(&self) -> (u64, u64, u64) {
        let mut s = self.samples.lock().clone();
        if s.is_empty() {
            return (0, 0, 0);
        }
        s.sort_unstable();
        let n = s.len();
        let p50 = s[(n * 50 / 100).min(n - 1)];
        let p95 = s[(n * 95 / 100).min(n - 1)];
        let p99 = s[(n * 99 / 100).min(n - 1)];
        (p50, p95, p99)
    }
}

pub struct HostMetrics {
    pub dispatch_us: LatencyRing,
    pub run_ack_us: LatencyRing,
    pub active_workers: AtomicU64,
    pub queued_triggers: AtomicU64,
    pub executions_total: AtomicU64,
    pub executions_succeeded: AtomicU64,
    pub executions_failed: AtomicU64,
    pub bytes_written_total: AtomicU64,
    pub ai_tokens_in_total: AtomicU64,
    pub ai_tokens_out_total: AtomicU64,
    pub ai_cost_microusd_total: AtomicU64,
    pub ai_cache_hits: AtomicU64,
    pub ai_cache_misses: AtomicU64,
}

impl HostMetrics {
    pub fn new() -> Self {
        Self {
            dispatch_us: LatencyRing::new(512),
            run_ack_us: LatencyRing::new(512),
            active_workers: AtomicU64::new(0),
            queued_triggers: AtomicU64::new(0),
            executions_total: AtomicU64::new(0),
            executions_succeeded: AtomicU64::new(0),
            executions_failed: AtomicU64::new(0),
            bytes_written_total: AtomicU64::new(0),
            ai_tokens_in_total: AtomicU64::new(0),
            ai_tokens_out_total: AtomicU64::new(0),
            ai_cost_microusd_total: AtomicU64::new(0),
            ai_cache_hits: AtomicU64::new(0),
            ai_cache_misses: AtomicU64::new(0),
        }
    }

    pub fn rss_mb(&self) -> u32 {
        current_rss_mb()
    }

    pub fn render_prometheus(
        &self,
        wal_bytes: u64,
        writer_stats: crate::db::writer::WriterStatsSnapshot,
    ) -> String {
        let (d50, d95, d99) = self.dispatch_us.percentiles();
        let (a50, a95, a99) = self.run_ack_us.percentiles();
        format!(
            "# HELP auto_dispatch_latency_us Box successor dispatch latency in microseconds\n\
             # TYPE auto_dispatch_latency_us gauge\n\
             auto_dispatch_latency_us{{quantile=\"0.5\"}} {d50}\n\
             auto_dispatch_latency_us{{quantile=\"0.95\"}} {d95}\n\
             auto_dispatch_latency_us{{quantile=\"0.99\"}} {d99}\n\
             # HELP auto_run_ack_latency_us Manual run durable ack latency in microseconds\n\
             # TYPE auto_run_ack_latency_us gauge\n\
             auto_run_ack_latency_us{{quantile=\"0.5\"}} {a50}\n\
             auto_run_ack_latency_us{{quantile=\"0.95\"}} {a95}\n\
             auto_run_ack_latency_us{{quantile=\"0.99\"}} {a99}\n\
             # TYPE auto_active_workers gauge\n\
             auto_active_workers {}\n\
             # TYPE auto_queued_triggers gauge\n\
             auto_queued_triggers {}\n\
             # TYPE auto_executions_total counter\n\
             auto_executions_total {}\n\
             auto_executions_succeeded {}\n\
             auto_executions_failed {}\n\
             # TYPE auto_bytes_written_total counter\n\
             auto_bytes_written_total {}\n\
             # TYPE auto_sqlite_wal_bytes gauge\n\
             auto_sqlite_wal_bytes {wal_bytes}\n\
             # TYPE auto_sqlite_group_commit_batches_total counter\n\
             auto_sqlite_group_commit_batches_total {}\n\
             auto_sqlite_group_commit_ops_total {}\n\
             auto_sqlite_group_commit_avg_us {}\n\
             # TYPE auto_process_rss_mb gauge\n\
             auto_process_rss_mb {}\n\
             # TYPE auto_ai_tokens_total counter\n\
             auto_ai_tokens_in_total {}\n\
             auto_ai_tokens_out_total {}\n\
             auto_ai_cost_microusd_total {}\n\
             auto_ai_cache_hits_total {}\n\
             auto_ai_cache_misses_total {}\n",
            self.active_workers.load(Ordering::Relaxed),
            self.queued_triggers.load(Ordering::Relaxed),
            self.executions_total.load(Ordering::Relaxed),
            self.executions_succeeded.load(Ordering::Relaxed),
            self.executions_failed.load(Ordering::Relaxed),
            self.bytes_written_total.load(Ordering::Relaxed),
            writer_stats.batches_committed,
            writer_stats.ops_committed,
            writer_stats.avg_commit_us,
            self.rss_mb(),
            self.ai_tokens_in_total.load(Ordering::Relaxed),
            self.ai_tokens_out_total.load(Ordering::Relaxed),
            self.ai_cost_microusd_total.load(Ordering::Relaxed),
            self.ai_cache_hits.load(Ordering::Relaxed),
            self.ai_cache_misses.load(Ordering::Relaxed),
        )
    }
}

impl Default for HostMetrics {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(target_os = "macos")]
pub fn current_rss_mb() -> u32 {
    unsafe {
        let mut rusage: libc::rusage = std::mem::zeroed();
        if libc::getrusage(libc::RUSAGE_SELF, &mut rusage) == 0 {
            // macOS ru_maxrss is in bytes
            return (rusage.ru_maxrss as u64 / (1024 * 1024)) as u32;
        }
    }
    0
}

#[cfg(target_os = "linux")]
pub fn current_rss_mb() -> u32 {
    if let Ok(s) = std::fs::read_to_string("/proc/self/statm") {
        if let Some(rss_pages) = s
            .split_whitespace()
            .nth(1)
            .and_then(|v| v.parse::<u64>().ok())
        {
            let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64;
            return ((rss_pages * page_size) / (1024 * 1024)) as u32;
        }
    }
    0
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn current_rss_mb() -> u32 {
    0
}
