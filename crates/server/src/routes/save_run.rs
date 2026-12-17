//! Snapshot the current input bindings before editing or previewing a transform.
//! The write path checks these same bindings inside the admission transaction.
use crate::{
    auth::AuthUser,
    state::{ApiError, ApiResult, AppState},
};
use auto_core::{
    db::queries as q,
    engine::{RunRequest, SaveRun},
    error::CoreError,
    model::TriggerCause,
};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::get,
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub fn router() -> Router<AppState> {
    Router::new().route(
        "/projects/:project/boxes/:box/save-and-run",
        get(bindings).post(save_and_run),
    )
}

async fn bindings(
    user: AuthUser,
    Path((_, box_id)): Path<(String, String)>,
    State(s): State<AppState>,
) -> ApiResult<Json<Value>> {
    user.require_scope("projects:read")?;
    Ok(Json(s.db.read(|conn| {
        let c=conn.unchecked_transaction()?;
        let b=q::get_box(&c,&box_id)?.ok_or_else(||CoreError::NotFound("box".into()))?;
        if b.app_id!="transform_data" {return Err(CoreError::Validation("Select a transform".into()))}
        let head:String=c.query_row("SELECT head FROM history_branches WHERE project_id=? AND name='main'",[&b.project_id],|r|r.get(0))?;
        let mut inputs=BTreeMap::new();
        for edge in q::incoming_data_edges(&c,&box_id)? {
            let generation=q::get_box(&c,&edge.source_box_id)?.and_then(|source|source.current_generation_id);
            inputs.insert(edge.alias,generation);
        }
        Ok(json!({"expected_config_rev":b.config_rev,"expected_head":head,"expected_inputs":inputs}))
    })?))
}

#[derive(Deserialize)]
struct Request {
    expected_config_rev: i64,
    #[serde(flatten)]
    edit: SaveRun,
}

async fn save_and_run(
    user: AuthUser,
    Path((_, box_id)): Path<(String, String)>,
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Request>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    user.require_scope("projects:write")?;
    user.require_scope("runs:trigger")?;
    let key = headers
        .get("Idempotency-Key")
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::bad_request("Missing Idempotency-Key"))?;
    let accepted = s
        .engine
        .save_and_run(
            RunRequest {
                box_id,
                actor_user_id: Some(user.user_id),
                idempotency_key: Some(key.to_owned()),
                expected_config_rev: Some(body.expected_config_rev),
                cause: TriggerCause::Manual,
                form_payload: None,
            },
            body.edit,
        )
        .await?;
    Ok((StatusCode::ACCEPTED, Json(json!(accepted))))
}
