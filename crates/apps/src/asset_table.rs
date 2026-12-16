use async_trait::async_trait;
use auto_core::app_contract::*;
use auto_core::model::{EdgeKind, ResourceClass};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

pub struct AssetTableApp;

#[async_trait]
impl BoxApp for AssetTableApp {
    fn id(&self) -> &'static str {
        "asset_table"
    }

    fn name(&self) -> &'static str {
        "Files & Table"
    }

    fn description(&self) -> &'static str {
        "File-type agnostic curated asset library (images, PDFs, media, data, binaries) paired with a structured lookup table. Zero-copy reflinks unchanged files."
    }

    fn resource_class(&self) -> ResourceClass {
        ResourceClass::Fs
    }

    fn ports(&self) -> PortSpec {
        PortSpec {
            inputs: vec![PortDef {
                name: "trigger".into(),
                kind: EdgeKind::Trigger,
                required: false,
                min_edges: 0,
                max_edges: None,
                description: "Optional trigger to re-emit generation".into(),
            }],
            outputs: vec![PortDef {
                name: "out".into(),
                kind: EdgeKind::Data,
                required: false,
                min_edges: 0,
                max_edges: None,
                description: "All managed files plus structured table.json".into(),
            }],
        }
    }

    fn config_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "table_filename": { "type": "string", "default": "table.json" },
                "columns": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "name": { "type": "string" },
                            "label": { "type": "string" },
                            "type": { "type": "string", "enum": ["text", "number", "boolean", "json", "file_ref"] },
                            "required": { "type": "boolean" }
                        },
                        "required": ["name", "type"]
                    }
                },
                "rows": {
                    "type": "array",
                    "items": { "type": "object" }
                }
            }
        })
    }

    fn default_config(&self) -> Value {
        json!({
            "table_filename": "table.json",
            "columns": [
                { "name": "key", "label": "Key / Model", "type": "text", "required": true },
                { "name": "asset", "label": "Asset File", "type": "file_ref", "required": false }
            ],
            "rows": []
        })
    }

    async fn execute(&self, ctx: &mut ExecutionContext<'_>) -> Result<AppOutput, AppError> {
        let table_filename = ctx
            .config
            .get("table_filename")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("table.json");

        // Build effective file set:
        // Start with previous generation's managed files (excluding old table.json),
        // then apply `asset_drafts` (`upsert` replaces/adds; `delete` removes).
        enum SourceFile<'a> {
            Previous(&'a auto_core::model::FileRecord, &'a std::path::PathBuf),
            Draft(&'a auto_core::model::AssetDraft),
        }

        let mut active: BTreeMap<String, SourceFile<'_>> = BTreeMap::new();
        for (frec, path) in ctx.previous_generation_files {
            if frec.display_name == table_filename {
                continue;
            }
            active.insert(frec.display_name.clone(), SourceFile::Previous(frec, path));
        }
        for draft in ctx.asset_drafts {
            if draft.display_name == table_filename && draft.op != "delete" {
                return Err(AppError::Validation(
                    "An asset cannot replace the generated lookup table".into(),
                ));
            }
            if draft.op == "delete" {
                active.remove(&draft.display_name);
            } else {
                active.insert(draft.display_name.clone(), SourceFile::Draft(draft));
            }
        }

        let mut staged_files = Vec::with_capacity(active.len() + 1);
        let mut file_meta_index: HashMap<String, Value> = HashMap::new();

        for (name, src) in active {
            if ctx.cancel.is_cancelled() {
                return Err(AppError::Cancelled);
            }
            let sf = match src {
                SourceFile::Previous(frec, path) => ctx
                    .staging
                    .clone_existing_file(
                        path,
                        &name,
                        Some(&frec.media_type),
                        Some(&frec.sha256),
                        frec.meta_json.clone(),
                    )
                    .map_err(|e| AppError::Permanent {
                        code: "asset_reflink_error".into(),
                        message: e.to_string(),
                    })?,
                SourceFile::Draft(draft) => {
                    let abs = ctx.file_store.resolve_rel(&draft.rel_path);
                    ctx.staging
                        .clone_existing_file(
                            &abs,
                            &name,
                            Some(&draft.media_type),
                            Some(&draft.sha256),
                            draft.meta_json.clone(),
                        )
                        .map_err(|e| AppError::Permanent {
                            code: "asset_promote_error".into(),
                            message: e.to_string(),
                        })?
                }
            };

            file_meta_index.insert(
                sf.display_name.clone(),
                json!({
                    "filename": sf.display_name,
                    "media_type": sf.media_type,
                    "byte_size": sf.byte_size,
                    "sha256": sf.sha256,
                    "meta": sf.meta_json,
                }),
            );
            staged_files.push(sf);
        }

        // Enrich lookup table rows with `_files` metadata for any `file_ref` columns
        let columns = ctx
            .config
            .get("columns")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let file_ref_cols: Vec<String> = columns
            .iter()
            .filter(|c| c.get("type").and_then(|v| v.as_str()) == Some("file_ref"))
            .filter_map(|c| {
                c.get("name")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
            })
            .collect();

        let rows = ctx
            .config
            .get("rows")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        let mut enriched_rows = Vec::with_capacity(rows.len());
        for row in rows {
            if let Some(mut obj) = row.as_object().cloned() {
                let mut ref_meta = serde_json::Map::new();
                for col in &file_ref_cols {
                    if let Some(fname) = obj.get(col).and_then(|v| v.as_str()) {
                        if let Some(meta) = file_meta_index.get(fname) {
                            ref_meta.insert(col.clone(), meta.clone());
                        }
                    }
                }
                if !ref_meta.is_empty() {
                    obj.insert("_file_meta".into(), Value::Object(ref_meta));
                }
                enriched_rows.push(Value::Object(obj));
            }
        }

        let table_doc = json!({
            "columns": columns,
            "rows": enriched_rows,
            "files": file_meta_index,
        });
        let table_bytes =
            serde_json::to_vec_pretty(&table_doc).map_err(|e| AppError::Permanent {
                code: "table_json_encode".into(),
                message: e.to_string(),
            })?;
        let table_file = ctx
            .staging
            .write_bytes(table_filename, Some("application/json"), &table_bytes)
            .map_err(|e| AppError::Permanent {
                code: "staging_write".into(),
                message: e.to_string(),
            })?;

        let mut out_files = Vec::with_capacity(staged_files.len() + 1);
        out_files.push(table_file);
        out_files.extend(staged_files);

        Ok(AppOutput {
            staged_files: out_files,
            ai: AiTelemetry::default(),
            publication: None,
            clear_asset_drafts: true,
            cache_write: None,
        })
    }
}
