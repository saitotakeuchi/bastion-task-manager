use std::io::IsTerminal;
use std::sync::Arc;

use anyhow::Context;
use clap::{Parser, Subcommand, ValueEnum};

use bastion_core::config::AppConfig;
use bastion_core::engine::ConfigStatusValidator;
use bastion_core::events::EventBus;
use bastion_core::store::sqlite::SqliteTaskStore;

mod commands;
mod output;

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum OutputFormat {
    Table,
    Json,
    Minimal,
}

#[derive(Parser)]
#[command(name = "bastion", about = "Security-first, agent-focused task manager")]
#[command(version, propagate_version = true)]
pub struct Cli {
    /// Config file path
    #[arg(long, global = true, env = "BASTION_CONFIG", default_value = "bastion.toml")]
    config: String,

    /// Output format (auto-detects: table for TTY, json for piped)
    #[arg(long, global = true, value_enum, env = "BASTION_FORMAT")]
    format: Option<OutputFormat>,

    /// Verbose output
    #[arg(long, short, global = true)]
    verbose: bool,

    /// Suppress non-essential output
    #[arg(long, short, global = true)]
    quiet: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Initialize config and database
    Init(commands::init::InitArgs),
    /// Start the REST API server
    Serve(commands::serve::ServeArgs),
    /// Task operations
    Task {
        #[command(subcommand)]
        command: commands::task::TaskCommand,
    },
    /// Agent operations
    Agent {
        #[command(subcommand)]
        command: commands::agent::AgentCommand,
    },
    /// Project operations
    Project {
        #[command(subcommand)]
        command: commands::project::ProjectCommand,
    },
    /// Audit log
    Audit {
        #[command(subcommand)]
        command: commands::audit::AuditCommand,
    },
    /// Status configuration info
    Status {
        #[command(subcommand)]
        command: commands::status::StatusCommand,
    },
    /// Configuration management
    Config {
        #[command(subcommand)]
        command: commands::config::ConfigCommand,
    },
    /// Context / RAG operations
    Context {
        #[command(subcommand)]
        command: commands::context::ContextCommand,
    },
    /// Show the agent integration guide
    Guide,
    /// Submit or view agent feedback on missing features
    Feedback {
        #[command(subcommand)]
        command: commands::feedback::FeedbackCommand,
    },
    /// Import data from galaxy-map board.db
    MigrateFromGalaxyMap(commands::migrate::MigrateArgs),
}

impl Cli {
    fn effective_format(&self) -> OutputFormat {
        self.format.unwrap_or_else(|| {
            if std::io::stdout().is_terminal() {
                OutputFormat::Table
            } else {
                OutputFormat::Json
            }
        })
    }
}

/// Open the store directly (no HTTP roundtrip).
async fn open_store(config_path: &str) -> anyhow::Result<(SqliteTaskStore, AppConfig)> {
    let config = AppConfig::load(config_path).context("Failed to load config")?;
    let validator = Arc::new(ConfigStatusValidator::new(config.statuses.clone()));
    let event_bus = Arc::new(EventBus::new(256));
    let store = SqliteTaskStore::new(&config.database.path, validator)
        .await
        .context("Failed to initialize database")?
        .with_event_bus(event_bus);
    Ok((store, config))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let fmt = cli.effective_format();

    match cli.command {
        Commands::Init(args) => commands::init::run(args).await,
        Commands::Serve(args) => commands::serve::run(args, &cli.config).await,
        Commands::Task { command } => {
            let (store, config) = open_store(&cli.config).await?;
            commands::task::run(command, &store, &config, fmt).await
        }
        Commands::Agent { command } => {
            let (store, _config) = open_store(&cli.config).await?;
            commands::agent::run(command, &store, fmt).await
        }
        Commands::Project { command } => {
            let (store, _config) = open_store(&cli.config).await?;
            commands::project::run(command, &store, fmt).await
        }
        Commands::Audit { command } => {
            let (store, _config) = open_store(&cli.config).await?;
            commands::audit::run(command, &store, fmt).await
        }
        Commands::Status { command } => {
            let (_, config) = open_store(&cli.config).await?;
            commands::status::run(command, &config, fmt).await
        }
        Commands::Config { command } => {
            commands::config::run(command, &cli.config).await
        }
        Commands::Context { command } => {
            let (store, config) = open_store(&cli.config).await?;
            commands::context::run(command, &store, &config, fmt).await
        }
        Commands::Guide => {
            commands::guide::run(fmt);
            Ok(())
        }
        Commands::Feedback { command } => {
            let (store, _config) = open_store(&cli.config).await?;
            commands::feedback::run(command, &store, fmt).await
        }
        Commands::MigrateFromGalaxyMap(args) => {
            let (store, config) = open_store(&cli.config).await?;
            commands::migrate::run(args, &store, &config).await
        }
    }
}
