# STATE - ResearchOS

Phase **4 complete after review fixes - awaiting approval** (2026-11-30)
SQLite schema v5 | binary IPC v1

## Done
- P0-P2: domain, workspace registry, FTS5+fuzzy index, watcher, Tauri shell, split panes,
  palette, Markdown/BibTeX parsing, CodeMirror+KaTeX editor, autosave/conflicts, links,
  completion, backlinks, Canvas knowledge graph.
- P3 (Codex): core-lab ingestion (anonymous-mmap snapshots, no file mapping of live logs),
  Rust LTTB/EMA/bands, ROS1 binary charts, run ledger/diffs, hypotheses, LaTeX, live embeds.
- P4 (Codex): arXiv/Crossref import, PDF download/import, background PDF text index,
  PDF.js reader with fingerprint-gated highlights, SOTA matrices, citation graph.
- Review of P3/P4 (2026-11-30) fixed 4 high + 7 medium + 5 low findings:
  sparse metrics now drawable; live logs tolerate partial last lines (kept when the file is
  quiescent >= 2 s); meta.json extra keys allowed; per-column series LRU (no re-read on
  zoom); crash-isolated PDF extraction (64 MiB stack, catch_unwind, failed marker, no
  retry per stamp); PDF text as separate search docs; lighter highlight saves; arXiv limiter
  released after headers; TeX-preserving BibTeX export; import rebases file links; DOI
  aliases; providers moved to `crates/core-literature`; lab embeds no longer remount.
- Gate: fmt, clippy, 309 Rust + 158 UI tests, bindings drift, release build;
  real-app E2E 56/56 (P2 11, P3 16, P4 29); 44 commands consistent.

## Measured on this PC
- Search 50k notes p95 4.6 ms (<15). CSV 1M rows median 34 ms (<300).
- Charts: 8 x 1M-row runs, renderer 1.49 ms/frame (<8.3 for 120 FPS); 146 redraws/s on 144 Hz.
- First paint 324 ms median (Codex run). Idle RAM ~181 MB vs 120 MB budget (deferred).

## Open issues
- Superpowers needs the `claude` CLI. Tauri pinned 2.12.x (gtk 0.19 / dialog plugin).
- Deleted notes keep their editor buffer. NoteEditor chunk 206 KB gz.
- Search can't match one term in paper metadata and another in its PDF text (separate docs).
- PDF hard-killed mid-extraction stays "failed" until the file changes.
- core-storage has unused deps (blake3, url, uuid) without the `pdf` feature.

## Phase 5 - IN PROGRESS (paused 2026-11-30)
- Done on main: contract (885c3bd: core-domain agent_hub DTOs, AgentAdapter trait),
  core-agents (d44e7d2: Anthropic/OpenAI-compat/Gemini SSE, keystore, pricing, tokens,
  context composer, ledger, sessions, AgentHub; 57 tests), UI (f53561a: Agent Hub, CLI pane).
- Pending branch `worktree-agent-a7317fe005712f754`: core-agents `cli/` + `crates/core-mcp`
  (bin researchos-mcp). Merge when its worker reports done (check `git log` on that branch).
- TODO: `src-tauri/src/agents.rs` - ContextSource impl over Index/Lab/Literature (enforce
  AgentRules.deny_paths there), AgentHub on `Active`, commands agent_* / cli_* / mcp_*
  (names in apps/desktop/src/ipc/agents.ts), build.rs + capabilities, trust/permissions files
  in app data dir; then E2E (scripts/e2e), phase-gate, this file.
- Follow-ups: session delete/rename; McpToolInfo effective flag.
