use auto_apps::build_app_registry;
use auto_apps::transform::{compile_jaq_filter, eval_jaq_value};
use auto_core::db::{queries, Database};
use auto_core::engine::{Engine, RunRequest};
use auto_core::fs_store::{fast_clone_file, FileStore};
use auto_core::model::{EdgeKind, FanInPolicy, TriggerCause};
use auto_core::telemetry::{encode_node_state_batch, LatencyRing, NodeStateWire};
use auto_core::vault::Vault;
use auto_core::{CoreConfig, DurabilityMode};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct BenchOptions {
    pub dag_noop: bool,
    pub jaq: bool,
    pub sqlite: bool,
    pub reflink: bool,
    pub ws: bool,
    pub e2e: bool,
}

impl BenchOptions {
    pub fn all() -> Self {
        Self {
            dag_noop: true,
            jaq: true,
            sqlite: true,
            reflink: true,
            ws: true,
            e2e: true,
        }
    }
}

pub async fn run_benchmarks(opts: BenchOptions) -> anyhow::Result<()> {
    println!("==========================================================================");
    println!(" AUTO Bare-Metal Engine Benchmarks (SPEC.md Section 10)");
    println!("==========================================================================");

    if opts.jaq {
        bench_jaq()?;
    }
    if opts.reflink {
        bench_reflink()?;
    }
    if opts.sqlite {
        bench_sqlite().await?;
    }
    if opts.ws {
        bench_ws_binary_encoding()?;
    }
    if opts.dag_noop || opts.e2e {
        bench_dag_and_e2e(opts.dag_noop, opts.e2e).await?;
    }

    println!("==========================================================================");
    Ok(())
}

fn bench_jaq() -> anyhow::Result<()> {
    let items: Vec<_> = (0..350)
        .map(|i| {
            json!({
                "id": format!("OFF-{i:04}"),
                "title": format!("Enterprise Automation Bundle #{i}"),
                "price": (i % 50) * 10 + 19,
                "active": i % 3 != 0,
                "tags": ["rust", "webgl", "local-first"]
            })
        })
        .collect();
    let doc = json!({ "offers": items });
    let doc_bytes = serde_json::to_vec(&doc)?.len();

    let expr = "[.offers[] | select(.active) | {id, title, total: (.price * 1.1)}]";
    let filter = compile_jaq_filter(expr).map_err(|e| anyhow::anyhow!("{e}"))?;
    let ring = LatencyRing::new(500);
    let iters = 200;
    for _ in 0..iters {
        let t0 = Instant::now();
        let out = eval_jaq_value(
            &filter,
            doc.clone(),
            Instant::now() + Duration::from_secs(5),
            5000,
        )
        .map_err(|e| anyhow::anyhow!("{e}"))?;
        std::hint::black_box(out);
        ring.record(t0.elapsed().as_micros() as u64);
    }
    let (p50, p95, p99) = ring.percentiles();
    println!(
        "[jaq]       {doc_bytes}B JSON ({iters}x): p50={p50}µs  p95={p95}µs  p99={p99}µs"
    );

    let line_filter = compile_jaq_filter("select(.active) | {id, price}")
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let sample_lines: Vec<_> = (0..1000)
        .map(|i| json!({"id": i, "price": i * 3, "active": i % 2 == 0}))
        .collect();
    let t0 = Instant::now();
    let mut emitted = 0usize;
    let total_lines = 50_000usize;
    let dl = Instant::now() + Duration::from_secs(30);
    for i in 0..total_lines {
        let v = eval_jaq_value(&line_filter, sample_lines[i % 1000].clone(), dl, 10)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        emitted += v.len();
    }
    let secs = t0.elapsed().as_secs_f64();
    let lps = (total_lines as f64 / secs) as u64;
    println!(
        "[jaq-jsonl] {total_lines} lines ({emitted} emitted) in {:.1}ms => {lps} lines/sec",
        secs * 1000.0
    );
    Ok(())
}

fn bench_reflink() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("auto_bench_reflink_{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let src = dir.join("payload_64mb.bin");
    {
        let f = std::fs::File::create(&src)?;
        f.set_len(64 * 1024 * 1024)?;
    }

    let ring = LatencyRing::new(100);
    for i in 0..30 {
        let dst = dir.join(format!("clone_{i}.bin"));
        let t0 = Instant::now();
        let _bytes = fast_clone_file(&src, &dst)?;
        ring.record(t0.elapsed().as_micros() as u64);
        let _ = std::fs::remove_file(&dst);
    }
    let _ = std::fs::remove_dir_all(&dir);
    let (p50, p95, p99) = ring.percentiles();
    println!(
        "[reflink]   64 MB clone (clonefile/FICLONE): p50={p50}µs  p95={p95}µs  p99={p99}µs"
    );
    Ok(())
}

async fn bench_sqlite() -> anyhow::Result<()> {
    for mode in [DurabilityMode::Balanced, DurabilityMode::Strict] {
        let dir = std::env::temp_dir().join(format!(
            "auto_bench_db_{}_{}",
            mode,
            std::process::id()
        ));
        std::fs::create_dir_all(&dir)?;
        let db = Database::open(&dir, mode, 128, 400)?;
        let proj = db.write_sync(|c| queries::create_project(c, "bench", "bench", Some(7)))?;
        let ring = Arc::new(LatencyRing::new(500));
        let ops = 200;
        let t_all = Instant::now();

        let mut handles = Vec::new();
        for i in 0..ops {
            let db_c = db.clone();
            let pid = proj.id.clone();
            let ring_c = ring.clone();
            handles.push(tokio::spawn(async move {
                let t0 = Instant::now();
                let _ = db_c
                    .write(move |c| {
                        queries::append_event(
                            c,
                            &pid,
                            None,
                            None,
                            None,
                            None,
                            "bench_event",
                            None,
                            None,
                            &json!({ "i": i }),
                        )
                    })
                    .await;
                ring_c.record(t0.elapsed().as_micros() as u64);
            }));
        }
        for h in handles {
            h.await?;
        }
        let elapsed_ms = t_all.elapsed().as_secs_f64() * 1000.0;
        let (p50, p95, p99) = ring.percentiles();
        let stats = db.writer_stats();
        println!(
            "[sqlite]    mode={:<8} {ops} concurrent writes in {elapsed_ms:.1}ms ({} batches, max_batch={}): p50={p50}µs  p95={p95}µs  p99={p99}µs",
            mode.to_string(),
            stats.batches,
            stats.max_batch
        );
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }
    Ok(())
}

