use crate::ai_search::extract_json_from_text;
use crate::template::render_template;
use async_trait::async_trait;
use auto_core::app_contract::*;
use auto_core::model::{EdgeKind, ResourceClass};
use auto_core::vault::sha256_hex;
use base64::{engine::general_purpose::STANDARD, Engine};
use futures::StreamExt;
use serde_json::{json, Value};
use std::fs;
use std::time::Duration;

pub struct AiPromptApp;

#[async_trait]
impl BoxApp for AiPromptApp {
    fn id(&self) -> &'static str {
        "ai_prompt"
    }

    fn name(&self) -> &'static str {
        "AI Prompt"
    }

    fn description(&self) -> &'static str {
        "Streaming LLM synthesis & structured extraction over upstream text, JSON, images, or PDFs. Supports OpenAI, Anthropic, xAI, and local OpenAI-compatible servers (Ollama/vLLM)."
    }

    fn resource_class(&self) -> ResourceClass {
        ResourceClass::Ai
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
                    description: "Upstream files (JSON, Markdown, text, CSV, images, PDFs)".into(),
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
                description: "Generated markdown, schema-validated JSON, or custom raw output file".into(),
            }],
        }
    }

    fn config_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "provider": { "type": "string", "enum": ["openai", "anthropic", "xai", "openai_compatible"], "default": "openai" },
                "base_url": { "type": "string", "title": "Base URL (for openai_compatible / Ollama / vLLM)" },
                "model": { "type": "string", "default": "gpt-4o" },
                "api_key_secret": { "type": "string", "default": "OPENAI_API_KEY" },
                "system_prompt": { "type": "string", "default": "You are a precise technical synthesis assistant." },
                "user_prompt_template": { "type": "string", "title": "User Prompt (supports {{inputs...}} and {{file.<name>}})" },
                "attach_inputs": { "type": "string", "enum": ["inline_text", "multimodal_auto", "none"], "default": "multimodal_auto" },
                "output_mode": { "type": "string", "enum": ["markdown", "json_schema", "raw"], "default": "markdown" },
                "output_filename": { "type": "string", "default": "output.md" },
                "output_media_type": { "type": "string", "default": "text/markdown" },
                "output_schema": { "type": "object" },
                "temperature": { "type": "number", "default": 0.2 },
                "max_output_tokens": { "type": "integer", "default": 4096 },
                "cache_ttl_seconds": { "type": "integer", "default": 0 },
                "timeout_seconds": { "type": "integer", "default": 120 }
            },
            "required": ["user_prompt_template"]
        })
    }

    fn default_config(&self) -> Value {
        json!({
            "provider": "openai",
            "base_url": "",
            "model": "gpt-4o",
            "api_key_secret": "OPENAI_API_KEY",
            "system_prompt": "You are a precise technical synthesis assistant.",
            "user_prompt_template": "Summarize and structure the attached inputs.",
            "attach_inputs": "multimodal_auto",
            "output_mode": "markdown",
            "output_filename": "output.md",
            "output_media_type": "text/markdown",
            "temperature": 0.2,
            "max_output_tokens": 4096,
            "cache_ttl_seconds": 0,
            "timeout_seconds": 120
        })
    }

    fn validate_config(&self, raw: &Value) -> Result<Value, AppError> {
        let up = raw
            .get("user_prompt_template")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if up.is_empty() {
            return Err(AppError::Validation(
                "ai_prompt requires a non-empty 'user_prompt_template'".into(),
            ));
        }
        Ok(raw.clone())
    }

    async fn execute(&self, ctx: &mut ExecutionContext<'_>) -> Result<AppOutput, AppError> {
        let provider = ctx.config.get("provider").and_then(|v| v.as_str()).unwrap_or("openai");
        let base_url = ctx
            .config
            .get("base_url")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty());
        let model = ctx.config.get("model").and_then(|v| v.as_str()).unwrap_or("gpt-4o");
        let secret_name = ctx
            .config
            .get("api_key_secret")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let sys_tpl = ctx.config.get("system_prompt").and_then(|v| v.as_str()).unwrap_or("");
        let user_tpl = ctx.config.get("user_prompt_template").and_then(|v| v.as_str()).unwrap_or("");
        let attach_mode = ctx.config.get("attach_inputs").and_then(|v| v.as_str()).unwrap_or("multimodal_auto");
        let output_mode = ctx.config.get("output_mode").and_then(|v| v.as_str()).unwrap_or("markdown");
        let output_schema = ctx
            .config
            .get("output_schema")
            .filter(|v| v.is_object() && !v.as_object().unwrap().is_empty());
        let temperature = ctx.config.get("temperature").and_then(|v| v.as_f64()).unwrap_or(0.2);
        let max_tokens = ctx.config.get("max_output_tokens").and_then(|v| v.as_u64()).unwrap_or(4096);
        let cache_ttl = ctx.config.get("cache_ttl_seconds").and_then(|v| v.as_i64()).unwrap_or(0);
        let timeout_secs = ctx.config.get("timeout_seconds").and_then(|v| v.as_u64()).unwrap_or(120);

        let mut system_prompt = render_template(sys_tpl, ctx.inputs, ctx.trigger, None).await?;
        let mut user_prompt = render_template(user_tpl, ctx.inputs, ctx.trigger, None).await?;

        if output_mode == "json_schema" {
            if let Some(schema) = output_schema {
                system_prompt.push_str(&format!(
                    "\n\nRespond ONLY with valid JSON matching this JSON Schema:\n```json\n{}\n```",
                    serde_json::to_string_pretty(schema).unwrap_or_default()
                ));
            }
        }

        // Gather text and multimodal attachments with strict byte caps (256 KB text, 8 MB images)
        let mut image_attachments: Vec<(String, String)> = Vec::new(); // (media_type, base64)
        let mut input_hashes = Vec::new();
        if attach_mode != "none" {
            let mut text_budget = 256 * 1024usize;
            for inp in ctx.inputs {
                input_hashes.push(inp.file.sha256.clone());
                let mt = inp.file.media_type.as_str();
                if attach_mode == "multimodal_auto"
                    && matches!(mt, "image/png" | "image/jpeg" | "image/webp" | "image/gif")
                    && inp.file.byte_size <= 8 * 1024 * 1024
                {
                    if let Ok(bytes) = fs::read(&inp.abs_path) {
                        image_attachments.push((mt.to_string(), STANDARD.encode(bytes)));
                    }
                } else if (mt.starts_with("text/")
                    || mt.contains("json")
                    || mt.contains("xml")
                    || mt.contains("csv"))
                    && text_budget > 0
                {
                    if let Ok(bytes) = fs::read(&inp.abs_path) {
                        let take = bytes.len().min(text_budget);
                        text_budget -= take;
                        user_prompt.push_str(&format!(
                            "\n\n--- FILE: {} ({}) ---\n{}",
                            inp.file.display_name,
                            inp.edge_alias,
                            String::from_utf8_lossy(&bytes[..take])
                        ));
                    }
                }
            }
        }

        // Input-hash TTL cache check
        let cache_key = sha256_hex(
            serde_json::to_string(&json!({
                "app": "ai_prompt",
                "provider": provider,
                "model": model,
                "system": system_prompt,
                "user": user_prompt,
                "inputs": input_hashes,
                "output_mode": output_mode,
                "schema": output_schema,
            }))
            .unwrap_or_default()
            .as_bytes(),
        );

        if cache_ttl > 0 {
            if let Some(cached_files) = (ctx.cache_lookup)(&cache_key) {
                ctx.stream
                    .emit(StreamChunkKind::Status, "cache hit — zero-copy cloning prior output")
                    .await;
                let mut cloned = Vec::with_capacity(cached_files.len());
                for (frec, path) in cached_files {
                    cloned.push(
                        ctx.staging
                            .clone_existing_file(
                                &path,
                                &frec.display_name,
                                Some(&frec.media_type),
                                Some(&frec.sha256),
                                frec.meta_json,
                            )
                            .map_err(|e| AppError::Permanent {
                                code: "cache_clone".into(),
                                message: e.to_string(),
                            })?,
                    );
                }
                return Ok(AppOutput {
                    staged_files: cloned,
                    ai: AiTelemetry {
                        cache_hit: true,
                        ..Default::default()
                    },
                    publication: None,
                    clear_asset_drafts: false,
                    cache_write: None,
                });
            }
        }

        let api_key = if secret_name.is_empty() && provider == "openai_compatible" {
            String::new()
        } else {
            ctx.secrets.resolve(secret_name).await?
        };

        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(timeout_secs.clamp(5, 600)))
            .user_agent("AUTO-Engine/0.1")
            .build()
            .map_err(|e| AppError::Permanent {
                code: "http_client".into(),
                message: e.to_string(),
            })?;

        let (raw_output, tokens_in, tokens_out) = if provider == "anthropic" {
            let endpoint = base_url.unwrap_or("https://api.anthropic.com/v1/messages");
            let mut content_blocks = Vec::new();
            for (mt, b64) in &image_attachments {
                content_blocks.push(json!({
                    "type": "image",
                    "source": { "type": "base64", "media_type": mt, "data": b64 }
                }));
            }
            content_blocks.push(json!({ "type": "text", "text": user_prompt }));
            let body = json!({
                "model": model,
                "max_tokens": max_tokens,
                "temperature": temperature,
                "system": system_prompt,
                "messages": [{ "role": "user", "content": content_blocks }]
            });
            let resp = tokio::select! {
                _ = ctx.cancel.cancelled() => return Err(AppError::Cancelled),
                r = client.post(endpoint)
                    .header("x-api-key", &api_key)
                    .header("anthropic-version", "2023-06-01")
                    .json(&body)
                    .send() => r.map_err(|e| AppError::Transient { code: "anthropic_net".into(), message: e.to_string(), retry_after_ms: None })?,
            };
            if !resp.status().is_success() {
                let code = resp.status().as_u16();
                let txt = resp.text().await.unwrap_or_default();
                return Err(if code == 429 || code >= 500 {
                    AppError::Transient { code: format!("ai_http_{code}"), message: txt, retry_after_ms: None }
                } else {
                    AppError::Permanent { code: format!("ai_http_{code}"), message: txt }
                });
            }
            let doc: Value = resp.json().await.map_err(|e| AppError::Permanent {
                code: "anthropic_parse".into(),
                message: e.to_string(),
            })?;
            let mut out = String::new();
            if let Some(arr) = doc.get("content").and_then(|v| v.as_array()) {
                for b in arr {
                    if let Some(t) = b.get("text").and_then(|v| v.as_str()) {
                        out.push_str(t);
                    }
                }
            }
            ctx.stream.emit(StreamChunkKind::TokenDelta, out.clone()).await;
            let ti = doc.pointer("/usage/input_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
            let to = doc.pointer("/usage/output_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
            (out, ti, to)
        } else {
            let endpoint = match provider {
                "xai" => base_url.unwrap_or("https://api.x.ai/v1/chat/completions").to_string(),
                "openai_compatible" => {
                    let b = base_url.unwrap_or("http://127.0.0.1:11434/v1").trim_end_matches('/');
                    if b.ends_with("/chat/completions") {
                        b.to_string()
                    } else {
                        format!("{b}/chat/completions")
                    }
                }
                _ => base_url
                    .unwrap_or("https://api.openai.com/v1/chat/completions")
                    .to_string(),
            };

            let user_content = if image_attachments.is_empty() {
                Value::String(user_prompt)
            } else {
                let mut parts = vec![json!({ "type": "text", "text": user_prompt })];
                for (mt, b64) in &image_attachments {
                    parts.push(json!({
                        "type": "image_url",
                        "image_url": { "url": format!("data:{mt};base64,{b64}") }
                    }));
                }
                Value::Array(parts)
            };

            let body = json!({
                "model": model,
                "stream": true,
                "temperature": temperature,
                "max_tokens": max_tokens,
                "messages": [
                    { "role": "system", "content": system_prompt },
                    { "role": "user", "content": user_content }
                ]
            });

            let mut req = client.post(&endpoint).json(&body);
            if !api_key.is_empty() {
                req = req.bearer_auth(&api_key);
            }
            let resp = tokio::select! {
                _ = ctx.cancel.cancelled() => return Err(AppError::Cancelled),
                r = req.send() => r.map_err(|e| AppError::Transient { code: "ai_net".into(), message: e.to_string(), retry_after_ms: None })?,
            };
            if !resp.status().is_success() {
                let code = resp.status().as_u16();
                let txt = resp.text().await.unwrap_or_default();
                return Err(if code == 429 || code >= 500 {
                    AppError::Transient { code: format!("ai_http_{code}"), message: txt, retry_after_ms: None }
                } else {
                    AppError::Permanent { code: format!("ai_http_{code}"), message: txt }
                });
            }

            let ct = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();

            let mut out = String::new();
            let mut ti = 0u64;
            let mut to = 0u64;

            if ct.contains("text/event-stream") {
                let mut stream = resp.bytes_stream();
                let mut buf = String::new();
                while let Some(item) = tokio::select! {
                    _ = ctx.cancel.cancelled() => return Err(AppError::Cancelled),
                    x = stream.next() => x,
                } {
                    let chunk = item.map_err(|e| AppError::Transient {
                        code: "ai_stream".into(),
                        message: e.to_string(),
                        retry_after_ms: None,
                    })?;
                    buf.push_str(&String::from_utf8_lossy(&chunk));
                    while let Some(pos) = buf.find('\n') {
                        let line = buf[..pos].trim().to_string();
                        buf.drain(..=pos);
                        if let Some(data) = line.strip_prefix("data: ") {
                            if data == "[DONE]" {
                                break;
                            }
                            if let Ok(ev) = serde_json::from_str::<Value>(data) {
                                if let Some(delta) = ev
                                    .pointer("/choices/0/delta/content")
                                    .and_then(|v| v.as_str())
                                {
                                    out.push_str(delta);
                                    ctx.stream.emit(StreamChunkKind::TokenDelta, delta).await;
                                }
                                if let Some(u) = ev.get("usage") {
                                    ti = u.get("prompt_tokens").and_then(|v| v.as_u64()).unwrap_or(ti);
                                    to = u.get("completion_tokens").and_then(|v| v.as_u64()).unwrap_or(to);
                                }
                            }
                        }
                    }
                }
            } else {
                let doc: Value = resp.json().await.map_err(|e| AppError::Permanent {
                    code: "ai_parse".into(),
                    message: e.to_string(),
                })?;
                if let Some(txt) = doc.pointer("/choices/0/message/content").and_then(|v| v.as_str()) {
                    out.push_str(txt);
                    ctx.stream.emit(StreamChunkKind::TokenDelta, txt).await;
                }
                if let Some(u) = doc.get("usage") {
                    ti = u.get("prompt_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
                    to = u.get("completion_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
                }
            }
            (out, ti, to)
        };

        // Validate JSON schema if `output_mode == "json_schema"`
        let (final_bytes, fname, mime) = if output_mode == "json_schema" {
            let extracted = extract_json_from_text(&raw_output).ok_or_else(|| {
                AppError::Permanent {
                    code: "json_extraction_failed".into(),
                    message: "model response did not contain valid JSON".into(),
                }
            })?;
            if let Some(schema) = output_schema {
                let compiled = jsonschema::JSONSchema::compile(schema).map_err(|e| {
                    AppError::Validation(format!("invalid output_schema: {e}"))
                })?;
                let validation_err: Option<Vec<String>> = compiled
                    .validate(&extracted)
                    .err()
                    .map(|errors| errors.take(5).map(|e| e.to_string()).collect());
                if let Some(errs) = validation_err {
                    return Err(AppError::Permanent {
                        code: "schema_validation_failed".into(),
                        message: format!("AI Prompt JSON failed schema validation: {}", errs.join("; ")),
                    });
                }
            }
            let bytes = serde_json::to_vec_pretty(&extracted).map_err(|e| AppError::Permanent {
                code: "json_encode".into(),
                message: e.to_string(),
            })?;
            let f = ctx
                .config
                .get("output_filename")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty() && *s != "output.md")
                .unwrap_or("output.json");
            (bytes, f.to_string(), "application/json".to_string())
        } else if output_mode == "raw" {
            let f = ctx
                .config
                .get("output_filename")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("output.txt");
            let m = ctx
                .config
                .get("output_media_type")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("text/plain");
            (raw_output.into_bytes(), f.to_string(), m.to_string())
        } else {
            let f = ctx
                .config
                .get("output_filename")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("output.md");
            (raw_output.into_bytes(), f.to_string(), "text/markdown".to_string())
        };

        let sf = ctx
            .staging
            .write_bytes(&fname, Some(&mime), &final_bytes)
            .map_err(|e| AppError::Permanent {
                code: "staging_write".into(),
                message: e.to_string(),
            })?;

        let cost_microusd = ctx
            .core_config
            .estimate_cost_microusd(model, tokens_in, tokens_out, 0);

        Ok(AppOutput {
            staged_files: vec![sf],
            ai: AiTelemetry {
                tokens_in,
                tokens_out,
                search_calls: 0,
                cost_microusd,
                cache_hit: false,
            },
            publication: None,
            clear_asset_drafts: false,
            cache_write: if cache_ttl > 0 {
                Some((cache_key, cache_ttl))
            } else {
                None
            },
        })
    }
}
