use auto_core::app_contract::{AppError, InputFileHandle, SecretResolver, TriggerMeta};
use serde_json::Value;
use std::collections::BTreeMap;
use tokio::io::AsyncReadExt;

/// Constrained, deterministic `{{...}}` template renderer (zero arbitrary code execution).
///
/// Supported expressions:
/// - `{{inputs.<edge_alias>.<filename>.<path.to.field>}}`
/// - `{{inputs.<edge_alias>.<path.to.field>}}` (uses first JSON file on that edge)
/// - `{{inputs.<path.to.field>}}` (shorthand when there is a single JSON input file)
/// - `{{file.<edge_alias>.<filename>}}` or `{{file.<filename>}}` (inserts UTF-8 text file content, capped at 512 KB)
/// - `{{secret.<NAME>}}` (async secret resolution, automatically registered in redactor)
/// - `{{trigger.cause}}`, `{{trigger.trace_id}}`, `{{trigger.scheduled_at}}`
pub async fn render_template(
    template: &str,
    inputs: &[InputFileHandle],
    trigger: &TriggerMeta,
    secrets: Option<&dyn SecretResolver>,
) -> Result<String, AppError> {
    if !template.contains("{{") {
        return Ok(template.to_string());
    }

    // Lazily load parsed JSON inputs keyed by (edge_alias, display_name)
    let mut parsed_json: BTreeMap<(String, String), Value> = BTreeMap::new();
    let mut first_json_by_alias: BTreeMap<String, Value> = BTreeMap::new();
    let mut single_json: Option<Value> = None;
    let mut json_count = 0usize;
    let mut json_bytes = 0usize;

    for inp in inputs {
        if (inp.file.media_type.contains("json") || inp.file.display_name.ends_with(".json"))
            && inp.file.byte_size <= 8 * 1024 * 1024
        {
            json_bytes = json_bytes.saturating_add(inp.file.byte_size as usize);
            if json_bytes > 64 * 1024 * 1024 {
                return Err(AppError::Validation("Template JSON exceeds 64 MiB".into()));
            }
            if let Ok(raw) = tokio::fs::read(&inp.abs_path).await {
                if let Ok(val) = serde_json::from_slice::<Value>(&raw) {
                    json_count += 1;
                    if json_count == 1 {
                        single_json = Some(val.clone());
                    }
                    first_json_by_alias
                        .entry(inp.edge_alias.clone())
                        .or_insert_with(|| val.clone());
                    parsed_json
                        .insert((inp.edge_alias.clone(), inp.file.display_name.clone()), val);
                }
            }
        }
    }

    let mut out = String::with_capacity(template.len());
    let mut rest = template;

    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after_start = &rest[start + 2..];
        let Some(end) = after_start.find("}}") else {
            out.push_str("{{");
            out.push_str(after_start);
            return Ok(out);
        };
        let expr = after_start[..end].trim();
        let resolved = resolve_expr(
            expr,
            inputs,
            trigger,
            secrets,
            &parsed_json,
            &first_json_by_alias,
            &single_json,
        )
        .await?;
        if out.len().saturating_add(resolved.len()) > 8 * 1024 * 1024 {
            return Err(AppError::Validation("Template output exceeds 8 MiB".into()));
        }
        out.push_str(&resolved);
        rest = &after_start[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

async fn resolve_expr(
    expr: &str,
    inputs: &[InputFileHandle],
    trigger: &TriggerMeta,
    secrets: Option<&dyn SecretResolver>,
    parsed_json: &BTreeMap<(String, String), Value>,
    first_json_by_alias: &BTreeMap<String, Value>,
    single_json: &Option<Value>,
) -> Result<String, AppError> {
    if let Some(sec_name) = expr.strip_prefix("secret.") {
        let Some(resolver) = secrets else {
            return Err(AppError::Validation(
                "secret interpolation not permitted in this field".into(),
            ));
        };
        return resolver.resolve(sec_name.trim()).await;
    }

    if let Some(tfield) = expr.strip_prefix("trigger.") {
        return Ok(match tfield {
            "cause" => trigger.cause.as_str().to_string(),
            "trace_id" => trigger.trace_id.clone(),
            "scheduled_at" => trigger
                .scheduled_at_ms
                .and_then(chrono::DateTime::from_timestamp_millis)
                .map(|dt| dt.to_rfc3339())
                .unwrap_or_default(),
            _ => String::new(),
        });
    }

    if let Some(fpath) = expr.strip_prefix("file.") {
        // Try `<edge_alias>.<filename>` then bare `<filename>`
        let found = inputs
            .iter()
            .find(|i| format!("{}.{}", i.edge_alias, i.file.display_name) == fpath)
            .or_else(|| inputs.iter().find(|i| i.file.display_name == fpath));
        let Some(handle) = found else {
            return Err(AppError::Validation(format!(
                "template file reference '{{{{file.{fpath}}}}}' not found in pinned inputs"
            )));
        };
        let mut bytes = Vec::new();
        let read_error = |e: std::io::Error| AppError::Permanent {
            code: "file_read_error".into(),
            message: e.to_string(),
        };
        tokio::fs::File::open(&handle.abs_path)
            .await
            .map_err(read_error)?
            .take(512 * 1024)
            .read_to_end(&mut bytes)
            .await
            .map_err(read_error)?;
        return Ok(String::from_utf8_lossy(&bytes).into_owned());
    }

    if let Some(ipath) = expr.strip_prefix("inputs.") {
        // 1. Check `<edge_alias>.<filename>.<json_path>` (filenames contain dots like `result.json`)
        for ((alias, fname), doc) in parsed_json {
            let prefix = format!("{alias}.{fname}.");
            if let Some(sub) = ipath.strip_prefix(&prefix) {
                if let Some(v) = lookup_json_path(doc, sub) {
                    return Ok(value_to_string(v));
                }
            }
            if ipath == format!("{alias}.{fname}") {
                return Ok(value_to_string(doc));
            }
        }
        // 2. Check `<edge_alias>.<json_path>`
        if let Some((alias, sub)) = ipath.split_once('.') {
            if let Some(doc) = first_json_by_alias.get(alias) {
                if let Some(v) = lookup_json_path(doc, sub) {
                    return Ok(value_to_string(v));
                }
            }
        }
        // 3. Shorthand `<json_path>` against first/single JSON input (also check `.values.<path>` for `input_form`!)
        if let Some(doc) = single_json {
            if let Some(v) = lookup_json_path(doc, ipath) {
                return Ok(value_to_string(v));
            }
            if let Some(values) = doc.get("values") {
                if let Some(v) = lookup_json_path(values, ipath) {
                    return Ok(value_to_string(v));
                }
            }
        }
        // 4. Fallback across all JSON inputs (checks top-level and `.values`)
        for doc in first_json_by_alias.values() {
            if let Some(v) = lookup_json_path(doc, ipath) {
                return Ok(value_to_string(v));
            }
            if let Some(values) = doc.get("values") {
                if let Some(v) = lookup_json_path(values, ipath) {
                    return Ok(value_to_string(v));
                }
            }
        }
        return Ok(String::new());
    }

    Err(AppError::Validation(format!(
        "unsupported template expression '{{{{{expr}}}}}'"
    )))
}

fn lookup_json_path<'a>(doc: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cur = doc;
    for part in path.split('.') {
        if let Ok(idx) = part.parse::<usize>() {
            cur = cur.get(idx)?;
        } else {
            cur = cur.get(part)?;
        }
    }
    Some(cur)
}

fn value_to_string(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        other => other.to_string(),
    }
}
