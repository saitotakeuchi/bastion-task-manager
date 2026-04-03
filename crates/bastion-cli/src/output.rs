use tabled::{Table, Tabled};

use bastion_core::config::status::StatusInfo;
use bastion_core::models::feedback::Feedback;
use bastion_core::models::project::ProjectSummary;
use bastion_core::models::{Agent, AuditEntry, Task, TaskStats};

use crate::OutputFormat;

// === Task formatting ===

#[derive(Tabled)]
struct TaskRow {
    #[tabled(rename = "ID")]
    id: String,
    #[tabled(rename = "TITLE")]
    title: String,
    #[tabled(rename = "STATUS")]
    status: String,
    #[tabled(rename = "PRI")]
    priority: i32,
    #[tabled(rename = "SPEC")]
    specialization: String,
    #[tabled(rename = "BLOCKED")]
    blocked: String,
}

impl From<&Task> for TaskRow {
    fn from(t: &Task) -> Self {
        Self {
            id: t.id.to_string(),
            title: truncate(&t.title, 40),
            status: t.status.clone(),
            priority: t.priority,
            specialization: t.specialization.as_deref().unwrap_or("-").to_string(),
            blocked: if t.is_blocked { "Yes".into() } else { "No".into() },
        }
    }
}

pub fn print_tasks(tasks: &[Task], fmt: OutputFormat) {
    match fmt {
        OutputFormat::Json => {
            println!("{}", serde_json::to_string_pretty(tasks).unwrap());
        }
        OutputFormat::Minimal => {
            for t in tasks {
                println!("{}  {}", t.id, t.title);
            }
        }
        OutputFormat::Table => {
            if tasks.is_empty() {
                println!("No tasks found.");
                return;
            }
            let rows: Vec<TaskRow> = tasks.iter().map(TaskRow::from).collect();
            println!("{}", Table::new(rows));
        }
    }
}

pub fn print_task(task: &Task, fmt: OutputFormat) {
    match fmt {
        OutputFormat::Json => {
            println!("{}", serde_json::to_string_pretty(task).unwrap());
        }
        OutputFormat::Minimal => {
            println!("{}  {}", task.id, task.title);
        }
        OutputFormat::Table => {
            println!("ID:             {}", task.id);
            println!("Title:          {}", task.title);
            println!("Status:         {}", task.status);
            println!("Priority:       {}", task.priority);
            println!("Specialization: {}", task.specialization.as_deref().unwrap_or("-"));
            println!("Project:        {}", task.project_id.as_deref().unwrap_or("-"));
            println!("Blocked:        {}", if task.is_blocked { "Yes" } else { "No" });
            if !task.blocked_by.is_empty() {
                let ids: Vec<String> = task.blocked_by.iter().map(|b| b.to_string()).collect();
                println!("Blocked by:     {}", ids.join(", "));
            }
            if !task.blocking.is_empty() {
                let ids: Vec<String> = task.blocking.iter().map(|b| b.to_string()).collect();
                println!("Blocking:       {}", ids.join(", "));
            }
            if let Some(ref desc) = task.description {
                println!("Description:    {}", desc);
            }
            if let Some(ref claimed) = task.claimed_by {
                println!("Claimed by:     {}", claimed);
            }
            println!("Metadata:       {}", task.metadata);
            println!("Created:        {}", task.created_at.format("%Y-%m-%d %H:%M:%S UTC"));
            println!("Updated:        {}", task.updated_at.format("%Y-%m-%d %H:%M:%S UTC"));
        }
    }
}

// === Agent formatting ===

#[derive(Tabled)]
struct AgentRow {
    #[tabled(rename = "ID")]
    id: String,
    #[tabled(rename = "NAME")]
    name: String,
    #[tabled(rename = "ROLE")]
    role: String,
    #[tabled(rename = "SPECS")]
    specializations: String,
    #[tabled(rename = "ACTIVE")]
    active: String,
}

impl From<&Agent> for AgentRow {
    fn from(a: &Agent) -> Self {
        Self {
            id: a.id.to_string(),
            name: a.name.clone(),
            role: format!("{:?}", a.role).to_lowercase(),
            specializations: if a.specializations.is_empty() {
                "-".into()
            } else {
                a.specializations.join(", ")
            },
            active: if a.active { "Yes".into() } else { "No".into() },
        }
    }
}

