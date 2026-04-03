use std::sync::Arc;

use async_trait::async_trait;
use chrono::Utc;
use sqlx::sqlite::SqlitePool;
use tokio::sync::RwLock;
use ulid::Ulid;

use super::search::cosine_similarity;
use super::store::VectorStore;
use super::{ContextError, SearchFilter, SearchResult, StoredChunk};

/// In-memory vector store backed by SQLite for persistence.
/// Uses brute-force cosine similarity for search.
pub struct MemoryVectorStore {
    chunks: Arc<RwLock<Vec<StoredChunk>>>,
    pool: SqlitePool,
}

impl MemoryVectorStore {
    /// Create a new MemoryVectorStore and load existing chunks from SQLite.
    pub async fn new(pool: SqlitePool) -> std::result::Result<Self, ContextError> {
        let store = Self {
            chunks: Arc::new(RwLock::new(Vec::new())),
            pool,
        };
        store.load_from_db().await?;
        Ok(store)
    }

    /// Load all chunks from the context_chunks table into memory.
    async fn load_from_db(&self) -> std::result::Result<(), ContextError> {
        let rows = sqlx::query_as::<_, ChunkRow>(
            "SELECT id, task_id, project_id, content_type, content, embedding, source_metadata, created_by, created_at FROM context_chunks"
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| ContextError::StoreError(format!("Failed to load chunks: {}", e)))?;

        let mut chunks = self.chunks.write().await;
        for row in rows {
            let embedding = if let Some(blob) = &row.embedding {
                bytes_to_f32_vec(blob)
            } else {
                vec![]
            };

            let source_metadata: serde_json::Value =
                serde_json::from_str(&row.source_metadata).unwrap_or_default();

            let created_at = chrono::DateTime::parse_from_rfc3339(&row.created_at)
                .map(|dt| dt.with_timezone(&chrono::Utc))
                .unwrap_or_else(|_| Utc::now());

            let id = row
                .id
                .parse::<Ulid>()
                .unwrap_or_else(|_| Ulid::new());

            chunks.push(StoredChunk {
                id,
                task_id: row.task_id,
                project_id: row.project_id,
                content_type: row.content_type,
                content: row.content,
                embedding,
                source_metadata,
                created_by: row.created_by,
                created_at,
            });
        }

        Ok(())
    }

    /// Persist a chunk to SQLite.
    async fn persist_chunk(&self, chunk: &StoredChunk) -> std::result::Result<(), ContextError> {
        let id = chunk.id.to_string();
        let embedding_blob = f32_vec_to_bytes(&chunk.embedding);
        let source_metadata = serde_json::to_string(&chunk.source_metadata).unwrap_or_default();
        let created_at = chunk.created_at.to_rfc3339();

        sqlx::query(
            "INSERT INTO context_chunks (id, task_id, project_id, content_type, content, embedding, source_metadata, created_by, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)"
        )
        .bind(&id)
        .bind(&chunk.task_id)
        .bind(&chunk.project_id)
        .bind(&chunk.content_type)
        .bind(&chunk.content)
        .bind(&embedding_blob)
        .bind(&source_metadata)
        .bind(&chunk.created_by)
        .bind(&created_at)
        .execute(&self.pool)
        .await
        .map_err(|e| ContextError::StoreError(format!("Failed to persist chunk: {}", e)))?;

        Ok(())
    }
}

#[async_trait]
impl VectorStore for MemoryVectorStore {
    async fn insert(&self, chunk: StoredChunk) -> std::result::Result<(), ContextError> {
        self.persist_chunk(&chunk).await?;
        self.chunks.write().await.push(chunk);
        Ok(())
    }

    async fn insert_batch(
        &self,
        chunks: Vec<StoredChunk>,
    ) -> std::result::Result<(), ContextError> {
        for chunk in &chunks {
            self.persist_chunk(chunk).await?;
        }
        self.chunks.write().await.extend(chunks);
        Ok(())
    }

