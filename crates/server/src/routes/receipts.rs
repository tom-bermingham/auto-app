//! Durable command replay for v2 handlers. History writes own their receipts
//! inside the revision transaction. Other writes first reserve the key, so
//! losing the connection during a mutation cannot silently repeat its effects.
use super::*;
use crate::auth::AuthUser;
use crate::state::{ApiError, ApiResult};
use auto_core::{error::CoreError, now_ms, vault::sha256_hex};
use axum::{
    body::{to_bytes, Body},
    http::Method,
};
use rusqlite::{params, OptionalExtension};
use sha2::{Digest, Sha256};

pub(super) fn eligible(template: &str, req: &Request) -> bool {
    if !req.headers().contains_key("idempotency-key")
        || !template.starts_with("/api/v2/")
        || matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS)
    {
        return false;
    }
    // One-use bootstrap and session creation must never be replayed. Projections
    // and history writes are handled directly by their own read and write paths.
    let tail = template.rsplit('/').next().unwrap_or("");
    !matches!(
        tail,
        "sessions"
            | "bootstrap"
            | "exports"
            | "preview"
            | "query"
            | "inspect"
            | "summaries"
            | "diff"
            | "branches"
            | "commits"
            | "edits"
            | "merges"
            | "reverts"
    )
}
async fn prepare(req: Request, s: &AppState) -> ApiResult<(Request, Vec<u8>)> {
    use futures::StreamExt;
    use tokio::io::{AsyncSeekExt, AsyncWriteExt};
    let mut signature = Sha256::new();
    signature.update(req.method().as_str());
    signature.update([0]);
    signature.update(req.uri().to_string());
    signature.update([0]);
    if let Some(mime) = req.headers().get("content-type") {
        signature.update(mime.as_bytes());
    }
    signature.update([0]);
    let spool = req.uri().path().contains("/objects/")
        || req.uri().path().ends_with("/imports")
        || req
            .headers()
            .get("content-type")
            .is_some_and(|v| v.as_bytes().starts_with(b"multipart/"));
    let (parts, body) = req.into_parts();
    let large = || {
        ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "size_limit",
            "request exceeds maximum size",
        )
    };
    let limit = s.config.max_upload_bytes as usize;
    let body = if spool {
        let io = |_: std::io::Error| ApiError::internal("cannot spool request");
        let mut f = tokio::fs::File::from_std(
            tempfile::tempfile_in(s.config.data_dir.join("staging")).map_err(io)?,
        );
        let mut stream = body.into_data_stream();
        let mut remaining = limit;
        while let Some(chunk) = stream.next().await {
            let bytes = chunk.map_err(|_| ApiError::bad_request("incomplete request"))?;
            remaining = remaining.checked_sub(bytes.len()).ok_or_else(large)?;
            signature.update(&bytes);
            f.write_all(&bytes).await.map_err(io)?;
        }
        f.rewind().await.map_err(io)?;
        Body::from_stream(tokio_util::io::ReaderStream::new(f))
    } else {
        let bytes = to_bytes(body, limit.min(16 * 1024 * 1024))
            .await
            .map_err(|_| large())?;
        signature.update(&bytes);
        Body::from(bytes)
    };
    Ok((
        Request::from_parts(parts, body),
        signature.finalize().to_vec(),
    ))
}
pub(super) async fn dispatch(s: &AppState, req: Request, next: Next) -> ApiResult<Response> {
    let key = req.headers()["idempotency-key"]
        .to_str()
        .ok()
        .filter(|v| !v.trim().is_empty() && v.len() <= 256)
        .ok_or_else(|| {
            ApiError::bad_request("Idempotency-Key must be 1 to 256 ASCII characters")
        })?;
    let actor = req
        .extensions()
        .get::<AuthUser>()
        .ok_or_else(|| ApiError::unauthorized("missing principal"))?;
    // Keep cookie sessions and scoped clients isolated even for the same owner.
    let uid = actor.user_id.clone();
    let id = sha256_hex(
        format!("{}\0{:?}\0{:?}\0{}", uid, actor.projects, actor.scopes, key).as_bytes(),
    );
    let (req, signature) = prepare(req, s).await?;
    let k = id.clone();
    let vault = s.vault.clone();
    let old=s.db.write(move|c|{
   let row=c.query_row("SELECT signature,nonce,code,reply,reply_nonce FROM command_records WHERE id=?",[&k],|r| Ok((r.get::<_,Vec<u8>>(0)?,r.get::<_,Vec<u8>>(1)?,r.get::<_,Option<u16>>(2)?,r.get::<_,Option<Vec<u8>>>(3)?,r.get::<_,Option<Vec<u8>>>(4)?))).optional()?;
   if let Some((ct,nonce,status,reply,iv))=row{
      if vault.decrypt(&ct,&nonce)?!=signature{return Err(CoreError::Conflict("idempotency_conflict".into()));}
      return match (status,reply,iv){
         (Some(code),Some(reply),Some(iv))=>Ok(Some((code,vault.decrypt(&reply,&iv)?))),
         _=>Err(CoreError::Conflict("idempotency_pending".into()))
      };
   }
   let (ct,iv)=vault.encrypt(&signature)?;
   c.execute("INSERT INTO command_records(id,actor,created_at,signature,nonce) VALUES(?,?,?,?,?)",params![k,uid,now_ms(),ct,iv])?;
   Ok(None)
 }).await.map_err(|e|match e{
   CoreError::Conflict(code)=>ApiError::new(StatusCode::CONFLICT,code.clone(),if code=="idempotency_conflict"{"Idempotency key used with another request"}else{"Prior request pending or interrupted. Inspect its recorded effects before resubmitting."}),
   e=>ApiError::from(e)
 })?;
    if let Some((code, reply)) = old {
        return Ok((
            StatusCode::from_u16(code).unwrap_or(StatusCode::OK),
            [
                ("idempotency-replayed", "true"),
                ("content-type", "application/json"),
            ],
            reply,
        )
            .into_response());
    }
    let template = req
        .extensions()
        .get::<MatchedPath>()
        .map(|v| v.as_str())
        .unwrap_or("");
    let private = template.contains("/tokens")
        || template.contains("/secrets")
        || template.contains("/links")
        || template.contains("/threads/")
        || template.ends_with("/threads");
    let response = next.run(req).await;
    if response.status().is_client_error() {
        // An admission refusal may be retried after a conflict is resolved.
        s.db.write(move |c| {
            c.execute(
                "DELETE FROM command_records WHERE id=? AND code IS NULL",
                [id],
            )?;
            Ok(())
        })
        .await?;
        return Ok(response);
    }
    if !response.status().is_success() {
        return Ok(response);
    }
    let (parts, body) = response.into_parts();
    let code = parts.status.as_u16();
    let bytes = to_bytes(body, 32 * 1024 * 1024)
        .await
        .map_err(|_| ApiError::internal("response exceeds replay limit"))?;
    // Never retain a second copy of one-time secrets or deleted conversation text.
    let stored = if private {
        let parsed: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
        let mut receipt = serde_json::json!({"accepted":true,"redacted":true});
        for field in ["id", "thread_id", "turn_id", "capability_id"] {
            if let Some(value) = parsed[field].as_str() {
                receipt[field] = serde_json::json!(value);
            }
        }
        receipt.to_string().into_bytes()
    } else {
        bytes.to_vec()
    };
    let (reply, nonce) = s.vault.encrypt(&stored)?;
    s.db.write(move |c| {
        c.execute(
            "UPDATE command_records SET code=?,reply=?,reply_nonce=? WHERE id=?",
            params![code, reply, nonce, id],
        )?;
        Ok(())
    })
    .await?;
    Ok(Response::from_parts(parts, Body::from(bytes)))
}
