use crate::{ai_search::SearchSource, ssrf};
use auto_core::app_contract::*;
use serde_json::Value;

fn invalid() -> AppError {
    AppError::Permanent {
        code: "ai_response".into(),
        message: "Invalid or unsuccessful provider response".into(),
    }
}
fn interrupted() -> AppError {
    AppError::Transient {
        code: "ai_interrupted".into(),
        message: "Provider request timed out or stream interrupted".into(),
        retry_after_ms: None,
    }
}

pub fn validate(app: &dyn BoxApp, raw: &Value) -> Result<Value, AppError> {
    let schema = app.config_schema();
    if !jsonschema::JSONSchema::compile(&schema)
        .unwrap()
        .is_valid(raw)
    {
        return Err(AppError::Validation(
            "Invalid provider configuration".into(),
        ));
    }
    if raw["output_mode"] == "json_schema" && !raw["output_schema"].is_object() {
        return Err(AppError::Validation(
            "JSON mode requires output_schema".into(),
        ));
    }
    if let Some(schema) = raw.get("output_schema") {
        // Never let provider output validation initiate network or file reads.
        fn local(v: &Value) -> bool {
            match v {
                Value::Object(m) => m.iter().all(|(k, v)| match k.as_str() {
                    "$ref" => v.as_str().is_some_and(|s| s.starts_with('#')),
                    _ => local(v),
                }),
                Value::Array(a) => a.iter().all(local),
                _ => true,
            }
        }
        if !local(schema) || jsonschema::JSONSchema::compile(schema).is_err() {
            return Err(AppError::Validation(
                "Invalid or external output_schema".into(),
            ));
        }
    }
    Ok(raw.clone())
}

pub fn cache_key(ctx: &ExecutionContext<'_>, app: &str, resolved: &[&str]) -> String {
    let inputs: Vec<_> = ctx
        .inputs
        .iter()
        .map(|i| {
            (
                &i.edge_alias,
                &i.file.display_name,
                &i.file.media_type,
                &i.file.sha256,
            )
        })
        .collect();
    auto_core::vault::sha256_hex(
        &serde_json::to_vec(&(
            "provider-v2",
            app,
            ctx.project_id,
            ctx.box_id,
            ctx.config,
            resolved,
            inputs,
        ))
        .unwrap(),
    )
}

pub async fn cached(
    ctx: &mut ExecutionContext<'_>,
    key: &str,
    count: usize,
) -> Result<Option<AppOutput>, AppError> {
    let Some(files) = (ctx.cache_lookup)(key) else {
        return Ok(None);
    };
    if files.len() != count
        || files.iter().any(|(f, p)| {
            !p.symlink_metadata()
                .is_ok_and(|m| m.is_file() && m.len() == f.byte_size as u64)
        })
    {
        return Ok(None);
    }
    let mut output = AppOutput::empty();
    for (file, path) in files {
        output.staged_files.push(
            ctx.staging
                .clone_existing_file(
                    &path,
                    &file.display_name,
                    Some(&file.media_type),
                    Some(&file.sha256),
                    file.meta_json,
                )
                .map_err(|_| AppError::Permanent {
                    code: "cache_clone".into(),
                    message: "Cannot clone cached output".into(),
                })?,
        );
    }
    output.ai.cache_hit = true;
    ctx.stream.emit(StreamChunkKind::Status, "cache hit").await;
    Ok(Some(output))
}

#[derive(Default)]
pub struct Reply {
    pub text: String,
    pub sources: Vec<SearchSource>,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub calls: u64,
    tool_input: String,
    finished: bool,
}

fn matches_domain(domains: &Value, host: &str) -> bool {
    domains
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .any(|d| {
            let d = d.trim_start_matches("*.").to_lowercase();
            host == d || host.ends_with(&format!(".{d}"))
        })
}

impl Reply {
    async fn source(&mut self, ctx: &ExecutionContext<'_>, v: &Value) {
        let Some(raw) = v.as_str().or_else(|| v["url"].as_str()) else {
            return;
        };
        let Ok(url) = url::Url::parse(raw) else {
            return;
        };
        let Some(domain) = url.host_str() else { return };
        let cfg = ctx.config;
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
            || matches_domain(&cfg["exclude_domains"], domain)
            || (cfg["include_domains"]
                .as_array()
                .is_some_and(|a| !a.is_empty())
                && !matches_domain(&cfg["include_domains"], domain))
        {
            return;
        }
        let snippet = ["snippet", "cited_text", "content", "text"]
            .iter()
            .find_map(|k| v[*k].as_str())
            .unwrap_or("");
        if let Some(s) = self.sources.iter_mut().find(|s| s.url == raw) {
            if let Some(t) = v["title"].as_str() {
                s.title = t.into()
            }
            if !snippet.is_empty() {
                s.snippet = snippet.into()
            }
            return;
        }
        if self.sources.len() >= cfg["max_sources"].as_u64().unwrap_or(10) as usize {
            return;
        }
        self.sources.push(SearchSource {
            index: self.sources.len() + 1,
            url: raw.into(),
            domain: domain.into(),
            title: v["title"].as_str().unwrap_or(domain).into(),
            snippet: snippet.into(),
            published_at: ["published_date", "publishedDate", "date"]
                .iter()
                .find_map(|k| v[*k].as_str())
                .map(str::to_owned),
            fetched_at: chrono::Utc::now().to_rfc3339(),
        });
        ctx.stream
            .emit(StreamChunkKind::SearchUrl, ctx.redactor.redact(raw))
            .await;
    }

