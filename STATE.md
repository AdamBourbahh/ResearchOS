# STATE - ALL-IN-ONE (codename ResearchOS)

Phases **9-12** implemented (NotebookLM, Assistant, notebooks, binder); awaiting review (HANDOFF.md)
SQLite schema v9 (unchanged) | binary IPC v1

## Done

- P0–P6: workspace, search, editor, graph, Lab, Literature, MCP, Study (FSRS), Data views.
- P8 merges Locked-In: tasks under `planner/tasks/`, shared subjects, schedule and grades in
  `<library>/.shared/planner/`, focus in `.researchos/focus.jsonl`; Today aggregates all.
- Post-P8: Linux packages + tag release; in-app viewer; library `~/ALL-IN-ONE`; renamed app.
- Subject workspaces: one library workspace per catalog subject (`subject` in workspace.toml);
  library-wide search, `[[Subject:Note]]` links, backlinks, completion and optional graph.
- P9: `core-notebooklm` wraps `nlm` (login health, link/create notebook in
  `.researchos/notebooklm.json`, SHA-256 source sync, grounded query, Studio artifacts) and
  keeps `.researchos/agent_context/` extracts; Files sync badges; renew-login banner.
- P10: API-key chat removed; Workspace Assistant panel (NotebookLM grounded / Verifier /
  Editor via Claude Code templates, agy in the PTY), agent-edit diff/undo and merge.
- P11-12: `.ipynb` editor + kernels (ipykernel/ZMQ or stdlib bridge), Parquet<->CSV, PDF
  `.notes.md` highlights + handwritten-page transcription, Files Table/Kanban folder views.

## Verification

- Latest gate (P11-12): Clippy -D warnings, Rust 737 + live ipykernel, UI 492, tsc, Vite build.
- Linux run: Rust 1.100, GTK/WebKit `-dev` in `~/.local/tauri-sysroot` (`PKG_CONFIG_PATH`,
  `LIBRARY_PATH`); `tauri build`, perf-probe and CDP E2E not run (Windows/WebView2 only).

## Measured

- First paint 329.8 ms median (P8, Windows). Search 50,000 notes p95 8.01 ms; same notes
  in 5 workspaces searched together p95 7.15 ms (<15 ms). Idle RAM 188.6 MB (> 120 MB, deferred).

## Open issues

- Embeds `![[Subject:Note]]`, MCP tools, Lab, Literature, Study stay per workspace; `agy`
  untested here (not installed). Manual checks: native pickers, Recycle Bin, notifications.

## Next after review: Phase 7 (Tauri mobile shell, touch layout, workspace rescans)
