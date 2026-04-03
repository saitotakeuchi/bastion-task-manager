# Bastion — Security Audit & Code Review

**Date**: 2026-04-02
**Scope**: Full codebase review post-Epic completion (all 8 epics, 53/53 tasks)

## Summary

Bastion has a solid architectural foundation with good trait abstractions, correct use of argon2id for key storage, and proper async patterns. However, the codebase has **two critical security vulnerabilities** — SQL injection in search queries and an unauthenticated SSE endpoint that leaks all system events — that must be fixed before any deployment. Beyond those, the code suffers from missing input validation across the board, an overly permissive CORS policy, and a race condition in the claim logic that doesn't match the documented design. Confidence level: high — every source file was read.

---

## Critical Issues

### C1. SQL Injection in Search Queries

**Files**: `crates/bastion-core/src/store/sqlite.rs:223-237`, `:489-496`

User-supplied search strings are interpolated directly into SQL using `format!()` with only single-quote escaping (`replace('\'', "''")`):

```rust
format!(
    "SELECT *, CASE
        WHEN LOWER(title) = LOWER('{}') THEN 3
        WHEN LOWER(title) LIKE LOWER('{}') THEN 2
        ...
     FROM tasks WHERE (LOWER(title) LIKE LOWER('{}') ...)",
    search.replace('\'', "''"),
    pattern.replace('\'', "''"),
    ...
)
```

Manual escaping is insufficient. An attacker can inject SQL through the `search` query parameter via the REST API (`GET /api/v1/tasks?search=...`) or CLI (`bastion task search ...`). The same pattern appears in `count_tasks()` at line 489.

All other queries in the file correctly use `?` bind parameters. Only the search path is vulnerable.

**Fix**: Rewrite the search query to use bind parameters. The `CASE` expression can use `?` placeholders — SQLx supports them in CASE/WHEN clauses. Example:

```rust
let mut query = sqlx::query(
    "SELECT *, CASE
        WHEN LOWER(title) = LOWER(?) THEN 3
        WHEN LOWER(title) LIKE LOWER(?) THEN 2
        WHEN LOWER(description) LIKE LOWER(?) THEN 1
        ELSE 0
     END AS relevance
     FROM tasks WHERE (LOWER(title) LIKE LOWER(?) OR LOWER(description) LIKE LOWER(?))"
).bind(&search).bind(&pattern).bind(&pattern).bind(&pattern).bind(&pattern);
```

---

### C2. Unauthenticated SSE Endpoint Leaks All Events

**Files**: `crates/bastion-server/src/app.rs:96`, `crates/bastion-server/src/sse.rs:11-39`

The `/api/v1/events` SSE endpoint is in the `public` router group, meaning it requires **no authentication**:

```rust
// app.rs:94-96
let public = Router::new()
    .route("/health", get(routes::health::health))
    .route("/events", get(crate::sse::events))  // <-- No auth
```

Any network client can subscribe and receive real-time `TaskCreated`, `TaskUpdated`, `TaskDeleted`, `TaskClaimed`, and `AgentRegistered` events. Events include full serialized data (task titles, descriptions, metadata, agent names, specializations). This is an information disclosure vulnerability that completely bypasses the authentication model.

**Fix**: Move `/events` from the `public` router to the `authenticated` router. Optionally filter events based on the authenticated agent's role.

---

### C3. Race Condition in Atomic Task Claiming

**Files**: `crates/bastion-core/src/store/sqlite.rs:585-663`, `:665-758`

The backlog and comments state `BEGIN IMMEDIATE` is used for claim atomicity, but the actual code uses `pool.begin()` which starts a **deferred** transaction. The `SELECT 1` at line 591 acquires only a shared lock, not a write lock:

```rust
// Comment says BEGIN IMMEDIATE, code does BEGIN DEFERRED
let mut tx = self.pool.begin().await.map_err(BastionError::Database)?;
sqlx::query("SELECT 1")  // This does NOT force a write lock
    .execute(&mut *tx).await...;
```

With SQLite WAL mode and a connection pool (`max_connections: 5`), two concurrent claims can both read the task as unclaimed, both pass validation, and then the second UPDATE may succeed after the first commits — resulting in a **double claim**. The risk depends on SQLite's busy timeout configuration (not explicitly set in the code).

Additionally, the UPDATE at line 639 has no guard clause:

```rust
sqlx::query("UPDATE tasks SET status = 'in_progress', claimed_by = ?, updated_at = ? WHERE id = ?")
```

It should include `AND status = 'queued' AND claimed_by IS NULL` and check `rows_affected == 1`.

**Fix** (either):
- Use `sqlx::query("BEGIN IMMEDIATE").execute(&pool)` to start an exclusive transaction, OR
- Add `WHERE id = ? AND status = 'queued' AND claimed_by IS NULL` to the UPDATE and verify `rows_affected == 1`, returning `AlreadyClaimed` if 0

