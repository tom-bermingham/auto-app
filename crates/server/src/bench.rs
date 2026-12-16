use anyhow::{ensure, Context};
use auto_apps::build_app_registry;
use auto_apps::transform::{compile_jaq_filter, TransformParser};
use auto_core::db::{queries, Database};
use auto_core::engine::{Engine, EngineEvent, RunRequest};
use auto_core::fs_store::FileStore;
use auto_core::model::{EdgeKind, ExecutionState, FanInPolicy, TriggerCause};
use auto_core::telemetry::{encode_node_state_batch, LatencyRing, NodeStateWire};
use auto_core::vault::Vault;
use auto_core::{CoreConfig, DurabilityMode};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct BenchOptions {
    pub chain: bool,
    pub fanout: bool,
    pub stream_http: bool,
    pub webgl_stress: bool,
    pub jaq: bool,
    pub sqlite: bool,
    pub reflink: bool,
    pub ws: bool,
    pub e2e: bool,
}

impl BenchOptions {
    pub fn all() -> Self {
        Self {
            chain: true,
            fanout: true,
            stream_http: true,
            webgl_stress: true,
            jaq: true,
            sqlite: true,
            reflink: true,
            ws: true,
            e2e: true,
        }
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> anyhow::Result<Self> {
        let path = std::env::temp_dir().join(format!("auto-bench-{}", auto_core::new_ulid()));
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.0) {
            eprintln!("Benchmark cleanup failed at {}: {e}", self.0.display());
        }
    }
}

pub async fn run_benchmarks(opts: BenchOptions, mode: DurabilityMode) -> anyhow::Result<()> {
    println!(
        "AUTO benchmarks: durability={mode}, debug_assertions={}, temp filesystem={}",
        cfg!(debug_assertions),
        std::env::temp_dir().display()
    );
    if opts.webgl_stress {
        println!("[webgl-stress] Browser required: run `auto serve` and open /bench.html for the 2,000-box scene, frame timings and WebGL error status.");
    }
    if opts.ws {
        bench_ws_binary_encoding()?;
    }
    if opts.sqlite {
        bench_sqlite().await?;
    }
    if opts.chain || opts.fanout || opts.e2e || opts.jaq || opts.stream_http || opts.reflink {
        let dir = Scratch::new()?;
        let cfg = CoreConfig {
            data_dir: dir.0.clone(),
            durability: mode,
            max_upload_bytes: GB,
            http_allowlist: vec!["127.0.0.1".into()],
            ..Default::default()
        };
        let db = super::open_db(&cfg)?;
        let store = super::open_fs(&cfg)?;
        let vault = Vault::open(&cfg.data_dir, None, None)?;
        let engine = Engine::new(cfg, db, store, vault, build_app_registry());
        let result = async {
            if opts.chain {
                bench_graph(&engine, Graph::Chain).await?;
            }
            if opts.fanout {
                bench_graph(&engine, Graph::Fanout).await?;
            }
            if opts.e2e {
                bench_graph(&engine, Graph::Pipeline).await?;
            }
            if opts.stream_http || opts.reflink {
                bench_large(&engine, opts.stream_http, opts.reflink).await?;
            }
            if opts.jaq {
                bench_jaq(&engine.fs_store)?;
            }
            Ok::<_, anyhow::Error>(())
        }
        .await;
        engine.shutdown(Duration::from_secs(3)).await;
        result?;
    }
    Ok(())
}

