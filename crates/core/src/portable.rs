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
    #[serde(default = "version_one")]
    pub format_version: i64,
    pub project: PortableProjectMeta,
    #[serde(default)]
    pub boxes: Vec<PortableBox>,
    #[serde(default)]
    pub edges: Vec<PortableEdge>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<PortableView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief: Option<PortableBrief>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortableView {
    pub id: String,
    pub name: String,
    #[serde(with = "portable_json")]
    pub definition: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortableBrief {
    pub markdown: String,
    // Assertions may contain JSON null. TOML does not provide a null value.
    pub tests_json: String,
    pub items_json: String,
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

// An inline JSON string preserves explicit nulls and very large unsigned integers.
// Human-authored TOML tables are used whenever the encoding is lossless.
mod portable_json {
    use serde::{Deserialize, Serialize};
    use serde_json::Value;
    pub fn serialize<S: serde::Serializer>(value: &Value, s: S) -> Result<S::Ok, S::Error> {
        let representable = toml::to_string(value)
            .ok()
            .and_then(|text| toml::from_str::<Value>(&text).ok())
            .is_some_and(|v| v == *value);
        if representable {
            value.serialize(s)
        } else {
            s.serialize_str(&value.to_string())
        }
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Value, D::Error> {
        match Value::deserialize(d)? {
            Value::String(text) => serde_json::from_str(&text).map_err(serde::de::Error::custom),
            other => Ok(other),
        }
    }
}

fn default_retention() -> i64 {
    7
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortableBox {
    pub id: String,
    pub name: String,
    pub app: String,
    #[serde(default = "version_one")]
    pub app_version: i64,
    pub pos: [f64; 2],
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub fan_in_policy: FanInPolicy,
    #[serde(with = "portable_json")]
    pub config: serde_json::Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assets: Vec<PortableAssetRef>,
}

fn version_one() -> i64 {
    1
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

fn remap_view(
    v: &mut serde_json::Value,
    boxes: &HashMap<String, String>,
    edges: &HashMap<String, String>,
) -> CoreResult<()> {
    if let Some((typ, key)) = v["source"].as_str().and_then(|s| s.split_once(':')) {
        if matches!(typ, "asset" | "output") {
            let (id, name) = key
                .split_once('/')
                .ok_or_else(|| CoreError::Validation("Missing file in view".into()))?;
            let mapped = boxes
                .get(id)
                .ok_or_else(|| CoreError::Validation("Unknown source in view".into()))?;
            v["source"] = serde_json::json!(format!("{typ}:{mapped}/{name}"));
        }
    }
    for (field, keys) in [("box", boxes), ("edge", edges), ("target", boxes)] {
        if let Some(id) = v[field].as_str() {
            let mapped = keys
                .get(id)
                .ok_or_else(|| CoreError::Validation(format!("Unknown {field} in view: {id}")))?;
            v[field] = serde_json::Value::String(mapped.clone());
        }
    }
    if let Some(items) = v.get_mut("items").and_then(|v| v.as_array_mut()) {
        for child in items {
            remap_view(child, boxes, edges)?
        }
    }
    Ok(())
}
fn remap_examples(v: &serde_json::Value, map: &HashMap<String, String>) -> CoreResult<String> {
    let mut tests = v.clone();
    for entry in tests
        .as_array_mut()
        .ok_or_else(|| CoreError::Validation("Expected tests array".into()))?
    {
        for key in ["box_id", "target_box_id"] {
            if let Some(target) = entry[key].as_str() {
                let id = map.get(target).ok_or_else(|| {
                    CoreError::Validation(format!("Unknown example box {target}"))
                })?;
                entry[key] = id.clone().into();
            }
        }
    }
    Ok(tests.to_string())
}
fn remap_config(config: &serde_json::Value, ids: &HashMap<String, String>) -> serde_json::Value {
    let mut c = config.clone();
    if let Some(id) = c["matching"]["key"]
        .as_str()
        .and_then(|s| s.strip_prefix("ancestor:"))
        .and_then(|k| ids.get(k))
    {
        c["matching"]["key"] = format!("ancestor:{id}").into();
    }
    c
}

/// Export a project to human-readable declarative TOML (`.auto.toml`).
pub fn export_project_toml(db: &Database, project_id_or_slug: &str) -> CoreResult<String> {
    export_toml_at(db, project_id_or_slug, None)
}
pub fn export_toml_at(
    db: &Database,
    project_id_or_slug: &str,
    at: Option<&str>,
) -> CoreResult<String> {
    let portable = build_portable_project(db, project_id_or_slug, at)?.0;
    toml::to_string_pretty(&portable)
        .map_err(|e| CoreError::Internal(format!("TOML serialize failed: {e}")))
}

fn build_portable_project(
    db: &Database,
    project_id_or_slug: &str,
    at: Option<&str>,
) -> CoreResult<(PortableProject, Vec<(String, String, String)>)> {
    // Returns (PortableProject, vec of (box_key, display_name, rel_path_on_disk))
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let conn = &*tx;
        let proj = queries::get_project(conn, project_id_or_slug)?
            .ok_or_else(|| CoreError::NotFound(format!("project '{project_id_or_slug}'")))?;
        let g = crate::history::graph(conn, &proj.id, at)?;
        let mut boxes = g["boxes"].clone();
        for b in boxes.as_array_mut().unwrap() {
            if b["current_config_id"].is_null() {
                b["current_config_id"] = "".into();
            }
            if b["fence"].is_null() {
                b["fence"] = 0.into();
            }
        }
        let boxes: Vec<crate::model::BoxNode> = serde_json::from_value(boxes)?;
        let edges: Vec<crate::model::Edge> = serde_json::from_value(g["edges"].clone())?;

        // Map internal ULIDs to readable unique box keys
        let mut id_to_key = HashMap::new();
        let mut used_keys = std::collections::HashSet::new();
        let fixed = conn
            .prepare("SELECT box_id,name FROM portable_keys WHERE project_id=?")?
            .query_map([&proj.id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<Result<HashMap<_, _>, _>>()?;
        used_keys.extend(fixed.values().map(|k| k.to_lowercase()));
        for b in &boxes {
            let key = fixed
                .get(&b.id)
                .cloned()
                .unwrap_or_else(|| crate::engine::dag::unique_edge_alias(&b.name, &used_keys));
            used_keys.insert(key.clone());
            id_to_key.insert(b.id.clone(), key);
        }

        let mut pboxes = Vec::with_capacity(boxes.len());
        let mut bundle_files = Vec::new();
        for b in &boxes {
            let key = id_to_key[&b.id].clone();
            let mut assets = Vec::new();
            if let Some(files) = g["assets"][&b.id].as_object() {
                for (name, meta) in files {
                    let hash = meta["sha256"]
                        .as_str()
                        .ok_or_else(|| CoreError::Validation("missing asset digest".into()))?;
                    let (path, size) = crate::history::asset_path(conn, &proj.id, hash)?;
                    assets.push(PortableAssetRef {
                        display_name: name.to_owned(),
                        media_type: meta["media_type"]
                            .as_str()
                            .unwrap_or("application/octet-stream")
                            .to_owned(),
                        sha256: hash.to_owned(),
                        byte_size: size,
                    });
                    bundle_files.push((key.clone(), name.to_owned(), path));
                }
            }
            pboxes.push(PortableBox {
                id: key,
                name: b.name.clone(),
                app: b.app_id.clone(),
                app_version: b.app_version,
                pos: [b.pos_x, b.pos_y],
                enabled: b.enabled,
                fan_in_policy: b.fan_in_policy,
                config: remap_config(&b.config, &id_to_key),
                assets,
            });
        }

        let mut wire_keys = HashMap::new();
        let mut pedges = Vec::with_capacity(edges.len());
        for e in &edges {
            if let (Some(sk), Some(dk)) = (
                id_to_key.get(&e.source_box_id),
                id_to_key.get(&e.dest_box_id),
            ) {
                wire_keys.insert(e.id.clone(), format!("{}:{}", dk, e.alias));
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

        let mut views: Vec<PortableView> = serde_json::from_value(g["views"].clone())?;
        for view in &mut views {
            remap_view(&mut view.definition, &id_to_key, &wire_keys)?;
        }
        let brief = Some(PortableBrief {
            markdown: g["brief"].as_str().unwrap_or("").into(),
            tests_json: remap_examples(&g["tests"], &id_to_key)?,
            items_json: g["items"].to_string(),
        });
        Ok((
            PortableProject {
                format_version: 1,
                views,
                brief,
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
    export_bundle_at(db, fs_store, project_id_or_slug, out_path, None)
}
pub fn export_bundle_at(
    db: &Database,
    fs_store: &FileStore,
    project_id_or_slug: &str,
    out_path: &Path,
    at: Option<&str>,
) -> CoreResult<()> {
    let (portable, bundle_files) = build_portable_project(db, project_id_or_slug, at)?;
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
        let meta = portable
            .boxes
            .iter()
            .find(|x| x.id == box_key)
            .and_then(|b| b.assets.iter().find(|a| a.display_name == display_name))
            .ok_or_else(|| CoreError::Validation("undeclared asset".into()))?;
        if crate::fs_store::compute_file_sha256(&abs)? != meta.sha256 {
            return Err(CoreError::Validation("asset checksum mismatch".into()));
        }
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
    import_checked(db, portable, slug_override, None).await
}
pub async fn import_checked(
    db: &Database,
    portable: PortableProject,
    slug_override: Option<String>,
    apps: Option<std::sync::Arc<crate::app_contract::AppRegistry>>,
) -> CoreResult<(Project, HashMap<String, String>)> {
    let ids = allocate_ids(&portable)?;
    commit_import(db, portable, slug_override, ids, Vec::new(), apps).await
}

fn allocate_ids(project: &PortableProject) -> CoreResult<HashMap<String, String>> {
    if project.format_version != 1 {
        return Err(CoreError::Validation("unsupported project format".into()));
    }
    let mut ids = HashMap::new();
    let mut casefold = std::collections::HashSet::new();
    for b in &project.boxes {
        if b.app_version != 1
            || !b
                .id
                .bytes()
                .all(|x| x.is_ascii_alphanumeric() || b"._-".contains(&x))
            || b.id.starts_with('.')
            || b.id.ends_with('.')
            || b.id.len() > 160
            || b.name.trim().is_empty()
            || !b.pos.iter().all(|x| x.is_finite())
        {
            return Err(CoreError::Validation(format!(
                "unsupported version or invalid settings on {}",
                b.id
            )));
        }
        if !casefold.insert(b.id.to_lowercase())
            || b.id.is_empty()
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
    apps: Option<std::sync::Arc<crate::app_contract::AppRegistry>>,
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
        if conn.prepare_cached("SELECT 1 FROM sqlite_master WHERE type='table' AND name='project_state'")?.exists([])? {
        conn.execute("INSERT INTO project_state(project_id,paused) VALUES(?,0) ON CONFLICT(project_id) DO UPDATE SET paused=0",[&proj.id])?;
        }
        for pb in &portable.boxes {
            conn.execute("INSERT INTO portable_keys VALUES(?,?,?)",rusqlite::params![proj.id,key_to_box_id[&pb.id],pb.id])?;
            queries::create_box_with_id(
                conn,
                key_to_box_id[&pb.id].clone(),
                &proj.id,
                &pb.name,
                &pb.app,
                1,
                &remap_config(&pb.config,&key_to_box_id),
                pb.pos[0],
                pb.pos[1],
                pb.fan_in_policy,
                pb.enabled && !crate::db::queries::needs_permission(&pb.app,&pb.config),
            )?;
        }

        let mut wire_ids=HashMap::new();
        let mut links=vec![];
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
            crate::engine::dag::validate_no_cycle(&links,src_id,dst_id)?;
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
            links.push(edge.clone());
            wire_ids.insert(format!("{}:{}",dst_key,edge.alias),edge.id.clone());
            if !pe.enabled {
                conn.execute("UPDATE edges SET enabled=0 WHERE id=?1", [edge.id])?;
            }
        }
        let mut seen=std::collections::HashSet::new();
        for mut view in portable.views{
        if view.id.is_empty() || view.id.len()>80 || !view.id.bytes().all(|b|b.is_ascii_alphanumeric() || b==b'-'||b==b'_') || !seen.insert(view.id.clone()){
        return Err(CoreError::Validation("Invalid or duplicate view id".into()))
        }
        crate::views::validate(&view.definition)?;
        remap_view(&mut view.definition,&key_to_box_id,&wire_ids)?;
        // A frozen cursor belongs to the source host. Keep an explicit gap in its place.
        if view.definition.get("freeze").is_some(){view.definition["freeze"]=serde_json::Value::String("original-evidence-unavailable@0".into());}
        conn.execute("INSERT INTO views(project_id,id,name,definition,revision) VALUES(?,?,?,?,1)",rusqlite::params![proj.id,view.id,view.name,view.definition.to_string()])?;
        }
        if let Some(mut brief)=portable.brief{
        brief.tests_json=remap_examples(&serde_json::from_str(&brief.tests_json)?,&key_to_box_id)?;
        for raw in [&brief.tests_json,&brief.items_json]{
        if !serde_json::from_str::<serde_json::Value>(raw)?.is_array(){return Err(CoreError::Validation("Expected brief tests/items arrays".into()))}
        }
        conn.execute("INSERT INTO briefs(project_id,markdown,tests,items) VALUES(?,?,?,?) ON CONFLICT(project_id) DO UPDATE SET markdown=excluded.markdown,tests=excluded.tests,items=excluded.items",rusqlite::params![proj.id,brief.markdown,brief.tests_json,brief.items_json])?;
        }
        // Only admin imports can resolve an existing object across projects.
        if drafts.is_empty(){
          use rusqlite::OptionalExtension;
          for b in &portable.boxes{
           let mut seen=std::collections::HashSet::new();
           for a in &b.assets{
            if b.app!="asset_table" || a.byte_size<0 || !seen.insert(a.display_name.to_lowercase()) || crate::fs_store::sanitize_display_name(&a.display_name)!=a.display_name || a.sha256.len()!=64 || !a.sha256.bytes().all(|x|x.is_ascii_hexdigit()){
               return Err(CoreError::Validation("invalid or duplicate asset reference".into()))
            }
            let bid=&key_to_box_id[&b.id];
            if let Some(path)=conn.query_row("SELECT rel_path FROM history_assets WHERE sha256=? AND byte_size=? LIMIT 1",rusqlite::params![a.sha256,a.byte_size],|r|r.get::<_,String>(0)).optional()?{
              queries::upsert_asset_draft(conn,&AssetDraft{id:new_ulid(),box_id:bid.clone(),display_name:a.display_name.clone(),op:"upsert".into(),media_type:a.media_type.clone(),byte_size:a.byte_size,sha256:a.sha256.clone(),rel_path:path,meta_json:None,uploaded_by:None,created_at:now_ms()})?;
            }else{
              conn.execute("INSERT INTO missing_assets VALUES(?,?,?,?,?,?)",rusqlite::params![proj.id,bid,a.display_name,a.media_type,a.sha256,a.byte_size])?;
            }
           }
          }
        }
        for draft in drafts {
            queries::upsert_asset_draft(conn, &draft)?;
        }

        if let Some(registry)=apps{
           crate::history::validate_import(conn,&proj.id,&registry)?;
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
    import_bundle_checked(
        db,
        fs_store,
        bundle_path,
        slug_override,
        max_asset_bytes,
        None,
    )
    .await
}
pub async fn import_bundle_checked(
    db: &Database,
    fs_store: &FileStore,
    bundle_path: &Path,
    slug_override: Option<String>,
    max_asset_bytes: u64,
    apps: Option<std::sync::Arc<crate::app_contract::AppRegistry>>,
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
        let (project, _) = commit_import(&db, project, slug_override, ids, drafts, apps).await?;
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
    let mut paths = std::collections::HashSet::new();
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
                || !paths.insert(key.to_lowercase())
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
