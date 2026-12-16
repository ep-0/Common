-- migrations/0001_init.sql (DESIGN §5.1). Applied in one transaction; the migration runner sets PRAGMA user_version = 1.
-- Applied migrations are never edited: later changes go into a new numbered file.

CREATE TABLE entries (
  seq                INTEGER PRIMARY KEY,                 -- stable rowid; also the FTS rowid
  id                 BLOB NOT NULL UNIQUE,                -- uuid v7
  kind               TEXT NOT NULL CHECK (kind IN ('thought','quote','excerpt','question','observation','reference','insight')),
  insight_kind       TEXT CHECK (insight_kind IN ('claim','definition','distinction','objection','question','analogy','example','reading_lead')),
  kind_prov          TEXT NOT NULL CHECK (kind_prov IN ('user','heuristic','model')),
  title              TEXT NOT NULL DEFAULT '',
  title_prov         TEXT NOT NULL DEFAULT 'heuristic' CHECK (title_prov IN ('user','heuristic','model')),
  language           TEXT,
  origin             TEXT NOT NULL,                       -- JSON EntryOrigin
  user_source        TEXT,                                -- user-stated attribution ("Seneca, Letters 1.1")
  stated_author      TEXT, stated_work TEXT, stated_locator TEXT,   -- from the capture grammar (AuthorBasis::UserStated)
  journal_seq        INTEGER UNIQUE,                      -- capture journal sequence; makes journal replay idempotent
  norm_hash          INTEGER,                             -- xxh3 of cb_text::capture::normalize_for_dupe(original v1)
  current_version    INTEGER NOT NULL DEFAULT 1,
  display_refinement BLOB,                                -- refinements.id or NULL (= show the original)
  headline           TEXT NOT NULL DEFAULT 'auto' CHECK (headline IN ('auto','original','refinement')),  -- sticky user choice
  status             TEXT NOT NULL DEFAULT 'new' CHECK (status IN ('new','enriching','ready','partial','failed','waiting')),
  private            INTEGER NOT NULL DEFAULT 0,
  pinned             INTEGER NOT NULL DEFAULT 0,
  starred            INTEGER NOT NULL DEFAULT 0,
  last_seen_at       TEXT,                                -- sort:stale, resurfacing
  reviewed_at        TEXT,                                -- NULL = in the Inbox; set by any user action on the entry
  cite_key           TEXT NOT NULL UNIQUE COLLATE NOCASE, -- stable citation key, assigned in the insert transaction, never changed
  archived           INTEGER NOT NULL DEFAULT 0,
  deleted_at         TEXT,
  created_at         TEXT NOT NULL,
  updated_at         TEXT NOT NULL
);
CREATE INDEX entries_live_created ON entries(created_at DESC) WHERE deleted_at IS NULL;
CREATE INDEX entries_inbox        ON entries(created_at DESC) WHERE deleted_at IS NULL AND reviewed_at IS NULL;
CREATE INDEX entries_live_kind    ON entries(kind, created_at DESC) WHERE deleted_at IS NULL;
CREATE INDEX entries_norm_hash    ON entries(norm_hash) WHERE deleted_at IS NULL;
CREATE INDEX entries_stale        ON entries(last_seen_at) WHERE deleted_at IS NULL AND archived = 0;

CREATE TABLE entry_originals (                            -- APPEND-ONLY; v1 is the text exactly as captured
  entry_id     BLOB NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
  version      INTEGER NOT NULL CHECK (version >= 1),
  text         TEXT NOT NULL CHECK (length(text) > 0),
  author       TEXT NOT NULL DEFAULT 'user' CHECK (author IN ('user','model')),
  author_model TEXT,
  created_at   TEXT NOT NULL,
  PRIMARY KEY (entry_id, version)
) WITHOUT ROWID;
CREATE TRIGGER entry_originals_append_only BEFORE UPDATE ON entry_originals
BEGIN SELECT RAISE(ABORT, 'entry_originals is append-only'); END;
CREATE TRIGGER entry_originals_guard_delete BEFORE DELETE ON entry_originals
WHEN EXISTS (SELECT 1 FROM entries WHERE id = OLD.entry_id AND deleted_at IS NULL)
BEGIN SELECT RAISE(ABORT, 'originals are removed only by purging a deleted entry'); END;

