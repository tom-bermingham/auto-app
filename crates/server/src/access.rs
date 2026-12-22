//! The host owns authentication. Project scope is resolved before the request
//! body is parsed, including for legacy paths that begin with a file or box ID.
use crate::auth::{AuthUser, SESSION_COOKIE_NAME};
use crate::routes::api;
use crate::state::{ApiError, ApiResult, AppState};
use auto_core::db::queries;
#[cfg(test)]
use auto_core::db::Database;
use auto_core::error::{CoreError, CoreResult};
use auto_core::model::{Project, User};
use auto_core::now_ms;
use auto_core::vault::{generate_api_token, sha256_hex};
use axum::{
    extract::{FromRequestParts, Path, State},
    http::{header::SET_COOKIE, request::Parts, Method},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::Write,
    time::{Duration, Instant},
};

pub fn init_db(c: &Connection) -> CoreResult<()> {
    c.execute_batch(
        "
    CREATE TABLE IF NOT EXISTS command_records(
        id TEXT PRIMARY KEY, actor TEXT NOT NULL, created_at INTEGER NOT NULL,
        signature BLOB NOT NULL, nonce BLOB NOT NULL, code INTEGER, reply BLOB, reply_nonce BLOB);
    CREATE TABLE IF NOT EXISTS test_receipts(
        id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
        branch TEXT NOT NULL, created_at INTEGER NOT NULL, receipt TEXT NOT NULL);
    CREATE INDEX IF NOT EXISTS test_recents ON test_receipts(project_id, branch, created_at DESC);
    CREATE TABLE IF NOT EXISTS user_roles(
        user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
        role TEXT NOT NULL CHECK(role IN ('admin','operator','viewer')));
    CREATE TABLE IF NOT EXISTS project_grants(
        project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
        user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        role TEXT NOT NULL CHECK(role IN ('operator','viewer')),
        PRIMARY KEY(project_id,user_id));
    CREATE TABLE IF NOT EXISTS access_audit(
        seq INTEGER PRIMARY KEY, recorded INTEGER NOT NULL,actor TEXT NOT NULL,
        action TEXT NOT NULL,subject TEXT NOT NULL,project_id TEXT,role TEXT);
    INSERT OR IGNORE INTO user_roles SELECT id,'admin' FROM users
        WHERE disabled_at IS NULL AND NOT EXISTS(SELECT 1 FROM user_roles)
        ORDER BY created_at,rowid LIMIT 1;
    INSERT OR IGNORE INTO user_roles SELECT id,'operator' FROM users;
    CREATE TRIGGER IF NOT EXISTS keep_last_admin BEFORE UPDATE OF disabled_at ON users
        WHEN OLD.disabled_at IS NULL AND NEW.disabled_at IS NOT NULL AND
        (SELECT role FROM user_roles WHERE user_id=OLD.id)='admin' AND
        NOT EXISTS(SELECT 1 FROM users JOIN user_roles ON id=user_id
                   WHERE id<>OLD.id AND disabled_at IS NULL AND role='admin')
    BEGIN SELECT RAISE(ABORT,'cannot disable last administrator'); END;
    CREATE TRIGGER IF NOT EXISTS user_inherit_role AFTER INSERT ON users
    BEGIN
        INSERT INTO user_roles(user_id,role) VALUES (NEW.id,
          CASE WHEN EXISTS(SELECT 1 FROM user_roles) THEN 'operator' ELSE 'admin' END);
    END;
    ",
    )?;
    Ok(())
}
#[cfg(test)]
pub async fn init(db: &Database) -> anyhow::Result<()> {
    db.write(init_db).await?;
    Ok(())
}