pub fn print_agents(agents: &[Agent], fmt: OutputFormat) {
    match fmt {
        OutputFormat::Json => {
            println!("{}", serde_json::to_string_pretty(agents).unwrap());
        }
        OutputFormat::Minimal => {
            for a in agents {
                println!("{}  {}", a.id, a.name);
            }
        }
        OutputFormat::Table => {
            if agents.is_empty() {
                println!("No agents found.");
                return;
            }
            let rows: Vec<AgentRow> = agents.iter().map(AgentRow::from).collect();
            println!("{}", Table::new(rows));
        }
    }
}

pub fn print_agent(agent: &Agent, fmt: OutputFormat) {
    match fmt {
        OutputFormat::Json => {
            println!("{}", serde_json::to_string_pretty(agent).unwrap());
        }
        OutputFormat::Minimal => {
            println!("{}  {}", agent.id, agent.name);
        }
        OutputFormat::Table => {
            println!("ID:              {}", agent.id);
            println!("Name:            {}", agent.name);
            println!("Role:            {:?}", agent.role);
            println!("Specializations: {}", if agent.specializations.is_empty() { "-".to_string() } else { agent.specializations.join(", ") });
            println!("Active:          {}", agent.active);
            println!("Created:         {}", agent.created_at.format("%Y-%m-%d %H:%M:%S UTC"));
            if let Some(ref seen) = agent.last_seen_at {
                println!("Last seen:       {}", seen.format("%Y-%m-%d %H:%M:%S UTC"));
            }
        }
    }
}

// === Audit formatting ===

#[derive(Tabled)]
struct AuditRow {
    #[tabled(rename = "TIMESTAMP")]
    timestamp: String,
    #[tabled(rename = "ACTION")]
    action: String,
    #[tabled(rename = "RESOURCE")]
    resource: String,
    #[tabled(rename = "ACTOR")]
    actor: String,
}

impl From<&AuditEntry> for AuditRow {
    fn from(e: &AuditEntry) -> Self {
        Self {
            timestamp: e.timestamp.format("%Y-%m-%d %H:%M:%S").to_string(),
            action: serde_json::to_string(&e.action)
                .unwrap()
                .trim_matches('"')
                .to_string(),
            resource: format!("{}:{}", e.resource_type, truncate(&e.resource_id, 16)),
            actor: e
                .actor_id
                .map(|a| a.to_string())
                .unwrap_or_else(|| "-".into()),
        }
    }
}

pub fn print_audit_entries(entries: &[AuditEntry], fmt: OutputFormat) {
    match fmt {
        OutputFormat::Json => {
            println!("{}", serde_json::to_string_pretty(entries).unwrap());
        }
        OutputFormat::Minimal => {
            for e in entries {
                let action = serde_json::to_string(&e.action)
                    .unwrap()
                    .trim_matches('"')
                    .to_string();
                println!(
                    "{}  {}  {}:{}",
                    e.timestamp.format("%H:%M:%S"),
                    action,
                    e.resource_type,
                    e.resource_id
                );
            }
        }
        OutputFormat::Table => {
            if entries.is_empty() {
                println!("No audit entries found.");
                return;
            }
            let rows: Vec<AuditRow> = entries.iter().map(AuditRow::from).collect();
            println!("{}", Table::new(rows));
        }
    }
}

// === Stats formatting ===

pub fn print_stats(stats: &TaskStats, fmt: OutputFormat) {
    match fmt {
        OutputFormat::Json => {
            println!("{}", serde_json::to_string_pretty(stats).unwrap());
        }
        OutputFormat::Minimal | OutputFormat::Table => {
            println!("Total tasks: {}", stats.total);
            if !stats.by_status.is_empty() {
                println!("\nBy status:");
                let mut items: Vec<_> = stats.by_status.iter().collect();
                items.sort_by_key(|(_, v)| std::cmp::Reverse(**v));
                for (status, count) in items {
                    println!("  {:20} {}", status, count);
                }
            }
            if !stats.by_specialization.is_empty() {
                println!("\nBy specialization:");
                let mut items: Vec<_> = stats.by_specialization.iter().collect();
                items.sort_by_key(|(_, v)| std::cmp::Reverse(**v));
                for (spec, count) in items {
                    println!("  {:20} {}", spec, count);
                }
            }
        }
    }
}

// === Status formatting ===

