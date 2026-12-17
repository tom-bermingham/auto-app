//! Per-receiver delivery state. All binding operations use the same writer as
//! source commits. Pending outbox records can be replayed in any later process.
use super::{dag, FileStore};
use crate::{
    db::queries,
    error::{CoreError, CoreResult},
    model::*,
    new_ulid,
    vault::sha256_hex,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::{collections::HashSet, io::Read};

pub fn init(c: &Connection) -> rusqlite::Result<()> {
    super::effects::init(c)?;
    c.execute_batch("
 CREATE TABLE IF NOT EXISTS delivery_plan(
    id TEXT PRIMARY KEY, config_id TEXT NOT NULL, edges_json TEXT NOT NULL,
    event_json TEXT NOT NULL, coalesce INTEGER NOT NULL, execution_id TEXT UNIQUE,
    disposition TEXT, match_key TEXT, graph_rev INTEGER NOT NULL
 );
 CREATE TABLE IF NOT EXISTS latest_slots(
    owner TEXT NOT NULL, edge_id TEXT NOT NULL, source_id TEXT NOT NULL,
    generation_id TEXT, PRIMARY KEY(owner,edge_id)
 );
 CREATE INDEX IF NOT EXISTS pending_sources ON latest_slots(source_id) WHERE generation_id IS NULL;
 CREATE INDEX IF NOT EXISTS latest_generation ON latest_slots(generation_id);
 CREATE TABLE IF NOT EXISTS match_buckets(
    id TEXT PRIMARY KEY, box_id TEXT NOT NULL, signature TEXT NOT NULL,
    match_key TEXT NOT NULL, deadline INTEGER NOT NULL, state TEXT NOT NULL,
    trigger_owner TEXT UNIQUE, timeout TEXT NOT NULL
 );
 CREATE INDEX IF NOT EXISTS match_active ON match_buckets(box_id,deadline) WHERE state='open';
 CREATE INDEX IF NOT EXISTS match_replay ON match_buckets(box_id,signature,match_key);
 CREATE TABLE IF NOT EXISTS match_slots(
    bucket TEXT NOT NULL, edge_id TEXT NOT NULL, generation_id TEXT NOT NULL,
    PRIMARY KEY(bucket,edge_id,generation_id)
 );
 CREATE INDEX IF NOT EXISTS match_generation ON match_slots(generation_id);
 CREATE TABLE IF NOT EXISTS asset_snapshots(owner TEXT PRIMARY KEY,generation_id TEXT,drafts_json TEXT NOT NULL);
 CREATE INDEX IF NOT EXISTS asset_base ON asset_snapshots(generation_id);
 CREATE TABLE IF NOT EXISTS asset_evidence(rel_path TEXT PRIMARY KEY,sha256 TEXT NOT NULL);
 DROP TRIGGER IF EXISTS keep_new_asset;
 DROP TRIGGER IF EXISTS keep_updated_asset;
 CREATE TRIGGER IF NOT EXISTS keep_new_asset AFTER INSERT ON asset_drafts
 WHEN NEW.op='upsert' AND NEW.rel_path!=''
 BEGIN
    INSERT INTO asset_evidence VALUES(NEW.rel_path,NEW.sha256) ON CONFLICT(rel_path) DO NOTHING;
 END;
 CREATE TRIGGER IF NOT EXISTS keep_updated_asset AFTER UPDATE ON asset_drafts
 WHEN NEW.op='upsert' AND NEW.rel_path!='' AND NEW.rel_path!=OLD.rel_path
 BEGIN
    INSERT INTO asset_evidence VALUES(NEW.rel_path,NEW.sha256) ON CONFLICT(rel_path) DO NOTHING;
 END;
 INSERT OR IGNORE INTO asset_evidence SELECT rel_path,sha256 FROM asset_drafts WHERE op='upsert' AND rel_path!='';
 CREATE TABLE IF NOT EXISTS run_keys(trigger_id TEXT PRIMARY KEY, fingerprint TEXT NOT NULL);
 CREATE INDEX IF NOT EXISTS queue_active ON executions(box_id) WHERE state IN ('queued','running','waiting_human','waiting_inputs');
 CREATE TRIGGER IF NOT EXISTS close_expired_match AFTER UPDATE OF state ON executions
 WHEN OLD.state='waiting_inputs' AND NEW.state IN ('cancelled','failed','expired')
 BEGIN
   UPDATE match_buckets SET state=NEW.state WHERE trigger_owner=(SELECT id FROM delivery_plan WHERE execution_id=NEW.id) AND state='open';
   DELETE FROM latest_slots WHERE owner=(SELECT id FROM delivery_plan WHERE execution_id=NEW.id);
 END;
 CREATE TRIGGER IF NOT EXISTS close_match_deleted_box AFTER UPDATE OF deleted_at ON boxes
 WHEN NEW.deleted_at IS NOT NULL
 BEGIN
   UPDATE match_buckets SET state='cancelled' WHERE box_id=NEW.id AND state='open';
 END;")
}

pub fn validate_inputs(config: &Value) -> CoreResult<()> {
    let invalid = || CoreError::Validation("invalid inputs or matching policy".into());
    if let Some(inputs) = config.get("inputs") {
        for (alias, v) in inputs.as_object().ok_or_else(invalid)? {
            if alias.trim().is_empty()
                || !v.is_object()
                || !matches!(setting(v, "trigger", "trigger"), "trigger" | "reference")
                || !matches!(setting(v, "resolution", "latest"), "latest" | "matching")
                || v.get("required").is_some_and(|b| !b.is_boolean())
                || v.get("min_files")
                    .is_some_and(|n| n.as_u64().is_none_or(|n| n > 1_000_000))
            {
                return Err(invalid());
            }
        }
    }
    if let Some(m) = config.get("matching") {
        let key = setting(m, "key", "trace_id");
        if !m.is_object()
            || key.trim().is_empty()
            || key.len() > 256
            || !matches!(
                setting(m, "duplicates", "first_wins"),
                "first_wins" | "latest_replaces" | "error"
            )
            || !matches!(setting(m, "late", "reject"), "reject" | "new_bucket")
            || !matches!(setting(m, "timeout", "expire"), "expire" | "unmatched")
            || !matches!(
                setting(m, "mode", "one_to_one"),
                "one_to_one" | "collect_until_trigger"
            )
            || m.get("ttl_ms")
                .is_some_and(|v| v.as_i64().is_none_or(|n| n < 1))
            || m.get("max_open")
                .is_some_and(|v| v.as_i64().is_none_or(|n| !(1..=100_000).contains(&n)))
        {
            return Err(invalid());
        }
    }
    Ok(())
}
fn setting<'a>(v: &'a Value, name: &str, default: &'a str) -> &'a str {
    v.get(name).map_or(default, |x| x.as_str().unwrap_or(""))
}
fn policy<'a>(cfg: &'a Value, e: &Edge) -> &'a Value {
    &cfg["inputs"][&e.alias]
}
fn matching(cfg: &Value, e: &Edge) -> bool {
    e.kind == EdgeKind::Data && policy(cfg, e)["resolution"] == "matching"
}
fn starts(cfg: &Value, e: &Edge) -> bool {
    e.kind == EdgeKind::Trigger || policy(cfg, e)["trigger"] != "reference"
}
pub(super) fn required(cfg: &Value, e: &Edge) -> bool {
    policy(cfg, e)["required"] != false
}
pub(super) fn minimum(cfg: &Value, e: &Edge) -> u64 {
    policy(cfg, e)["min_files"].as_u64().unwrap_or(0)
}
pub(super) fn check_active(c: &Connection, pid: &str) -> CoreResult<()> {
    if c.query_row(
        "SELECT EXISTS(SELECT 1 FROM project_state WHERE project_id=?1 AND paused=1)",
        [pid],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(CoreError::Conflict("project_paused".into()));
    }
    Ok(())
}

