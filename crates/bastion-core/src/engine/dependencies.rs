use crate::engine::state_machine::StatusValidator;
use crate::models::task::{Task, TaskId};

/// Check if a task is blocked based on the statuses of its blockers.
/// A task is blocked when any task in its `blocked_by` list has a non-terminal status.
pub fn compute_is_blocked(
    blocked_by: &[TaskId],
    blocker_statuses: &[(TaskId, String)],
    validator: &dyn StatusValidator,
) -> bool {
    if blocked_by.is_empty() {
        return false;
    }
    for (id, status) in blocker_statuses {
        if blocked_by.contains(id) && !validator.is_terminal(status) {
            return true;
        }
    }
    false
}

/// Compute the `blocking` field for a task: which other tasks have this task in their `blocked_by`.
pub fn compute_blocking(task_id: TaskId, all_tasks: &[(TaskId, Vec<TaskId>)]) -> Vec<TaskId> {
    all_tasks
        .iter()
        .filter(|(_, blocked_by)| blocked_by.contains(&task_id))
        .map(|(id, _)| *id)
        .collect()
}

/// Populate `is_blocked` and `blocking` fields on a list of tasks.
pub fn populate_computed_fields(
    tasks: &mut [Task],
    blocker_statuses: &[(TaskId, String)],
    all_blocked_by: &[(TaskId, Vec<TaskId>)],
    validator: &dyn StatusValidator,
) {
    for task in tasks.iter_mut() {
        task.is_blocked = compute_is_blocked(&task.blocked_by, blocker_statuses, validator);
        task.blocking = compute_blocking(task.id, all_blocked_by);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::engine::ConfigStatusValidator;

    fn validator() -> ConfigStatusValidator {
        let config =
            AppConfig::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../bastion.toml")).unwrap();
        ConfigStatusValidator::new(config.statuses)
    }

    #[test]
    fn empty_blocked_by_is_not_blocked() {
        let v = validator();
        assert!(!compute_is_blocked(&[], &[], &v));
    }

    #[test]
    fn blocked_by_non_terminal_is_blocked() {
        let v = validator();
        let id = TaskId(ulid::Ulid::new());
        let statuses = vec![(id, "in_progress".to_string())];
        assert!(compute_is_blocked(&[id], &statuses, &v));
    }

    #[test]
    fn blocked_by_terminal_is_not_blocked() {
        let v = validator();
        let id = TaskId(ulid::Ulid::new());
        let statuses = vec![(id, "done".to_string())];
        assert!(!compute_is_blocked(&[id], &statuses, &v));
    }

    #[test]
    fn mixed_blockers_still_blocked() {
        let v = validator();
        let done_id = TaskId(ulid::Ulid::new());
        let active_id = TaskId(ulid::Ulid::new());
        let statuses = vec![
            (done_id, "done".to_string()),
            (active_id, "queued".to_string()),
        ];
        assert!(compute_is_blocked(&[done_id, active_id], &statuses, &v));
    }

    #[test]
    fn compute_blocking_field() {
        let a = TaskId(ulid::Ulid::new());
        let b = TaskId(ulid::Ulid::new());
        let c = TaskId(ulid::Ulid::new());

        let all = vec![
            (b, vec![a]),       // B is blocked by A
            (c, vec![a]),       // C is blocked by A
            (a, vec![]),        // A blocks nobody
        ];
        let blocking = compute_blocking(a, &all);
        assert!(blocking.contains(&b));
        assert!(blocking.contains(&c));
        assert_eq!(blocking.len(), 2);
    }
}
