use axum::http::{header, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "../../web/dist"]
pub struct WebAssets;

pub async fn serve_embedded_spa(
    axum::extract::State(state): axum::extract::State<crate::state::AppState>,
    uri: Uri,
) -> Response {
    if state.headless || uri.path().starts_with("/api/") || uri.path().starts_with("/ws/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let raw_path = uri.path().trim_start_matches('/');
    let path = if raw_path.is_empty() {
        "index.html"
    } else {
        raw_path
    };

    if let Some(file) = WebAssets::get(path) {
        let mime = mime_guess::from_path(path).first_or_octet_stream();
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime.as_ref().to_string())],
            file.data,
        )
            .into_response();
    }

    // SPA client-side route fallback -> serve `index.html`
    if let Some(index) = WebAssets::get("index.html") {
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8".to_string())],
            index.data,
        )
            .into_response();
    }

    (StatusCode::NOT_FOUND, "Frontend bundle not found").into_response()
}
