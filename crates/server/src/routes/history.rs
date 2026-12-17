//! Cursor reads share the same operation functions as the terminal and assistant.
use crate::{
    auth::AuthUser,
    state::{ApiError, ApiResult, AppState},
};
use auto_core::{
    db::queries as q,
    error::{CoreError, CoreResult},
    history as h,
};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    routing::get,
    Json, Router,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::HashMap;
type Args = HashMap<String, String>;
fn id(c: &Connection, p: &str) -> CoreResult<String> {
    Ok(q::get_project(c, p)?
        .ok_or_else(|| CoreError::NotFound("project".into()))?
        .id)
}
pub fn router() -> Router<AppState> {
    let mut r = Router::new();
    for k in [
        "graph",
        "snapshot",
        "location",
        "checkout",
        "brief",
        "history",
        "branches",
        "commits",
        "diff",
        "revisions",
    ] {
        let get_handler = get(
            move |user: AuthUser,
                  State(state): State<AppState>,
                  Path(p): Path<String>,
                  Query(args): Query<Args>| async move {
                user.require_scope("projects:read")?;
                let v=state.db.read(|c|{
    let tx=c.unchecked_transaction()?;
    let c=&*tx;
    let pid=id(c,&p)?;
    let at=args.get("at").or_else(||args.get("branch")).map(String::as_str);
    match k{
     "checkout"=>h::checkout(c,&pid,at),
     "graph"|"snapshot"|"location"=>{
         let mut g=auto_core::moment::graph(c,&pid,at,args.get("time").map(String::as_str))?;
         if k=="location"{
             let vid=args.get("view");
             if let Some(id)=vid{if !g["views"].as_array().unwrap().iter().any(|v|v["id"].as_str()==Some(id.as_str())){return Err(CoreError::NotFound("This view was unavailable then".into()))}}
             let suffix=vid.map(|id|format!("views/{id}")).unwrap_or("canvas".into());
             let base=format!("/projects/{pid}/{suffix}");
             g["live"]=json!(base);
             g["frozen"]=json!(format!("{base}?at={}&time={}",g["at"].as_str().unwrap(),g["time"].as_str().unwrap()));
             g.as_object_mut().unwrap().retain(|k,_| matches!(k.as_str(),"cursor"|"time"|"at"|"recorded_at"|"live"|"frozen"|"zone"|"seq"));
         }
         Ok(g)
     },
     "brief"=>{let g=h::graph(c,&pid,at)?;Ok(json!({"brief":g["brief"],"tests":g["tests"],"items":g["items"],"head":g["head"],"cursor":g["cursor"]}))},
     "diff"=>h::diff(c,&pid,args.get("from").ok_or_else(||CoreError::Validation("missing from".into()))?,args.get("to").map(String::as_str).unwrap_or("main")),
     "revisions"=> {
      let (b,n,_)=h::resolve(c,&pid,at)?;
      let mut st=c.prepare("SELECT head,parent,other_parent,seq FROM history_revisions WHERE project_id=? AND seq<=? ORDER BY seq DESC LIMIT 256")?;
      let revisions=st.query_map(params![pid,n],|r|Ok(json!({"head":r.get::<_,String>(0)?,"parent":r.get::<_,Option<String>>(1)?,"other_parent":r.get::<_,Option<String>>(2)?,"seq":r.get::<_,i64>(3)?})))?.collect::<Result<Vec<_>,_>>()?;
      Ok(json!({"cursor":format!("{b}@{n}"),"revisions":revisions}))
     },
     _=>h::history(c,&pid,args.get("before").and_then(|s|s.parse().ok()).unwrap_or(i64::MAX),args.get("limit").and_then(|s|s.parse().ok()).unwrap_or(256)),
    }
   })?;
                Ok::<_, ApiError>(Json(v))
            },
        );
        r = r.route(&format!("/projects/:project/{k}"), get_handler);
    }
    for k in ["branches", "commits", "edits", "merges", "reverts"] {
        r=r.route(&format!("/projects/:project/{k}"),axum::routing::post(move |u:AuthUser,State(state):State<AppState>,Path(p):Path<String>,headers:HeaderMap,Json(req):Json<Value>|async move{
   u.require_scope("projects:write")?;
   let key=headers.get("idempotency-key").and_then(|v|v.to_str().ok()).map(String::from);
   let v=state.db.write(move |c|{
    let pid=id(c,&p)?;
    let signature=auto_core::vault::sha256_hex(format!("{k}:{req}").as_bytes());
    if let Some(key)=&key{
     if let Some((hash,reply))=c.query_row("SELECT signature,reply FROM history_receipts WHERE project_id=? AND actor=? AND key=?",params![pid,u.user_id,key],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional()?{
      if hash!=signature{return Err(CoreError::Conflict("idempotency_conflict".into()))}
      return Ok(serde_json::from_str(&reply)?)
     }
    }
    let v=h::change(c,&pid,k,&req,&u.user_id,&state.apps)?;
    if let Some(key)=key{c.execute("INSERT INTO history_receipts VALUES(?,?,?,?,?)",params![pid,u.user_id,key,signature,v.to_string()])?;}
    Ok(v)
   }).await?;
   Ok::<_,ApiError>(Json(v))
  }));
    }
    r.route("/projects/:project/evidence/:kind/:id", get(record))
        .route("/projects/:project/exports", axum::routing::post(export))
        .route("/imports", axum::routing::post(import))
        .route("/projects/:project/objects/:hash", get(object).post(stage))
}
async fn record(
    u: AuthUser,
    State(s): State<AppState>,
    Path((p, kind, key)): Path<(String, String, String)>,
    Query(args): Query<Args>,
) -> ApiResult<Json<Value>> {
    u.require_scope("projects:read")?;
    Ok(Json(s.db.read(|c| {
        h::evidence(
            c,
            &id(c, &p)?,
            args.get("at").map(String::as_str),
            &kind,
            &key,
        )
    })?))
}

use auto_core::portable;
use axum::{
    body::Body,
    response::{IntoResponse, Response},
};
use tokio_util::io::ReaderStream;
fn internal(err: impl ToString) -> ApiError {
    ApiError::internal(err.to_string())
}

async fn object(
    u: AuthUser,
    State(s): State<AppState>,
    Path((p, hash)): Path<(String, String)>,
) -> ApiResult<Response> {
    u.require_scope("projects:read")?;
    let (path, size) = s.db.read(|c| h::asset_path(c, &id(c, &p)?, &hash))?;
    let path = s.fs_store.resolve_rel(&path);
    let file = tokio::task::spawn_blocking(move || -> ApiResult<_> {
        if auto_core::fs_store::compute_file_sha256(&path)? != hash {
            return Err(ApiError::internal("corrupt asset"));
        }
        std::fs::File::open(path).map_err(internal)
    })
    .await
    .map_err(internal)??;
    Ok((
        [
            ("content-type", "application/octet-stream".to_string()),
            ("content-disposition", "attachment".to_string()),
            ("content-length", size.to_string()),
        ],
        Body::from_stream(ReaderStream::new(tokio::fs::File::from_std(file))),
    )
        .into_response())
}

async fn stage(
    u: AuthUser,
    State(s): State<AppState>,
    Path((p, hash)): Path<(String, String)>,
    body: Body,
) -> ApiResult<Json<Value>> {
    use futures::StreamExt;
    u.require_scope("projects:write")?;
    let pid = s.db.read(|c| id(c, &p))?;
    if hash.len() != 64 || !hash.bytes().all(|x| x.is_ascii_hexdigit()) {
        return Err(ApiError::bad_request("invalid hash"));
    }
    let (_, path, mut w) = s
        .fs_store
        .begin_draft_file(&auto_core::new_ulid(), "asset", None)?;
    let mut chunks = body.into_data_stream();
    let mut remaining = s.config.max_upload_bytes;
    while let Some(chunk) = chunks.next().await {
        let bytes = chunk.map_err(internal)?;
        remaining = remaining.checked_sub(bytes.len() as u64).ok_or_else(|| {
            ApiError::new(
                axum::http::StatusCode::PAYLOAD_TOO_LARGE,
                "too_large",
                "asset exceeds limit",
            )
        })?;
        w = tokio::task::spawn_blocking(move || -> CoreResult<_> {
            w.write_chunk(&bytes)?;
            Ok(w)
        })
        .await
        .map_err(internal)??;
    }
    let f = tokio::task::spawn_blocking(move || w.finish())
        .await
        .map_err(internal)??;
    if f.sha256 != hash {
        s.fs_store.remove_draft_file(&path);
        return Err(ApiError::bad_request("checksum mismatch"));
    }
    let out = json!({"sha256":hash,"byte_size":f.byte_size});
    let copy = path.clone();
    let reused =
        s.db.write(move |c| {
            if let Ok((old, _)) = h::asset_path(c, &pid, &hash) {
                return Ok(old != copy);
            }
            h::remember_asset(c, &pid, &hash, &copy, f.byte_size as i64)?;
            Ok(false)
        })
        .await?;
    if reused {
        s.fs_store.remove_draft_file(&path)
    }
    Ok(Json(out))
}

async fn export(
    u: AuthUser,
    State(s): State<AppState>,
    Path(p): Path<String>,
    Query(args): Query<Args>,
) -> ApiResult<Response> {
    u.require_scope("projects:read")?;
    tokio::task::spawn_blocking(move || -> ApiResult<Response> {
        let at = args.get("at").map(String::as_str);
        if args.get("bundle").is_some_and(|v| v == "true") {
            let tmp = tempfile::NamedTempFile::new().map_err(internal)?;
            portable::export_bundle_at(&s.db, &s.fs_store, &p, tmp.path(), at)?;
            let file = tokio::fs::File::from_std(tmp.into_file());
            Ok((
                [
                    ("content-type", "application/zstd"),
                    (
                        "content-disposition",
                        "attachment; filename=\"project.auto.tar.zst\"",
                    ),
                ],
                Body::from_stream(ReaderStream::new(file)),
            )
                .into_response())
        } else {
            let text = portable::export_toml_at(&s.db, &p, at)?;
            Ok((
                [
                    ("content-type", "application/toml"),
                    (
                        "content-disposition",
                        "attachment; filename=\"project.auto.toml\"",
                    ),
                ],
                text,
            )
                .into_response())
        }
    })
    .await
    .map_err(internal)?
}

async fn import(
    u: AuthUser,
    State(s): State<AppState>,
    Query(args): Query<Args>,
    headers: HeaderMap,
    body: Body,
) -> ApiResult<Json<Value>> {
    use futures::StreamExt;
    use tokio::io::AsyncWriteExt;
    u.require_scope("projects:write")?;
    let slug = args.get("slug").cloned();
    let mime = headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let mut remaining = s.config.max_upload_bytes;
    let project = if mime.contains("zstd") || mime.contains("octet-stream") {
        let (file, path) = tempfile::NamedTempFile::new()
            .map_err(internal)?
            .into_parts();
        let mut f = tokio::fs::File::from_std(file);
        let mut chunks = body.into_data_stream();
        while let Some(chunk) = chunks.next().await {
            let bytes = chunk.map_err(internal)?;
            remaining = remaining.checked_sub(bytes.len() as u64).ok_or_else(|| {
                ApiError::new(
                    axum::http::StatusCode::PAYLOAD_TOO_LARGE,
                    "too_large",
                    "bundle exceeds limit",
                )
            })?;
            f.write_all(&bytes).await.map_err(internal)?;
        }
        f.flush().await.map_err(internal)?;
        drop(f);
        portable::import_bundle_checked(
            &s.db,
            &s.fs_store,
            &path,
            slug,
            s.config.max_upload_bytes,
            Some(s.apps.clone()),
        )
        .await?
    } else {
        let bytes = axum::body::to_bytes(body, (remaining as usize).min(16 * 1024 * 1024))
            .await
            .map_err(|e| ApiError::bad_request(e.to_string()))?;
        let toml = std::str::from_utf8(&bytes).map_err(|e| ApiError::bad_request(e.to_string()))?;
        portable::import_checked(
            &s.db,
            toml::from_str(toml)
                .map_err(|e| ApiError::bad_request(format!("Invalid project: {e}")))?,
            slug,
            Some(s.apps.clone()),
        )
        .await?
        .0
    };
    Ok(Json(json!({"project":project,"paused":false})))
}

#[cfg(test)]
mod tests {
    use super::*;
    use auto_core::{db::Database, fs_store::FileStore, DurabilityMode};
    #[tokio::test]
    async fn imported_examples_keep_authored_data_with_independent_permissions(
    ) -> anyhow::Result<()> {
        let root = tempfile::tempdir()?;
        let store = FileStore::open(
            root.path().to_path_buf(),
            DurabilityMode::Strict,
            1024 * 1024,
        )?;
        let db = Database::open(root.path(), DurabilityMode::Strict, 64, 500)?;
        for name in ["lease-offers", "river-levels", "inventory-check"] {
            let fs = store.clone();
            let p = db
                .write(move |c| super::super::samples::create(c, &fs, name, name))
                .await?;
            let graph = db.read(|c| h::graph(c, &p.id, None))?;
            assert!(graph["assets"].as_object().unwrap().len() >= 1);
            let archive = root.path().join(format!("{name}.tar.zst"));
            portable::export_bundle_at(&db, &store, &p.id, &archive, graph["cursor"].as_str())?;
            let copy = portable::import_project_bundle(&db, &store, &archive, None).await?;
            let other = db.read(|c| h::graph(c, &copy.id, None))?;
            assert_eq!(other["paused"], false);
            for b in other["boxes"].as_array().unwrap() {
                if q::needs_permission(b["app_id"].as_str().unwrap(), &b["config"]) {
                    assert_eq!(b["enabled"], false)
                }
            }
            assert_eq!(graph["brief"], other["brief"]);
            assert_eq!(
                graph["boxes"].as_array().unwrap().len(),
                other["boxes"].as_array().unwrap().len()
            );
            assert_eq!(
                graph["views"].as_array().unwrap().len(),
                other["views"].as_array().unwrap().len()
            );
            let apps = auto_apps::build_app_registry();
            let pid = p.id.clone();
            db.write(move |c| {
                let g = h::graph(c, &pid, None)?;
                h::preview_edit(
                    c,
                    &pid,
                    "main",
                    g["head"].as_str().unwrap(),
                    &json!({}),
                    &apps,
                )?;
                if name != "lease-offers" {
                    return Ok(());
                }
                let review = g["boxes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|b| b["app_id"] == "input_form")
                    .unwrap()["id"]
                    .as_str()
                    .unwrap();
                let enable = || -> CoreResult<()> {
                    c.execute(
                        "UPDATE project_state SET paused=0,version=version+1 WHERE project_id=?",
                        [&pid],
                    )?;
                    h::flush(c)?;
                    assert_eq!(h::graph(c, &pid, None)?["paused"], false);
                    Ok(())
                };
                let before = g["head"].as_str().unwrap();
                enable()?;
                h::branch(c, &pid, "prospect", None, "a")?;
                let patch = json!({"boxes":{(review):{"config":{"reviewers":["maya"]}}}});
                let edit = h::edit(c, &pid, "prospect", before, &patch, "a", &apps)?;
                assert_eq!(h::graph(c, &pid, None)?["paused"], false);
                let merge = h::change(
                    c,
                    &pid,
                    "merges",
                    &json!({"source":"prospect","source_head":edit["head"],"expected_head":before}),
                    "a",
                    &apps,
                )?;
                assert_eq!(h::graph(c, &pid, None)?["paused"], false);
                assert!(!q::get_box(c, review)?.unwrap().enabled);
                enable()?;
                let revert = h::change(
                    c,
                    &pid,
                    "reverts",
                    &json!({"at":g["cursor"],"expected_head":merge["head"]}),
                    "a",
                    &apps,
                )?;
                assert_eq!(h::graph(c, &pid, None)?["paused"], false);
                assert!(!q::get_box(c, review)?.unwrap().enabled);
                enable()?;
                h::edit(
                    c,
                    &pid,
                    "main",
                    revert["head"].as_str().unwrap(),
                    &patch,
                    "a",
                    &apps,
                )?;
                assert_eq!(h::graph(c, &pid, None)?["paused"], false);
                assert!(!q::get_box(c, review)?.unwrap().enabled);
                Ok(())
            })
            .await?
        }
        Ok(())
    }
}
