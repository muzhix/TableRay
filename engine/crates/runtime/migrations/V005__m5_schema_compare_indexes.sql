-- TableRay V005: Schema compare snapshot and migration plan lookup indexes (M5-10)
-- Immutable once merged; never edit V001..V004.

CREATE INDEX IF NOT EXISTS idx_schema_snapshots_captured_at
    ON schema_snapshots(captured_at DESC);

CREATE INDEX IF NOT EXISTS idx_change_plans_kind_created
    ON change_plans(plan_kind, created_at DESC);
