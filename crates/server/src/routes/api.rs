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
    export_project_bundle, export_project_toml, import_project_bundle_limited, import_project_toml,
};
use auto_core::vault::{generate_api_token, generate_capability_token, sha256_hex};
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
    let (user, password_hash) = state
        .db
        .read(|conn| queries::get_user_by_username(conn, req.username.trim()))?
        .ok_or_else(|| ApiError::unauthorized("invalid username or password"))?;
    let expected = password_hash.clone();
    if user.disabled_at.is_some()
        || !tokio::task::spawn_blocking(move || verify_password(&req.password, &password_hash))
            .await
            .map_err(|_| ApiError::internal("password verification failed"))?
    {
        return Err(ApiError::unauthorized("invalid username or password"));
    }

    let raw_token = generate_api_token();
    let token_hash = sha256_hex(raw_token.as_bytes());
    let csrf_token = generate_api_token();
    let uid = user.id.clone();
    let csrf_c = csrf_token.clone();
    let ttl_ms = 14 * 86_400_000i64;
    state
        .db
        .write(move |conn| {
            if !conn.query_row("SELECT EXISTS(SELECT 1 FROM users WHERE id=? AND password_hash=? AND disabled_at IS NULL)",params![uid,expected],|r|r.get::<_,bool>(0))?{
                return Err(auto_core::error::CoreError::Unauthorized("account changed, sign in again".into()));
            }
            queries::create_session(
                conn,
                &token_hash,
                &uid,
                "cookie",
                Some(&csrf_c),
                Some(now_ms() + ttl_ms),
            )
        })
        .await?;

    let secure = if state.config.public_url.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    let cookie = format!(
        "{SESSION_COOKIE_NAME}={raw_token}; Path=/; HttpOnly; SameSite=Strict; Max-Age=1209600{secure}"
    );
    let body = Json(json!({
        "user": { "id": user.id, "username": user.username,"role":state.db.read(|c|crate::access::role(c,&user.id))? },
        "csrf_token": csrf_token,
    }));
    Ok(([(SET_COOKIE, cookie)], body).into_response())
}

pub async fn auth_logout(
    _user: AuthUser,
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
    let clear = format!("{SESSION_COOKIE_NAME}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0");
    Ok(([(SET_COOKIE, clear)], Json(json!({ "ok": true }))).into_response())
}

