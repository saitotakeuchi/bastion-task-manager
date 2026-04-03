use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use serde::Deserialize;

use bastion_core::error::BastionError;
use bastion_core::models::AuditFilter;

use crate::error::AppError;
use crate::extractors::agent::AuthenticatedAgent;
use crate::response::ApiResponse;
use crate::routes::tasks::request_id_from_headers;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct AuditQuery {
    pub actor_id: Option<String>,
    pub action: Option<String>,
    pub resource_type: Option<String>,
    pub since: Option<String>,
    pub limit: Option<i64>,
}

/// GET /api/v1/audit — admin only, global audit log
pub async fn list_audit(
    State(state): State<AppState>,
    headers: HeaderMap,
    AuthenticatedAgent(caller): AuthenticatedAgent,
    Query(query): Query<AuditQuery>,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);

    if !caller.role.is_admin() {
        return Err(AppError {
            inner: BastionError::PermissionDenied("Admin access required".into()),
            request_id: rid,
            status_override: Some(axum::http::StatusCode::FORBIDDEN),
            code_override: Some("FORBIDDEN"),
        });
    }

    let since = query
        .since
        .as_deref()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.with_timezone(&chrono::Utc));

    let filter = AuditFilter {
        actor_id: query.actor_id,
        action: query.action,
        resource_type: query.resource_type,
        since,
        limit: query.limit,
    };

    let entries = state
        .store
        .list_audit(filter)
        .await
        .map_err(|e| AppError::new(e, rid))?;

    Ok(ApiResponse::ok(entries))
}

/// GET /api/v1/tasks/:id/audit — task-specific audit trail
pub async fn task_audit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    AuthenticatedAgent(_caller): AuthenticatedAgent,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);

    let filter = AuditFilter {
        resource_type: Some(format!("task:{}", id)),
        ..Default::default()
    };

    let entries = state
        .store
        .list_audit(filter)
        .await
        .map_err(|e| AppError::new(e, rid))?;

    Ok(ApiResponse::ok(entries))
}
