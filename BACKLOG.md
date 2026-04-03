# Bastion — Development Backlog

> Generated from ARCHITECTURE.md. Work through epics in order.
> Each task is designed for a single focused session (1-4h).

## Progress Tracker

| Epic | Tasks | Status |
|------|-------|--------|
| 1. Foundation | 7/7 | Complete |
| 2. API Skeleton | 6/6 | Complete |
| 3. Task Engine | 5/5 | Complete |
| 4. Security | 8/8 | Complete |
| 5. CLI | 7/7 | Complete |
| 6. Projects & Search | 5/5 | Complete |
| 7. RAG | 7/7 | Complete |
| 8. Frontend & Deploy | 8/8 | Complete |
| **Total** | **53/53** | |

---

## Epic 1: Foundation ✅

**Goal**: A Cargo workspace with domain models, config loading, SQLite schema, and a working store that can create and read tasks programmatically.
**Definition of done**: `cargo test` passes across the workspace. A test can create a task, read it back, list tasks, update a task, and delete a task using `SqliteTaskStore`.
**Status**: Complete — 7/7 tasks done, 41 tests passing. Workspace compiles cleanly with `cargo check --workspace`.

### 1.1 — Scaffold the Cargo workspace and crate skeletons `[learning]`

**What**: Create the workspace root `Cargo.toml` and four crate skeletons (`bastion-core`, `bastion-server`, `bastion-cli`, `bastion-web`) under `crates/`. Each crate gets a minimal `Cargo.toml` with its key dependencies and an empty `src/lib.rs` or `src/main.rs`. Add the `rag` feature flag to `bastion-core`. Verify `cargo check` passes for the whole workspace.
**Crates/files**: `Cargo.toml`, `crates/bastion-core/Cargo.toml`, `crates/bastion-server/Cargo.toml`, `crates/bastion-cli/Cargo.toml`, `crates/bastion-web/Cargo.toml`
**Acceptance criteria**:
- [x] `cargo check --workspace` compiles without errors
- [x] Each crate has correct inter-crate dependencies wired (server depends on core + web, cli depends on core + server, web depends on core)
- [x] `bastion-core` has `rag` feature flag defined (empty for now)
- [x] `bastion-server` and `bastion-cli` are binary crates; `bastion-core` and `bastion-web` are library crates

### 1.2 — Define core domain models

**What**: Implement all Rust types from ARCHITECTURE.md Section 3 in `bastion-core/src/models/`. This includes `TaskId`, `Task`, `CreateTask`, `UpdateTask`, `TaskFilter`, `AgentId`, `Agent`, `Role`, `AgentWithKey`, `CreateAgent`, `AuditEntry`, `AuditAction`, `AuditFilter`, `ProjectPlan`, `PlanNode`, `ProjectSummary`, and `TaskStats`. Derive `Serialize`/`Deserialize` as specified. Put each entity group in its own file under `models/`.
**Crates/files**: `bastion-core/src/models/{mod.rs, task.rs, agent.rs, audit.rs, project.rs}`
**Acceptance criteria**:
- [x] All types from the architecture's Rust Types section are defined
- [x] `TaskId` and `AgentId` are newtype wrappers over `Ulid` with `serde(transparent)`
- [x] `Role` enum has `Admin`, `Agent`, `Viewer` variants with `rename_all = "snake_case"`
- [x] `Task` has computed fields `is_blocked` and `blocking` with `skip_deserializing`
- [x] `cargo test --lib -p bastion-core` passes (round-trip serde tests for key types)

### 1.3 — Define error types and the TaskStore trait

**What**: Create `BastionError` in `bastion-core/src/error.rs` using `thiserror` with variants for `TaskNotFound`, `AgentNotFound`, `InvalidTransition`, `TaskBlocked`, `AlreadyClaimed`, `NoClaimableTask`, `SpecializationMismatch`, `PermissionDenied`, `Validation`, `Database`, `Config`, and `Internal`. Define the `TaskStore` trait in `bastion-core/src/store/mod.rs` with all method signatures from the architecture. Use `async_trait`.
**Crates/files**: `bastion-core/src/error.rs`, `bastion-core/src/store/mod.rs`, `bastion-core/src/lib.rs`
**Acceptance criteria**:
- [x] `BastionError` has all variants with appropriate `#[error("...")]` messages
- [x] Each variant maps to a logical HTTP status (document as comments)
- [x] `TaskStore` trait is defined with all methods from ARCHITECTURE.md Section 3 Core Traits
- [x] `pub type Result<T> = std::result::Result<T, BastionError>` is exported from `error.rs`
- [x] `cargo check -p bastion-core` compiles

### 1.4 — Implement config loading from TOML `[learning]`

**What**: Create `bastion-core/src/config/` with `AppConfig`, `ServerConfig`, `DatabaseConfig`, `AuthConfig`, `StatusConfig`, and `DefaultsConfig` structs. Implement `AppConfig::load(path)` that reads and parses a TOML file. Create the default `bastion.toml` at the repo root with all status definitions from the architecture. Implement the `StatusValidator` trait and `ConfigStatusValidator` in `bastion-core/src/engine/state_machine.rs` — it loads status transition rules from the parsed config.
**Crates/files**: `bastion-core/src/config/{mod.rs, app.rs, status.rs}`, `bastion-core/src/engine/{mod.rs, state_machine.rs}`, `bastion.toml`
**Acceptance criteria**:
- [x] `AppConfig::load("bastion.toml")` successfully parses the default config
- [x] `ConfigStatusValidator` correctly answers `is_valid_transition("queued", "in_progress")` → true
- [x] `ConfigStatusValidator` correctly rejects `is_valid_transition("done", "in_progress")` → false (done can only go to queued)
- [x] `is_terminal("done")` → true, `is_terminal("queued")` → false
- [x] All 9 statuses from the architecture's default config are loaded
- [x] Tests cover happy-path transitions and edge cases

### 1.5 — Write the SQLite migration and set up the database pool `[learning]`

**What**: Create `migrations/001_initial.sql` with the full schema from ARCHITECTURE.md Section 3 (tasks, agents, audit_log, context_chunks tables with all indexes). Set up `SqliteTaskStore` struct in `bastion-core/src/store/sqlite.rs` that holds a `SqlitePool`. Implement `SqliteTaskStore::new(db_path)` which creates the pool with WAL mode enabled and runs embedded migrations via `sqlx::migrate!()`. Write a test that initializes an in-memory database.
**Crates/files**: `migrations/001_initial.sql`, `bastion-core/src/store/sqlite.rs`
**Acceptance criteria**:
- [x] Migration creates all 4 tables (tasks, agents, audit_log, context_chunks) with all columns and indexes
- [x] `SqliteTaskStore::new(":memory:")` succeeds and the schema is applied
- [x] WAL journal mode is enabled (`PRAGMA journal_mode=wal`)
- [x] `sqlx::migrate!()` is used for embedded migrations
- [x] A test verifies the tables exist by querying `sqlite_master`

**Note**: Use `sqlx::sqlite::SqlitePoolOptions` with `max_connections(5)`. For tests, use `:memory:` databases.

