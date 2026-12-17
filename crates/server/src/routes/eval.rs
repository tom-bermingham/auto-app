//! Isolated transforms against a branch revision and an immutable, selected snapshot.
//! These routes never ask the live engine to start work, even when inputs are missing.
use crate::{
    auth::AuthUser,
    routes::api,
    state::{ApiError, ApiResult, AppState},
};
use auto_core::{db::queries, history, new_ulid, now_ms, vault::sha256_hex};
use axum::{
    extract::{Multipart, Path, Query, State},
    routing::{get, post},
    Json, Router,
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/projects/:project/uploads", post(upload))
        .route("/projects/:project/tests", get(receipts).post(suite))
        .route("/projects/:project/boxes/:box/tests", post(test))
        .route("/projects/:project/boxes/:box/preview", post(preview))
}

#[derive(Deserialize)]
struct Upload {
    box_id: String,
}
fn project(s: &AppState, project: &str) -> ApiResult<String> {
    Ok(s.db
        .read(|c| queries::get_project(c, project))?
        .ok_or_else(|| ApiError::not_found("project"))?
        .id)
}
async fn upload(
    user: AuthUser,
    State(s): State<AppState>,
    Path(p): Path<String>,
    Query(q): Query<Upload>,
    multipart: Multipart,
) -> ApiResult<Json<Value>> {
    let p = project(&s, &p)?;
    s.db.read(|c| queries::get_box(c, &q.box_id))?
        .filter(|b| b.project_id == p)
        .ok_or_else(|| ApiError::not_found("box"))?;
    api::upload_box_assets(
        Query(api::CommitQuery { commit: false }),
        user,
        Path(q.box_id),
        State(s),
        multipart,
    )
    .await
}

async fn suite(
    user: AuthUser,
    State(s): State<AppState>,
    Path(p): Path<String>,
    Json(q): Json<Value>,
) -> ApiResult<Json<Value>> {
    evaluate(user, s, p, None, q, true).await
}
async fn test(
    user: AuthUser,
    State(s): State<AppState>,
    Path((p, b)): Path<(String, String)>,
    Json(q): Json<Value>,
) -> ApiResult<Json<Value>> {
    evaluate(user, s, p, Some(b), q, true).await
}
async fn preview(
    user: AuthUser,
    State(s): State<AppState>,
    Path((p, b)): Path<(String, String)>,
    Json(q): Json<Value>,
) -> ApiResult<Json<Value>> {
    evaluate(user, s, p, Some(b), q, false).await
}
fn node<'a>(graph: &'a Value, id: &str) -> Option<&'a Value> {
    graph["boxes"].as_array()?.iter().find(|b| b["id"] == id)
}
fn digest(v: &Value) -> String {
    sha256_hex(v.to_string().as_bytes())
}
const BYTES: u64 = 4 * 1024 * 1024;

