-- migrations/0012_where_stopped.sql: the line a writer leaves with an essay for the next time it is opened ("Next: answer
-- Lewis's objection"). Applied in one transaction; the migration runner then sets PRAGMA user_version = 12.

-- One line for each essay at most. It is never written into the essay's file, and it goes when the essay is deleted for
-- good. "If not exists": a copy that is brought back to an older version (as a test does) may still have it.
CREATE TABLE IF NOT EXISTS where_stopped (doc_id BLOB PRIMARY KEY REFERENCES documents(id) ON DELETE CASCADE,
  note TEXT NOT NULL CHECK (length(note) > 0),
  left_at TEXT NOT NULL);
