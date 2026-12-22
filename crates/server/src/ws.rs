use crate::auth::{authenticate_headers, AuthUser};
use crate::state::{ApiError, AppState};
use auto_core::app_contract::AppRegistry;
use auto_core::db::queries;
use auto_core::engine::{dag, EngineEvent, RunRequest};
use auto_core::error::{CoreError, CoreResult};
use auto_core::model::{
    AssetDraft, BoxNode, BoxRuntimeSummary, Edge, EdgeKind, FanInPolicy, Project, TriggerCause,
};
use auto_core::telemetry::*;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::header::{AUTHORIZATION, COOKIE, HOST, ORIGIN};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use dashmap::DashMap;
use futures::{SinkExt, StreamExt};
use parking_lot::RwLock;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Serialize)]
pub struct GraphSnapshot {
    pub project: Project,
    pub boxes: Vec<BoxNode>,
    pub edges: Vec<Edge>,
    pub box_states: HashMap<String, BoxRuntimeSummary>,
    pub box_slots: HashMap<String, u32>,
    pub edge_slots: HashMap<String, u32>,
    pub zone: String,
}

struct PeerConn {
    user_id: String,
    peer_id: u16,
    graph_rev: i64,
    handle: String,
    color_idx: u8,
    world_x: f32,
    world_y: f32,
    tool_state: u8,
    focused_box_id: Option<String>,
    tx: mpsc::Sender<Message>,
    disconnect: CancellationToken,
}

impl PeerConn {
    fn send(&self, frame: &[u8]) {
        // Presence is lossy. Never let a slow peer silently miss a committed edit.
        if self.tx.try_send(Message::Binary(frame.to_vec())).is_err()
            && matches!(
                frame[0],
                ws_s2c::GRAPH_DELTA | ws_s2c::NODE_STATE_BATCH | ws_s2c::PEER_ROSTER
            )
        {
            self.disconnect.cancel();
        }
    }
}

#[derive(Default)]
struct Slots(HashMap<String, u32>);

impl Slots {
    fn assign(&mut self, id: &str) -> u32 {
        if let Some(slot) = self.0.get(id) {
            return *slot;
        }
        let next = self.0.len() as u32;
        self.0.insert(id.to_owned(), next);
        next
    }
}

pub struct ProjectRoom {
    project_id: String,
    next_peer_id: AtomicU16,
    peers: RwLock<HashMap<u16, PeerConn>>,
    box_slots: RwLock<Slots>,
    edge_slots: RwLock<Slots>,
    // Serialize snapshot/enrollment with committed graph notifications, not presence.
    sync: parking_lot::Mutex<BTreeMap<i64, Vec<u8>>>,
}

impl ProjectRoom {
    pub fn new(project_id: String) -> Self {
        Self {
            project_id,
            next_peer_id: AtomicU16::new(1),
            peers: Default::default(),
            box_slots: Default::default(),
            edge_slots: Default::default(),
            sync: Default::default(),
        }
    }

    pub fn peer_count(&self) -> usize {
        self.peers.read().len()
    }

    pub fn broadcast_binary(&self, frame: Vec<u8>, exclude_peer: Option<u16>) {
        for p in self.peers.read().values() {
            if Some(p.peer_id) != exclude_peer {
                p.send(&frame);
            }
        }
    }

    fn broadcast_roster(&self) {
        let peers = self.peers.read();
        let roster: Vec<_> = peers
            .values()
            .map(|p| PeerInfoWire {
                peer_id: p.peer_id,
                color_idx: p.color_idx,
                handle: p.handle.clone(),
            })
            .collect();
        let frame = encode_peer_roster(&roster);
        for p in peers.values() {
            p.send(&frame);
        }
    }

    fn broadcast_cursors(&self) {
        let peers = self.peers.read();
        if peers.len() < 2 {
            return;
        }
        let cursors: Vec<_> = peers
            .values()
            .map(|p| PeerCursorWire {
                peer_id: p.peer_id,
                tool_state: p.tool_state,
                world_x: p.world_x,
                world_y: p.world_y,
            })
            .collect();
        let frame = encode_peer_cursors(&cursors);
        for p in peers.values() {
            p.send(&frame);
        }
    }

    fn move_cursor(&self, cursor: PeerCursorWire) {
        let mut peers = self.peers.write();
        let Some(peer) = peers.get_mut(&cursor.peer_id) else {
            return;
        };
        peer.tool_state = cursor.tool_state;
        peer.world_x = cursor.world_x;
        peer.world_y = cursor.world_y;
        drop(peers);
        self.broadcast_binary(encode_peer_cursors(&[cursor]), Some(cursor.peer_id));
    }

    fn snapshot(&self, state: &AppState) -> CoreResult<GraphSnapshot> {
        let mut snap = state.db.read(|conn| {
            let txn = conn.unchecked_transaction()?;
            let project = queries::get_project(&txn, &self.project_id)?
                .filter(|p| p.id == self.project_id)
                .ok_or_else(|| CoreError::NotFound("project".into()))?;
            let boxes = queries::list_boxes(&txn, &project.id)?;
            let edges = queries::list_edges(&txn, &project.id)?;
            let mut box_states = HashMap::with_capacity(boxes.len());
            for b in &boxes {
                box_states.insert(b.id.clone(), queries::box_runtime_summary(&txn, b)?);
            }
            let zone = boxes
                .iter()
                .find_map(|b| b.config["calendar"]["zone"].as_str())
                .unwrap_or("UTC")
                .to_owned();
            Ok(GraphSnapshot {
                project,
                boxes,
                edges,
                box_states,
                box_slots: Default::default(),
                edge_slots: Default::default(),
                zone,
            })
        })?;
        // Do not renumber existing clients when a peer joins after a deletion.
        let mut bs = self.box_slots.write();
        let mut es = self.edge_slots.write();
        if self.peer_count() == 0 {
            bs.0.clear();
            es.0.clear();
        }
        for b in &snap.boxes {
            snap.box_slots.insert(b.id.clone(), bs.assign(&b.id));
        }
        for e in &snap.edges {
            snap.edge_slots.insert(e.id.clone(), es.assign(&e.id));
        }
        Ok(snap)
    }

    fn join(
        &self,
        state: &AppState,
        user: &AuthUser,
        tx: mpsc::Sender<Message>,
        disconnect: CancellationToken,
    ) -> CoreResult<u16> {
        let mut pending = self.sync.lock();
        let snap = self.snapshot(state)?;
        let mut peers = self.peers.write();
        if peers.is_empty() {
            pending.clear();
        }
        let peer_id = (0..=u16::MAX)
            .map(|_| self.next_peer_id.fetch_add(1, Ordering::Relaxed))
            .find(|id| *id != 0 && !peers.contains_key(id))
            .ok_or_else(|| CoreError::QueueFull("room full".into()))?;
        let color_idx = (peer_id % 6) as u8;
        let peer = PeerConn {
            user_id: user.user_id.clone(),
            peer_id,
            graph_rev: snap.project.graph_rev,
            color_idx,
            handle: user.username.chars().take(63).collect(),
            world_x: 0.,
            world_y: 0.,
            tool_state: 0,
            focused_box_id: None,
            tx,
            disconnect,
        };
        // A full authoritative sync also closes the gap between HTTP load and WS upgrade.
        let hello = json!({"op":"hello_sync","self_peer_id":peer_id,"color_idx":color_idx,
            "graph_rev":snap.project.graph_rev,"box_slots":snap.box_slots,"edge_slots":snap.edge_slots,
            "project":snap.project,"boxes":snap.boxes,"edges":snap.edges});
        peer.send(&encode_graph_delta(
            snap.project.graph_rev as u64,
            peer_id.into(),
            &hello.to_string(),
        ));
        for boxes in snap.boxes.chunks(u16::MAX as usize) {
            let batch: Vec<_> = boxes
                .iter()
                .map(|b| {
                    let s = &snap.box_states[&b.id];
                    NodeStateWire {
                        box_slot: snap.box_slots[&b.id],
                        state: s.state,
                        app_flags: s.app_flags,
                        progress: s.progress,
                        gen_seq: s.gen_seq,
                        file_count: s.file_count,
                        last_duration_us: s.last_duration_us,
                        cost_microusd: s.cost_microusd,
                    }
                })
                .collect();
            peer.send(&encode_node_state_batch(&batch));
        }
        peers.insert(peer_id, peer);
        drop(peers);
        self.broadcast_roster();
        self.broadcast_cursors();
        Ok(peer_id)
    }
}

pub fn build_graph_snapshot(state: &AppState, project_id: &str) -> CoreResult<GraphSnapshot> {
    let project = state
        .db
        .read(|conn| queries::get_project(conn, project_id))?
        .ok_or_else(|| CoreError::NotFound("project".into()))?;
    let room = state.ws_hub.room(&project.id);
    let _sync = room.sync.lock();
    room.snapshot(state)
}

pub struct WsHub {
    pub local_keys: crate::access::LocalKeys,
    pub presence: tokio::sync::broadcast::Sender<(String, Value)>,
    rooms: DashMap<String, Arc<ProjectRoom>>,
}

