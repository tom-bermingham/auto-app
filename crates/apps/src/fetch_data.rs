use crate::ssrf::{client_for, retry_after, validate_url_static};
use crate::template::render_template;
use async_trait::async_trait;
use auto_core::app_contract::*;
use auto_core::model::{EdgeKind, ResourceClass};
use futures::StreamExt;
use serde_json::{json, Value};
use std::time::Duration;

pub struct FetchDataApp;

#[async_trait]
impl BoxApp for FetchDataApp {
    fn id(&self) -> &'static str {
        "fetch_data"
    }

    fn name(&self) -> &'static str {
        "Fetch Data"
    }

    fn description(&self) -> &'static str {
        "Streaming HTTP client with IP-pinned SSRF guard, vaulted credentials, declarative pagination, and strict deadlines."
    }

    fn resource_class(&self) -> ResourceClass {
        ResourceClass::Io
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
                    description: "Optional upstream JSON inputs for {{inputs...}} templating"
                        .into(),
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
                description: "Streamed HTTP response file(s)".into(),
            }],
        }
    }

    fn config_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "url": { "type": "string", "title": "URL (supports {{inputs...}})" },
                "method": { "type": "string", "enum": ["GET", "POST", "PUT", "PATCH", "DELETE"], "default": "GET" },
                "headers": {
                    "type": "array",
                    "title": "Headers (supports {{secret.NAME}})",
                    "items": {
                        "type": "object",
                        "properties": {
                            "name": { "type": "string" },
                            "value": { "type": "string" }
                        }
                    }
                },
                "body": { "type": "string", "title": "Request Body" },
                "output_filename": { "type": "string", "default": "response.json" },
                "connect_timeout_ms": { "type": "integer", "default": 10000 },
                "ttfb_timeout_ms": { "type": "integer", "default": 30000 },
                "idle_timeout_ms": { "type": "integer", "default": 30000 },
                "total_timeout_ms": { "type": "integer", "default": 120000 },
                "max_bytes": { "type": "integer", "default": 268435456 },
                "max_redirects": { "type": "integer", "default": 5 },
                "allow_status_codes":{"type":"array","items":{"type":"integer","minimum":100,"maximum":599}},
                "pagination": {
                    "type": "object",
                    "properties": {
                        "mode": { "type": "string", "enum": ["none", "next_link_header", "json_cursor"], "default": "none" },
                        "cursor_path": { "type": "string" },
                        "cursor_param": { "type": "string", "default": "cursor" },
                        "max_pages": { "type": "integer", "default": 10 }
                    }
                },
                "billable": { "type": "boolean", "default": false }
            },
            "anyOf":[{"required":["url"]},{"required":["url_template"]}]
        })
    }

    fn default_config(&self) -> Value {
        json!({
            "url": "https://api.github.com/zen",
            "method": "GET",
            "headers": [],
            "body": "",
            "output_filename": "response.json",
            "connect_timeout_ms": 10000,
            "ttfb_timeout_ms": 30000,
            "idle_timeout_ms": 30000,
            "total_timeout_ms": 120000,
            "max_bytes": 268435456,
            "max_redirects": 5,
            "pagination": { "mode": "none", "max_pages": 10 },
            "retry_mutating": false
        })
    }

    fn validate_config(&self, raw: &Value) -> Result<Value, AppError> {
        let url = raw
            .get("url_template")
            .or_else(|| raw.get("url"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if url.is_empty() {
            return Err(AppError::Validation(
                "fetch_data requires a non-empty 'url'".into(),
            ));
        }
        if !matches!(
            raw["method"]
                .as_str()
                .unwrap_or("GET")
                .to_ascii_uppercase()
                .as_str(),
            "GET" | "POST" | "PUT" | "DELETE" | "PATCH"
        ) {
            return Err(AppError::Validation("Unsupported HTTP method".into()));
        }
        Ok(raw.clone())
    }

    fn retry_policy(&self, cfg: &Value, err: &AppError) -> RetryDecision {
        let safe = cfg["method"]
            .as_str()
            .unwrap_or("GET")
            .eq_ignore_ascii_case("GET")
            || cfg["retry_mutating"] == true;
        match err {
            AppError::Transient { retry_after_ms, .. } if safe => {
                RetryDecision::RetryAfterMs(retry_after_ms.unwrap_or(1000).min(60000))
            }
            AppError::Transient { .. } | AppError::Uncertain { .. } => {
                RetryDecision::UncertainOutcome
            }
            _ => RetryDecision::NoRetry,
        }
    }

    async fn execute(&self, ctx: &mut ExecutionContext<'_>) -> Result<AppOutput, AppError> {
        self.validate_config(ctx.config)?;
        if ctx.config["url"] == "fixture:readings" {
            let data = ctx.config["responses"]
                .as_array()
                .filter(|a| !a.is_empty())
                .ok_or_else(|| AppError::Validation("Empty fixture".into()))?;
            let index = ctx
                .trigger
                .payload
                .as_ref()
                .and_then(|v| v["index"].as_u64())
                .unwrap_or(0) as usize;
            let mut out = AppOutput::empty();
            out.staged_files.push(
                ctx.staging
                    .write_bytes(
                        "readings.json",
                        Some("application/json"),
                        data[index % data.len()].to_string().as_bytes(),
                    )
                    .map_err(|e| AppError::Validation(e.to_string()))?,
            );
            return Ok(out);
        }
        let url_tpl = ctx
            .config
            .get("url_template")
            .or_else(|| ctx.config.get("url"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let method_str = ctx
            .config
            .get("method")
            .and_then(|v| v.as_str())
            .unwrap_or("GET")
            .to_ascii_uppercase();
        let method = reqwest::Method::from_bytes(method_str.as_bytes())
            .map_err(|_| AppError::Validation(format!("invalid HTTP method '{method_str}'")))?;
        let is_mutating = !matches!(method, reqwest::Method::GET | reqwest::Method::HEAD);
        let retry_mutating = ctx
            .config
            .get("retry_mutating")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let connect_ms = ctx
            .config
            .get("connect_timeout_ms")
            .and_then(|v| v.as_u64())
            .unwrap_or(10_000);
        let ttfb_ms = ctx
            .config
            .get("ttfb_timeout_ms")
            .and_then(|v| v.as_u64())
            .unwrap_or(30_000);
        let idle_ms = ctx
            .config
            .get("idle_timeout_ms")
            .and_then(|v| v.as_u64())
            .unwrap_or(30_000);
        let total_ms = ctx
            .config
            .get("total_timeout_ms")
            .and_then(|v| v.as_u64())
            .unwrap_or(120_000);
        let max_bytes = ctx
            .config
            .get("max_bytes")
            .and_then(|v| v.as_u64())
            .unwrap_or(256 * 1024 * 1024);
        let max_redirects = ctx
            .config
            .get("max_redirects")
            .and_then(|v| v.as_u64())
            .unwrap_or(5) as usize;
        let out_name = ctx
            .config
            .get("output_filename")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("response.json");

        let rendered_url = render_template(url_tpl, ctx.inputs, ctx.trigger, None).await?;
        let origin = validate_url_static(&rendered_url, ctx.http_allowlist)?;

        // Render headers
        let mut headers = Vec::new();
        if let Some(arr) = ctx.config.get("headers").and_then(|v| v.as_array()) {
            for h in arr {
                let k = h.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
                let v_tpl = h.get("value").and_then(|v| v.as_str()).unwrap_or("");
                if !k.is_empty() {
                    if v_tpl.contains("secret.") && url_tpl.contains("{{") {
                        let fixed = url_tpl.split("{{").next().unwrap_or("");
                        if !fixed
                            .split_once("://")
                            .is_some_and(|(_, rest)| rest.contains(['/', '?', '#']))
                            || validate_url_static(fixed, ctx.http_allowlist)?.origin()
                                != origin.origin()
                        {
                            return Err(AppError::Validation(
                                "Vault headers require a fixed destination origin".into(),
                            ));
                        }
                    }
                    if matches!(
                        k.to_ascii_lowercase().as_str(),
                        "host"
                            | "content-length"
                            | "transfer-encoding"
                            | "proxy-authorization"
                            | "connection"
                    ) {
                        return Err(AppError::Validation("Reserved request header".into()));
                    }
                    let v =
                        render_template(v_tpl, ctx.inputs, ctx.trigger, Some(ctx.secrets.as_ref()))
                            .await?;
                    headers.push((k.to_string(), v));
                }
            }
        }

        let body_tpl = ctx
            .config
            .get("body_template")
            .or_else(|| ctx.config.get("body"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let rendered_body = if body_tpl.is_empty() {
            None
        } else {
            Some(render_template(body_tpl, ctx.inputs, ctx.trigger, None).await?)
        };

        let pag = ctx.config.get("pagination");
        let pag_mode = pag
            .and_then(|p| p.get("mode"))
            .and_then(|v| v.as_str())
            .unwrap_or("none");
        let max_pages = pag
            .and_then(|p| p.get("max_pages"))
            .and_then(|v| v.as_u64())
            .unwrap_or(10)
            .clamp(1, 100) as usize;
        let cursor_path = pag
            .and_then(|p| p.get("cursor_path"))
            .and_then(|v| v.as_str())
            .unwrap_or("next_cursor");
        let cursor_param = pag
            .and_then(|p| p.get("cursor_param"))
            .and_then(|v| v.as_str())
            .unwrap_or("cursor");

        let unsafe_retry = is_mutating && !retry_mutating;
        let client = client_for(
            &origin,
            ctx.http_allowlist,
            connect_ms,
            total_ms,
            if is_mutating || ctx.config["billable"] == true {
                0
            } else {
                max_redirects
            },
        )?;
        let network_error = |code: &str, msg: &str| {
            if unsafe_retry {
                AppError::Uncertain {
                    code: code.into(),
                    message: msg.into(),
                }
            } else {
                AppError::Transient {
                    code: code.into(),
                    message: msg.into(),
                    retry_after_ms: None,
                }
            }
        };
        let deadline =
            tokio::time::Instant::now() + Duration::from_millis(total_ms.min(86_400_000));
        let mut remaining = max_bytes;

        let mut next_url = Some(rendered_url);
        let mut page = 0usize;
        let mut staged_files = Vec::new();

        while let Some(current_url) = next_url.take() {
            page += 1;
            if page > max_pages {
                break;
            }
            if ctx.cancel.is_cancelled() {
                return Err(AppError::Cancelled);
            }
            if validate_url_static(&current_url, ctx.http_allowlist)?.origin() != origin.origin() {
                return Err(AppError::Validation(
                    "Cross-origin pagination refused".into(),
                ));
            }

            ctx.stream
                .emit(StreamChunkKind::LogLine, format!("{method} (page {page})"))
                .await;

            let mut req_builder = client.request(method.clone(), &current_url);
            for (k, v) in &headers {
                req_builder = req_builder.header(k.as_str(), v.as_str());
            }
            if let Some(ref b) = rendered_body {
                req_builder = req_builder.body(b.clone());
            }

            ctx.before_dispatch(if is_mutating {
                Some("http_mutation")
            } else if ctx.config["billable"] == true {
                Some("billable_read")
            } else {
                None
            })
            .await?;
            let resp_res = tokio::select! {
                _ = ctx.cancel.cancelled() => return Err(AppError::Cancelled),
                _ = tokio::time::sleep_until(deadline)=>return Err(network_error("http_timeout","Total timeout exceeded")),
                r = tokio::time::timeout(Duration::from_millis(ttfb_ms), req_builder.send()) => r,
            };

            let resp = match resp_res {
                Ok(Ok(r)) => r,
                Ok(Err(e)) => {
                    if e.is_builder() || e.is_redirect() || format!("{e:?}").contains("SSRF guard")
                    {
                        return Err(AppError::Validation(
                            "Invalid HTTP request or blocked destination".into(),
                        ));
                    }
                    return Err(network_error("http_network_error", "HTTP request failed"));
                }
                Err(_) => {
                    if is_mutating && !retry_mutating {
                        return Err(AppError::Uncertain {
                            code: "http_ttfb_timeout".into(),
                            message: format!("TTFB timeout after {ttfb_ms}ms"),
                        });
                    }
                    return Err(AppError::Transient {
                        code: "http_ttfb_timeout".into(),
                        message: format!("TTFB timeout after {ttfb_ms}ms"),
                        retry_after_ms: None,
                    });
                }
            };

            let status = resp.status();
            let retry_after_ms = retry_after(resp.headers());
            let effective_url = resp.url().clone();

            if !ctx.config["allow_status_codes"]
                .as_array()
                .map_or(status.is_success(), |codes| {
                    codes
                        .iter()
                        .any(|n| n.as_u64() == Some(status.as_u16() as u64))
                })
            {
                let code_num = status.as_u16();
                if code_num == 429 || (500..=599).contains(&code_num) {
                    if is_mutating && !retry_mutating {
                        return Err(AppError::Uncertain {
                            code: format!("http_{code_num}"),
                            message: format!("HTTP {code_num}"),
                        });
                    }
                    return Err(AppError::Transient {
                        code: format!("http_{code_num}"),
                        message: format!("HTTP {code_num}"),
                        retry_after_ms,
                    });
                }
                return Err(AppError::Permanent {
                    code: format!("http_{code_num}"),
                    message: format!("HTTP {code_num}"),
                });
            }

            let content_type = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.split(';').next().unwrap_or(s).trim().to_string());
            let content_len = resp.content_length();
            let link_header = resp
                .headers()
                .get(reqwest::header::LINK)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string());

            let page_filename = if pag_mode == "none" {
                out_name.to_string()
            } else if let Some((stem, ext)) = out_name.rsplit_once('.') {
                format!("{stem}_p{page}.{ext}")
            } else {
                format!("{out_name}_p{page}")
            };

            let mut writer = ctx
                .staging
                .begin_file(&page_filename, content_type.as_deref())
                .map_err(|e| AppError::Permanent {
                    code: "staging_open".into(),
                    message: e.to_string(),
                })?;

            let mut stream = resp.bytes_stream();
            let mut total_read = 0u64;
            let mut last_report = std::time::Instant::now();

            loop {
                let next_chunk = tokio::select! {
                    _ = ctx.cancel.cancelled() => return Err(AppError::Cancelled),
                    _ = tokio::time::sleep_until(deadline)=>return Err(network_error("http_timeout","Total timeout exceeded")),
                    c = tokio::time::timeout(Duration::from_millis(idle_ms), stream.next()) => c,
                };
                match next_chunk {
                    Ok(Some(Ok(chunk))) => {
                        total_read += chunk.len() as u64;
                        if chunk.len() as u64 > remaining {
                            return Err(AppError::Validation(format!(
                                "HTTP response exceeded max_bytes limit ({max_bytes} bytes)"
                            )));
                        }
                        remaining -= chunk.len() as u64;
                        writer
                            .write_chunk(&chunk)
                            .map_err(|e| AppError::Validation(e.to_string()))?;
                        if last_report.elapsed() >= Duration::from_millis(150) {
                            last_report = std::time::Instant::now();
                            let prog = content_len
                                .filter(|&cl| cl > 0)
                                .map(|cl| (total_read as f32 / cl as f32).min(0.99))
                                .unwrap_or(0.5);
                            ctx.stream
                                .progress(prog, format!("downloaded {} KB", total_read / 1024))
                                .await;
                        }
                    }
                    Ok(Some(Err(_))) => {
                        return Err(network_error(
                            "http_stream_error",
                            "HTTP response interrupted",
                        ));
                    }
                    Ok(None) => break,
                    Err(_) => {
                        return Err(network_error("http_idle_timeout", "Idle read timeout"));
                    }
                }
            }

            let staged = writer.finish().map_err(|e| AppError::Permanent {
                code: "staging_finish".into(),
                message: e.to_string(),
            })?;

            // Resolve next page URL if pagination enabled
            if pag_mode == "next_link_header" {
                if let Some(lh) = link_header {
                    next_url = parse_next_link(&lh)
                        .map(|next| {
                            effective_url
                                .join(&next)
                                .map(|u| u.to_string())
                                .map_err(|_| AppError::Validation("Invalid pagination URL".into()))
                        })
                        .transpose()?;
                }
            } else if pag_mode == "json_cursor" {
                if staged.byte_size > 16 * 1024 * 1024 {
                    return Err(AppError::Validation(
                        "JSON cursor page exceeds 16 MiB".into(),
                    ));
                }
                let fp = ctx.staging.dir().join(&staged.staging_rel_name);
                let raw = tokio::fs::read(&fp)
                    .await
                    .map_err(|_| AppError::Validation("Cannot read cursor page".into()))?;
                let doc = serde_json::from_slice::<Value>(&raw)
                    .map_err(|_| AppError::Validation("Invalid JSON cursor page".into()))?;
                let mut cur = &doc;
                for seg in cursor_path.split('.') {
                    cur = match cur.get(seg) {
                        Some(v) => v,
                        None => {
                            cur = &Value::Null;
                            break;
                        }
                    };
                }
                if let Some(cursor_val) = cur.as_str().filter(|s| !s.is_empty()) {
                    let mut parsed = effective_url;
                    let pairs: Vec<(String, String)> = parsed
                        .query_pairs()
                        .filter(|(k, _)| k != cursor_param)
                        .map(|(k, v)| (k.into_owned(), v.into_owned()))
                        .collect();
                    {
                        let mut qp = parsed.query_pairs_mut();
                        qp.clear();
                        for (k, v) in pairs {
                            qp.append_pair(&k, &v);
                        }
                        qp.append_pair(cursor_param, cursor_val);
                    }
                    next_url = Some(parsed.to_string());
                }
            }

            ctx.stream
                .emit(
                    StreamChunkKind::Status,
                    format!(
                        "HTTP {} · {} bytes -> {}",
                        status.as_u16(),
                        staged.byte_size,
                        staged.display_name
                    ),
                )
                .await;
            staged_files.push(staged);
        }

        Ok(AppOutput {
            staged_files,
            ai: AiTelemetry::default(),
            publication: None,
            clear_asset_drafts: false,
            cache_write: None,
        })
    }
}

fn parse_next_link(header: &str) -> Option<String> {
    for part in header.split(',') {
        if part.contains("rel=\"next\"") || part.contains("rel=next") {
            let start = part.find('<')? + 1;
            let end = part.find('>')?;
            if end > start {
                return Some(part[start..end].trim().to_string());
            }
        }
    }
    None
}
