use chrono::Utc;
use sqlx::sqlite::{SqlitePool, SqlitePoolOptions, SqliteRow};
use sqlx::Row;
use ulid::Ulid;

use crate::error::{BastionError, Result};
use crate::models::*;

pub struct SqliteTaskStore {
    pub pool: SqlitePool,
}

impl SqliteTaskStore {
    pub async fn new(db_path: &str) -> Result<Self> {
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

        Ok(Self { pool })
    }

    pub async fn create_task(
        &self,
        input: CreateTask,
        created_by: Option<AgentId>,
    ) -> Result<Task> {
        let id = input
            .id
            .unwrap_or_else(|| TaskId(Ulid::new()))
            .0
            .to_string();
        let status = input.status.unwrap_or_else(|| "backlog".into());
        let priority = input.priority.unwrap_or(0);
        let blocked_by_json =
            serde_json::to_string(&input.blocked_by.unwrap_or_default()).unwrap();
        let metadata_json = input
            .metadata
            .as_ref()
            .map(|m| serde_json::to_string(m).unwrap())
            .unwrap_or_else(|| "{}".into());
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

        let task_id = TaskId(id.parse::<Ulid>().unwrap());
        self.get_task(task_id)
            .await?
            .ok_or_else(|| BastionError::Internal("Task was created but could not be read".into()))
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

                // Compute is_blocked: check if any task in blocked_by has a non-terminal status
                if !task.blocked_by.is_empty() {
                    let blocked_ids: Vec<String> =
                        task.blocked_by.iter().map(|b| b.0.to_string()).collect();
                    let placeholders: Vec<String> =
                        blocked_ids.iter().map(|_| "?".to_string()).collect();
                    let query_str = format!(
                        "SELECT COUNT(*) as cnt FROM tasks WHERE id IN ({}) AND status NOT IN ('done', 'failed', 'error')",
                        placeholders.join(",")
                    );
                    let mut query = sqlx::query(&query_str);
                    for bid in &blocked_ids {
                        query = query.bind(bid);
                    }
                    let count: i64 = query
                        .fetch_one(&self.pool)
                        .await
                        .map_err(BastionError::Database)?
                        .get("cnt");
                    task.is_blocked = count > 0;
                }

                // Compute blocking: find tasks whose blocked_by contains this task's ID
                let blocking_rows = sqlx::query(
                    "SELECT id FROM tasks WHERE blocked_by LIKE '%' || ? || '%'",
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
        let mut query = String::from("SELECT * FROM tasks WHERE 1=1");
        let mut binds: Vec<String> = Vec::new();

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
            Some("created_at") | None => "created_at",
            Some(_) => "created_at",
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

        Ok(tasks)
    }

    pub async fn update_task(
        &self,
        id: TaskId,
        input: UpdateTask,
        _actor: Option<AgentId>,
    ) -> Result<Task> {
        let id_str = id.0.to_string();

        // Verify task exists
        let existing = self
            .get_task(id)
            .await?
            .ok_or_else(|| BastionError::TaskNotFound(id_str.clone()))?;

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
            binds.push(serde_json::to_string(blocked_by).unwrap());
        }
        if let Some(ref metadata) = input.metadata {
            sets.push("metadata = ?".into());
            binds.push(serde_json::to_string(metadata).unwrap());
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

        self.get_task(id)
            .await?
            .ok_or_else(|| BastionError::Internal("Task disappeared after update".into()))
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
            let new_blocked_by = serde_json::to_string(&blocked_by).unwrap();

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

        Ok(())
    }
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

    async fn test_store() -> SqliteTaskStore {
        SqliteTaskStore::new(":memory:").await.unwrap()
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
}
