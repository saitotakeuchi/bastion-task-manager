use anyhow::Context;
use clap::Subcommand;

use bastion_core::config::AppConfig;
use bastion_core::engine::ConfigStatusValidator;
use bastion_core::engine::state_machine::StatusValidator;

use crate::output;
use crate::OutputFormat;

#[derive(Subcommand)]
pub enum StatusCommand {
    /// List all configured statuses
    List,
    /// Show details for a specific status
    Info {
        /// Status key (e.g. "queued", "in_progress")
        key: String,
    },
}

pub async fn run(
    command: StatusCommand,
    config: &AppConfig,
    fmt: OutputFormat,
) -> anyhow::Result<()> {
    let validator = ConfigStatusValidator::new(config.statuses.clone());

    match command {
        StatusCommand::List => {
            let statuses = validator.all_statuses();
            output::print_statuses(&statuses, fmt);
        }
        StatusCommand::Info { key } => {
            let info = validator
                .get_status(&key)
                .context(format!("Status '{}' not found", key))?;
            output::print_status_detail(&info, fmt);
        }
    }
    Ok(())
}
