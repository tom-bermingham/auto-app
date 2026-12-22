#[path = "assistant.rs"]
pub mod assistant;
#[path = "decisions.rs"]
mod decisions;
#[path = "history.rs"]
pub mod history;
#[path = "prune.rs"]
mod prune;
#[path = "samples.rs"]
pub(crate) mod samples;
#[path = "save_run.rs"]
mod save_run;
#[path = "views.rs"]
pub mod views;
use super::api;
use crate::{
    auth::AuthUser,
    state::{ApiError, ApiResult, AppState},
};
use auto_core::{
    db::queries as q,
    error::{CoreError, CoreResult},
    model::{MisfirePolicy, TimerSchedule},
};
use axum::{
    extract::{Path, Request, State},
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::{get, post},
    Json, Router,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
type Res = ApiResult<Json<Value>>;
type Ids = Path<(String, String)>;
fn project(c: &Connection, p: &str) -> CoreResult<String> {
    Ok(q::get_project(c, p)?
        .ok_or_else(|| CoreError::NotFound("project".into()))?
        .id)
}
pub fn router() -> Router<AppState> {
    Router::new()
        .merge(save_run::router())
        .merge(prune::router())
        .merge(decisions::router())
        .route("/control/command", post(local_command))
        .merge(assistant::router())
        .merge(views::router())
        .merge(history::router())
        .route("/status", get(status))
        .route("/apps", get(api::list_apps))
        .route("/projects", get(api::list_projects).post(create))
        .route("/projects/:project/state", get(state).post(set_state))
        .route("/projects/:project/activations", get(state).post(set_state))
        .route("/projects/:project/summaries", post(summaries))
        .route("/projects/:project/boxes/:box", get(box_detail))
        .route("/projects/:project/boxes/:box/runs", post(run))
        .route("/projects/:project/boxes/:box/executions", get(executions))
        .route(
            "/projects/:project/boxes/:box/occurrences",
            get(occurrences),
        )
        .route("/projects/:project/boxes/:box/exceptions", post(exception))
        .route("/projects/:project/executions/:execution", get(execution))
        .route(
            "/projects/:project/executions/:execution/cancel",
            post(cancel),
        )
        .route(
            "/projects/:project/executions/:execution/retry",
            post(retry),
        )
        .route("/projects/:project/files/:file", get(file))
        .route(
            "/projects/:project/generations/:generation/files",
            get(files),
        )
        .route("/secrets", get(api::list_secrets))
        .route(
            "/secrets/:name",
            axum::routing::put(secret).delete(api::delete_secret),
        )
        .route("/openapi.json", get(openapi))
}
async fn status(u: AuthUser, State(s): State<AppState>) -> Json<Value> {
    Json(
        json!({"version":"2.5","headless":s.headless,"ready":true,"model":crate::local::available(),"restored_paused":s.engine.is_restored_paused().unwrap_or(true),"data_dir":(s.loopback&&u.is_admin()).then_some(s.config.data_dir)}),
    )
}
async fn create(u: AuthUser, State(s): State<AppState>, Json(v): Json<Value>) -> Res {
    let fs = s.fs_store.clone();
    let p =
        s.db.write(move |c| {
            samples::create(
                c,
                &fs,
                v["name"].as_str().unwrap_or_default(),
                v["example"].as_str().unwrap_or_default(),
            )
        })
        .await?;
    // Commit any seeded asset_table drafts immediately so sample input files are ready to read.
    let pid = p.id.clone();
    let asset_ids: Vec<String> = s
        .db
        .read(move |c| {
            let mut ids = Vec::new();
            for b in auto_core::db::queries::list_boxes(c, &pid)? {
                if b.app_id == "asset_table"
                    && b.current_generation_id.is_none()
                    && !auto_core::db::queries::list_asset_drafts(c, &b.id)?.is_empty()
                {
                    ids.push(b.id);
                }
            }
            Ok(ids)
        })?;
    for bid in asset_ids {
        let _ = s
            .engine
            .run_box(auto_core::engine::RunRequest {
                box_id: bid,
                actor_user_id: Some(u.user_id.clone()),
                idempotency_key: None,
                expected_config_rev: None,
                cause: auto_core::model::TriggerCause::Manual,
                form_payload: None,
            })
            .await;
    }
    Ok(Json(json!(p)))
}
pub(super) fn effect_app(app: &str) -> bool {
    matches!(
        app,
        "timer" | "fetch_data" | "ai_prompt" | "ai_search" | "publish_files" | "input_form"
    )
}
// Authoring via the original inspector and via typed revisions must both
// withdraw live authority before admitting a changed effect.
pub(super) fn hold_effect(c: &Connection, p: &str, app: &str) -> CoreResult<()> {
    if effect_app(app) {
        c.execute(
            "UPDATE project_state SET version=version+1 WHERE project_id=?",
            [p],
        )?;
    }
    Ok(())
}
fn project_state(c: &Connection, p: &str) -> CoreResult<Value> {
    let p = project(c, p)?;
    let (a, b) = c
        .query_row(
            "SELECT paused,version FROM project_state WHERE project_id=?",
            [&p],
            |r| Ok((r.get::<_, bool>(0)?, r.get::<_, i64>(1)?)),
        )
        .optional()?
        .unwrap_or((false, 0));
    let effects:Vec<_>=q::list_boxes(c,&p)?.into_iter().filter(|b|effect_app(&b.app_id)).map(|b|json!({"box_id":b.id,"name":b.name,"app":b.app_id,"revision":b.config_rev,"enabled":b.enabled,"config":b.config})).collect();
    Ok(json!({"paused":a,"version":b,"effects":effects,"project_id":p}))
}
async fn state(_: AuthUser, Path(p): Path<String>, State(s): State<AppState>) -> Res {
    Ok(Json(s.db.read(|c| project_state(c, &p))?))
}
async fn set_state(
    u: AuthUser,
    Path(p): Path<String>,
    State(s): State<AppState>,
    Json(v): Json<Value>,
) -> Res {
    u.require_scope("projects:write")?;
    if let Some(id) = v["box_id"].as_str().map(str::to_owned) {
        return Ok(Json(
            s.db.write(move |c| {
                let pid = project(c, &p)?;
                let b = q::get_box(c, &id)?
                    .filter(|b| b.project_id == pid)
                    .ok_or_else(|| CoreError::NotFound("Item unavailable".into()))?;
                if v.get("revision").is_some_and(|r| *r != b.config_rev) {
                    return Err(CoreError::Conflict(
                        "The settings changed. Review them again.".into(),
                    ));
                }
                let on = v["enabled"].as_bool().ok_or_else(|| {
                    CoreError::Validation("Choose whether to allow this action.".into())
                })?;
                if on && q::is_restored_paused(c)? {
                    return Err(CoreError::RestoredPaused);
                }
                let (bx, _) = q::update_box_config(
                    c,
                    &id,
                    Some(b.config_rev),
                    &b.config,
                    None,
                    None,
                    Some(on),
                )?;
                q::append_event(
                    c,
                    &pid,
                    Some(&id),
                    None,
                    None,
                    Some(&u.user_id),
                    "permission.changed",
                    None,
                    None,
                    &json!({"enabled":on}),
                )?;
                Ok(json!({"box":bx}))
            })
            .await?,
        ));
    }
    let paused = v["paused"]
        .as_bool()
        .ok_or_else(|| ApiError::bad_request("paused must be boolean"))?;
    let selected = v.get("effects").cloned();
    let result=s.db.write(move|c|{
        if q::is_restored_paused(c)? && !paused {return Err(CoreError::RestoredPaused)}
        let pid=project(c,&p)?;
        let st=project_state(c,&pid)?;
        if !paused && c.query_row("SELECT EXISTS(SELECT 1 FROM missing_assets WHERE project_id=?)",[&pid],|r|r.get::<_,bool>(0))? {
            return Err(CoreError::Conflict("missing_assets: import a bundle or supply the original files".into()))
        }
        if v["version"]!=st["version"]{return Err(CoreError::Conflict("activation_changed".into()))}
        if !paused && st["paused"]==true && selected.is_none(){return Err(CoreError::Conflict("Review the affected tools individually.".into()))}
        if let Some(effects)=selected {
            let choices=effects.as_object().ok_or_else(||CoreError::Validation("expected a choice for each effect".into()))?;
            let boxes=q::list_boxes(c,&pid)?.into_iter().filter(|b|effect_app(&b.app_id)).collect::<Vec<_>>();
            if choices.len()!=boxes.len(){return Err(CoreError::Conflict("activation_changed".into()))}
            for b in boxes {
                let choice=choices.get(&b.id).ok_or_else(||CoreError::Conflict("activation_changed".into()))?;
                if choice["revision"]!=b.config_rev {return Err(CoreError::Conflict("activation_changed".into()))}
                let enabled=choice["enabled"].as_bool().ok_or_else(||CoreError::Validation("expected boolean effect choice".into()))?;
                if b.enabled!=enabled{
                    q::update_box_config(c,&b.id,Some(b.config_rev),&b.config,None,None,Some(enabled))?;
                }
            }
        }
        c.execute("INSERT INTO project_state VALUES(?1,?2,1) ON CONFLICT(project_id) DO UPDATE SET paused=excluded.paused,version=project_state.version+1",params![pid,paused])?;
        let next=project_state(c,&pid)?;
        let decisions=next["effects"].as_array().unwrap().iter().map(|e|json!({"box_id":e["box_id"],"revision":e["revision"],"enabled":e["enabled"]})).collect::<Vec<_>>();
        q::append_event(c,&pid,None,None,None,Some(&u.user_id),"project.state",None,None,&json!({"paused":paused,"effects":decisions}))?;
        Ok(next)
    }).await?;
    Ok(Json(result))
}
async fn summaries(
    _: AuthUser,
    Path(p): Path<String>,
    State(s): State<AppState>,
    Json(v): Json<Value>,
) -> Res {
    Ok(Json(s.db.read(|c| {
        let pid = project(c, &p)?;
        let graph = auto_core::history::graph(c, &pid, v["at"].as_str())?;
        let mut boxes = graph["boxes"].as_array().cloned().unwrap_or_default();
        if let Some(ids) = v["ids"].as_array() {
            boxes.retain(|b| ids.contains(&b["id"]))
        }
        boxes.truncate(256);
        Ok(json!({"cursor":graph["cursor"],"boxes":boxes}))
    })?))
}
async fn box_detail(u: AuthUser, Path((_, b)): Ids, s: State<AppState>) -> Res {
    api::get_box_detail(u, Path(b), s).await
}
async fn run(
    u: AuthUser,
    Path((_, b)): Ids,
    s: State<AppState>,
    headers: HeaderMap,
    req: Request,
) -> ApiResult<(StatusCode, Json<Value>)> {
    api::run_box_json(u, Path(b), s, headers, req).await
}
async fn cancel(u: AuthUser, Path((_, eid)): Ids, s: State<AppState>) -> Res {
    api::execution_cancel(u, Path(eid), s).await
}
async fn retry(u: AuthUser, Path((_, eid)): Ids, s: State<AppState>) -> Res {
    api::execution_retry(u, Path(eid), s).await
}
async fn file(
    u: AuthUser,
    Path((_, f)): Ids,
    s: State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    api::content(u, Path(f), s, headers).await
}
async fn files(u: AuthUser, Path((_, g)): Ids, s: State<AppState>) -> Res {
    api::generation_files(u, Path(g), s).await
}
async fn executions(_: AuthUser, Path((_, b)): Ids, State(s): State<AppState>) -> Res {
    Ok(Json(s.db.read(|c|Ok(json!({"executions":q::list_box_executions(c,&b,100)?.into_iter().map(|(e,t)|{let mut row=json!(e);row["attempt"]=json!(t);row}).collect::<Vec<_>>()})))?))
}
async fn execution(_: AuthUser, Path((_, e)): Ids, State(s): State<AppState>) -> Res {
    Ok(Json(s.db.read(|c|Ok(json!({"execution":q::get_execution(c,&e)?,"attempt":q::get_latest_attempt(c,&e)?,"inputs":q::list_execution_inputs(c,&e)?})))?))
}
fn upcoming(c: &Connection, b: &str) -> CoreResult<Value> {
    let t=c.query_row("SELECT schedule_version,interval_ms,offset_ms,anchor_utc_ms,misfire_policy,max_replay,next_due_ms,enabled FROM timer_schedules WHERE box_id=?",[b],|r|Ok(TimerSchedule{box_id:b.into(),schedule_version:r.get(0)?,interval_ms:r.get(1)?,offset_ms:r.get(2)?,anchor_utc_ms:r.get(3)?,misfire_policy:MisfirePolicy::from_str(&r.get::<_,String>(4)?),max_replay:r.get(5)?,next_due_ms:r.get(6)?,enabled:r.get(7)?})).optional()?.ok_or_else(||CoreError::NotFound("timer".into()))?;
    let bx = q::get_box(c, b)?.ok_or_else(|| CoreError::NotFound("box".into()))?;
    let mut next = t.next_due_ms;
    let mut times = vec![];
    for _ in 0..128 {
        let skip = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM exceptions WHERE box_id=? AND version=? AND instant=?)",
            params![b, t.schedule_version, next],
            |r| r.get::<_, bool>(0),
        )?;
        if !skip {
            times.push(next)
        }
        if times.len() == 3 {
            break;
        }
        next = auto_core::calendar::next(&bx.config, &t, next)?;
    }
    Ok(
        json!({"schedule_version":t.schedule_version,"calendar":bx.config["calendar"],"next":times,"enabled":t.enabled}),
    )
}
async fn occurrences(_: AuthUser, Path((_, b)): Ids, State(s): State<AppState>) -> Res {
    Ok(Json(s.db.read(|c| upcoming(c, &b))?))
}
async fn exception(
    u: AuthUser,
    Path((_, b)): Ids,
    State(s): State<AppState>,
    Json(v): Json<Value>,
) -> Res {
    u.require_scope("runs:trigger")?;
    Ok(Json(
        s.db.write(move |c| {
            let prev = upcoming(c, &b)?;
            let ts = v["scheduled_at_ms"]
                .as_i64()
                .ok_or_else(|| CoreError::Validation("scheduled_at_ms".into()))?;
            if prev["schedule_version"] != v["schedule_version"]
                || !prev["next"].as_array().unwrap().contains(&json!(ts))
            {
                return Err(CoreError::Conflict("occurrence_changed".into()));
            }
            c.execute(
                "INSERT INTO exceptions VALUES(?,?,?)",
                params![b, prev["schedule_version"].as_i64(), ts],
            )?;
            let p = q::get_box(c, &b)?.unwrap().project_id;
            q::append_event(
                c,
                &p,
                Some(&b),
                None,
                None,
                Some(&u.user_id),
                "timer.skip",
                None,
                None,
                &v,
            )?;
            upcoming(c, &b)
        })
        .await?,
    ))
}
async fn secret(
    _: AuthUser,
    Path(name): Path<String>,
    State(s): State<AppState>,
    Json(v): Json<Value>,
) -> Res {
    let value = v["value"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::bad_request("value required"))?;
    let (ct, nonce) = s.vault.encrypt(value.as_bytes())?;
    let kv = s.vault.key_version();
    let meta =
        s.db.write(move |c| q::upsert_secret(c, v["project_id"].as_str(), &name, &ct, &nonce, kv))
            .await?;
    Ok(Json(json!({"id":meta.id,"name":meta.name})))
}
async fn openapi() -> Json<Value> {
    Json(serde_json::from_str(include_str!("../../../../openapi.json")).expect("bundled schema"))
}

// Authenticated transport for host-only CLI operations on platforms without AF_UNIX.
// Browser sessions and API keys cannot issue host filesystem requests.
async fn local_command(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(cmd): Json<crate::LocalCommand>,
) -> Res {
    let hash = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|v| auto_core::vault::sha256_hex(v.as_bytes()))
        .unwrap_or_default();
    if !s.loopback || crate::access::control(&s, &hash).is_none() {
        return Err(ApiError::forbidden("local control required"));
    }
    let mut buf = Vec::new();
    crate::execute_local(&s.engine, cmd, Some(&mut buf))
        .await
        .map_err(|e| ApiError::conflict(e.to_string()))?;
    let mut out = String::new();
    for line in buf.split(|b| *b == b'\n') {
        if let Ok(value) = serde_json::from_slice::<Value>(line) {
            if let Some(t) = value["text"].as_str() {
                out.push_str(t)
            }
        }
    }
    Ok(Json(json!({"output":out})))
}
