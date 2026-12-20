-- migrations/0008_gathered.sql: the notes that bear on a question.
-- Applied in one transaction; the migration runner then sets PRAGMA user_version = 8.

-- Every verdict is kept, also "no", so that no note is asked about twice for the same words of the question. What the
-- person put there or left out stays as they said, whatever the question says later.
CREATE TABLE gathered (seq INTEGER PRIMARY KEY,
  question BLOB NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
  entry BLOB NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
  bears INTEGER NOT NULL DEFAULT 0,                        -- 0 = no; otherwise the more the better
  judged INTEGER,                                          -- the version of the question it was judged for; NULL = never
  put_there_by_person INTEGER NOT NULL DEFAULT 0,
  left_out INTEGER NOT NULL DEFAULT 0,
  UNIQUE (question, entry), CHECK (question <> entry));
CREATE INDEX gathered_entry ON gathered(entry);
