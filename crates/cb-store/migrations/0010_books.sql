-- migrations/0010_books.sql: PDF files that are read beside an essay.
-- Applied in one transaction; the migration runner then sets PRAGMA user_version = 10.

-- The file itself stays where it is. `path_key` is the path as Windows compares it, so a file has one row.
CREATE TABLE books (seq INTEGER PRIMARY KEY, id BLOB NOT NULL UNIQUE,
  path TEXT NOT NULL, path_key TEXT NOT NULL UNIQUE,
  title TEXT, author TEXT,
  page INTEGER NOT NULL DEFAULT 0, place REAL NOT NULL DEFAULT 0,   -- where it was left
  zoom REAL NOT NULL DEFAULT 0,                                     -- 0 = as wide as the window
  opened_at TEXT NOT NULL);

-- Passages marked in them: `start_at` and `end_at` are bytes of the text of the page. Deleting one only marks it, so it
-- can come back.
CREATE TABLE book_marks (seq INTEGER PRIMARY KEY, id BLOB NOT NULL UNIQUE,
  book_id BLOB NOT NULL REFERENCES books(id) ON DELETE CASCADE,
  page INTEGER NOT NULL, start_at INTEGER NOT NULL, end_at INTEGER NOT NULL,
  words TEXT NOT NULL, label TEXT NOT NULL,
  created_at TEXT NOT NULL, deleted_at TEXT);
CREATE INDEX book_marks_book ON book_marks(book_id, page, start_at) WHERE deleted_at IS NULL;
