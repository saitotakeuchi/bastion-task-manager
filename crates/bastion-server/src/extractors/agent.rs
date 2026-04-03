use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;

use bastion_core::models::agent::Agent;

use crate::response::{ApiErrorBody, ApiErrorDetail};

/// Extractor that pulls the authenticated Agent from request extensions.
/// The auth middleware must have run first to insert the Agent.
pub struct AuthenticatedAgent(pub Agent);

impl<S: Send + Sync> FromRequestParts<S> for AuthenticatedAgent {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<Agent>()
            .cloned()
            .map(AuthenticatedAgent)
            .ok_or_else(|| {
                let body = ApiErrorBody {
                    error: ApiErrorDetail {
                        code: "UNAUTHORIZED".to_string(),
                        message: "Authentication required".to_string(),
                        request_id: parts
                            .headers
                            .get("x-request-id")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("unknown")
                            .to_string(),
                    },
                };
                (StatusCode::UNAUTHORIZED, Json(body)).into_response()
            })
    }
}
