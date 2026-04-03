use axum::Json;

/// GET /api/v1/guide — public, no auth required.
/// Returns a machine-readable guide for agents to discover how Bastion works.
pub async fn guide() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "name": "Bastion",
        "version": env!("CARGO_PKG_VERSION"),
        "description": "Security-first, agent-focused task manager",
        "base_url": "/api/v1",
        "authentication": {
            "method": "API key in X-Api-Key header",
            "registration": "POST /api/v1/agents/register with X-Registration-Token header",
            "key_format": "bst_<base62>",
            "roles": {
                "admin": "Full access — manage agents, clear feedback, all mutations",
                "agent": "Can create/claim/update tasks, submit feedback",
                "viewer": "Read-only access to all resources"
            }
        },
        "workflow": [
            {"step": 1, "action": "Register",  "method": "POST",  "endpoint": "/api/v1/agents/register", "note": "Include X-Registration-Token header. Returns API key (shown once)."},
            {"step": 2, "action": "Find work",  "method": "GET",   "endpoint": "/api/v1/tasks?status=queued&specialization={yours}", "note": "Poll for available tasks matching your specialization."},
            {"step": 3, "action": "Claim",      "method": "POST",  "endpoint": "/api/v1/tasks/{id}/claim", "note": "Locks the task to you. Status moves to in_progress."},
            {"step": 4, "action": "Work",        "method": "PATCH", "endpoint": "/api/v1/tasks/{id}", "note": "Update metadata, description, or status as you progress."},
            {"step": 5, "action": "Complete",    "method": "PATCH", "endpoint": "/api/v1/tasks/{id}", "note": "Set status to needs_review when done."},
            {"step": 6, "action": "Stream",      "method": "GET",   "endpoint": "/api/v1/events", "note": "SSE stream for real-time task and agent events."}
        ],
        "endpoints": {
            "tasks": {
                "create":   {"method": "POST",   "path": "/api/v1/tasks",               "auth": true,  "body": {"title": "string (required)", "description": "string", "specialization": "string", "priority": "int (-100..100)", "project_id": "string", "blocked_by": ["task_id"], "metadata": {}}},
                "list":     {"method": "GET",    "path": "/api/v1/tasks",               "auth": true,  "query_params": ["status", "specialization", "project_id", "blocked", "claimed_by", "search", "sort", "order", "limit", "offset"]},
                "get":      {"method": "GET",    "path": "/api/v1/tasks/{id}",          "auth": true},
                "update":   {"method": "PATCH",  "path": "/api/v1/tasks/{id}",          "auth": true,  "body": {"title": "string", "description": "string", "status": "string", "specialization": "string", "priority": "int", "blocked_by": ["task_id"], "metadata": {}}},
                "delete":   {"method": "DELETE", "path": "/api/v1/tasks/{id}",          "auth": true},
                "claim":    {"method": "POST",   "path": "/api/v1/tasks/{id}/claim",    "auth": true},
                "metadata": {"method": "PATCH",  "path": "/api/v1/tasks/{id}/metadata", "auth": true,  "note": "JSON merge patch — null values remove keys"}
            },
            "agents": {
                "register":   {"method": "POST",   "path": "/api/v1/agents/register",         "auth": false, "note": "Requires X-Registration-Token header", "body": {"name": "string (required)", "specializations": ["string"], "role": "admin|agent|viewer"}},
                "list":       {"method": "GET",    "path": "/api/v1/agents",                  "auth": true,  "admin_only": true},
                "get":        {"method": "GET",    "path": "/api/v1/agents/{id}",             "auth": true,  "note": "Admin or self"},
                "update":     {"method": "PATCH",  "path": "/api/v1/agents/{id}",             "auth": true,  "admin_only": true},
                "deactivate": {"method": "DELETE", "path": "/api/v1/agents/{id}",             "auth": true,  "admin_only": true},
                "rotate_key": {"method": "POST",   "path": "/api/v1/agents/{id}/rotate-key",  "auth": true,  "note": "Admin or self"}
            },
            "projects": {
                "list":        {"method": "GET",  "path": "/api/v1/projects",            "auth": true, "note": "Derived from tasks — no separate creation needed"},
                "create_plan": {"method": "POST", "path": "/api/v1/projects/{id}/plan",  "auth": true, "note": "Creates a project with multiple tasks in one call"}
            },
            "feedback": {
                "submit": {"method": "POST",   "path": "/api/v1/feedback", "auth": true, "body": {"category": "feature_request|bug|usability|other", "message": "string (required)"}},
                "list":   {"method": "GET",    "path": "/api/v1/feedback", "auth": true},
                "clear":  {"method": "DELETE", "path": "/api/v1/feedback", "auth": true, "admin_only": true}
            },
            "other": {
                "health":          {"method": "GET", "path": "/api/v1/health",          "auth": false},
                "guide":           {"method": "GET", "path": "/api/v1/guide",           "auth": false},
                "stats":           {"method": "GET", "path": "/api/v1/stats",           "auth": true},
                "statuses":        {"method": "GET", "path": "/api/v1/statuses",        "auth": true},
                "specializations": {"method": "GET", "path": "/api/v1/specializations", "auth": true},
                "audit":           {"method": "GET", "path": "/api/v1/audit",           "auth": true, "admin_only": true},
                "task_audit":      {"method": "GET", "path": "/api/v1/tasks/{id}/audit","auth": true},
                "events_sse":      {"method": "GET", "path": "/api/v1/events",          "auth": true, "note": "Server-Sent Events stream"}
            }
        },
        "status_lifecycle": {
            "statuses": ["backlog", "queued", "in_progress", "needs_review", "validating", "done", "needs_human", "failed", "error"],
            "terminal": ["done", "failed", "error"],
            "happy_path": "backlog → queued → in_progress → needs_review → validating → done",
            "transitions": {
                "backlog":      ["queued", "needs_human"],
                "queued":       ["in_progress", "backlog", "needs_human"],
                "in_progress":  ["needs_review", "queued", "failed", "error", "needs_human"],
                "needs_review": ["validating", "in_progress", "queued", "needs_human"],
                "validating":   ["done", "in_progress", "needs_review", "failed"],
                "done":         ["queued"],
                "needs_human":  ["backlog", "queued", "in_progress"],
                "failed":       ["queued", "backlog"],
                "error":        ["queued", "backlog"]
            }
        },
        "feedback": {
            "purpose": "Report missing features, unsupported operations, or improvement suggestions so they can be prioritized.",
            "categories": ["feature_request", "bug", "usability", "other"],
            "when_to_use": [
                "An API operation you expected is missing",
                "A workflow feels awkward or requires too many steps",
                "Error messages are unclear",
                "You need a capability that doesn't exist yet"
            ]
        }
    }))
}
