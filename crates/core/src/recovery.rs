use crate::db::{queries, Database};
use crate::engine::Engine;
use crate::error::{CoreError, CoreResult};
use crate::fs_store::{compute_file_sha256, fast_clone_file, FileStore};
use crate::{new_ulid, now_ms};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryReport {
    pub lost_attempts_reconciled: usize,
    pub orphan_staging_removed: usize,
    pub orphan_store_removed: usize,
    pub corrupt_generations_marked: usize,
    pub restored_paused: bool,
}

/// Startup recovery sequence (SPEC.md Section 10).
pub async fn run_startup_recovery(engine: &Engine) -> CoreResult<RecoveryReport> {
    use crate::app_contract::{AppError, RetryDecision};
    crate::prune::recover(engine).await?;
    let boot_id = engine.boot_id.clone();
    let apps = engine.apps.clone();
    let (lost_count, committed_rels, active_box_ids, restored_paused) = engine
        .db
        .write(move |conn| {
            queries::set_system_state(conn, "boot_id", &serde_json::json!(boot_id))?;

            let now = now_ms();
            // Retain pins only when replaying the same logical execution.
            let mut stmt = conn.prepare(
                "SELECT a.id, a.execution_id, e.project_id, e.box_id
                 FROM attempts a
                 JOIN executions e ON e.id = a.execution_id
                 WHERE a.state = 'running' AND a.boot_id != ?1",
            )?;
            let lost: Vec<(String, String, String, String)> = stmt
                .query_map(params![boot_id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;

            for (aid, eid, pid, bid) in &lost {
                let (app, config_id, attempt_no): (String,String,i64) = conn.query_row(
                    "SELECT b.app_id,e.config_version_id,a.attempt_no FROM attempts a
                     JOIN executions e ON e.id=a.execution_id JOIN boxes b ON b.id=e.box_id WHERE a.id=?1",
                    [aid], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
                let cfg = queries::get_config_version(conn, &config_id)?;
                // Only an immutable, admitted revision is safe to replay.
                let saved_assets:bool=conn.query_row("SELECT EXISTS(SELECT 1 FROM asset_snapshots WHERE owner=?1)", [eid], |r|r.get(0))?;
                let guarded=crate::engine::effect_pending(conn,aid)? ||
                    matches!(app.as_str(),"ai_prompt"|"ai_search") ||
                    (app=="fetch_data" && (!cfg["method"].as_str().unwrap_or("GET").eq_ignore_ascii_case("GET") || cfg["billable"]==true));
                let decision = match apps.get(&app) {
                    _ if guarded => RetryDecision::UncertainOutcome,
                    Some(_) if app == "asset_table" && saved_assets => RetryDecision::RetryAfterMs(0),
                    Some(handler) if app != "asset_table" => handler.retry_policy(&cfg, &AppError::Transient {
                        code:"process_restarted".into(), message:"interrupted on restart".into(), retry_after_ms:None
                    }),
                    _ => RetryDecision::NoRetry,
                };
                let replay = matches!(decision,RetryDecision::RetryAfterMs(_)) && attempt_no < 3
                    && queries::get_box(conn,bid)?.is_some_and(|b| b.enabled);
                let code = if matches!(decision,RetryDecision::UncertainOutcome) {
                    "outcome_uncertain"
                } else { "process_restarted" };
                conn.execute(
                    "UPDATE attempts SET state = 'lost', finished_at = ?1, error_code = 'process_restarted' WHERE id = ?2",
                    params![now, aid],
                )?;
                conn.execute("UPDATE boxes SET fence=fence+1 WHERE id=?1",[bid])?;
                if replay {
                    conn.execute("UPDATE executions SET state='queued' WHERE id=?1 AND state='running'",[eid])?;
                } else {
                    conn.execute(
                        "UPDATE executions SET state = 'failed', finished_at = ?1, error_code = ?3, error_detail = 'interrupted by host/process restart'
                         WHERE id = ?2 AND state = 'running'",
                        params![now, eid, code],
                    )?;
                    conn.execute(
                        "DELETE FROM file_pins WHERE holder_kind = 'execution' AND holder_id = ?1",
                        params![eid],
                    )?;
                }
                queries::append_event(
                    conn,
                    pid,
                    Some(bid),
                    Some(eid),
                    Some(aid),
                    None,
                    "attempt.lost_on_restart",
                    None,
                    None,
                    &serde_json::json!({ "new_boot_id": boot_id, "requeued":replay, "code":code }),
                )?;
            }

            // Collect all committed generation paths & active boxes for orphan scan
            let mut g_stmt = conn.prepare(
                "SELECT id, rel_path, manifest_sha256, lifecycle FROM generations WHERE lifecycle IN ('committed', 'deleting','corrupt')",
            )?;
            let gens: Vec<(String, String, String, String)> = g_stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<Result<Vec<_>, _>>()?;

            let mut b_stmt = conn.prepare("SELECT id FROM boxes WHERE deleted_at IS NULL
                UNION SELECT substr(rel_path,8,26) FROM asset_evidence WHERE rel_path LIKE 'drafts/%' ")?;
            let boxes: HashSet<String> = b_stmt
                .query_map([], |r| r.get(0))?
                .collect::<Result<HashSet<_>, _>>()?;

            let rp = queries::is_restored_paused(conn)?;
            Ok((lost.len(), gens, boxes, rp))
        })
        .await?;

    // Remove all leftover staging directories from previous boot
    let mut orphan_staging_removed = 0;
    let staging_root = engine.fs_store.root().join("staging");
    if let Ok(entries) = fs::read_dir(&staging_root) {
        for entry in entries.flatten() {
            if fs::remove_dir_all(entry.path()).is_ok() {
                orphan_staging_removed += 1;
            }
        }
    }

    // Remove drafts belonging to tombstoned boxes
    let drafts_root = engine.fs_store.root().join("drafts");
    if let Ok(entries) = fs::read_dir(&drafts_root) {
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str() {
                if !active_box_ids.contains(name) {
                    let _ = fs::remove_dir_all(entry.path());
                }
            }
        }
    }

    // Verify committed generation directories exist; remove unreferenced store directories
    let known_rels: HashSet<String> = committed_rels.iter().map(|(_, r, ..)| r.clone()).collect();
    let mut corrupt_ids = Vec::new();
    for (gid, rel, sha, lifecycle) in &committed_rels {
        if lifecycle != "committed" {
            continue;
        }
        let manifest = engine.fs_store.resolve_rel(rel).join("manifest.json");
        if !compute_file_sha256(&manifest).is_ok_and(|actual| actual == *sha)
            || !engine
                .fs_store
                .verify_generation_files(rel)
                .unwrap_or(false)
        {
            corrupt_ids.push(gid.clone());
        }
    }

    let mut orphan_store_removed = 0;
    let store_root = engine.fs_store.root().join("store");
    if let Ok(projects) = fs::read_dir(&store_root) {
        for p_entry in projects.flatten() {
            if !p_entry.file_type()?.is_dir() {
                continue;
            }
            let p_name = p_entry.file_name().to_string_lossy().to_string();
            if let Ok(boxes) = fs::read_dir(p_entry.path()) {
                for b_entry in boxes.flatten() {
                    if !b_entry.file_type()?.is_dir() {
                        continue;
                    }
                    let b_name = b_entry.file_name().to_string_lossy().to_string();
                    if let Ok(gens) = fs::read_dir(b_entry.path()) {
                        for g_entry in gens.flatten() {
                            let g_name = g_entry.file_name().to_string_lossy().to_string();
                            let rel = format!("store/{p_name}/{b_name}/{g_name}");
                            if !known_rels.contains(&rel) {
                                if engine.fs_store.remove_generation_dir(&rel).is_ok() {
                                    orphan_store_removed += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let corrupt_count = corrupt_ids.len();
    if !corrupt_ids.is_empty() {
        engine
            .db
            .write(move |conn| {
                for gid in corrupt_ids {
                    conn.execute("UPDATE boxes SET current_generation_id=NULL WHERE current_generation_id=?1",[&gid])?;
                    conn.execute("UPDATE boxes SET last_success_generation_id=NULL WHERE last_success_generation_id=?1",[&gid])?;
                    conn.execute("DELETE FROM ai_cache WHERE generation_id=?1",[&gid])?;
                    conn.execute(
                        "UPDATE generations SET lifecycle = 'corrupt' WHERE id = ?1",
                        params![gid],
                    )?;
                }
                Ok(())
            })
            .await?;
    }

    Ok(RecoveryReport {
        lost_attempts_reconciled: lost_count,
        orphan_staging_removed,
        orphan_store_removed,
        corrupt_generations_marked: corrupt_count,
        restored_paused,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupManifest {
    pub backup_id: String,
    pub created_at_ms: i64,
    pub sqlite_sha256: String,
    pub generations: Vec<BackupGenEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BackupGenEntry {
    pub generation_id: String,
    pub rel_path: String,
    pub files: Vec<(String, String)>, // (rel_path, sha256)
}

fn snapshot_entries(path: &Path) -> CoreResult<Vec<BackupGenEntry>> {
    let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut generations = db.prepare(
        "SELECT id, rel_path, manifest_sha256 FROM generations WHERE lifecycle = 'committed' ORDER BY id",
    )?;
    let mut files = db
        .prepare("SELECT rel_path, sha256 FROM files WHERE generation_id = ?1 ORDER BY rel_path")?;
    let mut rows = generations.query([])?;
    let mut entries = Vec::new();
    while let Some(row) = rows.next()? {
        let generation_id: String = row.get(0)?;
        let rel_path: String = row.get(1)?;
        let mut files = files
            .query_map([&generation_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        files.push((format!("{rel_path}/manifest.json"), row.get(2)?));
        files.sort();
        let dir = Path::new(&rel_path);
        if !dir.starts_with("store")
            || dir.components().count() != 4
            || !dir
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
            || dir.file_name() != Some(generation_id.as_ref())
            || files
                .iter()
                .any(|(p, _)| Path::new(p).parent() != Some(dir))
        {
            return Err(CoreError::Validation(
                "invalid backup generation path".into(),
            ));
        }
        entries.push(BackupGenEntry {
            generation_id,
            rel_path,
            files,
        });
    }
    Ok(entries)
}

// These paths remain immutable for the lifetime of the corresponding input
// snapshot. SQLite is the inventory so no second manifest can omit an input.
fn draft_entries(path: &Path) -> CoreResult<Vec<(String, String)>> {
    use crate::fs_store::validate_ulid_segment;
    let c = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    if !c
        .prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name='asset_evidence'")?
        .exists([])?
    {
        return Ok(Vec::new()); // older backup
    }
    let mut stmt = c.prepare(
        "SELECT rel_path,sha256 FROM asset_drafts WHERE op='upsert' AND rel_path LIKE 'drafts/%'
        UNION SELECT rel_path,sha256 FROM asset_evidence WHERE rel_path LIKE 'drafts/%' ORDER BY rel_path",
    )?;
    let mut entries = Vec::new();
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let rel: String = row.get(0)?;
        if let ["drafts", bid, file] = rel.split('/').collect::<Vec<_>>().as_slice() {
            validate_ulid_segment(bid)?;
            validate_ulid_segment(file.strip_suffix(".part").unwrap_or(""))?;
        } else {
            return Err(CoreError::Validation(
                "invalid draft path in snapshot".into(),
            ));
        }
        entries.push((rel, row.get(1)?));
    }
    Ok(entries)
}

fn copy_drafts(src: &Path, dst: &Path, files: &[(String, String)]) -> CoreResult<()> {
    for (rel, expected) in files {
        let from = src.join(rel);
        let dp = dst.join(rel);
        if !from.symlink_metadata()?.is_file() {
            return Err(CoreError::Validation("invalid draft file".into()));
        }
        if let Some(parent) = dp.parent() {
            fs::create_dir_all(parent)?
        }
        fast_clone_file(&from, &dp)?;
        if compute_file_sha256(&dp)? != *expected {
            return Err(CoreError::Validation(format!(
                "draft checksum mismatch for '{rel}'"
            )));
        }
    }
    Ok(())
}

/// Consistent online SQLite backup + GC pin barrier + immutable file copy (SPEC.md Section 10).
pub async fn create_online_backup(
    db: &Database,
    fs_store: &FileStore,
    gc_barrier: &tokio::sync::RwLock<()>,
    dest_dir: &Path,
) -> CoreResult<BackupManifest> {
    if dest_dir.exists() && fs::read_dir(dest_dir)?.next().is_some() {
        return Err(CoreError::Conflict(
            "backup destination is not empty".into(),
        ));
    }
    fs::create_dir_all(dest_dir)?;
    let backup_id = new_ulid();
    let db_snap_path = dest_dir.join("auto.sqlite3");

    // Step 1-3: Hold short GC write barrier while taking online SQLite snapshot and pinning referenced generations
    let (gens_to_copy, pin_holder_id) = {
        let _write_guard = gc_barrier.write().await;
        let src_path = db.db_path().to_path_buf();
        let dst_path = db_snap_path.clone();

        tokio::task::spawn_blocking(move || -> CoreResult<()> {
            let src = Connection::open(&src_path)?;
            let mut dst = Connection::open(&dst_path)?;
            let backup = rusqlite::backup::Backup::new(&src, &mut dst)?;
            backup.run_to_completion(100, Duration::from_millis(5), None)?;
            Ok(())
        })
        .await
        .map_err(|e| CoreError::Internal(e.to_string()))??;

        // Read snapshot to enumerate all committed generations
        let gens = snapshot_entries(&db_snap_path)?;

        // Insert temporary backup pins into live DB before releasing GC barrier
        let bid = backup_id.clone();
        let gids: Vec<String> = gens.iter().map(|g| g.generation_id.clone()).collect();
        db.write(move |conn| {
            let now = now_ms();
            for gid in gids {
                conn.execute(
                    "INSERT OR IGNORE INTO file_pins (generation_id, holder_kind, holder_id, created_at)
                     VALUES (?1, 'backup', ?2, ?3)",
                    params![gid, bid, now],
                )?;
            }
            Ok(())
        })
        .await?;

        (gens, backup_id.clone())
    };

    // Step 4: Copy immutable files outside GC barrier (normal execution continues uninterrupted!)
    let result = (|| -> CoreResult<BackupManifest> {
        for entry in &gens_to_copy {
            fs::create_dir_all(dest_dir.join(&entry.rel_path))?;
            for (rel, expected) in &entry.files {
                let dp = dest_dir.join(rel);
                fast_clone_file(&fs_store.resolve_rel(rel), &dp)?;
                if compute_file_sha256(&dp)? != *expected {
                    return Err(CoreError::Validation(format!(
                        "backup file checksum mismatch for '{rel}'"
                    )));
                }
            }
        }

        copy_drafts(fs_store.root(), dest_dir, &draft_entries(&db_snap_path)?)?;
        let sqlite_sha256 = compute_file_sha256(&db_snap_path)?;
        let manifest = BackupManifest {
            backup_id: backup_id.clone(),
            created_at_ms: now_ms(),
            sqlite_sha256,
            generations: gens_to_copy,
        };

        let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
        let mut mf = File::create(dest_dir.join("backup_manifest.json"))?;
        mf.write_all(&manifest_bytes)?;
        mf.sync_all()?;
        Ok(manifest)
    })();

    // Step 5: Release backup pins
    db.write(move |conn| {
        conn.execute(
            "DELETE FROM file_pins WHERE holder_kind = 'backup' AND holder_id = ?1",
            params![pin_holder_id],
        )?;
        Ok(())
    })
    .await?;

    result
}

/// Restore a verified backup into a fresh data directory and arm `restored_paused = true`.
pub fn restore_backup(backup_dir: &Path, target_data_dir: &Path) -> CoreResult<BackupManifest> {
    if target_data_dir.exists() && fs::read_dir(target_data_dir)?.next().is_some() {
        return Err(CoreError::Conflict(
            "restore destination is not empty".into(),
        ));
    }
    let manifest_raw = fs::read(backup_dir.join("backup_manifest.json"))?;
    let mut manifest: BackupManifest = serde_json::from_slice(&manifest_raw)?;

    // Verify SQLite snapshot checksum
    let src_db = backup_dir.join("auto.sqlite3");
    let actual_db_sha = compute_file_sha256(&src_db)?;
    if actual_db_sha != manifest.sqlite_sha256 {
        return Err(CoreError::Validation(
            "backup SQLite checksum mismatch — archive may be corrupt".into(),
        ));
    }

    // Older manifests used filesystem order. Compare complete sorted inventories.
    manifest
        .generations
        .sort_by(|a, b| a.generation_id.cmp(&b.generation_id));
    for entry in &mut manifest.generations {
        entry.files.sort();
    }
    if manifest.generations != snapshot_entries(&src_db)? {
        return Err(CoreError::Validation(
            "backup inventory differs from SQLite snapshot".into(),
        ));
    }
    // Verify every file checksum before touching target
    for gen in &manifest.generations {
        for (rel, expected_sha) in &gen.files {
            let p = backup_dir.join(rel);
            let actual = compute_file_sha256(&p)?;
            if actual != *expected_sha {
                return Err(CoreError::Validation(format!(
                    "backup file checksum mismatch for '{rel}'"
                )));
            }
        }
    }

    let drafts = draft_entries(&src_db)?;
    for (rel, sha) in &drafts {
        if compute_file_sha256(&backup_dir.join(rel))? != *sha {
            return Err(CoreError::Validation(format!(
                "backup draft checksum mismatch for '{rel}'"
            )));
        }
    }
    fs::create_dir_all(target_data_dir.join("staging"))?;
    fs::create_dir_all(target_data_dir.join("drafts"))?;
    fs::create_dir_all(target_data_dir.join("store"))?;
    fs::create_dir_all(target_data_dir.join("backups"))?;

    copy_drafts(backup_dir, target_data_dir, &drafts)?;
    let dst_db = target_data_dir.join("auto.sqlite3");

    for gen in &manifest.generations {
        fs::create_dir_all(target_data_dir.join(&gen.rel_path))?;
        for (rel, _) in &gen.files {
            let sp = backup_dir.join(rel);
            let dp = target_data_dir.join(rel);
            if let Some(parent) = dp.parent() {
                fs::create_dir_all(parent)?;
            }
            fast_clone_file(&sp, &dp)?;
        }
    }

    // Reconcile in-progress attempts as interrupted and set `restored_paused = true`
    // Publish the database only after every file is copied and pause is durable.
    let tmp = target_data_dir.join("restore.sqlite3.tmp");
    fs::copy(&src_db, &tmp)?;
    let mut db = Connection::open(&tmp)?;
    db.execute_batch("PRAGMA journal_mode=DELETE")?;
    let conn = db.transaction()?;
    let now = now_ms();
    conn.execute(
        "UPDATE attempts SET state = 'lost', finished_at = ?1, error_code = 'restored_from_backup' WHERE state = 'running'",
        params![now],
    )?;
    conn.execute(
        "UPDATE executions SET state = 'failed', finished_at = ?1, error_code = 'restored_from_backup' WHERE state = 'running'",
        params![now],
    )?;
    if conn
        .prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name='external_effects'")?
        .exists([])?
    {
        conn.execute("UPDATE executions SET error_code='outcome_uncertain' WHERE error_code='restored_from_backup' AND id IN (SELECT execution_id FROM external_effects WHERE state='outcome_uncertain')",[])?;
    }
    conn.execute(
        "UPDATE sessions SET revoked_at=? WHERE revoked_at IS NULL",
        [now],
    )?;
    queries::set_system_state(&conn, "restored_paused", &serde_json::json!(true))?;
    conn.execute("DELETE FROM file_pins WHERE holder_kind='backup' OR
        (holder_kind='execution' AND holder_id IN (SELECT id FROM executions WHERE error_code IN ('restored_from_backup','outcome_uncertain')))",[])?;
    conn.commit()?;
    drop(db);
    fs::rename(tmp, dst_db)?;

    Ok(manifest)
}

/// Clear `restored_paused` after operator review so timers, outbox, and capabilities resume.
pub fn resume_restored_host(data_dir: &Path) -> CoreResult<()> {
    let conn = Connection::open(data_dir.join("auto.sqlite3"))?;
    queries::set_system_state(&conn, "restored_paused", &serde_json::json!(false))?;
    Ok(())
}

/// Archive aged SQLite events to a compressed `.jsonl.zst` segment before pruning hot rows.
pub async fn archive_old_events(
    db: &Database,
    older_than_days: i64,
    out_dir: &Path,
) -> CoreResult<(usize, String)> {
    fs::create_dir_all(out_dir)?;
    let cutoff = now_ms() - older_than_days.max(1) * 86_400_000;

    let rows: Vec<crate::model::EventRecord> = db.read(|conn| {
        let mut stmt = conn.prepare(
            "SELECT seq, project_id, box_id, execution_id, attempt_id, actor_user_id, event_type, trace_id, causation_id, detail_json, created_at_ms
             FROM events WHERE created_at_ms < ?1 ORDER BY seq ASC",
        )?;
        let iter = stmt.query_map(params![cutoff], |r| {
            let d: String = r.get(9)?;
            Ok(crate::model::EventRecord {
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
        })?;
        Ok(iter.collect::<Result<Vec<_>, _>>()?)
    })?;

    if rows.is_empty() {
        return Ok((0, String::new()));
    }

    let min_seq = rows.first().unwrap().seq;
    let max_seq = rows.last().unwrap().seq;
    let filename = format!("events-{min_seq}-{max_seq}.jsonl.zst");
    let out_path = out_dir.join(&filename);

    {
        let file = File::create(&out_path)?;
        let mut enc = zstd::Encoder::new(file, 3)?;
        for ev in &rows {
            let line = serde_json::to_string(ev)?;
            writeln!(enc, "{line}")?;
        }
        let file = enc.finish()?;
        file.sync_all()?;
    }

    let count = rows.len();
    db.write(move |conn| {
        conn.execute(
            "DELETE FROM events WHERE seq >= ?1 AND seq <= ?2",
            params![min_seq, max_seq],
        )?;
        Ok(())
    })
    .await?;

    Ok((count, out_path.display().to_string()))
}
