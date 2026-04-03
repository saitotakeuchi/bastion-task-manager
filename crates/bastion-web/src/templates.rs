use askama::Template;

use crate::view_models::{AuditEntryView, StatusView, SpecializationView, TaskCardView};

// Dashboard

#[derive(Template)]
#[template(path = "dashboard.html")]
pub struct DashboardTemplate {
    pub current_page: &'static str,
    pub total_tasks: i64,
    pub by_status: Vec<(String, i64)>,
    pub active_agents: i64,
    pub recent_audit: Vec<AuditEntryView>,
}

// Kanban Board

#[derive(Template)]
#[template(path = "board.html")]
pub struct BoardTemplate {
    pub current_page: &'static str,
    pub columns: Vec<BoardColumn>,
    pub projects: Vec<SelectOption>,
    pub specializations: Vec<SelectOption>,
}

pub struct SelectOption {
    pub value: String,
    pub selected: bool,
}

pub struct BoardColumn {
    pub status: String,
    pub display_name: String,
    pub cards: Vec<TaskCardView>,
}

// Task Detail

#[derive(Template)]
#[template(path = "task_detail.html")]
pub struct TaskDetailTemplate {
    pub current_page: &'static str,
    pub task: TaskDetailView,
    pub audit_entries: Vec<AuditEntryView>,
    pub available_statuses: Vec<SelectOption>,
}

pub struct TaskDetailView {
    pub id: String,
    pub title: String,
    pub description: String,
    pub status: String,
    pub specialization: String,
    pub priority: i32,
    pub project_id: String,
    pub blocked_by: Vec<String>,
    pub is_blocked: bool,
    pub blocking: Vec<String>,
    pub claimed_by: String,
    pub created_by: String,
    pub metadata_json: String,
    pub created_at: String,
    pub updated_at: String,
}

// Agents

#[derive(Template)]
#[template(path = "agents.html")]
pub struct AgentsTemplate {
    pub current_page: &'static str,
    pub agents: Vec<AgentView>,
}

pub struct AgentView {
    pub id: String,
    pub name: String,
    pub role: String,
    pub specializations: String,
    pub active: bool,
    pub last_seen: String,
    pub created_at: String,
}

// Audit

#[derive(Template)]
#[template(path = "audit.html")]
pub struct AuditTemplate {
    pub current_page: &'static str,
    pub entries: Vec<AuditEntryView>,
    pub filter_action: String,
    pub filter_resource: String,
    pub current_offset: i64,
    pub limit: i64,
    pub has_more: bool,
    pub has_prev: bool,
}

// Config

#[derive(Template)]
#[template(path = "config.html")]
pub struct ConfigTemplate {
    pub current_page: &'static str,
    pub statuses: Vec<StatusView>,
    pub specializations: Vec<SpecializationView>,
}

// 404

#[derive(Template)]
#[template(path = "404.html")]
pub struct NotFoundTemplate {
    pub current_page: &'static str,
    pub message: String,
}
