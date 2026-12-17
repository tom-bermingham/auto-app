use async_trait::async_trait;
use auto_core::app_contract::*;
use auto_core::model::{EdgeKind, ResourceClass};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};

pub struct InputFormApp;

pub fn upload_limit(config: &Value, name: &str) -> Result<u64, AppError> {
    let mut declared = false;
    for field in config["fields"].as_array().into_iter().flatten() {
        if field["type"] == "file" {
            declared = true;
            if field["name"] == name {
                return Ok(field["max_bytes"].as_u64().unwrap_or(u64::MAX));
            }
        }
    }
    if declared {
        return Err(AppError::Validation(format!("Unknown file field '{name}'")));
    }
    Ok(u64::MAX)
}

#[async_trait]
impl BoxApp for InputFormApp {
    fn id(&self) -> &'static str {
        "input_form"
    }

    fn name(&self) -> &'static str {
        "Input Form"
    }

    fn description(&self) -> &'static str {
        "Gather typed user input & arbitrary file uploads via quick HUD, standalone /f/:token link, or mid-flow human-in-the-loop review."
    }

    fn resource_class(&self) -> ResourceClass {
        ResourceClass::Signal
    }

    fn ports(&self) -> PortSpec {
        PortSpec {
            inputs: vec![
                PortDef {
                    name: "in".into(),
                    kind: EdgeKind::Data,
                    required: false,
                    min_edges: 0,
                    max_edges: None,
                    description: "Optional upstream files to review in Human-in-the-Loop mode"
                        .into(),
                },
                PortDef {
                    name: "trigger".into(),
                    kind: EdgeKind::Trigger,
                    required: false,
                    min_edges: 0,
                    max_edges: None,
                    description: "Optional trigger signal".into(),
                },
            ],
            outputs: vec![PortDef {
                name: "out".into(),
                kind: EdgeKind::Data,
                required: false,
                min_edges: 0,
                max_edges: None,
                description:
                    "Emits input.json plus any uploaded files (and optional HITL passthroughs)"
                        .into(),
            }],
        }
    }

    fn config_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "title": { "type": "string", "title": "Form Title" },
                "description": { "type": "string", "title": "Description" },
                "submit_label": { "type": "string", "title": "Submit Button Label", "default": "Submit" },
                "hitl_review_files": { "type": "boolean", "title": "Show Upstream Files for Review (HITL)", "default": true },
                "passthrough_upstream": { "type": "boolean", "title": "Forward Upstream Files on Submit", "default": false },
                "fields": {
                    "type": "array",
                    "title": "Form Fields",
                    "items": {
                        "type": "object",
                        "properties": {
                            "name": { "type": "string" },
                            "label": { "type": "string" },
                            "type": { "type": "string", "enum": ["text", "textarea", "number", "select", "multiselect", "boolean", "url", "json", "file"] },
                            "required": { "type": "boolean" },
                            "default": {},
                            "placeholder": { "type": "string" },
                            "options": { "type": "array", "items": { "type": "string" } },
                            "multiple": { "type": "boolean" },
                            "max_bytes": { "type": "integer", "minimum": 0 },
                            "accept_mime": { "type": "array", "items": { "type": "string" } }
                        },
                        "required": ["name", "type"]
                    }
                }
            }
        })
    }

    fn default_config(&self) -> Value {
        json!({
            "title": "Input Form",
            "description": "",
            "submit_label": "Run",
            "hitl_review_files": true,
            "passthrough_upstream": false,
            "fields": [
                {
                    "name": "query",
                    "label": "Input",
                    "type": "text",
                    "required": true,
                    "placeholder": "Enter value..."
                }
            ]
        })
    }

    fn validate_config(&self, raw: &Value) -> Result<Value, AppError> {
        let Some(obj) = raw.as_object() else {
            return Err(AppError::Validation(
                "input_form config must be an object".into(),
            ));
        };
        if let Some(fields) = obj.get("fields") {
            let Some(arr) = fields.as_array() else {
                return Err(AppError::Validation("fields must be an array".into()));
            };
            let mut seen = std::collections::HashSet::new();
            for f in arr {
                let name = f.get("name").and_then(|v| v.as_str()).unwrap_or("");
                if f.get("max_bytes").is_some_and(|n| n.as_u64().is_none()) {
                    return Err(AppError::Validation(
                        "max_bytes must be a non-negative integer".into(),
                    ));
                }
                if !seen.insert(name) {
                    return Err(AppError::Validation("Duplicate field name".into()));
                }
                if name.trim().is_empty() {
                    return Err(AppError::Validation(
                        "every form field requires a non-empty 'name'".into(),
                    ));
                }
            }
        }
        Ok(raw.clone())
    }

    async fn execute(&self, ctx: &mut ExecutionContext<'_>) -> Result<AppOutput, AppError> {
        self.validate_config(ctx.config)?;
        let raw_payload = ctx.trigger.payload.as_ref().unwrap_or(&Value::Null);
        let normalized = normalize_submission(ctx.config, raw_payload)?;
        stage_submission(ctx, normalized)
    }
}