    async fn search(
        &self,
        embedding: &[f32],
        filter: SearchFilter,
        top_k: usize,
    ) -> std::result::Result<Vec<SearchResult>, ContextError> {
        let chunks = self.chunks.read().await;

        let mut scored: Vec<(f32, &StoredChunk)> = chunks
            .iter()
            .filter(|c| {
                if let Some(ref tid) = filter.task_id {
                    if c.task_id.as_deref() != Some(tid.as_str()) {
                        return false;
                    }
                }
                if let Some(ref pid) = filter.project_id {
                    if c.project_id.as_deref() != Some(pid.as_str()) {
                        return false;
                    }
                }
                true
            })
            .filter(|c| !c.embedding.is_empty())
            .map(|c| (cosine_similarity(embedding, &c.embedding), c))
            .collect();

        // Sort by descending similarity
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        scored.truncate(top_k);

        let results = scored
            .into_iter()
            .map(|(score, chunk)| {
                let task_id = chunk.task_id.as_deref().and_then(|s| {
                    s.parse::<ulid::Ulid>()
                        .ok()
                        .map(crate::models::TaskId)
                });
                SearchResult {
                    id: chunk.id,
                    task_id,
                    project_id: chunk.project_id.clone(),
                    content_type: chunk.content_type.clone(),
                    content: chunk.content.clone(),
                    relevance_score: score as f64,
                    source_metadata: chunk.source_metadata.clone(),
                    created_at: chunk.created_at,
                }
            })
            .collect();

        Ok(results)
    }

    async fn delete_by_source(
        &self,
        task_id: Option<&str>,
        project_id: Option<&str>,
    ) -> std::result::Result<u64, ContextError> {
        let mut chunks = self.chunks.write().await;
        let before = chunks.len();

        chunks.retain(|c| {
            let task_match = task_id.is_none() || c.task_id.as_deref() != task_id;
            let project_match = project_id.is_none() || c.project_id.as_deref() != project_id;
            task_match && project_match
        });

        let removed = (before - chunks.len()) as u64;

        // Also delete from SQLite
        if let Some(tid) = task_id {
            sqlx::query("DELETE FROM context_chunks WHERE task_id = ?")
                .bind(tid)
                .execute(&self.pool)
                .await
                .map_err(|e| ContextError::StoreError(e.to_string()))?;
        }
        if let Some(pid) = project_id {
            sqlx::query("DELETE FROM context_chunks WHERE project_id = ?")
                .bind(pid)
                .execute(&self.pool)
                .await
                .map_err(|e| ContextError::StoreError(e.to_string()))?;
        }

        Ok(removed)
    }

    async fn delete_by_id(&self, id: Ulid) -> std::result::Result<bool, ContextError> {
        let mut chunks = self.chunks.write().await;
        let before = chunks.len();
        chunks.retain(|c| c.id != id);
        let removed = before != chunks.len();

        if removed {
            sqlx::query("DELETE FROM context_chunks WHERE id = ?")
                .bind(id.to_string())
                .execute(&self.pool)
                .await
                .map_err(|e| ContextError::StoreError(e.to_string()))?;
        }

        Ok(removed)
    }

    async fn get_by_id(
        &self,
        id: Ulid,
    ) -> std::result::Result<Option<StoredChunk>, ContextError> {
        let chunks = self.chunks.read().await;
        Ok(chunks.iter().find(|c| c.id == id).cloned())
    }

    async fn count(&self) -> std::result::Result<u64, ContextError> {
        let chunks = self.chunks.read().await;
        Ok(chunks.len() as u64)
    }
}

/// SQLite row for context_chunks.
#[derive(sqlx::FromRow)]
struct ChunkRow {
    id: String,
    task_id: Option<String>,
    project_id: Option<String>,
    content_type: String,
    content: String,
    embedding: Option<Vec<u8>>,
    source_metadata: String,
    created_by: Option<String>,
    created_at: String,
}

/// Convert a Vec<f32> to a byte blob for SQLite storage.
fn f32_vec_to_bytes(vec: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(vec.len() * 4);
    for &f in vec {
        bytes.extend_from_slice(&f.to_le_bytes());
    }
    bytes
}

