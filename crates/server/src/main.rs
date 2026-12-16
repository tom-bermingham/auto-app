mod auth;
mod bench;
mod routes;
mod state;
mod templates;
mod ws;

use auto_apps::build_app_registry;
use auto_core::db::{queries, Database};
use auto_core::engine::{Engine, EngineEvent, RunRequest};
use auto_core::fs_store::FileStore;
use auto_core::model::{ExecutionState, TriggerCause};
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
use state::AppState;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(name = "auto", version, about = "AUTO — Local-first high-speed visual automation engine")]
struct Cli {
    /// Data directory (overrides AUTO_DATA_DIR; defaults to ./auto-data)
    #[arg(long, env = "AUTO_DATA_DIR", default_value = "./auto-data")]
    data_dir: PathBuf,

    /// Public base URL for capability links (overrides AUTO_PUBLIC_URL)
    #[arg(long, env = "AUTO_PUBLIC_URL")]
    public_url: Option<String>,

    /// SQLite durability mode: strict | balanced
    #[arg(long, env = "AUTO_DURABILITY", default_value = "balanced")]
    durability: String,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Start the AUTO HTTP + Binary WebSocket server & execution engine
    Serve {
        #[arg(long, env = "AUTO_BIND", default_value = "127.0.0.1:4000")]
        bind: String,
        /// Disable login requirement on loopback for instant local development
        #[arg(long, env = "AUTO_NO_AUTH_LOCAL", default_value_t = false)]
        no_auth_local: bool,
        /// Allow non-loopback bind without TLS reverse proxy check
        #[arg(long, default_value_t = false)]
        allow_insecure_remote: bool,
        /// Seed default starter project on first boot if database has zero projects
        #[arg(long, default_value_t = true)]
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
        #[arg(long, default_value_t = false)]
        watch: bool,
    },
    /// Tail live structured events for a project
    Tail {
        project: String,
    },
    /// Export a project as .auto.toml or bundled .auto.tar.zst
    Export {
        project: String,
        #[arg(long, default_value_t = false)]
        bundle: bool,
        #[arg(short, long)]
        output: PathBuf,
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
        #[arg(short, long)]
        output: PathBuf,
    },
    /// Restore a backup directory (sets restored_paused = true)
    Restore {
        backup_dir: PathBuf,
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
        jaq: bool,
        #[arg(long)]
        sqlite: bool,
        #[arg(long)]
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
        password: String,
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
    Set {
        name: String,
        value: String,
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
        #[arg(long, default_value_t = 30)]
        older_than_days: i64,
        #[arg(long)]
        out_dir: Option<PathBuf>,
    },
}

fn build_core_config(cli: &Cli, bind_opt: Option<&str>) -> CoreConfig {
    let mut cfg = CoreConfig::default();
    cfg.data_dir = cli.data_dir.clone();
    cfg.durability = cli.durability.parse::<DurabilityMode>().unwrap_or(DurabilityMode::Balanced);
    if let Some(ref pu) = cli.public_url {
        cfg.public_url = pu.clone();
    } else if let Some(b) = bind_opt {
        cfg.public_url = format!("http://{b}");
    }
    if let Ok(al) = std::env::var("AUTO_HTTP_ALLOWLIST") {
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
    if let Ok(mkf) = std::env::var("AUTO_MASTER_KEY_FILE") {
        if !mkf.trim().is_empty() {
            cfg.master_key_file = Some(PathBuf::from(mkf));
        }
    }
    cfg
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
    Ok(Vault::open(
        &cfg.data_dir,
        cfg.master_key_hex.as_deref(),
        cfg.master_key_file.as_deref(),
    )?)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,auto=debug")),
        )
        .with_target(false)
        .init();

    let cli = Cli::parse();

    match cli.command {
        Commands::Bench {
            all,
            dag_noop,
            jaq,
            sqlite,
            reflink,
            ws,
            e2e,
        } => {
            let any = dag_noop || jaq || sqlite || reflink || ws || e2e;
            let opts = if all || !any {
                bench::BenchOptions::all()
            } else {
                bench::BenchOptions {
                    dag_noop,
                    jaq,
                    sqlite,
                    reflink,
                    ws,
                    e2e,
                }
            };
            bench::run_benchmarks(opts).await?;
        }

        Commands::Restore { ref backup_dir } => {
            let cfg = build_core_config(&cli, None);
            let manifest = restore_backup(backup_dir, &cfg.data_dir)?;
            println!(
                "Restored backup {} ({} files) into {}. Host is in `restored_paused` mode; run `auto resume` when ready.",
                manifest.backup_id,
                manifest.files.len(),
                cfg.data_dir.display()
            );
        }

        Commands::Resume => {
            let cfg = build_core_config(&cli, None);
            resume_restored_host(&cfg.data_dir)?;
            println!("Cleared restored_paused flag. Timers and executions will run normally.");
        }

        Commands::Backup { ref output } => {
            let cfg = build_core_config(&cli, None);
            let db = open_db(&cfg)?;
            let fs_store = open_fs(&cfg)?;
            let barrier = tokio::sync::RwLock::new(());
            let manifest = create_online_backup(&db, &fs_store, &barrier, output).await?;
            println!(
                "Backup complete: {} (id={}, {} generations, {} files)",
                output.display(),
                manifest.backup_id,
                manifest.generation_count,
                manifest.files.len()
            );
        }

        Commands::User { ref action } => {
            let cfg = build_core_config(&cli, None);
            let db = open_db(&cfg)?;
            match action {
                UserAction::Add { username, password } => {
                    let hash = auth::hash_password(password).map_err(|e| anyhow::anyhow!(e))?;
                    let u = db.write_sync(|c| queries::create_user(c, username, &hash))?;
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
                UserAction::Disable { username } => {
                    db.write_sync(|c| queries::set_user_disabled(c, username, true))?;
                    println!("Disabled operator '{username}'");
                }
                UserAction::Enable { username } => {
                    db.write_sync(|c| queries::set_user_disabled(c, username, false))?;
                    println!("Enabled operator '{username}'");
                }
            }
        }

        Commands::Secret { ref action } => {
            let cfg = build_core_config(&cli, None);
            let db = open_db(&cfg)?;
            let vault = open_vault(&cfg)?;
            match action {
                SecretAction::Set {
                    name,
                    value,
                    project,
                } => {
                    let pid = match project {
                        Some(p) => db.read(|c| queries::get_project(c, p))?.map(|x| x.id),
                        None => None,
                    };
                    let (ct, nonce) = vault.encrypt(value.as_bytes())?;
                    let kv = vault.key_version();
                    let meta = db.write_sync(|c| {
                        queries::upsert_secret(c, pid.as_deref(), name, &ct, &nonce, kv)
                    })?;
                    println!("Saved secret '{}' (id={})", meta.name, meta.id);
                }
                SecretAction::List { project } => {
                    let pid = match project {
                        Some(p) => db.read(|c| queries::get_project(c, p))?.map(|x| x.id),
                        None => None,
                    };
                    for s in db.read(|c| queries::list_secrets(c, pid.as_deref()))? {
                        println!(
                            "{:<28} scope={:<10} updated={}",
                            s.name,
                            s.project_id.as_deref().unwrap_or("global"),
                            s.updated_at
                        );
                    }
                }
                SecretAction::Delete { name, project } => {
                    let pid = match project {
                        Some(p) => db.read(|c| queries::get_project(c, p))?.map(|x| x.id),
                        None => None,
                    };
                    db.write_sync(|c| queries::delete_secret(c, name, pid.as_deref()))?;
                    println!("Deleted secret '{name}'");
                }
            }
        }

        Commands::Export {
            ref project,
            bundle,
            ref output,
        } => {
            let cfg = build_core_config(&cli, None);
            let db = open_db(&cfg)?;
            let fs_store = open_fs(&cfg)?;
            if bundle {
                export_project_bundle(&db, &fs_store, project, output)?;
                println!("Exported bundle -> {}", output.display());
            } else {
                let toml_s = export_project_toml(&db, project)?;
                std::fs::write(output, &toml_s)?;
                println!("Exported flow TOML -> {}", output.display());
            }
        }

        Commands::Import { ref file, ref slug } => {
            let cfg = build_core_config(&cli, None);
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
            let cfg = build_core_config(&cli, None);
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
                    println!("Archived {count} events -> {file}");
                }
            }
        }

        Commands::Tail { ref project } => {
            let cfg = build_core_config(&cli, None);
            let db = open_db(&cfg)?;
            let proj = db
                .read(|c| queries::get_project(c, project))?
                .ok_or_else(|| anyhow::anyhow!("project '{project}' not found"))?;
            let mut last_seq = 0i64;
            println!(
                "Tailing events for project '{}' ({})...",
                proj.name, proj.id
            );
            loop {
                let evs = db.read(|c| {
                    queries::list_events(c, &proj.id, None, Some(last_seq), 100)
                })?;
                for e in evs {
                    last_seq = e.seq.max(last_seq);
                    println!(
                        "[#{} {}] {} box={:?} {}",
                        e.seq, e.created_at_ms, e.event_type, e.box_id, e.detail
                    );
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }

        Commands::Run {
            ref project,
            ref box_name,
            watch,
        } => {
            let cfg = build_core_config(&cli, None);
            let db = open_db(&cfg)?;
            let fs_store = open_fs(&cfg)?;
            let vault = open_vault(&cfg)?;
            let apps = build_app_registry();
            let engine = Engine::new(cfg, db.clone(), fs_store, vault, apps);
            engine.start_background_services();

            let proj = db
                .read(|c| queries::get_project(c, project))?
                .ok_or_else(|| anyhow::anyhow!("project '{project}' not found"))?;
            let b = db
                .read(|c| queries::get_box_by_name_or_id(c, &proj.id, box_name))?
                .ok_or_else(|| anyhow::anyhow!("box '{box_name}' not found"))?;

            let mut rx = engine.subscribe();
            let accepted = engine
                .run_box(RunRequest {
                    box_id: b.id.clone(),
                    actor_user_id: None,
                    idempotency_key: None,
                    expected_config_rev: None,
                    cause: TriggerCause::Cli,
                    form_payload: None,
                })
                .await?;
            println!(
                "Accepted execution {} (trace={})",
                accepted.execution_id, accepted.trace_id
            );

            if watch {
                loop {
                    if let Ok(ev) = tokio::time::timeout(Duration::from_millis(300), rx.recv()).await
                    {
                        if let Ok(EngineEvent::StreamChunk { box_id, text, .. }) = ev {
                            if box_id == b.id {
                                print!("{text}");
                            }
                        }
                    }
                    if let Some(ex) = db.read(|c| queries::get_execution(c, &accepted.execution_id))?
                    {
                        if matches!(
                            ex.state,
                            ExecutionState::Succeeded
                                | ExecutionState::Failed
                                | ExecutionState::Cancelled
                                | ExecutionState::WaitingHuman
                        ) {
                            println!(
                                "\nExecution finished with state: {}",
                                ex.state.as_str()
                            );
                            break;
                        }
                    }
                }
            }
            engine.shutdown(Duration::from_secs(3)).await;
        }

        Commands::Serve {
            ref bind,
            no_auth_local,
            allow_insecure_remote,
            seed_starter,
        } => {
            let is_loopback = bind.starts_with("127.0.0.1:")
                || bind.starts_with("localhost:")
                || bind.starts_with("[::1]:");
            if no_auth_local && !is_loopback {
                anyhow::bail!(
                    "--no-auth-local is strictly restricted to loopback binds (127.0.0.1)"
                );
            }
            if !is_loopback && !allow_insecure_remote {
                tracing::warn!(
                    "Binding to non-loopback address {bind}. Ensure a TLS reverse proxy terminates HTTPS in front of AUTO."
                );
            }

            let cfg = build_core_config(&cli, Some(bind));
            let db = open_db(&cfg)?;
            let fs_store = open_fs(&cfg)?;
            let vault = open_vault(&cfg)?;
            let apps = build_app_registry();

            if seed_starter {
                let existing = db.read(queries::list_projects)?;
                if existing.is_empty() {
                    let p = templates::instantiate_template(&db, "asset-offer-feed", None)?;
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

            let rec_report = run_startup_recovery(&engine).await?;
            tracing::info!(
                "Startup recovery complete: {} lost attempts reconciled, {} orphan staging removed, {} orphan store removed, restored_paused={}",
                rec_report.lost_attempts_reconciled,
                rec_report.orphan_staging_removed,
                rec_report.orphan_store_removed,
                rec_report.restored_paused
            );

            engine.start_background_services();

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
            let listener = tokio::net::TcpListener::bind(bind).await?;
            tracing::info!(
                "AUTO engine listening on http://{bind} (durability={}, no_auth_local={no_auth_local})",
                cli.durability
            );

            axum::serve(listener, router)
                .with_graceful_shutdown(async move {
                    let _ = tokio::signal::ctrl_c().await;
                    tracing::info!("Shutdown signal received, draining active runs...");
                    engine.shutdown(Duration::from_secs(10)).await;
                })
                .await?;
        }
    }

    Ok(())
}
