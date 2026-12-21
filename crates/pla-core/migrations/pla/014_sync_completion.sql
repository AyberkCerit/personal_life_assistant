-- M5 Task 5.11: every completion and reopening of a task, with its clock, so the earliest
-- completion since the last reopening wins on every device whatever order the logs arrive in.
CREATE TABLE sync_completion (
    task_id TEXT NOT NULL,
    hlc TEXT NOT NULL,
    -- NULL: the task was opened again
    completed_at TEXT,
    PRIMARY KEY (task_id, hlc)
) WITHOUT ROWID;
