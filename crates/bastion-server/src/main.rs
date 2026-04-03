use std::sync::Arc;

use anyhow::Context;
use bastion_core::config::AppConfig;
use bastion_core::engine::ConfigStatusValidator;
use bastion_core::events::EventBus;
use bastion_core::store::sqlite::SqliteTaskStore;
use tracing_subscriber::EnvFilter;

mod app;
mod error;
mod extractors;
mod middleware;
mod response;
mod routes;
pub mod sse;
mod state;

use state::AppState;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Initialize tracing
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    // Load config
    let config = AppConfig::load("bastion.toml").context("Failed to load bastion.toml")?;
    let addr = format!("{}:{}", config.server.host, config.server.port);

    // Build status validator from config
    let status_validator = Arc::new(ConfigStatusValidator::new(config.statuses.clone()));

    // Create event bus
    let event_bus = Arc::new(EventBus::new(256));

    // Initialize store (creates/migrates DB)
    let store = SqliteTaskStore::new(&config.database.path, status_validator.clone())
        .await
        .context("Failed to initialize database")?
        .with_event_bus(event_bus.clone());

    let store = Arc::new(store);

    // Initialize ContextService if rag feature is enabled
    #[cfg(feature = "rag")]
    let context_service = if config.rag.enabled {
        tracing::info!("Initializing RAG context service...");
        let embedder = Arc::new(
            bastion_core::context::embedder::FastEmbedEmbedder::new()
                .context("Failed to initialize embedding model")?,
        );
        let vector_store = Arc::new(
            bastion_core::context::memory_store::MemoryVectorStore::new(store.pool().clone())
                .await
                .map_err(|e| anyhow::anyhow!("Failed to initialize vector store: {}", e))?,
        );
        Some(Arc::new(bastion_core::context::ContextService::new(
            embedder,
            vector_store,
            config.rag.clone(),
        )))
    } else {
        tracing::info!("RAG module disabled in config");
        None
    };

    // Build app state
    let state = AppState {
        store,
        config: Arc::new(config),
        event_bus,
        status_validator,
        #[cfg(feature = "rag")]
        context_service,
    };

    // Build router
    let app = app::build_router(state);

    // Start server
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