impl WsHub {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            rooms: DashMap::new(),
            local_keys: Default::default(),
            presence: tokio::sync::broadcast::channel(512).0,
        })
    }
    pub fn room(&self, project_id: &str) -> Arc<ProjectRoom> {
        self.rooms
            .entry(project_id.to_string())
            .or_insert_with(|| Arc::new(ProjectRoom::new(project_id.to_string())))
            .clone()
    }
    pub fn disconnect_user(&self, uid: &str, project: Option<&str>) {
        for room in self
            .rooms
            .iter()
            .filter(|r| project.is_none_or(|p| p == r.key()))
        {
            for peer in room.peers.read().values().filter(|p| p.user_id == uid) {
                peer.disconnect.cancel();
            }
        }
    }
    pub fn total_peers(&self) -> usize {
        self.rooms.iter().map(|r| r.peer_count()).sum()
    }

    pub fn notify_graph_delta(
        &self,
        project_id: &str,
        graph_rev: i64,
        actor_peer_id: u32,
        mut delta: Value,
    ) {
        let Some(room) = self.rooms.get(project_id) else {
            return;
        };
        let mut pending = room.sync.lock();
        if room.peer_count() == 0 {
            return;
        }
        for (key, slots) in [("box", &room.box_slots), ("edge", &room.edge_slots)] {
            if let Some(id) = delta[key]["id"].as_str() {
                let slot = slots.write().assign(id);
                delta["slot"] = json!(slot);
                delta[format!("{key}_slot")] = json!(slot);
            }
        }
        if let Some(edges) = delta["edges"].as_array() {
            let mut slots = room.edge_slots.write();
            let restored: HashMap<_, _> = edges
                .iter()
                .filter_map(|e| e["id"].as_str())
                .map(|id| (id, slots.assign(id)))
                .collect();
            delta["edge_slots"] = json!(restored);
        }
        // Group-commit futures can wake out of order. A newly joined peer may
        // also have already seen a committed change in its initial snapshot.
        pending.insert(
            graph_rev,
            encode_graph_delta(graph_rev as u64, actor_peer_id, &delta.to_string()),
        );
        let mut peers = room.peers.write();
        let mut delivered = i64::MAX;
        for p in peers.values_mut() {
            while let Some(frame) = pending.get(&(p.graph_rev + 1)) {
                p.send(frame);
                p.graph_rev += 1;
            }
            if pending.len() > 256 && p.graph_rev < graph_rev {
                p.disconnect.cancel();
            } else {
                delivered = delivered.min(p.graph_rev);
            }
        }
        pending.retain(|rev, _| *rev > delivered);
    }

    pub fn start_fanout(self: &Arc<Self>, state: AppState) {
        let hub = self.clone();
        let mut rx = state.engine.subscribe();
        tokio::spawn(async move {
            let mut nodes: HashMap<String, Vec<NodeStateWire>> = HashMap::new();
            let mut pulses: HashMap<String, Vec<EdgePulseWire>> = HashMap::new();
            let mut tick = tokio::time::interval(Duration::from_millis(10));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                let event = tokio::select! {
                    _=tick.tick()=>{
                        for (id,items) in nodes.drain(){
                            if let Some(room)=hub.rooms.get(&id){
                                for batch in items.chunks(u16::MAX as usize){room.broadcast_binary(encode_node_state_batch(batch),None);}
                            }
                        }
                        for (id,items) in pulses.drain(){
                            if let Some(room)=hub.rooms.get(&id){
                                for batch in items.chunks(u16::MAX as usize){room.broadcast_binary(encode_edge_pulse(batch),None);}
                            }
                        }
                        continue;
                    }
                    result=rx.recv()=>match result {
                        Ok(ev)=>ev,
                        Err(tokio::sync::broadcast::error::RecvError::Closed)=>break,
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_))=>{
                            // Reconnect with an authoritative snapshot after lost state transitions.
                            for room in hub.rooms.iter(){for p in room.peers.read().values(){p.disconnect.cancel();}}
                            nodes.clear(); pulses.clear(); continue;
                        }
                    }
                };
                match event {
                    EngineEvent::BoxState {
                        project_id,
                        box_id,
                        state,
                        app_flags,
                        progress,
                        gen_seq,
                        file_count,
                        last_duration_us,
                        cost_microusd,
                    } => {
                        if let Some(room) = hub.rooms.get(&project_id) {
                            if room.peer_count() == 0 {
                                continue;
                            }
                            let box_slot = room.box_slots.write().assign(&box_id);
                            nodes.entry(project_id).or_default().push(NodeStateWire {
                                box_slot,
                                state,
                                app_flags,
                                progress,
                                gen_seq,
                                file_count,
                                last_duration_us,
                                cost_microusd,
                            });
                        }
                    }
                    EngineEvent::EdgePulse {
                        project_id,
                        edge_id,
                        kind,
                        intensity,
                    } => {
                        if let Some(room) = hub.rooms.get(&project_id) {
                            if room.peer_count() == 0 {
                                continue;
                            }
                            let edge_slot = room.edge_slots.write().assign(&edge_id);
                            pulses.entry(project_id).or_default().push(EdgePulseWire {
                                edge_slot,
                                kind,
                                intensity,
                            });
                        }
                    }
                    EngineEvent::StreamChunk {
                        project_id,
                        box_id,
                        kind,
                        text,
                    } => {
                        if let Some(room) = hub.rooms.get(&project_id) {
                            if let Some(&slot) = room.box_slots.read().0.get(&box_id) {
                                stream_frames(slot, kind, &text, |frame| {
                                    for p in room.peers.read().values() {
                                        if p.focused_box_id.as_deref() == Some(&box_id) {
                                            p.send(&frame);
                                        }
                                    }
                                });
                            }
                        }
                    }
                    EngineEvent::EventAppended { .. } => {}
                }
            }
        });
        let hub = self.clone();
        tokio::spawn(async move {
            let m = &state.engine.metrics;
            let mut tick = tokio::time::interval(Duration::from_millis(500));
            let mut last = Instant::now();
            let mut bytes = m.bytes_written_total.load(Ordering::Relaxed);
            loop {
                tick.tick().await;
                let now = Instant::now();
                let total = m.bytes_written_total.load(Ordering::Relaxed);
                let rate = (total.saturating_sub(bytes) as f64
                    / now.duration_since(last).as_secs_f64()) as u64;
                bytes = total;
                last = now;
                if hub.total_peers() == 0 {
                    continue;
                }
                let (_, p95, _) = m.dispatch_us.percentiles();
                let frame = encode_host_telemetry(
                    p95.min(u32::MAX.into()) as u32,
                    m.active_workers
                        .load(Ordering::Relaxed)
                        .min(u16::MAX.into()) as u16,
                    m.queued_triggers
                        .load(Ordering::Relaxed)
                        .min(u16::MAX.into()) as u16,
                    (state.db.wal_size_bytes() / 1024).min(u32::MAX.into()) as u32,
                    m.rss_mb(),
                    rate,
                );
                for room in hub.rooms.iter() {
                    if room.peer_count() > 0 {
                        room.broadcast_binary(frame.clone(), None);
                    }
                }
            }
        });
    }
}

fn stream_frames(slot: u32, kind: u8, mut text: &str, mut send: impl FnMut(Vec<u8>)) {
    while !text.is_empty() {
        let mut end = text.len().min(u16::MAX as usize);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        send(encode_stream_chunk(slot, kind, &text[..end]));
        text = &text[end..];
    }
}

fn origin_allowed(headers: &HeaderMap, public_url: &str, allow_missing: bool) -> bool {
    if headers
        .get("sec-fetch-site")
        .is_some_and(|v| v != "same-origin" && v != "none")
    {
        return false;
    }
    let Some(origin) = headers.get(ORIGIN) else {
        return allow_missing;
    };
    let Ok(origin) = origin.to_str() else {
        return false;
    };
    if origin.eq_ignore_ascii_case(public_url.trim_end_matches('/')) {
        return true;
    }
    let Some(host) = headers.get(HOST).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let scheme = if public_url.starts_with("https://") {
        "https"
    } else {
        "http"
    };
    origin.eq_ignore_ascii_case(&format!("{scheme}://{host}"))
}

