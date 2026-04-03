use std::path::Path;

use anyhow::Context;
use clap::Args;

use bastion_core::models::agent::CreateAgent;
use bastion_core::models::task::CreateTask;
use bastion_core::store::sqlite::SqliteTaskStore;
use bastion_core::config::AppConfig;

#[derive(Args, Debug)]
pub struct MigrateArgs {
    /// Path to the galaxy-map board.db file
    #[arg(long)]
    pub db_path: String,
}

struct GalaxyTask {
    id: String,
    title: String,
    description: Option<String>,
    status: String,
    priority: i32,
    metadata: String,
    blocked_by: String,
    // created_at and updated_at are read from source but not used directly
    // (new timestamps are generated on import)
    _created_at: String,
    _updated_at: String,
}

pub async fn run(args: MigrateArgs, store: &SqliteTaskStore, config: &AppConfig) -> anyhow::Result<()> {
    let source_path = &args.db_path;

    if !Path::new(source_path).exists() {
        anyhow::bail!("Galaxy-map database not found at: {}", source_path);
    }

    println!("Opening galaxy-map database: {}", source_path);

    // Open the source database read-only
    let source_pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect(&format!("sqlite:{}?mode=ro", source_path))
        .await
        .context("Failed to open galaxy-map database")?;

    // Read all tasks from the galaxy-map tasks table
    #[allow(clippy::type_complexity)]
    let rows: Vec<(String, String, Option<String>, String, i32, String, String, String, String)> =
        sqlx::query_as(
            "SELECT id, title, description, status, COALESCE(priority, 0), \
             COALESCE(metadata, '{}'), COALESCE(blocked_by, '[]'), \
             created_at, updated_at FROM tasks"
        )
        .fetch_all(&source_pool)
        .await
        .context("Failed to read tasks from galaxy-map database. Is this a valid galaxy-map board.db?")?;

    let tasks: Vec<GalaxyTask> = rows.into_iter().map(|r| GalaxyTask {
        id: r.0,
        title: r.1,
        description: r.2,
        status: r.3,
        priority: r.4,
        metadata: r.5,
        blocked_by: r.6,
        _created_at: r.7,
        _updated_at: r.8,
    }).collect();

    if tasks.is_empty() {
        println!("No tasks found in galaxy-map database.");
        return Ok(());
    }

    // Build status mapping from config
    let valid_statuses: Vec<String> = config.statuses.keys().cloned().collect();
    let mut status_warnings: Vec<String> = Vec::new();
    let mut imported = 0;
    let mut mapped = 0;

    println!("Found {} tasks in galaxy-map database.", tasks.len());
    println!("Importing...");

    for task in &tasks {
        // Map status
        let target_status = if valid_statuses.iter().any(|s| s == &task.status) {
            mapped += 1;
            task.status.clone()
        } else {
            let warning = format!(
                "Unknown status '{}' for task '{}' — mapped to 'backlog'",
                task.status, task.title
            );
            status_warnings.push(warning);
            "backlog".to_string()
        };

        // Parse metadata
        let metadata: serde_json::Value = serde_json::from_str(&task.metadata)
            .unwrap_or(serde_json::json!({}));

        // Parse blocked_by
        let blocked_by_ids: Vec<bastion_core::models::task::TaskId> =
            serde_json::from_str::<Vec<String>>(&task.blocked_by)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|s| s.parse::<ulid::Ulid>().ok().map(bastion_core::models::task::TaskId))
                .collect();

        // Parse task ID
        let task_id = task.id.parse::<ulid::Ulid>()
            .ok()
            .map(bastion_core::models::task::TaskId);

        let create = CreateTask {
            id: task_id,
            project_id: None,
            title: task.title.clone(),
            description: task.description.clone(),
            status: Some(target_status),
            specialization: None,
            priority: Some(task.priority),
            blocked_by: if blocked_by_ids.is_empty() { None } else { Some(blocked_by_ids) },
            metadata: Some(metadata),
        };

        match store.create_task(create, None).await {
            Ok(_) => imported += 1,
            Err(e) => {
                eprintln!("Warning: Failed to import task '{}': {}", task.title, e);
            }
        }
    }

    // Create a bootstrap admin agent
    println!();
    let agent = store.create_agent(CreateAgent {
        name: "migration-admin".to_string(),
        specializations: None,
        role: Some(bastion_core::models::agent::Role::Admin),
    }).await.context("Failed to create bootstrap admin agent")?;

    // Print migration report
    println!("=== Migration Report ===");
    println!("Total tasks in source:  {}", tasks.len());
    println!("Successfully imported:  {}", imported);
    println!("Statuses mapped exact:  {}", mapped);
    println!("Status warnings:        {}", status_warnings.len());

    for warning in &status_warnings {
        println!("  WARNING: {}", warning);
    }

    println!();
    println!("Bootstrap admin agent created:");
    println!("  Agent ID: {}", agent.agent.id);
    println!("  API Key:  {}", agent.api_key);
    println!("  WARNING: Save this key now. It will not be shown again.");

    Ok(())
}
