use crate::db::{queries, Database};
use crate::error::{CoreError, CoreResult};
use crate::fs_store::FileStore;
use crate::model::{AssetDraft, EdgeKind, FanInPolicy, Project};
use crate::{new_ulid, now_ms};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortableProject {
    pub project: PortableProjectMeta,
    #[serde(default)]
    pub boxes: Vec<PortableBox>,
    #[serde(default)]
    pub edges: Vec<PortableEdge>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortableProjectMeta {
    pub name: String,
    pub slug: String,
    #[serde(default = "default_retention")]
    pub retention_days: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub durability_override: Option<String>,
}

fn default_retention() -> i64 {
    7
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortableBox {
    pub id: String,
    pub name: String,
    pub app: String,
    pub pos: [f64; 2],
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub fan_in_policy: FanInPolicy,
    pub config: serde_json::Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assets: Vec<PortableAssetRef>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortableAssetRef {
    pub display_name: String,
    pub media_type: String,
    pub sha256: String,
    pub byte_size: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortableEdge {
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub from: String, // "<box_key>:<port>"
    pub to: String,   // "<box_key>:<port>"
    pub kind: EdgeKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filename_filter: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_type_filter: Option<String>,
}

/// Export a project to human-readable declarative TOML (`.auto.toml`).
pub fn export_project_toml(db: &Database, project_id_or_slug: &str) -> CoreResult<String> {
    let portable = build_portable_project(db, project_id_or_slug)?.0;
    toml::to_string_pretty(&portable)
        .map_err(|e| CoreError::Internal(format!("TOML serialize failed: {e}")))
}

fn build_portable_project(
    db: &Database,
    project_id_or_slug: &str,
) -> CoreResult<(PortableProject, Vec<(String, String, String)>)> {
    // Returns (PortableProject, vec of (box_key, display_name, rel_path_on_disk))
    db.read(|conn| {
        let proj = queries::get_project(conn, project_id_or_slug)?
            .ok_or_else(|| CoreError::NotFound(format!("project '{project_id_or_slug}'")))?;
        let boxes = queries::list_boxes(conn, &proj.id)?;
        let edges = queries::list_edges(conn, &proj.id)?;

        // Map internal ULIDs to readable unique box keys
        let mut id_to_key = HashMap::new();
        let mut used_keys = std::collections::HashSet::new();
        for b in &boxes {
            let key = crate::engine::dag::unique_edge_alias(&b.name, &used_keys);
            used_keys.insert(key.clone());
            id_to_key.insert(b.id.clone(), key);
        }

        let mut pboxes = Vec::with_capacity(boxes.len());
        let mut bundle_files = Vec::new();
        for b in &boxes {
            let key = id_to_key[&b.id].clone();
            let mut assets = Vec::new();
            if b.app_id == "asset_table" {
                if let Some(ref gid) = b.current_generation_id {
                    let table_name = b
                        .config
                        .get("table_filename")
                        .and_then(|v| v.as_str())
                        .unwrap_or("table.json");
                    for f in queries::list_generation_files(conn, gid)? {
                        if f.display_name == table_name {
                            continue;
                        }
                        assets.push(PortableAssetRef {
                            display_name: f.display_name.clone(),
                            media_type: f.media_type.clone(),
                            sha256: f.sha256.clone(),
                            byte_size: f.byte_size,
                        });
                        bundle_files.push((key.clone(), f.display_name, f.rel_path));
                    }
                }
            }
            pboxes.push(PortableBox {
                id: key,
                name: b.name.clone(),
                app: b.app_id.clone(),
                pos: [b.pos_x, b.pos_y],
                enabled: b.enabled,
                fan_in_policy: b.fan_in_policy,
                config: b.config.clone(),
                assets,
            });
        }

        let mut pedges = Vec::with_capacity(edges.len());
        for e in &edges {
            if let (Some(sk), Some(dk)) = (
                id_to_key.get(&e.source_box_id),
                id_to_key.get(&e.dest_box_id),
            ) {
                pedges.push(PortableEdge {
                    enabled: e.enabled,
                    from: format!("{sk}:{}", e.source_port),
                    to: format!("{dk}:{}", e.dest_port),
                    kind: e.kind,
                    alias: Some(e.alias.clone()),
                    filename_filter: e.filename_filter.clone(),
                    media_type_filter: e.media_type_filter.clone(),
                });
            }
        }

        Ok((
            PortableProject {
                project: PortableProjectMeta {
                    name: proj.name,
                    slug: proj.slug,
                    retention_days: proj.retention_days,
                    durability_override: proj.durability_override,
                },
                boxes: pboxes,
                edges: pedges,
            },
            bundle_files,
        ))
    })
}

/// Export a project + all `asset_table` binary files as a compressed `.auto.tar.zst` bundle.
pub fn export_project_bundle(
    db: &Database,
    fs_store: &FileStore,
    project_id_or_slug: &str,
    out_path: &Path,
) -> CoreResult<()> {
    let (portable, bundle_files) = build_portable_project(db, project_id_or_slug)?;
    let toml_str = toml::to_string_pretty(&portable)
        .map_err(|e| CoreError::Internal(format!("TOML serialize failed: {e}")))?;

    let out_file = File::create(out_path)?;
    let encoder = zstd::Encoder::new(out_file, 3)?;
    let mut tar = tar::Builder::new(encoder);

    // Append project.auto.toml
    let toml_bytes = toml_str.as_bytes();
    let mut header = tar::Header::new_gnu();
    header.set_size(toml_bytes.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    tar.append_data(&mut header, "project.auto.toml", toml_bytes)?;

    // Append asset files under assets/<box_key>/<display_name>
    for (box_key, display_name, rel_path) in bundle_files {
        let abs = fs_store.resolve_rel(&rel_path);
        let mut f = File::open(&abs)?;
        let archive_path = format!("assets/{box_key}/{display_name}");
        tar.append_file(&archive_path, &mut f)?;
    }

    let encoder = tar.into_inner()?;
    let file = encoder.finish()?;
    file.sync_all()?;
    Ok(())
}

/// Import a project from declarative `.auto.toml` text.
pub async fn import_project_toml(
    db: &Database,
    toml_str: &str,
    slug_override: Option<String>,
) -> CoreResult<(Project, HashMap<String, String>)> {
    let portable: PortableProject = toml::from_str(toml_str)
        .map_err(|e| CoreError::Validation(format!("invalid .auto.toml: {e}")))?;
    import_portable_struct(db, portable, slug_override).await
}

pub async fn import_portable_struct(
    db: &Database,
    portable: PortableProject,
    slug_override: Option<String>,
) -> CoreResult<(Project, HashMap<String, String>)> {
    let ids = allocate_ids(&portable)?;
    commit_import(db, portable, slug_override, ids, Vec::new()).await
}

fn allocate_ids(project: &PortableProject) -> CoreResult<HashMap<String, String>> {
    let mut ids = HashMap::new();
    for b in &project.boxes {
        if b.id.is_empty()
            || b.id.contains([':', '/', '\\'])
            || matches!(b.id.as_str(), "." | "..")
            || ids.insert(b.id.clone(), new_ulid()).is_some()
        {
            return Err(CoreError::Validation("invalid or duplicate box key".into()));
        }
    }
    Ok(ids)
}

async fn commit_import(
    db: &Database,
    portable: PortableProject,
    slug_override: Option<String>,
    key_to_box_id: HashMap<String, String>,
    drafts: Vec<AssetDraft>,
) -> CoreResult<(Project, HashMap<String, String>)> {
    db.write(move |conn| {
        let base_slug = slug_override.unwrap_or_else(|| portable.project.slug.clone());
        let mut slug = base_slug.clone();
        if queries::get_project(conn, &slug)?.is_some() {
            slug = format!("{base_slug}-{}", &new_ulid()[20..].to_lowercase());
        }
        let mut proj = queries::create_project(
            conn,
            &portable.project.name,
            &slug,
            Some(portable.project.retention_days),
        )?;

        if let Some(mode) = portable.project.durability_override {
            if !matches!(mode.as_str(), "strict" | "balanced") {
                return Err(CoreError::Validation("invalid durability override".into()));
            }
            conn.execute(
                "UPDATE projects SET durability_override=?1 WHERE id=?2",
                rusqlite::params![mode, proj.id],
            )?;
            proj.durability_override = Some(mode);
        }
        for pb in &portable.boxes {
            queries::create_box_with_id(
                conn,
                key_to_box_id[&pb.id].clone(),
                &proj.id,
                &pb.name,
                &pb.app,
                1,
                &pb.config,
                pb.pos[0],
                pb.pos[1],
                pb.fan_in_policy,
                pb.enabled,
            )?;
        }

        for pe in &portable.edges {
            let (src_key, src_port) = pe
                .from
                .split_once(':')
                .ok_or_else(|| CoreError::Validation(format!("invalid edge.from '{}'", pe.from)))?;
            let (dst_key, dst_port) = pe
                .to
                .split_once(':')
                .ok_or_else(|| CoreError::Validation(format!("invalid edge.to '{}'", pe.to)))?;
            let src_id = key_to_box_id
                .get(src_key)
                .ok_or_else(|| CoreError::Validation(format!("unknown box key '{src_key}'")))?;
            let dst_id = key_to_box_id
                .get(dst_key)
                .ok_or_else(|| CoreError::Validation(format!("unknown box key '{dst_key}'")))?;
            let (edge, _) = queries::create_edge(
                conn,
                &proj.id,
                src_id,
                src_port,
                dst_id,
                dst_port,
                pe.kind,
                pe.alias.as_deref(),
                pe.filename_filter.as_deref(),
                pe.media_type_filter.as_deref(),
            )?;
            if !pe.enabled {
                conn.execute("UPDATE edges SET enabled=0 WHERE id=?1", [edge.id])?;
            }
        }
        for draft in drafts {
            queries::upsert_asset_draft(conn, &draft)?;
        }

        Ok((proj, key_to_box_id))
    })
    .await
}

/// Import a `.auto.tar.zst` bundle including staging any bundled `asset_table` files into `asset_drafts`.
pub async fn import_project_bundle(
    db: &Database,
    fs_store: &FileStore,
    bundle_path: &Path,
    slug_override: Option<String>,
) -> CoreResult<Project> {
    import_project_bundle_limited(db, fs_store, bundle_path, slug_override, u64::MAX).await
}

pub async fn import_project_bundle_limited(
    db: &Database,
    fs_store: &FileStore,
    bundle_path: &Path,
    slug_override: Option<String>,
    max_asset_bytes: u64,
) -> CoreResult<Project> {
    let file = File::open(bundle_path)?;
    let store = fs_store.clone();
    let db = db.clone();
    // Retain ownership until the writer acknowledges commit, even on HTTP disconnect.
    tokio::spawn(async move {
        let (project, ids, drafts, mut guard) =
            tokio::task::spawn_blocking(move || unpack(file, store, max_asset_bytes))
                .await
                .map_err(|e| CoreError::Internal(e.to_string()))??;
        let (project, _) = commit_import(&db, project, slug_override, ids, drafts).await?;
        guard.paths.clear();
        Ok(project)
    })
    .await
    .map_err(|e| CoreError::Internal(e.to_string()))?
}

struct ImportGuard {
    store: FileStore,
    paths: Vec<String>,
}
impl Drop for ImportGuard {
    fn drop(&mut self) {
        for path in &self.paths {
            self.store.remove_draft_file(path);
        }
    }
}

fn unpack(
    file: File,
    store: FileStore,
    mut remaining: u64,
) -> CoreResult<(
    PortableProject,
    HashMap<String, String>,
    Vec<AssetDraft>,
    ImportGuard,
)> {
    let mut guard = ImportGuard {
        store,
        paths: vec![],
    };
    let decoder = zstd::Decoder::new(file)?;
    let mut archive = tar::Archive::new(decoder);
    let mut entries = archive.entries()?;
    let mut manifest = entries
        .next()
        .ok_or_else(|| CoreError::Validation("empty project bundle".into()))??;
    if !manifest.header().entry_type().is_file()
        || manifest.path()?.as_ref() != Path::new("project.auto.toml")
        || manifest.size() > 16 * 1024 * 1024
    {
        return Err(CoreError::Validation(
            "expected project.auto.toml first (max 16 MiB)".into(),
        ));
    }
    let mut text = String::new();
    manifest.read_to_string(&mut text)?;
    let project: PortableProject = toml::from_str(&text)
        .map_err(|e| CoreError::Validation(format!("invalid bundle manifest: {e}")))?;
    let ids = allocate_ids(&project)?;
    let mut expected = HashMap::new();
    for b in &project.boxes {
        for asset in &b.assets {
            remaining = u64::try_from(asset.byte_size)
                .ok()
                .and_then(|size| remaining.checked_sub(size))
                .ok_or_else(|| {
                    CoreError::Validation("invalid or excessive expanded bundle size".into())
                })?;
            let name = &asset.display_name;
            let key = format!("assets/{}/{name}", b.id);
            if b.app != "asset_table"
                || crate::fs_store::sanitize_display_name(name) != *name
                || expected.insert(key, (&ids[&b.id], asset)).is_some()
            {
                return Err(CoreError::Validation(
                    "invalid or duplicate asset reference".into(),
                ));
            }
        }
    }
    let mut drafts = Vec::with_capacity(expected.len());
    let mut buf = vec![0u8; 64 * 1024];
    for entry in entries {
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        let (box_id, asset) = path
            .to_str()
            .and_then(|p| expected.remove(p))
            .ok_or_else(|| CoreError::Validation("unexpected or duplicate bundle entry".into()))?;
        if !entry.header().entry_type().is_file()
            || Some(entry.size()) != u64::try_from(asset.byte_size).ok()
        {
            return Err(CoreError::Validation(
                "bundle asset type or size mismatch".into(),
            ));
        }
        let (id, rel_path, mut writer) =
            guard
                .store
                .begin_draft_file(box_id, &asset.display_name, Some(&asset.media_type))?;
        guard.paths.push(rel_path.clone());
        loop {
            let n = entry.read(&mut buf)?;
            if n == 0 {
                break;
            }
            writer.write_chunk(&buf[..n])?;
        }
        let staged = writer.finish()?;
        if staged.sha256 != asset.sha256 || staged.byte_size != entry.size() {
            return Err(CoreError::Validation(
                "bundle asset checksum mismatch".into(),
            ));
        }
        drafts.push(AssetDraft {
            id,
            box_id: box_id.clone(),
            display_name: staged.display_name,
            op: "upsert".into(),
            media_type: asset.media_type.clone(),
            byte_size: asset.byte_size,
            sha256: staged.sha256,
            rel_path,
            meta_json: staged.meta_json,
            uploaded_by: None,
            created_at: now_ms(),
        });
    }
    if !expected.is_empty() {
        return Err(CoreError::Validation(
            "bundle missing declared assets".into(),
        ));
    }
    Ok((project, ids, drafts, guard))
}
