use crate::auth::{
    create_api_token, extract_cookie_token, verify_password, AuthUser, SESSION_COOKIE_NAME,
};
use crate::routes::public::parse_form_multipart;
use crate::state::{slugify_name, ApiError, ApiResult, AppState};
use crate::templates::{instantiate_template, list_templates};
use crate::ws::{build_graph_snapshot, GraphSnapshot};
use auto_apps::transform::preview_jaq;
use auto_core::db::queries;
use auto_core::engine::RunRequest;
use auto_core::model::*;
use auto_core::portable::{
    export_project_bundle, export_project_toml, import_project_bundle, import_project_toml,
};
use auto_core::vault::{generate_capability_token, generate_session_token, sha256_hex};
use auto_core::{new_ulid, now_ms};
use axum::body::Body;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE, COOKIE, SET_COOKIE};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};

// =========================================================================
// Auth & Session Routes
// =========================================================================

#[derive(Deserialize)]
pub struct LoginReq {
    pub username: String,
    pub password: String,
}

pub async fn auth_login(
    State(state): State<AppState>,
    Json(req): Json<LoginReq>,
) -> ApiResult<Response> {
    let user = state
        .db
        .read(|conn| queries::get_user_by_username(conn, req.username.trim()))?
        .ok_or_else(|| ApiError::unauthorized("invalid username or password"))?;
    if user.disabled_at.is_some() || !verify_password(&req.password, &user.password_hash) {
        return Err(ApiError::unauthorized("invalid username or password"));
    }

    let raw_token = generate_session_token();
    let token_hash = sha256_hex(raw_token.as_bytes());
    let csrf_token = generate_session_token();
    let uid = user.id.clone();
    let csrf_c = csrf_token.clone();
    let ttl_ms = 14 * 86_400_000i64;
    state
        .db
        .write(move |conn| queries::create_session(conn, &uid, &token_hash, &csrf_c, ttl_ms))
        .await?;

    let cookie = format!(
        "{SESSION_COOKIE_NAME}={raw_token}; Path=/; HttpOnly; SameSite=Lax; Max-Age=1209600"
    );
    let body = Json(json!({
        "user": { "id": user.id, "username": user.username },
        "csrf_token": csrf_token,
    }));
    Ok(([(SET_COOKIE, cookie)], body).into_response())
}

pub async fn auth_logout(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<Response> {
    if let Some(ch) = headers.get(COOKIE).and_then(|v| v.to_str().ok()) {
        if let Some(raw) = extract_cookie_token(ch) {
            let hash = sha256_hex(raw.as_bytes());
            let _ = state
                .db
                .write(move |conn| queries::revoke_session(conn, &hash))
                .await;
        }
    }
    let clear = format!("{SESSION_COOKIE_NAME}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0");
    Ok(([(SET_COOKIE, clear)], Json(json!({ "ok": true }))).into_response())
}

pub async fn auth_me(user: AuthUser, State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let user_count = state.db.read(queries::count_users)?;
    let restored_paused = state.engine.is_restored_paused()?;
    Ok(Json(json!({
        "user": { "id": user.user_id, "username": user.username },
        "csrf_token": user.csrf_token,
        "no_auth_local": state.no_auth_local,
        "user_count": user_count,
        "restored_paused": restored_paused,
    })))
}

pub async fn auth_status(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let user_count = state.db.read(queries::count_users)?;
    Ok(Json(json!({
        "no_auth_local": state.no_auth_local,
        "user_count": user_count,
        "setup_required": !state.no_auth_local && user_count == 0,
    })))
}

// =========================================================================
// App Catalog & Templates
// =========================================================================

pub async fn list_apps(_user: AuthUser, State(state): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({ "apps": state.apps.catalog() })))
}

pub async fn get_templates(_user: AuthUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!({ "templates": list_templates() })))
}

#[derive(Deserialize)]
pub struct InstantiateTemplateReq {
    pub name: Option<String>,
}

pub async fn post_instantiate_template(
    user: AuthUser,
    Path(slug): Path<String>,
    State(state): State<AppState>,
    body: Option<Json<InstantiateTemplateReq>>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:write")?;
    let custom_name = body.and_then(|b| b.0.name);
    let proj = instantiate_template(&state.db, &slug, custom_name.as_deref())?;
    Ok(Json(json!({ "project": proj })))
}

// =========================================================================
// Projects & Graph
// =========================================================================

pub async fn list_projects(user: AuthUser, State(state): State<AppState>) -> ApiResult<Json<Value>> {
    user.require_scope("projects:read")?;
    let projects = state.db.read(queries::list_projects)?;
    Ok(Json(json!({ "projects": projects })))
}

#[derive(Deserialize)]
pub struct CreateProjectReq {
    pub name: String,
    pub slug: Option<String>,
    pub template: Option<String>,
    pub retention_days: Option<i64>,
}