CREATE TABLE refinements (                                -- IMMUTABLE derivatives
  id               BLOB PRIMARY KEY,
  entry_id         BLOB NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
  original_version INTEGER NOT NULL,
  kind             TEXT NOT NULL CHECK (kind IN ('rephrase','gloss','user_edit','distilled')),
  style            TEXT CHECK (style IN ('minimal','clarify','concise','formal','aphorism','expand')),
  text             TEXT NOT NULL,
  model TEXT, model_digest TEXT, prompt_id TEXT, prompt_version INTEGER,
  params           TEXT,                                  -- JSON sampling
  faith            TEXT,                                  -- JSON FaithReport
  status           TEXT NOT NULL CHECK (status IN ('ok','flagged','rejected')),
  created_at       TEXT NOT NULL,
  FOREIGN KEY (entry_id, original_version) REFERENCES entry_originals(entry_id, version)
) WITHOUT ROWID;
CREATE INDEX refinements_entry ON refinements(entry_id, created_at DESC);
CREATE TRIGGER refinements_immutable BEFORE UPDATE ON refinements
BEGIN SELECT RAISE(ABORT, 'refinements are immutable'); END;

CREATE TABLE analyses (
  entry_id BLOB NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
  original_version INTEGER NOT NULL, prompt_version INTEGER NOT NULL, model TEXT NOT NULL,
  data TEXT NOT NULL, degraded INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL,
  PRIMARY KEY (entry_id, original_version, prompt_version, model)
) WITHOUT ROWID;

CREATE TABLE tags (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE COLLATE NOCASE, wikidata_qid TEXT, created_at TEXT NOT NULL);
CREATE TABLE entry_tags (
  entry_id BLOB NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
  tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
  prov TEXT NOT NULL CHECK (prov IN ('user','model')), confidence REAL,
  PRIMARY KEY (entry_id, tag_id)) WITHOUT ROWID;
CREATE INDEX entry_tags_by_tag ON entry_tags(tag_id);
CREATE TABLE entry_tag_blocks (entry_id BLOB NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
  tag_name TEXT NOT NULL COLLATE NOCASE, PRIMARY KEY (entry_id, tag_name)) WITHOUT ROWID;

CREATE TABLE resources (
  id BLOB PRIMARY KEY, dedupe_key TEXT NOT NULL UNIQUE, kind TEXT NOT NULL, title TEXT NOT NULL,
  authors TEXT NOT NULL DEFAULT '[]', year INTEGER, venue TEXT, doi TEXT, url TEXT NOT NULL, oa_url TEXT,
  snippet TEXT, citations INTEGER, extra TEXT, first_seen TEXT NOT NULL, refreshed_at TEXT NOT NULL,
  primary_source TEXT NOT NULL,
  cite_key TEXT UNIQUE COLLATE NOCASE,                    -- assigned the first time the source is cited, never changed
  -- copyrighted encyclopedias: title, URL and a short snippet only
  CHECK (primary_source NOT IN ('sep','iep') OR snippet IS NULL OR length(snippet) <= 300)) WITHOUT ROWID;
