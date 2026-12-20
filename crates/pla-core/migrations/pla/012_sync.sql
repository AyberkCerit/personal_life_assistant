-- Sync between devices (Android spec §9, M5 plan Task 5.2). Nothing here changes behaviour while
-- sync is off: the triggers write only when `sync_state` holds an `enabled` row.

-- enabled: sync is on; muted: other devices' entries are being applied (no echo); hlc: the clock.
CREATE TABLE sync_state (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

-- This device's changes not yet written to its log. `fields_json` maps a synced column to a
-- one-element array holding its new value ([null] when cleared); `block` is the block's signature
-- [note_path, text_hash], never its local id (§9.4-1).
CREATE TABLE sync_outbox (
  seq         INTEGER PRIMARY KEY AUTOINCREMENT,
  tbl         TEXT NOT NULL,
  row_id      TEXT NOT NULL,
  op          TEXT NOT NULL CHECK (op IN ('upsert', 'delete')),
  fields_json TEXT NOT NULL,
  at          TEXT NOT NULL
);

-- The clock of the last write to each synced field (per-field last-writer-wins); field '__deleted'
-- is a tombstone.
CREATE TABLE sync_field_clock (
  tbl    TEXT NOT NULL,
  row_id TEXT NOT NULL,
  field  TEXT NOT NULL,
  hlc    TEXT NOT NULL,
  PRIMARY KEY (tbl, row_id, field)
) WITHOUT ROWID;

-- Other devices' entries already applied (idempotent apply).
CREATE TABLE sync_applied (
  event_id   TEXT PRIMARY KEY,
  applied_at TEXT NOT NULL
) WITHOUT ROWID;

-- Entries whose block has not reached this device yet; applied once the note is indexed.
CREATE TABLE sync_pending (
  event_id   TEXT PRIMARY KEY,
  line       TEXT NOT NULL,
  block_note TEXT,
  block_hash TEXT,
  queued_at  TEXT NOT NULL
);
CREATE INDEX sync_pending_block ON sync_pending (block_note, block_hash);

-- How far each of the other devices' log files has been read (bytes, always at a line end).
CREATE TABLE sync_cursor (
  device_id TEXT NOT NULL,
  file      TEXT NOT NULL,
  offset    INTEGER NOT NULL,
  PRIMARY KEY (device_id, file)
) WITHOUT ROWID;

-- task
CREATE TRIGGER sync_task_insert AFTER INSERT ON task WHEN EXISTS (SELECT 1 FROM sync_state WHERE key = 'enabled') AND NOT EXISTS (SELECT 1 FROM sync_state WHERE key = 'muted')
BEGIN
  INSERT INTO sync_outbox (tbl, row_id, op, fields_json, at)
  VALUES ('task', NEW.task_id, 'upsert', json_object(
    'title', json_array(NEW.title),
    'details', json_array(NEW.details),
    'date', json_array(NEW.date),
    'time', json_array(NEW.time),
    'notify_at', json_array(NEW.notify_at),
    'status', json_array(NEW.status),
    'origin', json_array(NEW.origin),
    'block', json_array(json((SELECT json_array(note_path, text_hash) FROM block WHERE block_id = NEW.block_id))),
    'item_signature', json_array(NEW.item_signature),
    'user_modified', json_array(NEW.user_modified),
    'completed_at', json_array(NEW.completed_at),
    'created_at', json_array(NEW.created_at),
    'updated_at', json_array(NEW.updated_at),
    'routine_id', json_array(NEW.routine_id),
    'routine_date', json_array(NEW.routine_date),
    'superseded_by', json_array(NEW.superseded_by)
  ), strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
END;
CREATE TRIGGER sync_task_update AFTER UPDATE ON task WHEN EXISTS (SELECT 1 FROM sync_state WHERE key = 'enabled') AND NOT EXISTS (SELECT 1 FROM sync_state WHERE key = 'muted')
BEGIN
  INSERT INTO sync_outbox (tbl, row_id, op, fields_json, at)
  SELECT 'task', NEW.task_id, 'upsert', f, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
  FROM (SELECT json_patch('{}', json_object(
    'title', json(CASE WHEN NEW.title IS NOT OLD.title THEN json_array(NEW.title) END),
    'details', json(CASE WHEN NEW.details IS NOT OLD.details THEN json_array(NEW.details) END),
    'date', json(CASE WHEN NEW.date IS NOT OLD.date THEN json_array(NEW.date) END),
    'time', json(CASE WHEN NEW.time IS NOT OLD.time THEN json_array(NEW.time) END),
    'notify_at', json(CASE WHEN NEW.notify_at IS NOT OLD.notify_at THEN json_array(NEW.notify_at) END),
    'status', json(CASE WHEN NEW.status IS NOT OLD.status THEN json_array(NEW.status) END),
    'origin', json(CASE WHEN NEW.origin IS NOT OLD.origin THEN json_array(NEW.origin) END),
    'block', json(CASE WHEN NEW.block_id IS NOT OLD.block_id THEN json_array(json((SELECT json_array(note_path, text_hash) FROM block WHERE block_id = NEW.block_id))) END),
    'item_signature', json(CASE WHEN NEW.item_signature IS NOT OLD.item_signature THEN json_array(NEW.item_signature) END),
    'user_modified', json(CASE WHEN NEW.user_modified IS NOT OLD.user_modified THEN json_array(NEW.user_modified) END),
    'completed_at', json(CASE WHEN NEW.completed_at IS NOT OLD.completed_at THEN json_array(NEW.completed_at) END),
    'created_at', json(CASE WHEN NEW.created_at IS NOT OLD.created_at THEN json_array(NEW.created_at) END),
    'updated_at', json(CASE WHEN NEW.updated_at IS NOT OLD.updated_at THEN json_array(NEW.updated_at) END),
    'routine_id', json(CASE WHEN NEW.routine_id IS NOT OLD.routine_id THEN json_array(NEW.routine_id) END),
    'routine_date', json(CASE WHEN NEW.routine_date IS NOT OLD.routine_date THEN json_array(NEW.routine_date) END),
    'superseded_by', json(CASE WHEN NEW.superseded_by IS NOT OLD.superseded_by THEN json_array(NEW.superseded_by) END)
  )) AS f)
  WHERE f <> '{}';
END;
CREATE TRIGGER sync_task_delete AFTER DELETE ON task WHEN EXISTS (SELECT 1 FROM sync_state WHERE key = 'enabled') AND NOT EXISTS (SELECT 1 FROM sync_state WHERE key = 'muted')
BEGIN
  INSERT INTO sync_outbox (tbl, row_id, op, fields_json, at)
  VALUES ('task', OLD.task_id, 'delete', '{}', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
END;

-- metric_record
CREATE TRIGGER sync_metric_record_insert AFTER INSERT ON metric_record WHEN EXISTS (SELECT 1 FROM sync_state WHERE key = 'enabled') AND NOT EXISTS (SELECT 1 FROM sync_state WHERE key = 'muted')
BEGIN
  INSERT INTO sync_outbox (tbl, row_id, op, fields_json, at)
  VALUES ('metric_record', NEW.metric_id, 'upsert', json_object(
    'type', json_array(NEW.type),
    'value_json', json_array(NEW.value_json),
    'unit', json_array(NEW.unit),
    'date', json_array(NEW.date),
    'origin', json_array(NEW.origin),
    'block', json_array(json((SELECT json_array(note_path, text_hash) FROM block WHERE block_id = NEW.block_id))),
    'item_signature', json_array(NEW.item_signature),
    'user_modified', json_array(NEW.user_modified),
    'created_at', json_array(NEW.created_at)
  ), strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
END;
CREATE TRIGGER sync_metric_record_update AFTER UPDATE ON metric_record WHEN EXISTS (SELECT 1 FROM sync_state WHERE key = 'enabled') AND NOT EXISTS (SELECT 1 FROM sync_state WHERE key = 'muted')
BEGIN
  INSERT INTO sync_outbox (tbl, row_id, op, fields_json, at)
  SELECT 'metric_record', NEW.metric_id, 'upsert', f, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
  FROM (SELECT json_patch('{}', json_object(
    'type', json(CASE WHEN NEW.type IS NOT OLD.type THEN json_array(NEW.type) END),
    'value_json', json(CASE WHEN NEW.value_json IS NOT OLD.value_json THEN json_array(NEW.value_json) END),
    'unit', json(CASE WHEN NEW.unit IS NOT OLD.unit THEN json_array(NEW.unit) END),
    'date', json(CASE WHEN NEW.date IS NOT OLD.date THEN json_array(NEW.date) END),
    'origin', json(CASE WHEN NEW.origin IS NOT OLD.origin THEN json_array(NEW.origin) END),
    'block', json(CASE WHEN NEW.block_id IS NOT OLD.block_id THEN json_array(json((SELECT json_array(note_path, text_hash) FROM block WHERE block_id = NEW.block_id))) END),
    'item_signature', json(CASE WHEN NEW.item_signature IS NOT OLD.item_signature THEN json_array(NEW.item_signature) END),
    'user_modified', json(CASE WHEN NEW.user_modified IS NOT OLD.user_modified THEN json_array(NEW.user_modified) END),
    'created_at', json(CASE WHEN NEW.created_at IS NOT OLD.created_at THEN json_array(NEW.created_at) END)
  )) AS f)
  WHERE f <> '{}';
END;
CREATE TRIGGER sync_metric_record_delete AFTER DELETE ON metric_record WHEN EXISTS (SELECT 1 FROM sync_state WHERE key = 'enabled') AND NOT EXISTS (SELECT 1 FROM sync_state WHERE key = 'muted')
BEGIN
  INSERT INTO sync_outbox (tbl, row_id, op, fields_json, at)
  VALUES ('metric_record', OLD.metric_id, 'delete', '{}', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
END;

-- routine
CREATE TRIGGER sync_routine_insert AFTER INSERT ON routine WHEN EXISTS (SELECT 1 FROM sync_state WHERE key = 'enabled') AND NOT EXISTS (SELECT 1 FROM sync_state WHERE key = 'muted')
BEGIN
  INSERT INTO sync_outbox (tbl, row_id, op, fields_json, at)
  VALUES ('routine', NEW.routine_id, 'upsert', json_object(
    'title', json_array(NEW.title),
    'days_json', json_array(NEW.days_json),
    'paused', json_array(NEW.paused),
    'origin', json_array(NEW.origin),
    'block', json_array(json((SELECT json_array(note_path, text_hash) FROM block WHERE block_id = NEW.block_id))),
    'item_signature', json_array(NEW.item_signature),
    'user_modified', json_array(NEW.user_modified),
    'created_at', json_array(NEW.created_at),
    'updated_at', json_array(NEW.updated_at)
  ), strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
END;
CREATE TRIGGER sync_routine_update AFTER UPDATE ON routine WHEN EXISTS (SELECT 1 FROM sync_state WHERE key = 'enabled') AND NOT EXISTS (SELECT 1 FROM sync_state WHERE key = 'muted')
BEGIN
  INSERT INTO sync_outbox (tbl, row_id, op, fields_json, at)
  SELECT 'routine', NEW.routine_id, 'upsert', f, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
  FROM (SELECT json_patch('{}', json_object(
    'title', json(CASE WHEN NEW.title IS NOT OLD.title THEN json_array(NEW.title) END),
    'days_json', json(CASE WHEN NEW.days_json IS NOT OLD.days_json THEN json_array(NEW.days_json) END),
    'paused', json(CASE WHEN NEW.paused IS NOT OLD.paused THEN json_array(NEW.paused) END),
    'origin', json(CASE WHEN NEW.origin IS NOT OLD.origin THEN json_array(NEW.origin) END),
    'block', json(CASE WHEN NEW.block_id IS NOT OLD.block_id THEN json_array(json((SELECT json_array(note_path, text_hash) FROM block WHERE block_id = NEW.block_id))) END),
    'item_signature', json(CASE WHEN NEW.item_signature IS NOT OLD.item_signature THEN json_array(NEW.item_signature) END),
    'user_modified', json(CASE WHEN NEW.user_modified IS NOT OLD.user_modified THEN json_array(NEW.user_modified) END),
    'created_at', json(CASE WHEN NEW.created_at IS NOT OLD.created_at THEN json_array(NEW.created_at) END),
    'updated_at', json(CASE WHEN NEW.updated_at IS NOT OLD.updated_at THEN json_array(NEW.updated_at) END)
  )) AS f)
  WHERE f <> '{}';
END;
CREATE TRIGGER sync_routine_delete AFTER DELETE ON routine WHEN EXISTS (SELECT 1 FROM sync_state WHERE key = 'enabled') AND NOT EXISTS (SELECT 1 FROM sync_state WHERE key = 'muted')
BEGIN
  INSERT INTO sync_outbox (tbl, row_id, op, fields_json, at)
  VALUES ('routine', OLD.routine_id, 'delete', '{}', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
END;

-- rejection
CREATE TRIGGER sync_rejection_insert AFTER INSERT ON rejection WHEN EXISTS (SELECT 1 FROM sync_state WHERE key = 'enabled') AND NOT EXISTS (SELECT 1 FROM sync_state WHERE key = 'muted')
BEGIN
  INSERT INTO sync_outbox (tbl, row_id, op, fields_json, at)
  VALUES ('rejection', NEW.rejection_id, 'upsert', json_object(
    'block', json_array(json((SELECT json_array(note_path, text_hash) FROM block WHERE block_id = NEW.block_id))),
    'item_signature', json_array(NEW.item_signature),
    'rejected_at', json_array(NEW.rejected_at)
  ), strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
END;
CREATE TRIGGER sync_rejection_update AFTER UPDATE ON rejection WHEN EXISTS (SELECT 1 FROM sync_state WHERE key = 'enabled') AND NOT EXISTS (SELECT 1 FROM sync_state WHERE key = 'muted')
BEGIN
  INSERT INTO sync_outbox (tbl, row_id, op, fields_json, at)
  SELECT 'rejection', NEW.rejection_id, 'upsert', f, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
  FROM (SELECT json_patch('{}', json_object(
    'block', json(CASE WHEN NEW.block_id IS NOT OLD.block_id THEN json_array(json((SELECT json_array(note_path, text_hash) FROM block WHERE block_id = NEW.block_id))) END),
    'item_signature', json(CASE WHEN NEW.item_signature IS NOT OLD.item_signature THEN json_array(NEW.item_signature) END),
    'rejected_at', json(CASE WHEN NEW.rejected_at IS NOT OLD.rejected_at THEN json_array(NEW.rejected_at) END)
  )) AS f)
  WHERE f <> '{}';
END;
CREATE TRIGGER sync_rejection_delete AFTER DELETE ON rejection WHEN EXISTS (SELECT 1 FROM sync_state WHERE key = 'enabled') AND NOT EXISTS (SELECT 1 FROM sync_state WHERE key = 'muted')
BEGIN
  INSERT INTO sync_outbox (tbl, row_id, op, fields_json, at)
  VALUES ('rejection', OLD.rejection_id, 'delete', '{}', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
END;