pub fn role(c: &Connection, uid: &str) -> CoreResult<String> {
    c.query_row("SELECT role FROM user_roles JOIN users ON users.id=user_roles.user_id WHERE user_id=? AND disabled_at IS NULL",[uid],|r|r.get(0)).optional()?.ok_or_else(||CoreError::Unauthorized("inactive user".into()))
}
fn protect_last(c: &Connection, uid: &str) -> CoreResult<()> {
    if role(c,uid)?=="admin" && !c.query_row("SELECT EXISTS(SELECT 1 FROM user_roles JOIN users ON users.id=user_roles.user_id WHERE user_id!=? AND role='admin' AND disabled_at IS NULL)",[uid],|r|r.get::<_,bool>(0))? {
        return Err(CoreError::Conflict("cannot remove the last active administrator".into()))
    }
    Ok(())
}
pub fn set_role(c: &Connection, uid: &str, r: &str) -> CoreResult<()> {
    if !matches!(r, "admin" | "operator" | "viewer") {
        return Err(CoreError::Validation("unknown role".into()));
    }
    if r != "admin" {
        protect_last(c, uid)?;
    }
    if c.execute(
        "UPDATE user_roles SET role=? WHERE user_id=?",
        params![r, uid],
    )? == 0
    {
        return Err(CoreError::NotFound("user".into()));
    }
    Ok(())
}
pub fn grant(c: &Connection, uid: &str, pid: &str, r: Option<&str>) -> CoreResult<()> {
    let p = queries::get_project(c, pid)?.ok_or_else(|| CoreError::NotFound("project".into()))?;
    match r {
        Some(v @ ("viewer" | "operator")) => {
            role(c, uid)?;
            c.execute("INSERT INTO project_grants(project_id,user_id,role) VALUES(?,?,?) ON CONFLICT(project_id,user_id) DO UPDATE SET role=excluded.role",params![p.id,uid,v])?;
        }
        None => {
            c.execute(
                "DELETE FROM project_grants WHERE project_id=? AND user_id=?",
                params![p.id, uid],
            )?;
        }
        Some(_) => return Err(CoreError::Validation("invalid project grant".into())),
    }
    Ok(())
}
fn audit(
    c: &Connection,
    actor: &str,
    action: &str,
    subject: &str,
    pid: Option<&str>,
    r: Option<&str>,
) -> CoreResult<()> {
    c.execute("INSERT INTO access_audit(recorded,actor,action,subject,project_id,role) VALUES(?,?,?,?,?,?)",params![now_ms(),actor,action,subject,pid,r])?;
    Ok(())
}

/// Both the user grant and the API token's project bound must permit the operation.
pub fn allows(c: &Connection, u: &AuthUser, pid: &str, write: bool) -> CoreResult<bool> {
    if u.projects
        .as_ref()
        .is_some_and(|ids| !ids.iter().any(|x| x == pid))
    {
        return Ok(false);
    }
    let r = role(c, &u.user_id)?;
    if r == "admin" {
        return Ok(true);
    }
    if write && r != "operator" {
        return Ok(false);
    }
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM project_grants WHERE user_id=? AND project_id=? AND (?=0 OR role='operator'))",params![u.user_id,pid,write],|r|r.get(0))?)
}
pub fn filter_projects(
    c: &Connection,
    u: &AuthUser,
    projects: &mut Vec<Project>,
) -> CoreResult<()> {
    let mut yes = vec![];
    for p in projects.drain(..) {
        if allows(c, u, &p.id, false)? {
            yes.push(p)
        }
    }
    *projects = yes;
    Ok(())
}
pub fn check(s: &AppState, u: &AuthUser, pid: &str, write: bool) -> ApiResult<()> {
    if !s.db.read(|c| allows(c, u, pid, write))? {
        return Err(ApiError::forbidden("missing project grant"));
    }
    Ok(())
}

