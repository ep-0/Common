-- migrations/0003_keys.sql: Unicode comparison keys for documents and tags, and doc_fts cleanup.
-- Applied in one transaction; the migration runner then (in Rust, which has Unicode casefolding) fills the keys, merges
-- rows that turn out to be the same document or the same tag, recomputes resource dedupe keys, creates the UNIQUE
-- indexes on the keys, and sets PRAGMA user_version = 3.

-- documents.path_key: the path casefolded with '/' as '\' (Windows file names). Every lookup, upsert and move goes by
-- it, so 'C:/Essays/A.md', 'c:\essays\a.md' and 'C:\ÉTÉ\a.md' vs 'C:\été\a.md' are one document with one DocId.
-- documents.path keeps the spelling for display. UNIQUE index documents_path_key is created after the backfill.
ALTER TABLE documents ADD COLUMN path_key TEXT NOT NULL DEFAULT '';

-- tags.name_key: the tag name casefolded (Unicode, the fold used by title_fold). Tags are looked up by it, so the
-- user's 'Émotion' and the model's 'émotion' are one tag. tags.name keeps the spelling for display. UNIQUE index
-- tags_name_key is created after the backfill. A future tag rename must set name_key too.
ALTER TABLE tags ADD COLUMN name_key TEXT NOT NULL DEFAULT '';

-- A deleted document takes its full-text row with it. documents.seq (the doc_fts rowid) can be reused by the next
-- document, which would otherwise inherit the deleted document's text in search results.
CREATE TRIGGER doc_fts_documents_ad AFTER DELETE ON documents BEGIN
  DELETE FROM doc_fts WHERE rowid = OLD.seq;
END;
DELETE FROM doc_fts WHERE rowid NOT IN (SELECT seq FROM documents);