fn bench_jaq(store: &FileStore) -> anyhow::Result<()> {
    let filter = compile_jaq_filter("[.[] | select(.active) | .price * 2]")?;
    let path = store.root().join("input.json");
    for bytes in [10_000, 1_000_000] {
        let item = r#"{"active":true,"price":12,"title":"Enterprise Automation Bundle"}"#;
        let count = (bytes - 1) / (item.len() + 1);
        let mut data = format!("[{}]", vec![item; count].join(",")).into_bytes();
        data.resize(bytes, b' ');
        std::fs::write(&path, data)?;
        let ring = LatencyRing::new(25);
        for _ in 0..25 {
            let mut stage = store.create_staging(&auto_core::new_ulid())?;
            let start = Instant::now();
            let out = TransformParser::default().evaluate(
                &filter,
                &mut std::fs::read(&path)?,
                start + Duration::from_secs(30),
                1,
            )?;
            stage.write_bytes("out.json", None, &serde_json::to_vec(&out[0])?)?;
            ring.record(start.elapsed().as_micros() as u64);
            ensure!(
                out[0]
                    .as_array()
                    .is_some_and(|a| a.len() == count && a[0] == 24),
                "incorrect jaq output"
            );
            stage.cleanup();
        }
        let (p50, p95, p99) = ring.percentiles();
        println!("[jaq-matrix] {bytes} B cached filter, read to staged output (25x): p50={p50}µs p95={p95}µs p99={p99}µs");
    }
    {
        let mut file = BufWriter::new(std::fs::File::create(&path)?);
        for i in 0..100_000 {
            writeln!(file, "{{\"i\":{i}}}")?;
        }
        file.flush()?;
    }
    let filter = compile_jaq_filter(".i * 2")?;
    let mut stage = store.create_staging(&auto_core::new_ulid())?;
    let start = Instant::now();
    let mut output = stage.begin_file("out.jsonl", None)?;
    let mut n = 0;
    let mut parser = TransformParser::default();
    for line in BufReader::new(std::fs::File::open(path)?).split(b'\n') {
        let out = parser.evaluate(&filter, &mut line?, start + Duration::from_secs(120), 1)?;
        ensure!(
            out.first() == Some(&json!(2 * n)),
            "invalid JSONL output at line {n}"
        );
        output.write_chunk(format!("{}\n", out[0]).as_bytes())?;
        n += 1;
    }
    output.finish()?;
    let elapsed = start.elapsed().as_secs_f64();
    ensure!(n == 100_000, "incomplete JSONL input");
    println!(
        "[jaq-matrix] {n} JSONL lines, streaming read to staged output: {:.0} lines/s",
        n as f64 / elapsed
    );
    Ok(())
}

async fn bench_sqlite() -> anyhow::Result<()> {
    for mode in [DurabilityMode::Balanced, DurabilityMode::Strict] {
        let dir = Scratch::new()?;
        let db = Database::open(&dir.0, mode, 128, 400)?;
        let proj = db
            .write(|c| queries::create_project(c, "bench", "bench", Some(7)))
            .await?;
        let before = db.writer_stats();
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
                db_c.write(move |c| {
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
                .await?;
                ring_c.record(t0.elapsed().as_micros() as u64);
                Ok::<_, anyhow::Error>(())
            }));
        }
        for h in handles {
            h.await??;
        }
        let elapsed_ms = t_all.elapsed().as_secs_f64() * 1000.0;
        let (p50, p95, p99) = ring.percentiles();
        let stats = db.writer_stats();
        println!(
            "[sqlite]    mode={:<8} {ops} concurrent writes in {elapsed_ms:.1}ms ({} batches, last_batch={}): p50={p50}µs  p95={p95}µs  p99={p99}µs",
            mode.to_string(),
            stats.batches_committed-before.batches_committed,
            stats.last_batch_size
        );
        db.shutdown();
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
        "[ws-wire]   encode 1,000-node binary batch ({} B): p50={p50}µs  p95={p95}µs  p99={p99}µs",
        encode_node_state_batch(&items).len()
    );
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
enum Graph {
    Chain,
    Fanout,
    Pipeline,
}

fn request(id: &str, payload: Option<Value>) -> RunRequest {
    RunRequest {
        box_id: id.into(),
        actor_user_id: None,
        idempotency_key: None,
        expected_config_rev: None,
        cause: TriggerCause::Manual,
        form_payload: payload,
    }
}

fn output_file(
    engine: &Engine,
    id: &str,
    name: &str,
) -> anyhow::Result<auto_core::model::FileRecord> {
    let generation = engine
        .db
        .read(|c| queries::get_box(c, id))?
        .and_then(|b| b.current_generation_id)
        .context("missing committed generation")?;
    engine
        .db
        .read(|c| queries::list_generation_files(c, &generation))?
        .into_iter()
        .find(|file| file.display_name == name)
        .with_context(|| format!("missing {name}"))
}

