//! Administrative retention. Mark on the writer, unlink outside SQLite, then
//! retain the tombstone forever. Only a previously committed intent can be
//! completed automatically on restart.
use crate::{
    db::queries as q,
    engine::Engine,
    error::{CoreError, CoreResult},
    history, now_ms,
    vault::sha256_hex,
};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
};

type Batch = Vec<(String, String, String)>; // project, generation, path
pub(crate) fn init(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch("CREATE TABLE IF NOT EXISTS prune_intents(
   generation_id TEXT PRIMARY KEY, plan TEXT NOT NULL, actor TEXT, requested_at INTEGER NOT NULL, completed_at INTEGER);
   CREATE INDEX IF NOT EXISTS files_object_hash ON files(sha256);
   CREATE INDEX IF NOT EXISTS input_generation ON execution_inputs(source_generation_id);")
}

fn protect(c: &Connection) -> CoreResult<(BTreeSet<String>, Vec<String>)> {
    let mut pins = BTreeSet::new();
    let mut names = Vec::new();
    // A named commit retains the files it can see, as does the state at each fork.
    let mut st = c.prepare(
        "SELECT project_id,name,name FROM history_branches WHERE name<>'main'
       UNION SELECT project_id,name,cursor FROM history_commits ORDER BY 1,2,3",
    )?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let (pid, n, cursor): (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
        names.push(format!("{pid}/{n}"));
        let graph = history::graph(c, &pid, Some(&cursor))?;
        for b in graph["boxes"].as_array().into_iter().flatten() {
            for k in ["current_generation_id", "last_success_generation_id"] {
                if let Some(g) = b[k].as_str() {
                    pins.insert(g.to_owned());
                }
            }
        }
        for slot in graph["slots"].as_array().into_iter().flatten() {
            if let Some(map) = slot["slots"].as_object() {
                for v in map.values() {
                    if let Some(g) = v["generation_id"].as_str() {
                        pins.insert(g.to_owned());
                    }
                }
            }
        }
    }
    Ok((pins, names))
}