pub async fn create_project(
    user: AuthUser,
    State(state): State<AppState>,
    Json(req): Json<CreateProjectReq>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:write")?;
    if req.name.trim().is_empty() {
        return Err(ApiError::bad_request("project name cannot be empty"));
    }
    let proj = if let Some(ref tpl) = req.template {
        instantiate_template(&state.db, tpl, Some(req.name.trim()))?
    } else {
        let nm = req.name.trim().to_string();
        let slug = req
            .slug
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| slugify_name(&nm));
        let ret = req.retention_days;
        state
            .db
            .write(move |conn| {
                let final_slug = if queries::get_project(conn, &slug)?.is_some() {
                    format!("{slug}-{}", &new_ulid()[20..].to_lowercase())
                } else {
                    slug
                };
                queries::create_project(conn, &nm, &final_slug, ret)
            })
            .await?
    };
    Ok(Json(json!({ "project": proj })))
}

#[derive(Deserialize)]
pub struct PatchProjectReq {
    pub name: Option<String>,
    pub durability_override: Option<Option<String>>,
    pub retention_days: Option<i64>,
    pub disk_quota_bytes: Option<Option<i64>>,
}

pub async fn patch_project(
    user: AuthUser,
    Path(id): Path<String>,
    State(state): State<AppState>,
    Json(req): Json<PatchProjectReq>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:write")?;
    let proj = state
        .db
        .write(move |conn| {
            let dur = req
                .durability_override
                .as_ref()
                .map(|o| o.as_deref());
            queries::update_project(
                conn,
                &id,
                req.name.as_deref(),
                dur,
                req.retention_days,
                req.disk_quota_bytes,
            )
        })
        .await?;
    Ok(Json(json!({ "project": proj })))
}

pub async fn delete_project(
    user: AuthUser,
    Path(id): Path<String>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:write")?;
    state
        .db
        .write(move |conn| queries::archive_project(conn, &id))
        .await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn get_project_graph(
    user: AuthUser,
    Path(id): Path<String>,
    State(state): State<AppState>,
) -> ApiResult<Json<GraphSnapshot>> {
    user.require_scope("projects:read")?;
    let snap = build_graph_snapshot(&state, &id)?;
    Ok(Json(snap))
}

// =========================================================================
// Boxes & Config
// =========================================================================

#[derive(Deserialize)]
pub struct CreateBoxReq {
    pub app_id: String,
    pub name: Option<String>,
    pub pos_x: Option<f64>,
    pub pos_y: Option<f64>,
    pub config_json: Option<Value>,
    pub fan_in_policy: Option<String>,
}

pub async fn create_box(
    user: AuthUser,
    Path(project_id): Path<String>,
    State(state): State<AppState>,
    Json(req): Json<CreateBoxReq>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:write")?;
    let app = state
        .apps
        .get(&req.app_id)
        .ok_or_else(|| ApiError::bad_request(format!("unknown app_id '{}'", req.app_id)))?;
    let cfg = req.config_json.unwrap_or_else(|| app.default_config());
    let name = req
        .name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| app.name().to_string());
    let x = req.pos_x.unwrap_or(0.0);
    let y = req.pos_y.unwrap_or(0.0);
    let fan_in = req
        .fan_in_policy
        .as_deref()
        .map(FanInPolicy::from_str)
        .unwrap_or(FanInPolicy::LatestAll);
    let pid = project_id.clone();
    let app_id = req.app_id.clone();

    let (box_node, rev) = state
        .db
        .write(move |conn| {
            let proj = queries::get_project(conn, &pid)?
                .ok_or_else(|| auto_core::error::CoreError::NotFound("project not found".into()))?;
            queries::create_box(conn, &proj.id, &name, &app_id, 1, &cfg, x, y, fan_in)
        })
        .await?;

    if box_node.app_id == "timer" {
        state.engine.wake_timers();
    }
    state.ws_hub.notify_graph_delta(
        &box_node.project_id,
        rev,
        0,
        json!({ "op": "create_box", "box": box_node }),
    );
    Ok(Json(json!({ "box": box_node, "graph_rev": rev })))
}

pub async fn get_box_detail(
    user: AuthUser,
    Path(box_id): Path<String>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:read")?;
    let (b, summary, caps, drafts, recent_runs) = state.db.read(|conn| {
        let b = queries::get_box(conn, &box_id)?
            .ok_or_else(|| auto_core::error::CoreError::NotFound("box not found".into()))?;
        let summary = queries::box_runtime_summary(conn, &b)?;
        let caps = queries::list_box_capabilities(conn, &b.id)?;
        let drafts = queries::list_asset_drafts(conn, &b.id)?;
        let runs = queries::list_box_executions(conn, &b.id, 15)?;
        Ok((b, summary, caps, drafts, runs))
    })?;

    let pub_base = state.config.public_url.trim_end_matches('/');
    let cap_views: Vec<Value> = caps
        .into_iter()
        .map(|c| {
            let token_opt = state
                .vault
                .decrypt(&c.token_ciphertext, &c.token_nonce)
                .ok()
                .and_then(|b| String::from_utf8(b).ok());
            let prefix = if c.kind == CapabilityKind::Form { "f" } else { "p" };
            let url = token_opt.as_ref().map(|t| format!("{pub_base}/{prefix}/{t}"));
            json!({
                "id": c.id,
                "kind": c.kind.as_str(),
                "url": url,
                "slots": c.slots,
                "use_count": c.use_count,
                "max_uses": c.max_uses,
                "expires_at": c.expires_at,
                "revoked_at": c.revoked_at,
                "created_at": c.created_at,
            })
        })
        .collect();

    Ok(Json(json!({
        "box": b,
        "summary": summary,
        "capabilities": cap_views,
        "drafts": drafts,
        "recent_runs": recent_runs,
    })))
}

