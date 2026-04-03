use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::Json;
use serde::{Deserialize, Serialize};

use bastion_core::error::BastionError;
use bastion_core::models::{CreateTask, TaskFilter, TaskId, UpdateTask};

use crate::error::AppError;
use crate::extractors::agent::AuthenticatedAgent;
use crate::extractors::pagination::Pagination;
use crate::response::{ApiResponse, PaginatedResponse};
use crate::state::AppState;

/// Extract the x-request-id set by the middleware, or fall back.
pub fn request_id_from_headers(headers: &HeaderMap) -> String {
    headers
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("unknown")
        .to_string()
}

/// Query params for list endpoint (pagination + filters).
#[derive(Debug, Deserialize)]
pub struct TaskListQuery {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub specialization: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub claimed_by: Option<String>,
    #[serde(default)]
    pub search: Option<String>,
    #[serde(default)]
    pub sort: Option<String>,
    #[serde(default)]
    pub order: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
    #[serde(default)]
    pub offset: Option<i64>,
}

/// POST /api/v1/tasks
pub async fn create_task(
    State(state): State<AppState>,
    headers: HeaderMap,
    AuthenticatedAgent(agent): AuthenticatedAgent,
    Json(input): Json<CreateTask>,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);
    require_mutate(&agent, &rid)?;

    let task = state
        .store
        .create_task(input, Some(agent.id))
        .await
        .map_err(|e| AppError::new(e, rid.clone()))?;

    Ok((StatusCode::CREATED, Json(ApiResponse { data: task })))
}

/// GET /api/v1/tasks
pub async fn list_tasks(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TaskListQuery>,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);
    let pagination = Pagination {
        limit: query.limit,
        offset: query.offset,
    };

    let filter = TaskFilter {
        status: query.status.clone(),
        specialization: query.specialization.clone(),
        project_id: query.project_id.clone(),
        claimed_by: query.claimed_by.clone(),
        search: query.search.clone(),
        sort: query.sort,
        order: query.order,
        limit: Some(pagination.effective_limit()),
        offset: Some(pagination.effective_offset()),
        ..Default::default()
    };

    let count_filter = TaskFilter {
        status: query.status,
        specialization: query.specialization,
        project_id: query.project_id,
        claimed_by: query.claimed_by,
        search: query.search,
        ..Default::default()
    };
    let total = state
        .store
        .count_tasks(&count_filter)
        .await
        .map_err(|e| AppError::new(e, rid.clone()))?;

    let tasks = state
        .store
        .list_tasks(filter)
        .await
        .map_err(|e| AppError::new(e, rid.clone()))?;

    Ok(PaginatedResponse {
        data: tasks,
        pagination: pagination.meta(total),
    })
}

/// GET /api/v1/tasks/:id
pub async fn get_task(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);
    let task_id = parse_task_id(&id, &rid)?;
    let task = state
        .store
        .get_task(task_id)
        .await
        .map_err(|e| AppError::new(e, rid.clone()))?
        .ok_or_else(|| {
            AppError::new(
                bastion_core::error::BastionError::TaskNotFound(id),
                rid.clone(),
            )
        })?;

    Ok(ApiResponse::ok(task))
}

/// PATCH /api/v1/tasks/:id
pub async fn update_task(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    AuthenticatedAgent(agent): AuthenticatedAgent,
    Json(input): Json<UpdateTask>,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);
    require_mutate(&agent, &rid)?;
    let task_id = parse_task_id(&id, &rid)?;
    let task = state
        .store
        .update_task(task_id, input, Some(agent.id))
        .await
        .map_err(|e| AppError::new(e, rid.clone()))?;

    Ok(ApiResponse::ok(task))
}

/// DELETE /api/v1/tasks/:id
#[derive(Serialize)]
pub struct DeleteResponse {
    pub id: String,
    pub deleted: bool,
}

pub async fn delete_task(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    AuthenticatedAgent(agent): AuthenticatedAgent,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);
    require_mutate(&agent, &rid)?;
    let task_id = parse_task_id(&id, &rid)?;
    state
        .store
        .delete_task(task_id)
        .await
        .map_err(|e| AppError::new(e, rid.clone()))?;

    Ok(ApiResponse::ok(DeleteResponse { id, deleted: true }))
}

/// POST /api/v1/tasks/:id/claim
#[derive(Debug, Deserialize)]
pub struct ClaimRequest {
    pub claimed_by: String,
}

pub async fn claim_task(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    AuthenticatedAgent(agent): AuthenticatedAgent,
    Json(input): Json<ClaimRequest>,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);
    require_mutate(&agent, &rid)?;
    let task_id = parse_task_id(&id, &rid)?;
    let agent_id = input.claimed_by.parse::<ulid::Ulid>().map(bastion_core::models::AgentId).map_err(|_| {
        AppError::new(
            BastionError::Validation(format!(
                "Invalid agent ID: '{}'",
                input.claimed_by
            )),
            rid.clone(),
        )
    })?;

    let task = state
        .store
        .claim_task_by_id(task_id, agent_id)
        .await
        .map_err(|e| AppError::new(e, rid.clone()))?;

    Ok(ApiResponse::ok(task))
}

/// PATCH /api/v1/tasks/:id/metadata
pub async fn merge_metadata(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    AuthenticatedAgent(agent): AuthenticatedAgent,
    Json(patch): Json<serde_json::Value>,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);
    require_mutate(&agent, &rid)?;
    let task_id = parse_task_id(&id, &rid)?;
    let task = state
        .store
        .merge_metadata(task_id, patch)
        .await
        .map_err(|e| AppError::new(e, rid.clone()))?;

    Ok(ApiResponse::ok(task))
}

fn require_mutate(agent: &bastion_core::models::Agent, request_id: &str) -> Result<(), AppError> {
    if !agent.role.can_mutate_tasks() {
        return Err(AppError {
            inner: BastionError::PermissionDenied("Insufficient permissions to modify tasks".into()),
            request_id: request_id.to_string(),
            status_override: Some(StatusCode::FORBIDDEN),
            code_override: Some("FORBIDDEN"),
        });
    }
    Ok(())
}

fn parse_task_id(id: &str, request_id: &str) -> Result<TaskId, AppError> {
    id.parse::<ulid::Ulid>().map(TaskId).map_err(|_| {
        AppError::new(
            BastionError::Validation(format!("Invalid task ID: '{}'", id)),
            request_id.to_string(),
        )
    })
}
