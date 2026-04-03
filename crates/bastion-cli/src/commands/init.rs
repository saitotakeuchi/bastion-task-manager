use std::path::Path;
use std::sync::Arc;

use anyhow::Context;
use clap::Args;

use bastion_core::auth::api_key;
use bastion_core::config::AppConfig;
use bastion_core::engine::ConfigStatusValidator;
use bastion_core::store::sqlite::SqliteTaskStore;

#[derive(Args)]
pub struct InitArgs {
    /// Path for the database file
    #[arg(long, default_value = "bastion.db")]
    pub db_path: String,

    /// Path for the config file
    #[arg(long, default_value = "bastion.toml")]
    pub config_path: String,
}

const DEFAULT_CONFIG_TEMPLATE: &str = r#"[server]
host = "127.0.0.1"
port = 3000
log_level = "info"

[database]
path = "{db_path}"
max_connections = 5
journal_mode = "wal"

[auth]
require_auth = true
registration_token = "{reg_token}"

[defaults]
task_status = "backlog"
task_priority = 0
agent_role = "agent"

[specializations]
general = { label = "General" }
coding = { label = "Coding" }
research = { label = "Research" }
planning = { label = "Planning" }
testing = { label = "Testing" }
review = { label = "Code Review" }

[statuses.backlog]
display_name = "Backlog"
description = "Task is recorded but not yet ready for work"
terminal = false
transitions = ["queued", "needs_human"]

[statuses.queued]
display_name = "Queued"
description = "Task is ready to be claimed by an agent"
terminal = false
transitions = ["in_progress", "backlog", "needs_human"]

[statuses.in_progress]
display_name = "In Progress"
description = "An agent is actively working on this task"
terminal = false
transitions = ["needs_review", "queued", "failed", "error", "needs_human"]

[statuses.needs_review]
display_name = "Needs Review"
description = "Work is done, awaiting review"
terminal = false
transitions = ["validating", "in_progress", "queued", "needs_human"]

[statuses.validating]
display_name = "Validating"
description = "Review is in progress"
terminal = false
transitions = ["done", "in_progress", "needs_review", "failed"]

[statuses.done]
display_name = "Done"
description = "Task is complete"
terminal = true
transitions = ["queued"]

[statuses.needs_human]
display_name = "Needs Human"
description = "Blocked on human input or decision"
terminal = false
transitions = ["backlog", "queued", "in_progress"]

[statuses.failed]
display_name = "Failed"
description = "Task failed and will not be retried automatically"
terminal = true
transitions = ["queued", "backlog"]

[statuses.error]
display_name = "Error"
description = "Task encountered an unexpected error"
terminal = true
transitions = ["queued", "backlog"]

[rag]
enabled = false
embedding_model = "all-MiniLM-L6-v2"
chunk_size = 512
chunk_overlap = 50
max_results = 10
min_relevance_score = 0.3
auto_retrieve_on_claim = true
"#;

pub async fn run(args: InitArgs) -> anyhow::Result<()> {
    let config_path = Path::new(&args.config_path);

    // Don't overwrite existing config
    if config_path.exists() {
        eprintln!("WARNING: Config file already exists at {}", args.config_path);
        eprintln!("Skipping config creation. Delete the file to regenerate.");
    } else {
        // Generate a registration token
        let reg_token = format!("reg_{}", &api_key::generate_api_key()[4..]);

        let config_content = DEFAULT_CONFIG_TEMPLATE
            .replace("{db_path}", &args.db_path)
            .replace("{reg_token}", &reg_token);

        std::fs::write(config_path, &config_content)
            .context("Failed to write config file")?;

        println!("Created config at {}", args.config_path);
        println!("Registration token: {}", reg_token);
        println!();
        println!("WARNING: Save this token. Agents need it to register via the API.");
    }

    // Initialize the database
    let config = AppConfig::load(&args.config_path)
        .context("Failed to load config — was it created?")?;
    let validator = Arc::new(ConfigStatusValidator::new(config.statuses.clone()));
    let _store = SqliteTaskStore::new(&config.database.path, validator)
        .await
        .context("Failed to initialize database")?;

    println!("Initialized database at {}", config.database.path);
    Ok(())
}
