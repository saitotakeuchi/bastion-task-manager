use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;

use bastion_core::auth::api_key;

use crate::response::{ApiErrorBody, ApiErrorDetail};

/// Auth middleware: extracts X-Api-Key, looks up agent, verifies with argon2.
/// On success, inserts the Agent into request extensions.
pub async fn auth_middleware(
    State(state): State<crate::state::AppState>,
    mut request: Request<Body>,
    next: Next,
) -> Response {
    let request_id = request
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("unknown")
        .to_string();

    let api_key_header = request
        .headers()
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    let api_key_value = match api_key_header {
        Some(k) if !k.is_empty() => k,
        _ => {
            return auth_error(StatusCode::UNAUTHORIZED, "UNAUTHORIZED", "Missing X-Api-Key header", &request_id);
        }
    };

    // Compute SHA-256 lookup hash
    let lookup_hash = api_key::hash_key_for_lookup(&api_key_value);

    // Look up agent by hash
    let agent = match state.store.get_agent_by_key_lookup(&lookup_hash).await {
        Ok(Some(agent)) => agent,
        Ok(None) => {
            return auth_error(StatusCode::UNAUTHORIZED, "UNAUTHORIZED", "Invalid API key", &request_id);
        }
        Err(_) => {
            return auth_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "Failed to look up API key", &request_id);
        }
    };

    // Verify with argon2 (CPU-intensive, use spawn_blocking)
    let key_clone = api_key_value.clone();
    let hash_clone = agent.api_key_hash.clone();
    let verified = tokio::task::spawn_blocking(move || {
        api_key::verify_key(&key_clone, &hash_clone)
    })
    .await
    .unwrap_or(false);

    if !verified {
        return auth_error(StatusCode::UNAUTHORIZED, "UNAUTHORIZED", "Invalid API key", &request_id);
    }

    // Check active
    if !agent.active {
        return auth_error(StatusCode::FORBIDDEN, "FORBIDDEN", "Agent account is deactivated", &request_id);
    }

    // Update last_seen_at (fire and forget)
    let store = state.store.clone();
    let agent_id = agent.id;
    tokio::spawn(async move {
        let _ = store.update_agent_last_seen(agent_id).await;
    });

    // Insert agent into request extensions
    request.extensions_mut().insert(agent);

    next.run(request).await
}

fn auth_error(status: StatusCode, code: &str, message: &str, request_id: &str) -> Response {
    let body = ApiErrorBody {
        error: ApiErrorDetail {
            code: code.to_string(),
            message: message.to_string(),
            request_id: request_id.to_string(),
        },
    };
    (status, Json(body)).into_response()
}
