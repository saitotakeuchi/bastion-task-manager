use std::sync::Arc;

use anyhow::Context;
use clap::Args;

use bastion_core::config::AppConfig;
use bastion_core::engine::ConfigStatusValidator;
use bastion_core::events::EventBus;
use bastion_core::store::sqlite::SqliteTaskStore;
use bastion_server::app::build_router;
use bastion_server::state::AppState;

#[derive(Args)]
pub struct ServeArgs {
    /// Host to bind to (overrides config)
    #[arg(long)]
    pub host: Option<String>,

    /// Port to bind to (overrides config)
    #[arg(long)]
    pub port: Option<u16>,
}

pub async fn run(args: ServeArgs, config_path: &str) -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let config = AppConfig::load(config_path).context("Failed to load config")?;

    let host = args.host.as_deref().unwrap_or(&config.server.host);
    let port = args.port.unwrap_or(config.server.port);
    let addr = format!("{}:{}", host, port);

    let status_validator = Arc::new(ConfigStatusValidator::new(config.statuses.clone()));
    let event_bus = Arc::new(EventBus::new(256));

    let store = SqliteTaskStore::new(&config.database.path, status_validator.clone())
        .await
        .context("Failed to initialize database")?
        .with_event_bus(event_bus.clone());

    let state = AppState {
        store: Arc::new(store),
        config: Arc::new(config.clone()),
        event_bus,
        status_validator,
        #[cfg(feature = "rag")]
        context_service: None,
    };

    let app = build_router(state);

    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .context(format!("Failed to bind to {}", addr))?;
    tracing::info!("listening on {}", addr);

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("Server error")?;

    Ok(())
}

async fn shutdown_signal() {
    tokio::signal::ctrl_c()
        .await
        .expect("Failed to install CTRL+C signal handler");
    tracing::info!("Shutdown signal received, shutting down gracefully...");
}
