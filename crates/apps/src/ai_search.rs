use crate::template::render_template;
use async_trait::async_trait;
use auto_core::app_contract::*;
use auto_core::model::{EdgeKind, ResourceClass};
use auto_core::vault::sha256_hex;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

pub struct AiSearchApp;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchSource {
    pub index: usize,
    pub title: String,
    pub url: String,
    pub domain: String,
    pub snippet: String,
    pub published_at: Option<String>,
    pub fetched_at: String,
}

#[async_trait]
impl BoxApp for AiSearchApp {
    fn id(&self) -> &'static str {
        "ai_search"
    }

    fn name(&self) -> &'static str {
        "AI Search"
    }

    fn description(&self) -> &'static str {
        "AI-powered web search usable as entry input or templated from upstream boxes. Streams live search steps & emits deterministic result.json, synthesis.md, and sources.json."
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
                    description: "Optional upstream JSON inputs (e.g. Input Form) for {{inputs...}} query templating".into(),
                },
                PortDef {
                    name: "trigger".into(),
                    kind: EdgeKind::Trigger,
                    required: false,
                    min_edges: 0,
                    max_edges: None,
                    description: "Optional trigger signal (e.g. Timer)".into(),
                },
            ],
            outputs: vec![PortDef {
                name: "out".into(),
                kind: EdgeKind::Data,
                required: false,
                min_edges: 0,
                max_edges: None,
                description: "Structured result.json, cited synthesis.md, and normalized sources.json".into(),
            }],
        }
    }

    fn config_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "provider": { "type": "string", "enum": ["openai", "xai", "anthropic", "perplexity", "exa", "tavily"], "default": "xai" },
                "model": { "type": "string", "default": "grok-4" },
                "api_key_secret": { "type": "string", "default": "XAI_API_KEY", "title": "Vault API Key Secret" },
                "base_url": { "type": "string", "title": "Optional Custom API Base URL" },
                "query_template": { "type": "string", "title": "Search Query (supports {{inputs...}})" },
                "system_prompt": { "type": "string", "title": "System Instructions" },
                "search_depth": { "type": "string", "enum": ["fast", "balanced", "deep"], "default": "balanced" },
                "max_sources": { "type": "integer", "default": 10, "minimum": 1, "maximum": 30 },
                "recency": { "type": "string", "enum": ["any", "day", "week", "month"], "default": "any" },
                "include_domains": { "type": "array", "items": { "type": "string" } },
                "exclude_domains": { "type": "array", "items": { "type": "string" } },
                "output_schema": { "type": "object", "title": "Optional JSON Schema for result.json" },
                "cache_ttl_seconds": { "type": "integer", "default": 0, "title": "Input-Hash Cache TTL (seconds)" },
                "timeout_seconds": { "type": "integer", "default": 120 }
            },
            "required": ["provider", "query_template"]
        })
    }

    fn default_config(&self) -> Value {
        json!({
            "provider": "xai",
            "model": "grok-4",
            "api_key_secret": "XAI_API_KEY",
            "query_template": "Latest developments in {{inputs.query}}",
            "system_prompt": "Return accurate, up-to-date, cited findings.",
            "search_depth": "balanced",
            "max_sources": 8,
            "recency": "any",
            "include_domains": [],
            "exclude_domains": [],
            "cache_ttl_seconds": 0,
            "timeout_seconds": 120
        })
    }

    fn validate_config(&self, raw: &Value) -> Result<Value, AppError> {
        let q = raw
            .get("query_template")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if q.is_empty() {
            return Err(AppError::Validation("ai_search requires a non-empty 'query_template'".into()));
        }
        Ok(raw.clone())
    }

    async fn execute(&self, ctx: &mut ExecutionContext<'_>) -> Result<AppOutput, AppError> {
        let provider = ctx.config.get("provider").and_then(|v| v.as_str()).unwrap_or("xai");
        let model = ctx
            .config
            .get("model")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(match provider {
                "openai" => "gpt-4o",
                "anthropic" => "claude-sonnet-4-20250514",
                "perplexity" => "sonar-pro",
                "exa" => "exa-neural",
                "tavily" => "tavily-search",
                _ => "grok-4",
            });
        let secret_name = ctx
            .config
            .get("api_key_secret")
            .and_then(|v| v.as_str())
            .unwrap_or("XAI_API_KEY");
        let base_url_override = ctx
            .config
            .get("base_url")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty());

        let query_tpl = ctx.config.get("query_template").and_then(|v| v.as_str()).unwrap_or("");
        let sys_tpl = ctx.config.get("system_prompt").and_then(|v| v.as_str()).unwrap_or("");
        let query = render_template(query_tpl, ctx.inputs, ctx.trigger, None).await?;
        let system_prompt = render_template(sys_tpl, ctx.inputs, ctx.trigger, None).await?;

        let max_sources = ctx.config.get("max_sources").and_then(|v| v.as_u64()).unwrap_or(8) as usize;
        let depth = ctx.config.get("search_depth").and_then(|v| v.as_str()).unwrap_or("balanced");
        let recency = ctx.config.get("recency").and_then(|v| v.as_str()).unwrap_or("any");
        let output_schema = ctx.config.get("output_schema").filter(|v| v.is_object() && !v.as_object().unwrap().is_empty());
        let cache_ttl = ctx.config.get("cache_ttl_seconds").and_then(|v| v.as_i64()).unwrap_or(0);
        let timeout_secs = ctx.config.get("timeout_seconds").and_then(|v| v.as_u64()).unwrap_or(120);

        // Input-hash TTL cache check (zero-copy reflink clone on hit!)
        let cache_key = sha256_hex(
            serde_json::to_string(&json!({
                "app": "ai_search",
                "provider": provider,
                "model": model,
                "query": query,
                "system": system_prompt,
                "depth": depth,
                "recency": recency,
                "max_sources": max_sources,
                "schema": output_schema,
            }))
            .unwrap_or_default()
            .as_bytes(),
        );

        if cache_ttl > 0 {
            if let Some(cached_files) = (ctx.cache_lookup)(&cache_key) {
                ctx.stream
                    .emit(StreamChunkKind::Status, "cache hit — zero-copy cloning prior generation")
                    .await;
                let mut cloned = Vec::with_capacity(cached_files.len());
                for (frec, path) in cached_files {
                    let sf = ctx
                        .staging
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
                        })?;
                    cloned.push(sf);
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

        let api_key = ctx.secrets.resolve(secret_name).await?;
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(timeout_secs.clamp(5, 600)))
            .user_agent("AUTO-Engine/0.1")
            .build()
            .map_err(|e| AppError::Permanent {
                code: "http_client".into(),
                message: e.to_string(),
            })?;

        ctx.stream
            .emit(StreamChunkKind::SearchQuery, query.clone())
            .await;

        let mut schema_instruction = system_prompt.clone();
        if let Some(schema) = output_schema {
            schema_instruction.push_str(&format!(
                "\n\nYou MUST include a valid JSON block matching this JSON Schema:\n```json\n{}\n```",
                serde_json::to_string_pretty(schema).unwrap_or_default()
            ));
        }

        let (answer_md, sources, tokens_in, tokens_out, search_calls) = match provider {
            "tavily" => {
                run_tavily(&client, &api_key, base_url_override, &query, depth, max_sources, ctx).await?
            }
            "exa" => {
                run_exa(&client, &api_key, base_url_override, &query, max_sources, ctx).await?
            }
            "perplexity" => {
                run_openai_compat_stream(
                    &client,
                    &api_key,
                    base_url_override.unwrap_or("https://api.perplexity.ai/chat/completions"),
                    model,
                    &schema_instruction,
                    &query,
                    json!({ "return_citations": true }),
                    ctx,
                )
                .await?
            }
            "xai" => {
                run_openai_compat_stream(
                    &client,
                    &api_key,
                    base_url_override.unwrap_or("https://api.x.ai/v1/chat/completions"),
                    model,
                    &schema_instruction,
                    &query,
                    json!({
                        "search_parameters": {
                            "mode": "on",
                            "max_search_results": max_sources,
                            "return_citations": true
                        }
                    }),
                    ctx,
                )
                .await?
            }
            "anthropic" => {
                run_anthropic_search(
                    &client,
                    &api_key,
                    base_url_override.unwrap_or("https://api.anthropic.com/v1/messages"),
                    model,
                    &schema_instruction,
                    &query,
                    max_sources,
                    ctx,
                )
                .await?
            }
            _ => {
                // OpenAI Responses API with native `web_search` tool
                run_openai_responses_search(
                    &client,
                    &api_key,
                    base_url_override.unwrap_or("https://api.openai.com/v1/responses"),
                    model,
                    &schema_instruction,
                    &query,
                    ctx,
                )
                .await?
            }
        };

        // Build structured `result.json` & enforce optional JSON Schema strictly before commit!
        let result_doc = if let Some(schema) = output_schema {
            let extracted = extract_json_from_text(&answer_md).ok_or_else(|| {
                AppError::Permanent {
                    code: "schema_extraction_failed".into(),
                    message: "AI Search output did not contain a valid JSON object matching output_schema".into(),
                }
            })?;
            let compiled = jsonschema::JSONSchema::compile(schema).map_err(|e| {
                AppError::Validation(format!("invalid output_schema: {e}"))
            })?;
            if let Err(errors) = compiled.validate(&extracted) {
                let errs: Vec<String> = errors.take(5).map(|e| e.to_string()).collect();
                return Err(AppError::Permanent {
                    code: "schema_validation_failed".into(),
                    message: format!("AI Search result.json failed schema validation: {}", errs.join("; ")),
                });
            }
            extracted
        } else {
            json!({
                "query": query,
                "provider": provider,
                "model": model,
                "answer": answer_md,
                "source_count": sources.len(),
                "generated_at": chrono::Utc::now().to_rfc3339(),
            })
        };

        let result_bytes = serde_json::to_vec_pretty(&result_doc).map_err(|e| AppError::Permanent {
            code: "json_encode".into(),
            message: e.to_string(),
        })?;
        let sources_bytes = serde_json::to_vec_pretty(&sources).map_err(|e| AppError::Permanent {
            code: "json_encode".into(),
            message: e.to_string(),
        })?;

        let mut synthesis = answer_md.clone();
        if !sources.is_empty() && !synthesis.contains("## Sources") {
            synthesis.push_str("\n\n## Sources\n");
            for s in &sources {
                synthesis.push_str(&format!("[{}] [{}]({})\n", s.index, s.title, s.url));
            }
        }

        let f_result = ctx
            .staging
            .write_bytes("result.json", Some("application/json"), &result_bytes)
            .map_err(|e| AppError::Permanent { code: "staging_write".into(), message: e.to_string() })?;
        let f_synth = ctx
            .staging
            .write_bytes("synthesis.md", Some("text/markdown"), synthesis.as_bytes())
            .map_err(|e| AppError::Permanent { code: "staging_write".into(), message: e.to_string() })?;
        let f_sources = ctx
            .staging
            .write_bytes("sources.json", Some("application/json"), &sources_bytes)
            .map_err(|e| AppError::Permanent { code: "staging_write".into(), message: e.to_string() })?;

        let cost_microusd = ctx
            .core_config
            .estimate_cost_microusd(model, tokens_in, tokens_out, search_calls);

        Ok(AppOutput {
            staged_files: vec![f_result, f_synth, f_sources],
            ai: AiTelemetry {
                tokens_in,
                tokens_out,
                search_calls,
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

pub fn extract_json_from_text(text: &str) -> Option<Value> {
    let trimmed = text.trim();
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        return Some(v);
    }
    // Look for fenced ```json ... ``` block
    if let Some(start) = trimmed.find("```json") {
        let rest = &trimmed[start + 7..];
        if let Some(end) = rest.find("```") {
            if let Ok(v) = serde_json::from_str::<Value>(rest[..end].trim()) {
                return Some(v);
            }
        }
    }
    // Look for first `{` to last `}` or `[` to `]`
    if let (Some(s), Some(e)) = (trimmed.find('{'), trimmed.rfind('}')) {
        if e > s {
            if let Ok(v) = serde_json::from_str::<Value>(&trimmed[s..=e]) {
                return Some(v);
            }
        }
    }
    None
}

fn domain_of(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|s| s.to_string()))
        .unwrap_or_default()
}