pub(super) fn snapshot_assets(c: &Connection, b: &BoxNode, owner: &str) -> CoreResult<()> {
    if b.app_id != "asset_table" {
        return Ok(());
    }
    let drafts = queries::list_asset_drafts(c, &b.id)?;
    c.execute(
        "INSERT INTO asset_snapshots(owner,generation_id,drafts_json) VALUES (?1,?2,?3)",
        params![
            owner,
            b.last_success_generation_id,
            serde_json::to_string(&drafts)?
        ],
    )?;
    for draft in drafts.into_iter().filter(|d| !d.rel_path.is_empty()) {
        c.execute(
            "INSERT OR IGNORE INTO asset_evidence VALUES (?1,?2)",
            params![draft.rel_path, draft.sha256],
        )?;
    }
    Ok(())
}
pub(super) fn assets(
    c: &Connection,
    execution: &str,
) -> CoreResult<Option<(Option<String>, Vec<AssetDraft>)>> {
    let record: Option<(Option<String>, String)> = c
        .query_row(
            "SELECT generation_id,drafts_json FROM asset_snapshots WHERE owner=?1",
            [execution],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match record {
        Some((gid, raw)) => Ok(Some((gid, serde_json::from_str(&raw)?))),
        None => Ok(None),
    }
}

/// Called once per success, including for sources that have since been rewired.
/// Missing required Latest slots bind exactly once to the first later success.
pub(super) fn offer(c: &Connection, source: &str, gid: &str) -> CoreResult<()> {
    c.execute(
        "UPDATE latest_slots SET generation_id=?1 WHERE generation_id IS NULL AND source_id=?2",
        params![gid, source],
    )?;
    Ok(())
}

/// Pin the *destination* revision, edge specs and latest inputs before the
/// writer can accept another graph edit or clear any source pointer.
pub(super) fn plan(c: &Connection, ob: &str, edge: &Edge, gid: &str) -> CoreResult<()> {
    let Some(dst) = queries::get_box(c, &edge.dest_box_id)? else {
        return Ok(());
    };
    if !dst.enabled {
        c.execute("UPDATE outbox SET state='suppressed' WHERE id=?1", [ob])?;
        return Ok(());
    }
    let edges = queries::incoming_data_edges(c, &dst.id)?;
    c.execute(
        "INSERT INTO delivery_plan(id,config_id,edges_json,event_json,coalesce,graph_rev)
   VALUES(?1,?2,?3,?4,?5,(SELECT graph_rev FROM projects WHERE id=?6))",
        params![
            ob,
            dst.current_config_id,
            serde_json::to_string(&edges)?,
            serde_json::to_string(edge)?,
            dst.fan_in_policy == FanInPolicy::Coalesce,
            dst.project_id
        ],
    )?;
    if starts(&dst.config, edge) {
        snapshot_assets(c, &dst, ob)?;
        for e in &edges {
            if matching(&dst.config, e) {
                continue;
            }
            let gen = if e.id == edge.id {
                Some(gid.to_owned())
            } else {
                queries::get_box(c, &e.source_box_id)?.and_then(|b| b.current_generation_id)
            };
            if gen.is_some() || required(&dst.config, e) {
                c.execute(
                    "INSERT INTO latest_slots VALUES (?1,?2,?3,?4)",
                    params![ob, e.id, e.source_box_id, gen],
                )?;
            }
        }
    }
    Ok(())
}

struct Plan {
    config_id: String,
    cfg: Value,
    edges: Vec<Edge>,
    event: Edge,
    coalesce: bool,
}
fn load(c: &Connection, id: &str) -> CoreResult<Option<Plan>> {
    let r: Option<(String, String, String, bool)> = c
        .query_row(
            "SELECT config_id,edges_json,event_json,coalesce FROM delivery_plan WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    if let Some((config_id, edges, event, coalesce)) = r {
        Ok(Some(Plan {
            cfg: queries::get_config_version(c, &config_id)?,
            config_id,
            edges: serde_json::from_str(&edges)?,
            event: serde_json::from_str(&event)?,
            coalesce,
        }))
    } else {
        Ok(None)
    }
}

fn unique_field(value: &Value, key: &str) -> Option<Value> {
    let key = key.strip_prefix('.').unwrap_or(key);
    let rows = value.as_array().or_else(|| value["rows"].as_array());
    if let Some(items) = rows {
        let first = items.first()?.get(key)?;
        return items
            .iter()
            .all(|v| v.get(key) == Some(first))
            .then(|| first.clone());
    }
    key.split('.')
        .try_fold(value, |v, k| v.get(k))
        .or_else(|| value["values"].get(key))
        .cloned()
}
fn key(
    c: &Connection,
    fs: &FileStore,
    cfg: &Value,
    edge: &Edge,
    gid: &str,
) -> CoreResult<Option<String>> {
    let k = setting(&cfg["matching"], "key", "trace_id");
    if k == "trace_id" {
        return Ok(c.query_row("SELECT e.trace_id FROM generations g JOIN executions e ON e.id=g.execution_id WHERE g.id=?1",[gid],|r|r.get(0)).optional()?);
    }
    if let Some(bid) = k.strip_prefix("ancestor:") {
        return Ok(c.query_row("WITH RECURSIVE ancestry(id) AS (
      SELECT execution_id FROM generations WHERE id=?1
      UNION SELECT e.causation_id FROM executions e JOIN ancestry a ON a.id=e.id WHERE e.causation_id IS NOT NULL
    ) SELECT g.id FROM generations g JOIN ancestry a ON a.id=g.execution_id WHERE g.box_id=?2",params![gid,bid],|r|r.get(0)).optional()?);
    }
    let mut value = None;
    let mut budget = 4 * 1024 * 1024;
    for f in queries::list_generation_files(c, gid)? {
        if !dag::file_matches_edge_filter(
            &f,
            edge.filename_filter.as_deref(),
            edge.media_type_filter.as_deref(),
        ) {
            continue;
        }
        let csv =
            f.display_name.to_lowercase().ends_with(".csv") || f.media_type.starts_with("text/csv");
        if !csv
            && !f.media_type.contains("json")
            && !f.display_name.to_lowercase().ends_with(".json")
        {
            continue;
        }
        if f.byte_size > budget {
            return Ok(None);
        }
        budget -= f.byte_size;
        let mut bytes = Vec::new();
        if std::fs::File::open(fs.resolve_rel(&f.rel_path))
            .and_then(|file| file.take((f.byte_size + 1) as u64).read_to_end(&mut bytes))
            .is_err()
            || sha256_hex(&bytes) != f.sha256
        {
            return Ok(None);
        }
        let item = if csv {
            crate::views::csv_rows(&bytes)
                .ok()
                .and_then(|rows| unique_field(&Value::Array(rows), k))
        } else {
            serde_json::from_slice::<Value>(&bytes)
                .ok()
                .and_then(|v| unique_field(&v, k))
        };
        if let Some(item) = item {
            if !(item.is_number() || item.as_str().is_some_and(|s| !s.trim().is_empty()))
                || value.as_ref().is_some_and(|v| v != &item)
            {
                return Ok(None);
            }
            value = Some(item);
        } else {
            return Ok(None);
        }
    }
    Ok(value.map(|v| v.to_string()).filter(|v| v.len() <= 512))
}

/// Never parse output files on the serialized writer.
pub(super) fn match_key(
    c: &Connection,
    fs: &FileStore,
    ob: &OutboxEntry,
) -> CoreResult<Option<String>> {
    let Some(p) = load(c, &ob.id)? else {
        return Ok(None);
    };
    if p.edges.iter().any(|e| matching(&p.cfg, e))
        && (matching(&p.cfg, &p.event) || starts(&p.cfg, &p.event))
    {
        key(c, fs, &p.cfg, &p.event, &ob.source_generation_id)
    } else {
        Ok(None)
    }
}

pub(super) fn manual_keys(
    c: &Connection,
    fs: &FileStore,
    bid: &str,
) -> CoreResult<Vec<(String, String, String)>> {
    let mut keys = Vec::new();
    let Some(b) = queries::get_box(c, bid)? else {
        return Ok(keys);
    };
    if b.config["inputs"].is_null() {
        return Ok(keys);
    }
    for e in queries::incoming_data_edges(c, bid)? {
        if !matching(&b.config, &e) {
            continue;
        }
        if let Some(gid) =
            queries::get_box(c, &e.source_box_id)?.and_then(|s| s.current_generation_id)
        {
            if let Some(k) = key(c, fs, &b.config, &e, &gid)? {
                keys.push((b.current_config_id.clone(), gid, k))
            }
        }
    }
    Ok(keys)
}
pub(super) fn check_key(
    b: &BoxNode,
    e: &Edge,
    gid: &str,
    keys: &[(String, String, String)],
    chosen: &mut Option<String>,
) -> CoreResult<()> {
    if matching(&b.config, e) {
        let k = keys
            .iter()
            .find(|(v, g, _)| v == &b.current_config_id && g == gid)
            .map(|(_, _, k)| k);
        if k.is_none() || (chosen.is_some() && chosen.as_ref() != k) {
            return Err(CoreError::Conflict(
                "missing or differing correlation keys".into(),
            ));
        }
        *chosen = k.cloned();
    }
    Ok(())
}

fn finish(c: &Connection, owner: &str, code: &str, now: i64) -> CoreResult<()> {
    let state = if matches!(
        code,
        "match_timeout" | "unmatched" | "wait_deadline_expired"
    ) {
        "expired"
    } else {
        "failed"
    };
    let row:Option<(String,String,String,String,String)>=c.query_row(
 "UPDATE executions SET state=?1,finished_at=?2,error_code=?3,error_detail=?3 WHERE id=(SELECT execution_id FROM delivery_plan WHERE id=?4) AND state='waiting_inputs' RETURNING id,trigger_id,project_id,box_id,trace_id",params![state,now,code,owner],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional()?;
    if let Some((eid, tid, pid, bid, trace)) = row {
        c.execute(
            "UPDATE triggers SET state=?1 WHERE id=?2",
            params![state, tid],
        )?;
        c.execute(
            "DELETE FROM file_pins WHERE holder_kind='execution' AND holder_id=?1",
            [&eid],
        )?;
        queries::append_event(
            c,
            &pid,
            Some(&bid),
            Some(&eid),
            None,
            None,
            &format!("execution.{state}"),
            Some(&trace),
            None,
            &json!({"code":code,"delivery":owner}),
        )?;
    }
    Ok(())
}

fn expire(c: &Connection, bid: &str, now: i64) -> CoreResult<()> {
    let mut stmt=c.prepare_cached("UPDATE match_buckets SET state=CASE timeout WHEN 'unmatched' THEN 'unmatched' ELSE 'expired' END WHERE box_id=?1 AND state='open' AND deadline<=?2 RETURNING id,trigger_owner,state")?;
    let rows = stmt
        .query_map(params![bid, now], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, owner, state) in rows {
        let code = if state == "unmatched" {
            "unmatched"
        } else {
            "match_timeout"
        };
        if let Some(owner) = owner {
            finish(c, &owner, code, now)?
        } else if let Some(b) = queries::get_box(c, bid)? {
            queries::append_event(
                c,
                &b.project_id,
                Some(bid),
                None,
                None,
                None,
                "match.expired",
                None,
                None,
                &json!({"code":code,"bucket":id}),
            )?;
        }
    }
    Ok(())
}

fn coalesce(c: &Connection, bid: &str, now: i64) -> CoreResult<()> {
    let mut stmt=c.prepare("UPDATE executions SET state='cancelled',finished_at=?1,error_code='coalesced'
 WHERE box_id=?2 AND state IN ('queued','waiting_inputs') AND started_at IS NULL
 AND trigger_id IN (SELECT id FROM triggers WHERE cause='upstream' AND box_id=?2)
 AND NOT EXISTS (SELECT 1 FROM delivery_plan p WHERE p.execution_id=executions.id AND p.match_key IS NOT NULL)
 RETURNING id,trigger_id,project_id,trace_id")?;
    let cancelled = stmt
        .query_map(params![now, bid], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (eid, tid, pid, trace) in cancelled {
        c.execute("UPDATE triggers SET state='cancelled' WHERE id=?1", [&tid])?;
        c.execute(
            "DELETE FROM file_pins WHERE holder_kind='execution' AND holder_id=?1",
            [&eid],
        )?;
        queries::append_event(
            c,
            &pid,
            Some(bid),
            Some(&eid),
            None,
            None,
            "trigger.coalesced",
            Some(&trace),
            None,
            &json!({"trigger_id":tid}),
        )?;
    }
    Ok(())
}

fn seal(c: &Connection, owner: &str, eid: &str, now: i64) -> CoreResult<bool> {
    let Some(p) = load(c, owner)? else {
        return Ok(false);
    };
    // The retention plan also checks slots so accepted work is protected
    // before admission. Once admitted, expose all held generations to clients
    // even while an earlier alias is still waiting.
    c.execute(
        "DELETE FROM file_pins WHERE holder_kind='execution' AND holder_id=?1",
        [eid],
    )?;
    c.execute("INSERT OR IGNORE INTO file_pins(generation_id,holder_kind,holder_id,created_at)
      SELECT generation_id,'execution',?2,?3 FROM latest_slots WHERE owner=?1 AND generation_id IS NOT NULL
      UNION ALL SELECT s.generation_id,'execution',?2,?3 FROM match_slots s JOIN match_buckets b ON b.id=s.bucket WHERE b.trigger_owner=?1",params![owner,eid,now])?;
    let mut items = Vec::new();
    for e in &p.edges {
        let gens = if matching(&p.cfg, e) {
            c.prepare_cached("SELECT s.generation_id FROM match_slots s JOIN match_buckets m ON m.id=s.bucket WHERE m.trigger_owner=?1 AND s.edge_id=?2 ORDER BY s.rowid")?
       .query_map(params![owner,e.id],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?
        } else {
            c.query_row(
                "SELECT generation_id FROM latest_slots WHERE owner=?1 AND edge_id=?2",
                params![owner, e.id],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten()
            .into_iter()
            .collect()
        };
        if gens.is_empty() && required(&p.cfg, e) {
            if queries::get_box(c, &e.source_box_id)?.is_none() {
                finish(c, owner, "source_deleted", now)?;
            } else if matching(&p.cfg, e)
                && !starts(&p.cfg, e)
                && p.cfg["matching"]["mode"] == "collect_until_trigger"
            {
                finish(c, owner, "input_empty", now)?;
            }
            return Ok(false);
        }
        let mut n = 0;
        let mut names = HashSet::new();
        for gid in gens {
            if !queries::get_generation(c, &gid)?.is_some_and(|g| g.lifecycle == "committed") {
                finish(c, owner, "input_unavailable", now)?;
                return Ok(false);
            }
            for f in queries::list_generation_files(c, &gid)? {
                if !dag::file_matches_edge_filter(
                    &f,
                    e.filename_filter.as_deref(),
                    e.media_type_filter.as_deref(),
                ) {
                    continue;
                }
                if p.cfg["mode"] == "collection" && !names.insert(f.display_name) {
                    finish(c, owner, "duplicate_filename", now)?;
                    return Ok(false);
                }
                n += 1;
                items.push((e, gid.clone(), f.id));
            }
        }
        if n < minimum(&p.cfg, e) {
            finish(c, owner, "input_empty", now)?;
            return Ok(false);
        }
    }
    for (ord, (e, gid, fid)) in items.iter().enumerate() {
        c.prepare_cached("INSERT INTO execution_inputs VALUES (?1,?2,?3,?4,?5,?6,?7)")?
            .execute(params![
                eid,
                e.id,
                e.alias,
                e.dest_port,
                gid,
                fid,
                ord as i64
            ])?;
    }
    c.execute(
        "UPDATE match_buckets SET state='sealed' WHERE trigger_owner=?1",
        [owner],
    )?;
    c.execute("DELETE FROM latest_slots WHERE owner=?1", [owner])?;
    c.execute(
        "UPDATE executions SET state='queued' WHERE id=?1 AND state='waiting_inputs'",
        [eid],
    )?;
    c.execute("UPDATE triggers SET state='queued',wait_deadline_at=NULL WHERE id=(SELECT trigger_id FROM executions WHERE id=?1)",[eid])?;
    Ok(true)
}

pub(super) fn reconsider(c: &Connection, bid: &str, now: i64) -> CoreResult<bool> {
    expire(c, bid, now)?;
    let mut stmt=c.prepare_cached("SELECT e.id,t.wait_deadline_at,p.id FROM executions e JOIN triggers t ON t.id=e.trigger_id LEFT JOIN delivery_plan p ON p.execution_id=e.id WHERE e.box_id=?1 AND e.state='waiting_inputs' ORDER BY e.rowid")?;
    let rows = stmt
        .query_map([bid], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<i64>>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut ready = false;
    for (eid, deadline, owner) in rows {
        if let Some(owner) = owner {
            if deadline.is_some_and(|d| d <= now) {
                finish(c, &owner, "wait_deadline_expired", now)?
            } else {
                ready |= seal(c, &owner, &eid, now)?;
            }
        } else {
            c.execute("UPDATE executions SET state='failed',error_code='legacy_snapshot_missing',finished_at=?1 WHERE id=?2",params![now,eid])?;
            c.execute(
                "DELETE FROM file_pins WHERE holder_kind='execution' AND holder_id=?1",
                [eid],
            )?;
        }
    }
    Ok(ready)
}

fn record(c: &Connection, ob: &OutboxEntry, code: &str, k: Option<&str>) -> CoreResult<()> {
    c.execute(
        "UPDATE delivery_plan SET disposition=?1,match_key=?2 WHERE id=?3",
        params![code, k, ob.id],
    )?;
    c.execute(
        "UPDATE outbox SET state='delivered',attempts=attempts+1 WHERE id=?1",
        [&ob.id],
    )?;
    if code != "trigger" {
        c.execute("DELETE FROM latest_slots WHERE owner=?1", [&ob.id])?;
    }
    if !matches!(code, "trigger" | "reference") {
        queries::append_event(
            c,
            &ob.project_id,
            Some(&ob.dest_box_id),
            None,
            None,
            None,
            "delivery.resolved",
            None,
            None,
            &json!({"delivery":ob.id,"source_generation":ob.source_generation_id,"code":code,"status":if code=="match_queue_full"{429}else{409}}),
        )?;
    }
    Ok(())
}

pub(super) fn deliver(
    c: &Connection,
    ob: &OutboxEntry,
    k: Option<String>,
    now: i64,
    wait_ms: i64,
    box_cap: i64,
    host_cap: i64,
) -> CoreResult<bool> {
    let bid = &ob.dest_box_id;
    if !c.query_row(
        "SELECT EXISTS (SELECT 1 FROM outbox WHERE id=?1 AND state='pending')",
        [&ob.id],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(false);
    }
    if c.query_row(
        "SELECT EXISTS (SELECT 1 FROM delivery_plan WHERE id=?1 AND disposition IS NOT NULL)",
        [&ob.id],
        |r| r.get::<_, bool>(0),
    )? {
        c.execute("UPDATE outbox SET state='delivered' WHERE id=?1", [&ob.id])?;
        return Ok(false);
    }
    check_active(c, &ob.project_id)?;
    let Some(box_node) = queries::get_box(c, bid)? else {
        c.execute("UPDATE outbox SET state='suppressed' WHERE id=?1", [&ob.id])?;
        return Ok(false);
    };
    if !box_node.enabled {
        return Ok(false);
    }
    let Some(p) = load(c, &ob.id)? else {
        record(c, ob, "legacy_snapshot_missing", None)?;
        return Ok(false);
    };
    let (parent,trace):(String,String)=c.query_row("SELECT e.id,e.trace_id FROM generations g JOIN executions e ON e.id=g.execution_id WHERE g.id=?1",[&ob.source_generation_id],|r|Ok((r.get(0)?,r.get(1)?)))?;
    let repeated:bool=c.query_row("WITH RECURSIVE chain(id) AS (SELECT ?1 UNION SELECT e.causation_id FROM executions e JOIN chain ON chain.id=e.id WHERE e.causation_id IS NOT NULL AND e.trace_id=?2)
   SELECT EXISTS(SELECT 1 FROM executions e JOIN chain ON e.id=chain.id WHERE e.box_id=?3 AND e.trace_id=?2)",params![parent,trace,bid],|r|r.get(0))?;
    if repeated {
        record(c, ob, "cycle_suppressed", None)?;
        return Ok(false);
    }
    let is_trigger = starts(&p.cfg, &p.event);
    let match_alias = matching(&p.cfg, &p.event);
    let is_group = p.edges.iter().any(|e| matching(&p.cfg, e));
    let mut deadline = ob.created_at.saturating_add(wait_ms);
    if !is_trigger && !match_alias {
        record(c, ob, "reference", None)?;
        return reconsider(c, bid, now);
    }
    if is_group && k.is_none() {
        record(c, ob, "correlation_key_missing", None)?;
        return Ok(false);
    }
    if !is_group && p.coalesce && is_trigger {
        coalesce(c, bid, now)?;
    }
    expire(c, bid, now)?;
    let mut bucket = None;
    let m = &p.cfg["matching"];
    let collect = setting(m, "mode", "one_to_one") == "collect_until_trigger";
    if let Some(ref key) = k {
        let signature = sha256_hex(&serde_json::to_vec(&(&p.config_id, &p.edges))?);
        let existing:Option<(String,String,Option<String>,i64)>=c.query_row("SELECT id,state,trigger_owner,deadline FROM match_buckets WHERE box_id=?1 AND signature=?2 AND match_key=?3 ORDER BY rowid DESC LIMIT 1",
    params![bid,signature,key],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
        let (id, owner) = match existing {
            Some((id, s, owner, d)) if s == "open" => {
                deadline = d;
                (id, owner)
            }
            Some(_) if setting(m, "late", "reject") != "new_bucket" => {
                record(c, ob, "late_arrival", Some(key))?;
                return Ok(false);
            }
            _ => {
                let cap = m["max_open"].as_i64().unwrap_or(1024);
                let count = c.query_row(
                    "SELECT COUNT(*) FROM match_buckets WHERE box_id=?1 AND state='open'",
                    [bid],
                    |r| r.get::<_, i64>(0),
                )?;
                if count >= cap {
                    record(c, ob, "match_queue_full", Some(key))?;
                    return Ok(false);
                }
                let id = new_ulid();
                let k = setting(m, "key", "trace_id");
                let default = if k == "trace_id" || k.starts_with("ancestor:") {
                    3_600_000
                } else {
                    86_400_000
                };
                deadline = ob
                    .created_at
                    .saturating_add(m["ttl_ms"].as_i64().unwrap_or(default));
                c.execute(
                    "INSERT INTO match_buckets VALUES (?1,?2,?3,?4,?5,'open',NULL,?6)",
                    params![
                        id,
                        bid,
                        signature,
                        key,
                        deadline,
                        setting(m, "timeout", "expire")
                    ],
                )?;
                (id, None)
            }
        };
        if match_alias {
            let count = c.query_row(
                "SELECT COUNT(*) FROM match_slots WHERE bucket=?1 AND edge_id=?2",
                params![id, ob.edge_id],
                |r| r.get::<_, i64>(0),
            )?;
            if count >= 1024 {
                record(c, ob, "match_queue_full", Some(key))?;
                return Ok(false);
            }
            if collect && !is_trigger && owner.is_some() {
                record(c, ob, "late_arrival", Some(key))?;
                return Ok(false);
            }
            if count > 0 && !(collect && !is_trigger) {
                match setting(m, "duplicates", "first_wins") {
                    "latest_replaces" => {
                        c.execute(
                            "DELETE FROM match_slots WHERE bucket=?1 AND edge_id=?2",
                            params![id, ob.edge_id],
                        )?;
                    }
                    "error" => {
                        c.execute("UPDATE match_buckets SET state='duplicate_correlation_key' WHERE id=?1",params![id])?;
                        if let Some(owner) = owner {
                            finish(c, &owner, "duplicate_correlation_key", now)?;
                        }
                        record(c, ob, "duplicate_correlation_key", Some(key))?;
                        return Ok(false);
                    }
                    _ => {
                        record(c, ob, "duplicate_ignored", Some(key))?;
                        return Ok(false);
                    }
                }
            }
            c.execute(
                "INSERT INTO match_slots VALUES (?1,?2,?3)",
                params![id, ob.edge_id, ob.source_generation_id],
            )?;
        }
        if !is_trigger || owner.is_some() {
            record(c, ob, "reference", Some(key))?;
            return reconsider(c, bid, now);
        }
        bucket = Some(id);
    }
    let (local,host):(i64,i64)=c.query_row("SELECT COUNT(*) FILTER (WHERE box_id=?1), COUNT(*) FROM executions WHERE state IN ('queued','running','waiting_inputs','waiting_human')",[bid],|r|Ok((r.get(0)?,r.get(1)?)))?;
    if local >= box_cap || host >= host_cap {
        return Err(CoreError::QueueFull("destination saturated".into()));
    }
    let tid = new_ulid();
    let eid = new_ulid();
    if let Some(id) = &bucket {
        c.execute(
            "UPDATE match_buckets SET trigger_owner=?1 WHERE id=?2",
            params![ob.id, id],
        )?;
    }
    c.execute("INSERT INTO triggers(id,project_id,box_id,cause,source_event_id,edge_id,source_generation_id,dedupe_key,trace_id,causation_id,state,wait_deadline_at,created_at,payload_json)
 VALUES(?1,?2,?3,'upstream',?4,?5,?6,?7,?8,?9,'waiting_inputs',?10,?11,
 CASE WHEN ?12 THEN (SELECT t.payload_json FROM executions e JOIN triggers t ON t.id=e.trigger_id WHERE e.id=?9 AND t.cause='timer') END)",
 params![tid,ob.project_id,bid,ob.source_event_id,ob.edge_id,ob.source_generation_id,ob.dedupe_key,trace,parent,deadline,now,p.event.kind==EdgeKind::Trigger])?;
    c.execute("INSERT INTO executions(id,project_id,box_id,trigger_id,config_version_id,state,trace_id,causation_id,queued_at)
 VALUES(?1,?2,?3,?4,?5,'waiting_inputs',?6,?7,?8)",params![eid,ob.project_id,bid,tid,p.config_id,trace,parent,now])?;
    c.execute(
        "UPDATE delivery_plan SET execution_id=?1 WHERE id=?2",
        params![eid, ob.id],
    )?;
    c.execute(
        "UPDATE asset_snapshots SET owner=?1 WHERE owner=?2",
        params![eid, ob.id],
    )?;
    record(c, ob, "trigger", k.as_deref())?;
    queries::append_event(
        c,
        &ob.project_id,
        Some(bid),
        Some(&eid),
        None,
        None,
        "delivery.accepted",
        Some(&trace),
        Some(&parent),
        &json!({"source_generation":ob.source_generation_id,"edge_id":ob.edge_id,"config_id":p.config_id,"match_key":k}),
    )?;
    reconsider(c, bid, now)
}

/// The multipart reader has already streamed these uploads and hashed them.
/// Validate identity and scope before adopting staging paths as evidence.
pub(super) fn pin_uploads(
    c: &Connection,
    store: &FileStore,
    bid: &str,
    payload: &Value,
) -> CoreResult<()> {
    if let Some(arr) = payload.get("uploaded_files").and_then(Value::as_array) {
        for up in arr {
            let Some(rel) = up.get("staged_rel_path").and_then(Value::as_str) else {
                continue;
            };
            let bad = || CoreError::Validation("Invalid form upload".into());
            let id = rel
                .strip_prefix(&format!("drafts/{bid}/"))
                .and_then(|n| n.strip_suffix(".part"))
                .ok_or_else(bad)?;
            crate::fs_store::validate_ulid_segment(id)?;
            let digest = up["sha256"]
                .as_str()
                .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                .ok_or_else(bad)?;
            let m = store
                .resolve_rel(rel)
                .symlink_metadata()
                .map_err(|_| bad())?;
            if !m.is_file() || up["byte_size"].as_u64() != Some(m.len()) {
                return Err(bad());
            }
            c.execute(
                "INSERT OR IGNORE INTO asset_evidence VALUES (?1,?2)",
                params![rel, digest],
            )?;
        }
    }
    Ok(())
}
