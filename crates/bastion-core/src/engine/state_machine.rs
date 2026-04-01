use std::collections::HashMap;

use crate::config::status::{StatusEntry, StatusInfo};

/// Status transition validation.
pub trait StatusValidator: Send + Sync {
    fn is_valid_transition(&self, from: &str, to: &str) -> bool;
    fn allowed_transitions(&self, from: &str) -> Vec<&str>;
    fn is_terminal(&self, status: &str) -> bool;
    fn all_statuses(&self) -> Vec<StatusInfo>;
    fn get_status(&self, name: &str) -> Option<StatusInfo>;
}

/// Validates status transitions using parsed config.
pub struct ConfigStatusValidator {
    statuses: HashMap<String, StatusEntry>,
}

impl ConfigStatusValidator {
    pub fn new(statuses: HashMap<String, StatusEntry>) -> Self {
        Self { statuses }
    }
}

impl StatusValidator for ConfigStatusValidator {
    fn is_valid_transition(&self, from: &str, to: &str) -> bool {
        self.statuses
            .get(from)
            .map(|entry| entry.transitions.iter().any(|t| t == to))
            .unwrap_or(false)
    }

    fn allowed_transitions(&self, from: &str) -> Vec<&str> {
        self.statuses
            .get(from)
            .map(|entry| entry.transitions.iter().map(|s| s.as_str()).collect())
            .unwrap_or_default()
    }

    fn is_terminal(&self, status: &str) -> bool {
        self.statuses
            .get(status)
            .map(|entry| entry.terminal)
            .unwrap_or(false)
    }

    fn all_statuses(&self) -> Vec<StatusInfo> {
        let mut statuses: Vec<StatusInfo> = self
            .statuses
            .iter()
            .map(|(key, entry)| StatusInfo {
                key: key.clone(),
                display_name: entry.display_name.clone(),
                description: entry.description.clone(),
                terminal: entry.terminal,
                transitions: entry.transitions.clone(),
            })
            .collect();
        statuses.sort_by(|a, b| a.key.cmp(&b.key));
        statuses
    }

    fn get_status(&self, name: &str) -> Option<StatusInfo> {
        self.statuses.get(name).map(|entry| StatusInfo {
            key: name.to_string(),
            display_name: entry.display_name.clone(),
            description: entry.description.clone(),
            terminal: entry.terminal,
            transitions: entry.transitions.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;

    fn load_test_validator() -> ConfigStatusValidator {
        let config =
            AppConfig::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../bastion.toml")).unwrap();
        ConfigStatusValidator::new(config.statuses)
    }

    #[test]
    fn valid_transition_backlog_to_queued() {
        let v = load_test_validator();
        assert!(v.is_valid_transition("backlog", "queued"));
    }

    #[test]
    fn valid_transition_queued_to_in_progress() {
        let v = load_test_validator();
        assert!(v.is_valid_transition("queued", "in_progress"));
    }

    #[test]
    fn invalid_transition_done_to_in_progress() {
        let v = load_test_validator();
        assert!(!v.is_valid_transition("done", "in_progress"));
    }

    #[test]
    fn done_can_go_to_queued() {
        let v = load_test_validator();
        assert!(v.is_valid_transition("done", "queued"));
    }

    #[test]
    fn terminal_statuses() {
        let v = load_test_validator();
        assert!(v.is_terminal("done"));
        assert!(v.is_terminal("failed"));
        assert!(v.is_terminal("error"));
        assert!(!v.is_terminal("queued"));
        assert!(!v.is_terminal("backlog"));
        assert!(!v.is_terminal("in_progress"));
    }

    #[test]
    fn unknown_status_is_not_terminal() {
        let v = load_test_validator();
        assert!(!v.is_terminal("nonexistent"));
    }

    #[test]
    fn unknown_status_transition_is_invalid() {
        let v = load_test_validator();
        assert!(!v.is_valid_transition("nonexistent", "queued"));
    }

    #[test]
    fn all_statuses_returns_nine() {
        let v = load_test_validator();
        let statuses = v.all_statuses();
        assert_eq!(statuses.len(), 9);
    }

    #[test]
    fn get_status_returns_correct_info() {
        let v = load_test_validator();
        let status = v.get_status("in_progress").unwrap();
        assert_eq!(status.display_name, "In Progress");
        assert!(!status.terminal);
        assert!(status.transitions.contains(&"needs_review".to_string()));
    }

    #[test]
    fn get_unknown_status_returns_none() {
        let v = load_test_validator();
        assert!(v.get_status("nonexistent").is_none());
    }

    #[test]
    fn allowed_transitions_for_in_progress() {
        let v = load_test_validator();
        let transitions = v.allowed_transitions("in_progress");
        assert!(transitions.contains(&"needs_review"));
        assert!(transitions.contains(&"queued"));
        assert!(transitions.contains(&"failed"));
        assert!(transitions.contains(&"error"));
        assert!(transitions.contains(&"needs_human"));
        assert!(!transitions.contains(&"done"));
    }
}
