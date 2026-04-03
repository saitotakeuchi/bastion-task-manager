-- Agent feedback for missing features and improvement suggestions
CREATE TABLE IF NOT EXISTS feedback (
    id          TEXT PRIMARY KEY NOT NULL,
    agent_id    TEXT,
    category    TEXT NOT NULL DEFAULT 'feature_request',
    message     TEXT NOT NULL,
    created_at  TEXT NOT NULL
);

CREATE INDEX idx_feedback_category ON feedback(category);
CREATE INDEX idx_feedback_created_at ON feedback(created_at);
