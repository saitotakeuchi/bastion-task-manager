use async_trait::async_trait;
use ulid::Ulid;

use super::{ContextError, SearchFilter, SearchResult, StoredChunk};

/// Stores and searches embedding vectors.
#[async_trait]
pub trait VectorStore: Send + Sync {
    async fn insert(&self, chunk: StoredChunk) -> std::result::Result<(), ContextError>;
    async fn insert_batch(
        &self,
        chunks: Vec<StoredChunk>,
    ) -> std::result::Result<(), ContextError>;
    async fn search(
        &self,
        embedding: &[f32],
        filter: SearchFilter,
        top_k: usize,
    ) -> std::result::Result<Vec<SearchResult>, ContextError>;
    async fn delete_by_source(
        &self,
        task_id: Option<&str>,
        project_id: Option<&str>,
    ) -> std::result::Result<u64, ContextError>;
    async fn delete_by_id(&self, id: Ulid) -> std::result::Result<bool, ContextError>;
    async fn get_by_id(
        &self,
        id: Ulid,
    ) -> std::result::Result<Option<StoredChunk>, ContextError>;
    async fn count(&self) -> std::result::Result<u64, ContextError>;
}
