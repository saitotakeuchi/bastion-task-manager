use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::response::Response;
use serde::Deserialize;

use bastion_core::config::AppConfig;
use bastion_core::engine::ConfigStatusValidator;
use bastion_core::engine::state_machine::StatusValidator;
use bastion_core::models::audit::AuditFilter;
use bastion_core::models::task::TaskFilter;
use bastion_core::store::sqlite::SqliteTaskStore;

use crate::render_template;
use crate::templates::*;
use crate::view_models::*;

#[derive(Clone)]
pub struct WebState {
    pub store: Arc<SqliteTaskStore>,
    pub config: Arc<AppConfig>,
    pub status_validator: Arc<ConfigStatusValidator>,
}

// Dashboard

pub async fn dashboard(State(state): State<WebState>) -> Response {
    let stats = state.store.get_task_stats(None).await.unwrap_or_default();
    let agents = state.store.list_agents().await.unwrap_or_default();
    let active_agents = agents.iter().filter(|a| a.active).count() as i64;
    let audit = state
        .store
        .list_audit(AuditFilter {
            limit: Some(20),
            ..Default::default()
        })
        .await
        .unwrap_or_default();

    let mut by_status: Vec<(String, i64)> = stats.by_status.into_iter().collect();
    by_status.sort_by(|a, b| a.0.cmp(&b.0));

    render_template(&DashboardTemplate {
        current_page: "dashboard",
        total_tasks: stats.total,
        by_status,
        active_agents,
        recent_audit: audit.iter().map(AuditEntryView::from).collect(),
    })
}

// Board

#[derive(Deserialize, Default)]
pub struct BoardQuery {
    pub project: Option<String>,
    pub specialization: Option<String>,
}

pub async fn board(
    State(state): State<WebState>,
    Query(query): Query<BoardQuery>,
) -> Response {
    let statuses = state.status_validator.all_statuses();
    let projects = state.store.list_projects().await.unwrap_or_default();
    let project_ids: Vec<String> = projects.iter().map(|p| p.project_id.clone()).collect();
    let spec_keys: Vec<String> = {
        let mut keys: Vec<String> = state.config.specializations.keys().cloned().collect();
        keys.sort();
        keys
    };

    let selected_project = query.project.unwrap_or_default();
    let selected_spec = query.specialization.unwrap_or_default();

    let mut columns = Vec::new();
    for status in &statuses {
        let filter = TaskFilter {
            status: Some(status.key.clone()),
            project_id: if selected_project.is_empty() { None } else { Some(selected_project.clone()) },
            specialization: if selected_spec.is_empty() { None } else { Some(selected_spec.clone()) },
            limit: Some(100),
            ..Default::default()
        };
        let tasks = state.store.list_tasks(filter).await.unwrap_or_default();
        columns.push(BoardColumn {
            status: status.key.clone(),
            display_name: status.display_name.clone(),
            cards: tasks.iter().map(TaskCardView::from).collect(),
        });
    }

    let project_options: Vec<SelectOption> = project_ids
        .into_iter()
        .map(|p| SelectOption { selected: p == selected_project, value: p })
        .collect();
    let spec_options: Vec<SelectOption> = spec_keys
        .into_iter()
        .map(|s| SelectOption { selected: s == selected_spec, value: s })
        .collect();

    render_template(&BoardTemplate {
        current_page: "board",
        columns,
        projects: project_options,
        specializations: spec_options,
    })
}

// Task detail

pub async fn task_detail(
    State(state): State<WebState>,
    Path(id): Path<String>,
) -> Response {
    use bastion_core::models::task::TaskId;
    let task_id = match id.parse::<ulid::Ulid>() {
        Ok(ulid) => TaskId(ulid),
        Err(_) => {
            return render_template(&NotFoundTemplate {
                current_page: "",
                message: format!("Invalid task ID: {}", id),
            });
        }
    };

    match state.store.get_task(task_id).await {
        Ok(Some(task)) => {
            let audit = state
                .store
                .list_audit(AuditFilter {
                    limit: Some(50),
                    ..Default::default()
                })
                .await
                .unwrap_or_default();

            // Filter audit entries for this task
            let task_audit: Vec<AuditEntryView> = audit
                .iter()
                .filter(|e| e.resource_id == id)
                .map(AuditEntryView::from)
                .collect();

            let available_statuses: Vec<SelectOption> = state
                .status_validator
                .all_statuses()
                .into_iter()
                .map(|s| SelectOption { selected: s.key == task.status, value: s.key })
                .collect();

            render_template(&TaskDetailTemplate {
                current_page: "",
                task: TaskDetailView::from(&task),
                audit_entries: task_audit,
                available_statuses,
            })
        }
        _ => render_template(&NotFoundTemplate {
            current_page: "",
            message: format!("Task {} not found", id),
        }),
    }
}

// Agents

pub async fn agents(State(state): State<WebState>) -> Response {
    let agents = state.store.list_agents().await.unwrap_or_default();
    render_template(&AgentsTemplate {
        current_page: "agents",
        agents: agents.iter().map(AgentView::from).collect(),
    })
}

// Audit

#[derive(Deserialize, Default)]
pub struct AuditQuery {
    pub action: Option<String>,
    pub resource: Option<String>,
    pub offset: Option<i64>,
    pub limit: Option<i64>,
}

pub async fn audit(
    State(state): State<WebState>,
    Query(query): Query<AuditQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(50).min(100);
    let offset = query.offset.unwrap_or(0).max(0);

    let filter = AuditFilter {
        action: query.action.clone(),
        limit: Some(limit + 1), // fetch one extra to check has_more
        ..Default::default()
    };
    let mut entries = state.store.list_audit(filter).await.unwrap_or_default();

    let has_more = entries.len() as i64 > limit;
    if has_more {
        entries.truncate(limit as usize);
    }

    render_template(&AuditTemplate {
        current_page: "audit",
        entries: entries.iter().map(AuditEntryView::from).collect(),
        filter_action: query.action.unwrap_or_default(),
        filter_resource: query.resource.unwrap_or_default(),
        current_offset: offset,
        limit,
        has_more,
        has_prev: offset > 0,
    })
}

// Config

pub async fn config(State(state): State<WebState>) -> Response {
    let statuses: Vec<StatusView> = state
        .status_validator
        .all_statuses()
        .into_iter()
        .map(StatusView::from)
        .collect();

    let mut specializations: Vec<SpecializationView> = state
        .config
        .specializations
        .iter()
        .map(|(k, v)| SpecializationView::from_entry(k, v))
        .collect();
    specializations.sort_by(|a, b| a.key.cmp(&b.key));

    render_template(&ConfigTemplate {
        current_page: "config",
        statuses,
        specializations,
    })
}
