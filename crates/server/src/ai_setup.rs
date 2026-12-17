use anyhow::{ensure, Result};
use auto_core::{
    assistant_mode as host,
    db::{queries as q, Database},
    vault::Vault,
};
use serde_json::{json, Value};
use std::{io::IsTerminal, path::PathBuf};
const NAME: &str = "OPENROUTER_API_KEY";
#[derive(clap::Args)]
pub struct Options {
    #[arg(long,global=true,value_parser=["off","local","openrouter"])]
    pub ai: Option<String>,
    #[arg(long, global = true, conflicts_with = "openrouter_key_file")]
    pub openrouter_key_stdin: bool,
    #[arg(long, global = true)]
    pub openrouter_key_file: Option<PathBuf>,
    #[arg(long, global = true)]
    pub save_key: bool,
}
async fn store(db: &Database, v: &Vault, key: String, save: bool) -> Result<()> {
    ensure!(
        (12..=4096).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_graphic()),
        "Check the OpenRouter key and try again."
    );
    if save {
        let (ct, nonce) = v.encrypt(key.as_bytes())?;
        let version = v.key_version();
        db.write(move |c| {
            q::upsert_secret(c, None, NAME, &ct, &nonce, version)?;
            Ok(())
        })
        .await?;
        host::set("openrouter", None)
    } else {
        host::set("openrouter", Some(key))
    }
    Ok(())
}
pub async fn prompt(db: &Database, v: &Vault) -> Result<bool> {
    static BUSY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _lock = BUSY
        .try_lock()
        .map_err(|_| anyhow::anyhow!("Another key prompt is open"))?;
    let k = tokio::task::spawn_blocking(|| {
        super::read_secret(
            "OpenRouter key to save on this computer (press Return to skip)",
            None,
        )
    })
    .await?;
    match k {
        Ok(key) => {
            store(db, v, key, true).await?;
            Ok(true)
        }
        Err(e) if e.to_string().starts_with("empty ") => {
            db.write(|c| q::set_system_state(c, "skip_ai", &json!(true)))
                .await?;
            Ok(false)
        }
        Err(e) => Err(e),
    }
}
pub fn status(local_admin: bool) -> Value {
    let mode = host::mode();
    json!({"mode":mode,"default_model":host::default_model(),"can_connect":local_admin && std::io::stdin().is_terminal() && matches!(mode,"manual"|"openrouter"),"connected":mode=="openrouter" || mode=="local"&&crate::local::available()})
}
pub async fn init(opt: &Options, db: &Database, v: &Vault, interactive: bool) -> Result<()> {
    let env = std::env::var(NAME).ok();
    std::env::remove_var(NAME);
    host::set("manual", None);
    match opt.ai.as_deref() {
        Some("off") => {
            host::set("off", None);
            return Ok(());
        }
        Some("local") => {
            host::set("local", None);
            return Ok(());
        }
        _ => {}
    }
    let key = if opt.openrouter_key_stdin {
        Some(super::read_secret("OpenRouter key", None)?)
    } else if let Some(path) = &opt.openrouter_key_file {
        let file = std::fs::File::open(path)?;
        let meta = file.metadata()?;
        ensure!(
            meta.is_file() && meta.len() <= 4098,
            "Choose a small key file."
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            ensure!(
                meta.mode() & 0o077 == 0 && meta.uid() == unsafe { libc::geteuid() },
                "Only the owner should have access to this key file. Set its permissions to 600."
            );
        }
        Some(std::io::read_to_string(file)?.trim_end().to_owned())
    } else {
        env
    };
    if let Some(key) = key {
        return store(db, v, key, opt.save_key).await;
    }
    if db.read(|c| q::get_secret_encrypted(c, "", NAME))?.is_some() {
        host::set("openrouter", None)
    } else if interactive
        && std::io::stdin().is_terminal()
        && db.read(|c| q::get_system_state(c, "skip_ai"))?.is_none()
    {
        prompt(db, v).await?;
    }
    Ok(())
}
