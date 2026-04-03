use axum::extract::rejection::JsonRejection;
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;

use bastion_core::error::BastionError;

use crate::response::{ApiErrorBody, ApiErrorDetail};

/// Server-level error that wraps BastionError and adds HTTP-specific behavior.
pub struct AppError {
    pub inner: BastionError,
    pub request_id: String,
    /// Optional override for the HTTP status code.
    pub status_override: Option<StatusCode>,
    /// Optional override for the error code string.
    pub code_override: Option<&'static str>,
}

impl AppError {
    pub fn new(err: BastionError, request_id: String) -> Self {
        Self {
            inner: err,
            request_id,
            status_override: None,
            code_override: None,
        }
    }

    /// Create a 404 Not Found error with a custom message.
    pub fn not_found(message: String, request_id: String) -> Self {
        Self {
            inner: BastionError::Internal(message),
            request_id,
            status_override: Some(StatusCode::NOT_FOUND),
            code_override: Some("NOT_FOUND"),
        }
    }

    fn status_code(&self) -> StatusCode {
        if let Some(s) = self.status_override {
            return s;
        }
        match &self.inner {
            BastionError::TaskNotFound(_) | BastionError::AgentNotFound(_) => StatusCode::NOT_FOUND,
            BastionError::NoClaimableTask => StatusCode::NOT_FOUND,
            BastionError::InvalidTransition { .. } | BastionError::Validation(_) => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
            BastionError::TaskBlocked(_) | BastionError::AlreadyClaimed(_) => StatusCode::CONFLICT,
            BastionError::SpecializationMismatch(_) | BastionError::PermissionDenied(_) => {
                StatusCode::FORBIDDEN
            }
            BastionError::Database(_) | BastionError::Config(_) | BastionError::Internal(_) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        }
    }

    fn error_code(&self) -> &str {
        if let Some(c) = self.code_override {
            return c;
        }
        match &self.inner {
            BastionError::TaskNotFound(_) => "TASK_NOT_FOUND",
            BastionError::AgentNotFound(_) => "AGENT_NOT_FOUND",
            BastionError::InvalidTransition { .. } => "INVALID_STATUS_TRANSITION",
            BastionError::TaskBlocked(_) => "TASK_UNAVAILABLE",
            BastionError::AlreadyClaimed(_) => "TASK_UNAVAILABLE",
            BastionError::NoClaimableTask => "TASK_NOT_FOUND",
            BastionError::SpecializationMismatch(_) => "FORBIDDEN",
            BastionError::PermissionDenied(_) => "FORBIDDEN",
            BastionError::Validation(_) => "VALIDATION_ERROR",
            BastionError::Database(_) => "INTERNAL_ERROR",
            BastionError::Config(_) => "INTERNAL_ERROR",
            BastionError::Internal(_) => "INTERNAL_ERROR",
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = self.status_code();
        // Sanitize internal errors: log full detail server-side, return generic message to client
        let message = match &self.inner {
            BastionError::Database(e) => {
                tracing::error!(request_id = %self.request_id, "Database error: {}", e);
                "A database error occurred".to_string()
            }
            BastionError::Internal(msg) => {
                tracing::error!(request_id = %self.request_id, "Internal error: {}", msg);
                "An internal error occurred".to_string()
            }
            BastionError::Config(msg) => {
                tracing::error!(request_id = %self.request_id, "Config error: {}", msg);
                "A configuration error occurred".to_string()
            }
            other => other.to_string(),
        };
        let body = ApiErrorBody {
            error: ApiErrorDetail {
                code: self.error_code().to_string(),
                message,
                request_id: self.request_id.clone(),
            },
        };

        let mut response = (status, Json(body)).into_response();
        if let Ok(val) = HeaderValue::from_str(&self.request_id) {
            response.headers_mut().insert("x-request-id", val);
        }
        response
    }
}

/// Converts a JsonRejection into an AppError for bad request bodies.
impl From<(JsonRejection, String)> for AppError {
    fn from((rejection, request_id): (JsonRejection, String)) -> Self {
        AppError::new(BastionError::Validation(rejection.body_text()), request_id)
    }
}