/// Validate before accepting multipart submissions and again on execution
/// against the execution's pinned configuration.
pub fn normalize_submission(
    config: &Value,
    raw_payload: &Value,
) -> Result<serde_json::Map<String, Value>, AppError> {
    let fields = config
        .get("fields")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let submitted_values = raw_payload
        .get("values")
        .and_then(|v| v.as_object())
        .or_else(|| raw_payload.as_object())
        .cloned()
        .unwrap_or_default();

    let mut normalized = serde_json::Map::new();
    if let Some(uploads) = raw_payload["uploaded_files"].as_array() {
        if (!uploads.is_empty() && config["allow_files"] == false)
            || uploads.len() as u64 > config["max_files"].as_u64().unwrap_or(128)
        {
            return Err(AppError::Validation("file upload limit exceeded".into()));
        }
    }

    // 1. Validate & normalize typed fields
    for field in &fields {
        let name = field.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let ftype = field.get("type").and_then(|v| v.as_str()).unwrap_or("text");
        let required = field
            .get("required")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let val = submitted_values
            .get(name)
            .cloned()
            .or_else(|| field.get("default").cloned());

        if ftype == "file" {
            let uploads = raw_payload["uploaded_files"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|u| u["field"].as_str().unwrap_or("file") == name)
                .collect::<Vec<_>>();
            if (required && uploads.is_empty()) || (uploads.len() > 1 && field["multiple"] == false)
            {
                return Err(AppError::Validation(format!(
                    "Invalid file count for field '{name}'"
                )));
            }
            if let Some(types) = field["accept_mime"].as_array().filter(|a| !a.is_empty()) {
                for upload in uploads {
                    let mime = upload["media_type"]
                        .as_str()
                        .unwrap_or("application/octet-stream");
                    if !types.iter().filter_map(Value::as_str).any(|t| {
                        t == mime
                            || t == "*/*"
                            || t.strip_suffix("/*").is_some_and(|p| {
                                mime.split_once('/').is_some_and(|(prefix, _)| prefix == p)
                            })
                    }) {
                        return Err(AppError::Validation(format!(
                            "Unsupported file type for '{name}'"
                        )));
                    }
                }
            }
            continue; // Handled below in uploaded files section
        }

        let is_empty = match &val {
            None | Some(Value::Null) => true,
            Some(Value::String(s)) => s.trim().is_empty(),
            Some(Value::Array(a)) => a.is_empty(),
            _ => false,
        };

        if required && is_empty {
            return Err(AppError::Validation(format!(
                "required form field '{}' is missing",
                name
            )));
        }

        if let Some(v) = val {
            let coerced = match ftype {
                "select" | "multiselect" if !is_empty => {
                    let choices = field["options"].as_array();
                    let allowed =
                        |x: &Value| x.is_string() && choices.is_none_or(|a| a.contains(x));
                    if !(if ftype == "select" {
                        allowed(&v)
                    } else {
                        v.as_array().is_some_and(|a| a.iter().all(allowed))
                    }) {
                        return Err(AppError::Validation(format!("Invalid option for '{name}'")));
                    }
                    v
                }
                "number" => {
                    if let Some(n) = v.as_f64() {
                        json!(n)
                    } else if let Some(s) = v.as_str() {
                        if s.trim().is_empty() {
                            Value::Null
                        } else {
                            let n: f64 = s.trim().parse().map_err(|_| {
                                AppError::Validation(format!(
                                    "field '{}' must be a valid number",
                                    name
                                ))
                            })?;
                            if !n.is_finite() {
                                return Err(AppError::Validation(format!(
                                    "Invalid number for '{name}'"
                                )));
                            }
                            json!(n)
                        }
                    } else {
                        return Err(AppError::Validation(format!(
                            "field '{}' must be a number",
                            name
                        )));
                    }
                }
                "boolean" => {
                    if let Some(b) = v.as_bool() {
                        json!(b)
                    } else if let Some(s) = v.as_str() {
                        json!(matches!(
                            s.to_ascii_lowercase().as_str(),
                            "true" | "1" | "yes" | "on"
                        ))
                    } else {
                        json!(false)
                    }
                }
                "url" => {
                    if let Some(s) = v.as_str() {
                        if !s.trim().is_empty() {
                            url::Url::parse(s.trim()).map_err(|_| {
                                AppError::Validation(format!(
                                    "field '{}' must be a valid URL",
                                    name
                                ))
                            })?;
                        }
                        json!(s.trim())
                    } else {
                        v
                    }
                }
                "json" => {
                    if let Some(s) = v.as_str() {
                        if s.trim().is_empty() {
                            Value::Null
                        } else {
                            serde_json::from_str::<Value>(s).map_err(|e| {
                                AppError::Validation(format!("field '{}' invalid JSON: {e}", name))
                            })?
                        }
                    } else {
                        v
                    }
                }
                _ => v,
            };
            normalized.insert(name.to_string(), coerced);
        }
    }

    // Preserve any extra submitted keys not in schema (useful for CLI `--input key=val`)
    for (k, v) in &submitted_values {
        if k != "uploaded_files" && !normalized.contains_key(k) {
            normalized.insert(k.clone(), v.clone());
        }
    }

    Ok(normalized)
}