async fn bench_graph(engine: &Arc<Engine>, graph: Graph) -> anyhow::Result<()> {
    let (name, nodes, runs) = match graph {
        Graph::Chain => ("chain-100", 100, 1),
        Graph::Fanout => ("fanout-100", 101, 1),
        Graph::Pipeline => ("e2e-3node", 3, 25),
    };
    let boxes=engine.db.write(move |c|{
        let p=queries::create_project(c,name,name,Some(7))?;
        let mut boxes=Vec::<String>::new();
        for i in 0..nodes {
            let (app,config)=match (i,graph) {
                (0,_)=>("input_form",json!({"fields":[{"name":"x","type":"number","required":true}]})),
                (2,Graph::Pipeline)=>("publish_files",json!({"mode":"directory","include_filter":"*.json"})),
                _=>("transform_data",json!({"expression":if graph==Graph::Pipeline {"{doubled: (.x * 2)}"} else {"."},"output_filename":"out.json"})),
            };
            let (b,_)=queries::create_box(c,&p.id,&format!("node-{i}"),app,1,&config,0.,0.,FanInPolicy::Fifo)?;
            if i!=0 {
                let src=if graph==Graph::Fanout {0} else {i-1};
                queries::create_edge(c,&p.id,&boxes[src],"out",&b.id,"in",EdgeKind::Data,None,None,None)?;
            }
            boxes.push(b.id);
        }
        Ok(boxes)
    }).await?;
    let ring = LatencyRing::new(100);
    let before = engine.db.writer_stats();
    for iteration in 1..=runs {
        let mut rx = engine.subscribe();
        let mut running = std::collections::HashSet::new();
        let mut done = std::collections::HashSet::new();
        let start = Instant::now();
        engine
            .run_box(request(&boxes[0], Some(json!({"values":{"x":iteration}}))))
            .await?;
        let mut previous = None;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
        while done.len() < nodes {
            let event = tokio::time::timeout_at(deadline, rx.recv())
                .await
                .with_context(|| format!("{name} timed out: {}/{nodes} committed", done.len()))??;
            let now = Instant::now();
            let EngineEvent::BoxState { box_id, state, .. } = event else {
                continue;
            };
            if state == ExecutionState::Running.to_wire_u8()
                && running.insert(box_id.clone())
                && graph == Graph::Chain
                && box_id != boxes[0]
            {
                let last = previous
                    .take()
                    .context("successor started before predecessor committed")?;
                ring.record(now.duration_since(last).as_micros() as u64);
            } else if state == ExecutionState::Succeeded.to_wire_u8() {
                ensure!(
                    boxes.contains(&box_id) && done.insert(box_id),
                    "unexpected completion"
                );
                previous = Some(now);
            } else if state == ExecutionState::Failed.to_wire_u8()
                || state == ExecutionState::WaitingHuman.to_wire_u8()
            {
                anyhow::bail!("{name}: box {box_id} failed or requires human input");
            }
        }
        let elapsed = start.elapsed();
        ensure!(running.len() == nodes, "missing start events in {name}");
        if graph == Graph::Fanout {
            let after = engine.db.writer_stats();
            let batches = after.batches_committed - before.batches_committed;
            let ops = after.ops_committed - before.ops_committed;
            ensure!(batches > 0, "writer did not report batches");
            println!("[{name}] form → 100 identity transforms, submission through final commit: {:.2} ms, {:.0} successors/s, {ops} writer ops/{batches} batches ({:.2} ops/batch)",elapsed.as_secs_f64()*1000.,100./elapsed.as_secs_f64(),ops as f64/batches as f64);
        } else if graph == Graph::Pipeline {
            ring.record(elapsed.as_micros() as u64);
            let file = output_file(engine, &boxes[2], "out.json")?;
            let value: Value = serde_json::from_slice(&std::fs::read(
                engine.fs_store.resolve_rel(&file.rel_path),
            )?)?;
            ensure!(
                value["doubled"].as_f64() == Some((iteration * 2) as f64),
                "wrong published output"
            );
        }
    }
    if graph != Graph::Fanout {
        let (p50, p95, p99) = ring.percentiles();
        let label = if graph == Graph::Chain {
            "99 hops, observed success → successor running notifications"
        } else {
            "Form → jaq → Publish (25x)"
        };
        println!("[{name}] {label}: p50={p50}µs p95={p95}µs p99={p99}µs");
    }
    Ok(())
}

const GB: u64 = 1_000_000_000;

