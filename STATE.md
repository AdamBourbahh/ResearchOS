# STATE - ResearchOS

Phase **4 complete, awaiting review** (2026-11-30)
SQLite schema v4 | binary IPC v1

## Done

- P0–P2 built the domain, workspace registry, FTS5 and fuzzy index, watcher, Tauri shell,
  split panes, palette, Markdown and BibTeX parsing, CodeMirror and KaTeX editor,
  autosave, conflicts, links, completion, backlinks, and Canvas knowledge graph.
- P3 added streaming and mmap ingestion, Rust LTTB and bands, ROS1 binary charts,
  run ledger and diffs, hypothesis registry, LaTeX export, and live embeds.
- P4 adds arXiv metadata and PDF downloads, Crossref DOI metadata and references,
  native BibTeX and PDF import, and background indexing of PDF text.
- The bundled PDF.js reader supports page search and revision-aware highlights.
  Highlight links reopen the exact saved selection after restart.
- Virtualized SOTA matrices support typed edits in the app, live note embeds, and
  LaTeX export. The citation graph shows Crossref references and manual typed edges.
- Release build, fmt, Clippy, TypeScript, frozen installs, and binding drift passed.
  Tests passed across Rust (281), UI (153), and release-app E2E (P4 29, P3 17, P2 11).
- Rust fixtures cover managed imports and provider responses. Picker selection remains manual.
  Usage is documented in `docs/literature.md` and `docs/lab.md`.

## Measured on this PC

- First paint 324.0 ms median and 349.6 ms max over seven runs (<400 ms).
- Search across 50,000 notes took 5.17 ms p95 (<15 ms).
- Charts sustained 145.5 FPS (120 target) from eight 1M-row sources at 1.54 ms/frame CPU.
- Idle RAM was 181.0 MB private total (7.9 MB app), above the owner-deferred 120 MB budget.
- P3 CSV baseline for 1M rows and 3 columns was 37.2 ms median and 47.9 ms max (<300 ms).

## Open issues

- Superpowers requires the `claude` CLI. Tauri stays on 2.12.x pending GTK compatibility.
- Deleted notes keep their editor buffer. The lazy NoteEditor chunk is 206 KB gzipped.

## Next after review

Start Phase 5 with `AgentAdapter` plus SSE provider adapters. Then add PTY CLI bridges,
keystore, MCP permissions, context composer, token estimates, cache tracking, and cost ledger.