pub async fn auth_me(user: AuthUser, State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let user_count = state.db.read(queries::count_users)?;
    let restored_paused = state.engine.is_restored_paused()?;
    Ok(Json(json!({
        "user": { "id": user.user_id, "username": user.username,"role":user.role },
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
    Ok(Json(json!({ "apps": state.apps.list_meta() })))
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
    let proj = instantiate_template(&state.db, &slug, custom_name.as_deref()).await?;
    Ok(Json(json!({ "project": proj })))
}

// =========================================================================
// Projects & Graph
// =========================================================================

pub async fn list_projects(
    user: AuthUser,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:read")?;
    let projects = state.db.read(|c| {
        let mut projects = queries::list_projects(c)?;
        crate::access::filter_projects(c, &user, &mut projects)?;
        Ok(projects)
    })?;
    Ok(Json(json!({ "projects": projects })))
}

pub async fn get_project(
    user: AuthUser,
    Path(id): Path<String>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:read")?;
    let project = state
        .db
        .read(|c| queries::get_project(c, &id))?
        .ok_or_else(|| ApiError::not_found("project not found"))?;
    Ok(Json(json!({"project":project})))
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
        instantiate_template(&state.db, tpl, Some(req.name.trim())).await?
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
            let dur = req.durability_override.as_ref().map(|o| o.as_deref());
            if let Some(quota) = req.disk_quota_bytes {
                conn.execute(
                    "UPDATE projects SET disk_quota_bytes=?1 WHERE id=?2",
                    params![quota.unwrap_or(10737418240), id],
                )?;
            }
            queries::update_project(conn, &id, req.name.as_deref(), dur, req.retention_days)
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

pub async fn restore_project(
    user: AuthUser,
    Path(id): Path<String>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:write")?;
    state
        .db
        .write(move |conn| queries::restore_project(conn, &id))
        .await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn patch_graph(
    user: AuthUser,
    Path(id): Path<String>,
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> ApiResult<Json<GraphSnapshot>> {
    user.require_scope("projects:write")?;
    user.require_scope("projects:read")?;
    crate::ws::patch_graph(&state, id.clone(), user.user_id, body)
        .await
        .map_err(|e| match e {
            auto_core::error::CoreError::Json(e) => ApiError::bad_request(e.to_string()),
            other => other.into(),
        })?;
    Ok(Json(build_graph_snapshot(&state, &id)?))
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
    #[serde(alias = "config_json")]
    pub config: Option<Value>,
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
    let cfg = match req.config {
        Some(raw) => app
            .validate_config(&raw)
            .map_err(|e| ApiError::bad_request(e.to_string()))?,
        None => app.default_config(),
    };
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
        .unwrap_or(FanInPolicy::Fifo);
    let pid = project_id.clone();
    let app_id = req.app_id.clone();

    let (box_node, rev) = state
        .db
        .write(move |conn| {
            let proj = queries::get_project(conn, &pid)?
                .ok_or_else(|| auto_core::error::CoreError::NotFound("project not found".into()))?;
            let result = queries::create_box(
                conn,
                &proj.id,
                &name,
                &app_id,
                app.version().into(),
                &cfg,
                x,
                y,
                fan_in,
            )?;
            super::v2::hold_effect(conn, &proj.id, &app_id)?;
            queries::append_event(
                conn,
                &proj.id,
                Some(&result.0.id),
                None,
                None,
                Some(&user.user_id),
                "box.created",
                None,
                None,
                &json!({"graph_rev":result.1}),
            )?;
            Ok(result)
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

fn can_issue_link(user: &AuthUser, config: &Value) -> bool {
    if user.is_admin() || config["review"] != true {
        return true;
    }
    user.has_scope("runs:trigger")
        && config.get("reviewers").is_none_or(|ids| {
            ids.as_array()
                .is_some_and(|a| a.iter().any(|v| v == &user.user_id || v == &user.username))
        })
}
pub async fn get_box_detail(
    user: AuthUser,
    Path(box_id): Path<String>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:read")?;
    let (b, summary, mut caps, drafts, recent_runs) = state.db.read(|conn| {
        let b = queries::get_box(conn, &box_id)?
            .ok_or_else(|| auto_core::error::CoreError::NotFound("box not found".into()))?;
        let summary = queries::box_runtime_summary(conn, &b)?;
        let caps = queries::list_box_capabilities(conn, &b.id)?;
        let drafts = queries::list_asset_drafts(conn, &b.id)?;
        let runs = queries::list_box_executions(conn, &b.id, 15)?;
        Ok((b, summary, caps, drafts, runs))
    })?;

    // Capability URLs are bearer credentials. Never expose them in read-only box details.
    if !user.has_scope("projects:write")
        || !can_issue_link(&user, &b.config)
        || !state
            .db
            .read(|c| crate::access::allows(c, &user, &b.project_id, true))?
    {
        caps.clear();
    }
    let pub_base = state.config.public_url.trim_end_matches('/');
    let cap_views: Vec<Value> = caps
        .into_iter()
        .map(|c| {
            let token_opt = state
                .vault
                .decrypt(&c.token_ciphertext, &c.token_nonce)
                .ok()
                .and_then(|b| String::from_utf8(b).ok());
            let prefix = if c.kind == CapabilityKind::PublicForm {
                "f"
            } else {
                "p"
            };
            let url = token_opt
                .as_ref()
                .map(|t| format!("{pub_base}/{prefix}/{t}"));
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
    #[serde(alias = "config_json")]
    pub config: Option<Value>,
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

    if let Some(ref cfg) = req.config {
        if let Some(app) = state.apps.get(&existing.app_id) {
            app.validate_config(cfg)
                .map_err(|e| ApiError::bad_request(e.to_string()))?;
        }
    }

    let fp = req.fan_in_policy.as_deref().map(FanInPolicy::from_str);
    let position_only =
        req.config.is_none() && req.name.is_none() && fp.is_none() && req.enabled.is_none();
    let cfg_to_save = req.config.unwrap_or_else(|| existing.config.clone());
    let bid = box_id.clone();

    let (updated, rev) = state
        .db
        .write(move |conn| {
            if position_only {
                let mut b = queries::get_box(conn, &bid)?
                    .ok_or_else(|| auto_core::error::CoreError::NotFound("box not found".into()))?;
                b.pos_x = req.pos_x.unwrap_or(b.pos_x);
                b.pos_y = req.pos_y.unwrap_or(b.pos_y);
                let rev = queries::move_boxes(conn, &b.project_id, &[(bid, b.pos_x, b.pos_y)])?;
                queries::append_event(
                    conn,
                    &b.project_id,
                    Some(&b.id),
                    None,
                    None,
                    Some(&user.user_id),
                    "box.moved",
                    None,
                    None,
                    &json!({"graph_rev":rev}),
                )?;
                return Ok((b, rev));
            }
            let (mut b, rev) = queries::update_box_config(
                conn,
                &bid,
                req.expected_config_rev.or(Some(existing.config_rev)),
                &cfg_to_save,
                req.name.as_deref(),
                fp,
                req.enabled,
            )?;
            if b.config != existing.config || b.enabled != existing.enabled {
                super::v2::hold_effect(conn, &b.project_id, &b.app_id)?;
            }
            if req.pos_x.is_some() || req.pos_y.is_some() {
                b.pos_x = req.pos_x.unwrap_or(b.pos_x);
                b.pos_y = req.pos_y.unwrap_or(b.pos_y);
                conn.execute(
                    "UPDATE boxes SET pos_x=?1,pos_y=?2 WHERE id=?3",
                    params![b.pos_x, b.pos_y, b.id],
                )?;
            }
            queries::append_event(
                conn,
                &b.project_id,
                Some(&b.id),
                None,
                None,
                Some(&user.user_id),
                "box.updated",
                None,
                None,
                &json!({"graph_rev":rev}),
            )?;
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
        .write(move |conn| {
            let result = queries::tombstone_box(conn, &bid)?;
            queries::append_event(
                conn,
                &result.0,
                Some(&bid),
                None,
                None,
                Some(&user.user_id),
                "box.deleted",
                None,
                None,
                &json!({"graph_rev":result.1}),
            )?;
            Ok(result)
        })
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
            let result = queries::create_edge(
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
            )?;
            queries::append_event(
                conn,
                &proj.id,
                None,
                None,
                None,
                Some(&user.user_id),
                "edge.created",
                None,
                None,
                &json!({"graph_rev":result.1,"edge_id":result.0.id}),
            )?;
            Ok(result)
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
            let result =
                queries::update_edge(conn, &edge_id, req.alias.as_deref(), ff, mf, req.enabled)?;
            queries::append_event(
                conn,
                &result.0.project_id,
                None,
                None,
                None,
                Some(&user.user_id),
                "edge.updated",
                None,
                None,
                &json!({"graph_rev":result.1,"edge_id":edge_id}),
            )?;
            Ok(result)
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
        .write(move |conn| {
            let result = queries::delete_edge(conn, &eid)?;
            queries::append_event(
                conn,
                &result.0,
                None,
                None,
                None,
                Some(&user.user_id),
                "edge.deleted",
                None,
                None,
                &json!({"graph_rev":result.1,"edge_id":eid}),
            )?;
            Ok(result)
        })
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

pub(crate) fn validate_json_uploads(payload: &Value) -> ApiResult<()> {
    for upload in payload["uploaded_files"].as_array().into_iter().flatten() {
        if upload.get("local_path").is_some() || upload.get("staged_rel_path").is_some() {
            return Err(ApiError::bad_request(
                "use multipart or base64 for file uploads",
            ));
        }
    }
    Ok(())
}

fn execution_path(state: &AppState, id: String) -> ApiResult<Path<(String, String)>> {
    let run = state
        .db
        .read(|c| queries::get_execution(c, &id))?
        .ok_or_else(|| ApiError::not_found("execution not found"))?;
    Ok(Path((run.box_id, id)))
}
pub async fn execution_cancel(
    user: AuthUser,
    Path(id): Path<String>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    cancel_run(user, execution_path(&state, id)?, State(state)).await
}
pub async fn execution_retry(
    user: AuthUser,
    Path(id): Path<String>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    retry_exact_run(user, execution_path(&state, id)?, State(state)).await
}
pub async fn execution_submit(
    user: AuthUser,
    Path(id): Path<String>,
    State(state): State<AppState>,
    request: axum::extract::Request,
) -> ApiResult<Json<Value>> {
    use axum::extract::FromRequest;
    let path = execution_path(&state, id)?;
    if request
        .headers()
        .get(CONTENT_TYPE)
        .is_some_and(|v| v.as_bytes().starts_with(b"multipart/form-data"))
    {
        let form = Multipart::from_request(request, &state)
            .await
            .map_err(|e| ApiError::bad_request(e.to_string()))?;
        submit_hitl_multipart(user, path, State(state), form).await
    } else {
        let body = Json::<Value>::from_request(request, &state)
            .await
            .map_err(|e| ApiError::bad_request(e.to_string()))?;
        submit_hitl_json(user, path, State(state), body).await
    }
}

pub async fn run_box_json(
    user: AuthUser,
    Path(box_id): Path<String>,
    State(state): State<AppState>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> ApiResult<(StatusCode, Json<Value>)> {
    use axum::extract::FromRequest;
    user.require_scope("runs:trigger")?;
    let b = if headers
        .get(CONTENT_TYPE)
        .is_some_and(|v| v.as_bytes().starts_with(b"multipart/form-data"))
    {
        let multipart = Multipart::from_request(request, &state)
            .await
            .map_err(|e| ApiError::bad_request(e.to_string()))?;
        return run_box_multipart(user, Path(box_id), State(state), headers, multipart).await;
    } else if headers.contains_key(CONTENT_TYPE) {
        Json::<RunBoxBody>::from_request(request, &state)
            .await
            .map_err(|e| ApiError::bad_request(e.to_string()))?
            .0
    } else {
        RunBoxBody::default()
    };
    if let Some(payload) = &b.form_payload {
        validate_json_uploads(payload)?;
    }
    // Auto-commit any incoming asset_table boxes that still have uncommitted drafts
    // (e.g. older projects created before asset_table committed on upload/create).
    let bid_for_deps = box_id.clone();
    let pending_assets: Vec<String> = state
        .db
        .read(move |conn| {
            let mut ids = Vec::new();
            for edge in queries::incoming_data_edges(conn, &bid_for_deps)? {
                if let Some(src) = queries::get_box(conn, &edge.source_box_id)? {
                    if src.app_id == "asset_table"
                        && src.current_generation_id.is_none()
                        && !queries::list_asset_drafts(conn, &src.id)?.is_empty()
                    {
                        ids.push(src.id);
                    }
                }
            }
            Ok(ids)
        })?;
    for aid in pending_assets {
        if state
            .engine
            .run_box(RunRequest {
                box_id: aid.clone(),
                actor_user_id: Some(user.user_id.clone()),
                idempotency_key: None,
                expected_config_rev: None,
                cause: TriggerCause::Manual,
                form_payload: None,
            })
            .await
            .is_ok()
        {
            for _ in 0..250 {
                let check_id = aid.clone();
                let ready = state
                    .db
                    .read(move |conn| {
                        Ok(queries::get_box(conn, &check_id)?
                            .is_some_and(|b| b.current_generation_id.is_some()))
                    })
                    .unwrap_or(false);
                if ready {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        }
    }

    let accepted = state
        .engine
        .run_box(RunRequest {
            box_id,
            actor_user_id: Some(user.user_id),
            idempotency_key: headers
                .get("idempotency-key")
                .and_then(|v| v.to_str().ok())
                .map(String::from)
                .or(b.idempotency_key),
            expected_config_rev: b.expected_config_rev,
            cause: TriggerCause::Manual,
            form_payload: b.form_payload,
        })
        .await?;
    Ok((StatusCode::ACCEPTED, Json(json!(accepted))))
}

pub async fn run_box_multipart(
    user: AuthUser,
    Path(box_id): Path<String>,
    State(state): State<AppState>,
    headers: HeaderMap,
    multipart: Multipart,
) -> ApiResult<(StatusCode, Json<Value>)> {
    user.require_scope("runs:trigger")?;
    let (payload, mut drafts) = parse_form_multipart(&state, &box_id, multipart).await?;
    tokio::spawn(async move {
        let accepted = state
            .engine
            .run_box(RunRequest {
                box_id,
                actor_user_id: Some(user.user_id),
                idempotency_key: headers
                    .get("idempotency-key")
                    .and_then(|v| v.to_str().ok())
                    .map(String::from),
                expected_config_rev: None,
                cause: TriggerCause::FormSubmit,
                form_payload: Some(payload),
            })
            .await?;
        if !accepted.deduplicated {
            drafts.accept();
        }
        Ok((StatusCode::ACCEPTED, Json(json!(accepted))))
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))?
}

pub async fn submit_hitl_json(
    user: AuthUser,
    Path((_box_id, run_id)): Path<(String, String)>,
    State(state): State<AppState>,
    Json(payload): Json<Value>,
) -> ApiResult<Json<Value>> {
    user.require_scope("runs:trigger")?;
    validate_json_uploads(&payload)?;
    state
        .engine
        .submit_hitl_execution(&run_id, payload, Some(user.user_id))
        .await?;
    Ok(Json(json!({ "ok": true, "execution_id": run_id })))
}

pub async fn submit_hitl_multipart(
    user: AuthUser,
    Path((box_id, run_id)): Path<(String, String)>,
    State(state): State<AppState>,
    multipart: Multipart,
) -> ApiResult<Json<Value>> {
    user.require_scope("runs:trigger")?;
    let (payload, mut drafts) = parse_form_multipart(&state, &box_id, multipart).await?;
    tokio::spawn(async move {
        state
            .engine
            .submit_hitl_execution(&run_id, payload, Some(user.user_id))
            .await?;
        drafts.accept();
        Ok(Json(json!({ "ok": true, "execution_id": run_id })))
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))?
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
    state
        .engine
        .cancel_execution(&run_id, Some(user.user_id))
        .await?;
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
                let Some(src) = state
                    .db
                    .read(|conn| queries::get_box(conn, &e.source_box_id))?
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
                let Some(src) = state
                    .db
                    .read(|conn| queries::get_box(conn, &e.source_box_id))?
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
        "config": b.config,
        "drafts": drafts,
        "committed_files": committed_files,
    })))
}

#[derive(Deserialize)]
pub struct CommitQuery {
    #[serde(default)]
    pub commit: bool,
}
pub async fn upload_box_assets(
    Query(query): Query<CommitQuery>,
    user: AuthUser,
    Path(box_id): Path<String>,
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:write")?;
    if query.commit {
        user.require_scope("runs:trigger")?;
    }
    let _b = state
        .db
        .read(|conn| queries::get_box(conn, &box_id))?
        .filter(|b| b.app_id == "asset_table")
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

    if query.commit {
        let Json(mut result) = commit_box_assets(user, Path(box_id), State(state), None).await?;
        result["uploaded"] = json!(uploaded);
        return Ok(Json(result));
    }
    Ok(Json(json!({ "uploaded": uploaded })))
}

pub async fn delete_box_asset(
    Query(query): Query<CommitQuery>,
    user: AuthUser,
    Path((box_id, asset_name)): Path<(String, String)>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:write")?;
    if query.commit {
        user.require_scope("runs:trigger")?;
    }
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
        uploaded_by: Some(user.user_id.clone()),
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
    if query.commit {
        let Json(mut result) = commit_box_assets(user, Path(box_id), State(state), None).await?;
        result["removed"] = json!(draft);
        return Ok(Json(result));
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
            user.require_scope("projects:write")?;
            let bid = box_id.clone();
            let (updated, rev) = state
                .db
                .write(move |conn| {
                    queries::update_box_config(conn, &bid, None, &cfg, None, None, None)
                })
                .await?;
            state.ws_hub.notify_graph_delta(
                &updated.project_id,
                rev,
                0,
                json!({"op":"update_box","box":updated}),
            );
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

#[derive(Deserialize)]
pub struct Page {
    limit: Option<i64>,
    before_seq: Option<i64>,
}
pub async fn list_generations(
    Query(page): Query<Page>,
    user: AuthUser,
    Path(box_id): Path<String>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:read")?;
    let gens = state.db.read(|conn| {
        queries::list_box_generations(
            conn,
            &box_id,
            page.limit.unwrap_or(50).clamp(1, 200),
            page.before_seq,
        )
    })?;
    Ok(Json(json!({ "generations": gens })))
}

pub async fn generation_files(
    user: AuthUser,
    Path(id): Path<String>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:read")?;
    let files = state.db.read(|c| queries::list_generation_files(c, &id))?;
    Ok(Json(json!({"files":files})))
}
pub async fn content(
    user: AuthUser,
    Path(id): Path<String>,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    user.require_scope("projects:read")?;
    Ok(super::public::stream_file(&state, None, &id, "auto", &headers).await)
}

pub async fn download_generation_file(
    user: AuthUser,
    Path((box_id, gen_id, file_id)): Path<(String, String, String)>,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if let Err(e) = user.require_scope("projects:read") {
        return e.into_response();
    }
    if !matches!(state.db.read(|conn| queries::get_file_record(conn, &file_id)),Ok(Some(f)) if f.box_id==box_id && f.generation_id==gen_id)
    {
        return ApiError::not_found("file not found").into_response();
    }
    super::public::stream_file(&state, None, &file_id, "auto", &headers).await
}

// =========================================================================
// Capabilities (Provision Form Link, Rotate, Revoke)
// =========================================================================

#[derive(Deserialize)]
pub struct CreateCapReq {
    #[serde(default)]
    pub box_id: String,
    pub kind: String,
    pub max_uses: Option<i64>,
    pub expires_at: Option<i64>,
}

pub async fn box_links(
    user: AuthUser,
    path: Path<String>,
    state: State<AppState>,
) -> ApiResult<Json<Value>> {
    let Json(detail) = get_box_detail(user, path, state).await?;
    Ok(Json(json!({"capabilities":detail["capabilities"]})))
}
pub async fn new_link(
    user: AuthUser,
    Path(id): Path<String>,
    state: State<AppState>,
    Json(mut body): Json<CreateCapReq>,
) -> ApiResult<Json<Value>> {
    body.box_id = id;
    create_box_capability(user, state, Json(body)).await
}
fn link_path(state: &AppState, Path((id, cap)): Path<(String, String)>) -> ApiResult<Path<String>> {
    state
        .db
        .read(|c| queries::get_capability_by_id(c, &cap))?
        .filter(|c| c.box_id == id)
        .ok_or_else(|| ApiError::not_found("capability not found"))?;
    Ok(Path(cap))
}
pub async fn delete_link(
    user: AuthUser,
    path: Path<(String, String)>,
    state: State<AppState>,
) -> ApiResult<Json<Value>> {
    revoke_capability(user, link_path(&state, path)?, state).await
}
pub async fn rotate_link(
    user: AuthUser,
    path: Path<(String, String)>,
    state: State<AppState>,
) -> ApiResult<Json<Value>> {
    rotate_capability(user, link_path(&state, path)?, state).await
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
    crate::access::check(&state, &user, &b.project_id, true)?;
    if !can_issue_link(&user, &b.config) {
        return Err(ApiError::forbidden("not permitted to issue a review link"));
    }
    if req.max_uses.is_some_and(|n| n < 1) || req.expires_at.is_some_and(|n| n <= now_ms()) {
        return Err(ApiError::bad_request(
            "expected positive use limit and a future expiry",
        ));
    }
    let kind = CapabilityKind::from_str(&req.kind);
    if kind.as_str() != req.kind
        || (kind == CapabilityKind::PublicForm && b.app_id != "input_form")
        || (kind != CapabilityKind::PublicForm && b.app_id != "publish_files")
    {
        return Err(ApiError::bad_request("invalid capability for this app"));
    }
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
            let active = queries::get_box(conn, &b.id)?
                .ok_or_else(|| auto_core::error::CoreError::NotFound("box".into()))?;
            if active.current_config_id != b.current_config_id
                || !crate::access::allows(conn, &user, &b.project_id, true)?
            {
                return Err(auto_core::error::CoreError::Conflict(
                    "authority_changed".into(),
                ));
            }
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
    let prefix = if kind == CapabilityKind::PublicForm {
        "f"
    } else {
        "p"
    };
    let url = format!(
        "{}/{}/{}",
        state.config.public_url.trim_end_matches('/'),
        prefix,
        raw_tok
    );
    Ok(Json(
        json!({ "capability_id": cap.id, "url": url, "kind": kind.as_str() }),
    ))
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
            let old = queries::get_capability_by_id(conn, &old.id)?.ok_or_else(|| {
                auto_core::error::CoreError::NotFound("capability not found".into())
            })?;
            if old.revoked_at.is_some() {
                return Err(auto_core::error::CoreError::Conflict("link_revoked".into()));
            }
            let b = queries::get_box(conn, &old.box_id)?
                .ok_or_else(|| auto_core::error::CoreError::NotFound("box".into()))?;
            if !can_issue_link(&user, &b.config) {
                return Err(auto_core::error::CoreError::Unauthorized(
                    "reviewer required".into(),
                ));
            }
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
                queries::update_capability_slots(
                    conn,
                    &created.id,
                    &old.slots,
                    old.expires_at,
                    old.max_uses,
                )?;
            }
            Ok(created)
        })
        .await?;

    let prefix = if new_cap.kind == CapabilityKind::PublicForm {
        "f"
    } else {
        "p"
    };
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
    pub projects: Option<Vec<String>>,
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
        req.projects,
    )
    .await?;
    Ok(Json(
        json!({ "id": id, "token": raw, "scopes": req.scopes }),
    ))
}

pub async fn revoke_token(
    user: AuthUser,
    Path(id): Path<String>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("ops:admin")?;
    let changed=state.db.write(move |c|Ok(c.execute("UPDATE sessions SET revoked_at=?1 WHERE user_id=?2 AND kind='api_token' AND json_extract(label,'$.id')=?3 AND revoked_at IS NULL",params![now_ms(),user.user_id,id])?)).await?;
    if changed == 0 {
        return Err(ApiError::not_found("token not found"));
    }
    Ok(Json(json!({"ok":true})))
}
pub async fn list_tokens(user: AuthUser, State(state): State<AppState>) -> ApiResult<Json<Value>> {
    user.require_scope("ops:admin")?;
    let tokens = state.db.read(|conn| {
        let mut stmt = conn.prepare(
            "SELECT json_extract(label,'$.id'), json_extract(label,'$.name'), json_extract(label,'$.scopes'), json_extract(label,'$.last_used_at'), expires_at, revoked_at, created_at
             FROM sessions WHERE kind='api_token' AND user_id = ?1 ORDER BY created_at DESC",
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
        let id = project_id.clone();
        let result = tokio::task::spawn_blocking(move || -> auto_core::error::CoreResult<_> {
            let tmp = tempfile::NamedTempFile::new()?;
            export_project_bundle(&state.db, &state.fs_store, &id, tmp.path())?;
            Ok(tmp.into_file())
        })
        .await;
        match result {
            Ok(Ok(file)) => {
                let stream = tokio_util::io::ReaderStream::new(tokio::fs::File::from_std(file));
                Response::builder()
                    .status(StatusCode::OK)
                    .header(CONTENT_TYPE, "application/zstd")
                    .header(
                        CONTENT_DISPOSITION,
                        format!("attachment; filename=\"{project_id}.auto.tar.zst\""),
                    )
                    .body(Body::from_stream(stream))
                    .unwrap()
            }
            Ok(Err(e)) => ApiError::from(e).into_response(),
            Err(e) => ApiError::internal(e.to_string()).into_response(),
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
    body: Body,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:write")?;
    let ct = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let project = if ct.contains("zstd") || ct.contains("octet-stream") {
        use futures::StreamExt;
        use tokio::io::AsyncWriteExt;
        let tmp = tempfile::NamedTempFile::new().map_err(|e| ApiError::internal(e.to_string()))?;
        let (file, path) = tmp.into_parts();
        let mut file = tokio::fs::File::from_std(file);
        let mut chunks = body.into_data_stream();
        let mut remaining = state.config.max_upload_bytes;
        while let Some(chunk) = chunks.next().await {
            let chunk = chunk.map_err(|e| ApiError::bad_request(e.to_string()))?;
            remaining = remaining.checked_sub(chunk.len() as u64).ok_or_else(|| {
                ApiError::new(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "bundle_limit",
                    "bundle exceeds upload limit",
                )
            })?;
            file.write_all(&chunk)
                .await
                .map_err(|e| ApiError::internal(e.to_string()))?;
        }
        file.flush()
            .await
            .map_err(|e| ApiError::internal(e.to_string()))?;
        import_project_bundle_limited(
            &state.db,
            &state.fs_store,
            &path,
            None,
            state.config.max_upload_bytes,
        )
        .await?
    } else {
        let body = axum::body::to_bytes(
            body,
            (state.config.max_upload_bytes as usize).min(16 * 1024 * 1024),
        )
        .await
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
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
    let (dag_p50, dag_p95, dag_p99) = m.dispatch_us.percentiles();
    let (wal_p50, wal_p95, wal_p99) = m.run_ack_us.percentiles();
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
        "active_runs": m.active_workers.load(std::sync::atomic::Ordering::Relaxed),
        "queued_runs": m.queued_triggers.load(std::sync::atomic::Ordering::Relaxed),
        "runs_succeeded": m.executions_succeeded.load(std::sync::atomic::Ordering::Relaxed),
        "runs_failed": m.executions_failed.load(std::sync::atomic::Ordering::Relaxed),
        "ai_tokens_in_total": m.ai_tokens_in_total.load(std::sync::atomic::Ordering::Relaxed),
        "ai_tokens_out_total": m.ai_tokens_out_total.load(std::sync::atomic::Ordering::Relaxed),
        "ai_cost_microusd_total": m.ai_cost_microusd_total.load(std::sync::atomic::Ordering::Relaxed),
        "ai_cache_hits": m.ai_cache_hits.load(std::sync::atomic::Ordering::Relaxed),
        "wal_bytes": wal_bytes,
        "writer_batches_total": writer.batches_committed,
        "writer_ops_total": writer.ops_committed,
        "writer_last_batch": writer.last_batch_size,
        "writer_last_commit_us":writer.last_commit_us,
        "writer_avg_commit_us":writer.avg_commit_us,
        "dag_hop_us": { "p50": dag_p50, "p95": dag_p95, "p99": dag_p99 },
        "run_ack_us": { "p50": wal_p50, "p95": wal_p95, "p99": wal_p99 },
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