### 1.6 — Implement basic task CRUD in SqliteTaskStore

**What**: Implement `create_task`, `get_task`, `list_tasks`, `update_task`, and `delete_task` on `SqliteTaskStore`. For `create_task`: generate ULID if no ID provided, set defaults for status/priority/metadata, store `blocked_by` as JSON text. For `list_tasks`: support filtering by status, specialization, project_id with `limit`/`offset` pagination. For `update_task`: only update provided fields (partial update). For `delete_task`: also remove the task's ID from other tasks' `blocked_by` arrays.
**Crates/files**: `bastion-core/src/store/sqlite.rs`
**Acceptance criteria**:
- [x] Create a task with just a title, get it back with all defaults populated (status=backlog, priority=0, metadata={})
- [x] Create a task with a custom ID, verify it's stored as-is
- [x] Duplicate ID returns `BastionError::Validation` or appropriate conflict error
- [x] `list_tasks` with status filter returns only matching tasks
- [x] `list_tasks` with limit/offset paginates correctly
- [x] `update_task` changes only provided fields, leaves others untouched
- [x] `delete_task` removes the task and cleans it from other tasks' `blocked_by`
- [x] All operations are covered by integration tests using in-memory SQLite

### 1.7 — Implement the EventBus

**What**: Create `bastion-core/src/events.rs` with a `ServerEvent` enum (variants: `TaskCreated`, `TaskUpdated`, `TaskDeleted`, `TaskClaimed`, `TaskCompleted`, `AgentRegistered`) and an `EventBus` struct wrapping `tokio::sync::broadcast`. Implement `publish()` and `subscribe()` methods. The capacity should be configurable, defaulting to 256.
**Crates/files**: `bastion-core/src/events.rs`, `bastion-core/src/lib.rs`
**Acceptance criteria**:
- [x] `EventBus::new(256)` creates a bus
- [x] Publishing an event with no subscribers doesn't panic
- [x] A subscriber receives published events in order
- [x] `ServerEvent` variants are `Clone + Debug + Serialize`
- [x] Test demonstrates publish-subscribe round-trip

---

## Epic 2: API Skeleton ✅

**Goal**: An Axum server that serves task CRUD over REST with proper JSON envelopes, pagination, and error handling. No auth yet — all endpoints are open.
**Definition of done**: `cargo run -p bastion-server` starts a server on port 3000. `curl` can create, list, get, update, and delete tasks. Health endpoint returns version info.
**Status**: Complete — 6/6 tasks done, 48 tests passing. Server runs on port 3000 with full task CRUD, pagination, status/specialization config endpoints, and stats.

### 2.1 — Set up the Axum server with AppState and health endpoint `[learning]`

**What**: Implement `bastion-server/src/main.rs` that initializes `AppConfig`, creates `SqliteTaskStore`, builds an `AppState` struct (holding `Arc<SqliteTaskStore>`, `Arc<AppConfig>`, `EventBus`), and starts an Axum server. Add a `GET /api/v1/health` endpoint that returns `{ "status": "healthy", "version": "0.1.0" }`. Set up `tracing-subscriber` for structured logging. Add CORS middleware via `tower-http`.
**Crates/files**: `bastion-server/src/{main.rs, app.rs, state.rs}`, `bastion-server/src/routes/health.rs`
**Acceptance criteria**:
- [x] `cargo run -p bastion-server` starts and logs "listening on 127.0.0.1:3000"
- [x] `curl http://localhost:3000/api/v1/health` returns 200 with JSON body
- [x] CORS headers are present in responses
- [x] Server creates/migrates the SQLite database on startup
- [x] Ctrl+C gracefully shuts down

### 2.2 — Implement response envelopes and error mapping

**What**: Create `ApiResponse<T>` and `ApiError` types in `bastion-server/src/response.rs`. Implement `IntoResponse` for `BastionError` in `bastion-server/src/error.rs` — map each error variant to the correct HTTP status code and JSON error envelope (code, message, request_id). Add request ID middleware using `tower-http::request_id` that generates a ULID per request and includes it in the `X-Request-Id` response header.
**Crates/files**: `bastion-server/src/{response.rs, error.rs}`, `bastion-server/src/middleware/request_id.rs`
**Acceptance criteria**:
- [x] Successful responses wrap data in `{ "data": ... }`
- [x] Error responses return `{ "error": { "code": "...", "message": "...", "request_id": "..." } }`
- [x] `TaskNotFound` → 404, `Validation` → 422, `AlreadyClaimed` → 409, `Database` → 500
- [x] Every response has `X-Request-Id` header
- [x] Request ID appears in error response bodies

### 2.3 — Implement pagination extractor

**What**: Create a `Pagination` extractor in `bastion-server/src/extractors/pagination.rs` that parses `limit` and `offset` query parameters with defaults (limit=25, max=100, offset=0). Create a `PaginatedResponse<T>` wrapper that includes `{ data: [...], pagination: { total, limit, offset, has_more } }`. This will be used by all list endpoints.
**Crates/files**: `bastion-server/src/extractors/{mod.rs, pagination.rs}`, `bastion-server/src/response.rs`
**Acceptance criteria**:
- [x] `?limit=10&offset=5` parses correctly
- [x] Missing params use defaults (limit=25, offset=0)
- [x] `limit` > 100 is clamped to 100
- [x] `PaginatedResponse` computes `has_more` correctly
- [x] Negative offset defaults to 0

### 2.4 — Implement task CRUD routes

**What**: Create `bastion-server/src/routes/tasks.rs` with handlers for `POST /api/v1/tasks`, `GET /api/v1/tasks`, `GET /api/v1/tasks/:id`, `PATCH /api/v1/tasks/:id`, `DELETE /api/v1/tasks/:id`. Wire them into the router in `app.rs`. Each handler extracts from `AppState`, calls the store, and returns the appropriate envelope. The list endpoint uses the `Pagination` extractor and supports query filters (status, specialization, project_id).
**Crates/files**: `bastion-server/src/routes/{mod.rs, tasks.rs}`, `bastion-server/src/app.rs`
**Acceptance criteria**:
- [x] `POST /api/v1/tasks` with `{"title": "test"}` returns 201 with the created task
- [x] `GET /api/v1/tasks` returns paginated list
- [x] `GET /api/v1/tasks/:id` returns 200 for existing, 404 for missing
- [x] `PATCH /api/v1/tasks/:id` with `{"status": "queued"}` updates only status
- [x] `DELETE /api/v1/tasks/:id` returns 200 and the task is gone
- [x] Filtering by `?status=backlog` works
- [x] All responses use correct envelopes

### 2.5 — Implement status and specialization endpoints

**What**: Create `bastion-server/src/routes/config_routes.rs` with `GET /api/v1/statuses` (list all statuses with transitions from config), `GET /api/v1/statuses/:key` (single status details), and `GET /api/v1/specializations` (list all configured specializations). These read from the loaded `AppConfig` — no database queries needed.
**Crates/files**: `bastion-server/src/routes/config_routes.rs`, `bastion-server/src/app.rs`
**Acceptance criteria**:
- [x] `GET /api/v1/statuses` returns all 9 statuses with transitions, display names, and terminal flags
- [x] `GET /api/v1/statuses/queued` returns details for "queued"
- [x] `GET /api/v1/statuses/nonexistent` returns 404
- [x] `GET /api/v1/specializations` returns all configured specializations
- [x] Responses match the shapes defined in ARCHITECTURE.md

