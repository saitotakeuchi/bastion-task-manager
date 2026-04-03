use clap::Subcommand;

use bastion_core::models::AuditFilter;
use bastion_core::store::sqlite::SqliteTaskStore;

use crate::output;
use crate::OutputFormat;

#[derive(Subcommand)]
pub enum AuditCommand {
    /// View audit log entries
    Log {
        #[arg(long)]
        actor: Option<String>,
        #[arg(long)]
        action: Option<String>,
        #[arg(long)]
        resource: Option<String>,
        #[arg(long)]
        since: Option<String>,
        #[arg(long, default_value = "25")]
        limit: i64,
    },
}

pub async fn run(
    command: AuditCommand,
    store: &SqliteTaskStore,
    fmt: OutputFormat,
) -> anyhow::Result<()> {
    match command {
        AuditCommand::Log {
            actor,
            action,
            resource,
            since,
            limit,
        } => {
            let since_dt = since
                .as_deref()
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.with_timezone(&chrono::Utc));

            let filter = AuditFilter {
                actor_id: actor,
                action,
                resource_type: resource,
                since: since_dt,
                limit: Some(limit),
            };

            let entries = store.list_audit(filter).await?;
            output::print_audit_entries(&entries, fmt);
        }
    }
    Ok(())
}
