use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ulid::Ulid;

use super::agent::AgentId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditAction {
    TaskCreated,
    TaskUpdated,
    TaskDeleted,
    TaskClaimed,
    TaskUnclaimed,
    StatusChanged,
    MetadataMerged,
    AgentCreated,
    AgentUpdated,
    AgentDeactivated,
    KeyRotated,
    ProjectPlanCreated,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEntry {
    pub id: Ulid,
    pub timestamp: DateTime<Utc>,
    pub actor_id: Option<AgentId>,
    pub action: AuditAction,
    pub resource_type: String,
    pub resource_id: String,
    pub old_value: Option<serde_json::Value>,
    pub new_value: Option<serde_json::Value>,
    pub ip_address: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct AuditFilter {
    pub actor_id: Option<String>,
    pub action: Option<String>,
    pub resource_type: Option<String>,
    pub since: Option<DateTime<Utc>>,
    pub limit: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_action_serde_rename() {
        assert_eq!(
            serde_json::to_string(&AuditAction::TaskCreated).unwrap(),
            r#""task_created""#
        );
        assert_eq!(
            serde_json::to_string(&AuditAction::KeyRotated).unwrap(),
            r#""key_rotated""#
        );
        let parsed: AuditAction = serde_json::from_str(r#""status_changed""#).unwrap();
        assert_eq!(parsed, AuditAction::StatusChanged);
    }

    #[test]
    fn audit_entry_serde_round_trip() {
        let entry = AuditEntry {
            id: Ulid::new(),
            timestamp: Utc::now(),
            actor_id: Some(AgentId(Ulid::new())),
            action: AuditAction::TaskCreated,
            resource_type: "task".into(),
            resource_id: Ulid::new().to_string(),
            old_value: None,
            new_value: Some(serde_json::json!({"title": "New task"})),
            ip_address: Some("127.0.0.1".into()),
        };
        let json = serde_json::to_string(&entry).unwrap();
        let parsed: AuditEntry = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.action, AuditAction::TaskCreated);
        assert_eq!(parsed.resource_type, "task");
    }
}
