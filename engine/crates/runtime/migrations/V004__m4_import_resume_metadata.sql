-- TableRay Local SQLite Schema V004 (M4 structured import resume metadata).
-- Keeps `execution_receipts.verification_guide` strictly human-readable for Task Center UI.

CREATE TABLE IF NOT EXISTS import_resume_metadata (
    task_id      TEXT PRIMARY KEY,
    payload_json TEXT NOT NULL,
    updated_at   TEXT NOT NULL,
    FOREIGN KEY (task_id) REFERENCES task_jobs(task_id) ON DELETE CASCADE
);
