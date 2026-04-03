use anyhow::Context;
use clap::Subcommand;

use bastion_core::models::project::{PlanNode, ProjectPlan};
use bastion_core::store::sqlite::SqliteTaskStore;

use crate::output;
use crate::OutputFormat;

#[derive(Subcommand)]
pub enum ProjectCommand {
    /// List projects
    List,
    /// Create a project plan from a TOML file
    Plan {
        /// Project ID
        project_id: String,
        /// Plan file path (TOML)
        #[arg(long)]
        file: String,
    },
}

/// TOML format for plan files:
/// ```toml
/// [[tasks]]
/// title = "Root task"
/// specialization = "backend"
///
/// [[tasks.subtasks]]
/// title = "Child task"
/// ```
#[derive(serde::Deserialize)]
struct PlanFile {
    tasks: Vec<PlanNode>,
}

pub async fn run(
    command: ProjectCommand,
    store: &SqliteTaskStore,
    fmt: OutputFormat,
) -> anyhow::Result<()> {
    match command {
        ProjectCommand::List => {
            let projects = store.list_projects().await?;
            output::print_projects(&projects, fmt);
        }
        ProjectCommand::Plan { project_id, file } => {
            let content =
                std::fs::read_to_string(&file).context(format!("Failed to read plan file '{}'", file))?;
            let plan_file: PlanFile =
                toml::from_str(&content).context("Failed to parse plan TOML")?;

            let plan = ProjectPlan {
                project_id: project_id.clone(),
                tasks: plan_file.tasks,
            };

            let tasks = store.create_project_plan(plan, None).await?;
            println!(
                "Created {} tasks in project '{}'",
                tasks.len(),
                project_id
            );
            output::print_tasks(&tasks, fmt);
        }
    }
    Ok(())
}
