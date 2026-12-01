# STATE - ResearchOS

Phase **6 implemented and verified, awaiting review** (2026-11-30)
SQLite schema v7 | binary IPC v1

## Done

- P0–P2 added the workspace registry, FTS5 and fuzzy search, Tauri shell, split panes,
  Markdown and BibTeX parsing, CodeMirror and KaTeX, backlinks, and knowledge graph.
- P3–P4 added lab ingestion and binary charts, run and hypothesis views, arXiv and
  Crossref import, PDF search and highlights, SOTA matrices, and citation graph.
- P5 working tree carries provider SSE, key storage, sessions, context and cost tools,
  ConPTY and the MCP server with workspace permissions. P6 fixes the frozen-prototype
  terminal crash and brings the MCP smoke harness in line with its CLI contract.
- P6 adds indexed review cards from Markdown, FSRS scheduling with an append-only
  review log, prerequisite validation and mastery, and a Study workbench.
- Capsule exports include source checksums and Git HEAD/status. LaTeX study sheets
  and BibTeX libraries can be saved separately. Workflows are in `docs/learning.md`.
- Desktop Data adds editable CSV sheets and note views. A 1M-row CSV opened in 48.6 ms with page p95 at 0.40 ms.

## Verification

- The four focused learning workflows passed, including an in-worktree capsule export,
  review log recovery, cache rebuild, and concept mastery.
- Formatting, Clippy, TypeScript, frozen installs, 464 Rust tests, and 214 UI tests passed.
- Release build and 109 native checks passed across Study (21), Agent/MCP (32),
  Literature (29), Lab (16), and the editor and knowledge graph (11).

## Measured on this PC

- First paint 347.2 ms median and 353.9 ms max over seven runs (<400 ms).
- Search 50,000 notes p95 5.13 ms (<15 ms). Eight 1M-row charts ran at 145.8 FPS.
- Idle RAM 180.1 MB private total (7.0 MB app), above the owner-deferred 120 MB budget.

## Open issues
- Phase 5 integration entered Phase 6 as uncommitted changes. Phase 6 builds on it.
- Native save-picker selection remains a manual check. The export backend has ZIP tests.

## Next after review
Start Phase 7 with the Tauri mobile shell, touch layout, workspace rescans, and file sync.
