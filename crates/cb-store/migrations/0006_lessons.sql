-- migrations/0006_lessons.sql: lessons, a book read chapter by chapter.
-- Applied in one transaction; the migration runner then sets PRAGMA user_version = 6.

-- The lessons for one book: the lesson file as it was added (`source`), and the one before the last update. Everything
-- shown is read from `source`. `key` is the file's own id, by which newer lessons for the same book are recognised.
CREATE TABLE courses (seq INTEGER PRIMARY KEY, id BLOB NOT NULL UNIQUE, key TEXT NOT NULL,
  source TEXT NOT NULL, source_before TEXT,
  at_chapter TEXT, at_idea TEXT,                           -- where the person was
  added_at TEXT NOT NULL, updated_at TEXT NOT NULL, opened_at TEXT, deleted_at TEXT);
CREATE UNIQUE INDEX courses_key ON courses(key) WHERE deleted_at IS NULL;

-- The chapter an essay was begun from. Notes and dialogues say it themselves (entries.origin, dialogues.seed). There is
-- no foreign key to the lessons: whatever happens to them, the essay and what it was about stay.
CREATE TABLE course_essays (doc_id BLOB PRIMARY KEY REFERENCES documents(id) ON DELETE CASCADE,
  course_id BLOB NOT NULL,
  place TEXT NOT NULL) WITHOUT ROWID;                      -- JSON LessonPlace
CREATE INDEX course_essays_course ON course_essays(course_id);