### 2.6 — Implement stats endpoint

**What**: Add `get_task_stats` to `SqliteTaskStore` — runs aggregate queries grouping by status and specialization. Create `bastion-server/src/routes/stats.rs` with `GET /api/v1/stats` that calls the store method. Support optional `project_id` query param to scope stats to a project.
**Crates/files**: `bastion-core/src/store/sqlite.rs`, `bastion-server/src/routes/stats.rs`
**Acceptance criteria**:
- [x] `GET /api/v1/stats` returns `{ total, by_status, by_specialization }`
- [x] `GET /api/v1/stats?project_id=foo` scopes to that project
- [x] Counts are accurate after creating several tasks with varying statuses/specializations
- [x] Empty database returns `{ total: 0, by_status: {}, by_specialization: {} }`

---

## Epic 3: Task Engine ✅

**Goal**: Tasks follow state machine rules, dependencies block claiming, and agents can atomically claim tasks.
**Definition of done**: Status transitions are validated. Blocked tasks cannot be claimed. `POST /api/v1/tasks/:id/claim` atomically assigns a task. Metadata merge works. All verifiable via `curl`.
**Status**: Complete — 5/5 tasks done, 69 tests passing. Status transitions validated, dependencies block claims, atomic claiming with `BEGIN IMMEDIATE`, metadata merge, events published after mutations.

### 3.1 — Wire status transition validation into task updates

**What**: Modify `SqliteTaskStore::update_task` to validate status transitions. When the update includes a `status` change, load the current task's status and check against `ConfigStatusValidator::is_valid_transition`. Return `BastionError::InvalidTransition` if invalid. The store needs access to the validator — pass it during construction or as a field.
**Crates/files**: `bastion-core/src/store/sqlite.rs`, `bastion-core/src/engine/state_machine.rs`
**Acceptance criteria**:
- [x] Updating status from `backlog` to `queued` succeeds
- [x] Updating status from `backlog` to `done` returns 422 (invalid transition)
- [x] Updating non-status fields (title, priority) doesn't trigger validation
- [x] Error message includes "from" and "to" status names
- [x] API returns proper error envelope for invalid transitions

### 3.2 — Implement dependency resolution (is_blocked and blocking)

**What**: Add logic to compute `is_blocked` and `blocking` fields on tasks. `is_blocked` is true when any task ID in `blocked_by` refers to a task whose status is not terminal. `blocking` is the reverse: all task IDs whose `blocked_by` includes this task. Implement this in `bastion-core/src/engine/dependencies.rs`. Modify `get_task` and `list_tasks` to populate these computed fields before returning. Use `json_each()` and the status config's terminal list.
**Crates/files**: `bastion-core/src/engine/dependencies.rs`, `bastion-core/src/store/sqlite.rs`
**Acceptance criteria**:
- [x] Task A blocks Task B → B's `is_blocked` is true, A's `blocking` contains B's ID
- [x] When A moves to `done` → B's `is_blocked` becomes false
- [x] `list_tasks` with `blocked=true` filter returns only blocked tasks
- [x] `list_tasks` with `blocked=false` filter returns only unblocked tasks
- [x] A task with no `blocked_by` is never blocked
- [x] Circular references don't cause infinite loops (they just mean both are blocked)

### 3.3 — Implement atomic task claiming

**What**: Implement `claim_task_by_id` and `claim_next_task` in `SqliteTaskStore`. `claim_task_by_id` verifies the task is `queued`, unclaimed, and unblocked, then atomically sets `status=in_progress` and `claimed_by`. Use `BEGIN IMMEDIATE` for the write lock. `claim_next_task` finds the highest-priority queued, unclaimed, unblocked task optionally matching a specialization, and claims it. Add the `POST /api/v1/tasks/:id/claim` route.
**Crates/files**: `bastion-core/src/store/sqlite.rs`, `bastion-core/src/engine/claims.rs`, `bastion-server/src/routes/tasks.rs`
**Acceptance criteria**:
- [x] Claiming a queued, unblocked task succeeds and returns the task with `status: "in_progress"`
- [x] Claiming an already-claimed task returns 409
- [x] Claiming a blocked task returns 409
- [x] Claiming a non-queued task (e.g., backlog) returns 409
- [x] `claim_next_task` with specialization filter picks the correct task
- [x] `claim_next_task` with no matches returns `None` (API returns 404)
- [x] Two concurrent claims on the same task — one wins, one gets 409

**Note**: Use `BEGIN IMMEDIATE` to acquire the SQLite write lock at transaction start, preventing race conditions.

### 3.4 — Implement metadata merge

**What**: Implement `merge_metadata` in `SqliteTaskStore`. Read the task's current metadata, merge the patch (keys with `null` values are removed, other keys are upserted, unmentioned keys are preserved), write it back. Add the `PATCH /api/v1/tasks/:id/metadata` route. Use `json_patch` or manual merge with `serde_json::Value::as_object_mut`.
**Crates/files**: `bastion-core/src/store/sqlite.rs`, `bastion-server/src/routes/tasks.rs`
**Acceptance criteria**:
- [x] Merging `{"a": 1}` into `{}` results in `{"a": 1}`
- [x] Merging `{"a": null}` into `{"a": 1, "b": 2}` results in `{"b": 2}`
- [x] Merging `{"a": 2}` into `{"a": 1, "b": 2}` results in `{"a": 2, "b": 2}`
- [x] API returns the full updated task
- [x] Merging into a non-existent task returns 404

### 3.5 — Publish events from the store layer

**What**: Integrate the `EventBus` into `SqliteTaskStore`. After each successful mutation (create, update, delete, claim), publish the corresponding `ServerEvent`. Pass the `EventBus` into the store at construction. Events should be published after the DB transaction commits, not before.
**Crates/files**: `bastion-core/src/store/sqlite.rs`, `bastion-core/src/events.rs`
**Acceptance criteria**:
- [x] Creating a task publishes `TaskCreated`
- [x] Updating a task publishes `TaskUpdated`
- [x] Claiming a task publishes `TaskClaimed`
- [x] Deleting a task publishes `TaskDeleted`
- [x] A test subscribes to the bus, performs a mutation, and verifies the event arrives
- [x] Failed operations (e.g., invalid transition) do NOT publish events

---

## Epic 4: Security ✅

**Goal**: All API endpoints require authentication. Agents register, get API keys, and have role-based permissions. Every mutation is audit-logged.
**Definition of done**: `POST /api/v1/agents/register` creates an agent and returns an API key. All other endpoints require `X-Api-Key`. Admin-only endpoints reject non-admins. Audit log records every mutation.
**Status**: Complete — 8/8 tasks done, 113 tests passing. API key generation (bst_ prefix, SHA-256 lookup, argon2id storage), agent CRUD, auth middleware with spawn_blocking argon2 verify, registration token flow, role-based access control (viewer/agent/admin), specialization matching on claims, audit logging on all mutations, audit log endpoints with filtering.

