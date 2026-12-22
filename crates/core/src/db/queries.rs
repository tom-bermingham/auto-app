use crate::error::{CoreError, CoreResult};
use crate::model::*;
use crate::{new_ulid, now_ms};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;

// ─── System State ──────────────────────────────────────────────────────────

pub fn get_system_state(conn: &Connection, key: &str) -> CoreResult<Option<serde_json::Value>> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value_json FROM system_state WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()?;
    match raw {
        Some(s) => Ok(Some(serde_json::from_str(&s)?)),
        None => Ok(None),
    }
}

pub fn set_system_state(conn: &Connection, key: &str, value: &serde_json::Value) -> CoreResult<()> {
    let json = serde_json::to_string(value)?;
    conn.execute(
        "INSERT INTO system_state (key, value_json, updated_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
        params![key, json, now_ms()],
    )?;
    Ok(())
}

pub fn is_restored_paused(conn: &Connection) -> CoreResult<bool> {
    Ok(get_system_state(conn, "restored_paused")?
        .and_then(|v| v.as_bool())
        .unwrap_or(false))
}

// ─── Users & Sessions ──────────────────────────────────────────────────────

pub fn create_user(conn: &Connection, username: &str, password_hash: &str) -> CoreResult<User> {
    let id = new_ulid();
    let created_at = now_ms();
    conn.execute(
        "INSERT INTO users (id, username, password_hash, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![id, username, password_hash, created_at],
    )
    .map_err(|e| match e {
        rusqlite::Error::SqliteFailure(err, _)
            if err.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            CoreError::Conflict(format!("username '{username}' already exists"))
        }
        other => CoreError::Db(other),
    })?;
    Ok(User {
        id,
        username: username.to_string(),
        created_at,
        disabled_at: None,
    })
}

pub fn get_user_by_username(
    conn: &Connection,
    username: &str,
) -> CoreResult<Option<(User, String)>> {
    conn.query_row(
        "SELECT id, username, password_hash, created_at, disabled_at FROM users WHERE username = ?1",
        params![username],
        |r| {
            Ok((
                User {
                    id: r.get(0)?,
                    username: r.get(1)?,
                    created_at: r.get(3)?,
                    disabled_at: r.get(4)?,
                },
                r.get::<_, String>(2)?,
            ))
        },
    )
    .optional()
    .map_err(Into::into)
}

pub fn list_users(conn: &Connection) -> CoreResult<Vec<User>> {
    let mut stmt = conn.prepare(
        "SELECT id, username, created_at, disabled_at FROM users ORDER BY created_at ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(User {
            id: r.get(0)?,
            username: r.get(1)?,
            created_at: r.get(2)?,
            disabled_at: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn set_user_disabled(conn: &Connection, username: &str, disabled: bool) -> CoreResult<()> {
    let ts = if disabled { Some(now_ms()) } else { None };
    let changed = conn.execute(
        "UPDATE users SET disabled_at = ?1 WHERE username = ?2",
        params![ts, username],
    )?;
    if changed == 0 {
        return Err(CoreError::NotFound(format!("user '{username}'")));
    }
    if disabled {
        conn.execute(
            "UPDATE sessions SET revoked_at = ?1
             WHERE user_id = (SELECT id FROM users WHERE username = ?2) AND revoked_at IS NULL",
            params![now_ms(), username],
        )?;
    }
    Ok(())
}

pub fn count_users(conn: &Connection) -> CoreResult<i64> {
    Ok(conn.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))?)
}

pub fn create_session(
    conn: &Connection,
    token_hash: &str,
    user_id: &str,
    kind: &str,
    label: Option<&str>,
    expires_at: Option<i64>,
) -> CoreResult<()> {
    conn.execute(
        "INSERT INTO sessions (token_hash, user_id, kind, label, expires_at, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![token_hash, user_id, kind, label, expires_at, now_ms()],
    )?;
    Ok(())
}

pub fn lookup_session(conn: &Connection, token_hash: &str) -> CoreResult<Option<Session>> {
    let now = now_ms();
    conn.query_row(
        "SELECT s.token_hash, s.user_id, u.username, s.kind, s.label, s.expires_at
         FROM sessions s
         JOIN users u ON u.id = s.user_id
         WHERE s.token_hash = ?1
           AND s.revoked_at IS NULL
           AND u.disabled_at IS NULL
           AND (s.expires_at IS NULL OR s.expires_at > ?2)",
        params![token_hash, now],
        |r| {
            Ok(Session {
                token_hash: r.get(0)?,
                user_id: r.get(1)?,
                username: r.get(2)?,
                kind: r.get(3)?,
                label: r.get(4)?,
                expires_at: r.get(5)?,
            })
        },
    )
    .optional()
    .map_err(Into::into)
}

pub fn revoke_session(conn: &Connection, token_hash: &str) -> CoreResult<()> {
    conn.execute(
        "UPDATE sessions SET revoked_at = ?1 WHERE token_hash = ?2",
        params![now_ms(), token_hash],
    )?;
    Ok(())
}

// ─── Projects ──────────────────────────────────────────────────────────────

pub fn create_project(
    conn: &Connection,
    name: &str,
    slug: &str,
    retention_days: Option<i64>,
) -> CoreResult<Project> {
    let id = new_ulid();
    let created_at = now_ms();
    let ret = retention_days.unwrap_or(7).max(1);
    conn.execute(
        "INSERT INTO projects (id, name, slug, graph_rev, retention_days, created_at)
         VALUES (?1, ?2, ?3, 1, ?4, ?5)",
        params![id, name, slug, ret, created_at],
    )
    .map_err(|e| match e {
        rusqlite::Error::SqliteFailure(err, _)
            if err.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            CoreError::Conflict(format!("project slug '{slug}' already exists"))
        }
        other => CoreError::Db(other),
    })?;
    get_project(conn, &id)?.ok_or_else(|| CoreError::Internal("created project missing".into()))
}

pub fn get_project(conn: &Connection, id_or_slug: &str) -> CoreResult<Option<Project>> {
    conn.query_row(
        "SELECT id, name, slug, graph_rev, durability_override, retention_days, disk_quota_bytes, created_at, archived_at
         FROM projects WHERE (id = ?1 OR slug = ?1) AND archived_at IS NULL",
        params![id_or_slug],
        |r| {
            Ok(Project {
                id: r.get(0)?,
                name: r.get(1)?,
                slug: r.get(2)?,
                graph_rev: r.get(3)?,
                durability_override: r.get(4)?,
                retention_days: r.get(5)?,
                disk_quota_bytes: r.get(6)?,
                created_at: r.get(7)?,
                archived_at: r.get(8)?,
            })
        },
    )
    .optional()
    .map_err(Into::into)
}

