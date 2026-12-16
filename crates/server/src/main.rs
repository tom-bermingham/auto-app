mod auth;
mod bench;
mod routes;
mod state;
mod templates;
mod ws;

use anyhow::{ensure, Context};
use auto_apps::build_app_registry;
use auto_core::db::{queries, Database};
use auto_core::engine::{Engine, EngineEvent, RunRequest};
use auto_core::fs_store::FileStore;
use auto_core::model::TriggerCause;
use auto_core::portable::{
    export_project_bundle, export_project_toml, import_project_bundle, import_project_toml,
};
use auto_core::recovery::{
    archive_old_events, create_online_backup, restore_backup, resume_restored_host,
    run_startup_recovery,
};
use auto_core::vault::Vault;
use auto_core::{CoreConfig, DurabilityMode};
use clap::{Parser, Subcommand};
use serde_json::{json, Value};
use state::AppState;
use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
#[cfg(unix)]
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(
    name = "auto",
    version,
    about = "AUTO — Local-first high-speed visual automation engine"
)]
struct Cli {
    #[arg(
        long,
        global = true,
        env = "AUTO_DATA_DIR",
        default_value = "./.auto-data"
    )]
    data_dir: PathBuf,

    /// Public base URL for capability links (overrides AUTO_PUBLIC_URL)
    #[arg(long, global = true, env = "AUTO_PUBLIC_URL")]
    public_url: Option<String>,

    /// SQLite durability mode: strict | balanced
    #[arg(long, global = true, env = "AUTO_DURABILITY")]
    durability: Option<DurabilityMode>,
    #[arg(long, global = true, env = "AUTO_MASTER_KEY_FILE")]
    master_key_file: Option<PathBuf>,
    #[arg(long, global = true, env = "AUTO_HTTP_ALLOWLIST")]
    http_allowlist: Option<String>,
    #[arg(long, global = true, env = "AUTO_MAX_UPLOAD_BYTES")]
    max_upload_bytes: Option<u64>,
    #[command(flatten)]
    limits: Limits,

    #[command(subcommand)]
    command: Commands,
}

#[derive(clap::Args, serde::Serialize)]
struct Limits {
    #[arg(long, global = true)]
    io_concurrency: Option<usize>,
    #[arg(long, global = true)]
    io_per_origin_concurrency: Option<usize>,
    #[arg(long, global = true)]
    ai_concurrency: Option<usize>,
    #[arg(long, global = true)]
    ai_per_provider_concurrency: Option<usize>,
    #[arg(long, global = true)]
    cpu_concurrency: Option<usize>,
    #[arg(long, global = true)]
    fs_concurrency: Option<usize>,
    #[arg(long, global = true)]
    per_box_queue_cap: Option<usize>,
    #[arg(long, global = true)]
    global_trigger_watermark: Option<usize>,
    #[arg(long, global = true)]
    disk_reserve_bytes: Option<u64>,
    #[arg(long, global = true)]
    disk_reserve_pct: Option<f64>,
    #[arg(long, global = true)]
    group_commit_max_batch: Option<usize>,
    #[arg(long, global = true)]
    group_commit_window_us: Option<u64>,
}