pub fn print_statuses(statuses: &[StatusInfo], fmt: OutputFormat) {
    match fmt {
        OutputFormat::Json => {
            println!("{}", serde_json::to_string_pretty(statuses).unwrap());
        }
        OutputFormat::Minimal => {
            for s in statuses {
                println!("{}  {}{}", s.key, s.display_name, if s.terminal { " [terminal]" } else { "" });
            }
        }
        OutputFormat::Table => {
            if statuses.is_empty() {
                println!("No statuses configured.");
                return;
            }
            for s in statuses {
                println!("{:20} {:20} terminal={:<5}  -> [{}]",
                    s.key, s.display_name, s.terminal,
                    s.transitions.join(", "));
            }
        }
    }
}

pub fn print_status_detail(s: &StatusInfo, fmt: OutputFormat) {
    match fmt {
        OutputFormat::Json => {
            println!("{}", serde_json::to_string_pretty(s).unwrap());
        }
        _ => {
            println!("Key:          {}", s.key);
            println!("Display name: {}", s.display_name);
            println!("Description:  {}", s.description);
            println!("Terminal:     {}", s.terminal);
            println!("Transitions:  {}", s.transitions.join(", "));
        }
    }
}

// === Project formatting ===

#[derive(Tabled)]
struct ProjectRow {
    #[tabled(rename = "PROJECT")]
    project_id: String,
    #[tabled(rename = "TASKS")]
    task_count: i64,
    #[tabled(rename = "STATUS BREAKDOWN")]
    status_breakdown: String,
}

impl From<&ProjectSummary> for ProjectRow {
    fn from(p: &ProjectSummary) -> Self {
        let mut items: Vec<_> = p.tasks_by_status.iter().collect();
        items.sort_by_key(|(k, _)| (*k).clone());
        let breakdown = items
            .iter()
            .map(|(k, v)| format!("{}:{}", k, v))
            .collect::<Vec<_>>()
            .join(" ");
        Self {
            project_id: p.project_id.clone(),
            task_count: p.task_count,
            status_breakdown: breakdown,
        }
    }
}

pub fn print_projects(projects: &[ProjectSummary], fmt: OutputFormat) {
    match fmt {
        OutputFormat::Json => {
            println!("{}", serde_json::to_string_pretty(projects).unwrap());
        }
        OutputFormat::Minimal => {
            for p in projects {
                println!("{}  {} tasks", p.project_id, p.task_count);
            }
        }
        OutputFormat::Table => {
            if projects.is_empty() {
                println!("No projects found.");
                return;
            }
            let rows: Vec<ProjectRow> = projects.iter().map(ProjectRow::from).collect();
            println!("{}", Table::new(rows));
        }
    }
}

// === Feedback formatting ===

#[derive(Tabled)]
struct FeedbackRow {
    #[tabled(rename = "ID")]
    id: String,
    #[tabled(rename = "CATEGORY")]
    category: String,
    #[tabled(rename = "MESSAGE")]
    message: String,
    #[tabled(rename = "CREATED")]
    created_at: String,
}

impl From<&Feedback> for FeedbackRow {
    fn from(f: &Feedback) -> Self {
        Self {
            id: f.id.to_string(),
            category: f.category.clone(),
            message: truncate(&f.message, 60),
            created_at: f.created_at.format("%Y-%m-%d %H:%M").to_string(),
        }
    }
}

pub fn print_feedback_list(entries: &[Feedback], fmt: OutputFormat) {
    match fmt {
        OutputFormat::Json => {
            println!("{}", serde_json::to_string_pretty(entries).unwrap());
        }
        OutputFormat::Minimal => {
            for f in entries {
                println!("[{}] {}", f.category, f.message);
            }
        }
        OutputFormat::Table => {
            if entries.is_empty() {
                println!("No feedback submitted.");
                return;
            }
            let rows: Vec<FeedbackRow> = entries.iter().map(FeedbackRow::from).collect();
            println!("{}", Table::new(rows));
        }
    }
}

pub fn print_feedback_entry(entry: &Feedback, fmt: OutputFormat) {
    match fmt {
        OutputFormat::Json => {
            println!("{}", serde_json::to_string_pretty(entry).unwrap());
        }
        OutputFormat::Minimal => {
            println!("{}  {}", entry.id, entry.message);
        }
        OutputFormat::Table => {
            println!("Feedback submitted.");
            println!("  ID:       {}", entry.id);
            println!("  Category: {}", entry.category);
            println!("  Message:  {}", entry.message);
        }
    }
}

fn truncate(s: &str, max_len: usize) -> String {
    if s.len() <= max_len {
        s.to_string()
    } else {
        format!("{}...", &s[..max_len - 3])
    }
}
