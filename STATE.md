# STATE - ResearchOS

Phase: **0 complete - awaiting architecture review** (2026-11-30)
Schema: v1 (`schema/schema.sql`, `core_domain::SCHEMA_VERSION = 1`)
IPC binary: v1 (`docs/ipc-binary.md`)

## Done (Phase 0)
- Toolchain: rustc/cargo 1.100.1 MSVC, VS 2022 Build Tools, pnpm 12.23, node 24.19.
- Skills: external frontend-design, pdf, tauri (TerminalSkills fallback; codedogQBY tauri-v2 not found);
  project ipc-contract-sync, rust-perf-guardrails, phase-gate.
- Agents: rust-core-engineer, thin-ui-engineer, verifier.
- `crates/core-domain`: ids (validated newtypes), workspace, hypothesis, experiment, paper,
  sota (validate + ranking), agent (provider, usage), refs (EntityRef), error (IpcError).
  59 unit + 5 schema integration tests; 36 TS bindings in `apps/desktop/src/bindings/`.
- `schema/schema.sql`: files, notes, links, papers, highlights, paper_edges, sota_matrices,
  hypotheses, runs, run_metrics, cards, concepts, concept_edges, usage_ledger,
  search_docs + search_fts (FTS5 external content, sync triggers, bm25 10:1).

## Pending user actions
- Superpowers plugin (needs `claude` CLI): see Phase 0 report.
- `/reload-plugins` or restart `claude --resume` before Phase 1.

## Next: Phase 1 entry point
1. `crates/core-storage`: workspace manager (create/open/list, `workspace.toml` via toml),
   SQLite open (pragmas, version check -> rebuild), writer thread, indexer, notify debouncer.
2. `src-tauri` (Tauri v2): AppState, commands `workspace_*`, `search_query`, capabilities.
3. `apps/desktop`: Vite + React 19 + TS strict + Tailwind v4 + Zustand; split panes; Ctrl/Cmd+K palette.
4. Benches: search p95 < 15 ms (50k docs); measure cold start & idle RAM.
5. Gate: `phase-gate` via verifier, then STOP.

## Open issues
- none
