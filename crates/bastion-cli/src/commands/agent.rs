use anyhow::Context;
use clap::Subcommand;

use bastion_core::models::{AgentId, CreateAgent, Role};
use bastion_core::store::sqlite::SqliteTaskStore;

use crate::output;
use crate::OutputFormat;

#[derive(Subcommand)]
pub enum AgentCommand {
    /// Register a new agent
    Register {
        #[arg(long)]
        name: String,
        #[arg(long, value_delimiter = ',')]
        specializations: Option<Vec<String>>,
        #[arg(long)]
        role: Option<String>,
    },
    /// List all agents
    List,
    /// Get agent details
    Info {
        /// Agent ID
        id: String,
    },
    /// Rotate an agent's API key
    RotateKey {
        /// Agent ID
        id: String,
    },
}

pub async fn run(
    command: AgentCommand,
    store: &SqliteTaskStore,
    fmt: OutputFormat,
) -> anyhow::Result<()> {
    match command {
        AgentCommand::Register {
            name,
            specializations,
            role,
        } => {
            let role = match role.as_deref() {
                Some("admin") => Some(Role::Admin),
                Some("viewer") => Some(Role::Viewer),
                Some("agent") | None => Some(Role::Agent),
                Some(other) => anyhow::bail!("Invalid role '{}'. Use: admin, agent, viewer", other),
            };
            let result = store
                .create_agent(CreateAgent {
                    name: name.clone(),
                    specializations,
                    role,
                })
                .await?;

            println!("Registered agent: {}", result.agent.id);
            println!("Name:    {}", result.agent.name);
            println!("Role:    {:?}", result.agent.role);
            println!("API Key: {}", result.api_key);
            println!();
            println!("WARNING: Save this key now. It will not be shown again.");
        }
        AgentCommand::List => {
            let agents = store.list_agents().await?;
            output::print_agents(&agents, fmt);
        }
        AgentCommand::Info { id } => {
            let agent_id = parse_agent_id(&id)?;
            let agent = store
                .get_agent(agent_id)
                .await?
                .context(format!("Agent '{}' not found", id))?;
            output::print_agent(&agent, fmt);
        }
        AgentCommand::RotateKey { id } => {
            let agent_id = parse_agent_id(&id)?;
            let result = store.rotate_agent_key(agent_id).await?;
            println!("Rotated key for agent: {}", result.agent.id);
            println!("New API Key: {}", result.api_key);
            println!();
            println!("WARNING: Save this key now. It will not be shown again.");
        }
    }
    Ok(())
}

fn parse_agent_id(id: &str) -> anyhow::Result<AgentId> {
    let ulid: ulid::Ulid = id.parse().context(format!("Invalid agent ID: '{}'", id))?;
    Ok(AgentId(ulid))
}