fn resolve_fixture(s: &AppState, p: &str, cursor: &str, b: &Value, q: &Value) -> ApiResult<Value> {
    if let Some(input) = q.get("sample_input").or_else(|| q.get("input")) {
        return Ok(input.clone());
    }
    let eid = q["execution_id"]
        .as_str()
        .ok_or_else(|| ApiError::bad_request("choose sample_input or a retained execution_id"))?;
    let e =
        s.db.read(|c| history::evidence(c, p, Some(cursor), "executions", eid))?;
    if e["record"]["box_id"] != b["id"] {
        return Err(ApiError::not_found(
            "capture not available for this box at this cursor",
        ));
    }
    let inputs = s.db.read(|c| queries::list_execution_inputs(c, eid))?;
    let collection = b["config"]["mode"] == "collection";
    if inputs.is_empty() || (!collection && inputs.len() != 1) {
        return Err(ApiError::bad_request(
            "select exactly one input for per-file mode, or use collection mode",
        ));
    }
    let mut root = json!({});
    let mut remaining = BYTES;
    for i in inputs {
        let f =
            s.db.read(|c| queries::get_file_record(c, &i.file_id))?
                .ok_or_else(|| ApiError::not_found("input file unavailable"))?;
        let generation =
            s.db.read(|c| queries::get_generation(c, &f.generation_id))?
                .filter(|g| g.project_id == p)
                .ok_or_else(|| ApiError::not_found("generation unavailable"))?;
        if generation.lifecycle != "committed" {
            return Err(ApiError::conflict("historical dependency unavailable"));
        }
        remaining = remaining
            .checked_sub(f.byte_size as u64)
            .ok_or_else(|| ApiError::bad_request("fixture exceeds 4 MiB"))?;
        let path = s.fs_store.resolve_rel(&f.rel_path);
        use std::io::Read;
        let mut buf = vec![];
        std::fs::File::open(path)
            .and_then(|f0| f0.take(f.byte_size as u64 + 1).read_to_end(&mut buf))
            .map_err(|_| ApiError::conflict("input unavailable"))?;
        if buf.len() as i64 != f.byte_size || sha256_hex(&buf) != f.sha256 {
            return Err(ApiError::conflict("input integrity fault"));
        }
        let doc = if b["config"]["input_format"] == "csv" && f.display_name.ends_with(".csv") {
            Value::Array(auto_core::views::csv_rows(&buf)?)
        } else {
            serde_json::from_slice::<Value>(&buf)
                .map_err(|_| ApiError::bad_request("expected JSON input"))?
        };
        if !collection {
            return Ok(doc);
        }
        if root[&i.edge_alias].get(&f.display_name).is_some() {
            return Err(ApiError::bad_request("duplicate collection key"));
        }
        root[&i.edge_alias][&f.display_name] = doc;
    }
    Ok(root)
}
fn check(value: &Value, q: &Value) -> Option<String> {
    if q.get("expected").is_some_and(|expected| value != expected) {
        return Some("output differs from expected".into());
    }
    if let Some(list) = q.get("assertions") {
        let Some(list) = list.as_array() else {
            return Some("assertions must be an array".into());
        };
        for a in list {
            let (Some(path), Some(expected)) = (a["path"].as_str(), a.get("equals")) else {
                return Some("assertion needs a JSON pointer path and equals".into());
            };
            if value.pointer(path) != Some(expected) {
                return Some(format!("assertion failed at {path}"));
            }
        }
    }
    None
}
fn evaluate_case(
    s: &AppState,
    p: &str,
    g: &Value,
    q: &Value,
    actor: &str,
    save: bool,
) -> ApiResult<Value> {
    let id = q["box_id"]
        .as_str()
        .ok_or_else(|| ApiError::bad_request("expected box_id"))?;
    let b = node(g, id).ok_or_else(|| ApiError::not_found("no such box at selected cursor"))?;
    if b["app_id"] != "transform_data" || b["config"]["mode"] == "jsonl_stream" {
        return Err(ApiError::bad_request(
            "isolated tests support per-file and collection transforms",
        ));
    }
    let cfg = &b["config"];
    let expr = if save { None } else { q["expression"].as_str() }
        .or_else(|| cfg["expression"].as_str())
        .ok_or_else(|| ApiError::bad_request("expression missing"))?;
    let fmt = cfg["output_format"].as_str().unwrap_or("json");
    let input = resolve_fixture(s, p, g["cursor"].as_str().unwrap_or_default(), b, q)?;
    let input_digest = digest(&input);
    let input_len = input.to_string().len();
    if input_len > BYTES as usize {
        return Err(ApiError::bad_request("fixture exceeds 4 MiB"));
    }
    let mut result = json!({"box_id":id,"name":q["name"],"head":g["head"],"branch":g["branch"],"cursor":g["cursor"],"actor":actor,"config_digest":digest(cfg),"fixture_digest":input_digest,"test_digest":digest(q),"execution_id":q["execution_id"],"build":env!("CARGO_PKG_VERSION"),"created_at":now_ms()});
    if !save {
        result["input_bytes"] = json!(input_len);
        result["input_truncated"] = json!(input_len > 256 * 1024);
        if input_len <= 256 * 1024 {
            result["input_preview"] = input.clone();
        }
    }
    result["authored"] = json!(g["tests"].as_array().is_some_and(|cases| cases.contains(q)));
    match auto_apps::transform::preview_jaq(expr, input, fmt, 1500) {
        Ok((out, elapsed)) => {
            if out.len() > BYTES as usize {
                return Err(ApiError::bad_request("preview exceeds 4 MiB"));
            }
            let value = match fmt {
                "raw_text" => Value::String(out.clone()),
                "jsonl" => Value::Array(
                    out.lines()
                        .map(|l| serde_json::from_str(l).unwrap_or(Value::Null))
                        .collect(),
                ),
                _ => serde_json::from_str(&out).unwrap_or(Value::Null),
            };
            result["elapsed_us"] = json!(elapsed);
            result["output_digest"] = json!(sha256_hex(out.as_bytes()));
            result["error"] = if out.is_empty()
                && fmt == "json"
                && (q.get("expected").is_some() || q.get("assertions").is_some())
            {
                json!("expected JSON output but expression emitted no values")
            } else {
                json!(check(&value, q))
            };
            result["value"] = value;
            result["output"] = json!(out);
        }
        Err(e) => result["error"] = json!(e.to_string()),
    }
    result["status"] = json!(if result["error"].is_null() {
        "passed"
    } else {
        "failed"
    });
    if save {
        result["receipt_id"] = json!(new_ulid());
    }
    Ok(result)
}