#[derive(Deserialize)]
pub struct PatchBoxReq {
    pub expected_config_rev: Option<i64>,
    pub name: Option<String>,
    pub pos_x: Option<f64>,
    pub pos_y: Option<f64>,
    pub config_json: Option<Value>,
    pub fan_in_policy: Option<String>,
    pub enabled: Option<bool>,
}

pub async fn patch_box(
    user: AuthUser,
    Path(box_id): Path<String>,
    State(state): State<AppState>,
    Json(req): Json<PatchBoxReq>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:write")?;

    let existing = state
        .db
        .read(|conn| queries::get_box(conn, &box_id))?
        .ok_or_else(|| ApiError::not_found("box not found"))?;

    if let Some(ref cfg) = req.config_json {
        if let Some(app) = state.apps.get(&existing.app_id) {
            app.validate_config(cfg)
                .map_err(|e| ApiError::bad_request(e.to_string()))?;
        }
    }

    let fp = req.fan_in_policy.as_deref().map(FanInPolicy::from_str);
    let cfg_to_save = req.config_json.unwrap_or_else(|| existing.config_json.clone());
    let bid = box_id.clone();

    let (updated, rev) = state
        .db
        .write(move |conn| {
            let (mut b, mut rev) = queries::update_box_config(
                conn,
                &bid,
                req.expected_config_rev,
                &cfg_to_save,
                req.name.as_deref(),
                fp,
                req.enabled,
            )?;
            if let (Some(x), Some(y)) = (req.pos_x, req.pos_y) {
                rev = queries::move_boxes(conn, &b.project_id, &[(b.id.clone(), x, y)])?;
                b.pos_x = x;
                b.pos_y = y;
            }
            Ok((b, rev))
        })
        .await?;

    if updated.app_id == "timer" {
        state.engine.wake_timers();
    }
    state.ws_hub.notify_graph_delta(
        &updated.project_id,
        rev,
        0,
        json!({ "op": "update_box", "box": updated }),
    );
    Ok(Json(json!({ "box": updated, "graph_rev": rev })))
}

pub async fn delete_box(
    user: AuthUser,
    Path(box_id): Path<String>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:write")?;
    let bid = box_id.clone();
    let (project_id, rev) = state
        .db
        .write(move |conn| queries::tombstone_box(conn, &bid))
        .await?;
    state.ws_hub.notify_graph_delta(
        &project_id,
        rev,
        0,
        json!({ "op": "delete_box", "box_id": box_id }),
    );
    Ok(Json(json!({ "ok": true, "graph_rev": rev })))
}

// =========================================================================
// Edges
// =========================================================================

#[derive(Deserialize)]
pub struct CreateEdgeReq {
    pub source_box_id: String,
    pub source_port: Option<String>,
    pub dest_box_id: String,
    pub dest_port: Option<String>,
    pub kind: Option<String>,
    pub alias: Option<String>,
    pub filename_filter: Option<String>,
    pub media_type_filter: Option<String>,
}

pub async fn create_edge(
    user: AuthUser,
    Path(project_id): Path<String>,
    State(state): State<AppState>,
    Json(req): Json<CreateEdgeReq>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:write")?;
    let kind = match req.kind.as_deref() {
        Some("trigger") => EdgeKind::Trigger,
        _ => EdgeKind::Data,
    };
    let sp = req.source_port.unwrap_or_else(|| "out".into());
    let dp = req.dest_port.unwrap_or_else(|| "in".into());
    let pid = project_id.clone();

    let (edge, rev) = state
        .db
        .write(move |conn| {
            let proj = queries::get_project(conn, &pid)?
                .ok_or_else(|| auto_core::error::CoreError::NotFound("project not found".into()))?;
            queries::create_edge(
                conn,
                &proj.id,
                &req.source_box_id,
                &sp,
                &req.dest_box_id,
                &dp,
                kind,
                req.alias.as_deref(),
                req.filename_filter.as_deref(),
                req.media_type_filter.as_deref(),
            )
        })
        .await?;

    state.ws_hub.notify_graph_delta(
        &edge.project_id,
        rev,
        0,
        json!({ "op": "create_edge", "edge": edge }),
    );
    Ok(Json(json!({ "edge": edge, "graph_rev": rev })))
}

#[derive(Deserialize)]
pub struct PatchEdgeReq {
    pub alias: Option<String>,
    pub filename_filter: Option<Option<String>>,
    pub media_type_filter: Option<Option<String>>,
    pub enabled: Option<bool>,
}

pub async fn patch_edge(
    user: AuthUser,
    Path(edge_id): Path<String>,
    State(state): State<AppState>,
    Json(req): Json<PatchEdgeReq>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:write")?;
    let (edge, rev) = state
        .db
        .write(move |conn| {
            let ff = req.filename_filter.as_ref().map(|o| o.as_deref());
            let mf = req.media_type_filter.as_ref().map(|o| o.as_deref());
            queries::update_edge(conn, &edge_id, req.alias.as_deref(), ff, mf, req.enabled)
        })
        .await?;
    state.ws_hub.notify_graph_delta(
        &edge.project_id,
        rev,
        0,
        json!({ "op": "update_edge", "edge": edge }),
    );
    Ok(Json(json!({ "edge": edge, "graph_rev": rev })))
}

