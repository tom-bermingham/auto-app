pub mod api;
pub mod embed;
pub mod public;

use crate::state::AppState;
use crate::ws::ws_project_handler;
use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, patch, post};
use axum::Router;
use tower_http::trace::TraceLayer;

pub fn build_router(state: AppState) -> Router {
    let max_body = (state.config.max_upload_bytes as usize).saturating_add(1024 * 1024);

    Router::new()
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
        .route("/api/templates/:slug/instantiate", post(api::post_instantiate_template))
        // Projects & Graph
        .route("/api/projects", get(api::list_projects).post(api::create_project))
        .route("/api/projects/import", post(api::import_project))
        .route("/api/projects/:id", patch(api::patch_project).delete(api::delete_project))
        .route("/api/projects/:id/graph", get(api::get_project_graph))
        .route("/api/projects/:id/boxes", post(api::create_box))
        .route("/api/projects/:id/edges", post(api::create_edge))
        .route("/api/projects/:id/events", get(api::list_project_events))
        .route("/api/projects/:id/export", get(api::export_project))
        // Boxes, Runs, HITL, Preview, Assets, Generations
        .route("/api/boxes/:id", get(api::get_box_detail).patch(api::patch_box).delete(api::delete_box))
        .route("/api/boxes/:id/runs", post(api::run_box_json))
        .route("/api/boxes/:id/runs/form", post(api::run_box_multipart))
        .route("/api/boxes/:id/runs/:run_id/submit", post(api::submit_hitl_json))
        .route("/api/boxes/:id/runs/:run_id/submit-form", post(api::submit_hitl_multipart))
        .route("/api/boxes/:id/runs/:run_id/retry-exact", post(api::retry_exact_run))
        .route("/api/boxes/:id/runs/:run_id/cancel", post(api::cancel_run))
        .route("/api/boxes/:id/preview", post(api::preview_transform_box))
        .route("/api/boxes/:id/assets", get(api::list_box_assets).post(api::upload_box_assets))
        .route("/api/boxes/:id/assets/commit", post(api::commit_box_assets))
        .route("/api/boxes/:id/assets/:asset_name", delete(api::delete_box_asset))
        .route("/api/boxes/:id/generations", get(api::list_generations))
        .route("/api/boxes/:id/generations/:gen_id/files/:file_id/download", get(api::download_generation_file))
        // Edges
        .route("/api/edges/:id", patch(api::patch_edge).delete(api::delete_edge))
        // Capabilities
        .route("/api/capabilities", post(api::create_box_capability))
        .route("/api/capabilities/:id/rotate", post(api::rotate_capability))
        .route("/api/capabilities/:id/revoke", post(api::revoke_capability))
        // Secrets Vault & API Tokens
        .route("/api/secrets", get(api::list_secrets).post(api::upsert_secret))
        .route("/api/secrets/:name", delete(api::delete_secret))
        .route("/api/tokens", get(api::list_tokens).post(api::post_create_token))
        // Engine Diagnostics & GC
        .route("/api/engine/stats", get(api::get_engine_stats))
        .route("/api/engine/gc", post(api::trigger_gc))
        // Bidirectional Binary WebSocket
        .route("/ws/projects/:id", get(ws_project_handler))
        // Public Capability Endpoints (No operator auth)
        .route("/p/:token", get(public::get_public_root))
        .route("/p/:token/:slot", get(public::get_public_slot))
        .route("/f/:token", get(public::get_public_form_page))
        .route("/api/public/forms/:token", get(public::get_public_form_schema))
        .route("/f/:token/submit", post(public::submit_public_form))
        // Embedded Frontend SPA Fallback
        .fallback(embed::serve_embedded_spa)
        .layer(DefaultBodyLimit::max(max_body))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
