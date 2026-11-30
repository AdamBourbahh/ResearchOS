# STATE - ResearchOS

Phase: **2 complete - awaiting review** (2026-11-30)
Schema: v2 (`schema/schema.sql`, `SCHEMA_VERSION = 2`) | IPC binary: v1 (spec only)

## Done
- P0: toolchain, skills, agents, core-domain + ts-rs bindings, schema, docs.
- P1: core-storage (workspaces, registry, WAL cache, watcher, FTS5+fuzzy search), Tauri 2.12
  shell (12 cmds), UI shell (welcome, note list, split panes, Ctrl+K palette).
- P2 `crates/core-parse`: pulldown-cmark note parser (frontmatter title/aliases/tags,
  wikilinks/#heading/|alias, transclusions, citations; skips code+math), BibTeX parser.
- P2 core-storage: links/note_keys/tags tables, .bib -> papers, resolve, backlinks, unlinked
  mentions, completion (notes, papers), note write (mtime conflict, atomic) / create,
  graph with Rust force layout (components packed), 5k-node cap.
- P2 Tauri: +7 cmds (note_write/create/resolve, links_backlinks/unlinked, complete_links,
  graph_query), per-command capabilities.
- P2 UI: CodeMirror 6 editor (KaTeX, link/cite/embed tokens, transclusion embeds, [[ / [@
  completion, autosave + conflict banner, CRLF preserved, frontmatter block, vim toggle),
  backlinks panel, Canvas graph pane (global/local), new-note prompt.
- Real-app E2E harness `scripts/e2e/` (11 checks incl. byte-exact saves) - all PASS.

## Measured (release, this PC)
- Search 50k notes p95 4.7 ms (<15) PASS | graph 5k nodes/15k edges 90 ms | backlinks 0.3 ms
- Cold start median 378 ms, max 422 ms (<400) PASS on median
- Idle RAM 179 MB private total (<120) FAIL - budget kept by owner, reduction deferred.

## Open issues
- Superpowers plugin not installed (needs `claude` CLI).
- Search `kinds` filter applied after FTS LIMIT 100; revisit when more kinds are indexed.
- Tauri pinned to 2.12.x until tauri-plugin-dialog supports gtk 0.19.
- Deleted-on-disk notes: editor keeps the buffer (no delete signal in IndexEvent).
- NoteEditor chunk 205 KB gz (lang-markdown pulls HTML/CSS/JS parsers).

## Next: Phase 3 entry point
1. `crates/core-lab`: memmap2+rayon CSV/JSONL/Parquet ingest, LTTB, EMA, bands, binary encoder
   per `docs/ipc-binary.md`; experiments watcher; runs/run_metrics tables.
2. Hypothesis registry (hypotheses/*.md frontmatter) + experiment ledger + run diff.
3. uPlot multi-run charts; live `![[chart:..]]` / `![[hypothesis:..]]` embeds; LaTeX table export.
