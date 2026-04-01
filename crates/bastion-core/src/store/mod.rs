pub mod sqlite;

use async_trait::async_trait;

use crate::error::Result;
use crate::models::*;

/// Central storage abstraction. Every consumer (server, CLI) goes through this.
#[async_trait]
pub trait TaskStore: Send + Sync + 'static {
    // Tasks
    async fn create_task(&self, input: CreateTask, created_by: Option<AgentId>) -> Result<Task>;
    async fn get_task(&self, id: TaskId) -> Result<Option<Task>>;
    async fn update_task(
        &self,
        id: TaskId,
        input: UpdateTask,
        actor: Option<AgentId>,
    ) -> Result<Task>;
    async fn delete_task(&self, id: TaskId) -> Result<()>;
    async fn list_tasks(&self, filter: TaskFilter) -> Result<Vec<Task>>;
    async fn search_tasks(&self, query: &str, limit: i64) -> Result<Vec<Task>>;
    async fn claim_task_by_id(&self, task_id: TaskId, agent_id: AgentId) -> Result<Task>;
    async fn claim_next_task(
        &self,
        agent_id: AgentId,
        specialization: Option<&str>,
    ) -> Result<Option<Task>>;
    async fn merge_metadata(&self, task_id: TaskId, patch: serde_json::Value) -> Result<Task>;
    async fn is_task_blocked(&self, task_id: TaskId) -> Result<bool>;

    // Projects
    async fn list_projects(&self) -> Result<Vec<ProjectSummary>>;
    async fn create_project_plan(
        &self,
        plan: ProjectPlan,
        created_by: Option<AgentId>,
    ) -> Result<Vec<Task>>;

    // Agents
    async fn create_agent(&self, input: CreateAgent) -> Result<AgentWithKey>;
    async fn get_agent(&self, id: AgentId) -> Result<Option<Agent>>;
    async fn get_agent_by_key_lookup(&self, lookup_hash: &str) -> Result<Option<Agent>>;
    async fn update_agent_last_seen(&self, id: AgentId) -> Result<()>;
    async fn list_agents(&self) -> Result<Vec<Agent>>;
    async fn deactivate_agent(&self, id: AgentId) -> Result<()>;
    async fn rotate_agent_key(&self, id: AgentId) -> Result<AgentWithKey>;

    // Audit
    async fn log_audit(&self, entry: AuditEntry) -> Result<()>;
    async fn list_audit(&self, filter: AuditFilter) -> Result<Vec<AuditEntry>>;

    // Stats
    async fn get_task_stats(&self, project_id: Option<&str>) -> Result<TaskStats>;
}
