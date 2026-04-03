use clap::Subcommand;

use bastion_core::models::CreateFeedback;
use bastion_core::store::sqlite::SqliteTaskStore;

use crate::output;
use crate::OutputFormat;

#[derive(Subcommand)]
pub enum FeedbackCommand {
    /// Submit feedback about a missing feature or issue
    Add {
        /// Feedback message
        message: String,
        /// Category: feature_request, bug, usability, other
        #[arg(long, short, default_value = "feature_request")]
        category: String,
    },
    /// List all submitted feedback
    List,
    /// Clear all feedback entries
    Clear,
}

pub async fn run(
    command: FeedbackCommand,
    store: &SqliteTaskStore,
    fmt: OutputFormat,
) -> anyhow::Result<()> {
    match command {
        FeedbackCommand::Add { message, category } => {
            let entry = store
                .create_feedback(
                    CreateFeedback {
                        category: Some(category),
                        message,
                    },
                    None,
                )
                .await?;
            output::print_feedback_entry(&entry, fmt);
        }
        FeedbackCommand::List => {
            let entries = store.list_feedback().await?;
            output::print_feedback_list(&entries, fmt);
        }
        FeedbackCommand::Clear => {
            let count = store.clear_feedback().await?;
            match fmt {
                OutputFormat::Json => {
                    println!("{}", serde_json::json!({"cleared": count}));
                }
                _ => {
                    println!("Cleared {} feedback entries.", count);
                }
            }
        }
    }
    Ok(())
}