pub fn list_projects(conn: &Connection) -> CoreResult<Vec<Project>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, slug, graph_rev, durability_override, retention_days, disk_quota_bytes, created_at, archived_at
         FROM projects WHERE archived_at IS NULL ORDER BY created_at DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Project {
            id: r.get(0)?,
            name: r.get(1)?,
            slug: r.get(2)?,
            graph_rev: r.get(3)?,
            durability_override: r.get(4)?,
            retention_days: r.get(5)?,
            disk_quota_bytes: r.get(6)?,
            created_at: r.get(7)?,
            archived_at: r.get(8)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn bump_project_graph_rev(conn: &Connection, project_id: &str) -> CoreResult<i64> {
    conn.execute(
        "UPDATE projects SET graph_rev = graph_rev + 1 WHERE id = ?1",
        params![project_id],
    )?;
    let rev: i64 = conn.query_row(
        "SELECT graph_rev FROM projects WHERE id = ?1",
        params![project_id],
        |r| r.get(0),
    )?;
    Ok(rev)
}

pub fn update_project(
    conn: &Connection,
    project_id: &str,
    name: Option<&str>,
    durability_override: Option<Option<&str>>,
    retention_days: Option<i64>,
) -> CoreResult<Project> {
    if let Some(n) = name {
        conn.execute(
            "UPDATE projects SET name = ?1 WHERE id = ?2",
            params![n, project_id],
        )?;
    }
    if let Some(d) = durability_override {
        conn.execute(
            "UPDATE projects SET durability_override = ?1 WHERE id = ?2",
            params![d, project_id],
        )?;
    }
    if let Some(r) = retention_days {
        conn.execute(
            "UPDATE projects SET retention_days = ?1 WHERE id = ?2",
            params![r.max(1), project_id],
        )?;
    }
    get_project(conn, project_id)?
        .ok_or_else(|| CoreError::NotFound(format!("project '{project_id}'")))
}

pub fn archive_project(conn: &Connection, project_id: &str) -> CoreResult<()> {
    let n = conn.execute(
        "UPDATE projects SET archived_at = ?1 WHERE id = ?2 AND archived_at IS NULL",
        params![now_ms(), project_id],
    )?;
    if n == 0 {
        return Err(CoreError::NotFound(format!("project '{project_id}'")));
    }
    // Schedules skip archived projects, so they need no change here and an undo is exact.
    Ok(())
}

pub fn restore_project(conn: &Connection, project_id: &str) -> CoreResult<()> {
    let n = conn.execute(
        "UPDATE projects SET archived_at = NULL WHERE id = ?1 AND archived_at IS NOT NULL",
        params![project_id],
    )?;
    if n == 0 {
        return Err(CoreError::NotFound(format!("project '{project_id}'")));
    }
    Ok(())
}

// ─── Boxes ─────────────────────────────────────────────────────────────────

pub fn create_box(
    conn: &Connection,
    project_id: &str,
    name: &str,
    app_id: &str,
    app_version: i64,
    config: &serde_json::Value,
    pos_x: f64,
    pos_y: f64,
    fan_in_policy: FanInPolicy,
) -> CoreResult<(BoxNode, i64)> {
    create_box_with_id(
        conn,
        new_ulid(),
        project_id,
        name,
        app_id,
        app_version,
        config,
        pos_x,
        pos_y,
        fan_in_policy,
        true,
    )
}

// Bundle imports allocate IDs before streaming the corresponding draft files.
pub fn needs_permission(app: &str, cfg: &serde_json::Value) -> bool {
    match app {
        "fetch_data" => cfg["url"] != "fixture:readings",
        "ai_prompt" | "ai_search" | "timer" | "publish_files" => true,
        _ => false,
    }
}
pub(crate) fn create_box_with_id(
    conn: &Connection,
    box_id: String,
    project_id: &str,
    name: &str,
    app_id: &str,
    app_version: i64,
    config: &serde_json::Value,
    pos_x: f64,
    pos_y: f64,
    fan_in_policy: FanInPolicy,
    enabled: bool,
) -> CoreResult<(BoxNode, i64)> {
    crate::engine::validate_inputs(config)?;
    let enabled = enabled
        && !(get_system_state(conn, "individual_permissions")?.is_some()
            && needs_permission(app_id, config));
    let cfg_id = new_ulid();
    let now = now_ms();
    let cfg_json = serde_json::to_string(config)?;

    conn.execute(
        "INSERT INTO boxes (id, project_id, name, app_id, app_version, config_rev, current_config_id, pos_x, pos_y, enabled, fan_in_policy)
         VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?7, ?8, ?10, ?9)",
        params![box_id, project_id, name, app_id, app_version, cfg_id, pos_x, pos_y, fan_in_policy.as_str(),enabled],
    )?;
    conn.execute(
        "INSERT INTO box_config_versions (id, box_id, revision, config_json, created_at)
         VALUES (?1, ?2, 1, ?3, ?4)",
        params![cfg_id, box_id, cfg_json, now],
    )?;

    if app_id == "timer" {
        sync_timer_schedule_from_config(conn, &box_id, config, enabled)?;
    }

    let rev = bump_project_graph_rev(conn, project_id)?;
    let node =
        get_box(conn, &box_id)?.ok_or_else(|| CoreError::Internal("created box missing".into()))?;
    Ok((node, rev))
}

pub fn get_box(conn: &Connection, box_id: &str) -> CoreResult<Option<BoxNode>> {
    let row = conn
        .query_row(
            "SELECT b.id, b.project_id, b.name, b.app_id, b.app_version, b.config_rev,
                    b.current_config_id, v.config_json, b.pos_x, b.pos_y, b.enabled,
                    b.fan_in_policy, b.current_generation_id, b.last_success_generation_id,
                    b.fence, b.deleted_at
             FROM boxes b
             JOIN box_config_versions v ON v.id = b.current_config_id
             WHERE b.id = ?1 AND b.deleted_at IS NULL",
            params![box_id],
            |r| {
                let cfg_str: String = r.get(7)?;
                let fan_str: String = r.get(11)?;
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, String>(6)?,
                    cfg_str,
                    r.get::<_, f64>(8)?,
                    r.get::<_, f64>(9)?,
                    r.get::<_, i64>(10)? != 0,
                    FanInPolicy::from_str(&fan_str),
                    r.get::<_, Option<String>>(12)?,
                    r.get::<_, Option<String>>(13)?,
                    r.get::<_, i64>(14)?,
                    r.get::<_, Option<i64>>(15)?,
                ))
            },
        )
        .optional()?;
    match row {
        Some(t) => Ok(Some(BoxNode {
            id: t.0,
            project_id: t.1,
            name: t.2,
            app_id: t.3,
            app_version: t.4,
            config_rev: t.5,
            current_config_id: t.6,
            config: serde_json::from_str(&t.7)?,
            pos_x: t.8,
            pos_y: t.9,
            enabled: t.10,
            fan_in_policy: t.11,
            current_generation_id: t.12,
            last_success_generation_id: t.13,
            fence: t.14,
            deleted_at: t.15,
        })),
        None => Ok(None),
    }
}

pub fn get_box_by_name_or_id(
    conn: &Connection,
    project_id: &str,
    name_or_id: &str,
) -> CoreResult<Option<BoxNode>> {
    let id: Option<String> = conn
        .query_row(
            "SELECT id FROM boxes
             WHERE project_id = ?1 AND deleted_at IS NULL
               AND (id = ?2 OR lower(name) = lower(?2))",
            params![project_id, name_or_id],
            |r| r.get(0),
        )
        .optional()?;
    match id {
        Some(bid) => get_box(conn, &bid),
        None => Ok(None),
    }
}

