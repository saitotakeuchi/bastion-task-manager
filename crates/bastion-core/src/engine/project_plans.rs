use crate::models::project::PlanNode;
use crate::models::task::{CreateTask, TaskId};

/// Represents a flattened task ready to be inserted, with its parent dependency.
pub struct PlannedTask {
    pub create: CreateTask,
    pub depth: usize,
}

/// Flatten a tree of PlanNodes into a list of CreateTask entries with auto-wired dependencies.
/// - Children are blocked by their parent.
/// - Siblings run in parallel (not blocked by each other).
/// - Priority auto-assigned by depth: root=10, decreasing by 1 per level, min 1.
pub fn flatten_plan(
    project_id: &str,
    nodes: &[PlanNode],
    parent_id: Option<TaskId>,
    depth: usize,
) -> Vec<PlannedTask> {
    let mut result = Vec::new();

    for node in nodes {
        let task_id = TaskId(ulid::Ulid::new());
        let priority = node.priority.unwrap_or_else(|| (10_i32).saturating_sub(depth as i32).max(1));
        let blocked_by = parent_id.map(|pid| vec![pid]).unwrap_or_default();

        let create = CreateTask {
            id: Some(task_id),
            project_id: Some(project_id.to_string()),
            title: node.title.clone(),
            description: node.description.clone(),
            status: Some("backlog".into()),
            specialization: node.specialization.clone(),
            priority: Some(priority),
            blocked_by: Some(blocked_by),
            metadata: node.metadata.clone(),
        };

        result.push(PlannedTask { create, depth });

        // Recurse into subtasks with this node as the parent
        if let Some(ref subtasks) = node.subtasks {
            let children = flatten_plan(project_id, subtasks, Some(task_id), depth + 1);
            result.extend(children);
        }
    }

    result
}
