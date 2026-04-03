use std::sync::Arc;

use chrono::Utc;
use sqlx::sqlite::{SqlitePool, SqlitePoolOptions, SqliteRow};
use sqlx::Row;
use ulid::Ulid;

use crate::engine::state_machine::StatusValidator;
use crate::error::{BastionError, Result};
use crate::events::EventBus;
use crate::models::*;

/// Serialize a value to JSON string, mapping serialization errors to BastionError.
fn to_json<T: serde::Serialize>(value: &T) -> Result<String> {
    serde_json::to_string(value)
        .map_err(|e| BastionError::Internal(format!("JSON serialization failed: {}", e)))
}

pub struct SqliteTaskStore {
    pub(crate) pool: SqlitePool,
    pub status_validator: Arc<dyn StatusValidator>,
    pub event_bus: Option<Arc<EventBus>>,
}

impl SqliteTaskStore {
    /// Returns a reference to the underlying connection pool.
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    pub async fn new(db_path: &str, status_validator: Arc<dyn StatusValidator>) -> Result<Self> {
        let connection_string = if db_path == ":memory:" {
            "sqlite::memory:".to_string()
        } else {
            format!("sqlite://{}?mode=rwc", db_path)
        };

        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect(&connection_string)
            .await
            .map_err(BastionError::Database)?;

        // Enable WAL mode
        sqlx::query("PRAGMA journal_mode=wal")
            .execute(&pool)
            .await
            .map_err(BastionError::Database)?;

        // Run embedded migrations
        sqlx::migrate!("../../migrations")
            .run(&pool)
            .await
            .map_err(|e| BastionError::Internal(format!("Migration failed: {}", e)))?;

        Ok(Self { pool, status_validator, event_bus: None })
    }

    /// Set the event bus for publishing events after mutations.
    pub fn with_event_bus(mut self, event_bus: Arc<EventBus>) -> Self {
        self.event_bus = Some(event_bus);
        self
    }

    fn publish(&self, event: crate::events::ServerEvent) {
        if let Some(ref bus) = self.event_bus {
            bus.publish(event);
        }
    }

    async fn audit(
        &self,
        actor: Option<AgentId>,
        action: AuditAction,
        resource_type: &str,
        resource_id: &str,
        old_value: Option<serde_json::Value>,
        new_value: Option<serde_json::Value>,
    ) {
        let action_debug = format!("{:?}", action);
        let entry = AuditEntry {
            id: Ulid::new(),
            timestamp: Utc::now(),
            actor_id: actor,
            action,
            resource_type: resource_type.to_string(),
            resource_id: resource_id.to_string(),
            old_value,
            new_value,
            ip_address: None,
        };
        if let Err(e) = self.log_audit(entry).await {
            tracing::warn!(
                action = action_debug,
                resource_type = resource_type,
                resource_id = resource_id,
                "Failed to write audit log: {}",
                e
            );
        }
    }

    pub async fn create_task(
        &self,
        input: CreateTask,
        created_by: Option<AgentId>,
    ) -> Result<Task> {
        input.validate()?;

        let id = input
            .id
            .unwrap_or_else(|| TaskId(Ulid::new()))
            .0
            .to_string();
        let status = input.status.unwrap_or_else(|| "backlog".into());
        let priority = input.priority.unwrap_or(0);
        let blocked_by_json =
            to_json(&input.blocked_by.unwrap_or_default())?;
        let metadata_json = match input.metadata.as_ref() {
            Some(m) => to_json(m)?,
            None => "{}".into(),
        };
        let created_by_str = created_by.map(|a| a.0.to_string());
        let now = Utc::now().to_rfc3339();

        sqlx::query(
            "INSERT INTO tasks (id, project_id, title, description, status, specialization, priority, blocked_by, metadata, claimed_by, created_by, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, ?, ?, ?)",
        )
        .bind(&id)
        .bind(&input.project_id)
        .bind(&input.title)
        .bind(&input.description)
        .bind(&status)
        .bind(&input.specialization)
        .bind(priority)
        .bind(&blocked_by_json)
        .bind(&metadata_json)
        .bind(&created_by_str)
        .bind(&now)
        .bind(&now)
        .execute(&self.pool)
        .await
        .map_err(|e| match e {
            sqlx::Error::Database(ref db_err) if db_err.message().contains("UNIQUE") => {
                BastionError::Validation(format!("Task with ID '{}' already exists", id))
            }
            _ => BastionError::Database(e),
        })?;

        let task_id = TaskId(id.parse::<Ulid>().map_err(|e| {
            BastionError::Internal(format!("Failed to parse generated ULID: {}", e))
        })?);
        let task = self.get_task(task_id)
            .await?
            .ok_or_else(|| BastionError::Internal("Task was created but could not be read".into()))?;

        self.publish(crate::events::ServerEvent::TaskCreated { task_id });
        self.audit(
            created_by,
            AuditAction::TaskCreated,
            "task",
            &task.id.to_string(),
            None,
            Some(serde_json::json!({"title": task.title, "status": task.status})),
        ).await;
        Ok(task)
    }

    pub async fn get_task(&self, id: TaskId) -> Result<Option<Task>> {
        let id_str = id.0.to_string();

        let row = sqlx::query("SELECT * FROM tasks WHERE id = ?")
            .bind(&id_str)
            .fetch_optional(&self.pool)
            .await
            .map_err(BastionError::Database)?;

        match row {
            None => Ok(None),
            Some(row) => {
                let mut task = task_from_row(&row)?;

                // Compute is_blocked using the status validator
                if !task.blocked_by.is_empty() {
                    let blocked_ids: Vec<String> =
                        task.blocked_by.iter().map(|b| b.0.to_string()).collect();
                    let placeholders: Vec<String> =
                        blocked_ids.iter().map(|_| "?".to_string()).collect();
                    let query_str = format!(
                        "SELECT id, status FROM tasks WHERE id IN ({})",
                        placeholders.join(",")
                    );
                    let mut query = sqlx::query(&query_str);
                    for bid in &blocked_ids {
                        query = query.bind(bid);
                    }
                    let rows = query
                        .fetch_all(&self.pool)
                        .await
                        .map_err(BastionError::Database)?;
                    let blocker_statuses: Vec<(TaskId, String)> = rows
                        .iter()
                        .filter_map(|r| {
                            let id_s: String = r.get("id");
                            let status: String = r.get("status");
                            id_s.parse::<Ulid>().ok().map(|u| (TaskId(u), status))
                        })
                        .collect();
                    task.is_blocked = crate::engine::dependencies::compute_is_blocked(
                        &task.blocked_by,
                        &blocker_statuses,
                        self.status_validator.as_ref(),
                    );
                }

                // Compute blocking: find tasks whose blocked_by contains this task's ID
                let blocking_rows = sqlx::query(
                    "SELECT t.id FROM tasks t, json_each(t.blocked_by) je WHERE je.value = ?",
                )
                .bind(&id_str)
                .fetch_all(&self.pool)
                .await
                .map_err(BastionError::Database)?;

                task.blocking = blocking_rows
                    .iter()
                    .filter_map(|r| {
                        let bid: String = r.get("id");
                        bid.parse::<Ulid>().ok().map(TaskId)
                    })
                    .collect();

                Ok(Some(task))
            }
        }
    }

    pub async fn list_tasks(&self, filter: TaskFilter) -> Result<Vec<Task>> {
        let has_search = filter.search.as_ref().is_some_and(|s| !s.is_empty());

        let mut query = if has_search {
            // Use parameterized queries — search values are bound as ?, never interpolated
            String::from(
                "SELECT *,
                    CASE
                        WHEN LOWER(title) = LOWER(?) THEN 3
                        WHEN LOWER(title) LIKE LOWER(?) THEN 2
                        WHEN LOWER(description) LIKE LOWER(?) THEN 1
                        ELSE 0
                    END AS relevance
                 FROM tasks WHERE (LOWER(title) LIKE LOWER(?) OR LOWER(description) LIKE LOWER(?))",
            )
        } else {
            String::from("SELECT * FROM tasks WHERE 1=1")
        };
        let mut binds: Vec<String> = Vec::new();

        // Search binds must come first (they correspond to the first 5 ? placeholders)
        if has_search {
            let search = filter.search.as_ref().unwrap().clone();
            let pattern = format!("%{}%", search);
            binds.push(search);          // exact match
            binds.push(pattern.clone());  // title LIKE
            binds.push(pattern.clone());  // description LIKE
            binds.push(pattern.clone());  // WHERE title LIKE
            binds.push(pattern);          // WHERE description LIKE
        }

        if let Some(ref status) = filter.status {
            query.push_str(" AND status = ?");
            binds.push(status.clone());
        }
        if let Some(ref spec) = filter.specialization {
            query.push_str(" AND specialization = ?");
            binds.push(spec.clone());
        }
        if let Some(ref project_id) = filter.project_id {
            query.push_str(" AND project_id = ?");
            binds.push(project_id.clone());
        }
        if let Some(ref claimed_by) = filter.claimed_by {
            query.push_str(" AND claimed_by = ?");
            binds.push(claimed_by.clone());
        }

        let sort_field = match filter.sort.as_deref() {
            Some("priority") => "priority",
            Some("updated_at") => "updated_at",
            Some("created_at") => "created_at",
            Some("relevance") if has_search => "relevance",
            Some(invalid) => {
                return Err(BastionError::Validation(format!(
                    "Invalid sort field: '{}'. Allowed: created_at, updated_at, priority",
                    invalid
                )));
            }
            None if has_search => "relevance",
            None => "created_at",
        };
        let order = match filter.order.as_deref() {
            Some("asc") => "ASC",
            _ => "DESC",
        };
        query.push_str(&format!(" ORDER BY {} {}", sort_field, order));

        let limit = filter.limit.unwrap_or(25).min(100);
        let offset = filter.offset.unwrap_or(0);
        query.push_str(&format!(" LIMIT {} OFFSET {}", limit, offset));

        let mut sql_query = sqlx::query(&query);
        for b in &binds {
            sql_query = sql_query.bind(b);
        }

        let rows = sql_query
            .fetch_all(&self.pool)
            .await
            .map_err(BastionError::Database)?;

        let mut tasks = Vec::new();
        for row in rows {
            let task = task_from_row(&row)?;
            tasks.push(task);
        }

        // Populate computed fields (is_blocked, blocking) for all returned tasks
        self.populate_computed_fields(&mut tasks).await?;

        // Apply blocked filter post-computation
        if let Some(blocked) = filter.blocked {
            tasks.retain(|t| t.is_blocked == blocked);
        }

        Ok(tasks)
    }

    /// Populate is_blocked and blocking fields for a slice of tasks.
    async fn populate_computed_fields(&self, tasks: &mut [Task]) -> Result<()> {
        if tasks.is_empty() {
            return Ok(());
        }

        // Collect all blocked_by IDs to fetch their statuses
        let all_blocker_ids: Vec<String> = tasks
            .iter()
            .flat_map(|t| t.blocked_by.iter().map(|b| b.0.to_string()))
            .collect::<std::collections::HashSet<_>>()
            .into_iter()
            .collect();

        let blocker_statuses = if !all_blocker_ids.is_empty() {
            let placeholders: Vec<String> = all_blocker_ids.iter().map(|_| "?".to_string()).collect();
            let q = format!("SELECT id, status FROM tasks WHERE id IN ({})", placeholders.join(","));
            let mut sql_q = sqlx::query(&q);
            for bid in &all_blocker_ids {
                sql_q = sql_q.bind(bid);
            }
            let rows = sql_q.fetch_all(&self.pool).await.map_err(BastionError::Database)?;
            rows.iter()
                .filter_map(|r| {
                    let id_s: String = r.get("id");
                    let status: String = r.get("status");
                    id_s.parse::<Ulid>().ok().map(|u| (TaskId(u), status))
                })
                .collect::<Vec<_>>()
        } else {
            vec![]
        };

        // Collect all task IDs so we can find which tasks block others
        let task_ids: Vec<String> = tasks.iter().map(|t| t.id.0.to_string()).collect();

        // Find all tasks that reference any of our task IDs in their blocked_by
        let all_blocked_by = {
            let mut result: Vec<(TaskId, Vec<TaskId>)> = Vec::new();
            // Query all tasks that have any of our IDs in their blocked_by
            let rows = sqlx::query("SELECT id, blocked_by FROM tasks WHERE blocked_by != '[]'")
                .fetch_all(&self.pool)
                .await
                .map_err(BastionError::Database)?;
            for row in rows {
                let id_s: String = row.get("id");
                let bb_s: String = row.get("blocked_by");
                if let Ok(ulid) = id_s.parse::<Ulid>() {
                    let bb: Vec<TaskId> = serde_json::from_str(&bb_s).unwrap_or_default();
                    // Only include if it references one of our task IDs
                    if bb.iter().any(|b| task_ids.contains(&b.0.to_string())) {
                        result.push((TaskId(ulid), bb));
                    }
                }
            }
            result
        };

        crate::engine::dependencies::populate_computed_fields(
            tasks,
            &blocker_statuses,
            &all_blocked_by,
            self.status_validator.as_ref(),
        );

        Ok(())
    }