fn map_http_status_err(status: reqwest::StatusCode, body: &str, retry_after_ms: Option<u64>) -> AppError {
    let code = status.as_u16();
    let snippet: String = body.chars().take(400).collect();
    if code == 429 || (500..=599).contains(&code) {
        AppError::Transient {
            code: format!("ai_http_{code}"),
            message: format!("AI provider HTTP {code}: {snippet}"),
            retry_after_ms,
        }
    } else {
        AppError::Permanent {
            code: format!("ai_http_{code}"),
            message: format!("AI provider HTTP {code}: {snippet}"),
        }
    }
}

async fn run_tavily(
    client: &reqwest::Client,
    api_key: &str,
    base_url: Option<&str>,
    query: &str,
    depth: &str,
    max_sources: usize,
    ctx: &ExecutionContext<'_>,
) -> Result<(String, Vec<SearchSource>, u64, u64, u64), AppError> {
    let url = base_url.unwrap_or("https://api.tavily.com/search");
    let body = json!({
        "api_key": api_key,
        "query": query,
        "search_depth": if depth == "deep" { "advanced" } else { "basic" },
        "include_answer": true,
        "max_results": max_sources,
    });
    let resp = tokio::select! {
        _ = ctx.cancel.cancelled() => return Err(AppError::Cancelled),
        r = client.post(url).json(&body).send() => r.map_err(|e| AppError::Transient { code: "tavily_net".into(), message: e.to_string(), retry_after_ms: None })?,
    };
    if !resp.status().is_success() {
        let st = resp.status();
        let txt = resp.text().await.unwrap_or_default();
        return Err(map_http_status_err(st, &txt, None));
    }
    let doc: Value = resp.json().await.map_err(|e| AppError::Permanent {
        code: "tavily_parse".into(),
        message: e.to_string(),
    })?;
    let answer = doc.get("answer").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let now = chrono::Utc::now().to_rfc3339();
    let mut sources = Vec::new();
    if let Some(results) = doc.get("results").and_then(|v| v.as_array()) {
        for (i, r) in results.iter().enumerate() {
            let u = r.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
            ctx.stream.emit(StreamChunkKind::SearchUrl, u.clone()).await;
            sources.push(SearchSource {
                index: i + 1,
                title: r.get("title").and_then(|v| v.as_str()).unwrap_or(&u).to_string(),
                domain: domain_of(&u),
                url: u,
                snippet: r.get("content").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                published_at: r.get("published_date").and_then(|v| v.as_str()).map(|s| s.to_string()),
                fetched_at: now.clone(),
            });
        }
    }
    if !answer.is_empty() {
        ctx.stream.emit(StreamChunkKind::TokenDelta, answer.clone()).await;
    }
    Ok((answer, sources, 0, 0, 1))
}

