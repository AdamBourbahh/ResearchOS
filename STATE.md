# STATE - ResearchOS

Phase: **3 complete - awaiting review** (2026-11-30)
Schema: v3 (`schema/schema.sql`, `SCHEMA_VERSION = 3`) | IPC binary: v1 (implemented)

## Done
- P0-P2: domain/bindings/schema; workspace registry, WAL/FTS5+fuzzy index and watcher;
  Tauri shell, split panes, palette; Markdown/BibTeX parser, CodeMirror/KaTeX editor,
  autosave/conflicts/CRLF/Vim, links/completion/backlinks, Canvas knowledge graph.
- P3 `core-lab`: safe mmap snapshots + rayon CSV/TSV/JSONL/NDJSON ingestion; optional
  projected Arrow/Parquet (enabled in app); numeric columns, gaps, precise relative time.
- P3 compute: LTTB <=8192, EMA, full-curve std/minmax bands, ROS1 binary encoder;
  zero-copy TS decoder, bounded sample cache; cancellable workspace scans/watcher.
- P3 storage: runs/run_metrics and hypothesis registry, metadata sidecars, incremental
  updates/deletions, cache rebuild, searchable IDs/frontmatter, run diff, LaTeX export.
- P3 UI: experiment ledger, hypothesis creation/registry, uPlot eight-run charts,
  zoom/pan/resampling, matching legends, live chart/hypothesis embeds; +8 IPC commands.
- Fixed palette registration during workspace open, FTS kinds before LIMIT,
  nested hypothesis identity collisions, startup lab counts and time-offset cache keys.
- Verification: Rust 253, UI 151, real-app P3 E2E 17 PASS (incl. byte-exact embed saves);
  fmt/clippy/tsc/build/frozen installs/binding drift PASS. Usage: `docs/lab.md`.

## Measured (release, this PC)
- CSV 1M rows/3 cols median 37.2 ms, max 47.9 ms (<300) PASS.
- Charts: 8 x 1M sources, actual redraws 145.0 FPS; renderer CPU 1.59 ms/frame PASS.
- Search 50k notes p95 5.59 ms (<15) PASS; cold start median 341.1 ms, max 389.0 ms PASS.
- Idle RAM 183.6 MB private total (<120) FAIL; existing owner-deferred exception (app 6.9 MB).

## Open issues
- Superpowers plugin not installed (needs `claude` CLI).
- Tauri pinned to 2.12.x until tauri-plugin-dialog supports gtk 0.19.
- Deleted-on-disk notes: editor keeps the buffer (no note-delete signal in IndexEvent).
- NoteEditor chunk 206 KB gz (lang-markdown pulls HTML/CSS/JS parsers).

## Next: Phase 4 entry point (after review)
1. arXiv/DOI/BibTeX/PDF import; background PDF text extraction/indexing.
2. pdf.js reader with anchored highlights and file sidecars.
3. Virtualized typed SOTA matrix, LaTeX export/live embeds, citation graph.