CREATE INDEX resources_doi ON resources(doi) WHERE doi IS NOT NULL;
-- Keys of entries absorbed by a merge keep resolving to the keeper. entries.cite_key, resources.cite_key and this
-- table form ONE namespace; the single writer checks all three before assigning a key.
CREATE TABLE cite_key_aliases (key TEXT PRIMARY KEY COLLATE NOCASE,
  entry_id BLOB NOT NULL REFERENCES entries(id) ON DELETE CASCADE, created_at TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE resource_hits (resource_id BLOB NOT NULL REFERENCES resources(id) ON DELETE CASCADE,
  source TEXT NOT NULL, native_id TEXT NOT NULL, PRIMARY KEY (source, native_id)) WITHOUT ROWID;
CREATE TABLE entry_resources (
  entry_id BLOB NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
  resource_id BLOB NOT NULL REFERENCES resources(id) ON DELETE CASCADE,
  run_id BLOB NOT NULL, score REAL NOT NULL, rank INTEGER NOT NULL, features TEXT,
  relation TEXT, why TEXT,
  state TEXT NOT NULL DEFAULT 'suggested' CHECK (state IN ('suggested','saved','dismissed','superseded')),
  updated_at TEXT NOT NULL, PRIMARY KEY (entry_id, resource_id)) WITHOUT ROWID;

CREATE TABLE quote_attributions (entry_id BLOB PRIMARY KEY REFERENCES entries(id) ON DELETE CASCADE,
  status TEXT NOT NULL CHECK (status IN ('verified','attributed_only','misattributed','disputed','conflict','not_found')),
  author_basis TEXT CHECK (author_basis IN ('in_text','user_stated','wikiquote_verified','wikidata_verified')),
  found_author TEXT, wikidata_qid TEXT, data TEXT NOT NULL, checked_at TEXT NOT NULL) WITHOUT ROWID;
CREATE INDEX quote_attr_author ON quote_attributions(found_author);

CREATE TABLE entry_links (src BLOB NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
  dst BLOB NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (kind IN ('semantic','lexical','manual','dialogue','duplicate','derived_from','supports','contradicts','elaborates','answers')),
  score REAL NOT NULL, created_at TEXT NOT NULL, PRIMARY KEY (src, dst, kind)) WITHOUT ROWID;
CREATE INDEX entry_links_dst ON entry_links(dst, kind);   -- backlinks

-- Small facts that are not user settings: 'embed.model', 'embed.dims', 'backup.last_daily', 'notice.openalex_key_hint', ...
CREATE TABLE app_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at TEXT NOT NULL) WITHOUT ROWID;

CREATE TABLE stage_status (                               -- doubles as the durable job table
  entry_id BLOB NOT NULL REFERENCES entries(id) ON DELETE CASCADE, stage TEXT NOT NULL,
  original_version INTEGER NOT NULL, state TEXT NOT NULL, state_tag TEXT NOT NULL,
  idem_key TEXT NOT NULL, attempts INTEGER NOT NULL DEFAULT 0, llm_calls INTEGER NOT NULL DEFAULT 0, not_before TEXT, updated_at TEXT NOT NULL,
  PRIMARY KEY (entry_id, stage)) WITHOUT ROWID;
CREATE INDEX stage_resumable ON stage_status(state_tag) WHERE state_tag IN ('queued','running','waiting');

CREATE TABLE embeddings (owner_kind TEXT NOT NULL, owner_id BLOB NOT NULL, model TEXT NOT NULL, dims INTEGER NOT NULL,
  vec BLOB NOT NULL, text_hash INTEGER NOT NULL, created_at TEXT NOT NULL,
  PRIMARY KEY (owner_kind, owner_id, model, dims)) WITHOUT ROWID;

-- Normalized Vec<Resource> JSON only; raw HTML (SEP) is never cached.
CREATE TABLE source_cache (source TEXT NOT NULL, key TEXT NOT NULL, body TEXT NOT NULL CHECK (json_valid(body) AND json_type(body) = 'array'),
  fetched_at TEXT NOT NULL, expires_at TEXT NOT NULL, PRIMARY KEY (source, key)) WITHOUT ROWID;
CREATE INDEX source_cache_expiry ON source_cache(expires_at);
CREATE TABLE source_budget (source TEXT NOT NULL, day TEXT NOT NULL, spent_usd REAL NOT NULL DEFAULT 0,
  remaining_usd REAL, calls INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (source, day)) WITHOUT ROWID;

