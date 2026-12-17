use anyhow::{bail, ensure, Context};
use auto_core::CoreConfig;
use clap::Subcommand;
use serde_json::{json, Value};
use std::path::PathBuf;
pub fn default_dir() -> PathBuf {
    if std::path::Path::new(".auto-data/auto.sqlite3").exists() {
        return ".auto-data".into();
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    if cfg!(windows) {
        return PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("AUTO");
    }
    if cfg!(target_os = "macos") {
        return home.join("Library/Application Support/AUTO");
    }
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or(home.join(".local/share"))
        .join("auto")
}
#[derive(Subcommand)]
pub enum ProjectAction {
    List,
    Create {
        name: String,
        #[arg(long)]
        example: Option<String>,
    },
    Pause {
        project: String,
    },
    Enable {
        project: String,
    },
    State {
        project: String,
    },
}
pub fn launch(url: &str) {
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("open");
    #[cfg(windows)]
    let mut cmd = {
        let mut c = std::process::Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    };
    #[cfg(all(not(target_os = "macos"), not(windows)))]
    let mut cmd = std::process::Command::new("xdg-open");
    if let Err(err) = cmd.arg(url).spawn() {
        eprintln!("Open the printed address in a browser ({err})");
    }
}
pub fn request_builder(
    cfg: &CoreConfig,
    method: &str,
    path: &str,
) -> anyhow::Result<reqwest::RequestBuilder> {
    let info: Value = serde_json::from_slice(
        &std::fs::read(cfg.data_dir.join("control/session.json"))
            .context("Start auto serve for live commands")?,
    )?;
    let mut addr: std::net::SocketAddr = info["address"]
        .as_str()
        .context("missing address")?
        .parse()?;
    if addr.ip().is_unspecified() {
        addr.set_ip(if addr.is_ipv4() {
            std::net::Ipv4Addr::LOCALHOST.into()
        } else {
            std::net::Ipv6Addr::LOCALHOST.into()
        });
    }
    ensure!(
        addr.ip().is_loopback(),
        "control commands need a loopback listener"
    );
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(150))
        .build()?;
    let r = client
        .request(
            method.parse()?,
            format!("http://{addr}/api/v2/{}", path.trim_start_matches('/')),
        )
        .bearer_auth(info["token"].as_str().context("control credential")?)
        .header(
            "Idempotency-Key",
            std::env::var("AUTO_REQUEST_ID").unwrap_or_else(|_| auto_core::new_ulid()),
        );
    Ok(r)
}
pub async fn request(
    cfg: &CoreConfig,
    method: &str,
    path: &str,
    data: Option<Value>,
) -> anyhow::Result<Value> {
    let mut r = request_builder(cfg, method, path)?;
    if let Some(body) = data {
        r = r.json(&body)
    }
    let res = r.send().await?;
    let status = res.status();
    let bytes = res.bytes().await?;
    if !status.is_success() {
        bail!("{status}: {}", String::from_utf8_lossy(&bytes))
    }
    Ok(serde_json::from_slice(&bytes).unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes))))
}
pub async fn op(
    cfg: &CoreConfig,
    method: &str,
    path: &str,
    data: Option<Value>,
) -> anyhow::Result<()> {
    let v = request(cfg, method, path, data).await?;
    println!("{}", serde_json::to_string_pretty(&v)?);
    Ok(())
}
pub async fn project(cfg: &CoreConfig, a: ProjectAction) -> anyhow::Result<()> {
    let enabled = matches!(a, ProjectAction::Enable { .. });
    match a {
        ProjectAction::List => op(cfg, "GET", "projects", None).await,
        ProjectAction::Create { name, example } => {
            op(
                cfg,
                "POST",
                "projects",
                Some(json!({"name":name,"example":example})),
            )
            .await
        }
        ProjectAction::State { project } => {
            op(cfg, "GET", &format!("projects/{project}/state"), None).await
        }
        ProjectAction::Pause { project } | ProjectAction::Enable { project } => {
            let path = format!("projects/{project}/state");
            let view = request(cfg, "GET", &path, None).await?;
            op(
                cfg,
                "POST",
                &path,
                Some(json!({"paused":!enabled,"version":view["version"]})),
            )
            .await
        }
    }
}
pub async fn maintenance(
    cfg: &CoreConfig,
    kind: &str,
    apply: Option<String>,
) -> anyhow::Result<()> {
    match apply {
        Some(plan) => op(cfg, "POST", kind, Some(json!({"plan":plan}))).await,
        None => op(cfg, "GET", kind, None).await,
    }
}
pub(super) async fn user(cfg: &CoreConfig, a: super::UserAction) -> anyhow::Result<()> {
    use super::UserAction::*;
    match a{
 Add{username,password,role}=>op(cfg,"POST","users",Some(json!({"username":username,"role":role,"password":super::read_secret("Password",password)?}))).await,
 List=>op(cfg,"GET","users",None).await,
 _=>{
 let users=request(cfg,"GET","users",None).await?;
 let (name,method,suffix,body)=match a{
 Enable{username}=>(username,"POST","/enable",Some(json!({}))),
 Disable{username}=>(username,"DELETE","",None),
 Password{username}=>(username,"PUT","/password",Some(json!({"password":super::read_secret("New password",None)?}))),
 _=>unreachable!()};
 let id=users["users"].as_array().and_then(|a|a.iter().find(|u|u["username"]==name)).and_then(|u|u["id"].as_str()).context("unknown user")?;
 op(cfg,method,&format!("users/{id}{suffix}"),body).await
 }
 }
}
pub(super) async fn secret(cfg: &CoreConfig, a: super::SecretAction) -> anyhow::Result<()> {
    use super::SecretAction::*;
    let project = match &a {
        Set { project, .. } | List { project } | Delete { project, .. } => project,
        _ => bail!("Stop AUTO before rotating the vault"),
    };
    let mut query = String::new();
    let mut pid = Value::Null;
    if let Some(p) = project {
        ensure!(
            p.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c)),
            "provide the project ID or slug"
        );
        pid =
            request(cfg, "GET", &format!("projects/{p}/state"), None).await?["project_id"].clone();
        query = format!("?project_id={}", pid.as_str().context("unknown project")?);
    }
    if let Set { name, .. } | Delete { name, .. } = &a {
        ensure!(
            !name.is_empty()
                && name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
                && !matches!(name.as_str(), "." | ".."),
            "invalid secret name"
        )
    }
    match a {
        Set { name, value, .. } => {
            op(
                cfg,
                "PUT",
                &format!("secrets/{name}"),
                Some(json!({"value":super::read_secret("Secret value",value)?,"project_id":pid})),
            )
            .await
        }
        List { .. } => op(cfg, "GET", &format!("secrets{query}"), None).await,
        Delete { name, .. } => op(cfg, "DELETE", &format!("secrets/{name}{query}"), None).await,
        _ => unreachable!(),
    }
}
