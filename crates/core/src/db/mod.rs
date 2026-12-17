pub mod queries;
pub mod schema;
pub mod writer;

use crate::error::CoreResult;
use crate::DurabilityMode;
use r2d2::Pool;
use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use writer::GroupCommitWriter;

#[derive(Clone)]
pub struct Database {
    db_path: PathBuf,
    read_pool: Pool<SqliteConnectionManager>,
    writer: Arc<GroupCommitWriter>,
    durability: DurabilityMode,
}

impl Database {
    pub fn open(
        data_dir: &Path,
        durability: DurabilityMode,
        max_batch: usize,
        window_us: u64,
    ) -> CoreResult<Self> {
        std::fs::create_dir_all(data_dir)?;
        let db_path = data_dir.join("auto.sqlite3");

        // Run migrations on a fresh write connection first
        {
            let conn = Connection::open(&db_path)?;
            apply_pragmas(&conn, durability)?;
            schema::migrate(&conn)?;
        }

        // Open lock-free WAL read pool
        let dur_copy = durability;
        let manager = SqliteConnectionManager::file(&db_path).with_init(move |c| {
            apply_pragmas(c, dur_copy)?;
            c.execute_batch("PRAGMA query_only = ON;")?;
            Ok(())
        });
        let read_pool = Pool::builder()
            .max_size(16)
            .min_idle(Some(1))
            .build(manager)
            .map_err(|e| crate::error::CoreError::Internal(format!("read pool error: {e}")))?;

        // Launch dedicated single-writer group-commit thread
        let writer = GroupCommitWriter::spawn(db_path.clone(), durability, max_batch, window_us)?;

        Ok(Self {
            db_path,
            read_pool,
            writer: Arc::new(writer),
            durability,
        })
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn durability(&self) -> DurabilityMode {
        self.durability
    }

    pub fn read<F, T>(&self, f: F) -> CoreResult<T>
    where
        F: FnOnce(&Connection) -> CoreResult<T>,
    {
        let conn = self
            .read_pool
            .get()
            .map_err(|e| crate::error::CoreError::Internal(format!("db read pool: {e}")))?;
        f(&conn)
    }

    pub async fn write<F, T>(&self, f: F) -> CoreResult<T>
    where
        F: FnOnce(&Connection) -> CoreResult<T> + Send + 'static,
        T: Send + 'static,
    {
        self.writer.submit(f).await
    }

    pub fn write_blocking<F, T>(&self, f: F) -> CoreResult<T>
    where
        F: FnOnce(&Connection) -> CoreResult<T> + Send + 'static,
        T: Send + 'static,
    {
        self.writer.submit_blocking(f)
    }

    pub fn wal_size_bytes(&self) -> u64 {
        let wal = self.db_path.with_extension("sqlite3-wal");
        std::fs::metadata(wal).map(|m| m.len()).unwrap_or(0)
    }

    pub fn writer_stats(&self) -> writer::WriterStatsSnapshot {
        self.writer.stats()
    }

    pub async fn checkpoint_wal(&self) -> CoreResult<()> {
        // Checkpoints cannot run inside the group writer's IMMEDIATE transaction.
        let path = self.db_path.clone();
        tokio::task::spawn_blocking(move || {
            let conn = Connection::open(path)?;
            conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);")?;
            Ok(())
        })
        .await
        .map_err(|e| crate::error::CoreError::Internal(e.to_string()))?
    }

    pub fn shutdown(&self) {
        self.writer.shutdown();
    }
}

pub fn apply_pragmas(conn: &Connection, durability: DurabilityMode) -> rusqlite::Result<()> {
    let sync_mode = match durability {
        DurabilityMode::Strict => "FULL",
        DurabilityMode::Balanced => "FULL",
    };
    conn.execute_batch(&format!(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA foreign_keys = ON;
        PRAGMA busy_timeout = 5000;
        PRAGMA temp_store = MEMORY;
        PRAGMA cache_size = -65536;
        PRAGMA mmap_size = 268435456;
        PRAGMA synchronous = {sync_mode};
        PRAGMA fullfsync = ON;
        "
    ))
}
