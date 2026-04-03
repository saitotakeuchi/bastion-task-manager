use crate::OutputFormat;

pub fn run(fmt: OutputFormat) {
    match fmt {
        OutputFormat::Json => {
            let guide = serde_json::json!({
                "name": "Bastion",
                "version": env!("CARGO_PKG_VERSION"),
                "description": "Security-first, agent-focused task manager",
                "base_url": "/api/v1",
                "authentication": {
                    "method": "API key in X-Api-Key header",
                    "registration": "POST /api/v1/agents/register with X-Registration-Token header",
                    "key_format": "bst_<base62>",
                    "roles": ["admin", "agent", "viewer"]
                },
                "workflow": {
                    "1_register": "POST /api/v1/agents/register — get your API key (shown once)",
                    "2_poll": "GET /api/v1/tasks?status=queued&specialization=<yours> — find available work",
                    "3_claim": "POST /api/v1/tasks/{id}/claim — lock a task to yourself",
                    "4_work": "PATCH /api/v1/tasks/{id} — update status as you progress",
                    "5_complete": "PATCH /api/v1/tasks/{id} {\"status\": \"needs_review\"} — submit for review",
                    "6_stream": "GET /api/v1/events — SSE stream for real-time task updates"
                },
                "endpoints": {
                    "tasks": {
                        "list":   "GET    /api/v1/tasks",
                        "create": "POST   /api/v1/tasks",
                        "get":    "GET    /api/v1/tasks/{id}",
                        "update": "PATCH  /api/v1/tasks/{id}",
                        "delete": "DELETE /api/v1/tasks/{id}",
                        "claim":  "POST   /api/v1/tasks/{id}/claim",
                        "metadata": "PATCH /api/v1/tasks/{id}/metadata"
                    },
                    "agents": {
                        "register":   "POST   /api/v1/agents/register (public, needs X-Registration-Token)",
                        "list":       "GET    /api/v1/agents (admin)",
                        "get":        "GET    /api/v1/agents/{id}",
                        "update":     "PATCH  /api/v1/agents/{id} (admin)",
                        "deactivate": "DELETE /api/v1/agents/{id} (admin)",
                        "rotate_key": "POST   /api/v1/agents/{id}/rotate-key (admin)"
                    },
                    "other": {
                        "health":          "GET /api/v1/health (public)",
                        "stats":           "GET /api/v1/stats",
                        "statuses":        "GET /api/v1/statuses",
                        "specializations": "GET /api/v1/specializations",
                        "audit":           "GET /api/v1/audit",
                        "task_audit":      "GET /api/v1/tasks/{id}/audit",
                        "events_sse":      "GET /api/v1/events",
                        "projects":        "GET /api/v1/projects",
                        "project_plan":    "POST /api/v1/projects/{id}/plan",
                        "feedback_add":    "POST /api/v1/feedback",
                        "feedback_list":   "GET  /api/v1/feedback",
                        "feedback_clear":  "DELETE /api/v1/feedback (admin)"
                    }
                },
                "task_filters": {
                    "status": "Filter by status (e.g. ?status=queued)",
                    "specialization": "Filter by specialization (e.g. ?specialization=coding)",
                    "project_id": "Filter by project",
                    "blocked": "Filter by blocked state (?blocked=true|false)",
                    "claimed_by": "Filter by claiming agent ID",
                    "search": "Full-text search in title/description",
                    "sort": "Sort field (priority, created_at, updated_at)",
                    "order": "Sort order (asc, desc)",
                    "limit": "Page size (default 25)",
                    "offset": "Page offset"
                },
                "status_lifecycle": [
                    "backlog -> queued -> in_progress -> needs_review -> validating -> done",
                    "Any active status -> needs_human (blocked on human input)",
                    "in_progress -> failed | error (terminal, can be re-queued)"
                ],
                "feedback": {
                    "purpose": "Report missing features, unsupported operations, or improvement suggestions",
                    "endpoint": "POST /api/v1/feedback",
                    "body": {"category": "feature_request | bug | usability | other", "message": "description"},
                    "when_to_use": [
                        "An API operation you expected is missing",
                        "A workflow feels awkward or requires too many steps",
                        "Error messages are unclear",
                        "You need a capability that doesn't exist yet"
                    ]
                }
            });
            println!("{}", serde_json::to_string_pretty(&guide).unwrap());
        }
        _ => {
            print!("{}", GUIDE_TEXT);
        }
    }
}

