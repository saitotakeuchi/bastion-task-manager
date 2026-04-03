use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;

use bastion_core::models::project::PlanNode;

use crate::error::AppError;
use crate::extractors::agent::AuthenticatedAgent;
use crate::response::ApiResponse;
use crate::routes::tasks::request_id_from_headers;
use crate::state::AppState;

/// POST /api/v1/projects/:id/plan
#[derive(Debug, Deserialize)]
pub struct CreatePlanRequest {
    pub tasks: Vec<PlanNode>,
}

pub async fn create_project_plan(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_id): Path<String>,
    AuthenticatedAgent(agent): AuthenticatedAgent,
    Json(input): Json<CreatePlanRequest>,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);
    require_mutate(&agent, &rid)?;

    let plan = bastion_core::models::project::ProjectPlan {
        project_id,
        tasks: input.tasks,
    };

    let tasks = state
        .store
        .create_project_plan(plan, Some(agent.id))
        .await
        .map_err(|e| AppError::new(e, rid.clone()))?;

    Ok((StatusCode::CREATED, Json(ApiResponse { data: tasks })))
}

/// GET /api/v1/projects
pub async fn list_projects(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);

    let projects = state
        .store
        .list_projects()
        .await
        .map_err(|e| AppError::new(e, rid))?;

    Ok(ApiResponse::ok(projects))
}

fn require_mutate(
    agent: &bastion_core::models::Agent,
    request_id: &str,
) -> Result<(), AppError> {
    if !agent.role.can_mutate_tasks() {
        return Err(AppError {
            inner: bastion_core::error::BastionError::PermissionDenied(
                "Insufficient permissions to create project plans".into(),
            ),
            request_id: request_id.to_string(),
            status_override: Some(StatusCode::FORBIDDEN),
            code_override: Some("FORBIDDEN"),
        });
    }
    Ok(())
}
