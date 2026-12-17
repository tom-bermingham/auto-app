//! Host-only maintenance. HTTP requests never select arbitrary host paths.
use crate::{
    auth::AuthUser,
    state::{ApiError, ApiResult, AppState},
};
use auto_core::{fs_store::validate_ulid_segment, new_ulid, prune, recovery};
use axum::{extract::State, routing::get, Json, Router};
use serde_json::{json, Value};
type ResultJson = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/prunes", get(plan).post(apply))
        .route("/resume", get(resume_plan).post(resume))
        .route("/backups", get(backups).post(backup))
}
fn admin(u: &AuthUser) -> ApiResult<()> {
    if !u.is_admin() {
        return Err(ApiError::forbidden("Host administrator required"));
    }
    Ok(())
}
fn token(body: &Value) -> ApiResult<String> {
    body["plan"]
        .as_str()
        .filter(|s| s.len() == 64)
        .map(str::to_owned)
        .ok_or_else(|| ApiError::bad_request("Review the GET response and submit its plan digest"))
}
async fn plan(u: AuthUser, State(s): State<AppState>) -> ResultJson {
    admin(&u)?;
    Ok(Json(
        tokio::task::spawn_blocking(move || s.db.read(prune::plan))
            .await
            .map_err(|e| ApiError::internal(e.to_string()))??,
    ))
}
async fn apply(u: AuthUser, State(s): State<AppState>, Json(body): Json<Value>) -> ResultJson {
    admin(&u)?;
    let reviewed = prune::apply(&s.engine, Some(token(&body)?), Some(u.user_id)).await?;
    Ok(Json(
        json!({"purged":reviewed["generations"],"plan":reviewed["plan"]}),
    ))
}
async fn resume_plan(u: AuthUser, State(s): State<AppState>) -> ResultJson {
    admin(&u)?;
    Ok(Json(s.db.read(prune::resume_plan)?))
}
async fn resume(u: AuthUser, State(s): State<AppState>, Json(body): Json<Value>) -> ResultJson {
    admin(&u)?;
    let digest = token(&body)?;
    let result = s.db.write(move |c| prune::resume(c, &digest)).await?;
    s.engine.wake_timers();
    Ok(Json(result))
}
async fn backups(u: AuthUser, State(s): State<AppState>) -> ResultJson {
    admin(&u)?;
    let dir = s.config.data_dir.join("backups");
    let mut result = Vec::new();
    if dir.exists() {
        for entry in std::fs::read_dir(dir)
            .map_err(|e| ApiError::internal(e.to_string()))?
            .flatten()
        {
            let id = entry.file_name().to_string_lossy().to_string();
            if validate_ulid_segment(&id).is_ok()
                && entry.file_type().is_ok_and(|t| t.is_dir())
                && entry.path().join("backup_manifest.json").is_file()
            {
                result.push(id);
            }
        }
    }
    result.sort();
    Ok(Json(json!({"backups":result})))
}
async fn backup(u: AuthUser, State(s): State<AppState>) -> ResultJson {
    admin(&u)?;
    let id = new_ulid();
    let dir = s.config.data_dir.join("backups").join(&id);
    let host = s.engine.clone();
    let m = tokio::task::spawn_blocking(move || {
        tokio::runtime::Handle::current().block_on(recovery::create_online_backup(
            &host.db,
            &host.fs_store,
            &host.gc_barrier(),
            &dir,
        ))
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))??;
    Ok(Json(
        json!({"directory":id,"backup_id":m.backup_id,"created_at_ms":m.created_at_ms,"generations":m.generations.len(),"sqlite_sha256":m.sqlite_sha256}),
    ))
}
