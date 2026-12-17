//! Live assistant commands. All state transitions go through the same authenticated routes.
use crate::control::op;
use anyhow::{ensure, Context, Result};
use auto_core::CoreConfig;
use clap::Subcommand;
use serde_json::{json, Value};
use std::io::Read;

#[derive(Subcommand)]
pub enum AiCli {
    /// Open a private thread. Use its id with ask.
    Chat {
        project: String,
        #[arg(long, default_value = "main")]
        branch: String,
        #[arg(long)]
        subject: Option<String>,
    },
    /// Ask about a selection. Use - for a message on stdin.
    Ask {
        project: String,
        thread: String,
        #[arg(default_value = "-")]
        message: String,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        reasoning: Option<String>,
        #[arg(long)]
        at: Option<String>,
        #[arg(long = "box")]
        box_id: Option<String>,
        #[arg(long = "file")]
        file_id: Option<String>,
        #[arg(long = "row")]
        row_key: Option<String>,
        /// Send a human message without invoking the assistant.
        #[arg(long)]
        human: bool,
        /// Repeat a request with the digest from its reviewed egress preview.
        #[arg(long, value_name = "DIGEST", conflicts_with = "human")]
        confirm_egress: Option<String>,
    },
    /// Inspect a thread or change its visibility.
    Thread {
        #[command(subcommand)]
        action: Threads,
    },
    /// Inspect or cancel a turn.
    Turn {
        #[command(subcommand)]
        action: Turns,
    },
    /// Inspect and accept a checked change.
    Proposal {
        #[command(subcommand)]
        action: Proposals,
    },
    /// List model profiles and configure the assistant.
    Model {
        #[command(subcommand)]
        action: Models,
    },
}
#[derive(Subcommand)]
pub enum Threads {
    List {
        project: String,
    },
    Show {
        project: String,
        id: String,
    },
    /// Share a thread project-wide. Pass --private to restore owner-only visibility.
    Share {
        project: String,
        id: String,
        #[arg(long)]
        private: bool,
    },
    Delete {
        project: String,
        id: String,
    },
}
#[derive(Subcommand)]
pub enum Turns {
    Show { project: String, id: String },
    Cancel { project: String, id: String },
}
#[derive(Subcommand)]
pub enum Proposals {
    Show {
        project: String,
        id: String,
    },
    Apply {
        project: String,
        id: String,
        #[arg(long)]
        expected_head: String,
        #[arg(long)]
        digest: String,
    },
    Dismiss {
        project: String,
        id: String,
    },
    Refresh {
        project: String,
        id: String,
    },
}
#[derive(Subcommand)]
pub enum Models {
    List,
    Show {
        key: String,
    },
    Policy {
        project: String,
    },
    Usage {
        project: String,
    },
    Use {
        project: String,
        model: String,
        #[arg(long)]
        reasoning: Option<String>,
    },
    /// Replace the full project assistant policy. Pass - to read JSON on stdin.
    Configure {
        project: String,
        #[arg(default_value = "-")]
        policy: String,
    },
}

fn body(text: String) -> Result<String> {
    let text = if text == "-" {
        let mut s = String::new();
        std::io::stdin().take(24577).read_to_string(&mut s)?;
        s
    } else {
        text
    };
    ensure!(text.len() <= 24576, "Input exceeds 24 KiB");
    Ok(text)
}
fn segment(s: String) -> Result<String> {
    ensure!(
        !s.is_empty()
            && s.len() <= 256
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
        "Use a project slug or opaque identifier"
    );
    Ok(s)
}
fn path(project: String, tail: &str) -> Result<String> {
    Ok(format!("projects/{}/{tail}", segment(project)?))
}