pub async fn delete_edge(
    user: AuthUser,
    Path(edge_id): Path<String>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:write")?;
    let eid = edge_id.clone();
    let (project_id, rev) = state
        .db
        .write(move |conn| queries::delete_edge(conn, &eid))
        .await?;
    state.ws_hub.notify_graph_delta(
        &project_id,
        rev,
        0,
        json!({ "op": "delete_edge", "edge_id": edge_id }),
    );
    Ok(Json(json!({ "ok": true, "graph_rev": rev })))
}

// =========================================================================
// Runs, HITL Submit, Retry, Cancel, & Live jaq Preview
// =========================================================================

#[derive(Deserialize, Default)]
pub struct RunBoxBody {
    pub idempotency_key: Option<String>,
    pub expected_config_rev: Option<i64>,
    pub form_payload: Option<Value>,
}

pub async fn run_box_json(
    user: AuthUser,
    Path(box_id): Path<String>,
    State(state): State<AppState>,
    body: Option<Json<RunBoxBody>>,
) -> ApiResult<Json<Value>> {
    user.require_scope("runs:trigger")?;
    let b = body.map(|j| j.0).unwrap_or_default();
    let accepted = state
        .engine
        .run_box(RunRequest {
            box_id,
            actor_user_id: Some(user.user_id),
            idempotency_key: b.idempotency_key,
            expected_config_rev: b.expected_config_rev,
            cause: TriggerCause::Manual,
            form_payload: b.form_payload,
        })
        .await?;
    Ok(Json(json!(accepted)))
}

pub async fn run_box_multipart(
    user: AuthUser,
    Path(box_id): Path<String>,
    State(state): State<AppState>,
    multipart: Multipart,
) -> ApiResult<Json<Value>> {
    user.require_scope("runs:trigger")?;
    let payload = parse_form_multipart(&state, &box_id, multipart).await?;
    let accepted = state
        .engine
        .run_box(RunRequest {
            box_id,
            actor_user_id: Some(user.user_id),
            idempotency_key: None,
            expected_config_rev: None,
            cause: TriggerCause::FormSubmit,
            form_payload: Some(payload),
        })
        .await?;
    Ok(Json(json!(accepted)))
}

pub async fn submit_hitl_json(
    user: AuthUser,
    Path((_box_id, run_id)): Path<(String, String)>,
    State(state): State<AppState>,
    Json(payload): Json<Value>,
) -> ApiResult<Json<Value>> {
    user.require_scope("runs:trigger")?;
    state.engine.submit_hitl_execution(&run_id, payload).await?;
    Ok(Json(json!({ "ok": true, "execution_id": run_id })))
}

pub async fn submit_hitl_multipart(
    user: AuthUser,
    Path((box_id, run_id)): Path<(String, String)>,
    State(state): State<AppState>,
    multipart: Multipart,
) -> ApiResult<Json<Value>> {
    user.require_scope("runs:trigger")?;
    let payload = parse_form_multipart(&state, &box_id, multipart).await?;
    state.engine.submit_hitl_execution(&run_id, payload).await?;
    Ok(Json(json!({ "ok": true, "execution_id": run_id })))
}

pub async fn retry_exact_run(
    user: AuthUser,
    Path((_box_id, run_id)): Path<(String, String)>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("runs:trigger")?;
    let accepted = state
        .engine
        .retry_exact_inputs(&run_id, Some(user.user_id))
        .await?;
    Ok(Json(json!(accepted)))
}

pub async fn cancel_run(
    user: AuthUser,
    Path((_box_id, run_id)): Path<(String, String)>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("runs:cancel")?;
    state.engine.cancel_execution(&run_id).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct PreviewJaqReq {
    pub expression: String,
    pub mode: Option<String>,
    pub output_format: Option<String>,
    pub sample_input: Option<Value>,
}

pub async fn preview_transform_box(
    user: AuthUser,
    Path(box_id): Path<String>,
    State(state): State<AppState>,
    Json(req): Json<PreviewJaqReq>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:read")?;
    let mode = req.mode.as_deref().unwrap_or("per_file");
    let fmt = req.output_format.as_deref().unwrap_or("json");

    let input_doc = if let Some(sample) = req.sample_input {
        sample
    } else {
        let edges = state
            .db
            .read(|conn| queries::incoming_data_edges(conn, &box_id))?;
        if mode == "collection" {
            let mut root = serde_json::Map::new();
            for e in edges {
                let Some(src) = state.db.read(|conn| queries::get_box(conn, &e.source_box_id))?
                else {
                    continue;
                };
                let Some(gen_id) = src.current_generation_id else {
                    continue;
                };
                let files = state
                    .db
                    .read(|conn| queries::list_generation_files(conn, &gen_id))?;
                let mut map = serde_json::Map::new();
                for f in files {
                    if f.media_type.contains("json") || f.display_name.ends_with(".json") {
                        let p = state.fs_store.resolve_rel(&f.rel_path);
                        if let Ok(raw) = std::fs::read(&p) {
                            if let Ok(v) = serde_json::from_slice::<Value>(&raw) {
                                map.insert(f.display_name, v);
                            }
                        }
                    }
                }
                root.insert(e.alias, Value::Object(map));
            }
            Value::Object(root)
        } else {
            let mut first = json!({});
            'outer: for e in edges {
                let Some(src) = state.db.read(|conn| queries::get_box(conn, &e.source_box_id))?
                else {
                    continue;
                };
                let Some(gen_id) = src.current_generation_id else {
                    continue;
                };
                let files = state
                    .db
                    .read(|conn| queries::list_generation_files(conn, &gen_id))?;
                for f in files {
                    if f.media_type.contains("json") || f.display_name.ends_with(".json") {
                        let p = state.fs_store.resolve_rel(&f.rel_path);
                        if let Ok(raw) = std::fs::read(&p) {
                            if let Ok(v) = serde_json::from_slice::<Value>(&raw) {
                                first = v;
                                break 'outer;
                            }
                        }
                    }
                }
            }
            first
        }
    };

    let (output, elapsed_us) = preview_jaq(&req.expression, input_doc.clone(), fmt, 1500)
        .map_err(|e| ApiError::bad_request(e.to_string()))?;

    Ok(Json(json!({
        "output": output,
        "elapsed_us": elapsed_us,
        "input_preview": input_doc,
    })))
}

