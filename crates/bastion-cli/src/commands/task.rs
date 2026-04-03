use anyhow::{bail, Context};
use clap::Subcommand;

use bastion_core::config::AppConfig;
use bastion_core::models::{AgentId, CreateAgent, CreateTask, TaskFilter, TaskId, UpdateTask};
use bastion_core::store::sqlite::SqliteTaskStore;

use crate::output;
use crate::OutputFormat;

#[derive(Subcommand)]
pub enum TaskCommand {
    /// List tasks with optional filters
    List {
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        specialization: Option<String>,
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        blocked: Option<bool>,
        #[arg(long)]
        sort: Option<String>,
        #[arg(long, default_value = "25")]
        limit: i64,
        #[arg(long, default_value = "0")]
        offset: i64,
    },
    /// Create a new task
    Create {
        /// Task title (required)
        #[arg(long)]
        title: String,
        #[arg(long)]
        desc: Option<String>,
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        spec: Option<String>,
        #[arg(long)]
        priority: Option<i32>,
        #[arg(long)]
        project: Option<String>,
        #[arg(long, value_delimiter = ',')]
        blocked_by: Option<Vec<String>>,
    },
    /// Get a task by ID
    Get {
        /// Task ID
        id: String,
    },
    /// Update an existing task
    Update {
        /// Task ID
        id: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        desc: Option<String>,
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        spec: Option<String>,
        #[arg(long)]
        priority: Option<i32>,
    },
    /// Delete a task
    Delete {
        /// Task ID
        id: String,
        /// Skip confirmation
        #[arg(long)]
        force: bool,
    },
    /// Claim a task (by ID or next available)
    Claim {
        /// Task ID (optional — claims next available if omitted)
        id: Option<String>,
        #[arg(long)]
        specialization: Option<String>,
    },
    /// Search tasks by text
    Search {
        /// Search query
        query: String,
        #[arg(long)]
        project: Option<String>,
        #[arg(long, default_value = "10")]
        limit: i64,
    },
    /// Show task statistics
    Stats {
        #[arg(long)]
        project: Option<String>,
    },
}

pub async fn run(
    command: TaskCommand,
    store: &SqliteTaskStore,
    _config: &AppConfig,
    fmt: OutputFormat,
) -> anyhow::Result<()> {
    match command {
        TaskCommand::List {
            status, specialization, project, blocked, sort, limit, offset,
        } => {
            let filter = TaskFilter {
                status,
                specialization,
                project_id: project,
                blocked,
                sort,
                limit: Some(limit),
                offset: Some(offset),
                ..Default::default()
            };
            let tasks = store.list_tasks(filter).await?;
            output::print_tasks(&tasks, fmt);
        }
        TaskCommand::Create {
            title, desc, status, spec, priority, project, blocked_by,
        } => {
            let blocked_by_ids = match blocked_by {
                Some(ids) => {
                    let mut parsed = Vec::new();
                    for id in ids {
                        let ulid: ulid::Ulid = id.parse().context(format!("Invalid ULID: {}", id))?;
                        parsed.push(TaskId(ulid));
                    }
                    Some(parsed)
                }
                None => None,
            };
            let input = CreateTask {
                id: None,
                project_id: project,
                title,
                description: desc,
                status,
                specialization: spec,
                priority,
                blocked_by: blocked_by_ids,
                metadata: None,
            };
            let task = store.create_task(input, None).await?;
            output::print_task(&task, fmt);
        }
        TaskCommand::Get { id } => {
            let task_id = parse_id(&id)?;
            let task = store.get_task(task_id).await?
                .context(format!("Task '{}' not found", id))?;
            output::print_task(&task, fmt);
        }
        TaskCommand::Update {
            id, title, desc, status, spec, priority,
        } => {
            let task_id = parse_id(&id)?;
            let input = UpdateTask {
                title,
                description: desc,
                status,
                specialization: spec,
                priority,
                blocked_by: None,
                metadata: None,
                claimed_by: None,
            };
            let task = store.update_task(task_id, input, None).await?;
            output::print_task(&task, fmt);
        }
        TaskCommand::Delete { id, force } => {
            if !force {
                bail!("Use --force to confirm deletion of task '{}'", id);
            }
            let task_id = parse_id(&id)?;
            store.delete_task(task_id).await?;
            println!("Deleted task {}", id);
        }
        TaskCommand::Claim { id, specialization } => {
            // We need an agent to claim. Create a temporary CLI agent for direct store access.
            let cli_agent = get_or_create_cli_agent(store).await?;

            match id {
                Some(task_id_str) => {
                    let task_id = parse_id(&task_id_str)?;
                    let task = store.claim_task_by_id(task_id, cli_agent).await?;
                    println!("Claimed {}: {} (now {})", task.id, task.title, task.status);
                    output::print_task(&task, fmt);
                }
                None => {
                    let task = store
                        .claim_next_task(cli_agent, specialization.as_deref())
                        .await?
                        .context("No claimable task found")?;
                    println!("Claimed {}: {} (now {})", task.id, task.title, task.status);
                    output::print_task(&task, fmt);
                }
            }
        }
        TaskCommand::Search { query, project: _, limit } => {
            let tasks = store.search_tasks(&query, limit).await?;
            output::print_tasks(&tasks, fmt);
        }
        TaskCommand::Stats { project } => {
            let stats = store.get_task_stats(project.as_deref()).await?;
            output::print_stats(&stats, fmt);
        }
    }
    Ok(())
}

fn parse_id(id: &str) -> anyhow::Result<TaskId> {
    let ulid: ulid::Ulid = id.parse().context(format!("Invalid task ID: '{}'", id))?;
    Ok(TaskId(ulid))
}

/// Get or create a persistent CLI agent for direct store access.
/// Looks for an agent named "__bastion_cli__"; creates one if it doesn't exist.
async fn get_or_create_cli_agent(store: &SqliteTaskStore) -> anyhow::Result<AgentId> {
    let agents = store.list_agents().await?;
    if let Some(cli_agent) = agents.iter().find(|a| a.name == "__bastion_cli__") {
        return Ok(cli_agent.id);
    }
    let created = store
        .create_agent(CreateAgent {
            name: "__bastion_cli__".into(),
            specializations: Some(vec![]),
            role: Some(bastion_core::models::Role::Admin),
        })
        .await?;
    Ok(created.agent.id)
}