---

## High Priority

### H1. Web UI Fully Unauthenticated

**File**: `crates/bastion-server/src/app.rs:104-118`

All web frontend routes (`/`, `/board`, `/tasks/{id}`, `/agents`, `/audit`, `/config`) are served without any authentication. The web UI directly queries the `SqliteTaskStore` and renders all tasks, agent names, audit logs, and system configuration.

If the server is network-accessible, anyone can view all data. The API routes are properly gated, but the web UI bypasses this entirely.

**Fix**: Either add auth middleware to the web router, or document clearly in deployment guides that the web UI must sit behind a reverse proxy with authentication.

---

### H2. CORS Allows Any Origin

**File**: `crates/bastion-server/src/app.rs:16-19`

```rust
let cors = CorsLayer::new()
    .allow_origin(Any)
    .allow_methods(Any)
    .allow_headers(Any);
```

Combined with API key auth via `X-Api-Key` header, this enables cross-origin attacks from any website. If an agent's API key is stored in a browser context (e.g., a browser extension or web client), any website can make authenticated cross-origin requests.

**Fix**: Configure allowed origins from `AppConfig`. Default to restrictive. `Any` should only be available as an opt-in for development.

---

### H3. Database Error Messages Leak Internals to API Clients

**Files**: `crates/bastion-core/src/error.rs:44`, `crates/bastion-server/src/error.rs:87`

`BastionError::Database(#[from] sqlx::Error)` wraps raw SQLx errors, and the `IntoResponse` impl at `error.rs:87` calls `self.inner.to_string()`, which serializes the raw database error (including table names, query fragments, constraint names) into the API response JSON.

```rust
message: self.inner.to_string(),  // For Database variant: "Database error: <raw sqlx error>"
```

**Fix**: Map `BastionError::Database` to a generic message in the response layer:

```rust
BastionError::Database(ref e) => {
    tracing::error!("Database error: {}", e);  // Log full detail
    "A database error occurred".to_string()     // Return generic message
}
```

---

### H4. No Input Validation on Task/Agent Creation

**Files**: `crates/bastion-core/src/models/task.rs:38-49`, `crates/bastion-server/src/routes/agents.rs:18-22`

`CreateTask`, `UpdateTask`, `RegisterRequest`, and `CreatePlanRequest` have zero validation:

- `title` can be empty string or megabytes of text
- `description` and `metadata` are unbounded (potential DoS via oversized payloads)
- `priority` has no range limits (accepts `i32::MIN` to `i32::MAX`)
- `project_id` has no length or format constraints
- `blocked_by` allows self-references (task blocks itself)
- Agent `name` has no constraints

Axum does not enforce a default body size limit — a 1GB JSON payload will be fully parsed into memory.

**Fix**: Add validation in the route handlers or as a middleware:
- Title: 1-500 chars, non-empty after trim
- Description: max 50,000 chars
- Metadata: max 1MB serialized
- Priority: 0-100
- project_id: max 255 chars, alphanumeric + hyphens
- Add body size limit middleware (e.g., `tower_http::limit::RequestBodyLimitLayer`)

---

### H5. Registration Token Not Compared in Constant Time

**File**: `crates/bastion-server/src/routes/agents.rs:39`

```rust
(Some(provided), Some(expected)) if provided == expected => {}
```

The `==` string comparison on registration tokens is not constant-time. A timing side-channel could allow an attacker to recover the registration token byte-by-byte.

**Fix**: Use `subtle::ConstantTimeEq` or compare SHA-256 hashes of both values.

---

### H6. `SqliteTaskStore.pool` Is Public — Breaks Layer Boundaries

**File**: `crates/bastion-core/src/store/sqlite.rs:14`

```rust
pub struct SqliteTaskStore {
    pub pool: SqlitePool,  // <-- pub
```

The server crate exploits this in `routes/agents.rs:168`:

```rust
q.execute(&state.store.pool).await
```

This bypasses the `TaskStore` trait entirely, writing directly to the database. The `update_agent` handler constructs raw SQL and executes against the pool, circumventing any audit logging, event publishing, or validation in the store layer.

**Fix**: Make `pool` private (`pub(crate)` at most). Add `update_agent` to the `TaskStore` trait and route through the proper store method.

---

## Medium Priority

### M1. Blocked Filter Applied Post-Query — Pagination Mismatch

**File**: `crates/bastion-core/src/store/sqlite.rs:303-306`

```rust
// Apply blocked filter post-computation
if let Some(blocked) = filter.blocked {
    tasks.retain(|t| t.is_blocked == blocked);
}
```