pub async fn execute(cfg: &CoreConfig, cmd: AiCli) -> Result<()> {
    let (method, url, data) = match cmd {
        AiCli::Chat {
            project,
            branch,
            subject,
        } => (
            "POST",
            path(project, "threads")?,
            Some(json!({"subject":subject,"branch":branch})),
        ),
        AiCli::Ask {
            project,
            thread,
            message,
            at,
            model,
            reasoning,
            box_id,
            file_id,
            row_key,
            human,
            confirm_egress,
        } => {
            let payload = json!({"message":body(message)?,"at":at,"model":model,"reasoning":reasoning,
 "selection":{"box_id":box_id,"file_id":file_id,"row_key":row_key},"kind":if human{"human"}else{"ask"},
 "confirm_egress":confirm_egress.is_some(),"egress_digest":confirm_egress});
            (
                "POST",
                path(project, &format!("threads/{}/messages", segment(thread)?))?,
                Some(payload),
            )
        }
        AiCli::Thread { action } => match action {
            Threads::List { project } => ("GET", path(project, "threads")?, None),
            Threads::Show { project, id } => (
                "GET",
                path(project, &format!("threads/{}", segment(id)?))?,
                None,
            ),
            Threads::Share {
                project,
                id,
                private,
            } => (
                "PUT",
                path(project, &format!("threads/{}/visibility", segment(id)?))?,
                Some(json!({"visibility":if private{"private"}else{"project"}})),
            ),
            Threads::Delete { project, id } => (
                "DELETE",
                path(project, &format!("threads/{}", segment(id)?))?,
                None,
            ),
        },
        AiCli::Turn { action } => match action {
            Turns::Show { project, id } => (
                "GET",
                path(project, &format!("turns/{}", segment(id)?))?,
                None,
            ),
            Turns::Cancel { project, id } => (
                "POST",
                path(project, &format!("turns/{}/cancel", segment(id)?))?,
                None,
            ),
        },
        AiCli::Proposal { action } => match action {
            Proposals::Show { project, id } => (
                "GET",
                path(project, &format!("proposals/{}", segment(id)?))?,
                None,
            ),
            Proposals::Apply {
                project,
                id,
                digest,
                expected_head,
            } => (
                "POST",
                path(project, &format!("proposals/{}/apply", segment(id)?))?,
                Some(json!({"digest":digest,"expected_head":expected_head})),
            ),
            Proposals::Dismiss { project, id } => (
                "POST",
                path(project, &format!("proposals/{}/dismiss", segment(id)?))?,
                None,
            ),
            Proposals::Refresh { project, id } => (
                "POST",
                path(project, &format!("proposals/{}/refresh", segment(id)?))?,
                None,
            ),
        },
        AiCli::Model { action } => match action {
            Models::List => ("GET", "models".to_string(), None),
            Models::Show { key } => ("GET", format!("models/{}", segment(key)?), None),
            Models::Usage { project } => ("GET", path(project, "usage")?, None),
            Models::Policy { project } => ("GET", path(project, "ai-policy")?, None),
            Models::Use {
                project,
                model,
                reasoning,
            } => (
                "PUT",
                path(project, "preferences/model")?,
                Some(json!({"model":model,"reasoning":reasoning})),
            ),
            Models::Configure { project, policy } => {
                let v: Value =
                    serde_json::from_str(&body(policy)?).context("Expected a JSON policy")?;
                ("PUT", path(project, "ai-policy")?, Some(v))
            }
        },
    };
    op(cfg, method, &url, data).await
}
#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    #[derive(Parser)]
    struct Wrapper {
        #[command(subcommand)]
        cmd: AiCli,
    }
    #[test]
    fn valid_commands() {
        use clap::CommandFactory;
        Wrapper::command().debug_assert();
        assert!(Wrapper::try_parse_from([
            "auto",
            "model",
            "use",
            "a",
            "ember",
            "--reasoning",
            "minimal"
        ])
        .is_ok());
        assert!(Wrapper::try_parse_from([
            "auto",
            "ask",
            "demo",
            "thread",
            "Drop file",
            "--human",
            "--confirm-egress",
            "digest"
        ])
        .is_err());
        assert!(segment("../status".into()).is_err());
    }
}