async fn run_exa(
    client: &reqwest::Client,
    api_key: &str,
    base_url: Option<&str>,
    query: &str,
    max_sources: usize,
    ctx: &ExecutionContext<'_>,
) -> Result<(String, Vec<SearchSource>, u64, u64, u64), AppError> {
    let url = base_url.unwrap_or("https://api.exa.ai/search");
    let body = json!({
        "query": query,
        "numResults": max_sources,
        "contents": { "text": { "maxCharacters": 1200 } }
    });
    let resp = tokio::select! {
        _ = ctx.cancel.cancelled() => return Err(AppError::Cancelled),
        r = client.post(url).header("x-api-key", api_key).json(&body).send() => r.map_err(|e| AppError::Transient { code: "exa_net".into(), message: e.to_string(), retry_after_ms: None })?,
    };
    if !resp.status().is_success() {
        let st = resp.status();
        let txt = resp.text().await.unwrap_or_default();
        return Err(map_http_status_err(st, &txt, None));
    }
    let doc: Value = resp.json().await.map_err(|e| AppError::Permanent {
        code: "exa_parse".into(),
        message: e.to_string(),
    })?;
    let now = chrono::Utc::now().to_rfc3339();
    let mut sources = Vec::new();
    let mut md = format!("# Search Results: {query}\n\n");
    if let Some(results) = doc.get("results").and_then(|v| v.as_array()) {
        for (i, r) in results.iter().enumerate() {
            let u = r.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let title = r.get("title").and_then(|v| v.as_str()).unwrap_or(&u).to_string();
            let snippet = r.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
            ctx.stream.emit(StreamChunkKind::SearchUrl, u.clone()).await;
            md.push_str(&format!("### [{}] {}\n{}\n\n", i + 1, title, snippet));
            sources.push(SearchSource {
                index: i + 1,
                title,
                domain: domain_of(&u),
                url: u,
                snippet,
                published_at: r.get("publishedDate").and_then(|v| v.as_str()).map(|s| s.to_string()),
                fetched_at: now.clone(),
            });
        }
    }
    ctx.stream.emit(StreamChunkKind::TokenDelta, md.clone()).await;
    Ok((md, sources, 0, 0, 1))
}

