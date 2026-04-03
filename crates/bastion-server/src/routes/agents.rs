use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;

use bastion_core::auth::api_key;
use bastion_core::error::BastionError;
use bastion_core::models::{AgentId, CreateAgent, Role, UpdateAgent};

use crate::error::AppError;
use crate::extractors::agent::AuthenticatedAgent;
use crate::response::ApiResponse;
use crate::routes::tasks::request_id_from_headers;
use crate::state::AppState;

/// POST /api/v1/agents/register — requires X-Registration-Token, NOT X-Api-Key
#[derive(Debug, Deserialize)]
pub struct RegisterRequest {
    pub name: String,
    pub role: Option<Role>,
    pub specializations: Option<Vec<String>>,
}

pub async fn register_agent(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<RegisterRequest>,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);

    // Validate registration token
    let token = headers
        .get("x-registration-token")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    let expected_token = state.config.auth.registration_token.as_deref();
    let token_valid = match (token.as_deref(), expected_token) {
        // Constant-time comparison via SHA-256: comparing hashes avoids timing side-channels
        (Some(provided), Some(expected)) => {
            api_key::hash_key_for_lookup(provided) == api_key::hash_key_for_lookup(expected)
        }
        _ => false,
    };
    if !token_valid {
        return Err(AppError {
            inner: BastionError::PermissionDenied(
                "Missing or invalid registration token".into(),
            ),
            request_id: rid,
            status_override: Some(StatusCode::UNAUTHORIZED),
            code_override: Some("UNAUTHORIZED"),
        });
    }

    // Validate input
    let name = input.name.trim().to_string();
    if name.is_empty() || name.len() > 255 {
        return Err(AppError::new(
            BastionError::Validation("Agent name must be 1-255 characters".into()),
            rid,
        ));
    }

    let agent_with_key = state
        .store
        .create_agent(CreateAgent {
            name,
            specializations: input.specializations,
            role: input.role,
        })
        .await
        .map_err(|e| AppError::new(e, rid.clone()))?;

    Ok((StatusCode::CREATED, Json(ApiResponse { data: agent_with_key })))
}

/// GET /api/v1/agents — admin only
pub async fn list_agents(
    State(state): State<AppState>,
    headers: HeaderMap,
    AuthenticatedAgent(agent): AuthenticatedAgent,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);
    require_admin(&agent, &rid)?;

    let agents = state
        .store
        .list_agents()
        .await
        .map_err(|e| AppError::new(e, rid))?;

    Ok(ApiResponse::ok(agents))
}

/// GET /api/v1/agents/:id — admin or self
pub async fn get_agent(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    AuthenticatedAgent(caller): AuthenticatedAgent,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);
    let agent_id = parse_agent_id(&id, &rid)?;

    // Admin or self
    if !caller.role.is_admin() && caller.id != agent_id {
        return Err(AppError {
            inner: BastionError::PermissionDenied("Admin access required".into()),
            request_id: rid,
            status_override: Some(StatusCode::FORBIDDEN),
            code_override: Some("FORBIDDEN"),
        });
    }

    let agent = state
        .store
        .get_agent(agent_id)
        .await
        .map_err(|e| AppError::new(e, rid.clone()))?
        .ok_or_else(|| AppError::new(BastionError::AgentNotFound(id), rid))?;

    Ok(ApiResponse::ok(agent))
}

/// PATCH /api/v1/agents/:id — admin only
pub async fn update_agent(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    AuthenticatedAgent(caller): AuthenticatedAgent,
    Json(input): Json<UpdateAgent>,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);
    require_admin(&caller, &rid)?;
    let agent_id = parse_agent_id(&id, &rid)?;

    let updated = state
        .store
        .update_agent(agent_id, input)
        .await
        .map_err(|e| AppError::new(e, rid))?;

    Ok(ApiResponse::ok(updated))
}

/// DELETE /api/v1/agents/:id — admin only, soft-delete
pub async fn delete_agent(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    AuthenticatedAgent(caller): AuthenticatedAgent,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);
    require_admin(&caller, &rid)?;
    let agent_id = parse_agent_id(&id, &rid)?;

    state
        .store
        .deactivate_agent(agent_id)
        .await
        .map_err(|e| AppError::new(e, rid))?;

    Ok(ApiResponse::ok(serde_json::json!({ "id": id, "deactivated": true })))
}

/// POST /api/v1/agents/:id/rotate-key — admin or self
pub async fn rotate_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    AuthenticatedAgent(caller): AuthenticatedAgent,
) -> Result<impl IntoResponse, AppError> {
    let rid = request_id_from_headers(&headers);
    let agent_id = parse_agent_id(&id, &rid)?;

    // Admin or self
    if !caller.role.is_admin() && caller.id != agent_id {
        return Err(AppError {
            inner: BastionError::PermissionDenied("Can only rotate your own key (or be admin)".into()),
            request_id: rid,
            status_override: Some(StatusCode::FORBIDDEN),
            code_override: Some("FORBIDDEN"),
        });
    }

    let agent_with_key = state
        .store
        .rotate_agent_key(agent_id)
        .await
        .map_err(|e| AppError::new(e, rid))?;

    Ok(ApiResponse::ok(agent_with_key))
}

fn require_admin(agent: &bastion_core::models::Agent, request_id: &str) -> Result<(), AppError> {
    if !agent.role.is_admin() {
        return Err(AppError {
            inner: BastionError::PermissionDenied("Admin access required".into()),
            request_id: request_id.to_string(),
            status_override: Some(StatusCode::FORBIDDEN),
            code_override: Some("FORBIDDEN"),
        });
    }
    Ok(())
}

fn parse_agent_id(id: &str, request_id: &str) -> Result<AgentId, AppError> {
    id.parse::<ulid::Ulid>().map(AgentId).map_err(|_| {
        AppError::new(
            BastionError::Validation(format!("Invalid agent ID: '{}'", id)),
            request_id.to_string(),
        )
    })
}