// =========================================================================
// Asset Table Draft Staging & Atomic Commit
// =========================================================================

pub async fn list_box_assets(
    user: AuthUser,
    Path(box_id): Path<String>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:read")?;
    let (b, drafts, committed_files) = state.db.read(|conn| {
        let b = queries::get_box(conn, &box_id)?
            .ok_or_else(|| auto_core::error::CoreError::NotFound("box not found".into()))?;
        let drafts = queries::list_asset_drafts(conn, &b.id)?;
        let committed = if let Some(ref gid) = b.current_generation_id {
            queries::list_generation_files(conn, gid)?
        } else {
            Vec::new()
        };
        Ok((b, drafts, committed))
    })?;

    Ok(Json(json!({
        "box_id": b.id,
        "config": b.config_json,
        "drafts": drafts,
        "committed_files": committed_files,
    })))
}

pub async fn upload_box_assets(
    user: AuthUser,
    Path(box_id): Path<String>,
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:write")?;
    let _b = state
        .db
        .read(|conn| queries::get_box(conn, &box_id))?
        .ok_or_else(|| ApiError::not_found("box not found"))?;

    let mut uploaded = Vec::new();
    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|e| ApiError::bad_request(format!("multipart error: {e}")))?
    {
        let Some(orig_name) = field.file_name().map(|s| s.to_string()) else {
            continue;
        };
        let mime = field.content_type().map(|s| s.to_string());
        let (draft_id, rel_path, mut writer) = state
            .fs_store
            .begin_draft_file(&box_id, &orig_name, mime.as_deref())
            .map_err(|e| ApiError::internal(e.to_string()))?;

        while let Some(chunk) = field
            .chunk()
            .await
            .map_err(|e| ApiError::bad_request(format!("upload error: {e}")))?
        {
            writer
                .write_chunk(&chunk)
                .map_err(|e| ApiError::bad_request(e.to_string()))?;
        }
        let staged = writer
            .finish()
            .map_err(|e| ApiError::internal(e.to_string()))?;

        let draft = AssetDraft {
            id: draft_id,
            box_id: box_id.clone(),
            op: "upsert".into(),
            display_name: staged.display_name,
            rel_path,
            media_type: staged.media_type,
            byte_size: staged.byte_size as i64,
            sha256: staged.sha256,
            meta_json: staged.meta_json,
            uploaded_by: Some(user.user_id.clone()),
            created_at: now_ms(),
        };
        let draft_c = draft.clone();
        let replaced_rel = state
            .db
            .write(move |conn| queries::upsert_asset_draft(conn, &draft_c))
            .await?;
        if let Some(old_rel) = replaced_rel {
            state.fs_store.remove_draft_file(&old_rel);
        }
        uploaded.push(draft);
    }

    Ok(Json(json!({ "uploaded": uploaded })))
}

pub async fn delete_box_asset(
    user: AuthUser,
    Path((box_id, asset_name)): Path<(String, String)>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:write")?;
    let draft = AssetDraft {
        id: new_ulid(),
        box_id: box_id.clone(),
        op: "delete".into(),
        display_name: asset_name,
        rel_path: String::new(),
        media_type: "application/octet-stream".into(),
        byte_size: 0,
        sha256: String::new(),
        meta_json: None,
        uploaded_by: Some(user.user_id),
        created_at: now_ms(),
    };
    let draft_c = draft.clone();
    let old_rel = state
        .db
        .write(move |conn| queries::upsert_asset_draft(conn, &draft_c))
        .await?;
    if let Some(r) = old_rel {
        state.fs_store.remove_draft_file(&r);
    }
    Ok(Json(json!({ "staged_removal": draft })))
}