#[allow(clippy::too_many_arguments)]
async fn run_openai_compat_stream(
    client: &reqwest::Client,
    api_key: &str,
    endpoint: &str,
    model: &str,
    system_prompt: &str,
    user_query: &str,
    extra_fields: Value,
    ctx: &ExecutionContext<'_>,
) -> Result<(String, Vec<SearchSource>, u64, u64, u64), AppError> {
    let mut body = json!({
        "model": model,
        "stream": true,
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": user_query }
        ]
    });
    if let (Some(bm), Some(em)) = (body.as_object_mut(), extra_fields.as_object()) {
        for (k, v) in em {
            bm.insert(k.clone(), v.clone());
        }
    }

    let resp = tokio::select! {
        _ = ctx.cancel.cancelled() => return Err(AppError::Cancelled),
        r = client.post(endpoint).bearer_auth(api_key).json(&body).send() => r.map_err(|e| AppError::Transient { code: "ai_net".into(), message: e.to_string(), retry_after_ms: None })?,
    };
    if !resp.status().is_success() {
        let st = resp.status();
        let ra = resp.headers().get(reqwest::header::RETRY_AFTER).and_then(|v| v.to_str().ok()).and_then(|s| s.parse::<u64>().ok()).map(|s| s * 1000);
        let txt = resp.text().await.unwrap_or_default();
        return Err(map_http_status_err(st, &txt, ra));
    }

    let ct = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    let mut full_text = String::new();
    let mut citation_urls: Vec<String> = Vec::new();
    let mut tokens_in = 0u64;
    let mut tokens_out = 0u64;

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
                            full_text.push_str(delta);
                            ctx.stream.emit(StreamChunkKind::TokenDelta, delta).await;
                        }
                        if let Some(cits) = ev.get("citations").and_then(|v| v.as_array()) {
                            for c in cits {
                                if let Some(u) = c.as_str() {
                                    if !citation_urls.contains(&u.to_string()) {
                                        citation_urls.push(u.to_string());
                                        ctx.stream.emit(StreamChunkKind::SearchUrl, u).await;
                                    }
                                }
                            }
                        }
                        if let Some(u) = ev.get("usage") {
                            tokens_in = u.get("prompt_tokens").and_then(|v| v.as_u64()).unwrap_or(tokens_in);
                            tokens_out = u.get("completion_tokens").and_then(|v| v.as_u64()).unwrap_or(tokens_out);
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
            full_text.push_str(txt);
            ctx.stream.emit(StreamChunkKind::TokenDelta, txt).await;
        }
        if let Some(cits) = doc.get("citations").and_then(|v| v.as_array()) {
            for c in cits {
                if let Some(u) = c.as_str() {
                    citation_urls.push(u.to_string());
                    ctx.stream.emit(StreamChunkKind::SearchUrl, u).await;
                }
            }
        }
        if let Some(u) = doc.get("usage") {
            tokens_in = u.get("prompt_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
            tokens_out = u.get("completion_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
        }
    }

    let now = chrono::Utc::now().to_rfc3339();
    let sources = citation_urls
        .into_iter()
        .enumerate()
        .map(|(i, u)| SearchSource {
            index: i + 1,
            title: domain_of(&u),
            domain: domain_of(&u),
            url: u,
            snippet: String::new(),
            published_at: None,
            fetched_at: now.clone(),
        })
        .collect();

    Ok((full_text, sources, tokens_in, tokens_out, 1))
}

