-- migrations/0009_paragraph_lines.sql: what each paragraph of an essay says, in one line. Taken out again by step 11.
-- Applied in one transaction; the migration runner then sets PRAGMA user_version = 9.

-- Found by the words of the paragraph, so that only a changed one is read again. They can all be made again from the text,
-- and go with their essay. What the person wrote themself about a paragraph is in `beside`.
CREATE TABLE paragraph_lines (
  doc_id BLOB NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
  hash INTEGER NOT NULL, line TEXT NOT NULL CHECK (length(line) > 0),
  PRIMARY KEY (doc_id, hash)) WITHOUT ROWID;
