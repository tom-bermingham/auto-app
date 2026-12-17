//! Offline worktree editor. All host mutations use the ordinary v2 API.
use crate::control::{op, request, request_builder};
use anyhow::{bail, ensure, Context, Result};
use auto_core::CoreConfig;
use clap::Subcommand;
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Subcommand)]
pub enum Work {
    /// Save a portable definition, bundle or editable working directory.
    Export {
        project: String,
        #[arg(long,num_args=0..=1,value_name="PATH",conflicts_with="directory")]
        bundle: Option<Option<PathBuf>>,
        #[arg(short, long, conflicts_with = "directory")]
        output: Option<PathBuf>,
        #[arg(long)]
        directory: Option<PathBuf>,
        #[arg(long)]
        at: Option<String>,
    },
    /// Import TOML or a compressed project archive as a paused project.
    Import {
        file: PathBuf,
        #[arg(long)]
        slug: Option<String>,
    },
    /// Validate an edited checkout and compare it to its recorded base.
    Apply {
        project: String,
        #[arg(long)]
        directory: PathBuf,
        #[arg(long)]
        dry_run: bool,
    },
    /// Compare two cursors, branch heads or named commits.
    Diff {
        project: String,
        from: String,
        #[arg(default_value = "main")]
        to: String,
    },
    /// Name a cursor without changing the active project.
    Commit {
        project: String,
        name: String,
        #[arg(short, long, default_value = "")]
        message: String,
        #[arg(long, default_value = "main")]
        at: String,
    },
    /// Fork an isolated branch at a selected cursor.
    Branch {
        project: String,
        name: String,
        #[arg(long, default_value = "main")]
        at: String,
    },
    /// Three-way merge. Supply a JSON object mapping conflict paths to ours or theirs.
    Merge {
        project: String,
        source: String,
        #[arg(long, default_value = "main")]
        branch: String,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        resolutions: Option<String>,
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        expected_head: Option<String>,
        #[arg(long)]
        source_head: Option<String>,
    },
    /// Restore a selection or whole definition as a new revision.
    Revert {
        project: String,
        at: String,
        #[arg(long, default_value = "main")]
        branch: String,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        id: Vec<String>,
        #[arg(long)]
        expected_head: Option<String>,
    },
}

fn segment(name: &str) -> Result<&str> {
    ensure!(
        !name.is_empty()
            && name.len() <= 160
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
            && !name.starts_with('.')
            && !name.ends_with('.'),
        "Invalid path component {name}"
    );
    Ok(name)
}
fn regular(path: &Path) -> Result<()> {
    ensure!(
        path.symlink_metadata()?.is_file(),
        "Expected a regular file at {}",
        path.display()
    );
    Ok(())
}
fn subdir(path: &Path) -> Result<()> {
    ensure!(
        path.symlink_metadata()?.is_dir(),
        "Expected a directory at {}",
        path.display()
    );
    Ok(())
}
fn read(path: &Path) -> Result<String> {
    regular(path)?;
    ensure!(
        path.metadata()?.len() <= 16 * 1024 * 1024,
        "metadata limit exceeded"
    );
    Ok(fs::read_to_string(path)?)
}

async fn send(r: reqwest::RequestBuilder) -> Result<reqwest::Response> {
    let response = r.send().await?;
    let status = response.status();
    if !status.is_success() {
        bail!("{} {}", status, response.text().await?)
    }
    Ok(response)
}
async fn download(r: reqwest::RequestBuilder, path: &Path, hash: Option<&str>) -> Result<()> {
    use tokio::io::AsyncWriteExt;
    let mut response = send(r).await?;
    let file = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    let mut writer = tokio::fs::File::from_std(file.reopen()?);
    while let Some(bytes) = response.chunk().await? {
        writer.write_all(&bytes).await?
    }
    writer.flush().await?;
    writer.sync_all().await?;
    drop(writer);
    if let Some(digest) = hash {
        ensure!(
            auto_core::fs_store::compute_file_sha256(file.path())? == digest,
            "Download integrity check failed"
        );
    }
    file.persist_noclobber(path)?;
    Ok(())
}