pub async fn ws_project_handler(
    ws: WebSocketUpgrade,
    Path(project_id): Path<String>,
    headers: HeaderMap,
    State(state): State<AppState>,
) -> impl IntoResponse {
    let auth = headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let cookie = headers
        .get(COOKIE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let user = match authenticate_headers(&state, auth.as_deref(), cookie.as_deref()).await {
        Ok(user) => user,
        Err(e) => return e.into_response(),
    };
    if !origin_allowed(
        &headers,
        &state.config.public_url,
        user.via_api_token || state.no_auth_local,
    ) {
        return ApiError::forbidden("invalid WebSocket origin").into_response();
    }
    if let Err(e) = user.require_scope("projects:read") {
        return e.into_response();
    }
    let Ok(Some(project)) = state
        .db
        .read(|conn| queries::get_project(conn, &project_id))
    else {
        return ApiError::not_found("project not found").into_response();
    };
    if let Err(e) = crate::access::check(&state, &user, &project.id, false) {
        return e.into_response();
    }
    ws.max_message_size(1024 * 1024)
        .max_frame_size(1024 * 1024)
        .on_upgrade(move |socket| {
            handle_ws_connection(socket, project.id, user, state, auth, cookie)
        })
}

// Accept both the original one-byte client prefix and the four-byte spec header.
fn command_payload(bytes: &[u8]) -> Option<(u32, &[u8])> {
    for start in [1, 4] {
        if start == 4 && bytes.get(1..4) != Some(&[0, 0, 0]) {
            continue;
        }
        let Some(header) = bytes.get(start..start + 8) else {
            continue;
        };
        let id = u32::from_le_bytes(header[..4].try_into().ok()?);
        let len = u32::from_le_bytes(header[4..].try_into().ok()?) as usize;
        if bytes.len() == start + 8 + len {
            return Some((id, &bytes[start + 8..]));
        }
    }
    None
}

async fn handle_ws_connection(
    socket: WebSocket,
    project_id: String,
    user: AuthUser,
    state: AppState,
    auth: Option<String>,
    cookie: Option<String>,
) {
    let room = state.ws_hub.room(&project_id);
    let (tx, mut rx) = mpsc::channel(256);
    let disconnect = CancellationToken::new();
    let Ok(peer_id) = room.join(&state, &user, tx.clone(), disconnect.clone()) else {
        return;
    };
    let (mut sink, mut stream) = socket.split();
    let mut writer = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if sink.send(msg).await.is_err() {
                break;
            }
        }
    });
    let mut history = History::default();
    // Forward the leading sample immediately, then coalesce bursts per sender.
    // No polling idle rooms, and the final pointer position is never discarded.
    let cursor_period = Duration::from_nanos(1_000_000_000 / 30);
    let mut next_cursor = tokio::time::Instant::now();
    let mut pending_cursor = None;
    let mut verify = tokio::time::interval(Duration::from_secs(2));
    verify.tick().await;
    let reauthenticate = || async {
        let current = authenticate_headers(&state, auth.as_deref(), cookie.as_deref())
            .await
            .ok()?;
        if current.user_id != user.user_id || !current.has_scope("projects:read") {
            return None;
        }
        state
            .db
            .read(|conn| queries::get_project(conn, &project_id))
            .ok()??;
        crate::access::check(&state, &current, &project_id, false).ok()?;
        Some(current)
    };
    loop {
        let msg = tokio::select! {
            _=disconnect.cancelled()=>break,
            _=&mut writer=>break,
            _=tokio::time::sleep_until(next_cursor), if pending_cursor.is_some()=>{
                room.move_cursor(pending_cursor.take().unwrap());
                next_cursor=tokio::time::Instant::now()+cursor_period;
                continue;
            }
            _=verify.tick()=>{if reauthenticate().await.is_none(){break;}continue;}
            next=stream.next()=>match next {Some(Ok(msg))=>msg,_=>break},
        };
        let bytes = match msg {
            Message::Binary(b) if !b.is_empty() => b,
            Message::Close(_) => break,
            _ => continue,
        };
        match bytes[0] {
            // The authenticated account, not an untrusted HELLO string, owns the handle.
            ws_c2s::HELLO => {} // The initial sync and roster are sent on upgrade.
            ws_c2s::CURSOR_MOVE => {
                let offset = match bytes.len() {
                    10 => 1,
                    11 => 1,
                    14 => 4,
                    _ => continue,
                };
                let i = bytes.len() - 8;
                let x = f32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
                let y = f32::from_le_bytes(bytes[i + 4..].try_into().unwrap());
                if x.is_finite() && y.is_finite() {
                    let cursor = PeerCursorWire {
                        peer_id,
                        tool_state: bytes[offset],
                        world_x: x,
                        world_y: y,
                    };
                    let now = tokio::time::Instant::now();
                    if now >= next_cursor {
                        pending_cursor = None;
                        room.move_cursor(cursor);
                        next_cursor = now + cursor_period;
                    } else {
                        pending_cursor = Some(cursor);
                    }
                }
            }
            ws_c2s::ACTION_PREVIEW if (3..=16384).contains(&bytes.len()) => {
                let start = if bytes.len() >= 6
                    && bytes.len() % 12 == 6
                    && matches!(bytes[1..4], [0, 1, 0] | [0, 0, 0])
                {
                    4
                } else {
                    1
                };
                if bytes.len() != start + 2 + 12 * bytes[start + 1] as usize {
                    continue;
                }
                if bytes[start] > 2
                    || bytes[start + 2..].chunks_exact(12).any(|item| {
                        !f32::from_le_bytes(item[4..8].try_into().unwrap()).is_finite()
                            || !f32::from_le_bytes(item[8..12].try_into().unwrap()).is_finite()
                    })
                {
                    continue;
                }
                room.broadcast_binary(
                    encode_peer_action_preview(peer_id, &bytes[start..]),
                    Some(peer_id),
                );
            }
            ws_c2s::FOCUS_BOX => {
                let focus = {
                    let slots = room.box_slots.read();
                    match bytes.len() {
                        5 | 8 => {
                            let slot =
                                u32::from_le_bytes(bytes[bytes.len() - 4..].try_into().unwrap());
                            slots
                                .0
                                .iter()
                                .find(|(_, s)| **s == slot)
                                .map(|(id, _)| (id.clone(), slot))
                        }
                        n if n >= 3
                            && u16::from_le_bytes([bytes[1], bytes[2]]) as usize == n - 3 =>
                        {
                            std::str::from_utf8(&bytes[3..])
                                .ok()
                                .and_then(|id| slots.0.get(id).map(|s| (id.to_owned(), *s)))
                        }
                        _ => None,
                    }
                };
                if let Some(p) = room.peers.write().get_mut(&peer_id) {
                    p.focused_box_id = focus.as_ref().map(|(id, _)| id.clone());
                    if let Some((id, slot)) = focus {
                        // A token stream can contain thousands of tiny chunks.
                        // Merge adjacent chunks so replay fits the bounded send queue.
                        let mut buffer = String::new();
                        let mut kind = 0;
                        for (next, text) in state.engine.stream_snapshot(&id) {
                            if next != kind {
                                stream_frames(slot, kind, &buffer, |frame| p.send(&frame));
                                buffer.clear();
                                kind = next;
                            }
                            buffer.push_str(&text);
                        }
                        stream_frames(slot, kind, &buffer, |frame| p.send(&frame));
                    }
                }
            }
            ws_c2s::GRAPH_CMD => {
                let Some((id, payload)) = command_payload(&bytes) else {
                    break;
                };
                let Some(current) = reauthenticate().await else {
                    break;
                };
                let result = match serde_json::from_slice(payload) {
                    Ok(cmd) => execute(&state, &room, &current, peer_id, &mut history, cmd).await,
                    Err(e) => Err(CoreError::Json(e)),
                };
                let frame = match result {
                    Ok(detail) => encode_cmd_ack(id, 0, &detail),
                    Err(e) => encode_cmd_ack(
                        id,
                        match e {
                            CoreError::Conflict(_) => 1,
                            CoreError::CycleDetected(_) => 2,
                            _ => 3,
                        },
                        &e.to_string(),
                    ),
                };
                if tx.try_send(Message::Binary(frame)).is_err() {
                    break;
                }
            }
            _ => {}
        }
    }
    room.peers.write().remove(&peer_id);
    room.broadcast_roster();
    writer.abort();
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq)]
struct MoveItem {
    box_id: String,
    x: f64,
    y: f64,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum GraphCommand {
    MoveBoxes {
        moves: Vec<MoveItem>,
    },
    #[serde(alias = "add_box")]
    CreateBox {
        app_id: String,
        name: Option<String>,
        #[serde(default, alias = "pos_x")]
        x: f64,
        #[serde(default, alias = "pos_y")]
        y: f64,
        #[serde(alias = "config_json")]
        config: Option<Value>,
        #[serde(default)]
        fan_in_policy: FanInPolicy,
    },
    DeleteBox {
        box_id: String,
        expected_config_rev: Option<i64>,
    },
    RenameBox {
        box_id: String,
        name: String,
        expected_config_rev: Option<i64>,
    },
    ToggleBox {
        box_id: String,
        enabled: Option<bool>,
        expected_config_rev: Option<i64>,
    },
    #[serde(alias = "update_box")]
    UpdateConfig {
        box_id: String,
        expected_config_rev: i64,
        #[serde(alias = "config_json")]
        config: Option<Value>,
        name: Option<String>,
        enabled: Option<bool>,
        fan_in_policy: Option<FanInPolicy>,
    },
    #[serde(alias = "add_edge")]
    CreateEdge {
        source_box_id: String,
        source_port: String,
        dest_box_id: String,
        dest_port: String,
        kind: Option<EdgeKind>,
        alias: Option<String>,
        filename_filter: Option<String>,
        media_type_filter: Option<String>,
    },
    UpdateEdge {
        edge_id: String,
        alias: Option<String>,
        enabled: Option<bool>,
        #[serde(default, deserialize_with = "nullable_filter")]
        filename_filter: Option<Option<String>>,
        #[serde(default, deserialize_with = "nullable_filter")]
        media_type_filter: Option<Option<String>>,
    },
    DeleteEdge {
        edge_id: String,
    },
    #[serde(alias = "run")]
    RunBox {
        box_id: String,
        idempotency_key: Option<String>,
        expected_config_rev: Option<i64>,
        #[serde(alias = "payload")]
        form_payload: Option<Value>,
    },
    #[serde(alias = "cancel")]
    CancelExec {
        #[serde(alias = "exec_id", alias = "run_id")]
        execution_id: String,
    },
    #[serde(alias = "retry")]
    RetryExec {
        #[serde(alias = "exec_id", alias = "run_id")]
        execution_id: String,
    },
    #[serde(alias = "submit")]
    SubmitHitl {
        #[serde(alias = "exec_id", alias = "run_id")]
        execution_id: String,
        #[serde(alias = "form_payload")]
        payload: Value,
    },
    Undo,
    Redo,
}

fn nullable_filter<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

#[derive(Clone)]
enum Inverse {
    Move {
        expected: Vec<MoveItem>,
        target: Vec<MoveItem>,
    },
    Config {
        expected_rev: i64,
        target: BoxNode,
    },
    RemoveBox(BoxNode, Vec<Edge>),
    RestoreBox(BoxNode, Vec<Edge>, Vec<AssetDraft>),
    RemoveEdge(Edge),
    RestoreEdge(Edge),
    EditEdge {
        expected: Edge,
        target: Edge,
    },
}

#[derive(Default)]
struct History {
    undo: VecDeque<Inverse>,
    redo: VecDeque<Inverse>,
}

struct Change {
    rev: i64,
    delta: Value,
    inverse: Inverse,
}

fn project_box(conn: &Connection, pid: &str, id: &str) -> CoreResult<BoxNode> {
    queries::get_box(conn, id)?
        .filter(|b| b.project_id == pid)
        .ok_or_else(|| CoreError::NotFound("box".into()))
}

fn project_edge(conn: &Connection, pid: &str, id: &str) -> CoreResult<Edge> {
    queries::get_edge(conn, id)?
        .filter(|e| e.project_id == pid)
        .ok_or_else(|| CoreError::NotFound("edge".into()))
}

fn conflict() -> CoreError {
    CoreError::Conflict("entity changed since this edit".into())
}

fn move_boxes(
    conn: &Connection,
    pid: &str,
    target: Vec<MoveItem>,
    expected: Option<Vec<MoveItem>>,
) -> CoreResult<Change> {
    let mut seen = HashSet::new();
    let mut before = Vec::with_capacity(target.len());
    let mut tuples = Vec::with_capacity(target.len());
    for m in &target {
        if !seen.insert(&m.box_id) || !(m.x as f32).is_finite() || !(m.y as f32).is_finite() {
            return Err(CoreError::Validation("invalid or duplicate move".into()));
        }
        let b = project_box(conn, pid, &m.box_id)?;
        before.push(MoveItem {
            box_id: b.id,
            x: b.pos_x,
            y: b.pos_y,
        });
        tuples.push((m.box_id.clone(), m.x, m.y));
    }
    if expected.is_some_and(|e| e != before) {
        return Err(conflict());
    }
    let rev = queries::move_boxes(conn, pid, &tuples)?;
    Ok(Change {
        rev,
        delta: json!({"op":"move_boxes","moves":target}),
        inverse: Inverse::Move {
            expected: target,
            target: before,
        },
    })
}

fn edit_box(
    conn: &Connection,
    b: BoxNode,
    expected: Option<i64>,
    config: Option<Value>,
    name: Option<String>,
    fan: Option<FanInPolicy>,
    enabled: Option<bool>,
) -> CoreResult<Change> {
    if name.as_ref().is_some_and(|n| n.trim().is_empty()) {
        return Err(CoreError::Validation("empty box name".into()));
    }
    let (updated, rev) = queries::update_box_config(
        conn,
        &b.id,
        expected,
        config.as_ref().unwrap_or(&b.config),
        name.as_deref(),
        fan,
        enabled,
    )?;
    Ok(Change {
        rev,
        delta: json!({"op":"update_box","box":updated}),
        inverse: Inverse::Config {
            expected_rev: updated.config_rev,
            target: b,
        },
    })
}

fn incident(conn: &Connection, b: &BoxNode) -> CoreResult<Vec<Edge>> {
    Ok(queries::list_edges(conn, &b.project_id)?
        .into_iter()
        .filter(|e| e.source_box_id == b.id || e.dest_box_id == b.id)
        .collect())
}

fn remove_box(conn: &Connection, b: BoxNode, edges: Vec<Edge>) -> CoreResult<Change> {
    // Deleting drops the uploads and the link to the latest result. Keep both
    // so that undo gives back the box as it was.
    let drafts = queries::list_asset_drafts(conn, &b.id)?;
    let (_, rev) = queries::tombstone_box(conn, &b.id)?;
    Ok(Change {
        rev,
        delta: json!({"op":"delete_box","box_id":b.id}),
        inverse: Inverse::RestoreBox(b, edges, drafts),
    })
}

fn remove_edge(conn: &Connection, e: Edge) -> CoreResult<Change> {
    let (_, rev) = queries::delete_edge(conn, &e.id)?;
    Ok(Change {
        rev,
        delta: json!({"op":"delete_edge","edge_id":e.id}),
        inverse: Inverse::RestoreEdge(e),
    })
}

fn restore_edge(conn: &Connection, pid: &str, e: &Edge) -> CoreResult<()> {
    project_box(conn, pid, &e.source_box_id)?;
    project_box(conn, pid, &e.dest_box_id)?;
    dag::validate_no_cycle(
        &queries::list_edges(conn, pid)?,
        &e.source_box_id,
        &e.dest_box_id,
    )?;
    if conn.execute("UPDATE edges SET deleted_at=NULL, enabled=?1 WHERE id=?2 AND project_id=?3 AND deleted_at IS NOT NULL",
        params![e.enabled,e.id,pid])?!=1{return Err(conflict());}
    Ok(())
}

fn edit_edge(
    conn: &Connection,
    e: Edge,
    alias: Option<&str>,
    filename: Option<Option<&str>>,
    media: Option<Option<&str>>,
    enabled: Option<bool>,
) -> CoreResult<Change> {
    let (updated, rev) = queries::update_edge(conn, &e.id, alias, filename, media, enabled)?;
    Ok(Change {
        rev,
        delta: json!({"op":"update_edge","edge":updated}),
        inverse: Inverse::EditEdge {
            expected: updated,
            target: e,
        },
    })
}

// Inverses are internal only; a client must never supply a tombstone or bypass validation.
fn apply_inverse(conn: &Connection, pid: &str, action: Inverse) -> CoreResult<Change> {
    match action {
        Inverse::Move { expected, target } => move_boxes(conn, pid, target, Some(expected)),
        Inverse::Config {
            expected_rev,
            target,
        } => {
            let current = project_box(conn, pid, &target.id)?;
            edit_box(
                conn,
                current,
                Some(expected_rev),
                Some(target.config),
                Some(target.name),
                Some(target.fan_in_policy),
                Some(target.enabled),
            )
        }
        Inverse::RemoveBox(expected, edges) => {
            let b = project_box(conn, pid, &expected.id)?;
            if b.config_rev != expected.config_rev
                || b.pos_x != expected.pos_x
                || b.pos_y != expected.pos_y
                || serde_json::to_value(incident(conn, &b)?)? != serde_json::to_value(&edges)?
            {
                return Err(conflict());
            }
            remove_box(conn, b, edges)
        }
        Inverse::RestoreBox(b, edges, drafts) => {
            if conn.execute("UPDATE boxes SET deleted_at=NULL, enabled=?1,
                current_generation_id=(SELECT id FROM generations WHERE id=?5 AND box_id=?2 AND lifecycle='committed'),
                last_success_generation_id=(SELECT id FROM generations WHERE id=?6 AND box_id=?2 AND lifecycle='committed')
                WHERE id=?2 AND project_id=?3 AND deleted_at IS NOT NULL AND config_rev=?4",
                params![b.enabled,b.id,pid,b.config_rev,b.current_generation_id,b.last_success_generation_id])?!=1{return Err(conflict());}
            for d in &drafts {
                queries::upsert_asset_draft(conn, d)?;
            }
            if b.app_id == "timer" {
                queries::sync_timer_schedule_from_config(conn, &b.id, &b.config, b.enabled)?;
            }
            for e in &edges {
                restore_edge(conn, pid, e)?;
            }
            let restored = project_box(conn, pid, &b.id)?;
            let rev = queries::bump_project_graph_rev(conn, pid)?;
            Ok(Change {
                rev,
                delta: json!({"op":"create_box","box":restored,"edges":edges}),
                inverse: Inverse::RemoveBox(restored, edges),
            })
        }
        Inverse::RemoveEdge(expected) => {
            let e = project_edge(conn, pid, &expected.id)?;
            if serde_json::to_value(&e)? != serde_json::to_value(expected)? {
                return Err(conflict());
            }
            remove_edge(conn, e)
        }
        Inverse::RestoreEdge(e) => {
            restore_edge(conn, pid, &e)?;
            let rev = queries::bump_project_graph_rev(conn, pid)?;
            Ok(Change {
                rev,
                delta: json!({"op":"create_edge","edge":e}),
                inverse: Inverse::RemoveEdge(e),
            })
        }
        Inverse::EditEdge { expected, target } => {
            let e = project_edge(conn, pid, &expected.id)?;
            if serde_json::to_value(&e)? != serde_json::to_value(expected)? {
                return Err(conflict());
            }
            edit_edge(
                conn,
                e,
                Some(&target.alias),
                Some(target.filename_filter.as_deref()),
                Some(target.media_type_filter.as_deref()),
                Some(target.enabled),
            )
        }
    }
}

fn edit(conn: &Connection, pid: &str, apps: &AppRegistry, cmd: GraphCommand) -> CoreResult<Change> {
    use GraphCommand::*;
    match cmd {
        MoveBoxes { moves } => move_boxes(conn, pid, moves, None),
        CreateBox {
            app_id,
            name,
            x,
            y,
            config,
            fan_in_policy,
        } => {
            let app = apps
                .get(&app_id)
                .ok_or_else(|| CoreError::Validation("unknown app_id".into()))?;
            let cfg = match config {
                Some(raw) => app
                    .validate_config(&raw)
                    .map_err(|e| CoreError::Validation(e.to_string()))?,
                None => app.default_config(),
            };
            let name = name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| app.name().into());
            if !(x as f32).is_finite() || !(y as f32).is_finite() {
                return Err(CoreError::Validation("invalid position".into()));
            }
            let (b, rev) = queries::create_box(
                conn,
                pid,
                &name,
                &app_id,
                app.version().into(),
                &cfg,
                x,
                y,
                fan_in_policy,
            )?;
            Ok(Change {
                rev,
                delta: json!({"op":"create_box","box":b}),
                inverse: Inverse::RemoveBox(b, vec![]),
            })
        }
        RenameBox {
            box_id,
            name,
            expected_config_rev,
        } => edit_box(
            conn,
            project_box(conn, pid, &box_id)?,
            expected_config_rev,
            None,
            Some(name),
            None,
            None,
        ),
        ToggleBox {
            box_id,
            enabled,
            expected_config_rev,
        } => {
            let b = project_box(conn, pid, &box_id)?;
            let enabled = enabled.unwrap_or(!b.enabled);
            edit_box(
                conn,
                b,
                expected_config_rev,
                None,
                None,
                None,
                Some(enabled),
            )
        }
        UpdateConfig {
            box_id,
            config,
            name,
            enabled,
            fan_in_policy,
            expected_config_rev,
        } => {
            let b = project_box(conn, pid, &box_id)?;
            if b.config_rev != expected_config_rev {
                return Err(conflict());
            }
            let cfg = if let Some(raw) = config {
                let app = apps
                    .get(&b.app_id)
                    .ok_or_else(|| CoreError::Validation("unknown app".into()))?;
                Some(
                    app.validate_config(&raw)
                        .map_err(|e| CoreError::Validation(e.to_string()))?,
                )
            } else {
                None
            };
            edit_box(
                conn,
                b,
                Some(expected_config_rev),
                cfg,
                name,
                fan_in_policy,
                enabled,
            )
        }
        DeleteBox {
            box_id,
            expected_config_rev,
        } => {
            let b = project_box(conn, pid, &box_id)?;
            if expected_config_rev.is_some_and(|r| b.config_rev != r) {
                return Err(conflict());
            }
            let edges = incident(conn, &b)?;
            remove_box(conn, b, edges)
        }
        CreateEdge {
            source_box_id,
            source_port,
            dest_box_id,
            dest_port,
            kind,
            alias,
            filename_filter,
            media_type_filter,
        } => {
            let (e, rev) = queries::create_edge(
                conn,
                pid,
                &source_box_id,
                &source_port,
                &dest_box_id,
                &dest_port,
                kind.unwrap_or(EdgeKind::Data),
                alias.as_deref(),
                filename_filter.as_deref(),
                media_type_filter.as_deref(),
            )?;
            Ok(Change {
                rev,
                delta: json!({"op":"create_edge","edge":e}),
                inverse: Inverse::RemoveEdge(e),
            })
        }
        DeleteEdge { edge_id } => remove_edge(conn, project_edge(conn, pid, &edge_id)?),
        UpdateEdge {
            edge_id,
            alias,
            enabled,
            filename_filter,
            media_type_filter,
        } => edit_edge(
            conn,
            project_edge(conn, pid, &edge_id)?,
            alias.as_deref(),
            filename_filter.as_ref().map(|s| s.as_deref()),
            media_type_filter.as_ref().map(|s| s.as_deref()),
            enabled,
        ),
        _ => Err(CoreError::Validation("not an edit".into())),
    }
}

