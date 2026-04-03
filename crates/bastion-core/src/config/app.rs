use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;

use super::status::{SpecializationEntry, StatusEntry};
use crate::error::{BastionError, Result};

#[derive(Debug, Clone, Deserialize)]
pub struct AppConfig {
    pub server: ServerConfig,
    pub database: DatabaseConfig,
    pub auth: AuthConfig,
    pub defaults: DefaultsConfig,
    #[serde(default)]
    pub specializations: HashMap<String, SpecializationEntry>,
    #[serde(default)]
    pub statuses: HashMap<String, StatusEntry>,
    #[serde(default)]
    pub rag: RagConfig,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub log_level: String,
    /// Allowed CORS origins. Empty list means no CORS (restrictive default).
    /// Set to ["*"] for development to allow all origins.
    #[serde(default)]
    pub cors_origins: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DatabaseConfig {
    pub path: String,
    pub max_connections: u32,
    pub journal_mode: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AuthConfig {
    pub require_auth: bool,
    pub registration_token: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DefaultsConfig {
    pub task_status: String,
    pub task_priority: i32,
    pub agent_role: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RagConfig {
    pub enabled: bool,
    pub embedding_model: String,
    pub chunk_size: usize,
    pub chunk_overlap: usize,
    pub max_results: usize,
    pub min_relevance_score: f64,
    pub auto_retrieve_on_claim: bool,
}

impl Default for RagConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            embedding_model: "all-MiniLM-L6-v2".into(),
            chunk_size: 512,
            chunk_overlap: 50,
            max_results: 10,
            min_relevance_score: 0.3,
            auto_retrieve_on_claim: true,
        }
    }
}

impl AppConfig {
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let content = std::fs::read_to_string(path.as_ref()).map_err(|e| {
            BastionError::Config(format!(
                "Failed to read config file '{}': {}",
                path.as_ref().display(),
                e
            ))
        })?;
        let config: AppConfig = toml::from_str(&content)
            .map_err(|e| BastionError::Config(format!("Failed to parse config: {}", e)))?;
        Ok(config)
    }
}
