//! Additional human-readable commands over the same authenticated transport.
use crate::control::{op, request_builder};
use anyhow::{ensure, Context, Result};
use auto_core::CoreConfig;
use clap::Subcommand;
use serde_json::{json, Value};
use std::path::PathBuf;
#[derive(Subcommand)]
pub enum Ops {
    /// Inspect a named box or an execution.
    Box {
        project: String,
        id: String,
    },
    Execution {
        project: String,
        id: String,
    },
    Cancel {
        project: String,
        id: String,
    },
    Retry {
        project: String,
        id: String,
    },
    /// Run a project’s saved example tests, or evaluate one box against recorded inputs.
    Test {
        project: String,
        #[arg(long)]
        at: Option<String>,
        #[arg(long)]
        box_id: Option<String>,
        #[arg(long)]
        execution: Option<String>,
        #[arg(long)]
        input: Option<String>,
    },
    /// Inspect the baseline, or record a decision on this exact review.
    Review {
        project: String,
        id: String,
        #[arg(value_parser=["approve","reject"])]
        decision: Option<String>,
        #[arg(long)]
        comment: Option<String>,
    },
    View {
        #[command(subcommand)]
        action: View,
    },
    Location {
        project: String,
        #[arg(long)]
        at: Option<String>,
        #[arg(long)]
        time: Option<String>,
        #[arg(long)]
        view: Option<String>,
    },
    #[command(hide = true)]
    Lens {
        project: String,
        definition: String,
        #[arg(long)]
        at: Option<String>,
    },
    Publication {
        project: String,
        slot: String,
        #[arg(long)]
        at: Option<String>,
    },
    Republish {
        project: String,
        slot: String,
        version: i64,
        #[arg(long)]
        expected_version: i64,
    },
    Withdraw {
        project: String,
        slot: String,
        #[arg(long)]
        expected_version: i64,
    },
    Timer {
        #[command(subcommand)]
        action: Timer,
    },
    Files {
        project: String,
        generation: String,
    },
    /// Stream an immutable occurrence to stdout.
    File {
        project: String,
        id: String,
    },
    /// Stage a local asset without starting any work.
    Upload {
        project: String,
        box_id: String,
        path: PathBuf,
    },
    /// Record independent evidence for an uncertain request.
    Reconcile {
        project: String,
        effect: String,
        evidence: String,
    },
}
#[derive(Subcommand)]
pub enum Timer {
    Next {
        project: String,
        box_id: String,
    },
    Skip {
        project: String,
        box_id: String,
        scheduled_at_ms: i64,
        #[arg(long)]
        schedule_version: i64,
    },
}
#[derive(Subcommand)]
pub enum View {
    List {
        project: String,
        #[arg(long)]
        at: Option<String>,
    },
    Render {
        project: String,
        id: String,
        #[arg(long)]
        at: Option<String>,
        #[arg(long)]
        time: Option<String>,
        #[arg(long, default_value = "{}")]
        selection: String,
    },
    Save {
        project: String,
        definition: String,
    },
}
fn parse(s: &str) -> Result<Value> {
    if s == "-" {
        Ok(serde_json::from_reader(std::io::stdin())?)
    } else {
        Ok(serde_json::from_str(s)?)
    }
}
fn cursor(at: Option<String>) -> String {
    at.map(|s| format!("?at={}", s.replace('+', "%2B")))
        .unwrap_or_default()
}
pub async fn execute(cfg: &CoreConfig, cmd: Ops) -> Result<()> {
    use Ops::*;
    let (p, path, obj) = match cmd {
        Box { project, id } => (project, format!("boxes/{id}"), None),
        Execution { project, id } => (project, format!("executions/{id}"), None),
        Cancel { project, id } => (project, format!("executions/{id}/cancel"), Some(json!({}))),
        Retry { project, id } => (project, format!("executions/{id}/retry"), Some(json!({}))),
        Test {
            project,
            at,
            box_id,
            execution,
            input,
        } => {
            let mut body = json!({"at":at});
            if let Some(data) = input {
                body["input"] = parse(&data)?;
            }
            if let Some(id) = execution {
                body["execution_id"] = json!(id);
            }
            (
                project,
                box_id
                    .map(|b| format!("boxes/{b}/tests"))
                    .unwrap_or_else(|| "tests".into()),
                Some(body),
            )
        }
        Review {
            project,
            id,
            decision,
            comment,
        } => {
            if let Some(d) = decision {
                (
                    project,
                    format!("executions/{id}/submit"),
                    Some(json!({"version":1,"decision":d,"comment":comment})),
                )
            } else {
                (project, format!("executions/{id}/review"), None)
            }
        }
        View { action } => match action {
            self::View::List { project, at } => (project, format!("views{}", cursor(at)), None),
            self::View::Render {
                project,
                id,
                at,
                time,
                selection,
            } => (
                project,
                format!("views/{id}/query"),
                Some(json!({"at":at,"time":time,"selection":parse(&selection)?})),
            ),
            self::View::Save {
                project,
                definition,
            } => (project, "views".to_string(), Some(parse(&definition)?)),
        },
        Location {
            project,
            at,
            time,
            view,
        } => {
            let mut q = Vec::new();
            for (key, opt) in [("at", at), ("time", time), ("view", view)] {
                if let Some(x) = opt {
                    ensure!(!x.contains(['&', '#', '?']), "Invalid location");
                    q.push(format!("{key}={x}"))
                }
            }
            (project, format!("location?{}", q.join("&")), None)
        }
        Lens {
            project,
            definition,
            at,
        } => (
            project,
            "inspect".into(),
            Some(json!({"definition":parse(&definition)?,"at":at})),
        ),
        Publication { project, slot, at } => (project, format!("slots/{slot}{}", cursor(at)), None),
        Republish {
            project,
            slot,
            version,
            expected_version,
        } => (
            project,
            format!("slots/{slot}/actions"),
            Some(
                json!({"action":"republish","version":version,"expected_version":expected_version}),
            ),
        ),
        Withdraw {
            project,
            slot,
            expected_version,
        } => (
            project,
            format!("slots/{slot}/actions"),
            Some(json!({"action":"withdraw","expected_version":expected_version})),
        ),
        Files {
            project,
            generation,
        } => (project, format!("generations/{generation}/files"), None),
        Timer { action } => match action {
            self::Timer::Next { project, box_id } => {
                (project, format!("boxes/{box_id}/occurrences"), None)
            }
            self::Timer::Skip {
                project,
                box_id,
                scheduled_at_ms,
                schedule_version,
            } => (
                project,
                format!("boxes/{box_id}/exceptions"),
                Some(
                    json!({"scheduled_at_ms":scheduled_at_ms,"schedule_version":schedule_version}),
                ),
            ),
        },
        Reconcile {
            project,
            effect,
            evidence,
        } => (
            project,
            format!("effects/{effect}/reconcile"),
            Some(json!({"evidence":evidence})),
        ),
        File { project, id } => {
            use std::io::Write;
            let mut r = request_builder(cfg, "GET", &format!("projects/{project}/files/{id}"))?
                .send()
                .await?
                .error_for_status()?;
            while let Some(bytes) = r.chunk().await? {
                std::io::stdout().write_all(&bytes)?
            }
            return Ok(());
        }
        Upload {
            project,
            box_id,
            path,
        } => {
            let body = reqwest::multipart::Form::new().file("file", path).await?;
            let response = request_builder(
                cfg,
                "POST",
                &format!("projects/{project}/uploads?box_id={box_id}"),
            )?
            .multipart(body)
            .send()
            .await?;
            ensure!(
                response.status().is_success(),
                "Upload failed: {}",
                response.text().await?
            );
            println!(
                "{}",
                response.text().await.context("missing upload receipt")?
            );
            return Ok(());
        }
    };
    op(
        cfg,
        if obj.is_some() { "POST" } else { "GET" },
        &format!("projects/{p}/{path}"),
        obj,
    )
    .await
}
