-- Who is extracting a queued note, and until when (Android plan Task 1.4): a worker that dies
-- mid-note leaves its claim, which another worker may take over once `lease_until` has passed.
-- `lease_until` is UTC in a fixed-width form, so text order is time order.
ALTER TABLE extraction_queue ADD COLUMN lease_owner TEXT;
ALTER TABLE extraction_queue ADD COLUMN lease_until TEXT;
-- How the note got queued; every note is 'auto' until the phone adds its own channels.
ALTER TABLE extraction_queue ADD COLUMN channel TEXT NOT NULL DEFAULT 'auto';