### 4.1 — Implement API key generation and hashing `[learning]`

**What**: Create `bastion-core/src/auth/api_key.rs`. Implement `generate_api_key()` that returns `bst_` + 32 bytes of cryptographically random data encoded as base62 (use the `rand` crate). Implement `hash_key_for_lookup(key) -> String` (SHA-256 hex) and `hash_key_for_storage(key) -> String` (argon2id). Implement `verify_key(key, stored_hash) -> bool` using argon2id verify.
**Crates/files**: `bastion-core/src/auth/{mod.rs, api_key.rs}`
**Acceptance criteria**:
- [x] Generated keys start with `bst_` and are ~48 characters total
- [x] `hash_key_for_lookup` returns a deterministic hex string
- [x] `hash_key_for_storage` returns an argon2 hash string
- [x] `verify_key(key, hash_key_for_storage(key))` returns true
- [x] `verify_key(wrong_key, hash)` returns false
- [x] Two calls to `generate_api_key()` produce different keys

### 4.2 — Implement agent CRUD in SqliteTaskStore

**What**: Implement `create_agent`, `get_agent`, `get_agent_by_key_lookup`, `list_agents`, `deactivate_agent`, `update_agent_last_seen`, and `rotate_agent_key` in `SqliteTaskStore`. `create_agent` generates an API key, hashes it both ways, stores the hashes, and returns `AgentWithKey` (plaintext key + agent). `rotate_agent_key` generates a new key and replaces both hashes.
**Crates/files**: `bastion-core/src/store/sqlite.rs`
**Acceptance criteria**:
- [x] `create_agent` returns an `AgentWithKey` with a valid API key
- [x] `get_agent_by_key_lookup(sha256(key))` returns the agent
- [x] `verify_key(key, agent.api_key_hash)` succeeds for the returned key
- [x] `deactivate_agent` sets `active = false`
- [x] `rotate_agent_key` returns a new key, old key no longer verifies
- [x] `list_agents` returns all agents

### 4.3 — Implement auth middleware `[learning]`

**What**: Create `bastion-server/src/middleware/auth.rs`. Implement an Axum middleware (Tower layer) that: extracts the `X-Api-Key` header, computes SHA-256 lookup hash, queries `get_agent_by_key_lookup`, verifies with argon2, checks `active`, and inserts the `Agent` into request extensions. If any step fails, return 401/403. Create an `AuthenticatedAgent` extractor in `bastion-server/src/extractors/agent.rs` that pulls the agent from extensions.
**Crates/files**: `bastion-server/src/middleware/auth.rs`, `bastion-server/src/extractors/agent.rs`
**Acceptance criteria**:
- [x] Request without `X-Api-Key` header returns 401
- [x] Request with invalid key returns 401
- [x] Request with valid key of inactive agent returns 403
- [x] Request with valid key of active agent passes through, handler can access `AuthenticatedAgent`
- [x] `last_seen_at` is updated on successful auth
- [x] Health endpoint bypasses auth

**Note**: Argon2 verification is CPU-intensive. Use `tokio::task::spawn_blocking` for the verify step.

### 4.4 — Add agent registration endpoint with registration token

**What**: Add `POST /api/v1/agents/register` route. This endpoint does NOT require an API key — instead, it requires an `X-Registration-Token` header matching the token from config. The body includes `name`, optional `role`, optional `specializations`. Returns the `AgentWithKey` (the only time the plaintext key is exposed). Store the registration token in `AuthConfig`.
**Crates/files**: `bastion-server/src/routes/agents.rs`, `bastion-core/src/config/app.rs`
**Acceptance criteria**:
- [x] `POST /api/v1/agents/register` with valid registration token creates an agent
- [x] Response includes `api_key` field (plaintext)
- [x] Missing or wrong registration token returns 401
- [x] Default role is `agent` when not specified
- [x] Registering with `role: "admin"` works (bootstrap scenario)

### 4.5 — Add agent management endpoints and wire auth to all routes

**What**: Add `GET /api/v1/agents` (admin only), `GET /api/v1/agents/:id` (admin or self), `PATCH /api/v1/agents/:id` (admin only), `DELETE /api/v1/agents/:id` (admin only, soft-delete), `POST /api/v1/agents/:id/rotate-key` (admin or self). Apply the auth middleware to all existing routes (tasks, stats, statuses, etc.). Create a role guard helper for admin-only routes.
**Crates/files**: `bastion-server/src/routes/agents.rs`, `bastion-server/src/middleware/auth.rs`, `bastion-server/src/app.rs`
**Acceptance criteria**:
- [x] Unauthenticated requests to `GET /api/v1/tasks` return 401
- [x] Agent with `viewer` role can `GET /api/v1/tasks` but not `POST`
- [x] Agent with `agent` role can create/claim tasks
- [x] Admin can access `GET /api/v1/agents`
- [x] Non-admin accessing `GET /api/v1/agents` returns 403
- [x] Agent can rotate their own key, not another agent's (unless admin)
- [x] `DELETE /api/v1/agents/:id` deactivates, doesn't hard-delete

### 4.6 — Enforce specialization matching on claim

**What**: Modify `claim_task_by_id` and `claim_next_task` to check the claiming agent's specializations against the task's specialization. If the task has a specialization and the agent's list doesn't include it, return `BastionError::SpecializationMismatch`. Agents with empty specializations (generalists) can claim any task. Admins bypass the check.
**Crates/files**: `bastion-core/src/store/sqlite.rs`, `bastion-core/src/auth/roles.rs`
**Acceptance criteria**:
- [x] Agent with `specializations: ["backend"]` can claim a task with `specialization: "backend"`
- [x] Agent with `specializations: ["backend"]` cannot claim a task with `specialization: "frontend"` (409)
- [x] Agent with `specializations: []` (generalist) can claim any task
- [x] Admin can claim any task regardless of specializations
- [x] Error message mentions the mismatched specialization

### 4.7 — Implement audit logging in the store

**What**: Add audit logging inside `SqliteTaskStore` mutations. After each successful task or agent mutation, insert an `AuditEntry` in the same database transaction. Capture the actor ID, action, resource type/ID, and old/new values as JSON. Implement `log_audit` and `list_audit` store methods. For task updates, capture only changed fields in old/new values.
**Crates/files**: `bastion-core/src/store/sqlite.rs`, `bastion-core/src/models/audit.rs`
**Acceptance criteria**:
- [x] Creating a task produces a `task.created` audit entry
- [x] Updating a task produces a `task.updated` entry with old/new values
- [x] Claiming a task produces a `task.claimed` entry
- [x] Agent creation produces an `agent.created` entry
- [x] `list_audit` with no filters returns all entries ordered by timestamp desc
- [x] Audit entries include the actor's agent ID
- [x] Failed operations (rolled-back transactions) do NOT produce audit entries

### 4.8 — Add audit log endpoints

