use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::Json;

use bastion_core::error::BastionError;
use bastion_core::models::CreateFeedback;

use crate::error::AppError;
use crate::extractors::agent::AuthenticatedAgent;
use crate::response::ApiResponse;
use crate::routes::tasks::request_id_from_headers;
use crate::state::AppState;

/// POST /api/v1/feedback
pub async fn create_feedback(
    State(state): State<AppState>,
    headers: HeaderMap,
    AuthenticatedAgent(agent): AuthenticatedAgent,
    Json(input): Json<CreateFeedback>,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);
    let entry = state
        .store
        .create_feedback(input, Some(agent.id))
        .await
        .map_err(|e| AppError::new(e, rid))?;
    Ok((StatusCode::CREATED, Json(ApiResponse { data: entry })))
}

/// GET /api/v1/feedback
pub async fn list_feedback(
    State(state): State<AppState>,
    headers: HeaderMap,
    AuthenticatedAgent(_agent): AuthenticatedAgent,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);
    let entries = state
        .store
        .list_feedback()
        .await
        .map_err(|e| AppError::new(e, rid))?;
    Ok(Json(ApiResponse { data: entries }))
}

/// DELETE /api/v1/feedback
pub async fn clear_feedback(
    State(state): State<AppState>,
    headers: HeaderMap,
    AuthenticatedAgent(agent): AuthenticatedAgent,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);
    if !agent.role.is_admin() {
        return Err(AppError {
            inner: BastionError::PermissionDenied("Admin access required".into()),
            request_id: rid,
            status_override: Some(StatusCode::FORBIDDEN),
            code_override: Some("FORBIDDEN"),
        });
    }
    let count = state
        .store
        .clear_feedback()
        .await
        .map_err(|e| AppError::new(e, rid))?;
    Ok(Json(ApiResponse {
        data: serde_json::json!({"cleared": count}),
    }))
}
