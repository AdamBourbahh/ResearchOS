-- ResearchOS SQLite cache, schema v7.
--
-- This database is a REBUILDABLE CACHE. Plain files in the workspace are the source of
-- truth (Markdown+YAML, .bib, JSON/CSV/JSONL, .researchos/*.jsonl logs). If
-- `PRAGMA user_version` differs from core_domain::SCHEMA_VERSION, delete the file and
-- re-index; never migrate in place.
--
-- Location: <workspace>/.researchos/cache/index.db (git-ignored).
-- Connection pragmas set by core-storage on every open (not persisted):
--   synchronous=NORMAL, foreign_keys=ON, temp_store=MEMORY, mmap_size=268435456, cache_size=-16000

PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
PRAGMA user_version = 9;

CREATE TABLE meta (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
) WITHOUT ROWID;

-- Every indexed file; drives incremental re-indexing from the notify watcher.
CREATE TABLE files (
  path     TEXT PRIMARY KEY,                -- workspace-relative, '/'-separated
  kind     TEXT NOT NULL CHECK (kind IN ('note','bib','pdf','hypothesis','run','sota','other')),
  mtime_ms INTEGER NOT NULL,
  size     INTEGER NOT NULL,
  hash     BLOB                             -- blake3 of content; NULL for large binaries
) WITHOUT ROWID;

-- Knowledge base --------------------------------------------------------------------------

CREATE TABLE notes (
  id         TEXT PRIMARY KEY,              -- NoteId (path without extension)
  path       TEXT NOT NULL UNIQUE REFERENCES files(path) ON DELETE CASCADE,
  title      TEXT NOT NULL,
  updated_ms INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE note_properties (
  note_id TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
  field TEXT NOT NULL,
  value TEXT NOT NULL,
  numeric_value REAL,
  PRIMARY KEY (note_id, field)
) WITHOUT ROWID;
CREATE INDEX note_properties_field ON note_properties(field, value, note_id);

-- Resolution keys of a note, all lowercased: wikilink targets are resolved through this table.
-- rank: 0 = note id (path), 1 = file stem, 2 = title, 3 = frontmatter alias (lowest rank wins).
CREATE TABLE note_keys (
  key     TEXT NOT NULL,
  note_id TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
  rank    INTEGER NOT NULL CHECK (rank BETWEEN 0 AND 3),
  PRIMARY KEY (key, note_id)
) WITHOUT ROWID;
CREATE INDEX note_keys_note ON note_keys(note_id);

CREATE TABLE tags (
  note_id TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
  tag     TEXT NOT NULL,
  PRIMARY KEY (note_id, tag)
) WITHOUT ROWID;
CREATE INDEX tags_tag ON tags(tag);

-- Outgoing references found by core-parse. dst is a raw link target without heading
-- (note id / title / alias, '@citekey', 'hypothesis:H-01', 'run:x', 'sota:name', 'chart:...');
-- dst_key is its lowercased form used to join against note_keys. col is the 1-based char
-- column of the token, context the source line trimmed to <= 200 chars around the link.
CREATE TABLE links (
  src     TEXT NOT NULL REFERENCES files(path) ON DELETE CASCADE,
  dst     TEXT NOT NULL,
  dst_key TEXT NOT NULL,
  kind    TEXT NOT NULL CHECK (kind IN ('wikilink','cite','transclude')),
  line    INTEGER NOT NULL,
  col     INTEGER NOT NULL DEFAULT 0,
  heading TEXT,
  context TEXT NOT NULL DEFAULT '',
  PRIMARY KEY (src, dst, kind, line, col)
) WITHOUT ROWID;
CREATE INDEX links_dst ON links(dst_key, kind);   -- backlinks

-- Literature ------------------------------------------------------------------------------

CREATE TABLE papers (
  cite_key TEXT PRIMARY KEY,
  title    TEXT NOT NULL,
  year     INTEGER,
  venue    TEXT,
  doi      TEXT,
  arxiv_id TEXT,
  pdf_path TEXT,
  bib_path TEXT NOT NULL REFERENCES files(path) ON DELETE CASCADE,  -- .bib file the entry came from
  json     TEXT NOT NULL                    -- full core_domain::Paper
) WITHOUT ROWID;
CREATE INDEX papers_bib ON papers(bib_path);
CREATE INDEX papers_doi ON papers(doi) WHERE doi IS NOT NULL;
CREATE INDEX papers_arxiv ON papers(arxiv_id) WHERE arxiv_id IS NOT NULL;

-- One row per paper PDF, keyed by its file stamp (path, size, mtime_ns). 'attempting' is
-- written before text extraction starts: finding it for the same stamp at the next scan
-- means extraction crashed the process, so the file is marked 'failed' and never retried.
-- pages = page count (NULL when the PDF could not be parsed).
CREATE TABLE pdf_index (
  cite_key    TEXT PRIMARY KEY REFERENCES papers(cite_key) ON DELETE CASCADE,
  path        TEXT NOT NULL,
  size        INTEGER NOT NULL,
  mtime_ns    TEXT NOT NULL,
  fingerprint TEXT NOT NULL,
  status      TEXT NOT NULL CHECK (status IN ('attempting','indexed','noText','failed')),
  message     TEXT,
  pages       INTEGER CHECK (pages IS NULL OR pages >= 0)
) WITHOUT ROWID;

-- PDF full text is its own search document (kind 'paper', ref_id '<cite_key>#pdf', empty
-- title), maintained only by the PDF indexer so .bib edits never rewrite it. It goes away
-- with its pdf_index row (including FK cascades from papers).
CREATE TRIGGER pdf_index_ad AFTER DELETE ON pdf_index BEGIN
  DELETE FROM search_docs WHERE kind = 'paper' AND ref_id = old.cite_key || '#pdf';
END;

CREATE TABLE pdf_pages (
  cite_key TEXT NOT NULL REFERENCES pdf_index(cite_key) ON DELETE CASCADE,
  page     INTEGER NOT NULL CHECK (page >= 1),
  body     TEXT NOT NULL,
  PRIMARY KEY (cite_key, page)
) WITHOUT ROWID;

CREATE TABLE highlights (
  id       TEXT PRIMARY KEY,
  cite_key TEXT NOT NULL REFERENCES papers(cite_key) ON DELETE CASCADE,
  page     INTEGER NOT NULL CHECK (page >= 1),
  json     TEXT NOT NULL                    -- full core_domain::Highlight
) WITHOUT ROWID;
CREATE INDEX highlights_paper ON highlights(cite_key, page);

-- Citation lineage edges (extends / benchmarks / contradicts / cites).
CREATE TABLE paper_edges (
  src  TEXT NOT NULL REFERENCES papers(cite_key) ON DELETE CASCADE,
  dst  TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('cites','extends','benchmarks','contradicts')),
  PRIMARY KEY (src, dst, kind)
) WITHOUT ROWID;

CREATE TABLE sota_matrices (
  name       TEXT PRIMARY KEY,
  title      TEXT NOT NULL,
  path       TEXT NOT NULL REFERENCES files(path) ON DELETE CASCADE,
  n_rows     INTEGER NOT NULL,
  n_cols     INTEGER NOT NULL,
  updated_ms INTEGER NOT NULL
) WITHOUT ROWID;

-- Lab -------------------------------------------------------------------------------------

CREATE TABLE hypotheses (
  id         TEXT PRIMARY KEY CHECK (id GLOB 'H-[0-9][0-9]*'),
  path       TEXT NOT NULL REFERENCES files(path) ON DELETE CASCADE,
  status     TEXT NOT NULL CHECK (status IN ('proposed','testing','supported','refuted','inconclusive')),
  statement  TEXT NOT NULL,
  json       TEXT NOT NULL DEFAULT '{}',      -- full core_domain::Hypothesis
  updated_ms INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE runs (
  id            TEXT PRIMARY KEY,
  name          TEXT NOT NULL,
  source_path   TEXT NOT NULL REFERENCES files(path) ON DELETE CASCADE,
  format        TEXT NOT NULL CHECK (format IN ('csv','jsonl','parquet')),
  status        TEXT NOT NULL CHECK (status IN ('running','completed','failed')),
  git_sha       TEXT,
  hypothesis_id TEXT,                       -- soft ref: hypothesis file may be missing
  started_ms    INTEGER NOT NULL,
  ended_ms      INTEGER,
  meta_mtime_ms INTEGER NOT NULL DEFAULT 0,
  meta_size     INTEGER NOT NULL DEFAULT 0,
  json          TEXT NOT NULL               -- full core_domain::ExperimentRun
) WITHOUT ROWID;
CREATE INDEX runs_hypothesis ON runs(hypothesis_id) WHERE hypothesis_id IS NOT NULL;

CREATE TABLE run_metrics (
  run_id   TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
  metric   TEXT NOT NULL,
  n_points INTEGER NOT NULL,
  min      REAL,
  max      REAL,
  last     REAL,
  PRIMARY KEY (run_id, metric)
) WITHOUT ROWID;

-- Learning --------------------------------------------------------------------------------

-- Review cards from ::recall / #derivation directives. Scheduling state is replayed from
-- the append-only review log .researchos/srs/reviews.jsonl (source of truth).
CREATE TABLE cards (
  id             TEXT PRIMARY KEY,          -- stable hash of (note id, directive anchor)
  note_id        TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
  anchor         TEXT NOT NULL,
  line           INTEGER NOT NULL,
  kind           TEXT NOT NULL CHECK (kind IN ('recall','derivation')),
  front          TEXT NOT NULL,
  back           TEXT NOT NULL
) WITHOUT ROWID;
CREATE INDEX cards_note ON cards(note_id);

-- Agents ----------------------------------------------------------------------------------

-- Per-request usage, replayed from .researchos/agents/ledger.jsonl.
CREATE TABLE usage_ledger (
  id             INTEGER PRIMARY KEY,
  session_id     TEXT NOT NULL,
  provider       TEXT NOT NULL,
  model          TEXT NOT NULL,
  at_ms          INTEGER NOT NULL,
  input          INTEGER NOT NULL,
  output         INTEGER NOT NULL,
  cache_read     INTEGER NOT NULL,
  cache_write    INTEGER NOT NULL,
  cost_micro_usd INTEGER NOT NULL
);
CREATE INDEX usage_ledger_at ON usage_ledger(at_ms);

-- Planner ---------------------------------------------------------------------------------

-- Tasks are notes (planner/tasks/<slug>.md, frontmatter `type: task`); this table caches their
-- frontmatter for fast cross-workspace lists. Filled by the note indexer, rebuilt with it.
-- Subjects, schedule, grades and focus sessions live only in planner/*.yaml and
-- .researchos/focus.jsonl (small files read directly).
CREATE TABLE tasks (
  note_id      TEXT PRIMARY KEY REFERENCES notes(id) ON DELETE CASCADE,
  title        TEXT NOT NULL,
  status       TEXT NOT NULL CHECK (status IN ('open','done','discarded')),
  kind         TEXT NOT NULL CHECK (kind IN ('task','exam','practice')),
  priority     TEXT NOT NULL CHECK (priority IN ('low','normal','high','urgent')),
  due          TEXT,                        -- YYYY-MM-DD
  due_time     TEXT,                        -- HH:MM
  estimate_min INTEGER,
  subject      TEXT,
  component    TEXT CHECK (component IS NULL OR component IN ('theory','practice')),
  excerpt      TEXT NOT NULL DEFAULT '',
  mtime_ms     INTEGER NOT NULL
) WITHOUT ROWID;
CREATE INDEX tasks_status_due ON tasks(status, due);

-- `- [ ] text` lines of a task body, in order; link = resolved note id of a `[[wikilink]]`.
CREATE TABLE task_checklist (
  note_id TEXT NOT NULL REFERENCES tasks(note_id) ON DELETE CASCADE,
  pos     INTEGER NOT NULL,
  text    TEXT NOT NULL,
  done    INTEGER NOT NULL CHECK (done IN (0,1)),
  link    TEXT,
  PRIMARY KEY (note_id, pos)
) WITHOUT ROWID;

-- Full-text search ------------------------------------------------------------------------

-- One row per searchable entity. The indexer upserts here with
-- INSERT ... ON CONFLICT(kind, ref_id) DO UPDATE; triggers keep search_fts in sync.
CREATE TABLE search_docs (
  id     INTEGER PRIMARY KEY,
  -- 'file' = extracted text of a non-note workspace file (txt/code/office); ref_id is the
  -- workspace-relative path. Index::search reports these as SearchKind::Note with the ref
  -- "file:<path>" (the UI opens "file:" refs in the file manager).
  kind   TEXT NOT NULL CHECK (kind IN ('note','paper','hypothesis','run','sota','command','file')),
  ref_id TEXT NOT NULL,
  title  TEXT NOT NULL,
  body   TEXT NOT NULL DEFAULT '',
  UNIQUE (kind, ref_id)
);

CREATE VIRTUAL TABLE search_fts USING fts5(
  title,
  body,
  content = 'search_docs',
  content_rowid = 'id',
  tokenize = 'unicode61 remove_diacritics 2',
  prefix = '2 3'
);

CREATE TRIGGER search_docs_ai AFTER INSERT ON search_docs BEGIN
  INSERT INTO search_fts(rowid, title, body) VALUES (new.id, new.title, new.body);
END;

CREATE TRIGGER search_docs_ad AFTER DELETE ON search_docs BEGIN
  INSERT INTO search_fts(search_fts, rowid, title, body) VALUES ('delete', old.id, old.title, old.body);
END;

CREATE TRIGGER search_docs_au AFTER UPDATE ON search_docs BEGIN
  INSERT INTO search_fts(search_fts, rowid, title, body) VALUES ('delete', old.id, old.title, old.body);
  INSERT INTO search_fts(rowid, title, body) VALUES (new.id, new.title, new.body);
END;

-- Canonical ranked query (title weighted 10x body):
--   SELECT d.kind, d.ref_id, d.title, bm25(search_fts, 10.0, 1.0) AS score
--   FROM search_fts JOIN search_docs d ON d.id = search_fts.rowid
--   WHERE search_fts MATCH ?1 ORDER BY score LIMIT ?2;