static PREVIEWS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
async fn evaluate(
    user: AuthUser,
    s: AppState,
    p: String,
    b: Option<String>,
    mut q: Value,
    save: bool,
) -> ApiResult<Json<Value>> {
    let permit = PREVIEWS.try_acquire().map_err(|_| {
        ApiError::new(
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            "preview_busy",
            "preview workers busy",
        )
    })?;
    if !q.is_object() {
        return Err(ApiError::bad_request("expected an object"));
    }
    let p = project(&s, &p)?;
    let g =
        s.db.read(|c| history::graph(c, &p, q["at"].as_str().or_else(|| q["branch"].as_str())))?;
    let one = b.is_some();
    let cases = if let Some(id) = b {
        q["box_id"] = json!(id);
        vec![q]
    } else {
        let a = q
            .get("tests")
            .unwrap_or(&g["tests"])
            .as_array()
            .ok_or_else(|| ApiError::bad_request("expected tests array"))?;
        if a.len() > 32 {
            return Err(ApiError::bad_request("at most 32 cases per request"));
        }
        if a.iter().any(|case| {
            case.get("expected").is_none()
                && case["assertions"].as_array().is_none_or(|a| a.is_empty())
        }) {
            return Err(ApiError::bad_request(
                "suite cases require expected or assertions",
            ));
        }
        a.clone()
    };
    let gc = s.engine.gc_barrier().read_owned().await;
    let worker = s.clone();
    let pid = p.clone();
    let mut results = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let _gc = gc;
        let mut budget = BYTES as usize * 2;
        let mut results = Vec::new();
        for case in cases {
            let r = evaluate_case(&worker, &pid, &g, &case, &user.user_id, save)?;
            budget = budget
                .checked_sub(r.to_string().len())
                .ok_or_else(|| ApiError::bad_request("result batch too large"))?;
            results.push(r);
        }
        Ok::<_, ApiError>(results)
    })
    .await
    .map_err(|_| ApiError::internal("preview worker stopped"))??;
    if save {
        let saved = results.clone();
        s.db.write(move|c|{
   for r in saved{
    c.execute("INSERT INTO test_receipts (id,project_id,branch,created_at,receipt) VALUES(?,?,?,?,?)",params![r["receipt_id"].as_str(),p,r["branch"].as_str(),r["created_at"].as_i64(),r.to_string()])?;
   }Ok(())
 }).await?;
    }
    Ok(Json(if one {
        results.remove(0)
    } else {
        json!({"tests":results})
    }))
}

#[derive(Deserialize)]
struct Branch {
    branch: Option<String>,
}
async fn receipts(
    State(s): State<AppState>,
    Path(p): Path<String>,
    Query(q): Query<Branch>,
) -> ApiResult<Json<Value>> {
    let p = project(&s, &p)?;
    let branch = q.branch.unwrap_or_else(|| "main".to_string());
    let out=s.db.read(|c|{
 let g=history::graph(c,&p,Some(&branch))?;
 let mut stmt=c.prepare("SELECT json_remove(receipt,'$.output','$.value') FROM test_receipts WHERE project_id=? AND branch=? ORDER BY created_at DESC,rowid DESC LIMIT 100")?;
 let mut items=vec![];
 let authored=g["tests"].as_array().into_iter().flatten().map(digest).collect::<Vec<_>>();
 for row in stmt.query_map(params![p,branch],|r|r.get::<_,String>(0))? {
  let mut r:Value=serde_json::from_str(&row?)?;
  let cfg=node(&g,r["box_id"].as_str().unwrap_or_default()).map(|b|digest(&b["config"]));
  if cfg.as_deref()!=r["config_digest"].as_str() || (r["authored"]==true && !authored.iter().any(|d|r["test_digest"]==d.as_str())) {r["status"]=json!("stale");}
  items.push(r);
 }
 Ok(json!({"tests":items,"cursor":g["cursor"]}))
 })?;
    Ok(Json(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn null_and_missing_are_distinct() {
        let q = json!({"assertions":[{"path":"/x","equals":null},{"path":"/b","equals":false}]});
        assert!(check(&json!({"x":null,"b":false}), &q).is_none());
        assert!(check(&json!({"b":false}), &q).is_some());
        assert!(check(&json!({"x":null,"b":true}), &q).is_some());
    }
}
