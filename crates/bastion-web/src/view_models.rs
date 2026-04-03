use bastion_core::config::status::{StatusInfo, SpecializationEntry};
use bastion_core::models::audit::AuditEntry;
use bastion_core::models::agent::Agent;
use bastion_core::models::task::Task;

use crate::templates::{AgentView, TaskDetailView};

// Lightweight view models for templates

pub struct AuditEntryView {
    pub action: String,
    pub resource_type: String,
    pub resource_id: String,
    pub actor_id: Option<String>,
    pub timestamp: String,
}

pub struct TaskCardView {
    pub id: String,
    pub title: String,
    pub priority: i32,
    pub specialization: String,
    pub is_blocked: bool,
    pub claimed_by: String,
}

pub struct StatusView {
    pub key: String,
    pub display_name: String,
    pub description: String,
    pub terminal: bool,
    pub transitions: Vec<String>,
}

pub struct SpecializationView {
    pub key: String,
    pub label: String,
}

impl From<&AuditEntry> for AuditEntryView {
    fn from(e: &AuditEntry) -> Self {
        Self {
            action: serde_json::to_value(e.action)
                .ok()
                .and_then(|v| v.as_str().map(String::from))
                .unwrap_or_else(|| format!("{:?}", e.action)),
            resource_type: e.resource_type.clone(),
            resource_id: e.resource_id.clone(),
            actor_id: e.actor_id.map(|a| a.to_string()),
            timestamp: e.timestamp.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
        }
    }
}

impl From<&Task> for TaskCardView {
    fn from(t: &Task) -> Self {
        Self {
            id: t.id.to_string(),
            title: t.title.clone(),
            priority: t.priority,
            specialization: t.specialization.clone().unwrap_or_default(),
            is_blocked: t.is_blocked,
            claimed_by: t.claimed_by.map(|a| a.to_string()).unwrap_or_default(),
        }
    }
}

impl From<&Task> for TaskDetailView {
    fn from(t: &Task) -> Self {
        Self {
            id: t.id.to_string(),
            title: t.title.clone(),
            description: t.description.clone().unwrap_or_default(),
            status: t.status.clone(),
            specialization: t.specialization.clone().unwrap_or_else(|| "—".into()),
            priority: t.priority,
            project_id: t.project_id.clone().unwrap_or_else(|| "—".into()),
            blocked_by: t.blocked_by.iter().map(|id| id.to_string()).collect(),
            is_blocked: t.is_blocked,
            blocking: t.blocking.iter().map(|id| id.to_string()).collect(),
            claimed_by: t.claimed_by.map(|a| a.to_string()).unwrap_or_else(|| "—".into()),
            created_by: t.created_by.map(|a| a.to_string()).unwrap_or_else(|| "—".into()),
            metadata_json: serde_json::to_string_pretty(&t.metadata).unwrap_or_else(|_| "{}".into()),
            created_at: t.created_at.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
            updated_at: t.updated_at.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
        }
    }
}

impl From<&Agent> for AgentView {
    fn from(a: &Agent) -> Self {
        Self {
            id: a.id.to_string(),
            name: a.name.clone(),
            role: serde_json::to_value(a.role)
                .ok()
                .and_then(|v| v.as_str().map(String::from))
                .unwrap_or_else(|| format!("{:?}", a.role)),
            specializations: if a.specializations.is_empty() {
                "generalist".into()
            } else {
                a.specializations.join(", ")
            },
            active: a.active,
            last_seen: a.last_seen_at
                .map(|t| t.format("%Y-%m-%d %H:%M:%S UTC").to_string())
                .unwrap_or_else(|| "never".into()),
            created_at: a.created_at.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
        }
    }
}

impl From<StatusInfo> for StatusView {
    fn from(s: StatusInfo) -> Self {
        Self {
            key: s.key,
            display_name: s.display_name,
            description: s.description,
            terminal: s.terminal,
            transitions: s.transitions,
        }
    }
}

impl SpecializationView {
    pub fn from_entry(key: &str, entry: &SpecializationEntry) -> Self {
        Self {
            key: key.to_string(),
            label: entry.label.clone(),
        }
    }
}
