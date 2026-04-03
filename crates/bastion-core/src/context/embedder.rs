use async_trait::async_trait;

use super::ContextError;

/// Converts text to embedding vectors.
#[async_trait]
pub trait Embedder: Send + Sync {
    async fn embed(&self, text: &str) -> std::result::Result<Vec<f32>, ContextError>;
    async fn embed_batch(
        &self,
        texts: &[&str],
    ) -> std::result::Result<Vec<Vec<f32>>, ContextError>;
    fn dimensions(&self) -> usize;
    fn model_id(&self) -> &str;
}

#[cfg(feature = "rag")]
mod fastembed_impl {
    use super::*;
    use fastembed::{EmbeddingModel, InitOptions, TextEmbedding};
    use std::sync::Arc;
    use tokio::sync::Mutex;

    /// Wraps fastembed's TextEmbedding with the all-MiniLM-L6-v2 model.
    pub struct FastEmbedEmbedder {
        model: Arc<Mutex<TextEmbedding>>,
    }

    impl FastEmbedEmbedder {
        pub fn new() -> std::result::Result<Self, ContextError> {
            let model = TextEmbedding::try_new(
                InitOptions::new(EmbeddingModel::AllMiniLML6V2).with_show_download_progress(true),
            )
            .map_err(|e| ContextError::EmbeddingFailed(format!("Failed to init model: {}", e)))?;

            Ok(Self {
                model: Arc::new(Mutex::new(model)),
            })
        }
    }

    #[async_trait]
    impl Embedder for FastEmbedEmbedder {
        async fn embed(&self, text: &str) -> std::result::Result<Vec<f32>, ContextError> {
            let model = self.model.clone();
            let text = text.to_string();
            tokio::task::spawn_blocking(move || {
                let mut model = model.blocking_lock();
                let results = model
                    .embed(vec![text], None)
                    .map_err(|e| ContextError::EmbeddingFailed(e.to_string()))?;
                results
                    .into_iter()
                    .next()
                    .ok_or_else(|| ContextError::EmbeddingFailed("No embedding returned".into()))
            })
            .await
            .map_err(|e| ContextError::EmbeddingFailed(format!("spawn_blocking failed: {}", e)))?
        }

        async fn embed_batch(
            &self,
            texts: &[&str],
        ) -> std::result::Result<Vec<Vec<f32>>, ContextError> {
            let model = self.model.clone();
            let texts: Vec<String> = texts.iter().map(|s| s.to_string()).collect();
            tokio::task::spawn_blocking(move || {
                let mut model = model.blocking_lock();
                model
                    .embed(texts, None)
                    .map_err(|e| ContextError::EmbeddingFailed(e.to_string()))
            })
            .await
            .map_err(|e| ContextError::EmbeddingFailed(format!("spawn_blocking failed: {}", e)))?
        }

        fn dimensions(&self) -> usize {
            384
        }

        fn model_id(&self) -> &str {
            "all-MiniLM-L6-v2"
        }
    }
}

#[cfg(feature = "rag")]
pub use fastembed_impl::FastEmbedEmbedder;

#[cfg(test)]
#[cfg(feature = "rag")]
mod tests {
    use super::*;
    use crate::context::search::cosine_similarity;
    use std::sync::OnceLock;

    static EMBEDDER: OnceLock<FastEmbedEmbedder> = OnceLock::new();

    fn get_embedder() -> &'static FastEmbedEmbedder {
        EMBEDDER.get_or_init(|| FastEmbedEmbedder::new().expect("model should initialize"))
    }

    #[tokio::test]
    async fn fastembed_new_initializes() {
        let embedder = get_embedder();
        assert_eq!(embedder.dimensions(), 384);
        assert_eq!(embedder.model_id(), "all-MiniLM-L6-v2");
    }

    #[tokio::test]
    async fn embed_returns_384_dimensions() {
        let embedder = get_embedder();
        let result = embedder.embed("hello world").await.unwrap();
        assert_eq!(result.len(), 384);
    }

    #[tokio::test]
    async fn embed_batch_returns_correct_count() {
        let embedder = get_embedder();
        let results = embedder.embed_batch(&["a", "b"]).await.unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].len(), 384);
        assert_eq!(results[1].len(), 384);
    }

    #[tokio::test]
    async fn similar_texts_have_high_similarity() {
        let embedder = get_embedder();
        let a = embedder.embed("the cat sat on the mat").await.unwrap();
        let b = embedder.embed("a cat was sitting on a mat").await.unwrap();
        let sim = cosine_similarity(&a, &b);
        assert!(
            sim > 0.7,
            "similar texts should have cosine similarity > 0.7, got {}",
            sim
        );
    }

    #[tokio::test]
    async fn dissimilar_texts_have_low_similarity() {
        let embedder = get_embedder();
        let a = embedder.embed("quantum physics equations").await.unwrap();
        let b = embedder.embed("chocolate cake recipe baking").await.unwrap();
        let sim = cosine_similarity(&a, &b);
        assert!(
            sim < 0.5,
            "dissimilar texts should have cosine similarity < 0.5, got {}",
            sim
        );
    }
}
