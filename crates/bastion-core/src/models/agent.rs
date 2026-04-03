use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ulid::Ulid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AgentId(pub Ulid);

impl std::fmt::Display for AgentId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Admin,
    Agent,
    Viewer,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Agent {
    pub id: AgentId,
    pub name: String,
    #[serde(skip_serializing)]
    pub api_key_hash: String,
    pub role: Role,
    pub specializations: Vec<String>,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: Option<DateTime<Utc>>,
}

/// Returned once on creation. The api_key is never stored in plaintext.
#[derive(Debug, Serialize)]
pub struct AgentWithKey {
    pub agent: Agent,
    pub api_key: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateAgent {
    pub name: String,
    pub specializations: Option<Vec<String>>,
    pub role: Option<Role>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateAgent {
    pub name: Option<String>,
    pub specializations: Option<Vec<String>>,
    pub role: Option<Role>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_id_serde_round_trip() {
        let id = AgentId(Ulid::new());
        let json = serde_json::to_string(&id).unwrap();
        let parsed: AgentId = serde_json::from_str(&json).unwrap();
        assert_eq!(id, parsed);
    }

    #[test]
    fn role_serde_rename() {
        assert_eq!(serde_json::to_string(&Role::Admin).unwrap(), r#""admin""#);
        assert_eq!(serde_json::to_string(&Role::Agent).unwrap(), r#""agent""#);
        assert_eq!(
            serde_json::to_string(&Role::Viewer).unwrap(),
            r#""viewer""#
        );
        let parsed: Role = serde_json::from_str(r#""admin""#).unwrap();
        assert_eq!(parsed, Role::Admin);
    }

    #[test]
    fn agent_api_key_hash_skipped_in_serialization() {
        let agent = Agent {
            id: AgentId(Ulid::new()),
            name: "test-agent".into(),
            api_key_hash: "secret_hash".into(),
            role: Role::Agent,
            specializations: vec!["backend".into()],
            active: true,
            created_at: Utc::now(),
            last_seen_at: None,
        };
        let json = serde_json::to_string(&agent).unwrap();
        assert!(!json.contains("secret_hash"));
        assert!(!json.contains("api_key_hash"));
    }
}
