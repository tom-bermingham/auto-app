use crate::auth::{authenticate_headers, AuthUser};
use crate::state::AppState;
use auto_core::db::queries;
use auto_core::engine::EngineEvent;
use auto_core::model::{BoxNode, BoxRuntimeSummary, Edge, EdgeKind, FanInPolicy, Project};
use auto_core::telemetry::*;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::header::{AUTHORIZATION, COOKIE};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use dashmap::DashMap;
use futures::{SinkExt, StreamExt};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Serialize)]
pub struct GraphSnapshot {
    pub project: Project,
    pub boxes: Vec<BoxNode>,
    pub edges: Vec<Edge>,
    pub box_states: HashMap<String, BoxRuntimeSummary>,
}

/// Active peer inside a ProjectRoom.
struct PeerConn {
    peer_id: u16,
    #[allow(dead_code)]
    user_id: String,
    handle: String,
    color_idx: u8,
    world_x: f32,
    world_y: f32,
    tool_state: u8,
    focused_box_id: Option<String>,
    tx: mpsc::Sender<Message>,
    undo_stack: Vec<UndoEntry>,
    redo_stack: Vec<UndoEntry>,
}

#[derive(Debug, Clone)]
enum UndoEntry {
    MoveBoxes {
        before: Vec<(String, f64, f64)>,
        after: Vec<(String, f64, f64)>,
    },
}

/// Room state for a single project's multiplayer canvas & live binary telemetry.
pub struct ProjectRoom {
    #[allow(dead_code)]
    pub project_id: String,
    next_peer_id: AtomicU16,
    peers: RwLock<HashMap<u16, PeerConn>>,
    box_slots: RwLock<HashMap<String, u32>>,
    edge_slots: RwLock<HashMap<String, u32>>,
}

impl ProjectRoom {
    pub fn new(project_id: String) -> Self {
        Self {
            project_id,
            next_peer_id: AtomicU16::new(1),
            peers: RwLock::new(HashMap::new()),
            box_slots: RwLock::new(HashMap::new()),
            edge_slots: RwLock::new(HashMap::new()),
        }
    }

    pub fn sync_slots_from_snapshot(&self, snap: &GraphSnapshot) {
        let mut bs = self.box_slots.write();
        bs.clear();
        for (idx, b) in snap.boxes.iter().enumerate() {
            bs.insert(b.id.clone(), idx as u32);
        }
        let mut es = self.edge_slots.write();
        es.clear();
        for (idx, e) in snap.edges.iter().enumerate() {
            es.insert(e.id.clone(), idx as u32);
        }
    }

    pub fn box_slot(&self, box_id: &str) -> Option<u32> {
        self.box_slots.read().get(box_id).copied()
    }

    pub fn edge_slot(&self, edge_id: &str) -> Option<u32> {
        self.edge_slots.read().get(edge_id).copied()
    }

    pub fn register_box_slot(&self, box_id: &str) -> u32 {
        let mut bs = self.box_slots.write();
        if let Some(&s) = bs.get(box_id) {
            return s;
        }
        let next = bs.values().copied().max().map(|m| m + 1).unwrap_or(0);
        bs.insert(box_id.to_string(), next);
        next
    }

    pub fn register_edge_slot(&self, edge_id: &str) -> u32 {
        let mut es = self.edge_slots.write();
        if let Some(&s) = es.get(edge_id) {
            return s;
        }
        let next = es.values().copied().max().map(|m| m + 1).unwrap_or(0);
        es.insert(edge_id.to_string(), next);
        next
    }

    pub fn peer_count(&self) -> usize {
        self.peers.read().len()
    }

    pub fn broadcast_binary(&self, frame: Vec<u8>, exclude_peer: Option<u16>) {
        let peers = self.peers.read();
        let msg = Message::Binary(frame);
        for (&pid, p) in peers.iter() {
            if exclude_peer == Some(pid) {
                continue;
            }
            let _ = p.tx.try_send(msg.clone());
        }
    }

