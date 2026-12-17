//! Offline inference adapter. Only the pinned GGUF next to the executable is eligible.
//! A private, ephemeral loopback worker runs one query at a time. No provider fallback.
use serde_json::{json, Value};
use std::{path::PathBuf, sync::OnceLock, time::Duration};
use tokio::{
    process::{Child, Command},
    sync::Mutex,
};
const SHA: &str = "00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4";
fn dir() -> PathBuf {
    std::env::current_exe()
        .expect("current executable")
        .parent()
        .unwrap()
        .join("models")
}
fn model() -> PathBuf {
    dir().join("Qwen3.5-4B-Q4_K_M.gguf")
}
fn bin() -> PathBuf {
    dir().join("runtime").join(if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    })
}
pub fn available() -> bool {
    bin().is_file() && model().metadata().is_ok_and(|m| m.len() == 2740937888)
}
struct Runtime {
    child: Child,
    key: String,
    url: String,
    last: std::time::Instant,
}
static LOCAL: OnceLock<Mutex<Option<Runtime>>> = OnceLock::new();
async fn start(client: &reqwest::Client) -> anyhow::Result<Runtime> {
    anyhow::ensure!(
        available(),
        "Install the verified Complete model and runtime"
    );
    let digest = tokio::task::spawn_blocking(|| auto_core::fs_store::compute_file_sha256(&model()))
        .await??;
    anyhow::ensure!(digest == SHA, "Qwen sidecar integrity check failed");
    let port = std::net::TcpListener::bind(("127.0.0.1", 0))?
        .local_addr()?
        .port()
        .to_string();
    let key = auto_core::vault::generate_api_token();
    let mut cmd = Command::new(bin());
    let threads = std::thread::available_parallelism()
        .map_or(2, |c| c.get().saturating_sub(2).clamp(1, 8))
        .to_string();
    cmd.args(["-t", &threads, "-tb", &threads, "--threads-http", "2"]);
    cmd.current_dir(bin().parent().unwrap())
        .arg("-m")
        .arg(model())
        .args([
            "--host",
            "127.0.0.1",
            "--port",
            &port,
            "-c",
            "4096",
            "-np",
            "1",
            "--jinja",
            "--reasoning",
            "off",
            "--no-warmup",
            "--no-webui",
            "--offline",
        ])
        .env_clear()
        .env("LLAMA_API_KEY", &key)
        .env("LD_LIBRARY_PATH", bin().parent().unwrap())
        .env("PATH", std::env::var_os("PATH").unwrap_or_default());
    for k in ["SystemRoot", "WINDIR", "HOME", "TEMP", "TMPDIR", "TMP"] {
        if let Some(v) = std::env::var_os(k) {
            cmd.env(k, v);
        }
    }
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    let mut child = cmd
        .kill_on_drop(true)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    let url = format!("http://127.0.0.1:{port}");
    for _ in 0..600 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        anyhow::ensure!(
            child.try_wait()?.is_none(),
            "Local model exited during startup"
        );
        if client
            .get(format!("{url}/health"))
            .timeout(Duration::from_millis(500))
            .send()
            .await
            .is_ok_and(|r| r.status().is_success())
            && child.try_wait()?.is_none()
        {
            tokio::spawn(async {
                loop {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    let mut g = LOCAL.get().unwrap().lock().await;
                    if g.is_none() {
                        break;
                    }
                    if g.as_ref().unwrap().last.elapsed() >= Duration::from_secs(300) {
                        g.take();
                        break;
                    }
                }
            });
            return Ok(Runtime {
                key,
                url,
                child,
                last: std::time::Instant::now(),
            });
        }
    }
    anyhow::bail!("Timed out loading local model")
}
async fn query(prompt: String) -> anyhow::Result<String> {
    let mut g = LOCAL.get_or_init(|| Mutex::new(None)).lock().await;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    if let Some(r) = g.as_mut() {
        if r.child.try_wait()?.is_some() {
            g.take();
        }
    }
    if g.is_none() {
        *g = Some(start(&client).await?);
    }
    let r = g.as_mut().unwrap();
    r.last = std::time::Instant::now();
    let mut reply=client.post(format!("{}/v1/chat/completions",r.url)).bearer_auth(&r.key).json(&json!({"model":"Qwen3.5-4B","temperature":0,"max_tokens":768,"messages":[{"role":"user","content":prompt}],"response_format":{"type":"json_object"}})).send().await?.error_for_status()?;
    let mut raw = Vec::new();
    while let Some(data) = reply.chunk().await? {
        anyhow::ensure!(
            raw.len() + data.len() <= 1_048_576,
            "Local response exceeds limit"
        );
        raw.extend(data);
    }
    let answer: Value = auto_apps::ai_search::strict_json(&raw)
        .ok_or_else(|| anyhow::anyhow!("Invalid model envelope"))?;
    r.last = std::time::Instant::now();
    anyhow::ensure!(
        answer["choices"][0]["finish_reason"] == "stop",
        "Incomplete local response"
    );
    Ok(answer["choices"][0]["message"]["content"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("Missing reply"))?
        .into())
}
pub async fn infer(prompt: String) -> Result<String, String> {
    query(prompt).await.map_err(|e| e.to_string())
}
pub async fn shutdown() {
    if let Some(g) = LOCAL.get() {
        if let Some(mut r) = g.lock().await.take() {
            let _ = r.child.kill().await;
        }
    }
}
