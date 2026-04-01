# Bastion Architecture

A security-first, agent-focused task manager built in Rust. CLI-first with a minimal web frontend, designed for AI agent orchestration at scale.

---

## Table of Contents

1. [System Overview](#1-system-overview)
2. [Crate & Module Structure](#2-crate--module-structure)
3. [Data Model](#3-data-model)
4. [API Design](#4-api-design)
5. [CLI Command Tree](#5-cli-command-tree)
6. [RAG Subsystem](#6-rag-subsystem)
7. [Security Model](#7-security-model)
8. [Tech Stack Decisions](#8-tech-stack-decisions)
9. [Build & Deploy](#9-build--deploy)
10. [Migration from Galaxy-Map](#10-migration-from-galaxy-map)

---

## 1. System Overview

```
                              +------------------+
                              |   AI Agents      |
                              | (Claude, etc.)   |
                              +--------+---------+
                                       |
                             CLI       |  REST API
                         +-------------+-------------+
                         |                           |
                +--------v---------+        +--------v---------+
                |   bastion-cli    |        |  bastion-server   |
                |  (clap CLI)      |        |   (Axum REST +    |
                |                  |        |    bastion-web)    |
                +--------+---------+        +--------+---------+
                         |                           |
                         |   Direct store access     |
                         +-------------+-------------+
                                       |
                              +--------v---------+
                              |   bastion-core    |
                              |                   |
                              |  - Domain models  |
                              |  - Task engine    |
                              |  - TaskStore trait |
                              |  - Auth           |
                              |  - Config         |
                              |  - Events         |
                              |  - RAG (optional) |
                              +--------+---------+
                                       |
                              +--------v---------+
                              |     SQLite        |
                              |   (WAL mode)      |
                              +-------------------+
```

**Key architectural choices:**

- **bastion-core** is the shared foundation. Every other crate depends on it.
- **bastion-cli** accesses the `TaskStore` directly — no HTTP roundtrip. This means it works offline and avoids double-hop latency.
- **bastion-server** hosts both the REST API and the web frontend (bastion-web templates embedded in the binary).
- All processes share the same SQLite database file. SQLite WAL mode allows concurrent readers with serialized writers — safe for multiple processes.
- The **EventBus** (tokio broadcast channel) enables SSE real-time updates from the web frontend.

---

## 2. Crate & Module Structure

### Workspace Layout

```
bastion-task-manager/
  Cargo.toml                        # Workspace root
  Cargo.lock
  bastion.toml                      # Runtime config (statuses, specializations, defaults)
  config/
    bastion.example.toml            # Example config
  migrations/
    001_initial.sql                 # SQLite schema
  crates/
    bastion-core/
      Cargo.toml
      src/
        lib.rs
        error.rs                    # BastionError enum (thiserror)
        events.rs                   # ServerEvent enum, EventBus
        models/
          mod.rs
          task.rs                   # Task, TaskId, CreateTask, UpdateTask, TaskFilter
          agent.rs                  # Agent, AgentId, CreateAgent, AgentWithKey, Role
          audit.rs                  # AuditEntry, AuditAction, ResourceType
          context.rs                # ContextChunk [feature = "rag"]
          project.rs                # ProjectPlan, PlanNode, ProjectSummary
        engine/
          mod.rs
          state_machine.rs          # StatusValidator trait + ConfigStatusValidator
          claims.rs                 # Atomic claim logic
          dependencies.rs           # Blocked-by resolution
          project_plans.rs          # Hierarchical plan creation
        store/
          mod.rs                    # TaskStore trait (central abstraction)
          sqlite.rs                 # SqliteTaskStore implementation
        config/
          mod.rs
          status.rs                 # StatusConfig, status deserialization
          app.rs                    # AppConfig, ServerConfig, DatabaseConfig, AuthConfig
        auth/
          mod.rs
          api_key.rs                # Key generation, hashing, verification
          roles.rs                  # Role enum, permission checks
        context/                    # [feature = "rag"]
          mod.rs                    # ContextService (orchestrator)
          embedder.rs               # Embedder trait + FastEmbedEmbedder
          store.rs                  # VectorStore trait
          memory_store.rs           # MemoryVectorStore (brute-force cosine sim)
          chunker.rs                # Text chunking logic
          search.rs                 # Cosine similarity, top-K retrieval
    bastion-server/
      Cargo.toml
      src/
        main.rs                     # Entry point (starts Axum server)
        app.rs                      # Router assembly
        state.rs                    # AppState (Arc<SqliteTaskStore>, Arc<AppConfig>, EventBus)
        middleware/
          mod.rs
          auth.rs                   # API key extraction, agent lookup, role guard
          audit.rs                  # Audit logging layer
          request_id.rs             # X-Request-Id generation
        routes/
          mod.rs
          tasks.rs                  # Task CRUD + claim + metadata merge
          agents.rs                 # Agent registration, management
          projects.rs               # Project list, plan creation
          stats.rs                  # Task statistics
          config_routes.rs          # Status/specialization endpoints
          health.rs                 # Health check
          context.rs                # RAG endpoints [feature = "rag"]
          audit.rs                  # Audit log endpoint
        extractors/
          mod.rs
          agent.rs                  # FromRequestParts for authenticated Agent
          pagination.rs             # Pagination query params
        response.rs                 # ApiResponse<T>, ApiError envelopes
        error.rs                    # BastionError -> HTTP response mapping
        sse.rs                      # SSE endpoint handler
    bastion-cli/
      Cargo.toml
      src/
        main.rs                     # clap entry point
        commands/
          mod.rs
          init.rs                   # Create DB, run migrations, generate admin key
          serve.rs                  # Start Axum server in-process
          task.rs                   # Task CRUD, claim, search, stats
          agent.rs                  # Agent register, list, rotate-key
          project.rs                # Project list, plan
          context.rs                # Context store, query, delete
          audit.rs                  # Audit log viewer
          config.rs                 # Config show/edit
          migrate.rs                # Galaxy-map import
          status.rs                 # Status list/info
        output.rs                   # Table/JSON/minimal formatters (tabled)
    bastion-web/
      Cargo.toml
      src/
        lib.rs
        routes.rs                   # Axum handlers returning HTML
        templates.rs                # Askama template structs
        sse.rs                      # SSE client-side integration helpers
      templates/
        base.html                   # Layout with nav, HTMX + SSE setup
        dashboard.html              # Task counts, active agents, recent activity
        board.html                  # Kanban columns by status
        task_detail.html            # Full task info, metadata, audit trail
        agents.html                 # Agent list with activity
        audit.html                  # Filterable audit log table
        project.html                # Dependency graph (Mermaid), task tree
        config.html                 # Read-only config viewer
        partials/
          task_card.html            # Card for kanban board
          agent_row.html            # Row in agent table
          audit_entry.html          # Row in audit log
      static/
        pico.min.css                # Classless CSS framework (~10KB)
        style.css                   # Custom overrides (~3KB)
        htmx.min.js                 # HTMX core (~14KB)
        htmx-sse.js                 # HTMX SSE extension (~3KB)
        sortable.min.js             # Drag-and-drop for kanban (~15KB)
        mermaid.min.js              # Dependency graph rendering (~150KB)
        app.js                      # Custom SSE handling (~2KB)
```

### Crate Dependency Graph

```
bastion-core  ←──────────────────────────────────────────┐
    │                                                     │
    ├──→ bastion-server  ──→ bastion-web                  │
    │                                                     │
    └──→ bastion-cli  ──→ bastion-server (in-process)     │
                                                          │
All crates ──→ bastion-core ─────────────────────────────┘
```

### External Dependencies

| Crate | Key Dependencies |
|---|---|
| bastion-core | sqlx (sqlite, json, chrono), serde, serde_json, ulid, chrono, toml, argon2, rand, thiserror, tracing, tokio |
| bastion-server | axum, tower, tower-http (cors, trace, request-id), tokio, tracing-subscriber, anyhow, bastion-core, bastion-web |
| bastion-cli | clap (derive), tabled, colored, tokio, anyhow, bastion-core, bastion-server |
| bastion-web | axum, askama, askama_axum, rust-embed, serde, bastion-core |

**Feature flags** (bastion-core):
```toml
[features]
default = []
rag = ["dep:fastembed", "dep:bytemuck"]
rag-api-embeddings = ["rag", "dep:reqwest"]
rag-lancedb = ["rag", "dep:lancedb"]
```

---

## 3. Data Model

### Entity Relationship

```
 Agent 1──* Task *──* Task (blocked_by)
   │         │
   │         ├── * AuditEntry
   │         │
   │         └── * ContextChunk (optional, RAG)
   │
   └── * AuditEntry

 Task *──1 Project (via project_id slug)
```

### SQL Schema

```sql
-- ============================================================
-- migrations/001_initial.sql
-- ============================================================

-- Tasks
CREATE TABLE IF NOT EXISTS tasks (
    id              TEXT PRIMARY KEY NOT NULL,
    project_id      TEXT,
    title           TEXT NOT NULL,
    description     TEXT,
    status          TEXT NOT NULL DEFAULT 'backlog',
    specialization  TEXT,
    priority        INTEGER NOT NULL DEFAULT 0,
    blocked_by      TEXT NOT NULL DEFAULT '[]',
    metadata        TEXT NOT NULL DEFAULT '{}',
    claimed_by      TEXT,
    created_by      TEXT,
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL
);

CREATE INDEX idx_tasks_status ON tasks(status);
CREATE INDEX idx_tasks_project_id ON tasks(project_id);
CREATE INDEX idx_tasks_specialization ON tasks(specialization);
CREATE INDEX idx_tasks_priority ON tasks(priority DESC);
CREATE INDEX idx_tasks_created_at ON tasks(created_at);
CREATE INDEX idx_tasks_claimed_by ON tasks(claimed_by);
CREATE INDEX idx_tasks_claimable ON tasks(status, claimed_by, specialization, priority DESC);

-- Agents
CREATE TABLE IF NOT EXISTS agents (
    id               TEXT PRIMARY KEY NOT NULL,
    name             TEXT NOT NULL,
    api_key_lookup   TEXT NOT NULL UNIQUE,
    api_key_hash     TEXT NOT NULL,
    role             TEXT NOT NULL DEFAULT 'agent',
    specializations  TEXT NOT NULL DEFAULT '[]',
    active           INTEGER NOT NULL DEFAULT 1,
    created_at       TEXT NOT NULL,
    last_seen_at     TEXT
);

CREATE UNIQUE INDEX idx_agents_lookup ON agents(api_key_lookup);
CREATE INDEX idx_agents_active ON agents(active);

-- Audit Log
CREATE TABLE IF NOT EXISTS audit_log (
    id             TEXT PRIMARY KEY NOT NULL,
    timestamp      TEXT NOT NULL,
    actor_id       TEXT,
    action         TEXT NOT NULL,
    resource_type  TEXT NOT NULL,
    resource_id    TEXT NOT NULL,
    old_value      TEXT,
    new_value      TEXT,
    ip_address     TEXT
);

CREATE INDEX idx_audit_timestamp ON audit_log(timestamp);
CREATE INDEX idx_audit_actor ON audit_log(actor_id);
CREATE INDEX idx_audit_resource ON audit_log(resource_type, resource_id);

-- Context Chunks (RAG — schema always exists, feature gates usage)
CREATE TABLE IF NOT EXISTS context_chunks (
    id            TEXT PRIMARY KEY NOT NULL,
    task_id       TEXT REFERENCES tasks(id) ON DELETE CASCADE,
    project_id    TEXT,
    content_type  TEXT NOT NULL,
    content       TEXT NOT NULL,
    embedding     BLOB,
    source_metadata TEXT NOT NULL DEFAULT '{}',
    created_by    TEXT,
    created_at    TEXT NOT NULL
);

CREATE INDEX idx_context_task ON context_chunks(task_id);
CREATE INDEX idx_context_project ON context_chunks(project_id);
```

**Design notes:**
- **ULID as TEXT**: SQLite has no native ULID type. ULIDs sort lexicographically by creation time, so `ORDER BY id` = `ORDER BY created_at`.
- **JSON arrays as TEXT**: `blocked_by` and `specializations` use SQLite's `json_each()` for queries.
- **No FK on blocked_by**: Validated at application layer because it's a JSON array. Deleting a task removes it from others' `blocked_by` via application logic.
- **ISO 8601 timestamps**: Sort correctly as TEXT, avoid epoch ambiguity.
- **Two-hash pattern on agents**: `api_key_lookup` (SHA-256, indexed) for fast lookup, `api_key_hash` (argon2id) for cryptographic verification.

### Rust Types

```rust
// === Task ===

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TaskId(pub Ulid);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Task {
    pub id: TaskId,
    pub project_id: Option<String>,
    pub title: String,
    pub description: Option<String>,
    pub status: String,
    pub specialization: Option<String>,
    pub priority: i32,
    pub blocked_by: Vec<TaskId>,
    pub metadata: serde_json::Value,
    pub claimed_by: Option<AgentId>,
    pub created_by: Option<AgentId>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    // Computed fields (not stored in DB)
    #[serde(skip_deserializing)]
    pub is_blocked: bool,
    #[serde(skip_deserializing)]
    pub blocking: Vec<TaskId>,
}

#[derive(Debug, Deserialize)]
pub struct CreateTask {
    pub id: Option<TaskId>,
    pub project_id: Option<String>,
    pub title: String,
    pub description: Option<String>,
    pub status: Option<String>,           // default: "backlog"
    pub specialization: Option<String>,
    pub priority: Option<i32>,            // default: 0
    pub blocked_by: Option<Vec<TaskId>>,
    pub metadata: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateTask {
    pub title: Option<String>,
    pub description: Option<String>,
    pub status: Option<String>,
    pub specialization: Option<String>,
    pub priority: Option<i32>,
    pub blocked_by: Option<Vec<TaskId>>,
    pub metadata: Option<serde_json::Value>,
    pub claimed_by: Option<Option<AgentId>>,  // Some(None) = unclaim
}

// === Agent ===

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AgentId(pub Ulid);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role { Admin, Agent, Viewer }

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
    pub api_key: String,  // "bst_<base62>"
}

// === Audit ===

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditAction {
    TaskCreated, TaskUpdated, TaskDeleted, TaskClaimed,
    TaskUnclaimed, StatusChanged, MetadataMerged,
    AgentCreated, AgentUpdated, AgentDeactivated,
    KeyRotated, ProjectPlanCreated,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEntry {
    pub id: Ulid,
    pub timestamp: DateTime<Utc>,
    pub actor_id: Option<AgentId>,
    pub action: AuditAction,
    pub resource_type: String,  // "task", "agent", "project"
    pub resource_id: String,
    pub old_value: Option<serde_json::Value>,
    pub new_value: Option<serde_json::Value>,
    pub ip_address: Option<String>,
}

// === Project ===

#[derive(Debug, Deserialize)]
pub struct ProjectPlan {
    pub project_id: String,
    pub tasks: Vec<PlanNode>,
}

#[derive(Debug, Deserialize)]
pub struct PlanNode {
    pub title: String,
    pub description: Option<String>,
    pub specialization: Option<String>,
    pub priority: Option<i32>,
    pub metadata: Option<serde_json::Value>,
    pub subtasks: Option<Vec<PlanNode>>,
}

// === Context (feature = "rag") ===

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextChunk {
    pub id: Ulid,
    pub task_id: Option<TaskId>,
    pub project_id: Option<String>,
    pub content_type: String,
    pub content: String,
    pub embedding: Vec<f32>,  // 384-dim for all-MiniLM-L6-v2
    pub created_by: Option<AgentId>,
    pub created_at: DateTime<Utc>,
}
```

### Core Traits

```rust
/// Central storage abstraction. Every consumer (server, CLI) goes through this.
#[async_trait]
pub trait TaskStore: Send + Sync + 'static {
    // Tasks
    async fn create_task(&self, input: CreateTask, created_by: Option<AgentId>) -> Result<Task>;
    async fn get_task(&self, id: TaskId) -> Result<Option<Task>>;
    async fn update_task(&self, id: TaskId, input: UpdateTask, actor: Option<AgentId>) -> Result<Task>;
    async fn delete_task(&self, id: TaskId) -> Result<()>;
    async fn list_tasks(&self, filter: TaskFilter) -> Result<Vec<Task>>;
    async fn search_tasks(&self, query: &str, limit: i64) -> Result<Vec<Task>>;
    async fn claim_task_by_id(&self, task_id: TaskId, agent_id: AgentId) -> Result<Task>;
    async fn claim_next_task(&self, agent_id: AgentId, specialization: Option<&str>) -> Result<Option<Task>>;
    async fn merge_metadata(&self, task_id: TaskId, patch: serde_json::Value) -> Result<Task>;
    async fn is_task_blocked(&self, task_id: TaskId) -> Result<bool>;

    // Projects
    async fn list_projects(&self) -> Result<Vec<ProjectSummary>>;
    async fn create_project_plan(&self, plan: ProjectPlan, created_by: Option<AgentId>) -> Result<Vec<Task>>;

    // Agents
    async fn create_agent(&self, input: CreateAgent) -> Result<AgentWithKey>;
    async fn get_agent(&self, id: AgentId) -> Result<Option<Agent>>;
    async fn get_agent_by_key_lookup(&self, lookup_hash: &str) -> Result<Option<Agent>>;
    async fn update_agent_last_seen(&self, id: AgentId) -> Result<()>;
    async fn list_agents(&self) -> Result<Vec<Agent>>;
    async fn deactivate_agent(&self, id: AgentId) -> Result<()>;
    async fn rotate_agent_key(&self, id: AgentId) -> Result<AgentWithKey>;

    // Audit
    async fn log_audit(&self, entry: AuditEntry) -> Result<()>;
    async fn list_audit(&self, filter: AuditFilter) -> Result<Vec<AuditEntry>>;

    // Stats
    async fn get_task_stats(&self, project_id: Option<&str>) -> Result<TaskStats>;
}

/// Status transition validation.
pub trait StatusValidator: Send + Sync {
    fn is_valid_transition(&self, from: &str, to: &str) -> bool;
    fn allowed_transitions(&self, from: &str) -> Vec<&str>;
    fn is_terminal(&self, status: &str) -> bool;
    fn all_statuses(&self) -> Vec<StatusInfo>;
    fn get_status(&self, name: &str) -> Option<StatusInfo>;
}
```

---

## 4. API Design

### Common Patterns

**Base URL**: `/api/v1`

**Authentication**: All endpoints except `GET /api/v1/health` require the `X-Api-Key` header.

**Response Envelopes**:

```json
// Success (single resource)
{ "data": { ... } }

// Success (collection)
{
  "data": [ ... ],
  "pagination": {
    "total": 142,
    "limit": 25,
    "offset": 0,
    "has_more": true
  }
}

// Error
{
  "error": {
    "code": "TASK_NOT_FOUND",
    "message": "Task with ID 'task_xyz' does not exist",
    "request_id": "req_7f3a9b2c"
  }
}
```

**Pagination**: Default `limit` = 25, max = 100. `offset` is 0-indexed. Every response includes `X-Request-Id`.

### Task Endpoints

#### `GET /api/v1/tasks` — List / Filter / Search

| Query Param | Type | Description |
|---|---|---|
| `status` | string | Filter by status (comma-separated for multiple) |
| `specialization` | string | Filter by specialization |
| `project_id` | string | Filter by project slug |
| `search` | string | Full-text search (title + description) |
| `blocked` | bool | `true` = only blocked, `false` = only unblocked |
| `claimed_by` | string | Filter by claiming agent ID |
| `sort` | string | `created_at`, `updated_at`, `priority`, `relevance` |
| `order` | string | `asc` or `desc` (default: `desc`) |
| `limit` | int | Page size |
| `offset` | int | Pagination offset |

**Response**: Paginated list of tasks. Each task includes computed fields:
- `is_blocked`: true if any `blocked_by` task is non-terminal
- `blocking`: list of task IDs whose `blocked_by` includes this task

#### `POST /api/v1/tasks` — Create Task

```json
{
  "title": "Implement auth middleware",          // required
  "description": "Add X-Api-Key validation...",  // optional
  "status": "queued",                            // optional, default: "backlog"
  "specialization": "backend",                   // optional
  "priority": 3,                                 // optional, default: 0
  "project_id": "bastion-v1",                    // optional
  "blocked_by": ["01ABC..."],                    // optional
  "metadata": { "complexity": "medium" },        // optional, default: {}
  "id": "01CUSTOM..."                            // optional, auto-generated if absent
}
```

**Response** (201): Created task object. 409 if `id` already exists. 422 if `blocked_by` references non-existent tasks.

#### `GET /api/v1/tasks/:id` — Get Task

**Response** (200): Full task object with computed fields.

#### `PATCH /api/v1/tasks/:id` — Update Task (Partial)

Only provided fields are changed. Status transitions validated against config. Setting `blocked_by` replaces the entire list.

**Response** (200): Updated task. 422 for invalid status transitions.

#### `DELETE /api/v1/tasks/:id` — Delete Task

Requires Admin role or ownership. Cascade: removes this task's ID from all other tasks' `blocked_by` lists.

**Response** (200): `{ "data": { "id": "...", "deleted": true } }`

#### `POST /api/v1/tasks/:id/claim` — Claim Task

```json
{ "claimed_by": "01AGENT..." }
```

Atomic operation. Task must be `queued`, unclaimed, and unblocked. Moves to `in_progress`.

**Response** (200): Updated task. 409 if unavailable.

#### `PATCH /api/v1/tasks/:id/metadata` — Merge Metadata

```json
{
  "estimated_hours": 8,     // upsert
  "complexity": null,        // removes key
  "new_key": "new_value"    // adds key
}
```

Other existing keys are preserved.

**Response** (200): Updated task with merged metadata.

#### `GET /api/v1/tasks/:id/audit` — Task Audit Trail

**Response** (200): Paginated list of audit entries for this task.

### Project Endpoints

#### `GET /api/v1/projects` — List Projects

**Response**:
```json
{
  "data": [
    {
      "project_id": "bastion-v1",
      "task_count": 42,
      "tasks_by_status": { "queued": 10, "in_progress": 8, "done": 20 }
    }
  ]
}
```

#### `POST /api/v1/projects/:id/plan` — Create Project Plan

Creates a hierarchical task tree. Dependencies auto-wired: children blocked by parent, siblings parallel. Priority auto-assigned by depth.

```json
{
  "title": "Implement Auth System",
  "tasks": [
    {
      "title": "Research auth patterns",
      "specialization": "research",
      "subtasks": [
        { "title": "Implement key generation", "specialization": "backend" },
        {
          "title": "Implement auth middleware",
          "specialization": "backend",
          "subtasks": [
            { "title": "Write auth tests", "specialization": "testing" }
          ]
        }
      ]
    }
  ]
}
```

**Response** (201): All created tasks with IDs, depths, and dependency info.

### Agent Endpoints

| Method | Path | Auth | Description |
|---|---|---|---|
| `POST` | `/api/v1/agents/register` | Registration token | Register agent, returns API key **once** |
| `GET` | `/api/v1/agents` | Admin | List all agents |
| `GET` | `/api/v1/agents/:id` | Admin or self | Get agent details |
| `PATCH` | `/api/v1/agents/:id` | Admin | Update agent (name, specializations, role) |
| `DELETE` | `/api/v1/agents/:id` | Admin | Deactivate (soft delete) |
| `POST` | `/api/v1/agents/:id/rotate-key` | Admin or self | Rotate API key, returns new key **once** |

**Registration** requires `X-Registration-Token` header (token set in server config).

**Registration response** (201):
```json
{
  "data": {
    "id": "01AGENT...",
    "name": "code-reviewer",
    "role": "agent",
    "specializations": ["backend", "review"],
    "api_key": "bst_7K9mN2xP..."
  }
}
```

The `api_key` is never returned again.

### Status & Config Endpoints

| Method | Path | Description |
|---|---|---|
| `GET` | `/api/v1/statuses` | List all statuses with transitions |
| `GET` | `/api/v1/statuses/:key` | Get status details |
| `GET` | `/api/v1/specializations` | List all specializations |

### Stats

`GET /api/v1/stats?project_id=...` returns:
```json
{
  "data": {
    "total": 142,
    "by_status": { "queued": 30, "in_progress": 25, "done": 70 },
    "by_specialization": { "backend": 50, "frontend": 40 }
  }
}
```

### Context / RAG Endpoints (feature-gated)

| Method | Path | Description |
|---|---|---|
| `POST` | `/api/v1/context` | Store context (text, optional task_id/project_id) |
| `POST` | `/api/v1/context/query` | Semantic search (query, optional scope filters) |
| `GET` | `/api/v1/context/:id` | Get context entry |
| `DELETE` | `/api/v1/context/:id` | Delete context entry |

**Query request**:
```json
{
  "query": "How should authentication be implemented?",
  "task_id": "01TASK...",     // optional scope
  "project_id": "bastion-v1", // optional scope
  "limit": 5                   // default: 5, max: 20
}
```

**Query response** includes `relevance_score` (0.0–1.0) per result.

### System Endpoints

| Method | Path | Auth | Description |
|---|---|---|---|
| `GET` | `/api/v1/health` | None | Health check + version |
| `GET` | `/api/v1/audit` | Admin | Global audit log (filterable) |
| `GET` | `/api/v1/events` | Any | SSE stream (task/agent events) |

### HTTP Status Codes

| Code | Usage |
|---|---|
| 200 | Successful GET, PATCH, DELETE, POST (claim, query) |
| 201 | Resource created |
| 400 | Malformed request body |
| 401 | Missing or invalid API key |
| 403 | Insufficient permissions |
| 404 | Resource not found |
| 409 | Conflict (claim race, duplicate ID) |
| 422 | Validation error (invalid status transition, bad blocked_by) |
| 500 | Internal server error |

### Error Codes

`TASK_NOT_FOUND`, `AGENT_NOT_FOUND`, `TASK_UNAVAILABLE`, `DUPLICATE_ID`, `INVALID_STATUS_TRANSITION`, `INVALID_BLOCKED_BY`, `VALIDATION_ERROR`, `UNAUTHORIZED`, `FORBIDDEN`, `INTERNAL_ERROR`

---

## 5. CLI Command Tree

```
bastion [GLOBAL OPTIONS] <COMMAND>

Global Options:
  --server <url>       Server URL (default: http://localhost:3000, env: BASTION_SERVER_URL)
  --api-key <key>      API key (env: BASTION_API_KEY)
  --config <path>      Config file (default: ~/.config/bastion/config.toml, env: BASTION_CONFIG)
  --format <fmt>       Output: table, json, minimal (auto-detects: table for TTY, json for piped)
  --verbose            Verbose output
  --quiet              Suppress non-essential output
```

### Commands

```
bastion init [--db-path PATH] [--config-path PATH]
    Create config directory, generate registration token, initialize database.

bastion server start [--host HOST] [--port PORT] [--config PATH]
    Start the REST API + web frontend server.

bastion server status
    Check server health.

bastion task list [--status S] [--specialization S] [--project P] [--blocked] [--sort FIELD] [--limit N] [--offset N]
bastion task create --title TITLE [--desc TEXT] [--status S] [--spec S] [--priority N] [--blocked-by ID,...] [--project P] [--metadata KEY=VAL]
bastion task get <ID>
bastion task update <ID> [--title T] [--desc T] [--status S] [--spec S] [--priority N]
bastion task delete <ID> [--force]
bastion task claim [<ID>] [--specialization S]
bastion task search <QUERY> [--project P] [--limit N]
bastion task stats [--project P]

bastion project list
bastion project plan <PROJECT_ID> --file plan.toml

bastion agent register --name NAME [--specializations S,S] [--role ROLE]
bastion agent list
bastion agent info <ID>
bastion agent rotate-key <ID>

bastion context store [--content TEXT | --file PATH] [--task ID] [--project P] [--type TYPE] [--title T]
bastion context query <QUERY> [--task ID] [--project P] [--limit N]
bastion context delete <ID>

bastion audit log [--actor ID] [--action A] [--resource TYPE] [--since DATETIME] [--limit N]

bastion status list
bastion status info <KEY>

bastion config show
bastion config edit

bastion migrate-from-galaxy-map --db-path <PATH>
```

### Examples

```bash
# Initialize and start
$ bastion init
Created config at ~/.config/bastion/config.toml
Generated registration token: reg_abc123...
Initialized database at ~/.local/share/bastion/bastion.db

$ bastion server start --port 8080
Bastion server listening on 127.0.0.1:8080

# Register an agent
$ bastion agent register --name code-reviewer --specializations backend,review
Registered agent: 01JR5K9MN2...
API Key: bst_7K9mN2xPqR5vW8jL4cF6hB3nT1yA0sD9eG7iU2oM
WARNING: Save this key now. It will not be shown again.

# Task operations
$ bastion task create --title "Add rate limiting" --spec backend --priority 3 --project bastion-v1
Created 01JR5KABC1: Add rate limiting

$ bastion task list --status queued --project bastion-v1
ID              TITLE                        STATUS   PRI  SPEC      BLOCKED
01JR5KABC1      Add rate limiting            queued   3    backend   No
01JR5K9DEF      Implement auth middleware    queued   5    backend   Yes

$ bastion task claim 01JR5KABC1
Claimed 01JR5KABC1: Add rate limiting (now in_progress)

$ bastion task search "authentication" --project bastion-v1
01JR5K9DEF  [0.95]  Implement auth middleware    queued
01JR5KXYZ7  [0.72]  Write auth tests             queued

# Project plan
$ bastion project plan bastion-v1 --file plan.toml
Created project plan for bastion-v1:
  01JR5M0001  [P10]  Research auth patterns          (research)
  01JR5M0002  [P9]   Implement key generation        (backend)   blocked_by: 01JR5M0001
  01JR5M0003  [P9]   Implement auth middleware       (backend)   blocked_by: 01JR5M0001
  01JR5M0004  [P8]   Write auth integration tests    (testing)   blocked_by: 01JR5M0003
4 tasks created.

# Context / RAG
$ bastion context store --file design-notes.md --project bastion-v1 --title "Auth design notes"
Stored ctx_01JR5N: Auth design notes (2.4 KB, 5 chunks)

$ bastion context query "how should we handle API key rotation" --project bastion-v1
ctx_01JR5N  [0.92]  Auth design notes             text/markdown
ctx_01JR5P  [0.78]  Security requirements doc     text/plain

```

---

## 6. RAG Subsystem

The RAG (Retrieval-Augmented Generation) module is entirely optional, gated behind the `rag` Cargo feature flag. When disabled, context endpoints return 404 with a clear message.

### Pipeline

```
Ingest          Chunk             Embed              Store
(raw text) ---> (512-token  ---> (all-MiniLM-L6-v2  ---> (SQLite + in-memory
                 segments)        384-dim vectors)          Vec<f32>)

Query           Embed              Search              Return
(question) ---> (same model) ---> (cosine similarity) ---> (top-K ranked
                                                            chunks)
```

### Trait Abstractions

```rust
/// Converts text to embedding vectors.
#[async_trait]
pub trait Embedder: Send + Sync {
    async fn embed(&self, text: &str) -> Result<Vec<f32>, ContextError>;
    async fn embed_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, ContextError>;
    fn dimensions(&self) -> usize;
    fn model_id(&self) -> &str;
}

/// Stores and searches embedding vectors.
#[async_trait]
pub trait VectorStore: Send + Sync {
    async fn insert(&self, chunk: StoredChunk) -> Result<()>;
    async fn insert_batch(&self, chunks: Vec<StoredChunk>) -> Result<()>;
    async fn search(&self, embedding: &[f32], filter: SearchFilter, top_k: usize) -> Result<Vec<SearchResult>>;
    async fn delete_by_source(&self, task_id: Option<&str>, project_id: Option<&str>) -> Result<u64>;
    async fn count(&self) -> Result<u64>;
}
```

### Implementations

**Embedder:**
- `FastEmbedEmbedder` (default) — wraps `fastembed::TextEmbedding` with `all-MiniLM-L6-v2`. Runs ONNX inference locally via `tokio::task::spawn_blocking`. Model (~90MB) cached to `~/.cache/fastembed/`. Zero network dependency.
- `ApiEmbedder` (feature `rag-api-embeddings`) — OpenAI-compatible `/v1/embeddings` endpoint. Works with OpenAI, Voyage, or self-hosted models.

**VectorStore:**
- `MemoryVectorStore` (default) — `Arc<RwLock<Vec<StoredChunk>>>`. Loaded from SQLite on startup, persisted on writes. Brute-force cosine similarity. Practical for <50K chunks (~10ms search at 50K chunks, 384 dimensions).
- `LanceDbStore` (feature `rag-lancedb`) — Embedded columnar vector DB. Rust-native, proper ANN indexing. For >50K chunks.

### Chunking Strategy

Split on paragraph boundaries (`\n\n`) first, then sentence boundaries (`. ` + uppercase), then word boundaries. 512 tokens max per chunk, 50-token overlap. Token counting uses whitespace-split heuristic (embedding models handle their own tokenization).

```rust
pub struct ChunkConfig {
    pub max_tokens: usize,       // default: 512
    pub overlap_tokens: usize,   // default: 50
    pub min_chunk_size: usize,   // default: 64
}

pub fn chunk_text(text: &str, config: &ChunkConfig) -> Vec<Chunk>;
```

### High-Level Service

```rust
pub struct ContextService {
    embedder: Arc<dyn Embedder>,
    store: Arc<dyn VectorStore>,
    config: RagConfig,
}

impl ContextService {
    /// Ingest raw text: chunk -> embed -> store.
    pub async fn store_context(&self, input: StoreContextInput) -> Result<Vec<String>>;

    /// Semantic search against stored context.
    pub async fn query_context(&self, query: ContextQuery) -> Result<Vec<SearchResult>>;

    /// Auto-retrieve context for a task (title + description as query).
    pub async fn get_task_context(&self, task: &Task) -> Result<Vec<SearchResult>>;
}
```

### Task Lifecycle Integration

- **On claim** (if `rag.auto_retrieve_on_claim = true`): query context using task title+description, include top-K results in claim response.
- **On completion**: if the request includes `work_notes`, auto-store as context.
- **REST endpoints**: `store_context`, `query_context`, `get_task_context` (combines direct + project + semantic results).

### Configuration

```toml
[rag]
enabled = false
embedding_model = "all-MiniLM-L6-v2"
chunk_size = 512
chunk_overlap = 50
max_results = 10
min_relevance_score = 0.3
auto_retrieve_on_claim = true
```

---

## 7. Security Model

### API Key Format

Keys are generated as `bst_` + 32 bytes of cryptographically random data encoded as base62.

Example: `bst_7K9mN2xPqR5vW8jL4cF6hB3nT1yA0sD9eG7iU2oM`

The plaintext key is shown to the user **once** on creation. Only hashes are stored.

### Two-Hash Authentication Pattern

To avoid O(N) argon2 verifications on every request, Bastion stores two hashes per agent:

1. **`api_key_lookup`**: SHA-256(key) — hex-encoded, indexed. Used for O(1) database lookup.
2. **`api_key_hash`**: argon2id(key) — cryptographic verification after lookup.

### Authentication Flow

```
Request arrives
    │
    ▼
[1] Extract X-Api-Key header
    │
    ├── Missing? ──→ 401 Unauthorized
    │
    ▼
[2] SHA-256(key) ──→ indexed lookup in agents table
    │
    ├── Not found? ──→ 401 Unauthorized
    │
    ▼
[3] argon2id_verify(key, stored_hash)
    │
    ├── Mismatch? ──→ 401 Unauthorized
    │
    ▼
[4] Check agent.active == true
    │
    ├── Inactive? ──→ 403 Forbidden
    │
    ▼
[5] Insert Agent into Axum request extensions
    Update last_seen_at (fire-and-forget)
    │
    ▼
[6] Per-route role guard checks
```

### Role-Based Access Control

| Endpoint Category | Viewer | Agent | Admin |
|---|---|---|---|
| Read tasks/projects/statuses/stats | Yes | Yes | Yes |
| Create/update tasks | No | Yes | Yes |
| Claim tasks | No | Yes (specialization-enforced) | Yes |
| Delete tasks | No | Own only | Yes |
| Register agents | Via token | Via token | Via token |
| Manage agents | Self only | Self only | Yes |
| View audit log | No | No | Yes |
| Context CRUD | No | Yes | Yes |

### Specialization Enforcement

When an agent with `Role::Agent` claims a task:
- If the task has a `specialization`, the agent's `specializations` list must contain it.
- If the agent's `specializations` is empty, they're a generalist and can claim any task.
- Admins bypass specialization checks.

### Agent Registration

Registration uses a one-time **registration token** (generated by `bastion init`, stored in config). New agents send this token via `X-Registration-Token` header on `POST /api/v1/agents/register`. This prevents unauthorized agent creation while allowing self-registration.

### Audit Trail

Every mutation is logged inside the same database transaction as the change itself. This guarantees consistency — if the transaction rolls back, the audit entry rolls back too.

Each audit entry records:
- **Who**: agent ID (or system)
- **What**: action enum (task.created, task.claimed, etc.)
- **When**: timestamp
- **Before/After**: JSON snapshots of changed fields
- **Where**: IP address (from request)

The audit log is append-only and queryable via the admin API and CLI.

### Key Rotation

`POST /api/v1/agents/:id/rotate-key` generates a new key, replaces both hashes, and immediately invalidates the old key. The new plaintext key is returned once. An audit entry is recorded.

---

## 8. Tech Stack Decisions

### Core

| Component | Choice | Rationale |
|---|---|---|
| **Language** | Rust | Performance, memory safety, single-binary deployment. Non-negotiable per requirements. |
| **Async Runtime** | tokio | Industry standard. Required by Axum, sqlx. |
| **Error Handling** | thiserror (core) + anyhow (apps) | thiserror gives typed, matchable errors in the library crate. anyhow gives ergonomic `?` propagation in binaries. |
| **Logging** | tracing + tracing-subscriber | Structured, async-aware, span-based. Tower integration for request tracing. |
| **Serialization** | serde + serde_json | Universal Rust standard. Used everywhere. |

### Web

| Component | Choice | Rationale |
|---|---|---|
| **Web Framework** | Axum 0.8 | Tower ecosystem integration (middleware, CORS, tracing, request IDs). Type-safe extractors via Rust's type system rather than macros. Maintained by the Tokio team. De facto standard for new Rust web services. Chose over Actix-web because Axum's Tower layer model is more composable and its community momentum is stronger. |
| **Frontend** | HTMX + askama + Pico CSS | No npm, no Node, no build step. Askama compiles Jinja2-style templates to Rust code at build time (zero runtime cost). Pico CSS is a classless framework (~10KB) — semantic HTML gets styled automatically. HTMX handles dynamic updates without a JS framework. Everything embeds into the binary. |
| **Static Assets** | rust-embed | Embeds files into the binary. Content-type detection. In debug mode, serves from disk for hot-reload. |
| **Real-time** | SSE via tokio::sync::broadcast | Simpler than WebSocket (unidirectional, server→client). Native HTMX SSE extension support. Broadcast channel is built into Tokio — zero extra dependencies, natural fan-out to multiple subscribers. |

### Data

| Component | Choice | Rationale |
|---|---|---|
| **Database** | SQLite via sqlx 0.8 | Single-binary deployment (no external DB process). WAL mode enables concurrent reads + serialized writes. Compile-time checked queries. Embedded migrations. Handles thousands of concurrent agents on a single node. If scale demands it, the `TaskStore` trait abstracts over the backend — a PostgreSQL implementation can be added later without changing any consumer code. |
| **IDs** | ULID (ulid crate) | Lexicographically sortable by creation time. `ORDER BY id` = `ORDER BY created_at`. Better B-tree locality than random UUIDv4. Timestamp-embedded for free. |
| **Config Format** | TOML | Rust ecosystem standard (Cargo.toml, rustfmt.toml). No implicit type coercion (YAML's "Norway problem"). Clearer syntax for nested structures. |

### Auth

| Component | Choice | Rationale |
|---|---|---|
| **Key Hashing** | argon2 (argon2id) | OWASP recommended. Memory-hard, resistant to GPU/ASIC attacks. The two-hash pattern (SHA-256 lookup + argon2 verify) keeps per-request cost O(1). |
| **Key Format** | `bst_` + 32 bytes base62 | Prefix makes keys identifiable in logs/config. Base62 is URL-safe and human-readable. 32 bytes = 256 bits of entropy. |

### CLI

| Component | Choice | Rationale |
|---|---|---|
| **CLI Framework** | clap 4 (derive) | Best Rust CLI framework. Derive macros for zero-boilerplate subcommands. Shell completions. Colored help. |
| **Table Output** | tabled | Pretty terminal tables. Supports custom formatting, column alignment, color. |

### RAG (Optional)

| Component | Choice | Rationale |
|---|---|---|
| **Embeddings** | fastembed 5.13 | Local ONNX inference. all-MiniLM-L6-v2 model (384 dims). Offline-first — no API dependency. ~90MB model cached locally. Actively maintained. |
| **Vector Search** | In-memory cosine similarity (MVP) | Zero dependencies. <10ms for 50K chunks. Persisted to SQLite. Upgrade path to LanceDB (embedded, Rust-native) via the `VectorStore` trait for >50K chunks. |

---

## 9. Build & Deploy

### Single Binary

```bash
# Without RAG
cargo build --release

# With RAG (local embeddings)
cargo build --release --features rag

# With RAG + LanceDB vector store
cargo build --release --features rag,rag-lancedb
```

The release binary includes:
- REST API server + web frontend (embedded static assets via rust-embed, compiled templates via askama)
- CLI commands
- Database migrations (embedded via `sqlx::migrate!()`)

**Estimated binary sizes:**
| Variant | Size |
|---|---|
| Without RAG | ~9 MB |
| With RAG | ~24 MB |

The ~90MB embedding model is **not** embedded — it downloads to `~/.cache/fastembed/` on first use.

### Docker

```dockerfile
# Stage 1: Build
FROM rust:1.94-slim-bookworm AS builder
RUN apt-get update && apt-get install -y pkg-config libssl-dev cmake && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY . .
RUN cargo build --release --features rag

# Stage 2: Runtime
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y ca-certificates curl && rm -rf /var/lib/apt/lists/*
RUN useradd -m -u 1000 bastion
COPY --from=builder /app/target/release/bastion /usr/local/bin/bastion
RUN mkdir -p /data && chown bastion:bastion /data
WORKDIR /data
USER bastion
EXPOSE 3000
HEALTHCHECK --interval=30s --timeout=3s CMD curl -f http://localhost:3000/api/v1/health || exit 1
ENV BASTION_DB_PATH=/data/bastion.db
ENV BASTION_HOST=0.0.0.0
CMD ["bastion", "server", "start"]
```

```yaml
# docker-compose.yml
services:
  bastion:
    build: .
    ports: ["3000:3000"]
    volumes:
      - bastion-data:/data
      - ./bastion.toml:/data/bastion.toml:ro
    environment:
      - BASTION_LOG_LEVEL=info
      - RUST_LOG=bastion=info
volumes:
  bastion-data:
```

### Configuration Hierarchy

Priority (lowest → highest):

1. **Compiled defaults** (hardcoded in Rust)
2. **Config file** (`bastion.toml`)
3. **Environment variables** (`BASTION_*`)
4. **CLI flags**

**Config file search order:**
1. `--config` CLI flag
2. `BASTION_CONFIG` env var
3. `./bastion.toml` (working directory)
4. `~/.config/bastion/bastion.toml`

**Environment variable mapping:**

| Config Field | Env Var |
|---|---|
| `server.host` | `BASTION_HOST` |
| `server.port` | `BASTION_PORT` |
| `server.log_level` | `BASTION_LOG_LEVEL` |
| `database.path` | `BASTION_DB_PATH` |
| `auth.require_auth` | `BASTION_AUTH_REQUIRED` |
| `auth.registration_token` | `BASTION_REGISTRATION_TOKEN` |
| `rag.enabled` | `BASTION_RAG_ENABLED` |
| `rag.embedding_model` | `BASTION_RAG_MODEL` |

### Default Configuration

```toml
[server]
host = "127.0.0.1"
port = 3000
log_level = "info"

[database]
path = "bastion.db"
max_connections = 5
journal_mode = "wal"

[auth]
require_auth = true
# registration_token = "reg_..."  # generated by `bastion init`

[defaults]
task_status = "backlog"
task_priority = 0
agent_role = "agent"

[specializations]
general = { label = "General" }
coding = { label = "Coding" }
research = { label = "Research" }
planning = { label = "Planning" }
testing = { label = "Testing" }
review = { label = "Code Review" }

[statuses.backlog]
display_name = "Backlog"
description = "Task is recorded but not yet ready for work"
terminal = false
transitions = ["queued", "needs_human"]

[statuses.queued]
display_name = "Queued"
description = "Task is ready to be claimed by an agent"
terminal = false
transitions = ["in_progress", "backlog", "needs_human"]

[statuses.in_progress]
display_name = "In Progress"
description = "An agent is actively working on this task"
terminal = false
transitions = ["needs_review", "queued", "failed", "error", "needs_human"]

[statuses.needs_review]
display_name = "Needs Review"
description = "Work is done, awaiting review"
terminal = false
transitions = ["validating", "in_progress", "queued", "needs_human"]

[statuses.validating]
display_name = "Validating"
description = "Review is in progress"
terminal = false
transitions = ["done", "in_progress", "needs_review", "failed"]

[statuses.done]
display_name = "Done"
description = "Task is complete"
terminal = true
transitions = ["queued"]  # allow reopening

[statuses.needs_human]
display_name = "Needs Human"
description = "Blocked on human input or decision"
terminal = false
transitions = ["backlog", "queued", "in_progress"]

[statuses.failed]
display_name = "Failed"
description = "Task failed and will not be retried automatically"
terminal = true
transitions = ["queued", "backlog"]

[statuses.error]
display_name = "Error"
description = "Task encountered an unexpected error"
terminal = true
transitions = ["queued", "backlog"]

[rag]
enabled = false
embedding_model = "all-MiniLM-L6-v2"
chunk_size = 512
chunk_overlap = 50
max_results = 10
min_relevance_score = 0.3
auto_retrieve_on_claim = true
```

### Status Transition Diagram

```
backlog ──→ queued ──→ in_progress ──→ needs_review ──→ validating ──→ done
  ↑            ↑           │  │             │  │            │            │
  │            │           │  └→ failed ←───┘  │            │            │
  │            │           │  └→ error         │            │            │
  │            │           └──→ needs_human ←──┘            │            │
  │            │                    │                       │            │
  └────────────┴────────────────────┘                       │            │
  └────────────┴────────────────────────────────────────────┘            │
  └────────────┴────────────────────────────────────────────────────────┘
                        (reopen from terminal states)
```

### Database Migrations

Migrations are embedded via `sqlx::migrate!()` — compiled into the binary, no external files needed at runtime. Auto-run on server start. Tracked in `_sqlx_migrations` table.

For CI builds without a live database, use `SQLX_OFFLINE=true` with cached query metadata checked into version control (`.sqlx/` directory).

### Binary Modes

The single binary supports multiple modes via subcommands:

```bash
bastion server start    # REST API + web frontend
bastion task list       # CLI one-shot command
bastion init            # First-time setup
```

---

## 10. Migration from Galaxy-Map

### Command

```bash
bastion migrate-from-galaxy-map --db-path /path/to/galaxy-map/board.db
```

### Process

1. **Open galaxy-map's SQLite** (`board.db`) in read-only mode
2. **Map statuses**: galaxy-map's YAML-defined statuses → Bastion's TOML config. Matched by key name. Unmapped statuses fall back to `backlog` with a warning.
3. **Import tasks**: Preserve IDs, titles, descriptions, statuses, specializations, priorities, blocked_by, metadata, timestamps.
4. **Import dependencies**: `blocked_by` arrays transferred directly (galaxy-map uses the same format).
5. **Create bootstrap admin agent**: Auto-generated with a fresh API key.
6. **Generate report**: counts of imported tasks, status mappings, and any warnings.

### Output

```
Migration Report
================
Source: /path/to/galaxy-map/board.db
Tasks imported: 42
  - Status mapped: 38
  - Status fallback (→ backlog): 4

Status Mapping:
  backlog     → backlog
  queued      → queued
  in_progress → in_progress
  needs_review → needs_review
  validating  → validating
  done        → done
  needs_human → needs_human
  failed      → failed
  error       → error

Admin agent created: 01JR5K9MN2...
API Key: bst_7K9mN2xPqR5vW8jL4cF6hB3nT1yA0sD9eG7iU2oM

Warnings:
  - 4 tasks had status "custom_status" which is not configured. Mapped to "backlog".
```

### What Transfers

| Galaxy-Map | Bastion | Notes |
|---|---|---|
| Task IDs | Task IDs | Preserved as-is |
| Timestamps | Timestamps | Preserved as-is |
| Status values | Status values | Mapped via config, fallback to backlog |
| Specializations | Specializations | Transferred directly |
| blocked_by | blocked_by | Same format (JSON array of IDs) |
| Metadata | Metadata | Same format (JSON object) |
| — | Agents | New admin agent created |
| — | Audit log | Empty (starts fresh) |
| — | Context/RAG | Empty (starts fresh) |

### What Doesn't Transfer

- Galaxy-map's Telegram messages (Bastion has no Telegram integration)
- Galaxy-map's frontend state (Bastion has its own web UI)
- No authentication data (galaxy-map has no auth)

---

## Appendix: Key Design Rationale

| Decision | Rationale |
|---|---|
| **Direct store access for CLI** | No HTTP hop, works offline. SQLite WAL safely handles concurrent access from multiple processes. |
| **Audit inside DB transactions** | Guarantees consistency — if the mutation rolls back, the audit entry rolls back too. No partial records. |
| **Lazy dependency resolution** | `is_blocked` computed on read (not eagerly updated on writes). Avoids cascading update storms and consistency bugs. Negligible performance cost for expected dataset sizes. |
| **Two-hash auth** | SHA-256 for O(1) indexed lookup + argon2 for cryptographic security. Standard pattern. |
| **ULID over UUID** | Lexicographic sort = time sort. Better B-tree locality. Timestamp-embedded. |
| **TOML over YAML** | No implicit type coercion. Rust ecosystem standard. |
| **MemoryVectorStore for MVP** | Zero extra dependencies. <10ms at 50K chunks. Trait abstraction provides clean upgrade path. |
| **SSE over WebSocket** | Simpler (unidirectional). HTMX native support. Built-in Tokio broadcast channel. |
| **Pico CSS** | Classless = semantic templates. No CSS build step. ~10KB. |
| **askama over Tera** | Compile-time template checking. Zero runtime overhead. Type-safe. |
| **Feature-gated RAG** | fastembed + ONNX adds ~15MB to binary. Not all deployments need it. Clean separation via Cargo features. |