    pub fn broadcast_stream_to_focused(&self, box_id: &str, frame: Vec<u8>) {
        let peers = self.peers.read();
        let msg = Message::Binary(frame);
        for p in peers.values() {
            if p.focused_box_id.as_deref() == Some(box_id) {
                let _ = p.tx.try_send(msg.clone());
            }
        }
    }

    pub fn broadcast_roster(&self) {
        let roster: Vec<PeerInfoWire> = {
            let peers = self.peers.read();
            peers
                .values()
                .map(|p| PeerInfoWire {
                    peer_id: p.peer_id,
                    color_idx: p.color_idx,
                    handle: p.handle.clone(),
                })
                .collect()
        };
        self.broadcast_binary(encode_peer_roster(&roster), None);
    }

    pub fn broadcast_cursors(&self) {
        let cursors: Vec<PeerCursorWire> = {
            let peers = self.peers.read();
            if peers.len() < 2 {
                return;
            }
            peers
                .values()
                .map(|p| PeerCursorWire {
                    peer_id: p.peer_id,
                    tool_state: p.tool_state,
                    world_x: p.world_x,
                    world_y: p.world_y,
                })
                .collect()
        };
        if !cursors.is_empty() {
            self.broadcast_binary(encode_peer_cursors(&cursors), None);
        }
    }
}

pub struct WsHub {
    rooms: DashMap<String, Arc<ProjectRoom>>,
}

impl WsHub {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            rooms: DashMap::new(),
        })
    }

    pub fn room(&self, project_id: &str) -> Arc<ProjectRoom> {
        self.rooms
            .entry(project_id.to_string())
            .or_insert_with(|| Arc::new(ProjectRoom::new(project_id.to_string())))
            .clone()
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
        if let Some(room) = self.rooms.get(project_id) {
            if let Some(b) = delta.get("box") {
                if let Some(bid) = b.get("id").and_then(|v| v.as_str()) {
                    let slot = room.register_box_slot(bid);
                    if let Some(obj) = delta.as_object_mut() {
                        obj.insert("slot".into(), json!(slot));
                    }
                }
            }
            if let Some(e) = delta.get("edge") {
                if let Some(eid) = e.get("id").and_then(|v| v.as_str()) {
                    let slot = room.register_edge_slot(eid);
                    if let Some(obj) = delta.as_object_mut() {
                        obj.insert("slot".into(), json!(slot));
                    }
                }
            }
            let frame = encode_graph_delta(graph_rev as u64, actor_peer_id, &delta.to_string());
            room.broadcast_binary(frame, None);
        }
    }

    pub fn start_fanout(self: &Arc<Self>, state: AppState) {
        let hub1 = self.clone();
        let mut rx = state.engine.subscribe();
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(ev) => match ev {
                        EngineEvent::BoxState {
                            project_id,
                            box_id,
                            state: st,
                            app_flags,
                            progress,
                            gen_seq,
                            file_count,
                            last_duration_us,
                            cost_microusd,
                        } => {
                            if let Some(room) = hub1.rooms.get(&project_id) {
                                let slot = room
                                    .box_slot(&box_id)
                                    .unwrap_or_else(|| room.register_box_slot(&box_id));
                                let frame = encode_node_state_batch(&[NodeStateWire {
                                    box_slot: slot,
                                    state: st,
                                    app_flags,
                                    progress,
                                    gen_seq,
                                    file_count,
                                    last_duration_us,
                                    cost_microusd,
                                }]);
                                room.broadcast_binary(frame, None);
                            }
                        }
                        EngineEvent::EdgePulse {
                            project_id,
                            edge_id,
                            kind,
                            intensity,
                        } => {
                            if let Some(room) = hub1.rooms.get(&project_id) {
                                let slot = room
                                    .edge_slot(&edge_id)
                                    .unwrap_or_else(|| room.register_edge_slot(&edge_id));
                                let frame = encode_edge_pulse(&[EdgePulseWire {
                                    edge_slot: slot,
                                    kind,
                                    intensity,
                                }]);
                                room.broadcast_binary(frame, None);
                            }
                        }
                        EngineEvent::StreamChunk {
                            project_id,
                            box_id,
                            kind,
                            text,
                        } => {
                            if let Some(room) = hub1.rooms.get(&project_id) {
                                if let Some(slot) = room.box_slot(&box_id) {
                                    let frame = encode_stream_chunk(slot, kind, &text);
                                    room.broadcast_stream_to_focused(&box_id, frame);
                                }
                            }
                        }
                        EngineEvent::EventAppended { .. } => {}
                    },
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });

        let hub2 = self.clone();
        tokio::spawn(async move {
            let mut iv = tokio::time::interval(Duration::from_millis(33));
            loop {
                iv.tick().await;
                for r in hub2.rooms.iter() {
                    r.broadcast_cursors();
                }
            }
        });

        let hub3 = self.clone();
        tokio::spawn(async move {
            let mut iv = tokio::time::interval(Duration::from_millis(500));
            loop {
                iv.tick().await;
                if hub3.total_peers() == 0 {
                    continue;
                }
                let m = &state.engine.metrics;
                let (p50, _, p99) = m.dag_hop_us.percentiles();
                let (_, _, wal_p99) = m.wal_commit_us.percentiles();
                let active = m.active_runs.load(Ordering::Relaxed) as u32;
                let queued = m.queued_runs.load(Ordering::Relaxed) as u32;
                let rss = m.rss_mb();
                let frame = encode_host_telemetry(
                    active,
                    queued,
                    p50.min(u32::MAX as u64) as u32,
                    p99.min(u32::MAX as u64) as u32,
                    wal_p99.min(u32::MAX as u64) as u32,
                    rss,
                );
                for r in hub3.rooms.iter() {
                    if r.peer_count() > 0 {
                        r.broadcast_binary(frame.clone(), None);
                    }
                }
            }
        });
    }
}

