//! Slot compare-and-swap and exact review lineage. All mutations here run on the writer.
use crate::{
    db::queries as q,
    error::{CoreError, CoreResult},
    model::{CapabilitySlotTarget, Execution},
    now_ms,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::HashMap;
fn conflict(s: &str) -> CoreError {
    CoreError::Conflict(s.into())
}
pub fn version(c: &Connection, p: &str, k: &str) -> CoreResult<i64> {
    Ok(c.query_row(
        "SELECT version FROM slot_versions WHERE project_id=? AND slot=?",
        params![p, k],
        |r| r.get(0),
    )
    .optional()?
    .unwrap_or(0))
}
pub fn manifest(c: &Connection, id: &str) -> CoreResult<Value> {
    let mut out = vec![];
    for i in q::list_execution_inputs(c, id)? {
        let f =
            q::get_file_record(c, &i.file_id)?.ok_or_else(|| conflict("missing review input"))?;
        out.push(json!({"name":f.display_name,"bytes":f.byte_size,"media":f.media_type,"sha256":f.sha256,"id":f.id,"generation":i.source_generation_id}));
    }
    Ok(Value::Array(out))
}
fn current(c: &Connection, e: &Execution) -> CoreResult<Value> {
    let b = q::get_box(c, &e.box_id)?.ok_or_else(|| conflict("box_deleted"))?;
    if !b.enabled || b.current_config_id != e.config_version_id {
        return Err(conflict("authority_changed"));
    }
    Ok(b.config)
}
pub fn prepare(c: &Connection, id: &str) -> CoreResult<()> {
    let e = q::get_execution(c, id)?.ok_or_else(|| conflict("missing review"))?;
    let cfg = q::get_config_version(c, &e.config_version_id)?;
    if cfg["review"] != true {
        return Ok(());
    }
    let k = cfg["slot"].as_str().unwrap_or_default();
    c.execute("INSERT OR IGNORE INTO review_decisions(execution_id,slot,version,manifest,decision) VALUES(?,?,?,?, 'pending')",params![id,k,version(c,&e.project_id,k)?,manifest(c,id)?.to_string()])?;
    Ok(())
}
pub fn eligible(c: &Connection, e: &Execution, actor: &str) -> CoreResult<bool> {
    let cfg = current(c, e)?;
    if let Some(hash) = actor.strip_prefix("link:") {
        return Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM capabilities WHERE box_id=? AND token_hash=? AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at>?))",params![e.box_id,hash,now_ms()],|r|r.get(0))?);
    }
    let Some(name)=c.query_row("SELECT username FROM users u JOIN user_roles r ON u.id=r.user_id WHERE u.id=? AND u.disabled_at IS NULL AND (r.role='admin' OR EXISTS(SELECT 1 FROM project_grants WHERE user_id=u.id AND project_id=? AND role='operator'))",params![actor,e.project_id],|r|r.get::<_,String>(0)).optional()? else{return Ok(false)};
    Ok(match cfg.get("reviewers") {
        None => true,
        Some(ids) => ids
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v == actor || v == &name)),
    })
}
pub fn decide(
    c: &Connection,
    e: &Execution,
    user: Option<&str>,
    link: Option<&str>,
    v: &Value,
) -> CoreResult<bool> {
    let cfg = q::get_config_version(c, &e.config_version_id)?;
    if cfg["review"] != true {
        return Ok(false);
    }
    let actor = link
        .map(|s| format!("link:{s}"))
        .or_else(|| user.map(str::to_string))
        .ok_or_else(|| CoreError::Unauthorized("reviewer".into()))?;
    if !eligible(c, e, &actor)? {
        return Err(CoreError::Unauthorized("reviewer not eligible".into()));
    }
    let decision = v["decision"]
        .as_str()
        .or_else(|| v["values"]["decision"].as_str())
        .or_else(|| link.map(|_| "approve"))
        .unwrap_or("");
    if !matches!(decision, "approve" | "reject") {
        return Err(CoreError::Validation(
            "explicit approval or rejection required".into(),
        ));
    }
    if v.get("version").is_some_and(|n| n != 1) {
        return Err(conflict("review_closed"));
    }
    let k = cfg["slot"].as_str().unwrap_or_default();
    let changed=c.execute("UPDATE review_decisions SET actor=?,decision=?,comment=?,decided_at=? WHERE execution_id=? AND decision='pending' AND slot=? AND version=? AND manifest=?",params![actor,decision,v["comment"].as_str(),now_ms(),e.id,k,version(c,&e.project_id,k)?,manifest(c,&e.id)?.to_string()])?;
    if changed != 1 {
        return Err(conflict("review_baseline_changed"));
    }
    q::append_event(
        c,
        &e.project_id,
        Some(&e.box_id),
        Some(&e.id),
        None,
        user,
        "review.decided",
        Some(&e.trace_id),
        None,
        &json!({"slot":k,"decision":decision}),
    )?;
    if decision == "reject" {
        c.execute("UPDATE executions SET state='cancelled',error_code='rejected',finished_at=? WHERE id=?",params![now_ms(),e.id])?;
        c.execute(
            "UPDATE triggers SET state='cancelled' WHERE id=?",
            [&e.trigger_id],
        )?;
        c.execute(
            "DELETE FROM file_pins WHERE holder_kind='execution' AND holder_id=?",
            [&e.id],
        )?;
        return Ok(true);
    }
    Ok(false)
}
pub fn protected(cfg: &Value, k: &str) -> bool {
    cfg["require_review"] == true
        || cfg["slots"].as_array().is_some_and(|a| {
            a.iter()
                .any(|x| x["slot_name"] == k && x["require_review"] == true)
        })
}
fn proof(
    c: &Connection,
    e: &Execution,
    k: &str,
    t: &CapabilitySlotTarget,
    base: i64,
) -> CoreResult<()> {
    // A review can forward an occurrence only by direct reference through its own generation.
    // Never accept a transform that happens to reproduce the same digest.
    let mut count = 0;
    for i in q::list_execution_inputs(c, &e.id)? {
        let Some(f) = q::get_file_record(c, &i.file_id)? else {
            continue;
        };
        if f.display_name != t.display_name
            || f.sha256 != t.sha256
            || f.media_type != t.media_type
            || f.byte_size != t.byte_size
        {
            continue;
        }
        let (id,actor,n,m)=c.query_row("SELECT d.execution_id,d.actor,d.version,d.manifest FROM review_decisions d JOIN generations g ON g.execution_id=d.execution_id WHERE g.id=? AND d.slot=? AND d.decision='approve' AND g.project_id=?",params![i.source_generation_id,k,e.project_id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?,r.get::<_,String>(3)?))).optional()?.ok_or_else(||conflict("review_required"))?;
        if n != base {
            return Err(conflict("review_baseline_changed"));
        }
        let rev = q::get_execution(c, &id)?.ok_or_else(|| conflict("review_missing"))?;
        let expected = manifest(c, &id)?;
        if expected.to_string() != m
            || expected.as_array().map(Vec::len) != Some(1)
            || expected[0]["sha256"] != t.sha256
            || expected[0]["name"] != t.display_name
            || expected[0]["media"] != t.media_type
            || expected[0]["bytes"] != t.byte_size
            || !eligible(c, &rev, &actor)?
        {
            return Err(conflict("invalid_review"));
        }
        count += 1;
    }
    if count != 1 {
        return Err(conflict("review_required"));
    }
    Ok(())
}
pub fn save(
    c: &Connection,
    p: &str,
    k: &str,
    b: &str,
    e: &str,
    t: Option<&CapabilitySlotTarget>,
) -> CoreResult<i64> {
    let n = version(c, p, k)?;
    if n>0 && c.query_row("SELECT EXISTS(SELECT 1 FROM slot_receipts WHERE project_id=? AND slot=? AND version=? AND box_id!=? AND manifest!='null')",params![p,k,n,b],|r|r.get::<_,bool>(0))?{return Err(conflict("slot_in_use"))}
    c.execute("INSERT INTO slot_versions VALUES(?,?,?) ON CONFLICT(project_id,slot) DO UPDATE SET version=excluded.version",params![p,k,n+1])?;
    c.execute(
        "INSERT INTO slot_receipts VALUES(?,?,?,?,?,?,?)",
        params![p, k, n + 1, b, serde_json::to_string(&t)?, e, now_ms()],
    )?;
    Ok(n + 1)
}
pub fn publish(
    c: &Connection,
    id: &str,
    slots: &HashMap<String, CapabilitySlotTarget>,
) -> CoreResult<()> {
    let e = q::get_execution(c, id)?.ok_or_else(|| conflict("missing execution"))?;
    let cfg = current(c, &e)?;
    if c.query_row(
        "SELECT EXISTS(SELECT 1 FROM project_state WHERE project_id=? AND paused=1)",
        [&e.project_id],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(conflict("project_paused"));
    }
    for (k, t) in slots {
        if k == "_default" {
            if !slots
                .iter()
                .any(|(name, v)| name != "_default" && v.file_id == t.file_id)
            {
                return Err(conflict("invalid default alias"));
            }
            continue;
        }
        if protected(&cfg, k) {
            proof(c, &e, k, t, version(c, &e.project_id, k)?)?
        }
        if cfg["mode"] == "stable" {
            save(c, &e.project_id, k, &e.box_id, id, Some(t))?;
        }
    }
    Ok(())
}
