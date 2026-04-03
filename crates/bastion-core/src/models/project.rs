use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Deserialize)]
pub struct ProjectPlan {
    pub project_id: String,
    pub tasks: Vec<PlanNode>,
}

#[derive(Debug, Deserialize)]
pub struct PlanNode {
    pub title: String,
    pub description: Option<String>,
    pub specialization: Option<String>,
    pub priority: Option<i32>,
    pub metadata: Option<serde_json::Value>,
    pub subtasks: Option<Vec<PlanNode>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectSummary {
    pub project_id: String,
    pub task_count: i64,
    pub tasks_by_status: HashMap<String, i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TaskStats {
    pub total: i64,
    pub by_status: HashMap<String, i64>,
    pub by_specialization: HashMap<String, i64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_summary_serde_round_trip() {
        let summary = ProjectSummary {
            project_id: "test-project".into(),
            task_count: 42,
            tasks_by_status: HashMap::from([
                ("queued".into(), 10),
                ("in_progress".into(), 8),
                ("done".into(), 24),
            ]),
        };
        let json = serde_json::to_string(&summary).unwrap();
        let parsed: ProjectSummary = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.project_id, "test-project");
        assert_eq!(parsed.task_count, 42);
    }

    #[test]
    fn task_stats_serde_round_trip() {
        let stats = TaskStats {
            total: 100,
            by_status: HashMap::from([("done".into(), 50), ("queued".into(), 50)]),
            by_specialization: HashMap::from([("backend".into(), 60), ("frontend".into(), 40)]),
        };
        let json = serde_json::to_string(&stats).unwrap();
        let parsed: TaskStats = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.total, 100);
    }

    #[test]
    fn plan_node_deserialization() {
        let json = r#"{
            "title": "Root task",
            "subtasks": [
                {"title": "Child 1"},
                {"title": "Child 2", "specialization": "backend", "priority": 5}
            ]
        }"#;
        let node: PlanNode = serde_json::from_str(json).unwrap();
        assert_eq!(node.title, "Root task");
        let subtasks = node.subtasks.unwrap();
        assert_eq!(subtasks.len(), 2);
        assert_eq!(subtasks[1].specialization.as_deref(), Some("backend"));
    }
}
