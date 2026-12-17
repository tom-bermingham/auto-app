use crate::db::apply_pragmas;
use crate::error::{CoreError, CoreResult};
use crate::DurabilityMode;
use crossbeam_channel::{bounded, Sender};
use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

type Reply = Box<dyn FnOnce() + Send>;
type BoxedWriteTask = Box<dyn FnOnce(&Connection) -> CoreResult<Reply> + Send>;

fn task<T: Send + 'static>(
    f: impl FnOnce(&Connection) -> CoreResult<T> + Send + 'static,
    reply: impl FnOnce(CoreResult<T>) + Send + 'static,
) -> BoxedWriteTask {
    Box::new(move |conn| {
        conn.execute_batch("SAVEPOINT op_guard")?;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let out = f(conn)?;
            crate::history::flush(conn)?;
            Ok(out)
        }))
        .unwrap_or_else(|_| Err(CoreError::Internal("writer operation panicked".into())));
        if result.is_err() {
            conn.execute_batch("ROLLBACK TO op_guard")?;
        }
        conn.execute_batch("RELEASE op_guard")?;
        Ok(Box::new(move || reply(result)))
    })
}

fn commit_batch(conn: &Connection, batch: &mut Vec<BoxedWriteTask>) -> CoreResult<()> {
    let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
    let replies = batch
        .drain(..)
        .map(|op| op(&tx))
        .collect::<CoreResult<Vec<_>>>()?;
    tx.commit()?;
    // Dropping unsent replies on transaction failure fails every waiter closed.
    for reply in replies {
        reply();
    }
    Ok(())
}

enum WriterMsg {
    Task(BoxedWriteTask),
    Shutdown,
}

#[derive(Default)]
struct WriterStats {
    batches_committed: AtomicU64,
    ops_committed: AtomicU64,
    last_batch_size: AtomicU64,
    last_commit_us: AtomicU64,
    total_commit_us: AtomicU64,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct WriterStatsSnapshot {
    pub batches_committed: u64,
    pub ops_committed: u64,
    pub last_batch_size: u64,
    pub last_commit_us: u64,
    pub avg_commit_us: u64,
}

/// Dedicated single-writer SQLite OS thread with Group-Commit batching.
///
/// - When idle: commits the first arriving operation immediately (**0 µs wait**).
/// - Under concurrent fan-out load: drains up to `max_batch` queued operations
///   within `window_us` into a single `BEGIN IMMEDIATE ... COMMIT` WAL transaction,
///   amortizing `fsync` across dozens of concurrent box completions.
pub struct GroupCommitWriter {
    tx: Sender<WriterMsg>,
    stats: Arc<WriterStats>,
    handle: parking_lot::Mutex<Option<JoinHandle<()>>>,
}

impl GroupCommitWriter {
    pub fn spawn(
        db_path: PathBuf,
        durability: DurabilityMode,
        max_batch: usize,
        window_us: u64,
    ) -> CoreResult<Self> {
        let (tx, rx) = bounded::<WriterMsg>(4096);
        let stats = Arc::new(WriterStats::default());
        let stats_clone = stats.clone();

        // Verify connection opens before returning
        let conn = Connection::open(&db_path)?;
        apply_pragmas(&conn, durability)?;

        let handle = thread::Builder::new()
            .name("auto-sqlite-writer".into())
            .spawn(move || {
                let mut batch: Vec<BoxedWriteTask> = Vec::with_capacity(max_batch.max(1));
                let window = Duration::from_micros(window_us);

                loop {
                    // Block waiting for first message
                    let first = match rx.recv() {
                        Ok(WriterMsg::Task(t)) => t,
                        Ok(WriterMsg::Shutdown) | Err(_) => break,
                    };
                    batch.clear();
                    batch.push(first);

                    // Non-blocking drain of already-queued items immediately
                    let mut should_shutdown = false;
                    while batch.len() < max_batch {
                        match rx.try_recv() {
                            Ok(WriterMsg::Task(t)) => batch.push(t),
                            Ok(WriterMsg::Shutdown) => {
                                should_shutdown = true;
                                break;
                            }
                            Err(_) => break,
                        }
                    }

                    // If we saw concurrency (>1 item queued) and have room, allow brief coalesce window
                    if !should_shutdown
                        && batch.len() > 1
                        && batch.len() < max_batch
                        && window_us > 0
                    {
                        let deadline = Instant::now() + window;
                        while batch.len() < max_batch {
                            let rem = deadline.saturating_duration_since(Instant::now());
                            if rem.is_zero() {
                                break;
                            }
                            match rx.recv_timeout(rem) {
                                Ok(WriterMsg::Task(t)) => batch.push(t),
                                Ok(WriterMsg::Shutdown) => {
                                    should_shutdown = true;
                                    break;
                                }
                                Err(_) => break,
                            }
                        }
                    }

                    let batch_len = batch.len() as u64;
                    let t0 = Instant::now();

                    // Execute all tasks in one SQLite IMMEDIATE transaction using per-task savepoints
                    // so an individual task's validation/conflict error never rolls back sibling tasks!
                    if let Err(e) = commit_batch(&conn, &mut batch) {
                        tracing::error!("SQLite batch rolled back: {e}");
                        batch.clear();
                        if should_shutdown {
                            break;
                        }
                        continue;
                    }

                    let elapsed_us = t0.elapsed().as_micros() as u64;
                    stats_clone
                        .batches_committed
                        .fetch_add(1, Ordering::Relaxed);
                    stats_clone
                        .ops_committed
                        .fetch_add(batch_len, Ordering::Relaxed);
                    stats_clone
                        .last_batch_size
                        .store(batch_len, Ordering::Relaxed);
                    stats_clone
                        .last_commit_us
                        .store(elapsed_us, Ordering::Relaxed);
                    stats_clone
                        .total_commit_us
                        .fetch_add(elapsed_us, Ordering::Relaxed);

                    if should_shutdown {
                        break;
                    }
                }

                let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
            })
            .map_err(|e| CoreError::Internal(format!("failed spawning writer thread: {e}")))?;

        Ok(Self {
            tx,
            stats,
            handle: parking_lot::Mutex::new(Some(handle)),
        })
    }