pub async fn ws_project_handler(
    ws: WebSocketUpgrade,
    Path(project_id): Path<String>,
    headers: HeaderMap,
    State(state): State<AppState>,
) -> impl IntoResponse {
    let auth_hdr = headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok());
    let cookie_hdr = headers.get(COOKIE).and_then(|v| v.to_str().ok());
    let user = match authenticate_headers(&state, auth_hdr, cookie_hdr) {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };

    let project = match state.db.read(|conn| queries::get_project(conn, &project_id)) {
        Ok(Some(p)) => p,
        _ => return crate::state::ApiError::not_found("project not found").into_response(),
    };

    ws.on_upgrade(move |socket| handle_ws_connection(socket, project.id, user, state))
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum GraphCommand {
    MoveBoxes {
        moves: Vec<MoveItem>,
    },
    CreateBox {
        app_id: String,
        name: String,
        x: f64,
        y: f64,
        config: Option<Value>,
    },
    DeleteBox {
        box_id: String,
    },
    CreateEdge {
        source_box_id: String,
        source_port: String,
        dest_box_id: String,
        dest_port: String,
        kind: Option<String>,
        alias: Option<String>,
    },
    DeleteEdge {
        edge_id: String,
    },
    RenameBox {
        box_id: String,
        name: String,
    },
    Undo,
    Redo,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
struct MoveItem {
    box_id: String,
    x: f64,
    y: f64,
}

async fn handle_ws_connection(
    socket: WebSocket,
    project_id: String,
    user: AuthUser,
    state: AppState,
) {
    let room = state.ws_hub.room(&project_id);
    let peer_id = room.next_peer_id.fetch_add(1, Ordering::Relaxed);
    let color_idx = ((peer_id as usize) % 6) as u8;
    let (tx, mut rx) = mpsc::channel::<Message>(256);

    let init_snap = build_graph_snapshot(&state, &project_id).ok();
    if let Some(ref snap) = init_snap {
        room.sync_slots_from_snapshot(snap);
    }

    {
        let mut peers = room.peers.write();
        peers.insert(
            peer_id,
            PeerConn {
                peer_id,
                user_id: user.user_id.clone(),
                handle: user.username.clone(),
                color_idx,
                world_x: 0.0,
                world_y: 0.0,
                tool_state: 0,
                focused_box_id: None,
                tx: tx.clone(),
                undo_stack: Vec::new(),
                redo_stack: Vec::new(),
            },
        );
    }
    room.broadcast_roster();

    if let Some(ref snap) = init_snap {
        let mut slot_entries = serde_json::Map::new();
        for (idx, b) in snap.boxes.iter().enumerate() {
            slot_entries.insert(b.id.clone(), json!(idx));
        }
        let mut edge_entries = serde_json::Map::new();
        for (idx, e) in snap.edges.iter().enumerate() {
            edge_entries.insert(e.id.clone(), json!(idx));
        }
        let hello_ack = json!({
            "op": "hello_sync",
            "self_peer_id": peer_id,
            "color_idx": color_idx,
            "graph_rev": snap.project.graph_rev,
            "box_slots": slot_entries,
            "edge_slots": edge_entries,
        });
        let _ = tx
            .send(Message::Binary(encode_graph_delta(
                snap.project.graph_rev as u64,
                peer_id as u32,
                &hello_ack.to_string(),
            )))
            .await;

        let batch: Vec<NodeStateWire> = snap
            .boxes
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let st = snap.box_states.get(&b.id);
                NodeStateWire {
                    box_slot: i as u32,
                    state: st.map(|s| s.state).unwrap_or(0),
                    app_flags: 0,
                    progress: st.map(|s| s.progress).unwrap_or(0.0),
                    gen_seq: st.map(|s| s.gen_seq).unwrap_or(0),
                    file_count: st.map(|s| s.file_count).unwrap_or(0),
                    last_duration_us: st.map(|s| s.last_duration_us).unwrap_or(0),
                    cost_microusd: st.map(|s| s.cost_microusd).unwrap_or(0),
                }
            })
            .collect();
        if !batch.is_empty() {
            let _ = tx
                .send(Message::Binary(encode_node_state_batch(&batch)))
                .await;
        }
    }

    let (mut ws_sink, mut ws_stream) = socket.split();
    let writer_task = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if ws_sink.send(msg).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(msg)) = ws_stream.next().await {
        match msg {
            Message::Binary(bytes) if !bytes.is_empty() => match bytes[0] {
                ws_c2s::HELLO => {
                    if bytes.len() > 2 {
                        let hlen = bytes[1] as usize;
                        if bytes.len() >= 2 + hlen {
                            if let Ok(h) = std::str::from_utf8(&bytes[2..2 + hlen]) {
                                if !h.trim().is_empty() {
                                    if let Some(p) = room.peers.write().get_mut(&peer_id) {
                                        p.handle = h.trim().to_string();
                                    }
                                    room.broadcast_roster();
                                }
                            }
                        }
                    }
                }
                ws_c2s::CURSOR_MOVE => {
                    if bytes.len() >= 10 {
                        let tool = bytes[1];
                        let wx = f32::from_le_bytes(bytes[2..6].try_into().unwrap());
                        let wy = f32::from_le_bytes(bytes[6..10].try_into().unwrap());
                        if let Some(p) = room.peers.write().get_mut(&peer_id) {
                            p.tool_state = tool;
                            p.world_x = wx;
                            p.world_y = wy;
                        }
                    }
                }
                ws_c2s::ACTION_PREVIEW => {
                    if bytes.len() > 1 {
                        let frame = encode_peer_action_preview(peer_id, &bytes[1..]);
                        room.broadcast_binary(frame, Some(peer_id));
                    }
                }
                ws_c2s::FOCUS_BOX => {
                    if bytes.len() >= 3 {
                        let len = u16::from_le_bytes(bytes[1..3].try_into().unwrap()) as usize;
                        let bid = if len == 0 || bytes.len() < 3 + len {
                            None
                        } else {
                            std::str::from_utf8(&bytes[3..3 + len])
                                .ok()
                                .map(|s| s.to_string())
                        };
                        if let Some(p) = room.peers.write().get_mut(&peer_id) {
                            p.focused_box_id = bid.clone();
                        }
                        if let Some(ref b) = bid {
                            if let Some(slot) = room.box_slot(b) {
                                for (kind, text) in state.engine.stream_snapshot(b) {
                                    let frame = encode_stream_chunk(slot, kind, &text);
                                    let _ = tx.try_send(Message::Binary(frame));
                                }
                            }
                        }
                    }
                }
                ws_c2s::GRAPH_CMD => {
                    if bytes.len() >= 9 {
                        let req_id = u32::from_le_bytes(bytes[1..5].try_into().unwrap());
                        let plen = u32::from_le_bytes(bytes[5..9].try_into().unwrap()) as usize;
                        if bytes.len() >= 9 + plen {
                            if let Ok(cmd_str) = std::str::from_utf8(&bytes[9..9 + plen]) {
                                handle_graph_cmd(
                                    &state,
                                    &room,
                                    &project_id,
                                    peer_id,
                                    req_id,
                                    cmd_str,
                                    &tx,
                                )
                                .await;
                            }
                        }
                    }
                }
                _ => {}
            },
            Message::Close(_) => break,
            _ => {}
        }
    }

    room.peers.write().remove(&peer_id);
    room.broadcast_roster();
    writer_task.abort();
}

