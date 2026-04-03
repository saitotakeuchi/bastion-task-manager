use std::convert::Infallible;
use std::time::Duration;

use axum::extract::State;
use axum::response::sse::{Event, KeepAlive, Sse};
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;

use crate::state::AppState;

pub async fn events(
    State(state): State<AppState>,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
    let rx = state.event_bus.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|result| match result {
        Ok(event) => {
            let event_type = match &event {
                bastion_core::events::ServerEvent::TaskCreated { .. } => "task_created",
                bastion_core::events::ServerEvent::TaskUpdated { .. } => "task_updated",
                bastion_core::events::ServerEvent::TaskDeleted { .. } => "task_deleted",
                bastion_core::events::ServerEvent::TaskClaimed { .. } => "task_claimed",
                bastion_core::events::ServerEvent::TaskCompleted { .. } => "task_completed",
                bastion_core::events::ServerEvent::AgentRegistered { .. } => "agent_registered",
            };
            let data = serde_json::to_string(&event).unwrap_or_default();
            Some(Ok(Event::default().event(event_type).data(data)))
        }
        Err(tokio_stream::wrappers::errors::BroadcastStreamRecvError::Lagged(_)) => {
            // Client fell behind — tell them to refresh
            Some(Ok(Event::default().event("refresh").data("lagged")))
        }
    });

    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("ping"),
    )
}