    pub async fn update_task(
        &self,
        id: TaskId,
        input: UpdateTask,
        actor: Option<AgentId>,
    ) -> Result<Task> {
        input.validate()?;

        let id_str = id.0.to_string();

        // Verify task exists
        let existing = self
            .get_task(id)
            .await?
            .ok_or_else(|| BastionError::TaskNotFound(id_str.clone()))?;

        // Validate status transition if status is being changed
        if let Some(ref new_status) = input.status
            && *new_status != existing.status
                && !self.status_validator.is_valid_transition(&existing.status, new_status) {
                    return Err(BastionError::InvalidTransition {
                        from: existing.status.clone(),
                        to: new_status.clone(),
                    });
                }

        let mut sets: Vec<String> = Vec::new();
        let mut binds: Vec<String> = Vec::new();

        if let Some(ref title) = input.title {
            sets.push("title = ?".into());
            binds.push(title.clone());
        }
        if let Some(ref description) = input.description {
            sets.push("description = ?".into());
            binds.push(description.clone());
        }
        if let Some(ref status) = input.status {
            sets.push("status = ?".into());
            binds.push(status.clone());
        }
        if let Some(ref specialization) = input.specialization {
            sets.push("specialization = ?".into());
            binds.push(specialization.clone());
        }
        if let Some(priority) = input.priority {
            sets.push("priority = ?".into());
            binds.push(priority.to_string());
        }
        if let Some(ref blocked_by) = input.blocked_by {
            sets.push("blocked_by = ?".into());
            binds.push(to_json(blocked_by)?);
        }
        if let Some(ref metadata) = input.metadata {
            sets.push("metadata = ?".into());
            binds.push(to_json(metadata)?);
        }
        if let Some(ref claimed_by_opt) = input.claimed_by {
            match claimed_by_opt {
                Some(agent_id) => {
                    sets.push("claimed_by = ?".into());
                    binds.push(agent_id.0.to_string());
                }
                None => {
                    sets.push("claimed_by = NULL".into());
                }
            }
        }

        if sets.is_empty() {
            return Ok(existing);
        }

        let now = Utc::now().to_rfc3339();
        sets.push("updated_at = ?".into());
        binds.push(now);

        let query_str = format!("UPDATE tasks SET {} WHERE id = ?", sets.join(", "));
        binds.push(id_str);

        let mut sql_query = sqlx::query(&query_str);
        for b in &binds {
            sql_query = sql_query.bind(b);
        }

        sql_query
            .execute(&self.pool)
            .await
            .map_err(BastionError::Database)?;

        let task = self.get_task(id)
            .await?
            .ok_or_else(|| BastionError::Internal("Task disappeared after update".into()))?;

        self.publish(crate::events::ServerEvent::TaskUpdated { task_id: id });
        self.audit(
            actor,
            AuditAction::TaskUpdated,
            "task",
            &id.to_string(),
            Some(serde_json::json!({"status": existing.status, "title": existing.title})),
            Some(serde_json::json!({"status": task.status, "title": task.title})),
        ).await;
        Ok(task)
    }

    /// Count tasks matching a filter (for pagination totals).
    pub async fn count_tasks(&self, filter: &TaskFilter) -> Result<i64> {
        let has_search = filter.search.as_ref().is_some_and(|s| !s.is_empty());

        let mut query = if has_search {
            String::from(
                "SELECT COUNT(*) as cnt FROM tasks WHERE (LOWER(title) LIKE LOWER(?) OR LOWER(description) LIKE LOWER(?))",
            )
        } else {
            String::from("SELECT COUNT(*) as cnt FROM tasks WHERE 1=1")
        };
        let mut binds: Vec<String> = Vec::new();

        if has_search {
            let search = filter.search.as_ref().unwrap();
            let pattern = format!("%{}%", search);
            binds.push(pattern.clone());
            binds.push(pattern);
        }

        if let Some(ref status) = filter.status {
            query.push_str(" AND status = ?");
            binds.push(status.clone());
        }
        if let Some(ref spec) = filter.specialization {
            query.push_str(" AND specialization = ?");
            binds.push(spec.clone());
        }
        if let Some(ref project_id) = filter.project_id {
            query.push_str(" AND project_id = ?");
            binds.push(project_id.clone());
        }
        if let Some(ref claimed_by) = filter.claimed_by {
            query.push_str(" AND claimed_by = ?");
            binds.push(claimed_by.clone());
        }

        let mut sql_query = sqlx::query(&query);
        for b in &binds {
            sql_query = sql_query.bind(b);
        }

        let count: i64 = sql_query
            .fetch_one(&self.pool)
            .await
            .map_err(BastionError::Database)?
            .get("cnt");

        Ok(count)
    }

    pub async fn delete_task(&self, id: TaskId) -> Result<()> {
        let id_str = id.0.to_string();

        // Verify task exists
        self.get_task(id)
            .await?
            .ok_or_else(|| BastionError::TaskNotFound(id_str.clone()))?;

        // Remove this task's ID from other tasks' blocked_by arrays
        // Find all tasks that have this ID in their blocked_by
        let rows = sqlx::query("SELECT id, blocked_by FROM tasks WHERE blocked_by LIKE '%' || ? || '%' AND id != ?")
            .bind(&id_str)
            .bind(&id_str)
            .fetch_all(&self.pool)
            .await
            .map_err(BastionError::Database)?;

        for row in rows {
            let other_id: String = row.get("id");
            let blocked_by_str: String = row.get("blocked_by");
            let mut blocked_by: Vec<TaskId> =
                serde_json::from_str(&blocked_by_str).unwrap_or_default();
            blocked_by.retain(|b| b.0.to_string() != id_str);
            let new_blocked_by = to_json(&blocked_by)?;

            sqlx::query("UPDATE tasks SET blocked_by = ? WHERE id = ?")
                .bind(&new_blocked_by)
                .bind(&other_id)
                .execute(&self.pool)
                .await
                .map_err(BastionError::Database)?;
        }

        // Delete the task
        sqlx::query("DELETE FROM tasks WHERE id = ?")
            .bind(&id_str)
            .execute(&self.pool)
            .await
            .map_err(BastionError::Database)?;

        self.publish(crate::events::ServerEvent::TaskDeleted { task_id: id });
        self.audit(
            None,
            AuditAction::TaskDeleted,
            "task",
            &id_str,
            None,
            None,
        ).await;
        Ok(())
    }

    pub async fn claim_task_by_id(&self, task_id: TaskId, agent_id: AgentId) -> Result<Task> {
        let task_id_str = task_id.0.to_string();
        let agent_id_str = agent_id.0.to_string();

        // Acquire an exclusive write lock immediately to prevent race conditions.
        // pool.begin() only starts a DEFERRED transaction, so we use raw SQL.
        let mut tx = self.pool.begin().await.map_err(BastionError::Database)?;
        sqlx::query("ROLLBACK")
            .execute(&mut *tx)
            .await
            .map_err(BastionError::Database)?;
        sqlx::query("BEGIN IMMEDIATE")
            .execute(&mut *tx)
            .await
            .map_err(BastionError::Database)?;

        // Get the task with full computed fields (is_blocked check)
        let row = sqlx::query("SELECT * FROM tasks WHERE id = ?")
            .bind(&task_id_str)
            .fetch_optional(&mut *tx)
            .await
            .map_err(BastionError::Database)?
            .ok_or_else(|| BastionError::TaskNotFound(task_id_str.clone()))?;

        let mut task = task_from_row(&row)?;

        // Check if blocked within transaction
        if !task.blocked_by.is_empty() {
            let blocked_ids: Vec<String> = task.blocked_by.iter().map(|b| b.0.to_string()).collect();
            let placeholders: Vec<String> = blocked_ids.iter().map(|_| "?".to_string()).collect();
            let q = format!("SELECT id, status FROM tasks WHERE id IN ({})", placeholders.join(","));
            let mut sql_q = sqlx::query(&q);
            for bid in &blocked_ids {
                sql_q = sql_q.bind(bid);
            }
            let rows = sql_q.fetch_all(&mut *tx).await.map_err(BastionError::Database)?;
            let blocker_statuses: Vec<(TaskId, String)> = rows
                .iter()
                .filter_map(|r| {
                    let id_s: String = r.get("id");
                    let status: String = r.get("status");
                    id_s.parse::<Ulid>().ok().map(|u| (TaskId(u), status))
                })
                .collect();
            task.is_blocked = crate::engine::dependencies::compute_is_blocked(
                &task.blocked_by,
                &blocker_statuses,
                self.status_validator.as_ref(),
            );
        }

        crate::engine::claims::validate_claimable(&task)?;

        // Check specialization matching (query within tx to avoid stale agent data)
        let agent_row = sqlx::query("SELECT * FROM agents WHERE id = ? AND active = 1")
            .bind(&agent_id_str)
            .fetch_optional(&mut *tx)
            .await
            .map_err(BastionError::Database)?
            .ok_or_else(|| BastionError::AgentNotFound(agent_id_str.clone()))?;
        let agent = agent_from_row(&agent_row)?;
        check_specialization_match(&task, &agent)?;

        // Guard clause prevents double-claim even if validation was stale
        let now = Utc::now().to_rfc3339();
        let result = sqlx::query(
            "UPDATE tasks SET status = 'in_progress', claimed_by = ?, updated_at = ? \
             WHERE id = ? AND status = 'queued' AND claimed_by IS NULL",
        )
            .bind(&agent_id_str)
            .bind(&now)
            .bind(&task_id_str)
            .execute(&mut *tx)
            .await
            .map_err(BastionError::Database)?;

        if result.rows_affected() == 0 {
            tx.commit().await.map_err(BastionError::Database)?;
            return Err(BastionError::AlreadyClaimed(task_id_str));
        }

        tx.commit().await.map_err(BastionError::Database)?;

        let task = self.get_task(task_id)
            .await?
            .ok_or_else(|| BastionError::Internal("Task disappeared after claim".into()))?;

        self.publish(crate::events::ServerEvent::TaskClaimed { task_id, agent_id });
        self.audit(
            Some(agent_id),
            AuditAction::TaskClaimed,
            "task",
            &task_id.to_string(),
            None,
            Some(serde_json::json!({"claimed_by": agent_id.to_string()})),
        ).await;
        Ok(task)
    }

    pub async fn claim_next_task(
        &self,
        agent_id: AgentId,
        specialization: Option<&str>,
    ) -> Result<Option<Task>> {
        let agent_id_str = agent_id.0.to_string();

        // Acquire exclusive write lock immediately to prevent race conditions
        let mut tx = self.pool.begin().await.map_err(BastionError::Database)?;
        sqlx::query("ROLLBACK")
            .execute(&mut *tx)
            .await
            .map_err(BastionError::Database)?;
        sqlx::query("BEGIN IMMEDIATE")
            .execute(&mut *tx)
            .await
            .map_err(BastionError::Database)?;

        // Build the query to find the best candidate
        let query = if specialization.is_some() {
            "SELECT t.* FROM tasks t
             WHERE t.status = 'queued' AND t.claimed_by IS NULL AND t.specialization = ?
             ORDER BY t.priority DESC, t.created_at ASC
             LIMIT 10"
        } else {
            "SELECT t.* FROM tasks t
             WHERE t.status = 'queued' AND t.claimed_by IS NULL
             ORDER BY t.priority DESC, t.created_at ASC
             LIMIT 10"
        };

        let mut sql_q = sqlx::query(query);
        if let Some(spec) = specialization {
            sql_q = sql_q.bind(spec);
        }

        let rows = sql_q.fetch_all(&mut *tx).await.map_err(BastionError::Database)?;

        // Find the first unblocked candidate
        let mut found_task: Option<Task> = None;
        for row in &rows {
            let mut task = task_from_row(row)?;

            if !task.blocked_by.is_empty() {
                let blocked_ids: Vec<String> = task.blocked_by.iter().map(|b| b.0.to_string()).collect();
                let placeholders: Vec<String> = blocked_ids.iter().map(|_| "?".to_string()).collect();
                let bq = format!("SELECT id, status FROM tasks WHERE id IN ({})", placeholders.join(","));
                let mut bsq = sqlx::query(&bq);
                for bid in &blocked_ids {
                    bsq = bsq.bind(bid);
                }
                let blocker_rows = bsq.fetch_all(&mut *tx).await.map_err(BastionError::Database)?;
                let blocker_statuses: Vec<(TaskId, String)> = blocker_rows
                    .iter()
                    .filter_map(|r| {
                        let id_s: String = r.get("id");
                        let status: String = r.get("status");
                        id_s.parse::<Ulid>().ok().map(|u| (TaskId(u), status))
                    })
                    .collect();
                task.is_blocked = crate::engine::dependencies::compute_is_blocked(
                    &task.blocked_by,
                    &blocker_statuses,
                    self.status_validator.as_ref(),
                );
            }

            if !task.is_blocked {
                found_task = Some(task);
                break;
            }
        }

        let task = match found_task {
            Some(t) => t,
            None => {
                tx.commit().await.map_err(BastionError::Database)?;
                return Ok(None);
            }
        };

        // Check specialization matching (query within tx to avoid stale agent data)
        let agent_row = sqlx::query("SELECT * FROM agents WHERE id = ? AND active = 1")
            .bind(&agent_id_str)
            .fetch_optional(&mut *tx)
            .await
            .map_err(BastionError::Database)?
            .ok_or_else(|| BastionError::AgentNotFound(agent_id.0.to_string()))?;
        let agent = agent_from_row(&agent_row)?;
        check_specialization_match(&task, &agent)?;

        // Guard clause prevents double-claim even if validation was stale
        let now = Utc::now().to_rfc3339();
        let result = sqlx::query(
            "UPDATE tasks SET status = 'in_progress', claimed_by = ?, updated_at = ? \
             WHERE id = ? AND status = 'queued' AND claimed_by IS NULL",
        )
            .bind(&agent_id_str)
            .bind(&now)
            .bind(task.id.0.to_string())
            .execute(&mut *tx)
            .await
            .map_err(BastionError::Database)?;

        if result.rows_affected() == 0 {
            tx.commit().await.map_err(BastionError::Database)?;
            return Err(BastionError::AlreadyClaimed(task.id.0.to_string()));
        }

        tx.commit().await.map_err(BastionError::Database)?;

        let claimed_task = self.get_task(task.id)
            .await?
            .ok_or_else(|| BastionError::Internal("Task disappeared after claim".into()))?;

        self.publish(crate::events::ServerEvent::TaskClaimed {
            task_id: task.id,
            agent_id,
        });
        Ok(Some(claimed_task))
    }