#[derive(Default)]
pub struct LocalKeys {
    control: Mutex<Option<(String, User)>>,
    address: Mutex<String>,
    bootstrap: Mutex<HashMap<String, (Instant, User)>>,
}
pub async fn owner(s: &AppState) -> CoreResult<User> {
    s.db.write(|c| {
        if queries::count_users(c)? == 0 {
            return queries::create_user(c, "owner", "!local-only");
        }
        for u in queries::list_users(c)? {
            if u.disabled_at.is_none() && role(c, &u.id)? == "admin" {
                return Ok(u);
            }
        }
        Err(CoreError::Unauthorized("no active administrator".into()))
    })
    .await
}
pub async fn bootstrap(s: &AppState) -> anyhow::Result<String> {
    anyhow::ensure!(s.loopback, "bootstrap requires loopback");
    let user = owner(s).await?;
    let raw = generate_api_token();
    let mut keys = s.ws_hub.local_keys.bootstrap.lock();
    keys.retain(|_, (exp, _)| Instant::now() < *exp);
    anyhow::ensure!(keys.len() < 32, "too many pending local sign-ins");
    keys.insert(
        sha256_hex(raw.as_bytes()),
        (Instant::now() + Duration::from_secs(120), user),
    );
    Ok(raw)
}
pub async fn write_control(s: &AppState, address: &str) -> anyhow::Result<()> {
    let user = owner(s).await?;
    let raw = generate_api_token();
    let dir = s.config.data_dir.join("control");
    std::fs::create_dir_all(&dir)?;
    anyhow::ensure!(
        dir.symlink_metadata()?.is_dir(),
        "invalid control directory"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let mut f = tempfile::NamedTempFile::new_in(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        f.as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    write!(f, "{}", json!({"address":address,"token":raw}))?;
    f.persist(dir.join("session.json"))?;
    *s.ws_hub.local_keys.address.lock() = address.to_string();
    *s.ws_hub.local_keys.control.lock() = Some((sha256_hex(raw.as_bytes()), user));
    Ok(())
}
pub fn control(s: &AppState, hash: &str) -> Option<User> {
    let key = s.ws_hub.local_keys.control.lock();
    key.as_ref()
        .filter(|(v, _)| v == hash)
        .map(|(_, u)| u.clone())
}
async fn login(State(s): State<AppState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let Some(token) = body.get("bootstrap").and_then(Value::as_str) else {
        let req = serde_json::from_value(body)
            .map_err(|_| ApiError::bad_request("expected username and password"))?;
        return api::auth_login(State(s), Json(req)).await;
    };
    if !s.loopback {
        return Err(ApiError::forbidden("local launch only"));
    }
    let (_, u) = s
        .ws_hub
        .local_keys
        .bootstrap
        .lock()
        .remove(&sha256_hex(token.as_bytes()))
        .filter(|(exp, _)| Instant::now() < *exp)
        .ok_or_else(|| ApiError::unauthorized("expired or already used launch link"))?;
    let raw = generate_api_token();
    let hash = sha256_hex(raw.as_bytes());
    let csrf = generate_api_token();
    let copy = csrf.clone();
    let uid = u.id.clone();
    s.db.write(move |c| {
        if role(c, &uid)? != "admin" {
            return Err(CoreError::Unauthorized("owner access changed".into()));
        }
        queries::create_session(
            c,
            &hash,
            &uid,
            "cookie",
            Some(&copy),
            Some(now_ms() + 14 * 86_400_000),
        )
    })
    .await?;
    let secure = if s.config.public_url.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    let cookie = format!(
        "{SESSION_COOKIE_NAME}={raw}; HttpOnly; SameSite=Strict; Path=/; Max-Age=1209600{secure}"
    );
    Ok((
        [(SET_COOKIE, cookie)],
        Json(json!({"user":{"id":u.id,"username":u.username,"role":"admin"},"csrf_token":csrf})),
    )
        .into_response())
}
#[derive(Deserialize)]
struct NewUser {
    username: String,
    password: String,
    role: String,
}
async fn create_user(
    user: AuthUser,
    State(s): State<AppState>,
    Json(input): Json<NewUser>,
) -> ApiResult<Json<Value>> {
    let name = input.username.trim().to_string();
    if name.is_empty()
        || name.len() > 128
        || input.password.len() < 10
        || input.password.len() > 4096
    {
        return Err(ApiError::bad_request(
            "username and a 10 to 4096 byte password are required",
        ));
    }
    let hash = tokio::task::spawn_blocking(move || crate::auth::hash_password(&input.password))
        .await
        .map_err(|_| ApiError::internal("password hashing failed"))?
        .map_err(ApiError::internal)?;
    Ok(Json(
        s.db.write(move |c| {
            if queries::get_user_by_username(c, &name)?.is_some() {
                return Err(CoreError::Conflict("username_taken".into()));
            }
            let u = queries::create_user(c, &name, &hash)?;
            set_role(c, &u.id, &input.role)?;
            audit(c, &user.user_id, "create", &u.id, None, Some(&input.role))?;
            Ok(json!({"id":u.id,"username":u.username,"role":input.role}))
        })
        .await?,
    ))
}
async fn users(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(s.db.read(|c|{
        let mut rows=c.prepare("SELECT users.id, username,role,disabled_at FROM users JOIN user_roles ON id=user_id ORDER BY created_at")?;
        let list=rows.query_map([],|r|Ok(json!({"id":r.get::<_,String>(0)?,"username":r.get::<_,String>(1)?,"role":r.get::<_,String>(2)?,"disabled_at":r.get::<_,Option<i64>>(3)?})))?.collect::<Result<Vec<_>,_>>()?;
        Ok(json!({"users":list}))
    })?))
}
async fn disable(
    user: AuthUser,
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let blocked = id.clone();
    s.db.write(move |c| {
        protect_last(c, &id)?;
        let name = c.query_row("SELECT username FROM users WHERE id=?", [&id], |r| {
            r.get::<_, String>(0)
        })?;
        queries::set_user_disabled(c, &name, true)?;
        audit(c, &user.user_id, "disable", &id, None, None)
    })
    .await?;
    invalidate(&s, &blocked);
    Ok(Json(json!({"ok":true})))
}
#[derive(Deserialize)]
struct Permission {
    user_id: String,
    role: Option<String>,
}
async fn assign(
    user: AuthUser,
    State(s): State<AppState>,
    Path(pid): Path<String>,
    Json(g): Json<Permission>,
) -> ApiResult<Json<Value>> {
    let revoke = if g.role.is_none() {
        Some((
            g.user_id.clone(),
            s.db.read(|c| queries::get_project(c, &pid))?.map(|p| p.id),
        ))
    } else {
        None
    };
    s.db.write(move |c| {
        grant(c, &g.user_id, &pid, g.role.as_deref())?;
        audit(
            c,
            &user.user_id,
            "grant",
            &g.user_id,
            Some(&pid),
            g.role.as_deref(),
        )
    })
    .await?;
    if let Some((uid, project)) = revoke {
        s.ws_hub.disconnect_user(&uid, project.as_deref());
    }
    Ok(Json(json!({"ok":true})))
}
async fn grants(State(s): State<AppState>, Path(pid): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(s.db.read(|c| {
        let p =
            queries::get_project(c, &pid)?.ok_or_else(|| CoreError::NotFound("project".into()))?;
        let mut q = c.prepare(
            "SELECT user_id,role FROM project_grants WHERE project_id=? ORDER BY user_id",
        )?;
        let list = q
            .query_map([p.id], |r| {
                Ok(json!({"user_id":r.get::<_,String>(0)?,"role":r.get::<_,String>(1)?}))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(json!({"grants":list}))
    })?))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/bootstrap", post(bootstrap_endpoint))
        .route("/sessions", post(login))
        .route(
            "/sessions/current",
            get(api::auth_me).delete(api::auth_logout),
        )
        .route("/users", get(users).post(create_user))
        .route("/users/:id", delete(disable))
        .route("/users/:id/password", axum::routing::put(change_password))
        .route("/users/:id/enable", post(enable))
        .route("/users/:id/role", axum::routing::put(change_role))
        .route(
            "/tokens",
            get(api::list_tokens).post(api::post_create_token),
        )
        .route("/tokens/:id", delete(api::revoke_token))
        .route("/projects/:project/grants", get(grants).put(assign))
        .route("/projects/:project/events", get(super::ws::events))
        .route(
            "/projects/:project/boxes/:box/links",
            get(links).post(issue),
        )
        .route("/projects/:project/boxes/:box/links/:id", delete(revoke))
        .route(
            "/projects/:project/boxes/:box/links/:id/rotate",
            post(rotate),
        )
}

fn lookup(c: &Connection, kind: &str, id: &str) -> CoreResult<(String, Option<String>)> {
    let query=match kind {
        "projects"=>return queries::get_project(c,id)?.map(|p|(p.id,None)).ok_or_else(||CoreError::NotFound("project".into())),
        "archived"=>"SELECT id,NULL FROM projects WHERE id=? AND archived_at IS NOT NULL",
        "boxes"=>"SELECT project_id,id FROM boxes WHERE id=?",
        "generations"=>"SELECT project_id,box_id FROM generations WHERE id=?",
        "executions"|"runs"=>"SELECT project_id,box_id FROM executions WHERE id=?",
        "files"=>"SELECT g.project_id,f.box_id FROM files f JOIN generations g ON f.generation_id=g.id WHERE f.id=?",
        "capabilities"|"links"=>"SELECT project_id,box_id FROM capabilities WHERE id=?",
        "edges"=>"SELECT project_id,NULL FROM edges WHERE id=?",
        _=>return Err(CoreError::Unauthorized("unknown object type".into())),
    };
    c.query_row(query, [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?
        .ok_or_else(|| CoreError::NotFound(kind.into()))
}

/// Classify by the *matched route*, never by an untrusted prefix or query string.
/// Check both IDs in e.g. boxes/A/runs/B so a path cannot cross a grant.
pub async fn authorize(s: &AppState, parts: &mut Parts, pattern: &str) -> ApiResult<()> {
    let user = AuthUser::from_request_parts(parts, s).await?;
    let v2 = pattern.starts_with("/api/v2/");
    let path = pattern
        .strip_prefix("/api/v2/")
        .or_else(|| pattern.strip_prefix("/api/"))
        .unwrap_or(pattern);
    let seg = path.split('/').collect::<Vec<_>>();
    let first = seg[0];
    let method = &parts.method;
    let read = matches!(method, &Method::GET | &Method::HEAD);
    let post_query = method == Method::POST
        && matches!(
            seg.as_slice(),
            ["projects", _, "summaries" | "inspect" | "diff" | "exports"]
                | ["projects", _, "views", _, "query"]
                | ["projects", _, "boxes", _, "preview"]
                | ["boxes", _, "preview"]
        );
    let private_chat = v2
        && (matches!(
            seg.as_slice(),
            ["projects", _, "threads" | "turns" | "preferences", ..]
        ));
    let write = !read && !post_query && !private_chat;
    let admin = matches!(
        first,
        "users"
            | "secrets"
            | "tokens"
            | "backups"
            | "resume"
            | "prunes"
            | "engine"
            | "imports"
            | "/metrics"
    ) || matches!(path, "/metrics" | "projects/import")
        || (first == "templates" && !read)
        || matches!(seg.as_slice(), ["projects", _, "grants", ..])
        || (!read && matches!(seg.as_slice(), ["projects", _, "ai-policy"]))
        || (first == "projects" && seg.len() == 1 && !read);
    if admin && !user.is_admin() {
        return Err(ApiError::forbidden("host administrator required"));
    }
    if first == "control" {
        let hash = parts
            .headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "))
            .map(|s| sha256_hex(s.as_bytes()))
            .unwrap_or_default();
        if !s.loopback || control(s, &hash).is_none() {
            return Err(ApiError::forbidden("local control required"));
        }
    }
    let mut target = None::<String>;
    if matches!(
        first,
        "projects" | "boxes" | "edges" | "generations" | "files" | "capabilities" | "executions"
    ) {
        let ids = Path::<HashMap<String, String>>::from_request_parts(parts, s)
            .await
            .map_err(|_| ApiError::bad_request("invalid identifier"))?
            .0;
        let mut target_box = None;
        for pair in seg.windows(2) {
            if !matches!(
                pair[0],
                "projects"
                    | "boxes"
                    | "edges"
                    | "generations"
                    | "files"
                    | "capabilities"
                    | "executions"
                    | "runs"
                    | "links"
            ) {
                continue;
            }
            let Some(id) = pair[1].strip_prefix(':').and_then(|k| ids.get(k)) else {
                continue;
            };
            // The target may exist only in a historic definition or on a branch.
            // Evaluation resolves it inside the selected project's own graph.
            if v2
                && target.is_some()
                && pair[0] == "boxes"
                && matches!(seg.last(), Some(&"tests" | &"preview"))
            {
                continue;
            }
            // An archived project is hidden from every route except its own restore.
            let kind = if matches!(seg.as_slice(), ["projects", _, "restore"]) {
                "archived"
            } else {
                pair[0]
            };
            let (pid, b) = s.db.read(|c| lookup(c, kind, id))?;
            if target.as_ref().is_some_and(|x| x != &pid)
                || (b.is_some() && target_box.is_some() && b != target_box)
            {
                return Err(ApiError::not_found(
                    "object is outside the requested project or box",
                ));
            }
            target = Some(pid);
            if b.is_some() {
                target_box = b
            }
        }
        if let Some(pid) = target {
            check(s, &user, &pid, write)?
        }
        if v2 {
            let scope = if !read && seg.last() == Some(&"cancel") && seg.contains(&"executions") {
                "runs:cancel"
            } else if !read && matches!(seg.last(), Some(&"runs" | &"retry" | &"submit")) {
                "runs:trigger"
            } else if write {
                "projects:write"
            } else {
                "projects:read"
            };
            user.require_scope(scope)?;
        }
    }
    parts.extensions.insert(user);
    Ok(())
}

async fn bootstrap_endpoint(
    State(s): State<AppState>,
    headers: axum::http::HeaderMap,
) -> ApiResult<Json<Value>> {
    let hash = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|v| sha256_hex(v.as_bytes()))
        .unwrap_or_default();
    if !s.loopback || control(&s, &hash).is_none() {
        return Err(ApiError::forbidden("local control token required"));
    }
    let token = bootstrap(&s)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let addr = s.ws_hub.local_keys.address.lock().clone();
    Ok(Json(
        json!({"url":format!("http://{addr}/#bootstrap={token}"),"bootstrap":token}),
    ))
}

async fn links(
    u: AuthUser,
    Path((_, b)): Path<(String, String)>,
    s: State<AppState>,
) -> ApiResult<Json<Value>> {
    api::box_links(u, Path(b), s).await
}
async fn issue(
    u: AuthUser,
    Path((_, b)): Path<(String, String)>,
    s: State<AppState>,
    body: Json<api::CreateCapReq>,
) -> ApiResult<Json<Value>> {
    api::new_link(u, Path(b), s, body).await
}
async fn rotate(
    u: AuthUser,
    Path((_, b, id)): Path<(String, String, String)>,
    s: State<AppState>,
) -> ApiResult<Json<Value>> {
    api::rotate_link(u, Path((b, id)), s).await
}
async fn revoke(
    u: AuthUser,
    Path((_, b, id)): Path<(String, String, String)>,
    s: State<AppState>,
) -> ApiResult<Json<Value>> {
    api::delete_link(u, Path((b, id)), s).await
}

#[derive(Deserialize)]
struct Password {
    password: String,
}
#[derive(Deserialize)]
struct Role {
    role: String,
}

fn invalidate(s: &AppState, id: &str) {
    s.ws_hub
        .local_keys
        .bootstrap
        .lock()
        .retain(|_, (_, u)| u.id != id);
    s.ws_hub.disconnect_user(id, None);
}
fn invalidate_sessions(c: &Connection, uid: &str) -> CoreResult<()> {
    c.execute(
        "UPDATE sessions SET revoked_at=? WHERE user_id=? AND revoked_at IS NULL",
        params![now_ms(), uid],
    )?;
    Ok(())
}

async fn change_password(
    u: AuthUser,
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<Password>,
) -> ApiResult<Json<Value>> {
    if !(10..=4096).contains(&req.password.len()) {
        return Err(ApiError::bad_request("expected a 10 to 4096 byte password"));
    }
    let hash = tokio::task::spawn_blocking(move || crate::auth::hash_password(&req.password))
        .await
        .map_err(|_| ApiError::internal("password hashing failed"))?
        .map_err(ApiError::internal)?;
    let uid = id.clone();
    s.db.write(move |c| {
        if c.execute(
            "UPDATE users SET password_hash=? WHERE id=?",
            params![hash, uid],
        )? == 0
        {
            return Err(CoreError::NotFound("user".into()));
        }
        invalidate_sessions(c, &uid)?;
        audit(c, &u.user_id, "password", &uid, None, None)
    })
    .await?;
    invalidate(&s, &id);
    Ok(Json(json!({"ok":true,"id":id})))
}
async fn enable(
    u: AuthUser,
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    s.db.write(move |c| {
        if c.execute("UPDATE users SET disabled_at=NULL WHERE id=?", [&id])? == 0 {
            return Err(CoreError::NotFound("user".into()));
        }
        audit(c, &u.user_id, "enable", &id, None, None)
    })
    .await?;
    Ok(Json(json!({"ok":true})))
}
async fn change_role(
    u: AuthUser,
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<Role>,
) -> ApiResult<Json<Value>> {
    let uid = id.clone();
    s.db.write(move |c| {
        set_role(c, &uid, &req.role)?;
        invalidate_sessions(c, &uid)?;
        audit(c, &u.user_id, "role", &uid, None, Some(&req.role))
    })
    .await?;
    invalidate(&s, &id);
    Ok(Json(json!({"ok":true,"id":id})))
}
