-- migrations/0005_ideas.sql: passages put aside with an essay, and readings kept for later.
-- Applied in one transaction; the migration runner then sets PRAGMA user_version = 5.

-- A passage taken out of an essay and kept with it. Deleting one only marks it, so it can come back; all of them go when
-- the essay is deleted for good.
CREATE TABLE cuttings (seq INTEGER PRIMARY KEY, id BLOB NOT NULL UNIQUE,
  doc_id BLOB NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
  text TEXT NOT NULL CHECK (length(text) > 0),             -- Markdown
  created_at TEXT NOT NULL, deleted_at TEXT);
CREATE INDEX cuttings_doc ON cuttings(doc_id, seq) WHERE deleted_at IS NULL;

-- Further reading the person wants to get to, or has read. `from_entry` is the note it was found for, if any.
CREATE TABLE reading_list (resource_id BLOB PRIMARY KEY REFERENCES resources(id) ON DELETE CASCADE,
  from_entry BLOB REFERENCES entries(id) ON DELETE SET NULL,
  added_at TEXT NOT NULL, read_at TEXT) WITHOUT ROWID;     -- read_at NULL = still to read
CREATE INDEX reading_list_order ON reading_list(read_at, added_at DESC);