fn stage_submission(
    ctx: &mut ExecutionContext<'_>,
    normalized: serde_json::Map<String, Value>,
) -> Result<AppOutput, AppError> {
    let raw_payload = ctx.trigger.payload.as_ref().unwrap_or(&Value::Null);
    let mut staged_files = Vec::new();
    let mut uploaded_meta = Vec::new();
    // 2. Stage any arbitrary uploaded files (from multipart pre-staged paths OR base64 payloads)
    if let Some(uploads) = raw_payload.get("uploaded_files").and_then(|v| v.as_array()) {
        for up in uploads {
            let field_name = up["field"].as_str().unwrap_or("file");
            let limit = upload_limit(ctx.config, field_name)?;
            let oversized =
                || AppError::Validation(format!("File exceeds byte limit for '{field_name}'"));
            let fname = up
                .get("display_name")
                .and_then(|v| v.as_str())
                .unwrap_or("upload.bin");
            let mime = up.get("media_type").and_then(|v| v.as_str());
            let sf = if let Some(rel_path) = up.get("staged_rel_path").and_then(|v| v.as_str()) {
                let id = rel_path
                    .strip_prefix(&format!("drafts/{}/", ctx.box_id))
                    .and_then(|n| n.strip_suffix(".part"));
                if id.is_none_or(|s| auto_core::fs_store::validate_ulid_segment(s).is_err()) {
                    return Err(AppError::Validation("Invalid form upload reference".into()));
                }
                let abs = ctx.file_store.resolve_rel(rel_path);
                match abs.symlink_metadata() {
                    Ok(m) if m.is_file() && m.len() > limit => return Err(oversized()),
                    Ok(m) if m.is_file() => (),
                    _ => return Err(AppError::Validation("Upload is not a regular file".into())),
                }
                let cloned = ctx
                    .staging
                    .clone_existing_file(&abs, fname, mime, None, None)
                    .map_err(|e| AppError::Permanent {
                        code: "upload_clone_error".into(),
                        message: e.to_string(),
                    })?;
                if up["sha256"].as_str() != Some(cloned.sha256.as_str()) {
                    return Err(AppError::Validation("Upload checksum mismatch".into()));
                }
                // Keep this immutable input for recovery and exact retries.
                cloned
            } else if let Some(b64) = up.get("data_base64").and_then(|v| v.as_str()) {
                let bytes = STANDARD.decode(b64).map_err(|e| {
                    AppError::Validation(format!("invalid base64 file '{}': {e}", fname))
                })?;
                if bytes.len() as u64 > limit {
                    return Err(oversized());
                }
                ctx.staging
                    .write_bytes(fname, mime, &bytes)
                    .map_err(|e| AppError::Validation(e.to_string()))?
            } else {
                return Err(AppError::Validation("Missing upload data".into()));
            };
            uploaded_meta.push(json!({
                "field": up.get("field").and_then(|v| v.as_str()).unwrap_or("file"),
                "display_name": sf.display_name,
                "media_type": sf.media_type,
                "byte_size": sf.byte_size,
                "sha256": sf.sha256,
                "meta": sf.meta_json,
            }));
            staged_files.push(sf);
        }
    }

    // 3. Optional HITL passthrough of pinned upstream files (zero-copy reflink!)
    let passthrough = ctx
        .config
        .get("passthrough_upstream")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if passthrough {
        for inp in ctx.inputs {
            if inp.file.display_name == "input.json" && ctx.config["review"] != true {
                continue;
            }
            let cloned = ctx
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
            staged_files.push(cloned);
        }
    }

    if ctx.config["review"] == true {
        if !uploaded_meta.is_empty() || staged_files.is_empty() {
            return Err(AppError::Validation(
                "review must forward the original files".into(),
            ));
        }
        return Ok(AppOutput {
            staged_files,
            ai: AiTelemetry::default(),
            publication: None,
            clear_asset_drafts: false,
            cache_write: None,
        });
    }
    // 4. Write primary `input.json` (merge flat fields + `values` + `files` + metadata)
    let mut root = normalized.clone();
    root.insert("values".into(), Value::Object(normalized));
    root.insert("files".into(), Value::Array(uploaded_meta));
    root.insert(
        "_meta".into(),
        json!({
            "submitted_at": chrono::Utc::now().to_rfc3339(),
            "cause": ctx.trigger.cause.as_str(),
            "trace_id": ctx.trigger.trace_id,
        }),
    );
    let input_bytes =
        serde_json::to_vec_pretty(&Value::Object(root)).map_err(|e| AppError::Permanent {
            code: "json_encode".into(),
            message: e.to_string(),
        })?;
    let input_file = ctx
        .staging
        .write_bytes("input.json", Some("application/json"), &input_bytes)
        .map_err(|e| AppError::Permanent {
            code: "staging_write".into(),
            message: e.to_string(),
        })?;

    let mut all_files = Vec::with_capacity(1 + staged_files.len());
    all_files.push(input_file);
    all_files.extend(staged_files);

    Ok(AppOutput {
        staged_files: all_files,
        ai: AiTelemetry::default(),
        publication: None,
        clear_asset_drafts: false,
        cache_write: None,
    })
}