    async fn event(&mut self, ctx: &ExecutionContext<'_>, ev: &Value) -> Result<(), AppError> {
        if ctx.config["provider"] == "openrouter"
            && (ev["model"] != ctx.config["model"] || ev["choices"][0]["finish_reason"] != "stop")
        {
            return Err(invalid());
        }
        let kind = ev["type"].as_str().unwrap_or("");
        let doc = ev
            .get("response")
            .or_else(|| ev.get("message"))
            .unwrap_or(ev);
        if ev["error"]["type"] == "overloaded_error" || ev["error"]["type"] == "rate_limit_error" {
            return Err(interrupted());
        }
        if !ev["error"].is_null()
            || matches!(kind, "error" | "response.failed" | "response.incomplete")
            || matches!(doc["status"].as_str(), Some("failed" | "incomplete"))
            || matches!(
                ev["choices"][0]["finish_reason"].as_str(),
                Some("length" | "content_filter")
            )
            || ev["delta"]["stop_reason"] == "max_tokens"
            || doc["stop_reason"] == "max_tokens"
            || ev["content_block"]["content"]["type"] == "web_search_tool_result_error"
        {
            return Err(invalid());
        }
        let usage = &doc["usage"];
        self.tokens_in = usage["input_tokens"]
            .as_u64()
            .or_else(|| usage["prompt_tokens"].as_u64())
            .unwrap_or(self.tokens_in);
        self.tokens_out = usage["output_tokens"]
            .as_u64()
            .or_else(|| usage["completion_tokens"].as_u64())
            .unwrap_or(self.tokens_out);
        self.calls = usage["server_tool_use"]["web_search_requests"]
            .as_u64()
            .unwrap_or(self.calls);
        let mut fallback = String::new();
        let mut refs = vec![
            &ev["annotation"],
            &ev["delta"]["citation"],
            &ev["content_block"],
        ];
        for list in [
            &ev["results"],
            &ev["search_results"],
            &ev["citations"],
            &ev["content_block"]["content"],
            &ev["choices"][0]["message"]["annotations"],
        ] {
            refs.extend(list.as_array().into_iter().flatten());
        }
        let mut calls = 0;
        for item in doc["output"]
            .as_array()
            .into_iter()
            .flatten()
            .chain(ev.get("item"))
            .chain(std::iter::once(doc))
        {
            if item["type"] == "web_search_call" {
                calls += 1;
                if let Some(q) = item["action"]["query"].as_str() {
                    ctx.stream
                        .emit(StreamChunkKind::SearchQuery, ctx.redactor.redact(q))
                        .await
                }
                refs.extend(item["action"]["sources"].as_array().into_iter().flatten());
            }
            if let Some(q) = item["input"]["query"].as_str() {
                ctx.stream
                    .emit(StreamChunkKind::SearchQuery, ctx.redactor.redact(q))
                    .await;
            }
            for block in item["content"].as_array().into_iter().flatten() {
                if let Some(t) = block["text"].as_str() {
                    fallback.push_str(t)
                }
                for field in ["annotations", "citations", "content"] {
                    refs.extend(block[field].as_array().into_iter().flatten());
                }
            }
        }
        self.calls = self.calls.max(calls);
        for r in refs {
            self.source(ctx, r.get("url_citation").unwrap_or(r)).await
        }
        if let Some(fragment) = ev["delta"]["partial_json"].as_str() {
            self.tool_input.push_str(fragment)
        }
        if kind == "content_block_stop" && !self.tool_input.is_empty() {
            if let Ok(v) = serde_json::from_str::<Value>(&self.tool_input) {
                if let Some(q) = v["query"].as_str() {
                    ctx.stream
                        .emit(StreamChunkKind::SearchQuery, ctx.redactor.redact(q))
                        .await
                }
            }
            self.tool_input.clear();
        }
        let delta = match kind {
            "response.output_text.delta" => ev["delta"].as_str(),
            "content_block_delta" => ev["delta"]["text"].as_str(),
            "content_block_start" => ev["content_block"]["text"].as_str(),
            _ => ev["choices"][0]["delta"]["content"].as_str(),
        };
        let text = delta.or_else(|| {
            if self.text.is_empty() {
                ev["choices"][0]["message"]["content"]
                    .as_str()
                    .or_else(|| doc["output_text"].as_str())
                    .or_else(|| ev["answer"].as_str())
                    .or(Some(&fallback))
            } else {
                None
            }
        });
        if let Some(t) = text.filter(|t| !t.is_empty()) {
            self.text.push_str(t);
            ctx.stream
                .emit(StreamChunkKind::TokenDelta, ctx.redactor.redact(t))
                .await;
        }
        self.finished |= matches!(kind, "response.completed" | "message_stop");
        Ok(())
    }
}

