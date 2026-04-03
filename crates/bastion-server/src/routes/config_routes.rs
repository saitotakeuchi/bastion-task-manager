use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use serde::Serialize;

use bastion_core::engine::StatusValidator;

use crate::error::AppError;
use crate::response::ApiResponse;
use crate::state::AppState;

/// GET /api/v1/statuses
pub async fn list_statuses(
    State(state): State<AppState>,
) -> Result<impl IntoResponse, AppError> {
    let statuses = state.status_validator.all_statuses();
    Ok(ApiResponse::ok(statuses))
}

/// GET /api/v1/statuses/:key
pub async fn get_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(key): Path<String>,
) -> Result<impl IntoResponse, AppError> {
    let rid = crate::routes::tasks::request_id_from_headers(&headers);
    let status = state.status_validator.get_status(&key).ok_or_else(|| {
        AppError::not_found(format!("Status '{}' not found", key), rid)
    })?;

    Ok(ApiResponse::ok(status))
}

#[derive(Serialize)]
pub struct SpecializationInfo {
    pub key: String,
    pub label: String,
}

/// GET /api/v1/specializations
pub async fn list_specializations(
    State(state): State<AppState>,
) -> Result<impl IntoResponse, AppError> {
    let mut specs: Vec<SpecializationInfo> = state
        .config
        .specializations
        .iter()
        .map(|(key, entry)| SpecializationInfo {
            key: key.clone(),
            label: entry.label.clone(),
        })
        .collect();
    specs.sort_by(|a, b| a.key.cmp(&b.key));

    Ok(ApiResponse::ok(specs))
}
