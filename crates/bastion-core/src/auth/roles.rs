use crate::models::agent::Role;

impl Role {
    /// Check if this role has at least the given permission level.
    pub fn has_permission(&self, required: Role) -> bool {
        self.level() >= required.level()
    }

    fn level(&self) -> u8 {
        match self {
            Role::Viewer => 0,
            Role::Agent => 1,
            Role::Admin => 2,
        }
    }

    /// Admin can do anything.
    pub fn is_admin(&self) -> bool {
        matches!(self, Role::Admin)
    }

    /// Can this role mutate tasks (create, update, claim, delete)?
    pub fn can_mutate_tasks(&self) -> bool {
        matches!(self, Role::Admin | Role::Agent)
    }

    /// Can this role read tasks?
    pub fn can_read(&self) -> bool {
        true // all roles can read
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admin_has_all_permissions() {
        assert!(Role::Admin.has_permission(Role::Viewer));
        assert!(Role::Admin.has_permission(Role::Agent));
        assert!(Role::Admin.has_permission(Role::Admin));
    }

    #[test]
    fn agent_has_agent_and_viewer_permissions() {
        assert!(Role::Agent.has_permission(Role::Viewer));
        assert!(Role::Agent.has_permission(Role::Agent));
        assert!(!Role::Agent.has_permission(Role::Admin));
    }

    #[test]
    fn viewer_has_only_viewer_permission() {
        assert!(Role::Viewer.has_permission(Role::Viewer));
        assert!(!Role::Viewer.has_permission(Role::Agent));
        assert!(!Role::Viewer.has_permission(Role::Admin));
    }

    #[test]
    fn mutation_permissions() {
        assert!(Role::Admin.can_mutate_tasks());
        assert!(Role::Agent.can_mutate_tasks());
        assert!(!Role::Viewer.can_mutate_tasks());
    }
}