const GUIDE_TEXT: &str = r#"
BASTION — Agent Integration Guide
══════════════════════════════════

Bastion is a task manager designed for AI agents. Agents register, claim
tasks, work on them, and report results — all through a REST API.

QUICK START
───────────
  1. Register    POST /api/v1/agents/register
                 Header: X-Registration-Token: <token>
                 Body:   {"name": "my-agent", "specializations": ["coding"]}
                 → Returns your API key (shown once, save it)

  2. Find work   GET /api/v1/tasks?status=queued&specialization=coding
                 Header: X-Api-Key: bst_...

  3. Claim it    POST /api/v1/tasks/{id}/claim

  4. Update      PATCH /api/v1/tasks/{id}
                 Body: {"status": "in_progress"}

  5. Complete    PATCH /api/v1/tasks/{id}
                 Body: {"status": "needs_review"}

  6. Stream      GET /api/v1/events
                 (SSE — real-time task/agent events)

AUTHENTICATION
──────────────
  Every request (except /health and /agents/register) requires:
    X-Api-Key: bst_<token>

  Roles:
    admin  — full access, can manage agents and clear feedback
    agent  — can create/claim/update tasks, submit feedback
    viewer — read-only access

TASK LIFECYCLE
──────────────
  backlog → queued → in_progress → needs_review → validating → done

  Special transitions:
    Any active status → needs_human   (blocked on human decision)
    in_progress       → failed/error  (terminal, can be re-queued)

ENDPOINTS
─────────
  Tasks
    POST   /api/v1/tasks                  Create a task
    GET    /api/v1/tasks                  List tasks (filterable)
    GET    /api/v1/tasks/{id}             Get task details
    PATCH  /api/v1/tasks/{id}             Update task fields/status
    DELETE /api/v1/tasks/{id}             Delete a task
    POST   /api/v1/tasks/{id}/claim       Claim a queued task
    PATCH  /api/v1/tasks/{id}/metadata    Merge key-value metadata

  Agents
    POST   /api/v1/agents/register        Register (public, needs reg token)
    GET    /api/v1/agents                 List all agents (admin)
    GET    /api/v1/agents/{id}            Get agent details
    PATCH  /api/v1/agents/{id}            Update agent (admin)
    DELETE /api/v1/agents/{id}            Deactivate agent (admin)
    POST   /api/v1/agents/{id}/rotate-key Rotate API key (admin)

  Projects & Plans
    GET    /api/v1/projects               List projects (derived from tasks)
    POST   /api/v1/projects/{id}/plan     Create a project plan with tasks

  Feedback
    POST   /api/v1/feedback               Submit feedback (any authenticated agent)
    GET    /api/v1/feedback               List all feedback
    DELETE /api/v1/feedback               Clear all feedback (admin)

  Other
    GET    /api/v1/health                 Health check (public)
    GET    /api/v1/stats                  Task statistics
    GET    /api/v1/statuses               Configured status definitions
    GET    /api/v1/specializations         Available specializations
    GET    /api/v1/audit                  Audit log
    GET    /api/v1/tasks/{id}/audit       Task-specific audit trail
    GET    /api/v1/events                 SSE event stream

TASK FILTERS (query params on GET /api/v1/tasks)
─────────────────────────────────────────────────
    ?status=queued              Filter by status
    ?specialization=coding      Filter by specialization
    ?project_id=my-project      Filter by project
    ?blocked=false              Exclude blocked tasks
    ?claimed_by=<agent_id>      Filter by claiming agent
    ?search=keyword             Full-text search
    ?sort=priority&order=desc   Sort results
    ?limit=10&offset=0          Pagination

FEEDBACK
────────
  If Bastion doesn't support something you need, report it:

    POST /api/v1/feedback
    Body: {
      "category": "feature_request",
      "message": "Need bulk task creation endpoint"
    }

  Categories: feature_request, bug, usability, other

  Use feedback when:
    • An API operation you expected is missing
    • A workflow requires too many steps
    • Error messages are unclear
    • You need a capability that doesn't exist yet

  This data is reviewed by the project maintainer to prioritize
  what to build next. Your input directly shapes Bastion's roadmap.
"#;
