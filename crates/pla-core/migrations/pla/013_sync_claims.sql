-- Extraction claims (Android spec §9.3, M5 plan Task 5.6): a device that extracted a block says so
-- in its log, so another device that receives the same block through the sync tool takes the items
-- from the log instead of running the model on it again.

-- Blocks another device extracted, by signature.
CREATE TABLE sync_claim (
  note_path  TEXT NOT NULL,
  text_hash  TEXT NOT NULL,
  device_id  TEXT NOT NULL,
  claimed_at TEXT NOT NULL,
  PRIMARY KEY (note_path, text_hash)
) WITHOUT ROWID;

-- An outside change waits this long (UTC, fixed width) for another device's claim before this
-- device extracts it itself; NULL = not waiting.
ALTER TABLE extraction_queue ADD COLUMN not_before TEXT;

-- Extracting a block (its extracted hash moving to its text) is this device's claim.
CREATE TRIGGER sync_block_claim AFTER UPDATE OF extracted_hash ON block
WHEN NEW.extracted_hash IS NOT NULL AND NEW.extracted_hash IS NOT OLD.extracted_hash
  AND EXISTS (SELECT 1 FROM sync_state WHERE key = 'enabled') AND NOT EXISTS (SELECT 1 FROM sync_state WHERE key = 'muted')
BEGIN
  INSERT INTO sync_outbox (tbl, row_id, op, fields_json, at)
  VALUES ('claim', json_array(NEW.note_path, NEW.extracted_hash), 'upsert', '{}', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
END;
