-- Mobile M6 Task 6.1: on the phone the daily model work (day summaries, memory inference) is
-- counted apart from the backup, under its own job type. SQLite cannot change a CHECK, so the
-- table is made again with its rows.
CREATE TABLE job_run_new (
  job_type        TEXT PRIMARY KEY CHECK (job_type IN ('daily_maintenance', 'weekly_report', 'backup', 'daily_model')),
  last_success_at TEXT,
  last_attempt_at TEXT,
  last_error      TEXT,
  attempts        INTEGER NOT NULL DEFAULT 0
);
INSERT INTO job_run_new (job_type, last_success_at, last_attempt_at, last_error, attempts)
  SELECT job_type, last_success_at, last_attempt_at, last_error, attempts FROM job_run;
DROP TABLE job_run;
ALTER TABLE job_run_new RENAME TO job_run;
