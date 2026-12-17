//! Revisions contain authored data only. Mutable execution rows are kept as
//! per-object temporal records, joined at the reader's resolved project cursor.
//! Triggers stage just the rows touched by one writer operation. Flush inside
//! its existing savepoint so failed operations never enter the time ruler.
use crate::{
    app_contract::AppRegistry,
    db::queries as q,
    error::{CoreError, CoreResult},
    model::{BoxNode, Edge, EdgeKind},
    new_ulid, now_ms,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap, HashSet};

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS briefs(project_id TEXT PRIMARY KEY, markdown TEXT NOT NULL DEFAULT '', tests TEXT NOT NULL DEFAULT '[]', items TEXT NOT NULL DEFAULT '[]');
CREATE TABLE IF NOT EXISTS history_moments(project_id TEXT,kind TEXT,name TEXT,instant INTEGER NOT NULL,PRIMARY KEY(project_id,kind,name));
CREATE TABLE IF NOT EXISTS history_ticks(
 project_id TEXT NOT NULL,seq INTEGER NOT NULL,branch TEXT NOT NULL,head TEXT NOT NULL,
 recorded_at_ms INTEGER NOT NULL,kind TEXT NOT NULL,message TEXT NOT NULL,actor TEXT NOT NULL,
 PRIMARY KEY(project_id,seq)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS h_tick_branch ON history_ticks(project_id,branch,seq);
CREATE INDEX IF NOT EXISTS h_tick_time ON history_ticks(project_id,recorded_at_ms,seq);
CREATE TABLE IF NOT EXISTS history_branches(
 project_id TEXT NOT NULL,name TEXT NOT NULL,head TEXT NOT NULL,origin TEXT,baseline INTEGER,created_seq INTEGER NOT NULL,
 PRIMARY KEY(project_id,name)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS history_revisions(
 project_id TEXT NOT NULL,head TEXT NOT NULL,parent TEXT,other_parent TEXT,body TEXT NOT NULL,seq INTEGER NOT NULL,
 PRIMARY KEY(project_id,head)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS history_commits(
 project_id TEXT NOT NULL,name TEXT NOT NULL,cursor TEXT NOT NULL,head TEXT NOT NULL,message TEXT NOT NULL,actor TEXT NOT NULL,created_seq INTEGER NOT NULL,
 PRIMARY KEY(project_id,name)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS missing_assets(
 project_id TEXT NOT NULL,box_id TEXT NOT NULL,display_name TEXT NOT NULL,media_type TEXT NOT NULL,
 sha256 TEXT NOT NULL,byte_size INTEGER NOT NULL,PRIMARY KEY(project_id,box_id,display_name)) WITHOUT ROWID;
CREATE TRIGGER IF NOT EXISTS supply_missing_asset AFTER INSERT ON asset_drafts WHEN NEW.op='upsert'
 BEGIN DELETE FROM missing_assets WHERE box_id=NEW.box_id AND display_name=NEW.display_name AND sha256=NEW.sha256 AND byte_size=NEW.byte_size; END;
CREATE TRIGGER IF NOT EXISTS replace_missing_asset AFTER UPDATE ON asset_drafts WHEN NEW.op='upsert'
 BEGIN DELETE FROM missing_assets WHERE box_id=NEW.box_id AND display_name=NEW.display_name AND sha256=NEW.sha256 AND byte_size=NEW.byte_size; END;
CREATE TRIGGER IF NOT EXISTS remove_missing_assets AFTER UPDATE OF deleted_at ON boxes WHEN NEW.deleted_at IS NOT NULL
 BEGIN DELETE FROM missing_assets WHERE box_id=NEW.id AND project_id=NEW.project_id; END;
CREATE TABLE IF NOT EXISTS portable_keys(project_id TEXT,box_id TEXT,name TEXT COLLATE NOCASE,PRIMARY KEY(project_id,box_id),UNIQUE(project_id,name));
CREATE TABLE IF NOT EXISTS history_assets(
 project_id TEXT NOT NULL,sha256 TEXT NOT NULL,rel_path TEXT NOT NULL,byte_size INTEGER NOT NULL,
 PRIMARY KEY(project_id,sha256)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS history_pending(
 project_id TEXT NOT NULL,kind TEXT NOT NULL,id TEXT NOT NULL,body TEXT,authored INTEGER NOT NULL,
 PRIMARY KEY(project_id,kind,id)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS history_rows(
 project_id TEXT NOT NULL,kind TEXT NOT NULL,id TEXT NOT NULL,seq INTEGER NOT NULL,body TEXT,
 PRIMARY KEY(project_id,kind,id,seq)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS h_recent_rows ON history_rows(project_id,kind,seq DESC);
CREATE TABLE IF NOT EXISTS history_receipts(
 project_id TEXT NOT NULL,actor TEXT NOT NULL,key TEXT NOT NULL,signature TEXT NOT NULL,reply TEXT NOT NULL,
 PRIMARY KEY(project_id,actor,key)) WITHOUT ROWID;
"#;
fn invalid(s: impl Into<String>) -> CoreError {
    CoreError::Validation(s.into())
}
fn conflict(s: impl Into<String>) -> CoreError {
    CoreError::Conflict(s.into())
}
fn missing(s: impl Into<String>) -> CoreError {
    CoreError::NotFound(s.into())
}

pub fn init(c: &Connection) -> rusqlite::Result<()> {
    let own = c.is_autocommit();
    if own {
        c.execute_batch("BEGIN IMMEDIATE")?
    }
    c.execute_batch(SCHEMA)?;
    // Never snapshot credentials, capability tokens, unsaved drafts or chat content.
    for (table,pid,key,fields,changes_definition) in [
  ("projects","$.id","$.id","id name slug graph_rev created_at archived_at",false),
  ("boxes","$.project_id","$.id","id current_generation_id last_success_generation_id current_config_id config_rev fence deleted_at",true),
  ("missing_assets","$.project_id","json_array($.box_id,$.display_name)","box_id display_name media_type sha256 byte_size",false),
  ("asset_drafts","(SELECT project_id FROM boxes WHERE id=$.box_id)","json_array($.box_id,$.display_name)","id box_id display_name op media_type byte_size sha256",true),
  ("edges","$.project_id","$.id","id",true),
  ("views","$.project_id","$.id","id revision",true),
  ("briefs","$.project_id","$.project_id","project_id",true),
  ("capabilities","$.project_id","$.id","id box_id kind slots_json revoked_at expires_at use_count max_uses created_at",false),
  ("slot_versions","$.project_id","$.slot","slot version",false),
  ("project_state","$.project_id","$.project_id","project_id paused",false),
  ("executions","$.project_id","$.id","id box_id trigger_id config_version_id state trace_id causation_id queued_at started_at finished_at error_code error_detail",false),
  ("attempts","(SELECT project_id FROM executions WHERE id=$.execution_id)","$.id","id execution_id attempt_no state started_at finished_at duration_us error_code error_detail",false),
  ("execution_inputs","(SELECT project_id FROM executions WHERE id=$.execution_id)","json_array($.execution_id,$.edge_id,$.file_id)","execution_id edge_id file_id source_generation_id edge_alias ordinal",false),
  ("triggers","$.project_id","$.id","id box_id cause edge_id source_generation_id state trace_id causation_id created_at",false),
  ("outbox","$.project_id","$.id","id source_generation_id dest_box_id edge_id state attempts created_at",false),
  ("generations","$.project_id","$.id","id box_id execution_id gen_seq file_count total_bytes lifecycle created_at",false),
  ("timer_schedules","(SELECT project_id FROM boxes WHERE id=$.box_id)","$.box_id","box_id schedule_version interval_ms next_due_ms enabled",false),
  ("review_decisions","(SELECT project_id FROM executions WHERE id=$.execution_id)","$.execution_id","execution_id slot version actor decision comment decided_at",false),
  ("slot_receipts","$.project_id","json_array($.slot,$.version)","slot version box_id execution_id created_at",false),
  ("match_buckets","(SELECT project_id FROM boxes WHERE id=$.box_id)","$.id","id box_id match_key deadline state trigger_owner timeout",false),
  ("exceptions","(SELECT project_id FROM boxes WHERE id=$.box_id)","json_array($.box_id,$.version,$.instant)","box_id version instant",false),
  ("external_effects","$.project_id","$.id","id execution_id attempt_id config_id kind state dispatched_at resolved_at",false),
  ("events","$.project_id","$.seq","seq event_type actor_user_id box_id execution_id",false)
 ]{
  if !exists(c,table)?{continue}
  let pairs=fields.split_whitespace().map(|k|format!("'{k}',$.{k}")).collect::<Vec<_>>().join(",");
  let body=format!("json_object({pairs})");
  let stage=format!("INSERT INTO history_pending(project_id,kind,id,body,authored) ");
  // Snapshot pre-upgrade runtime rows only at the migration cursor.
  if table!="events" {
   let seed=format!("{stage} SELECT {pid},'{table}',{key},{body},1 FROM {table} t WHERE NOT EXISTS(SELECT 1 FROM history_branches h WHERE h.project_id={pid} AND h.name='main') ON CONFLICT DO NOTHING;").replace("$.","t.");
   // Skip the baseline scan on subsequent launches.
   if c.query_row("SELECT EXISTS(SELECT 1 FROM projects p WHERE NOT EXISTS(SELECT 1 FROM history_branches h WHERE h.project_id=p.id AND h.name='main'))",[],|r| r.get::<_,bool>(0))?{ c.execute_batch(&seed)?; }
  }
  for op in ["insert","update","delete"] {
   let record=if op=="delete"{"NULL"}else{&body};
   let prefix=if op=="delete"{"OLD."}else{"NEW."};
   let authored=if table=="boxes"&&op=="update" {
    "(NEW.deleted_at IS NOT OLD.deleted_at OR NEW.current_config_id!=OLD.current_config_id OR NEW.name!=OLD.name OR NEW.pos_x!=OLD.pos_x OR NEW.pos_y!=OLD.pos_y OR NEW.enabled!=OLD.enabled OR NEW.fan_in_policy!=OLD.fan_in_policy)"
   } else if changes_definition{"1"}else{"0"};
   let sql=format!("DROP TRIGGER IF EXISTS hist_{table}_{op}; CREATE TRIGGER hist_{table}_{op} AFTER {op} ON {table} WHEN {pid} IS NOT NULL BEGIN
    {stage}VALUES({pid},'{table}',{key},{record},{authored})
    ON CONFLICT(project_id,kind,id) DO UPDATE SET body=excluded.body,authored=max(authored,excluded.authored); END;").replace("$.",prefix);
   c.execute_batch(&sql)?;
  }
 }
    flush(c).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    if own {
        c.execute_batch("COMMIT")?
    }
    Ok(())
}
fn exists(c: &Connection, t: &str) -> rusqlite::Result<bool> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)",
        [t],
        |r| r.get(0),
    )
}
pub fn remember_asset(
    c: &Connection,
    p: &str,
    hash: &str,
    path: &str,
    size: i64,
) -> CoreResult<()> {
    c.execute(
        "INSERT OR IGNORE INTO history_assets VALUES(?,?,?,?)",
        params![p, hash, path, size],
    )?;
    c.execute(
        "INSERT OR IGNORE INTO asset_evidence VALUES (?,?)",
        params![path, hash],
    )?;
    Ok(())
}
pub fn asset_path(c: &Connection, p: &str, hash: &str) -> CoreResult<(String, i64)> {
    c.query_row(
        "SELECT rel_path,byte_size FROM history_assets WHERE project_id=? AND sha256=?",
        params![p, hash],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()?
    .ok_or_else(|| missing("unavailable authored bytes"))
}
pub fn checkout(c: &Connection, p: &str, at: Option<&str>) -> CoreResult<Value> {
    let (b, n, _) = resolve(c, p, at)?;
    let h = head_at(c, p, &b, n)?;
    Ok(
        json!({"project_id":p,"branch":b,"cursor":format!("{b}@{n}"),"head":h,"document":load(c,p,&h)?}),
    )
}
fn document(c: &Connection, p: &str) -> CoreResult<Value> {
    let mut doc =
        json!({"boxes":{},"edges":{},"views":{},"assets":{},"brief":"","tests":[],"items":[]});
    for b in q::list_boxes(c, p)? {
        let mut v = json!(b);
        for k in [
            "current_generation_id",
            "last_success_generation_id",
            "config_rev",
            "current_config_id",
            "fence",
            "deleted_at",
        ] {
            v.as_object_mut().unwrap().remove(k);
        }
        if b.app_id == "asset_table" {
            if let Some(g) = &b.last_success_generation_id {
                let table = b.config["table_filename"].as_str().unwrap_or("table.json");
                for f in q::list_generation_files(c, g)? {
                    if f.display_name == table {
                        continue;
                    }
                    remember_asset(c, p, &f.sha256, &f.rel_path, f.byte_size)?;
                    doc["assets"][&b.id][&f.display_name] = json!({"sha256":f.sha256,"byte_size":f.byte_size,"media_type":f.media_type});
                }
            }
            for f in q::list_asset_drafts(c, &b.id)? {
                if f.op == "delete" {
                    if let Some(map) = doc["assets"].get_mut(&b.id).and_then(Value::as_object_mut) {
                        map.remove(&f.display_name);
                    }
                } else {
                    remember_asset(c, p, &f.sha256, &f.rel_path, f.byte_size)?;
                    doc["assets"][&b.id][&f.display_name] = json!({"sha256":f.sha256,"byte_size":f.byte_size,"media_type":f.media_type});
                }
            }
        }
        doc["boxes"][&b.id] = v;
    }
    for e in q::list_edges(c, p)? {
        doc["edges"][&e.id] = json!(e);
    }
    if exists(c, "views")? {
        let mut stmt =
            c.prepare("SELECT id,name,definition FROM views WHERE project_id=? ORDER BY id")?;
        let mut rows = stmt.query([p])?;
        while let Some(r) = rows.next()? {
            let id: String = r.get(0)?;
            doc["views"][&id] = json!({"name":r.get::<_,String>(1)?,"definition":serde_json::from_str::<Value>(&r.get::<_,String>(2)?)?});
        }
    }
    if let Some((brief, tests, items)) = c
        .query_row(
            "SELECT markdown,tests,items FROM briefs WHERE project_id=?",
            [p],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?
    {
        doc["brief"] = json!(brief);
        doc["tests"] = serde_json::from_str(&tests)?;
        doc["items"] = serde_json::from_str(&items)?;
    }
    Ok(doc)
}
fn head(c: &Connection, p: &str, b: &str) -> CoreResult<String> {
    c.query_row(
        "SELECT head FROM history_branches WHERE project_id=? AND name=?",
        params![p, b],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| missing(format!("branch '{b}'")))
}
fn next(c: &Connection, p: &str) -> CoreResult<(i64, i64)> {
    let last=c.prepare_cached("SELECT seq,recorded_at_ms FROM history_ticks WHERE project_id=? ORDER BY seq DESC LIMIT 1")?.query_row([p],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).optional()?.unwrap_or_default();
    Ok((last.0 + 1, last.1.max(now_ms())))
}
fn load(c: &Connection, p: &str, h: &str) -> CoreResult<Value> {
    let body: String = c
        .query_row(
            "SELECT body FROM history_revisions WHERE project_id=? AND head=?",
            params![p, h],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| missing("revision"))?;
    Ok(serde_json::from_str(&body)?)
}
fn tick(
    c: &Connection,
    p: &str,
    b: &str,
    h: &str,
    kind: &str,
    message: &str,
    actor: &str,
    n: i64,
    ms: i64,
) -> CoreResult<Value> {
    c.prepare_cached("INSERT INTO history_ticks VALUES(?,?,?,?,?,?,?,?)")?
        .execute(params![p, n, b, h, ms, kind, message, actor])?;
    Ok(json!({"head":h,"cursor":format!("{b}@{n}"),"branch":b,"seq":n,"recorded_at_ms":ms}))
}
fn write_rev(
    c: &Connection,
    p: &str,
    b: &str,
    body: &Value,
    other: Option<&str>,
    seq: i64,
) -> CoreResult<String> {
    let existing = c
        .prepare_cached("SELECT box_id,name FROM portable_keys WHERE project_id=?")?
        .query_map([p], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<Result<HashMap<_, _>, _>>()?;
    let mut used: HashSet<_> = existing.values().map(|v| v.to_lowercase()).collect();
    for (id, b) in values(&body["boxes"]) {
        if !existing.contains_key(id) {
            let mut name = crate::engine::dag::slugify_alias(b["name"].as_str().unwrap_or(id));
            name.truncate(90);
            let k = crate::engine::dag::unique_edge_alias(&name, &used);
            c.execute("INSERT INTO portable_keys VALUES(?,?,?)", params![p, id, k])?;
            used.insert(k);
        }
    }
    let id = new_ulid();
    let parent = c
        .query_row(
            "SELECT head FROM history_branches WHERE project_id=? AND name=?",
            params![p, b],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    c.execute(
        "INSERT INTO history_revisions VALUES(?,?,?,?,?,?)",
        params![p, id, parent, other, body.to_string(), seq],
    )?;
    c.execute("INSERT INTO history_branches(project_id,name,head,created_seq) VALUES(?,?,?,?) ON CONFLICT(project_id,name) DO UPDATE SET head=excluded.head",params![p,b,id,seq])?;
    Ok(id)
}
fn drain(c: &Connection, p: &str, n: i64) -> CoreResult<()> {
    c.prepare_cached("INSERT INTO history_rows SELECT project_id,kind,id,?,body FROM history_pending WHERE project_id=? AND kind NOT IN ('edges','briefs','events')")?.execute(params![n,p])?;
    c.prepare_cached("DELETE FROM history_pending WHERE project_id=?")?
        .execute([p])?;
    Ok(())
}
pub fn flush(c: &Connection) -> CoreResult<()> {
    let groups=c.prepare_cached("SELECT d.project_id,max(d.authored),max(kind) FROM history_pending d GROUP BY d.project_id")?
   .query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,bool>(1)?,r.get::<_,String>(2)?)))?
   .collect::<Result<Vec<_>,_>>()?;
    for (p, authored, mut kind) in groups {
        let prev = c
            .prepare_cached("SELECT head FROM history_branches WHERE project_id=? AND name='main'")?
            .query_row([&p], |r| r.get::<_, String>(0))
            .optional()?;
        if prev.is_none()
            && !c.query_row(
                "SELECT EXISTS(SELECT 1 FROM projects WHERE id=?)",
                [&p],
                |r| r.get::<_, bool>(0),
            )?
        {
            c.execute("DELETE FROM history_pending WHERE project_id=?", [&p])?;
            continue;
        }
        let (n, ms) = next(c, &p)?;
        let mut actor = "engine".to_owned();
        if let Some((event,who))=c.prepare_cached("SELECT json_extract(body,'$.event_type'),json_extract(body,'$.actor_user_id') FROM history_pending WHERE project_id=? AND kind='events' AND body IS NOT NULL ORDER BY CAST(id AS INTEGER) DESC LIMIT 1")?.query_row([&p],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?))).optional()?{kind=event;actor=who.unwrap_or(actor);}
        let h = match prev {
            Some(h) if !authored => h,
            prior => {
                if prior.is_none() {
                    kind = "baseline".into()
                } else if actor == "engine" {
                    kind = "edit".into()
                }
                let doc = document(c, &p)?;
                match prior {
                    Some(h) if load(c, &p, &h)? == doc => h,
                    _ => write_rev(c, &p, "main", &doc, None, n)?,
                }
            }
        };
        tick(c, &p, "main", &h, &kind, "", &actor, n, ms)?;
        drain(c, &p, n)?;
    }
    Ok(())
}

/// Resolve exactly once; a branch is a definition head, not an execution namespace.
pub fn resolve(c: &Connection, p: &str, at: Option<&str>) -> CoreResult<(String, i64, i64)> {
    let current = at.unwrap_or("main");
    let expanded = current
        .strip_prefix("b1.")
        .filter(|n| n.parse::<u64>().is_ok())
        .map(|n| format!("main@{n}"));
    let a = expanded.as_deref().unwrap_or(current);
    let target = c
        .query_row(
            "SELECT cursor FROM history_commits WHERE project_id=? AND name=?",
            params![p, a],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .unwrap_or_else(|| a.into());
    let (b, max) = if let Some((name, seq)) = target.rsplit_once('@') {
        (
            name,
            seq.parse()
                .map_err(|_| invalid("expected branch@sequence"))?,
        )
    } else if let Ok(t) = chrono::DateTime::parse_from_rfc3339(&target) {
        ("main",c.query_row("SELECT seq FROM history_ticks WHERE project_id=? AND recorded_at_ms<=? ORDER BY recorded_at_ms DESC,seq DESC LIMIT 1",params![p,t.timestamp_millis()],|r|r.get(0)).optional()?.ok_or_else(||missing("timestamp before project creation"))?)
    } else if let Ok(seq) = target.parse::<i64>() {
        ("main", seq)
    } else {
        (target.as_str(), i64::MAX)
    };
    let (seq,ms)=c.query_row("SELECT seq,recorded_at_ms FROM history_ticks WHERE project_id=? AND seq<=? ORDER BY seq DESC LIMIT 1",params![p,max],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).optional()?.ok_or_else(||missing("cursor"))?;
    if max != i64::MAX && max != seq {
        return Err(missing("future cursor"));
    }
    if !c.query_row("SELECT EXISTS(SELECT 1 FROM history_branches WHERE project_id=? AND name=? AND created_seq<=?)",params![p,b,seq],|r|r.get::<_,bool>(0))?{return Err(missing("branch not present at cursor"))}
    Ok((b.into(), seq, ms))
}
fn head_at(c: &Connection, p: &str, b: &str, seq: i64) -> CoreResult<String> {
    c.query_row("SELECT head FROM history_ticks WHERE project_id=? AND branch=? AND seq<=? ORDER BY seq DESC LIMIT 1",params![p,b,seq],|r|r.get(0)).optional()?.ok_or_else(||missing("branch head"))
}
fn baseline(c: &Connection, p: &str, b: &str, n: i64) -> CoreResult<i64> {
    Ok(c.query_row(
        "SELECT COALESCE(baseline,?3) FROM history_branches WHERE project_id=?1 AND name=?2",
        params![p, b, n],
        |r| r.get(0),
    )?)
}
fn versions(c: &Connection, p: &str, n: i64, k: &str) -> CoreResult<HashMap<String, Value>> {
    // Dense immutable histories are queried separately, bounded by a page.
    let mut st=c.prepare_cached("SELECT id,body,max(seq) FROM history_rows WHERE project_id=? AND kind=? AND seq<=? GROUP BY id HAVING body IS NOT NULL")?;
    let mut rows = st.query(params![p, k, n])?;
    let mut out = HashMap::new();
    while let Some(r) = rows.next()? {
        out.insert(r.get(0)?, serde_json::from_str(&r.get::<_, String>(1)?)?);
    }
    Ok(out)
}
fn recent(c: &Connection, p: &str, n: i64, k: &str, limit: i64) -> CoreResult<Vec<Value>> {
    let mut st=c.prepare_cached("SELECT body FROM history_rows r WHERE project_id=?1 AND kind=?2 AND seq<=?3 AND body IS NOT NULL AND NOT EXISTS(SELECT 1 FROM history_rows ns WHERE ns.project_id=?1 AND ns.kind=?2 AND ns.id=r.id AND ns.seq>r.seq AND ns.seq<=?3) ORDER BY seq DESC LIMIT ?4")?;
    let mut rows = st.query(params![p, k, n, limit])?;
    let mut out = vec![];
    while let Some(r) = rows.next()? {
        out.push(serde_json::from_str(&r.get::<_, String>(0)?)?);
    }
    Ok(out)
}
fn values(v: &Value) -> impl Iterator<Item = (&String, &Value)> {
    v.as_object().into_iter().flat_map(|m| m.iter())
}

pub fn graph(c: &Connection, p: &str, at: Option<&str>) -> CoreResult<Value> {
    let (b, n, ms) = resolve(c, p, at)?;
    let h = head_at(c, p, &b, n)?;
    let doc = load(c, p, &h)?;
    let base = baseline(c, p, &b, n)?;
    let runtime = versions(c, p, base, "boxes")?;
    let vr = versions(c, p, base, "views")?;
    let mut boxes = vec![];
    for (key, data) in values(&doc["boxes"]) {
        let mut v = data.clone();
        if let Some(saved) = runtime.get(key) {
            v.as_object_mut()
                .unwrap()
                .extend(saved.as_object().unwrap().clone());
        } else {
            v["config_rev"] = json!(1);
            v["current_generation_id"] = Value::Null;
            v["last_success_generation_id"] = Value::Null;
        }
        if b != "main" {
            v["captured_at_fork"] = json!(true);
        }
        boxes.push(v);
    }
    let views:Vec<_>=values(&doc["views"]).map(|(k,obj)|json!({"id":k,"name":obj["name"],"definition":obj["definition"],"revision":vr.get(k).and_then(|r|r["revision"].as_i64()).unwrap_or(1)})).collect();
    let mut edges: Vec<_> = values(&doc["edges"]).map(|(_, x)| x).collect();
    edges.sort_by_key(|e| e["ordinal"].as_i64());
    let mut slots = vec![];
    for mut cap in versions(c, p, base, "capabilities")?.into_values() {
        if cap["revoked_at"].is_null() && cap["kind"] != "public_form" {
            cap["slots"] = serde_json::from_str(cap["slots_json"].as_str().unwrap_or("{}"))?;
            cap.as_object_mut().unwrap().remove("slots_json");
            slots.push(cap);
        }
    }
    slots.sort_by_key(|s| s["id"].to_string());
    let paused = b != "main"
        || versions(c, p, base, "project_state")?
            .get(p)
            .is_some_and(|r| r["paused"] == 1);
    let project = versions(c, p, base, "projects")?.remove(p);
    let executions = recent(c, p, base, "executions", 256)?;
    Ok(
        json!({"project":project,"branch":b,"head":h,"cursor":format!("{b}@{n}"),"seq":n,"recorded_at_ms":ms,"evidence_seq":base,"boxes":boxes,"edges":edges,"views":views,"brief":doc["brief"],"tests":doc["tests"],"items":doc["items"],"slots":slots,"missing_assets":versions(c,p,base,"missing_assets")?,"assets":doc["assets"],"paused":paused,"executions":executions,"slot_versions":versions(c,p,base,"slot_versions")?}),
    )
}

pub fn evidence(
    c: &Connection,
    p: &str,
    at: Option<&str>,
    kind: &str,
    id: &str,
) -> CoreResult<Value> {
    let (b, n, _) = resolve(c, p, at)?;
    let base = baseline(c, p, &b, n)?;
    let body:Option<String>=c.query_row("SELECT body FROM history_rows WHERE project_id=? AND kind=? AND id=? AND seq<=? ORDER BY seq DESC LIMIT 1",params![p,kind,id,base],|r|r.get(0)).optional()?.flatten();
    Ok(
        json!({"cursor":format!("{b}@{n}"),"record":serde_json::from_str::<Value>(&body.ok_or_else(||missing("no record at cursor"))?)?}),
    )
}

pub fn history(c: &Connection, p: &str, before: i64, limit: i64) -> CoreResult<Value> {
    let mut rows=c.prepare("SELECT seq,branch,head,recorded_at_ms,kind,message,actor FROM history_ticks WHERE project_id=? AND seq<? ORDER BY seq DESC LIMIT ?")?;
    let events=rows.query_map(params![p,before,limit.clamp(1,1000)],|r|{
  let (seq,b)=(r.get::<_,i64>(0)?,r.get::<_,String>(1)?);
  Ok(json!({"seq":seq,"branch":b,"cursor":format!("{b}@{seq}"),"head":r.get::<_,String>(2)?,"recorded_at_ms":r.get::<_,i64>(3)?,"kind":r.get::<_,String>(4)?,"message":r.get::<_,String>(5)?,"actor":r.get::<_,String>(6)?}))
 })?.collect::<Result<Vec<_>,_>>()?;
    let branches=c.prepare("SELECT name,head,origin,created_seq FROM history_branches WHERE project_id=? ORDER BY created_seq")?.query_map([p],|r|Ok(json!({"name":r.get::<_,String>(0)?,"head":r.get::<_,String>(1)?,"origin":r.get::<_,Option<String>>(2)?,"created_seq":r.get::<_,i64>(3)?})))?.collect::<Result<Vec<_>,_>>()?;
    let commits=c.prepare("SELECT name,head,cursor,message,actor FROM history_commits WHERE project_id=? ORDER BY created_seq DESC")?.query_map([p],|r|Ok(json!({"name":r.get::<_,String>(0)?,"head":r.get::<_,String>(1)?,"cursor":r.get::<_,String>(2)?,"message":r.get::<_,String>(3)?,"actor":r.get::<_,String>(4)?})))?.collect::<Result<Vec<_>,_>>()?;
    let created: i64 = c.query_row(
        "SELECT recorded_at_ms FROM history_ticks WHERE project_id=? ORDER BY seq LIMIT 1",
        [p],
        |r| r.get(0),
    )?;
    Ok(
        json!({"history":events,"branches":branches,"commits":commits,"created_at_ms":created,"now_ms":now_ms()}),
    )
}
fn key(s: &str) -> CoreResult<()> {
    if s.is_empty()
        || s.len() > 120
        || !s
            .bytes()
            .all(|x| x.is_ascii_alphanumeric() || b"._-".contains(&x))
        || s.starts_with('.')
        || s.ends_with('.')
        || s == "__proto__"
        || s == "constructor"
        || s == "prototype"
    {
        return Err(invalid("invalid object key"));
    }
    Ok(())
}
fn check_name(c: &Connection, p: &str, name: &str) -> CoreResult<()> {
    key(name)?;
    if name.parse::<i64>().is_ok()||c.query_row("SELECT EXISTS(SELECT 1 FROM history_branches WHERE project_id=?1 AND name=?2 UNION ALL SELECT 1 FROM history_commits WHERE project_id=?1 AND name=?2)",params![p,name],|r|r.get::<_,bool>(0))? {return Err(conflict("reserved or duplicate history name"))}
    Ok(())
}
pub fn branch(
    c: &Connection,
    p: &str,
    name: &str,
    at: Option<&str>,
    actor: &str,
) -> CoreResult<Value> {
    check_name(c, p, name)?;
    let (b, n, _) = resolve(c, p, at)?;
    let h = head_at(c, p, &b, n)?;
    let (i, ms) = next(c, p)?;
    let origin = format!("{b}@{n}");
    c.execute(
        "INSERT INTO history_branches VALUES(?,?,?,?,?,?)",
        params![p, name, h, origin, baseline(c, p, &b, n)?, i],
    )?;
    let mut data = tick(c, p, name, &h, "branch", &origin, actor, i, ms)?;
    data["origin"] = json!(origin);
    data["name"] = json!(name);
    Ok(data)
}
pub fn commit(
    c: &Connection,
    p: &str,
    name: &str,
    message: &str,
    at: Option<&str>,
    actor: &str,
) -> CoreResult<Value> {
    check_name(c, p, name)?;
    let (b, n, _) = resolve(c, p, at)?;
    let h = head_at(c, p, &b, n)?;
    let (i, ms) = next(c, p)?;
    let origin = format!("{b}@{n}");
    c.execute(
        "INSERT INTO history_commits VALUES(?,?,?,?,?,?,?)",
        params![p, name, origin, h, message, actor, i],
    )?;
    let mut data = tick(c, p, &b, &head(c, p, &b)?, "commit", message, actor, i, ms)?;
    data["name"] = json!(name);
    data["marked_cursor"] = json!(origin);
    data["marked_head"] = json!(h);
    Ok(data)
}

// Apply RFC 7396 merge patches to the portable, key-addressed document.
// Explicit null removes a field or object. Lists are atomic, ordered values.
fn patch(dst: &mut Value, src: &Value) {
    if !src.is_object() {
        *dst = src.clone();
        return;
    }
    if !dst.is_object() {
        *dst = json!({})
    }
    for (k, v) in values(src) {
        if v.is_null() {
            dst.as_object_mut().unwrap().remove(k);
        } else if dst.get(k).is_none() {
            dst[k] = v.clone()
        } else {
            patch(&mut dst[k], v)
        }
    }
}
fn inside(v: &Value, allowed: &[&str]) -> CoreResult<()> {
    if !v.is_object() {
        return Err(invalid("expected an object"));
    }
    for (k, _) in values(v) {
        if !allowed.contains(&k.as_str()) {
            return Err(invalid(format!("unsupported field {k}")));
        }
    }
    Ok(())
}
pub(crate) fn validate_import(c: &Connection, p: &str, apps: &AppRegistry) -> CoreResult<()> {
    normalize(&mut document(c, p)?, p, apps)
}
fn validate_targets(node: &Value, doc: &Value) -> CoreResult<()> {
    for (k, collection) in [("box", "boxes"), ("edge", "edges")] {
        if let Some(target) = node[k].as_str() {
            if doc[collection].get(target).is_none() {
                return Err(invalid(format!("unknown {k} reference {target}")));
            }
        }
    }
    if let Some(items) = node["items"].as_array() {
        for item in items {
            validate_targets(item, doc)?
        }
    }
    Ok(())
}
fn normalize(doc: &mut Value, p: &str, apps: &AppRegistry) -> CoreResult<()> {
    inside(
        doc,
        &[
            "boxes", "edges", "views", "brief", "tests", "items", "assets",
        ],
    )?;
    if doc["assets"].is_null() {
        doc["assets"] = json!({})
    }
    if !doc["assets"].is_object() {
        return Err(invalid("invalid assets"));
    }
    for (box_id, set) in values(&doc["assets"]) {
        if doc["boxes"][box_id]["app_id"] != "asset_table" || !set.is_object() {
            return Err(invalid("invalid asset box"));
        }
        let mut names = HashSet::new();
        for (name, file) in values(set) {
            inside(file, &["sha256", "byte_size", "media_type"])?;
            if !names.insert(name.to_lowercase())
                || crate::fs_store::sanitize_display_name(name) != *name
                || !file["byte_size"].is_u64()
                || !file["media_type"].is_string()
                || file["sha256"]
                    .as_str()
                    .is_none_or(|s| s.len() != 64 || !s.bytes().all(|v| v.is_ascii_hexdigit()))
            {
                return Err(invalid("invalid asset reference"));
            }
        }
    }
    if !doc["brief"].is_string()
        || !doc["tests"].is_array()
        || !doc["items"].is_array()
        || !doc["views"].is_object()
    {
        return Err(invalid("invalid brief, tests, items, or views"));
    }
    let mut nodes = HashMap::new();
    let mut folded = HashSet::new();
    for (id, b) in doc["boxes"]
        .as_object_mut()
        .ok_or_else(|| invalid("boxes must be keyed by id"))?
    {
        key(id)?;
        if !folded.insert(id.to_ascii_lowercase()) {
            return Err(invalid("box keys collide when case folded"));
        }
        inside(
            b,
            &[
                "id",
                "project_id",
                "name",
                "app_id",
                "app_version",
                "pos_x",
                "pos_y",
                "config",
                "enabled",
                "fan_in_policy",
            ],
        )?;
        let mut full = json!({"app_version":1,"pos_x":0.0,"pos_y":0.0,"enabled":true,"fan_in_policy":"fifo","id":id,"project_id":p,"config_rev":1,"current_config_id":"","fence":0});
        full.as_object_mut()
            .unwrap()
            .extend(b.as_object().unwrap().clone());
        let node: BoxNode =
            serde_json::from_value(full).map_err(|e| invalid(format!("box {id}: {e}")))?;
        if node.id != *id
            || node.project_id != p
            || node.name.trim().is_empty()
            || node.name.len() > 512
        {
            return Err(invalid(format!("invalid box {id}")));
        }
        let app = apps
            .get(&node.app_id)
            .ok_or_else(|| invalid(format!("unknown app {}", node.app_id)))?;
        if node.app_version != app.version() as i64 {
            return Err(invalid("unsupported app version"));
        }
        app.validate_config(&node.config)
            .map_err(|e| invalid(e.to_string()))?;
        crate::engine::validate_inputs(&node.config)?;
        nodes.insert(id.clone(), app.ports());
        *b = json!(node);
        for k in [
            "current_generation_id",
            "last_success_generation_id",
            "config_rev",
            "current_config_id",
            "fence",
            "deleted_at",
        ] {
            b.as_object_mut().unwrap().remove(k);
        }
    }
    let mut edges = vec![];
    let mut aliases = HashSet::new();
    for (id, v) in doc["edges"]
        .as_object_mut()
        .ok_or_else(|| invalid("edges must be keyed by id"))?
    {
        key(id)?;
        inside(
            v,
            &[
                "id",
                "project_id",
                "source_box_id",
                "dest_box_id",
                "source_port",
                "dest_port",
                "kind",
                "alias",
                "enabled",
                "filename_filter",
                "media_type_filter",
                "ordinal",
                "deleted_at",
            ],
        )?;
        let signal = v["kind"] == "trigger";
        let mut full = json!({"id":id,"project_id":p,"source_port":if signal{"tick"}else{"out"},"dest_port":if signal{"trigger"}else{"in"},"kind":"data","ordinal":edges.len(),"enabled":true});
        full.as_object_mut()
            .unwrap()
            .extend(v.as_object().unwrap().clone());
        let edge: Edge =
            serde_json::from_value(full).map_err(|e| invalid(format!("edge {id}: {e}")))?;
        if edge.id != *id
            || edge.project_id != p
            || edge.deleted_at.is_some()
            || edge.alias.is_empty()
        {
            return Err(invalid(format!("invalid edge {id}")));
        }
        let src = nodes
            .get(&edge.source_box_id)
            .ok_or_else(|| invalid(format!("missing source for edge {id}")))?;
        let dst = nodes
            .get(&edge.dest_box_id)
            .ok_or_else(|| invalid(format!("missing destination for edge {id}")))?;
        if !src
            .outputs
            .iter()
            .any(|port| port.name == edge.source_port && port.kind == edge.kind)
            || !dst
                .inputs
                .iter()
                .any(|port| port.name == edge.dest_port && port.kind == edge.kind)
        {
            return Err(invalid(format!("incompatible ports on edge {id}")));
        }
        if edge.kind == EdgeKind::Data
            && !aliases.insert((edge.dest_box_id.clone(), edge.alias.clone()))
        {
            return Err(invalid(format!("duplicate alias {}", edge.alias)));
        }
        crate::engine::dag::validate_no_cycle(&edges, &edge.source_box_id, &edge.dest_box_id)?;
        *v = json!(edge);
        edges.push(edge);
    }
    for (id, v) in values(&doc["views"]) {
        key(id)?;
        inside(v, &["name", "definition"])?;
        if !v["name"].is_string() {
            return Err(invalid("missing view name"));
        }
        crate::views::validate(&v["definition"])?;
        validate_targets(&v["definition"], doc)?;
    }
    Ok(())
}
fn apply_main(c: &Connection, p: &str, old: &Value, new: &Value) -> CoreResult<()> {
    let mut material = old["edges"] != new["edges"];
    // Drop vacated aliases before installing replacements, including alias swaps.
    for (id, v) in values(&old["edges"]) {
        if new["edges"][id] != *v {
            q::delete_edge(c, id)?;
        }
    }
    for (id, v) in values(&old["boxes"]) {
        if new["boxes"].get(id).is_none() {
            if q::list_box_capabilities(c, id)?
                .iter()
                .any(|cap| cap.revoked_at.is_none())
            {
                return Err(conflict("withdraw live endpoints before deleting a box"));
            }
            q::tombstone_box(c, id)?;
            material = true;
        } else if v["app_id"] != new["boxes"][id]["app_id"] {
            return Err(invalid("cannot replace an existing box's app"));
        }
    }
    for (id, v) in values(&new["boxes"]) {
        let before = &old["boxes"][id];
        if before == v {
            continue;
        }
        let mut full = v.clone();
        full["config_rev"] = json!(1);
        full["current_config_id"] = json!("");
        full["fence"] = json!(0);
        let b: BoxNode = serde_json::from_value(full)?;
        let sensitive = matches!(
            b.app_id.as_str(),
            "fetch_data" | "publish_files" | "ai_prompt" | "ai_search" | "input_form" | "timer"
        );
        let config_change = before["config"] != v["config"] || before["enabled"] != v["enabled"];
        material |= sensitive && config_change;
        let mut insert = before.is_null();
        if insert {
            if let Some((owner, app, removed)) = c
                .query_row(
                    "SELECT project_id,app_id,deleted_at FROM boxes WHERE id=?",
                    [id],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, Option<i64>>(2)?,
                        ))
                    },
                )
                .optional()?
            {
                if owner != p || app != b.app_id || removed.is_none() {
                    return Err(conflict("box id is already allocated"));
                }
                c.execute(
                    "UPDATE boxes SET deleted_at=NULL WHERE id=? AND project_id=?",
                    params![id, p],
                )?;
                insert = false;
            }
        }
        if insert {
            q::create_box_with_id(
                c,
                id.clone(),
                p,
                &b.name,
                &b.app_id,
                b.app_version,
                &b.config,
                b.pos_x,
                b.pos_y,
                b.fan_in_policy,
                b.enabled,
            )?;
        } else {
            if config_change || before.is_null() || before["fan_in_policy"] != v["fan_in_policy"] {
                q::update_box_config(
                    c,
                    id,
                    None,
                    &b.config,
                    Some(&b.name),
                    Some(b.fan_in_policy),
                    Some(b.enabled),
                )?;
            }
            c.execute(
                "UPDATE boxes SET pos_x=?,pos_y=?,name=? WHERE id=? AND project_id=?",
                params![b.pos_x, b.pos_y, b.name, id, p],
            )?;
        }
    }
    for (id, v) in values(&new["edges"]) {
        if *v == old["edges"][id] {
            continue;
        }
        let e: Edge = serde_json::from_value(v.clone())?;
        let changed=c.execute("INSERT INTO edges(id,project_id,source_box_id,source_port,dest_box_id,dest_port,alias,kind,ordinal,filename_filter,media_type_filter,enabled)
    VALUES(?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET source_box_id=excluded.source_box_id,source_port=excluded.source_port,dest_box_id=excluded.dest_box_id,dest_port=excluded.dest_port,alias=excluded.alias,kind=excluded.kind,ordinal=excluded.ordinal,filename_filter=excluded.filename_filter,media_type_filter=excluded.media_type_filter,enabled=excluded.enabled,deleted_at=NULL WHERE edges.project_id=excluded.project_id AND edges.deleted_at IS NOT NULL",
    params![id,p,e.source_box_id,e.source_port,e.dest_box_id,e.dest_port,e.alias,e.kind.as_str(),e.ordinal,e.filename_filter,e.media_type_filter,e.enabled])?;
        if changed != 1 {
            return Err(conflict("edge id is already allocated"));
        }
    }
    // Restored assets are staged for the next explicit Files & table execution.
    for id in keys(&old["assets"], &new["assets"]) {
        if new["boxes"].get(id).is_none() {
            continue;
        }
        for name in keys(&old["assets"][id], &new["assets"][id]) {
            let file = &new["assets"][id][name];
            if *file == old["assets"][id][name] {
                continue;
            }
            let hash = file["sha256"].as_str().unwrap_or("");
            let (path, size) = if file.is_null() {
                (String::new(), 0)
            } else {
                asset_path(c, p, hash)?
            };
            q::upsert_asset_draft(
                c,
                &crate::model::AssetDraft {
                    id: new_ulid(),
                    box_id: id.to_owned(),
                    display_name: name.to_owned(),
                    op: if file.is_null() { "delete" } else { "upsert" }.into(),
                    media_type: file["media_type"]
                        .as_str()
                        .unwrap_or("application/octet-stream")
                        .to_owned(),
                    byte_size: size,
                    sha256: hash.to_owned(),
                    rel_path: path,
                    meta_json: None,
                    uploaded_by: None,
                    created_at: now_ms(),
                },
            )?;
        }
    }
    for (id, _) in values(&old["views"]) {
        if new["views"].get(id).is_none() {
            c.execute(
                "DELETE FROM views WHERE project_id=? AND id=?",
                params![p, id],
            )?;
        }
    }
    for (id, v) in values(&new["views"]) {
        if *v != old["views"][id] {
            c.execute("INSERT INTO views(project_id,id,name,definition,revision) VALUES(?,?,?,?,1) ON CONFLICT(project_id,id) DO UPDATE SET name=excluded.name,definition=excluded.definition,revision=revision+1",params![p,id,v["name"].as_str(),v["definition"].to_string()])?;
        }
    }
    if ["brief", "tests", "items"].iter().any(|k| new[k] != old[k]) {
        c.execute("INSERT INTO briefs(project_id,markdown,tests,items) VALUES(?,?,?,?) ON CONFLICT(project_id) DO UPDATE SET markdown=excluded.markdown,tests=excluded.tests,items=excluded.items",params![p,new["brief"].as_str(),new["tests"].to_string(),new["items"].to_string()])?;
    }
    if material {
        c.execute("INSERT INTO project_state(project_id,paused) VALUES(?,0) ON CONFLICT(project_id) DO UPDATE SET version=version+1",[p])?;
    }
    q::bump_project_graph_rev(c, p)?;
    Ok(())
}
fn save(
    c: &Connection,
    p: &str,
    b: &str,
    old: &Value,
    new: &Value,
    kind: &str,
    actor: &str,
    other: Option<&str>,
) -> CoreResult<Value> {
    for (_, set) in values(&new["assets"]) {
        for (_, file) in values(set) {
            if asset_path(c, p, field(file, "sha256")?)?.1
                != file["byte_size"].as_i64().unwrap_or(-1)
            {
                return Err(invalid("wrong asset size"));
            }
        }
    }
    if b == "main" {
        apply_main(c, p, old, new)?;
    }
    let (n, ms) = next(c, p)?;
    let h = write_rev(c, p, b, new, other, n)?;
    if b == "main" {
        drain(c, p, n)?;
    }
    tick(c, p, b, &h, kind, "", actor, n, ms)
}
fn check(c: &Connection, p: &str, b: &str, expected: &str) -> CoreResult<Value> {
    if head(c, p, b)? != expected {
        return Err(conflict(format!("stale head for branch {b}")));
    }
    load(c, p, expected)
}
pub fn edit(
    c: &Connection,
    p: &str,
    b: &str,
    expected: &str,
    delta: &Value,
    actor: &str,
    apps: &AppRegistry,
) -> CoreResult<Value> {
    let old = check(c, p, b, expected)?;
    let mut new = old.clone();
    patch(&mut new, delta);
    normalize(&mut new, p, apps)?;
    save(c, p, b, &old, &new, "edit", actor, None)
}

fn keys<'a>(a: &'a Value, b: &'a Value) -> BTreeSet<&'a str> {
    values(a)
        .chain(values(b))
        .map(|(k, _)| k.as_str())
        .collect()
}
fn pointer(path: &str, k: &str) -> String {
    format!("{path}/{}", k.replace('~', "~0").replace('/', "~1"))
}
fn diff_at(a: &Value, b: &Value, path: &str, out: &mut Vec<Value>) {
    for k in keys(a, b) {
        if a.get(k) == b.get(k) {
            continue;
        }
        let sub = pointer(path, k);
        if a[k].is_object() && b[k].is_object() {
            diff_at(&a[k], &b[k], &sub, out)
        } else {
            let category = if sub.starts_with("/views/") || matches!(k, "pos_x" | "pos_y") {
                "presentation"
            } else if sub.starts_with("/assets/") {
                "files"
            } else if sub.starts_with("/edges/") {
                "wiring"
            } else {
                "definition"
            };
            out.push(json!({"path":sub,"category":category,"op":if a.get(k).is_none(){"add"}else if b.get(k).is_none(){"remove"}else{"change"},"before":a[k],"after":b[k]}));
        }
    }
}
fn changes(a: &Value, b: &Value) -> Vec<Value> {
    let mut out = vec![];
    diff_at(a, b, "", &mut out);
    out
}
pub fn diff(c: &Connection, p: &str, from: &str, to: &str) -> CoreResult<Value> {
    let read = |at: &str| -> CoreResult<_> {
        let (b, n, _) = resolve(c, p, Some(at))?;
        let h = head_at(c, p, &b, n)?;
        let base = baseline(c, p, &b, n)?;
        let docs = load(c, p, &h)?;
        let observed =
            json!({"boxes":versions(c,p,base,"boxes")?,"slots":versions(c,p,base,"capabilities")?});
        Ok((format!("{b}@{n}"), docs, observed))
    };
    let (x, a, obs_a) = read(from)?;
    let (y, b, obs_b) = read(to)?;
    Ok(json!({"from":x,"to":y,"changes":changes(&a,&b),"observations":changes(&obs_a,&obs_b)}))
}
/// Three-way merge. Option represents presence independently of JSON null.
fn combine(
    base: &Value,
    a: &Value,
    b: &Value,
    path: &str,
    resolutions: &Value,
    conflicts: &mut Vec<Value>,
) -> Value {
    let mut merged = json!({});
    for key in keys(a, b) {
        let (o, left, right) = (base.get(key), a.get(key), b.get(key));
        let sub = pointer(path, key);
        let use_value = if left == o {
            right
        } else if right == o || left == right {
            left
        } else if base[key].is_object() && a[key].is_object() && b[key].is_object() {
            merged[key] = combine(&base[key], &a[key], &b[key], &sub, resolutions, conflicts);
            continue;
        } else {
            match resolutions[&sub].as_str() {
                Some("ours") => left,
                Some("theirs") => right,
                _ => {
                    conflicts.push(json!({"path":sub,"base":o,"ours":left,"theirs":right,"ours_deleted":left.is_none(),"theirs_deleted":right.is_none()}));
                    left
                }
            }
        };
        if let Some(v) = use_value {
            merged[key] = v.clone()
        }
    }
    merged
}
fn ancestors(c: &Connection, p: &str, h: &str) -> CoreResult<HashSet<String>> {
    Ok(c.prepare("WITH RECURSIVE ancestors(id) AS (
 SELECT ?2 UNION SELECT parent FROM history_revisions JOIN ancestors ON head=id WHERE project_id=?1 AND parent IS NOT NULL
 UNION SELECT other_parent FROM history_revisions JOIN ancestors ON head=id WHERE project_id=?1 AND other_parent IS NOT NULL)
 SELECT id FROM ancestors")?.query_map(params![p,h],|r|r.get(0))?.collect::<Result<_,_>>()?)
}
fn common(c: &Connection, p: &str, a: &str, b: &str, explicit: Option<&str>) -> CoreResult<String> {
    let left = ancestors(c, p, a)?;
    let right = ancestors(c, p, b)?;
    let mut both = left.intersection(&right).cloned().collect::<HashSet<_>>();
    // Every parent of a common ancestor is itself a common ancestor.
    let mut st=c.prepare("SELECT head,parent,other_parent FROM history_revisions WHERE project_id=? ORDER BY seq ASC")?;
    let mut rows = st.query([p])?;
    while let Some(r) = rows.next()? {
        if both.contains(&r.get::<_, String>(0)?) {
            for i in [1, 2] {
                if let Some(parent) = r.get::<_, Option<String>>(i)? {
                    both.remove(&parent);
                }
            }
        }
    }
    if let Some(e) = explicit {
        return both.take(e).ok_or_else(|| invalid("unknown merge base"));
    }
    if both.len() != 1 {
        return Err(conflict(format!("choose a merge base from {both:?}")));
    }
    Ok(both.into_iter().next().unwrap())
}
fn field<'a>(v: &'a Value, k: &str) -> CoreResult<&'a str> {
    v[k].as_str().ok_or_else(|| invalid(format!("missing {k}")))
}
pub fn change(
    c: &Connection,
    p: &str,
    kind: &str,
    req: &Value,
    actor: &str,
    apps: &AppRegistry,
) -> CoreResult<Value> {
    let b = req["branch"].as_str().unwrap_or("main");
    let at = req["at"].as_str();
    if matches!(kind, "branches" | "commits") {
        let name = field(req, "name")?;
        let loc = crate::moment::resolve(c, p, at.or(Some(b)), req["time"].as_str())?;
        let exact = loc["cursor"].as_str();
        let mut result = if kind == "branches" {
            branch(c, p, name, exact, actor)?
        } else {
            commit(
                c,
                p,
                name,
                req["message"].as_str().unwrap_or_default(),
                exact,
                actor,
            )?
        };
        let us = chrono::DateTime::parse_from_rfc3339(loc["time"].as_str().unwrap())
            .unwrap()
            .timestamp_micros();
        c.execute(
            "INSERT INTO history_moments VALUES(?,?,?,?)",
            params![p, kind, name, us],
        )?;
        result["origin_time"] = loc["time"].clone();
        return Ok(result);
    }
    let expected = field(req, "expected_head")?;

    let old = check(c, p, b, expected)?;
    let mut conflicts = vec![];
    let mut parent = None;
    let mut base = None;
    let mut new = match kind {
        "edits" if req.get("document").is_some() => req["document"].clone(),
        "edits" => {
            let mut doc = old.clone();
            if !req["patch"].is_object() {
                return Err(invalid("expected object patch"));
            }
            patch(&mut doc, &req["patch"]);
            doc
        }
        "merges" => {
            let source = field(req, "source")?;
            if b == source {
                return Err(invalid("cannot merge branch into itself"));
            }
            let h = field(req, "source_head")?;
            let theirs = check(c, p, source, h)?;
            let ancestor = common(c, p, expected, h, req["base"].as_str())?;
            let result = combine(
                &load(c, p, &ancestor)?,
                &old,
                &theirs,
                "",
                &req["resolutions"],
                &mut conflicts,
            );
            parent = Some(h);
            base = Some(ancestor);
            result
        }
        "reverts" => {
            let (reference, n, _) = resolve(c, p, Some(field(req, "at")?))?;
            let past = load(c, p, &head_at(c, p, &reference, n)?)?;
            if let Some(ids) = req["ids"].as_array() {
                let mut d = old.clone();
                for id in ids {
                    let key = id.as_str().ok_or_else(|| invalid("expected object id"))?;
                    let mut found = false;
                    for kind in ["boxes", "edges", "views", "assets"] {
                        if let Some(v) = past[kind].get(key) {
                            d[kind][key] = v.clone();
                            found = true
                        } else if d[kind].as_object_mut().unwrap().remove(key).is_some() {
                            found = true
                        }
                    }
                    if !found {
                        return Err(missing("object"));
                    }
                }
                d
            } else {
                past
            }
        }
        _ => return Err(invalid("unknown revision operation")),
    };
    let dry = req["dry_run"].as_bool().unwrap_or(false);
    if conflicts.is_empty() {
        normalize(&mut new, p, apps)?
    }
    if dry {
        return Ok(
            json!({"dry_run":true,"base":base,"expected_head":expected,"source_head":parent,"changes":changes(&old,&new),"conflicts":conflicts}),
        );
    }
    if !conflicts.is_empty() {
        return Err(conflict("unresolved merge conflicts, preview with dry_run"));
    }
    save(
        c,
        p,
        b,
        &old,
        &new,
        match kind {
            "merges" => "merge",
            "edits" => "edit",
            _ => "revert",
        },
        actor,
        parent,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn state() -> (Connection, String) {
        let c = Connection::open_in_memory().unwrap();
        crate::db::schema::migrate(&c).unwrap();
        let p = q::create_project(&c, "River", "river", None).unwrap().id;
        flush(&c).unwrap();
        (c, p)
    }
    #[test]
    fn branches_are_snapshot_isolated_and_commit_names_survive_reopen() {
        let (c, p) = state();
        let apps = AppRegistry::new();
        let h = head(&c, &p, "main").unwrap();
        branch(&c, &p, "draft", None, "A").unwrap();
        let draft = edit(&c, &p, "draft", &h, &json!({"brief":"from A"}), "A", &apps).unwrap();
        let live = edit(&c, &p, "main", &h, &json!({"items":["from B"]}), "B", &apps).unwrap();
        assert!(edit(&c, &p, "main", &h, &json!({}), "A", &apps).is_err());
        commit(&c, &p, "before", "checkpoint", None, "B").unwrap();
        let result = change(
            &c,
            &p,
            "merges",
            &json!({"expected_head":live["head"],"source":"draft","source_head":draft["head"]}),
            "A",
            &apps,
        )
        .unwrap();
        let g = graph(&c, &p, None).unwrap();
        assert_eq!(g["brief"], "from A");
        assert_eq!(g["items"][0], "from B");
        assert_eq!(g["head"], result["head"]);
        crate::db::schema::migrate(&c).unwrap();
        assert_eq!(graph(&c, &p, Some("before")).unwrap()["brief"], "");
        assert!(graph(&c, &p, Some("draft@1")).is_err());
        change(
            &c,
            &p,
            "reverts",
            &json!({"expected_head":result["head"],"at":"before"}),
            "B",
            &apps,
        )
        .unwrap();
        assert_eq!(graph(&c, &p, None).unwrap()["brief"], "");
        assert_eq!(
            graph(&c, &p, result["cursor"].as_str()).unwrap()["brief"],
            "from A"
        );
    }
    #[test]
    fn conflicts_require_explicit_resolution() {
        let (c, p) = state();
        let apps = AppRegistry::new();
        let h = head(&c, &p, "main").unwrap();
        branch(&c, &p, "draft", None, "A").unwrap();
        let draft = edit(&c, &p, "draft", &h, &json!({"brief":"A"}), "A", &apps).unwrap();
        let live = edit(&c, &p, "main", &h, &json!({"brief":"B"}), "B", &apps).unwrap();
        let mut r = json!({"expected_head":live["head"],"source":"draft","source_head":draft["head"],"dry_run":true});
        let preview = change(&c, &p, "merges", &r, "A", &apps).unwrap();
        assert_eq!(preview["conflicts"][0]["path"], "/brief");
        r["dry_run"] = json!(false);
        assert!(change(&c, &p, "merges", &r, "A", &apps).is_err());
        assert_eq!(head(&c, &p, "main").unwrap(), live["head"]);
        r["resolutions"] = json!({"/brief":"theirs"});
        change(&c, &p, "merges", &r, "A", &apps).unwrap();
        assert_eq!(graph(&c, &p, None).unwrap()["brief"], "A");
    }
    #[test]
    fn existing_host_baseline_and_exact_runtime_pointer() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(crate::db::schema::SCHEMA_SQL).unwrap();
        let p = q::create_project(&c, "Existing", "existing", None)
            .unwrap()
            .id;
        let (b, _) = q::create_box(
            &c,
            &p,
            "Station",
            "asset_table",
            1,
            &json!({}),
            0.,
            0.,
            Default::default(),
        )
        .unwrap();
        crate::db::schema::migrate(&c).unwrap();
        c.execute("UPDATE boxes SET current_generation_id='g1', last_success_generation_id='g1' WHERE id=?",[&b.id]).unwrap();
        flush(&c).unwrap();
        c.execute(
            "UPDATE boxes SET current_generation_id=NULL WHERE id=?",
            [&b.id],
        )
        .unwrap();
        flush(&c).unwrap();
        let past = graph(&c, &p, Some("main@2")).unwrap();
        let now = graph(&c, &p, None).unwrap();
        assert_eq!(past["head"], now["head"]);
        assert_eq!(past["boxes"][0]["current_generation_id"], "g1");
        assert!(now["boxes"][0]["current_generation_id"].is_null());
        assert_eq!(now["boxes"][0]["last_success_generation_id"], "g1");
        branch(&c, &p, "repair", Some("main@2"), "A").unwrap();
        assert_eq!(
            graph(&c, &p, Some("repair")).unwrap()["boxes"][0]["current_generation_id"],
            "g1"
        );
    }
    #[test]
    fn failed_writer_never_records_partial_change() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::Database::open(dir.path(), Default::default(), 64, 500).unwrap();
        let p = db
            .write_blocking(|c| Ok(q::create_project(c, "Some", "some", None)?.id))
            .unwrap();
        let pid = p.clone();
        let failure = db.write_blocking(move |c| -> CoreResult<()> {
            q::bump_project_graph_rev(c, &pid)?;
            Err(conflict("abort"))
        });
        assert!(failure.is_err());
        db.write_blocking(|_| Ok(())).unwrap();
        let g = db.read(|c| graph(c, &p, None)).unwrap();
        assert_eq!(g["seq"], 1);
        assert_eq!(g["project"]["graph_rev"], 1);
    }
}
pub fn preview_edit(
    c: &Connection,
    p: &str,
    b: &str,
    expected: &str,
    delta: &Value,
    apps: &AppRegistry,
) -> CoreResult<()> {
    let mut new = check(c, p, b, expected)?;
    patch(&mut new, delta);
    normalize(&mut new, p, apps)
}
