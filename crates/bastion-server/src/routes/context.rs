use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::Json;
use serde::{Deserialize, Serialize};

use bastion_core::context::{ContextQuery, SearchResult, StoreContextInput, StoredChunk};
use bastion_core::models::TaskId;

use crate::error::AppError;
use crate::extractors::agent::AuthenticatedAgent;
use crate::response::ApiResponse;
use crate::routes::tasks::request_id_from_headers;
use crate::state::AppState;

/// POST /api/v1/context — store context
#[derive(Debug, Deserialize)]
pub struct StoreContextRequest {
    pub content: String,
    pub content_type: Option<String>,
    pub task_id: Option<String>,
    pub project_id: Option<String>,
    pub title: Option<String>,
    #[serde(default)]
    pub source_metadata: Option<serde_json::Value>,
}

#[derive(Debug, Serialize)]
pub struct StoredChunkResponse {
    pub id: String,
    pub content_type: String,
    pub content: String,
    pub project_id: Option<String>,
    pub task_id: Option<String>,
    pub created_at: String,
}

impl From<StoredChunk> for StoredChunkResponse {
    fn from(c: StoredChunk) -> Self {
        Self {
            id: c.id.to_string(),
            content_type: c.content_type,
            content: c.content,
            project_id: c.project_id,
            task_id: c.task_id,
            created_at: c.created_at.to_rfc3339(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct SearchResultResponse {
    pub id: String,
    pub task_id: Option<String>,
    pub project_id: Option<String>,
    pub content_type: String,
    pub content: String,
    pub relevance_score: f64,
    pub created_at: String,
}

impl From<SearchResult> for SearchResultResponse {
    fn from(r: SearchResult) -> Self {
        Self {
            id: r.id.to_string(),
            task_id: r.task_id.map(|t| t.0.to_string()),
            project_id: r.project_id,
            content_type: r.content_type,
            content: r.content,
            relevance_score: r.relevance_score,
            created_at: r.created_at.to_rfc3339(),
        }
    }
}

fn get_context_service<'a>(state: &'a AppState, rid: &str) -> Result<&'a bastion_core::context::ContextService, AppError> {
    state
        .context_service
        .as_deref()
        .ok_or_else(|| AppError::not_found("RAG module not enabled".into(), rid.to_string()))
}

/// POST /api/v1/context
pub async fn store_context(
    State(state): State<AppState>,
    headers: HeaderMap,
    AuthenticatedAgent(agent): AuthenticatedAgent,
    Json(input): Json<StoreContextRequest>,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);
    let svc = get_context_service(&state, &rid)?;

    let task_id = input
        .task_id
        .as_deref()
        .map(|s| {
            s.parse::<ulid::Ulid>()
                .map(TaskId)
                .map_err(|_| {
                    AppError::new(
                        bastion_core::error::BastionError::Validation(format!(
                            "Invalid task_id: {}",
                            s
                        )),
                        rid.clone(),
                    )
                })
        })
        .transpose()?;

    let store_input = StoreContextInput {
        content: input.content,
        content_type: input.content_type,
        task_id,
        project_id: input.project_id,
        title: input.title,
        source_metadata: input.source_metadata.unwrap_or(serde_json::json!({})),
    };

    let stored: Vec<StoredChunk> = svc
        .store_context(store_input, Some(agent.id))
        .await
        .map_err(|e| AppError::new(e, rid.clone()))?;

    let response: Vec<StoredChunkResponse> = stored.into_iter().map(Into::into).collect();
    Ok((StatusCode::CREATED, Json(ApiResponse { data: response })))
}

/// POST /api/v1/context/query
#[derive(Debug, Deserialize)]
pub struct QueryContextRequest {
    pub query: String,
    pub task_id: Option<String>,
    pub project_id: Option<String>,
    #[serde(default = "default_query_limit")]
    pub limit: usize,
}

fn default_query_limit() -> usize {
    5
}

pub async fn query_context(
    State(state): State<AppState>,
    headers: HeaderMap,
    AuthenticatedAgent(_agent): AuthenticatedAgent,
    Json(input): Json<QueryContextRequest>,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);
    let svc = get_context_service(&state, &rid)?;

    let task_id = input
        .task_id
        .as_deref()
        .map(|s| {
            s.parse::<ulid::Ulid>()
                .map(TaskId)
                .map_err(|_| {
                    AppError::new(
                        bastion_core::error::BastionError::Validation(format!(
                            "Invalid task_id: {}",
                            s
                        )),
                        rid.clone(),
                    )
                })
        })
        .transpose()?;

    let query = ContextQuery {
        query: input.query,
        task_id,
        project_id: input.project_id,
        limit: input.limit,
    };

    let results: Vec<SearchResult> = svc
        .query_context(query)
        .await
        .map_err(|e| AppError::new(e, rid.clone()))?;

    let response: Vec<SearchResultResponse> = results.into_iter().map(Into::into).collect();
    Ok(ApiResponse::ok(response))
}

/// GET /api/v1/context/:id
pub async fn get_context(
    State(state): State<AppState>,
    headers: HeaderMap,
    AuthenticatedAgent(_agent): AuthenticatedAgent,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);
    let svc = get_context_service(&state, &rid)?;

    let ulid = id
        .parse::<ulid::Ulid>()
        .map_err(|_| {
            AppError::new(
                bastion_core::error::BastionError::Validation(format!("Invalid ID: {}", id)),
                rid.clone(),
            )
        })?;

    let chunk: Option<StoredChunk> = svc
        .get_chunk(ulid)
        .await
        .map_err(|e| AppError::new(e, rid.clone()))?;

    match chunk {
        Some(c) => {
            let response = StoredChunkResponse::from(c);
            Ok(ApiResponse::ok(response))
        }
        None => Err(AppError::not_found(
            format!("Context chunk '{}' not found", id),
            rid,
        )),
    }
}

/// DELETE /api/v1/context/:id
pub async fn delete_context(
    State(state): State<AppState>,
    headers: HeaderMap,
    AuthenticatedAgent(_agent): AuthenticatedAgent,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);
    let svc = get_context_service(&state, &rid)?;

    let ulid = id
        .parse::<ulid::Ulid>()
        .map_err(|_| {
            AppError::new(
                bastion_core::error::BastionError::Validation(format!("Invalid ID: {}", id)),
                rid.clone(),
            )
        })?;

    let deleted: bool = svc
        .delete_by_id(ulid)
        .await
        .map_err(|e| AppError::new(e, rid.clone()))?;

    if deleted {
        Ok(ApiResponse::ok(serde_json::json!({
            "id": id,
            "deleted": true,
        })))
    } else {
        Err(AppError::not_found(
            format!("Context chunk '{}' not found", id),
            rid,
        ))
    }
}