fn record_edit(conn: &Connection, project: &str, user: &str, change: &Change) -> CoreResult<()> {
    queries::append_event(
        conn,
        project,
        change.delta["box"]["id"].as_str(),
        None,
        None,
        Some(user),
        "graph.edited",
        None,
        None,
        &json!({"op":change.delta["op"],"graph_rev":change.rev,"edge_id":change.delta["edge"]["id"]}),
    )?;
    Ok(())
}

/// Apply an HTTP batch under the same writer savepoint and edit rules as WS commands.
pub(crate) async fn patch_graph(
    state: &AppState,
    project: String,
    user: String,
    body: Value,
) -> CoreResult<()> {
    let expected = body
        .get("expected_graph_rev")
        .map(|v| serde_json::from_value::<i64>(v.clone()))
        .transpose()?;
    let ops = body
        .get("operations")
        .or_else(|| body.get("commands"))
        .cloned()
        .unwrap_or_else(|| json!([body]));
    let commands: Vec<GraphCommand> = serde_json::from_value(ops)?;
    if commands.is_empty() || commands.len() > 1024 {
        return Err(CoreError::Validation(
            "expected 1 to 1024 graph edits".into(),
        ));
    }
    let apps = state.apps.clone();
    let (pid, deltas) = state
        .db
        .write(move |conn| {
            let p = queries::get_project(conn, &project)?
                .ok_or_else(|| CoreError::NotFound("project".into()))?;
            if expected.is_some_and(|rev| rev != p.graph_rev) {
                return Err(CoreError::Conflict("stale graph revision".into()));
            }
            let mut deltas = Vec::new();
            for command in commands {
                let change = edit(conn, &p.id, &apps, command)?;
                record_edit(conn, &p.id, &user, &change)?;
                deltas.push((change.rev, change.delta));
            }
            Ok((p.id, deltas))
        })
        .await?;
    for (rev, delta) in deltas {
        state.ws_hub.notify_graph_delta(&pid, rev, 0, delta);
    }
    state.engine.wake_timers();
    Ok(())
}