    pub async fn submit<F, T>(&self, f: F) -> CoreResult<T>
    where
        F: FnOnce(&Connection) -> CoreResult<T> + Send + 'static,
        T: Send + 'static,
    {
        let (reply_tx, reply_rx) = oneshot::channel();
        let task = task(f, move |res| {
            let _ = reply_tx.send(res);
        });

        self.tx
            .send(WriterMsg::Task(task))
            .map_err(|_| CoreError::Internal("sqlite writer thread closed".into()))?;
        reply_rx
            .await
            .map_err(|_| CoreError::Internal("sqlite writer dropped reply".into()))?
    }

    pub fn submit_blocking<F, T>(&self, f: F) -> CoreResult<T>
    where
        F: FnOnce(&Connection) -> CoreResult<T> + Send + 'static,
        T: Send + 'static,
    {
        let (reply_tx, reply_rx) = crossbeam_channel::bounded(1);
        let task = task(f, move |res| {
            let _ = reply_tx.send(res);
        });
        self.tx
            .send(WriterMsg::Task(task))
            .map_err(|_| CoreError::Internal("sqlite writer thread closed".into()))?;
        reply_rx
            .recv()
            .map_err(|_| CoreError::Internal("sqlite writer dropped reply".into()))?
    }

    pub fn stats(&self) -> WriterStatsSnapshot {
        let batches = self.stats.batches_committed.load(Ordering::Relaxed);
        let ops = self.stats.ops_committed.load(Ordering::Relaxed);
        let total_us = self.stats.total_commit_us.load(Ordering::Relaxed);
        WriterStatsSnapshot {
            batches_committed: batches,
            ops_committed: ops,
            last_batch_size: self.stats.last_batch_size.load(Ordering::Relaxed),
            last_commit_us: self.stats.last_commit_us.load(Ordering::Relaxed),
            avg_commit_us: if batches > 0 { total_us / batches } else { 0 },
        }
    }

    pub fn shutdown(&self) {
        let _ = self.tx.send(WriterMsg::Shutdown);
        if let Some(h) = self.handle.lock().take() {
            let _ = h.join();
        }
    }
}

impl Drop for GroupCommitWriter {
    fn drop(&mut self) {
        self.shutdown();
    }
}
