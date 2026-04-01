use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ulid::Ulid;

use super::agent::AgentId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TaskId(pub Ulid);

impl std::fmt::Display for TaskId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Task {
    pub id: TaskId,
    pub project_id: Option<String>,
    pub title: String,
    pub description: Option<String>,
    pub status: String,
    pub specialization: Option<String>,
    pub priority: i32,
    pub blocked_by: Vec<TaskId>,
    pub metadata: serde_json::Value,
    pub claimed_by: Option<AgentId>,
    pub created_by: Option<AgentId>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(skip_deserializing)]
    pub is_blocked: bool,
    #[serde(skip_deserializing)]
    pub blocking: Vec<TaskId>,
}

#[derive(Debug, Deserialize)]
pub struct CreateTask {
    pub id: Option<TaskId>,
    pub project_id: Option<String>,
    pub title: String,
    pub description: Option<String>,
    pub status: Option<String>,
    pub specialization: Option<String>,
    pub priority: Option<i32>,
    pub blocked_by: Option<Vec<TaskId>>,
    pub metadata: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateTask {
    pub title: Option<String>,
    pub description: Option<String>,
    pub status: Option<String>,
    pub specialization: Option<String>,
    pub priority: Option<i32>,
    pub blocked_by: Option<Vec<TaskId>>,
    pub metadata: Option<serde_json::Value>,
    pub claimed_by: Option<Option<AgentId>>,
}

#[derive(Debug, Default, Deserialize)]
pub struct TaskFilter {
    pub status: Option<String>,
    pub specialization: Option<String>,
    pub project_id: Option<String>,
    pub blocked: Option<bool>,
    pub claimed_by: Option<String>,
    pub sort: Option<String>,
    pub order: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_id_serde_round_trip() {
        let id = TaskId(Ulid::new());
        let json = serde_json::to_string(&id).unwrap();
        let parsed: TaskId = serde_json::from_str(&json).unwrap();
        assert_eq!(id, parsed);
    }

    #[test]
    fn task_serde_round_trip() {
        let task = Task {
            id: TaskId(Ulid::new()),
            project_id: Some("test-project".into()),
            title: "Test task".into(),
            description: Some("A description".into()),
            status: "backlog".into(),
            specialization: Some("backend".into()),
            priority: 5,
            blocked_by: vec![],
            metadata: serde_json::json!({"key": "value"}),
            claimed_by: None,
            created_by: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            is_blocked: false,
            blocking: vec![],
        };
        let json = serde_json::to_string(&task).unwrap();
        let parsed: Task = serde_json::from_str(&json).unwrap();
        assert_eq!(task.id, parsed.id);
        assert_eq!(task.title, parsed.title);
        assert_eq!(task.status, parsed.status);
        // is_blocked and blocking are skip_deserializing, so they default
        assert!(!parsed.is_blocked);
        assert!(parsed.blocking.is_empty());
    }

    #[test]
    fn create_task_minimal_deserialization() {
        let json = r#"{"title": "Just a title"}"#;
        let ct: CreateTask = serde_json::from_str(json).unwrap();
        assert_eq!(ct.title, "Just a title");
        assert!(ct.status.is_none());
        assert!(ct.priority.is_none());
    }
}
