use crate::ai_search::extract_json_from_text;
use crate::template::render_template;
use async_trait::async_trait;
use auto_core::app_contract::*;
use auto_core::model::{EdgeKind, ResourceClass};

use crate::provider;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use tokio::io::AsyncReadExt;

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
                description: "Generated markdown, schema-validated JSON, or custom raw output file"
                    .into(),
            }],
        }
    }

    fn config_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "provider": { "type": "string", "enum": ["openai", "anthropic", "xai", "openai_compatible","openrouter"], "default": "openrouter" },
                "reasoning_effort":{"type":"string","enum":["disabled","none","minimal","low","medium","high"]},
                "zdr":{"type":"boolean"},
                "base_url": { "type": "string", "title": "Base URL (for openai_compatible / Ollama / vLLM)" },
                "model": { "type": "string", "default": "meta/muse-ember-1.1" },
                "api_key_secret": { "type": "string", "default": "OPENROUTER_API_KEY" },
                "system_prompt": { "type": "string", "default": "You are a precise technical synthesis assistant." },
                "user_prompt_template": { "type": "string", "title": "User Prompt (supports {{inputs...}} and {{file.<name>}})" },
                "attach_inputs": { "type": "string", "enum": ["inline_text","selected_files", "multimodal_auto", "none"], "default": "multimodal_auto" },
                "selected_files":{"type":"array","items":{"type":"string"}},
                "output_mode": { "type": "string", "enum": ["markdown", "json_schema", "raw"], "default": "markdown" },
                "output_filename": { "type": "string", "default": "output.md" },
                "output_media_type": { "type": "string", "default": "text/markdown" },
                "output_schema": { "type": "object" },
                "temperature": { "type": "number", "default": 0.2 },
                "max_input_tokens":{"type":"integer","minimum":1,"default":131072,"title":"Text input token estimate limit"},
                "max_output_tokens": { "type": "integer", "minimum":1,"default": 4096 },
                "cache_ttl_seconds": { "type": "integer", "minimum":0,"maximum":315360000, "default": 0 },
                "timeout_seconds": { "type": "integer", "default": 120 }
            },
            "required": ["user_prompt_template"]
        })
    }

    fn default_config(&self) -> Value {
        json!({
            "provider": "openrouter","reasoning_effort":"minimal",
            "base_url": "",
            "model": "meta/muse-ember-1.1",
            "api_key_secret": "OPENROUTER_API_KEY",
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
        if raw["provider"] == "openrouter"
            && (!raw["model"].as_str().is_some_and(|m| m.contains('/'))
                || !raw["api_key_secret"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty() && s != "OPENAI_API_KEY"))
        {
            return Err(AppError::Validation("OpenRouter requires a provider/model ID and a dedicated vault credential, e.g. OPENROUTER_API_KEY".into()));
        }
        if raw["zdr"] == true && raw["provider"] != "openrouter" {
            return Err(AppError::Validation(
                "Zero retention routing requires OpenRouter".into(),
            ));
        }
        provider::validate(self, raw)
    }

    async fn execute(&self, ctx: &mut ExecutionContext<'_>) -> Result<AppOutput, AppError> {
        self.validate_config(ctx.config)?;
        let provider = ctx
            .config
            .get("provider")
            .and_then(|v| v.as_str())
            .unwrap_or("openai");
        let base_url = ctx
            .config
            .get("base_url")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty());
        let model = ctx
            .config
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or(match provider {
                "anthropic" => "claude-sonnet-4-20250514",
                "xai" => "grok-4",
                _ => "gpt-4o",
            });
        let sys_tpl = ctx
            .config
            .get("system_prompt")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let user_tpl = ctx
            .config
            .get("user_prompt_template")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let attach_mode = ctx
            .config
            .get("attach_inputs")
            .and_then(|v| v.as_str())
            .unwrap_or("multimodal_auto");
        let output_mode = ctx
            .config
            .get("output_mode")
            .and_then(|v| v.as_str())
            .unwrap_or("markdown");
        let output_schema = ctx.config.get("output_schema").filter(|v| v.is_object());
        let temperature = ctx
            .config
            .get("temperature")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.2);
        let max_tokens = ctx
            .config
            .get("max_output_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(4096);
        let cache_ttl = ctx
            .config
            .get("cache_ttl_seconds")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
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

        let cache_key = provider::cache_key(ctx, self.id(), &[&system_prompt, &user_prompt]);
        if cache_ttl > 0 {
            if let Some(out) = provider::cached(ctx, &cache_key, 1).await? {
                return Ok(out);
            }
        }
        let mut parts = Vec::new();
        let mut binary_budget = 8 * 1024 * 1024;
        let mut text_budget = (512 * 1024usize)
            .checked_sub(system_prompt.len() + user_prompt.len())
            .ok_or_else(|| AppError::Validation("Prompt exceeds 512 KiB".into()))?
            .min(256 * 1024);
        if attach_mode != "none" {
            for inp in ctx.inputs {
                if attach_mode == "selected_files"
                    && !ctx.config["selected_files"].as_array().is_some_and(|a| {
                        a.iter().any(|n| {
                            n == &inp.file.display_name
                                || n == &format!("{}.{}", inp.edge_alias, inp.file.display_name)
                        })
                    })
                {
                    continue;
                }
                let mt = inp.file.media_type.split(';').next().unwrap_or("").trim();
                let pdf = mt == "application/pdf";
                let binary =
                    pdf || matches!(mt, "image/png" | "image/jpeg" | "image/webp" | "image/gif");
                if binary && attach_mode == "inline_text" {
                    continue;
                }
                if !(binary
                    || mt.starts_with("text/")
                    || mt.contains("json")
                    || mt.contains("xml")
                    || mt.contains("csv"))
                {
                    continue;
                }
                let budget = if binary {
                    &mut binary_budget
                } else {
                    &mut text_budget
                };
                if inp.file.byte_size as usize > *budget || parts.len() >= 32 {
                    return Err(AppError::Validation(
                        "Attachment budget exceeded (256 KiB text, 8 MiB binary, 32 media blocks)"
                            .into(),
                    ));
                }
                let mut data = Vec::new();
                let read_error = |_| AppError::Permanent {
                    code: "attachment_read".into(),
                    message: "Cannot read pinned attachment".into(),
                };
                tokio::fs::File::open(&inp.abs_path)
                    .await
                    .map_err(read_error)?
                    .take(*budget as u64 + 1)
                    .read_to_end(&mut data)
                    .await
                    .map_err(read_error)?;
                *budget = budget
                    .checked_sub(data.len())
                    .ok_or_else(|| AppError::Validation("Attachment exceeds budget".into()))?;
                if !binary {
                    user_prompt.push_str(&format!(
                        "\n\n--- FILE: {} ({}) ---\n{}",
                        inp.file.display_name,
                        inp.edge_alias,
                        String::from_utf8_lossy(&data)
                    ));
                    continue;
                }
                let encoded = STANDARD.encode(data);
                parts.push(if provider=="anthropic"{
                    json!({"type":if pdf{"document"}else{"image"},"source":{"type":"base64","media_type":mt,"data":encoded}})
                }else if pdf{
                    json!({"type":"file","file":{"filename":inp.file.display_name,"file_data":format!("data:{mt};base64,{encoded}")}})
                }else{
                    json!({"type":"image_url","image_url":{"url":format!("data:{mt};base64,{encoded}")}})
                });
            }
        }
        // Approximate text independently from the hard media/byte ceilings:
        // tokenization and PDF/image billing vary by provider and model.
        let estimate = (system_prompt.len() + user_prompt.len()).div_ceil(4);
        if estimate as u64 > ctx.config["max_input_tokens"].as_u64().unwrap_or(131072) {
            return Err(AppError::Validation(
                "Estimated text input exceeds token budget".into(),
            ));
        }
        let content = if parts.is_empty() && provider != "anthropic" {
            Value::String(user_prompt)
        } else {
            parts.push(json!({"type":"text","text":user_prompt}));
            Value::Array(parts)
        };
        let endpoint = match provider {
            "anthropic" => base_url
                .unwrap_or("https://api.anthropic.com/v1/messages")
                .to_owned(),
            "xai" => base_url
                .unwrap_or("https://api.x.ai/v1/chat/completions")
                .to_owned(),
            "openrouter" => "https://openrouter.ai/api/v1/chat/completions".to_owned(),
            "openai_compatible" => {
                let b = base_url
                    .unwrap_or("http://127.0.0.1:11434/v1")
                    .trim_end_matches('/');
                if b.ends_with("/chat/completions") {
                    b.into()
                } else {
                    format!("{b}/chat/completions")
                }
            }
            _ => base_url
                .unwrap_or("https://api.openai.com/v1/chat/completions")
                .to_owned(),
        };
        let mut body = json!({"model":model,"stream":true,"temperature":temperature,"max_tokens":max_tokens,
            "messages":[{"role":"user","content":content}]});
        if provider == "anthropic" {
            body["system"] = json!(system_prompt)
        } else {
            body["messages"]
                .as_array_mut()
                .unwrap()
                .insert(0, json!({"role":"system","content":system_prompt}));
            body["stream_options"] = json!({"include_usage":true});
            if provider == "openai" {
                body.as_object_mut().unwrap().remove("max_tokens");
                body["max_completion_tokens"] = json!(max_tokens);
                if model.starts_with("gpt-5") || model.starts_with("o") {
                    body.as_object_mut().unwrap().remove("temperature");
                }
            }
        }
        if provider == "openrouter" {
            body["stream"] = json!(false);
            body.as_object_mut().unwrap().remove("stream_options");
            body["provider"] = json!({"allow_fallbacks":false,"require_parameters":true});
            if ctx.config["zdr"] == true {
                body["provider"]["zdr"] = json!(true);
                body["provider"]["data_collection"] = json!("deny");
            }
            if let Some(e) = ctx.config["reasoning_effort"].as_str() {
                body["reasoning"] = if e == "disabled" {
                    json!({"enabled":false})
                } else {
                    json!({"effort":e})
                };
            }
        }
        let provider::Reply {
            text: raw_output,
            tokens_in,
            tokens_out,
            ..
        } = provider::request(ctx, provider, &endpoint, body).await?;

        // Validate JSON schema if `output_mode == "json_schema"`
        let (final_bytes, fname, mime) = if output_mode == "json_schema" {
            let extracted =
                extract_json_from_text(&raw_output).ok_or_else(|| AppError::Permanent {
                    code: "json_extraction_failed".into(),
                    message: "model response did not contain valid JSON".into(),
                })?;
            if let Some(schema) = output_schema {
                let compiled = jsonschema::JSONSchema::compile(schema)
                    .map_err(|e| AppError::Validation(format!("invalid output_schema: {e}")))?;
                if !compiled.is_valid(&extracted) {
                    return Err(AppError::Permanent {
                        code: "schema_validation_failed".into(),
                        message: "AI Prompt JSON failed schema validation".into(),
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
            (
                raw_output.into_bytes(),
                f.to_string(),
                "text/markdown".to_string(),
            )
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