async fn handle_graph_cmd(
    state: &AppState,
    room: &Arc<ProjectRoom>,
    project_id: &str,
    peer_id: u16,
    req_id: u32,
    cmd_json: &str,
    tx: &mpsc::Sender<Message>,
) {
    let cmd: GraphCommand = match serde_json::from_str(cmd_json) {
        Ok(c) => c,
        Err(e) => {
            let _ = tx.try_send(Message::Binary(encode_cmd_ack(
                req_id,
                1,
                &format!("invalid command: {e}"),
            )));
            return;
        }
    };

    match cmd {
        GraphCommand::MoveBoxes { moves } => {
            if moves.is_empty() {
                let _ = tx.try_send(Message::Binary(encode_cmd_ack(req_id, 0, "ok")));
                return;
            }
            let ids: Vec<String> = moves.iter().map(|m| m.box_id.clone()).collect();
            let before: Vec<(String, f64, f64)> = state
                .db
                .read(|conn| {
                    let mut out = Vec::new();
                    for id in &ids {
                        if let Some(b) = queries::get_box(conn, id)? {
                            out.push((b.id, b.pos_x, b.pos_y));
                        }
                    }
                    Ok(out)
                })
                .unwrap_or_default();

            let pid = project_id.to_string();
            let tuples: Vec<(String, f64, f64)> =
                moves.iter().map(|m| (m.box_id.clone(), m.x, m.y)).collect();
            let after = tuples.clone();
            match state
                .db
                .write(move |conn| queries::move_boxes(conn, &pid, &tuples))
                .await
            {
                Ok(rev) => {
                    if let Some(p) = room.peers.write().get_mut(&peer_id) {
                        p.undo_stack.push(UndoEntry::MoveBoxes { before, after });
                        p.redo_stack.clear();
                    }
                    let delta = json!({ "op": "move_boxes", "moves": moves });
                    room.broadcast_binary(
                        encode_graph_delta(rev as u64, peer_id as u32, &delta.to_string()),
                        None,
                    );
                    let _ = tx.try_send(Message::Binary(encode_cmd_ack(req_id, 0, "ok")));
                }
                Err(e) => {
                    let _ = tx.try_send(Message::Binary(encode_cmd_ack(req_id, 1, &e.to_string())));
                }
            }
        }

        GraphCommand::Undo => {
            let entry = room
                .peers
                .write()
                .get_mut(&peer_id)
                .and_then(|p| p.undo_stack.pop());
            if let Some(UndoEntry::MoveBoxes { before, after }) = entry {
                let pid = project_id.to_string();
                let b_clone = before.clone();
                if let Ok(rev) = state
                    .db
                    .write(move |conn| queries::move_boxes(conn, &pid, &b_clone))
                    .await
                {
                    if let Some(p) = room.peers.write().get_mut(&peer_id) {
                        p.redo_stack.push(UndoEntry::MoveBoxes {
                            before: before.clone(),
                            after,
                        });
                    }
                    let moves: Vec<MoveItem> = before
                        .into_iter()
                        .map(|(box_id, x, y)| MoveItem { box_id, x, y })
                        .collect();
                    let delta = json!({ "op": "move_boxes", "moves": moves });
                    room.broadcast_binary(
                        encode_graph_delta(rev as u64, peer_id as u32, &delta.to_string()),
                        None,
                    );
                }
            }
            let _ = tx.try_send(Message::Binary(encode_cmd_ack(req_id, 0, "ok")));
        }

        GraphCommand::Redo => {
            let entry = room
                .peers
                .write()
                .get_mut(&peer_id)
                .and_then(|p| p.redo_stack.pop());
            if let Some(UndoEntry::MoveBoxes { before, after }) = entry {
                let pid = project_id.to_string();
                let a_clone = after.clone();
                if let Ok(rev) = state
                    .db
                    .write(move |conn| queries::move_boxes(conn, &pid, &a_clone))
                    .await
                {
                    if let Some(p) = room.peers.write().get_mut(&peer_id) {
                        p.undo_stack.push(UndoEntry::MoveBoxes {
                            before,
                            after: after.clone(),
                        });
                    }
                    let moves: Vec<MoveItem> = after
                        .into_iter()
                        .map(|(box_id, x, y)| MoveItem { box_id, x, y })
                        .collect();
                    let delta = json!({ "op": "move_boxes", "moves": moves });
                    room.broadcast_binary(
                        encode_graph_delta(rev as u64, peer_id as u32, &delta.to_string()),
                        None,
                    );
                }
            }
            let _ = tx.try_send(Message::Binary(encode_cmd_ack(req_id, 0, "ok")));
        }

        GraphCommand::CreateBox {
            app_id,
            name,
            x,
            y,
            config,
        } => {
            let Some(app) = state.apps.get(&app_id) else {
                let _ = tx.try_send(Message::Binary(encode_cmd_ack(req_id, 1, "unknown app_id")));
                return;
            };
            let cfg = config.unwrap_or_else(|| app.default_config());
            let pid = project_id.to_string();
            match state
                .db
                .write(move |conn| {
                    queries::create_box(
                        conn,
                        &pid,
                        &name,
                        &app_id,
                        1,
                        &cfg,
                        x,
                        y,
                        FanInPolicy::LatestAll,
                    )
                })
                .await
            {
                Ok((b, rev)) => {
                    let slot = room.register_box_slot(&b.id);
                    let delta = json!({ "op": "create_box", "box": b, "slot": slot });
                    room.broadcast_binary(
                        encode_graph_delta(rev as u64, peer_id as u32, &delta.to_string()),
                        None,
                    );
                    let _ = tx.try_send(Message::Binary(encode_cmd_ack(req_id, 0, &b.id)));
                }
                Err(e) => {
                    let _ = tx.try_send(Message::Binary(encode_cmd_ack(req_id, 1, &e.to_string())));
                }
            }
        }

        GraphCommand::DeleteBox { box_id } => {
            let bid = box_id.clone();
            match state
                .db
                .write(move |conn| queries::tombstone_box(conn, &bid))
                .await
            {
                Ok((_, rev)) => {
                    let delta = json!({ "op": "delete_box", "box_id": box_id });
                    room.broadcast_binary(
                        encode_graph_delta(rev as u64, peer_id as u32, &delta.to_string()),
                        None,
                    );
                    let _ = tx.try_send(Message::Binary(encode_cmd_ack(req_id, 0, "ok")));
                }
                Err(e) => {
                    let _ = tx.try_send(Message::Binary(encode_cmd_ack(req_id, 1, &e.to_string())));
                }
            }
        }

        GraphCommand::CreateEdge {
            source_box_id,
            source_port,
            dest_box_id,
            dest_port,
            kind,
            alias,
        } => {
            let ek = match kind.as_deref() {
                Some("trigger") => EdgeKind::Trigger,
                _ => EdgeKind::Data,
            };
            let pid = project_id.to_string();
            match state
                .db
                .write(move |conn| {
                    queries::create_edge(
                        conn,
                        &pid,
                        &source_box_id,
                        &source_port,
                        &dest_box_id,
                        &dest_port,
                        ek,
                        alias.as_deref(),
                        None,
                        None,
                    )
                })
                .await
            {
                Ok((e, rev)) => {
                    let slot = room.register_edge_slot(&e.id);
                    let delta = json!({ "op": "create_edge", "edge": e, "slot": slot });
                    room.broadcast_binary(
                        encode_graph_delta(rev as u64, peer_id as u32, &delta.to_string()),
                        None,
                    );
                    let _ = tx.try_send(Message::Binary(encode_cmd_ack(req_id, 0, &e.id)));
                }
                Err(e) => {
                    let _ = tx.try_send(Message::Binary(encode_cmd_ack(req_id, 1, &e.to_string())));
                }
            }
        }

        GraphCommand::DeleteEdge { edge_id } => {
            let eid = edge_id.clone();
            match state
                .db
                .write(move |conn| queries::delete_edge(conn, &eid))
                .await
            {
                Ok((_, rev)) => {
                    let delta = json!({ "op": "delete_edge", "edge_id": edge_id });
                    room.broadcast_binary(
                        encode_graph_delta(rev as u64, peer_id as u32, &delta.to_string()),
                        None,
                    );
                    let _ = tx.try_send(Message::Binary(encode_cmd_ack(req_id, 0, "ok")));
                }
                Err(e) => {
                    let _ = tx.try_send(Message::Binary(encode_cmd_ack(req_id, 1, &e.to_string())));
                }
            }
        }

        GraphCommand::RenameBox { box_id, name } => {
            let bid = box_id.clone();
            let nm = name.clone();
            match state
                .db
                .write(move |conn| {
                    let existing = queries::get_box(conn, &bid)?
                        .ok_or_else(|| auto_core::error::CoreError::NotFound("box not found".into()))?;
                    queries::update_box_config(
                        conn,
                        &bid,
                        None,
                        &existing.config_json,
                        Some(&nm),
                        None,
                        None,
                    )
                })
                .await
            {
                Ok((b, rev)) => {
                    let delta = json!({ "op": "update_box", "box": b });
                    room.broadcast_binary(
                        encode_graph_delta(rev as u64, peer_id as u32, &delta.to_string()),
                        None,
                    );
                    let _ = tx.try_send(Message::Binary(encode_cmd_ack(req_id, 0, "ok")));
                }
                Err(e) => {
                    let _ = tx.try_send(Message::Binary(encode_cmd_ack(req_id, 1, &e.to_string())));
                }
            }
        }
    }
}

pub fn build_graph_snapshot(
    state: &AppState,
    project_id: &str,
) -> Result<GraphSnapshot, auto_core::error::CoreError> {
    state.db.read(|conn| {
        let project = queries::get_project(conn, project_id)?
            .ok_or_else(|| auto_core::error::CoreError::NotFound("project not found".into()))?;
        let boxes = queries::list_boxes(conn, &project.id)?;
        let edges = queries::list_edges(conn, &project.id)?;
        let mut box_states = HashMap::with_capacity(boxes.len());
        for b in &boxes {
            box_states.insert(b.id.clone(), queries::box_runtime_summary(conn, b)?);
        }
        Ok(GraphSnapshot {
            project,
            boxes,
            edges,
            box_states,
        })
    })
}