fn bench_ws_binary_encoding() -> anyhow::Result<()> {
    let items: Vec<NodeStateWire> = (0..1000)
        .map(|i| NodeStateWire {
            box_slot: i,
            state: 2,
            app_flags: 1,
            progress: 0.65,
            gen_seq: 12,
            file_count: 4,
            last_duration_us: 420,
            cost_microusd: 150,
        })
        .collect();
    let ring = LatencyRing::new(500);
    for _ in 0..500 {
        let t0 = Instant::now();
        let frame = encode_node_state_batch(&items);
        std::hint::black_box(&frame);
        ring.record(t0.elapsed().as_micros() as u64);
    }
    let (p50, p95, p99) = ring.percentiles();
    println!(
        "[ws-wire]   1,000-node binary batch (28,004B): p50={p50}µs  p95={p95}µs  p99={p99}µs"
    );
    Ok(())
}

async fn bench_dag_and_e2e(run_dag: bool, run_e2e: bool) -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("auto_bench_e2e_{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let mut cfg = CoreConfig::default();
    cfg.data_dir = dir.clone();
    cfg.durability = DurabilityMode::Balanced;

    let db = Database::open(
        &cfg.data_dir,
        cfg.durability,
        cfg.group_commit_max_batch,
        cfg.group_commit_window_us,
    )?;
    let fs_store = Arc::new(FileStore::open(
        cfg.data_dir.clone(),
        cfg.durability,
        cfg.max_upload_bytes,
    )?);
    let vault = Vault::open(&cfg.data_dir, None, None)?;
    let apps = build_app_registry();
    let engine = Engine::new(cfg, db.clone(), fs_store, vault, apps);
    engine.start_background_services();

    let (b_form, _b_jaq, b_pub) = db.write_sync(|conn| {
        let p = queries::create_project(conn, "Bench Pipeline", "bench-pipe", Some(7))?;
        let (b1, _) = queries::create_box(
            conn,
            &p.id,
            "Seed",
            "input_form",
            1,
            &json!({ "fields": [{ "name": "x", "type": "number", "default": 42 }] }),
            0.0,
            0.0,
            FanInPolicy::LatestAll,
        )?;
        let (b2, _) = queries::create_box(
            conn,
            &p.id,
            "Double",
            "transform_data",
            1,
            &json!({ "expression": "{ doubled: ((.x // 1) * 2) }", "mode": "per_file", "output_filename": "out.json" }),
            200.0,
            0.0,
            FanInPolicy::LatestAll,
        )?;
        let (b3, _) = queries::create_box(
            conn,
            &p.id,
            "Pub",
            "publish_files",
            1,
            &json!({ "mode": "directory", "include_filter": "*.json" }),
            400.0,
            0.0,
            FanInPolicy::LatestAll,
        )?;
        queries::create_edge(conn, &p.id, &b1.id, "out", &b2.id, "in", EdgeKind::Data, Some("seed"), None, None)?;
        queries::create_edge(conn, &p.id, &b2.id, "out", &b3.id, "in", EdgeKind::Data, Some("tx"), None, None)?;
        Ok((b1, b2, b3))
    })?;

    let ring = LatencyRing::new(100);
    let runs = 25;
    for i in 1..=runs {
        let t0 = Instant::now();
        engine
            .run_box(RunRequest {
                box_id: b_form.id.clone(),
                actor_user_id: None,
                idempotency_key: None,
                expected_config_rev: None,
                cause: TriggerCause::Manual,
                form_payload: Some(json!({ "fields": { "x": i }, "uploads": [] })),
            })
            .await?;

        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let cur_seq = db.read(|c| {
                if let Some(b) = queries::get_box(c, &b_pub.id)? {
                    if let Some(gid) = b.current_generation_id {
                        return Ok(queries::get_generation(c, &gid)?.map(|g| g.seq).unwrap_or(0));
                    }
                }
                Ok(0)
            })?;
            if cur_seq >= i as i64 {
                break;
            }
            if Instant::now() > deadline {
                anyhow::bail!("bench e2e timed out at iteration {i}");
            }
            tokio::time::sleep(Duration::from_micros(250)).await;
        }
        ring.record(t0.elapsed().as_micros() as u64);
    }

    let (e2e_p50, e2e_p95, e2e_p99) = ring.percentiles();
    let (hop_p50, hop_p95, hop_p99) = engine.metrics.dag_hop_us.percentiles();
    if run_dag {
        println!("[dag-hop]   durable outbox hop: p50={hop_p50}µs  p95={hop_p95}µs  p99={hop_p99}µs");
    }
    if run_e2e {
        println!("[e2e-3node] Form->jaq->Publish ({runs}x): p50={e2e_p50}µs  p95={e2e_p95}µs  p99={e2e_p99}µs");
    }

    engine.shutdown(Duration::from_secs(2)).await;
    drop(engine);
    drop(db);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
