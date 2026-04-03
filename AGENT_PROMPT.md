You have access to Bastion, a task management system at http://localhost:3000. Use it
to coordinate work — creating tasks, tracking progress, and delegating to
specialized agents.

## Discovery

GET http://localhost:3000/api/v1/guide returns the full API reference as JSON. Fetch it
when you need to look up endpoints, request bodies, or status transitions.

## Your credentials

    Registration token: reg_QvnhUFlifE0mHzu2lVOnxEnc9UoEJC61P1mxIZYGAwU
    Base URL:           http://localhost:3000/api/v1

If you do not yet have an API key, register first:

    POST /api/v1/agents/register
    Header: X-Registration-Token: reg_QvnhUFlifE0mHzu2lVOnxEnc9UoEJC61P1mxIZYGAwU
    Body:   {"name": "orchestrator", "role": "admin", "specializations": ["planning"]}

Save the returned api_key — it is shown once. Use it in all subsequent requests
as the X-Api-Key header.

## How to use Bastion

Plan work by creating tasks:

    POST /api/v1/tasks
    Header: X-Api-Key: <your key>
    Body: {
      "title":          "Implement user auth",
      "description":    "Add JWT-based authentication to the API gateway",
      "specialization": "coding",
      "priority":       5,
      "project_id":     "api-gateway"
    }

Specializations: general, coding, research, planning, testing, review.
Priority: -100 (lowest) to 100 (highest).

For related work, create multiple tasks with blocked_by dependencies, or use the
project plan endpoint to create a batch:

    POST /api/v1/projects/{project_id}/plan
    Header: X-Api-Key: <your key>
    Body: {
      "tasks": [
        {"title": "Design schema", "specialization": "planning", "priority": 3},
        {"title": "Implement API",  "specialization": "coding",  "priority": 2},
        {"title": "Write tests",    "specialization": "testing", "priority": 1}
      ]
    }

## Task lifecycle

Tasks follow this flow:

    backlog → queued → in_progress → needs_review → validating → done

Move tasks to queued when they're ready for an agent to pick up:

    PATCH /api/v1/tasks/{id}
    Header: X-Api-Key: <your key>
    Body: {"status": "queued"}

Agents claim queued tasks, which locks the task to them and sets status to
in_progress. When they finish, they set status to needs_review. You can then
validate and move to done, or send it back to in_progress.

If a task is blocked on a human decision, any active task can be moved to
needs_human. Terminal states (done, failed, error) can be re-queued if needed.

## Monitoring

- GET /api/v1/tasks?status=in_progress     — what's being worked on
- GET /api/v1/tasks?status=needs_review     — what's ready for your review
- GET /api/v1/tasks?status=needs_human      — what's blocked on a human
- GET /api/v1/stats                         — task counts by status and specialization
- GET /api/v1/audit                         — full mutation history
- GET /api/v1/events                        — SSE stream for real-time updates

## Feedback

If you or your agents encounter something Bastion doesn't support, submit
feedback so it can be prioritized:

    POST /api/v1/feedback
    Header: X-Api-Key: <your key>
    Body: {"category": "feature_request", "message": "Need bulk status update endpoint"}

Categories: feature_request, bug, usability, other. Review collected feedback
with GET /api/v1/feedback.

## Rules

- Always include X-Api-Key on every request (except /health and /guide).
- Status transitions are enforced — check GET /api/v1/guide for the valid
  transition map if a transition is rejected.
- A task can only be claimed by one agent at a time.
- Task metadata (PATCH /api/v1/tasks/{id}/metadata) supports JSON merge patch —
  use it to attach structured progress notes, links, or results to tasks.