async fn checkout(cfg: &CoreConfig, p: &str, at: &str) -> Result<Value> {
    Ok(send(
        request_builder(cfg, "GET", &format!("projects/{}/checkout", segment(p)?))?
            .query(&[("at", at)]),
    )
    .await?
    .json()
    .await?)
}

fn split_doc(dir: &Path, mut state: Value) -> Result<()> {
    let mut doc = state
        .as_object_mut()
        .context("missing checkout")?
        .remove("document")
        .context("missing document")?;
    fs::write(
        dir.join("BRIEF.md"),
        doc["brief"].as_str().context("missing brief")?,
    )?;
    doc.as_object_mut().unwrap().remove("brief");
    for k in ["tests", "items"] {
        let value = doc
            .as_object_mut()
            .unwrap()
            .remove(k)
            .context("missing authored list")?;
        doc[format!("{k}_json")] = value.to_string().into();
    }
    fs::create_dir(dir.join("expressions"))?;
    for (id, b) in doc["boxes"].as_object_mut().context("missing boxes")? {
        if b["app_id"] == "transform_data" {
            if let Some(expr) = b["config"]
                .as_object_mut()
                .and_then(|c| c.remove("expression"))
            {
                fs::write(
                    dir.join("expressions").join(format!("{}.jq", segment(id)?)),
                    expr.as_str().context("expected expression")?,
                )?;
                b["expression_file"] = true.into();
            }
        }
    }
    for (_, e) in doc["edges"].as_object_mut().context("missing edges")? {
        e.as_object_mut()
            .context("bad edge")?
            .retain(|_, v| !v.is_null());
    }
    // Preserve explicit JSON nulls in values unsupported by TOML.
    for (kind, key) in [("boxes", "config"), ("views", "definition")] {
        for (_, obj) in doc[kind].as_object_mut().context("expected map")? {
            if toml::to_string(&obj[key])
                .ok()
                .and_then(|text| toml::from_str::<Value>(&text).ok())
                .is_none_or(|round_trip| round_trip != obj[key])
            {
                let value = obj
                    .as_object_mut()
                    .unwrap()
                    .remove(key)
                    .context("missing config")?;
                obj[format!("{key}_json")] = value.to_string().into();
            }
        }
    }
    doc["format"] = 1.into();
    fs::write(dir.join("project.auto.toml"), toml::to_string_pretty(&doc)?)?;
    fs::write(
        dir.join(".auto-base.json"),
        serde_json::to_vec_pretty(&state)?,
    )?;
    Ok(())
}
fn assemble(dir: &Path) -> Result<(Value, Value)> {
    subdir(dir)?;
    let state: Value = serde_json::from_str(&read(&dir.join(".auto-base.json"))?)?;
    let mut doc: Value = toml::from_str(&read(&dir.join("project.auto.toml"))?)?;
    ensure!(doc["format"] == 1, "unsupported worktree format");
    doc.as_object_mut().unwrap().remove("format");
    doc["brief"] = read(&dir.join("BRIEF.md"))?.into();
    for k in ["tests", "items"] {
        let value = doc
            .as_object_mut()
            .unwrap()
            .remove(&format!("{k}_json"))
            .context("missing tests or open items")?;
        doc[k] = serde_json::from_str(value.as_str().context("invalid authored list")?)?;
    }
    for (kind, key) in [("boxes", "config"), ("views", "definition")] {
        for (_, obj) in doc[kind].as_object_mut().context("missing map")? {
            if let Some(raw) = obj
                .as_object_mut()
                .context("expected object")?
                .remove(&format!("{key}_json"))
            {
                ensure!(obj.get(key).is_none(), "ambiguous {} definition", key);
                obj[key] = serde_json::from_str(raw.as_str().context("invalid config")?)?;
            }
        }
    }
    subdir(&dir.join("expressions"))?;
    for (id, b) in doc["boxes"].as_object_mut().unwrap() {
        if b.as_object_mut()
            .context("bad box")?
            .remove("expression_file")
            == Some(json!(true))
        {
            ensure!(
                b["config"].is_object() && b["config"].get("expression").is_none(),
                "Ambiguous expression for {id}"
            );
            b["config"]["expression"] =
                read(&dir.join("expressions").join(format!("{}.jq", segment(id)?)))?.into();
        }
    }
    Ok((state, doc))
}

