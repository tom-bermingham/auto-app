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
    let boot_id = engine.boot_id.clone();
    let (lost_count, committed_rels, active_box_ids, restored_paused) = engine
        .db
        .write(move |conn| {
            queries::set_system_state(conn, "boot_id", &serde_json::json!(boot_id))?;

            let now = now_ms();
            // Mark any attempts left `running` from prior boot as `lost` and fail their executions cleanly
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
                conn.execute(
                    "UPDATE attempts SET state = 'lost', finished_at = ?1, error_code = 'process_restarted' WHERE id = ?2",
                    params![now, aid],
                )?;
                conn.execute(
                    "UPDATE executions SET state = 'failed', finished_at = ?1, error_code = 'process_restarted', error_detail = 'interrupted by host/process restart'
                     WHERE id = ?2 AND state = 'running'",
                    params![now, eid],
                )?;
                conn.execute(
                    "DELETE FROM file_pins WHERE holder_kind = 'execution' AND holder_id = ?1",
                    params![eid],
                )?;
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
                    &serde_json::json!({ "new_boot_id": boot_id }),
                )?;
            }

            // Collect all committed generation paths & active boxes for orphan scan
            let mut g_stmt = conn.prepare(
                "SELECT id, rel_path FROM generations WHERE lifecycle IN ('committed', 'deleting')",
            )?;
            let gens: Vec<(String, String)> = g_stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<Vec<_>, _>>()?;

            let mut b_stmt = conn.prepare("SELECT id FROM boxes WHERE deleted_at IS NULL")?;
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
    let known_rels: HashSet<String> = committed_rels.iter().map(|(_, r)| r.clone()).collect();
    let mut corrupt_ids = Vec::new();
    for (gid, rel) in &committed_rels {
        match engine.fs_store.verify_generation_files(rel) {
            Ok(true) => {}
            _ => corrupt_ids.push(gid.clone()),
        }
    }

    let mut orphan_store_removed = 0;
    let store_root = engine.fs_store.root().join("store");
    if let Ok(projects) = fs::read_dir(&store_root) {
        for p_entry in projects.flatten() {
            let p_name = p_entry.file_name().to_string_lossy().to_string();
            if let Ok(boxes) = fs::read_dir(p_entry.path()) {
                for b_entry in boxes.flatten() {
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupGenEntry {
    pub generation_id: String,
    pub rel_path: String,
    pub files: Vec<(String, String)>, // (rel_path, sha256)
}

/// Consistent online SQLite backup + GC pin barrier + immutable file copy (SPEC.md Section 10).
pub async fn create_online_backup(
    db: &Database,
    fs_store: &FileStore,
    gc_barrier: &tokio::sync::RwLock<()>,
    dest_dir: &Path,
) -> CoreResult<BackupManifest> {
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
        let snap_conn = Connection::open(&db_snap_path)?;
        let mut stmt = snap_conn.prepare(
            "SELECT id, rel_path FROM generations WHERE lifecycle = 'committed'",
        )?;
        let gens: Vec<(String, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;

        // Insert temporary backup pins into live DB before releasing GC barrier
        let bid = backup_id.clone();
        let gids: Vec<String> = gens.iter().map(|(id, _)| id.clone()).collect();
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
    let mut entries = Vec::with_capacity(gens_to_copy.len());
    for (gid, rel_path) in gens_to_copy {
        let src_dir = fs_store.resolve_rel(&rel_path);
        let dst_dir = dest_dir.join(&rel_path);
        fs::create_dir_all(&dst_dir)?;
        let mut copied_files = Vec::new();
        if let Ok(rd) = fs::read_dir(&src_dir) {
            for ent in rd.flatten() {
                let fname = ent.file_name().to_string_lossy().to_string();
                let sp = ent.path();
                let dp = dst_dir.join(&fname);
                fast_clone_file(&sp, &dp)?;
                let sha = compute_file_sha256(&dp)?;
                copied_files.push((format!("{rel_path}/{fname}"), sha));
            }
        }
        entries.push(BackupGenEntry {
            generation_id: gid,
            rel_path,
            files: copied_files,
        });
    }

    let sqlite_sha256 = compute_file_sha256(&db_snap_path)?;
    let manifest = BackupManifest {
        backup_id: backup_id.clone(),
        created_at_ms: now_ms(),
        sqlite_sha256,
        generations: entries,
    };

    let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
    let mut mf = File::create(dest_dir.join("backup_manifest.json"))?;
    mf.write_all(&manifest_bytes)?;
    mf.sync_all()?;

    // Step 5: Release backup pins
    db.write(move |conn| {
        conn.execute(
            "DELETE FROM file_pins WHERE holder_kind = 'backup' AND holder_id = ?1",
            params![pin_holder_id],
        )?;
        Ok(())
    })
    .await?;

    Ok(manifest)
}

/// Restore a verified backup into a fresh data directory and arm `restored_paused = true`.
pub fn restore_backup(backup_dir: &Path, target_data_dir: &Path) -> CoreResult<BackupManifest> {
    let manifest_raw = fs::read(backup_dir.join("backup_manifest.json"))?;
    let manifest: BackupManifest = serde_json::from_slice(&manifest_raw)?;

    // Verify SQLite snapshot checksum
    let src_db = backup_dir.join("auto.sqlite3");
    let actual_db_sha = compute_file_sha256(&src_db)?;
    if actual_db_sha != manifest.sqlite_sha256 {
        return Err(CoreError::Validation(
            "backup SQLite checksum mismatch — archive may be corrupt".into(),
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

    fs::create_dir_all(target_data_dir.join("staging"))?;
    fs::create_dir_all(target_data_dir.join("drafts"))?;
    fs::create_dir_all(target_data_dir.join("store"))?;
    fs::create_dir_all(target_data_dir.join("backups"))?;

    let dst_db = target_data_dir.join("auto.sqlite3");
    fs::copy(&src_db, &dst_db)?;

    for gen in &manifest.generations {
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
    let conn = Connection::open(&dst_db)?;
    let now = now_ms();
    conn.execute(
        "UPDATE attempts SET state = 'lost', finished_at = ?1, error_code = 'restored_from_backup' WHERE state = 'running'",
        params![now],
    )?;
    conn.execute(
        "UPDATE executions SET state = 'failed', finished_at = ?1, error_code = 'restored_from_backup' WHERE state = 'running'",
        params![now],
    )?;
    queries::set_system_state(&conn, "restored_paused", &serde_json::json!(true))?;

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