-- "Sent to the internet": every outgoing scholarly query, per entry (entry_id NULL for user-initiated searches).
CREATE TABLE query_log (id INTEGER PRIMARY KEY, entry_id BLOB REFERENCES entries(id) ON DELETE CASCADE,
  source TEXT NOT NULL, query TEXT NOT NULL, trigger TEXT NOT NULL CHECK (trigger IN ('enrichment','user_search','instant_wikipedia','provenance')),
  sent_at TEXT NOT NULL, results INTEGER, from_cache INTEGER NOT NULL DEFAULT 0);
CREATE INDEX query_log_entry ON query_log(entry_id, sent_at DESC);

CREATE TABLE collections (id BLOB PRIMARY KEY, name TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('manual','smart','folio')), query TEXT,
  doc_id BLOB REFERENCES documents(id) ON DELETE SET NULL, created_at TEXT NOT NULL) WITHOUT ROWID;
CREATE UNIQUE INDEX collections_folio ON collections(doc_id) WHERE kind = 'folio';
CREATE TABLE collection_entries (collection_id BLOB NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
  entry_id BLOB NOT NULL REFERENCES entries(id) ON DELETE CASCADE, position REAL NOT NULL, added_at TEXT NOT NULL,
  PRIMARY KEY (collection_id, entry_id)) WITHOUT ROWID;

CREATE TABLE llm_audit (id INTEGER PRIMARY KEY, at TEXT NOT NULL, task TEXT NOT NULL, prompt_id TEXT, prompt_version INTEGER,
  model TEXT, lane TEXT, attempt INTEGER, outcome TEXT NOT NULL, issues TEXT, raw TEXT, metrics TEXT);
CREATE TRIGGER llm_audit_ring AFTER INSERT ON llm_audit BEGIN DELETE FROM llm_audit WHERE id <= NEW.id - 500; END;