async fn files(
    cfg: &CoreConfig,
    p: &str,
    dir: &Path,
    doc: &mut Value,
    download_files: bool,
    dry_run: bool,
) -> Result<()> {
    let root = dir.join("assets");
    if download_files {
        fs::create_dir(&root)?
    }
    subdir(&root)?;
    for (id, set) in doc["assets"]
        .as_object_mut()
        .context("missing asset collection")?
    {
        let folder = root.join(segment(id)?);
        if download_files {
            fs::create_dir(&folder)?
        }
        subdir(&folder)?;
        for (name, info) in set.as_object_mut().context("missing asset manifest")? {
            ensure!(
                auto_core::fs_store::sanitize_display_name(name) == *name
                    && !name.contains(['/', '\\', ':'])
                    && !matches!(name.as_str(), "." | ".."),
                "unsafe asset name"
            );
            let path = folder.join(name);
            if download_files {
                let hash = segment(info["sha256"].as_str().context("missing digest")?)?;
                download(
                    request_builder(cfg, "GET", &format!("projects/{p}/objects/{hash}"))?,
                    &path,
                    Some(hash),
                )
                .await?;
            } else {
                regular(&path)?;
                let hash = auto_core::fs_store::compute_file_sha256(&path)?;
                if info["sha256"] != hash && !dry_run {
                    let file = tokio::fs::File::open(&path).await?;
                    send(
                        request_builder(cfg, "POST", &format!("projects/{p}/objects/{hash}"))?
                            .body(file),
                    )
                    .await?;
                }
                info["sha256"] = hash.into();
                info["byte_size"] = path.metadata()?.len().into();
            }
        }
    }
    Ok(())
}

