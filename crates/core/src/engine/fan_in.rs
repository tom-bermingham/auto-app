use super::dag;
use crate::{db::queries, error::CoreResult, model::Edge};
use rusqlite::{params, Connection};
use std::collections::HashSet;

/// Resolve an upstream invocation inside the writer transaction. The event
/// edge always contributes its original generation, even after a newer run.
/// Do not persist a partial file list when another input is still missing.
pub(super) fn capture(
    conn: &Connection,
    edges: &[Edge],
    execution: &str,
    event_edge: Option<&str>,
    event_generation: Option<&str>,
    now: i64,
) -> CoreResult<bool> {
    let mut inputs = Vec::with_capacity(edges.len());
    for edge in edges {
        let generation = if Some(edge.id.as_str()) == event_edge {
            event_generation.map(str::to_owned)
        } else {
            queries::get_box(conn, &edge.source_box_id)?.and_then(|b| b.current_generation_id)
        };
        let Some(id) = generation else {
            return Ok(false);
        };
        if !queries::get_generation(conn, &id)?.is_some_and(|g| g.lifecycle == "committed") {
            return Ok(false);
        }
        inputs.push((edge, id));
    }
    let mut pinned = HashSet::new();
    let mut ordinal = 0i64;
    for (edge, id) in inputs {
        if pinned.insert(id.clone()) {
            conn.execute(
                "INSERT OR IGNORE INTO file_pins (generation_id,holder_kind,holder_id,created_at)
                 VALUES (?1,'execution',?2,?3)",
                params![id, execution, now],
            )?;
        }
        for file in queries::list_generation_files(conn, &id)? {
            if dag::file_matches_edge_filter(
                &file,
                edge.filename_filter.as_deref(),
                edge.media_type_filter.as_deref(),
            ) {
                conn.prepare_cached(
                    "INSERT INTO execution_inputs (execution_id,edge_id,edge_alias,port_alias,source_generation_id,file_id,ordinal)
                     VALUES (?1,?2,?3,?4,?5,?6,?7)")?
                    .execute(params![execution,edge.id,edge.alias,edge.dest_port,id,file.id,ordinal])?;
                ordinal += 1;
            }
        }
    }
    Ok(true)
}

pub(super) fn coalesce(conn: &Connection, box_id: &str, now: i64) -> CoreResult<()> {
    let mut stmt = conn.prepare(
        "UPDATE executions SET state='cancelled',finished_at=?1,error_code='coalesced'
         WHERE box_id=?2 AND state IN ('queued','waiting_inputs') AND started_at IS NULL
         RETURNING id,trigger_id,project_id,trace_id",
    )?;
    let cancelled = stmt
        .query_map(params![now, box_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (eid, tid, pid, trace) in cancelled {
        conn.execute("UPDATE triggers SET state='cancelled' WHERE id=?1", [&tid])?;
        conn.execute(
            "DELETE FROM file_pins WHERE holder_kind='execution' AND holder_id=?1",
            [&eid],
        )?;
        queries::append_event(
            conn,
            &pid,
            Some(box_id),
            Some(&eid),
            None,
            None,
            "trigger.coalesced",
            Some(&trace),
            None,
            &serde_json::json!({"trigger_id":tid}),
        )?;
    }
    Ok(())
}

pub(super) fn reconsider(
    conn: &Connection,
    box_id: &str,
    edges: &[Edge],
    now: i64,
) -> CoreResult<bool> {
    let mut stmt = conn.prepare_cached(
        "SELECT e.id,t.id,t.edge_id,t.source_generation_id,t.wait_deadline_at,e.project_id,e.trace_id
         FROM executions e JOIN triggers t ON t.id=e.trigger_id
         WHERE e.box_id=?1 AND e.state='waiting_inputs' ORDER BY e.queued_at,e.rowid")?;
    let waiting = stmt
        .query_map([box_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<i64>>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut ready = false;
    for (eid, tid, edge, generation, deadline, pid, trace) in waiting {
        if deadline.is_some_and(|t| t <= now) {
            conn.execute("UPDATE executions SET state='expired',finished_at=?1,error_code='wait_deadline_expired' WHERE id=?2",params![now,eid])?;
            conn.execute("UPDATE triggers SET state='expired' WHERE id=?1", [&tid])?;
            conn.execute(
                "DELETE FROM file_pins WHERE holder_kind='execution' AND holder_id=?1",
                [&eid],
            )?;
            queries::append_event(
                conn,
                &pid,
                Some(box_id),
                Some(&eid),
                None,
                None,
                "execution.expired",
                Some(&trace),
                None,
                &serde_json::json!({"trigger_id":tid}),
            )?;
        } else if capture(
            conn,
            edges,
            &eid,
            edge.as_deref(),
            generation.as_deref(),
            now,
        )? {
            conn.execute("UPDATE executions SET state='queued' WHERE id=?1", [&eid])?;
            conn.execute(
                "UPDATE triggers SET state='queued',wait_deadline_at=NULL WHERE id=?1",
                [&tid],
            )?;
            ready = true;
        }
    }
    Ok(ready)
}