CREATE TABLE dialogues (seq INTEGER PRIMARY KEY, id BLOB NOT NULL UNIQUE, mode TEXT NOT NULL, title TEXT NOT NULL,
  seed_kind TEXT NOT NULL, seed_entry BLOB REFERENCES entries(id) ON DELETE SET NULL, seed_doc BLOB, seed_text TEXT,
  system_prompt TEXT NOT NULL,                            -- byte-stable system message, rebuilt only by a fold
  challenge TEXT NOT NULL DEFAULT 'firm', use_book INTEGER NOT NULL DEFAULT 0, context_block TEXT,
  state TEXT NOT NULL DEFAULT '{}', ledger TEXT NOT NULL DEFAULT '{}', ledger_through INTEGER NOT NULL DEFAULT 0,
  folded_through INTEGER NOT NULL DEFAULT 0,
  model TEXT, archived INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE dialogue_turns (seq INTEGER PRIMARY KEY, id BLOB NOT NULL UNIQUE,
  dialogue_id BLOB NOT NULL REFERENCES dialogues(id) ON DELETE CASCADE, n INTEGER NOT NULL,
  role TEXT NOT NULL CHECK (role IN ('user','assistant','note')), content TEXT NOT NULL, thinking TEXT,
  sent_content TEXT NOT NULL,                             -- exact bytes sent to the model (user turns include their <guide>)
  superseded_by BLOB,                                     -- regenerate / edit-and-resend
  mode TEXT NOT NULL, move TEXT,
  status TEXT NOT NULL CHECK (status IN ('streaming','complete','partial','cancelled','failed','superseded')),
  model TEXT, metrics TEXT, created_at TEXT NOT NULL, UNIQUE (dialogue_id, n));

CREATE TABLE documents (seq INTEGER PRIMARY KEY, id BLOB NOT NULL UNIQUE, path TEXT NOT NULL UNIQUE, title TEXT,
  word_count INTEGER, created_at TEXT NOT NULL, updated_at TEXT NOT NULL, last_opened_at TEXT);
CREATE TABLE doc_snapshots (id INTEGER PRIMARY KEY, doc_id BLOB NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
  content TEXT NOT NULL, reason TEXT NOT NULL, words INTEGER NOT NULL, created_at TEXT NOT NULL);
-- Usage tracking, reconciled from the essay text on every save (§4.4). resource_id NULL = the entry itself was used
-- (this is what "housed" and EntrySort::Used count); non-NULL = one of the entry's sources was cited.
CREATE TABLE doc_citations (id INTEGER PRIMARY KEY, doc_id BLOB NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
  entry_id BLOB NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
  resource_id BLOB REFERENCES resources(id) ON DELETE CASCADE,
  insert_kind TEXT NOT NULL CHECK (insert_kind IN ('quote','citation','link','note_text')),   -- InsertKind::ALL
  cite_key TEXT,                                          -- the key as it appears in the text (quote, citation)
  note_text TEXT,                                         -- note_text only: the inserted paragraph, for alignment
  inserted_at TEXT NOT NULL);
CREATE UNIQUE INDEX doc_citations_unique ON doc_citations(doc_id, entry_id, ifnull(resource_id, x''), insert_kind);
CREATE INDEX doc_citations_entry ON doc_citations(entry_id) WHERE resource_id IS NULL;

CREATE TABLE gutenberg_books (id INTEGER PRIMARY KEY, title TEXT, authors TEXT, subjects TEXT, language TEXT, issued TEXT);
CREATE VIRTUAL TABLE gutenberg_fts USING fts5(title, authors, subjects, content='gutenberg_books', content_rowid='id');

-- Full-text search over entries: one row per entry, rebuilt by triggers from a view.
CREATE VIRTUAL TABLE entry_fts USING fts5(title, original, refined, tags, attribution,
  tokenize = 'porter unicode61 remove_diacritics 2', prefix = '2 3');
CREATE VIRTUAL TABLE entry_vocab USING fts5vocab(entry_fts, 'row');      -- document frequencies, for IDF
CREATE VIEW entry_fts_src AS
SELECT e.seq AS rid, e.title AS title,
  (SELECT group_concat(o.text, char(10)) FROM entry_originals o WHERE o.entry_id = e.id) AS original,
  COALESCE((SELECT r.text FROM refinements r WHERE r.id = e.display_refinement),
           (SELECT r.text FROM refinements r WHERE r.entry_id = e.id AND r.status = 'ok' ORDER BY r.created_at DESC LIMIT 1), '') AS refined,
  COALESCE((SELECT group_concat(t.name, ' ') FROM entry_tags et JOIN tags t ON t.id = et.tag_id WHERE et.entry_id = e.id), '') AS tags,
  COALESCE((SELECT qa.found_author FROM quote_attributions qa WHERE qa.entry_id = e.id), '') || ' ' || COALESCE(e.user_source, '') AS attribution
FROM entries e WHERE e.deleted_at IS NULL;

-- Re-index triggers: each deletes the entry's FTS row and re-inserts it from the view (which drops deleted entries).
CREATE TRIGGER fts_original_ai AFTER INSERT ON entry_originals BEGIN
  DELETE FROM entry_fts WHERE rowid = (SELECT seq FROM entries WHERE id = NEW.entry_id);
  INSERT INTO entry_fts(rowid, title, original, refined, tags, attribution)
    SELECT rid, title, original, refined, tags, attribution FROM entry_fts_src WHERE rid = (SELECT seq FROM entries WHERE id = NEW.entry_id);
END;
CREATE TRIGGER fts_refinement_ai AFTER INSERT ON refinements BEGIN
  DELETE FROM entry_fts WHERE rowid = (SELECT seq FROM entries WHERE id = NEW.entry_id);
  INSERT INTO entry_fts(rowid, title, original, refined, tags, attribution)
    SELECT rid, title, original, refined, tags, attribution FROM entry_fts_src WHERE rid = (SELECT seq FROM entries WHERE id = NEW.entry_id);
END;
CREATE TRIGGER fts_tags_ai AFTER INSERT ON entry_tags BEGIN
  DELETE FROM entry_fts WHERE rowid = (SELECT seq FROM entries WHERE id = NEW.entry_id);
  INSERT INTO entry_fts(rowid, title, original, refined, tags, attribution)
    SELECT rid, title, original, refined, tags, attribution FROM entry_fts_src WHERE rid = (SELECT seq FROM entries WHERE id = NEW.entry_id);
END;
CREATE TRIGGER fts_tags_ad AFTER DELETE ON entry_tags BEGIN
  DELETE FROM entry_fts WHERE rowid = (SELECT seq FROM entries WHERE id = OLD.entry_id);
  INSERT INTO entry_fts(rowid, title, original, refined, tags, attribution)
    SELECT rid, title, original, refined, tags, attribution FROM entry_fts_src WHERE rid = (SELECT seq FROM entries WHERE id = OLD.entry_id);
END;
CREATE TRIGGER fts_attr_ai AFTER INSERT ON quote_attributions BEGIN
  DELETE FROM entry_fts WHERE rowid = (SELECT seq FROM entries WHERE id = NEW.entry_id);
  INSERT INTO entry_fts(rowid, title, original, refined, tags, attribution)
    SELECT rid, title, original, refined, tags, attribution FROM entry_fts_src WHERE rid = (SELECT seq FROM entries WHERE id = NEW.entry_id);
END;
CREATE TRIGGER fts_attr_au AFTER UPDATE ON quote_attributions BEGIN
  DELETE FROM entry_fts WHERE rowid = (SELECT seq FROM entries WHERE id = NEW.entry_id);
  INSERT INTO entry_fts(rowid, title, original, refined, tags, attribution)
    SELECT rid, title, original, refined, tags, attribution FROM entry_fts_src WHERE rid = (SELECT seq FROM entries WHERE id = NEW.entry_id);
END;
CREATE TRIGGER fts_entry_au AFTER UPDATE OF title, display_refinement, deleted_at, user_source ON entries BEGIN
  DELETE FROM entry_fts WHERE rowid = NEW.seq;
  INSERT INTO entry_fts(rowid, title, original, refined, tags, attribution)
    SELECT rid, title, original, refined, tags, attribution FROM entry_fts_src WHERE rid = NEW.seq;
END;
CREATE TRIGGER fts_entry_ad AFTER DELETE ON entries BEGIN DELETE FROM entry_fts WHERE rowid = OLD.seq; END;
-- Tag rename/merge (P1) changes tags.name for many entries at once: re-index every entry carrying the tag.
CREATE TRIGGER fts_tag_rename AFTER UPDATE OF name ON tags BEGIN
  DELETE FROM entry_fts WHERE rowid IN (SELECT e.seq FROM entries e JOIN entry_tags et ON et.entry_id = e.id WHERE et.tag_id = NEW.id);
  INSERT INTO entry_fts(rowid, title, original, refined, tags, attribution)
    SELECT rid, title, original, refined, tags, attribution FROM entry_fts_src
    WHERE rid IN (SELECT e.seq FROM entries e JOIN entry_tags et ON et.entry_id = e.id WHERE et.tag_id = NEW.id);
END;

-- Documents and dialogue turns: standard FTS5 tables.
CREATE VIRTUAL TABLE doc_fts USING fts5(title, body, tokenize = 'porter unicode61 remove_diacritics 2');  -- rowid = documents.seq
CREATE VIRTUAL TABLE dialogue_fts USING fts5(content, content='dialogue_turns', content_rowid='seq',
  tokenize = 'porter unicode61 remove_diacritics 2');
CREATE TRIGGER turns_ai AFTER INSERT ON dialogue_turns BEGIN INSERT INTO dialogue_fts(rowid, content) VALUES (NEW.seq, NEW.content); END;
CREATE TRIGGER turns_ad AFTER DELETE ON dialogue_turns BEGIN INSERT INTO dialogue_fts(dialogue_fts, rowid, content) VALUES ('delete', OLD.seq, OLD.content); END;
CREATE TRIGGER turns_au AFTER UPDATE OF content ON dialogue_turns BEGIN
  INSERT INTO dialogue_fts(dialogue_fts, rowid, content) VALUES ('delete', OLD.seq, OLD.content);
  INSERT INTO dialogue_fts(rowid, content) VALUES (NEW.seq, NEW.content); END;