async fn execute(
    state: &AppState,
    room: &ProjectRoom,
    user: &AuthUser,
    peer_id: u16,
    history: &mut History,
    cmd: GraphCommand,
) -> CoreResult<String> {
    use GraphCommand::*;
    let scope = match &cmd {
        RunBox { .. } | SubmitHitl { .. } | RetryExec { .. } => "runs:trigger",
        CancelExec { .. } => "runs:cancel",
        _ => "projects:write",
    };
    if !user.has_scope(scope) {
        return Err(CoreError::Unauthorized(format!("missing scope {scope}")));
    }
    let pid = &room.project_id;
    if !state
        .db
        .read(|c| crate::access::allows(c, user, pid, true))?
    {
        return Err(CoreError::Unauthorized("write grant required".into()));
    }
    if let CancelExec { execution_id }
    | RetryExec { execution_id }
    | SubmitHitl { execution_id, .. } = &cmd
    {
        state
            .db
            .read(|conn| queries::get_execution(conn, execution_id))?
            .filter(|e| &e.project_id == pid)
            .ok_or_else(|| CoreError::NotFound("execution".into()))?;
    }
    match cmd {
        RunBox {
            box_id,
            idempotency_key,
            expected_config_rev,
            form_payload,
        } => {
            state.db.read(|conn| project_box(conn, pid, &box_id))?;
            if let Some(ref payload) = form_payload {
                crate::routes::api::validate_json_uploads(payload)
                    .map_err(|e| CoreError::Validation(e.message))?;
            }
            let accepted = state
                .engine
                .run_box(RunRequest {
                    box_id,
                    idempotency_key,
                    expected_config_rev,
                    form_payload,
                    actor_user_id: Some(user.user_id.clone()),
                    cause: TriggerCause::Manual,
                })
                .await?;
            return Ok(accepted.execution_id);
        }
        CancelExec { execution_id } => {
            return state
                .engine
                .cancel_execution(&execution_id, Some(user.user_id.clone()))
                .await;
        }
        RetryExec { execution_id } => {
            return Ok(state
                .engine
                .retry_exact_inputs(&execution_id, Some(user.user_id.clone()))
                .await?
                .execution_id)
        }
        SubmitHitl {
            execution_id,
            payload,
        } => {
            crate::routes::api::validate_json_uploads(&payload)
                .map_err(|e| CoreError::Validation(e.message))?;
            state
                .engine
                .submit_hitl_execution(&execution_id, payload, Some(user.user_id.clone()))
                .await?;
            return Ok("ok".into());
        }
        MoveBoxes { ref moves } if moves.is_empty() => return Ok("ok".into()),
        _ => {}
    }
    let undo = matches!(cmd, Undo);
    let redo = matches!(cmd, Redo);
    let inverse = if undo {
        history.undo.back()
    } else if redo {
        history.redo.back()
    } else {
        None
    }
    .cloned();
    if (undo || redo) && inverse.is_none() {
        return Ok("ok".into());
    }
    let apps = state.apps.clone();
    let project = pid.clone();
    let actor = user.user_id.clone();
    let change = state
        .db
        .write(move |conn| {
            if !queries::get_project(conn, &project)?.is_some_and(|p| p.id == project) {
                return Err(CoreError::NotFound("project".into()));
            }
            let change = match inverse {
                Some(action) => apply_inverse(conn, &project, action),
                None => edit(conn, &project, &apps, cmd),
            }?;
            record_edit(conn, &project, &actor, &change)?;
            Ok(change)
        })
        .await?;
    // Only consume history after a successful commit. Undo creates a new config
    // version, so advance the previous inverse only across our own revision.
    if undo || redo {
        let stack = if undo {
            &mut history.undo
        } else {
            &mut history.redo
        };
        if let Some(Inverse::Config { target, .. }) = stack.pop_back() {
            let rev = change.delta["box"]["config_rev"]
                .as_i64()
                .unwrap_or_default();
            for entry in stack.iter_mut().rev() {
                match entry {
                    Inverse::Config {
                        expected_rev,
                        target: prior,
                    } if prior.id == target.id => {
                        if *expected_rev == target.config_rev {
                            *expected_rev = rev;
                        }
                        break;
                    }
                    Inverse::RemoveBox(prior, _) if prior.id == target.id => {
                        if prior.config_rev == target.config_rev {
                            prior.config_rev = rev;
                        }
                        break;
                    }
                    _ => {}
                }
            }
        }
    } else {
        history.redo.clear();
    }
    let stack = if undo {
        &mut history.redo
    } else {
        &mut history.undo
    };
    if stack.len() >= 100 {
        stack.pop_front();
    }
    stack.push_back(change.inverse);
    if change.delta["box"]["app_id"] == "timer" || change.delta["op"] == "delete_box" {
        state.engine.wake_timers();
    }
    let detail = match change.delta["op"].as_str() {
        Some("create_box") => change.delta["box"]["id"].as_str(),
        Some("create_edge") => change.delta["edge"]["id"].as_str(),
        _ => None,
    }
    .unwrap_or("ok")
    .to_owned();
    state
        .ws_hub
        .notify_graph_delta(pid, change.rev, peer_id.into(), change.delta);
    Ok(detail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use auto_core::{engine::Engine, vault::sha256_hex, CoreConfig};
    use tokio_tungstenite::{
        connect_async,
        tungstenite::{client::IntoClientRequest, Message as ClientMessage},
    };

    #[test]
    fn binary_prefixes_utf8_and_origin() {
        for mut frame in [vec![ws_c2s::GRAPH_CMD], vec![ws_c2s::GRAPH_CMD, 0, 0, 0]] {
            frame.extend_from_slice(&42u32.to_le_bytes());
            frame.extend_from_slice(&2u32.to_le_bytes());
            frame.extend_from_slice(b"{}");
            assert_eq!(command_payload(&frame), Some((42, b"{}".as_slice())));
            frame.pop();
            assert!(command_payload(&frame).is_none());
        }
        let text = "λ".repeat(32768);
        let mut output = String::new();
        stream_frames(0, 1, &text, |f| {
            output.push_str(std::str::from_utf8(&f[12..]).unwrap())
        });
        assert_eq!(text, output);
        let mut h = HeaderMap::new();
        h.insert(HOST, "app.local".parse().unwrap());
        let url = "https://app.local";
        assert!(!origin_allowed(&h, url, false));
        h.insert(ORIGIN, "https://app.local.evil.test".parse().unwrap());
        assert!(!origin_allowed(&h, url, false));
        h.insert(ORIGIN, url.parse().unwrap());
        assert!(origin_allowed(&h, url, false));
        h.insert("sec-fetch-site", "cross-site".parse().unwrap());
        assert!(!origin_allowed(&h, url, false));
    }

    #[test]
    fn guarded_undo_and_dag_restore() -> CoreResult<()> {
        let c = Connection::open_in_memory()?;
        auto_core::db::schema::migrate(&c)?;
        let pid = queries::create_project(&c, "p", "p", None)?.id;
        let create = |name| {
            queries::create_box(
                &c,
                &pid,
                name,
                "input_form",
                1,
                &json!({}),
                0.,
                0.,
                FanInPolicy::Fifo,
            )
        };
        let (a, _) = create("a")?;
        let (b, _) = create("b")?;
        assert!(project_box(&c, "other", &a.id).is_err());
        let movement = move_boxes(
            &c,
            &pid,
            vec![MoveItem {
                box_id: a.id.clone(),
                x: 2.,
                y: 3.,
            }],
            None,
        )?;
        let undo = apply_inverse(&c, &pid, movement.inverse)?;
        assert_eq!(project_box(&c, &pid, &a.id)?.pos_x, 0.);
        let redo = apply_inverse(&c, &pid, undo.inverse)?;
        queries::move_boxes(&c, &pid, &[(a.id.clone(), 5., 6.)])?;
        assert!(matches!(
            apply_inverse(&c, &pid, redo.inverse),
            Err(CoreError::Conflict(_))
        ));
        let rename = edit_box(&c, a.clone(), Some(1), None, Some("x".into()), None, None)?;
        queries::update_box_config(&c, &a.id, Some(2), &json!({}), Some("other"), None, None)?;
        assert!(matches!(
            apply_inverse(&c, &pid, rename.inverse),
            Err(CoreError::Conflict(_))
        ));
        let edge = |src: &str, dst: &str| {
            queries::create_edge(
                &c,
                &pid,
                src,
                "out",
                dst,
                "in",
                EdgeKind::Data,
                None,
                None,
                None,
            )
        };
        let (e, _) = edge(&a.id, &b.id)?;
        c.execute(
            "INSERT INTO asset_drafts(id,box_id,display_name,op,sha256,rel_path,created_at) VALUES('d',?,'counts.json','upsert','aa','drafts/x/d',1)",
            [&b.id],
        )?;
        let deleted = remove_box(&c, b.clone(), vec![e.clone()])?;
        assert!(queries::get_edge(&c, &e.id)?.is_none());
        assert!(queries::list_asset_drafts(&c, &b.id)?.is_empty());
        apply_inverse(&c, &pid, deleted.inverse)?;
        assert!(queries::get_edge(&c, &e.id)?.is_some());
        assert_eq!(
            queries::list_asset_drafts(&c, &b.id)?[0].display_name,
            "counts.json"
        );
        let removed = remove_edge(&c, e)?;
        edge(&b.id, &a.id)?;
        assert!(matches!(
            apply_inverse(&c, &pid, removed.inverse),
            Err(CoreError::CycleDetected(_))
        ));
        Ok(())
    }

    #[tokio::test]
    async fn live_socket_sync_edit_telemetry_and_revocation() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let config = CoreConfig {
            data_dir: dir.path().to_owned(),
            ..CoreConfig::default()
        };
        let db = crate::open_db(&config)?;
        let fs_store = crate::open_fs(&config)?;
        let vault = crate::open_vault(&config)?;
        let apps = auto_apps::build_app_registry();
        let engine = Engine::new(
            config.clone(),
            db.clone(),
            fs_store.clone(),
            vault.clone(),
            apps.clone(),
        );
        let state = AppState {
            config,
            db: db.clone(),
            fs_store,
            vault,
            apps,
            engine: engine.clone(),
            ws_hub: WsHub::new(),
            no_auth_local: false,
            headless: false,
            loopback: true,
            started_at: Instant::now(),
        };
        crate::access::init(&db).await?;
        let pid = db
            .write(|c| {
                let u = queries::create_user(c, "operator", "test")?;
                let other = queries::create_user(c, "collaborator", "test")?;
                queries::create_session(
                    c,
                    &sha256_hex(b"second-session"),
                    &other.id,
                    "cookie",
                    Some("csrf-2"),
                    None,
                )?;
                queries::create_session(
                    c,
                    &sha256_hex(b"test-session"),
                    &u.id,
                    "cookie",
                    Some("csrf"),
                    None,
                )?;
                queries::create_session(
                    c,
                    &sha256_hex(b"read-only"),
                    &u.id,
                    "api_token",
                    Some(r#"{"scopes":["projects:read"]}"#),
                    None,
                )?;
                let pid = queries::create_project(c, "p", "p", None)?.id;
                crate::access::grant(c, &other.id, &pid, Some("operator"))?;
                Ok(pid)
            })
            .await?;
        state.ws_hub.start_fanout(state.clone());
        let app = axum::Router::new()
            .route("/ws/projects/:id", axum::routing::get(ws_project_handler))
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let mut req = format!("ws://{addr}/ws/projects/{pid}").into_client_request()?;
        req.headers_mut()
            .insert(COOKIE, "auto_session=test-session".parse()?);
        req.headers_mut()
            .insert(ORIGIN, format!("http://{addr}").parse()?);
        let (mut socket, _) = connect_async(req).await?;
        let mut observer_req = format!("ws://{addr}/ws/projects/{pid}").into_client_request()?;
        observer_req
            .headers_mut()
            .insert(AUTHORIZATION, "Bearer read-only".parse()?);
        let (mut observer, _) = connect_async(observer_req).await?;
        let cmd = |v: Value| {
            let payload = v.to_string();
            let mut bytes = vec![ws_c2s::GRAPH_CMD, 0, 0, 0];
            bytes.extend_from_slice(&17u32.to_le_bytes());
            bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            bytes.extend_from_slice(payload.as_bytes());
            ClientMessage::Binary(bytes)
        };
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        macro_rules! receive {
            ($kind:expr) => {
                receive!(socket, $kind)
            };
            ($client:ident,$kind:expr) => {
                loop {
                    let frame = tokio::time::timeout_at(deadline, $client.next())
                        .await?
                        .unwrap()?
                        .into_data();
                    if frame.first() == Some(&$kind) {
                        break frame;
                    }
                }
            };
        }
        let hello = receive!(ws_s2c::GRAPH_DELTA);
        assert_eq!(
            serde_json::from_slice::<Value>(&hello[20..])?["op"],
            "hello_sync"
        );
        receive!(observer, ws_s2c::GRAPH_DELTA);
        observer
            .send(cmd(json!({"op":"create_box","app_id":"input_form"})))
            .await?;
        assert_eq!(receive!(observer, ws_s2c::CMD_ACK)[8], 3);
        socket
            .send(cmd(json!({"op":"add_box","app_id":"input_form"})))
            .await?;
        let created = receive!(ws_s2c::GRAPH_DELTA);
        assert_eq!(created, receive!(observer, ws_s2c::GRAPH_DELTA));
        let delta: Value = serde_json::from_slice(&created[20..])?;
        assert_eq!(delta["slot"], 0);
        assert_eq!(receive!(ws_s2c::CMD_ACK)[8], 0);
        let bid = delta["box"]["id"].as_str().unwrap();
        socket
            .send(ClientMessage::Binary(vec![
                ws_c2s::FOCUS_BOX,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
            ]))
            .await?;
        // A round-trip on the same socket ensures the focus frame was processed.
        socket
            .send(cmd(json!({"op":"move_boxes","moves":[]})))
            .await?;
        assert_eq!(receive!(ws_s2c::CMD_ACK)[8], 0);
        engine
            .events_tx
            .send(EngineEvent::StreamChunk {
                project_id: pid.clone(),
                box_id: bid.into(),
                kind: 1,
                text: "live".into(),
            })
            .unwrap();
        assert_eq!(&receive!(ws_s2c::STREAM_CHUNK)[12..], b"live");
        engine
            .events_tx
            .send(EngineEvent::BoxState {
                project_id: pid.clone(),
                box_id: bid.into(),
                state: 3,
                app_flags: 0,
                progress: 0.5,
                gen_seq: 1,
                file_count: 1,
                last_duration_us: 5,
                cost_microusd: 0,
            })
            .unwrap();
        let node = receive!(ws_s2c::NODE_STATE_BATCH);
        assert_eq!(node[8], 3);
        loop {
            let frame = tokio::time::timeout_at(deadline, observer.next())
                .await?
                .unwrap()?
                .into_data();
            assert_ne!(frame[0], ws_s2c::STREAM_CHUNK);
            if frame[0] == ws_s2c::NODE_STATE_BATCH {
                break;
            }
        }
        assert_eq!(receive!(ws_s2c::HOST_TELEMETRY).len(), 28);
        for (op, name, rev, status) in [
            ("rename_box", "one", 1, 0),
            ("rename_box", "two", 2, 0),
            ("rename_box", "stale", 1, 1),
            ("undo", "one", 0, 0),
            ("undo", "", 0, 0),
            ("redo", "one", 0, 0),
            ("redo", "two", 0, 0),
        ] {
            socket
                .send(cmd(
                    json!({"op":op,"box_id":bid,"name":name,"expected_config_rev":rev}),
                ))
                .await?;
            assert_eq!(receive!(ws_s2c::CMD_ACK)[8], status, "{op} {name}");
            if status == 0 && !name.is_empty() {
                assert_eq!(db.read(|c| project_box(c, &pid, bid))?.name, name);
            }
        }
        let mut req = format!("ws://{addr}/ws/projects/{pid}").into_client_request()?;
        req.headers_mut()
            .insert(COOKIE, "auto_session=second-session".parse()?);
        req.headers_mut()
            .insert(ORIGIN, format!("http://{addr}").parse()?);
        let (mut second, _) = connect_async(req).await?;
        receive!(second, ws_s2c::GRAPH_DELTA);

        let mut ids = vec![];
        for _ in 0..2 {
            socket
                .send(cmd(json!({"op":"create_box","app_id":"transform_data"})))
                .await?;
            let delta = receive!(second, ws_s2c::GRAPH_DELTA);
            ids.push(
                serde_json::from_slice::<Value>(&delta[20..])?["box"]["id"]
                    .as_str()
                    .unwrap()
                    .to_owned(),
            );
            assert_eq!(receive!(ws_s2c::CMD_ACK)[8], 0);
        }
        macro_rules! concurrent {
            ($left:expr,$right:expr,$expected:expr) => {{
                tokio::try_join!(socket.send(cmd($left)), second.send(cmd($right)))?;
                let mut replies = [
                    receive!(ws_s2c::CMD_ACK)[8],
                    receive!(second, ws_s2c::CMD_ACK)[8],
                ];
                replies.sort();
                assert_eq!(replies, $expected);
            }};
        }
        let change = |idx: usize, rev: i64, expr: &str| json!({"op":"update_config","box_id":ids[idx],"expected_config_rev":rev,"config":{"mode":"collection","expression":expr}});
        concurrent!(change(0, 1, "."), change(1, 1, ".a"), [0, 0]);
        concurrent!(change(0, 2, ".b"), change(0, 2, ".c"), [0, 1]);
        assert_eq!(db.read(|c| project_box(c, &pid, &ids[0]))?.config_rev, 3);
        let edge = |a: usize, b: usize, kind: &str| json!({"op":"create_edge","source_box_id":ids[a],"dest_box_id":ids[b],"source_port":"out","dest_port":"in","kind":kind});
        concurrent!(edge(0, 1, "data"), edge(1, 0, "trigger"), [0, 2]);
        assert_eq!(db.read(|c| queries::list_edges(c, &pid))?.len(), 1);

        let before = db
            .read(|c| queries::get_project(c, &pid))?
            .unwrap()
            .graph_rev;
        for x in [10.0f32, 11., 12.] {
            let mut cursor = vec![ws_c2s::CURSOR_MOVE, 0, 0, 0, 1, 0];
            cursor.extend(x.to_le_bytes());
            cursor.extend(44f32.to_le_bytes());
            socket.send(ClientMessage::Binary(cursor)).await?;
        }
        loop {
            let frame = receive!(second, ws_s2c::PEER_CURSORS);
            if frame[4..].chunks_exact(12).any(|item| {
                item[2] == 1
                    && item[4..8] == 12f32.to_le_bytes()
                    && item[8..] == 44f32.to_le_bytes()
            }) {
                break;
            }
        }
        for kind in 0..=2 {
            let mut frame = vec![ws_c2s::ACTION_PREVIEW, 0, 1, 0, kind, 1];
            frame.extend(1u32.to_le_bytes());
            frame.extend(22f32.to_le_bytes());
            frame.extend(31f32.to_le_bytes());
            socket.send(ClientMessage::Binary(frame.clone())).await?;
            assert_eq!(
                &receive!(second, ws_s2c::PEER_ACTION_PREVIEW)[6..],
                &frame[4..]
            );
        }
        assert_eq!(
            db.read(|c| queries::get_project(c, &pid))?
                .unwrap()
                .graph_rev,
            before
        );
        db.write(|c| queries::revoke_session(c, &sha256_hex(b"test-session")))
            .await?;
        socket
            .send(cmd(json!({"op":"delete_box","box_id":bid})))
            .await?;
        while let Some(Ok(msg)) = tokio::time::timeout_at(deadline, socket.next()).await? {
            if msg.is_close() {
                break;
            }
            assert_ne!(msg.into_data().first(), Some(&ws_s2c::CMD_ACK));
        }
        assert!(db.read(|c| project_box(c, &pid, bid)).is_ok());
        server.abort();
        Ok(())
    }

    #[test]
    fn presence_fanout_in_memory() {
        // No database or runtime: time the hub handoff, not network scheduling.
        let room = ProjectRoom::new("presence".into());
        let mut inboxes = Vec::new();
        for peer_id in 1..=3 {
            let (tx, rx) = mpsc::channel(8);
            room.peers.write().insert(
                peer_id,
                PeerConn {
                    user_id: peer_id.to_string(),
                    peer_id,
                    graph_rev: 0,
                    handle: peer_id.to_string(),
                    color_idx: 0,
                    world_x: 0.,
                    world_y: 0.,
                    tool_state: 0,
                    focused_box_id: None,
                    tx,
                    disconnect: CancellationToken::new(),
                },
            );
            inboxes.push(rx);
        }
        let mut samples = Vec::new();
        for n in 0..1000 {
            let start = Instant::now();
            room.move_cursor(PeerCursorWire {
                peer_id: 1,
                tool_state: 1,
                world_x: n as f32,
                world_y: 0.,
            });
            for kind in [1, 2] {
                let mut data = [0; 14];
                data[0] = kind;
                data[1] = 1;
                room.broadcast_binary(encode_peer_action_preview(1, &data), Some(1));
            }
            samples.push(start.elapsed());
            assert!(inboxes[0].try_recv().is_err());
            for rx in &mut inboxes[1..] {
                assert_eq!(rx.try_recv().unwrap().into_data()[0], ws_s2c::PEER_CURSORS);
                for kind in [1, 2] {
                    assert_eq!(rx.try_recv().unwrap().into_data()[6], kind);
                }
            }
        }
        samples.sort_unstable();
        assert!(
            samples[949] < Duration::from_millis(1),
            "p95: {:?}",
            samples[949]
        );
    }
}

// V2 sends durable history over both transports. Presence uses a bounded,
// volatile channel. A slow reader loses pointer samples, never journal entries.
#[derive(Deserialize, Default)]
pub struct Resume {
    #[serde(default, alias = "after_seq")]
    after: i64,
}
struct StreamCursor {
    state: AppState,
    id: String,
    auth: Option<String>,
    cookie: Option<String>,
    seq: i64,
    user: AuthUser,
}
impl StreamCursor {
    fn start(
        state: AppState,
        user: AuthUser,
        headers: &HeaderMap,
        project: &str,
        q: Resume,
    ) -> crate::state::ApiResult<Self> {
        user.require_scope("projects:read")?;
        let id = state
            .db
            .read(|c| queries::get_project(c, project))?
            .ok_or_else(|| ApiError::not_found("project"))?
            .id;
        crate::access::check(&state, &user, &id, false)?;
        let value = |name| {
            headers
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        };
        let seq = headers
            .get("last-event-id")
            .and_then(|v| v.to_str().ok()?.parse().ok())
            .unwrap_or(q.after)
            .max(0);
        Ok(Self {
            state,
            id,
            auth: value(AUTHORIZATION),
            cookie: value(COOKIE),
            seq,
            user,
        })
    }
    async fn permitted(&self) -> bool {
        let Ok(u) =
            authenticate_headers(&self.state, self.auth.as_deref(), self.cookie.as_deref()).await
        else {
            return false;
        };
        u.user_id == self.user.user_id
            && u.has_scope("projects:read")
            && crate::access::check(&self.state, &u, &self.id, false).is_ok()
            && matches!(self.state.db.read(|c|queries::get_project(c,&self.id)),Ok(Some(p)) if p.id==self.id)
    }
    fn poll(&mut self) -> CoreResult<VecDeque<(i64, Value)>> {
        let events=self.state.db.read(|c|{
            let mut q=c.prepare_cached("SELECT seq,branch,head,recorded_at_ms,kind,message,actor FROM history_ticks WHERE project_id=? AND seq>? ORDER BY seq ASC LIMIT 128")?;
            let out=q.query_map(params![self.id,self.seq],|r|{
                let seq=r.get::<_,i64>(0)?;
                let b=r.get::<_,String>(1)?;
                Ok((seq,json!({"type":"event","seq":seq,"branch":b,"cursor":format!("{b}@{seq}"),
                    "head":r.get::<_,String>(2)?,"recorded_at_ms":r.get::<_,i64>(3)?,
                    "kind":r.get::<_,String>(4)?,"message":r.get::<_,String>(5)?,"actor":r.get::<_,String>(6)?})))
            })?.collect::<Result<VecDeque<_>,_>>()?;
            Ok(out)
        })?;
        if let Some((n, _)) = events.back() {
            self.seq = *n
        }
        Ok(events)
    }
}

pub async fn events(
    user: AuthUser,
    State(s): State<AppState>,
    Path(project): Path<String>,
    axum::extract::Query(q): axum::extract::Query<Resume>,
    headers: HeaderMap,
) -> crate::state::ApiResult<axum::response::Response> {
    use axum::response::sse::{Event, KeepAlive, Sse};
    let mut cursor = StreamCursor::start(s, user, &headers, &project, q)?;
    if !headers
        .get("accept")
        .is_some_and(|v| v.to_str().unwrap_or("").contains("text/event-stream"))
    {
        let events: Vec<_> = cursor.poll()?.into_iter().map(|(_, v)| v).collect();
        return Ok(axum::Json(json!({"events":events,"after_seq":cursor.seq})).into_response());
    }
    let batch: VecDeque<(i64, Value)> = Default::default();
    let stream = futures::stream::unfold((cursor, batch), |(mut cursor, mut batch)| async move {
        loop {
            if !cursor.permitted().await {
                return None;
            }
            if let Some((seq, v)) = batch.pop_front() {
                let event = Event::default().id(seq.to_string()).data(v.to_string());
                return Some((Ok::<_, std::convert::Infallible>(event), (cursor, batch)));
            }
            batch = cursor.poll().ok()?;
            if batch.is_empty() {
                tokio::time::sleep(Duration::from_millis(500)).await
            }
        }
    });
    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response())
}