pub async fn commit_box_assets(
    user: AuthUser,
    Path(box_id): Path<String>,
    State(state): State<AppState>,
    body: Option<Json<Value>>,
) -> ApiResult<Json<Value>> {
    user.require_scope("runs:trigger")?;
    if let Some(Json(cfg)) = body {
        if cfg.get("columns").is_some() || cfg.get("rows").is_some() {
            let bid = box_id.clone();
            state
                .db
                .write(move |conn| {
                    queries::update_box_config(conn, &bid, None, &cfg, None, None, None)?;
                    Ok(())
                })
                .await?;
        }
    }

    let accepted = state
        .engine
        .run_box(RunRequest {
            box_id,
            actor_user_id: Some(user.user_id),
            idempotency_key: None,
            expected_config_rev: None,
            cause: TriggerCause::Manual,
            form_payload: None,
        })
        .await?;
    Ok(Json(json!(accepted)))
}

// =========================================================================
// Generations & Authenticated File Downloads
// =========================================================================

pub async fn list_generations(
    user: AuthUser,
    Path(box_id): Path<String>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:read")?;
    let gens = state
        .db
        .read(|conn| queries::list_box_generations(conn, &box_id, 50))?;
    Ok(Json(json!({ "generations": gens })))
}

pub async fn download_generation_file(
    user: AuthUser,
    Path((_box_id, _gen_id, file_id)): Path<(String, String, String)>,
    State(state): State<AppState>,
) -> Response {
    if let Err(e) = user.require_scope("projects:read") {
        return e.into_response();
    }
    let rec = match state.db.read(|conn| queries::get_file_record(conn, &file_id)) {
        Ok(Some(f)) => f,
        _ => return ApiError::not_found("file not found").into_response(),
    };
    let abs = state.fs_store.resolve_rel(&rec.rel_path);
    let bytes = match std::fs::read(&abs) {
        Ok(b) => b,
        Err(e) => return ApiError::internal(e.to_string()).into_response(),
    };
    let safe_name = rec.display_name.replace('"', "_");
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, rec.media_type)
        .header(
            CONTENT_DISPOSITION,
            format!("inline; filename=\"{safe_name}\""),
        )
        .header("x-content-type-options", "nosniff")
        .body(Body::from(bytes))
        .unwrap()
}

// =========================================================================
// Capabilities (Provision Form Link, Rotate, Revoke)
// =========================================================================

#[derive(Deserialize)]
pub struct CreateCapReq {
    pub box_id: String,
    pub kind: String,
    pub max_uses: Option<i64>,
    pub expires_at: Option<i64>,
}

pub async fn create_box_capability(
    user: AuthUser,
    State(state): State<AppState>,
    Json(req): Json<CreateCapReq>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:write")?;
    let b = state
        .db
        .read(|conn| queries::get_box(conn, &req.box_id))?
        .ok_or_else(|| ApiError::not_found("box not found"))?;
    let kind = CapabilityKind::from_str(&req.kind);
    let raw_tok = generate_capability_token();
    let hash = sha256_hex(raw_tok.as_bytes());
    let (ct, nonce) = state
        .vault
        .encrypt(raw_tok.as_bytes())
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let kv = state.vault.key_version();

    let cap = state
        .db
        .write(move |conn| {
            queries::create_capability(
                conn,
                &b.project_id,
                &b.id,
                kind,
                &hash,
                &ct,
                &nonce,
                kv,
                req.expires_at,
                req.max_uses,
            )
        })
        .await?;
    let prefix = if kind == CapabilityKind::Form { "f" } else { "p" };
    let url = format!(
        "{}/{}/{}",
        state.config.public_url.trim_end_matches('/'),
        prefix,
        raw_tok
    );
    Ok(Json(json!({ "capability_id": cap.id, "url": url, "kind": kind.as_str() })))
}

pub async fn rotate_capability(
    user: AuthUser,
    Path(cap_id): Path<String>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:write")?;
    let old = state
        .db
        .read(|conn| queries::get_capability_by_id(conn, &cap_id))?
        .ok_or_else(|| ApiError::not_found("capability not found"))?;

    let raw_tok = generate_capability_token();
    let hash = sha256_hex(raw_tok.as_bytes());
    let (ct, nonce) = state
        .vault
        .encrypt(raw_tok.as_bytes())
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let kv = state.vault.key_version();

    let new_cap = state
        .db
        .write(move |conn| {
            queries::revoke_capability(conn, &old.id)?;
            let created = queries::create_capability(
                conn,
                &old.project_id,
                &old.box_id,
                old.kind,
                &hash,
                &ct,
                &nonce,
                kv,
                old.expires_at,
                old.max_uses,
            )?;
            if !old.slots.is_empty() {
                queries::update_capability_slots(conn, &created.id, &old.slots)?;
            }
            Ok(created)
        })
        .await?;

    let prefix = if new_cap.kind == CapabilityKind::Form { "f" } else { "p" };
    let url = format!(
        "{}/{}/{}",
        state.config.public_url.trim_end_matches('/'),
        prefix,
        raw_tok
    );
    Ok(Json(json!({ "capability_id": new_cap.id, "url": url })))
}

pub async fn revoke_capability(
    user: AuthUser,
    Path(cap_id): Path<String>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:write")?;
    state
        .db
        .write(move |conn| queries::revoke_capability(conn, &cap_id))
        .await?;
    Ok(Json(json!({ "ok": true })))
}

// =========================================================================
// Secrets Vault & API Tokens
// =========================================================================

