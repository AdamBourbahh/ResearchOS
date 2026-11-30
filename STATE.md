# STATE - ResearchOS

Phase: **1 complete - awaiting review** (2026-11-30)
Schema: v1 (`schema/schema.sql`, `core_domain::SCHEMA_VERSION = 1`) | IPC binary: v1 (spec only)

## Done
- P0: toolchain, skills (ipc-contract-sync, rust-perf-guardrails, phase-gate + external
  frontend-design, pdf, tauri), agents, core-domain types + ts-rs bindings, schema, docs.
- P1 `core-domain`: + search/index/note DTOs (SearchQuery/Hit/Kind, CommandEntry, IndexEvent,
  IndexStats, NoteSummary/Content, WorkspaceSummary).
- P1 `crates/core-storage`: workspace create/open (`workspace.toml`), JSON registry, SQLite
  cache (WAL, rebuild on version mismatch), rayon full scan + incremental apply, notify
  debouncer watcher, FTS5 + nucleo fuzzy search (parallel), Phase-1 note title/body parsing.
- P1 `src-tauri` (Tauri 2.12): 12 commands in one `generate_handler!`, per-command
  capabilities, IndexEvent channel with state replay, CLI `researchos <folder>` open
  off the startup path, trimmed WebView2 flags, startup trace env vars.
- P1 `apps/desktop`: Vite 7 + React 19 + Tailwind 4 + Zustand; welcome/create/open/recents,
  virtualized note list, split panes (max 4), Ctrl+K palette (Rust-ranked), status bar, themes.
- Verified in the real WebView2 over CDP: open workspace, palette search, open note, split.

## Measured (release, this PC)
- Search 50k notes: p50 3.1 ms, p95 5.9 ms, p99 7.5 ms (budget 15 ms) - PASS
- Cold start to first paint, 2k-note workspace: median 352 ms, max 360 ms (budget 400) - PASS
- Idle RAM 30 s: researchos.exe 7.7 MB private; total incl. 5 WebView2 processes 186 MB
  private (budget 120 MB) - FAIL, WebView2 floor; budget decision pending with user.

## Open issues
- RAM budget definition (see above). Superpowers plugin not installed (needs `claude` CLI).
- Search `kinds` filter is applied after the FTS LIMIT 100; revisit when papers etc. are indexed.
- Tauri pinned to 2.12.x until tauri-plugin-dialog supports gtk 0.19 (CLAUDE.md).

## Next: Phase 2 entry point
1. `crates/core-parse`: pulldown-cmark AST, frontmatter (YAML), `[[wikilinks]]`, `[@citekey]`,
   `![[transclusions]]`; fill `links` table; backlinks + unlinked mentions queries in core-storage.
2. Editor: CodeMirror 6 in panes (KaTeX, wikilink/citekey completion via Rust), save via command.
3. Canvas knowledge graph (local/global) fed by a Rust graph-layout-ready command.