#[allow(clippy::too_many_arguments)]
async fn run_openai_responses_search(
    client: &reqwest::Client,
    api_key: &str,
    endpoint: &str,
    model: &str,
    system_prompt: &str,
    user_query: &str,
    ctx: &ExecutionContext<'_>,
) -> Result<(String, Vec<SearchSource>, u64, u64, u64), AppError> {
    let body = json!({
        "model": model,
        "instructions": system_prompt,
        "input": user_query,
        "tools": [{ "type": "web_search_preview" }],
    });
    let resp = tokio::select! {
        _ = ctx.cancel.cancelled() => return Err(AppError::Cancelled),
        r = client.post(endpoint).bearer_auth(api_key).json(&body).send() => r.map_err(|e| AppError::Transient { code: "openai_net".into(), message: e.to_string(), retry_after_ms: None })?,
    };
    if !resp.status().is_success() {
        let st = resp.status();
        let txt = resp.text().await.unwrap_or_default();
        return Err(map_http_status_err(st, &txt, None));
    }
    let doc: Value = resp.json().await.map_err(|e| AppError::Permanent {
        code: "openai_parse".into(),
        message: e.to_string(),
    })?;

    let mut answer = doc
        .get("output_text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let now = chrono::Utc::now().to_rfc3339();
    let mut sources = Vec::new();
    let mut search_calls = 0u64;

    if let Some(outputs) = doc.get("output").and_then(|v| v.as_array()) {
        for item in outputs {
            if item.get("type").and_then(|v| v.as_str()) == Some("web_search_call") {
                search_calls += 1;
            }
            if let Some(content) = item.get("content").and_then(|v| v.as_array()) {
                for c in content {
                    if answer.is_empty() {
                        if let Some(t) = c.get("text").and_then(|v| v.as_str()) {
                            answer.push_str(t);
                        }
                    }
                    if let Some(anns) = c.get("annotations").and_then(|v| v.as_array()) {
                        for a in anns {
                            if let Some(u) = a.get("url").and_then(|v| v.as_str()) {
                                ctx.stream.emit(StreamChunkKind::SearchUrl, u).await;
                                sources.push(SearchSource {
                                    index: sources.len() + 1,
                                    title: a.get("title").and_then(|v| v.as_str()).unwrap_or(u).to_string(),
                                    domain: domain_of(u),
                                    url: u.to_string(),
                                    snippet: String::new(),
                                    published_at: None,
                                    fetched_at: now.clone(),
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    ctx.stream.emit(StreamChunkKind::TokenDelta, answer.clone()).await;
    let tokens_in = doc.pointer("/usage/input_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
    let tokens_out = doc.pointer("/usage/output_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
    Ok((answer, sources, tokens_in, tokens_out, search_calls.max(1)))
}

#[allow(clippy::too_many_arguments)]
async fn run_anthropic_search(
    client: &reqwest::Client,
    api_key: &str,
    endpoint: &str,
    model: &str,
    system_prompt: &str,
    user_query: &str,
    max_sources: usize,
    ctx: &ExecutionContext<'_>,
) -> Result<(String, Vec<SearchSource>, u64, u64, u64), AppError> {
    let body = json!({
        "model": model,
        "max_tokens": 4096,
        "system": system_prompt,
        "messages": [{ "role": "user", "content": user_query }],
        "tools": [{
            "type": "web_search_20250305",
            "name": "web_search",
            "max_uses": max_sources.min(10)
        }]
    });
    let resp = tokio::select! {
        _ = ctx.cancel.cancelled() => return Err(AppError::Cancelled),
        r = client.post(endpoint)
            .header("x-api-key", api_key)
            .header("anthropic-version", "2023-06-01")
            .json(&body)
            .send() => r.map_err(|e| AppError::Transient { code: "anthropic_net".into(), message: e.to_string(), retry_after_ms: None })?,
    };
    if !resp.status().is_success() {
        let st = resp.status();
        let txt = resp.text().await.unwrap_or_default();
        return Err(map_http_status_err(st, &txt, None));
    }
    let doc: Value = resp.json().await.map_err(|e| AppError::Permanent {
        code: "anthropic_parse".into(),
        message: e.to_string(),
    })?;

    let mut answer = String::new();
    let mut sources = Vec::new();
    let now = chrono::Utc::now().to_rfc3339();
    if let Some(content) = doc.get("content").and_then(|v| v.as_array()) {
        for block in content {
            if block.get("type").and_then(|v| v.as_str()) == Some("text") {
                if let Some(t) = block.get("text").and_then(|v| v.as_str()) {
                    answer.push_str(t);
                }
                if let Some(cits) = block.get("citations").and_then(|v| v.as_array()) {
                    for c in cits {
                        if let Some(u) = c.get("url").and_then(|v| v.as_str()) {
                            ctx.stream.emit(StreamChunkKind::SearchUrl, u).await;
                            sources.push(SearchSource {
                                index: sources.len() + 1,
                                title: c.get("title").and_then(|v| v.as_str()).unwrap_or(u).to_string(),
                                domain: domain_of(u),
                                url: u.to_string(),
                                snippet: c.get("cited_text").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                published_at: None,
                                fetched_at: now.clone(),
                            });
                        }
                    }
                }
            }
        }
    }
    ctx.stream.emit(StreamChunkKind::TokenDelta, answer.clone()).await;
    let tokens_in = doc.pointer("/usage/input_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
    let tokens_out = doc.pointer("/usage/output_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
    Ok((answer, sources, tokens_in, tokens_out, 1))
}
