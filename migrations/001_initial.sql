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
