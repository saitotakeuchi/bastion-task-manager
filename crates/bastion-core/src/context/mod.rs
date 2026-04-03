pub mod chunker;
pub mod embedder;
pub mod memory_store;
pub mod search;
pub mod store;

use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ulid::Ulid;

use crate::config::RagConfig;
use crate::error::Result;
use crate::models::{AgentId, Task, TaskId};

use self::chunker::ChunkConfig;
use self::embedder::Embedder;
use self::store::VectorStore;

/// Error type specific to the context/RAG subsystem.
#[derive(Debug, thiserror::Error)]
pub enum ContextError {
    #[error("Embedding failed: {0}")]
    EmbeddingFailed(String),

    #[error("Store error: {0}")]
    StoreError(String),

    #[error("Context not found: {0}")]
    NotFound(String),

    #[error("Invalid input: {0}")]
    InvalidInput(String),
}

/// Input for storing context.
#[derive(Debug, Deserialize)]
pub struct StoreContextInput {
    pub content: String,
    pub content_type: Option<String>,
    pub task_id: Option<TaskId>,
    pub project_id: Option<String>,
    pub title: Option<String>,
    #[serde(default)]
    pub source_metadata: serde_json::Value,
}

/// Input for querying context.
#[derive(Debug, Deserialize)]
pub struct ContextQuery {
    pub query: String,
    pub task_id: Option<TaskId>,
    pub project_id: Option<String>,
    #[serde(default = "default_limit")]
    pub limit: usize,
}

fn default_limit() -> usize {
    5
}

/// A single search result from the vector store.
#[derive(Debug, Clone, Serialize)]
pub struct SearchResult {
    pub id: Ulid,
    pub task_id: Option<TaskId>,
    pub project_id: Option<String>,
    pub content_type: String,
    pub content: String,
    pub relevance_score: f64,
    pub source_metadata: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

/// A filter for narrowing vector search results.
#[derive(Debug, Default, Clone)]
pub struct SearchFilter {
    pub task_id: Option<String>,
    pub project_id: Option<String>,
}

/// A stored chunk with its embedding vector.
#[derive(Debug, Clone)]
pub struct StoredChunk {
    pub id: Ulid,
    pub task_id: Option<String>,
    pub project_id: Option<String>,
    pub content_type: String,
    pub content: String,
    pub embedding: Vec<f32>,
    pub source_metadata: serde_json::Value,
    pub created_by: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// The high-level orchestrator that wires Embedder + VectorStore + chunking.
pub struct ContextService {
    embedder: Arc<dyn Embedder>,
    store: Arc<dyn VectorStore>,
    config: RagConfig,
}

impl ContextService {
    pub fn new(
        embedder: Arc<dyn Embedder>,
        store: Arc<dyn VectorStore>,
        config: RagConfig,
    ) -> Self {
        Self {
            embedder,
            store,
            config,
        }
    }

    /// Ingest raw text: chunk -> embed -> store. Returns IDs of stored chunks.
    pub async fn store_context(
        &self,
        input: StoreContextInput,
        created_by: Option<AgentId>,
    ) -> Result<Vec<StoredChunk>> {
        let chunk_config = ChunkConfig {
            max_tokens: self.config.chunk_size,
            overlap_tokens: self.config.chunk_overlap,
            min_chunk_size: 64,
        };

        let chunks = chunker::chunk_text(&input.content, &chunk_config);

        if chunks.is_empty() {
            return Ok(vec![]);
        }

        let texts: Vec<&str> = chunks.iter().map(|c| c.text.as_str()).collect();
        let embeddings = self
            .embedder
            .embed_batch(&texts)
            .await
            .map_err(|e| crate::error::BastionError::Internal(e.to_string()))?;

        let content_type = input
            .content_type
            .unwrap_or_else(|| "text/plain".to_string());
        let now = Utc::now();
        let created_by_str = created_by.map(|a| a.0.to_string());

        let mut stored = Vec::with_capacity(chunks.len());
        for (chunk, embedding) in chunks.into_iter().zip(embeddings) {
            let stored_chunk = StoredChunk {
                id: Ulid::new(),
                task_id: input.task_id.map(|t| t.0.to_string()),
                project_id: input.project_id.clone(),
                content_type: content_type.clone(),
                content: chunk.text,
                embedding,
                source_metadata: input.source_metadata.clone(),
                created_by: created_by_str.clone(),
                created_at: now,
            };
            self.store
                .insert(stored_chunk.clone())
                .await
                .map_err(|e| crate::error::BastionError::Internal(e.to_string()))?;
            stored.push(stored_chunk);
        }

        Ok(stored)
    }

