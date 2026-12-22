pub mod api;
pub mod embed;
pub mod eval;
pub mod public;
mod receipts;
pub mod v2;

use crate::state::AppState;
use crate::ws::ws_project_handler;
use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, patch, post};
use axum::Router;
use axum::{
    extract::{MatchedPath, Request, State},
    http::{HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Clone)]
struct Guard {
    state: AppState,
    windows: Arc<Mutex<HashMap<String, (Instant, u32)>>>,
}

async fn guard(State(guard): State<Guard>, req: Request, next: Next) -> Response {
    let headers = req.headers();
    if guard.state.loopback {
        let host = headers
            .get("host")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<axum::http::uri::Authority>().ok());
        if !host.is_some_and(|a| matches!(a.host(), "localhost" | "127.0.0.1" | "[::1]")) {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    let path = req
        .extensions()
        .get::<MatchedPath>()
        .map(|m| m.as_str())
        .unwrap_or("");
    let public =
        path.starts_with("/p/") || path.starts_with("/f/") || path.starts_with("/api/public/");
    if public && guard.state.engine.is_restored_paused().unwrap_or(true) {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if !matches!(
        *req.method(),
        axum::http::Method::GET | axum::http::Method::HEAD
    ) {
        if headers
            .get("sec-fetch-site")
            .is_some_and(|s| s != "same-origin" && s != "none")
        {
            return StatusCode::FORBIDDEN.into_response();
        }
        if let Some(origin) = headers.get("origin") {
            let host = headers
                .get("host")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            let origin = origin.to_str().unwrap_or("");
            let trusted = guard.state.config.public_url.trim_end_matches('/');
            if origin.is_empty()
                || (origin != trusted
                    && (trusted.starts_with("https://") || origin != format!("http://{host}")))
            {
                return StatusCode::FORBIDDEN.into_response();
            }
        }
    }
    let login_path = path == "/api/auth/login"
        || (path == "/api/v2/sessions" && req.method() == axum::http::Method::POST);
    if public || login_path {
        let login = !public;
        let key = if login {
            "login".into()
        } else {
            let token = req
                .uri()
                .path()
                .split('/')
                .nth(if path.starts_with("/api/") { 4 } else { 2 })
                .unwrap_or("");
            if token.len() != 43
                || !token
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                return StatusCode::NOT_FOUND.into_response();
            }
            auto_core::vault::sha256_hex(token.as_bytes())
        };
        let mut windows = guard.windows.lock();
        let period = Duration::from_secs(60);
        if windows.len() >= 4096 {
            windows.retain(|_, (t, _)| t.elapsed() < period);
            if windows.len() >= 4096 && !windows.contains_key(&key) {
                return StatusCode::TOO_MANY_REQUESTS.into_response();
            }
        }
        let window = windows.entry(key).or_insert_with(|| (Instant::now(), 0));
        if window.0.elapsed() >= period {
            *window = (Instant::now(), 0)
        }
        if window.1 >= if login { 30 } else { 600 } {
            return StatusCode::TOO_MANY_REQUESTS.into_response();
        }
        window.1 += 1;
    }
    let no_cache = public || path.starts_with("/api/");
    let protected = (path.starts_with("/api/") || path == "/metrics")
        && !public
        && !login_path
        && !matches!(
            path,
            "/api/auth/status" | "/api/health/live" | "/api/health/ready" | "/api/v2/openapi.json"
        );
    let remember = protected && receipts::eligible(path, &req);
    let req = if protected {
        let template = path.to_owned();
        let (mut parts, body) = req.into_parts();
        if let Err(e) = crate::access::authorize(&guard.state, &mut parts, &template).await {
            return e.into_response();
        }
        Request::from_parts(parts, body)
    } else {
        req
    };
    let mut response = if remember {
        receipts::dispatch(&guard.state, req, next)
            .await
            .unwrap_or_else(IntoResponse::into_response)
    } else {
        next.run(req).await
    };
    let h = response.headers_mut();
    h.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    h.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    h.entry("content-security-policy").or_insert(HeaderValue::from_static("default-src 'self'; connect-src 'self' ws: wss:; img-src 'self' blob: data:; media-src 'self' blob:; frame-src 'self' blob:; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"));
    if no_cache {
        h.insert("cache-control", HeaderValue::from_static("no-store"));
    }
    response
}

pub fn build_router(state: AppState) -> Router {
    let max_body = state.config.max_upload_bytes as usize;

    Router::new()
        .nest(
            "/api/v2",
            v2::router()
                .merge(crate::access::router())
                .merge(eval::router()),
        )
        .route("/ws/v2/projects/:project", get(crate::ws::v2_upgrade))
        // Health & Prometheus
        .route("/api/health/live", get(api::health_live))
        .route("/api/health/ready", get(api::health_ready))
        .route("/metrics", get(api::prometheus_metrics))
        // Auth
        .route("/api/auth/status", get(api::auth_status))
        .route("/api/auth/login", post(api::auth_login))
        .route("/api/auth/logout", post(api::auth_logout))
        .route("/api/auth/me", get(api::auth_me))
        // App Catalog & Starter Templates
        .route("/api/apps", get(api::list_apps))
        .route("/api/templates", get(api::get_templates))
        .route(
            "/api/templates/:slug/instantiate",
            post(api::post_instantiate_template),
        )
        // Projects & Graph
        .route(
            "/api/projects",
            get(api::list_projects).post(api::create_project),
        )
        .route("/api/projects/import", post(api::import_project))
        .route(
            "/api/projects/:id",
            get(api::get_project)
                .patch(api::patch_project)
                .delete(api::delete_project),
        )
        .route(
            "/api/projects/:id/restore",
            axum::routing::post(api::restore_project),
        )
        .route(
            "/api/projects/:id/graph",
            get(api::get_project_graph).patch(api::patch_graph),
        )
        .route("/api/projects/:id/boxes", post(api::create_box))
        .route("/api/projects/:id/edges", post(api::create_edge))
        .route("/api/projects/:id/events", get(api::list_project_events))
        .route("/api/projects/:id/export", get(api::export_project))
        // Boxes, Runs, HITL, Preview, Assets, Generations
        .route(
            "/api/boxes/:id",
            get(api::get_box_detail)
                .patch(api::patch_box)
                .delete(api::delete_box),
        )
        .route("/api/boxes/:id/runs", post(api::run_box_json))
        .route("/api/boxes/:id/runs/form", post(api::run_box_multipart))
        .route(
            "/api/boxes/:id/runs/:run_id/submit",
            post(api::submit_hitl_json),
        )
        .route(
            "/api/boxes/:id/runs/:run_id/submit-form",
            post(api::submit_hitl_multipart),
        )
        .route(
            "/api/boxes/:id/runs/:run_id/retry-exact",
            post(api::retry_exact_run),
        )
        .route("/api/boxes/:id/runs/:run_id/cancel", post(api::cancel_run))
        .route("/api/boxes/:id/preview", post(api::preview_transform_box))
        .route(
            "/api/boxes/:id/assets",
            get(api::list_box_assets).post(api::upload_box_assets),
        )
        .route("/api/boxes/:id/assets/commit", post(api::commit_box_assets))
        .route(
            "/api/boxes/:id/assets/:asset_name",
            delete(api::delete_box_asset),
        )
        .route("/api/boxes/:id/generations", get(api::list_generations))
        .route("/api/generations/:id/files", get(api::generation_files))
        .route("/api/files/:id/content", get(api::content))
        .route("/api/executions/:id/cancel", post(api::execution_cancel))
        .route("/api/executions/:id/retry", post(api::execution_retry))
        .route("/api/executions/:id/submit", post(api::execution_submit))
        .route(
            "/api/boxes/:id/generations/:gen_id/files/:file_id/download",
            get(api::download_generation_file),
        )
        // Edges
        .route(
            "/api/edges/:id",
            patch(api::patch_edge).delete(api::delete_edge),
        )
        // Capabilities
        .route("/api/capabilities", post(api::create_box_capability))
        .route(
            "/api/boxes/:id/capabilities",
            get(api::box_links).post(api::new_link),
        )
        .route("/api/boxes/:id/capabilities/:cap", delete(api::delete_link))
        .route(
            "/api/boxes/:id/capabilities/:cap/rotate",
            post(api::rotate_link),
        )
        .route("/api/capabilities/:id/rotate", post(api::rotate_capability))
        .route("/api/capabilities/:id/revoke", post(api::revoke_capability))
        // Secrets Vault & API Tokens
        .route(
            "/api/secrets",
            get(api::list_secrets).post(api::upsert_secret),
        )
        .route("/api/secrets/:name", delete(api::delete_secret))
        .route(
            "/api/tokens",
            get(api::list_tokens).post(api::post_create_token),
        )
        .route("/api/tokens/:id", delete(api::revoke_token))
        // Engine Diagnostics & GC
        .route("/api/engine/stats", get(api::get_engine_stats))
        .route("/api/engine/gc", post(api::trigger_gc))
        // Bidirectional Binary WebSocket
        .route("/ws/projects/:id", get(ws_project_handler))
        // Public Capability Endpoints (No operator auth)
        .route("/p/:token", get(public::get_public_root))
        .route("/p/:token/:slot", get(public::get_public_slot))
        .route(
            "/f/:token",
            get(public::get_public_form_page).post(public::submit_public_form),
        )
        .route("/f/:token/schema", get(public::get_public_form_schema))
        .route(
            "/api/public/forms/:token",
            get(public::get_public_form_schema),
        )
        .route(
            "/api/public/forms/:token/inputs/:id",
            get(public::review_file),
        )
        .route("/f/:token/submit", post(public::submit_public_form))
        // Embedded Frontend SPA Fallback
        .fallback(embed::serve_embedded_spa)
        .layer(DefaultBodyLimit::max(max_body))
        .layer(middleware::from_fn_with_state(
            Guard {
                state: state.clone(),
                windows: Default::default(),
            },
            guard,
        ))
        .with_state(state)
}
