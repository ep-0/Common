-- migrations/0007_beside.sql: what stands beside an essay.
-- Applied in one transaction; the migration runner then sets PRAGMA user_version = 7.

-- Remarks to oneself, objections and the steps of the argument. A passage is known by its words, and by how far from the
-- start of the text they stood. Deleting one only marks it, so it can come back; all of them go when the essay is deleted
-- for good.
CREATE TABLE beside (seq INTEGER PRIMARY KEY, id BLOB NOT NULL UNIQUE,
  doc_id BLOB NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
  kind TEXT NOT NULL, text TEXT NOT NULL CHECK (length(text) > 0),
  about TEXT, about_at INTEGER NOT NULL DEFAULT 0,         -- NULL = about no passage
  standing TEXT NOT NULL DEFAULT 'open',
  answer TEXT, answer_at INTEGER NOT NULL DEFAULT 0,       -- NULL = answered nowhere
  follows INTEGER NOT NULL DEFAULT 0, place INTEGER NOT NULL,
  created_at TEXT NOT NULL, deleted_at TEXT);
CREATE INDEX beside_doc ON beside(doc_id, place, seq) WHERE deleted_at IS NULL;
