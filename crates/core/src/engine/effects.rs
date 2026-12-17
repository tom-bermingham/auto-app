//! A provider may receive a request even when the worker never sees a reply.
//! The intent and active fence are durable before dispatch, and the terminal
//! attempt and effect state always change in one transaction.
use super::{fan_in, queries, AppError, CoreError, CoreResult, Database, ExecutionContext};
use crate::{new_ulid, now_ms};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::json;

pub(super) fn init(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        "
 CREATE TABLE IF NOT EXISTS external_effects(
    id TEXT PRIMARY KEY, project_id TEXT NOT NULL, execution_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL, operation_key TEXT UNIQUE NOT NULL, config_id TEXT NOT NULL,
    kind TEXT NOT NULL, state TEXT NOT NULL, dispatched_at INTEGER NOT NULL,
    resolved_at INTEGER, evidence TEXT
 );
 CREATE INDEX IF NOT EXISTS effect_attempt ON external_effects(attempt_id);
 CREATE INDEX IF NOT EXISTS effect_pending ON external_effects(project_id,state);
 CREATE INDEX IF NOT EXISTS effect_exec ON external_effects(execution_id);
 CREATE TRIGGER IF NOT EXISTS effect_terminal AFTER UPDATE OF state ON attempts
 WHEN OLD.state='running' AND NEW.state!='running'
 BEGIN
    UPDATE external_effects
       SET state=CASE NEW.state WHEN 'succeeded' THEN 'succeeded' ELSE 'outcome_uncertain' END,
           resolved_at=CASE NEW.state WHEN 'succeeded' THEN NEW.finished_at END
       WHERE attempt_id=NEW.id AND state='intent';
 END;
 ",
    )
}

pub(crate) fn pending(c: &Connection, aid: &str) -> CoreResult<bool> {
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM external_effects WHERE attempt_id=?1 AND state IN ('intent','outcome_uncertain'))",[aid],|r|r.get(0))?)
}

/// Scoped dispatcher handed to a tool instead of a database handle.
pub struct DispatchGuard(pub(crate) Database);

impl ExecutionContext<'_> {
    pub async fn before_dispatch(&self, effect: Option<&'static str>) -> Result<(), AppError> {
        let Some(guard) = &self.dispatch else {
            return Ok(());
        }; // isolated adapter tests
        let aid = self.attempt_id.to_owned();
        let eid = self.execution_id.to_owned();
        let pid = self.project_id.to_owned();
        let bid = self.box_id.to_owned();
        if self.cancel.is_cancelled() {
            return Err(AppError::Cancelled);
        }
        guard.0.write(move|c|{
        fan_in::check_active(c,&pid)?;
        if queries::is_restored_paused(c)? {return Err(CoreError::RestoredPaused)}
        let config:String=c.query_row(
        "SELECT e.config_version_id FROM attempts a
         JOIN executions e ON a.execution_id=e.id JOIN boxes b ON e.box_id=b.id
         WHERE a.id=?1 AND e.id=?2 AND b.id=?3 AND b.project_id=?4
         AND a.state='running' AND e.state='running' AND b.fence=a.fence
         AND b.enabled=1 AND b.deleted_at IS NULL AND b.current_config_id=e.config_version_id",
         params![aid,eid,bid,pid], |r|r.get(0)).optional()?.ok_or_else(||CoreError::Fenced("dispatch authority changed".into()))?;
        if let Some(kind)=effect {
           let id=new_ulid();
           let key=new_ulid();
           c.execute("INSERT INTO external_effects(id,project_id,execution_id,attempt_id,operation_key,config_id,kind,state,dispatched_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,'intent',?8)",params![id,pid,eid,aid,key,config,kind,now_ms()])?;
           queries::append_event(c,&pid,Some(&bid),Some(&eid),Some(&aid),None,"effect.dispatched",None,None,&json!({"effect_id":id,"kind":kind,"operation_key":key,"config_id":config}))?;
        }
        Ok(())
    }).await.map_err(|err|AppError::Permanent{code:"dispatch_blocked".into(),message:err.to_string()})?;
        if effect.is_some() {
            crate::crash_point("external_intent")
        }
        if self.cancel.is_cancelled() {
            return Err(AppError::Cancelled);
        }
        Ok(())
    }
}

pub fn reconcile_effect(
    c: &Connection,
    project: &str,
    id: &str,
    actor: &str,
    evidence: &str,
) -> CoreResult<()> {
    if evidence.trim().is_empty() || evidence.len() > 4096 {
        return Err(CoreError::Validation(
            "Provide 1–4096 bytes of provider evidence".into(),
        ));
    }
    let (eid,aid,bid):(String,String,String)=c.query_row("SELECT f.execution_id,f.attempt_id,e.box_id FROM external_effects f JOIN executions e ON f.execution_id=e.id
       WHERE f.id=?1 AND f.project_id=?2 AND f.state='outcome_uncertain'",params![id,project],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?.ok_or_else(||CoreError::Conflict("No unresolved effect".into()))?;
    c.execute("UPDATE external_effects SET state='reconciled',evidence=?1,resolved_at=?2 WHERE id=?3 AND project_id=?4",params![evidence,now_ms(),id,project])?;
    queries::append_event(
        c,
        project,
        Some(&bid),
        Some(&eid),
        Some(&aid),
        Some(actor),
        "effect.reconciled",
        None,
        None,
        &json!({"effect_id":id}),
    )?;
    Ok(())
}
