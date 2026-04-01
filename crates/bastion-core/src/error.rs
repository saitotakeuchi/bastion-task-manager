use thiserror::Error;

pub type Result<T> = std::result::Result<T, BastionError>;

#[derive(Debug, Error)]
pub enum BastionError {
    /// Task not found — HTTP 404
    #[error("Task with ID '{0}' does not exist")]
    TaskNotFound(String),

    /// Agent not found — HTTP 404
    #[error("Agent with ID '{0}' does not exist")]
    AgentNotFound(String),

    /// Invalid status transition — HTTP 422
    #[error("Invalid status transition from '{from}' to '{to}'")]
    InvalidTransition { from: String, to: String },

    /// Task is blocked by other tasks — HTTP 409
    #[error("Task '{0}' is blocked by unresolved dependencies")]
    TaskBlocked(String),

    /// Task is already claimed — HTTP 409
    #[error("Task '{0}' is already claimed by another agent")]
    AlreadyClaimed(String),

    /// No claimable task found — HTTP 404
    #[error("No claimable task found matching the criteria")]
    NoClaimableTask,

    /// Agent specialization doesn't match task — HTTP 403
    #[error("Agent's specializations do not match task specialization '{0}'")]
    SpecializationMismatch(String),

    /// Insufficient permissions — HTTP 403
    #[error("Permission denied: {0}")]
    PermissionDenied(String),

    /// Validation error — HTTP 422
    #[error("Validation error: {0}")]
    Validation(String),

    /// Database error — HTTP 500
    #[error("Database error: {0}")]
    Database(#[from] sqlx::Error),

    /// Configuration error — HTTP 500
    #[error("Configuration error: {0}")]
    Config(String),

    /// Internal server error — HTTP 500
    #[error("Internal error: {0}")]
    Internal(String),
}