The `blocked` filter runs **after** the SQL query (including `LIMIT`/`OFFSET`). If you request `?blocked=true&limit=25`, the query fetches 25 tasks from the DB, then filters in-memory. You may get fewer than 25 results, and the `total` count from `count_tasks()` will be wrong.

**Fix**: Either compute blocked status in SQL (join against blocker statuses and terminal status list), or document this as a known limitation, or fetch all matching rows and paginate in-memory.

---

### M2. 18 `.unwrap()` Calls in Production Store Code

**File**: `crates/bastion-core/src/store/sqlite.rs` (lines 1-1409, non-test)

Key locations:
| Line | Code | Risk |
|------|------|------|
| 96 | `serde_json::to_string(&...).unwrap()` | Serialization panic |
| 100 | `serde_json::to_string(m).unwrap()` | Serialization panic |
| 130 | `id.parse::<Ulid>().unwrap()` | Low risk (self-generated) |
| 220 | `filter.search.as_ref().unwrap()` | Low risk (guarded by `has_search`) |
| 430, 434, 556, 795, 944, 948, 952, 985, 1057, 1072, 1199, 1202, 1203 | Various serialization unwraps | Serialization panics |

Additionally, `crates/bastion-core/src/auth/api_key.rs:32` uses `.expect("failed to hash key")` in `hash_key_for_storage()`. An argon2 failure would crash the entire server.

**Fix**: Replace with `map_err(|e| BastionError::Internal(...))` and propagate. The serialization ones are very unlikely to fail for valid `serde_json::Value` inputs, but a well-typed API should still handle them.

---

### M3. No Rate Limiting on Authentication or Registration

**File**: `crates/bastion-server/src/middleware/auth.rs`

There is no rate limiting on:
- API key authentication attempts (brute force)
- Registration token attempts
- Any endpoint

Argon2 verification is CPU-intensive, so rapid auth attempts can also serve as a CPU DoS.

**Fix**: Add `tower_governor` or a similar rate-limiting middleware. At minimum, limit auth failures per IP.

---

### M4. No Circular Dependency Prevention

**Files**: `crates/bastion-core/src/store/sqlite.rs` (create_task, update_task), `crates/bastion-core/src/engine/dependencies.rs`

A task can be created with `blocked_by: [own_id]` (self-reference) or chains like A→B→C→A can be created. The architecture document notes "Circular references don't cause infinite loops (they just mean both are blocked)" but doesn't prevent them. Circular dependencies create permanently blocked tasks that can never be claimed.

**Fix**: Add cycle detection in `create_task` and `update_task` when `blocked_by` is modified. For self-references, reject at validation time.

---

### M5. Audit Logging Failures Silently Ignored

**File**: `crates/bastion-core/src/store/sqlite.rs` (audit helper)

The `audit()` helper method (which calls `log_audit`) silently discards errors:

```rust
let _ = self.log_audit(entry).await;
```

If audit logging fails (e.g., disk full, DB locked), mutations succeed but leave no audit trail. For a "security-first" product, this is a gap.

**Fix**: At minimum, log the error with `tracing::error!`. Consider making audit failure a hard error for security-sensitive operations (agent creation, key rotation).

---

### M6. `get_agent` Called Outside Transaction During Claim

**File**: `crates/bastion-core/src/store/sqlite.rs:634`

```rust
let agent = self.get_agent(agent_id).await?  // Uses self.pool, not tx
```

Within `claim_task_by_id`, the agent lookup uses `self.pool` directly rather than the transaction context (`tx`). If an agent is deactivated between the auth middleware check and this point, the claim still proceeds with stale agent data.

**Fix**: Query the agent within the transaction using `&mut *tx`.

---

### M7. Dead Code in Server

**File**: `crates/bastion-server/src/response.rs:17` — `ApiResponse::created()` is never used (confirmed by clippy).

**File**: `crates/bastion-server/src/routes/projects.rs:18` — `CreatePlanRequest.title` field is never read.

---

## Low Priority

### L1. Clippy Warnings (7 total)

`cargo clippy -- -W clippy::all` reports:

- 4 warnings in `bastion-core`: collapsible `if`, needless borrows (3×)
- 2 warnings in `bastion-web`: needless borrows for `serde_json::to_value`
- 1 warning in `bastion-cli`: complex type in `migrate.rs:49` (9-element tuple)

All auto-fixable with `cargo clippy --fix`.

---

### L2. Health Check Does Not Verify Database Connectivity

**File**: `crates/bastion-server/src/routes/health.rs`

The health endpoint returns `{"status": "healthy"}` without checking database connectivity. A deployment could report healthy while the database is unreachable.

**Fix**: Execute a `SELECT 1` against the pool in the health handler.

---

### L3. Chunker Byte Offsets Hardcoded to Zero