#[derive(Subcommand)]
enum Commands {
    /// Start the AUTO HTTP + Binary WebSocket server & execution engine
    Serve {
        #[arg(long, alias = "bind", env = "AUTO_LISTEN")]
        listen: Option<String>,
        /// Disable login requirement on loopback for instant local development
        #[arg(long, env = "AUTO_NO_AUTH_LOCAL", num_args=0..=1, default_missing_value="true")]
        no_auth_local: Option<bool>,
        /// Allow non-loopback bind without TLS reverse proxy check
        #[arg(long, default_value_t = false)]
        allow_insecure_remote: bool,
        /// Seed default starter project on first boot if database has zero projects
        #[arg(long, default_value_t = true, action=clap::ArgAction::Set, num_args=0..=1, default_missing_value="true")]
        seed_starter: bool,
    },
    /// Manage local operator accounts
    User {
        #[command(subcommand)]
        action: UserAction,
    },
    /// Manage XChaCha20-Poly1305 encrypted Secret Vault
    Secret {
        #[command(subcommand)]
        action: SecretAction,
    },
    /// Trigger a box run directly from the CLI
    Run {
        project: String,
        box_name: String,
        #[arg(long, value_name = "FIELD=VALUE")]
        input: Vec<String>,
        #[arg(long, value_name = "FIELD=PATH")]
        file: Vec<String>,
        #[arg(long, default_value_t = false)]
        watch: bool,
    },
    /// Tail live structured events for a project
    Tail {
        project: String,
        #[arg(long)]
        json: bool,
    },
    /// Export a project as .auto.toml or bundled .auto.tar.zst
    Export {
        project: String,
        #[arg(long, num_args=0..=1, value_name="PATH")]
        bundle: Option<Option<PathBuf>>,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Import a project from .auto.toml or .auto.tar.zst
    Import {
        file: PathBuf,
        #[arg(long)]
        slug: Option<String>,
    },
    /// Manage event log archival
    Events {
        #[command(subcommand)]
        action: EventsAction,
    },
    /// Create a consistent online backup into target directory
    Backup {
        #[arg(required_unless_present = "output", conflicts_with = "output")]
        destination: Option<PathBuf>,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Restore a backup directory (sets restored_paused = true)
    Restore {
        backup_dir: PathBuf,
        destination: Option<PathBuf>,
    },
    /// Clear restored_paused state and resume timers & execution
    Resume,
    /// Run built-in bare-metal engine benchmarks
    Bench {
        #[arg(long)]
        all: bool,
        #[arg(long)]
        dag_noop: bool,
        #[arg(long)]
        chain_100: bool,
        #[arg(long)]
        fanout_100: bool,
        #[arg(long)]
        stream_http: bool,
        #[arg(long)]
        webgl_stress: bool,
        #[arg(long = "jaq-matrix", alias = "jaq")]
        jaq: bool,
        #[arg(long)]
        sqlite: bool,
        #[arg(long = "reflink-publish", alias = "reflink")]
        reflink: bool,
        #[arg(long)]
        ws: bool,
        #[arg(long)]
        e2e: bool,
    },
}

#[derive(Subcommand)]
enum UserAction {
    Add {
        username: String,
        #[arg(long)]
        password: Option<String>,
    },
    List,
    Disable {
        username: String,
    },
    Enable {
        username: String,
    },
}

#[derive(Subcommand)]
enum SecretAction {
    /// Offline: re-encrypt secrets and links using an existing 64-hex-character key file.
    RotateKey {
        #[arg(long)]
        new_key_file: PathBuf,
    },
    Set {
        name: String,
        value: Option<String>,
        #[arg(long)]
        project: Option<String>,
    },
    List {
        #[arg(long)]
        project: Option<String>,
    },
    Delete {
        name: String,
        #[arg(long)]
        project: Option<String>,
    },
}

#[derive(Subcommand)]
enum EventsAction {
    Archive {
        #[arg(long="older-than", alias="older-than-days", default_value = "30d", value_parser=parse_days)]
        older_than_days: i64,
        #[arg(long = "out", alias = "out-dir")]
        out_dir: Option<PathBuf>,
    },
}

fn parse_days(raw: &str) -> Result<i64, String> {
    raw.strip_suffix('d')
        .unwrap_or(raw)
        .parse::<i64>()
        .ok()
        .filter(|n| (0..=i64::MAX / 86_400_000).contains(n))
        .ok_or_else(|| "expected a nonnegative day count, e.g. 90d".into())
}

fn build_core_config(cli: &Cli) -> anyhow::Result<(CoreConfig, String, bool)> {
    let path = cli.data_dir.join("config.toml");
    let mut settings = match std::fs::read_to_string(&path) {
        Ok(text) => toml::from_str::<toml::Table>(&text).context("invalid config.toml")?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => toml::Table::new(),
        Err(e) => return Err(e.into()),
    };
    let (listen, no_auth) = match &cli.command {
        Commands::Serve {
            listen,
            no_auth_local,
            ..
        } => (listen.clone(), *no_auth_local),
        _ => (None, None),
    };
    let listen = listen
        .or_else(|| std::env::var("AUTO_BIND").ok())
        .or_else(|| settings.remove("listen")?.as_str().map(String::from))
        .unwrap_or_else(|| "127.0.0.1:4200".into());
    let no_auth = no_auth
        .or_else(|| settings.remove("no_auth_local")?.as_bool())
        .unwrap_or(false);
    let mut merged = serde_json::to_value(CoreConfig::default())?;
    merged["public_url"] = json!(format!("http://{listen}"));
    for (key, value) in settings {
        merged[key] = serde_json::to_value(value)?;
    }
    if let Value::Object(limits) = serde_json::to_value(&cli.limits)? {
        for (key, value) in limits {
            if !value.is_null() {
                merged[key] = value;
            }
        }
    }
    let mut cfg: CoreConfig =
        serde_json::from_value(merged).context("invalid config.toml settings")?;
    ensure!(
        cfg.group_commit_max_batch > 0 && (0.0..=100.0).contains(&cfg.disk_reserve_pct),
        "invalid writer batch size or disk reserve percentage"
    );
    cfg.data_dir = cli.data_dir.clone();
    if let Some(mode) = cli.durability {
        cfg.durability = mode;
    }
    if let Some(limit) = cli.max_upload_bytes {
        cfg.max_upload_bytes = limit;
    }
    if let Some(ref pu) = cli.public_url {
        cfg.public_url = pu.clone();
    }
    if let Some(al) = &cli.http_allowlist {
        cfg.http_allowlist = al
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
    }
    if let Ok(mk) = std::env::var("AUTO_MASTER_KEY") {
        if !mk.trim().is_empty() {
            cfg.master_key_hex = Some(mk);
        }
    }
    if let Some(file) = &cli.master_key_file {
        cfg.master_key_hex = None;
        cfg.master_key_file = Some(file.clone());
    }
    Ok((cfg, listen, no_auth))
}

fn read_secret(prompt: &str, value: Option<String>) -> anyhow::Result<String> {
    if let Some(v) = value {
        ensure!(!v.is_empty(), "empty {prompt}");
        return Ok(v);
    }
    let stdin = std::io::stdin();
    let terminal = stdin.is_terminal();
    if terminal {
        eprint!("{prompt}: ");
        ensure!(
            std::process::Command::new("stty")
                .arg("-echo")
                .status()?
                .success(),
            "cannot disable terminal echo"
        );
    }
    let mut line = String::new();
    let result = stdin.read_line(&mut line);
    if terminal {
        std::process::Command::new("stty").arg("echo").status()?;
        eprintln!();
    }
    result?;
    let line = line.trim_end_matches(['\n', '\r']);
    ensure!(!line.is_empty(), "empty {prompt}");
    Ok(line.into())
}

fn project_id(db: &Database, project: &str) -> anyhow::Result<String> {
    Ok(db
        .read(|c| queries::get_project(c, project))?
        .with_context(|| format!("project '{project}' not found"))?
        .id)
}

fn field_pair(arg: &str) -> anyhow::Result<(&str, &str)> {
    arg.split_once('=')
        .filter(|(key, _)| !key.is_empty())
        .context("expected FIELD=VALUE")
}

fn form_payload(
    fs: &FileStore,
    box_id: &str,
    input: &[String],
    files: &[String],
    drafts: &mut Vec<String>,
) -> anyhow::Result<Option<Value>> {
    if input.is_empty() && files.is_empty() {
        return Ok(None);
    }
    let mut values = serde_json::Map::new();
    for arg in input {
        let (name, value) = field_pair(arg)?;
        values.insert(name.into(), Value::String(value.into()));
    }
    let mut uploads = Vec::new();
    for arg in files {
        let (field, path) = field_pair(arg)?;
        let name = std::path::Path::new(path)
            .file_name()
            .and_then(|n| n.to_str())
            .context("invalid upload name")?;
        let mut src = std::fs::File::open(path).with_context(|| format!("cannot open {path}"))?;
        ensure!(src.metadata()?.is_file(), "not a regular file: {path}");
        let (_, rel, mut writer) = fs.begin_draft_file(box_id, name, None)?;
        drafts.push(rel.clone());
        let mut buf = [0; 65536];
        loop {
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            writer.write_chunk(&buf[..n])?;
        }
        let staged = writer.finish()?;
        uploads.push(json!({"field":field,"display_name":staged.display_name,"media_type":staged.media_type,"staged_rel_path":rel}));
    }
    Ok(Some(json!({"values":values,"uploaded_files":uploads})))
}

// Each downstream trigger may receive its own trace ID. Follow the durable
// source event links, including the interval before delivery creates a child.
fn run_status(db: &Database, id: &str) -> anyhow::Result<Option<String>> {
    let (busy,failed,waiting)=db.read(|c|Ok(c.query_row(
        "WITH RECURSIVE runs(id) AS (
            SELECT ?1 UNION
            SELECT child.id FROM runs
            JOIN events ev ON ev.execution_id=runs.id
            JOIN triggers t ON t.source_event_id=ev.seq
            JOIN executions child ON child.trigger_id=t.id
        )
        SELECT EXISTS(SELECT 1 FROM executions WHERE id IN runs AND state IN ('queued','running'))
            OR EXISTS(SELECT 1 FROM outbox o JOIN events ev ON ev.seq=o.source_event_id WHERE ev.execution_id IN runs AND o.state='pending'),
            (SELECT state || ': ' || COALESCE(error_detail,error_code,id) FROM executions WHERE id IN runs AND state IN ('failed','cancelled','expired') LIMIT 1),
            (SELECT state FROM executions WHERE id IN runs AND state IN ('waiting_human','waiting_inputs') LIMIT 1)",
        [id], |r| Ok((r.get::<_,bool>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,Option<String>>(2)?))
    )?))?;
    if busy {
        return Ok(None);
    }
    if let Some(err) = failed {
        anyhow::bail!("Execution {err}")
    }
    Ok(Some(waiting.unwrap_or_else(|| "succeeded".into())))
}

fn open_db(cfg: &CoreConfig) -> anyhow::Result<Database> {
    Ok(Database::open(
        &cfg.data_dir,
        cfg.durability,
        cfg.group_commit_max_batch,
        cfg.group_commit_window_us,
    )?)
}

fn open_fs(cfg: &CoreConfig) -> anyhow::Result<Arc<FileStore>> {
    Ok(Arc::new(FileStore::open(
        cfg.data_dir.clone(),
        cfg.durability,
        cfg.max_upload_bytes,
    )?))
}

fn open_vault(cfg: &CoreConfig) -> anyhow::Result<Vault> {
    let vault = Vault::open(
        &cfg.data_dir,
        cfg.master_key_hex.as_deref(),
        cfg.master_key_file.as_deref(),
    )?;
    let conn = rusqlite::Connection::open_with_flags(
        cfg.data_dir.join("auto.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    Ok(vault.verified(&conn)?)
}

// Same-user local commands share the daemon's actors, event bus and GC
// barrier. Never retry locally once a request may have been accepted.
#[derive(serde::Serialize, serde::Deserialize)]
enum LocalCommand {
    Run {
        project: String,
        box_name: String,
        input: Vec<String>,
        file: Vec<String>,
        watch: bool,
    },
    Backup(PathBuf),
}

#[cfg(unix)]
fn check_peer(socket: &tokio::net::UnixStream) -> anyhow::Result<()> {
    ensure!(
        socket.peer_cred()?.uid() == unsafe { libc::geteuid() },
        "local engine belongs to another user"
    );
    Ok(())
}

#[cfg(unix)]
fn socket_path(cfg: &CoreConfig) -> anyhow::Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let path = cfg.data_dir.canonicalize()?.join("cli.sock");
    if path.as_os_str().len() < 104 {
        return Ok(path);
    }
    // sockaddr_un on macOS only has 104 bytes. Identify a long directory
    // by its canonical path hash; still require matching peer credentials.
    let uid = unsafe { libc::geteuid() };
    let dir = PathBuf::from(format!("/tmp/auto-cli-{uid}"));
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    let meta = dir.symlink_metadata()?;
    ensure!(
        meta.is_dir() && meta.uid() == uid && meta.mode() & 0o077 == 0,
        "unsafe local socket directory"
    );
    Ok(dir.join(auto_core::vault::sha256_hex(
        path.as_os_str().as_encoded_bytes(),
    )))
}

#[cfg(unix)]
async fn forward_local(cfg: &CoreConfig, command: &LocalCommand) -> anyhow::Result<bool> {
    if !cfg.data_dir.exists() {
        return Ok(false);
    }
    let mut socket = match tokio::net::UnixStream::connect(socket_path(cfg)?).await {
        Ok(s) => s,
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Ok(false)
        }
        Err(e) => return Err(e.into()),
    };
    check_peer(&socket)?;
    socket.write_all(&serde_json::to_vec(command)?).await?;
    socket.shutdown().await?;
    let mut lines = BufReader::new(socket).lines();
    while let Some(line) = lines.next_line().await? {
        let message: Value = serde_json::from_str(&line)?;
        if let Some(error) = message["error"].as_str() {
            anyhow::bail!("{error}");
        }
        if let Some(text) = message["text"].as_str() {
            print!("{text}");
            std::io::stdout().flush()?;
        }
        if message["done"] == true {
            return Ok(true);
        }
    }
    anyhow::bail!("local engine disconnected; check execution history before retrying")
}

#[cfg(unix)]
async fn listen_local(engine: Arc<Engine>) -> anyhow::Result<tokio::net::UnixListener> {
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};
    let path = socket_path(&engine.config)?;
    if let Ok(meta) = path.symlink_metadata() {
        ensure!(
            meta.file_type().is_socket(),
            "unexpected file at {}",
            path.display()
        );
        match tokio::net::UnixStream::connect(&path).await {
            Ok(_) => anyhow::bail!("an engine is already serving this data directory"),
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                std::fs::remove_file(&path)?
            }
            Err(e) => return Err(e.into()),
        }
    }
    let listener = tokio::net::UnixListener::bind(&path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

#[cfg(unix)]
async fn serve_local(listener: tokio::net::UnixListener, engine: Arc<Engine>) {
    while let Ok((mut socket, _)) = listener.accept().await {
        if check_peer(&socket).is_err() {
            continue;
        }
        let engine = engine.clone();
        tokio::spawn(async move {
            let result = async {
                let mut buf = Vec::new();
                tokio::time::timeout(
                    Duration::from_secs(10),
                    (&mut socket).take(2 * 1024 * 1024).read_to_end(&mut buf),
                )
                .await??;
                let command = serde_json::from_slice(&buf)?;
                execute_local(&engine, command, Some(&mut socket)).await
            }
            .await;
            let reply = match result {
                Ok(()) => json!({"done":true}),
                Err(e) => json!({"error":e.to_string()}),
            };
            let _ = socket.write_all(format!("{reply}\n").as_bytes()).await;
        });
    }
}

async fn local_command(cfg: CoreConfig, command: LocalCommand) -> anyhow::Result<()> {
    #[cfg(unix)]
    if forward_local(&cfg, &command).await? {
        return Ok(());
    }
    let db = open_db(&cfg)?;
    let store = open_fs(&cfg)?;
    let vault = open_vault(&cfg)?;
    let engine = Engine::new(cfg, db, store, vault, build_app_registry());
    let result = execute_local(&engine, command, None).await;
    engine.shutdown(Duration::from_secs(3)).await;
    result
}

async fn execute_local(
    engine: &Arc<Engine>,
    command: LocalCommand,
    mut output: Option<&mut (dyn tokio::io::AsyncWrite + Unpin + Send)>,
) -> anyhow::Result<()> {
    async fn emit(
        output: &mut Option<&mut (dyn tokio::io::AsyncWrite + Unpin + Send)>,
        text: String,
    ) -> anyhow::Result<()> {
        if let Some(socket) = output {
            use tokio::io::AsyncWriteExt;
            socket
                .write_all(format!("{}\n", json!({"text":text})).as_bytes())
                .await?;
        } else {
            print!("{text}");
            std::io::stdout().flush()?;
        }
        Ok(())
    }
    let db = &engine.db;
    match command {
        LocalCommand::Backup(path) => {
            ensure!(
                !path.exists() || path.read_dir()?.next().is_none(),
                "backup requires an empty destination"
            );
            // Backup keeps a non-Send SQLite statement live while pinning
            // generations, then copies and hashes files synchronously.
            let host = engine.clone();
            let target = path.clone();
            let manifest = tokio::task::spawn_blocking(move || {
                tokio::runtime::Handle::current().block_on(create_online_backup(
                    &host.db,
                    &host.fs_store,
                    &host.gc_barrier(),
                    &target,
                ))
            })
            .await??;
            let files = manifest
                .generations
                .iter()
                .map(|g| g.files.len())
                .sum::<usize>();
            emit(
                &mut output,
                format!(
                    "Backup complete: {} (id={}, {} generations, {files} files). Preserve your vault master key separately.\n",
                    path.display(),
                    manifest.backup_id,
                    manifest.generations.len()
                ),
            )
            .await?;
        }
        LocalCommand::Run {
            project,
            box_name,
            input,
            file,
            watch,
        } => {
            let pid = project_id(db, &project)?;
            let b = db
                .read(|c| queries::get_box_by_name_or_id(c, &pid, &box_name))?
                .with_context(|| format!("box '{box_name}' not found"))?;
            ensure!(
                b.app_id == "input_form" || (input.is_empty() && file.is_empty()),
                "--input and --file require an input form"
            );
            let mut rx = engine.subscribe();
            let mut drafts = Vec::new();
            let request = async {
                let payload = form_payload(&engine.fs_store, &b.id, &input, &file, &mut drafts)?;
                Ok::<_, anyhow::Error>(
                    engine
                        .run_box(RunRequest {
                            box_id: b.id.clone(),
                            actor_user_id: None,
                            idempotency_key: None,
                            expected_config_rev: Some(b.config_rev),
                            cause: TriggerCause::Manual,
                            form_payload: payload,
                        })
                        .await?,
                )
            }
            .await;
            if request.is_err() {
                for path in &drafts {
                    engine.fs_store.remove_draft_file(path);
                }
            }
            let accepted = request?;
            emit(
                &mut output,
                format!(
                    "Accepted execution {} (trace={})\n",
                    accepted.execution_id, accepted.trace_id
                ),
            )
            .await?;
            let mut poll = tokio::time::interval(Duration::from_millis(100));
            let state = loop {
                tokio::select! {
                    event=rx.recv(), if watch => match event {
                        Ok(EngineEvent::StreamChunk{box_id,text,..}) if box_id==b.id=>emit(&mut output,text).await?,
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_))=>emit(&mut output,"\n[stream lagged]\n".into()).await?,
                        _=>{}
                    },
                    _=poll.tick()=> if let Some(state)=run_status(db,&accepted.execution_id)? {break state},
                }
            };
            emit(&mut output, format!("\nExecution state: {state}\n")).await?;
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,auto=debug")),
        )
        .with_target(false)
        .init();

    let cli = Cli::parse();
    let (cfg, bind, no_auth_local) = build_core_config(&cli)?;

    match cli.command {
        Commands::Bench {
            all,
            dag_noop,
            chain_100,
            fanout_100,
            stream_http,
            webgl_stress,
            jaq,
            sqlite,
            reflink,
            ws,
            e2e,
        } => {
            let any = dag_noop
                || chain_100
                || fanout_100
                || stream_http
                || webgl_stress
                || jaq
                || sqlite
                || reflink
                || ws
                || e2e;
            let opts = if all || !any {
                bench::BenchOptions::all()
            } else {
                bench::BenchOptions {
                    chain: chain_100 || dag_noop,
                    fanout: fanout_100 || dag_noop,
                    stream_http,
                    webgl_stress,
                    jaq,
                    sqlite,
                    reflink,
                    ws,
                    e2e,
                }
            };
            bench::run_benchmarks(opts, cfg.durability).await?;
        }

        Commands::Restore {
            ref backup_dir,
            destination,
        } => {
            let target = destination.unwrap_or(cfg.data_dir);
            ensure!(
                !target.exists() || target.read_dir()?.next().is_none(),
                "restore requires an empty destination"
            );
            let manifest = restore_backup(backup_dir, &target)?;
            println!(
                "Restored backup {} ({} files) into {}. Host is in `restored_paused` mode; run `auto resume` when ready.",
                manifest.backup_id,
                manifest.generations.iter().map(|g|g.files.len()).sum::<usize>(),
                target.display()
            );
        }

        Commands::Resume => {
            resume_restored_host(&cfg.data_dir)?;
            println!("Cleared restored_paused flag. Timers and executions will run normally.");
        }

        Commands::Backup {
            output,
            destination,
        } => {
            let output = output
                .or(destination)
                .context("missing backup destination")?;
            local_command(cfg, LocalCommand::Backup(std::path::absolute(output)?)).await?;
        }

        Commands::User { action } => {
            let db = open_db(&cfg)?;
            match action {
                UserAction::Add { username, password } => {
                    let hash = auth::hash_password(&read_secret("Password", password)?)
                        .map_err(anyhow::Error::msg)?;
                    let u = db
                        .write(move |c| queries::create_user(c, &username, &hash))
                        .await?;
                    println!("Created operator '{}' (id={})", u.username, u.id);
                }
                UserAction::List => {
                    for u in db.read(queries::list_users)? {
                        let status = if u.disabled_at.is_some() {
                            "disabled"
                        } else {
                            "active"
                        };
                        println!("{:<20} {:<10} {}", u.username, status, u.id);
                    }
                }
                UserAction::Disable { ref username } | UserAction::Enable { ref username } => {
                    let disable = matches!(action, UserAction::Disable { .. });
                    let name = username.clone();
                    db.write(move |c| queries::set_user_disabled(c, &name, disable))
                        .await?;
                    println!(
                        "{} operator '{username}'",
                        if disable { "Disabled" } else { "Enabled" }
                    );
                }
            }
        }

        Commands::Secret { action } => {
            let db = open_db(&cfg)?;
            let project = match &action {
                SecretAction::RotateKey { .. } => &None,
                SecretAction::Set { project, .. }
                | SecretAction::List { project }
                | SecretAction::Delete { project, .. } => project,
            };
            let pid = project.as_deref().map(|p| project_id(&db, p)).transpose()?;
            match action {
                SecretAction::RotateKey { new_key_file } => {
                    #[cfg(unix)]
                    ensure!(
                        !socket_path(&cfg)?.exists(),
                        "stop AUTO before rotating the vault"
                    );
                    ensure!(new_key_file.is_file(), "supply an existing new key file");
                    let current = open_vault(&cfg)?;
                    let next = Vault::open(&cfg.data_dir, None, Some(&new_key_file))?;
                    let version = db.write(move |c| current.rotate(c, &next)).await?;
                    println!("Rotated to key version {version}. Set AUTO_MASTER_KEY_FILE={} before restarting; retain the old key for older backups.",new_key_file.display());
                }
                SecretAction::Set { name, value, .. } => {
                    let value = read_secret("Secret value", value)?;
                    let vault = open_vault(&cfg)?;
                    let (ct, nonce) = vault.encrypt(value.as_bytes())?;
                    let kv = vault.key_version();
                    let meta = db
                        .write(move |c| {
                            queries::upsert_secret(c, pid.as_deref(), &name, &ct, &nonce, kv)
                        })
                        .await?;
                    println!("Saved secret '{}' (id={})", meta.name, meta.id);
                }
                SecretAction::List { .. } => {
                    for s in db.read(|c| queries::list_secrets(c, pid.as_deref()))? {
                        println!(
                            "{:<28} scope={:<10} updated={}",
                            s.name,
                            s.project_id.as_deref().unwrap_or("global"),
                            s.updated_at
                        );
                    }
                }
                SecretAction::Delete { name, .. } => {
                    let key = name.clone();
                    db.write(move |c| queries::delete_secret(c, &key, pid.as_deref()))
                        .await?;
                    println!("Deleted secret '{name}'");
                }
            }
        }

        Commands::Export {
            ref project,
            bundle,
            output,
        } => {
            let db = open_db(&cfg)?;
            if let Some(path) = bundle {
                ensure!(
                    path.is_none() || output.is_none(),
                    "duplicate bundle destination"
                );
                let output = path.or(output).context("missing bundle destination")?;
                let fs_store = open_fs(&cfg)?;
                export_project_bundle(&db, &fs_store, project, &output)?;
                println!("Exported bundle -> {}", output.display());
            } else {
                let toml_s = export_project_toml(&db, project)?;
                if let Some(output) = output {
                    std::fs::write(&output, &toml_s)?;
                    println!("Exported flow TOML -> {}", output.display());
                } else {
                    print!("{toml_s}");
                }
            }
        }

        Commands::Import { ref file, ref slug } => {
            let db = open_db(&cfg)?;
            let fs_store = open_fs(&cfg)?;
            let is_bundle = file.to_string_lossy().ends_with(".tar.zst");
            let proj = if is_bundle {
                import_project_bundle(&db, &fs_store, file, slug.clone()).await?
            } else {
                let toml_s = std::fs::read_to_string(file)?;
                let (p, _) = import_project_toml(&db, &toml_s, slug.clone()).await?;
                p
            };
            println!(
                "Imported project '{}' (slug={}, id={})",
                proj.name, proj.slug, proj.id
            );
        }

        Commands::Events { ref action } => {
            let db = open_db(&cfg)?;
            match action {
                EventsAction::Archive {
                    older_than_days,
                    out_dir,
                } => {
                    let target = out_dir
                        .clone()
                        .unwrap_or_else(|| cfg.data_dir.join("event-archives"));
                    let (count, file) = archive_old_events(&db, *older_than_days, &target).await?;
                    if count == 0 {
                        println!("No events eligible for archival");
                    } else {
                        println!("Archived {count} events -> {file}");
                    }
                }
            }
        }

        Commands::Tail { ref project, json } => {
            let db = open_db(&cfg)?;
            let proj = db
                .read(|c| queries::get_project(c, project))?
                .ok_or_else(|| anyhow::anyhow!("project '{project}' not found"))?;
            let mut last_seq = 0i64;
            eprintln!(
                "Tailing events for project '{}' ({})...",
                proj.name, proj.id
            );
            loop {
                let evs =
                    db.read(|c| queries::list_events(c, &proj.id, None, Some(last_seq), 100))?;
                for e in evs {
                    last_seq = e.seq.max(last_seq);
                    if json {
                        println!("{}", serde_json::to_string(&e)?);
                        continue;
                    }
                    println!(
                        "[#{} {}] {} box={:?} {}",
                        e.seq, e.created_at_ms, e.event_type, e.box_id, e.detail
                    );
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }

        Commands::Run {
            project,
            box_name,
            input,
            mut file,
            watch,
        } => {
            for item in &mut file {
                let (key, path) = field_pair(item)?;
                *item = format!("{key}={}", std::path::absolute(path)?.display());
            }
            local_command(
                cfg,
                LocalCommand::Run {
                    project,
                    box_name,
                    input,
                    file,
                    watch,
                },
            )
            .await?;
        }

        Commands::Serve {
            allow_insecure_remote,
            seed_starter,
            ..
        } => {
            let listener = tokio::net::TcpListener::bind(&bind).await?;
            let address = listener.local_addr()?;
            let mut cfg = cfg;
            if bind.to_string().ends_with(":0") && cfg.public_url == format!("http://{bind}") {
                cfg.public_url = format!("http://{address}");
            }
            let is_loopback = address.ip().is_loopback();
            if no_auth_local && address.ip() != std::net::Ipv4Addr::LOCALHOST {
                anyhow::bail!(
                    "--no-auth-local is strictly restricted to loopback binds (127.0.0.1)"
                );
            }
            if !is_loopback && !allow_insecure_remote {
                tracing::warn!(
                    "Binding to non-loopback address {bind}. Ensure a TLS reverse proxy terminates HTTPS in front of AUTO."
                );
            }

            let db = open_db(&cfg)?;
            let fs_store = open_fs(&cfg)?;
            let vault = open_vault(&cfg)?;
            let apps = build_app_registry();

            if !no_auth_local && db.read(queries::count_users)? == 0 {
                let password = std::env::var("AUTO_ADMIN_PASSWORD").ok();
                if password.is_some() || std::io::stdin().is_terminal() {
                    let username =
                        std::env::var("AUTO_ADMIN_USER").unwrap_or_else(|_| "admin".into());
                    let hash =
                        auth::hash_password(&read_secret("First operator password", password)?)
                            .map_err(anyhow::Error::msg)?;
                    db.write(move |c| queries::create_user(c, &username, &hash))
                        .await?;
                } else {
                    tracing::warn!(
                        "No operators configured; run `auto user add admin` to enable login"
                    );
                }
            }
            if seed_starter && !db.read(queries::is_restored_paused)? {
                let existing = db.read(queries::list_projects)?;
                if existing.is_empty() {
                    let p = templates::instantiate_template(&db, "asset-offer-feed", None).await?;
                    tracing::info!("Seeded starter project '{}' ({})", p.name, p.slug);
                }
            }

            let engine = Engine::new(
                cfg.clone(),
                db.clone(),
                fs_store.clone(),
                vault.clone(),
                apps.clone(),
            );

            #[cfg(unix)]
            let local_listener = listen_local(engine.clone()).await?;
            #[cfg(unix)]
            let local_path = socket_path(&cfg)?;
            let rec_report = run_startup_recovery(&engine).await?;
            tracing::info!(
                "Startup recovery complete: {} lost attempts reconciled, {} orphan staging removed, {} orphan store removed, restored_paused={}",
                rec_report.lost_attempts_reconciled,
                rec_report.orphan_staging_removed,
                rec_report.orphan_store_removed,
                rec_report.restored_paused
            );

            engine.start_background_services();
            #[cfg(unix)]
            tokio::spawn(serve_local(local_listener, engine.clone()));

            let ws_hub = ws::WsHub::new();
            let app_state = AppState {
                config: cfg,
                db,
                fs_store,
                vault,
                apps,
                engine: engine.clone(),
                ws_hub: ws_hub.clone(),
                no_auth_local,
                started_at: Instant::now(),
            };
            ws_hub.start_fanout(app_state.clone());

            let router = routes::build_router(app_state);
            tracing::info!(
                "AUTO engine listening on http://{address} (durability={}, no_auth_local={no_auth_local})",
                engine.config.durability
            );

            axum::serve(listener, router)
                .with_graceful_shutdown(async move {
                    let _ = tokio::signal::ctrl_c().await;
                    tracing::info!("Shutdown signal received, draining active runs...");
                    engine.shutdown(Duration::from_secs(10)).await;
                })
                .await?;
            #[cfg(unix)]
            let _ = std::fs::remove_file(local_path);
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documented_command_forms() {
        for args in [
            "serve --listen 127.0.0.1:4200 --data-dir ./tmp --no-auth-local",
            "user add alex",
            "secret set KEY --project p",
            "tail p --json",
            "run p form --input topic=a=b --file doc=test.txt --watch",
            "export p",
            "export p --bundle p.auto.tar.zst",
            "events archive --older-than 90d --out ./archive",
            "backup ./backup",
            "restore ./backup ./restored",
            "resume --data-dir ./restored",
            "bench --all",
            "bench --chain-100 --fanout-100 --jaq-matrix --reflink-publish --stream-http",
        ] {
            Cli::try_parse_from(std::iter::once("auto").chain(args.split_whitespace())).unwrap();
        }
        assert_eq!(field_pair("topic=a=b").unwrap(), ("topic", "a=b"));
        assert!(parse_days("-1d").is_err());
    }

    #[test]
    fn cli_overrides_config_file() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        std::fs::write(
            dir.path().join("config.toml"),
            "cpu_concurrency=1\nfs_concurrency=7\ndurability='balanced'\n",
        )?;
        let cli = Cli::try_parse_from([
            "auto",
            "serve",
            "--data-dir",
            dir.path().to_str().unwrap(),
            "--cpu-concurrency",
            "3",
            "--durability",
            "strict",
        ])?;
        let (cfg, _, _) = build_core_config(&cli)?;
        assert_eq!(
            (cfg.cpu_concurrency, cfg.fs_concurrency, cfg.durability),
            (3, 7, DurabilityMode::Strict)
        );
        Ok(())
    }

    #[tokio::test]
    async fn run_waits_for_downstream_and_reports_failure() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let cfg = CoreConfig {
            data_dir: dir.path().to_owned(),
            ..Default::default()
        };
        let db = open_db(&cfg)?;
        import_project_toml(
            &db,
            r#"
            [project]
            name="Demo"
            slug="demo"
            [[boxes]]
            id="form"
            name="form"
            app="input_form"
            pos=[0.0,0.0]
            config={fields=[{name="topic",type="text",required=true}]}
            [[boxes]]
            id="tx"
            name="tx"
            app="transform_data"
            pos=[1.0,1.0]
            config={expression=".topic",output_filename="topic.json"}
            [[edges]]
            from="form:out"
            to="tx:in"
            kind="data"
        "#,
            None,
        )
        .await?;
        let pid = project_id(&db, "demo")?;
        drop(db);
        let run = |input| LocalCommand::Run {
            project: "demo".into(),
            box_name: "form".into(),
            input,
            file: vec![],
            watch: false,
        };
        tokio::time::timeout(
            Duration::from_secs(10),
            local_command(cfg.clone(), run(vec!["topic=proof".into()])),
        )
        .await??;
        let db = open_db(&cfg)?;
        let tx = db
            .read(|c| queries::get_box_by_name_or_id(c, &pid, "tx"))?
            .unwrap();
        let files =
            db.read(|c| queries::list_generation_files(c, &tx.current_generation_id.unwrap()))?;
        let data = std::fs::read(cfg.data_dir.join(&files[0].rel_path))?;
        assert_eq!(serde_json::from_slice::<Value>(&data)?, json!("proof"));
        drop(db);
        let err = tokio::time::timeout(Duration::from_secs(10), local_command(cfg, run(vec![])))
            .await?
            .unwrap_err();
        assert!(err.to_string().contains("topic"), "{err}");
        Ok(())
    }
}