pub fn list_boxes(conn: &Connection, project_id: &str) -> CoreResult<Vec<BoxNode>> {
    let mut stmt = conn.prepare(
        "SELECT b.id, b.project_id, b.name, b.app_id, b.app_version, b.config_rev,
                b.current_config_id, v.config_json, b.pos_x, b.pos_y, b.enabled,
                b.fan_in_policy, b.current_generation_id, b.last_success_generation_id,
                b.fence, b.deleted_at
         FROM boxes b
         JOIN box_config_versions v ON v.id = b.current_config_id
         WHERE b.project_id = ?1 AND b.deleted_at IS NULL
         ORDER BY b.id ASC",
    )?;
    let rows = stmt.query_map(params![project_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, String>(6)?,
            r.get::<_, String>(7)?,
            r.get::<_, f64>(8)?,
            r.get::<_, f64>(9)?,
            r.get::<_, i64>(10)? != 0,
            r.get::<_, String>(11)?,
            r.get::<_, Option<String>>(12)?,
            r.get::<_, Option<String>>(13)?,
            r.get::<_, i64>(14)?,
            r.get::<_, Option<i64>>(15)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let t = row?;
        out.push(BoxNode {
            id: t.0,
            project_id: t.1,
            name: t.2,
            app_id: t.3,
            app_version: t.4,
            config_rev: t.5,
            current_config_id: t.6,
            config: serde_json::from_str(&t.7)?,
            pos_x: t.8,
            pos_y: t.9,
            enabled: t.10,
            fan_in_policy: FanInPolicy::from_str(&t.11),
            current_generation_id: t.12,
            last_success_generation_id: t.13,
            fence: t.14,
            deleted_at: t.15,
        });
    }
    Ok(out)
}

pub fn update_box_config(
    conn: &Connection,
    box_id: &str,
    expected_config_rev: Option<i64>,
    new_config: &serde_json::Value,
    new_name: Option<&str>,
    new_fan_in: Option<FanInPolicy>,
    new_enabled: Option<bool>,
) -> CoreResult<(BoxNode, i64)> {
    crate::engine::validate_inputs(new_config)?;
    let existing =
        get_box(conn, box_id)?.ok_or_else(|| CoreError::NotFound(format!("box '{box_id}'")))?;
    if let Some(exp) = expected_config_rev {
        if existing.config_rev != exp {
            return Err(CoreError::Conflict(format!(
                "box '{}' config revision mismatch: expected {}, actual {}",
                box_id, exp, existing.config_rev
            )));
        }
    }

    let next_rev = existing.config_rev + 1;
    let cfg_id = new_ulid();
    let cfg_json = serde_json::to_string(new_config)?;
    conn.execute(
        "INSERT INTO box_config_versions (id, box_id, revision, config_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![cfg_id, box_id, next_rev, cfg_json, now_ms()],
    )?;

    let name = new_name.unwrap_or(&existing.name);
    let fan_in = new_fan_in.unwrap_or(existing.fan_in_policy);
    let mut enabled = new_enabled.unwrap_or(existing.enabled);
    if existing.config != *new_config
        && ((needs_permission(&existing.app_id, new_config)
            && get_system_state(conn, "individual_permissions")?.is_some())
            || (existing.app_id == "input_form"
                && (existing.config["reviewers"] != new_config["reviewers"]
                    || existing.config["review"] != new_config["review"])))
    {
        enabled = false;
    }

    conn.execute(
        "UPDATE boxes
         SET name = ?1, config_rev = ?2, current_config_id = ?3, fan_in_policy = ?4, enabled = ?5
         WHERE id = ?6",
        params![
            name,
            next_rev,
            cfg_id,
            fan_in.as_str(),
            if enabled { 1 } else { 0 },
            box_id
        ],
    )?;

    if existing.app_id == "timer" {
        sync_timer_schedule_from_config(conn, box_id, new_config, enabled)?;
    }

    let graph_rev = bump_project_graph_rev(conn, &existing.project_id)?;
    let updated = get_box(conn, box_id)?.unwrap();
    Ok((updated, graph_rev))
}

pub fn move_boxes(
    conn: &Connection,
    project_id: &str,
    moves: &[(String, f64, f64)],
) -> CoreResult<i64> {
    for (bid, x, y) in moves {
        conn.execute(
            "UPDATE boxes SET pos_x = ?1, pos_y = ?2 WHERE id = ?3 AND project_id = ?4 AND deleted_at IS NULL",
            params![x, y, bid, project_id],
        )?;
    }
    bump_project_graph_rev(conn, project_id)
}

pub fn tombstone_box(conn: &Connection, box_id: &str) -> CoreResult<(String, i64)> {
    let b = get_box(conn, box_id)?.ok_or_else(|| CoreError::NotFound(format!("box '{box_id}'")))?;
    let now = now_ms();
    conn.execute(
        "UPDATE boxes SET deleted_at = ?1, enabled = 0, fence = fence + 1,
         current_generation_id=NULL, last_success_generation_id=NULL WHERE id = ?2",
        params![now, box_id],
    )?;
    conn.execute(
        "UPDATE edges SET deleted_at = ?1, enabled = 0 WHERE source_box_id = ?2 OR dest_box_id = ?2",
        params![now, box_id],
    )?;
    conn.execute(
        "UPDATE timer_schedules SET enabled = 0 WHERE box_id = ?1",
        params![box_id],
    )?;
    conn.execute(
        "UPDATE attempts SET state='cancelled', finished_at=?1
         WHERE state='running' AND execution_id IN (SELECT id FROM executions WHERE box_id=?2)",
        params![now, box_id],
    )?;
    conn.execute(
        "UPDATE triggers SET state='cancelled' WHERE id IN (SELECT trigger_id FROM executions
         WHERE box_id=?1 AND state IN ('waiting_inputs','queued','waiting_human','running'))",
        [box_id],
    )?;
    conn.execute(
        "UPDATE executions SET state = 'cancelled', finished_at = ?1, error_code='box_deleted'
         WHERE box_id = ?2 AND state IN ('waiting_inputs', 'queued', 'waiting_human','running')",
        params![now, box_id],
    )?;
    conn.execute(
        "DELETE FROM file_pins WHERE holder_kind='execution'
         AND holder_id IN (SELECT id FROM executions WHERE box_id=?1)",
        [box_id],
    )?;
    for cap in list_box_capabilities(conn, box_id)? {
        revoke_capability(conn, &cap.id)?;
    }
    conn.execute(
        "UPDATE outbox SET state = 'suppressed' WHERE (source_box_id = ?1 OR dest_box_id = ?1) AND state = 'pending'",
        params![box_id],
    )?;
    conn.execute(
        "DELETE FROM asset_drafts WHERE box_id = ?1",
        params![box_id],
    )?;
    let rev = bump_project_graph_rev(conn, &b.project_id)?;
    Ok((b.project_id, rev))
}