pub async fn request(
    ctx: &ExecutionContext<'_>,
    provider: &str,
    endpoint: &str,
    body: Value,
) -> Result<Reply, AppError> {
    request_with_key(
        ctx,
        provider,
        endpoint,
        body,
        ctx.config["api_key_secret"].as_str(),
    )
    .await
}

pub async fn request_with_key(
    ctx: &ExecutionContext<'_>,
    provider: &str,
    endpoint: &str,
    body: Value,
    secret: Option<&str>,
) -> Result<Reply, AppError> {
    if matches!(auto_core::assistant_mode::mode(), "off" | "local") {
        return Err(AppError::Validation(
            "Online assistance is turned off for this session.".into(),
        ));
    }
    let url = ssrf::validate_url_static(endpoint, ctx.http_allowlist)?;
    let total = ctx.config["timeout_seconds"]
        .as_u64()
        .unwrap_or(120)
        .clamp(1, 600)
        * 1000;
    let client = ssrf::client_for(&url, ctx.http_allowlist, 10000, total, 0)?;
    let default = format!("{}_API_KEY", provider.to_uppercase());
    let name = secret.unwrap_or(if provider == "openai_compatible" {
        ""
    } else {
        &default
    });
    let mut req = client.post(url).json(&body);
    if !name.is_empty() || provider != "openai_compatible" {
        let key = if name == "OPENROUTER_API_KEY" {
            if provider != "openrouter"
                || endpoint != "https://openrouter.ai/api/v1/chat/completions"
            {
                return Err(AppError::Validation(
                    "Choose the OpenRouter connection.".into(),
                ));
            }
            match auto_core::assistant_mode::temporary_key() {
                Some(t) => t,
                None => ctx.secrets.resolve(name).await?,
            }
        } else {
            ctx.secrets.resolve(name).await?
        };
        ctx.redactor.register(name, &key);
        req = match provider {
            "anthropic" => req
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01"),
            "exa" => req.header("x-api-key", key),
            _ => req.bearer_auth(key),
        }
    }
    tokio::select! {
        biased;
        _=ctx.cancel.cancelled()=>Err(AppError::Cancelled),
        result=receive(ctx,req)=>result,
    }
}

async fn receive(
    ctx: &ExecutionContext<'_>,
    req: reqwest::RequestBuilder,
) -> Result<Reply, AppError> {
    ctx.before_dispatch(Some("provider")).await?;
    let mut resp = req.send().await.map_err(|e| {
        if e.is_builder() || e.is_redirect() || format!("{e:?}").contains("SSRF guard") {
            invalid()
        } else {
            interrupted()
        }
    })?;
    let status = resp.status();
    if !status.is_success() {
        let code = format!("ai_http_{}", status.as_u16());
        let message = format!("Provider HTTP {status}");
        return Err(if status.is_server_error() || status.as_u16() == 429 {
            AppError::Transient {
                code,
                message,
                retry_after_ms: ssrf::retry_after(resp.headers()),
            }
        } else {
            AppError::Permanent { code, message }
        });
    }
    let sse = resp
        .headers()
        .get("content-type")
        .and_then(|h| h.to_str().ok())
        .is_some_and(|s| s.starts_with("text/event-stream"));
    let mut reply = Reply::default();
    let mut pending = Vec::new();
    let mut data = Vec::new();
    let mut bytes = 0;
    // Buffer raw bytes until complete lines; transport chunks may split UTF-8.
    loop {
        let chunk = resp.chunk().await.map_err(|_| interrupted())?;
        let eof = chunk.is_none();
        let chunk = chunk.as_deref().unwrap_or(b"\n\n");
        bytes += chunk.len();
        if bytes > 32 * 1024 * 1024 {
            return Err(invalid());
        }
        if !sse {
            pending.extend_from_slice(chunk);
            if eof {
                reply
                    .event(
                        ctx,
                        &crate::ai_search::strict_json(&pending).ok_or_else(invalid)?,
                    )
                    .await?;
                break;
            }
            continue;
        }
        for part in chunk.split_inclusive(|&b| b == b'\n') {
            pending.extend_from_slice(part);
            if !part.ends_with(b"\n") {
                continue;
            }
            let line = pending.trim_ascii_end();
            if let Some(field) = line.strip_prefix(b"data:") {
                if !data.is_empty() {
                    data.push(b'\n')
                }
                data.extend_from_slice(field.trim_ascii_start());
            } else if line.is_empty() && !data.is_empty() {
                if data == b"[DONE]" {
                    reply.finished = true;
                    break;
                }
                reply
                    .event(
                        ctx,
                        &crate::ai_search::strict_json(&data).ok_or_else(invalid)?,
                    )
                    .await?;
                data.clear();
                if reply.finished {
                    break;
                }
            }
            pending.clear();
        }
        if reply.finished {
            break;
        }
        if eof {
            return Err(interrupted());
        }
    }
    if reply.text.is_empty() && !matches!(ctx.config["provider"].as_str(), Some("exa" | "tavily")) {
        return Err(invalid());
    }
    Ok(reply)
}