pub async fn v2_upgrade(
    ws: WebSocketUpgrade,
    user: AuthUser,
    Path(project): Path<String>,
    axum::extract::Query(q): axum::extract::Query<Resume>,
    headers: HeaderMap,
    State(state): State<AppState>,
) -> crate::state::ApiResult<axum::response::Response> {
    if !origin_allowed(
        &headers,
        &state.config.public_url,
        user.via_api_token || state.no_auth_local,
    ) {
        return Err(ApiError::forbidden("invalid WebSocket origin"));
    }
    let cursor = StreamCursor::start(state, user, &headers, &project, q)?;
    Ok(ws
        .max_message_size(4096)
        .max_frame_size(4096)
        .on_upgrade(move |socket| json_socket(socket, cursor)))
}

async fn deliver(socket: &mut WebSocket, msg: &Value) -> bool {
    matches!(
        tokio::time::timeout(
            Duration::from_secs(3),
            socket.send(Message::Text(msg.to_string()))
        )
        .await,
        Ok(Ok(()))
    )
}
async fn json_socket(mut socket: WebSocket, mut cursor: StreamCursor) {
    let send = cursor.state.ws_hub.presence.clone();
    let mut feed = send.subscribe();
    let peer = auto_core::new_ulid();
    let mut tick = tokio::time::interval(Duration::from_millis(400));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut last = None::<Instant>;
    let leave = json!({"type":"leave","peer":peer,"user_id":cursor.user.user_id});
    if !deliver(
        &mut socket,
        &json!({"type":"hello","peer":peer,"project":cursor.id,"after_seq":cursor.seq}),
    )
    .await
    {
        return;
    }
    'session: loop {
        tokio::select! {
            _=tick.tick()=>{
                if !cursor.permitted().await {break}
                let Ok(batch)=cursor.poll()else{break};
                for (_,event) in batch {
                    if !deliver(&mut socket,&event).await {break 'session}
                }
            }
            result=feed.recv()=>{
                if let Ok((project,v))=result {
                    if project==cursor.id && v["peer"]!=peer && (!cursor.permitted().await || !deliver(&mut socket,&v).await){break}
                }
            }
            result=socket.next()=>{
                let Some(Ok(message))=result else {break};
                let text=match message{Message::Text(t)=>t,Message::Close(_)=>break,_=>continue};
                let Ok(msg)=serde_json::from_str::<Value>(&text)else{continue};
                if msg["type"]=="leave"{let _=send.send((cursor.id.clone(),leave.clone()));continue}
                if msg["type"]!="presence"||last.is_some_and(|t|t.elapsed()<Duration::from_millis(30)){continue}
                let (Some(x),Some(y))=(msg["x"].as_f64(),msg["y"].as_f64()) else{continue};
                if x.abs()>1e8||y.abs()>1e8{continue}
                let selection=msg["selection"].as_str().filter(|s|s.len()<=128);
                let camera=verified_camera(&msg["camera"]);
                if !cursor.permitted().await{break}
                last=Some(Instant::now());
                let _=send.send((cursor.id.clone(),json!({"type":"presence","peer":peer,"user_id":cursor.user.user_id,"username":cursor.user.username,"x":x,"y":y,"selection":selection,"camera":camera})));
            }
        }
    }
    let _ = send.send((cursor.id, leave));
}

fn verified_camera(value: &Value) -> Option<Value> {
    let (x, y, z) = (
        value["x"].as_f64()?,
        value["y"].as_f64()?,
        value["z"].as_f64()?,
    );
    (x.is_finite()
        && y.is_finite()
        && x.abs() <= 1e8
        && y.abs() <= 1e8
        && (0.01..=10.).contains(&z))
    .then(|| json!({"x":x,"y":y,"z":z}))
}