/// Convert a byte blob back to Vec<f32>.
fn bytes_to_f32_vec(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;

    #[test]
    fn f32_roundtrip() {
        let original = vec![1.0f32, -2.5, 3.14159, 0.0];
        let bytes = f32_vec_to_bytes(&original);
        let restored = bytes_to_f32_vec(&bytes);
        assert_eq!(original, restored);
    }

    async fn test_pool() -> SqlitePool {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("../../migrations")
            .run(&pool)
            .await
            .unwrap();
        pool
    }

    fn make_chunk(id: Ulid, content: &str, embedding: Vec<f32>) -> StoredChunk {
        StoredChunk {
            id,
            task_id: None,
            project_id: None,
            content_type: "text/plain".into(),
            content: content.into(),
            embedding,
            source_metadata: serde_json::json!({}),
            created_by: None,
            created_at: Utc::now(),
        }
    }

    #[tokio::test]
    async fn insert_and_search_same_text() {
        let pool = test_pool().await;
        let store = MemoryVectorStore::new(pool).await.unwrap();

        let embedding = vec![1.0; 384];
        let chunk = make_chunk(Ulid::new(), "test content", embedding.clone());
        store.insert(chunk).await.unwrap();

        let results = store
            .search(&embedding, SearchFilter::default(), 5)
            .await
            .unwrap();
        assert_eq!(results.len(), 1);
        assert!((results[0].relevance_score - 1.0).abs() < 1e-5);
        assert_eq!(results[0].content, "test content");
    }

    #[tokio::test]
    async fn search_unrelated_low_score() {
        let pool = test_pool().await;
        let store = MemoryVectorStore::new(pool).await.unwrap();

        let mut embedding = vec![0.0; 384];
        embedding[0] = 1.0;
        let chunk = make_chunk(Ulid::new(), "stored text", embedding);
        store.insert(chunk).await.unwrap();

        // Query with orthogonal vector
        let mut query = vec![0.0; 384];
        query[1] = 1.0;
        let results = store
            .search(&query, SearchFilter::default(), 5)
            .await
            .unwrap();
        assert_eq!(results.len(), 1);
        assert!(results[0].relevance_score.abs() < 0.01);
    }

    #[tokio::test]
    async fn filter_by_task_id() {
        let pool = test_pool().await;
        let store = MemoryVectorStore::new(pool.clone()).await.unwrap();

        // Create real tasks in the DB so foreign key constraint is satisfied
        let task_a = Ulid::new().to_string();
        let task_b = Ulid::new().to_string();
        let now = chrono::Utc::now().to_rfc3339();
        sqlx::query("INSERT INTO tasks (id, title, status, priority, blocked_by, metadata, created_at, updated_at) VALUES (?, 'A', 'backlog', 0, '[]', '{}', ?, ?)")
            .bind(&task_a).bind(&now).bind(&now).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO tasks (id, title, status, priority, blocked_by, metadata, created_at, updated_at) VALUES (?, 'B', 'backlog', 0, '[]', '{}', ?, ?)")
            .bind(&task_b).bind(&now).bind(&now).execute(&pool).await.unwrap();

        let embedding = vec![1.0; 384];
        let mut c1 = make_chunk(Ulid::new(), "task 1 content", embedding.clone());
        c1.task_id = Some(task_a.clone());
        let mut c2 = make_chunk(Ulid::new(), "task 2 content", embedding.clone());
        c2.task_id = Some(task_b.clone());

        store.insert(c1).await.unwrap();
        store.insert(c2).await.unwrap();

        let filter = SearchFilter {
            task_id: Some(task_a),
            project_id: None,
        };
        let results = store.search(&embedding, filter, 5).await.unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].content, "task 1 content");
    }

    #[tokio::test]
    async fn filter_by_project_id() {
        let pool = test_pool().await;
        let store = MemoryVectorStore::new(pool).await.unwrap();

        let embedding = vec![1.0; 384];
        let mut c1 = make_chunk(Ulid::new(), "project A", embedding.clone());
        c1.project_id = Some("proj_a".into());
        let mut c2 = make_chunk(Ulid::new(), "project B", embedding.clone());
        c2.project_id = Some("proj_b".into());

        store.insert(c1).await.unwrap();
        store.insert(c2).await.unwrap();

        let filter = SearchFilter {
            task_id: None,
            project_id: Some("proj_b".into()),
        };
        let results = store.search(&embedding, filter, 5).await.unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].content, "project B");
    }

    #[tokio::test]
    async fn top_k_limits_results() {
        let pool = test_pool().await;
        let store = MemoryVectorStore::new(pool).await.unwrap();

        let embedding = vec![1.0; 384];
        for i in 0..10 {
            let chunk = make_chunk(Ulid::new(), &format!("chunk {}", i), embedding.clone());
            store.insert(chunk).await.unwrap();
        }

        let results = store
            .search(&embedding, SearchFilter::default(), 3)
            .await
            .unwrap();
        assert_eq!(results.len(), 3);
    }

    #[tokio::test]
    async fn results_sorted_by_descending_score() {
        let pool = test_pool().await;
        let store = MemoryVectorStore::new(pool).await.unwrap();

        // Insert chunks with different embeddings
        let mut e1 = vec![0.0; 384];
        e1[0] = 1.0;
        let mut e2 = vec![0.0; 384];
        e2[0] = 0.5;
        e2[1] = 0.5;
        let mut e3 = vec![0.0; 384];
        e3[1] = 1.0;

        store
            .insert(make_chunk(Ulid::new(), "close", e1))
            .await
            .unwrap();
        store
            .insert(make_chunk(Ulid::new(), "medium", e2))
            .await
            .unwrap();
        store
            .insert(make_chunk(Ulid::new(), "far", e3))
            .await
            .unwrap();

        // Query close to first vector
        let mut query = vec![0.0; 384];
        query[0] = 1.0;
        let results = store
            .search(&query, SearchFilter::default(), 10)
            .await
            .unwrap();
        assert!(results.len() == 3);
        // Scores should be descending
        for i in 0..results.len() - 1 {
            assert!(results[i].relevance_score >= results[i + 1].relevance_score);
        }
    }

    #[tokio::test]
    async fn cosine_identical_vectors_is_one() {
        let sim = super::cosine_similarity(&[1.0, 2.0, 3.0], &[1.0, 2.0, 3.0]);
        assert!((sim - 1.0).abs() < 1e-6);
    }

    #[tokio::test]
    async fn chunks_persist_to_sqlite() {
        let pool = test_pool().await;

        let id = Ulid::new();
        let embedding = vec![1.0; 384];
        {
            let store = MemoryVectorStore::new(pool.clone()).await.unwrap();
            let chunk = make_chunk(id, "persistent", embedding.clone());
            store.insert(chunk).await.unwrap();
        }
        // Drop the store, create a new one from the same pool
        {
            let store2 = MemoryVectorStore::new(pool).await.unwrap();
            assert_eq!(store2.count().await.unwrap(), 1);
            let found = store2.get_by_id(id).await.unwrap();
            assert!(found.is_some());
            assert_eq!(found.unwrap().content, "persistent");
        }
    }

    #[tokio::test]
    async fn delete_by_task_id() {
        let pool = test_pool().await;
        let store = MemoryVectorStore::new(pool.clone()).await.unwrap();

        // Create a real task for FK
        let task_del = Ulid::new().to_string();
        let now = chrono::Utc::now().to_rfc3339();
        sqlx::query("INSERT INTO tasks (id, title, status, priority, blocked_by, metadata, created_at, updated_at) VALUES (?, 'Del', 'backlog', 0, '[]', '{}', ?, ?)")
            .bind(&task_del).bind(&now).bind(&now).execute(&pool).await.unwrap();

        let embedding = vec![1.0; 384];
        let mut c1 = make_chunk(Ulid::new(), "to delete", embedding.clone());
        c1.task_id = Some(task_del.clone());
        let c2 = make_chunk(Ulid::new(), "keep", embedding.clone());

        store.insert(c1).await.unwrap();
        store.insert(c2).await.unwrap();
        assert_eq!(store.count().await.unwrap(), 2);

        let removed = store
            .delete_by_source(Some(&task_del), None)
            .await
            .unwrap();
        assert_eq!(removed, 1);
        assert_eq!(store.count().await.unwrap(), 1);
    }

    #[tokio::test]
    async fn delete_by_id() {
        let pool = test_pool().await;
        let store = MemoryVectorStore::new(pool).await.unwrap();

        let id = Ulid::new();
        let embedding = vec![1.0; 384];
        let chunk = make_chunk(id, "to remove", embedding);
        store.insert(chunk).await.unwrap();
        assert_eq!(store.count().await.unwrap(), 1);

        let removed = store.delete_by_id(id).await.unwrap();
        assert!(removed);
        assert_eq!(store.count().await.unwrap(), 0);
    }
}