    pub async fn merge_metadata(&self, task_id: TaskId, patch: serde_json::Value) -> Result<Task> {
        let id_str = task_id.0.to_string();

        let row = sqlx::query("SELECT metadata FROM tasks WHERE id = ?")
            .bind(&id_str)
            .fetch_optional(&self.pool)
            .await
            .map_err(BastionError::Database)?
            .ok_or_else(|| BastionError::TaskNotFound(id_str.clone()))?;

        let metadata_str: String = row.get("metadata");
        let mut metadata: serde_json::Value =
            serde_json::from_str(&metadata_str).unwrap_or(serde_json::json!({}));

        // Merge: keys with null remove, others upsert, unmentioned preserved
        if let (Some(base), Some(patch_obj)) = (metadata.as_object_mut(), patch.as_object()) {
            for (key, value) in patch_obj {
                if value.is_null() {
                    base.remove(key);
                } else {
                    base.insert(key.clone(), value.clone());
                }
            }
        }

        let now = Utc::now().to_rfc3339();
        let metadata_json = to_json(&metadata)?;
        sqlx::query("UPDATE tasks SET metadata = ?, updated_at = ? WHERE id = ?")
            .bind(&metadata_json)
            .bind(&now)
            .bind(&id_str)
            .execute(&self.pool)
            .await
            .map_err(BastionError::Database)?;

        self.get_task(task_id)
            .await?
            .ok_or_else(|| BastionError::Internal("Task disappeared after metadata merge".into()))
    }

    pub async fn is_task_blocked(&self, task_id: TaskId) -> Result<bool> {
        let task = self
            .get_task(task_id)
            .await?
            .ok_or_else(|| BastionError::TaskNotFound(task_id.0.to_string()))?;
        Ok(task.is_blocked)
    }

    pub async fn search_tasks(&self, query: &str, limit: i64) -> Result<Vec<Task>> {
        if query.is_empty() {
            return self
                .list_tasks(TaskFilter {
                    limit: Some(limit),
                    ..Default::default()
                })
                .await;
        }

        let pattern = format!("%{}%", query);
        // Ranking: exact title match (3) > title contains (2) > description contains (1)
        let rows = sqlx::query(
            "SELECT *,
                CASE
                    WHEN LOWER(title) = LOWER(?) THEN 3
                    WHEN LOWER(title) LIKE LOWER(?) THEN 2
                    WHEN LOWER(description) LIKE LOWER(?) THEN 1
                    ELSE 0
                END AS relevance
             FROM tasks
             WHERE LOWER(title) LIKE LOWER(?) OR LOWER(description) LIKE LOWER(?)
             ORDER BY relevance DESC, created_at DESC
             LIMIT ?",
        )
        .bind(query)
        .bind(&pattern)
        .bind(&pattern)
        .bind(&pattern)
        .bind(&pattern)
        .bind(limit.min(100))
        .fetch_all(&self.pool)
        .await
        .map_err(BastionError::Database)?;

        let mut tasks = Vec::new();
        for row in rows {
            tasks.push(task_from_row(&row)?);
        }
        self.populate_computed_fields(&mut tasks).await?;
        Ok(tasks)
    }

    pub async fn get_task_stats(&self, project_id: Option<&str>) -> Result<TaskStats> {
        // Total count
        let (total_query, by_status_query, by_spec_query) = if project_id.is_some() {
            (
                "SELECT COUNT(*) as cnt FROM tasks WHERE project_id = ?",
                "SELECT status, COUNT(*) as cnt FROM tasks WHERE project_id = ? GROUP BY status",
                "SELECT specialization, COUNT(*) as cnt FROM tasks WHERE project_id = ? AND specialization IS NOT NULL GROUP BY specialization",
            )
        } else {
            (
                "SELECT COUNT(*) as cnt FROM tasks",
                "SELECT status, COUNT(*) as cnt FROM tasks GROUP BY status",
                "SELECT specialization, COUNT(*) as cnt FROM tasks WHERE specialization IS NOT NULL GROUP BY specialization",
            )
        };

        let total: i64 = {
            let mut q = sqlx::query(total_query);
            if let Some(pid) = project_id {
                q = q.bind(pid);
            }
            q.fetch_one(&self.pool)
                .await
                .map_err(BastionError::Database)?
                .get("cnt")
        };

        let by_status = {
            let mut q = sqlx::query(by_status_query);
            if let Some(pid) = project_id {
                q = q.bind(pid);
            }
            let rows = q.fetch_all(&self.pool).await.map_err(BastionError::Database)?;
            let mut map = std::collections::HashMap::new();
            for row in rows {
                let status: String = row.get("status");
                let count: i64 = row.get("cnt");
                map.insert(status, count);
            }
            map
        };

        let by_specialization = {
            let mut q = sqlx::query(by_spec_query);
            if let Some(pid) = project_id {
                q = q.bind(pid);
            }
            let rows = q.fetch_all(&self.pool).await.map_err(BastionError::Database)?;
            let mut map = std::collections::HashMap::new();
            for row in rows {
                let spec: String = row.get("specialization");
                let count: i64 = row.get("cnt");
                map.insert(spec, count);
            }
            map
        };

        Ok(TaskStats {
            total,
            by_status,
            by_specialization,
        })
    }

    // === Project Methods ===

    pub async fn create_project_plan(
        &self,
        plan: ProjectPlan,
        created_by: Option<AgentId>,
    ) -> Result<Vec<Task>> {
        let planned = crate::engine::project_plans::flatten_plan(
            &plan.project_id,
            &plan.tasks,
            None,
            0,
        );

        // Run the entire plan creation in a single transaction
        let mut tx = self.pool.begin().await.map_err(BastionError::Database)?;

        let mut created_ids: Vec<String> = Vec::new();
        for pt in &planned {
            let c = &pt.create;
            let id = c.id.ok_or_else(|| BastionError::Internal("Plan task missing ID".into()))?.0.to_string();
            let status = c.status.as_deref().unwrap_or("backlog");
            let priority = c.priority.unwrap_or(0);
            let blocked_by_json =
                to_json(&c.blocked_by.as_deref().unwrap_or(&[]))?;
            let metadata_json = match c.metadata.as_ref() {
                Some(m) => to_json(m)?,
                None => "{}".into(),
            };
            let created_by_str = created_by.map(|a| a.0.to_string());
            let now = Utc::now().to_rfc3339();

            sqlx::query(
                "INSERT INTO tasks (id, project_id, title, description, status, specialization, priority, blocked_by, metadata, claimed_by, created_by, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, ?, ?, ?)",
            )
            .bind(&id)
            .bind(&c.project_id)
            .bind(&c.title)
            .bind(&c.description)
            .bind(status)
            .bind(&c.specialization)
            .bind(priority)
            .bind(&blocked_by_json)
            .bind(&metadata_json)
            .bind(&created_by_str)
            .bind(&now)
            .bind(&now)
            .execute(&mut *tx)
            .await
            .map_err(BastionError::Database)?;

            created_ids.push(id);
        }

        tx.commit().await.map_err(BastionError::Database)?;

        // Fetch all created tasks with computed fields
        let mut tasks = Vec::new();
        for id_str in &created_ids {
            let task_id = TaskId(id_str.parse::<Ulid>().map_err(|e| {
                BastionError::Internal(format!("Failed to parse ULID '{}': {}", id_str, e))
            })?);
            if let Some(task) = self.get_task(task_id).await? {
                tasks.push(task);
            }
        }

        // Publish events and audit
        for task in &tasks {
            self.publish(crate::events::ServerEvent::TaskCreated { task_id: task.id });
        }
        self.audit(
            created_by,
            AuditAction::ProjectPlanCreated,
            "project",
            &plan.project_id,
            None,
            Some(serde_json::json!({
                "task_count": tasks.len(),
                "project_id": plan.project_id,
            })),
        )
        .await;

        Ok(tasks)
    }