pub fn get_config_version(
    conn: &Connection,
    config_version_id: &str,
) -> CoreResult<serde_json::Value> {
    let raw: String = conn
        .query_row(
            "SELECT config_json FROM box_config_versions WHERE id = ?1",
            params![config_version_id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| CoreError::NotFound(format!("config version '{config_version_id}'")))?;
    Ok(serde_json::from_str(&raw)?)
}

// ─── Edges ─────────────────────────────────────────────────────────────────

pub fn list_edges(conn: &Connection, project_id: &str) -> CoreResult<Vec<Edge>> {
    let mut stmt = conn.prepare(
        "SELECT id, project_id, source_box_id, source_port, dest_box_id, dest_port,
                alias, kind, ordinal, filename_filter, media_type_filter, enabled, deleted_at
         FROM edges WHERE project_id = ?1 AND deleted_at IS NULL
         ORDER BY dest_box_id ASC, ordinal ASC, id ASC",
    )?;
    let rows = stmt.query_map(params![project_id], |r| {
        let kind_str: String = r.get(7)?;
        Ok(Edge {
            id: r.get(0)?,
            project_id: r.get(1)?,
            source_box_id: r.get(2)?,
            source_port: r.get(3)?,
            dest_box_id: r.get(4)?,
            dest_port: r.get(5)?,
            alias: r.get(6)?,
            kind: EdgeKind::from_str(&kind_str),
            ordinal: r.get(8)?,
            filename_filter: r.get(9)?,
            media_type_filter: r.get(10)?,
            enabled: r.get::<_, i64>(11)? != 0,
            deleted_at: r.get(12)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn create_edge(
    conn: &Connection,
    project_id: &str,
    source_box_id: &str,
    source_port: &str,
    dest_box_id: &str,
    dest_port: &str,
    kind: EdgeKind,
    desired_alias: Option<&str>,
    filename_filter: Option<&str>,
    media_type_filter: Option<&str>,
) -> CoreResult<(Edge, i64)> {
    let src = get_box(conn, source_box_id)?
        .ok_or_else(|| CoreError::NotFound(format!("source box '{source_box_id}'")))?;
    let dst = get_box(conn, dest_box_id)?
        .ok_or_else(|| CoreError::NotFound(format!("dest box '{dest_box_id}'")))?;
    if src.project_id != project_id || dst.project_id != project_id {
        return Err(CoreError::Validation(
            "cross-project edges are not supported".into(),
        ));
    }

    let existing = list_edges(conn, project_id)?;
    crate::engine::dag::validate_no_cycle(&existing, source_box_id, dest_box_id)?;

    // Compute unique edge alias on destination box
    let existing_aliases: std::collections::HashSet<String> = existing
        .iter()
        .filter(|e| e.dest_box_id == dest_box_id && e.kind == EdgeKind::Data)
        .map(|e| e.alias.clone())
        .collect();
    let alias = crate::engine::dag::unique_edge_alias(
        desired_alias.unwrap_or(&src.name),
        &existing_aliases,
    );

    let max_ord: i64 = existing
        .iter()
        .filter(|e| e.dest_box_id == dest_box_id)
        .map(|e| e.ordinal)
        .max()
        .unwrap_or(-1);

    let id = new_ulid();
    conn.execute(
        "INSERT INTO edges (id, project_id, source_box_id, source_port, dest_box_id, dest_port, alias, kind, ordinal, filename_filter, media_type_filter, enabled)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 1)",
        params![
            id,
            project_id,
            source_box_id,
            source_port,
            dest_box_id,
            dest_port,
            alias,
            kind.as_str(),
            max_ord + 1,
            filename_filter,
            media_type_filter,
        ],
    )?;

    let rev = bump_project_graph_rev(conn, project_id)?;
    let edge = Edge {
        id,
        project_id: project_id.to_string(),
        source_box_id: source_box_id.to_string(),
        source_port: source_port.to_string(),
        dest_box_id: dest_box_id.to_string(),
        dest_port: dest_port.to_string(),
        alias,
        kind,
        ordinal: max_ord + 1,
        filename_filter: filename_filter.map(|s| s.to_string()),
        media_type_filter: media_type_filter.map(|s| s.to_string()),
        enabled: true,
        deleted_at: None,
    };
    Ok((edge, rev))
}

pub fn update_edge(
    conn: &Connection,
    edge_id: &str,
    alias: Option<&str>,
    filename_filter: Option<Option<&str>>,
    media_type_filter: Option<Option<&str>>,
    enabled: Option<bool>,
) -> CoreResult<(Edge, i64)> {
    let mut edge =
        get_edge(conn, edge_id)?.ok_or_else(|| CoreError::NotFound(format!("edge '{edge_id}'")))?;
    if let Some(a) = alias {
        edge.alias = crate::engine::dag::slugify_alias(a);
    }
    if let Some(ff) = filename_filter {
        edge.filename_filter = ff.map(|s| s.to_string());
    }
    if let Some(mf) = media_type_filter {
        edge.media_type_filter = mf.map(|s| s.to_string());
    }
    if let Some(en) = enabled {
        edge.enabled = en;
    }
    conn.execute(
        "UPDATE edges SET alias = ?1, filename_filter = ?2, media_type_filter = ?3, enabled = ?4 WHERE id = ?5",
        params![
            edge.alias,
            edge.filename_filter,
            edge.media_type_filter,
            if edge.enabled { 1 } else { 0 },
            edge_id
        ],
    )
    .map_err(|e| match e {
        rusqlite::Error::SqliteFailure(err, _)
            if err.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            CoreError::Conflict(format!("edge alias '{}' already exists on destination box", edge.alias))
        }
        other => CoreError::Db(other),
    })?;
    let rev = bump_project_graph_rev(conn, &edge.project_id)?;
    Ok((edge, rev))
}

pub fn get_edge(conn: &Connection, edge_id: &str) -> CoreResult<Option<Edge>> {
    conn.query_row(
        "SELECT id, project_id, source_box_id, source_port, dest_box_id, dest_port,
                alias, kind, ordinal, filename_filter, media_type_filter, enabled, deleted_at
         FROM edges WHERE id = ?1 AND deleted_at IS NULL",
        params![edge_id],
        |r| {
            let kind_str: String = r.get(7)?;
            Ok(Edge {
                id: r.get(0)?,
                project_id: r.get(1)?,
                source_box_id: r.get(2)?,
                source_port: r.get(3)?,
                dest_box_id: r.get(4)?,
                dest_port: r.get(5)?,
                alias: r.get(6)?,
                kind: EdgeKind::from_str(&kind_str),
                ordinal: r.get(8)?,
                filename_filter: r.get(9)?,
                media_type_filter: r.get(10)?,
                enabled: r.get::<_, i64>(11)? != 0,
                deleted_at: r.get(12)?,
            })
        },
    )
    .optional()
    .map_err(Into::into)
}

pub fn delete_edge(conn: &Connection, edge_id: &str) -> CoreResult<(String, i64)> {
    let e =
        get_edge(conn, edge_id)?.ok_or_else(|| CoreError::NotFound(format!("edge '{edge_id}'")))?;
    conn.execute(
        "UPDATE edges SET deleted_at = ?1, enabled = 0 WHERE id = ?2",
        params![now_ms(), edge_id],
    )?;
    let rev = bump_project_graph_rev(conn, &e.project_id)?;
    Ok((e.project_id, rev))
}

pub fn incoming_data_edges(conn: &Connection, dest_box_id: &str) -> CoreResult<Vec<Edge>> {
    let mut stmt = conn.prepare(
        "SELECT id, project_id, source_box_id, source_port, dest_box_id, dest_port,
                alias, kind, ordinal, filename_filter, media_type_filter, enabled, deleted_at
         FROM edges
         WHERE dest_box_id = ?1 AND kind = 'data' AND enabled = 1 AND deleted_at IS NULL
         ORDER BY ordinal ASC, id ASC",
    )?;
    let rows = stmt.query_map(params![dest_box_id], |r| {
        let kind_str: String = r.get(7)?;
        Ok(Edge {
            id: r.get(0)?,
            project_id: r.get(1)?,
            source_box_id: r.get(2)?,
            source_port: r.get(3)?,
            dest_box_id: r.get(4)?,
            dest_port: r.get(5)?,
            alias: r.get(6)?,
            kind: EdgeKind::from_str(&kind_str),
            ordinal: r.get(8)?,
            filename_filter: r.get(9)?,
            media_type_filter: r.get(10)?,
            enabled: r.get::<_, i64>(11)? != 0,
            deleted_at: r.get(12)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn outgoing_enabled_edges(conn: &Connection, source_box_id: &str) -> CoreResult<Vec<Edge>> {
    let mut stmt = conn.prepare(
        "SELECT id, project_id, source_box_id, source_port, dest_box_id, dest_port,
                alias, kind, ordinal, filename_filter, media_type_filter, enabled, deleted_at
         FROM edges
         WHERE source_box_id = ?1 AND enabled = 1 AND deleted_at IS NULL
         ORDER BY ordinal ASC, id ASC",
    )?;
    let rows = stmt.query_map(params![source_box_id], |r| {
        let kind_str: String = r.get(7)?;
        Ok(Edge {
            id: r.get(0)?,
            project_id: r.get(1)?,
            source_box_id: r.get(2)?,
            source_port: r.get(3)?,
            dest_box_id: r.get(4)?,
            dest_port: r.get(5)?,
            alias: r.get(6)?,
            kind: EdgeKind::from_str(&kind_str),
            ordinal: r.get(8)?,
            filename_filter: r.get(9)?,
            media_type_filter: r.get(10)?,
            enabled: r.get::<_, i64>(11)? != 0,
            deleted_at: r.get(12)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

// ─── Asset Drafts (`asset_table`) ──────────────────────────────────────────

pub fn upsert_asset_draft(conn: &Connection, draft: &AssetDraft) -> CoreResult<Option<String>> {
    let prev_rel: Option<String> = conn
        .query_row(
            "SELECT rel_path FROM asset_drafts WHERE box_id = ?1 AND display_name = ?2",
            params![draft.box_id, draft.display_name],
            |r| r.get(0),
        )
        .optional()?;
    let meta_str = draft
        .meta_json
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;
    conn.execute(
        "INSERT INTO asset_drafts (id, box_id, display_name, op, media_type, byte_size, sha256, rel_path, meta_json, uploaded_by, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(box_id, display_name) DO UPDATE SET
           id = excluded.id, op = excluded.op, media_type = excluded.media_type,
           byte_size = excluded.byte_size, sha256 = excluded.sha256, rel_path = excluded.rel_path,
           meta_json = excluded.meta_json, uploaded_by = excluded.uploaded_by, created_at = excluded.created_at",
        params![
            draft.id,
            draft.box_id,
            draft.display_name,
            draft.op,
            draft.media_type,
            draft.byte_size,
            draft.sha256,
            draft.rel_path,
            meta_str,
            draft.uploaded_by,
            draft.created_at
        ],
    )?;
    if let Some(path) = &prev_rel {
        if conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM asset_evidence WHERE rel_path=?1)",
            [path],
            |r| r.get::<_, bool>(0),
        )? {
            return Ok(None);
        }
    }
    Ok(prev_rel)
}

pub fn list_asset_drafts(conn: &Connection, box_id: &str) -> CoreResult<Vec<AssetDraft>> {
    let mut stmt = conn.prepare(
        "SELECT id, box_id, display_name, op, media_type, byte_size, sha256, rel_path, meta_json, uploaded_by, created_at
         FROM asset_drafts WHERE box_id = ?1 ORDER BY display_name ASC",
    )?;
    let rows = stmt.query_map(params![box_id], |r| {
        let meta_s: Option<String> = r.get(8)?;
        Ok(AssetDraft {
            id: r.get(0)?,
            box_id: r.get(1)?,
            display_name: r.get(2)?,
            op: r.get(3)?,
            media_type: r.get(4)?,
            byte_size: r.get(5)?,
            sha256: r.get(6)?,
            rel_path: r.get(7)?,
            meta_json: meta_s.and_then(|s| serde_json::from_str(&s).ok()),
            uploaded_by: r.get(9)?,
            created_at: r.get(10)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn clear_asset_drafts(conn: &Connection, box_id: &str) -> CoreResult<Vec<String>> {
    let drafts = list_asset_drafts(conn, box_id)?;
    let rels: Vec<String> = drafts
        .into_iter()
        .filter(|d| {
            !d.rel_path.is_empty()
                && !conn
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM asset_evidence WHERE rel_path=?1)",
                        [&d.rel_path],
                        |r| r.get::<_, bool>(0),
                    )
                    .unwrap_or(true)
        })
        .map(|d| d.rel_path)
        .collect();
    conn.execute(
        "DELETE FROM asset_drafts WHERE box_id = ?1",
        params![box_id],
    )?;
    Ok(rels)
}

// ─── Generations & Files ───────────────────────────────────────────────────

pub fn get_generation(conn: &Connection, gen_id: &str) -> CoreResult<Option<Generation>> {
    conn.query_row(
        "SELECT id, project_id, box_id, execution_id, gen_seq, file_count, total_bytes, rel_path, manifest_sha256, lifecycle, created_at
         FROM generations WHERE id = ?1",
        params![gen_id],
        |r| {
            Ok(Generation {
                id: r.get(0)?,
                project_id: r.get(1)?,
                box_id: r.get(2)?,
                execution_id: r.get(3)?,
                gen_seq: r.get(4)?,
                file_count: r.get(5)?,
                total_bytes: r.get(6)?,
                rel_path: r.get(7)?,
                manifest_sha256: r.get(8)?,
                lifecycle: r.get(9)?,
                created_at: r.get(10)?,
            })
        },
    )
    .optional()
    .map_err(Into::into)
}

pub fn list_generation_files(conn: &Connection, gen_id: &str) -> CoreResult<Vec<FileRecord>> {
    let mut stmt = conn.prepare(
        "SELECT id, generation_id, box_id, ordinal, display_name, media_type, byte_size, sha256, rel_path, meta_json
         FROM files WHERE generation_id = ?1 ORDER BY ordinal ASC",
    )?;
    let rows = stmt.query_map(params![gen_id], |r| {
        let meta_s: Option<String> = r.get(9)?;
        Ok(FileRecord {
            id: r.get(0)?,
            generation_id: r.get(1)?,
            box_id: r.get(2)?,
            ordinal: r.get(3)?,
            display_name: r.get(4)?,
            media_type: r.get(5)?,
            byte_size: r.get(6)?,
            sha256: r.get(7)?,
            rel_path: r.get(8)?,
            meta_json: meta_s.and_then(|s| serde_json::from_str(&s).ok()),
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn get_file_record(conn: &Connection, file_id: &str) -> CoreResult<Option<FileRecord>> {
    conn.query_row(
        "SELECT id, generation_id, box_id, ordinal, display_name, media_type, byte_size, sha256, rel_path, meta_json
         FROM files WHERE id = ?1",
        params![file_id],
        |r| {
            let meta_s: Option<String> = r.get(9)?;
            Ok(FileRecord {
                id: r.get(0)?,
                generation_id: r.get(1)?,
                box_id: r.get(2)?,
                ordinal: r.get(3)?,
                display_name: r.get(4)?,
                media_type: r.get(5)?,
                byte_size: r.get(6)?,
                sha256: r.get(7)?,
                rel_path: r.get(8)?,
                meta_json: meta_s.and_then(|s| serde_json::from_str(&s).ok()),
            })
        },
    )
    .optional()
    .map_err(Into::into)
}

pub fn list_box_generations(
    conn: &Connection,
    box_id: &str,
    limit: i64,
    before_seq: Option<i64>,
) -> CoreResult<Vec<GenerationWithDetails>> {
    let mut gens = Vec::new();
    let sql = if before_seq.is_some() {
        "SELECT id, project_id, box_id, execution_id, gen_seq, file_count, total_bytes, rel_path, manifest_sha256, lifecycle, created_at
         FROM generations WHERE box_id = ?1 AND gen_seq < ?2 ORDER BY gen_seq DESC LIMIT ?3"
    } else {
        "SELECT id, project_id, box_id, execution_id, gen_seq, file_count, total_bytes, rel_path, manifest_sha256, lifecycle, created_at
         FROM generations WHERE box_id = ?1 ORDER BY gen_seq DESC LIMIT ?2"
    };
    let mut stmt = conn.prepare(sql)?;
    let map_row = |r: &rusqlite::Row<'_>| -> rusqlite::Result<Generation> {
        Ok(Generation {
            id: r.get(0)?,
            project_id: r.get(1)?,
            box_id: r.get(2)?,
            execution_id: r.get(3)?,
            gen_seq: r.get(4)?,
            file_count: r.get(5)?,
            total_bytes: r.get(6)?,
            rel_path: r.get(7)?,
            manifest_sha256: r.get(8)?,
            lifecycle: r.get(9)?,
            created_at: r.get(10)?,
        })
    };
    if let Some(bs) = before_seq {
        for r in stmt.query_map(params![box_id, bs, limit], map_row)? {
            gens.push(r?);
        }
    } else {
        for r in stmt.query_map(params![box_id, limit], map_row)? {
            gens.push(r?);
        }
    }

    let mut out = Vec::with_capacity(gens.len());
    for g in gens {
        let files = list_generation_files(conn, &g.id)?;
        let exec = get_execution(conn, &g.execution_id)?;
        let attempt = get_latest_attempt(conn, &g.execution_id)?;
        let inputs = list_execution_inputs(conn, &g.execution_id)?;
        out.push(GenerationWithDetails {
            generation: g,
            files,
            execution: exec,
            attempt,
            inputs,
        });
    }
    Ok(out)
}

// ─── Executions, Attempts & Inputs ─────────────────────────────────────────

pub fn get_execution(conn: &Connection, exec_id: &str) -> CoreResult<Option<Execution>> {
    conn.query_row(
        "SELECT id, project_id, box_id, trigger_id, config_version_id, state, trace_id, causation_id, queued_at, started_at, finished_at, error_code, error_detail
         FROM executions WHERE id = ?1",
        params![exec_id],
        |r| {
            let st: String = r.get(5)?;
            Ok(Execution {
                id: r.get(0)?,
                project_id: r.get(1)?,
                box_id: r.get(2)?,
                trigger_id: r.get(3)?,
                config_version_id: r.get(4)?,
                state: ExecutionState::from_str(&st),
                trace_id: r.get(6)?,
                causation_id: r.get(7)?,
                queued_at: r.get(8)?,
                started_at: r.get(9)?,
                finished_at: r.get(10)?,
                error_code: r.get(11)?,
                error_detail: r.get(12)?,
            })
        },
    )
    .optional()
    .map_err(Into::into)
}

pub fn list_box_executions(
    conn: &Connection,
    box_id: &str,
    limit: i64,
) -> CoreResult<Vec<(Execution, Option<Attempt>)>> {
    let mut stmt = conn.prepare(
        "SELECT id, project_id, box_id, trigger_id, config_version_id, state, trace_id, causation_id, queued_at, started_at, finished_at, error_code, error_detail
         FROM executions WHERE box_id = ?1 ORDER BY queued_at DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![box_id, limit], |r| {
        let st: String = r.get(5)?;
        Ok(Execution {
            id: r.get(0)?,
            project_id: r.get(1)?,
            box_id: r.get(2)?,
            trigger_id: r.get(3)?,
            config_version_id: r.get(4)?,
            state: ExecutionState::from_str(&st),
            trace_id: r.get(6)?,
            causation_id: r.get(7)?,
            queued_at: r.get(8)?,
            started_at: r.get(9)?,
            finished_at: r.get(10)?,
            error_code: r.get(11)?,
            error_detail: r.get(12)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        let ex = r?;
        let att = get_latest_attempt(conn, &ex.id)?;
        out.push((ex, att));
    }
    Ok(out)
}

pub fn get_latest_attempt(conn: &Connection, exec_id: &str) -> CoreResult<Option<Attempt>> {
    conn.query_row(
        "SELECT id, execution_id, attempt_no, boot_id, fence, lease_expires_at, started_at, finished_at, duration_us, state, error_code, error_detail, tokens_in, tokens_out, search_calls, cost_microusd, cache_hit
         FROM attempts WHERE execution_id = ?1 ORDER BY attempt_no DESC LIMIT 1",
        params![exec_id],
        |r| {
            Ok(Attempt {
                id: r.get(0)?,
                execution_id: r.get(1)?,
                attempt_no: r.get(2)?,
                boot_id: r.get(3)?,
                fence: r.get(4)?,
                lease_expires_at: r.get(5)?,
                started_at: r.get(6)?,
                finished_at: r.get(7)?,
                duration_us: r.get(8)?,
                state: r.get(9)?,
                error_code: r.get(10)?,
                error_detail: r.get(11)?,
                tokens_in: r.get(12)?,
                tokens_out: r.get(13)?,
                search_calls: r.get(14)?,
                cost_microusd: r.get(15)?,
                cache_hit: r.get::<_, i64>(16)? != 0,
            })
        },
    )
    .optional()
    .map_err(Into::into)
}

pub fn list_execution_inputs(conn: &Connection, exec_id: &str) -> CoreResult<Vec<ExecutionInput>> {
    let mut stmt = conn.prepare(
        "SELECT execution_id, edge_id, edge_alias, port_alias, source_generation_id, file_id, ordinal
         FROM execution_inputs WHERE execution_id = ?1 ORDER BY ordinal ASC",
    )?;
    let rows = stmt.query_map(params![exec_id], |r| {
        Ok(ExecutionInput {
            execution_id: r.get(0)?,
            edge_id: r.get(1)?,
            edge_alias: r.get(2)?,
            port_alias: r.get(3)?,
            source_generation_id: r.get(4)?,
            file_id: r.get(5)?,
            ordinal: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn get_trigger(conn: &Connection, trigger_id: &str) -> CoreResult<Option<TriggerRecord>> {
    conn.query_row(
        "SELECT id, project_id, box_id, cause, source_event_id, edge_id, source_generation_id,
                dedupe_key, idempotency_key, trace_id, causation_id, payload_json, state, wait_deadline_at, created_at
         FROM triggers WHERE id = ?1",
        params![trigger_id],
        |r| {
            let cause_s: String = r.get(3)?;
            let payload_s: Option<String> = r.get(11)?;
            Ok(TriggerRecord {
                id: r.get(0)?,
                project_id: r.get(1)?,
                box_id: r.get(2)?,
                cause: TriggerCause::from_str(&cause_s),
                source_event_id: r.get(4)?,
                edge_id: r.get(5)?,
                source_generation_id: r.get(6)?,
                dedupe_key: r.get(7)?,
                idempotency_key: r.get(8)?,
                trace_id: r.get(9)?,
                causation_id: r.get(10)?,
                payload_json: payload_s.and_then(|s| serde_json::from_str(&s).ok()),
                state: r.get(12)?,
                wait_deadline_at: r.get(13)?,
                created_at: r.get(14)?,
            })
        },
    )
    .optional()
    .map_err(Into::into)
}

pub fn box_runtime_summary(conn: &Connection, b: &BoxNode) -> CoreResult<BoxRuntimeSummary> {
    let mut sum = BoxRuntimeSummary {
        app_flags: crate::model::app_id_to_kind_u8(&b.app_id),
        ..Default::default()
    };

    // Check active / latest execution
    let latest: Option<(String, String, Option<String>)> = conn
        .query_row(
            "SELECT id, state, error_detail FROM executions WHERE box_id = ?1 ORDER BY queued_at DESC, rowid DESC LIMIT 1",
            params![b.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    if let Some((eid, st, err)) = latest {
        let es = ExecutionState::from_str(&st);
        sum.state = es.to_wire_u8();
        if !es.is_terminal() {
            sum.active_execution_id = Some(eid.clone());
        }
        sum.last_error = err;
        if let Some(att) = get_latest_attempt(conn, &eid)? {
            if att.cache_hit {
                sum.app_flags |= 0x80;
            }
            sum.last_duration_us = att.duration_us.unwrap_or(0).clamp(0, u32::MAX as i64) as u32;
            sum.cost_microusd = att.cost_microusd.clamp(0, u32::MAX as i64) as u32;
        }
    }

    if let Some(gen_id) = &b.current_generation_id {
        if let Some(g) = get_generation(conn, gen_id)? {
            sum.gen_seq = g.gen_seq as u32;
            sum.file_count = g.file_count as u32;
        }
    } else if let Some(gen_id) = &b.last_success_generation_id {
        if let Some(g) = get_generation(conn, gen_id)? {
            sum.gen_seq = g.gen_seq as u32;
        }
    }

    let pending_hitl: i64 = conn.query_row(
        "SELECT COUNT(*) FROM executions WHERE box_id = ?1 AND state = 'waiting_human'",
        params![b.id],
        |r| r.get(0),
    )?;
    sum.pending_hitl = pending_hitl as u32;

    let draft_cnt: i64 = conn.query_row(
        "SELECT COUNT(*) FROM asset_drafts WHERE box_id = ?1",
        params![b.id],
        |r| r.get(0),
    )?;
    sum.draft_asset_count = draft_cnt as u32;

    Ok(sum)
}

// ─── Events ────────────────────────────────────────────────────────────────

pub fn append_event(
    conn: &Connection,
    project_id: &str,
    box_id: Option<&str>,
    execution_id: Option<&str>,
    attempt_id: Option<&str>,
    actor_user_id: Option<&str>,
    event_type: &str,
    trace_id: Option<&str>,
    causation_id: Option<&str>,
    detail: &serde_json::Value,
) -> CoreResult<i64> {
    let detail_json = serde_json::to_string(detail)?;
    conn.execute(
        "INSERT INTO events (project_id, box_id, execution_id, attempt_id, actor_user_id, event_type, trace_id, causation_id, detail_json, created_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            project_id,
            box_id,
            execution_id,
            attempt_id,
            actor_user_id,
            event_type,
            trace_id,
            causation_id,
            detail_json,
            now_ms()
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn list_events(
    conn: &Connection,
    project_id: &str,
    before_seq: Option<i64>,
    after_seq: Option<i64>,
    limit: i64,
) -> CoreResult<Vec<EventRecord>> {
    let map_row = |r: &rusqlite::Row<'_>| -> rusqlite::Result<EventRecord> {
        let d: String = r.get(9)?;
        Ok(EventRecord {
            seq: r.get(0)?,
            project_id: r.get(1)?,
            box_id: r.get(2)?,
            execution_id: r.get(3)?,
            attempt_id: r.get(4)?,
            actor_user_id: r.get(5)?,
            event_type: r.get(6)?,
            trace_id: r.get(7)?,
            causation_id: r.get(8)?,
            detail: serde_json::from_str(&d).unwrap_or(serde_json::json!({})),
            created_at_ms: r.get(10)?,
        })
    };

    if let Some(after) = after_seq {
        let mut stmt = conn.prepare(
            "SELECT seq, project_id, box_id, execution_id, attempt_id, actor_user_id, event_type, trace_id, causation_id, detail_json, created_at_ms
             FROM events WHERE project_id = ?1 AND seq > ?2 ORDER BY seq ASC LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![project_id, after, limit], map_row)?;
        return Ok(rows.collect::<Result<Vec<_>, _>>()?);
    }

    if let Some(before) = before_seq {
        let mut stmt = conn.prepare(
            "SELECT seq, project_id, box_id, execution_id, attempt_id, actor_user_id, event_type, trace_id, causation_id, detail_json, created_at_ms
             FROM events WHERE project_id = ?1 AND seq < ?2 ORDER BY seq DESC LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![project_id, before, limit], map_row)?;
        return Ok(rows.collect::<Result<Vec<_>, _>>()?);
    }

    let mut stmt = conn.prepare(
        "SELECT seq, project_id, box_id, execution_id, attempt_id, actor_user_id, event_type, trace_id, causation_id, detail_json, created_at_ms
         FROM events WHERE project_id = ?1 ORDER BY seq DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![project_id, limit], map_row)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

// ─── Secrets ───────────────────────────────────────────────────────────────

pub fn upsert_secret(
    conn: &Connection,
    project_id: Option<&str>,
    name: &str,
    ciphertext: &[u8],
    nonce: &[u8],
    key_version: i64,
) -> CoreResult<SecretMeta> {
    let now = now_ms();
    let existing_id: Option<String> = conn
        .query_row(
            "SELECT id FROM secrets WHERE COALESCE(project_id, '') = COALESCE(?1, '') AND name = ?2",
            params![project_id, name],
            |r| r.get(0),
        )
        .optional()?;
    let id = existing_id.unwrap_or_else(new_ulid);
    conn.execute(
        "INSERT INTO secrets (id, project_id, name, ciphertext, nonce, key_version, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
         ON CONFLICT(id) DO UPDATE SET ciphertext = excluded.ciphertext, nonce = excluded.nonce,
           key_version = excluded.key_version, updated_at = excluded.updated_at",
        params![id, project_id, name, ciphertext, nonce, key_version, now],
    )?;
    Ok(SecretMeta {
        id,
        project_id: project_id.map(|s| s.to_string()),
        name: name.to_string(),
        key_version,
        created_at: now,
        updated_at: now,
    })
}

pub fn get_secret_encrypted(
    conn: &Connection,
    project_id: &str,
    name: &str,
) -> CoreResult<Option<(Vec<u8>, Vec<u8>, i64)>> {
    // Project-scoped secret overrides global secret
    let row = conn
        .query_row(
            "SELECT ciphertext, nonce, key_version FROM secrets
             WHERE name = ?1 AND (project_id = ?2 OR project_id IS NULL)
             ORDER BY CASE WHEN project_id IS NOT NULL THEN 0 ELSE 1 END
             LIMIT 1",
            params![name, project_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    Ok(row)
}

pub fn list_secrets(conn: &Connection, project_id: Option<&str>) -> CoreResult<Vec<SecretMeta>> {
    let mut out = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT id, project_id, name, key_version, created_at, updated_at
         FROM secrets
         WHERE (?1 IS NULL OR project_id IS NULL OR project_id = ?1)
         ORDER BY name ASC",
    )?;
    let rows = stmt.query_map(params![project_id], |r| {
        Ok(SecretMeta {
            id: r.get(0)?,
            project_id: r.get(1)?,
            name: r.get(2)?,
            key_version: r.get(3)?,
            created_at: r.get(4)?,
            updated_at: r.get(5)?,
        })
    })?;
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn delete_secret(
    conn: &Connection,
    id_or_name: &str,
    project_id: Option<&str>,
) -> CoreResult<()> {
    let n = conn.execute(
        "DELETE FROM secrets WHERE id = ?1 OR (name = ?1 AND COALESCE(project_id, '') = COALESCE(?2, ''))",
        params![id_or_name, project_id],
    )?;
    if n == 0 {
        return Err(CoreError::NotFound(format!("secret '{id_or_name}'")));
    }
    Ok(())
}

// ─── Capabilities (`/p/:token` & `/f/:token`) ──────────────────────────────

pub fn create_capability(
    conn: &Connection,
    project_id: &str,
    box_id: &str,
    kind: CapabilityKind,
    token_hash: &str,
    token_ciphertext: &[u8],
    token_nonce: &[u8],
    key_version: i64,
    expires_at: Option<i64>,
    max_uses: Option<i64>,
) -> CoreResult<CapabilityRecord> {
    let id = new_ulid();
    let now = now_ms();
    conn.execute(
        "INSERT INTO capabilities (id, project_id, box_id, kind, token_hash, token_ciphertext, token_nonce, key_version, slots_json, max_uses, use_count, expires_at, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, '{}', ?9, 0, ?10, ?11)",
        params![
            id,
            project_id,
            box_id,
            kind.as_str(),
            token_hash,
            token_ciphertext,
            token_nonce,
            key_version,
            max_uses,
            expires_at,
            now
        ],
    )?;
    get_capability_by_id(conn, &id)?.ok_or_else(|| CoreError::Internal("capability missing".into()))
}

fn map_capability_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<CapabilityRecord> {
    let kind_s: String = r.get(3)?;
    let slots_s: String = r.get(8)?;
    Ok(CapabilityRecord {
        id: r.get(0)?,
        project_id: r.get(1)?,
        box_id: r.get(2)?,
        kind: CapabilityKind::from_str(&kind_s),
        token_hash: r.get(4)?,
        token_ciphertext: r.get(5)?,
        token_nonce: r.get(6)?,
        key_version: r.get(7)?,
        slots: serde_json::from_str(&slots_s).unwrap_or_default(),
        max_uses: r.get(9)?,
        use_count: r.get(10)?,
        expires_at: r.get(11)?,
        revoked_at: r.get(12)?,
        created_at: r.get(13)?,
    })
}

pub fn get_capability_by_id(conn: &Connection, id: &str) -> CoreResult<Option<CapabilityRecord>> {
    conn.query_row(
        "SELECT id, project_id, box_id, kind, token_hash, token_ciphertext, token_nonce, key_version, slots_json, max_uses, use_count, expires_at, revoked_at, created_at
         FROM capabilities WHERE id = ?1",
        params![id],
        map_capability_row,
    )
    .optional()
    .map_err(Into::into)
}

pub fn lookup_active_capability_by_hash(
    conn: &Connection,
    token_hash: &str,
) -> CoreResult<Option<CapabilityRecord>> {
    let now = now_ms();
    conn.query_row(
        "SELECT id, project_id, box_id, kind, token_hash, token_ciphertext, token_nonce, key_version, slots_json, max_uses, use_count, expires_at, revoked_at, created_at
         FROM capabilities
         WHERE token_hash = ?1
           AND revoked_at IS NULL
           AND (expires_at IS NULL OR expires_at > ?2)
           AND (max_uses IS NULL OR use_count < max_uses)",
        params![token_hash, now],
        map_capability_row,
    )
    .optional()
    .map_err(Into::into)
}

pub fn list_box_capabilities(conn: &Connection, box_id: &str) -> CoreResult<Vec<CapabilityRecord>> {
    let mut stmt = conn.prepare(
        "SELECT id, project_id, box_id, kind, token_hash, token_ciphertext, token_nonce, key_version, slots_json, max_uses, use_count, expires_at, revoked_at, created_at
         FROM capabilities WHERE box_id = ?1 AND revoked_at IS NULL ORDER BY created_at DESC",
    )?;
    let rows = stmt.query_map(params![box_id], map_capability_row)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn update_capability_slots(
    conn: &Connection,
    cap_id: &str,
    slots: &HashMap<String, CapabilitySlotTarget>,
    expires_at: Option<i64>,
    max_uses: Option<i64>,
) -> CoreResult<()> {
    // Repointing to a historical version and claiming a prune batch compete
    // in the writer. Whichever transaction commits first determines eligibility.
    for target in slots.values() {
        let available: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM files f
                JOIN generations g ON g.id=f.generation_id
                JOIN capabilities c ON c.project_id=g.project_id AND c.box_id=g.box_id
                WHERE c.id=?1 AND f.id=?2 AND g.id=?3 AND g.lifecycle='committed' AND f.sha256=?4)",
            params![cap_id, target.file_id, target.generation_id, target.sha256],
            |r| r.get(0),
        )?;
        if !available {
            return Err(CoreError::PayloadPurged(target.file_id.clone()));
        }
    }
    let slots_json = serde_json::to_string(slots)?;
    let changed = conn.execute(
        "UPDATE capabilities SET slots_json = ?1, expires_at = ?2, max_uses = ?3 WHERE id = ?4 AND revoked_at IS NULL",
        params![slots_json, expires_at, max_uses, cap_id],
    )?;
    if changed == 0 {
        return Err(CoreError::Conflict("publication capability revoked".into()));
    }
    // Replace file_pins for this capability atomically
    conn.execute(
        "DELETE FROM file_pins WHERE holder_kind = 'capability' AND holder_id = ?1",
        params![cap_id],
    )?;
    let now = now_ms();
    let mut pinned = std::collections::HashSet::new();
    for target in slots.values() {
        if pinned.insert(target.generation_id.clone()) {
            conn.execute(
                "INSERT OR IGNORE INTO file_pins (generation_id, holder_kind, holder_id, created_at)
                 VALUES (?1, 'capability', ?2, ?3)",
                params![target.generation_id, cap_id, now],
            )?;
        }
    }
    Ok(())
}

pub fn increment_capability_use(conn: &Connection, cap_id: &str) -> CoreResult<()> {
    conn.execute(
        "UPDATE capabilities SET use_count = use_count + 1 WHERE id = ?1",
        params![cap_id],
    )?;
    Ok(())
}

pub fn revoke_capability(conn: &Connection, cap_id: &str) -> CoreResult<()> {
    let n = conn.execute(
        "UPDATE capabilities SET revoked_at = ?1 WHERE id = ?2 AND revoked_at IS NULL",
        params![now_ms(), cap_id],
    )?;
    if n == 0 {
        return Err(CoreError::NotFound(format!("capability '{cap_id}'")));
    }
    conn.execute(
        "DELETE FROM file_pins WHERE holder_kind = 'capability' AND holder_id = ?1",
        params![cap_id],
    )?;
    Ok(())
}

// ─── Timers ────────────────────────────────────────────────────────────────

pub fn sync_timer_schedule_from_config(
    conn: &Connection,
    box_id: &str,
    config: &serde_json::Value,
    box_enabled: bool,
) -> CoreResult<()> {
    let interval_ms = config
        .get("interval_ms")
        .and_then(|v| v.as_i64())
        .or_else(|| {
            config
                .get("interval_seconds")
                .and_then(|v| v.as_i64())
                .map(|s| s * 1000)
        })
        .unwrap_or(900_000)
        .max(1000);
    let offset_ms = config
        .get("offset_ms")
        .and_then(|v| v.as_i64())
        .or_else(|| {
            config
                .get("offset_seconds")
                .and_then(|v| v.as_i64())
                .map(|s| s * 1000)
        })
        .unwrap_or(0)
        .rem_euclid(interval_ms);
    let anchor_utc_ms = config
        .get("anchor_utc_ms")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let misfire_policy = config
        .get("misfire_policy")
        .and_then(|v| v.as_str())
        .map(MisfirePolicy::from_str)
        .unwrap_or(MisfirePolicy::Coalesce);
    let max_replay = config
        .get("max_replay")
        .and_then(|v| v.as_i64())
        .unwrap_or(5)
        .max(1);
    let cfg_enabled = config
        .get("enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let enabled = box_enabled && cfg_enabled;

    let now = now_ms();
    let next_due = if let Some(calendar) = crate::calendar::parse(config)? {
        calendar.after(now)?
    } else {
        crate::timer::next_tick_after(anchor_utc_ms, offset_ms, interval_ms, now)
    };

    let prev_ver: i64 = conn
        .query_row(
            "SELECT schedule_version FROM timer_schedules WHERE box_id = ?1",
            params![box_id],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(0);

    conn.execute(
        "INSERT INTO timer_schedules (box_id, schedule_version, interval_ms, offset_ms, anchor_utc_ms, misfire_policy, max_replay, next_due_ms, enabled)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(box_id) DO UPDATE SET
           schedule_version = excluded.schedule_version,
           interval_ms = excluded.interval_ms,
           offset_ms = excluded.offset_ms,
           anchor_utc_ms = excluded.anchor_utc_ms,
           misfire_policy = excluded.misfire_policy,
           max_replay = excluded.max_replay,
           next_due_ms = excluded.next_due_ms,
           enabled = excluded.enabled",
        params![
            box_id,
            prev_ver + 1,
            interval_ms,
            offset_ms,
            anchor_utc_ms,
            misfire_policy.as_str(),
            max_replay,
            next_due,
            if enabled { 1 } else { 0 }
        ],
    )?;
    Ok(())
}

pub fn list_due_timers(conn: &Connection, now_utc_ms: i64) -> CoreResult<Vec<TimerSchedule>> {
    let mut stmt = conn.prepare(
        "SELECT ts.box_id, ts.schedule_version, ts.interval_ms, ts.offset_ms, ts.anchor_utc_ms,
                ts.misfire_policy, ts.max_replay, ts.next_due_ms, ts.enabled
         FROM timer_schedules ts
         JOIN boxes b ON b.id = ts.box_id
         JOIN projects p ON p.id = b.project_id
         WHERE ts.enabled = 1 AND ts.next_due_ms <= ?1
           AND b.deleted_at IS NULL AND b.enabled = 1 AND p.archived_at IS NULL AND NOT EXISTS(SELECT 1 FROM project_state ps WHERE ps.project_id=p.id AND ps.paused=1)
         ORDER BY ts.next_due_ms ASC",
    )?;
    let rows = stmt.query_map(params![now_utc_ms], |r| {
        let mp: String = r.get(5)?;
        Ok(TimerSchedule {
            box_id: r.get(0)?,
            schedule_version: r.get(1)?,
            interval_ms: r.get(2)?,
            offset_ms: r.get(3)?,
            anchor_utc_ms: r.get(4)?,
            misfire_policy: MisfirePolicy::from_str(&mp),
            max_replay: r.get(6)?,
            next_due_ms: r.get(7)?,
            enabled: r.get::<_, i64>(8)? != 0,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn next_timer_due_ms(conn: &Connection) -> CoreResult<Option<i64>> {
    conn.query_row(
        "SELECT MIN(ts.next_due_ms)
         FROM timer_schedules ts
         JOIN boxes b ON b.id = ts.box_id
         JOIN projects p ON p.id = b.project_id
         WHERE ts.enabled = 1 AND b.deleted_at IS NULL AND b.enabled = 1 AND p.archived_at IS NULL AND NOT EXISTS(SELECT 1 FROM project_state ps WHERE ps.project_id=p.id AND ps.paused=1)",
        [],
        |r| r.get(0),
    )
    .optional()
    .map(|opt| opt.flatten())
    .map_err(Into::into)
}

// ─── AI Cache ──────────────────────────────────────────────────────────────

pub fn lookup_ai_cache(conn: &Connection, cache_key: &str) -> CoreResult<Option<String>> {
    let now = now_ms();
    conn.query_row(
        "SELECT c.generation_id
         FROM ai_cache c
         JOIN generations g ON g.id = c.generation_id
         WHERE c.cache_key = ?1 AND c.expires_at_ms > ?2 AND g.lifecycle = 'committed'",
        params![cache_key, now],
        |r| r.get(0),
    )
    .optional()
    .map_err(Into::into)
}

pub fn write_ai_cache(
    conn: &Connection,
    cache_key: &str,
    box_id: &str,
    generation_id: &str,
    ttl_seconds: i64,
) -> CoreResult<()> {
    let now = now_ms();
    let exp = now + ttl_seconds * 1000;
    conn.execute(
        "INSERT INTO ai_cache (cache_key, box_id, generation_id, expires_at_ms, created_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(cache_key) DO UPDATE SET generation_id = excluded.generation_id, expires_at_ms = excluded.expires_at_ms",
        params![cache_key, box_id, generation_id, exp, now],
    )?;
    Ok(())
}
