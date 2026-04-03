use crate::error::BastionError;
use crate::models::task::Task;

/// Validate that a task is claimable: must be queued, unclaimed, and unblocked.
pub fn validate_claimable(task: &Task) -> Result<(), BastionError> {
    let id_str = task.id.0.to_string();

    if task.status != "queued" {
        return Err(BastionError::AlreadyClaimed(format!(
            "Task '{}' is not in 'queued' status (current: '{}')",
            id_str, task.status
        )));
    }

    if task.claimed_by.is_some() {
        return Err(BastionError::AlreadyClaimed(id_str));
    }

    if task.is_blocked {
        return Err(BastionError::TaskBlocked(id_str));
    }

    Ok(())
}
