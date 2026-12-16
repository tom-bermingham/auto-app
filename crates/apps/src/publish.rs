use async_trait::async_trait;
use auto_core::app_contract::*;
use auto_core::model::{CapabilityKind, CapabilitySlotTarget, EdgeKind, ResourceClass};
use serde_json::{json, Value};
use std::collections::HashMap;

pub struct PublishFilesApp;

fn slot_url(base: &str, slot: &str) -> Result<String, AppError> {
    if matches!(slot, "" | "." | ".." | "_default") || slot.chars().any(char::is_control) {
        return Err(AppError::Validation(
            "Invalid or reserved publication slot".into(),
        ));
    }
    let mut url =
        url::Url::parse(base).map_err(|_| AppError::Validation("Invalid public URL".into()))?;
    url.path_segments_mut()
        .map_err(|_| AppError::Validation("Invalid public URL".into()))?
        .pop_if_empty()
        .push(slot);
    Ok(url.into())
}

fn glob_matches(pattern: &str, value: &str) -> bool {
    let p = pattern.trim();
    if p.is_empty() || p == "*" {
        return true;
    }
    glob::Pattern::new(p)
        .map(|g| g.matches(value))
        .unwrap_or_else(|_| value.contains(p))
}

#[async_trait]
impl BoxApp for PublishFilesApp {
    fn id(&self) -> &'static str {
        "publish_files"
    }

    fn name(&self) -> &'static str {
        "Publish Files"
    }

    fn description(&self) -> &'static str {
        "Zero-copy reflink public capability publisher (directory, stable, or versioned URLs) with composable manifest.json output port."
    }

    fn resource_class(&self) -> ResourceClass {
        ResourceClass::Fs
    }

    fn ports(&self) -> PortSpec {
        PortSpec {
            inputs: vec![PortDef {
                name: "in".into(),
                kind: EdgeKind::Data,
                required: true,
                min_edges: 1,
                max_edges: None,
                description: "Incoming files of any type to publish".into(),
            }],
            outputs: vec![PortDef {
                name: "manifest".into(),
                kind: EdgeKind::Data,
                required: false,
                min_edges: 0,
                max_edges: None,
                description: "Emits manifest.json (resolved absolute public URLs) + optional passthrough metadata files".into(),
            }],
        }
    }

    fn config_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "mode": { "type": "string", "enum": ["directory", "stable", "versioned"], "default": "directory", "title": "Publication Mode" },
                "include_filter": { "type": "string", "default": "*", "title": "Include Filename Glob" },
                "exclude_filter": { "type": "string", "default": "table.json", "title": "Exclude Filename Glob" },
                "passthrough_files": { "type": "string", "default": "table.json", "title": "Passthrough Private Metadata Glob (emitted downstream, not published)" },
                "collision_policy": { "type": "string", "enum": ["error", "prefix_by_alias"], "default": "error" },
                "content_disposition": { "type": "string", "enum": ["auto", "inline", "attachment"], "default": "auto" },
                "slots": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "slot_name": { "type": "string" },
                            "source_filter": { "type": "string" },
                            "content_disposition": { "type": "string", "enum": ["auto", "inline", "attachment"] }
                        }
                    }
                },
                "max_downloads": { "type": "integer" }
            }
        })
    }

    fn default_config(&self) -> Value {
        json!({
            "mode": "directory",
            "include_filter": "*",
            "exclude_filter": "",
            "passthrough_files": "",
            "collision_policy": "error",
            "content_disposition": "auto",
            "slots": []
        })
    }

    async fn execute(&self, ctx: &mut ExecutionContext<'_>) -> Result<AppOutput, AppError> {
        let mode = ctx
            .config
            .get("mode")
            .and_then(|v| v.as_str())
            .unwrap_or("directory");
        let cap_kind = match mode {
            "stable" => CapabilityKind::PublishStable,
            "versioned" => CapabilityKind::PublishVersioned,
            _ => CapabilityKind::PublishDirectory,
        };

        let include_filter = ctx
            .config
            .get("include_filter")
            .and_then(|v| v.as_str())
            .unwrap_or("*");
        let exclude_filter = ctx
            .config
            .get("exclude_filter")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let passthrough_glob = ctx
            .config
            .get("passthrough_files")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let collision_policy = ctx
            .config
            .get("collision_policy")
            .and_then(|v| v.as_str())
            .unwrap_or("error");
        let default_disp = ctx
            .config
            .get("content_disposition")
            .and_then(|v| v.as_str())
            .unwrap_or("auto");
        let max_uses = ctx
            .config
            .get("max_downloads")
            .and_then(|v| v.as_i64())
            .filter(|&n| n > 0);
        let expires_at = ctx.config.get("expires_at").and_then(|v| v.as_i64());

        let matches = |pattern: &str, i: &InputFileHandle| {
            glob_matches(pattern, &i.file.display_name)
                || (pattern.contains('/') && glob_matches(pattern, &i.file.media_type))
        };
        let eligible = |i: &InputFileHandle| {
            matches(include_filter, i)
                && (exclude_filter.is_empty() || !matches(exclude_filter, i))
                && (passthrough_glob.is_empty() || !matches(passthrough_glob, i))
        };
        // Provision (or reuse) vault-encrypted capability token so we can resolve exact absolute public URLs
        let prov = ctx
            .capabilities
            .ensure_active_publish_capability(cap_kind, expires_at, max_uses)
            .await?;

        let mut staged_files = Vec::new();
        let mut slot_map: HashMap<String, CapabilitySlotTarget> = HashMap::new();
        let mut manifest_files = serde_json::Map::new();

        if cap_kind == CapabilityKind::PublishStable {
            let slots_cfg = ctx
                .config
                .get("slots")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();

            if slots_cfg.is_empty() {
                // Single-file convenience fallback: publish first matching input under slot "default" AND its display_name
                if let Some(inp) = ctx.inputs.iter().find(|i| eligible(i)) {
                    let sf = ctx
                        .staging
                        .clone_existing_file(
                            &inp.abs_path,
                            &inp.file.display_name,
                            Some(&inp.file.media_type),
                            Some(&inp.file.sha256),
                            inp.file.meta_json.clone(),
                        )
                        .map_err(|e| AppError::Permanent {
                            code: "publish_clone".into(),
                            message: e.to_string(),
                        })?;
                    let target = CapabilitySlotTarget {
                        generation_id: String::new(), // populated atomically on commit
                        file_id: sf.file_id.clone(),
                        display_name: sf.display_name.clone(),
                        media_type: sf.media_type.clone(),
                        byte_size: sf.byte_size as i64,
                        sha256: sf.sha256.clone(),
                        content_disposition: default_disp.to_string(),
                    };
                    let url = slot_url(&prov.public_base_url, &sf.display_name)?;
                    manifest_files.insert(
                        sf.display_name.clone(),
                        json!({
                            "url": url,
                            "direct_url": prov.public_base_url,
                            "media_type": sf.media_type,
                            "byte_size": sf.byte_size,
                            "sha256": sf.sha256,
                            "meta": sf.meta_json,
                        }),
                    );
                    slot_map.insert(sf.display_name.clone(), target.clone());
                    slot_map.insert("_default".into(), target);
                    staged_files.push(sf);
                }
            } else {
                for sc in slots_cfg {
                    let slot_name = sc
                        .get("slot_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim();
                    if slot_map.contains_key(slot_name) {
                        return Err(AppError::Validation(
                            "Duplicate stable publication slot".into(),
                        ));
                    }
                    let src_filter = sc
                        .get("source_filter")
                        .and_then(|v| v.as_str())
                        .unwrap_or("*");
                    let disp = sc
                        .get("content_disposition")
                        .and_then(|v| v.as_str())
                        .unwrap_or(default_disp);

                    let Some(inp) = ctx
                        .inputs
                        .iter()
                        .find(|i| eligible(i) && matches(src_filter, i))
                    else {
                        return Err(AppError::Validation(format!(
                            "publish slot '{}' matched no input files (filter '{}')",
                            slot_name, src_filter
                        )));
                    };

                    let sf = ctx
                        .staging
                        .clone_existing_file(
                            &inp.abs_path,
                            &inp.file.display_name,
                            Some(&inp.file.media_type),
                            Some(&inp.file.sha256),
                            inp.file.meta_json.clone(),
                        )
                        .map_err(|e| AppError::Permanent {
                            code: "publish_clone".into(),
                            message: e.to_string(),
                        })?;

                    let target = CapabilitySlotTarget {
                        generation_id: String::new(),
                        file_id: sf.file_id.clone(),
                        display_name: sf.display_name.clone(),
                        media_type: sf.media_type.clone(),
                        byte_size: sf.byte_size as i64,
                        sha256: sf.sha256.clone(),
                        content_disposition: disp.to_string(),
                    };
                    let url = slot_url(&prov.public_base_url, slot_name)?;
                    manifest_files.insert(
                        slot_name.to_string(),
                        json!({
                            "url": url,
                            "filename": sf.display_name,
                            "media_type": sf.media_type,
                            "byte_size": sf.byte_size,
                            "sha256": sf.sha256,
                            "meta": sf.meta_json,
                        }),
                    );
                    slot_map.insert(slot_name.to_string(), target);
                    staged_files.push(sf);
                }
            }
        } else {
            // `directory` or `versioned`: publish every matching incoming file at `/p/:token/<filename>`
            for inp in ctx.inputs {
                if ctx.cancel.is_cancelled() {
                    return Err(AppError::Cancelled);
                }
                if !eligible(inp) {
                    continue;
                }

                let slot_key = if collision_policy == "prefix_by_alias" {
                    format!("{}/{}", inp.edge_alias, inp.file.display_name)
                } else {
                    inp.file.display_name.clone()
                };
                if slot_map.contains_key(&slot_key) {
                    return Err(AppError::Validation(format!(
                            "duplicate_filename: '{}' received from multiple upstream edges (set collision_policy='prefix_by_alias' to disambiguate)",
                            slot_key
                        )));
                }

                let sf = ctx
                    .staging
                    .clone_existing_file(
                        &inp.abs_path,
                        &slot_key,
                        Some(&inp.file.media_type),
                        Some(&inp.file.sha256),
                        inp.file.meta_json.clone(),
                    )
                    .map_err(|e| AppError::Permanent {
                        code: "publish_clone".into(),
                        message: e.to_string(),
                    })?;

                let target = CapabilitySlotTarget {
                    generation_id: String::new(),
                    file_id: sf.file_id.clone(),
                    display_name: sf.display_name.clone(),
                    media_type: sf.media_type.clone(),
                    byte_size: sf.byte_size as i64,
                    sha256: sf.sha256.clone(),
                    content_disposition: default_disp.to_string(),
                };
                let url = slot_url(&prov.public_base_url, &slot_key)?;
                manifest_files.insert(
                    slot_key.clone(),
                    json!({
                        "url": url,
                        "media_type": sf.media_type,
                        "byte_size": sf.byte_size,
                        "sha256": sf.sha256,
                        "meta": sf.meta_json,
                    }),
                );
                slot_map.insert(slot_key, target);
                staged_files.push(sf);
            }
        }
        if slot_map.len() == 1 {
            if let Some(only) = slot_map.values().next().cloned() {
                slot_map.insert("_default".into(), only);
            }
        }

        // Optional passthrough private metadata files (e.g. `table.json`) emitted downstream but NOT added to `slot_map`
        let mut passthrough_staged = Vec::new();
        if !passthrough_glob.trim().is_empty() {
            for inp in ctx.inputs {
                if matches(passthrough_glob, inp) && !slot_map.contains_key(&inp.file.display_name)
                {
                    let sf = ctx
                        .staging
                        .clone_existing_file(
                            &inp.abs_path,
                            &inp.file.display_name,
                            Some(&inp.file.media_type),
                            Some(&inp.file.sha256),
                            inp.file.meta_json.clone(),
                        )
                        .map_err(|e| AppError::Permanent {
                            code: "passthrough_clone".into(),
                            message: e.to_string(),
                        })?;
                    passthrough_staged.push(sf);
                }
            }
        }

        // Write composable `manifest.json` (first file in generation, never in public `slot_map`)
        let manifest_doc = json!({
            "mode": mode,
            "base_url": prov.public_base_url,
            "file_count": manifest_files.len(),
            "files": manifest_files,
            "published_at": chrono::Utc::now().to_rfc3339(),
        });
        let manifest_bytes =
            serde_json::to_vec_pretty(&manifest_doc).map_err(|e| AppError::Permanent {
                code: "manifest_encode".into(),
                message: e.to_string(),
            })?;
        let manifest_file = ctx
            .staging
            .write_bytes("manifest.json", Some("application/json"), &manifest_bytes)
            .map_err(|e| AppError::Permanent {
                code: "staging_write".into(),
                message: e.to_string(),
            })?;

        let mut all_files = Vec::with_capacity(1 + passthrough_staged.len() + staged_files.len());
        all_files.push(manifest_file);
        all_files.extend(passthrough_staged);
        all_files.extend(staged_files);

        ctx.stream
            .emit(
                StreamChunkKind::Status,
                format!("published {} files", manifest_files.len()),
            )
            .await;

        Ok(AppOutput {
            staged_files: all_files,
            ai: AiTelemetry::default(),
            publication: Some(PublicationIntent {
                capability_id: prov.capability_id,
                kind: cap_kind,
                slots: slot_map,
                expires_at,
                max_uses,
            }),
            clear_asset_drafts: false,
            cache_write: None,
        })
    }
}
