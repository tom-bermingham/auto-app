//! Read-only projections over a captured graph, shared by all view surfaces.
use crate::{
    auth::AuthUser,
    state::{ApiError, ApiResult, AppState},
};
use auto_core::{
    db::queries,
    error::{CoreError, CoreResult},
    history,
    views::{self, PRIMITIVES},
};
use axum::{
    extract::{Path, Query, State},
    routing::{get, post},
    Json, Router,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::io::Read;

pub fn init(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch("CREATE TABLE IF NOT EXISTS views(project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,id TEXT NOT NULL,name TEXT NOT NULL,definition TEXT NOT NULL,revision INTEGER NOT NULL,PRIMARY KEY(project_id,id));")
}
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/primitives", get(primitives))
        .route("/projects/:project/views", get(list).post(save))
        .route("/projects/:project/views/:view/query", post(query))
        .route("/projects/:project/inspect", post(inspect))
}

async fn primitives(_u: AuthUser) -> Json<Value> {
    Json(
        json!({"schema":1,"primitives":PRIMITIVES,"max_depth":4,"max_items":48,
 "actions":["review","submit","run"],"formats":["line","gauge","number","bars","changes","image"],"layouts":["stack","grid","spatial"]}),
    )
}
#[derive(Deserialize)]
struct At {
    at: Option<String>,
    time: Option<String>,
}
fn project(c: &Connection, p: &str) -> CoreResult<String> {
    Ok(queries::get_project(c, p)?
        .ok_or_else(|| CoreError::NotFound("Project".into()))?
        .id)
}
async fn list(
    _u: AuthUser,
    State(s): State<AppState>,
    Path(p): Path<String>,
    Query(at): Query<At>,
) -> ApiResult<Json<Value>> {
    _u.require_scope("projects:read")?;
    let (graph, role) = s.db.read(|c| {
        let p = project(c, &p)?;
        let role = if crate::access::allows(c, &_u, &p, true)? {
            crate::access::role(c, &_u.user_id)?
        } else {
            "viewer".to_string()
        };
        Ok((
            auto_core::moment::graph(c, &p, at.at.as_deref(), at.time.as_deref())?,
            role,
        ))
    })?;
    Ok(Json(
        json!({"at":graph["at"],"time":graph["time"],"role":role,"views":graph["views"],"cursor":graph["cursor"],"head":graph["head"]}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    id: Option<String>,
    name: String,
    definition: Value,
    expected_revision: Option<i64>,
    expected_head: Option<Value>,
}
fn validate_refs(c: &Connection, p: &str, d: &Value) -> CoreResult<()> {
    for (k, table) in [("box", "boxes"), ("edge", "edges")] {
        if let Some(id) = d[k].as_str() {
            let sql = format!(
                "SELECT 1 FROM {table} WHERE project_id=?1 AND id=?2 AND deleted_at IS NULL"
            );
            if !c.prepare_cached(&sql)?.exists([p, id])? {
                return Err(CoreError::Validation(format!("Unknown {k}")));
            }
        }
    }
    if let Some(items) = d["items"].as_array() {
        for i in items {
            validate_refs(c, p, i)?
        }
    }
    Ok(())
}
async fn save(
    u: AuthUser,
    State(s): State<AppState>,
    Path(p): Path<String>,
    Json(mut req): Json<Save>,
) -> ApiResult<Json<Value>> {
    u.require_scope("projects:write")?;
    let id = req.id.unwrap_or_else(auto_core::new_ulid);
    if id.is_empty()
        || id.len() > 80
        || !id
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == b'-' || ch == b'_')
        || req.name.trim().is_empty()
        || req.name.len() > 160
    {
        return Err(ApiError::bad_request(
            "Expected a URL-safe view id and a name",
        ));
    }
    views::validate(&req.definition).map_err(|e| {
        ApiError::new(
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_view",
            e.to_string(),
        )
    })?;
    Ok(Json(s.db.write(move|c|{
 let p=project(c,&p)?;
 bind_sources(c,&p,&mut req.definition)?;
 validate_refs(c,&p,&req.definition)?;
 if let Some(head)=req.expected_head{
 if head!=history::graph(c,&p,None)?["head"]{return Err(CoreError::Conflict("Project changed".into()))}
 }
 if let Some(at)=req.definition["freeze"].as_str(){history::resolve(c,&p,Some(at))?;}
 let current:i64=c.query_row("SELECT revision FROM views WHERE project_id=? AND id=?",params![p,id],|r|r.get(0)).optional()?.unwrap_or(0);
 if let Some(expected)=req.expected_revision{
 if expected!=current{return Err(CoreError::Conflict(format!("View is now at revision {current}")))}
 }
 let revision=current+1;
 if let Some(role)=req.definition["default_role"].as_str(){
 c.execute("UPDATE views SET definition=json_remove(definition,'$.default_role'),revision=revision+1 WHERE project_id=?1 AND id!=?2 AND json_extract(definition,'$.default_role')=?3",params![p,id,role])?;
 }
 c.execute("INSERT INTO views(project_id,id,name,definition,revision) VALUES(?,?,?,?,?) ON CONFLICT(project_id,id) DO UPDATE SET name=excluded.name,definition=excluded.definition,revision=excluded.revision",params![p,id,req.name,req.definition.to_string(),revision])?;
 queries::append_event(c,&p,None,None,None,Some(&u.user_id),"view.saved",None,None,&json!({"id":id,"revision":revision}))?;
 Ok(json!({"id":id,"name":req.name,"definition":req.definition,"revision":revision}))
 }).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Projection {
    at: Option<String>,
    time: Option<String>,
    definition: Option<Value>,
    selection: BTreeMap<String, Value>,
    offset: usize,
    limit: Option<usize>,
    box_id: Option<String>,
    edge_id: Option<String>,
    field: Option<String>,
}
async fn query(
    _u: AuthUser,
    State(s): State<AppState>,
    Path((p, id)): Path<(String, String)>,
    Json(req): Json<Projection>,
) -> ApiResult<Json<Value>> {
    _u.require_scope("projects:read")?;
    evaluate(s, p, Some(id), req).await
}
async fn inspect(
    _u: AuthUser,
    State(s): State<AppState>,
    Path(p): Path<String>,
    Json(req): Json<Projection>,
) -> ApiResult<Json<Value>> {
    _u.require_scope("projects:read")?;
    evaluate(s, p, None, req).await
}
async fn evaluate(
    s: AppState,
    p: String,
    id: Option<String>,
    req: Projection,
) -> ApiResult<Json<Value>> {
    if req.selection.len() > 32
        || req.selection.iter().any(|(k, v)| {
            k.len() > 256
                || v.is_array()
                || v.is_object()
                || v.as_str().is_some_and(|s| s.len() > 4096)
        })
    {
        return Err(ApiError::bad_request("Invalid selection"));
    }
    tokio::task::spawn_blocking(move || {
        let result = s.db.read(|c| {
            let tx = c.unchecked_transaction()?;
            let c = &*tx;
            let p = project(c, &p)?;
            let g = auto_core::moment::graph(c, &p, req.at.as_deref(), req.time.as_deref())?;
            let d = if let Some(id) = id {
                arr(&g["views"])
                    .iter()
                    .find(|v| v["id"] == id)
                    .ok_or_else(|| {
                        CoreError::NotFound("View does not exist at this cursor".into())
                    })?["definition"]
                    .clone()
            } else if let Some(ref def) = req.definition {
                def.clone()
            } else {
                let mut value = json!({"items":[{"kind":"table"}]});
                if let Some(ref b) = req.box_id {
                    value["box"] = json!(b);
                }
                if let Some(ref e) = req.edge_id {
                    value["edge"] = json!(e);
                }
                if let Some(ref f) = req.field {
                    value["items"][0] = json!({"kind":"text","field":f});
                }
                value
            };
            views::validate(&d)?;
            let mut src = &g;
            let frozen;
            if let Some(at) = d["freeze"].as_str() {
                frozen = auto_core::moment::graph(c, &p, Some(at), d["time"].as_str())?;
                if frozen["seq"].as_i64() > g["seq"].as_i64() {
                    return Err(CoreError::NotFound(
                        "Frozen point is after selected time".into(),
                    ));
                }
                src = &frozen;
            }
            let mut value = if composite(&d) {
                compose(&s, c, &p, src, &d, &req)?
            } else {
                project_data(&s, c, &p, src, &d, &req)?
            };
            value["time"] = g["time"].clone();
            value["at"] = g["at"].clone();
            value["source_time"] = src["time"].clone();
            value["cursor"] = g["cursor"].clone();
            value["source_cursor"] = src["cursor"].clone();
            value["definition"] = d;
            value["read_only"] = json!(req.at.is_some() || src["cursor"] != g["cursor"]);
            Ok(value)
        })?;
        Ok(Json(result))
    })
    .await
    .map_err(|_| ApiError::internal("Projection task failed"))?
}
fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn read(s: &AppState, f: &auto_core::model::FileRecord) -> CoreResult<Vec<Value>> {
    if !(0..=views::MAX_INPUT as i64).contains(&f.byte_size) {
        return Err(CoreError::Validation("Projection limited to 2 MiB".into()));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(s.fs_store.resolve_rel(&f.rel_path))
        .map_err(|_| CoreError::NotFound("File unavailable".into()))?
        .take(views::MAX_INPUT as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as i64 != f.byte_size || auto_core::vault::sha256_hex(&bytes) != f.sha256 {
        return Err(CoreError::Validation("File failed integrity check".into()));
    }
    views::values(&bytes, &f.display_name, &f.media_type)
}
fn flat<'a>(d: &'a Value, out: &mut Vec<&'a Value>) {
    for i in arr(&d["items"]) {
        out.push(i);
        flat(i, out)
    }
}
fn display(v: &Value) -> String {
    v.as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| v.to_string())
}
fn project_data(
    s: &AppState,
    c: &Connection,
    p: &str,
    g: &Value,
    d: &Value,
    q: &Projection,
) -> CoreResult<Value> {
    let mut gid = None;
    if let Some(slot) = d["slot"].as_str() {
        let version = g["slot_versions"][slot]["version"].as_i64().unwrap_or(0);
        let m: Option<String> = c
            .query_row(
                "SELECT manifest FROM slot_receipts WHERE project_id=? AND slot=? AND version=?",
                params![p, slot, version],
                |r| r.get(0),
            )
            .optional()?;
        let v: Value = serde_json::from_str(m.as_deref().unwrap_or("null"))?;
        let Some(file) = v["file_id"].as_str() else {
            return Ok(json!({"rows":[],"unavailable":"Nothing published here yet"}));
        };
        let f = queries::get_file_record(c, file)?
            .ok_or_else(|| CoreError::NotFound("Published file unavailable".into()))?;
        let mut binding = d.clone();
        binding["slot"] = Value::Null;
        binding["box"] = json!(f.box_id);
        binding["file"] = json!(f.display_name);
        binding["bound"] = json!(f.generation_id);
        binding["occurrence"] = json!(file);
        return project_data(s, c, p, g, &binding, q);
    }
    if let Some(id) = d["bound"].as_str() {
        gid = Some(id.to_owned())
    }

    let mut wire_files = HashSet::new();
    if let Some(f) = d["occurrence"].as_str() {
        wire_files.insert(f.to_owned());
    }
    let b = if let Some(edge) = d["edge"].as_str() {
        let e = arr(&g["edges"])
            .iter()
            .find(|e| e["id"] == edge)
            .ok_or_else(|| CoreError::NotFound("Wire unavailable".into()))?;
        // Capture the most recent transfer visible at this transaction, even if a later
        // delivery already exists in the live index.
        let mut inputs=c.prepare("SELECT json_extract(body,'$.execution_id'),json_extract(body,'$.source_generation_id'),json_extract(body,'$.file_id') FROM history_rows WHERE project_id=?1 AND kind='execution_inputs' AND seq<=?2 AND json_extract(body,'$.edge_id')=?3 ORDER BY seq DESC, id DESC LIMIT 257")?;
        let mut last = None;
        for row in inputs.query_map(params![p, g["evidence_seq"].as_i64(), edge], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })? {
            let (ex, gen, file) = row?;
            if last.as_ref().is_some_and(|id| id != &ex) {
                break;
            }
            if gid.as_ref().is_some_and(|id| id != &gen) {
                return Ok(
                    json!({"unavailable":"Multiple source generations. Inspect the input files separately.","rows":[]}),
                );
            }
            last = Some(ex);
            gid = Some(gen);
            wire_files.insert(file);
        }
        if gid.is_none() {
            return Ok(json!({"unavailable":"No recorded delivery on this wire","rows":[]}));
        }
        &e["source_box_id"]
    } else {
        &d["box"]
    };
    let Some(bx) = arr(&g["boxes"]).iter().find(|x| x["id"] == *b) else {
        return Ok(json!({"unavailable":"Source box unavailable","rows":[]}));
    };
    let mut result = json!({"box":b,"files":[],"rows":[]});
    let mut history_files = None;
    let rows = if let Some(id) = gid.as_deref().or_else(|| {
        if d["authored"] == true {
            None
        } else {
            bx["current_generation_id"].as_str()
        }
    }) {
        let gen = queries::get_generation(c, id)?
            .filter(|x| x.project_id == p && *b == x.box_id)
            .ok_or_else(|| CoreError::NotFound("Missing generation".into()))?;
        if gen.lifecycle != "committed" {
            return Ok(json!({"unavailable":gen.lifecycle,"rows":[]}));
        }
        let files = queries::list_generation_files(c, id)?
            .into_iter()
            .filter(|f| wire_files.is_empty() || wire_files.contains(&f.id))
            .collect::<Vec<_>>();
        result["files"] = Value::Array(
            files
                .iter()
                .take(256)
                .map(|f| json!({"id":f.id,"name":f.display_name,"size":f.byte_size}))
                .collect(),
        );
        let file = if let Some(name) = d["file"].as_str() {
            files.iter().find(|f| f.display_name == name)
        } else {
            files
                .iter()
                .find(|f| f.display_name.to_lowercase().ends_with(".csv"))
                .or_else(|| files.iter().find(|f| f.display_name.ends_with(".json")))
                .or_else(|| files.first())
        };
        let Some(f) = file else {
            result["unavailable"] = json!("No matching file");
            return Ok(result);
        };
        result["file_id"] = json!(f.id);
        result["file"] = json!(f.display_name);
        result["generation_id"] = json!(id);
        history_files = Some((gen, f.display_name.clone()));
        if f.media_type.starts_with("image/")
            && d["items"]
                .as_array()
                .is_some_and(|items| items.iter().any(|i| i["format"] == "image"))
        {
            return Ok(result);
        }
        match read(s, f) {
            Ok(v) => v,
            Err(e) => {
                result["unavailable"] = json!(e.to_string());
                return Ok(result);
            }
        }
    } else if bx["app_id"] == "asset_table"
        && d["output"] != true
        && (bx["last_success_generation_id"].is_null() || d["authored"] == true)
    {
        // Only project-authored files in the recorded definition are available.
        // An unpublished edit can never stand in for a historical asset.
        let set = g["assets"]
            .get(b.as_str().unwrap_or(""))
            .and_then(Value::as_object);
        result["files"] = json!(set
            .into_iter()
            .flat_map(|obj| obj.iter())
            .take(256)
            .map(|(name, f)| json!({"name":name,"size":f["byte_size"]}))
            .collect::<Vec<_>>());
        result["authored"] = json!(true);
        if let Some((name, f)) = set.and_then(|obj| {
            obj.iter().find(|(name, _)| {
                d["file"]
                    .as_str()
                    .is_none_or(|requested| requested == name.as_str())
            })
        }) {
            result["file"] = json!(name);
            let sha256 = f["sha256"].as_str().unwrap_or_default();
            let (rel_path, byte_size) = history::asset_path(c, p, sha256)?;
            let file = auto_core::model::FileRecord {
                id: String::new(),
                box_id: b.as_str().unwrap_or_default().to_string(),
                generation_id: String::new(),
                ordinal: 0,
                display_name: name.clone(),
                media_type: f["media_type"].as_str().unwrap_or_default().to_string(),
                byte_size,
                sha256: sha256.to_string(),
                rel_path,
                meta_json: None,
            };
            match read(s, &file) {
                Ok(rows) => rows,
                Err(e) => {
                    result["unavailable"] = json!(e.to_string());
                    return Ok(result);
                }
            }
        } else if d["file"].is_null() && bx["config"]["rows"].is_array() {
            arr(&bx["config"]["rows"]).to_vec()
        } else {
            result["unavailable"] = json!("No matching file at this cursor");
            return Ok(result);
        }
    } else {
        return Ok(json!({"unavailable":"No current output","rows":[]}));
    };
    let clock = g["time_ms"].as_i64().unwrap_or_default();
    let mut nodes = Vec::new();
    flat(d, &mut nodes);
    let fields: Vec<_> = nodes
        .iter()
        .filter(|n| n["format"] == "line" || n["format"] == "changes" || n["kind"] == "text")
        .filter_map(|v| v["field"].as_str())
        .take(16)
        .collect();
    if let Some((gen, name)) = history_files.filter(|_| !fields.is_empty()) {
        let mut captures = Vec::new();
        if let Some(edge) = d["edge"].as_str() {
            // Only files actually bound on this specific wire contribute readings.
            let mut st = c.prepare(
                "SELECT f.id FROM history_rows r
                 JOIN files f ON f.id=json_extract(r.body,'$.file_id')
                 JOIN generations g ON g.id=f.generation_id
                 WHERE r.project_id=?1 AND r.kind='execution_inputs' AND r.seq<=?2
                   AND json_extract(r.body,'$.edge_id')=?3 AND f.display_name=?4
                   AND g.project_id=?1 AND g.box_id=?5 AND g.lifecycle='committed'
                 ORDER BY r.seq DESC,r.id DESC LIMIT 24",
            )?;
            for row in st.query_map(
                params![p, g["evidence_seq"].as_i64(), edge, name, gen.box_id],
                |r| r.get::<_, String>(0),
            )? {
                captures.push(Some(row?));
            }
        } else {
            let mut st=c.prepare("SELECT f.id FROM generations g JOIN files f ON g.id=f.generation_id WHERE g.project_id=?1 AND g.box_id=?2 AND g.execution_id=?3 AND g.lifecycle='committed' AND f.display_name=?4 ORDER BY ordinal LIMIT 1")?;
            for ex in arr(&g["executions"])
                .iter()
                .filter(|x| {
                    x["box_id"] == *b
                        && matches!(
                            x["state"].as_str(),
                            Some("failed" | "succeeded" | "cancelled" | "rejected" | "expired")
                        )
                })
                .take(24)
            {
                captures.push(
                    st.query_row(params![p, gen.box_id, ex["id"].as_str(), name], |r| {
                        r.get::<_, String>(0)
                    })
                    .optional()?,
                );
            }
        }
        let mut trends: BTreeMap<&str, Vec<Value>> = fields.iter().map(|f| (*f, vec![])).collect();
        let mut total = 0;
        for key in captures {
            let past;
            let visible = if let Some(key) = key {
                if result["file_id"] == key {
                    rows.as_slice()
                } else if let Some(f) = queries::get_file_record(c, &key)? {
                    total += f.byte_size;
                    if total > 8 * 1024 * 1024 {
                        break;
                    }
                    past = read(s, &f).unwrap_or_default();
                    past.as_slice()
                } else {
                    &[]
                }
            } else {
                &[]
            };
            for (field, values) in &mut trends {
                values.push(pick(visible, d, field));
            }
        }
        for values in trends.values_mut() {
            values.reverse();
        }
        result["trend"] = json!(trends[fields[0]]);
        result["trends"] = json!(trends);
    }
    let item = &d["items"][0];
    if d["projected"] == true {
        let zone = d["zone"]
            .as_str()
            .or_else(|| g["zone"].as_str())
            .unwrap_or("UTC");
        let compile = |k: &str| {
            item[k]
                .as_str()
                .map(auto_core::predicate::Predicate::compile)
                .transpose()
        };
        let (filter, highlight) = (compile("filter")?, compile("highlight")?);
        let mut keep = vec![];
        let mut lights = vec![];
        let mut sel = json!(q.selection);
        for var in filter.iter().chain(highlight.iter()).flat_map(|x| &x.refs) {
            if sel.get(var).is_none() {
                sel[var] = Value::Null
            }
        }
        let t = std::time::Instant::now();
        for row in rows {
            if t.elapsed().as_millis() > 500 {
                return Err(CoreError::Validation(
                    "Narrow the selection to show this View.".into(),
                ));
            }
            if let (Some(k), Some(id)) = (d["row_key"].as_str(), d["row_id"].as_str()) {
                if display(&row[k]) != id {
                    continue;
                }
            }
            let vars =
                auto_core::predicate::variables(&row, &sel, zone, clock, arr(&item["dates"]))?;
            if filter
                .as_ref()
                .map(|f| f.test(&vars))
                .transpose()?
                .unwrap_or(true)
            {
                lights.push(highlight.as_ref().is_some_and(|h| {
                    h.test(&vars).unwrap_or_else(|e| {
                        result["warning"] = json!(e.to_string());
                        false
                    })
                }));
                keep.push(row)
            }
        }
        let page = Projection {
            offset: q.offset,
            limit: q.limit,
            ..Default::default()
        };
        summarize(&mut result, d, &page, &keep, clock);
        result["highlighted"] = json!(lights
            .into_iter()
            .skip(q.offset)
            .take(q.limit.unwrap_or(100).min(200))
            .collect::<Vec<_>>());
    } else {
        summarize(&mut result, d, q, &rows, clock);
    }
    Ok(result)
}
fn pick(rows: &[Value], d: &Value, field: &str) -> Value {
    let row = if let (Some(k), Some(id)) = (d["row_key"].as_str(), d["row_id"].as_str()) {
        rows.iter().find(|r| display(&r[k]) == id)
    } else {
        rows.first()
    };
    row.map(|r| r[field].clone()).unwrap_or_default()
}
fn summarize(result: &mut Value, d: &Value, q: &Projection, rows: &[Value], at: i64) {
    let mut nodes = vec![];
    flat(d, &mut nodes);
    let fields = rows
        .iter()
        .filter_map(Value::as_object)
        .flat_map(|obj| obj.keys())
        .collect::<std::collections::BTreeSet<_>>();
    result["fields"] = json!(fields.iter().take(256).collect::<Vec<_>>());
    result["clock"] = json!(at);
    result["total"] = json!(rows.len());
    let mut errors = vec![];
    let mut groups = BTreeMap::new();
    let mut dates = vec![];
    for node in nodes {
        if let Some(key) = node["field"].as_str() {
            if !fields.contains(&key.to_string()) {
                errors.push(format!("Missing field {key}"));
                continue;
            }
            if node["kind"] == "chart" || node["kind"] == "filter" {
                let mut counts = BTreeMap::new();
                for row in rows {
                    if q.selection.iter().all(|(k, v)| {
                        k == key
                            || row[k] == *v
                            || v.as_str().is_some_and(|s| display(&row[k]) == s)
                    }) {
                        *counts.entry(display(&row[key])).or_insert(0usize) += 1
                    }
                }
                groups.insert(
                    key,
                    counts.into_iter().take(256).collect::<BTreeMap<_, _>>(),
                );
            }
            if node["kind"] == "highlight" {
                dates.push((key, node["days"].as_i64().unwrap_or(3)))
            }
        }
    }
    if let Some(key) = d["row_key"].as_str() {
        let mut ids = HashSet::new();
        if rows
            .iter()
            .any(|r| r[key].is_null() || !ids.insert(display(&r[key])))
        {
            errors.push(format!("Missing or duplicate key {key}"))
        }
    }
    let filtered = rows
        .iter()
        .filter(|row| {
            q.selection
                .iter()
                .all(|(k, v)| row[k] == *v || v.as_str().is_some_and(|s| display(&row[k]) == s))
                && match (d["row_key"].as_str(), d["row_id"].as_str()) {
                    (Some(k), Some(id)) => display(&row[k]) == id,
                    _ => true,
                }
        })
        .collect::<Vec<_>>();
    if d["row_id"].is_string() && filtered.is_empty() {
        errors.push("Selected row unavailable".into())
    }
    let visible = filtered
        .iter()
        .skip(q.offset)
        .take(q.limit.unwrap_or(100).min(200))
        .collect::<Vec<_>>();
    result["highlighted"] = json!(visible
        .iter()
        .map(|r| dates.iter().any(|(k, n)| views::expiring(&r[k], at, *n)))
        .collect::<Vec<_>>());
    result["groups"] = json!(groups);
    result["count"] = json!(filtered.len());
    result["rows"] = json!(visible);
    if !errors.is_empty() {
        result["unavailable"] = json!(errors.join(" · "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn conditional_selection() {
        let d = json!({"box":"source","items":[{"kind":"chart","field":"region"},{"kind":"highlight","field":"date","days":3}]});
        let rows = vec![
            json!({"region":"NY","date":"1970-01-02"}),
            json!({"region":"CA","date":"1970-01-03"}),
        ];
        let mut q = Projection::default();
        q.selection.insert("region".into(), json!("NY"));
        let mut value = json!({});
        summarize(&mut value, &d, &q, &rows, 0);
        assert_eq!(value["count"], 1);
        assert_eq!(value["groups"]["region"]["CA"], 1);
        assert_eq!(value["highlighted"][0], true);
        summarize(&mut value, &d, &q, &rows, 864000000);
        assert_eq!(value["highlighted"][0], false)
    }
}

fn composite(v: &Value) -> bool {
    v["source"].is_string()
        || arr(&v["items"]).iter().any(|i| {
            i["source"].is_string()
                || i["filter"].is_string()
                || i["select"].is_string()
                || i["highlight"].is_string()
        })
}
fn source_box(c: &Connection, p: &str, key: &str) -> CoreResult<String> {
    Ok(c.query_row("SELECT b.id FROM boxes b LEFT JOIN portable_keys k ON k.box_id=b.id AND k.project_id=b.project_id WHERE b.project_id=?1 AND (b.id=?2 OR k.name=?2) ORDER BY b.id=?2 DESC LIMIT 1",params![p,key],|r|r.get(0)).optional()?.ok_or_else(||CoreError::Validation("Choose a source from this project.".into()))?)
}
fn bind_sources(c: &Connection, p: &str, d: &mut Value) -> CoreResult<()> {
    if let Some(src) = d["source"].as_str() {
        if !src.starts_with("slot:") {
            let Some((kind, (id, file))) = src
                .split_once(':')
                .and_then(|(k, v)| v.split_once('/').map(|a| (k, a)))
            else {
                return Err(CoreError::Validation("Choose a file.".into()));
            };
            if !matches!(kind, "asset" | "output") || file.is_empty() {
                return Err(CoreError::Validation("Unknown source type".into()));
            }
            d["source"] = json!(format!("{kind}:{}/{file}", source_box(c, p, id)?));
        }
    }
    if let Some(t) = d["target"].as_str() {
        d["target"] = json!(source_box(c, p, t)?)
    }
    if let Some(at) = d["freeze"].as_str() {
        let m = auto_core::moment::resolve(c, p, Some(at), d["time"].as_str())?;
        d["freeze"] = m["cursor"].clone();
        d["time"] = m["time"].clone();
    }
    if let Some(children) = d.get_mut("items").and_then(Value::as_array_mut) {
        for i in children {
            bind_sources(c, p, i)?
        }
    }
    Ok(())
}
fn compose(
    s: &AppState,
    c: &Connection,
    p: &str,
    g: &Value,
    d: &Value,
    q: &Projection,
) -> CoreResult<Value> {
    let mut results = vec![];
    let mut out = json!({"rows":[],"count":0,"fields":[]});
    for raw in arr(&d["items"]) {
        let mut item = raw.clone();
        if item["kind"] == "action" {
            results.push(json!({"rows":[]}));
            continue;
        }
        if item["field"].is_null() {
            item["field"] = item["group_by"].clone()
        }
        let mut def = json!({"items":[item],"projected":true,"zone":d["zone"]});
        let key = if raw["source"].is_string() || raw["row_key"].is_string() {
            &raw["row_key"]
        } else {
            &d["row_key"]
        };
        if key.is_string() {
            def["row_key"] = key.clone()
        }
        if raw["row_id"].is_string() {
            def["row_id"] = raw["row_id"].clone()
        } else if !raw["source"].is_string() && d["row_id"].is_string() {
            def["row_id"] = d["row_id"].clone()
        }
        let source = raw["source"].as_str().or_else(|| d["source"].as_str());
        let part = (|| -> CoreResult<Value> {
            if let Some(slot) = source.and_then(|s| s.strip_prefix("slot:")) {
                def["slot"] = json!(slot)
            } else if let Some(src) = source {
                let (kind, rest) = src
                    .split_once(':')
                    .ok_or_else(|| CoreError::Validation("Unknown source".into()))?;
                let (id, file) = rest
                    .split_once('/')
                    .ok_or_else(|| CoreError::Validation("Missing filename".into()))?;
                if !matches!(kind, "asset" | "output") {
                    return Err(CoreError::Validation("Unknown source type".into()));
                }
                def["box"] = json!(source_box(c, p, id)?);
                def["file"] = json!(file);
                def["authored"] = json!(kind == "asset");
                def["output"] = json!(kind == "output");
            } else {
                for k in ["box", "file", "edge"] {
                    def[k] = d[k].clone()
                }
            }
            let freeze;
            let src = if let Some(at) = raw["freeze"].as_str() {
                freeze = auto_core::moment::graph(c, p, Some(at), raw["time"].as_str())?;
                if freeze["seq"].as_i64() > g["seq"].as_i64()
                    || freeze["time_ms"].as_i64() > g["time_ms"].as_i64()
                {
                    return Err(CoreError::Validation(
                        "The pinned reading is later than this moment.".into(),
                    ));
                }
                &freeze
            } else {
                g
            };
            let mut data = project_data(s, c, p, src, &def, q)?;
            data["time"] = src["time"].clone();
            data["at"] = src["at"].clone();
            Ok(data)
        })()
        .unwrap_or_else(|e| json!({"unavailable":e.to_string(),"rows":[]}));
        if results.is_empty() || item["kind"] == "table" {
            out = part.clone()
        }
        results.push(part);
    }
    out["parts"] = json!(results);
    Ok(out)
}
