use std::process::Command;

use anyhow::Context;
use clap::Subcommand;

#[derive(Subcommand)]
pub enum ConfigCommand {
    /// Show the resolved config
    Show,
    /// Open the config file in $EDITOR
    Edit,
}

pub async fn run(command: ConfigCommand, config_path: &str) -> anyhow::Result<()> {
    match command {
        ConfigCommand::Show => {
            let content = std::fs::read_to_string(config_path)
                .context(format!("Failed to read config at '{}'", config_path))?;
            println!("{}", content);
        }
        ConfigCommand::Edit => {
            let editor = std::env::var("EDITOR").unwrap_or_else(|_| "vi".into());
            let status = Command::new(&editor)
                .arg(config_path)
                .status()
                .context(format!("Failed to launch editor '{}'", editor))?;
            if !status.success() {
                anyhow::bail!("Editor exited with status: {}", status);
            }
        }
    }
    Ok(())
}