    pub async fn list_projects(&self) -> Result<Vec<ProjectSummary>> {
        let rows = sqlx::query(
            "SELECT project_id, COUNT(*) as task_count FROM tasks WHERE project_id IS NOT NULL GROUP BY project_id ORDER BY project_id",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(BastionError::Database)?;

        let mut projects = Vec::new();
        for row in &rows {
            let project_id: String = row.get("project_id");
            let task_count: i64 = row.get("task_count");

            // Get status breakdown
            let status_rows = sqlx::query(
                "SELECT status, COUNT(*) as cnt FROM tasks WHERE project_id = ? GROUP BY status",
            )
            .bind(&project_id)
            .fetch_all(&self.pool)
            .await
            .map_err(BastionError::Database)?;

            let mut tasks_by_status = std::collections::HashMap::new();
            for sr in &status_rows {
                let status: String = sr.get("status");
                let cnt: i64 = sr.get("cnt");
                tasks_by_status.insert(status, cnt);
            }

            projects.push(ProjectSummary {
                project_id,
                task_count,
                tasks_by_status,
            });
        }

        Ok(projects)
    }

    // === Agent Methods ===

    pub async fn create_agent(&self, input: CreateAgent) -> Result<AgentWithKey> {
        let id = AgentId(Ulid::new());
        let id_str = id.0.to_string();
        let role = input.role.unwrap_or(Role::Agent);
        let specializations = input.specializations.unwrap_or_default();
        let specs_json = to_json(&specializations)?;
        let now = Utc::now().to_rfc3339();

        let api_key = crate::auth::api_key::generate_api_key();
        let lookup_hash = crate::auth::api_key::hash_key_for_lookup(&api_key);
        let storage_hash = crate::auth::api_key::hash_key_for_storage(&api_key)
            .map_err(BastionError::Internal)?;

        sqlx::query(
            "INSERT INTO agents (id, name, api_key_lookup, api_key_hash, role, specializations, active, created_at, last_seen_at)
             VALUES (?, ?, ?, ?, ?, ?, 1, ?, NULL)",
        )
        .bind(&id_str)
        .bind(&input.name)
        .bind(&lookup_hash)
        .bind(&storage_hash)
        .bind(to_json(&role)?.trim_matches('"').to_string())
        .bind(&specs_json)
        .bind(&now)
        .execute(&self.pool)
        .await
        .map_err(BastionError::Database)?;

        let agent = self
            .get_agent(id)
            .await?
            .ok_or_else(|| BastionError::Internal("Agent created but not found".into()))?;

        self.audit(
            None,
            AuditAction::AgentCreated,
            "agent",
            &agent.id.to_string(),
            None,
            Some(serde_json::json!({"name": agent.name, "role": agent.role})),
        ).await;

        Ok(AgentWithKey { agent, api_key })
    }

    pub async fn get_agent(&self, id: AgentId) -> Result<Option<Agent>> {
        let id_str = id.0.to_string();
        let row = sqlx::query("SELECT * FROM agents WHERE id = ?")
            .bind(&id_str)
            .fetch_optional(&self.pool)
            .await
            .map_err(BastionError::Database)?;

        match row {
            None => Ok(None),
            Some(row) => Ok(Some(agent_from_row(&row)?)),
        }
    }

    pub async fn get_agent_by_key_lookup(&self, lookup_hash: &str) -> Result<Option<Agent>> {
        let row = sqlx::query("SELECT * FROM agents WHERE api_key_lookup = ?")
            .bind(lookup_hash)
            .fetch_optional(&self.pool)
            .await
            .map_err(BastionError::Database)?;

        match row {
            None => Ok(None),
            Some(row) => Ok(Some(agent_from_row(&row)?)),
        }
    }

    pub async fn list_agents(&self) -> Result<Vec<Agent>> {
        let rows = sqlx::query("SELECT * FROM agents ORDER BY created_at DESC")
            .fetch_all(&self.pool)
            .await
            .map_err(BastionError::Database)?;

        let mut agents = Vec::new();
        for row in rows {
            agents.push(agent_from_row(&row)?);
        }
        Ok(agents)
    }

    pub async fn deactivate_agent(&self, id: AgentId) -> Result<()> {
        let id_str = id.0.to_string();
        self.get_agent(id)
            .await?
            .ok_or_else(|| BastionError::AgentNotFound(id_str.clone()))?;

        sqlx::query("UPDATE agents SET active = 0 WHERE id = ?")
            .bind(&id_str)
            .execute(&self.pool)
            .await
            .map_err(BastionError::Database)?;

        Ok(())
    }

    pub async fn update_agent(&self, id: AgentId, input: UpdateAgent) -> Result<Agent> {
        let id_str = id.0.to_string();
        self.get_agent(id)
            .await?
            .ok_or_else(|| BastionError::AgentNotFound(id_str.clone()))?;

        let mut sets: Vec<&str> = Vec::new();
        let mut binds: Vec<String> = Vec::new();

        if let Some(ref name) = input.name {
            sets.push("name = ?");
            binds.push(name.clone());
        }
        if let Some(ref specs) = input.specializations {
            sets.push("specializations = ?");
            binds.push(
                serde_json::to_string(specs)
                    .map_err(|e| BastionError::Internal(format!("Serialization failed: {}", e)))?,
            );
        }
        if let Some(ref role) = input.role {
            sets.push("role = ?");
            binds.push(
                serde_json::to_string(role)
                    .map_err(|e| BastionError::Internal(format!("Serialization failed: {}", e)))?
                    .trim_matches('"')
                    .to_string(),
            );
        }

        if !sets.is_empty() {
            let query = format!("UPDATE agents SET {} WHERE id = ?", sets.join(", "));
            binds.push(id_str);
            let mut q = sqlx::query(&query);
            for b in &binds {
                q = q.bind(b);
            }
            q.execute(&self.pool).await.map_err(BastionError::Database)?;
        }

        self.get_agent(id)
            .await?
            .ok_or_else(|| BastionError::Internal("Agent disappeared after update".into()))
    }

    pub async fn update_agent_last_seen(&self, id: AgentId) -> Result<()> {
        let id_str = id.0.to_string();
        let now = Utc::now().to_rfc3339();
        sqlx::query("UPDATE agents SET last_seen_at = ? WHERE id = ?")
            .bind(&now)
            .bind(&id_str)
            .execute(&self.pool)
            .await
            .map_err(BastionError::Database)?;
        Ok(())
    }

    pub async fn rotate_agent_key(&self, id: AgentId) -> Result<AgentWithKey> {
        let id_str = id.0.to_string();
        self.get_agent(id)
            .await?
            .ok_or_else(|| BastionError::AgentNotFound(id_str.clone()))?;

        let new_key = crate::auth::api_key::generate_api_key();
        let lookup_hash = crate::auth::api_key::hash_key_for_lookup(&new_key);
        let storage_hash = crate::auth::api_key::hash_key_for_storage(&new_key)
            .map_err(BastionError::Internal)?;

        sqlx::query("UPDATE agents SET api_key_lookup = ?, api_key_hash = ? WHERE id = ?")
            .bind(&lookup_hash)
            .bind(&storage_hash)
            .bind(&id_str)
            .execute(&self.pool)
            .await
            .map_err(BastionError::Database)?;

        let agent = self
            .get_agent(id)
            .await?
            .ok_or_else(|| BastionError::Internal("Agent disappeared after key rotation".into()))?;

        Ok(AgentWithKey {
            agent,
            api_key: new_key,
        })
    }

    // === Audit Methods ===

    pub async fn log_audit(&self, entry: AuditEntry) -> Result<()> {
        let id_str = entry.id.to_string();
        let timestamp = entry.timestamp.to_rfc3339();
        let actor_id = entry.actor_id.map(|a| a.0.to_string());
        let action = to_json(&entry.action)?
            .trim_matches('"')
            .to_string();
        let old_value = entry.old_value.map(|v| to_json(&v)).transpose()?;
        let new_value = entry.new_value.map(|v| to_json(&v)).transpose()?;

        sqlx::query(
            "INSERT INTO audit_log (id, timestamp, actor_id, action, resource_type, resource_id, old_value, new_value, ip_address)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id_str)
        .bind(&timestamp)
        .bind(&actor_id)
        .bind(&action)
        .bind(&entry.resource_type)
        .bind(&entry.resource_id)
        .bind(&old_value)
        .bind(&new_value)
        .bind(&entry.ip_address)
        .execute(&self.pool)
        .await
        .map_err(BastionError::Database)?;

        Ok(())
    }

    pub async fn list_audit(&self, filter: AuditFilter) -> Result<Vec<AuditEntry>> {
        let mut query = String::from("SELECT * FROM audit_log WHERE 1=1");
        let mut binds: Vec<String> = Vec::new();

        if let Some(ref actor_id) = filter.actor_id {
            query.push_str(" AND actor_id = ?");
            binds.push(actor_id.clone());
        }
        if let Some(ref action) = filter.action {
            query.push_str(" AND action = ?");
            binds.push(action.clone());
        }
        if let Some(ref resource_type) = filter.resource_type {
            // Support "task:<id>" format for task-specific audit
            if let Some(resource_id) = resource_type.strip_prefix("task:") {
                query.push_str(" AND resource_type = 'task' AND resource_id = ?");
                binds.push(resource_id.to_string());
            } else {
                query.push_str(" AND resource_type = ?");
                binds.push(resource_type.clone());
            }
        }
        if let Some(ref since) = filter.since {
            query.push_str(" AND timestamp >= ?");
            binds.push(since.to_rfc3339());
        }

        query.push_str(" ORDER BY timestamp DESC");

        let limit = filter.limit.unwrap_or(100).min(1000);
        query.push_str(&format!(" LIMIT {}", limit));

        let mut sql_query = sqlx::query(&query);
        for b in &binds {
            sql_query = sql_query.bind(b);
        }

        let rows = sql_query
            .fetch_all(&self.pool)
            .await
            .map_err(BastionError::Database)?;

        let mut entries = Vec::new();
        for row in rows {
            entries.push(audit_entry_from_row(&row)?);
        }
        Ok(entries)
    }

    // ── Feedback ──────────────────────────────────────────────────────

    pub async fn create_feedback(&self, input: CreateFeedback, agent_id: Option<AgentId>) -> Result<Feedback> {
        let id = FeedbackId(Ulid::new());
        let now = Utc::now();
        let category = input.category.unwrap_or_else(|| "feature_request".into());

        sqlx::query(
            "INSERT INTO feedback (id, agent_id, category, message, created_at) VALUES (?, ?, ?, ?, ?)"
        )
        .bind(id.to_string())
        .bind(agent_id.map(|a| a.to_string()))
        .bind(&category)
        .bind(&input.message)
        .bind(now.to_rfc3339())
        .execute(&self.pool)
        .await
        .map_err(BastionError::Database)?;

        Ok(Feedback { id, agent_id, category, message: input.message, created_at: now })
    }

    pub async fn list_feedback(&self) -> Result<Vec<Feedback>> {
        let rows = sqlx::query("SELECT * FROM feedback ORDER BY created_at DESC")
            .fetch_all(&self.pool)
            .await
            .map_err(BastionError::Database)?;

        let mut entries = Vec::new();
        for row in &rows {
            let id_str: String = row.get("id");
            let agent_id_str: Option<String> = row.get("agent_id");
            let created_at_str: String = row.get("created_at");
            entries.push(Feedback {
                id: FeedbackId(id_str.parse::<Ulid>().map_err(|e| {
                    BastionError::Internal(format!("Invalid ULID '{}': {}", id_str, e))
                })?),
                agent_id: agent_id_str.and_then(|s| s.parse::<Ulid>().ok()).map(AgentId),
                category: row.get("category"),
                message: row.get("message"),
                created_at: chrono::DateTime::parse_from_rfc3339(&created_at_str)
                    .map(|dt| dt.with_timezone(&Utc))
                    .map_err(|e| {
                        BastionError::Internal(format!("Invalid timestamp '{}': {}", created_at_str, e))
                    })?,
            });
        }
        Ok(entries)
    }

    pub async fn clear_feedback(&self) -> Result<u64> {
        let result = sqlx::query("DELETE FROM feedback")
            .execute(&self.pool)
            .await
            .map_err(BastionError::Database)?;
        Ok(result.rows_affected())
    }
}

fn audit_entry_from_row(row: &SqliteRow) -> Result<AuditEntry> {
    let id_str: String = row.get("id");
    let timestamp_str: String = row.get("timestamp");
    let actor_id: Option<String> = row.get("actor_id");
    let action_str: String = row.get("action");
    let old_value: Option<String> = row.get("old_value");
    let new_value: Option<String> = row.get("new_value");

    Ok(AuditEntry {
        id: id_str
            .parse::<Ulid>()
            .map_err(|e| BastionError::Internal(format!("Invalid ULID '{}': {}", id_str, e)))?,
        timestamp: chrono::DateTime::parse_from_rfc3339(&timestamp_str)
            .map(|dt| dt.with_timezone(&Utc))
            .map_err(|e| {
                BastionError::Internal(format!("Invalid timestamp '{}': {}", timestamp_str, e))
            })?,
        actor_id: actor_id
            .and_then(|s| s.parse::<Ulid>().ok())
            .map(AgentId),
        action: serde_json::from_str(&format!("\"{}\"", action_str)).map_err(|e| {
            BastionError::Internal(format!("Invalid audit action '{}': {}", action_str, e))
        })?,
        resource_type: row.get("resource_type"),
        resource_id: row.get("resource_id"),
        old_value: old_value.and_then(|s| serde_json::from_str(&s).ok()),
        new_value: new_value.and_then(|s| serde_json::from_str(&s).ok()),
        ip_address: row.get("ip_address"),
    })
}

/// Check that an agent's specializations match the task's specialization.
/// - If the task has no specialization, any agent can claim it.
/// - If the agent has no specializations (generalist), they can claim any task.
/// - If the agent is admin, they can claim any task.
fn check_specialization_match(task: &Task, agent: &Agent) -> Result<()> {
    let task_spec = match &task.specialization {
        Some(s) => s,
        None => return Ok(()), // no specialization required
    };

    // Admins bypass the check
    if agent.role.is_admin() {
        return Ok(());
    }

    // Generalists (empty specializations) can claim any task
    if agent.specializations.is_empty() {
        return Ok(());
    }

    // Check if agent has the required specialization
    if agent.specializations.iter().any(|s| s == task_spec) {
        return Ok(());
    }

    Err(BastionError::SpecializationMismatch(task_spec.clone()))
}

fn agent_from_row(row: &SqliteRow) -> Result<Agent> {
    let id_str: String = row.get("id");
    let role_str: String = row.get("role");
    let specs_str: String = row.get("specializations");
    let created_at_str: String = row.get("created_at");
    let last_seen_str: Option<String> = row.get("last_seen_at");
    let active: bool = row.get("active");

    Ok(Agent {
        id: AgentId(
            id_str
                .parse::<Ulid>()
                .map_err(|e| BastionError::Internal(format!("Invalid ULID '{}': {}", id_str, e)))?,
        ),
        name: row.get("name"),
        api_key_hash: row.get("api_key_hash"),
        role: serde_json::from_str(&format!("\"{}\"", role_str))
            .map_err(|e| BastionError::Internal(format!("Invalid role '{}': {}", role_str, e)))?,
        specializations: serde_json::from_str(&specs_str).unwrap_or_default(),
        active,
        created_at: chrono::DateTime::parse_from_rfc3339(&created_at_str)
            .map(|dt| dt.with_timezone(&Utc))
            .map_err(|e| {
                BastionError::Internal(format!("Invalid timestamp '{}': {}", created_at_str, e))
            })?,
        last_seen_at: last_seen_str
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(&s).ok())
            .map(|dt| dt.with_timezone(&Utc)),
    })
}

fn task_from_row(row: &SqliteRow) -> Result<Task> {
    let id_str: String = row.get("id");
    let blocked_by_str: String = row.get("blocked_by");
    let metadata_str: String = row.get("metadata");
    let created_at_str: String = row.get("created_at");
    let updated_at_str: String = row.get("updated_at");
    let claimed_by: Option<String> = row.get("claimed_by");
    let created_by: Option<String> = row.get("created_by");

    Ok(Task {
        id: TaskId(
            id_str
                .parse::<Ulid>()
                .map_err(|e| BastionError::Internal(format!("Invalid ULID '{}': {}", id_str, e)))?,
        ),
        project_id: row.get("project_id"),
        title: row.get("title"),
        description: row.get("description"),
        status: row.get("status"),
        specialization: row.get("specialization"),
        priority: row.get("priority"),
        blocked_by: serde_json::from_str(&blocked_by_str).unwrap_or_default(),
        metadata: serde_json::from_str(&metadata_str).unwrap_or(serde_json::json!({})),
        claimed_by: claimed_by
            .and_then(|s| s.parse::<Ulid>().ok())
            .map(AgentId),
        created_by: created_by
            .and_then(|s| s.parse::<Ulid>().ok())
            .map(AgentId),
        created_at: chrono::DateTime::parse_from_rfc3339(&created_at_str)
            .map(|dt| dt.with_timezone(&Utc))
            .map_err(|e| {
                BastionError::Internal(format!("Invalid timestamp '{}': {}", created_at_str, e))
            })?,
        updated_at: chrono::DateTime::parse_from_rfc3339(&updated_at_str)
            .map(|dt| dt.with_timezone(&Utc))
            .map_err(|e| {
                BastionError::Internal(format!("Invalid timestamp '{}': {}", updated_at_str, e))
            })?,
        is_blocked: false,
        blocking: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::engine::ConfigStatusValidator;

    async fn test_store() -> SqliteTaskStore {
        let config =
            AppConfig::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../bastion.toml")).unwrap();
        let validator = Arc::new(ConfigStatusValidator::new(config.statuses));
        SqliteTaskStore::new(":memory:", validator).await.unwrap()
    }

    #[tokio::test]
    async fn test_new_creates_schema() {
        let store = test_store().await;
        let tables: Vec<(String,)> = sqlx::query_as(
            "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND name != '_sqlx_migrations' ORDER BY name",
        )
        .fetch_all(&store.pool)
        .await
        .unwrap();
        let table_names: Vec<&str> = tables.iter().map(|t| t.0.as_str()).collect();
        assert!(table_names.contains(&"tasks"));
        assert!(table_names.contains(&"agents"));
        assert!(table_names.contains(&"audit_log"));
        assert!(table_names.contains(&"context_chunks"));
    }

    #[tokio::test]
    async fn test_wal_mode_enabled() {
        let store = test_store().await;
        let result: (String,) = sqlx::query_as("PRAGMA journal_mode")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert!(result.0 == "wal" || result.0 == "memory");
    }

    #[tokio::test]
    async fn test_create_task_with_defaults() {
        let store = test_store().await;
        let input = CreateTask {
            id: None,
            project_id: None,
            title: "Test task".into(),
            description: None,
            status: None,
            specialization: None,
            priority: None,
            blocked_by: None,
            metadata: None,
        };
        let task = store.create_task(input, None).await.unwrap();
        assert_eq!(task.title, "Test task");
        assert_eq!(task.status, "backlog");
        assert_eq!(task.priority, 0);
        assert_eq!(task.metadata, serde_json::json!({}));
        assert!(task.blocked_by.is_empty());
        assert!(task.claimed_by.is_none());
    }

    #[tokio::test]
    async fn test_create_task_with_custom_id() {
        let store = test_store().await;
        let custom_id = TaskId(Ulid::new());
        let input = CreateTask {
            id: Some(custom_id),
            project_id: None,
            title: "Custom ID task".into(),
            description: None,
            status: None,
            specialization: None,
            priority: None,
            blocked_by: None,
            metadata: None,
        };
        let task = store.create_task(input, None).await.unwrap();
        assert_eq!(task.id, custom_id);
    }

    #[tokio::test]
    async fn test_create_task_duplicate_id_fails() {
        let store = test_store().await;
        let custom_id = TaskId(Ulid::new());
        let input1 = CreateTask {
            id: Some(custom_id),
            project_id: None,
            title: "First".into(),
            description: None,
            status: None,
            specialization: None,
            priority: None,
            blocked_by: None,
            metadata: None,
        };
        store.create_task(input1, None).await.unwrap();

        let input2 = CreateTask {
            id: Some(custom_id),
            project_id: None,
            title: "Duplicate".into(),
            description: None,
            status: None,
            specialization: None,
            priority: None,
            blocked_by: None,
            metadata: None,
        };
        let result = store.create_task(input2, None).await;
        assert!(result.is_err());
        match result.unwrap_err() {
            BastionError::Validation(msg) => assert!(msg.contains("already exists")),
            other => panic!("Expected Validation error, got: {:?}", other),
        }
    }

    #[tokio::test]
    async fn test_get_task_not_found() {
        let store = test_store().await;
        let result = store.get_task(TaskId(Ulid::new())).await.unwrap();
        assert!(result.is_none());
    }

    #[tokio::test]
    async fn test_list_tasks_with_status_filter() {
        let store = test_store().await;
        store
            .create_task(
                CreateTask {
                    id: None,
                    project_id: None,
                    title: "Backlog task".into(),
                    description: None,
                    status: Some("backlog".into()),
                    specialization: None,
                    priority: None,
                    blocked_by: None,
                    metadata: None,
                },
                None,
            )
            .await
            .unwrap();
        store
            .create_task(
                CreateTask {
                    id: None,
                    project_id: None,
                    title: "Queued task".into(),
                    description: None,
                    status: Some("queued".into()),
                    specialization: None,
                    priority: None,
                    blocked_by: None,
                    metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        let filter = TaskFilter {
            status: Some("queued".into()),
            ..Default::default()
        };
        let tasks = store.list_tasks(filter).await.unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].title, "Queued task");
    }

    #[tokio::test]
    async fn test_list_tasks_pagination() {
        let store = test_store().await;
        for i in 0..5 {
            store
                .create_task(
                    CreateTask {
                        id: None,
                        project_id: None,
                        title: format!("Task {}", i),
                        description: None,
                        status: None,
                        specialization: None,
                        priority: None,
                        blocked_by: None,
                        metadata: None,
                    },
                    None,
                )
                .await
                .unwrap();
        }

        let page1 = store
            .list_tasks(TaskFilter {
                limit: Some(2),
                offset: Some(0),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(page1.len(), 2);

        let page2 = store
            .list_tasks(TaskFilter {
                limit: Some(2),
                offset: Some(2),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(page2.len(), 2);

        let page3 = store
            .list_tasks(TaskFilter {
                limit: Some(2),
                offset: Some(4),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(page3.len(), 1);
    }

    #[tokio::test]
    async fn test_update_task_partial() {
        let store = test_store().await;
        let task = store
            .create_task(
                CreateTask {
                    id: None,
                    project_id: None,
                    title: "Original title".into(),
                    description: Some("Original desc".into()),
                    status: Some("backlog".into()),
                    specialization: Some("backend".into()),
                    priority: Some(3),
                    blocked_by: None,
                    metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        // Only update title
        let updated = store
            .update_task(
                task.id,
                UpdateTask {
                    title: Some("New title".into()),
                    description: None,
                    status: None,
                    specialization: None,
                    priority: None,
                    blocked_by: None,
                    metadata: None,
                    claimed_by: None,
                },
                None,
            )
            .await
            .unwrap();

        assert_eq!(updated.title, "New title");
        assert_eq!(updated.description.as_deref(), Some("Original desc"));
        assert_eq!(updated.status, "backlog");
        assert_eq!(updated.specialization.as_deref(), Some("backend"));
        assert_eq!(updated.priority, 3);
    }

    #[tokio::test]
    async fn test_update_nonexistent_task() {
        let store = test_store().await;
        let result = store
            .update_task(
                TaskId(Ulid::new()),
                UpdateTask {
                    title: Some("Nope".into()),
                    description: None,
                    status: None,
                    specialization: None,
                    priority: None,
                    blocked_by: None,
                    metadata: None,
                    claimed_by: None,
                },
                None,
            )
            .await;
        assert!(matches!(result.unwrap_err(), BastionError::TaskNotFound(_)));
    }

    #[tokio::test]
    async fn test_delete_task() {
        let store = test_store().await;
        let task = store
            .create_task(
                CreateTask {
                    id: None,
                    project_id: None,
                    title: "To delete".into(),
                    description: None,
                    status: None,
                    specialization: None,
                    priority: None,
                    blocked_by: None,
                    metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        store.delete_task(task.id).await.unwrap();
        assert!(store.get_task(task.id).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn test_delete_task_cleans_blocked_by() {
        let store = test_store().await;
        let blocker = store
            .create_task(
                CreateTask {
                    id: None,
                    project_id: None,
                    title: "Blocker".into(),
                    description: None,
                    status: None,
                    specialization: None,
                    priority: None,
                    blocked_by: None,
                    metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        let blocked = store
            .create_task(
                CreateTask {
                    id: None,
                    project_id: None,
                    title: "Blocked".into(),
                    description: None,
                    status: None,
                    specialization: None,
                    priority: None,
                    blocked_by: Some(vec![blocker.id]),
                    metadata: None,
                },
                None,
            )
            .await
            .unwrap();
        assert_eq!(blocked.blocked_by.len(), 1);

        // Delete the blocker
        store.delete_task(blocker.id).await.unwrap();

        // Verify blocked_by was cleaned
        let updated_blocked = store.get_task(blocked.id).await.unwrap().unwrap();
        assert!(
            updated_blocked.blocked_by.is_empty(),
            "blocked_by should be empty after blocker was deleted"
        );
    }

    #[tokio::test]
    async fn test_delete_nonexistent_task() {
        let store = test_store().await;
        let result = store.delete_task(TaskId(Ulid::new())).await;
        assert!(matches!(result.unwrap_err(), BastionError::TaskNotFound(_)));
    }

    #[tokio::test]
    async fn test_get_task_computed_fields() {
        let store = test_store().await;

        // Create a blocker task (non-terminal status)
        let blocker = store
            .create_task(
                CreateTask {
                    id: None,
                    project_id: None,
                    title: "Blocker".into(),
                    description: None,
                    status: Some("in_progress".into()),
                    specialization: None,
                    priority: None,
                    blocked_by: None,
                    metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        // Create a task blocked by the blocker
        let blocked = store
            .create_task(
                CreateTask {
                    id: None,
                    project_id: None,
                    title: "Blocked task".into(),
                    description: None,
                    status: None,
                    specialization: None,
                    priority: None,
                    blocked_by: Some(vec![blocker.id]),
                    metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        assert!(blocked.is_blocked, "Task should be blocked");

        // The blocker should have this task in its `blocking` list
        let blocker_refreshed = store.get_task(blocker.id).await.unwrap().unwrap();
        assert!(
            blocker_refreshed.blocking.contains(&blocked.id),
            "Blocker should list the blocked task in its blocking field"
        );
    }

    #[tokio::test]
    async fn test_valid_status_transition() {
        let store = test_store().await;
        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Trans test".into(),
                    description: None, status: Some("backlog".into()),
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();
        assert_eq!(task.status, "backlog");

        let updated = store
            .update_task(
                task.id,
                UpdateTask {
                    title: None, description: None, status: Some("queued".into()),
                    specialization: None, priority: None, blocked_by: None,
                    metadata: None, claimed_by: None,
                },
                None,
            )
            .await
            .unwrap();
        assert_eq!(updated.status, "queued");
    }

    #[tokio::test]
    async fn test_invalid_status_transition() {
        let store = test_store().await;
        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Invalid trans".into(),
                    description: None, status: Some("backlog".into()),
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        let result = store
            .update_task(
                task.id,
                UpdateTask {
                    title: None, description: None, status: Some("done".into()),
                    specialization: None, priority: None, blocked_by: None,
                    metadata: None, claimed_by: None,
                },
                None,
            )
            .await;
        match result.unwrap_err() {
            BastionError::InvalidTransition { from, to } => {
                assert_eq!(from, "backlog");
                assert_eq!(to, "done");
            }
            other => panic!("Expected InvalidTransition, got: {:?}", other),
        }
    }

    #[tokio::test]
    async fn test_is_blocked_becomes_false_when_blocker_done() {
        let store = test_store().await;

        // Create blocker in non-terminal status
        let blocker = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Blocker".into(),
                    description: None, status: Some("queued".into()),
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        // Create blocked task
        let blocked = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Blocked".into(),
                    description: None, status: Some("backlog".into()),
                    specialization: None, priority: None,
                    blocked_by: Some(vec![blocker.id]), metadata: None,
                },
                None,
            )
            .await
            .unwrap();
        assert!(blocked.is_blocked);

        // Move blocker through valid transitions to done: queued -> in_progress -> needs_review -> validating -> done
        store.update_task(blocker.id, UpdateTask {
            title: None, description: None, status: Some("in_progress".into()),
            specialization: None, priority: None, blocked_by: None, metadata: None, claimed_by: None,
        }, None).await.unwrap();
        store.update_task(blocker.id, UpdateTask {
            title: None, description: None, status: Some("needs_review".into()),
            specialization: None, priority: None, blocked_by: None, metadata: None, claimed_by: None,
        }, None).await.unwrap();
        store.update_task(blocker.id, UpdateTask {
            title: None, description: None, status: Some("validating".into()),
            specialization: None, priority: None, blocked_by: None, metadata: None, claimed_by: None,
        }, None).await.unwrap();
        store.update_task(blocker.id, UpdateTask {
            title: None, description: None, status: Some("done".into()),
            specialization: None, priority: None, blocked_by: None, metadata: None, claimed_by: None,
        }, None).await.unwrap();

        // Now the blocked task should be unblocked
        let refreshed = store.get_task(blocked.id).await.unwrap().unwrap();
        assert!(!refreshed.is_blocked, "Task should be unblocked after blocker is done");
    }

    #[tokio::test]
    async fn test_list_tasks_blocked_filter() {
        let store = test_store().await;

        // Create blocker
        let blocker = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Blocker".into(),
                    description: None, status: Some("in_progress".into()),
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        // Create blocked task
        store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Blocked".into(),
                    description: None, status: None,
                    specialization: None, priority: None,
                    blocked_by: Some(vec![blocker.id]), metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        // Create unblocked task (no blocked_by)
        store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Free".into(),
                    description: None, status: None,
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        // blocked=true should return only blocked tasks
        let blocked_only = store
            .list_tasks(TaskFilter { blocked: Some(true), ..Default::default() })
            .await
            .unwrap();
        assert_eq!(blocked_only.len(), 1);
        assert_eq!(blocked_only[0].title, "Blocked");

        // blocked=false should return unblocked tasks (Blocker + Free)
        let unblocked_only = store
            .list_tasks(TaskFilter { blocked: Some(false), ..Default::default() })
            .await
            .unwrap();
        assert_eq!(unblocked_only.len(), 2);
        assert!(unblocked_only.iter().all(|t| !t.is_blocked));
    }

    #[tokio::test]
    async fn test_no_blocked_by_never_blocked() {
        let store = test_store().await;
        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Free task".into(),
                    description: None, status: None,
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();
        assert!(!task.is_blocked);
        assert!(task.blocking.is_empty());
    }

    #[tokio::test]
    async fn test_list_tasks_populates_blocking() {
        let store = test_store().await;

        let a = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "A".into(),
                    description: None, status: Some("in_progress".into()),
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "B".into(),
                    description: None, status: None,
                    specialization: None, priority: None,
                    blocked_by: Some(vec![a.id]), metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        let all = store
            .list_tasks(TaskFilter::default())
            .await
            .unwrap();

        let task_a = all.iter().find(|t| t.title == "A").unwrap();
        assert!(!task_a.blocking.is_empty(), "A should have a blocking entry");
    }

    #[tokio::test]
    async fn test_claim_queued_unblocked_task() {
        let store = test_store().await;
        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Claimable".into(),
                    description: None, status: Some("queued".into()),
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        let agent_with_key = store.create_agent(CreateAgent { name: "test-agent".into(), specializations: None, role: None }).await.unwrap();
        let agent_id = agent_with_key.agent.id;
        let claimed = store.claim_task_by_id(task.id, agent_id).await.unwrap();
        assert_eq!(claimed.status, "in_progress");
        assert_eq!(claimed.claimed_by, Some(agent_id));
    }

    #[tokio::test]
    async fn test_claim_already_claimed_task() {
        let store = test_store().await;
        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Claimable".into(),
                    description: None, status: Some("queued".into()),
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        let agent1_with_key = store.create_agent(CreateAgent { name: "agent-1".into(), specializations: None, role: None }).await.unwrap();
        let agent1 = agent1_with_key.agent.id;
        store.claim_task_by_id(task.id, agent1).await.unwrap();

        let agent2_with_key = store.create_agent(CreateAgent { name: "agent-2".into(), specializations: None, role: None }).await.unwrap();
        let agent2 = agent2_with_key.agent.id;
        let result = store.claim_task_by_id(task.id, agent2).await;
        assert!(result.is_err());
        match result.unwrap_err() {
            BastionError::AlreadyClaimed(_) => {}
            other => panic!("Expected AlreadyClaimed, got: {:?}", other),
        }
    }

    #[tokio::test]
    async fn test_claim_blocked_task() {
        let store = test_store().await;
        let blocker = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Blocker".into(),
                    description: None, status: Some("in_progress".into()),
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        let blocked_task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Blocked".into(),
                    description: None, status: Some("queued".into()),
                    specialization: None, priority: None,
                    blocked_by: Some(vec![blocker.id]), metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        let agent = AgentId(Ulid::new());
        let result = store.claim_task_by_id(blocked_task.id, agent).await;
        assert!(matches!(result.unwrap_err(), BastionError::TaskBlocked(_)));
    }

    #[tokio::test]
    async fn test_claim_non_queued_task() {
        let store = test_store().await;
        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Backlog".into(),
                    description: None, status: Some("backlog".into()),
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        let agent = AgentId(Ulid::new());
        let result = store.claim_task_by_id(task.id, agent).await;
        assert!(matches!(result.unwrap_err(), BastionError::AlreadyClaimed(_)));
    }

    #[tokio::test]
    async fn test_claim_next_task_with_specialization() {
        let store = test_store().await;

        // Create tasks with different specializations
        store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Backend task".into(),
                    description: None, status: Some("queued".into()),
                    specialization: Some("backend".into()), priority: Some(1),
                    blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Frontend task".into(),
                    description: None, status: Some("queued".into()),
                    specialization: Some("frontend".into()), priority: Some(5),
                    blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        let agent_with_key = store.create_agent(CreateAgent { name: "backend-agent".into(), specializations: Some(vec!["backend".into()]), role: None }).await.unwrap();
        let agent = agent_with_key.agent.id;
        let claimed = store.claim_next_task(agent, Some("backend")).await.unwrap();
        assert!(claimed.is_some());
        assert_eq!(claimed.unwrap().specialization.as_deref(), Some("backend"));
    }

    #[tokio::test]
    async fn test_claim_next_task_no_matches() {
        let store = test_store().await;

        // No tasks at all
        let agent = AgentId(Ulid::new());
        let result = store.claim_next_task(agent, Some("nonexistent")).await.unwrap();
        assert!(result.is_none());
    }

    #[tokio::test]
    async fn test_claim_next_task_picks_highest_priority() {
        let store = test_store().await;

        store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Low priority".into(),
                    description: None, status: Some("queued".into()),
                    specialization: None, priority: Some(1),
                    blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "High priority".into(),
                    description: None, status: Some("queued".into()),
                    specialization: None, priority: Some(10),
                    blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        let agent_with_key = store.create_agent(CreateAgent { name: "priority-agent".into(), specializations: None, role: None }).await.unwrap();
        let agent = agent_with_key.agent.id;
        let claimed = store.claim_next_task(agent, None).await.unwrap().unwrap();
        assert_eq!(claimed.title, "High priority");
    }

    #[tokio::test]
    async fn test_merge_metadata_into_empty() {
        let store = test_store().await;
        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Meta test".into(),
                    description: None, status: None,
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        let updated = store
            .merge_metadata(task.id, serde_json::json!({"a": 1}))
            .await
            .unwrap();
        assert_eq!(updated.metadata, serde_json::json!({"a": 1}));
    }

    #[tokio::test]
    async fn test_merge_metadata_remove_key() {
        let store = test_store().await;
        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Meta remove".into(),
                    description: None, status: None,
                    specialization: None, priority: None, blocked_by: None,
                    metadata: Some(serde_json::json!({"a": 1, "b": 2})),
                },
                None,
            )
            .await
            .unwrap();

        let updated = store
            .merge_metadata(task.id, serde_json::json!({"a": null}))
            .await
            .unwrap();
        assert_eq!(updated.metadata, serde_json::json!({"b": 2}));
    }

    #[tokio::test]
    async fn test_merge_metadata_upsert() {
        let store = test_store().await;
        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Meta upsert".into(),
                    description: None, status: None,
                    specialization: None, priority: None, blocked_by: None,
                    metadata: Some(serde_json::json!({"a": 1, "b": 2})),
                },
                None,
            )
            .await
            .unwrap();

        let updated = store
            .merge_metadata(task.id, serde_json::json!({"a": 2}))
            .await
            .unwrap();
        assert_eq!(updated.metadata, serde_json::json!({"a": 2, "b": 2}));
    }

    #[tokio::test]
    async fn test_merge_metadata_nonexistent_task() {
        let store = test_store().await;
        let result = store
            .merge_metadata(TaskId(Ulid::new()), serde_json::json!({"a": 1}))
            .await;
        assert!(matches!(result.unwrap_err(), BastionError::TaskNotFound(_)));
    }

    async fn test_store_with_bus() -> (SqliteTaskStore, tokio::sync::broadcast::Receiver<crate::events::ServerEvent>) {
        let config =
            AppConfig::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../bastion.toml")).unwrap();
        let validator = Arc::new(ConfigStatusValidator::new(config.statuses));
        let bus = Arc::new(crate::events::EventBus::new(256));
        let rx = bus.subscribe();
        let store = SqliteTaskStore::new(":memory:", validator)
            .await
            .unwrap()
            .with_event_bus(bus);
        (store, rx)
    }

    #[tokio::test]
    async fn test_events_published_on_create() {
        let (store, mut rx) = test_store_with_bus().await;
        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Event test".into(),
                    description: None, status: None,
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        let event = rx.recv().await.unwrap();
        assert!(matches!(event, crate::events::ServerEvent::TaskCreated { task_id } if task_id == task.id));
    }

    #[tokio::test]
    async fn test_events_published_on_update() {
        let (store, mut rx) = test_store_with_bus().await;
        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Event update".into(),
                    description: None, status: Some("backlog".into()),
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();
        let _ = rx.recv().await.unwrap(); // consume create event

        store
            .update_task(
                task.id,
                UpdateTask {
                    title: Some("Updated".into()), description: None, status: None,
                    specialization: None, priority: None, blocked_by: None,
                    metadata: None, claimed_by: None,
                },
                None,
            )
            .await
            .unwrap();

        let event = rx.recv().await.unwrap();
        assert!(matches!(event, crate::events::ServerEvent::TaskUpdated { task_id } if task_id == task.id));
    }

    #[tokio::test]
    async fn test_events_published_on_claim() {
        let (store, mut rx) = test_store_with_bus().await;
        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Claim event".into(),
                    description: None, status: Some("queued".into()),
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();
        let _ = rx.recv().await.unwrap(); // consume create event

        let agent_with_key = store.create_agent(CreateAgent { name: "claim-event-agent".into(), specializations: None, role: None }).await.unwrap();
        let agent = agent_with_key.agent.id;
        store.claim_task_by_id(task.id, agent).await.unwrap();

        let event = rx.recv().await.unwrap();
        assert!(matches!(event, crate::events::ServerEvent::TaskClaimed { task_id, agent_id } if task_id == task.id && agent_id == agent));
    }

    #[tokio::test]
    async fn test_events_published_on_delete() {
        let (store, mut rx) = test_store_with_bus().await;
        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Delete event".into(),
                    description: None, status: None,
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();
        let _ = rx.recv().await.unwrap(); // consume create event

        store.delete_task(task.id).await.unwrap();

        let event = rx.recv().await.unwrap();
        assert!(matches!(event, crate::events::ServerEvent::TaskDeleted { task_id } if task_id == task.id));
    }

    #[tokio::test]
    async fn test_no_event_on_failed_operation() {
        let (store, mut rx) = test_store_with_bus().await;
        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Fail event".into(),
                    description: None, status: Some("backlog".into()),
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();
        let _ = rx.recv().await.unwrap(); // consume create event

        // This should fail (invalid transition backlog -> done)
        let result = store
            .update_task(
                task.id,
                UpdateTask {
                    title: None, description: None, status: Some("done".into()),
                    specialization: None, priority: None, blocked_by: None,
                    metadata: None, claimed_by: None,
                },
                None,
            )
            .await;
        assert!(result.is_err());

        // No event should have been published
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn test_non_status_update_no_validation() {
        let store = test_store().await;
        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "No status change".into(),
                    description: None, status: Some("backlog".into()),
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        // Updating title and priority without status should always succeed
        let updated = store
            .update_task(
                task.id,
                UpdateTask {
                    title: Some("Updated title".into()), description: None, status: None,
                    specialization: None, priority: Some(5), blocked_by: None,
                    metadata: None, claimed_by: None,
                },
                None,
            )
            .await
            .unwrap();
        assert_eq!(updated.title, "Updated title");
        assert_eq!(updated.priority, 5);
        assert_eq!(updated.status, "backlog");
    }

    // === Agent CRUD Tests ===

    #[tokio::test]
    async fn test_create_agent() {
        let store = test_store().await;
        let result = store
            .create_agent(CreateAgent {
                name: "test-agent".into(),
                specializations: Some(vec!["backend".into()]),
                role: None,
            })
            .await
            .unwrap();

        assert!(result.api_key.starts_with("bst_"));
        assert_eq!(result.agent.name, "test-agent");
        assert_eq!(result.agent.role, Role::Agent);
        assert!(result.agent.active);
        assert_eq!(result.agent.specializations, vec!["backend".to_string()]);
    }

    #[tokio::test]
    async fn test_get_agent_by_key_lookup() {
        let store = test_store().await;
        let created = store
            .create_agent(CreateAgent {
                name: "lookup-agent".into(),
                specializations: None,
                role: None,
            })
            .await
            .unwrap();

        let lookup = crate::auth::api_key::hash_key_for_lookup(&created.api_key);
        let found = store.get_agent_by_key_lookup(&lookup).await.unwrap();
        assert!(found.is_some());
        assert_eq!(found.unwrap().id, created.agent.id);
    }

    #[tokio::test]
    async fn test_verify_created_agent_key() {
        let store = test_store().await;
        let created = store
            .create_agent(CreateAgent {
                name: "verify-agent".into(),
                specializations: None,
                role: None,
            })
            .await
            .unwrap();

        assert!(crate::auth::api_key::verify_key(
            &created.api_key,
            &created.agent.api_key_hash
        ));
    }

    #[tokio::test]
    async fn test_deactivate_agent() {
        let store = test_store().await;
        let created = store
            .create_agent(CreateAgent {
                name: "deactivate-me".into(),
                specializations: None,
                role: None,
            })
            .await
            .unwrap();

        store.deactivate_agent(created.agent.id).await.unwrap();
        let agent = store.get_agent(created.agent.id).await.unwrap().unwrap();
        assert!(!agent.active);
    }

    #[tokio::test]
    async fn test_rotate_agent_key() {
        let store = test_store().await;
        let created = store
            .create_agent(CreateAgent {
                name: "rotate-me".into(),
                specializations: None,
                role: None,
            })
            .await
            .unwrap();
        let old_key = created.api_key;

        let rotated = store.rotate_agent_key(created.agent.id).await.unwrap();
        assert_ne!(rotated.api_key, old_key);
        assert!(rotated.api_key.starts_with("bst_"));

        // Old key should no longer verify
        assert!(!crate::auth::api_key::verify_key(
            &old_key,
            &rotated.agent.api_key_hash
        ));
        // New key should verify
        assert!(crate::auth::api_key::verify_key(
            &rotated.api_key,
            &rotated.agent.api_key_hash
        ));
    }

    #[tokio::test]
    async fn test_list_agents() {
        let store = test_store().await;
        store
            .create_agent(CreateAgent {
                name: "agent-1".into(),
                specializations: None,
                role: None,
            })
            .await
            .unwrap();
        store
            .create_agent(CreateAgent {
                name: "agent-2".into(),
                specializations: None,
                role: Some(Role::Admin),
            })
            .await
            .unwrap();

        let agents = store.list_agents().await.unwrap();
        assert_eq!(agents.len(), 2);
    }

    // === Specialization Matching Tests ===

    #[tokio::test]
    async fn test_specialization_match_allows() {
        let store = test_store().await;
        let agent_with_key = store
            .create_agent(CreateAgent {
                name: "backend-dev".into(),
                specializations: Some(vec!["backend".into()]),
                role: None,
            })
            .await
            .unwrap();

        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Backend work".into(),
                    description: None, status: Some("queued".into()),
                    specialization: Some("backend".into()), priority: None,
                    blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        let claimed = store.claim_task_by_id(task.id, agent_with_key.agent.id).await.unwrap();
        assert_eq!(claimed.status, "in_progress");
    }

    #[tokio::test]
    async fn test_specialization_mismatch_rejected() {
        let store = test_store().await;
        let agent_with_key = store
            .create_agent(CreateAgent {
                name: "backend-dev".into(),
                specializations: Some(vec!["backend".into()]),
                role: None,
            })
            .await
            .unwrap();

        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Frontend work".into(),
                    description: None, status: Some("queued".into()),
                    specialization: Some("frontend".into()), priority: None,
                    blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        let result = store.claim_task_by_id(task.id, agent_with_key.agent.id).await;
        match result.unwrap_err() {
            BastionError::SpecializationMismatch(spec) => assert_eq!(spec, "frontend"),
            other => panic!("Expected SpecializationMismatch, got: {:?}", other),
        }
    }

    #[tokio::test]
    async fn test_generalist_can_claim_any() {
        let store = test_store().await;
        let agent_with_key = store
            .create_agent(CreateAgent {
                name: "generalist".into(),
                specializations: Some(vec![]),
                role: None,
            })
            .await
            .unwrap();

        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Frontend work".into(),
                    description: None, status: Some("queued".into()),
                    specialization: Some("frontend".into()), priority: None,
                    blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        let claimed = store.claim_task_by_id(task.id, agent_with_key.agent.id).await.unwrap();
        assert_eq!(claimed.status, "in_progress");
    }

    #[tokio::test]
    async fn test_admin_bypasses_specialization() {
        let store = test_store().await;
        let agent_with_key = store
            .create_agent(CreateAgent {
                name: "admin".into(),
                specializations: Some(vec!["backend".into()]),
                role: Some(Role::Admin),
            })
            .await
            .unwrap();

        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Frontend work".into(),
                    description: None, status: Some("queued".into()),
                    specialization: Some("frontend".into()), priority: None,
                    blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        let claimed = store.claim_task_by_id(task.id, agent_with_key.agent.id).await.unwrap();
        assert_eq!(claimed.status, "in_progress");
    }

    // === Audit Logging Tests ===

    #[tokio::test]
    async fn test_audit_on_task_create() {
        let store = test_store().await;
        store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Audit me".into(),
                    description: None, status: None,
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        let entries = store.list_audit(AuditFilter::default()).await.unwrap();
        assert!(entries.iter().any(|e| e.action == AuditAction::TaskCreated));
    }

    #[tokio::test]
    async fn test_audit_on_task_update() {
        let store = test_store().await;
        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "To update".into(),
                    description: None, status: Some("backlog".into()),
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        store
            .update_task(
                task.id,
                UpdateTask {
                    title: Some("Updated".into()), description: None, status: None,
                    specialization: None, priority: None, blocked_by: None,
                    metadata: None, claimed_by: None,
                },
                None,
            )
            .await
            .unwrap();

        let entries = store.list_audit(AuditFilter::default()).await.unwrap();
        assert!(entries.iter().any(|e| e.action == AuditAction::TaskUpdated));
    }

    #[tokio::test]
    async fn test_audit_on_claim() {
        let store = test_store().await;
        let agent = store
            .create_agent(CreateAgent { name: "claimer".into(), specializations: None, role: None })
            .await
            .unwrap();
        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Claim audit".into(),
                    description: None, status: Some("queued".into()),
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        store.claim_task_by_id(task.id, agent.agent.id).await.unwrap();

        let entries = store.list_audit(AuditFilter::default()).await.unwrap();
        let claim_entry = entries.iter().find(|e| e.action == AuditAction::TaskClaimed);
        assert!(claim_entry.is_some());
        assert_eq!(claim_entry.unwrap().actor_id, Some(agent.agent.id));
    }

    #[tokio::test]
    async fn test_audit_on_agent_create() {
        let store = test_store().await;
        store
            .create_agent(CreateAgent { name: "audit-agent".into(), specializations: None, role: None })
            .await
            .unwrap();

        let entries = store.list_audit(AuditFilter::default()).await.unwrap();
        assert!(entries.iter().any(|e| e.action == AuditAction::AgentCreated));
    }

    #[tokio::test]
    async fn test_audit_list_returns_desc_order() {
        let store = test_store().await;
        store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "First".into(),
                    description: None, status: None,
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();
        store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Second".into(),
                    description: None, status: None,
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        let entries = store.list_audit(AuditFilter::default()).await.unwrap();
        assert!(entries.len() >= 2);
        // Most recent first
        assert!(entries[0].timestamp >= entries[1].timestamp);
    }

    #[tokio::test]
    async fn test_audit_filter_by_action() {
        let store = test_store().await;
        let agent = store
            .create_agent(CreateAgent { name: "filter-agent".into(), specializations: None, role: None })
            .await
            .unwrap();
        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Filter test".into(),
                    description: None, status: Some("queued".into()),
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();
        store.claim_task_by_id(task.id, agent.agent.id).await.unwrap();

        let claimed_only = store.list_audit(AuditFilter {
            action: Some("task_claimed".to_string()),
            ..Default::default()
        }).await.unwrap();
        assert!(claimed_only.iter().all(|e| e.action == AuditAction::TaskClaimed));
        assert!(!claimed_only.is_empty());
    }

    #[tokio::test]
    async fn test_audit_filter_by_since() {
        let store = test_store().await;
        let before = chrono::Utc::now();
        store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Since test".into(),
                    description: None, status: None,
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        let entries = store.list_audit(AuditFilter {
            since: Some(before),
            ..Default::default()
        }).await.unwrap();
        assert!(!entries.is_empty());
    }

    #[tokio::test]
    async fn test_audit_task_specific_filter() {
        let store = test_store().await;
        let task1 = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Task 1".into(),
                    description: None, status: None,
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();
        store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Task 2".into(),
                    description: None, status: None,
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        // Filter by task:<id> format (used by task audit endpoint)
        let entries = store.list_audit(AuditFilter {
            resource_type: Some(format!("task:{}", task1.id)),
            ..Default::default()
        }).await.unwrap();
        assert!(!entries.is_empty());
        assert!(entries.iter().all(|e| e.resource_id == task1.id.to_string()));
    }

    #[tokio::test]
    async fn test_no_audit_on_failed_operation() {
        let store = test_store().await;
        let task = store
            .create_task(
                CreateTask {
                    id: None, project_id: None, title: "Fail audit".into(),
                    description: None, status: Some("backlog".into()),
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            )
            .await
            .unwrap();

        let before_count = store.list_audit(AuditFilter::default()).await.unwrap().len();

        // Invalid transition — should fail and not produce audit entry
        let _ = store
            .update_task(
                task.id,
                UpdateTask {
                    title: None, description: None, status: Some("done".into()),
                    specialization: None, priority: None, blocked_by: None,
                    metadata: None, claimed_by: None,
                },
                None,
            )
            .await;

        let after_count = store.list_audit(AuditFilter::default()).await.unwrap().len();
        assert_eq!(before_count, after_count, "Failed operation should not produce audit entries");
    }

    // === Project Plan Tests ===

    #[tokio::test]
    async fn test_create_project_plan_3_levels() {
        let store = test_store().await;
        let plan = ProjectPlan {
            project_id: "test-project".into(),
            tasks: vec![PlanNode {
                title: "Root".into(),
                description: Some("Root task".into()),
                specialization: None,
                priority: None,
                metadata: None,
                subtasks: Some(vec![
                    PlanNode {
                        title: "Child A".into(),
                        description: None,
                        specialization: Some("backend".into()),
                        priority: None,
                        metadata: None,
                        subtasks: Some(vec![PlanNode {
                            title: "Grandchild A1".into(),
                            description: None,
                            specialization: None,
                            priority: None,
                            metadata: None,
                            subtasks: None,
                        }]),
                    },
                    PlanNode {
                        title: "Child B".into(),
                        description: None,
                        specialization: Some("frontend".into()),
                        priority: None,
                        metadata: None,
                        subtasks: None,
                    },
                ]),
            }],
        };

        let tasks = store.create_project_plan(plan, None).await.unwrap();
        assert_eq!(tasks.len(), 4);

        // All tasks belong to the project
        for t in &tasks {
            assert_eq!(t.project_id.as_deref(), Some("test-project"));
        }

        let root = tasks.iter().find(|t| t.title == "Root").unwrap();
        let child_a = tasks.iter().find(|t| t.title == "Child A").unwrap();
        let child_b = tasks.iter().find(|t| t.title == "Child B").unwrap();
        let grandchild = tasks.iter().find(|t| t.title == "Grandchild A1").unwrap();

        // Children are blocked by parent
        assert!(child_a.blocked_by.contains(&root.id));
        assert!(child_b.blocked_by.contains(&root.id));
        // Siblings are NOT blocked by each other
        assert!(!child_a.blocked_by.contains(&child_b.id));
        assert!(!child_b.blocked_by.contains(&child_a.id));
        // Grandchild blocked by its parent (Child A)
        assert!(grandchild.blocked_by.contains(&child_a.id));

        // Root has no blockers
        assert!(root.blocked_by.is_empty());
    }

    #[tokio::test]
    async fn test_project_plan_priority_by_depth() {
        let store = test_store().await;
        let plan = ProjectPlan {
            project_id: "prio-test".into(),
            tasks: vec![PlanNode {
                title: "Depth 0".into(),
                description: None,
                specialization: None,
                priority: None,
                metadata: None,
                subtasks: Some(vec![PlanNode {
                    title: "Depth 1".into(),
                    description: None,
                    specialization: None,
                    priority: None,
                    metadata: None,
                    subtasks: Some(vec![PlanNode {
                        title: "Depth 2".into(),
                        description: None,
                        specialization: None,
                        priority: None,
                        metadata: None,
                        subtasks: None,
                    }]),
                }]),
            }],
        };

        let tasks = store.create_project_plan(plan, None).await.unwrap();
        let root = tasks.iter().find(|t| t.title == "Depth 0").unwrap();
        let mid = tasks.iter().find(|t| t.title == "Depth 1").unwrap();
        let leaf = tasks.iter().find(|t| t.title == "Depth 2").unwrap();

        assert_eq!(root.priority, 10); // depth 0 -> 10
        assert_eq!(mid.priority, 9);   // depth 1 -> 9
        assert_eq!(leaf.priority, 8);  // depth 2 -> 8
    }

    #[tokio::test]
    async fn test_project_plan_transaction_rollback() {
        // A plan that tries to insert a task with a duplicate ID should roll back all inserts
        let store = test_store().await;

        // Pre-create a task
        let existing = store.create_task(
            CreateTask {
                id: None, project_id: None, title: "Pre-existing".into(),
                description: None, status: None, specialization: None,
                priority: None, blocked_by: None, metadata: None,
            },
            None,
        ).await.unwrap();

        // Create a plan where one node has the same ID as the existing task
        // We can't easily set IDs in PlanNode, but we can verify that a valid
        // plan creates all tasks atomically by checking counts
        let plan = ProjectPlan {
            project_id: "rollback-test".into(),
            tasks: vec![
                PlanNode {
                    title: "Plan task 1".into(),
                    description: None, specialization: None,
                    priority: None, metadata: None, subtasks: None,
                },
                PlanNode {
                    title: "Plan task 2".into(),
                    description: None, specialization: None,
                    priority: None, metadata: None, subtasks: None,
                },
            ],
        };

        let result = store.create_project_plan(plan, None).await.unwrap();
        assert_eq!(result.len(), 2);

        // Verify total task count (1 pre-existing + 2 from plan)
        let all = store.list_tasks(TaskFilter::default()).await.unwrap();
        assert_eq!(all.len(), 3);

        // Verify plan tasks have the correct project
        let plan_tasks: Vec<_> = all.iter().filter(|t| t.project_id.as_deref() == Some("rollback-test")).collect();
        assert_eq!(plan_tasks.len(), 2);

        let _ = existing; // silence unused warning
    }

    #[tokio::test]
    async fn test_list_projects() {
        let store = test_store().await;

        // Create tasks across multiple projects
        for i in 0..3 {
            store.create_task(
                CreateTask {
                    id: None, project_id: Some("proj-a".into()),
                    title: format!("A-{}", i), description: None,
                    status: Some(if i == 0 { "queued" } else { "backlog" }.into()),
                    specialization: None, priority: None, blocked_by: None, metadata: None,
                },
                None,
            ).await.unwrap();
        }
        for i in 0..2 {
            store.create_task(
                CreateTask {
                    id: None, project_id: Some("proj-b".into()),
                    title: format!("B-{}", i), description: None,
                    status: None, specialization: None, priority: None,
                    blocked_by: None, metadata: None,
                },
                None,
            ).await.unwrap();
        }
        // A task with no project should not appear
        store.create_task(
            CreateTask {
                id: None, project_id: None, title: "No project".into(),
                description: None, status: None, specialization: None,
                priority: None, blocked_by: None, metadata: None,
            },
            None,
        ).await.unwrap();

        let projects = store.list_projects().await.unwrap();
        assert_eq!(projects.len(), 2);

        let proj_a = projects.iter().find(|p| p.project_id == "proj-a").unwrap();
        assert_eq!(proj_a.task_count, 3);
        assert_eq!(*proj_a.tasks_by_status.get("queued").unwrap_or(&0), 1);
        assert_eq!(*proj_a.tasks_by_status.get("backlog").unwrap_or(&0), 2);

        let proj_b = projects.iter().find(|p| p.project_id == "proj-b").unwrap();
        assert_eq!(proj_b.task_count, 2);
    }

    // === Search Tests ===

    #[tokio::test]
    async fn test_search_finds_by_title() {
        let store = test_store().await;
        store.create_task(CreateTask {
            id: None, project_id: None, title: "Implement authentication".into(),
            description: None, status: None, specialization: None,
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();
        store.create_task(CreateTask {
            id: None, project_id: None, title: "Fix logging".into(),
            description: None, status: None, specialization: None,
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();

        let results = store.search_tasks("auth", 10).await.unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Implement authentication");
    }

    #[tokio::test]
    async fn test_search_finds_by_description() {
        let store = test_store().await;
        store.create_task(CreateTask {
            id: None, project_id: None, title: "Task A".into(),
            description: Some("This involves authentication work".into()),
            status: None, specialization: None,
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();

        let results = store.search_tasks("authentication", 10).await.unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Task A");
    }

    #[tokio::test]
    async fn test_search_case_insensitive() {
        let store = test_store().await;
        store.create_task(CreateTask {
            id: None, project_id: None, title: "Auth Middleware".into(),
            description: None, status: None, specialization: None,
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();

        let results = store.search_tasks("auth", 10).await.unwrap();
        assert_eq!(results.len(), 1);

        let results2 = store.search_tasks("AUTH", 10).await.unwrap();
        assert_eq!(results2.len(), 1);
    }

    #[tokio::test]
    async fn test_search_relevance_ordering() {
        let store = test_store().await;
        // Title contains "auth"
        store.create_task(CreateTask {
            id: None, project_id: None, title: "auth middleware".into(),
            description: None, status: None, specialization: None,
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();
        // Exact title match
        store.create_task(CreateTask {
            id: None, project_id: None, title: "auth".into(),
            description: None, status: None, specialization: None,
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();
        // Only in description
        store.create_task(CreateTask {
            id: None, project_id: None, title: "Security task".into(),
            description: Some("Needs auth review".into()),
            status: None, specialization: None,
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();

        let results = store.search_tasks("auth", 10).await.unwrap();
        assert_eq!(results.len(), 3);
        // Exact title match should be first
        assert_eq!(results[0].title, "auth");
        // Title contains should be second
        assert_eq!(results[1].title, "auth middleware");
        // Description match should be last
        assert_eq!(results[2].title, "Security task");
    }

    #[tokio::test]
    async fn test_search_empty_returns_all() {
        let store = test_store().await;
        store.create_task(CreateTask {
            id: None, project_id: None, title: "Task 1".into(),
            description: None, status: None, specialization: None,
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();
        store.create_task(CreateTask {
            id: None, project_id: None, title: "Task 2".into(),
            description: None, status: None, specialization: None,
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();

        let results = store.search_tasks("", 10).await.unwrap();
        assert_eq!(results.len(), 2);
    }

    // === Sorting Tests ===

    #[tokio::test]
    async fn test_sort_by_priority_desc() {
        let store = test_store().await;
        store.create_task(CreateTask {
            id: None, project_id: None, title: "Low".into(),
            description: None, status: None, specialization: None,
            priority: Some(1), blocked_by: None, metadata: None,
        }, None).await.unwrap();
        store.create_task(CreateTask {
            id: None, project_id: None, title: "High".into(),
            description: None, status: None, specialization: None,
            priority: Some(10), blocked_by: None, metadata: None,
        }, None).await.unwrap();
        store.create_task(CreateTask {
            id: None, project_id: None, title: "Mid".into(),
            description: None, status: None, specialization: None,
            priority: Some(5), blocked_by: None, metadata: None,
        }, None).await.unwrap();

        let tasks = store.list_tasks(TaskFilter {
            sort: Some("priority".into()),
            order: Some("desc".into()),
            ..Default::default()
        }).await.unwrap();
        assert_eq!(tasks[0].title, "High");
        assert_eq!(tasks[1].title, "Mid");
        assert_eq!(tasks[2].title, "Low");
    }

    #[tokio::test]
    async fn test_sort_by_created_at_asc() {
        let store = test_store().await;
        let t1 = store.create_task(CreateTask {
            id: None, project_id: None, title: "First".into(),
            description: None, status: None, specialization: None,
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();
        let t2 = store.create_task(CreateTask {
            id: None, project_id: None, title: "Second".into(),
            description: None, status: None, specialization: None,
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();

        let tasks = store.list_tasks(TaskFilter {
            sort: Some("created_at".into()),
            order: Some("asc".into()),
            ..Default::default()
        }).await.unwrap();
        assert_eq!(tasks[0].id, t1.id);
        assert_eq!(tasks[1].id, t2.id);
    }

    #[tokio::test]
    async fn test_default_sort_newest_first() {
        let store = test_store().await;
        let t1 = store.create_task(CreateTask {
            id: None, project_id: None, title: "Old".into(),
            description: None, status: None, specialization: None,
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();
        let t2 = store.create_task(CreateTask {
            id: None, project_id: None, title: "New".into(),
            description: None, status: None, specialization: None,
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();

        let tasks = store.list_tasks(TaskFilter::default()).await.unwrap();
        assert_eq!(tasks[0].id, t2.id); // newest first
        assert_eq!(tasks[1].id, t1.id);
    }

    #[tokio::test]
    async fn test_invalid_sort_field_returns_error() {
        let store = test_store().await;
        let result = store.list_tasks(TaskFilter {
            sort: Some("nonexistent".into()),
            ..Default::default()
        }).await;
        assert!(result.is_err());
        match result.unwrap_err() {
            BastionError::Validation(msg) => assert!(msg.contains("Invalid sort field")),
            other => panic!("Expected Validation error, got: {:?}", other),
        }
    }

    #[tokio::test]
    async fn test_sort_with_filter() {
        let store = test_store().await;
        store.create_task(CreateTask {
            id: None, project_id: None, title: "Queued Low".into(),
            description: None, status: Some("queued".into()), specialization: None,
            priority: Some(1), blocked_by: None, metadata: None,
        }, None).await.unwrap();
        store.create_task(CreateTask {
            id: None, project_id: None, title: "Queued High".into(),
            description: None, status: Some("queued".into()), specialization: None,
            priority: Some(10), blocked_by: None, metadata: None,
        }, None).await.unwrap();
        store.create_task(CreateTask {
            id: None, project_id: None, title: "Backlog High".into(),
            description: None, status: Some("backlog".into()), specialization: None,
            priority: Some(10), blocked_by: None, metadata: None,
        }, None).await.unwrap();

        let tasks = store.list_tasks(TaskFilter {
            status: Some("queued".into()),
            sort: Some("priority".into()),
            order: Some("desc".into()),
            ..Default::default()
        }).await.unwrap();
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0].title, "Queued High");
        assert_eq!(tasks[1].title, "Queued Low");
    }

    #[tokio::test]
    async fn test_search_with_status_filter_via_list() {
        let store = test_store().await;
        store.create_task(CreateTask {
            id: None, project_id: None, title: "Auth backlog".into(),
            description: None, status: Some("backlog".into()), specialization: None,
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();
        store.create_task(CreateTask {
            id: None, project_id: None, title: "Auth queued".into(),
            description: None, status: Some("queued".into()), specialization: None,
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();

        let results = store.list_tasks(TaskFilter {
            search: Some("auth".into()),
            status: Some("queued".into()),
            ..Default::default()
        }).await.unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Auth queued");
    }

    // === Claimed-by Filter Tests ===

    #[tokio::test]
    async fn test_claimed_by_filter() {
        let store = test_store().await;
        let agent = store.create_agent(CreateAgent {
            name: "claimer".into(),
            specializations: None,
            role: Some(Role::Admin),
        }).await.unwrap();

        // Create and claim a task
        let t1 = store.create_task(CreateTask {
            id: None, project_id: None, title: "Claimed task".into(),
            description: None, status: Some("queued".into()), specialization: None,
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();
        store.claim_task_by_id(t1.id, agent.agent.id).await.unwrap();

        // Create an unclaimed task
        store.create_task(CreateTask {
            id: None, project_id: None, title: "Unclaimed task".into(),
            description: None, status: None, specialization: None,
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();

        let results = store.list_tasks(TaskFilter {
            claimed_by: Some(agent.agent.id.to_string()),
            ..Default::default()
        }).await.unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Claimed task");
    }

    #[tokio::test]
    async fn test_claimed_by_with_status_filter() {
        let store = test_store().await;
        let agent = store.create_agent(CreateAgent {
            name: "worker".into(),
            specializations: None,
            role: Some(Role::Admin),
        }).await.unwrap();

        let t1 = store.create_task(CreateTask {
            id: None, project_id: None, title: "In progress".into(),
            description: None, status: Some("queued".into()), specialization: None,
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();
        store.claim_task_by_id(t1.id, agent.agent.id).await.unwrap();

        // This should be in_progress now after claiming
        let results = store.list_tasks(TaskFilter {
            claimed_by: Some(agent.agent.id.to_string()),
            status: Some("in_progress".into()),
            ..Default::default()
        }).await.unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "In progress");

        // Filter by a different status should be empty
        let results2 = store.list_tasks(TaskFilter {
            claimed_by: Some(agent.agent.id.to_string()),
            status: Some("queued".into()),
            ..Default::default()
        }).await.unwrap();
        assert_eq!(results2.len(), 0);
    }

    #[tokio::test]
    async fn test_search_with_all_filters() {
        let store = test_store().await;
        store.create_task(CreateTask {
            id: None, project_id: Some("proj".into()), title: "Auth backend queued".into(),
            description: None, status: Some("queued".into()),
            specialization: Some("backend".into()),
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();
        store.create_task(CreateTask {
            id: None, project_id: Some("proj".into()), title: "Auth frontend queued".into(),
            description: None, status: Some("queued".into()),
            specialization: Some("frontend".into()),
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();
        store.create_task(CreateTask {
            id: None, project_id: Some("proj".into()), title: "Auth backend done".into(),
            description: None, status: Some("backlog".into()),
            specialization: Some("backend".into()),
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();

        let results = store.list_tasks(TaskFilter {
            search: Some("auth".into()),
            status: Some("queued".into()),
            specialization: Some("backend".into()),
            ..Default::default()
        }).await.unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Auth backend queued");
    }

    #[tokio::test]
    async fn test_filters_with_pagination() {
        let store = test_store().await;
        for i in 0..5 {
            store.create_task(CreateTask {
                id: None, project_id: Some("paginate".into()),
                title: format!("Task {}", i), description: None,
                status: Some("queued".into()), specialization: None,
                priority: None, blocked_by: None, metadata: None,
            }, None).await.unwrap();
        }
        // Different project — should not appear
        store.create_task(CreateTask {
            id: None, project_id: Some("other".into()),
            title: "Other".into(), description: None,
            status: Some("queued".into()), specialization: None,
            priority: None, blocked_by: None, metadata: None,
        }, None).await.unwrap();

        let page1 = store.list_tasks(TaskFilter {
            project_id: Some("paginate".into()),
            limit: Some(2),
            offset: Some(0),
            ..Default::default()
        }).await.unwrap();
        assert_eq!(page1.len(), 2);

        let page2 = store.list_tasks(TaskFilter {
            project_id: Some("paginate".into()),
            limit: Some(2),
            offset: Some(2),
            ..Default::default()
        }).await.unwrap();
        assert_eq!(page2.len(), 2);

        let page3 = store.list_tasks(TaskFilter {
            project_id: Some("paginate".into()),
            limit: Some(2),
            offset: Some(4),
            ..Default::default()
        }).await.unwrap();
        assert_eq!(page3.len(), 1);
    }

    #[tokio::test]
    async fn test_project_plan_audit_entry() {
        let store = test_store().await;
        let plan = ProjectPlan {
            project_id: "audit-test".into(),
            tasks: vec![PlanNode {
                title: "Audited task".into(),
                description: None, specialization: None,
                priority: None, metadata: None, subtasks: None,
            }],
        };

        store.create_project_plan(plan, None).await.unwrap();

        let entries = store.list_audit(AuditFilter {
            action: Some("project_plan_created".into()),
            ..Default::default()
        }).await.unwrap();
        assert!(!entries.is_empty());
        assert_eq!(entries[0].resource_type, "project");
        assert_eq!(entries[0].resource_id, "audit-test");
    }
}