#[derive(Deserialize)]
pub struct SecretListQuery {
    pub project_id: Option<String>,
}

pub async fn list_secrets(
    user: AuthUser,
    Query(q): Query<SecretListQuery>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:read")?;
    let secrets = state
        .db
        .read(|conn| queries::list_secrets(conn, q.project_id.as_deref()))?;
    Ok(Json(json!({ "secrets": secrets })))
}

#[derive(Deserialize)]
pub struct UpsertSecretReq {
    pub name: String,
    pub value: String,
    pub project_id: Option<String>,
}

pub async fn upsert_secret(
    user: AuthUser,
    State(state): State<AppState>,
    Json(req): Json<UpsertSecretReq>,
) -> ApiResult<Json<Value>> {
    user.require_scope("secrets:write")?;
    if req.name.trim().is_empty() {
        return Err(ApiError::bad_request("secret name cannot be empty"));
    }
    let (ct, nonce) = state
        .vault
        .encrypt(req.value.as_bytes())
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let kv = state.vault.key_version();
    let nm = req.name.trim().to_string();
    let pid = req.project_id.clone();
    let meta = state
        .db
        .write(move |conn| queries::upsert_secret(conn, pid.as_deref(), &nm, &ct, &nonce, kv))
        .await?;
    Ok(Json(json!({ "secret": meta })))
}

pub async fn delete_secret(
    user: AuthUser,
    Path(name): Path<String>,
    Query(q): Query<SecretListQuery>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("secrets:write")?;
    state
        .db
        .write(move |conn| queries::delete_secret(conn, &name, q.project_id.as_deref()))
        .await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct CreateTokenReq {
    pub name: String,
    pub scopes: Vec<String>,
    pub expires_in_days: Option<i64>,
}

pub async fn post_create_token(
    user: AuthUser,
    State(state): State<AppState>,
    Json(req): Json<CreateTokenReq>,
) -> ApiResult<Json<Value>> {
    user.require_scope("ops:admin")?;
    let (id, raw) = create_api_token(
        &state,
        &user.user_id,
        &req.name,
        &req.scopes,
        req.expires_in_days,
    )?;
    Ok(Json(json!({ "id": id, "token": raw, "scopes": req.scopes })))
}

pub async fn list_tokens(user: AuthUser, State(state): State<AppState>) -> ApiResult<Json<Value>> {
    user.require_scope("ops:admin")?;
    let tokens = state.db.read(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, name, scopes_json, last_used_at, expires_at, revoked_at, created_at
             FROM api_tokens WHERE user_id = ?1 ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![user.user_id], |r| {
            let sj: String = r.get(2)?;
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "name": r.get::<_, String>(1)?,
                "scopes": serde_json::from_str::<Value>(&sj).unwrap_or(json!([])),
                "last_used_at": r.get::<_, Option<i64>>(3)?,
                "expires_at": r.get::<_, Option<i64>>(4)?,
                "revoked_at": r.get::<_, Option<i64>>(5)?,
                "created_at": r.get::<_, i64>(6)?,
            }))
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    })?;
    Ok(Json(json!({ "tokens": tokens })))
}

// =========================================================================
// Events, Portable Export/Import, Engine Diagnostics, Health & Prometheus
// =========================================================================

#[derive(Deserialize)]
pub struct EventsQuery {
    pub after_seq: Option<i64>,
    pub before_seq: Option<i64>,
    pub limit: Option<i64>,
}

pub async fn list_project_events(
    user: AuthUser,
    Path(project_id): Path<String>,
    Query(q): Query<EventsQuery>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:read")?;
    let proj = state
        .db
        .read(|conn| queries::get_project(conn, &project_id))?
        .ok_or_else(|| ApiError::not_found("project not found"))?;
    let events = state.db.read(|conn| {
        queries::list_events(
            conn,
            &proj.id,
            q.before_seq,
            q.after_seq,
            q.limit.unwrap_or(100),
        )
    })?;
    Ok(Json(json!({ "events": events })))
}

#[derive(Deserialize)]
pub struct ExportQuery {
    pub bundle: Option<bool>,
}

pub async fn export_project(
    user: AuthUser,
    Path(project_id): Path<String>,
    Query(q): Query<ExportQuery>,
    State(state): State<AppState>,
) -> Response {
    if let Err(e) = user.require_scope("projects:read") {
        return e.into_response();
    }
    if q.bundle.unwrap_or(false) {
        let tmp = std::env::temp_dir().join(format!("auto_exp_{}.tar.zst", new_ulid()));
        match export_project_bundle(&state.db, &state.fs_store, &project_id, &tmp) {
            Ok(()) => {
                let bytes = std::fs::read(&tmp).unwrap_or_default();
                let _ = std::fs::remove_file(&tmp);
                Response::builder()
                    .status(StatusCode::OK)
                    .header(CONTENT_TYPE, "application/zstd")
                    .header(
                        CONTENT_DISPOSITION,
                        format!("attachment; filename=\"{project_id}.auto.tar.zst\""),
                    )
                    .body(Body::from(bytes))
                    .unwrap()
            }
            Err(e) => ApiError::from(e).into_response(),
        }
    } else {
        match export_project_toml(&state.db, &project_id) {
            Ok(toml_str) => Response::builder()
                .status(StatusCode::OK)
                .header(CONTENT_TYPE, "application/toml; charset=utf-8")
                .header(
                    CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{project_id}.auto.toml\""),
                )
                .body(Body::from(toml_str))
                .unwrap(),
            Err(e) => ApiError::from(e).into_response(),
        }
    }
}

