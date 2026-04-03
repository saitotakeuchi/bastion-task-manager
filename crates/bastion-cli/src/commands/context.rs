use clap::Subcommand;

use crate::OutputFormat;

#[derive(Subcommand)]
pub enum ContextCommand {
    /// Store context from text or a file
    Store {
        /// Inline content to store
        #[arg(long)]
        content: Option<String>,
        /// Read content from a file
        #[arg(long)]
        file: Option<String>,
        /// Associate with a task ID
        #[arg(long)]
        task: Option<String>,
        /// Associate with a project
        #[arg(long)]
        project: Option<String>,
        /// Content type (e.g., text/plain, text/markdown)
        #[arg(long, name = "type")]
        content_type: Option<String>,
        /// Title for the context entry
        #[arg(long)]
        title: Option<String>,
    },
    /// Query stored context semantically
    Query {
        /// Search query
        query: String,
        /// Filter by task ID
        #[arg(long)]
        task: Option<String>,
        /// Filter by project
        #[arg(long)]
        project: Option<String>,
        /// Maximum number of results
        #[arg(long, default_value = "5")]
        limit: usize,
    },
    /// Delete a context entry by ID
    Delete {
        /// Context chunk ID
        id: String,
    },
}

#[cfg(feature = "rag")]
pub async fn run(
    command: ContextCommand,
    store: &bastion_core::store::sqlite::SqliteTaskStore,
    config: &bastion_core::config::AppConfig,
    fmt: OutputFormat,
) -> anyhow::Result<()> {
    use std::sync::Arc;
    use bastion_core::context::embedder::FastEmbedEmbedder;
    use bastion_core::context::memory_store::MemoryVectorStore;
    use bastion_core::context::{ContextQuery, ContextService, StoreContextInput};
    use bastion_core::models::TaskId;

    if !config.rag.enabled {
        anyhow::bail!("RAG module not enabled in config (set rag.enabled = true)");
    }

    let embedder = Arc::new(FastEmbedEmbedder::new().map_err(|e| anyhow::anyhow!("{}", e))?);
    let vector_store = Arc::new(
        MemoryVectorStore::new(store.pool().clone())
            .await
            .map_err(|e| anyhow::anyhow!("{}", e))?,
    );
    let svc = ContextService::new(embedder, vector_store, config.rag.clone());

    match command {
        ContextCommand::Store {
            content,
            file,
            task,
            project,
            content_type,
            title,
        } => {
            let text = match (content, file) {
                (Some(c), _) => c,
                (_, Some(path)) => std::fs::read_to_string(&path)
                    .map_err(|e| anyhow::anyhow!("Failed to read file '{}': {}", path, e))?,
                _ => anyhow::bail!("Either --content or --file must be provided"),
            };

            let task_id = task
                .as_deref()
                .map(|s| {
                    s.parse::<ulid::Ulid>()
                        .map(TaskId)
                        .map_err(|_| anyhow::anyhow!("Invalid task ID: {}", s))
                })
                .transpose()?;

            let input = StoreContextInput {
                content: text.clone(),
                content_type,
                task_id,
                project_id: project,
                title: title.clone(),
                source_metadata: serde_json::json!({}),
            };

            let stored = svc.store_context(input, None).await?;

            match fmt {
                OutputFormat::Json => {
                    let output: Vec<serde_json::Value> = stored
                        .iter()
                        .map(|c| {
                            serde_json::json!({
                                "id": c.id.to_string(),
                                "content_type": c.content_type,
                                "project_id": c.project_id,
                                "task_id": c.task_id,
                            })
                        })
                        .collect();
                    println!("{}", serde_json::to_string_pretty(&output)?);
                }
                _ => {
                    let display_title = title.as_deref().unwrap_or("(untitled)");
                    let size = text.len();
                    let count = stored.len();
                    if let Some(first) = stored.first() {
                        println!(
                            "Stored ctx_{}: {} ({} bytes, {} chunks)",
                            &first.id.to_string()[..8],
                            display_title,
                            size,
                            count,
                        );
                    }
                }
            }
        }
        ContextCommand::Query {
            query,
            task,
            project,
            limit,
        } => {
            let task_id = task
                .as_deref()
                .map(|s| {
                    s.parse::<ulid::Ulid>()
                        .map(TaskId)
                        .map_err(|_| anyhow::anyhow!("Invalid task ID: {}", s))
                })
                .transpose()?;

            let query = ContextQuery {
                query,
                task_id,
                project_id: project,
                limit,
            };

            let results = svc.query_context(query).await?;

            match fmt {
                OutputFormat::Json => {
                    println!("{}", serde_json::to_string_pretty(&results)?);
                }
                OutputFormat::Minimal => {
                    for r in &results {
                        println!(
                            "{}  [{:.2}]  {}",
                            r.id,
                            r.relevance_score,
                            truncate_str(&r.content, 60),
                        );
                    }
                }
                OutputFormat::Table => {
                    if results.is_empty() {
                        println!("No results found.");
                    } else {
                        for r in &results {
                            println!(
                                "{}  [{:.2}]  {}  {}",
                                r.id,
                                r.relevance_score,
                                r.content_type,
                                truncate_str(&r.content, 60),
                            );
                        }
                    }
                }
            }
        }
        ContextCommand::Delete { id } => {
            let ulid = id
                .parse::<ulid::Ulid>()
                .map_err(|_| anyhow::anyhow!("Invalid ID: {}", id))?;

            let deleted = svc.delete_by_id(ulid).await?;

            if deleted {
                match fmt {
                    OutputFormat::Json => {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&serde_json::json!({
                                "id": id,
                                "deleted": true,
                            }))?
                        );
                    }
                    _ => println!("Deleted context chunk {}", id),
                }
            } else {
                anyhow::bail!("Context chunk '{}' not found", id);
            }
        }
    }

    Ok(())
}

#[cfg(feature = "rag")]
fn truncate_str(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_string()
    } else {
        format!("{}...", &s[..max - 3])
    }
}

#[cfg(not(feature = "rag"))]
pub async fn run(
    _command: ContextCommand,
    _store: &bastion_core::store::sqlite::SqliteTaskStore,
    _config: &bastion_core::config::AppConfig,
    _fmt: OutputFormat,
) -> anyhow::Result<()> {
    eprintln!("RAG module not enabled. Rebuild with --features rag to enable context commands.");
    std::process::exit(1);
}
