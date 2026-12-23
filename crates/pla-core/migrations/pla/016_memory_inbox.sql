-- Mobile M6 Task 6.4: what a device that is not the writer learned travels to the writer device,
-- which writes it into the memory files and deletes the row (Android spec §9.5, MOB-MEM-001).
CREATE TABLE memory_inbox (
  proposal_id  TEXT PRIMARY KEY,
  changes_json TEXT NOT NULL,
  created_at   TEXT NOT NULL
);

CREATE TRIGGER sync_memory_inbox_insert AFTER INSERT ON memory_inbox WHEN EXISTS (SELECT 1 FROM sync_state WHERE key = 'enabled') AND NOT EXISTS (SELECT 1 FROM sync_state WHERE key = 'muted')
BEGIN
  INSERT INTO sync_outbox (tbl, row_id, op, fields_json, at)
  VALUES ('memory_inbox', NEW.proposal_id, 'upsert', json_object(
    'changes_json', json_array(NEW.changes_json),
    'created_at', json_array(NEW.created_at)
  ), strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
END;
CREATE TRIGGER sync_memory_inbox_update AFTER UPDATE ON memory_inbox WHEN EXISTS (SELECT 1 FROM sync_state WHERE key = 'enabled') AND NOT EXISTS (SELECT 1 FROM sync_state WHERE key = 'muted')
BEGIN
  INSERT INTO sync_outbox (tbl, row_id, op, fields_json, at)
  SELECT 'memory_inbox', NEW.proposal_id, 'upsert', f, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
  FROM (SELECT json_patch('{}', json_object(
    'changes_json', json(CASE WHEN NEW.changes_json IS NOT OLD.changes_json THEN json_array(NEW.changes_json) END),
    'created_at', json(CASE WHEN NEW.created_at IS NOT OLD.created_at THEN json_array(NEW.created_at) END)
  )) AS f)
  WHERE f <> '{}';
END;
-- Unlike the other tables, a deletion is recorded with sync off too: a device whose sync was turned
-- off writes the waiting lines itself, and without the deletion its proposal, still in the outbox or
-- on another device, would be written over newer memory once sync is on again.
CREATE TRIGGER sync_memory_inbox_delete AFTER DELETE ON memory_inbox WHEN NOT EXISTS (SELECT 1 FROM sync_state WHERE key = 'muted')
BEGIN
  INSERT INTO sync_outbox (tbl, row_id, op, fields_json, at)
  VALUES ('memory_inbox', OLD.proposal_id, 'delete', '{}', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
END;

-- Answered turns whose memory step has not run yet, oldest first (by rowid). Only on this device,
-- and without their text: that stays in qa_turn, so clearing the history clears it here too.
-- queued_at is when the user said it (UTC); attempts counts the memory steps that failed.
CREATE TABLE memory_turn (
  turn_id     TEXT PRIMARY KEY,
  previous_id TEXT,
  queued_at   TEXT NOT NULL,
  attempts    INTEGER NOT NULL DEFAULT 0
);
