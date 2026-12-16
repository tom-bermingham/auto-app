use crate::routes::embed::serve_embedded_spa;
use crate::state::{ApiError, ApiResult, AppState};
use auto_core::db::queries;
use auto_core::engine::RunRequest;
use auto_core::model::{CapabilityKind, CapabilitySlotTarget, ExecutionState, TriggerCause};
use auto_core::now_ms;
use auto_core::vault::sha256_hex;
use axum::body::Body;
use axum::extract::{Multipart, Path, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, ETAG,
    IF_NONE_MATCH, RANGE, REFERRER_POLICY,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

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
        _ => return ApiError::not_found("published link not found, expired, or revoked").into_response(),
    };

    if cap.kind == CapabilityKind::Form {
        return ApiError::not_found("not a published file capability").into_response();
    }

    if let Some(target) = cap.slots.get("_default") {
        return serve_slot_file(&state, &cap.id, target, &headers).await;
    }

    let mut entries: Vec<Value> = cap
        .slots
        .iter()
        .filter(|(k, _)| !k.starts_with('_'))
        .map(|(k, t)| {
            json!({
                "name": k,
                "url": format!("{}/p/{}/{}", state.config.public_url.trim_end_matches('/'), token, k),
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
                ("x-content-type-options", "nosniff"),
                ("referrer-policy", "no-referrer"),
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
        let mt = e["media_type"].as_str().unwrap_or("");
        let sz = e["byte_size"].as_i64().unwrap_or(0);
        rows_html.push_str(&format!(
            "<tr><td><a href=\"/p/{token}/{name}\">{name}</a></td><td>{mt}</td><td class=\"r\">{sz} B</td></tr>"
        ));
    }
    let html = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Published Files</title><style>
        body{{background:#050507;color:#ececf0;font-family:ui-monospace,monospace;padding:32px;max-width:860px;margin:auto}}
        h1{{font-size:14px;letter-spacing:.08em;text-transform:uppercase;color:#8a8a98;margin-bottom:16px}}
        table{{width:100%;border-collapse:collapse;font-size:13px}}
        td{{padding:10px 8px;border-bottom:1px solid #1e1e26}}
        a{{color:#f4f4f6;text-decoration:none}} a:hover{{text-decoration:underline}}
        .r{{text-align:right;color:#8a8a98}}
        </style></head><body><h1>Published Files ({})</h1><table>{}</table></body></html>",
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
        _ => return ApiError::not_found("published link not found, expired, or revoked").into_response(),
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
    let file_rec = match state.db.read(|conn| queries::get_file_record(conn, &target.file_id)) {
        Ok(Some(f)) => f,
        _ => return ApiError::not_found("published file record missing").into_response(),
    };
    let abs_path = state.fs_store.resolve_rel(&file_rec.rel_path);
    if !abs_path.exists() {
        return ApiError::not_found("published file missing from store").into_response();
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

    let cid = cap_id.to_string();
    let _ = state
        .db
        .write_sync(move |conn| queries::increment_capability_use(conn, &cid));

    let total_size = file_rec.byte_size.max(0) as u64;
    let disp_mode = if is_active_content(&file_rec.media_type) {
        "attachment"
    } else if target.content_disposition == "attachment" {
        "attachment"
    } else if target.content_disposition == "inline" || is_safe_inline(&file_rec.media_type) {
        "inline"
    } else {
        "attachment"
    };
    let safe_fname = file_rec.display_name.replace('"', "_");
    let content_disp = format!("{disp_mode}; filename=\"{safe_fname}\"");

    if let Some(range_hdr) = req_headers.get(RANGE).and_then(|v| v.to_str().ok()) {
        if let Some(spec) = range_hdr.strip_prefix("bytes=") {
            let parts: Vec<&str> = spec.split('-').collect();
            if parts.len() == 2 && total_size > 0 {
                let start = parts[0].parse::<u64>().unwrap_or(0);
                let end = parts[1]
                    .parse::<u64>()
                    .unwrap_or(total_size - 1)
                    .min(total_size - 1);
                if start <= end && start < total_size {
                    let len = end - start + 1;
                    let mut buf = vec![0u8; len as usize];
                    if let Ok(mut f) = File::open(&abs_path) {
                        if f.seek(SeekFrom::Start(start)).is_ok() && f.read_exact(&mut buf).is_ok() {
                            return Response::builder()
                                .status(StatusCode::PARTIAL_CONTENT)
                                .header(CONTENT_TYPE, file_rec.media_type.as_str())
                                .header(CONTENT_DISPOSITION, content_disp)
                                .header(CONTENT_LENGTH, len.to_string())
                                .header(CONTENT_RANGE, format!("bytes {start}-{end}/{total_size}"))
                                .header("accept-ranges", "bytes")
                                .header(ETAG, etag_val)
                                .header("x-content-type-options", "nosniff")
                                .header(REFERRER_POLICY, "no-referrer")
                                .body(Body::from(buf))
                                .unwrap();
                        }
                    }
                }
            }
        }
    }

    let bytes = match std::fs::read(&abs_path) {
        Ok(b) => b,
        Err(e) => {
            return ApiError::internal(format!("failed to read published file: {e}"))
                .into_response()
        }
    };

    let mut resp = Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, file_rec.media_type.as_str())
        .header(CONTENT_DISPOSITION, content_disp)
        .header(CONTENT_LENGTH, bytes.len().to_string())
        .header("accept-ranges", "bytes")
        .header(ETAG, etag_val)
        .header(CACHE_CONTROL, "public, max-age=60")
        .header("x-content-type-options", "nosniff")
        .header(REFERRER_POLICY, "no-referrer")
        .body(Body::from(bytes))
        .unwrap();

    if is_active_content(&file_rec.media_type) {
        resp.headers_mut().insert(
            "content-security-policy",
            HeaderValue::from_static("sandbox; default-src 'none'"),
        );
    }
    resp
}

pub async fn get_public_form_page() -> Response {
    serve_embedded_spa(Uri::from_static("/index.html")).await
}

pub async fn get_public_form_schema(
    Path(token): Path<String>,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    let hash = sha256_hex(token.as_bytes());
    let cap = state
        .db
        .read(|conn| queries::lookup_active_capability_by_hash(conn, &hash))?
        .ok_or_else(|| ApiError::not_found("form link not found, expired, or revoked"))?;
    if cap.kind != CapabilityKind::Form {
        return Err(ApiError::not_found("not a form capability"));
    }
    let box_node = state
        .db
        .read(|conn| queries::get_box(conn, &cap.box_id))?
        .ok_or_else(|| ApiError::not_found("form box not found"))?;

    let waiting_exec = state.db.read(|conn| {
        let execs = queries::list_box_executions(conn, &box_node.id, 10)?;
        Ok(execs
            .into_iter()
            .find(|e| e.state == ExecutionState::WaitingHuman))
    })?;

    Ok(Json(json!({
        "box_id": box_node.id,
        "box_name": box_node.name,
        "config": box_node.config_json,
        "waiting_execution_id": waiting_exec.map(|e| e.id),
    })))
}

pub async fn submit_public_form(
    Path(token): Path<String>,
    State(state): State<AppState>,
    multipart: Multipart,
) -> ApiResult<Json<Value>> {
    let hash = sha256_hex(token.as_bytes());
    let cap = state
        .db
        .read(|conn| queries::lookup_active_capability_by_hash(conn, &hash))?
        .ok_or_else(|| ApiError::not_found("form link not found, expired, or revoked"))?;
    if cap.kind != CapabilityKind::Form {
        return Err(ApiError::not_found("not a form capability"));
    }

    let box_node = state
        .db
        .read(|conn| queries::get_box(conn, &cap.box_id))?
        .ok_or_else(|| ApiError::not_found("form box not found"))?;

    let payload = parse_form_multipart(&state, &box_node.id, multipart).await?;

    let cid = cap.id.clone();
    let _ = state
        .db
        .write_sync(move |conn| queries::increment_capability_use(conn, &cid));

    let waiting_exec = state.db.read(|conn| {
        let execs = queries::list_box_executions(conn, &box_node.id, 10)?;
        Ok(execs
            .into_iter()
            .find(|e| e.state == ExecutionState::WaitingHuman))
    })?;

    if let Some(we) = waiting_exec {
        state.engine.submit_hitl_execution(&we.id, payload).await?;
        Ok(Json(json!({
            "status": "resumed",
            "execution_id": we.id,
            "submitted_at": now_ms(),
        })))
    } else {
        let accepted = state
            .engine
            .run_box(RunRequest {
                box_id: box_node.id,
                actor_user_id: None,
                idempotency_key: None,
                expected_config_rev: None,
                cause: TriggerCause::FormSubmit,
                form_payload: Some(payload),
            })
            .await?;
        Ok(Json(json!({
            "status": "accepted",
            "execution_id": accepted.execution_id,
            "trace_id": accepted.trace_id,
        })))
    }
}

pub async fn parse_form_multipart(
    state: &AppState,
    box_id: &str,
    mut multipart: Multipart,
) -> ApiResult<Value> {
    let mut fields = serde_json::Map::new();
    let mut uploads = Vec::new();

    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|e| ApiError::bad_request(format!("multipart error: {e}")))?
    {
        let name = field.name().unwrap_or("field").to_string();
        if let Some(orig_fname) = field.file_name().map(|s| s.to_string()) {
            let mime = field.content_type().map(|s| s.to_string());
            let (_draft_id, rel_path, mut writer) = state
                .fs_store
                .begin_draft_file(box_id, &orig_fname, mime.as_deref())
                .map_err(|e| ApiError::internal(e.to_string()))?;

            while let Some(chunk) = field
                .chunk()
                .await
                .map_err(|e| ApiError::bad_request(format!("upload stream error: {e}")))?
            {
                writer
                    .write_chunk(&chunk)
                    .map_err(|e| ApiError::bad_request(e.to_string()))?;
            }
            let staged = writer
                .finish()
                .map_err(|e| ApiError::internal(e.to_string()))?;
            let abs_path = state.fs_store.resolve_rel(&rel_path);
            uploads.push(json!({
                "field_name": name,
                "display_name": staged.display_name,
                "media_type": staged.media_type,
                "byte_size": staged.byte_size,
                "sha256": staged.sha256,
                "abs_path": abs_path.to_string_lossy(),
                "meta_json": staged.meta_json,
            }));
        } else {
            let txt = field
                .text()
                .await
                .map_err(|e| ApiError::bad_request(format!("field read error: {e}")))?;
            if name == "_fields_json" {
                if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&txt) {
                    for (k, v) in map {
                        fields.insert(k, v);
                    }
                }
            } else {
                let val = serde_json::from_str::<Value>(&txt).unwrap_or(Value::String(txt));
                fields.insert(name, val);
            }
        }
    }

    Ok(json!({
        "fields": Value::Object(fields),
        "uploads": uploads,
    }))
}
