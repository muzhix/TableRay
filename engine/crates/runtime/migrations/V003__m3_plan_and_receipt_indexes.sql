-- TableRay Local SQLite Schema V003 (Immutable once shipped; append V004+ for future changes).
-- Adds M3 lookup indexes and DB-level single-execution idempotency guard for change plans.

CREATE INDEX IF NOT EXISTS idx_change_plans_status_time
    ON change_plans(plan_kind, plan_status, created_at DESC);

CREATE UNIQUE INDEX IF NOT EXISTS idx_task_jobs_unique_plan_id
    ON task_jobs(plan_id)
    WHERE plan_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_execution_receipts_task_step
    ON execution_receipts(task_id, step_index ASC, recorded_at ASC);