fn inspect(c: &Connection) -> CoreResult<(Value, Batch)> {
    let now = now_ms();
    let (protected, marks) = protect(c)?;
    let mut selected = Vec::new();
    let mut receipts = Vec::new();
    let mut ids = BTreeSet::new();
    let mut candidates=c.prepare("
     SELECT g.project_id,g.id,g.rel_path,g.box_id,g.created_at,g.total_bytes
     FROM generations g JOIN projects p ON p.id=g.project_id JOIN boxes b ON b.id=g.box_id
     WHERE (g.lifecycle='deleting' OR (g.lifecycle='committed' AND g.created_at < ?1-(p.retention_days*86400000)))
       AND g.id IS NOT b.current_generation_id AND g.id IS NOT b.last_success_generation_id
       AND NOT EXISTS (SELECT 1 FROM file_pins fp WHERE fp.generation_id=g.id)
       AND NOT EXISTS (SELECT 1 FROM outbox o WHERE o.source_generation_id=g.id AND o.state='pending')
       AND NOT EXISTS (SELECT 1 FROM ai_cache ac WHERE ac.generation_id=g.id AND ac.expires_at_ms>?1)
       AND NOT EXISTS (SELECT 1 FROM latest_slots l WHERE l.generation_id=g.id)
       AND NOT EXISTS (SELECT 1 FROM match_slots ms JOIN match_buckets mb ON mb.id=ms.bucket WHERE ms.generation_id=g.id AND mb.state='open')
       AND NOT EXISTS (SELECT 1 FROM asset_snapshots a WHERE a.generation_id=g.id)
       AND NOT EXISTS (SELECT 1 FROM files f JOIN asset_evidence ae ON ae.rel_path=f.rel_path WHERE f.generation_id=g.id)
       AND NOT EXISTS (SELECT 1 FROM execution_inputs i JOIN executions e ON i.execution_id=e.id WHERE i.source_generation_id=g.id AND e.state IN ('running','waiting_human','queued','waiting_inputs'))
       AND NOT EXISTS (SELECT 1 FROM slot_receipts sr JOIN slot_versions sv ON sv.project_id=sr.project_id AND sr.slot=sv.slot AND sv.version=sr.version WHERE json_extract(sr.manifest,'$.generation_id')=g.id)
       ORDER BY g.created_at,g.id")?;
    let mut rows = candidates.query([now])?;
    let mut retry=c.prepare("SELECT DISTINCT execution_id FROM execution_inputs WHERE source_generation_id=? ORDER BY 1")?;
    while let Some(r) = rows.next()? {
        let (pid, gid, rel): (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
        if protected.contains(&gid) {
            continue;
        }
        let retries = retry
            .query_map([&gid], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        receipts.push(json!({"project_id":pid,"box_id":r.get::<_,String>(3)?,"id":gid,"recorded_at":r.get::<_,i64>(4)?,"logical_bytes":r.get::<_,i64>(5)?,"affected_exact_retries":retries}));
        ids.insert(gid.clone());
        selected.push((pid, gid, rel));
        if selected.len() >= 64 {
            break;
        }
    }
    let mut objects: BTreeMap<String, (i64, bool)> = BTreeMap::new();
    let mut st=c.prepare("SELECT f.sha256,f.generation_id,f.byte_size FROM files f JOIN generations g ON g.id=f.generation_id WHERE g.lifecycle!='purged'")?;
    let mut files = st.query([])?;
    while let Some(r) = files.next()? {
        let (sha, gid, n): (String, String, i64) = (r.get(0)?, r.get(1)?, r.get(2)?);
        objects.entry(sha).or_insert((n, true)).1 &= ids.contains(&gid);
    }
    let mut st = c.prepare("SELECT sha256 FROM asset_evidence")?;
    for sha in st.query_map([], |r| r.get::<_, String>(0))? {
        if let Some(o) = objects.get_mut(&sha?) {
            o.1 = false
        }
    }
    let total: i64 = objects.values().map(|(n, _)| *n).sum();
    let reclaim: i64 = objects
        .values()
        .filter(|(_, free)| *free)
        .map(|(n, _)| *n)
        .sum();
    let mut result = json!({"generations":receipts,"protected_branches_and_commits":marks,
      "unique_output_bytes":total,"reclaimable_output_bytes":reclaim,"batch_limit":64});
    result["plan"] = json!(sha256_hex(&serde_json::to_vec(&result)?));
    Ok((result, selected))
}

pub fn plan(c: &Connection) -> CoreResult<Value> {
    Ok(inspect(c)?.0)
}

/// Apply an exact reviewed set. The internal engine API uses None only for
/// explicit maintenance from trusted local code.
pub async fn apply(
    engine: &Engine,
    expected: Option<String>,
    actor: Option<String>,
) -> CoreResult<Value> {
    let barrier = engine.gc_barrier();
    let _lock = barrier.write().await;
    let (review,batch)=engine.db.write(move|c|{
        let (review,batch)=inspect(c)?;
        let hash=review["plan"].as_str().unwrap();
        if expected.as_deref().is_some_and(|v|v!=hash){return Err(CoreError::Conflict("prune_plan_changed".into()))}
        c.execute("DELETE FROM ai_cache WHERE expires_at_ms<=?",[now_ms()])?;
        for (pid,gid,_) in &batch {
           c.execute("INSERT OR IGNORE INTO prune_intents(generation_id,plan,actor,requested_at) VALUES(?,?,?,?)",params![gid,hash,actor,now_ms()])?;
           c.execute("UPDATE generations SET lifecycle='deleting' WHERE id=? AND lifecycle='committed'",[gid])?;
           q::append_event(c,pid,None,None,None,actor.as_deref(),"prune.requested",None,None,&json!({"generation_id":gid,"plan":hash}))?;
        }
        Ok((review,batch))
    }).await?;
    if !batch.is_empty() {
        crate::crash_point("prune_claimed")
    }
    finish(engine, batch).await?;
    Ok(review)
}

pub(crate) async fn recover(engine: &Engine) -> CoreResult<()> {
    let batch=engine.db.read(|c|{
        let mut st=c.prepare("SELECT g.project_id,g.id,g.rel_path FROM generations g INNER JOIN prune_intents i ON i.generation_id=g.id WHERE lifecycle='deleting' AND completed_at IS NULL")?;
        let list=st.query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?.collect::<Result<Vec<_>,_>>()?;
        Ok(list)
    })?;
    finish(engine, batch).await
}

async fn finish(engine: &Engine, batch: Batch) -> CoreResult<()> {
    for (pid, gid, rel) in batch {
        let hashes = engine.db.read(|c| {
            let mut st = c.prepare(
                "SELECT DISTINCT f.sha256 FROM files f WHERE generation_id=?1
              AND NOT EXISTS (SELECT 1 FROM files x JOIN generations g ON g.id=x.generation_id
               WHERE x.sha256=f.sha256 AND g.id!=?1 AND g.lifecycle!='purged')
              AND NOT EXISTS (SELECT 1 FROM asset_evidence a WHERE a.sha256=f.sha256)",
            )?;
            let values = st
                .query_map([&gid], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(values)
        })?;
        let fs_store = engine.fs_store.clone();
        tokio::task::spawn_blocking(move || -> CoreResult<()> {
            fs_store.remove_generation_dir(&rel)?;
            for h in hashes {
                if h.len() != 64 || !h.bytes().all(|x| x.is_ascii_hexdigit()) {
                    continue;
                }
                let p = fs_store.root().join("objects").join(&h[..2]).join(h);
                if let Err(e) = fs::remove_file(p) {
                    if e.kind() != io::ErrorKind::NotFound {
                        return Err(e.into());
                    }
                }
            }
            Ok(())
        })
        .await
        .map_err(|e| CoreError::Internal(e.to_string()))??;
        crate::crash_point("prune_unlinked");
        engine
            .db
            .write(move |c| {
                c.execute(
                    "UPDATE generations SET lifecycle='purged' WHERE id=? AND lifecycle='deleting'",
                    [&gid],
                )?;
                c.execute(
                    "UPDATE prune_intents SET completed_at=? WHERE generation_id=?",
                    params![now_ms(), gid],
                )?;
                q::append_event(
                    c,
                    &pid,
                    None,
                    None,
                    None,
                    None,
                    "generation.pruned",
                    None,
                    None,
                    &json!({"generation_id":gid,"status":410}),
                )?;
                Ok(())
            })
            .await?;
    }
    Ok(())
}

fn records(c: &Connection, sql: &str) -> CoreResult<Vec<Value>> {
    let mut st = c.prepare(sql)?;
    let raw = st
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    raw.into_iter()
        .map(|v| Ok(serde_json::from_str(&v)?))
        .collect()
}
pub fn resume_plan(c: &Connection) -> CoreResult<Value> {
    let mut plan = json!({
        "restored_paused":q::is_restored_paused(c)?,
        "projects":records(c,"SELECT json_object('id',p.id,'revision',p.graph_rev,'paused',coalesce(ps.paused,0),'version',ps.version) FROM projects p LEFT JOIN project_state ps ON p.id=ps.project_id ORDER BY p.id")?,
        "work":records(c,"SELECT json_object('id',id,'box_id',box_id,'state',state) FROM executions WHERE state IN ('queued','waiting_inputs','waiting_human') ORDER BY id")?,
        "pending_deliveries":records(c,"SELECT json_object('id',id,'destination',dest_box_id) FROM outbox WHERE state='pending' ORDER BY id")?,
        "timers":records(c,"SELECT json_object('box_id',box_id,'version',schedule_version,'next_due_ms',next_due_ms,'policy',misfire_policy) FROM timer_schedules WHERE enabled=1 ORDER BY box_id")?,
        "unresolved":records(c,"SELECT json_object('id',id,'execution_id',execution_id,'kind',kind) FROM external_effects WHERE state='outcome_uncertain' ORDER BY id")?,
        "grants":records(c,"SELECT json_object('id',id,'kind',kind,'box_id',box_id,'expires_at',expires_at) FROM capabilities WHERE revoked_at IS NULL ORDER BY id")?
    });
    plan["plan"] = json!(sha256_hex(&serde_json::to_vec(&plan)?));
    Ok(plan)
}
pub fn resume(c: &Connection, expected: &str) -> CoreResult<Value> {
    let plan = resume_plan(c)?;
    if plan["plan"] != expected || plan["restored_paused"] != true {
        return Err(CoreError::Conflict("resume_plan_changed".into()));
    }
    q::set_system_state(c, "restored_paused", &json!(false))?;
    Ok(json!({"resumed":true,"plan":expected}))
}
