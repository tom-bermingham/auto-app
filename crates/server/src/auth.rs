use crate::state::{ApiError, ApiResult, AppState};
use argon2::password_hash::SaltString;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use auto_core::db::queries;
use auto_core::model::User;
use auto_core::vault::{generate_api_token, sha256_hex};
use auto_core::{new_ulid, now_ms};
use axum::extract::FromRequestParts;
use axum::http::header::{AUTHORIZATION, COOKIE};
use axum::http::request::Parts;
use rand::rngs::OsRng;
use rusqlite::{params, OptionalExtension};

pub const SESSION_COOKIE_NAME: &str = "auto_session";

pub fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| format!("password hash failed: {e}"))
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

#[derive(Debug, Clone)]
pub struct AuthUser {
    pub user_id: String,
    pub username: String,
    pub scopes: Vec<String>,
    pub csrf_token: Option<String>,
    pub via_api_token: bool,
}

impl AuthUser {
    pub fn has_scope(&self, scope: &str) -> bool {
        if !self.via_api_token {
            return true;
        }
        self.scopes.iter().any(|s| s == "*" || s == scope)
    }

    pub fn require_scope(&self, scope: &str) -> ApiResult<()> {
        if self.has_scope(scope) {
            Ok(())
        } else {
            Err(ApiError::forbidden(format!(
                "API token missing required scope '{scope}'"
            )))
        }
    }
}

pub fn extract_cookie_token(cookie_header: &str) -> Option<String> {
    for part in cookie_header.split(';') {
        let part = part.trim();
        if let Some(val) = part.strip_prefix(&format!("{SESSION_COOKIE_NAME}=")) {
            if !val.is_empty() {
                return Some(val.to_string());
            }
        }
    }
    None
}

pub async fn authenticate_headers(
    state: &AppState,
    auth_header: Option<&str>,
    cookie_header: Option<&str>,
) -> ApiResult<AuthUser> {
    // 1. Bearer API token
    if let Some(ah) = auth_header {
        if let Some(token) = ah.strip_prefix("Bearer ").map(|s| s.trim()) {
            let hash = sha256_hex(token.as_bytes());
            let found = state.db.read(|conn| {
                let row: Option<(String, String, String, Option<i64>, Option<i64>, String)> = conn
                    .query_row(
                        "SELECT t.id, t.user_id, t.scopes_json, t.expires_at, t.revoked_at, u.username
                         FROM api_tokens t JOIN users u ON u.id = t.user_id
                         WHERE t.token_hash = ?1 AND u.disabled_at IS NULL",
                        params![hash],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
                    )
                    .optional()?;
                Ok(row)
            })?;
            if let Some((tok_id, uid, scopes_json, exp, rev, username)) = found {
                let now = now_ms();
                if rev.is_some() || exp.map(|e| e < now).unwrap_or(false) {
                    return Err(ApiError::unauthorized("API token expired or revoked"));
                }
                let scopes: Vec<String> = serde_json::from_str(&scopes_json).unwrap_or_default();
                let _ = state
                    .db
                    .write(move |conn| {
                        conn.execute(
                            "UPDATE api_tokens SET last_used_at = ?1 WHERE id = ?2",
                            params![now, tok_id],
                        )?;
                        Ok(())
                    })
                    .await;
                return Ok(AuthUser {
                    user_id: uid,
                    username,
                    scopes,
                    csrf_token: None,
                    via_api_token: true,
                });
            }
            return Err(ApiError::unauthorized("invalid Bearer API token"));
        }
    }

    // 2. Session cookie (CSRF token stored in `sessions.label`)
    if let Some(ch) = cookie_header {
        if let Some(raw_token) = extract_cookie_token(ch) {
            let hash = sha256_hex(raw_token.as_bytes());
            let sess = state.db.read(|conn| queries::lookup_session(conn, &hash))?;
            if let Some(s) = sess {
                return Ok(AuthUser {
                    user_id: s.user_id,
                    username: s.username,
                    scopes: vec!["*".into()],
                    csrf_token: s.label,
                    via_api_token: false,
                });
            }
        }
    }

    // 3. Explicit --no-auth-local mode (loopback dev convenience)
    if state.no_auth_local {
        let local_user = ensure_local_operator(state).await?;
        return Ok(AuthUser {
            user_id: local_user.id,
            username: local_user.username,
            scopes: vec!["*".into()],
            csrf_token: None,
            via_api_token: false,
        });
    }

    Err(ApiError::unauthorized("authentication required"))
}

pub async fn ensure_local_operator(state: &AppState) -> ApiResult<User> {
    if let Some((u, _)) = state
        .db
        .read(|conn| queries::get_user_by_username(conn, "local"))?
    {
        return Ok(u);
    }
    let pw = hash_password(&generate_api_token()).map_err(ApiError::internal)?;
    let u = state
        .db
        .write(move |conn| {
            if let Some((existing, _)) = queries::get_user_by_username(conn, "local")? {
                return Ok(existing);
            }
            queries::create_user(conn, "local", &pw)
        })
        .await?;
    Ok(u)
}

#[axum::async_trait]
impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let auth_hdr = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok());
        let cookie_hdr = parts.headers.get(COOKIE).and_then(|v| v.to_str().ok());
        let user = authenticate_headers(state, auth_hdr, cookie_hdr).await?;

        if !user.via_api_token && !state.no_auth_local {
            let method = &parts.method;
            if !matches!(
                *method,
                axum::http::Method::GET | axum::http::Method::HEAD | axum::http::Method::OPTIONS
            ) {
                if let Some(ref expected) = user.csrf_token {
                    let provided = parts
                        .headers
                        .get("x-csrf-token")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    if provided != expected {
                        return Err(ApiError::forbidden("missing or invalid X-CSRF-Token"));
                    }
                }
            }
        }
        Ok(user)
    }
}

pub async fn create_api_token(
    state: &AppState,
    user_id: &str,
    name: &str,
    scopes: &[String],
    expires_in_days: Option<i64>,
) -> ApiResult<(String, String)> {
    let raw = generate_api_token();
    let hash = sha256_hex(raw.as_bytes());
    let id = new_ulid();
    let uid = user_id.to_string();
    let name_s = name.to_string();
    let scopes_json = serde_json::to_string(scopes).unwrap_or_else(|_| "[]".into());
    let now = now_ms();
    let exp = expires_in_days.map(|d| now + d * 86_400_000);
    let id_c = id.clone();

    state
        .db
        .write(move |conn| {
            conn.execute(
                "INSERT INTO api_tokens (id, user_id, name, token_hash, scopes_json, expires_at, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![id_c, uid, name_s, hash, scopes_json, exp, now],
            )?;
            Ok(())
        })
        .await?;
    Ok((id, raw))
}
