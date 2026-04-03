pub mod routes;
pub mod templates;
pub mod view_models;

use askama::Template;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "static/"]
struct StaticAssets;

pub fn static_handler() -> Router {
    Router::new().route("/{*path}", get(serve_static))
}

async fn serve_static(
    axum::extract::Path(path): axum::extract::Path<String>,
) -> Response {
    match StaticAssets::get(&path) {
        Some(file) => {
            let mime = mime_guess::from_path(&path).first_or_octet_stream();
            let body = file.data.to_vec();
            Response::builder()
                .header("content-type", mime.as_ref())
                .header("cache-control", "public, max-age=3600")
                .body(axum::body::Body::from(body))
                .unwrap()
        }
        None => Response::builder()
            .status(404)
            .body(axum::body::Body::from("Not Found"))
            .unwrap(),
    }
}

/// Renders an askama template into an HTML response.
pub fn render_template<T: Template>(tmpl: &T) -> Response {
    match tmpl.render() {
        Ok(html) => Html(html).into_response(),
        Err(e) => {
            tracing::error!("Template render error: {}", e);
            (StatusCode::INTERNAL_SERVER_ERROR, "Template error").into_response()
        }
    }
}