async fn measure_box(engine: &Arc<Engine>, id: &str) -> anyhow::Result<(Duration, String)> {
    let mut rx = engine.subscribe();
    let baseline = auto_core::telemetry::current_rss_mb();
    let mut peak = baseline;
    let start = Instant::now();
    let accepted = engine.run_box(request(id, None)).await?;
    let mut sample = tokio::time::interval(Duration::from_millis(10));
    let elapsed=tokio::time::timeout(Duration::from_secs(180),async {
        loop {
            tokio::select! {
                _=sample.tick()=>peak=peak.max(auto_core::telemetry::current_rss_mb()),
                ev=rx.recv()=>if let EngineEvent::BoxState{box_id,state,..}=ev? {
                    if box_id!=id {continue;}
                    if state==ExecutionState::Succeeded.to_wire_u8(){return Ok::<_,anyhow::Error>(start.elapsed());}
                    if state==ExecutionState::Failed.to_wire_u8(){
                        let detail=engine.db.read(|c|queries::get_execution(c,&accepted.execution_id))?.and_then(|e|e.error_detail);
                        anyhow::bail!("benchmark execution failed: {detail:?}");
                    }
                }
            }
        }
    }).await??;
    peak = peak.max(auto_core::telemetry::current_rss_mb());
    let label = if cfg!(target_os = "macos") {
        "process RSS high-water increase"
    } else {
        "sampled process RSS increase (10ms)"
    };
    let rss = if baseline == 0 {
        "RSS unavailable".into()
    } else {
        format!("{label}: {} MiB", peak - baseline)
    };
    Ok((elapsed, rss))
}

async fn bench_large(engine: &Arc<Engine>, stream_http: bool, publish: bool) -> anyhow::Result<()> {
    // Use the production fetch app to create a non-sparse, immutable source.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}/", listener.local_addr()?);
    let server = tokio::spawn(async move {
        let router = axum::Router::new().route(
            "/",
            axum::routing::get(|| async {
                let chunk = bytes::Bytes::from(vec![0x5a; 100_000]);
                let body = futures::stream::iter(
                    (0..10_000).map(move |_| Ok::<_, std::io::Error>(chunk.clone())),
                );
                (
                    [
                        ("content-type", "application/octet-stream"),
                        ("content-length", "1000000000"),
                    ],
                    axum::body::Body::from_stream(body),
                )
            }),
        );
        axum::serve(listener, router).await
    });
    let source = engine
        .db
        .write(move |c| {
            let p = queries::create_project(c, "Large", "large", Some(7))?;
            let config = json!({"url":url,"max_bytes":GB,"output_filename":"payload.bin"});
            Ok(queries::create_box(
                c,
                &p.id,
                "Fetch",
                "fetch_data",
                1,
                &config,
                0.,
                0.,
                FanInPolicy::Fifo,
            )?
            .0)
        })
        .await?;
    let result = measure_box(engine, &source.id).await;
    server.abort();
    let (elapsed, rss) = result?;
    let fetched = output_file(engine, &source.id, "payload.bin")?;
    ensure!(
        fetched.byte_size == GB as i64
            && auto_core::fs_store::compute_file_sha256(
                &engine.fs_store.resolve_rel(&fetched.rel_path)
            )? == fetched.sha256,
        "fetch length or hash mismatch"
    );
    if stream_http {
        println!("[stream-http] 1 GB loopback Fetch → disk + SHA-256 (including commit): {:.1} MB/s, {rss}",1000./elapsed.as_secs_f64());
    }
    if publish {
        let target = engine
            .db
            .write(move |c| {
                let (b, _) = queries::create_box(
                    c,
                    &source.project_id,
                    "Publish",
                    "publish_files",
                    1,
                    &json!({"mode":"directory"}),
                    0.,
                    0.,
                    FanInPolicy::Fifo,
                )?;
                queries::create_edge(
                    c,
                    &source.project_id,
                    &source.id,
                    "out",
                    &b.id,
                    "in",
                    EdgeKind::Data,
                    None,
                    None,
                    None,
                )?;
                Ok(b.id)
            })
            .await?;
        let (elapsed, rss) = measure_box(engine, &target).await?;
        let file = output_file(engine, &target, "payload.bin")?;
        ensure!(
            file.byte_size == fetched.byte_size
                && auto_core::fs_store::compute_file_sha256(
                    &engine.fs_store.resolve_rel(&file.rel_path)
                )? == fetched.sha256,
            "published file mismatch"
        );
        println!("[reflink-publish] 1 GB Publish submission through commit (clone or copy fallback; reflink not verified): {:.2} ms, {rss}",elapsed.as_secs_f64()*1000.);
    }
    Ok(())
}
