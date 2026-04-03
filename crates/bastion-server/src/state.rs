use std::sync::Arc;

use bastion_core::config::AppConfig;
use bastion_core::engine::ConfigStatusValidator;
use bastion_core::events::EventBus;
use bastion_core::store::sqlite::SqliteTaskStore;

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<SqliteTaskStore>,
    pub config: Arc<AppConfig>,
    pub event_bus: Arc<EventBus>,
    pub status_validator: Arc<ConfigStatusValidator>,
    #[cfg(feature = "rag")]
    pub context_service: Option<Arc<bastion_core::context::ContextService>>,
}
