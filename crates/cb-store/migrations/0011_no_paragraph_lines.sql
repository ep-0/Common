-- migrations/0011_no_paragraph_lines.sql: the one-line summaries of paragraphs were taken out of the program (2026-12-20):
-- on hard paragraphs the local models changed what was said too often. Applied in one transaction; the migration runner
-- then sets PRAGMA user_version = 11.

-- The writer's own lines were kept with what stands beside an essay; nothing reads that kind any more.
DELETE FROM beside WHERE kind = 'line';
DROP TABLE paragraph_lines;
