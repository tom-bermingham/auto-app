use crate::routes::embed::serve_embedded_spa;
use crate::state::{ApiError, ApiResult, AppState};
use auto_core::db::queries;
use auto_core::engine::RunRequest;
use auto_core::model::{CapabilityKind, CapabilitySlotTarget, TriggerCause};
use auto_core::now_ms;
use auto_core::vault::sha256_hex;
use axum::body::Body;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, ETAG,
    IF_NONE_MATCH, RANGE, REFERRER_POLICY,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rusqlite::OptionalExtension;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

fn encode_slot(name: &str) -> String {
    let mut url = reqwest::Url::parse("http://localhost/").unwrap();
    url.path_segments_mut().unwrap().push(name);
    url.path()[1..].to_string()
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn is_active_content(media_type: &str) -> bool {
    let mt = media_type.to_ascii_lowercase();
    mt.starts_with("text/html")
        || mt.contains("svg")
        || mt.contains("javascript")
        || mt.contains("ecmascript")
        || mt == "application/xhtml+xml"
}

fn is_safe_inline(media_type: &str) -> bool {
    if is_active_content(media_type) {
        return false;
    }
    let mt = media_type.to_ascii_lowercase();
    mt.starts_with("image/")
        || mt.starts_with("video/")
        || mt.starts_with("audio/")
        || mt.starts_with("text/plain")
        || mt.starts_with("text/markdown")
        || mt.starts_with("text/csv")
        || mt == "application/json"
        || mt == "application/pdf"
}

/// `GET /p/:token` — serve default/single slot or clean read-only JSON/HTML directory listing.
pub async fn get_public_root(
    Path(token): Path<String>,
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Response {
    let hash = sha256_hex(token.as_bytes());
    let cap = match state
        .db
        .read(|conn| queries::lookup_active_capability_by_hash(conn, &hash))
    {
        Ok(Some(c)) => c,
        _ => {
            return ApiError::not_found("published link not found, expired, or revoked")
                .into_response()
        }
    };

    if cap.kind == CapabilityKind::PublicForm {
        return ApiError::not_found("not a published file capability").into_response();
    }

    if let Some(target) = cap
        .slots
        .get("_default")
        .filter(|_| cap.kind != CapabilityKind::PublishDirectory)
    {
        return serve_slot_file(&state, &cap.id, target, &headers).await;
    }

    let mut entries: Vec<Value> = cap
        .slots
        .iter()
        .filter(|(k, _)| k.as_str()!="_default")
        .map(|(k, t)| {
            json!({
                "name": k,
                "url": format!("{}/p/{}/{}", state.config.public_url.trim_end_matches('/'), token, encode_slot(k)),
                "media_type": t.media_type,
                "byte_size": t.byte_size,
                "sha256": t.sha256,
            })
        })
        .collect();
    entries.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));

    let accept = headers
        .get(axum::http::header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if accept.contains("application/json") || !accept.contains("text/html") {
        return (
            StatusCode::OK,
            [
                (CONTENT_TYPE, "application/json; charset=utf-8"),
                (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (REFERRER_POLICY, "no-referrer"),
            ],
            Json(json!({
                "kind": cap.kind.as_str(),
                "file_count": entries.len(),
                "files": entries,
            })),
        )
            .into_response();
    }

    let mut rows_html = String::new();
    for e in &entries {
        let name = e["name"].as_str().unwrap_or("");
        let slot = escape(&encode_slot(name));
        let name = escape(name);
        let mt = escape(e["media_type"].as_str().unwrap_or(""));
        let sz = e["byte_size"].as_i64().unwrap_or(0);
        rows_html.push_str(&format!(
            "<tr><td><a href=\"/p/{token}/{slot}\">{name}</a></td><td>{mt}</td><td class=\"r\">{sz} B</td></tr>"
        ));
    }
    let html = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>Published files</title><style>
        body{{background:#f6f6f4;color:#1b2026;font:16px system-ui,sans-serif;padding:7vh 6vw;max-width:820px;margin:auto}}
        h1{{font-size:clamp(22px,4vw,32px);letter-spacing:-.03em;font-weight:500;margin-bottom:32px}}
        table{{width:100%;border-collapse:collapse;font-size:13px}}
        td{{padding:0 6px;border-bottom:1px solid #d9dcdf;overflow-wrap:anywhere}}
        a{{display:block;font-size:16px;padding:14px 0;color:#235fa3;text-decoration:none}} a:hover{{text-decoration:underline}}
        .r{{text-align:right;font-variant-numeric:tabular-nums;color:#53606c}}
        </style></head><body><h1>Published files ({})</h1><table>{}</table></body></html>",
        entries.len(),
        rows_html
    );

    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "text/html; charset=utf-8")
        .header("x-content-type-options", "nosniff")
        .header(REFERRER_POLICY, "no-referrer")
        .header(
            "content-security-policy",
            "default-src 'none'; style-src 'unsafe-inline'",
        )
        .body(Body::from(html))
        .unwrap()
}

/// `GET /p/:token/:slot` — serve specific published file with ETag, 304, Range, and safe headers.
pub async fn get_public_slot(
    Path((token, slot)): Path<(String, String)>,
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Response {
    let hash = sha256_hex(token.as_bytes());
    let cap = match state
        .db
        .read(|conn| queries::lookup_active_capability_by_hash(conn, &hash))
    {
        Ok(Some(c)) => c,
        _ => {
            return ApiError::not_found("published link not found, expired, or revoked")
                .into_response()
        }
    };

    let Some(target) = cap.slots.get(&slot) else {
        return ApiError::not_found(format!("file '{slot}' not found in this publication"))
            .into_response();
    };

    serve_slot_file(&state, &cap.id, target, &headers).await
}

async fn serve_slot_file(
    state: &AppState,
    cap_id: &str,
    target: &CapabilitySlotTarget,
    req_headers: &HeaderMap,
) -> Response {
    stream_file(
        state,
        Some(cap_id),
        &target.file_id,
        &target.content_disposition,
        req_headers,
    )
    .await
}

pub(super) async fn stream_file(
    state: &AppState,
    cap_id: Option<&str>,
    file_id: &str,
    disposition: &str,
    req_headers: &HeaderMap,
) -> Response {
    let pin = state.engine.gc_barrier().read_owned().await;
    let file_rec = match state
        .db
        .read(|conn| queries::get_file_record(conn, file_id))
    {
        Ok(Some(f)) => f,
        _ => return ApiError::not_found("published file record missing").into_response(),
    };
    match state
        .db
        .read(|c| queries::get_generation(c, &file_rec.generation_id))
    {
        Ok(Some(g)) if matches!(g.lifecycle.as_str(), "purged" | "deleting") => {
            return ApiError::new(
                StatusCode::GONE,
                "payload_purged",
                "File removed by retention policy",
            )
            .into_response()
        }
        Ok(Some(g)) if g.lifecycle == "committed" => {}
        _ => {
            return ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "integrity_fault",
                "Generation unavailable",
            )
            .into_response()
        }
    }
    let abs_path = state.fs_store.resolve_rel(&file_rec.rel_path);
    if !abs_path.exists() {
        return ApiError::not_found("published file missing from store").into_response();
    }

    let mut file = match tokio::fs::File::open(abs_path).await {
        Ok(f) => f,
        Err(_) => return ApiError::not_found("file not found").into_response(),
    };
    drop(pin);
    let size = file_rec.byte_size as u64;
    // Verify the open file before satisfying even conditional or partial reads.
    // Keeping this same handle prevents a publication swap from changing the bytes.
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    let mut remaining = size;
    let mut buf = vec![0u8; 64 * 1024];
    let corrupt = || {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "integrity_fault",
            "Stored bytes failed integrity verification",
        )
        .into_response()
    };
    loop {
        let n = match file.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => return corrupt(),
        };
        let Some(left) = remaining.checked_sub(n as u64) else {
            return corrupt();
        };
        remaining = left;
        digest.update(&buf[..n]);
    }
    if remaining != 0
        || format!("{:x}", digest.finalize()) != file_rec.sha256
        || file.rewind().await.is_err()
    {
        return corrupt();
    }
    let etag_val = format!("\"{}\"", file_rec.sha256);
    if let Some(inm) = req_headers.get(IF_NONE_MATCH).and_then(|v| v.to_str().ok()) {
        if inm.trim() == etag_val {
            return Response::builder()
                .status(StatusCode::NOT_MODIFIED)
                .header(ETAG, etag_val)
                .header(REFERRER_POLICY, "no-referrer")
                .body(Body::empty())
                .unwrap();
        }
    }

    let mut builder = Response::builder();
    let len = if let Some(range) = req_headers.get(RANGE) {
        let Some((start, end)) = range.to_str().ok().and_then(|s| parse_range(s, size)) else {
            return (
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(CONTENT_RANGE, format!("bytes */{size}"))],
            )
                .into_response();
        };
        if file.seek(std::io::SeekFrom::Start(start)).await.is_err() {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
        builder = builder
            .status(StatusCode::PARTIAL_CONTENT)
            .header(CONTENT_RANGE, format!("bytes {start}-{end}/{size}"));
        end - start + 1
    } else {
        size
    };
    if let Some(cap_id) = cap_id {
        if let Err(err) = consume(state, cap_id).await {
            return err.into_response();
        }
    }
    let mode = if disposition != "attachment" && is_safe_inline(&file_rec.media_type) {
        "inline"
    } else {
        "attachment"
    };
    // Keep the quoted fallback ASCII-only; filename* retains the UTF-8 name.
    let name = file_rec.display_name.replace(
        |c: char| !c.is_ascii() || c.is_control() || matches!(c, '"' | '\\' | '/'),
        "_",
    );
    let encoded: String = file_rec
        .display_name
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    let mime = HeaderValue::from_str(&file_rec.media_type)
        .unwrap_or(HeaderValue::from_static("application/octet-stream"));
    builder
        .header(CONTENT_TYPE, mime)
        .header(
            CONTENT_DISPOSITION,
            format!("{mode}; filename=\"{name}\"; filename*=UTF-8''{encoded}"),
        )
        .header(CONTENT_LENGTH, len)
        .header("accept-ranges", "bytes")
        .header(ETAG, etag_val)
        .header(CACHE_CONTROL, "private, no-store")
        .header("x-content-type-options", "nosniff")
        .header(REFERRER_POLICY, "no-referrer")
        .header("content-security-policy", "sandbox; default-src 'none'")
        .body(Body::from_stream(tokio_util::io::ReaderStream::new(
            file.take(len),
        )))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn parse_range(value: &str, size: u64) -> Option<(u64, u64)> {
    let last = size.checked_sub(1)?;
    let (a, b) = value.strip_prefix("bytes=")?.split_once('-')?;
    let (start, end) = if a.is_empty() {
        (size.saturating_sub(b.parse().ok()?), last)
    } else {
        (
            a.parse().ok()?,
            if b.is_empty() {
                last
            } else {
                last.min(b.parse().ok()?)
            },
        )
    };
    (start <= end).then_some((start, end))
}

async fn consume(state: &AppState, id: &str) -> ApiResult<()> {
    let id = id.to_owned();
    let n=state.db.write(move |conn|Ok(conn.execute("UPDATE capabilities SET use_count=use_count+1 WHERE id=?1 AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at>?2) AND (max_uses IS NULL OR use_count<max_uses)",rusqlite::params![id,now_ms()])?)).await?;
    if n == 0 {
        return Err(ApiError::not_found("link no longer available"));
    }
    Ok(())
}

pub async fn get_public_form_page(
    Path(token): Path<String>,
    State(state): State<AppState>,
) -> ApiResult<Response> {
    form_context(&state, &token)?;
    Ok(serve_embedded_spa(State(state), Uri::from_static("/index.html")).await)
}

struct FormContext {
    token_hash: String,
    node: auto_core::model::BoxNode,
    waiting: Option<String>,
    has_inputs: bool,
}

fn form_context(state: &AppState, token: &str) -> ApiResult<FormContext> {
    let hash = sha256_hex(token.as_bytes());
    let cap = state
        .db
        .read(|c| queries::lookup_active_capability_by_hash(c, &hash))?
        .filter(|c| c.kind == CapabilityKind::PublicForm)
        .ok_or_else(|| ApiError::not_found("form link not found, expired, or revoked"))?;
    let node = state
        .db
        .read(|c| queries::get_box(c, &cap.box_id))?
        .filter(|b| b.enabled && b.app_id == "input_form")
        .ok_or_else(|| ApiError::not_found("form unavailable"))?;
    let waiting=state.db.read(|c|Ok(c.query_row("SELECT id FROM executions WHERE box_id=?1 AND state='waiting_human' ORDER BY queued_at,id LIMIT 1",[&node.id],|r|r.get(0)).optional()?))?;
    let has_inputs = state
        .db
        .read(|c| Ok(!queries::incoming_data_edges(c, &node.id)?.is_empty()))?;
    Ok(FormContext {
        token_hash: hash,
        waiting,
        has_inputs: has_inputs || node.config["review"] == true,
        node,
    })
}

pub async fn review_file(
    Path((token, id)): Path<(String, String)>,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let ctx = form_context(&state, &token)?;
    let missing = || ApiError::not_found("review file unavailable");
    let eid = ctx.waiting.ok_or_else(missing)?;
    if ctx.node.config["hitl_review_files"] != true
        || !state
            .db
            .read(|c| queries::list_execution_inputs(c, &eid))?
            .iter()
            .any(|i| i.file_id == id)
    {
        return Err(missing());
    }
    Ok(stream_file(&state, None, &id, "auto", &headers).await)
}

pub async fn get_public_form_schema(
    Path(token): Path<String>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    let ctx = form_context(&state, &token)?;
    let mut box_node = ctx.node;
    if let Some(cfg) = box_node.config.as_object_mut() {
        cfg.remove("reviewers");
    }
    let mut files = Vec::new();
    if let Some(eid) = ctx
        .waiting
        .as_ref()
        .filter(|_| box_node.config["hitl_review_files"] == true)
    {
        state.db.read(|c|{
            for input in queries::list_execution_inputs(c,eid)?{
                if let Some(f)=queries::get_file_record(c,&input.file_id)?{
                    files.push(json!({"display_name":f.display_name,"media_type":f.media_type,"byte_size":f.byte_size,"url":format!("/api/public/forms/{token}/inputs/{}",f.id)}));
                }
            }
            Ok(())
        })?;
    }

    Ok(Json(json!({
        "box_id": box_node.id,
        "box_name": box_node.name,
        "config": box_node.config,
        "waiting_execution_id": ctx.waiting,
        "review_files":files,
        "requires_review":ctx.has_inputs,
    })))
}

#[derive(serde::Deserialize)]
pub struct ReviewDecision {
    execution_id: Option<String>,
    #[serde(default)]
    reject: bool,
    #[serde(default)]
    approve: bool,
}

pub async fn submit_public_form(
    Path(token): Path<String>,
    State(state): State<AppState>,
    Query(decision): Query<ReviewDecision>,
    multipart: Multipart,
) -> ApiResult<Json<Value>> {
    let ctx = form_context(&state, &token)?;
    let box_node = ctx.node;
    if ctx.has_inputs && ctx.waiting.is_none() {
        return Err(ApiError::conflict("nothing is awaiting review"));
    }
    if decision.execution_id != ctx.waiting {
        return Err(ApiError::conflict(
            "Review changed. Reload to inspect the current submission.",
        ));
    }
    if decision.approve && decision.reject
        || (box_node.config["review"] == true && !decision.reject && !decision.approve)
    {
        return Err(ApiError::bad_request("Choose Approve or Reject explicitly"));
    }
    if decision.reject {
        let eid = ctx
            .waiting
            .ok_or_else(|| ApiError::conflict("nothing is awaiting review"))?;
        if box_node.config["review"] == true {
            state
                .engine
                .submit_hitl_with_form_link(
                    &eid,
                    json!({"version":1,"decision":"reject","values":{},"uploaded_files":[]}),
                    None,
                    Some(ctx.token_hash),
                )
                .await?;
        } else {
            state
                .engine
                .reject_public_review(&eid, ctx.token_hash)
                .await?;
        }
        return Ok(Json(json!({"status":"rejected","execution_id":eid})));
    }

    let (mut payload, mut drafts) = parse_form_multipart(&state, &box_node.id, multipart).await?;
    if box_node.config["review"] == true {
        if payload["uploaded_files"]
            .as_array()
            .is_some_and(|v| !v.is_empty())
        {
            return Err(ApiError::bad_request(
                "A review can only forward captured files",
            ));
        }
        payload["version"] = json!(1);
        payload["decision"] = json!("approve");
        payload["approve"] = json!(true);
    }
    // Finish ownership transfer even if the HTTP client disconnects while
    // the database writer is committing the trigger.
    tokio::spawn(async move {
        if let Some(eid) = ctx.waiting {
            state
                .engine
                .submit_hitl_with_form_link(&eid, payload, None, Some(ctx.token_hash))
                .await?;
            drafts.accept();
            Ok(Json(json!({
                "status": "resumed",
                "execution_id": eid,
                "submitted_at": now_ms(),
            })))
        } else {
            let accepted = state
                .engine
                .run_box_with_form_link(
                    RunRequest {
                        box_id: box_node.id,
                        actor_user_id: None,
                        idempotency_key: None,
                        expected_config_rev: Some(box_node.config_rev),
                        cause: TriggerCause::FormSubmit,
                        form_payload: Some(payload),
                    },
                    Some(ctx.token_hash),
                )
                .await?;
            drafts.accept();
            Ok(Json(json!({
                "status": "accepted",
                "execution_id": accepted.execution_id,
                "trace_id": accepted.trace_id,
            })))
        }
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))?
}

pub(crate) struct PendingDrafts {
    state: AppState,
    paths: Vec<String>,
}
impl PendingDrafts {
    pub(crate) fn accept(&mut self) {
        self.paths.clear();
    }
}
impl Drop for PendingDrafts {
    fn drop(&mut self) {
        for path in &self.paths {
            self.state.fs_store.remove_draft_file(path);
        }
    }
}

pub(crate) async fn parse_form_multipart(
    state: &AppState,
    box_id: &str,
    mut multipart: Multipart,
) -> ApiResult<(Value, PendingDrafts)> {
    let form = state
        .db
        .read(|c| queries::get_box(c, box_id))?
        .filter(|b| b.app_id == "input_form")
        .ok_or_else(|| ApiError::not_found("input form not found"))?;
    let mut fields = serde_json::Map::new();
    let mut uploads = Vec::new();
    let mut drafts = PendingDrafts {
        state: state.clone(),
        paths: vec![],
    };

    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|e| ApiError::bad_request(format!("multipart error: {e}")))?
    {
        let name = field.name().unwrap_or("field").to_string();
        if let Some(orig_fname) = field.file_name().map(|s| s.to_string()) {
            if form.config["allow_files"] == false
                || uploads.len() as u64 >= form.config["max_files"].as_u64().unwrap_or(128)
            {
                return Err(ApiError::bad_request("file upload limit exceeded"));
            }
            let mime = field.content_type().map(|s| s.to_string());
            let mut remaining = auto_apps::input_form::upload_limit(&form.config, &name)
                .map_err(|e| ApiError::bad_request(e.to_string()))?;
            let (_draft_id, rel_path, mut writer) = state
                .fs_store
                .begin_draft_file(box_id, &orig_fname, mime.as_deref())
                .map_err(|e| ApiError::internal(e.to_string()))?;
            drafts.paths.push(rel_path.clone());

            while let Some(chunk) = field
                .chunk()
                .await
                .map_err(|e| ApiError::bad_request(format!("upload stream error: {e}")))?
            {
                remaining = remaining.checked_sub(chunk.len() as u64).ok_or_else(|| {
                    ApiError::new(
                        StatusCode::PAYLOAD_TOO_LARGE,
                        "field_limit",
                        format!("File exceeds byte limit for '{name}'"),
                    )
                })?;
                writer
                    .write_chunk(&chunk)
                    .map_err(|e| ApiError::bad_request(e.to_string()))?;
            }
            let staged = writer
                .finish()
                .map_err(|e| ApiError::internal(e.to_string()))?;
            uploads.push(json!({
                "field": name,
                "display_name": staged.display_name,
                "media_type": staged.media_type,
                "byte_size": staged.byte_size,
                "sha256": staged.sha256,
                "staged_rel_path": rel_path,
                "meta_json": staged.meta_json,
            }));
        } else {
            let txt = field
                .text()
                .await
                .map_err(|e| ApiError::bad_request(format!("field read error: {e}")))?;
            if name == "_fields_json" {
                let map: serde_json::Map<String, Value> = serde_json::from_str(&txt)
                    .map_err(|_| ApiError::bad_request("_fields_json must be a JSON object"))?;
                fields.extend(map);
            } else {
                fields.insert(name, Value::String(txt));
            }
        }
    }

    let payload = json!({"values":fields,"uploaded_files":uploads});
    auto_apps::input_form::normalize_submission(&form.config, &payload)
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    Ok((payload, drafts))
}