    /// Semantic search against stored context.
    pub async fn query_context(&self, query: ContextQuery) -> Result<Vec<SearchResult>> {
        let embedding = self
            .embedder
            .embed(&query.query)
            .await
            .map_err(|e| crate::error::BastionError::Internal(e.to_string()))?;

        let filter = SearchFilter {
            task_id: query.task_id.map(|t| t.0.to_string()),
            project_id: query.project_id,
        };

        let limit = query.limit.min(20);

        let results = self
            .store
            .search(&embedding, filter, limit)
            .await
            .map_err(|e| crate::error::BastionError::Internal(e.to_string()))?;

        // Filter by min_relevance_score
        let min_score = self.config.min_relevance_score;
        let results = results
            .into_iter()
            .filter(|r| r.relevance_score >= min_score)
            .collect();

        Ok(results)
    }

    /// Auto-retrieve context for a task using its title + description as the query.
    /// Searches within the task's project scope (not limited to the task's own chunks).
    pub async fn get_task_context(&self, task: &Task) -> Result<Vec<SearchResult>> {
        let query_text = match &task.description {
            Some(desc) => format!("{} {}", task.title, desc),
            None => task.title.clone(),
        };

        let query = ContextQuery {
            query: query_text,
            task_id: None,
            project_id: task.project_id.clone(),
            limit: self.config.max_results,
        };

        self.query_context(query).await
    }

    /// Get a single stored chunk by ID.
    pub async fn get_chunk(&self, id: Ulid) -> Result<Option<StoredChunk>> {
        self.store
            .get_by_id(id)
            .await
            .map_err(|e| crate::error::BastionError::Internal(e.to_string()))
    }

    /// Delete chunks by task_id and/or project_id.
    pub async fn delete_by_source(
        &self,
        task_id: Option<&str>,
        project_id: Option<&str>,
    ) -> Result<u64> {
        self.store
            .delete_by_source(task_id, project_id)
            .await
            .map_err(|e| crate::error::BastionError::Internal(e.to_string()))
    }