**What**: Add `GET /api/v1/audit` (admin only, global audit log) and `GET /api/v1/tasks/:id/audit` (task-specific audit trail, any authenticated user). Support query filters: `actor_id`, `action`, `resource_type`, `since` (ISO 8601 timestamp), plus pagination. The task audit endpoint filters by `resource_type=task` and `resource_id=:id`.
**Crates/files**: `bastion-server/src/routes/audit.rs`, `bastion-core/src/store/sqlite.rs`
**Acceptance criteria**:
- [x] `GET /api/v1/audit` returns all audit entries (admin only)
- [x] `GET /api/v1/audit?action=task.claimed` filters by action
- [x] `GET /api/v1/audit?since=2026-01-01T00:00:00Z` filters by time
- [x] `GET /api/v1/tasks/:id/audit` returns audit trail for that specific task
- [x] Non-admin accessing global audit returns 403
- [x] Pagination works correctly

---

## Epic 5: CLI ✅

**Goal**: A full CLI that can initialize the system, start the server, and perform all task/agent operations via direct store access.
**Definition of done**: `bastion init` creates a database and config. `bastion serve` starts the server. `bastion task create/list/get/claim` works. `bastion agent register` creates an agent. All output formats (table/json) work.
**Status**: Complete — 7/7 tasks done, 114 tests passing. Full clap command tree (init, serve, task, agent, project, audit, status, config), output formatters (table/json/minimal with auto-detect), task CRUD+claim+search+stats, agent register/list/info/rotate-key, status list/info, audit log with filters, config show/edit, end-to-end integration test.

### 5.1 — Scaffold clap command structure `[learning]`

**What**: Set up `bastion-cli/src/main.rs` with clap derive macros defining the top-level `Cli` struct with global options (`--config`, `--format`, `--verbose`, `--quiet`) and all subcommand groups (`init`, `server`, `task`, `project`, `agent`, `context`, `audit`, `status`, `config`). Each subcommand group gets its own file under `commands/`. Subcommands can be stubs that print "not implemented" for now. Verify `bastion --help` shows the full tree.
**Crates/files**: `bastion-cli/src/main.rs`, `bastion-cli/src/commands/{mod.rs, init.rs, serve.rs, task.rs, agent.rs, project.rs, context.rs, audit.rs, status.rs, config.rs}`
**Acceptance criteria**:
- [x] `cargo run -p bastion-cli -- --help` shows all command groups
- [x] `cargo run -p bastion-cli -- task --help` shows task subcommands (list, create, get, update, delete, claim, search, stats)
- [x] Global options are accessible from all subcommands
- [x] `--format` accepts `table`, `json`, `minimal`
- [x] Unknown commands produce helpful error messages

### 5.2 — Implement `init` and `serve` commands

