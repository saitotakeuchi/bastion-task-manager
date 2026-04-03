use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use serde::Deserialize;

use crate::error::AppError;
use crate::response::ApiResponse;
use crate::routes::tasks::request_id_from_headers;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct StatsQuery {
    #[serde(default)]
    pub project_id: Option<String>,
}

/// GET /api/v1/stats
pub async fn get_stats(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<StatsQuery>,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);
    let stats = state
        .store
        .get_task_stats(query.project_id.as_deref())
        .await
        .map_err(|e| AppError::new(e, rid))?;

    Ok(ApiResponse::ok(stats))
}
