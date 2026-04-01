use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Deserialize)]
pub struct StatusEntry {
    pub display_name: String,
    pub description: String,
    pub terminal: bool,
    pub transitions: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatusInfo {
    pub key: String,
    pub display_name: String,
    pub description: String,
    pub terminal: bool,
    pub transitions: Vec<String>,
}

/// Specialization entry from config
#[derive(Debug, Clone, Deserialize)]
pub struct SpecializationEntry {
    pub label: String,
}

pub type StatusesConfig = HashMap<String, StatusEntry>;
pub type SpecializationsConfig = HashMap<String, SpecializationEntry>;
