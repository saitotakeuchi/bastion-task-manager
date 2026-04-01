use serde::Serialize;
use tokio::sync::broadcast;

use crate::models::{AgentId, TaskId};

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", content = "data")]
#[serde(rename_all = "snake_case")]
pub enum ServerEvent {
    TaskCreated { task_id: TaskId },
    TaskUpdated { task_id: TaskId },
    TaskDeleted { task_id: TaskId },
    TaskClaimed { task_id: TaskId, agent_id: AgentId },
    TaskCompleted { task_id: TaskId },
    AgentRegistered { agent_id: AgentId },
}

pub struct EventBus {
    sender: broadcast::Sender<ServerEvent>,
}

impl EventBus {
    pub fn new(capacity: usize) -> Self {
        let (sender, _) = broadcast::channel(capacity);
        Self { sender }
    }

    pub fn publish(&self, event: ServerEvent) {
        // Ignore the error — it just means there are no active subscribers
        let _ = self.sender.send(event);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ServerEvent> {
        self.sender.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ulid::Ulid;

    #[test]
    fn event_bus_new() {
        let _bus = EventBus::new(256);
    }

    #[test]
    fn publish_with_no_subscribers_does_not_panic() {
        let bus = EventBus::new(256);
        bus.publish(ServerEvent::TaskCreated {
            task_id: TaskId(Ulid::new()),
        });
    }

    #[tokio::test]
    async fn subscribe_receives_events_in_order() {
        let bus = EventBus::new(256);
        let mut rx = bus.subscribe();

        let id1 = TaskId(Ulid::new());
        let id2 = TaskId(Ulid::new());
        let agent_id = AgentId(Ulid::new());

        bus.publish(ServerEvent::TaskCreated { task_id: id1 });
        bus.publish(ServerEvent::TaskClaimed {
            task_id: id2,
            agent_id,
        });
        bus.publish(ServerEvent::TaskCompleted { task_id: id1 });

        let e1 = rx.recv().await.unwrap();
        assert!(matches!(e1, ServerEvent::TaskCreated { task_id } if task_id == id1));

        let e2 = rx.recv().await.unwrap();
        assert!(matches!(e2, ServerEvent::TaskClaimed { task_id, .. } if task_id == id2));

        let e3 = rx.recv().await.unwrap();
        assert!(matches!(e3, ServerEvent::TaskCompleted { task_id } if task_id == id1));
    }

    #[test]
    fn server_event_is_serializable() {
        let event = ServerEvent::TaskCreated {
            task_id: TaskId(Ulid::new()),
        };
        let json = serde_json::to_string(&event).unwrap();
        assert!(json.contains("task_created"));
    }

    #[test]
    fn server_event_is_clone_and_debug() {
        let event = ServerEvent::AgentRegistered {
            agent_id: AgentId(Ulid::new()),
        };
        let cloned = event.clone();
        let debug = format!("{:?}", cloned);
        assert!(debug.contains("AgentRegistered"));
    }
}
