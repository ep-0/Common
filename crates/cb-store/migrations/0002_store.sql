-- migrations/0002_store.sql: the store unit's additions to the §5.1 schema (DESIGN §5.1 "Sorting": counter columns
-- added by the store's own migration so every EntrySort stays within the 10k-entry p95 budget of §10).
-- Applied in one transaction; the migration runner then recomputes the casefolded sort keys in Rust and sets
-- PRAGMA user_version = 2.

-- Sort keys. The casefolded text keys are written by the store's Rust code (Unicode casefolding is not available in
-- SQL): title_fold = casefold(title); author_fold = casefold(found author, else stated author), NULL when there is
-- none; tag_first = the casefolded alphabetically first tag name, NULL for an untagged entry.
ALTER TABLE entries ADD COLUMN title_fold TEXT NOT NULL DEFAULT '';
ALTER TABLE entries ADD COLUMN author_fold TEXT;
ALTER TABLE entries ADD COLUMN tag_first TEXT;
-- Counters kept by the triggers below: n_sources = entry_resources rows in state suggested or saved
-- (EntrySummary::resources, EntrySort::Sources); n_used = distinct documents with a doc_citations row for the entry
-- itself, resource_id IS NULL (EntrySummary::placed_in_docs, EntrySort::Used, is:homeless / is:housed).
ALTER TABLE entries ADD COLUMN n_sources INTEGER NOT NULL DEFAULT 0;
ALTER TABLE entries ADD COLUMN n_used INTEGER NOT NULL DEFAULT 0;

UPDATE entries SET
  n_sources = (SELECT count(*) FROM entry_resources er WHERE er.entry_id = entries.id AND er.state IN ('suggested','saved')),
  n_used = (SELECT count(DISTINCT dc.doc_id) FROM doc_citations dc WHERE dc.entry_id = entries.id AND dc.resource_id IS NULL);

CREATE TRIGGER entry_resources_count_ai AFTER INSERT ON entry_resources BEGIN
  UPDATE entries SET n_sources = (SELECT count(*) FROM entry_resources er
    WHERE er.entry_id = NEW.entry_id AND er.state IN ('suggested','saved')) WHERE id = NEW.entry_id;
END;
CREATE TRIGGER entry_resources_count_au AFTER UPDATE OF state, entry_id ON entry_resources BEGIN
  UPDATE entries SET n_sources = (SELECT count(*) FROM entry_resources er
    WHERE er.entry_id = OLD.entry_id AND er.state IN ('suggested','saved')) WHERE id = OLD.entry_id;
  UPDATE entries SET n_sources = (SELECT count(*) FROM entry_resources er
    WHERE er.entry_id = NEW.entry_id AND er.state IN ('suggested','saved')) WHERE id = NEW.entry_id;
END;
CREATE TRIGGER entry_resources_count_ad AFTER DELETE ON entry_resources BEGIN
  UPDATE entries SET n_sources = (SELECT count(*) FROM entry_resources er
    WHERE er.entry_id = OLD.entry_id AND er.state IN ('suggested','saved')) WHERE id = OLD.entry_id;
END;

CREATE TRIGGER doc_citations_count_ai AFTER INSERT ON doc_citations WHEN NEW.resource_id IS NULL BEGIN
  UPDATE entries SET n_used = (SELECT count(DISTINCT dc.doc_id) FROM doc_citations dc
    WHERE dc.entry_id = NEW.entry_id AND dc.resource_id IS NULL) WHERE id = NEW.entry_id;
END;
CREATE TRIGGER doc_citations_count_au AFTER UPDATE OF doc_id, entry_id, resource_id ON doc_citations BEGIN
  UPDATE entries SET n_used = (SELECT count(DISTINCT dc.doc_id) FROM doc_citations dc
    WHERE dc.entry_id = OLD.entry_id AND dc.resource_id IS NULL) WHERE id = OLD.entry_id;
  UPDATE entries SET n_used = (SELECT count(DISTINCT dc.doc_id) FROM doc_citations dc
    WHERE dc.entry_id = NEW.entry_id AND dc.resource_id IS NULL) WHERE id = NEW.entry_id;
END;
CREATE TRIGGER doc_citations_count_ad AFTER DELETE ON doc_citations WHEN OLD.resource_id IS NULL BEGIN
  UPDATE entries SET n_used = (SELECT count(DISTINCT dc.doc_id) FROM doc_citations dc
    WHERE dc.entry_id = OLD.entry_id AND dc.resource_id IS NULL) WHERE id = OLD.entry_id;
END;

-- The full Seed of a dialogue as JSON (Seed::Selection and Seed::Text carry more than the seed_* columns hold), so
-- Dialogues::load returns exactly what Dialogues::create stored.
ALTER TABLE dialogues ADD COLUMN seed TEXT;

-- The JobOwner of an audited model call (JSON), so per-entry call counts can be derived.
ALTER TABLE llm_audit ADD COLUMN owner TEXT;

-- Model calls per entry version (Entries::count_llm_calls, the per-entry call cap of §4.13). Audit::record counts every
-- audited generative call whose owner is the entry against the entry's current original version. Kept outside the
-- 500-row llm_audit ring, so the cap is not reset when old audit rows rotate out.
CREATE TABLE entry_llm_calls (entry_id BLOB NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
  original_version INTEGER NOT NULL, calls INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (entry_id, original_version)) WITHOUT ROWID;

-- Cite keys of purged entries stay reserved (one more table in the cite-key namespace), so a saved essay's [@key]
-- never silently starts pointing at a newer note that happened to get the same key.
CREATE TABLE cite_key_retired (key TEXT PRIMARY KEY COLLATE NOCASE, retired_at TEXT NOT NULL) WITHOUT ROWID;

-- Lookups by resource (source filter, cite-key resolution) and snapshot listing.
CREATE INDEX resource_hits_resource ON resource_hits(resource_id);
CREATE INDEX entry_resources_resource ON entry_resources(resource_id);
CREATE INDEX doc_snapshots_doc ON doc_snapshots(doc_id, id);
