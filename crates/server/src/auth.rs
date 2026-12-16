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
use rusqlite::params;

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
            if let Some(s) = state
                .db
                .read(|conn| queries::lookup_session(conn, &hash))?
                .filter(|s| s.kind == "api_token")
            {
                let meta: serde_json::Value =
                    serde_json::from_str(s.label.as_deref().unwrap_or(""))
                        .map_err(|_| ApiError::unauthorized("invalid token metadata"))?;
                let scopes = serde_json::from_value(meta["scopes"].clone()).unwrap_or_default();
                let now = now_ms();
                if now - meta["last_used_at"].as_i64().unwrap_or(0) > 60000 {
                    state.db.write(move |conn| {
                        conn.execute("UPDATE sessions SET label=json_set(label,'$.last_used_at',?1) WHERE token_hash=?2",params![now,hash])?;
                        Ok(())
                    }).await?;
                }
                return Ok(AuthUser {
                    user_id: s.user_id,
                    username: s.username,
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
            if let Some(s) = sess.filter(|s| s.kind == "cookie" && s.label.is_some()) {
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
    let label = serde_json::json!({"id":id,"name":name,"scopes":scopes}).to_string();
    if expires_in_days.is_some_and(|v| !(1..=36500).contains(&v)) {
        return Err(ApiError::bad_request("invalid expiration"));
    }
    let exp = expires_in_days.map(|d| now_ms() + d * 86_400_000);
    state
        .db
        .write(move |conn| {
            queries::create_session(conn, &hash, &uid, "api_token", Some(&label), exp)
        })
        .await?;
    Ok((id, raw))
}