**File**: `crates/bastion-core/src/context/chunker.rs` (emit_chunk function)

`byte_start` is always 0 and `byte_end` equals the chunk text length. These fields are meaningless. This only affects the RAG feature and is cosmetic.

---

### L4. `cargo audit` Not Available

`cargo audit` is not installed in the development environment. It should be added to CI/CD to catch known dependency vulnerabilities. The project has 537 transitive dependencies.

---

## Architecture Drift

| Area | ARCHITECTURE.md Says | Actual Code | Action |
|------|---------------------|-------------|--------|
| **BEGIN IMMEDIATE** | Claim operations use `BEGIN IMMEDIATE` for write lock | `pool.begin()` starts a DEFERRED transaction; `SELECT 1` does not acquire a write lock | **Fix code** — use `BEGIN IMMEDIATE` or add guard clause to UPDATE |
| **TaskStore trait** | All consumers go through `TaskStore` trait | `routes/agents.rs:161-171` bypasses the trait, executing raw SQL directly against `store.pool` | **Fix code** — add `update_agent` to the trait |
| **store/mod.rs** | Architecture lists `store/mod.rs` defining the `TaskStore` trait | The `TaskStore` trait is not defined as a trait — `SqliteTaskStore` is used directly everywhere; no trait abstraction exists in the codebase | **Update doc** — the current design uses the concrete type directly, which is pragmatic for a single-backend system |
| **error.rs** | Listed as a separate file | `error.rs` exists at `bastion-core/src/error.rs` as documented | Matches |
| **events.rs** | `ServerEvent` includes `TaskCompleted` variant | Implemented as documented | Matches |
| **config files** | `bastion.toml` at repo root, `config/bastion.example.toml` | `bastion.toml` exists; `config/` directory not checked | Verify config dir |
| **SSE auth** | "All endpoints except `GET /api/v1/health` require the `X-Api-Key` header" | `/api/v1/events` (SSE) and `/api/v1/agents/register` also bypass auth | **Fix code** — SSE needs auth; registration is intentionally public (doc should note this) |
| **Web auth** | Not explicitly specified in architecture | Web UI routes are fully unauthenticated | **Update doc** — document the security model for the web UI |
| **Blocked filter** | Listed as a query parameter | Applied post-query, affecting pagination accuracy | **Update doc** or fix implementation |

---

## Dependency Review

### cargo audit

Not installed. Install with `cargo install cargo-audit` and run in CI.

### Version Pinning

Dependencies in `Cargo.toml` use **caret version ranges** (e.g., `sqlx = "0.8"`, `axum = "0.8"`, `argon2 = "0.5"`). This is standard Rust practice — `Cargo.lock` pins exact versions for reproducible builds. The lock file contains 537 transitive dependencies.

Key dependency versions (from workspace Cargo.toml):
- `sqlx 0.8` — current stable
- `axum 0.8` — current stable
- `argon2 0.5` — current stable
- `tokio 1` — current stable
- `tower-http 0.6` — current stable

### Unnecessary Dependencies

- `atty = "0.2"` is listed but `atty` is deprecated in favor of `std::io::IsTerminal` (stabilized in Rust 1.70). Should be replaced.
- `bytemuck = "1"` is listed under RAG but not verified as necessary — `fastembed` may handle its own byte casting.
- `rand = "0.8"` — version 0.9 is available; 0.8 is still maintained.

### Attack Surface

537 transitive dependencies is moderate for a Rust web project. The largest attack surface contributors are `fastembed` (ML inference) and `reqwest` (HTTP client), both behind the `rag` feature flag and not compiled by default.

---

## Recommendations

**Ordered by impact — each item directly addresses a finding above.**

1. **Fix SQL injection in search** (C1): Replace `format!()` query construction in `list_tasks` and `count_tasks` with parameterized bind queries. This is a ~30 line change and the highest-severity issue.

2. **Authenticate the SSE endpoint** (C2): Move `/events` to the `authenticated` router in `app.rs`. Single-line change. Consider filtering events by agent role.

3. **Fix claim atomicity** (C3): Either use `BEGIN IMMEDIATE` transactions via raw SQL, or add `WHERE status = 'queued' AND claimed_by IS NULL` to the claim UPDATE and check `rows_affected`. Also move the `get_agent` call inside the transaction.

4. **Add request body size limits and input validation** (H4): Add `RequestBodyLimitLayer::new(1_048_576)` (1MB) to the router. Add validation for string lengths and numeric ranges on `CreateTask`, `UpdateTask`, and `RegisterRequest`.

5. **Restrict CORS and address web UI auth** (H2, H1): Configure CORS from `AppConfig` with explicit allowed origins. For the web UI, either add auth or add prominent documentation that it must be deployed behind a proxy with authentication.