pub async fn execute(cfg: &CoreConfig, cmd: Work) -> Result<()> {
    match cmd {
        Work::Branch { project, name, at } => {
            op(
                cfg,
                "POST",
                &format!("projects/{}/branches", segment(&project)?),
                Some(json!({"name":name,"at":at})),
            )
            .await?
        }
        Work::Commit {
            project,
            name,
            at,
            message,
        } => {
            op(
                cfg,
                "POST",
                &format!("projects/{}/commits", segment(&project)?),
                Some(json!({"name":name,"at":at,"message":message})),
            )
            .await?
        }
        Work::Diff { project, from, to } => {
            let v: Value = send(
                request_builder(cfg, "GET", &format!("projects/{}/diff", segment(&project)?))?
                    .query(&[("from", from), ("to", to)]),
            )
            .await?
            .json()
            .await?;
            println!("{}", serde_json::to_string_pretty(&v)?)
        }
        Work::Merge {
            project,
            source,
            branch,
            dry_run,
            resolutions,
            base,
            expected_head,
            source_head,
        } => {
            let expected_head = expected_head
                .map(Value::String)
                .unwrap_or(checkout(cfg, &project, &branch).await?["head"].clone());
            let source_head = source_head
                .map(Value::String)
                .unwrap_or(checkout(cfg, &project, &source).await?["head"].clone());
            let resolutions: Value = serde_json::from_str(resolutions.as_deref().unwrap_or("{}"))?;
            op(cfg,"POST",&format!("projects/{project}/merges"),Some(json!({"source":source,"branch":branch,"base":base,"resolutions":resolutions,"expected_head":expected_head,"source_head":source_head,"dry_run":dry_run}))).await?;
        }
        Work::Revert {
            project,
            at,
            branch,
            dry_run,
            id,
            expected_head,
        } => {
            let head = expected_head
                .map(Value::String)
                .unwrap_or(checkout(cfg, &project, &branch).await?["head"].clone());
            op(cfg,"POST",&format!("projects/{project}/reverts"),Some(json!({"branch":branch,"expected_head":head,"dry_run":dry_run,"ids":(!id.is_empty()).then_some(id),"at":at}))).await?;
        }
        Work::Export {
            project,
            bundle,
            output,
            directory,
            at,
        } => {
            let at = at.as_deref().unwrap_or("main");
            segment(&project)?;
            if let Some(dir) = directory {
                let mut state = checkout(cfg, &project, at).await?;
                if !dir.exists() {
                    fs::create_dir_all(&dir)?
                }
                subdir(&dir)?;
                ensure!(
                    dir.read_dir()?.next().is_none(),
                    "choose an empty directory"
                );
                files(cfg, &project, &dir, &mut state["document"], true, false).await?;
                println!("{}", state["cursor"]);
                split_doc(&dir, state)?;
            } else {
                let r = request_builder(cfg, "POST", &format!("projects/{project}/exports"))?
                    .query(&[
                        ("at", at),
                        ("bundle", if bundle.is_some() { "true" } else { "false" }),
                    ]);
                if let Some(path) = bundle {
                    ensure!(path.is_none() || output.is_none(), "duplicate destination");
                    download(
                        r,
                        &path.or(output).context("missing bundle destination")?,
                        None,
                    )
                    .await?;
                } else if let Some(path) = output {
                    download(r, &path, None).await?
                } else {
                    print!("{}", send(r).await?.text().await?)
                }
            }
        }
        Work::Import { file, slug } => {
            regular(&file)?;
            let mut r = request_builder(cfg, "POST", "imports")?.header(
                "Content-Type",
                if file.to_string_lossy().ends_with(".tar.zst") {
                    "application/zstd"
                } else {
                    "application/toml"
                },
            );
            if let Some(slug) = slug {
                r = r.query(&[("slug", slug)])
            }
            let v: Value = send(r.body(tokio::fs::File::open(file).await?))
                .await?
                .json()
                .await?;
            println!("{}", serde_json::to_string_pretty(&v)?)
        }
        Work::Apply {
            project,
            directory,
            dry_run,
        } => {
            let (mut state, mut doc) = assemble(&directory)?;
            let current = checkout(
                cfg,
                &project,
                state["branch"].as_str().context("missing branch")?,
            )
            .await?;
            ensure!(
                state["project_id"] == current["project_id"],
                "wrong project"
            );
            ensure!(
                state["head"] == current["head"],
                "stale checkout, branch changed"
            );
            files(cfg, &project, &directory, &mut doc, false, dry_run).await?;
            let v=request(cfg,"POST",&format!("projects/{project}/edits"),Some(json!({"branch":state["branch"],"expected_head":state["head"],"document":doc,"dry_run":dry_run}))).await?;
            if !dry_run {
                state["head"] = v["head"].clone();
                state["cursor"] = v["cursor"].clone();
                let mut tmp = tempfile::NamedTempFile::new_in(&directory)?;
                serde_json::to_writer_pretty(&mut tmp, &state)?;
                tmp.persist(directory.join(".auto-base.json"))?;
            }
            println!("{}", serde_json::to_string_pretty(&v)?)
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editable_directory_round_trip() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let state = json!({"project_id":"p","branch":"draft","head":"id","document":{"boxes":{"transform":{"app_id":"transform_data","config":{"expression":".rate"}}},"views":{},"assets":{},"edges":{},"tests":[{"expect":null}],"items":[],"brief":"A test"}});
        split_doc(tmp.path(), state.clone())?;
        assert_eq!(assemble(tmp.path())?.1, state["document"]);
        fs::write(tmp.path().join("expressions/transform.jq"), ".next")?;
        assert_eq!(
            assemble(tmp.path())?.1["boxes"]["transform"]["config"]["expression"],
            ".next"
        );
        assert!(segment("..").is_err());
        Ok(())
    }
}