**What**: `bastion init` creates the config directory (default `~/.config/bastion/`), generates a default `config.toml` with a random registration token, initializes the SQLite database, and prints the registration token. `bastion serve` loads config, creates the store, and starts the Axum server (reuse `bastion-server`'s app builder as a library function). Both commands respect `--config` and `--db-path` flags.
**Crates/files**: `bastion-cli/src/commands/{init.rs, serve.rs}`, `bastion-server/src/app.rs` (extract builder)
**Acceptance criteria**:
- [x] `bastion init` creates config file and database
- [x] `bastion init` prints the registration token
- [x] Running `bastion init` twice doesn't overwrite existing config (warns instead)
- [x] `bastion serve` starts the server on the configured port
- [x] `bastion serve --port 8080` overrides the config port
- [x] Server uses the database path from config

### 5.3 — Implement output formatters

**What**: Create `bastion-cli/src/output.rs` with functions that take domain types and format them as table (using `tabled`), JSON (using `serde_json`), or minimal (ID + title only). Auto-detect format: table if stdout is a TTY, JSON if piped. `--format` flag overrides. Implement for `Task`, `Agent`, `AuditEntry`, and `Vec<T>` variants.
**Crates/files**: `bastion-cli/src/output.rs`
**Acceptance criteria**:
- [x] `--format table` prints aligned columns with headers
- [x] `--format json` prints valid JSON to stdout
- [x] `--format minimal` prints one line per item (ID + title)
- [x] Piping output (e.g., `bastion task list | cat`) defaults to JSON
- [x] Interactive terminal defaults to table
- [x] Empty results produce appropriate output (empty table, `[]` for JSON)

### 5.4 — Implement task commands

**What**: Wire up all `bastion task` subcommands. The CLI opens the store directly (no HTTP). `task create` takes `--title` (required), plus optional flags for all fields. `task list` supports `--status`, `--specialization`, `--project`, `--blocked`, `--sort`, `--limit`. `task get <ID>` shows full details. `task update <ID>` takes optional flags. `task delete <ID>` with `--force` to skip confirmation. `task claim` takes optional `<ID>` or claims next available. `task search <QUERY>`.
**Crates/files**: `bastion-cli/src/commands/task.rs`
**Acceptance criteria**:
- [x] `bastion task create --title "Test"` creates a task and prints it
- [x] `bastion task list --status queued` filters correctly
- [x] `bastion task get <ID>` shows the task with computed fields
- [x] `bastion task update <ID> --status queued` transitions the task
- [x] `bastion task delete <ID> --force` deletes without prompting
- [x] `bastion task claim <ID>` claims and prints the result
- [x] `bastion task stats` shows counts
- [x] All commands respect `--format`

### 5.5 — Implement agent and status commands

**What**: Wire up `bastion agent register --name NAME [--specializations S,S] [--role R]`, `bastion agent list`, `bastion agent info <ID>`, `bastion agent rotate-key <ID>`. Wire up `bastion status list` and `bastion status info <KEY>`. The agent register command uses the store directly (not the HTTP registration token flow — the CLI has direct DB access and can create agents without a token).
**Crates/files**: `bastion-cli/src/commands/{agent.rs, status.rs}`
**Acceptance criteria**:
- [x] `bastion agent register --name test-agent` creates agent and prints API key
- [x] `bastion agent list` shows all agents in a table
- [x] `bastion agent rotate-key <ID>` prints new key
- [x] `bastion status list` shows all statuses with transitions
- [x] `bastion status info queued` shows details for "queued"
- [x] API key is prominently displayed with a warning to save it

### 5.6 — Implement audit and config commands

**What**: Wire up `bastion audit log` with `--actor`, `--action`, `--resource`, `--since`, `--limit` flags. Wire up `bastion config show` (prints resolved config as TOML) and `bastion config edit` (opens `$EDITOR` with the config file path). The audit command reads from the store directly.
**Crates/files**: `bastion-cli/src/commands/{audit.rs, config.rs}`
**Acceptance criteria**:
- [x] `bastion audit log` shows recent audit entries
- [x] `bastion audit log --actor <ID>` filters by actor
- [x] `bastion audit log --since 2026-01-01T00:00:00Z` filters by time
- [x] `bastion config show` prints the merged config
- [x] `bastion config edit` opens the config file in `$EDITOR`

### 5.7 — End-to-end CLI workflow test

**What**: Write an integration test (or shell script) that exercises the full CLI workflow: `init` → `agent register` → `task create` → `task list` → `task claim` → `task update --status done` → `task stats` → `audit log`. This validates that all commands work together and the database state is consistent across operations. Use `assert_cmd` crate for CLI testing.
**Crates/files**: `bastion-cli/tests/workflow.rs`
**Acceptance criteria**:
- [x] Full workflow completes without errors
- [x] Task counts in stats match expected values after each operation
- [x] Audit log contains entries for all mutations
- [x] Output is parseable (JSON format used in tests for assertions)
- [x] Test cleans up its temporary database

---

## Epic 6: Projects & Search ✅

**Goal**: Agents can create hierarchical project plans and search tasks by text.
**Definition of done**: `POST /api/v1/projects/:id/plan` creates a task tree with auto-wired dependencies. `GET /api/v1/tasks?search=keyword` returns relevant results. `bastion project plan` CLI command works.
**Status**: Complete — 5/5 tasks done, 134 tests passing. Project plan creation with depth-first traversal, auto-wired dependencies and priority. Project list with status breakdown. LIKE-based full-text search with relevance ranking. Sorting with validation. Claimed-by filter and unified search+filter query.

### 6.1 — Implement project plan creation

**What**: Implement `create_project_plan` in `SqliteTaskStore`. Given a `ProjectPlan` (tree of `PlanNode`s), traverse depth-first and create tasks. Children are `blocked_by` their parent. Siblings run in parallel (not blocked by each other). All tasks share the `project_id`. Priority auto-assigned by depth (root=10, decrementing by 1 per level, min 1). The entire operation runs in a single transaction. Add `POST /api/v1/projects/:id/plan` route.
**Crates/files**: `bastion-core/src/engine/project_plans.rs`, `bastion-core/src/store/sqlite.rs`, `bastion-server/src/routes/projects.rs`
**Acceptance criteria**:
- [x] A 3-level tree creates all tasks with correct `blocked_by` relationships
- [x] Children are blocked by their parent, siblings are not blocked by each other
- [x] All tasks have the correct `project_id`
- [x] Priority decreases with depth (root highest)
- [x] If any task creation fails, the entire transaction rolls back
- [x] Response includes all created tasks with IDs and depth info

### 6.2 — Implement project list endpoint

**What**: Implement `list_projects` in `SqliteTaskStore` — runs `SELECT project_id, COUNT(*) FROM tasks WHERE project_id IS NOT NULL GROUP BY project_id` plus a breakdown by status. Add `GET /api/v1/projects` route. Add `bastion project list` and `bastion project plan` CLI commands (plan reads from a TOML file).
**Crates/files**: `bastion-core/src/store/sqlite.rs`, `bastion-server/src/routes/projects.rs`, `bastion-cli/src/commands/project.rs`
**Acceptance criteria**:
- [x] `GET /api/v1/projects` returns distinct projects with task counts
- [x] Each project shows `tasks_by_status` breakdown
- [x] Projects with zero tasks don't appear
- [x] `bastion project list` CLI works
- [x] `bastion project plan my-project --file plan.toml` creates a plan from a TOML file

### 6.3 — Implement full-text search

**What**: Implement `search_tasks` in `SqliteTaskStore`. Start with `LIKE`-based search across title and description (case-insensitive). Support ranking: exact title match > title contains > description contains. Integrate into the existing `GET /api/v1/tasks?search=query` endpoint — when `search` param is present, results are ranked by relevance and sort defaults to relevance. Add `bastion task search` CLI support.
**Crates/files**: `bastion-core/src/store/sqlite.rs`, `bastion-server/src/routes/tasks.rs`
**Acceptance criteria**:
- [x] `?search=auth` finds tasks with "auth" in title or description
- [x] Search is case-insensitive
- [x] Results are ordered by relevance (title matches first)
- [x] Search combined with status filter works (e.g., `?search=auth&status=queued`)
- [x] Empty search string returns all tasks (no filter applied)
- [x] `bastion task search "auth"` works from CLI

**Note**: FTS5 is a future optimization. LIKE-based search is sufficient for the expected dataset sizes.

### 6.4 — Add sorting support to task list

**What**: Add `sort` and `order` query parameters to `GET /api/v1/tasks`. Supported sort fields: `created_at`, `updated_at`, `priority`. Default: `created_at` desc. When `search` is present, default to relevance ordering (override with explicit `sort`). Propagate through `TaskFilter` to the store.
**Crates/files**: `bastion-core/src/store/sqlite.rs`, `bastion-server/src/routes/tasks.rs`, `bastion-core/src/models/task.rs`
**Acceptance criteria**:
- [x] `?sort=priority&order=desc` returns highest priority first
- [x] `?sort=created_at&order=asc` returns oldest first
- [x] Default (no sort param) returns newest first
- [x] Invalid sort field returns 422
- [x] Sort works in combination with filters

### 6.5 — Add `claimed_by` filter and task search in list

**What**: Extend `list_tasks` to support `claimed_by` filter — agents should be able to see "my tasks" by filtering on their own ID. Also ensure the `search` parameter works in `list_tasks` alongside other filters for a unified query endpoint.
**Crates/files**: `bastion-core/src/store/sqlite.rs`
**Acceptance criteria**:
- [x] `?claimed_by=<agent_id>` returns only tasks claimed by that agent
- [x] `?claimed_by=<agent_id>&status=in_progress` combines filters
- [x] `?search=auth&status=queued&specialization=backend` applies all filters simultaneously
- [x] All filters work with pagination

---

## Epic 7: RAG ✅

**Goal**: Agents can store text context and query it semantically using local embeddings. All behind the `rag` feature flag.
**Definition of done**: With `--features rag`, agents can `POST /api/v1/context` to store text, `POST /api/v1/context/query` to search semantically. `bastion context store/query` CLI commands work. Without the feature flag, context endpoints return 404.
**Status**: Complete — 7/7 tasks done, 33 RAG-specific tests passing (167 total with rag feature). Feature-gated behind `rag` Cargo feature. FastEmbed embedder with all-MiniLM-L6-v2, in-memory vector store with SQLite persistence, paragraph/sentence-aware chunking, cosine similarity search, REST endpoints (POST/GET/DELETE /context, POST /context/query), CLI commands (store/query/delete).

### 7.1 — Set up the RAG module structure and feature gate `[learning]`

**What**: Create `bastion-core/src/context/mod.rs` behind `#[cfg(feature = "rag")]`. Define the `Embedder` trait, `VectorStore` trait, `ContextService` struct, `StoreContextInput`, `ContextQuery`, `SearchResult`, and `ContextError` types. Add `fastembed` and `bytemuck` as optional dependencies. Verify `cargo check -p bastion-core` passes both with and without the `rag` feature.
**Crates/files**: `bastion-core/src/context/{mod.rs, embedder.rs, store.rs}`, `bastion-core/Cargo.toml`
**Acceptance criteria**:
- [x] `cargo check -p bastion-core` passes without `rag` feature
- [x] `cargo check -p bastion-core --features rag` passes
- [x] `Embedder` trait is defined with `embed`, `embed_batch`, `dimensions`, `model_id`
- [x] `VectorStore` trait is defined with `insert`, `search`, `delete_by_source`, `count`
- [x] Types compile and are exported from `bastion_core::context`

### 7.2 — Implement text chunking

**What**: Create `bastion-core/src/context/chunker.rs`. Implement `chunk_text(text, config) -> Vec<Chunk>` that splits text on paragraph boundaries first, then sentence boundaries, then word boundaries. Each chunk has max 512 tokens (whitespace-split), 50-token overlap with the previous chunk. Skip chunks smaller than `min_chunk_size` (64 tokens). Each `Chunk` includes the text, byte offsets, and chunk index.
**Crates/files**: `bastion-core/src/context/chunker.rs`
**Acceptance criteria**:
- [x] A 1000-word document produces multiple chunks
- [x] Each chunk is <= 512 tokens
- [x] Adjacent chunks overlap by ~50 tokens
- [x] Short text (<64 tokens) produces a single chunk
- [x] Empty text produces no chunks
- [x] Paragraph boundaries are preserved (chunks don't split mid-paragraph when possible)
- [x] Tests verify chunk content and overlap

### 7.3 — Implement FastEmbedEmbedder `[learning]`

**What**: Create `bastion-core/src/context/embedder.rs`. Implement `FastEmbedEmbedder` that wraps `fastembed::TextEmbedding` with the `all-MiniLM-L6-v2` model. The model downloads on first use and caches to `~/.cache/fastembed/`. Wrap the blocking ONNX inference in `tokio::task::spawn_blocking`. Implement both `embed` (single text) and `embed_batch` (multiple texts). Return 384-dimensional vectors.
**Crates/files**: `bastion-core/src/context/embedder.rs`
**Acceptance criteria**:
- [x] `FastEmbedEmbedder::new()` initializes (downloads model on first run)
- [x] `embed("hello world")` returns a `Vec<f32>` of length 384
- [x] `embed_batch(["a", "b"])` returns two vectors
- [x] `dimensions()` returns 384
- [x] `model_id()` returns the model name string
- [x] Similar texts produce similar embeddings (cosine similarity > 0.7)
- [x] Dissimilar texts produce distant embeddings (cosine similarity < 0.5)

**Note**: First run downloads ~90MB. Tests should be gated behind a `#[cfg(feature = "rag")]` flag.

### 7.4 — Implement MemoryVectorStore with cosine similarity

**What**: Create `bastion-core/src/context/memory_store.rs`. Implement `MemoryVectorStore` backed by `Arc<RwLock<Vec<StoredChunk>>>`. On insert, add to the vector and persist to the SQLite `context_chunks` table. On search, compute cosine similarity between the query embedding and all stored embeddings, apply optional filters (task_id, project_id), and return top-K sorted by score. Create `bastion-core/src/context/search.rs` with the `cosine_similarity(a, b) -> f32` function.
**Crates/files**: `bastion-core/src/context/{memory_store.rs, search.rs}`
**Acceptance criteria**:
- [x] Insert a chunk, search with the same text → returns it with high score
- [x] Search with unrelated text → low or no results above threshold
- [x] Filter by `task_id` narrows results correctly
- [x] Filter by `project_id` narrows results correctly
- [x] `top_k=3` returns at most 3 results
- [x] Results are sorted by descending similarity score
- [x] Cosine similarity of identical vectors = 1.0
- [x] Chunks persist to SQLite and survive store restart

### 7.5 — Implement ContextService orchestrator

**What**: Create the `ContextService` in `bastion-core/src/context/mod.rs`. `store_context` takes raw text, chunks it, embeds each chunk, and stores them. `query_context` embeds the query and searches the vector store. `get_task_context` auto-generates a query from the task's title + description. The service wires together the `Embedder`, `VectorStore`, and `ChunkConfig`.
**Crates/files**: `bastion-core/src/context/mod.rs`
**Acceptance criteria**:
- [x] `store_context` with a long document creates multiple chunks
- [x] `query_context("auth")` returns relevant chunks from previously stored auth docs
- [x] `get_task_context(task)` uses the task's title + description as the query
- [x] Results include `relevance_score` between 0.0 and 1.0
- [x] `min_relevance_score` config filters out low-quality results
- [x] Delete by task_id removes only that task's chunks

### 7.6 — Add context REST endpoints

**What**: Create `bastion-server/src/routes/context.rs` (feature-gated). Add `POST /api/v1/context` (store), `POST /api/v1/context/query` (search), `GET /api/v1/context/:id` (get single), `DELETE /api/v1/context/:id` (delete). When the `rag` feature is disabled, these routes should not be registered. Initialize the `ContextService` in `AppState` when the feature is enabled.
**Crates/files**: `bastion-server/src/routes/context.rs`, `bastion-server/src/state.rs`, `bastion-server/src/app.rs`
**Acceptance criteria**:
- [x] `POST /api/v1/context` with `{"content": "...", "project_id": "p1"}` returns 201
- [x] `POST /api/v1/context/query` with `{"query": "..."}` returns ranked results
- [x] `DELETE /api/v1/context/:id` removes the context
- [x] Without `rag` feature, context routes don't exist (404)
- [x] Auth is required for all context endpoints
- [x] Results include `relevance_score`

### 7.7 — Add context CLI commands

**What**: Wire up `bastion context store`, `bastion context query`, and `bastion context delete` CLI commands. `store` accepts `--content TEXT` or `--file PATH` (reads from file), plus `--task`, `--project`, `--type`, `--title`. `query` takes a positional query string plus scope filters. Feature-gate the commands — when built without `rag`, they print an error message.
**Crates/files**: `bastion-cli/src/commands/context.rs`
**Acceptance criteria**:
- [x] `bastion context store --file notes.md --project p1 --title "Notes"` stores context
- [x] `bastion context store --content "inline text" --task <ID>` stores inline
- [x] `bastion context query "authentication" --project p1` returns ranked results
- [x] `bastion context delete <ID>` removes the entry
- [x] Without `rag` feature, commands print "RAG module not enabled" and exit 1
- [x] Output respects `--format` flag

---

## Epic 8: Frontend & Deploy ✅

**Goal**: A minimal web dashboard for monitoring, SSE for real-time updates, Docker image, and galaxy-map migration.
**Definition of done**: Navigating to `http://localhost:3000/` shows a dashboard with task counts. The kanban board updates in real-time via SSE. `docker build` produces a working image. `bastion migrate-from-galaxy-map` imports data.
**Status**: Complete — 8/8 tasks done, 134 tests passing. bastion-web crate with askama templates, rust-embed static assets (Pico CSS, HTMX, SortableJS), dashboard with stats, kanban board with drag-and-drop, task detail with inline editing, agent list, audit log with HTMX filtering, config viewer, SSE event stream, Dockerfile with multi-stage build, docker-compose, galaxy-map migration CLI command.

### 8.1 — Set up bastion-web with rust-embed and askama base layout `[learning]`

**What**: Configure `bastion-web` with `rust-embed` for static assets and `askama` for templates. Download Pico CSS, HTMX, and the HTMX SSE extension into `static/`. Create `base.html` template with nav bar (Dashboard, Board, Agents, Audit, Config links), HTMX setup, and SSE connection. Create a dummy `DashboardTemplate` that extends base. Add a `GET /` route in `bastion-web/src/routes.rs` and wire it into the server's router. Serve static files at `/static/*`.
**Crates/files**: `bastion-web/src/{lib.rs, routes.rs, templates.rs}`, `bastion-web/templates/{base.html, dashboard.html}`, `bastion-web/static/`
**Acceptance criteria**:
- [x] `http://localhost:3000/` returns an HTML page with the nav bar
- [x] `http://localhost:3000/static/pico.min.css` serves the CSS file
- [x] `http://localhost:3000/static/htmx.min.js` serves HTMX
- [x] The page is styled (Pico CSS is loaded)
- [x] In release mode, assets are embedded in the binary
- [x] In debug mode, assets are served from disk (for hot reload)

### 8.2 — Implement the dashboard view

**What**: Build out `dashboard.html` to show: total task count, counts by status (as a summary grid), number of active agents, and a list of 20 most recent audit entries. Create the `DashboardTemplate` struct with these fields. The route handler queries the store for stats, agent count, and recent audit entries.
**Crates/files**: `bastion-web/src/{routes.rs, templates.rs}`, `bastion-web/templates/dashboard.html`
**Acceptance criteria**:
- [x] Dashboard shows task counts grouped by status
- [x] Active agent count is displayed
- [x] Recent activity list shows the 20 most recent audit entries
- [x] Empty state (no data) renders gracefully
- [x] Page loads in under 100ms

### 8.3 — Implement the kanban board view

**What**: Create `board.html` with columns for each status. Each column lists its tasks as cards (partial template `task_card.html`). Add project and specialization dropdown filters using HTMX (`hx-get="/board?project=X" hx-target="#board-content"`). Implement task status changes via drag-and-drop using SortableJS — on drop, fire `PATCH /api/v1/tasks/:id` with the new status column via HTMX.
**Crates/files**: `bastion-web/templates/{board.html, partials/task_card.html}`, `bastion-web/src/{routes.rs, templates.rs}`, `bastion-web/static/app.js`
**Acceptance criteria**:
- [x] `http://localhost:3000/board` shows columns for each configured status
- [x] Each task appears as a card in its status column
- [x] Filter dropdowns update the board via HTMX (no full page reload)
- [x] Dragging a card between columns sends a PATCH request to update status
- [x] Invalid transitions are rejected and the card snaps back
- [x] Cards show title, priority, specialization, and blocked indicator

### 8.4 — Implement task detail and agent views

**What**: Create `task_detail.html` showing all task fields, metadata (formatted JSON), and the task's audit trail. Create `agents.html` showing a table of all agents with name, role, specializations, active status, and last seen time. Add routes `GET /tasks/:id` and `GET /agents`. Task detail allows inline editing of title and status via HTMX `hx-patch`.
**Crates/files**: `bastion-web/templates/{task_detail.html, agents.html, partials/agent_row.html}`, `bastion-web/src/{routes.rs, templates.rs}`
**Acceptance criteria**:
- [x] `http://localhost:3000/tasks/:id` shows full task details
- [x] Metadata is displayed as formatted JSON
- [x] Audit trail for the task is listed chronologically
- [x] `http://localhost:3000/agents` shows all agents in a table
- [x] Inline editing of task status works (HTMX swap)
- [x] Non-existent task shows a 404 page

### 8.5 — Implement SSE event stream

**What**: Create `bastion-server/src/sse.rs` with a `GET /api/v1/events` handler that returns an SSE stream. Use `axum::response::sse::Sse` backed by a `BroadcastStream` from the `EventBus`. Send keep-alive pings every 15 seconds. On `Lagged` error, send a "refresh" event. Add a small JS snippet in `app.js` that listens for SSE events and uses HTMX to refresh relevant page sections.
**Crates/files**: `bastion-server/src/sse.rs`, `bastion-server/src/app.rs`, `bastion-web/static/app.js`
**Acceptance criteria**:
- [x] `curl http://localhost:3000/api/v1/events` receives SSE events as tasks are modified
- [x] Creating a task via API triggers a `task_created` event in the stream
- [x] Dashboard task counts update without page refresh when tasks change
- [x] Kanban board cards move/appear/disappear in real-time
- [x] Keep-alive pings prevent connection timeouts
- [x] Multiple browser tabs each receive events independently

### 8.6 — Implement audit and config views

**What**: Create `audit.html` with a filterable, paginated table of audit entries. Filters use HTMX for dynamic updates (agent dropdown, action type dropdown, date picker). Create `config.html` as a read-only display of the current server config (statuses with transitions, specializations). Add `GET /audit` and `GET /config` routes.
**Crates/files**: `bastion-web/templates/{audit.html, config.html, partials/audit_entry.html}`, `bastion-web/src/{routes.rs, templates.rs}`
**Acceptance criteria**:
- [x] `http://localhost:3000/audit` shows paginated audit entries
- [x] Filter controls update the table via HTMX
- [x] Pagination works (next/previous links)
- [x] `http://localhost:3000/config` shows status definitions and specializations
- [x] Config view is read-only (no edit controls)

### 8.7 — Create Dockerfile and docker-compose

**What**: Write a multi-stage `Dockerfile` (build with `rust:1.94-slim-bookworm`, runtime with `debian:bookworm-slim`). Create a non-root `bastion` user. Expose port 3000. Add a health check. Write `docker-compose.yml` with a volume for data persistence. Test that `docker build . && docker run` starts the server and serves the health endpoint.
**Crates/files**: `Dockerfile`, `docker-compose.yml`
**Acceptance criteria**:
- [x] `docker build -t bastion .` completes successfully
- [x] `docker run -p 3000:3000 bastion` starts the server
- [x] `curl http://localhost:3000/api/v1/health` returns 200
- [x] Container runs as non-root user
- [x] Data persists across container restarts via volume
- [x] `docker compose up` works with the compose file

### 8.8 — Implement galaxy-map migration command

**What**: Add `bastion migrate-from-galaxy-map --db-path <PATH>` CLI command. Open galaxy-map's `board.db` in read-only mode. Read all tasks from its `tasks` table. Map status values to Bastion's configured statuses (exact key match, fallback to `backlog` with a warning). Insert tasks into Bastion's database preserving IDs and timestamps. Create a bootstrap admin agent. Print a migration report with counts and warnings.
**Crates/files**: `bastion-cli/src/commands/migrate.rs`
**Acceptance criteria**:
- [x] Reads tasks from galaxy-map's SQLite `board.db`
- [x] Maps known statuses correctly (queued→queued, done→done, etc.)
- [x] Unknown statuses map to `backlog` with a warning in the report
- [x] Task IDs, titles, descriptions, metadata, blocked_by, and timestamps are preserved
- [x] Creates a bootstrap admin agent and prints the API key
- [x] Migration report shows total imported, mapped, and warnings
- [x] Running against a non-existent file gives a clear error message