pub async fn import_project(
    user: AuthUser,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:write")?;
    let ct = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let project = if ct.contains("zstd") || ct.contains("octet-stream") {
        let tmp = std::env::temp_dir().join(format!("auto_imp_{}.tar.zst", new_ulid()));
        std::fs::write(&tmp, &body).map_err(|e| ApiError::internal(e.to_string()))?;
        let res = import_project_bundle(&state.db, &state.fs_store, &tmp, None).await;
        let _ = std::fs::remove_file(&tmp);
        res?
    } else {
        let toml_str =
            std::str::from_utf8(&body).map_err(|e| ApiError::bad_request(e.to_string()))?;
        let (p, _) = import_project_toml(&state.db, toml_str, None).await?;
        p
    };
    Ok(Json(json!({ "project": project })))
}

pub async fn get_engine_stats(
    user: AuthUser,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:read")?;
    let m = &state.engine.metrics;
    let (dag_p50, dag_p95, dag_p99) = m.dag_hop_us.percentiles();
    let (wal_p50, wal_p95, wal_p99) = m.wal_commit_us.percentiles();
    let (jaq_p50, jaq_p95, jaq_p99) = m.jaq_eval_us.percentiles();
    let (ref_p50, ref_p95, ref_p99) = m.reflink_us.percentiles();
    let writer = state.db.writer_stats();
    let wal_bytes = state.db.wal_size_bytes();
    let (avail_bytes, total_bytes) = state.fs_store.disk_space().unwrap_or((0, 0));

    Ok(Json(json!({
        "uptime_seconds": state.started_at.elapsed().as_secs(),
        "durability": state.config.durability.to_string(),
        "restored_paused": state.engine.is_restored_paused()?,
        "rss_mb": m.rss_mb(),
        "disk_free_mb": avail_bytes / (1024 * 1024),
        "disk_total_mb": total_bytes / (1024 * 1024),
        "ws_peers": state.ws_hub.total_peers(),
        "active_runs": m.active_runs.load(std::sync::atomic::Ordering::Relaxed),
        "queued_runs": m.queued_runs.load(std::sync::atomic::Ordering::Relaxed),
        "runs_succeeded": m.runs_succeeded.load(std::sync::atomic::Ordering::Relaxed),
        "runs_failed": m.runs_failed.load(std::sync::atomic::Ordering::Relaxed),
        "ai_tokens_in_total": m.ai_tokens_in.load(std::sync::atomic::Ordering::Relaxed),
        "ai_tokens_out_total": m.ai_tokens_out.load(std::sync::atomic::Ordering::Relaxed),
        "ai_cost_microusd_total": m.ai_cost_microusd.load(std::sync::atomic::Ordering::Relaxed),
        "ai_cache_hits_total": m.ai_cache_hits.load(std::sync::atomic::Ordering::Relaxed),
        "wal_bytes": wal_bytes,
        "writer_batches_total": writer.batches,
        "writer_ops_total": writer.ops,
        "writer_max_batch": writer.max_batch,
        "dag_hop_us": { "p50": dag_p50, "p95": dag_p95, "p99": dag_p99 },
        "wal_commit_us": { "p50": wal_p50, "p95": wal_p95, "p99": wal_p99 },
        "jaq_eval_us": { "p50": jaq_p50, "p95": jaq_p95, "p99": jaq_p99 },
        "reflink_us": { "p50": ref_p50, "p95": ref_p95, "p99": ref_p99 },
    })))
}

pub async fn trigger_gc(user: AuthUser, State(state): State<AppState>) -> ApiResult<Json<Value>> {
    user.require_scope("ops:admin")?;
    let removed = state.engine.run_gc_pass().await?;
    Ok(Json(json!({ "reclaimed_generations": removed })))
}

pub async fn health_live() -> impl IntoResponse {
    (StatusCode::OK, Json(json!({ "status": "live" })))
}

pub async fn health_ready(State(state): State<AppState>) -> Response {
    let db_ok = state.db.read(|c| {
        let one: i64 = c.query_row("SELECT 1", [], |r| r.get(0))?;
        Ok(one == 1)
    });
    let disk_ok = state
        .fs_store
        .check_disk_headroom(
            state.config.disk_reserve_bytes,
            state.config.disk_reserve_pct,
        )
        .is_ok();
    let paused = state.engine.is_restored_paused().unwrap_or(false);
    if matches!(db_ok, Ok(true)) && disk_ok {
        (
            StatusCode::OK,
            Json(json!({ "status": "ready", "restored_paused": paused })),
        )
            .into_response()
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "status": "not_ready", "disk_ok": disk_ok })),
        )
            .into_response()
    }
}

pub async fn prometheus_metrics(State(state): State<AppState>) -> Response {
    let text = state
        .engine
        .metrics
        .render_prometheus(state.db.wal_size_bytes(), state.db.writer_stats());
    (
        StatusCode::OK,
        [(CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8")],
        text,
    )
        .into_response()
}
