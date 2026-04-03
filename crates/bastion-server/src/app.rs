use axum::http::{HeaderName, HeaderValue, Method};
use axum::middleware as axum_mw;
use axum::routing::{get, patch, post};
use axum::Router;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::request_id::{PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::trace::TraceLayer;

use crate::middleware::auth::auth_middleware;
use crate::middleware::request_id::UlidRequestId;
use crate::routes;
use crate::state::AppState;

use bastion_web::routes as web_routes;

pub fn build_router(state: AppState) -> Router {
    // CORS: restrictive by default, configurable via server.cors_origins.
    // Set cors_origins = ["*"] in config for development (allow all origins).
    // Leave empty or omit for production (denies all cross-origin requests).
    let cors = {
        let origins = &state.config.server.cors_origins;
        let origin_layer = if origins.iter().any(|o| o == "*") {
            AllowOrigin::any()
        } else if origins.is_empty() {
            AllowOrigin::list(std::iter::empty::<HeaderValue>())
        } else {
            AllowOrigin::list(
                origins
                    .iter()
                    .filter_map(|o| o.parse::<HeaderValue>().ok()),
            )
        };
        CorsLayer::new()
            .allow_origin(origin_layer)
            .allow_methods([
                Method::GET,
                Method::POST,
                Method::PATCH,
                Method::DELETE,
                Method::OPTIONS,
            ])
            .allow_headers([
                axum::http::header::CONTENT_TYPE,
                axum::http::header::AUTHORIZATION,
                HeaderName::from_static("x-api-key"),
                HeaderName::from_static("x-registration-token"),
                HeaderName::from_static("x-request-id"),
            ])
    };

    // Routes that require authentication
    let authenticated = Router::new()
        // Task CRUD
        .route(
            "/tasks",
            post(routes::tasks::create_task).get(routes::tasks::list_tasks),
        )
        .route(
            "/tasks/{id}",
            get(routes::tasks::get_task)
                .patch(routes::tasks::update_task)
                .delete(routes::tasks::delete_task),
        )
        .route("/tasks/{id}/claim", post(routes::tasks::claim_task))
        .route(
            "/tasks/{id}/metadata",
            patch(routes::tasks::merge_metadata),
        )
        // Config: statuses & specializations
        .route("/statuses", get(routes::config_routes::list_statuses))
        .route("/statuses/{key}", get(routes::config_routes::get_status))
        .route(
            "/specializations",
            get(routes::config_routes::list_specializations),
        )
        // Stats
        .route("/stats", get(routes::stats::get_stats))
        // Agent management (admin-only routes protected in handlers)
        .route("/agents", get(routes::agents::list_agents))
        .route(
            "/agents/{id}",
            get(routes::agents::get_agent)
                .patch(routes::agents::update_agent)
                .delete(routes::agents::delete_agent),
        )
        .route(
            "/agents/{id}/rotate-key",
            post(routes::agents::rotate_key),
        )
        // Projects
        .route("/projects", get(routes::projects::list_projects))
        .route(
            "/projects/{id}/plan",
            post(routes::projects::create_project_plan),
        )
        // Audit
        .route("/audit", get(routes::audit::list_audit))
        .route("/tasks/{id}/audit", get(routes::audit::task_audit))
        // Feedback
        .route(
            "/feedback",
            post(routes::feedback::create_feedback)
                .get(routes::feedback::list_feedback)
                .delete(routes::feedback::clear_feedback),
        )
        // SSE events — authenticated so event data isn't leaked publicly
        .route("/events", get(crate::sse::events));

    // Context / RAG endpoints (feature-gated)
    #[cfg(feature = "rag")]
    let authenticated = authenticated
        .route(
            "/context",
            post(routes::context::store_context),
        )
        .route(
            "/context/query",
            post(routes::context::query_context),
        )
        .route(
            "/context/{id}",
            get(routes::context::get_context)
                .delete(routes::context::delete_context),
        );

    let authenticated = authenticated
        .route_layer(axum_mw::from_fn_with_state(
            state.clone(),
            auth_middleware,
        ));

    // Routes that bypass auth
    let public = Router::new()
        .route("/health", get(routes::health::health))
        .route("/guide", get(routes::guide::guide))
        .route(
            "/agents/register",
            post(routes::agents::register_agent),
        );

    let api = Router::new().merge(public).merge(authenticated);

    // Web frontend routes — READ-ONLY dashboard, no auth required.
    // SECURITY: If exposed to the internet, deploy behind a reverse proxy with
    // authentication (e.g., OAuth2 proxy, basic auth). The web UI displays all
    // tasks, agents, audit logs, and configuration. API mutations still require
    // X-Api-Key authentication via the /api/v1 routes above.
    let web_state = web_routes::WebState {
        store: state.store.clone(),
        config: state.config.clone(),
        status_validator: state.status_validator.clone(),
    };

    let web = Router::new()
        .route("/", get(web_routes::dashboard))
        .route("/board", get(web_routes::board))
        .route("/tasks/{id}", get(web_routes::task_detail))
        .route("/agents", get(web_routes::agents))
        .route("/audit", get(web_routes::audit))
        .route("/config", get(web_routes::config))
        .with_state(web_state);

    let statics: Router<AppState> = Router::new()
        .nest("/static", bastion_web::static_handler())
        .with_state(());

    Router::new()
        .nest("/api/v1", api)
        .merge(web)
        .merge(statics)
        .layer(PropagateRequestIdLayer::x_request_id())
        .layer(SetRequestIdLayer::x_request_id(UlidRequestId))
        .layer(TraceLayer::new_for_http())
        .layer(cors)
        // Reject request bodies larger than 1 MB to prevent DoS via oversized payloads
        .layer(RequestBodyLimitLayer::new(1024 * 1024))
        .with_state(state)
}
