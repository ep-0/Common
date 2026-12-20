-- migrations/0004_dialogues.sql: dialogues can be put in the trash, and a failed reply says why beside its text.
-- Applied in one transaction; the migration runner then sets PRAGMA user_version = 4.

-- When the dialogue was put in the trash; NULL = not deleted. Nothing of it is removed, so it can always come back.
ALTER TABLE dialogues ADD COLUMN deleted_at TEXT;

-- Why a reply could not be finished, in one plain sentence. Kept out of `content`, which is only what was said.
ALTER TABLE dialogue_turns ADD COLUMN problem TEXT;

-- Until now the program's own error text was stored as the reply. Take it out of the conversation (every form of it is
-- listed: a reply that begins some other way is the model's and is left alone).
UPDATE dialogue_turns SET problem = 'The reply could not be finished.', content = ''
 WHERE role = 'assistant' AND status = 'failed' AND (
   content LIKE 'Ollama error: %' OR content LIKE 'the model is unavailable: %'
   OR content = 'the model output was cut off at the length limit' OR content = 'the scheduler is shutting down'
   OR content LIKE 'the prompt needs about % tokens but the context holds %'
   OR content LIKE 'Another app is using %, so this wasn''t sent.');