    /// Delete a single chunk by ID.
    pub async fn delete_by_id(&self, id: Ulid) -> Result<bool> {
        self.store
            .delete_by_id(id)
            .await
            .map_err(|e| crate::error::BastionError::Internal(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::memory_store::MemoryVectorStore;
    use crate::models::TaskId;
    use async_trait::async_trait;
    use sqlx::sqlite::SqlitePoolOptions;
    use std::collections::hash_map::DefaultHasher;
    use std::hash::Hasher;

    /// A deterministic mock embedder for testing. Produces a 384-dim vector
    /// where the first few dimensions are derived from a hash of the text.
    struct MockEmbedder;

    impl MockEmbedder {
        fn hash_to_embedding(text: &str) -> Vec<f32> {
            let mut v = vec![0.0f32; 384];
            let mut hasher = DefaultHasher::new();
            hasher.write(text.as_bytes());
            let h = hasher.finish();
            // Spread the hash bits across the first 8 dimensions
            for i in 0..8 {
                v[i] = ((h >> (i * 8)) & 0xFF) as f32 / 255.0;
            }
            // Normalize
            let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
            if norm > 0.0 {
                for x in &mut v {
                    *x /= norm;
                }
            }
            v
        }
    }

    #[async_trait]
    impl embedder::Embedder for MockEmbedder {
        async fn embed(&self, text: &str) -> std::result::Result<Vec<f32>, ContextError> {
            Ok(Self::hash_to_embedding(text))
        }
        async fn embed_batch(
            &self,
            texts: &[&str],
        ) -> std::result::Result<Vec<Vec<f32>>, ContextError> {
            Ok(texts.iter().map(|t| Self::hash_to_embedding(t)).collect())
        }
        fn dimensions(&self) -> usize {
            384
        }
        fn model_id(&self) -> &str {
            "mock"
        }
    }

    async fn test_pool() -> sqlx::sqlite::SqlitePool {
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

    async fn make_service() -> ContextService {
        let pool = test_pool().await;
        let store = Arc::new(MemoryVectorStore::new(pool).await.unwrap());
        let embedder = Arc::new(MockEmbedder);
        let config = RagConfig {
            enabled: true,
            chunk_size: 100,
            chunk_overlap: 10,
            min_relevance_score: 0.0,
            max_results: 10,
            ..Default::default()
        };
        ContextService::new(embedder, store, config)
    }

    #[tokio::test]
    async fn store_context_long_doc_creates_multiple_chunks() {
        let svc = make_service().await;
        let words: Vec<String> = (0..500).map(|i| format!("word{}", i)).collect();
        let content = words.join(" ");

        let input = StoreContextInput {
            content,
            content_type: None,
            task_id: None,
            project_id: Some("p1".into()),
            title: None,
            source_metadata: serde_json::json!({}),
        };

        let stored = svc.store_context(input, None).await.unwrap();
        assert!(
            stored.len() > 1,
            "500-word doc with chunk_size=100 should produce multiple chunks, got {}",
            stored.len()
        );
    }

    #[tokio::test]
    async fn query_returns_results_with_relevance_score() {
        let svc = make_service().await;

        let input = StoreContextInput {
            content: "authentication security tokens".into(),
            content_type: None,
            task_id: None,
            project_id: None,
            title: None,
            source_metadata: serde_json::json!({}),
        };
        svc.store_context(input, None).await.unwrap();

        let query = ContextQuery {
            query: "authentication security tokens".into(),
            task_id: None,
            project_id: None,
            limit: 5,
        };
        let results = svc.query_context(query).await.unwrap();
        assert!(!results.is_empty());
        // Same text should get perfect score
        assert!(results[0].relevance_score > 0.99);
    }

    #[tokio::test]
    async fn get_task_context_uses_title_and_description() {
        let svc = make_service().await;

        let input = StoreContextInput {
            content: "implement auth middleware for the server".into(),
            content_type: None,
            task_id: None,
            project_id: Some("proj".into()),
            title: None,
            source_metadata: serde_json::json!({}),
        };
        svc.store_context(input, None).await.unwrap();

        let task = Task {
            id: TaskId(Ulid::new()),
            project_id: Some("proj".into()),
            title: "implement auth middleware for the server".into(),
            description: None,
            status: "queued".into(),
            specialization: None,
            priority: 0,
            blocked_by: vec![],
            metadata: serde_json::json!({}),
            claimed_by: None,
            created_by: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            is_blocked: false,
            blocking: vec![],
        };

        let results = svc.get_task_context(&task).await.unwrap();
        assert!(!results.is_empty());
    }

    #[tokio::test]
    async fn min_relevance_score_filters_results() {
        let pool = test_pool().await;
        let store = Arc::new(MemoryVectorStore::new(pool).await.unwrap());
        let embedder = Arc::new(MockEmbedder);
        let config = RagConfig {
            enabled: true,
            chunk_size: 512,
            chunk_overlap: 50,
            min_relevance_score: 0.99, // Very high threshold
            max_results: 10,
            ..Default::default()
        };
        let svc = ContextService::new(embedder, store, config);

        let input = StoreContextInput {
            content: "some stored content here".into(),
            content_type: None,
            task_id: None,
            project_id: None,
            title: None,
            source_metadata: serde_json::json!({}),
        };
        svc.store_context(input, None).await.unwrap();

        let query = ContextQuery {
            query: "completely different query text".into(),
            task_id: None,
            project_id: None,
            limit: 5,
        };
        let results = svc.query_context(query).await.unwrap();
        // With a very high threshold and different text, results should be filtered out
        assert!(
            results.is_empty(),
            "high min_relevance_score should filter low-quality results"
        );
    }

    #[tokio::test]
    async fn delete_by_project_removes_chunks() {
        let svc = make_service().await;

        let input = StoreContextInput {
            content: "project specific content".into(),
            content_type: None,
            task_id: None,
            project_id: Some("delete_me".into()),
            title: None,
            source_metadata: serde_json::json!({}),
        };
        svc.store_context(input, None).await.unwrap();

        let removed = svc
            .delete_by_source(None, Some("delete_me"))
            .await
            .unwrap();
        assert!(removed > 0);
    }
}
